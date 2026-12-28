//! What the app is started with: files, such as from "Open with" in the Explorer, or a link to YouTube
//! or YouTube Music from the terminal.
//!
//! One Some is open at a time. Another one that is started hands that to the first over a named pipe,
//! and ends.

use std::{
    ffi::{OsStr, OsString},
    fs::{File, OpenOptions},
    io::{self, Read, Write},
    iter,
    os::windows::{
        ffi::{OsStrExt, OsStringExt},
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    path::{self, Path, PathBuf},
    thread,
    time::Duration,
};

use async_channel::{Receiver, Sender};
use gpui_kit::*;
use some_core::{Linked, Listed, youtube::Playlist};
use windows::{
    Win32::{
        Foundation::{ERROR_FILE_NOT_FOUND, ERROR_PIPE_BUSY, HANDLE, INVALID_HANDLE_VALUE},
        Storage::FileSystem::{FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_INBOUND},
        System::Pipes::{
            ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_READMODE_BYTE,
            PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_WAIT, WaitNamedPipeW,
        },
        UI::WindowsAndMessaging::AllowSetForegroundWindow,
    },
    core::HSTRING,
};

use crate::{
    app::{Player, SomeApp},
    feeds::away,
    files::{Form, form},
    host,
    language::texts,
    local,
    media::{Items, Media},
    source::{About, Query},
    system,
};

/// The Explorer starts the app once for each file that is picked. Those that come this soon after
/// each other were picked together.
const TOGETHER: Duration = Duration::from_millis(200);
/// How often, and with what rests, another Some is tried while it listens to somebody else.
const TRIES: u32 = 100;
const REST: Duration = Duration::from_millis(20);

/// What stands before that which is to be played rather than only opened. Alone it asks for any music.
const PLAY: &str = "--play";

/// Shows the downloads. Windows starts the app with it when a notification is pressed.
pub const DOWNLOADS: &str = "--downloads";

/// Has the one that listens stop that, which also ends a Some without a window.
pub const LEAVE: &str = "--leave";

/// What the app was started with.
pub fn given() -> Vec<OsString> {
    let given: Vec<_> = std::env::args_os().skip(1).collect();
    match &given[..] {
        [only] if only == DOWNLOADS => host::to_open(),
        _ => given.into_iter().filter_map(whole).collect(),
    }
}

/// What the window opens for if the app is started with what is `given`: what that is to be played in, as
/// far as links and the endings of files tell.
pub fn starts(given: &[OsString]) -> Option<Player> {
    if !given.iter().any(|it| it == PLAY) {
        return None;
    }
    if given.iter().all(|it| it == PLAY) {
        return Some(Player::Music);
    }
    let player = |music| if music { Player::Music } else { Player::Video };
    if let Some(linked) = given.iter().find_map(|it| link(it, Linked::read)) {
        return Some(player(matches!(linked, Linked::Song(_))));
    }
    if let Some(listed) = given.iter().find_map(|it| link(it, Listed::read)) {
        return Some(player(listed.music));
    }
    // The first one says it for all, as when they are opened.
    let playable = given.iter().filter_map(|it| {
        let form = form(Path::new(it)).filter(|form| *form != Form::Picture)?;
        Some((it.to_string_lossy(), form))
    });
    let (_, form) = playable.min_by(|(a, _), (b, _)| system::compare(a, b))?;
    Some(player(form == Form::Song))
}

/// `given` as it is understood from anywhere. A file can be named from a folder that only this process
/// is in.
fn whole(given: OsString) -> Option<OsString> {
    let is_link = link(&given, Linked::read).is_some() || link(&given, Listed::read).is_some();
    if is_link || given == PLAY {
        return Some(given);
    }
    path::absolute(given).ok().map(PathBuf::into_os_string)
}

/// What `given` leads to, if it is a link that `read` knows.
fn link<T>(given: &OsStr, read: fn(&str) -> Option<T>) -> Option<T> {
    given.to_str().and_then(read)
}

/// What the pipe is called. It is of the user's own data, which only one Some may have open.
pub fn pipe() -> String {
    let folder = dirs::data_dir().unwrap_or_default();
    // While the app is worked on it is open beside the installed one.
    let build = if cfg!(debug_assertions) { " debug" } else { "" };
    // A pipe's name can have anything in it but this.
    let folder = folder.to_string_lossy().replace('\\', "/");
    format!(r"\\.\pipe\Some{build} {folder}")
}

/// Tells what this Some and those started later are to open, or hands what is `given` to the one that is
/// open already, for which there is `None`. That one comes to the front even without any.
pub fn claim(pipe: &str, given: Vec<OsString>) -> Option<Receiver<Vec<OsString>>> {
    let (tell, told) = async_channel::unbounded();
    match listen(pipe) {
        Ok(listener) => {
            attend(listener, tell.clone());
        }
        Err(_) => match hand(pipe, &given) {
            Ok(()) => {
                log::info!("another Some is open and takes it from here");
                return None;
            }
            // It may run as an administrator, whose pipe is closed to others.
            Err(error) => log::warn!("couldn't hand anything to the other Some: {error}"),
        },
    }
    if !given.is_empty() {
        _ = tell.try_send(given);
    }
    Some(told)
}

/// Tells what others hand over at `pipe`, unless somebody else is told of it already.
pub fn hear(pipe: &str) -> Option<Receiver<Vec<OsString>>> {
    let (tell, told) = async_channel::unbounded();
    attend(listen(pipe).ok()?, tell);
    Some(told)
}

/// Stops hearing what is handed over at `pipe`, and gives what was `told` until then.
pub fn rest(pipe: &str, told: &Receiver<Vec<OsString>>) -> Vec<Vec<OsString>> {
    let mut last = Vec::new();
    match hand(pipe, &[LEAVE.into()]) {
        // Nobody tells anything after that.
        Ok(()) => last.extend(iter::from_fn(|| told.recv_blocking().ok())),
        Err(_) => last.extend(iter::from_fn(|| told.try_recv().ok())),
    }
    last.retain(|given| !is_to_leave(given));
    last
}

/// Whether what is `given` asks to leave.
pub fn is_to_leave(given: &[OsString]) -> bool {
    matches!(given, [only] if only == LEAVE)
}

/// Whether somebody listens at `pipe`.
pub fn is_there(pipe: &str) -> bool {
    // SAFETY: the name outlives the call, which only waits for as long as it is told.
    unsafe { WaitNamedPipeW(&HSTRING::from(pipe), 1) }.as_bool()
        || io::Error::last_os_error().raw_os_error() != Some(ERROR_FILE_NOT_FOUND.0 as i32)
}

/// Listens to others in a thread of its own.
fn attend(listener: File, tell: Sender<Vec<OsString>>) {
    let listening = thread::Builder::new()
        .name("handed over".into())
        .spawn(move || take(listener, &tell));
    if let Err(error) = listening {
        log::warn!("nothing can be handed to this Some: {error}");
    }
}

/// The pipe named `pipe`, unless another Some has it.
fn listen(pipe: &str) -> windows::core::Result<File> {
    // SAFETY: the name outlives the call, and the handle is new and no one else's.
    unsafe {
        let handle = CreateNamedPipeW(
            &HSTRING::from(pipe),
            PIPE_ACCESS_INBOUND | FILE_FLAG_FIRST_PIPE_INSTANCE,
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
            1,
            0,
            0x1_0000,
            0,
            None,
        );
        if handle == INVALID_HANDLE_VALUE {
            return Err(windows::core::Error::from_thread());
        }
        Ok(File::from(OwnedHandle::from_raw_handle(handle.0)))
    }
}

/// Tells of all that others hand over, for as long as somebody wants to know, or until it is to leave.
fn take(mut listener: File, tell: &Sender<Vec<OsString>>) {
    let handle = HANDLE(listener.as_raw_handle());
    loop {
        // It fails if the other was sooner, and what that one says is there all the same.
        // SAFETY: the pipe is open for as long as the file is.
        _ = unsafe { ConnectNamedPipe(handle, None) };
        let mut said = Vec::new();
        match listener.read_to_end(&mut said) {
            Ok(0) => {}
            Ok(_) => {
                let given = read(&said);
                let is_last = is_to_leave(&given);
                if tell.send_blocking(given).is_err() || is_last {
                    return;
                }
            }
            Err(error) => log::warn!("couldn't read what another Some handed over: {error}"),
        }
        // SAFETY: as above.
        if let Err(error) = unsafe { DisconnectNamedPipe(handle) } {
            return log::warn!("nothing can be handed to this Some any more: {error}");
        }
    }
}

/// Gives what is `given` to the Some that listens at `pipe`, and waits until it has all of it.
pub fn hand(pipe: &str, given: &[OsString]) -> io::Result<()> {
    let mut tries = 0;
    let mut other = loop {
        match OpenOptions::new().write(true).open(pipe) {
            Err(error)
                if tries < TRIES && error.raw_os_error() == Some(ERROR_PIPE_BUSY.0 as i32) =>
            {
                tries += 1;
                thread::sleep(REST);
            }
            opened => break opened?,
        }
    };
    // Only who was just started by the user can let another come to the front.
    // SAFETY: it takes nothing but whom, and this is everybody.
    _ = unsafe { AllowSetForegroundWindow(u32::MAX) };
    other.write_all(&written(given))?;
    // For a pipe this waits until all of it was read.
    other.sync_all()
}

/// What is `given` in UTF-16, each ended by a zero and all of them by another.
fn written(given: &[OsString]) -> Vec<u8> {
    let each = given.iter().flat_map(|it| it.encode_wide().chain([0]));
    each.chain([0]).flat_map(u16::to_le_bytes).collect()
}

/// What was given to [`written`].
fn read(said: &[u8]) -> Vec<OsString> {
    let (letters, _) = said.as_chunks();
    let letters: Vec<u16> = letters.iter().copied().map(u16::from_le_bytes).collect();
    letters
        .split(|letter| *letter == 0)
        .filter(|it| !it.is_empty())
        .map(OsString::from_wide)
        .collect()
}

impl SomeApp {
    /// Opens what `told` tells of, and brings the window to the front for it.
    pub fn follow_handed(&mut self, told: Receiver<Vec<OsString>>, cx: &mut Context<Self>) {
        let window = self.window;
        cx.spawn(async move |app, cx| {
            while let Ok(mut given) = told.recv().await {
                if let Some(asked) = host::asked(&given) {
                    let _ = cx.update_window(window, |_, window, cx| {
                        app.update(cx, |app, cx| app.answer_browser(asked, window, cx))
                    });
                    continue;
                }
                let mut asked = Vec::new();
                let shown = cx.update_window(window, |_, window, _| window.activate_window());
                if shown.is_err() {
                    break;
                }
                loop {
                    let known = given.len();
                    if known > 0 {
                        cx.background_executor().timer(TOGETHER).await;
                    }
                    while let Ok(more) = told.try_recv() {
                        match host::asked(&more) {
                            Some(it) => asked.push(it),
                            None => given.extend(more),
                        }
                    }
                    if given.len() == known {
                        break;
                    }
                }
                let _ = cx.update_window(window, |_, window, cx| {
                    app.update(cx, |app, cx| {
                        app.open_given(given, window, cx);
                        for it in asked {
                            app.answer_browser(it, window, cx);
                        }
                    })
                });
            }
        })
        .detach();
    }

    /// Opens the link that is `given`, or else the files. If it is to be played, a video takes the whole
    /// screen, and music the small window.
    fn open_given(
        &mut self,
        mut given: Vec<OsString>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let plays = given.iter().any(|it| it == PLAY);
        given.retain(|it| it != PLAY);
        self.staged = plays;
        if plays && given.is_empty() {
            self.play_something(cx);
        } else if let Some(linked) = given.iter().find_map(|it| link(it, Linked::read)) {
            self.open_link(linked, window, cx);
        } else if let Some(listed) = given.iter().find_map(|it| link(it, Listed::read)) {
            self.open_listed(listed, window, cx);
        } else {
            self.open_files(given.into_iter().map(PathBuf::from).collect(), cx);
        }
    }

    /// Opens the page of the album or the playlist that `listed` leads to, or plays that.
    fn open_listed(&mut self, listed: Listed, window: &mut Window, cx: &mut Context<Self>) {
        self.close_search(window, cx);
        if !listed.music {
            // The page learns the rest with the videos.
            let list = Playlist {
                id: listed.id,
                ..Playlist::default()
            };
            return self.open_list(&Media::Videos(list), cx);
        }
        // With its songs YouTube Music doesn't say what it is called, which YouTube does.
        let source = self.services.source.clone();
        self.gathering = Some(cx.spawn(async move |app, cx| {
            let query = Query::Playlist(listed.id);
            let answer = away(cx, move || source.part(&query, None)).await;
            let _ = app.update(cx, |app, cx| {
                match answer.map(|part| part.about) {
                    Ok(Some(About::Playlist(list))) => {
                        app.open_list(&Media::Music(list.into()), cx)
                    }
                    answer => {
                        if let Err(error) = answer {
                            log::warn!("couldn't get the playlist of a link: {error}");
                        }
                        app.miss(texts::playlist_load_error(), cx);
                    }
                }
                cx.notify();
            });
        }));
    }

    fn open_list(&mut self, list: &Media, cx: &mut Context<Self>) {
        if self.staged {
            self.play_list(list, false, cx);
        } else if let Some(page) = list.page() {
            self.grow(cx);
            self.open(page);
        }
    }

    /// Plays `files` in the order of their names. If there are both, the first one says whether it is
    /// the songs or the videos.
    fn open_files(&mut self, mut files: Vec<PathBuf>, cx: &mut Context<Self>) {
        if files.is_empty() {
            return;
        }
        files.sort_by(|a, b| system::compare(&a.to_string_lossy(), &b.to_string_lossy()));
        self.gathering = Some(cx.spawn(async move |app, cx| {
            let read = move || {
                files
                    .iter()
                    .filter_map(|file| local::read_one(file))
                    .collect()
            };
            let found: Vec<Media> = away(cx, read).await;
            let _ = app.update(cx, |app, cx| {
                if found.is_empty() {
                    app.miss(texts::media_closed(), cx);
                } else {
                    app.play_all(&Items::new(found), false, cx);
                }
                cx.notify();
            });
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{app::Page, sample, small::Small, theme};
    use core::prelude::v1::test;

    #[test]
    fn what_is_given_is_understood_anywhere() {
        for it in [
            "https://youtu.be/a-Video_123",
            "https://music.youtube.com/playlist?list=PLa&si=xyz",
            PLAY,
        ] {
            assert_eq!(whole(it.into()), Some(it.into()));
        }
        let here = std::env::current_dir().unwrap();
        let file = whole("song.mp3".into()).unwrap();
        assert_eq!(file, here.join("song.mp3").into_os_string());
    }

    #[test]
    fn the_window_opens_for_what_is_played() {
        let starts = |given: &[&str]| {
            let given: Vec<_> = given.iter().map(OsString::from).collect();
            starts(&given)
        };
        let (music, video) = (Some(Player::Music), Some(Player::Video));
        assert_eq!(starts(&[PLAY, "https://youtu.be/a-Video_123"]), video);
        for link in ["watch?v=a-Video_123", "playlist?list=PLa"] {
            let of = |host: &str| starts(&[PLAY, &format!("https://{host}/{link}")]);
            assert_eq!(of("music.youtube.com"), music);
            assert_eq!(of("www.youtube.com"), video);
        }
        assert_eq!(starts(&[PLAY, r"C:\b.mp4", r"C:\a.mp3"]), music);
        assert_eq!(starts(&[PLAY, r"C:\b.mp3", r"C:\a.mp4"]), video);
        assert_eq!(starts(&[PLAY]), music);
        // It is opened as always.
        assert_eq!(starts(&[r"C:\a.mp3"]), None);
        assert_eq!(starts(&[]), None);
    }

    #[test]
    fn another_some_hands_over_what_it_is_given() {
        let pipe = format!(r"\\.\pipe\Some test {}", std::process::id());
        let first = vec![OsString::from(r"C:\Music\a.mp3")];
        let told = claim(&pipe, first.clone()).expect("there is no other");
        assert_eq!(told.recv_blocking().unwrap(), first);
        let files = [r"D:\Some folder\şarkı 🎵.mp3", r"D:\Some folder\b.flac"];
        let files = files.map(OsString::from).to_vec();
        assert!(claim(&pipe, files.clone()).is_none());
        assert_eq!(told.recv_blocking().unwrap(), files);
        // Without anything it only comes to the front.
        assert!(claim(&pipe, Vec::new()).is_none());
        assert!(told.recv_blocking().unwrap().is_empty());
    }

    #[test]
    fn nothing_is_lost_when_somebody_leaves() {
        let pipe = format!(r"\\.\pipe\Some leaving test {}", std::process::id());
        assert!(!is_there(&pipe));
        let told = hear(&pipe).unwrap();
        assert!(is_there(&pipe) && hear(&pipe).is_none());
        let files = vec![OsString::from(r"C:\Music\a.mp3")];
        hand(&pipe, &files).unwrap();
        assert_eq!(rest(&pipe, &told), [files]);
        assert!(!is_there(&pipe));
        let gone = hand(&pipe, &[]).unwrap_err();
        assert_eq!(gone.kind(), io::ErrorKind::NotFound);
        assert!(hear(&pipe).is_some(), "somebody else can listen now");
    }

    #[gpui_kit::test]
    fn files_play_in_the_order_of_their_names(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            gpui_kit_material::init(cx);
            theme::init(theme::Mode::Dark, cx);
        });
        let (app, cx) =
            cx.add_window_view(|window, cx| SomeApp::new(sample::services(), window, cx));
        let media = Path::new(env!("CARGO_MANIFEST_DIR")).join("../core/tests/data");
        let mut open = |names: &[&str]| {
            let files = names.iter().map(|name| media.join(name)).collect();
            app.update(cx, |app, cx| app.open_files(files, cx));
            cx.run_until_parked();
        };
        open(&["song.opus", "master.m3u8", "song.flac", "song.mp3"]);
        open(&["master.m3u8", "gone.mp3"]);
        app.read_with(cx, |app, _| {
            // What can't be played leaves the rest alone.
            assert_eq!(app.message.as_deref(), Some(texts::media_closed()));
            let queue = &app.deck.queue;
            assert_eq!((queue.at(), queue.len()), (0, 3));
            assert!(app.playing_song().unwrap().ends_with("song.flac"));
        });
        app.update(cx, |app, cx| {
            app.open_files(vec![media.join("film.mp4")], cx)
        });
        cx.run_until_parked();
        app.read_with(cx, |app, _| {
            assert_eq!(app.player, Some(Player::Video));
            assert_eq!(app.film.video.title, "film");
        });
    }

    #[gpui_kit::test]
    fn a_link_opens_rather_than_files(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            gpui_kit_material::init(cx);
            theme::init(theme::Mode::Dark, cx);
        });
        let (app, cx) =
            cx.add_window_view(|window, cx| SomeApp::new(sample::services(), window, cx));
        let given = ["C:/gone.mp3", "https://youtu.be/a-Video_123"].map(OsString::from);
        app.update_in(cx, |app, window, cx| {
            app.open_given(given.into(), window, cx)
        });
        cx.run_until_parked();
        app.read_with(cx, |app, _| {
            assert_eq!(app.player, Some(Player::Video));
            assert_eq!(app.film.video.id, "a-Video_123");
            assert_eq!(app.message, None);
        });
    }

    #[gpui_kit::test]
    fn a_link_to_a_playlist_opens_its_page(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            gpui_kit_material::init(cx);
            theme::init(theme::Mode::Dark, cx);
        });
        let (app, cx) =
            cx.add_window_view(|window, cx| SomeApp::new(sample::services(), window, cx));
        let open = |id: &str, music, cx: &mut VisualTestContext| {
            let listed = Listed {
                id: id.into(),
                music,
            };
            app.update_in(cx, |app, window, cx| app.open_listed(listed, window, cx));
            cx.run_until_parked();
        };
        let list = sample::a_playlist(1);
        open(&list.id, false, cx);
        open(&list.id, true, cx);
        app.read_with(cx, |app, _| {
            let [Page::VideoPlaylist(videos), Page::Collection(songs)] = &app.pages[..] else {
                panic!("each has a page of its own kind");
            };
            assert_eq!((&videos.id, &songs.id), (&list.id, &list.id));
            assert_eq!(songs.title, list.title);
            assert_eq!(app.message, None);
        });
        open("gone", true, cx);
        app.read_with(cx, |app, _| {
            assert_eq!(app.message.as_deref(), Some(texts::playlist_load_error()));
            assert_eq!(app.pages.len(), 2);
        });
    }

    #[gpui_kit::test]
    fn what_is_played_takes_the_screen_or_the_small_window(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            gpui_kit_material::init(cx);
            theme::init(theme::Mode::Dark, cx);
        });
        let (app, cx) =
            cx.add_window_view(|window, cx| SomeApp::new(sample::services(), window, cx));
        cx.simulate_resize(size(px(1280.), px(840.)));
        let media = Path::new(env!("CARGO_MANIFEST_DIR")).join("../core/tests/data");
        let [film, song] = ["film.mp4", "song.mp3"].map(|name| media.join(name).into_os_string());
        let mut open = |given: &[&OsStr]| {
            let given = given.iter().map(|it| (*it).to_owned()).collect();
            app.update_in(cx, |app, window, cx| {
                app.open_given(given, window, cx);
                cx.notify();
            });
            cx.run_until_parked();
            app.read_with(cx, |app, _| {
                assert!(!app.staged, "only that is played so");
                (app.player, app.full, app.small)
            })
        };
        let [play, videos, songs, tune] = [
            PLAY,
            "https://www.youtube.com/playlist?list=PLa",
            "https://music.youtube.com/playlist?list=PLa",
            "https://music.youtube.com/watch?v=a-Video_123",
        ]
        .map(OsStr::new);
        let gone = OsStr::new("https://music.youtube.com/watch?v=gone-song_1");
        let (video, music) = (Some(Player::Video), Some(Player::Music));
        assert_eq!(open(&[play, &film]), (video, true, None));
        assert_eq!(open(&[play, &song]), (music, false, Some(Small::Music)));
        // It leaves the window as it is.
        assert_eq!(open(&[&film]), (video, false, Some(Small::Video)));
        assert_eq!(open(&[play, videos]), (video, true, None));
        assert_eq!(open(&[play, songs]), (music, false, Some(Small::Music)));
        assert_eq!(open(&[play, gone]), (music, false, Some(Small::Music)));
        assert_eq!(open(&[play, videos]), (video, true, None));
        assert_eq!(open(&[play, tune]), (music, false, Some(Small::Music)));
        assert_eq!(open(&[play]), (music, false, Some(Small::Music)));
        app.read_with(cx, |app, _| assert!(app.pages.is_empty()));
    }

    #[gpui_kit::test]
    fn without_anything_a_song_is_picked(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            gpui_kit_material::init(cx);
            theme::init(theme::Mode::Dark, cx);
        });
        let (app, cx) =
            cx.add_window_view(|window, cx| SomeApp::new(sample::services(), window, cx));
        // Which song plays, and how many there are with those after it.
        let picked = |cx: &mut VisualTestContext| {
            app.update_in(cx, |app, window, cx| {
                app.open_given(vec![PLAY.into()], window, cx);
            });
            cx.run_until_parked();
            app.read_with(cx, |app, _| {
                let (music, small) = (Some(Player::Music), Some(Small::Music));
                assert_eq!((app.player, app.small, &app.message), (music, small, &None));
                let song = app.playing_song().unwrap().to_owned();
                (song, app.deck.queue.len())
            })
        };
        // Any of the home page, with the radio of it.
        assert_eq!(picked(cx).1, 20);
        let song = [Media::Song(sample::a_song(30))];
        let files = sample::device_songs(3);
        app.update(cx, |app, _| {
            app.like(&song, true);
            app.like(&files, true);
        });
        for _ in 0..5 {
            // A file has no radio.
            assert_eq!(picked(cx), ("song-30".into(), 21));
        }
        app.update(cx, |app, _| app.like(&song, false));
        assert_eq!(picked(cx).1, 3);
    }

    #[test]
    fn many_can_come_at_once() {
        let pipe = format!(r"\\.\pipe\Some test of many {}", std::process::id());
        let told = claim(&pipe, Vec::new()).expect("there is no other");
        let others: Vec<_> = (0..12)
            .map(|number| {
                let pipe = pipe.clone();
                thread::spawn(move || claim(&pipe, vec![format!("{number}.mp3").into()]).is_none())
            })
            .collect();
        assert!(others.into_iter().all(|other| other.join().unwrap()));
        let mut files: Vec<OsString> = (0..12)
            .flat_map(|_| told.recv_blocking().unwrap())
            .collect();
        files.sort();
        files.dedup();
        assert_eq!(files.len(), 12);
    }
}
