use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use some_core::Saving as CoreSaving;
use some_core::downloader::{self, Choice, Failure, Pick, Stage, Wish};

/// What links lead to, on its way here. See `some_core::downloader`.
#[derive(uniffi::Object)]
pub struct LinkDownloader(downloader::Downloader);

/// Why a link leads to nothing.
#[derive(uniffi::Enum)]
pub enum LinkFailure {
    /// It leads to a page, not to a file.
    Page,
    /// Only the browser may play it.
    Protected,
    /// It has no end yet.
    Live,
    /// It is a video that comes in a way we don't know.
    Unsupported,
    /// The server doesn't give it out, or not anymore.
    Refused,
    /// The server can't be reached.
    Unreachable,
    /// What came isn't what it should be.
    Unreadable,
    /// There is no room left for it.
    Full,
    /// Nothing can be written where it goes.
    Unwritable,
}

#[derive(uniffi::Enum)]
pub enum LinkStage {
    /// Finding out what the link leads to
    Looking,
    /// Until it is [chosen](LinkDownloader::choose) what of the video to download
    Choosing,
    /// Until others are done
    Waiting,
    Running,
    /// The connection was lost, and is tried again and again.
    Reconnecting,
    /// Everything has come, and becomes one file.
    Joining,
    Paused,
    Failed {
        failure: LinkFailure,
    },
    /// It is where [`LinkFolders::place`] said.
    Done {
        place: String,
    },
}

/// A quality of a video. The size is in bytes, and about right.
#[derive(uniffi::Record)]
pub struct LinkQuality {
    /// What it is called by, such as 1080, or 0 if nobody says it
    pub lines: i32,
    /// Frames a second, if they are more than usual
    pub rate: Option<i32>,
    pub size: Option<i64>,
    /// What its sounds are called, if it has more than one
    pub sounds: Vec<String>,
}

/// A download as it is shown. Sizes are in bytes.
#[derive(uniffi::Record)]
pub struct LinkDownload {
    pub id: String,
    /// The name of its file, as far as it is known
    pub name: String,
    pub stage: LinkStage,
    /// Whether something is being done, or will be without anybody asking for it
    pub active: bool,
    pub size: Option<i64>,
    /// Whether that is only about right, and changes with what comes
    pub guessed: bool,
    pub got: i64,
    /// In bytes a second, or 0 while nobody knows
    pub speed: i64,
    /// From 0 to 1, if that can be told
    pub progress: Option<f32>,
    pub seconds_left: Option<i64>,
    /// Whether it goes on where it was after a pause
    pub resumes: bool,
    /// What there is to choose from of a video, the best first
    pub qualities: Vec<LinkQuality>,
}

/// Everything there is to show, the newest first.
#[derive(uniffi::Record)]
pub struct LinkState {
    /// For [`LinkDownloader::state_after`]
    pub count: i64,
    pub downloads: Vec<LinkDownload>,
}

/// Why a file couldn't be put in its place.
#[derive(Debug, uniffi::Error)]
pub enum PlaceException {
    /// There is no room left for it.
    Full,
    Unwritable {
        reason: String,
    },
}

/// Where the files go, which only Android knows.
#[uniffi::export(with_foreign)]
pub trait LinkFolders: Send + Sync {
    /// Puts the whole file `part` where the user finds it, called `name` or something like it, and says
    /// where that is. `is_made` is whether it is a video or a song that was put together here.
    fn place(&self, part: String, name: String, is_made: bool) -> Result<String, PlaceException>;
}

impl std::fmt::Display for PlaceException {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Full => f.write_str("there is no room left"),
            Self::Unwritable { reason } => f.write_str(reason),
        }
    }
}

impl From<uniffi::UnexpectedUniFFICallbackError> for PlaceException {
    fn from(error: uniffi::UnexpectedUniFFICallbackError) -> Self {
        Self::Unwritable {
            reason: error.reason,
        }
    }
}

struct Home {
    parts: PathBuf,
    folders: Arc<dyn LinkFolders>,
}

impl downloader::Home for Home {
    fn parts(&self) -> PathBuf {
        self.parts.clone()
    }

    fn place(&self, part: &Path, name: &str, made: Option<CoreSaving>) -> io::Result<PathBuf> {
        let path = part.to_string_lossy().into_owned();
        let placed = self.folders.place(path, name.to_owned(), made.is_some());
        placed.map(PathBuf::from).map_err(|error| match error {
            PlaceException::Full => io::ErrorKind::StorageFull.into(),
            PlaceException::Unwritable { reason } => io::Error::other(reason),
        })
    }
}

/// More than Kotlin can count doesn't exist.
fn long(number: u64) -> i64 {
    i64::try_from(number).unwrap_or(i64::MAX)
}

fn int(number: u32) -> i32 {
    i32::try_from(number).unwrap_or(i32::MAX)
}

impl From<Failure> for LinkFailure {
    fn from(failure: Failure) -> Self {
        match failure {
            Failure::Page => Self::Page,
            Failure::Protected => Self::Protected,
            Failure::Live => Self::Live,
            Failure::Unsupported => Self::Unsupported,
            Failure::Refused => Self::Refused,
            Failure::Unreachable => Self::Unreachable,
            Failure::Unreadable => Self::Unreadable,
            Failure::Full => Self::Full,
            Failure::Unwritable => Self::Unwritable,
        }
    }
}

impl From<Stage> for LinkStage {
    fn from(stage: Stage) -> Self {
        match stage {
            Stage::Looking => Self::Looking,
            Stage::Choosing => Self::Choosing,
            Stage::Waiting => Self::Waiting,
            Stage::Running => Self::Running,
            Stage::Reconnecting => Self::Reconnecting,
            Stage::Joining => Self::Joining,
            Stage::Paused => Self::Paused,
            Stage::Failed(failure) => Self::Failed {
                failure: failure.into(),
            },
            Stage::Done(place) => Self::Done {
                place: place.to_string_lossy().into_owned(),
            },
        }
    }
}

impl From<downloader::Quality> for LinkQuality {
    fn from(quality: downloader::Quality) -> Self {
        Self {
            lines: int(quality.lines),
            rate: quality.rate.map(int),
            size: quality.size.map(long),
            sounds: quality.sounds,
        }
    }
}

impl From<downloader::Download> for LinkDownload {
    fn from(download: downloader::Download) -> Self {
        let qualities = download.video.as_ref().map(|it| it.qualities.clone());
        Self {
            active: download.stage.is_active(),
            size: download.size.map(long),
            guessed: download.guessed,
            got: long(download.got),
            speed: long(download.speed),
            progress: download.progress(),
            seconds_left: download.seconds_left().map(long),
            resumes: download.resumes,
            qualities: qualities.into_iter().flatten().map(Into::into).collect(),
            id: download.id,
            name: download.name,
            stage: download.stage.into(),
        }
    }
}

impl From<(u64, downloader::State)> for LinkState {
    fn from((count, state): (u64, downloader::State)) -> Self {
        Self {
            count: long(count),
            downloads: state.downloads.into_iter().map(Into::into).collect(),
        }
    }
}

/// The links in what was `typed` or copied: one, or several of them with spaces or lines between.
#[uniffi::export]
pub fn links_in(typed: &str) -> Vec<String> {
    downloader::links(typed)
}

#[uniffi::export]
impl LinkDownloader {
    /// Those that were kept in `folder`, of which the ones go on that did so before. Files are put
    /// together in there, too.
    #[uniffi::constructor]
    pub fn new(folder: &str, folders: Arc<dyn LinkFolders>) -> Self {
        let home = Home {
            parts: Path::new(folder).join("parts"),
            folders,
        };
        Self(downloader::Downloader::new(folder, home))
    }

    /// What there is to show now.
    pub fn state(&self) -> LinkState {
        self.0.state().into()
    }

    /// Waits until there is something else to show than at `seen`. Null once this is closed.
    pub fn state_after(&self, seen: i64) -> Option<LinkState> {
        self.0.state_after(seen as u64).map(Into::into)
    }

    /// Downloads what `url` leads to and says which download that is, or null if it is no address. A video
    /// comes in its best quality of at most so many `lines`. Without them it waits to be
    /// [chosen](Self::choose).
    pub fn add(&self, url: String, lines: Option<i32>) -> Option<String> {
        let pick = lines.map(|lines| Pick {
            lines: u32::try_from(lines).unwrap_or(0),
            sound: None,
        });
        self.0.add(Wish {
            url,
            pick,
            ..Wish::default()
        })
    }

    /// Downloads what was chosen of the video that the download `id` is: what to call it, which of its
    /// qualities, which sound of that, and whether only the sound.
    pub fn choose(&self, id: &str, name: String, quality: i32, sound: i32, is_only_sound: bool) {
        let place = |number: i32| usize::try_from(number).unwrap_or(0);
        let choice = Choice {
            name,
            quality: place(quality),
            sound: place(sound),
            saving: match is_only_sound {
                true => CoreSaving::Sound,
                false => CoreSaving::Video,
            },
        };
        self.0.choose(id, choice);
    }

    pub fn pause(&self, id: &str) {
        self.0.pause(id);
    }

    /// Goes on with the download `id`, which was paused or has failed.
    pub fn resume(&self, id: &str) {
        self.0.resume(id);
    }

    /// Leaves the download `id` out. What has come of it is deleted, unless all of it was there.
    pub fn remove(&self, id: &str) {
        self.0.remove(id);
    }

    /// Ends all work and the waiting of [`Self::state_after`]. What was going on does so again the next
    /// time. Not called `close`, which Kotlin's side has.
    pub fn finish(&self) {
        self.0.close();
    }
}
