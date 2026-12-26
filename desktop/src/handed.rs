//! The files Windows opens the app with, such as from "Open with" in the Explorer.
//!
//! One Some is open at a time. Another one that is started hands its files to the first over a named
//! pipe, and ends.

use std::{
    ffi::OsString,
    fs::{File, OpenOptions},
    io::{self, Read, Write},
    os::windows::{
        ffi::{OsStrExt, OsStringExt},
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    path::{self, PathBuf},
    thread,
    time::Duration,
};

use async_channel::{Receiver, Sender};
use gpui_kit::*;
use windows::{
    Win32::{
        Foundation::{ERROR_PIPE_BUSY, HANDLE, INVALID_HANDLE_VALUE},
        Storage::FileSystem::{FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_INBOUND},
        System::Pipes::{
            ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_READMODE_BYTE,
            PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_WAIT,
        },
        UI::WindowsAndMessaging::AllowSetForegroundWindow,
    },
    core::HSTRING,
};

use crate::{
    app::SomeApp,
    feeds::away,
    language::texts,
    local,
    media::{Items, Media},
    system,
};

/// The Explorer starts the app once for each file that is picked. Those that come this soon after
/// each other were picked together.
const TOGETHER: Duration = Duration::from_millis(200);
/// How often, and with what rests, another Some is tried while it listens to somebody else.
const TRIES: u32 = 100;
const REST: Duration = Duration::from_millis(20);

/// The files the app was started with.
pub fn files() -> Vec<PathBuf> {
    // They can be named from a folder that only this process is in.
    std::env::args_os()
        .skip(1)
        .filter_map(|file| path::absolute(file).ok())
        .collect()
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

/// Tells what this Some and those started later are to open, or hands `files` to the one that is open
/// already, for which there is `None`. That one comes to the front even without any.
pub fn claim(pipe: &str, files: Vec<PathBuf>) -> Option<Receiver<Vec<PathBuf>>> {
    let (tell, told) = async_channel::unbounded();
    match listen(pipe) {
        Ok(listener) => {
            let tell = tell.clone();
            let listening = thread::Builder::new()
                .name("handed files".into())
                .spawn(move || take(listener, &tell));
            if let Err(error) = listening {
                log::warn!("files can't be handed to this Some: {error}");
            }
        }
        Err(_) => match hand(pipe, &files) {
            Ok(()) => {
                log::info!("another Some is open and takes it from here");
                return None;
            }
            // It may run as an administrator, whose pipe is closed to others.
            Err(error) => log::warn!("couldn't hand the files to the other Some: {error}"),
        },
    }
    if !files.is_empty() {
        _ = tell.try_send(files);
    }
    Some(told)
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

/// Tells of all that others hand over, for as long as somebody wants to know.
fn take(mut listener: File, tell: &Sender<Vec<PathBuf>>) {
    let handle = HANDLE(listener.as_raw_handle());
    loop {
        // It fails if the other was sooner, and what that one says is there all the same.
        // SAFETY: the pipe is open for as long as the file is.
        _ = unsafe { ConnectNamedPipe(handle, None) };
        let mut said = Vec::new();
        match listener.read_to_end(&mut said) {
            Ok(0) => {}
            Ok(_) if tell.send_blocking(read(&said)).is_err() => return,
            Ok(_) => {}
            Err(error) => log::warn!("couldn't read what another Some handed over: {error}"),
        }
        // SAFETY: as above.
        if let Err(error) = unsafe { DisconnectNamedPipe(handle) } {
            return log::warn!("files can't be handed to this Some any more: {error}");
        }
    }
}

/// Gives `files` to the Some that listens at `pipe`, and waits until it has them.
fn hand(pipe: &str, files: &[PathBuf]) -> io::Result<()> {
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
    other.write_all(&written(files))?;
    // For a pipe this waits until all of it was read.
    other.sync_all()
}

/// `files` in UTF-16, each ended by a zero and all of them by another.
fn written(files: &[PathBuf]) -> Vec<u8> {
    let names = files
        .iter()
        .flat_map(|file| file.as_os_str().encode_wide().chain([0]));
    names.chain([0]).flat_map(u16::to_le_bytes).collect()
}

/// The files in what [`written`] made.
fn read(said: &[u8]) -> Vec<PathBuf> {
    let (letters, _) = said.as_chunks();
    let letters: Vec<u16> = letters.iter().copied().map(u16::from_le_bytes).collect();
    letters
        .split(|letter| *letter == 0)
        .filter(|name| !name.is_empty())
        .map(|name| OsString::from_wide(name).into())
        .collect()
}

impl SomeApp {
    /// Opens the files `told` tells of, and brings the window to the front for them.
    pub fn follow_handed(&mut self, told: Receiver<Vec<PathBuf>>, cx: &mut Context<Self>) {
        let window = self.window;
        cx.spawn(async move |app, cx| {
            while let Ok(mut files) = told.recv().await {
                let shown = cx.update_window(window, |_, window, _| window.activate_window());
                if shown.is_err() {
                    break;
                }
                loop {
                    let known = files.len();
                    if known > 0 {
                        cx.background_executor().timer(TOGETHER).await;
                    }
                    while let Ok(more) = told.try_recv() {
                        files.extend(more);
                    }
                    if files.len() == known {
                        break;
                    }
                }
                let _ = app.update(cx, |app, cx| app.open_files(files, cx));
            }
        })
        .detach();
    }

    /// Plays `files` in the order of their names. If there are both, the first one says whether it is
    /// the songs or the videos.
    pub fn open_files(&mut self, mut files: Vec<PathBuf>, cx: &mut Context<Self>) {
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
                    app.say(texts::media_closed(), cx);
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
    use std::path::Path;

    use super::*;
    use crate::{app::Player, sample, theme};
    use core::prelude::v1::test;

    #[test]
    fn another_some_hands_over_its_files() {
        let pipe = format!(r"\\.\pipe\Some test {}", std::process::id());
        let first = vec![PathBuf::from(r"C:\Music\a.mp3")];
        let told = claim(&pipe, first.clone()).expect("there is no other");
        assert_eq!(told.recv_blocking().unwrap(), first);
        let files: Vec<PathBuf> = ["şarkı 🎵.mp3", "b.flac"]
            .map(|name| PathBuf::from(r"D:\Some folder").join(name))
            .into();
        assert!(claim(&pipe, files.clone()).is_none());
        assert_eq!(told.recv_blocking().unwrap(), files);
        // Without files it only comes to the front.
        assert!(claim(&pipe, Vec::new()).is_none());
        assert!(told.recv_blocking().unwrap().is_empty());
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
        let mut files: Vec<PathBuf> = (0..12)
            .flat_map(|_| told.recv_blocking().unwrap())
            .collect();
        files.sort();
        files.dedup();
        assert_eq!(files.len(), 12);
    }
}
