//! Downloads the files that links lead to, whatever they are, so that a lost connection or a closed app
//! costs nothing of what has come.
//!
//! An app has one [`Downloader`]. What is going on is one [`State`], which it waits for and draws, as
//! with [`Nearby`](crate::nearby::Nearby).

mod dash;
mod entry;
mod file;
mod join;
mod lists;
mod names;
mod stream;
mod web;
mod work;

use std::{
    collections::{BTreeMap, HashMap},
    fs, io,
    path::{Path, PathBuf},
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError},
    thread,
    time::Duration,
};

use serde::{Deserialize, Serialize};
use url::Url;

use crate::Saving;
use entry::Entry;
pub use names::links;
pub use stream::{Choice, Quality, Video};
pub use web::{Asked, Cookies};
use work::{End, Job, Work};

/// How many are downloaded at a time. The others wait.
const AT_ONCE: usize = 3;
/// How often what has come is shown
const PACE: Duration = Duration::from_millis(250);

/// What a link leads to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    File,
    /// A video in parts, by the lists of HLS or DASH
    Stream,
}

/// What was picked of a video before the app looked at it, as in the browser.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Pick {
    /// The [lines](Quality::lines) of its quality, or 0 for the best one
    #[serde(default)]
    pub lines: u32,
    /// What its sound is called, if there is more than one
    #[serde(default)]
    pub sound: Option<String>,
}

/// Something to download, as the browser extension says it.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Wish {
    /// A UUID, for who wants to [remove](Downloader::remove) it later
    #[serde(default)]
    pub id: Option<String>,
    pub url: String,
    /// What to call it, without an ending
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub size: Option<u64>,
    #[serde(flatten)]
    pub asked: Asked,
    /// If it is known. Otherwise it is looked at first.
    #[serde(default)]
    pub kind: Option<Kind>,
    /// The page it was found on
    #[serde(default)]
    pub page: Option<String>,
    /// The list of a video, as the page got it. Some servers give it out only once.
    #[serde(default)]
    pub list: Option<String>,
    /// The lists that one names, by their addresses, if only the page can open those
    #[serde(default)]
    pub lists: BTreeMap<String, String>,
    /// What to download of a video. Otherwise that is [chosen](Downloader::choose) once it was looked at.
    #[serde(default)]
    pub pick: Option<Pick>,
}

/// Why something isn't downloaded.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Failure {
    /// The link leads to a page, not to a file.
    Page,
    /// Only the browser may play it.
    Protected,
    /// It has no end yet.
    Live,
    /// It is a video that comes in a way we don't know.
    Unsupported,
    /// The server doesn't give it out, or not anymore. Its link may have run out.
    Refused,
    /// The server can't be reached.
    Unreachable,
    /// What came isn't what it should be.
    Unreadable,
    /// There is no room left for it.
    Full,
    /// Nothing can be written where it goes.
    Unwritable,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Stage {
    /// Finding out what the link leads to
    Looking,
    /// Until it is [chosen](Downloader::choose) what of the video to download
    Choosing,
    /// Until others are done
    Waiting,
    Running,
    /// The connection was lost, and is tried again and again.
    Reconnecting,
    /// Everything has come, and becomes one file.
    Joining,
    Paused,
    Failed(Failure),
    /// It is there now.
    Done(PathBuf),
}

impl Stage {
    /// Whether something is being done, or will be without anybody asking for it.
    pub fn is_active(&self) -> bool {
        !matches!(
            self,
            Self::Choosing | Self::Paused | Self::Failed(_) | Self::Done(_)
        )
    }
}

/// A download as it is shown.
#[derive(Clone, Debug, PartialEq)]
pub struct Download {
    pub id: String,
    /// When it was wished for, in milliseconds since 1970
    pub since: u64,
    /// The name of its file, as far as it is known
    pub name: String,
    pub stage: Stage,
    /// In bytes, if it is known
    pub size: Option<u64>,
    /// Whether that is only about right, and changes with what comes, as of a video in parts
    pub guessed: bool,
    /// How many of them have come
    pub got: u64,
    /// In bytes a second, or 0 while nobody knows
    pub speed: u64,
    /// Whether it goes on where it was after a pause. Not every server can do that.
    pub resumes: bool,
    /// What there is to choose from
    pub video: Option<Video>,
}

impl Download {
    /// How far it has come, from 0 to 1, if that can be told.
    pub fn progress(&self) -> Option<f32> {
        let size = self.size.filter(|size| *size > 0)?;
        Some((self.got as f64 / size as f64).min(1.) as f32)
    }

    /// The seconds until it is there, if that can be told.
    pub fn seconds_left(&self) -> Option<u64> {
        let left = self.size?.saturating_sub(self.got);
        (self.stage == Stage::Running && self.speed > 0).then(|| left.div_ceil(self.speed))
    }
}

/// Everything there is to show, the newest first.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    pub downloads: Vec<Download>,
}

/// Where the files go, which differs from app to app.
pub trait Home: Send + Sync {
    /// The folder where files are put together. Best on the drive they go to in the end.
    fn parts(&self) -> PathBuf;

    /// Moves the whole file `part` to where the user finds it, called `name` or something like it, and
    /// says where that is. It is a video or a song if it was `made` here.
    fn place(&self, part: &Path, name: &str, made: Option<Saving>) -> io::Result<PathBuf>;
}

struct Inner {
    /// How many times something has changed
    count: u64,
    closed: bool,
    /// The oldest first
    entries: Vec<Entry>,
    /// What is being done for some of them, which goes on for a moment after they were stopped
    working: HashMap<String, Arc<Work>>,
    /// Whether [`Engine::keep_time`] runs
    timed: bool,
}

pub(crate) struct Engine {
    inner: Mutex<Inner>,
    changed: Condvar,
    /// Where it is written down what there is to download
    folder: PathBuf,
    home: Box<dyn Home>,
}

/// The downloads of an app.
pub struct Downloader(Arc<Engine>);

impl Downloader {
    /// Those that were kept in `folder`, of which the ones go on that did so before.
    pub fn new(folder: impl Into<PathBuf>, home: impl Home + 'static) -> Self {
        let folder = folder.into();
        let engine = Arc::new(Engine {
            inner: Mutex::new(Inner {
                count: 0,
                closed: false,
                entries: entry::kept(&folder),
                working: HashMap::new(),
                timed: false,
            }),
            changed: Condvar::new(),
            folder,
            home: Box::new(home),
        });
        engine.clone().start();
        Self(engine)
    }

    /// What there is to show now, and a number for [`Self::state_after`].
    pub fn state(&self) -> (u64, State) {
        self.0.lock().state()
    }

    /// Waits until there is something else to show than at `seen`. `None` once this is
    /// [closed](Self::close).
    pub fn state_after(&self, seen: u64) -> Option<(u64, State)> {
        let same = |inner: &mut Inner| inner.count == seen && !inner.closed;
        let inner = self.0.changed.wait_while(self.0.lock(), same);
        let inner = inner.unwrap_or_else(PoisonError::into_inner);
        (!inner.closed).then(|| inner.state())
    }

    /// Downloads what is wished for and says which download that is, or `None` if it has no address. A
    /// download that had stopped goes on with the new address if it is the same file.
    pub fn add(&self, wish: Wish) -> Option<String> {
        let url = Url::parse(wish.url.trim()).ok()?;
        // What a page has made itself is only there with what it says.
        let is_made = url.scheme() == "blob" && wish.list.is_some();
        let is_there = matches!(url.scheme(), "http" | "https") && url.host_str().is_some();
        if !is_made && !is_there {
            return None;
        }
        let id = self.0.change(|inner| {
            if let Some(known) = inner.entries.iter_mut().find(|it| it.is(&url, &wish)) {
                if !known.stage.is_active() {
                    known.renew(url, &wish);
                }
                return known.id.clone();
            }
            let entry = Entry::new(url, wish);
            let id = entry.id.clone();
            inner.entries.push(entry);
            id
        });
        self.0.keep(&id);
        self.0.clone().start();
        Some(id)
    }

    /// Downloads what was chosen of the video that the download `id` is.
    pub fn choose(&self, id: &str, choice: Choice) {
        self.0.change_entry(id, |entry| {
            if entry.stage == Stage::Choosing {
                let ending = match choice.saving {
                    Saving::Video => "mp4",
                    Saving::Sound => "m4a",
                };
                entry.name = names::whole(&choice.name, ending);
                entry.choice = Some(choice);
                entry.stage = Stage::Waiting;
            }
        });
        self.0.keep(id);
        self.0.clone().start();
    }

    /// Stops the download `id` until it is [resumed](Self::resume).
    pub fn pause(&self, id: &str) {
        self.0.change(|inner| {
            let entry = inner.entries.iter_mut().find(|entry| entry.id == id);
            if let Some(entry) = entry.filter(|entry| entry.stage.is_active()) {
                entry.stage = Stage::Paused;
                inner.working.get(id).inspect(|work| work.stop());
            }
        });
        self.0.keep(id);
        self.0.clone().start();
    }

    /// Goes on with the download `id`, which was paused or has failed.
    pub fn resume(&self, id: &str) {
        self.0.change(|inner| {
            let entry = inner.entries.iter_mut().find(|entry| entry.id == id);
            if let Some(entry) =
                entry.filter(|it| matches!(it.stage, Stage::Paused | Stage::Failed(_)))
            {
                entry.stage = entry.next();
            }
        });
        self.0.keep(id);
        self.0.clone().start();
    }

    /// Leaves the download `id` out of the state. What has come of it is deleted, unless all of it was
    /// there.
    pub fn remove(&self, id: &str) {
        let left = self.0.change(|inner| {
            let at = inner.entries.iter().position(|entry| entry.id == id)?;
            let entry = inner.entries.remove(at);
            // Whoever works on it still has its files open, and deletes them after that.
            match inner.working.get(id) {
                Some(work) => {
                    work.stop();
                    None
                }
                None => Some(entry),
            }
        });
        if let Some(entry) = left {
            entry.delete_parts();
        }
        _ = fs::remove_file(entry::place(&self.0.folder, id));
        self.0.clone().start();
    }

    /// Ends all work and the waiting of [`Self::state_after`]. What was going on does so again the next
    /// time.
    pub fn close(&self) {
        self.0.change(|inner| {
            inner.closed = true;
            inner.working.values().for_each(|work| work.stop());
        });
        // What has come since it was last written down would be asked for again.
        let patience = Duration::from_secs(2);
        let busy = |inner: &mut Inner| !inner.working.is_empty();
        drop(
            self.0
                .changed
                .wait_timeout_while(self.0.lock(), patience, busy),
        );
    }
}

impl Drop for Downloader {
    fn drop(&mut self) {
        self.close();
    }
}

impl Inner {
    fn state(&self) -> (u64, State) {
        let shown = |entry: &Entry| entry.shown(self.working.get(&entry.id).map(|it| &**it));
        let downloads = self.entries.iter().rev().map(shown).collect();
        (self.count, State { downloads })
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

    /// Changes the download `id`, if it wasn't removed.
    fn change_entry<T>(&self, id: &str, change: impl FnOnce(&mut Entry) -> T) -> Option<T> {
        self.change(|inner| {
            let entry = inner.entries.iter_mut().find(|entry| entry.id == id);
            entry.map(change)
        })
    }

    /// Writes down what is known of the download `id`.
    fn keep(&self, id: &str) {
        // Under the lock, so that nothing older is written after it
        let inner = self.lock();
        if let Some(entry) = inner.entries.iter().find(|entry| entry.id == id)
            && let Err(error) = entry.keep(&self.folder)
        {
            log::warn!("couldn't write down a download: {error}");
        }
    }

    /// Starts whatever can be started.
    fn start(self: Arc<Self>) {
        let mut started = Vec::new();
        self.change(|inner| {
            if inner.closed {
                return;
            }
            let running = |entry: &Entry| {
                matches!(
                    entry.stage,
                    Stage::Running | Stage::Reconnecting | Stage::Joining
                )
            };
            let mut free =
                AT_ONCE.saturating_sub(inner.entries.iter().filter(|it| running(it)).count());
            for entry in &mut inner.entries {
                // One that was just stopped may still be at it.
                if inner.working.contains_key(&entry.id) {
                    continue;
                }
                match entry.stage {
                    Stage::Looking => {}
                    Stage::Waiting if free > 0 => {
                        free -= 1;
                        entry.stage = Stage::Running;
                    }
                    _ => continue,
                }
                let part = || self.home.parts().join(format!("{}.part", entry.id));
                entry.part.get_or_insert_with(part);
                let work = Arc::new(Work::new(entry.got()));
                inner.working.insert(entry.id.clone(), work.clone());
                started.push(Job::new(self.clone(), entry.clone(), work));
            }
            if !started.is_empty() && !inner.timed {
                inner.timed = true;
                let engine = self.clone();
                thread::spawn(move || engine.keep_time());
            }
        });
        for job in started {
            let engine = self.clone();
            thread::spawn(move || {
                let end = job.run();
                engine.end(&job, end);
            });
        }
    }

    /// Notes how the work on a download ended.
    fn end(self: Arc<Self>, job: &Job, end: End) {
        let id = &job.entry.id;
        let left = self.change(|inner| {
            inner.working.remove(id);
            let closed = inner.closed;
            let Some(entry) = inner.entries.iter_mut().find(|entry| entry.id == *id) else {
                return true;
            };
            // Whoever stopped it has said already how it goes on.
            if entry.stage.is_active() && !job.work.is_stopped() {
                entry.stage = match end {
                    End::Found => entry.next(),
                    End::Stopped => Stage::Paused,
                    End::Failed(failure) => Stage::Failed(failure),
                    End::Placed(path) => entry.settle(path),
                };
            } else if let End::Placed(path) = end {
                // It was too late to stop it.
                entry.stage = entry.settle(path);
            } else if closed && entry.stage != Stage::Looking {
                entry.stage = Stage::Waiting;
            }
            false
        });
        if left {
            job.entry.delete_parts();
        }
        self.keep(id);
        self.start();
    }

    /// Measures how fast everything is, and has it shown, as long as something goes on.
    fn keep_time(&self) {
        loop {
            thread::sleep(PACE);
            let goes_on = self.change(|inner| {
                for (id, work) in &inner.working {
                    let entry = inner.entries.iter_mut().find(|entry| entry.id == *id);
                    let Some(entry) = entry else { continue };
                    work.measure(PACE);
                    if matches!(entry.stage, Stage::Running | Stage::Reconnecting) {
                        entry.stage = if work.is_troubled() {
                            Stage::Reconnecting
                        } else {
                            Stage::Running
                        };
                    }
                }
                inner.timed = !inner.working.is_empty();
                inner.timed
            });
            if !goes_on {
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests;
