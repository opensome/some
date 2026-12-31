//! Downloading while no window is open. The app then runs once more without one, started by the browser's
//! extension or by the window that is being closed, and ends when there is nothing left to do. What it
//! downloads is written down on the disk, from where a window that opens goes on with it.

use std::{
    collections::HashMap,
    env,
    ffi::OsString,
    io, mem,
    sync::mpsc::{RecvTimeoutError, Sender, channel},
    thread,
    time::{Duration, Instant},
};

use async_channel::Receiver;
use some_core::{
    Saving, Store,
    downloader::{Downloader, Stage, State},
};
use windows::{
    Win32::{
        Foundation::CloseHandle,
        System::Threading::{OpenMutexW, SYNCHRONIZATION_SYNCHRONIZE},
        UI::WindowsAndMessaging::{GetSystemMetrics, SM_SHUTTINGDOWN},
    },
    core::HSTRING,
};

use crate::{
    computer, downloader, downloads, handed, host,
    language::{self, texts},
    media::Media,
    notices::{self, Kind, Notice},
    saver::{self, Saver},
    screens::downloader::reason,
    settings::Settings,
    source,
};

/// What the app is started with to download without a window.
pub const BACKGROUND: &str = "--background";

/// What the installer calls itself while it runs, as in `some.iss`.
const INSTALLER: &str = "SomeSetup";

/// What happens this soon after each other is said together.
const TOGETHER: Duration = Duration::from_secs(1);
/// How long it stays with nothing to do: whoever started it still has to say what for.
const CALM: Duration = Duration::from_secs(5);
const TICK: Duration = Duration::from_millis(200);

/// The pipe of the Some without a window, beside the one of the window.
pub fn pipe() -> String {
    format!("{} background", handed::pipe())
}

/// Starts it, unless it would be in the way.
pub fn start() -> io::Result<()> {
    if is_unwanted() {
        return Err(io::Error::other("an installer or Windows is closing it"));
    }
    computer::start(&env::current_exe()?, &[BACKGROUND])
}

/// Goes on with the downloads of the window that was closed, after what it was `told` last.
pub fn take_over(
    downloader: Option<&Downloader>,
    saver: Option<&Saver>,
    told: &Receiver<Vec<OsString>>,
    store: &Store,
) {
    let last = handed::rest(&handed::pipe(), told);
    saver.inspect(|saver| saver.close());
    let Some(downloader) = downloader else {
        return;
    };
    for given in last {
        host::answer(&given, downloader, Settings::new(store).download_quality);
    }
    downloader.close();
    if (is_busy(&downloader.state().1) || saver.is_some_and(Saver::is_busy))
        && let Err(error) = start()
    {
        log::warn!("the downloads wait until the app is opened: {error}");
    }
}

/// Whether nothing is to run in the background: the installer can't replace a program that is open.
fn is_unwanted() -> bool {
    // SAFETY: the name outlives the call, and the handle is closed right away.
    unsafe {
        let installer = OpenMutexW(
            SYNCHRONIZATION_SYNCHRONIZE,
            false,
            &HSTRING::from(INSTALLER),
        );
        let is_there = installer.map(|it| CloseHandle(it)).is_ok();
        is_there || GetSystemMetrics(SM_SHUTTINGDOWN) != 0
    }
}

/// Has the Some without a window end, if there is one. It lets go of the downloads soon after.
pub fn dismiss() {
    match handed::hand(&pipe(), &[handed::LEAVE.into()]) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => {
            log::warn!("couldn't end the Some in the background: {error}");
        }
        _ => {}
    }
}

/// Whether anything of `state` goes on by itself.
pub fn is_busy(state: &State) -> bool {
    state.downloads.iter().any(|it| it.stage.is_active())
}

/// Waits until nobody has the downloads, or for as long as that can take.
pub fn wait() {
    drop(downloader::open_soon());
}

enum News {
    Told(Vec<OsString>),
    /// Nobody can hand anything over any more
    Deaf,
    Now(State),
    /// How the songs and videos of YouTube are
    Saves(saver::State),
}

/// Downloads until all is done, or a window opens.
pub fn run() {
    if is_unwanted() {
        return;
    }
    let pipe = pipe();
    // Another one is at it already.
    let Some(told) = handed::hear(&pipe) else {
        return;
    };
    let window = handed::pipe();
    let mut early = Vec::new();
    // It asks this one to leave once it is there, or was there before.
    let mut leaves = handed::is_there(&window);
    let downloader = match leaves {
        true => {
            early = handed::rest(&pipe, &told);
            None
        }
        // The window that was closed may still be letting go of them.
        false => downloader::open(|| {
            while let Ok(given) = told.try_recv() {
                match handed::is_to_leave(&given) {
                    true => leaves = true,
                    false => early.push(given),
                }
            }
            !leaves
        }),
    };
    let Some((downloader, own)) = downloader else {
        for given in early {
            if let Err(error) = handed::hand(&window, &given) {
                log::error!("couldn't pass on what the browser asked for: {error}");
            }
        }
        return;
    };
    let store = dirs::data_dir().map(|folder| Store::new(folder.join("Some")));
    let settings = Settings::new(&store.unwrap_or_default());
    language::speak(settings.language);
    if let Err(error) = notices::introduce() {
        log::warn!("Windows doesn't know who sends the notifications: {error}");
    }
    log::info!("downloading without a window");
    for given in early {
        host::answer(&given, &downloader, settings.download_quality);
    }
    let saver = downloader::saver(source::online(), Some(own));
    let both = (&downloader, &saver);
    follow(&pipe, &window, told, both, settings.download_quality);
    downloader.close();
    saver.close();
    // A window shows it from here, or there is nothing.
    notices::hide(Kind::Going);
    log::info!("done without a window");
}

/// Does what is `told`, and says how the downloads are, for as long as this one is needed.
fn follow(
    pipe: &str,
    window: &str,
    told: Receiver<Vec<OsString>>,
    (downloader, saver): (&Downloader, &Saver),
    quality: u32,
) {
    let (tell, news) = channel();
    thread::scope(|threads| {
        listen(told, tell.clone());
        let mut now = downloader.state();
        let mut state = now.1.clone();
        let mut saves = saver.state();
        let mut report = Report::new(&items(&state, &saves));
        let mut busy = is_busy(&state) || !saves.running.is_empty();
        let mut awake = false;
        threads.spawn({
            let tell = tell.clone();
            move || {
                while let Some(next) = downloader.state_after(now.0) {
                    now = next;
                    if tell.send(News::Now(now.1.clone())).is_err() {
                        return;
                    }
                }
            }
        });
        saver.begin();
        threads.spawn({
            let tell = tell.clone();
            move || {
                let mut seen = 0;
                while let Some((count, state)) = saver.state_after(seen) {
                    seen = count;
                    if tell.send(News::Saves(state)).is_err() {
                        return;
                    }
                }
            }
        });
        let mut quiet = Instant::now();
        // Whether it is this one that wants to end
        let mut tired = false;
        loop {
            let mut changed = false;
            match news.recv_timeout(TICK) {
                Ok(News::Told(given)) => {
                    host::answer(&given, downloader, quality);
                    quiet = Instant::now();
                }
                Ok(News::Now(new)) => {
                    state = new;
                    changed = true;
                }
                Ok(News::Saves(new)) => {
                    saves = new;
                    changed = true;
                }
                // Something may have come in the last moment.
                Ok(News::Deaf) if tired && is_busy(&downloader.state().1) => {
                    match handed::hear(pipe) {
                        Some(told) if !handed::is_there(window) => listen(told, tell.clone()),
                        _ => break,
                    }
                    tired = false;
                    quiet = Instant::now();
                }
                Ok(News::Deaf) | Err(RecvTimeoutError::Disconnected) => break,
                Err(RecvTimeoutError::Timeout) => {}
            }
            if changed {
                report.look(&items(&state, &saves), Instant::now());
                // Each end is only said once.
                saves.ended.clear();
                if report.is_stale() {
                    notices::hide(Kind::Going);
                }
                busy = is_busy(&state) || !saves.running.is_empty();
            }
            // Windows only heeds it from a thread that stays.
            if awake != busy {
                awake = busy;
                computer::keep_awake(awake);
            }
            report.due(Instant::now()).iter().for_each(notices::show);
            if busy || report.since.is_some() {
                quiet = Instant::now();
            } else if !tired && quiet.elapsed() > CALM {
                tired = true;
                dismiss();
            }
        }
        // What was about to begin is seen in the window.
        report.begun.clear();
        report.say().iter().for_each(notices::show);
        // It ends the threads, too.
        downloader.close();
        saver.close();
    });
}

/// Passes on what is `told`, until nothing more can be.
fn listen(told: Receiver<Vec<OsString>>, tell: Sender<News>) {
    thread::spawn(move || {
        while let Ok(given) = told.recv_blocking() {
            if tell.send(News::Told(given)).is_err() {
                return;
            }
        }
        _ = tell.send(News::Deaf);
    });
}

/// A download of any kind, as far as the user is told of it.
struct Item {
    id: String,
    name: String,
    how: How,
}

#[derive(Clone)]
enum How {
    /// It goes on, but what it is called isn't known yet.
    Looking,
    Going,
    Done,
    /// With why, if there is more to say than that
    Failed(Option<&'static str>),
    Resting,
}

/// All of `state` and `saves`.
fn items(state: &State, saves: &saver::State) -> Vec<Item> {
    let linked = state.downloads.iter().map(|download| Item {
        id: download.id.clone(),
        name: download.name.clone(),
        how: match &download.stage {
            Stage::Looking => How::Looking,
            Stage::Done(_) => How::Done,
            Stage::Failed(failure) => How::Failed(Some(reason(*failure))),
            stage if stage.is_active() => How::Going,
            _ => How::Resting,
        },
    });
    let id = |media: &Media, saving: Saving| format!("{saving:?} {}", media.id());
    let running = saves.running.iter().map(|download| Item {
        id: id(&download.media, download.saving),
        name: download.media.title().into(),
        how: How::Going,
    });
    let ended = saves.ended.iter().map(|ended| Item {
        id: id(&ended.media, ended.saving),
        name: match &ended.result {
            Ok(name) => name.clone(),
            Err(_) => ended.media.title().into(),
        },
        how: match &ended.result {
            Ok(_) => How::Done,
            Err(why) => How::Failed(downloads::reason(why)),
        },
    });
    linked.chain(running).chain(ended).collect()
}

/// What the user is told of the downloads: that some began, and how they ended. The ends are gathered,
/// as each notification takes the place of the one before it.
#[derive(Default)]
struct Report {
    /// Those that go on, and whether that was said
    going: HashMap<String, bool>,
    /// Those that are to be said, with their names
    begun: Vec<(String, String)>,
    /// Whether they were begun before this one was started
    kept: bool,
    done: Vec<String>,
    failed: Vec<(String, Option<&'static str>)>,
    /// Which of the ends has something new
    ended: Vec<Kind>,
    /// Those that the notification on screen says are going on
    shown: Vec<String>,
    /// When the first of what is still to be said happened
    since: Option<Instant>,
}

impl Report {
    fn new(items: &[Item]) -> Self {
        let mut report = Self::default();
        report.look(items, Instant::now());
        report.kept = !report.begun.is_empty();
        report
    }

    /// Notes what is different in `items`.
    fn look(&mut self, items: &[Item], now: Instant) {
        for Item { id, name, how } in items {
            if let How::Looking | How::Going = how {
                let said = *self.going.entry(id.clone()).or_default();
                // What it is called isn't known before that.
                if said || matches!(how, How::Looking) {
                    continue;
                }
                match self.begun.iter_mut().find(|(begun, _)| begun == id) {
                    Some((_, known)) => known.clone_from(name),
                    None => {
                        if self.kept {
                            // They are told apart from those that only went on.
                            self.kept = false;
                            for (id, _) in self.begun.drain(..) {
                                self.going.insert(id, true);
                            }
                        }
                        self.begun.push((id.clone(), name.clone()));
                    }
                }
            } else if self.going.remove(id).is_some() {
                let kind = match how {
                    How::Done => {
                        self.done.insert(0, name.clone());
                        Kind::Done
                    }
                    How::Failed(why) => {
                        self.failed.insert(0, (name.clone(), *why));
                        Kind::Failed
                    }
                    _ => continue,
                };
                if !self.ended.contains(&kind) {
                    self.ended.push(kind);
                }
            }
        }
        let is_there = |id: &String| items.iter().any(|it| it.id == *id);
        self.going.retain(|id, _| is_there(id));
        self.begun.retain(|(id, _)| self.going.contains_key(id));
        match self.begun.is_empty() && self.ended.is_empty() {
            true => self.since = None,
            false => _ = self.since.get_or_insert(now),
        }
    }

    /// Whether the notification of those that go on is of none that does any more, for the first time.
    fn is_stale(&mut self) -> bool {
        let had = !self.shown.is_empty();
        self.shown.retain(|id| self.going.contains_key(id));
        had && self.shown.is_empty()
    }

    /// What is to be said by `now`.
    fn due(&mut self, now: Instant) -> Vec<Notice> {
        match self.since {
            Some(since) if now.duration_since(since) >= TOGETHER => self.say(),
            _ => Vec::new(),
        }
    }

    /// What wasn't said yet.
    fn say(&mut self) -> Vec<Notice> {
        self.since = None;
        let mut notices = Vec::new();
        let begun = mem::take(&mut self.begun);
        if !begun.is_empty() {
            let title = match self.kept {
                true => texts::downloader_goes_on,
                false => texts::downloader_started,
            };
            self.kept = false;
            let names: Vec<_> = begun.iter().map(|(_, name)| name.as_str()).collect();
            notices.push(Notice {
                kind: Kind::Going,
                title: title(names.len() as u64),
                body: names.join(", "),
            });
            self.shown = begun.iter().map(|(id, _)| id.clone()).collect();
            for (id, _) in begun {
                self.going.insert(id, true);
            }
        }
        for kind in self.ended.drain(..) {
            let (title, body) = match (kind, &self.failed[..]) {
                (Kind::Failed, [(name, why)]) => {
                    let lines: Vec<_> = [name.as_str()].into_iter().chain(*why).collect();
                    (texts::downloader_failed(1), lines.join("\n"))
                }
                (Kind::Failed, failed) => {
                    let names: Vec<_> = failed.iter().map(|(name, _)| name.as_str()).collect();
                    let title = texts::downloader_failed(names.len() as u64);
                    (title, names.join(", "))
                }
                _ => {
                    let title = texts::downloader_done(self.done.len() as u64);
                    (title, self.done.join(", "))
                }
            };
            notices.push(Notice { kind, title, body });
        }
        notices
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sample;
    use some_core::{
        Unsaved,
        downloader::{Download, Failure},
    };

    /// The made-up downloads of which only those `at` these places are there, in these stages.
    fn state(at: &[(usize, Stage)]) -> Vec<Item> {
        let all = sample::downloads().downloads;
        let downloads = at.iter().map(|(index, stage)| Download {
            stage: stage.clone(),
            ..all[*index].clone()
        });
        let state = State {
            downloads: downloads.collect(),
        };
        items(&state, &saver::State::default())
    }

    fn titles(notices: &[Notice]) -> Vec<(Kind, &str)> {
        let each = notices.iter();
        each.map(|it| (it.kind, it.title.as_str())).collect()
    }

    fn done() -> Stage {
        Stage::Done("C:/Example/example".into())
    }

    #[test]
    fn what_begins_is_said_once_and_together() {
        let start = Instant::now();
        let mut report = Report::new(&state(&[(9, done())]));
        report.look(&state(&[(9, done()), (1, Stage::Looking)]), start);
        assert_eq!(report.since, None, "it has no name yet");
        let both = state(&[(1, Stage::Running), (3, Stage::Waiting)]);
        report.look(&both, start);
        assert!(report.due(start).is_empty(), "more may come");
        let said = report.due(start + TOGETHER);
        let title = texts::downloader_started(2);
        assert_eq!(titles(&said), [(Kind::Going, title.as_str())]);
        assert_eq!(said[0].body, "example-4.2.1-x64.iso, Example archive.zip");
        report.look(&both, start + TOGETHER);
        assert!(report.due(start + 9 * TOGETHER).is_empty());
    }

    #[test]
    fn what_was_begun_before_goes_on() {
        let mut report = Report::new(&state(&[(1, Stage::Waiting)]));
        let title = texts::downloader_goes_on(1);
        assert_eq!(titles(&report.say()), [(Kind::Going, title.as_str())]);

        // What the user just began counts more.
        let mut report = Report::new(&state(&[(1, Stage::Waiting)]));
        let more = state(&[(1, Stage::Running), (3, Stage::Running)]);
        report.look(&more, Instant::now());
        let said = report.say();
        let title = texts::downloader_started(1);
        assert_eq!(titles(&said), [(Kind::Going, title.as_str())]);
        assert_eq!(said[0].body, "Example archive.zip");
    }

    #[test]
    fn ends_are_gathered() {
        let now = Instant::now();
        let running = [1, 3, 5].map(|index| (index, Stage::Running));
        let mut report = Report::new(&state(&running));
        report.say();
        report.look(&state(&[(1, done()), running[1].clone()]), now);
        let title = texts::downloader_done(1);
        assert_eq!(titles(&report.say()), [(Kind::Done, title.as_str())]);
        report.look(&state(&[(1, done()), (3, done())]), now);
        let said = report.say();
        let title = texts::downloader_done(2);
        assert_eq!(titles(&said), [(Kind::Done, title.as_str())]);
        assert_eq!(said[0].body, "Example archive.zip, example-4.2.1-x64.iso");
        assert!(report.say().is_empty());
    }

    #[test]
    fn nothing_says_that_what_is_gone_goes_on() {
        let now = Instant::now();
        let mut report = Report::new(&[]);
        report.look(&state(&[(1, Stage::Running), (3, Stage::Running)]), now);
        report.say();
        report.look(&state(&[(3, Stage::Running)]), now);
        assert!(!report.is_stale());
        report.look(&state(&[(3, Stage::Paused)]), now);
        assert!(report.is_stale() && !report.is_stale());
    }

    #[test]
    fn a_quick_one_only_says_how_it_ended() {
        let now = Instant::now();
        let mut report = Report::new(&[]);
        report.look(&state(&[(1, Stage::Running)]), now);
        report.look(&state(&[(1, Stage::Failed(Failure::Refused))]), now);
        let said = report.say();
        let title = texts::downloader_failed(1);
        assert_eq!(titles(&said), [(Kind::Failed, title.as_str())]);
        assert!(said[0].body.ends_with(texts::downloader_error_refused()));

        // One that was taken back or paused isn't worth a word.
        report.look(&state(&[(3, Stage::Running), (5, Stage::Running)]), now);
        report.look(&state(&[(5, Stage::Paused)]), now);
        assert!(report.since.is_none() && report.say().is_empty());
    }

    #[test]
    fn songs_and_videos_of_youtube_are_said_too() {
        let now = Instant::now();
        let media = sample::songs(1)[0].clone();
        let running = saver::Download {
            media: media.clone(),
            saving: Saving::Sound,
            progress: 0.5,
            lost: false,
        };
        let going = saver::State {
            running: vec![running],
            ..saver::State::default()
        };
        let ended = |result| {
            let ended = saver::Ended {
                media: media.clone(),
                saving: Saving::Sound,
                result,
            };
            let state = saver::State {
                ended: vec![ended],
                ..saver::State::default()
            };
            items(&State::default(), &state)
        };
        let going = items(&State::default(), &going);
        let mut report = Report::new(&going);
        let said = report.say();
        let title = texts::downloader_goes_on(1);
        assert_eq!(titles(&said), [(Kind::Going, title.as_str())]);
        assert_eq!(said[0].body, media.title());

        report.look(&ended(Ok("Artist - Song".into())), now);
        assert!(report.is_stale());
        let said = report.say();
        assert_eq!(
            (said[0].kind, said[0].body.as_str()),
            (Kind::Done, "Artist - Song")
        );

        let failed = |why| {
            let mut report = Report::new(&going);
            report.say();
            report.look(&ended(Err(why)), now);
            report.say().remove(0).body
        };
        assert_eq!(failed(Unsaved::Other("full".into())), media.title());
        let why = format!("{}\n{}", media.title(), texts::download_not_found());
        assert_eq!(failed(Unsaved::NoSong), why);
    }

    #[test]
    fn the_installer_is_waited_for() {
        let script = include_str!("../installer/some.iss");
        let line = format!("SetupMutex={INSTALLER}");
        assert!(script.lines().any(|it| it == line));
    }
}
