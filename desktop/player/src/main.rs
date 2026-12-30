//! Plays songs of YouTube Music without a window: a song and its radio, only heard. What plays shows in
//! Windows' media controls, which also pause it and skip. An experiment.
//!
//!     some-player                a song that the user likes
//!     some-player SONG           the song with this ID
//!     some-player --stop
//!
//! There is only one: started again, it hands what to play to the one that runs.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod deck;
#[allow(dead_code)]
#[path = "../../src/player/mpv.rs"]
mod mpv;
mod online;
mod shown;
mod window;

use std::{process::ExitCode, sync::mpsc::channel, thread};

/// What wakes the deck.
pub enum Message {
    /// mpv has something to tell.
    Sound,
    /// Plays the song with this ID, or any that the user likes.
    Play(Option<String>),
    Press(shown::Press),
    /// Songs to play after those there are, and what to ask for more with.
    Songs(online::Answer),
    /// Where the sound of a song is.
    Address(String, some_core::Result<String>),
    Quit,
}

fn main() -> ExitCode {
    let asked = std::env::args().nth(1);
    if asked.as_deref() == Some("--stop") {
        return match window::close_other() {
            true => ExitCode::SUCCESS,
            false => ExitCode::FAILURE,
        };
    }
    if window::hand(asked.as_deref()) {
        return ExitCode::SUCCESS;
    }
    let (sender, messages) = channel();
    let window = match window::open(sender.clone()) {
        Ok(window) => window,
        Err(_error) => {
            note!("window: {_error}");
            return ExitCode::FAILURE;
        }
    };
    _ = sender.send(Message::Play(asked));
    let handle = window::Handle::of(window);
    let deck = thread::spawn(move || {
        if let Err(_error) = deck::run(handle, sender, &messages) {
            note!("player: {_error}");
        }
        window::end(handle);
    });
    window::run();
    _ = deck.join();
    ExitCode::SUCCESS
}

/// Says what happens where a terminal can show it, which is only in debug builds.
#[macro_export]
macro_rules! note {
    ($($part:tt)*) => {
        if cfg!(debug_assertions) || std::env::var_os("SOME_PLAYER_LOG").is_some() {
            $crate::write_down(&format!($($part)*));
        }
    };
}

/// Adds a line to the file that `SOME_PLAYER_LOG` names, or to the terminal.
pub fn write_down(line: &str) {
    use std::io::Write;
    let line = format!("{:>8.3} {:>5.1} MB {line}", since_start(), memory());
    match std::env::var_os("SOME_PLAYER_LOG") {
        Some(file) => {
            let file = std::fs::OpenOptions::new()
                .append(true)
                .create(true)
                .open(file);
            _ = file.and_then(|mut file| writeln!(file, "{line}"));
        }
        None => println!("{line}"),
    }
}

/// What the Task Manager shows, in MB.
fn memory() -> f64 {
    use windows::Win32::System::{
        ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX2},
        Threading::GetCurrentProcess,
    };
    let mut memory = PROCESS_MEMORY_COUNTERS_EX2::default();
    let size = size_of_val(&memory) as u32;
    // SAFETY: the size is that of what is filled.
    _ = unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), (&raw mut memory).cast(), size) };
    memory.PrivateWorkingSetSize as f64 / 1e6
}

fn since_start() -> f64 {
    static START: std::sync::LazyLock<std::time::Instant> =
        std::sync::LazyLock::new(std::time::Instant::now);
    START.elapsed().as_secs_f64()
}
