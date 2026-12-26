//! Saves videos and songs as the app does.

use std::{
    fs::{self, File},
    io::{self, Write},
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
    time::Duration,
};

use indicatif::{ProgressBar, ProgressStyle};
use serde::Deserialize;
use some_core::{
    Found, Http, Linked, Origin, Result, Saving, Unsaved, Wanted,
    music::{Music, Song},
    youtube::{Stream, YouTube},
};

use crate::{STOP, Trouble, complain, computer, is_stopped};

/// How fine the progress is told
const STEPS: u64 = 1000;

/// A link to something that can be saved.
#[derive(Clone, Debug)]
pub struct Link {
    typed: String,
    linked: Linked,
}

impl Link {
    pub fn read(typed: &str) -> std::result::Result<Self, &'static str> {
        let linked = Linked::read(typed);
        let linked = linked.ok_or("it isn't a link to a video or a song on YouTube")?;
        let typed = typed.trim().to_owned();
        Ok(Self { typed, linked })
    }

    /// What it is saved as, with only its sound if that is wanted as `music`.
    fn wanted(&self, music: bool) -> Wanted {
        match &self.linked {
            Linked::Video(id) if !music => Wanted::Video(id.clone()),
            Linked::Video(id) | Linked::Song(id) => Wanted::SoundOf(id.clone()),
        }
    }
}

/// YouTube and YouTube Music.
struct Online {
    http: Http,
    youtube: YouTube,
    music: Music,
}

impl Online {
    fn new() -> Self {
        let (http, region) = (Http::default(), computer::region());
        Self {
            youtube: YouTube::new(http.clone(), &region),
            music: Music::new(http.clone(), &region),
            http,
        }
    }
}

impl Origin for Online {
    fn song(&self, id: &str) -> Result<Song> {
        self.music.song(id)
    }

    fn video_of(&self, id: &str) -> Result<Option<String>> {
        self.music.video_of(id)
    }

    fn stream(&self, id: &str) -> Result<Stream> {
        self.youtube.stream(id)
    }

    fn save(
        &self,
        stream: &Stream,
        saving: Saving,
        path: &Path,
        stop: &AtomicBool,
        progress: &dyn Fn(f32),
    ) -> Result<()> {
        let file = File::create(path)?;
        self.youtube
            .save(stream, saving, file, None, stop, progress)
    }

    fn file(&self, url: &str) -> Result<Vec<u8>> {
        self.http.bytes(url, &[])
    }
}

/// What the app's settings say about downloads.
#[derive(Debug, PartialEq, Eq, Deserialize)]
#[serde(default)]
struct Settings {
    /// How many lines the picture of a video has at most
    download_quality: u32,
}

impl Default for Settings {
    fn default() -> Self {
        // As in the app, which hasn't been opened yet.
        Self {
            download_quality: 1080,
        }
    }
}

impl Settings {
    /// Those of the app that keeps its things in `folder`. They are only read, never put right.
    fn of(folder: Option<PathBuf>) -> Self {
        let kept = folder.and_then(|folder| fs::read(folder.join("Some/settings.json")).ok());
        kept.and_then(|kept| serde_json::from_slice(&kept).ok())
            .unwrap_or_default()
    }
}

/// The file something is put together in, which is deleted unless it is moved away.
struct Part(PathBuf);

impl Part {
    /// It is where the app has its own, which deletes those that were left behind.
    fn new() -> io::Result<Self> {
        let folder = dirs::cache_dir().unwrap_or_else(std::env::temp_dir);
        let folder = folder.join("Some").join("parts");
        fs::create_dir_all(&folder)?;
        Ok(Self(
            folder.join(format!("terminal-{}", std::process::id())),
        ))
    }
}

impl Drop for Part {
    fn drop(&mut self) {
        _ = fs::remove_file(&self.0);
    }
}

pub fn run(links: &[Link], music: bool, dir: Option<PathBuf>) -> std::result::Result<(), Trouble> {
    if let Some(dir) = dir.as_ref().filter(|dir| dir.is_file()) {
        let what = format!("{} is a file, not a folder", dir.display());
        return Err(Trouble::Misused(what));
    }
    let origin = Online::new();
    let lines = Settings::of(dirs::data_dir()).download_quality;
    let mut all_saved = true;
    for link in links {
        match save(&origin, link, music, lines, dir.as_deref()) {
            Ok(path) => {
                // Nobody may be reading it anymore, which is no reason to stop.
                _ = writeln!(io::stdout(), "{}", path.display());
            }
            Err(Unsaved::Stopped) => return Err(Trouble::Stopped),
            Err(why) => {
                complain(&format!("couldn't download {}: {}", link.typed, said(&why)));
                all_saved = false;
            }
        }
    }
    if all_saved {
        Ok(())
    } else {
        Err(Trouble::Said)
    }
}

/// Saves what `link` leads to in `dir`, or else where the app does, and says where it is now.
fn save(
    origin: &dyn Origin,
    link: &Link,
    music: bool,
    lines: u32,
    dir: Option<&Path>,
) -> std::result::Result<PathBuf, Unsaved> {
    let failed = |error: io::Error| Unsaved::Other(error.to_string());
    if is_stopped() {
        return Err(Unsaved::Stopped);
    }
    let wanted = link.wanted(music);
    let folder = match dir {
        Some(dir) => std::path::absolute(dir).map_err(failed)?,
        None => computer::save_folder(wanted.saving()).ok_or_else(|| {
            Unsaved::Other("there is no folder for it, name one with --dir".into())
        })?,
    };

    // It is gone again at the end, and not there at all where nobody could see it move.
    let looking = ProgressBar::new_spinner().with_message(format!("Looking up {}", link.typed));
    looking.enable_steady_tick(Duration::from_millis(100));
    let found = Found::new(origin, &wanted, lines, &STOP);
    looking.finish_and_clear();
    let found = found?;

    let style = ProgressStyle::with_template("{wide_msg} {bar:24} {percent:>3}%");
    let bar = ProgressBar::new(STEPS)
        .with_style(style.expect("the template is right"))
        .with_message(found.name());
    bar.tick();
    let part = Part::new().map_err(failed)?;
    let saved = found.save(origin, &part.0, &folder, &STOP, &|progress| {
        bar.set_position((f64::from(progress) * STEPS as f64) as u64);
    });
    bar.finish_and_clear();
    saved
}

/// `why` something wasn't saved, for the end of a sentence.
fn said(why: &Unsaved) -> &str {
    match why {
        Unsaved::Live => "it is a live stream, which can't be downloaded",
        Unsaved::NoSong => "it couldn't be looked up as a song",
        Unsaved::NoVideo => "it has no video",
        Unsaved::Stopped => "it was stopped",
        Unsaved::Other(reason) => reason,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_link_says_what_it_is_saved_as() {
        let saving = |link, music| Link::read(link).unwrap().wanted(music).saving();
        let (song, video) = (
            "music.youtube.com/watch?v=a-Video_123",
            "youtu.be/a-Video_123",
        );
        assert_eq!(saving(video, false), Saving::Video);
        assert_eq!(saving(video, true), Saving::Sound);
        assert_eq!(saving(song, false), Saving::Sound);
        assert!(Link::read("https://www.youtube.com/playlist?list=abc").is_err());
    }

    #[test]
    fn the_quality_is_the_one_set_in_the_app() {
        let folder = std::env::temp_dir().join(format!("some-cli-{}", std::process::id()));
        let kept = folder.join("Some/settings.json");
        fs::create_dir_all(kept.parent().unwrap()).unwrap();
        let quality = || Settings::of(Some(folder.clone())).download_quality;
        assert_eq!(quality(), 1080);
        fs::write(&kept, r#"{"theme":"Dark","download_quality":720}"#).unwrap();
        assert_eq!(quality(), 720);
        fs::write(&kept, "{").unwrap();
        assert_eq!(quality(), 1080);
        assert!(kept.exists(), "it is the app's");
        fs::remove_dir_all(folder).unwrap();
    }
}
