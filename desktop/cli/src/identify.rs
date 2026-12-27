//! Finds out which song plays nearby, through the microphone, as the app does.

use std::{io::IsTerminal, thread, time::Duration};

use serde::Serialize;
use some_core::{
    Error, Http,
    music::{Item, Search},
    recognition::{Listening, Recognized, Shazam},
};

use crate::{
    Trouble,
    download::{How, Link},
    is_stopped,
    microphone::{self, Failure},
    online::Online,
    terminal::{agrees, ask, give, is_attended, json, plain, waiting},
};

/// How often it is looked whether the user has stopped it
const EVERY: Duration = Duration::from_millis(50);

/// The song that plays.
#[derive(Serialize)]
struct Playing {
    title: String,
    artist: String,
    /// Where it is on YouTube Music, if it is there
    link: Option<String>,
}

pub fn run(as_json: bool) -> Result<(), Trouble> {
    let bar = waiting("Listening. Keep the microphone near the music".into());
    let heard = listen();
    bar.finish_and_clear();
    let Some(song) = heard? else {
        let what = "no match was found. Move closer to the music and try again";
        return Err(Trouble::Failed(what.into()));
    };
    let looking = waiting(format!("Looking for {}", plain(&song.title)));
    let link = link(&song);
    looking.finish_and_clear();
    let playing = Playing {
        title: song.title,
        artist: song.artist,
        link,
    };
    if as_json {
        give(json(&playing));
        return Ok(());
    }
    let parts = [
        Some(&playing.title),
        Some(&playing.artist),
        playing.link.as_ref(),
    ];
    let parts: Vec<_> = parts.into_iter().flatten().map(plain).collect();
    if !std::io::stdout().is_terminal() {
        give(parts.join("\t"));
        return Ok(());
    }
    parts.iter().for_each(give);
    let link = playing.link.and_then(|link| Link::read(&link).ok());
    match link.filter(|_| is_attended()) {
        Some(link) if agrees(&ask("Download it? [y/N]")?) => {
            crate::download::run(&[link], false, &How::default())
        }
        _ => Ok(()),
    }
}

/// The song that is heard, or `None` if nobody knows it.
fn listen() -> Result<Option<Recognized>, Trouble> {
    let listening = Listening::new();
    thread::scope(|scope| {
        let recording =
            scope.spawn(|| microphone::record(&listening).inspect_err(|_| listening.stop()));
        let asking = scope.spawn(|| Shazam::new(Http::default()).recognize(&listening));
        while !asking.is_finished() {
            if is_stopped() {
                listening.stop();
            }
            thread::sleep(EVERY);
        }
        let answer = asking.join().expect("it doesn't panic");
        // Whoever records has been told that it was enough.
        let recorded = recording.join().expect("it doesn't panic");
        if is_stopped() {
            return Err(Trouble::Stopped);
        }
        recorded.map_err(|failure| {
            Trouble::Failed(match failure {
                Failure::Missing => "there is no microphone".into(),
                Failure::Forbidden => {
                    "Windows' settings keep desktop apps from using the microphone".into()
                }
                Failure::Other => "couldn't use the microphone. Another app may be using it".into(),
            })
        })?;
        answer.map_err(|error: Error| Trouble::Failed(format!("couldn't ask Shazam: {error}")))
    })
}

/// Where `song` is on YouTube Music. The first one that is found is nearly always it.
fn link(song: &Recognized) -> Option<String> {
    let words = format!("{} {}", song.title, song.artist);
    let found = Online::new().music.search_for(&words, Search::Songs).ok()?;
    found.items.into_iter().find_map(|item| match item {
        Item::Song(song) => Some(format!("https://music.youtube.com/watch?v={}", song.id)),
        _ => None,
    })
}
