//! The tool that records the screen or a window, with what the computer plays and the microphone. Its
//! page shows what can be recorded; while it runs, the app is only a small bar.
//!
//! [`recording`] makes the video, out of what [`grab`] and [`sound`] give, with [`writer`].

mod grab;
mod recording;
mod sound;
mod timeline;
mod writer;

pub use grab::Target;
use recording::{Plan, Recording, Stage, Trouble};

use std::{
    fs::{self, File},
    io,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

use gpui_kit::*;
use image::RgbaImage;

use crate::{
    app::{Page, SomeApp, Tab},
    feeds::away,
    files::{Form, form},
    local,
    media::Media,
    microphone,
    pictures::to_image,
    settings::Settings,
    small::Small,
    system,
    ui::texts,
};

/// How many seconds there are to get ready.
const COUNT: u64 = 3;
/// How often it is looked how far the recording is.
const TURN: Duration = Duration::from_millis(50);
/// How large the pictures of what can be recorded are, for one that fills the page and for one of many.
const LARGE: u32 = 1280;
const SMALL: u32 = 640;

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub enum Kind {
    #[default]
    Screen,
    Window,
}

/// Something that can be recorded.
pub struct Choice {
    pub target: Target,
    pub name: SharedString,
    /// What it shows, as of when the page was opened or the app was come back to
    pub picture: Option<Arc<RenderImage>>,
}

/// How far a recording is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Phase {
    /// It begins in this many seconds.
    Counting(u64),
    Running,
    Paused,
    Saving,
}

/// A recording, as its bar shows it.
pub struct Running {
    /// What it really is, but for pictures
    recording: Option<Recording>,
    since: Instant,
    pub phase: Phase,
    pub seconds: u64,
    pub hears: bool,
    /// Whether it was ended before it began
    called_off: bool,
    /// Why the microphone wasn't heard, which is said in the end, where there is room for it
    deaf: Option<microphone::Failure>,
}

impl Running {
    fn new(recording: Option<Recording>, hears: bool) -> Self {
        Self {
            recording,
            since: Instant::now(),
            phase: Phase::Counting(COUNT),
            seconds: 0,
            hears,
            called_off: false,
            deaf: None,
        }
    }

    /// One that isn't really there, for pictures.
    #[cfg(any(test, feature = "capture"))]
    pub fn shown(phase: Phase, seconds: u64, hears: bool) -> Self {
        Self {
            phase,
            seconds,
            ..Self::new(None, hears)
        }
    }
}

#[derive(Default)]
pub struct Recorder {
    pub kind: Kind,
    pub screens: Vec<Choice>,
    pub windows: Vec<Choice>,
    /// Which of them is recorded, or else the first one
    screen: Option<Target>,
    window: Option<Target>,
    /// Whether it was looked for them since the page is open
    pub looked: bool,
    looking: Option<Task<()>>,
    /// Whether the page was open in the last frame
    open: bool,
    pub made: Vec<Media>,
    pub running: Option<Running>,
}

impl Recorder {
    pub fn choices(&self) -> &[Choice] {
        match self.kind {
            Kind::Screen => &self.screens,
            Kind::Window => &self.windows,
        }
    }

    /// What is recorded if it begins now.
    pub fn target(&self) -> Option<Target> {
        let chosen = match self.kind {
            Kind::Screen => self.screen,
            Kind::Window => self.window,
        };
        let choices = self.choices();
        let known = |it: &Target| choices.iter().any(|choice| choice.target == *it);
        let first = || choices.first().map(|choice| choice.target);
        chosen.filter(known).or_else(first)
    }

    pub fn choose(&mut self, target: Target) {
        match target {
            Target::Screen(_) => self.screen = Some(target),
            Target::Window(_) => self.window = Some(target),
        }
    }
}

/// What can be recorded of this `kind`, with what it shows.
fn look(kind: Kind) -> Vec<(Target, String, Option<RgbaImage>)> {
    let (targets, names): (Vec<_>, Vec<_>) = match kind {
        Kind::Screen => {
            // Until the app's window is out of what they show.
            std::thread::sleep(Duration::from_millis(100));
            let name = |index: usize| texts::recorder_screen_number(index as i32 + 1);
            let screens = grab::screens().into_iter().enumerate();
            screens.map(|(index, screen)| (screen, name(index))).unzip()
        }
        Kind::Window => grab::windows().into_iter().unzip(),
    };
    let longest = match targets.len() {
        1 => LARGE,
        _ => SMALL,
    };
    let stills = grab::stills(&targets, longest);
    let named = targets.into_iter().zip(names);
    named
        .zip(stills)
        .map(|((target, name), still)| (target, name, still))
        .collect()
}

/// The videos in `folder`, the newest first.
fn recordings(folder: &Path) -> Vec<Media> {
    let files = fs::read_dir(folder).into_iter().flatten().flatten();
    let mut files: Vec<_> = files
        .map(|file| file.path())
        .filter(|path| form(path) == Some(Form::Video))
        .filter_map(|path| Some((path.metadata().ok()?.created().ok()?, path)))
        .collect();
    files.sort_by(|one, other| other.cmp(one));
    let read = files.iter().filter_map(|(_, path)| local::read_one(path));
    read.collect()
}

/// Takes `name` for a new video in `folder`, with a number after it if there is one already.
fn new_file(folder: &Path, name: &str) -> io::Result<PathBuf> {
    fs::create_dir_all(folder)?;
    let mut number = 1;
    loop {
        let path = folder.join(match number {
            1 => format!("{name}.mp4"),
            _ => format!("{name} ({number}).mp4"),
        });
        match File::create_new(&path) {
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => number += 1,
            made => return made.map(|_| path),
        }
    }
}

impl SomeApp {
    /// Opens the page of the recorder over its tab.
    pub fn open_recorder(&mut self) {
        self.go_to_root(Tab::Tools);
        self.open(Page::Recorder);
    }

    pub fn shows_recorder(&self) -> bool {
        !self.player_open && self.small.is_none() && self.pages.last() == Some(&Page::Recorder)
    }

    /// Looks at what can be recorded when its page is opened, or the window is come back to with it. Called
    /// in every frame.
    pub fn follow_recorder(&mut self, window: &Window, cx: &mut Context<Self>) {
        let shows = self.shows_recorder();
        if !shows {
            self.recorder.looked = false;
        }
        let open = shows && window.is_window_active();
        let was_open = std::mem::replace(&mut self.recorder.open, open);
        if open && !was_open {
            self.look_at_screens(cx);
            self.list_recordings(cx);
        }
    }

    pub fn record_kind(&mut self, kind: Kind, cx: &mut Context<Self>) {
        self.recorder.kind = kind;
        self.recorder.looked = false;
        self.look_at_screens(cx);
    }

    /// Finds out what can be recorded, and what it shows now.
    pub fn look_at_screens(&mut self, cx: &mut Context<Self>) {
        if self.services.recordings.is_none() {
            return;
        }
        let kind = self.recorder.kind;
        self.recorder.looking = Some(cx.spawn(async move |app, cx| {
            // The app would only show itself.
            let hidden = kind == Kind::Screen;
            _ = app.update(cx, |app, cx| app.hide_from_recordings(hidden, cx));
            let found = away(cx, move || look(kind)).await;
            _ = app.update(cx, |app, cx| {
                app.hide_from_recordings(app.recorder.running.is_some(), cx);
                let choices = found.into_iter().map(|(target, name, still)| Choice {
                    target,
                    name: name.into(),
                    picture: still.map(|still| Arc::new(to_image(still))),
                });
                let list = match kind {
                    Kind::Screen => &mut app.recorder.screens,
                    Kind::Window => &mut app.recorder.windows,
                };
                let old = std::mem::replace(list, choices.collect());
                for picture in old.into_iter().filter_map(|choice| choice.picture) {
                    cx.drop_image(picture, None);
                }
                app.recorder.looked = true;
                app.recorder.looking = None;
                cx.notify();
            });
        }));
    }

    fn hide_from_recordings(&self, hidden: bool, cx: &mut App) {
        _ = self.window.update(cx, |_, window, _| {
            if let Some(handle) = system::handle(window) {
                system::hide_from_recordings(handle, hidden);
            }
        });
    }

    /// Finds the recordings that are there.
    pub fn list_recordings(&mut self, cx: &mut Context<Self>) {
        let Some(folder) = self.services.recordings else {
            return;
        };
        cx.spawn(async move |app, cx| {
            let made = away(cx, move || folder().map(|folder| recordings(&folder))).await;
            _ = app.update(cx, |app, cx| {
                app.recorder.made = made.unwrap_or_default();
                cx.notify();
            });
        })
        .detach();
    }

    /// Records what is chosen, after a moment to get ready.
    pub fn start_recording(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(folder), Some(target)) = (self.services.recordings, self.recorder.target())
        else {
            return;
        };
        if self.recorder.running.is_some() {
            return;
        }
        // What is looked at would let the window be seen again.
        self.recorder.looking = None;
        self.hide_from_recordings_now(window);
        let Settings {
            records_sound: sound,
            records_microphone: microphone,
            ..
        } = self.settings;
        self.recorder.running = Some(Running::new(None, microphone));
        self.shrink_to(Small::Recording, window, cx);
        let name = texts::recorder_file_name(system::date_and_time());
        cx.spawn(async move |app, cx| {
            let path = away(cx, move || {
                let folder = folder().ok_or(io::ErrorKind::NotFound)?;
                new_file(&folder, &name)
            });
            let path = path.await;
            let begun = app.update(cx, |app, cx| {
                let Some(running) = &mut app.recorder.running else {
                    return false;
                };
                match path {
                    Ok(path) => {
                        running.recording = Some(Recording::prepare(Plan {
                            target,
                            sound,
                            microphone: running.hears,
                            path,
                        }));
                        // It can be called off by now.
                        if running.called_off {
                            app.stop_recording();
                        }
                        true
                    }
                    Err(error) => {
                        log::warn!("couldn't make a file for the recording: {error}");
                        app.end_recording(Stage::Failed(Trouble::Other), cx);
                        false
                    }
                }
            });
            if !begun.unwrap_or(false) {
                return;
            }
            target.come_forward();
            loop {
                cx.background_executor().timer(TURN).await;
                let goes_on = app.update(cx, |app, cx| app.follow_recording(cx));
                if !goes_on.unwrap_or(false) {
                    return;
                }
            }
        })
        .detach();
        cx.notify();
    }

    fn hide_from_recordings_now(&self, window: &Window) {
        if let Some(handle) = system::handle(window) {
            system::hide_from_recordings(handle, true);
        }
    }

    /// Takes over how far the recording is. Says whether it goes on.
    fn follow_recording(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(running) = &mut self.recorder.running else {
            return false;
        };
        let Some(recording) = &running.recording else {
            return false;
        };
        let left = COUNT.saturating_sub(running.since.elapsed().as_secs());
        let phase = match recording.stage() {
            Stage::Preparing => Phase::Counting(left.max(1)),
            Stage::Ready => {
                if left == 0 {
                    recording.begin();
                }
                Phase::Counting(left.max(1))
            }
            Stage::Running if recording.is_paused() => Phase::Paused,
            Stage::Running => Phase::Running,
            Stage::Saving => Phase::Saving,
            over @ (Stage::Done(..) | Stage::Failed(_)) => {
                self.end_recording(over, cx);
                return false;
            }
        };
        running.deaf = recording.deaf().or(running.deaf.take());
        let now = (phase, recording.seconds(), recording.hears());
        if now != (running.phase, running.seconds, running.hears) {
            (running.phase, running.seconds, running.hears) = now;
            cx.notify();
        }
        true
    }

    /// Goes back to the page, which has the recording if there is one.
    fn end_recording(&mut self, stage: Stage, cx: &mut Context<Self>) {
        let Some(running) = self.recorder.running.take() else {
            return;
        };
        self.hide_from_recordings_later(cx);
        self.grow(cx);
        let message = match stage {
            _ if running.called_off => None,
            Stage::Done(_, true) => Some(texts::recorder_stopped_full()),
            Stage::Failed(Trouble::Full) => Some(texts::storage_full()),
            Stage::Failed(Trouble::Gone) => Some(texts::recorder_gone()),
            Stage::Failed(Trouble::Other) => Some(texts::recorder_failed()),
            _ => running.deaf.map(|failure| match failure {
                microphone::Failure::Missing => texts::recognition_no_microphone(),
                _ => texts::recognition_microphone_error(),
            }),
        };
        if let Some(message) = message {
            self.say(message, cx);
        }
        self.list_recordings(cx);
        if self.device.is_known() {
            self.look_through_device(cx);
        }
        cx.notify();
    }

    /// Lets the window be recorded by others again, once this is over.
    fn hide_from_recordings_later(&self, cx: &mut Context<Self>) {
        cx.spawn(async |app, cx| {
            _ = app.update(cx, |app, cx| app.hide_from_recordings(false, cx));
        })
        .detach();
    }

    /// Ends the recording, which is then saved, or calls it off if it hasn't begun.
    pub fn stop_recording(&mut self) {
        let Some(running) = &mut self.recorder.running else {
            return;
        };
        running.called_off |= matches!(running.phase, Phase::Counting(_));
        if let Some(recording) = &running.recording {
            recording.stop();
        }
    }

    /// Ends the recording if it hasn't begun.
    pub fn call_off_recording(&mut self) {
        let running = self.recorder.running.as_ref();
        if running.is_some_and(|it| matches!(it.phase, Phase::Counting(_))) {
            self.stop_recording();
        }
    }

    pub fn pause_recording(&mut self) {
        let running = self.recorder.running.as_ref();
        if let Some(recording) = running.and_then(|running| running.recording.as_ref()) {
            recording.pause(!recording.is_paused());
        }
    }

    /// Lets the microphone be heard from now on, or no more, which also goes for the next recording.
    pub fn toggle_recorded_voice(&mut self) {
        let Some(running) = &mut self.recorder.running else {
            return self.set(|settings| settings.records_microphone = !settings.records_microphone);
        };
        running.hears = !running.hears;
        let hears = running.hears;
        if let Some(recording) = &running.recording {
            recording.hear(hears);
        }
        self.set(|settings| settings.records_microphone = hears);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn what_is_gone_is_not_recorded() {
        let choice = |target| Choice {
            target,
            name: "Example".into(),
            picture: None,
        };
        let mut recorder = Recorder {
            kind: Kind::Window,
            ..Recorder::default()
        };
        assert_eq!(recorder.target(), None);
        recorder.windows = [1, 2].map(|it| choice(Target::Window(it))).into();
        assert_eq!(recorder.target(), Some(Target::Window(1)));
        recorder.choose(Target::Window(2));
        assert_eq!(recorder.target(), Some(Target::Window(2)));
        recorder.windows.pop();
        assert_eq!(recorder.target(), Some(Target::Window(1)));
        recorder.kind = Kind::Screen;
        assert_eq!(recorder.target(), None);
    }

    #[test]
    fn recordings_of_one_minute_are_numbered() {
        let folder = std::env::temp_dir().join(format!("some-recorder-{}", std::process::id()));
        let name = |path: io::Result<PathBuf>| {
            let path = path.unwrap();
            path.file_name().unwrap().to_string_lossy().into_owned()
        };
        assert_eq!(name(new_file(&folder, "One 12.30")), "One 12.30.mp4");
        assert_eq!(name(new_file(&folder, "One 12.30")), "One 12.30 (2).mp4");
        _ = fs::remove_dir_all(folder);
    }
}
