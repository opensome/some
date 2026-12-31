//! Songs and videos that are saved to the computer, as the user asks for them and sees them.

use std::{
    collections::HashMap,
    fs,
    os::windows::fs::OpenOptionsExt,
    path::Path,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use gpui_kit::*;
use some_core::{Saving, Unsaved, Wanted, youtube::Stream};

use crate::{
    app::{Dialog, SomeApp},
    feeds::away,
    files::folder_of_parts,
    language::texts,
    media::{Items, Media},
    saver::{Done, Download, State, wanted},
    settings::QUALITIES,
};

/// What waits to be saved or is being saved, by what it is and what it is saved as, each with its place
/// among them.
#[derive(Clone, Default)]
pub struct Running(HashMap<(String, Saving), (usize, Download)>);

impl Running {
    fn new(all: Vec<Download>) -> Self {
        let each = all.into_iter().enumerate();
        let keyed = each.map(|(place, it)| ((it.media.id().to_owned(), it.saving), (place, it)));
        Self(keyed.collect())
    }

    /// How far `media` has come, as whatever it is saved.
    pub fn progress(&self, media: &Media) -> Option<f32> {
        if self.0.is_empty() {
            return None;
        }
        let one = |saving| {
            let (_, download) = self.0.get(&(media.id().to_owned(), saving))?;
            Some(download.progress)
        };
        one(Saving::Sound).or_else(|| one(Saving::Video))
    }

    /// The newest first.
    pub fn all(&self) -> Vec<&Download> {
        let mut all: Vec<_> = self.0.values().collect();
        all.sort_by_key(|(place, _)| std::cmp::Reverse(*place));
        all.into_iter().map(|(_, download)| download).collect()
    }

    /// Whether every one of `items` is being saved so.
    pub fn holds(&self, items: &[Media], saving: Saving) -> bool {
        let holds = |media: &Media| self.0.contains_key(&(media.id().to_owned(), saving));
        !items.is_empty() && items.iter().all(holds)
    }

    /// Whether any of them doesn't wait for the connection to come back.
    pub fn is_moving(&self) -> bool {
        self.0.values().any(|(_, download)| !download.lost)
    }
}

#[derive(Default)]
pub struct Downloads {
    pub running: Rc<Running>,
    /// What was saved, the oldest first
    pub done: Arc<Vec<Done>>,
}

impl Downloads {
    fn show(&mut self, running: Vec<Download>, done: Arc<Vec<Done>>) {
        self.running = Rc::new(Running::new(running));
        self.done = done;
    }
}

/// Videos whose quality is asked for before they are saved.
pub struct Asking {
    pub items: Items,
    /// What can be picked, the best first, or `None` until YouTube has said it
    pub choices: Option<Vec<Choice>>,
    /// The place of the picked one
    pub picked: usize,
    /// Set once nobody waits for the answer anymore
    stop: Arc<AtomicBool>,
}

impl Drop for Asking {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// A quality a video can be saved in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Choice {
    pub lines: u32,
    /// Such as "1080p60"
    pub name: String,
    /// How many bytes the file will have, if that is known
    pub size: Option<u64>,
}

impl Choice {
    /// Those `stream` can be saved in.
    fn of(stream: &Stream) -> Vec<Self> {
        let tracks = &stream.tracks;
        let choices = tracks.to_save.iter().map(|quality| Self {
            lines: quality.lines(),
            name: quality.name(),
            size: tracks.size(quality),
        });
        choices.collect()
    }

    /// Those for several videos, each of which is saved in the best it has up to there.
    fn for_all() -> Vec<Self> {
        let choice = |lines: u32| Self {
            lines,
            name: format!("{lines}p"),
            size: None,
        };
        QUALITIES.map(choice).into()
    }
}

/// Deletes the files that were being put together when the app was closed.
pub fn clear_parts() {
    clear(&folder_of_parts(), Duration::from_secs(60));
}

/// Deletes the files in `folder` that nobody has written to for some time, `rested`. The app may be
/// open a second time, and saving something.
fn clear(folder: &Path, rested: Duration) {
    let Ok(files) = fs::read_dir(folder) else {
        return;
    };
    for file in files.flatten() {
        let written = file.metadata().and_then(|file| file.modified());
        let is_old = written.is_ok_and(|at| at.elapsed().is_ok_and(|since| since >= rested));
        // Only one that nobody has open can be opened for oneself.
        let mut alone = fs::OpenOptions::new();
        if is_old && alone.write(true).share_mode(0).open(file.path()).is_ok() {
            _ = fs::remove_file(file.path());
        }
    }
}

/// Why something wasn't saved, if there is more to say than that.
pub fn reason(why: &Unsaved) -> Option<&'static str> {
    match why {
        Unsaved::Live => Some(texts::download_live_unsupported()),
        Unsaved::NoSong => Some(texts::download_not_found()),
        Unsaved::NoVideo => Some(texts::download_no_video()),
        Unsaved::Stopped | Unsaved::Unreachable(_) | Unsaved::Refused(_) | Unsaved::Other(_) => {
            None
        }
    }
}

impl SomeApp {
    /// Saves those of `items` that can be saved to the computer.
    pub fn download(&mut self, items: &Items, saving: Saving, cx: &mut Context<Self>) {
        let wanted: Vec<_> = items
            .iter()
            .filter_map(|media| Some((media, wanted(media, saving)?)))
            .collect();
        if wanted.is_empty() {
            return self.say(texts::download_live_unsupported(), cx);
        }
        if saving == Saving::Video && self.settings.asks_quality {
            return self.ask_quality(wanted, cx);
        }
        let lines = self.settings.download_quality;
        self.start_downloads(wanted, lines, cx);
    }

    fn start_downloads(
        &mut self,
        wanted: Vec<(&Media, Wanted)>,
        lines: u32,
        cx: &mut Context<Self>,
    ) {
        if let Some(saver) = &self.services.saver {
            for (media, wanted) in wanted {
                saver.add(media, wanted.saving(), lines);
            }
        }
        self.look_at_saver();
        self.say(texts::download_notification_progress(), cx);
    }

    /// Follows what is saved, from now on, and goes on with what was left the last time.
    pub fn follow_saver(&mut self, cx: &mut Context<Self>) {
        let Some(saver) = self.services.saver.clone() else {
            return;
        };
        self.look_at_saver();
        saver.begin();
        cx.spawn(async move |app, cx| {
            let mut seen = 0;
            loop {
                let saver = saver.clone();
                let next = away(cx, move || saver.state_after(seen)).await;
                let Some((count, state)) = next else {
                    return;
                };
                seen = count;
                if app.update(cx, |app, cx| app.saves_are(state, cx)).is_err() {
                    return;
                }
            }
        })
        .detach();
    }

    /// Shows what is being saved right now, rather than a moment later.
    fn look_at_saver(&mut self) {
        if let Some(saver) = &self.services.saver {
            let state = saver.state();
            self.downloads.show(state.running, state.done);
        }
    }

    /// Shows what is being saved, and says what ended.
    fn saves_are(&mut self, state: State, cx: &mut Context<Self>) {
        self.downloads.show(state.running, state.done);
        self.stay_awake();
        for ended in state.ended {
            self.finish_download(&ended.media.title(), ended.result, cx);
        }
        cx.notify();
    }

    /// Asks in which quality the videos `wanted` are to be saved. What a single one has is looked up
    /// first.
    fn ask_quality(&mut self, wanted: Vec<(&Media, Wanted)>, cx: &mut Context<Self>) {
        let items = wanted.iter().map(|(media, _)| (*media).clone()).collect();
        let stop = Arc::new(AtomicBool::new(false));
        self.asking = Some(Asking {
            items: Items::new(items),
            choices: None,
            picked: 0,
            stop: stop.clone(),
        });
        self.ask(Dialog::Quality);
        let [(media, wanted)] = &wanted[..] else {
            return self.offer(Choice::for_all());
        };
        let (title, wanted) = (media.title(), wanted.clone());
        let source = self.services.source.clone();
        cx.spawn(async move |app, cx| {
            let found = away(cx, {
                let stop = stop.clone();
                move || Ok(Choice::of(&wanted.stream(source.as_ref(), &stop)?))
            });
            let found = found.await.and_then(|choices| match choices[..] {
                [] => Err(Unsaved::Other("nothing that can be saved".into())),
                _ => Ok(choices),
            });
            let _ = app.update(cx, |app, cx| {
                // Another one may be asked about by now, or none.
                if app.dialog != Some(Dialog::Quality) || stop.load(Ordering::Relaxed) {
                    return;
                }
                match found {
                    Ok(choices) => app.offer(choices),
                    Err(failure) => {
                        (app.dialog, app.asking) = (None, None);
                        app.finish_download(&title, Err(failure), cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Lets the user pick one of `choices`, at first the one that would be saved without asking.
    fn offer(&mut self, choices: Vec<Choice>) {
        let most = self.settings.download_quality;
        if let Some(asking) = &mut self.asking {
            let fits = choices.iter().position(|choice| choice.lines <= most);
            asking.picked = fits.unwrap_or(choices.len() - 1);
            asking.choices = Some(choices);
        }
    }

    /// Saves what was asked about in the quality that is picked.
    pub fn download_asked(&mut self, cx: &mut Context<Self>) {
        self.dialog = None;
        let Some(asking) = self.asking.take() else {
            return;
        };
        let choice = asking.choices.as_ref().and_then(|it| it.get(asking.picked));
        let Some(lines) = choice.map(|choice| choice.lines) else {
            return;
        };
        let items = asking.items.iter();
        let wanted = items.filter_map(|media| Some((media, wanted(media, Saving::Video)?)));
        self.start_downloads(wanted.collect(), lines, cx);
    }

    /// Takes those that were saved and aren't to be `left` off the list. Their files stay.
    pub fn forget_saved(&mut self, left: impl Fn(&Done) -> bool) {
        if let Some(saver) = &self.services.saver {
            saver.forget(left);
        }
        self.look_at_saver();
    }

    /// Ends the downloads of `items`, which leaves nothing of them behind.
    pub fn stop_downloads(&mut self, items: &Items, saving: Saving) {
        if let Some(saver) = &self.services.saver {
            for media in items.iter() {
                saver.remove(media.id(), saving);
            }
        }
        self.look_at_saver();
    }

    fn finish_download(
        &mut self,
        title: &str,
        result: Result<String, Unsaved>,
        cx: &mut Context<Self>,
    ) {
        match result {
            Ok(name) => {
                if !self.shows_downloads() {
                    self.say(texts::download_done(name), cx);
                }
                if self.device.is_known() {
                    self.look_through_device(cx);
                }
            }
            Err(Unsaved::Stopped) => {}
            Err(why) => {
                log::error!("couldn't download {title}: {why:?}");
                let failed = || texts::download_failed(title).into();
                self.say(reason(&why).map_or_else(failed, SharedString::from), cx);
            }
        }
    }

    /// Shows `items` as if they were being saved.
    #[cfg(feature = "capture")]
    pub fn show_downloads(&mut self, items: &[Media]) {
        let mut all: Vec<_> = self
            .downloads
            .running
            .all()
            .into_iter()
            .rev()
            .cloned()
            .collect();
        all.extend(items.iter().enumerate().map(|(index, media)| Download {
            media: media.clone(),
            saving: Saving::Sound,
            progress: 0.07 + 0.31 * index as f32,
            lost: false,
        }));
        self.downloads.running = Rc::new(Running::new(all));
    }

    /// Shows a song and a video as if they had been saved.
    #[cfg(feature = "capture")]
    pub fn show_saved(&mut self) {
        let names = [
            "Example Artist - Example Song.m4a",
            "Example video title.mp4",
        ];
        let done = names.into_iter().enumerate().map(|(index, name)| Done {
            number: index as u64,
            since: 89 + index as u64,
            path: format!("C:/Example/{name}").into(),
        });
        self.downloads.done = Arc::new(done.collect());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        actions::Action,
        sample,
        saver::{Ended, Saver},
    };
    use core::prelude::v1::test;
    use some_core::music::Song;

    #[test]
    fn what_was_left_behind_is_deleted() {
        let name = format!("some-left-{}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        fs::create_dir_all(&folder).unwrap();
        let file = |name: &str| fs::File::create(folder.join(name)).unwrap();
        drop(file("left"));
        let being_written = file("open");
        clear(&folder, Duration::from_secs(60));
        assert!(folder.join("left").exists());
        clear(&folder, Duration::ZERO);
        assert!(!folder.join("left").exists() && folder.join("open").exists());
        drop(being_written);
        fs::remove_dir_all(folder).unwrap();
    }

    #[gpui_kit::test]
    fn a_video_is_saved_in_the_quality_that_is_picked(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            gpui_kit_material::init(cx);
        });
        let (app, cx) =
            cx.add_window_view(|window, cx| SomeApp::new(sample::services(), window, cx));
        let videos = sample::videos(3);
        let one = Items::new(vec![videos[0].clone()]);
        let picked = |app: &SomeApp| {
            let asking = app.asking.as_ref().unwrap();
            asking.choices.as_ref().unwrap()[asking.picked].lines
        };
        app.update(cx, |app, cx| {
            app.act(Action::AsVideo, one.clone(), cx);
            assert_eq!(app.dialog, None);
            app.set(|settings| (settings.asks_quality, settings.download_quality) = (true, 1440));
            // Only videos have a quality to pick.
            app.act(Action::AsMusic, one.clone(), cx);
            assert_eq!(app.dialog, None);
            app.act(Action::AsVideo, one.clone(), cx);
            assert_eq!(app.dialog, Some(Dialog::Quality));
            assert!(app.asking.as_ref().unwrap().choices.is_none());
        });
        cx.run_until_parked();
        app.update(cx, |app, cx| {
            // The video has no 1440p.
            assert_eq!(picked(app), 1080);
            assert_eq!(
                app.asking.as_ref().unwrap().choices.as_ref().unwrap().len(),
                5
            );
            app.download_asked(cx);
            assert!(app.dialog.is_none() && app.asking.is_none());

            // What several have isn't looked up.
            app.act(Action::AsVideo, videos.clone(), cx);
            assert_eq!(picked(app), 1440);
            assert_eq!(app.asking.as_ref().unwrap().items.len(), 3);

            let gone = Media::Song(Song {
                id: "song-1".into(),
                ..sample::a_song(1)
            });
            app.act(Action::AsVideo, Items::new(vec![gone]), cx);
        });
        cx.run_until_parked();
        app.update(cx, |app, _| {
            assert!(app.dialog.is_none() && app.asking.is_none());
            assert_eq!(app.message.as_deref(), Some("This song has no video."));
        });
    }

    #[gpui_kit::test]
    fn what_is_saved_is_shown_and_its_end_is_said(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            gpui_kit_material::init(cx);
        });
        let services = sample::services();
        // It never begins, so that everything stays as it is here.
        let saver = Arc::new(Saver::new(services.source.clone(), |_| None, None));
        let (app, cx) = cx.add_window_view(|window, cx| SomeApp::new(services, window, cx));
        let songs = sample::songs(6);
        let fitting = |app: &SomeApp, items: &[Media]| {
            Action::AsMusic.fitting(items, &app.library, &app.downloads.running)
        };
        app.update(cx, |app, cx| {
            app.services.saver = Some(saver.clone());
            app.act(Action::AsMusic, songs.clone(), cx);
            // Once is enough.
            app.act(Action::AsMusic, songs.clone(), cx);
            assert_eq!(saver.state().running.len(), 6);
            assert_eq!(app.downloads.running.progress(&songs[0]), Some(0.));
            assert_eq!(app.downloads.running.all()[0].media, songs[5]);
            assert_eq!(fitting(app, &songs), Some(Action::NotMusic));
            let last = Items::new(vec![songs[5].clone()]);
            app.act(Action::NotMusic, last.clone(), cx);
            assert_eq!(app.downloads.running.progress(&songs[5]), None);
            assert_eq!(fitting(app, &last), Some(Action::AsMusic));

            let mut ends = |result| {
                let ended = Ended {
                    media: songs[0].clone(),
                    saving: Saving::Sound,
                    result,
                };
                let state = State {
                    ended: vec![ended],
                    ..State::default()
                };
                app.saves_are(state, cx);
                app.message.clone().unwrap()
            };
            assert_eq!(ends(Ok("Example".into())), "Downloaded Example");
            assert_eq!(ends(Err(Unsaved::NoVideo)), "This song has no video.");
            let failed = ends(Err(Unsaved::Other("full".into())));
            assert_eq!(failed, texts::download_failed(songs[0].title()));
            assert!(app.downloads.running.all().is_empty());
        });

        let stream = sample::streams(1);
        let local = sample::device_songs(1);
        app.update(cx, |app, cx| {
            assert_eq!(fitting(app, &stream), None);
            assert_eq!(fitting(app, &local), None);
            app.act(Action::AsMusic, stream, cx);
            let message = app.message.clone().unwrap();
            assert_eq!(message, "Live streams can't be downloaded.");
        });
    }
}
