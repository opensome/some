//! What the deck asks YouTube Music, each on a thread that ends with the answer.

use std::{sync::mpsc::Sender, thread};

use some_core::{
    Error, Http, Result,
    library::{Library, List},
    music::{Item, Music, Song, Watch},
    youtube::YouTube,
};
use windows::Win32::Globalization::GetUserDefaultGeoName;

use crate::Message;

/// Songs to play, and the rest of the radio they are from.
pub struct Answer {
    /// Whether they take the place of what there is.
    pub fresh: bool,
    pub songs: Result<Vec<Song>>,
    pub radio: Watch,
    pub next: Option<String>,
}

#[derive(Clone)]
pub struct Online {
    music: Music,
    youtube: YouTube,
    sender: Sender<Message>,
}

impl Default for Answer {
    fn default() -> Self {
        Self {
            fresh: false,
            songs: Ok(Vec::new()),
            radio: Watch::default(),
            next: None,
        }
    }
}

impl Online {
    pub fn new(sender: Sender<Message>) -> Self {
        let (http, region) = (Http::default(), region());
        Self {
            music: Music::new(http.clone(), &region),
            youtube: YouTube::new(http, &region),
            sender,
        }
    }

    fn away(&self, work: impl FnOnce(Self) -> Message + Send + 'static) {
        let own = self.clone();
        thread::spawn(move || {
            let sender = own.sender.clone();
            _ = sender.send(work(own));
        });
    }

    /// Asks for `song`, or one that the user likes, and for the start of its radio.
    pub fn start(&self, song: Option<String>) {
        self.away(move |own| {
            crate::note!("asks");
            let first = song.map_or_else(|| own.any(), |id| own.music.song(&id));
            crate::note!("has a song");
            let song = match first {
                Ok(song) => song,
                Err(error) => {
                    return Message::Songs(Answer {
                        fresh: true,
                        songs: Err(error),
                        ..Answer::default()
                    });
                }
            };
            let radio = Watch::radio(&song.id);
            // It needn't wait for its radio.
            _ = own.sender.send(Message::Songs(Answer {
                fresh: true,
                songs: Ok(vec![song]),
                ..Answer::default()
            }));
            let page = own.music.queue(&radio, None);
            let (songs, next) = match page {
                Ok(page) => (Ok(page.items), page.next),
                Err(error) => (Err(error), None),
            };
            Message::Songs(Answer {
                fresh: false,
                songs,
                radio,
                next,
            })
        });
    }

    /// Asks for what follows `after` in the radio.
    pub fn more(&self, radio: Watch, after: String) {
        self.away(move |own| {
            let page = own.music.queue(&radio, Some(&after));
            let (songs, next) = match page {
                Ok(page) => (Ok(page.items), page.next),
                // The next song asks again.
                Err(error) => (Err(error), Some(after)),
            };
            Message::Songs(Answer {
                fresh: false,
                songs,
                radio,
                next,
            })
        });
    }

    /// Asks where the sound of the song `id` is.
    pub fn address(&self, id: String) {
        self.away(move |own| {
            let address = own.youtube.stream(&id).and_then(|stream| {
                let address = stream.tracks.sound_url(None).map(str::to_owned);
                address.ok_or_else(|| Error::Unavailable("it has no sound of its own".into()))
            });
            Message::Address(id, address)
        });
    }

    /// Any song the user likes, or one of YouTube Music's home page if there is none.
    fn any(&self) -> Result<Song> {
        let liked = dirs::config_dir()
            .map(|folder| folder.join("Some").join("library.db"))
            .filter(|file| file.is_file())
            .map(|file| Library::open(&file).items::<Song>(List::LikedSongs))
            .unwrap_or_default();
        // Nobody knows what is like a file.
        let liked: Vec<_> = liked
            .into_iter()
            .filter(|song| song.file.is_none())
            .collect();
        if let Some(song) = fastrand::choice(liked) {
            return Ok(song);
        }
        let shelves = self.music.home(None)?.shelves;
        let songs = shelves
            .into_iter()
            .flat_map(|shelf| shelf.items)
            .filter_map(|item| match item {
                Item::Song(song) => Some(song),
                _ => None,
            });
        fastrand::choice(songs.collect::<Vec<_>>())
            .ok_or_else(|| Error::Unavailable("there is no song".into()))
    }
}

/// Two letters for where the user is, as in the app's `computer.rs`.
fn region() -> String {
    let mut buffer = [0; 16];
    // SAFETY: the binding passes the buffer's length along.
    unsafe { GetUserDefaultGeoName(&mut buffer) };
    let end = buffer
        .iter()
        .position(|letter| *letter == 0)
        .unwrap_or(buffer.len());
    let name = String::from_utf16_lossy(&buffer[..end]);
    let is_country = name.len() == 2 && name.chars().all(|letter| letter.is_ascii_alphabetic());
    if is_country { name } else { "US".into() }
}
