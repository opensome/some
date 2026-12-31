//! Songs and videos that are saved under their names, with what is known about them.

use std::{
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::Duration,
};

use crate::{
    Error, Result, Saving, Tags,
    download::named,
    music::{Song, names},
    place, sized, write_tags,
    youtube::Stream,
};

/// The seconds to wait before asking again what something is, or where its stream is
const WAITS: [u64; 2] = [2, 5];
/// How large the cover of a file is, in pixels
const COVER: (u32, u32) = (544, 544);

/// Where what is saved comes from. The calls block until the answer is there.
pub trait Origin: Send + Sync {
    /// The song or the music video `id`, as a song.
    fn song(&self, id: &str) -> Result<Song>;

    /// The ID of the video of the song `id`, if it has one.
    fn video_of(&self, id: &str) -> Result<Option<String>>;

    /// The video `id`, ready to play or to be saved.
    fn stream(&self, id: &str) -> Result<Stream>;

    /// Saves `stream` at `path` with what the folder `kept` has of it, as
    /// [`YouTube::save`](crate::youtube::YouTube::save) does.
    fn save(
        &self,
        stream: &Stream,
        saving: Saving,
        path: &Path,
        kept: Option<&Path>,
        stop: &AtomicBool,
        progress: &dyn Fn(f32),
    ) -> Result<()>;

    /// The file at `url`.
    fn file(&self, url: &str) -> Result<Vec<u8>>;
}

/// What is to be saved.
#[derive(Clone, Debug)]
pub enum Wanted {
    Song(Song),
    /// The sound of a video, which is looked up as a song
    SoundOf(String),
    Video(String),
    /// The video of a song, which not every one has
    VideoOf(String),
}

impl Wanted {
    pub fn saving(&self) -> Saving {
        match self {
            Self::Song(_) | Self::SoundOf(_) => Saving::Sound,
            Self::Video(_) | Self::VideoOf(_) => Saving::Video,
        }
    }

    /// The stream it is saved from.
    pub fn stream(
        &self,
        origin: &dyn Origin,
        stop: &AtomicBool,
    ) -> std::result::Result<Stream, Unsaved> {
        let id = match self {
            Self::Song(Song { id, .. }) | Self::SoundOf(id) | Self::Video(id) => id.clone(),
            Self::VideoOf(song) => {
                patiently(stop, || origin.video_of(song))?.ok_or(Unsaved::NoVideo)?
            }
        };
        let stream = patiently(stop, || origin.stream(&id))?;
        if stream.live {
            return Err(Unsaved::Live);
        }
        Ok(stream)
    }
}

/// Why something wasn't saved.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Unsaved {
    /// It has no end yet.
    Live,
    /// There is no song with this ID.
    NoSong,
    /// The song has no video.
    NoVideo,
    Stopped,
    /// There is no connection.
    Unreachable(String),
    /// YouTube takes us for a bot, which [passes](Error::Refused).
    Refused(String),
    Other(String),
}

impl From<Error> for Unsaved {
    fn from(error: Error) -> Self {
        match error {
            Error::Stopped => Self::Stopped,
            Error::Network(reason) => Self::Unreachable(reason),
            Error::Refused(reason) => Self::Refused(reason),
            error => Self::Other(error.to_string()),
        }
    }
}

/// Something that was found and can be saved now.
pub struct Found {
    /// What its file says, if it is saved as a song
    song: Option<Song>,
    stream: Stream,
    saving: Saving,
}

impl Found {
    /// Looks up `wanted`, to be saved with at most `lines` if it is a video.
    pub fn new(
        origin: &dyn Origin,
        wanted: &Wanted,
        lines: u32,
        stop: &AtomicBool,
    ) -> std::result::Result<Self, Unsaved> {
        let song = match wanted {
            Wanted::Song(song) => Some(whole(origin, song, stop)),
            Wanted::SoundOf(id) => Some(patiently(stop, || origin.song(id)).map_err(|error| {
                log::warn!("no song {id}: {error}");
                match error {
                    Error::Stopped | Error::Network(_) | Error::Refused(_) => error.into(),
                    _ => Unsaved::NoSong,
                }
            })?),
            _ => None,
        };
        let mut stream = wanted.stream(origin, stop)?;
        stream.tracks.save_at_most(lines);
        Ok(Self {
            song,
            stream,
            saving: wanted.saving(),
        })
    }

    /// What its file is called, without the ending.
    pub fn name(&self) -> String {
        let Some(song) = &self.song else {
            return self.stream.title.clone();
        };
        match names(&song.artists) {
            artists if artists.is_empty() => song.title.clone(),
            artists => format!("{artists} - {}", song.title),
        }
    }

    /// Where it goes in `folder`, unless a file has this name already.
    pub fn place_in(&self, folder: &Path) -> PathBuf {
        named(folder, &self.name(), self.ending())
    }

    fn ending(&self) -> &'static str {
        match self.saving {
            Saving::Sound => "m4a",
            Saving::Video => "mp4",
        }
    }

    /// Saves it in `folder` and says where it is there. It is put together at `part`, which is on the
    /// caller to delete if this fails. What the folder `kept` has of it isn't fetched again, which is on
    /// the caller to delete, too.
    pub fn save(
        &self,
        origin: &dyn Origin,
        part: &Path,
        kept: Option<&Path>,
        folder: &Path,
        stop: &AtomicBool,
        progress: &dyn Fn(f32),
    ) -> std::result::Result<PathBuf, Unsaved> {
        origin.save(&self.stream, self.saving, part, kept, stop, progress)?;
        if let Some(song) = &self.song {
            let (tags, cover) = about(origin, song);
            write_tags(part, &tags, cover.as_deref())?;
        }
        if stop.load(Ordering::Relaxed) {
            return Err(Unsaved::Stopped);
        }
        let placed = place(part, folder, &self.name(), self.ending());
        placed.map_err(|error| Unsaved::Other(error.to_string()))
    }
}

/// What `ask` answers, asked again if the connection or the server fails.
fn patiently<T>(stop: &AtomicBool, ask: impl Fn() -> Result<T>) -> Result<T> {
    for wait in WAITS {
        match ask() {
            Err(Error::Network(_) | Error::Status(429 | 500..)) => {}
            answer => return answer,
        }
        for _ in 0..wait * 10 {
            if stop.load(Ordering::Relaxed) {
                return Err(Error::Stopped);
            }
            thread::sleep(Duration::from_millis(100));
        }
    }
    ask()
}

/// The song `wanted` with its album, and that album's cover, which not every list names.
fn whole(origin: &dyn Origin, wanted: &Song, stop: &AtomicBool) -> Song {
    if wanted.album.is_some() {
        return wanted.clone();
    }
    match patiently(stop, || origin.song(&wanted.id)) {
        Ok(found) if found.album.is_some() => Song {
            album: found.album,
            cover: found.cover.or(wanted.cover.clone()),
            ..wanted.clone()
        },
        Ok(_) => wanted.clone(),
        Err(error) => {
            log::warn!("couldn't find the album of {}: {error}", wanted.id);
            wanted.clone()
        }
    }
}

/// What the file of `song` says, and its cover if there is one.
fn about(origin: &dyn Origin, song: &Song) -> (Tags, Option<Vec<u8>>) {
    // The ones an M4A file can have
    let is_picture =
        |bytes: &Vec<u8>| bytes.starts_with(b"\xff\xd8") || bytes.starts_with(b"\x89PNG");
    let cover = song.cover.as_deref().and_then(|cover| {
        let picture = origin.file(&sized(cover, COVER));
        let picture = picture.inspect_err(|error| log::warn!("no cover for {}: {error}", song.id));
        picture.ok().filter(is_picture)
    });
    let tags = Tags {
        title: Some(song.title.clone()),
        artist: Some(names(&song.artists)).filter(|artists| !artists.is_empty()),
        // One without an album is a single of its own, so that its cover stays its own.
        album: song.album.clone().or(Some(song.title.clone())),
        ..Tags::default()
    };
    (tags, cover)
}
