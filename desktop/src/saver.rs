//! Songs and videos of YouTube that are saved to this computer, several of them at once, with a window or
//! without one. What there is to do is written down, and the parts that have come are kept, so that it all
//! goes on after the app was closed.

use std::{
    collections::HashMap,
    fs::{self, File},
    path::PathBuf,
    sync::{
        Arc, Condvar, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, AtomicU32, Ordering::Relaxed},
    },
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};
use some_core::{Found, Origin, Saving, Store, Unsaved, Wanted};

use crate::{files::PartFile, media::Media};

/// How many are saved at the same time. The others wait.
const AT_ONCE: usize = 3;
/// The seconds to wait before trying again without a connection. The last ones count from then on. If it is
/// YouTube that refuses, it is only asked again this many times.
const WAITS: [u64; 4] = [5, 10, 30, 60];
/// What is to be saved, in the folder where that is written down
const WAITING: &str = "waiting";
/// What was saved, there too
const DONE: &str = "done";

/// Something that is saved or waits for that.
#[derive(Clone, Debug)]
pub struct Download {
    pub media: Media,
    pub saving: Saving,
    /// From 0 to 1
    pub progress: f32,
    /// Whether it waits for the connection to come back, or for YouTube to answer again
    pub lost: bool,
}

/// How something ended that wasn't canceled.
#[derive(Clone, Debug)]
pub struct Ended {
    pub media: Media,
    pub saving: Saving,
    /// What it is called now that it is there
    pub result: Result<String, Unsaved>,
}

/// Something that was saved, until the user takes it off the list.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Done {
    pub number: u64,
    /// When it was wished for, in milliseconds since 1970
    pub since: u64,
    pub path: PathBuf,
}

#[derive(Clone, Debug, Default)]
pub struct State {
    /// The oldest first
    pub running: Vec<Download>,
    /// The oldest first
    pub done: Arc<Vec<Done>>,
    /// What ended since the last state
    pub ended: Vec<Ended>,
}

/// Something to save, as it is written down.
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Entry {
    /// No other one has it, and its parts are in a folder of this name.
    number: u64,
    /// When it was wished for, in milliseconds since 1970
    since: u64,
    media: Media,
    saving: Saving,
    /// How many lines a video has at most
    lines: u32,
}

/// How far the work on an entry is.
#[derive(Default)]
struct Work {
    stop: AtomicBool,
    percent: AtomicU32,
    lost: AtomicBool,
}

/// Where it is written down what there is to save.
struct Kept {
    folder: PathBuf,
    store: Store,
    /// Locked for as long as somebody here works in that folder
    _own: Arc<File>,
}

struct Inner {
    /// Goes up with every change
    count: u64,
    /// The number of the next entry
    next: u64,
    begun: bool,
    closed: bool,
    entries: Vec<Entry>,
    /// Those that are worked on, by their numbers. One that was canceled may still be here.
    working: HashMap<u64, Arc<Work>>,
    done: Arc<Vec<Done>>,
    ended: Vec<Ended>,
}

struct Engine {
    inner: Mutex<Inner>,
    changed: Condvar,
    origin: Arc<dyn Origin>,
    /// Where songs and videos go
    place: fn(Saving) -> Option<PathBuf>,
    kept: Option<Kept>,
}

pub struct Saver(Arc<Engine>);

/// `media` to be saved as `saving`, or `None` if it can't be.
pub fn wanted(media: &Media, saving: Saving) -> Option<Wanted> {
    if !can_be_saved(media) {
        return None;
    }
    Some(match (media, saving) {
        (Media::Song(song), Saving::Sound) => Wanted::Song(song.clone()),
        (Media::Song(song), Saving::Video) => Wanted::VideoOf(song.id.clone()),
        (Media::Video(video), Saving::Sound) => Wanted::SoundOf(video.id.clone()),
        (Media::Video(video), Saving::Video) => Wanted::Video(video.id.clone()),
        _ => return None,
    })
}

/// Whether `media` is a song or a video that isn't on this computer yet, and has an end.
pub fn can_be_saved(media: &Media) -> bool {
    match media {
        Media::Song(song) => song.file.is_none(),
        Media::Video(video) => video.file.is_none() && !video.live,
        _ => false,
    }
}

impl Saver {
    /// Saves what comes from `origin` to its `place`. What a folder says that is `kept`, which its file
    /// locks for others, is to be saved, too. Nothing begins before [`Self::begin`].
    pub fn new(
        origin: Arc<dyn Origin>,
        place: fn(Saving) -> Option<PathBuf>,
        kept: Option<(PathBuf, Arc<File>)>,
    ) -> Self {
        let kept = kept.map(|(folder, own)| Kept {
            store: Store::new(folder.clone()),
            folder,
            _own: own,
        });
        let entries: Vec<Entry> = kept
            .as_ref()
            .map_or_else(Vec::new, |kept| kept.store.read(WAITING));
        let mut done = Vec::new();
        if let Some(kept) = &kept {
            kept.clear(&entries);
            done = kept.store.read(DONE);
        }
        let numbers = entries.iter().map(|entry| entry.number);
        let numbers = numbers.chain(done.iter().map(|done: &Done| done.number));
        let next = numbers.max().map(|number| number + 1);
        Self(Arc::new(Engine {
            inner: Mutex::new(Inner {
                count: 1,
                next: next.unwrap_or(0),
                begun: false,
                closed: false,
                entries,
                working: HashMap::new(),
                done: Arc::new(done),
                ended: Vec::new(),
            }),
            changed: Condvar::new(),
            origin,
            place,
            kept,
        }))
    }

    /// Goes on with what was left the last time, and from now on saves what is added.
    pub fn begin(&self) {
        self.0.lock().begun = true;
        self.0.start();
    }

    /// Saves `media` with at most `lines` if it is a video, unless that is being done.
    pub fn add(&self, media: &Media, saving: Saving, lines: u32) {
        self.0.change(|inner| {
            if inner.entries.iter().any(|it| it.is(media.id(), saving)) {
                return;
            }
            let since = SystemTime::now().duration_since(UNIX_EPOCH);
            inner.entries.push(Entry {
                number: inner.next,
                since: since.map_or(0, |since| since.as_millis() as u64),
                media: media.clone(),
                saving,
                lines,
            });
            inner.next += 1;
            self.0.write_down(inner);
        });
        self.0.start();
    }

    /// Doesn't save the one with this `id` after all, which leaves nothing of it behind.
    pub fn remove(&self, id: &str, saving: Saving) {
        self.0.change(|inner| {
            let Some(at) = inner.entries.iter().position(|it| it.is(id, saving)) else {
                return;
            };
            let entry = inner.entries.remove(at);
            match inner.working.get(&entry.number) {
                // Whoever works on it deletes its parts after that.
                Some(work) => work.stop.store(true, Relaxed),
                None => self.0.delete_parts(entry.number),
            }
            self.0.write_down(inner);
        });
    }

    /// Takes those that were saved and aren't to be `left` off the list. Their files stay.
    pub fn forget(&self, left: impl Fn(&Done) -> bool) {
        self.0.change(|inner| {
            Arc::make_mut(&mut inner.done).retain(left);
            self.0.write_down_done(inner);
        });
    }

    /// What there is now, without what ended.
    pub fn state(&self) -> State {
        self.0.lock().state()
    }

    /// Whether something is left to do, also once this is closed.
    pub fn is_busy(&self) -> bool {
        !self.0.lock().entries.is_empty()
    }

    /// Waits until there is something else than at `seen`, which is 0 at first. Each end is only given
    /// once. `None` once this is [closed](Self::close).
    pub fn state_after(&self, seen: u64) -> Option<(u64, State)> {
        let same = |inner: &mut Inner| inner.count == seen && !inner.closed;
        let inner = self.0.changed.wait_while(self.0.lock(), same);
        let mut inner = inner.unwrap_or_else(PoisonError::into_inner);
        let state = State {
            ended: std::mem::take(&mut inner.ended),
            ..inner.state()
        };
        (!inner.closed).then_some((inner.count, state))
    }

    /// Ends all work and the waiting of [`Self::state_after`]. What wasn't done is the next time. One of
    /// which everything has come is finished if that doesn't take long, as its parts are used up by that.
    pub fn close(&self) {
        self.0.change(|inner| {
            inner.closed = true;
            let all = inner.working.values().filter(|work| !work.is_whole());
            all.for_each(|work| work.stop.store(true, Relaxed));
        });
        let busy = |inner: &mut Inner| !inner.working.is_empty();
        let finishes = |work: &Arc<Work>| work.is_whole() && !work.stop.load(Relaxed);
        let finishing = |inner: &mut Inner| inner.working.values().any(finishes);
        let wait = |seconds, on: &dyn Fn(&mut Inner) -> bool| {
            let patience = Duration::from_secs(seconds);
            drop(
                self.0
                    .changed
                    .wait_timeout_while(self.0.lock(), patience, on),
            );
        };
        wait(2, &busy);
        // Together less than a window that opens waits for this
        wait(6, &finishing);
        if let Some(kept) = &self.0.kept {
            kept.store.flush();
        }
    }
}

impl Drop for Saver {
    fn drop(&mut self) {
        self.close();
    }
}

impl Entry {
    fn is(&self, id: &str, saving: Saving) -> bool {
        self.media.id() == id && self.saving == saving
    }
}

impl Work {
    /// Whether everything of it has come, and only the file is still being written.
    fn is_whole(&self) -> bool {
        self.percent.load(Relaxed) >= 100
    }
}

impl Inner {
    fn state(&self) -> State {
        State {
            running: self.running(),
            done: self.done.clone(),
            ended: Vec::new(),
        }
    }

    fn running(&self) -> Vec<Download> {
        let shown = |entry: &Entry| {
            let work = self.working.get(&entry.number);
            let percent = work.map_or(0, |work| work.percent.load(Relaxed));
            Download {
                media: entry.media.clone(),
                saving: entry.saving,
                progress: percent as f32 / 100.,
                lost: work.is_some_and(|work| work.lost.load(Relaxed)),
            }
        };
        self.entries.iter().map(shown).collect()
    }
}

impl Kept {
    fn parts(&self, number: u64) -> PathBuf {
        self.folder.join(number.to_string())
    }

    /// Deletes the parts that belong to none of `entries`, as after a crash.
    fn clear(&self, entries: &[Entry]) {
        for folder in fs::read_dir(&self.folder).into_iter().flatten().flatten() {
            let is_known = |entry: &Entry| *folder.file_name() == *entry.number.to_string();
            if folder.path().is_dir() && !entries.iter().any(is_known) {
                _ = fs::remove_dir_all(folder.path());
            }
        }
    }
}

impl Engine {
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn change<T>(&self, change: impl FnOnce(&mut Inner) -> T) -> T {
        let mut inner = self.lock();
        let answer = change(&mut inner);
        inner.count += 1;
        self.changed.notify_all();
        answer
    }

    fn write_down(&self, inner: &Inner) {
        if let Some(kept) = &self.kept {
            kept.store.write(WAITING, &inner.entries);
        }
    }

    fn write_down_done(&self, inner: &Inner) {
        if let Some(kept) = &self.kept {
            kept.store.write(DONE, &inner.done);
        }
    }

    fn delete_parts(&self, number: u64) {
        if let Some(kept) = &self.kept {
            _ = fs::remove_dir_all(kept.parts(number));
        }
    }

    /// Starts whatever can be started.
    fn start(self: &Arc<Self>) {
        let mut inner = self.lock();
        let Inner {
            entries, working, ..
        } = &mut *inner;
        let free = AT_ONCE.saturating_sub(working.len());
        let waiting = entries
            .iter()
            .filter(|it| !working.contains_key(&it.number));
        let next: Vec<Entry> = waiting.take(free).cloned().collect();
        if inner.closed || !inner.begun {
            return;
        }
        for entry in next {
            let work = Arc::new(Work::default());
            inner.working.insert(entry.number, work.clone());
            let engine = self.clone();
            thread::spawn(move || {
                let result = engine.save(&entry, &work);
                engine.end(entry, result);
            });
        }
    }

    /// Saves `entry`, however long the connection is gone for, and says what it is called and where
    /// it is.
    fn save(&self, entry: &Entry, work: &Work) -> Result<(String, PathBuf), Unsaved> {
        let (mut tries, mut refusals) = (0, 0);
        loop {
            let reason = match self.try_to_save(entry, work) {
                Err(Unsaved::Unreachable(reason)) => reason,
                Err(Unsaved::Refused(reason)) if refusals < WAITS.len() => {
                    refusals += 1;
                    reason
                }
                result => return result,
            };
            let wait = WAITS[tries.min(WAITS.len() - 1)];
            tries += 1;
            let id = entry.media.id();
            log::info!("trying to save {id} again in {wait} seconds: {reason}");
            work.lost.store(true, Relaxed);
            self.change(|_| ());
            for _ in 0..wait * 10 {
                if work.stop.load(Relaxed) {
                    return Err(Unsaved::Stopped);
                }
                // Tests don't have the time.
                thread::sleep(Duration::from_millis(if cfg!(test) { 1 } else { 100 }));
            }
        }
    }

    fn try_to_save(&self, entry: &Entry, work: &Work) -> Result<(String, PathBuf), Unsaved> {
        let other = |error: &dyn std::fmt::Display| Unsaved::Other(error.to_string());
        let wanted = wanted(&entry.media, entry.saving);
        let wanted = wanted.ok_or_else(|| other(&"nothing that can be saved"))?;
        let folder = (self.place)(entry.saving).ok_or_else(|| other(&"no folder for it"))?;
        let kept = self.kept.as_ref().map(|kept| kept.parts(entry.number));
        if let Some(kept) = &kept {
            fs::create_dir_all(kept).map_err(|error| other(&error))?;
        }
        let origin = self.origin.as_ref();
        let found = Found::new(origin, &wanted, entry.lines, &work.stop)?;
        let part = PartFile::new("").map_err(|error| other(&error))?;
        let progress = |progress: f32| {
            // Drawing every hundredth is enough.
            let percent = (progress * 100.) as u32;
            let was_lost = work.lost.swap(false, Relaxed);
            if work.percent.swap(percent, Relaxed) != percent || was_lost {
                self.change(|_| ());
            }
        };
        let kept = kept.as_deref();
        let path = found.save(origin, part.path(), kept, &folder, &work.stop, &progress)?;
        Ok((found.name(), path))
    }

    /// Notes how the work on `entry` ended.
    fn end(self: Arc<Self>, entry: Entry, result: Result<(String, PathBuf), Unsaved>) {
        self.change(|inner| {
            inner.working.remove(&entry.number);
            let at = inner
                .entries
                .iter()
                .position(|it| it.number == entry.number);
            if at.is_some() && result == Err(Unsaved::Stopped) {
                // The app is being closed.
                return;
            }
            if let Err(why) = &result {
                log::error!("couldn't save {}: {why:?}", entry.media.id());
            }
            self.delete_parts(entry.number);
            let result = result.map(|(name, path)| {
                Arc::make_mut(&mut inner.done).push(Done {
                    number: entry.number,
                    since: entry.since,
                    path,
                });
                self.write_down_done(inner);
                name
            });
            if let Some(at) = at {
                inner.entries.remove(at);
                self.write_down(inner);
            }
            // It can be too late to cancel one.
            if at.is_some() || result.is_ok() {
                inner.ended.push(Ended {
                    media: entry.media,
                    saving: entry.saving,
                    result,
                });
            }
        });
        self.start();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sample;
    use some_core::{
        Error,
        music::{Song, names},
        read_tags,
        youtube::Stream,
    };
    use std::{path::Path, sync::LazyLock, time::Instant};

    /// A folder of its own, which is gone with it.
    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let name = format!("some-saver-{name}-{}", std::process::id());
            Self(std::env::temp_dir().join(name))
        }

        fn files(&self) -> Vec<String> {
            let files = fs::read_dir(&self.0).into_iter().flatten().flatten();
            let mut names: Vec<String> = files
                .map(|file| file.file_name().to_string_lossy().into_owned())
                .collect();
            names.sort();
            names
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            _ = fs::remove_dir_all(&self.0);
        }
    }

    /// Made-up content that comes in two parts, of which the second waits until it is `open`.
    struct Halting {
        content: Arc<dyn Origin>,
        open: AtomicBool,
        /// How many first parts were fetched
        fetched: AtomicU32,
        /// How many times there is no connection
        offline: AtomicU32,
        /// How many times YouTube refuses after that
        refusals: AtomicU32,
    }

    impl Halting {
        fn new(open: bool, offline: u32) -> Arc<Self> {
            Arc::new(Self {
                content: sample::services().source,
                open: open.into(),
                fetched: AtomicU32::new(0),
                offline: offline.into(),
                refusals: offline.into(),
            })
        }
    }

    impl Origin for Halting {
        fn song(&self, id: &str) -> some_core::Result<Song> {
            self.content.song(id)
        }

        fn video_of(&self, id: &str) -> some_core::Result<Option<String>> {
            self.content.video_of(id)
        }

        fn stream(&self, id: &str) -> some_core::Result<Stream> {
            self.content.stream(id)
        }

        fn save(
            &self,
            stream: &Stream,
            saving: Saving,
            path: &Path,
            kept: Option<&Path>,
            stop: &AtomicBool,
            progress: &dyn Fn(f32),
        ) -> some_core::Result<()> {
            let one_less = |left: u32| left.checked_sub(1);
            if self.offline.try_update(Relaxed, Relaxed, one_less).is_ok() {
                return Err(Error::Network("made up".into()));
            }
            if self.refusals.try_update(Relaxed, Relaxed, one_less).is_ok() {
                return Err(Error::Refused("made up".into()));
            }
            let first = kept.map(|kept| kept.join("first"));
            if !first.as_ref().is_some_and(|first| first.exists()) {
                self.fetched.fetch_add(1, Relaxed);
                first
                    .map(|first| fs::write(first, "half of it"))
                    .transpose()?;
            }
            progress(0.5);
            while !self.open.load(Relaxed) {
                if stop.load(Relaxed) {
                    return Err(Error::Stopped);
                }
                thread::sleep(Duration::from_millis(5));
            }
            self.content
                .save(stream, saving, path, kept, stop, progress)
        }

        fn file(&self, url: &str) -> some_core::Result<Vec<u8>> {
            self.content.file(url)
        }
    }

    /// Waits until `saver` is as wanted, and says what has ended until then.
    fn wait(saver: &Saver, is_so: impl Fn(&[Download]) -> bool) -> Vec<Ended> {
        let (mut seen, mut ended) = (0, Vec::new());
        let since = Instant::now();
        loop {
            let (count, state) = saver.state_after(seen).expect("it is open");
            seen = count;
            ended.extend(state.ended);
            if is_so(&state.running) {
                return ended;
            }
            assert!(
                since.elapsed() < Duration::from_secs(30),
                "it takes too long"
            );
        }
    }

    fn half(running: &[Download]) -> usize {
        running.iter().filter(|it| it.progress == 0.5).count()
    }

    fn own(folder: &Folder) -> Option<(PathBuf, Arc<File>)> {
        fs::create_dir_all(&folder.0).unwrap();
        let lock = File::create(folder.0.join("lock")).unwrap();
        Some((folder.0.join("youtube"), Arc::new(lock)))
    }

    #[test]
    fn some_are_saved_at_once_and_the_others_wait() {
        static SAVED: LazyLock<Folder> = LazyLock::new(|| Folder::new("saved"));
        let origin = Halting::new(false, 0);
        let saver = Saver::new(origin.clone(), |_| Some(SAVED.0.clone()), None);
        let songs = sample::songs(6);
        songs
            .iter()
            .for_each(|song| saver.add(song, Saving::Sound, 0));
        assert_eq!(origin.fetched.load(Relaxed), 0, "nobody said to begin");
        saver.begin();
        wait(&saver, |running| half(running) == AT_ONCE);
        assert_eq!(saver.state().running.len(), 6);
        // One that waits, and one that is worked on, whose turn another one gets
        saver.remove(songs[5].id(), Saving::Sound);
        saver.remove(songs[0].id(), Saving::Sound);
        wait(&saver, |running| half(running) == AT_ONCE);
        assert_eq!(saver.state().running.len(), 4);
        origin.open.store(true, Relaxed);
        let ended = wait(&saver, |running| running.is_empty());
        assert_eq!(ended.len(), 4);
        assert!(ended.iter().all(|it| it.result.is_ok()));
        assert_eq!(SAVED.files().len(), 4);
        _ = fs::remove_dir_all(&SAVED.0);
    }

    #[test]
    fn what_wasnt_done_goes_on_where_it_was() {
        static SAVED: LazyLock<Folder> = LazyLock::new(|| Folder::new("resumed"));
        let folder = Folder::new("kept");
        let youtube = Folder(folder.0.join("youtube"));
        let place = |_| Some(SAVED.0.clone());
        let videos = sample::videos(2);

        let origin = Halting::new(false, 0);
        let saver = Saver::new(origin.clone(), place, own(&folder));
        saver.begin();
        saver.add(&videos[0], Saving::Video, 720);
        saver.add(&videos[1], Saving::Video, 1080);
        wait(&saver, |running| half(running) == 2);
        saver.close();
        assert!(saver.is_busy() && saver.state_after(0).is_none());
        assert!(SAVED.files().is_empty());
        drop(saver);

        // Of a crash
        fs::create_dir_all(youtube.0.join("7")).unwrap();
        let saver = Saver::new(origin.clone(), place, own(&folder));
        assert_eq!(youtube.files(), ["0", "1", "waiting.json"]);
        let running = saver.state().running;
        assert_eq!(running.len(), 2);
        assert_eq!(running[0].media, videos[0]);
        saver.begin();
        wait(&saver, |running| half(running) == 2);
        saver.remove(videos[1].id(), Saving::Video);
        origin.open.store(true, Relaxed);
        assert_eq!(wait(&saver, |running| running.is_empty()).len(), 1);
        saver.close();
        assert_eq!(origin.fetched.load(Relaxed), 2, "the parts were there");
        assert!(!saver.is_busy());
        assert_eq!(youtube.files(), ["done.json", "waiting.json"]);
        assert_eq!(SAVED.files(), ["Example video title.mp4"]);
        drop(saver);

        let saver = Saver::new(origin.clone(), place, own(&folder));
        assert!(!saver.is_busy());
        let done = saver.state().done;
        assert_eq!(done.len(), 1);
        assert_eq!(done[0].path, SAVED.0.join("Example video title.mp4"));
        // Its number isn't given to another one.
        saver.add(&videos[0], Saving::Video, 720);
        saver.forget(|it| *it != done[0]);
        saver.close();
        let again = Saver::new(origin, place, own(&folder));
        assert!(again.is_busy() && again.state().done.is_empty());
        assert!(SAVED.files().len() == 1, "the file stays");
        _ = fs::remove_dir_all(&SAVED.0);
    }

    #[test]
    fn what_has_come_is_finished_before_it_closes() {
        static SAVED: LazyLock<Folder> = LazyLock::new(|| Folder::new("whole"));
        let origin = Halting::new(false, 0);
        let saver = Saver::new(origin.clone(), |_| Some(SAVED.0.clone()), None);
        saver.begin();
        saver.add(&sample::songs(1)[0], Saving::Sound, 0);
        wait(&saver, |running| half(running) == 1);
        let work = saver.0.lock().working.values().next().unwrap().clone();
        work.percent.store(100, Relaxed);
        thread::scope(|threads| {
            threads.spawn(|| {
                thread::sleep(Duration::from_millis(100));
                origin.open.store(true, Relaxed);
            });
            saver.close();
        });
        assert!(!saver.is_busy());
        assert_eq!(saver.state().done.len(), 1);
        assert_eq!(SAVED.files().len(), 1);
        _ = fs::remove_dir_all(&SAVED.0);
    }

    #[test]
    fn a_lost_connection_or_a_refusal_is_waited_for() {
        static SAVED: LazyLock<Folder> = LazyLock::new(|| Folder::new("offline"));
        let saver = Saver::new(Halting::new(true, 1), |_| Some(SAVED.0.clone()), None);
        saver.begin();
        saver.add(&sample::songs(1)[0], Saving::Sound, 0);
        wait(&saver, |running| running.iter().any(|it| it.lost));
        let ended = wait(&saver, |running| running.is_empty());
        assert!(ended[0].result.is_ok());
        _ = fs::remove_dir_all(&SAVED.0);
    }

    fn save_in(folder: &Folder, wanted: &Wanted) -> Result<String, Unsaved> {
        let source = sample::services().source;
        let stop = AtomicBool::new(false);
        let found = Found::new(source.as_ref(), wanted, 1080, &stop)?;
        let part = PartFile::new("").unwrap();
        found.save(
            source.as_ref(),
            part.path(),
            None,
            &folder.0,
            &stop,
            &|_| {},
        )?;
        Ok(found.name())
    }

    #[test]
    fn a_song_is_saved_under_its_artist_and_in_its_album() {
        let folder = Folder::new("song");
        let song = sample::a_song(1);
        let name = format!("{} - {}", names(&song.artists), song.title);
        assert_eq!(
            save_in(&folder, &Wanted::Song(song.clone())),
            Ok(name.clone())
        );
        assert_eq!(folder.files(), [format!("{name}.m4a")]);
        let tags = read_tags(&folder.0.join(&folder.files()[0])).unwrap();
        assert_eq!(tags.title, Some(song.title.clone()));
        assert_eq!(tags.artist, Some(names(&song.artists)));
        assert_eq!(tags.album.as_deref(), Some("Example album"));

        // Nobody knows its album.
        let gone = Song {
            id: "gone-1".into(),
            title: "A single".into(),
            ..song
        };
        save_in(&folder, &Wanted::Song(gone)).unwrap();
        let file = format!("{} - A single.m4a", tags.artist.unwrap());
        let tags = read_tags(&folder.0.join(file)).unwrap();
        assert_eq!(tags.album.as_deref(), Some("A single"));
    }

    #[test]
    fn a_video_is_saved_under_its_title() {
        let folder = Folder::new("video");
        let saved = save_in(&folder, &Wanted::Video("video-1".into()));
        assert_eq!(saved.as_deref(), Ok("Example video title"));
        let saved = save_in(&folder, &Wanted::VideoOf("song-2".into()));
        assert!(saved.is_ok());
        let files = ["Example video title (2).mp4", "Example video title.mp4"];
        assert_eq!(folder.files(), files);
    }

    #[test]
    fn what_cant_be_saved_leaves_nothing() {
        let folder = Folder::new("nothing");
        let fails = |wanted| save_in(&folder, &wanted).unwrap_err();
        assert_eq!(fails(Wanted::SoundOf("gone-1".into())), Unsaved::NoSong);
        assert_eq!(fails(Wanted::VideoOf("song-1".into())), Unsaved::NoVideo);
        assert_eq!(fails(Wanted::Video("stream-1".into())), Unsaved::Live);
        assert!(folder.files().is_empty());

        let part = PartFile::new("").unwrap();
        fs::write(part.path(), "half of it").unwrap();
        let path = part.path().to_owned();
        drop(part);
        assert!(!path.exists());
    }
}
