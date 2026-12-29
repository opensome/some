//! One recording, on a thread of its own: its pictures and its sound, from the first one until it is a
//! file.

use std::{
    fs::File,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering::Relaxed},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use some_core::media::{self, Keep, Make, Media, Work};
use windows::{
    Win32::{
        Foundation::{ERROR_DISK_FULL, ERROR_HANDLE_DISK_FULL},
        Media::MediaFoundation::{MF_VERSION, MFSTARTUP_FULL, MFStartup},
        System::Power::{
            ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED, SetThreadExecutionState,
        },
    },
    core::Error,
};

use super::{
    grab::{self, Free, Grab, Target},
    sound::{Ear, Source, now, samples_in},
    timeline::{RATE, Timeline},
    writer::{Writer, choose},
};
use crate::{
    files::{self, PartFile},
    microphone,
};

/// How long it is waited for the sound of a moment. Windows gives it a little later.
const LATE: u64 = RATE as u64 / 5;
/// The room that has to be left on the drive, in bytes. Below that it stops, while it can still be saved.
const ROOM: u64 = 300 << 20;

/// Why there is no recording.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Trouble {
    /// The window is gone, or shows nothing.
    Gone,
    Full,
    /// Nothing here can make a video.
    Other,
}

impl From<Error> for Trouble {
    fn from(error: Error) -> Self {
        log::warn!("couldn't record: {error}");
        let full = [ERROR_DISK_FULL, ERROR_HANDLE_DISK_FULL];
        match full.iter().any(|it| it.to_hresult() == error.code()) {
            true => Self::Full,
            false => Self::Other,
        }
    }
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Stage {
    /// It looks for what can make the video.
    Preparing,
    /// It begins as soon as it is told to.
    Ready,
    Running,
    Saving,
    /// Where it is, and whether it had to stop as there was no more room.
    Done(PathBuf, bool),
    Failed(Trouble),
}

struct Shared {
    stage: Mutex<Stage>,
    began: AtomicBool,
    paused: AtomicBool,
    microphone: AtomicBool,
    stopped: AtomicBool,
    /// Whether nobody waits for it to be made smaller and easier to read
    hurried: AtomicBool,
    /// How long it is, in samples
    length: AtomicU64,
    deaf: Mutex<Option<microphone::Failure>>,
}

pub struct Recording {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

/// What is recorded, and where to.
pub struct Plan {
    pub target: Target,
    /// Whether what the computer plays is in it
    pub sound: bool,
    pub microphone: bool,
    /// Where the video will be. What is there is written over.
    pub path: PathBuf,
}

impl Recording {
    /// Gets everything ready, which takes a moment. It waits for [`Self::begin`] then.
    pub fn prepare(plan: Plan) -> Self {
        let shared = Arc::new(Shared {
            stage: Mutex::new(Stage::Preparing),
            began: AtomicBool::new(false),
            paused: AtomicBool::new(false),
            microphone: AtomicBool::new(plan.microphone),
            stopped: AtomicBool::new(false),
            hurried: AtomicBool::new(false),
            length: AtomicU64::new(0),
            deaf: Mutex::new(None),
        });
        let its = shared.clone();
        let thread = thread::spawn(move || {
            let _free = Free::enter();
            let stage = match its.record(&plan) {
                Ok(true) => match its.save(&plan.path) {
                    Ok(full) => Stage::Done(plan.path, full),
                    Err(trouble) => Stage::Failed(trouble),
                },
                // It was called off before there was anything.
                Ok(false) => {
                    _ = std::fs::remove_file(&plan.path);
                    Stage::Failed(Trouble::Gone)
                }
                Err(trouble) => {
                    // What there is up to then can still be played.
                    if its.length.load(Relaxed) > u64::from(RATE) && is_playable(&plan.path) {
                        Stage::Done(plan.path, trouble == Trouble::Full)
                    } else {
                        _ = std::fs::remove_file(&plan.path);
                        Stage::Failed(trouble)
                    }
                }
            };
            its.enter(stage);
        });
        Self {
            shared,
            thread: Some(thread),
        }
    }

    pub fn stage(&self) -> Stage {
        self.shared.stage.lock().unwrap().clone()
    }

    pub fn begin(&self) {
        self.shared.began.store(true, Relaxed);
    }

    pub fn is_paused(&self) -> bool {
        self.shared.paused.load(Relaxed)
    }

    pub fn pause(&self, paused: bool) {
        self.shared.paused.store(paused, Relaxed);
    }

    pub fn hears(&self) -> bool {
        self.shared.microphone.load(Relaxed)
    }

    pub fn hear(&self, microphone: bool) {
        self.shared.microphone.store(microphone, Relaxed);
    }

    /// Why the microphone couldn't be used, once.
    pub fn deaf(&self) -> Option<microphone::Failure> {
        self.shared.deaf.lock().unwrap().take()
    }

    /// How long it is, in seconds.
    pub fn seconds(&self) -> u64 {
        self.shared.length.load(Relaxed) / u64::from(RATE)
    }

    /// Ends it, or calls it off if it hasn't begun.
    pub fn stop(&self) {
        self.shared.stopped.store(true, Relaxed);
    }
}

impl Drop for Recording {
    /// The app is closed: what there is becomes a file in no time.
    fn drop(&mut self) {
        self.shared.hurried.store(true, Relaxed);
        self.stop();
        if let Some(thread) = self.thread.take() {
            _ = thread.join();
        }
    }
}

impl Shared {
    fn enter(&self, stage: Stage) {
        *self.stage.lock().unwrap() = stage;
    }

    fn is_stopped(&self) -> bool {
        self.stopped.load(Relaxed)
    }

    /// Records until it is told to stop, or there is nothing left to record. Says whether it had begun.
    fn record(&self, plan: &Plan) -> Result<bool, Trouble> {
        // SAFETY: it is never shut down, as others in the app can use it too.
        unsafe { MFStartup(MF_VERSION, MFSTARTUP_FULL)? };
        let (device, context) = grab::device(plan.target)?;
        let mut grab = Grab::new(&device, plan.target)?;
        let since = Instant::now();
        let first = loop {
            if let Some(shot) = grab.shot()? {
                break shot;
            }
            if grab.is_closed() || since.elapsed() > Duration::from_secs(3) {
                return Err(Trouble::Gone);
            }
            thread::sleep(Duration::from_millis(5));
        };
        let (route, shape) = choose(&device, &context, (first.width, first.height))?;
        drop(first);
        self.enter(Stage::Ready);
        while !self.began.load(Relaxed) {
            if self.is_stopped() || grab.is_closed() {
                return Ok(false);
            }
            // So that it begins with what is there by then.
            grab.shot()?;
            thread::sleep(Duration::from_millis(5));
        }

        let _awake = Awake::new();
        let folder = plan.path.parent().unwrap_or(Path::new("."));
        let mut writer = Writer::new(&plan.path, &device, &context, shape, route)?;
        let began = now();
        let time = || samples_in(now() - began).max(0) as u64;
        let computer = Ear::new(Source::Computer, began, plan.sound);
        let voice = Ear::new(Source::Microphone, began, self.microphone.load(Relaxed));
        let mut line = Timeline::default();
        let (mut heard, mut next, mut looked, mut left_out) = (0, 0, Instant::now(), 0);
        self.enter(Stage::Running);
        let turn = Duration::from_secs(1) / shape.rate;
        let result = loop {
            let ends = self.is_stopped() || grab.is_closed();
            let at = time();
            match self.paused.load(Relaxed) || ends {
                true => line.pause(at),
                false => line.run(at),
            }
            let length = line.length(at);
            self.length.store(length, Relaxed);
            // All of the sound is waited for at the end.
            if ends {
                thread::sleep(Duration::from_secs_f64(LATE as f64 / f64::from(RATE)));
            }
            let mixed = mix(
                &mut writer,
                &line,
                &mut heard,
                time().saturating_sub(LATE),
                [&computer, &voice],
            );
            if mixed.is_err() || ends {
                break mixed;
            }
            let number = length * u64::from(shape.rate) / u64::from(RATE);
            let drawn = match grab.shot() {
                Ok(Some(shot)) if line.is_running() && number >= next => {
                    next = number + 1;
                    writer.picture(&shot, number)
                }
                Ok(_) => Ok(true),
                Err(error) => Err(error),
            };
            match drawn {
                Ok(true) => {}
                Ok(false) => left_out += 1,
                Err(error) => break Err(error),
            }
            voice.want(self.microphone.load(Relaxed));
            if let Some(failure) = voice.failure()
                && self.microphone.swap(false, Relaxed)
            {
                *self.deaf.lock().unwrap() = Some(failure);
            }
            if looked.elapsed() > Duration::from_secs(1) {
                looked = Instant::now();
                if files::free_space(folder).is_some_and(|free| free < ROOM) {
                    self.stopped.store(true, Relaxed);
                }
            }
            // Until the next picture is due.
            let due = (number + 1) * u64::from(RATE) / u64::from(shape.rate);
            let wait = Duration::from_secs_f64(
                due.saturating_sub(line.length(time())) as f64 / f64::from(RATE),
            );
            thread::sleep(wait.min(turn));
        };
        drop((computer, voice, grab));
        self.enter(Stage::Saving);
        log::info!("recorded {next} pictures, and left out {left_out}");
        // What was written before something went wrong is worth keeping.
        let finished = writer.finish();
        result?;
        finished?;
        Ok(next > 0)
    }

    /// Makes the recording at `path` one that every app reads and that can be sought in at once. It was
    /// written in many short parts, so that a crash would only have cost the last one. Says whether the
    /// drive is full.
    fn save(&self, path: &Path) -> Result<bool, Trouble> {
        let folder = path.parent().unwrap_or(Path::new("."));
        let free = files::free_space(folder).unwrap_or(u64::MAX);
        let size = path.metadata().map_or(0, |about| about.len());
        let full = free < ROOM;
        if self.hurried.load(Relaxed) || free < size + (ROOM >> 2) {
            return Ok(full);
        }
        if let Err(error) = rewrite(path, &self.hurried) {
            // It plays as it is, too.
            log::warn!("the recording stays in parts: {error}");
        }
        Ok(full)
    }
}

/// Mixes what was heard up to `until` and adds it to the video. What was heard in a pause belongs nowhere, and would
/// only fill the memory for as long as that lasts.
fn mix(
    writer: &mut Writer,
    line: &Timeline,
    heard: &mut u64,
    until: u64,
    ears: [&Ear; 2],
) -> windows::core::Result<()> {
    /// At most a tenth of a second at once
    const MOST: u64 = RATE as u64 / 10;
    while let Some(mut range) = line.next(*heard, until) {
        range.end = range.end.min(range.start + MOST);
        let mut mix = vec![[0.; 2]; (range.end - range.start) as usize];
        for ear in ears {
            ear.track().lock().unwrap().mix_into(&range, &mut mix);
        }
        writer.sound(&mix, *heard)?;
        *heard += mix.len() as u64;
    }
    for ear in ears {
        ear.track().lock().unwrap().forget(until);
    }
    Ok(())
}

/// Writes the video at `path` anew as it is, which puts what is spread over it together. What it was stays
/// until all of the new one is there.
fn rewrite(path: &Path, stop: &AtomicBool) -> media::Result<()> {
    let mut file = File::open(path)?;
    let part = PartFile::bound_for(path.parent().unwrap_or(Path::new(".")))?;
    let mut out = File::create(part.path())?;
    let make = Make {
        keep: Keep::All,
        part: None,
    };
    let progress = &|_| {};
    Media::read(&mut file)?.make(&mut file, &make, &mut out, &Work { stop, progress })?;
    out.sync_all()?;
    drop((file, out));
    files::replace(path, part.path()).map_err(|error| media::Error::Io(error.into()))
}

fn is_playable(path: &Path) -> bool {
    let read = File::open(path).map(|mut file| Media::read(&mut file));
    read.is_ok_and(|media| media.is_ok_and(|media| media.about().pictures))
}

/// Keeps the computer and its screen on while it is there, for the thread it was made on.
struct Awake;

impl Awake {
    fn new() -> Self {
        // SAFETY: it only takes what to do.
        unsafe {
            SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED | ES_DISPLAY_REQUIRED)
        };
        Self
    }
}

impl Drop for Awake {
    fn drop(&mut self) {
        // SAFETY: as above.
        unsafe { SetThreadExecutionState(ES_CONTINUOUS) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wait(recording: &Recording, until: impl Fn(&Stage) -> bool) -> Duration {
        let since = Instant::now();
        while !until(&recording.stage()) {
            assert!(since.elapsed().as_secs() < 60, "{:?}", recording.stage());
            thread::sleep(Duration::from_millis(5));
        }
        since.elapsed()
    }

    fn is_over(stage: &Stage) -> bool {
        matches!(stage, Stage::Done(..) | Stage::Failed(_))
    }

    /// Records the main screen, or the window whose title has `SOME_WINDOW` in it, and leaves the video
    /// at `SOME_RECORDING`, to be looked at.
    #[test]
    #[ignore = "records the screen for some seconds"]
    fn the_screen_becomes_a_video() {
        let path = std::env::var("SOME_RECORDING").expect("where to");
        let target = match std::env::var("SOME_WINDOW") {
            Ok(title) => {
                let mut windows = grab::windows().into_iter();
                windows.find(|(_, name)| name.contains(&title)).unwrap().0
            }
            Err(_) => grab::screens()[0],
        };
        let recording = Recording::prepare(Plan {
            target,
            sound: true,
            microphone: std::env::var("SOME_MICROPHONE").is_ok(),
            path: path.into(),
        });
        let ready = wait(&recording, |stage| *stage != Stage::Preparing);
        println!("ready after {ready:?}");
        recording.begin();
        wait(&recording, |stage| *stage != Stage::Ready);
        thread::sleep(Duration::from_secs(4));
        recording.pause(true);
        thread::sleep(Duration::from_secs(2));
        recording.pause(false);
        thread::sleep(Duration::from_secs(4));
        let closed = is_over(&recording.stage());
        recording.stop();
        let saved = wait(&recording, is_over);
        println!(
            "{:?} after {saved:?}, deaf: {:?}",
            recording.stage(),
            recording.deaf()
        );
        assert!(matches!(recording.stage(), Stage::Done(_, false)));
        assert!(
            closed || (7..=9).contains(&recording.seconds()),
            "without the pause"
        );
    }

    #[test]
    #[ignore = "opens what is on the screen"]
    fn one_that_never_began_leaves_nothing() {
        let path = std::env::temp_dir().join("some-never-began.mp4");
        let recording = Recording::prepare(Plan {
            target: grab::screens()[0],
            sound: true,
            microphone: false,
            path: path.clone(),
        });
        wait(&recording, |stage| *stage != Stage::Preparing);
        recording.stop();
        wait(&recording, is_over);
        assert!(!path.exists());
        assert!(!is_playable(&path));
    }
}
