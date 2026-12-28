//! The files that links lead to, which the core's downloader brings here, and what the user does with them.

use std::{
    collections::HashSet,
    fs::{self, File, TryLockError},
    io, mem,
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};

use gpui_kit::*;
use some_core::{
    Linked, Saving,
    downloader::{Choice, Download, Downloader, Home, Pick, Quality, Stage, State, Wish, links},
    place_file,
    youtube::Video,
};

use crate::{
    app::{Dialog, Lead, Page, SomeApp, Tab},
    arrivals::destination,
    browser, computer,
    feeds::away,
    files::{form, is_same_drive},
    language::texts,
    local,
    media::{Items, Media},
    system,
};

/// Where the files of this app go.
struct Folders {
    /// Locked for as long as this process has the downloads, which only one can have at a time
    _own: File,
}

impl Home for Folders {
    fn parts(&self) -> PathBuf {
        // Not among the other parts, which are deleted when the app starts.
        let own = local_folder().join("parts");
        match dirs::download_dir() {
            // From one drive to another a large file is copied, which takes long.
            Some(folder) if !is_same_drive(&folder, &own) => folder,
            _ => own,
        }
    }

    fn place(&self, part: &Path, name: &str, made: Option<Saving>) -> io::Result<PathBuf> {
        let folder = match made {
            Some(saving) => computer::save_folder(saving),
            None => destination(name).0,
        };
        let folder = folder.ok_or_else(|| io::Error::other("there is no folder for it"))?;
        let path = place_file(part, &folder, name)?;
        if made.is_none() {
            mark(&path);
        }
        Ok(path)
    }
}

/// Where it is kept what there is to download. It stays on this computer, as the files do.
fn local_folder() -> PathBuf {
    let folder = dirs::data_local_dir().unwrap_or_else(std::env::temp_dir);
    // While the app is worked on it is open beside the installed one.
    let name = match cfg!(debug_assertions) {
        true => "downloads debug",
        false => "downloads",
    };
    folder.join("Some").join(name)
}

/// Has Windows know that the file at `path` came from the internet, as browsers do: it then looks at a
/// program before it runs. Not every drive can hold that.
fn mark(path: &Path) {
    let mut stream = path.as_os_str().to_owned();
    stream.push(":Zone.Identifier");
    // Not from where: the file may be given to somebody else.
    if let Err(error) = fs::write(stream, "[ZoneTransfer]\r\nZoneId=3\r\n") {
        log::warn!("couldn't mark a download: {error}");
    }
}

/// The downloader with what it had to do when the app was closed. While another process of the app still
/// has it, this waits for as long as `waits` says so.
pub fn open(mut waits: impl FnMut() -> bool) -> Option<Downloader> {
    let folder = local_folder();
    let own = fs::create_dir_all(&folder).and_then(|()| File::create(folder.join("lock")));
    let own = own.inspect_err(|error| log::error!("there is nowhere to download to: {error}"));
    let own = own.ok()?;
    loop {
        match own.try_lock() {
            Ok(()) => return Some(Downloader::new(folder, Folders { _own: own })),
            Err(TryLockError::WouldBlock) if waits() => thread::sleep(Duration::from_millis(20)),
            Err(error) => {
                log::warn!("another Some has the downloads: {error}");
                return None;
            }
        }
    }
}

/// The same, for as long as another process may take to let go of it.
pub fn open_soon() -> Option<Downloader> {
    let since = Instant::now();
    open(|| since.elapsed() < Duration::from_secs(10))
}

/// `wish` with the `quality` from Settings, if none was picked for it. It says nothing of other files.
pub fn as_set(mut wish: Wish, quality: u32) -> Wish {
    wish.pick.get_or_insert(Pick {
        lines: quality,
        sound: None,
    });
    wish
}

/// What is asked about a video before it is downloaded. Its name is typed.
#[derive(Clone, Debug, PartialEq)]
pub struct Choosing {
    pub id: String,
    /// The places of the picked ones
    pub quality: usize,
    pub sound: usize,
    pub saving: Saving,
}

#[derive(Default)]
pub struct LinkDownloads {
    pub state: State,
    /// Whose end hasn't been said yet
    going: HashSet<String>,
    /// Those that the user wanted just now, and is asked about if they are videos
    wanted: Vec<String>,
    /// The one whose dialog is open
    pub choosing: Option<Choosing>,
    /// The one that is to be canceled if the user is sure
    pub leaving: Option<String>,
    /// Whether the computer is kept awake for them
    awake: bool,
    watching: Option<Task<()>>,
}

impl LinkDownloads {
    pub fn get(&self, id: &str) -> Option<&Download> {
        self.state.downloads.iter().find(|it| it.id == id)
    }

    /// The qualities of the video that is asked about.
    pub fn qualities(&self) -> &[Quality] {
        let download = self.choosing.as_ref().and_then(|it| self.get(&it.id));
        let video = download.and_then(|download| download.video.as_ref());
        video.map_or(&[], |video| &video.qualities)
    }
}

impl SomeApp {
    /// Follows the downloads, from now on.
    pub fn follow_downloads(&mut self, cx: &mut Context<Self>) {
        let Some(downloader) = self.services.downloader.clone() else {
            return;
        };
        let window = self.window;
        self.downloader.watching = Some(cx.spawn(async move |app, cx| {
            let mut now = downloader.state();
            loop {
                let (seen, state) = now;
                let updated = cx.update_window(window, |_, window, cx| {
                    app.update(cx, |app, cx| app.downloads_are(state, window, cx))
                });
                if !matches!(updated, Ok(Ok(()))) {
                    return;
                }
                let downloader = downloader.clone();
                let Some(next) = away(cx, move || downloader.state_after(seen)).await else {
                    return;
                };
                now = next;
            }
        }));
    }

    /// Shows how the downloads are, asks what has to be asked, and says what the user would otherwise
    /// miss.
    pub fn downloads_are(&mut self, state: State, window: &mut Window, cx: &mut Context<Self>) {
        let before = mem::replace(&mut self.downloader.state, state);
        let LinkDownloads {
            state,
            going,
            wanted,
            choosing,
            leaving,
            ..
        } = &mut self.downloader;
        let stage = |id: &str| {
            let download = state.downloads.iter().find(|it| it.id == id);
            download.map(|download| download.stage.clone())
        };
        let mut ended = Vec::new();
        for download in &state.downloads {
            if download.stage.is_active() {
                going.insert(download.id.clone());
            } else if let Stage::Done(_) | Stage::Failed(_) = download.stage
                && going.remove(&download.id)
            {
                ended.push(download.clone());
            }
        }
        // One that was just added isn't in a state from before it yet.
        wanted
            .retain(|id| stage(id).is_none_or(|it| matches!(it, Stage::Looking | Stage::Choosing)));
        if choosing
            .as_ref()
            .is_some_and(|it| stage(&it.id) != Some(Stage::Choosing))
        {
            // It is being looked at once more, or was taken back.
            *choosing = None;
            self.dialog = self.dialog.filter(|it| *it != Dialog::DownloadVideo);
        }
        // One that is there by now has nothing left to lose.
        let is_done = |id: &String| matches!(stage(id), None | Some(Stage::Done(_)));
        if leaving.as_ref().is_some_and(is_done) {
            *leaving = None;
            self.dialog = self.dialog.filter(|it| *it != Dialog::DropDownload);
        }
        let next = self.downloader.wanted.iter().find(|id| {
            let download = self.downloader.get(id);
            download.is_some_and(|it| it.stage == Stage::Choosing)
        });
        if self.dialog.is_none()
            && let Some(id) = next.cloned()
        {
            self.choose_download(&id, window, cx);
            if !window.is_window_active() {
                window.activate_window();
                system::call_attention(window);
            }
        }

        let is_moving = |it: &Download| matches!(it.stage, Stage::Running | Stage::Joining);
        let awake = self.downloader.state.downloads.iter().any(is_moving);
        if mem::replace(&mut self.downloader.awake, awake) != awake {
            system::keep_awake(awake);
        }

        let shown = self.shows_downloads();
        let mut in_library = false;
        for download in &ended {
            let message = match &download.stage {
                Stage::Done(path) => {
                    in_library |= form(path).is_some();
                    texts::download_done(&download.name)
                }
                _ => texts::download_failed(&download.name),
            };
            if !shown {
                self.say_of_downloads(message, cx);
            }
        }
        if in_library && self.device.is_known() {
            self.look_through_device(cx);
        }
        // How fast something is doesn't matter to another page.
        let stages = |state: &State| -> Vec<_> {
            let each = state.downloads.iter();
            each.map(|it| (it.id.clone(), it.stage.clone())).collect()
        };
        if shown || stages(&before) != stages(&self.downloader.state) {
            cx.notify();
        }
    }

    pub fn say_of_downloads(&mut self, message: impl Into<SharedString>, cx: &mut Context<Self>) {
        let long = Duration::from_secs(4);
        self.say_for(long, message, Some(Lead::Downloads), cx);
    }

    /// Whether the downloads are on screen.
    pub fn shows_downloads(&self) -> bool {
        !self.player_open && self.pages.last() == Some(&Page::Downloader)
    }

    /// Opens the page of the downloads over its tab. From then on the browser's extension reaches the app.
    pub fn open_downloads(&mut self, cx: &mut Context<Self>) {
        self.go_to_root(Tab::Tools);
        self.open(Page::Downloader);
        if self.services.downloader.is_some() {
            cx.spawn(async move |_, cx| {
                if let Err(error) = away(cx, browser::introduce).await {
                    log::error!("the browser's extension can't reach the app: {error}");
                }
            })
            .detach();
        }
    }

    /// Downloads what is typed in the page's field.
    pub fn download_typed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let typed = self.link_input.read(cx).value();
        if self.download_links(&typed, cx) {
            self.link_input
                .update(cx, |input, cx| input.set_value("", window, cx));
        }
    }

    /// Puts what was copied in the page's field, as if that had the keyboard. It is downloaded once the
    /// user says so.
    pub fn paste_link(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let copied = cx.read_from_clipboard().and_then(|it| it.text());
        let typed = self.link_input.read(cx).value();
        // Several links can be on lines of their own, which the field has only one of.
        let words = typed.split_whitespace();
        let copied = copied.unwrap_or_default();
        let all: Vec<_> = words.chain(copied.split_whitespace()).collect();
        self.link_input
            .update(cx, |input, cx| input.set_value(all.join(" "), window, cx));
        self.type_in(self.link_input.focus_handle(cx));
        cx.notify();
    }

    /// Downloads what the links in `typed` lead to, and says whether there are any.
    fn download_links(&mut self, typed: &str, cx: &mut Context<Self>) -> bool {
        let links = links(typed);
        let mut is_link = false;
        for url in links {
            if let Some(linked) = Linked::read(&url) {
                self.download_linked(linked, cx);
                is_link = true;
                continue;
            }
            let wish = Wish {
                url,
                ..Wish::default()
            };
            is_link |= match self.settings.asks_quality {
                true => self.ask_for(wish),
                false => self.fetch(wish),
            };
        }
        if !is_link {
            self.say(texts::downloader_no_link(), cx);
        }
        is_link
    }

    /// Downloads the song or the video of YouTube that was `linked`, as from its menu.
    fn download_linked(&mut self, linked: Linked, cx: &mut Context<Self>) {
        let source = self.services.source.clone();
        cx.spawn(async move |app, cx| {
            let found = away(cx, move || match linked {
                Linked::Song(id) => Ok((Media::Song(source.song(&id)?), Saving::Sound)),
                Linked::Video(id) => {
                    let stream = source.stream(&id)?;
                    let video = Video {
                        thumbnail: Some(format!("https://i.ytimg.com/vi/{id}/hqdefault.jpg")),
                        id,
                        title: stream.title,
                        channel: stream.channel,
                        live: stream.live,
                        ..Video::default()
                    };
                    Ok((Media::Video(video), Saving::Video))
                }
            });
            let found: some_core::Result<_> = found.await;
            let _ = app.update(cx, |app, cx| {
                match found {
                    Ok((media, saving)) => app.download(&Items::new(vec![media]), saving, cx),
                    Err(error) => {
                        log::warn!("couldn't look at a link to download: {error}");
                        app.say(texts::load_failed(), cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Downloads what is wished for. Says whether it can be.
    pub fn fetch(&mut self, wish: Wish) -> bool {
        let Some(downloader) = &self.services.downloader else {
            return false;
        };
        let wish = as_set(wish, self.settings.download_quality);
        downloader.add(wish).is_some()
    }

    /// Downloads what is wished for, and asks what of it if it is a video. Says whether it can be.
    fn ask_for(&mut self, wish: Wish) -> bool {
        let Some(downloader) = &self.services.downloader else {
            return false;
        };
        let id = downloader.add(wish);
        let is_there = id.is_some();
        self.downloader.wanted.extend(id);
        is_there
    }

    /// Asks what of the video that the download `id` is to download.
    pub fn choose_download(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(download) = self.downloader.get(id) else {
            return;
        };
        let Some(video) = &download.video else {
            return;
        };
        let most = self.settings.download_quality;
        let qualities = &video.qualities;
        let fits = qualities.iter().position(|quality| quality.lines <= most);
        let quality = fits.unwrap_or(qualities.len().saturating_sub(1));
        let name = Path::new(&download.name).file_stem();
        let name = name.unwrap_or_default().to_string_lossy().into_owned();
        self.downloader.choosing = Some(Choosing {
            id: id.to_owned(),
            quality,
            sound: 0,
            saving: Saving::Video,
        });
        let nothing = Items::default();
        self.ask_name(Dialog::DownloadVideo, nothing, name.into(), window, cx);
    }

    /// Forgets the video that was asked about, if its dialog was closed without an answer. Called once
    /// in every frame.
    pub fn look_at_choice(&mut self) {
        if self.dialog != Some(Dialog::DownloadVideo)
            && let Some(choosing) = self.downloader.choosing.take()
        {
            self.remove_download(&choosing.id);
        }
        if self.dialog != Some(Dialog::DropDownload) {
            self.downloader.leaving = None;
        }
    }

    /// Downloads the video that was asked about as it was picked. On another page it says so, and leads
    /// to the downloads.
    pub fn download_chosen(&mut self, cx: &mut Context<Self>) {
        let Some(name) = self.typed_name(cx) else {
            return;
        };
        self.dialog = None;
        let Some(choosing) = self.downloader.choosing.take() else {
            return;
        };
        let choice = Choice {
            name: name.to_string(),
            quality: choosing.quality,
            sound: choosing.sound,
            saving: choosing.saving,
        };
        if let Some(downloader) = &self.services.downloader {
            downloader.choose(&choosing.id, choice);
        }
        if !self.shows_downloads() {
            self.say_of_downloads(texts::downloader_started(1), cx);
        }
    }

    /// Changes what is picked in the dialog about a video.
    pub fn pick_choice(&mut self, pick: impl FnOnce(&mut Choosing)) {
        if let Some(choosing) = &mut self.downloader.choosing {
            let before = choosing.quality;
            pick(choosing);
            if choosing.quality != before {
                // Another quality may have other sounds.
                choosing.sound = 0;
            }
        }
    }

    pub fn pause_download(&self, id: &str) {
        if let Some(downloader) = &self.services.downloader {
            downloader.pause(id);
        }
    }

    /// Goes on with the download `id`, or tries it again.
    pub fn resume_download(&self, id: &str) {
        if let Some(downloader) = &self.services.downloader {
            downloader.resume(id);
        }
    }

    /// Takes the download `id` off the list. What has come of it is deleted, unless it is all there.
    pub fn remove_download(&mut self, id: &str) {
        self.downloader.going.remove(id);
        if let Some(downloader) = &self.services.downloader {
            downloader.remove(id);
        }
    }

    /// Cancels the download `id`, once the user is sure if something of it would be lost.
    pub fn drop_download(&mut self, id: &str) {
        let is_lost = |it: &Download| it.got > 0 && !matches!(it.stage, Stage::Done(_));
        if self.downloader.get(id).is_some_and(is_lost) {
            self.downloader.leaving = Some(id.to_owned());
            self.ask(Dialog::DropDownload);
        } else {
            self.remove_download(id);
        }
    }

    /// Takes the downloads that are done off the list. Their files stay.
    pub fn clear_downloads(&mut self) {
        let done = self.downloader.state.downloads.iter();
        let done = done.filter(|it| matches!(it.stage, Stage::Done(_)));
        for id in done.map(|it| it.id.clone()).collect::<Vec<_>>() {
            self.remove_download(&id);
        }
    }

    /// Plays the file at `path`, or opens it in what Windows has for it.
    pub fn open_downloaded(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        cx.spawn(async move |app, cx| {
            let file = path.clone();
            let found = away(cx, move || (file.exists(), local::read_one(&file))).await;
            let _ = app.update(cx, |app, cx| match found {
                (false, _) => app.say(texts::downloader_gone(), cx),
                (_, Some(Media::Song(song))) => app.play_song(song, cx),
                (_, Some(Media::Video(video))) => app.play_video(video, cx),
                _ => cx.open_with_system(&path),
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{sample, theme};
    use core::prelude::v1::test;

    #[test]
    fn a_file_is_marked_as_from_the_internet() {
        let file = std::env::temp_dir().join(format!("some-marked-{}.txt", std::process::id()));
        fs::write(&file, "example").unwrap();
        mark(&file);
        let mut stream = file.clone().into_os_string();
        stream.push(":Zone.Identifier");
        assert!(fs::read_to_string(stream).unwrap().contains("ZoneId=3"));
        assert_eq!(fs::read_to_string(&file).unwrap(), "example");
        fs::remove_file(file).unwrap();
    }

    /// The app with the first of the made-up downloads being `wanted` just now.
    fn open(cx: &mut TestAppContext) -> (Entity<SomeApp>, &mut VisualTestContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            gpui_kit_material::init(cx);
            theme::init(theme::Mode::Dark, cx);
        });
        cx.add_window_view(|window, cx| SomeApp::new(sample::services(), window, cx))
    }

    fn update(
        app: &Entity<SomeApp>,
        cx: &mut VisualTestContext,
        change: impl FnOnce(&mut SomeApp, &mut Window, &mut Context<SomeApp>),
    ) {
        app.update_in(cx, |app, window, cx| {
            change(app, window, cx);
            cx.notify();
        });
        cx.run_until_parked();
    }

    #[test]
    fn a_video_is_saved_in_the_quality_of_settings() {
        let picked = Pick {
            lines: 480,
            sound: Some("English".into()),
        };
        let wish = |pick| Wish {
            pick,
            ..Wish::default()
        };
        assert_eq!(as_set(wish(None), 720).pick.unwrap().lines, 720);
        assert_eq!(as_set(wish(Some(picked.clone())), 720).pick, Some(picked));
    }

    #[gpui_kit::test]
    fn a_video_is_asked_about_once_it_is_known(cx: &mut TestAppContext) {
        let (app, cx) = open(cx);
        let film = "download-0";
        // Nobody asks about one that was there when the app started.
        update(&app, cx, |app, window, cx| {
            app.downloads_are(sample::downloads(), window, cx);
        });
        app.read_with(cx, |app, _| assert_eq!(app.dialog, None));

        update(&app, cx, |app, window, cx| {
            app.settings.download_quality = 720;
            app.downloader.wanted.push(film.into());
            app.downloads_are(sample::downloads(), window, cx);
        });
        app.read_with(cx, |app, cx| {
            assert_eq!(app.dialog, Some(Dialog::DownloadVideo));
            assert_eq!(app.typed_name(cx).as_deref(), Some("Example film"));
            let choosing = app.downloader.choosing.as_ref().unwrap();
            assert_eq!((choosing.quality, choosing.saving), (1, Saving::Video));
        });
        update(&app, cx, |app, _, _| {
            app.pick_choice(|choosing| choosing.sound = 1);
            app.pick_choice(|choosing| choosing.quality = 0);
            let choosing = app.downloader.choosing.as_ref().unwrap();
            assert_eq!(choosing.sound, 0, "it is of another quality");
        });

        // It is gone, such as from the browser.
        update(&app, cx, |app, window, cx| {
            let mut state = sample::downloads();
            state.downloads.remove(0);
            app.downloads_are(state, window, cx);
        });
        app.read_with(cx, |app, _| {
            assert_eq!((app.dialog, &app.downloader.choosing), (None, &None));
        });
    }

    #[gpui_kit::test]
    fn what_ends_is_said_on_other_pages(cx: &mut TestAppContext) {
        let (app, cx) = open(cx);
        let become_done = |app: &mut SomeApp, window: &mut Window, cx: &mut Context<SomeApp>| {
            app.downloads_are(sample::downloads(), window, cx);
            let mut state = sample::downloads();
            state.downloads[1].stage = Stage::Done("C:/Example/example.iso".into());
            app.downloads_are(state, window, cx);
        };
        update(&app, cx, become_done);
        app.read_with(cx, |app, _| {
            let said = texts::download_done("example-4.2.1-x64.iso");
            assert_eq!(app.message.as_deref(), Some(said.as_str()));
        });
        update(&app, cx, |app, window, cx| {
            app.message = None;
            app.open_downloads(cx);
            become_done(app, window, cx);
        });
        app.read_with(cx, |app, _| assert_eq!(app.message, None));
    }

    #[gpui_kit::test]
    fn a_chosen_video_leads_to_the_downloads(cx: &mut TestAppContext) {
        let (app, cx) = open(cx);
        let choose = |app: &mut SomeApp, window: &mut Window, cx: &mut Context<SomeApp>| {
            app.downloads_are(sample::downloads(), window, cx);
            app.choose_download("download-0", window, cx);
            app.download_chosen(cx);
            assert_eq!(app.dialog, None);
        };
        update(&app, cx, |app, window, cx| {
            choose(app, window, cx);
            assert_eq!(
                app.message.as_deref(),
                Some(texts::downloader_started(1).as_str())
            );
            app.message = None;
            app.open_downloads(cx);
            choose(app, window, cx);
            assert_eq!(app.message, None, "it is seen there");
        });
    }

    #[gpui_kit::test]
    fn nothing_that_has_come_is_lost_by_a_slip(cx: &mut TestAppContext) {
        let (app, cx) = open(cx);
        update(&app, cx, |app, window, cx| {
            app.downloads_are(sample::downloads(), window, cx);
            app.drop_download("download-6");
            assert_eq!(app.dialog, None, "nothing of it has come yet");
            app.drop_download("download-9");
            assert_eq!(app.dialog, None, "its file stays");
            app.drop_download("download-1");
        });
        app.read_with(cx, |app, _| {
            assert_eq!(app.dialog, Some(Dialog::DropDownload));
        });
        update(&app, cx, |app, window, cx| {
            let mut state = sample::downloads();
            state.downloads[1].stage = Stage::Done("C:/Example/example.iso".into());
            app.downloads_are(state, window, cx);
            assert_eq!(app.dialog, None, "all of it is there");
        });
    }

    #[gpui_kit::test]
    fn a_pasted_link_is_asked_about_if_settings_say_so(cx: &mut TestAppContext) {
        let (app, cx) = open(cx);
        let folder = std::env::temp_dir().join(format!("some-asked-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let own = File::create(folder.join("lock")).unwrap();
        let downloader = Downloader::new(&folder, Folders { _own: own });
        update(&app, cx, |app, _, cx| {
            app.services.downloader = Some(downloader.into());
            app.settings.asks_quality = false;
            // Nobody listens there.
            assert!(app.download_links("http://127.0.0.1:1/now.m3u8", cx));
            assert!(app.downloader.wanted.is_empty());
            app.settings.asks_quality = true;
            assert!(app.download_links("http://127.0.0.1:1/asked.m3u8", cx));
            assert_eq!(app.downloader.wanted.len(), 1);
            // The browser has asked already.
            assert!(app.fetch(Wish {
                url: "http://127.0.0.1:1/browser.m3u8".into(),
                ..Wish::default()
            }));
            assert_eq!(app.downloader.wanted.len(), 1);
            app.services.downloader.take().unwrap().close();
        });
        fs::remove_dir_all(folder).unwrap();
    }

    #[gpui_kit::test]
    fn a_pasted_link_waits_in_the_field(cx: &mut TestAppContext) {
        let (app, cx) = open(cx);
        update(&app, cx, |app, _, cx| app.open_downloads(cx));
        let link = |name: &str| format!("https://example.com/{name}.zip");
        let paste = |copied: String, cx: &mut VisualTestContext| {
            cx.write_to_clipboard(ClipboardItem::new_string(copied));
            cx.simulate_keystrokes("ctrl-v");
            cx.run_until_parked();
            app.read_with(cx, |app, cx| {
                // It would say that there is no link if it had tried.
                assert_eq!(app.message, None);
                app.link_input.read(cx).value()
            })
        };
        // The field doesn't have the keyboard before the first one, and has it from then on.
        let both = format!("{}\r\n{}", link("a"), link("b"));
        assert_eq!(paste(both, cx), format!("{} {}", link("a"), link("b")));
        let third = paste(format!(" {}", link("c")), cx);
        let all = ["a", "b", "c"].map(link).join(" ");
        assert_eq!(third, all);
        assert_eq!(links(&third).len(), 3);
    }

    #[gpui_kit::test]
    fn links_to_youtube_are_downloaded_as_ever(cx: &mut TestAppContext) {
        let (app, cx) = open(cx);
        update(&app, cx, |app, _, cx| {
            app.settings.asks_quality = true;
            assert!(app.download_links("https://youtu.be/a-Video_123", cx));
        });
        app.read_with(cx, |app, _| assert_eq!(app.dialog, Some(Dialog::Quality)));
    }

    #[gpui_kit::test]
    fn a_video_is_asked_about_after_a_state_from_before_it(cx: &mut TestAppContext) {
        let (app, cx) = open(cx);
        update(&app, cx, |app, window, cx| {
            let state = sample::downloads();
            let film = state
                .downloads
                .iter()
                .find(|it| it.stage == Stage::Choosing);
            app.downloader.wanted.push(film.unwrap().id.clone());
            app.downloads_are(State::default(), window, cx);
            assert_eq!(app.dialog, None);
            app.downloads_are(state, window, cx);
            assert_eq!(app.dialog, Some(Dialog::DownloadVideo));
        });
    }
}
