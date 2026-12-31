//! Saves videos and songs as the app does.

use std::{
    collections::{HashMap, HashSet},
    fs, io,
    path::{Path, PathBuf},
};

use clap::Args;
use serde::Deserialize;
use some_core::{Found, Linked, Listed, Origin, Unsaved, Wanted, downloader, music::Song};

use crate::{
    STOP, Trouble, computer,
    files::PartFile,
    is_stopped, links,
    online::Online,
    terminal::{advance, complain, give, progress, waiting},
};

/// A link to something that can be saved.
#[derive(Clone, Debug)]
pub struct Link {
    typed: String,
    to: To,
}

#[derive(Clone, Debug)]
enum To {
    One(Linked),
    All(Listed),
    /// A file or a video of any other site, by its address
    Other(String),
}

impl Link {
    pub fn read(typed: &str) -> Result<Self, &'static str> {
        let to = match (Linked::read(typed), Listed::read(typed)) {
            (Some(one), _) => To::One(one),
            (_, Some(all)) if is_mix(&all) => return Err("it is a mix, which has no end"),
            (_, Some(all)) => To::All(all),
            _ => match &downloader::links(typed)[..] {
                [link] if is_youtube(link) => {
                    return Err("it isn't a link to a video, a song, or a playlist on YouTube");
                }
                [link] => To::Other(link.clone()),
                _ => return Err("it isn't a link"),
            },
        };
        let typed = typed.trim().to_owned();
        Ok(Self { typed, to })
    }
}

/// Whether `link` leads to a page of YouTube.
fn is_youtube(link: &str) -> bool {
    let host = link.split("://").nth(1).unwrap_or_default();
    let host = host.split(['/', '?', '#', ':']).next().unwrap_or_default();
    let host = host.to_ascii_lowercase();
    ["youtube.com", "youtu.be"].iter().any(|own| {
        let before = host.strip_suffix(own);
        before.is_some_and(|before| before.is_empty() || before.ends_with('.'))
    })
}

/// Whether YouTube makes `list` up while it is watched, unlike what YouTube Music's editors put together.
fn is_mix(list: &Listed) -> bool {
    list.id.starts_with("RD") && !list.id.starts_with("RDCLAK5uy_")
}

/// How something is saved.
#[derive(Args, Clone, Debug, Default)]
pub struct How {
    /// The most lines the picture of a video has, such as 720, instead of what is set in the app
    #[arg(short, long, value_name = "LINES", value_parser = lines)]
    pub quality: Option<u32>,

    /// The folder to save to, instead of where the app does
    #[arg(short, long, value_name = "FOLDER")]
    pub dir: Option<PathBuf>,
}

/// The number of lines in `typed`, which is "720" or "720p".
fn lines(typed: &str) -> Result<u32, &'static str> {
    let number = typed.trim().trim_end_matches(['p', 'P']);
    let lines = number.parse().ok().filter(|lines| *lines >= 100);
    lines.ok_or("it isn't a number of lines, such as 720 or 1080")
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

impl How {
    /// The most lines the picture of a video has.
    fn lines(&self) -> u32 {
        let set = || Settings::of(dirs::data_dir()).download_quality;
        self.quality.unwrap_or_else(set)
    }

    /// The folder to save to from wherever this is, if one was named.
    fn folder(&self) -> Result<Option<PathBuf>, Trouble> {
        if let Some(dir) = self.dir.as_ref().filter(|dir| dir.is_file()) {
            let what = format!("{} is a file, not a folder", dir.display());
            return Err(Trouble::Misused(what));
        }
        let dir = self.dir.as_ref().map(std::path::absolute).transpose();
        dir.map_err(|error| Trouble::Failed(error.to_string()))
    }
}

/// Saves what `links` lead to, of videos only the sound if that is wanted as `music`.
pub fn run(links: &[Link], music: bool, how: &How) -> Result<(), Trouble> {
    let dir = how.folder()?;
    let online = Online::new();
    let mut wanted = Vec::new();
    let mut others = Vec::new();
    let mut is_whole = true;
    for link in links {
        let list = match &link.to {
            To::One(Linked::Video(id)) if !music => {
                wanted.push(Wanted::Video(id.clone()));
                continue;
            }
            To::One(Linked::Video(id) | Linked::Song(id)) => {
                wanted.push(Wanted::SoundOf(id.clone()));
                continue;
            }
            To::Other(link) => {
                others.push(link.clone());
                continue;
            }
            To::All(list) => list,
        };
        let looking = waiting(format!("Looking through {}", link.typed));
        let all = online.all(list, music, |count| {
            looking.set_message(format!("Looking through {}: {count}", link.typed));
        });
        looking.finish_and_clear();
        match all {
            Ok(all) if all.is_empty() => {
                complain(&format!("there is nothing to download in {}", link.typed));
                is_whole = false;
            }
            Ok(all) => wanted.extend(all),
            Err(some_core::Error::Stopped) => return Err(Trouble::Stopped),
            Err(why) => {
                let why = match why {
                    // It can be private, too. YouTube doesn't tell.
                    some_core::Error::Status(400 | 404) => "there is no such playlist".into(),
                    why => why.to_string(),
                };
                complain(&format!("couldn't look through {}: {why}", link.typed));
                is_whole = false;
            }
        }
    }
    match save_all(&online, &wanted, how) {
        Err(Trouble::Said) => is_whole = false,
        saved => saved?,
    }
    if !others.is_empty() {
        let wanted = links::Wanted {
            music,
            lines: how.lines(),
            dir,
        };
        links::run(&others, &wanted)?;
    }
    if is_whole { Ok(()) } else { Err(Trouble::Said) }
}

/// Saves all that is `wanted` one after the other, and gives where each is. What fails doesn't keep the
/// others from being saved.
pub fn save_all(origin: &dyn Origin, wanted: &[Wanted], how: &How) -> Result<(), Trouble> {
    let mut saver = Saver {
        origin,
        lines: how.lines(),
        dir: how.folder()?,
        named: HashMap::new(),
    };
    let mut seen = HashSet::new();
    let all: Vec<_> = wanted
        .iter()
        .filter(|wanted| seen.insert((id(wanted), wanted.saving())))
        .collect();
    let (mut new, mut there, mut failed) = (0, 0, 0);
    for (index, wanted) in all.iter().enumerate() {
        let place = match all.len() {
            1 => String::new(),
            count => format!("{}/{count} ", index + 1),
        };
        match saver.save(wanted, &place) {
            Ok(Saved::New(path)) => {
                new += 1;
                give(path.display());
            }
            Ok(Saved::There(path)) => {
                there += 1;
                eprintln!("{} is there already", named(&path));
                give(path.display());
            }
            Err(Unsaved::Stopped) => return Err(Trouble::Stopped),
            Err(why) => {
                failed += 1;
                complain(&format!(
                    "couldn't download {}: {}",
                    link(wanted),
                    said(&why)
                ));
            }
        }
    }
    if all.len() > 1 {
        let parts = [
            (new, "downloaded"),
            (there, "there already"),
            (failed, "failed"),
        ];
        let parts = parts.iter().filter(|(count, _)| *count > 0);
        let parts: Vec<_> = parts
            .map(|(count, what)| format!("{count} {what}"))
            .collect();
        eprintln!("{}", parts.join(", "));
    }
    match failed {
        0 => Ok(()),
        _ => Err(Trouble::Said),
    }
}

fn id(wanted: &Wanted) -> &str {
    match wanted {
        Wanted::Song(Song { id, .. })
        | Wanted::SoundOf(id)
        | Wanted::Video(id)
        | Wanted::VideoOf(id) => id,
    }
}

/// Where `wanted` can be looked at.
fn link(wanted: &Wanted) -> String {
    match wanted {
        Wanted::Song(song) => format!(
            "{} (https://music.youtube.com/watch?v={})",
            song.title, song.id
        ),
        _ => format!("https://youtu.be/{}", id(wanted)),
    }
}

fn named(path: &Path) -> String {
    path.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

/// Where something is that was wanted.
#[derive(Debug, PartialEq)]
enum Saved {
    New(PathBuf),
    /// It was saved before.
    There(PathBuf),
}

struct Saver<'a> {
    origin: &'a dyn Origin,
    lines: u32,
    /// Where everything goes, if not where the app saves it
    dir: Option<PathBuf>,
    /// How many there have been so far that would be at this path
    named: HashMap<String, usize>,
}

impl Saver<'_> {
    /// Saves `wanted`, whose `place` among the others is said before its name, unless it is there.
    fn save(&mut self, wanted: &Wanted, place: &str) -> Result<Saved, Unsaved> {
        let failed = |error: io::Error| Unsaved::Other(error.to_string());
        if is_stopped() {
            return Err(Unsaved::Stopped);
        }
        let folder = self.dir.clone();
        let folder = folder.or_else(|| computer::save_folder(wanted.saving()));
        let folder = folder.ok_or_else(|| {
            Unsaved::Other("there is no folder for it, name one with --dir".into())
        })?;
        let looking = waiting(format!("{place}Looking up {}", link(wanted)));
        let found = Found::new(self.origin, wanted, self.lines, &STOP);
        looking.finish_and_clear();
        let found = found?;
        let path = found.place_in(&folder);
        let same = self.named.entry(path.to_string_lossy().to_lowercase());
        let number = same.and_modify(|count| *count += 1).or_insert(1);
        let path = numbered(&path, *number);
        if path.is_file() {
            return Ok(Saved::There(path));
        }

        let bar = progress(format!("{place}{}", found.name()));
        let part = PartFile::bound_for(&folder).map_err(failed)?;
        let saved = found.save(self.origin, part.path(), None, &folder, &STOP, &|share| {
            advance(&bar, share);
        });
        bar.finish_and_clear();
        saved.map(Saved::New)
    }
}

/// The `number`th file that would be at `path`, as [`some_core::place`] names it.
fn numbered(path: &Path, number: usize) -> PathBuf {
    if number == 1 {
        return path.to_owned();
    }
    let [name, ending] = [path.file_stem(), path.extension()]
        .map(|part| part.unwrap_or_default().to_string_lossy().into_owned());
    path.with_file_name(format!("{name} ({number}).{ending}"))
}

/// `why` something wasn't saved, for the end of a sentence.
fn said(why: &Unsaved) -> &str {
    match why {
        Unsaved::Live => "it is a live stream, which can't be downloaded",
        Unsaved::NoSong => "it couldn't be looked up as a song",
        Unsaved::NoVideo => "it has no video",
        Unsaved::Stopped => "it was stopped",
        Unsaved::Unreachable(reason) | Unsaved::Refused(reason) | Unsaved::Other(reason) => reason,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use some_core::{Error, Saving, hls::Tracks, youtube::Stream};
    use std::sync::atomic::AtomicBool;

    /// Videos that are all called the same, of which some are gone.
    struct Same;

    impl Origin for Same {
        fn song(&self, _: &str) -> some_core::Result<Song> {
            Err(Error::Status(404))
        }

        fn video_of(&self, _: &str) -> some_core::Result<Option<String>> {
            Ok(None)
        }

        fn stream(&self, id: &str) -> some_core::Result<Stream> {
            if id == "gone" {
                return Err(Error::Unavailable("it is gone".into()));
            }
            Ok(Stream {
                id: id.into(),
                title: "Example: a video".into(),
                channel: None,
                channel_id: None,
                live: id == "live",
                seconds: None,
                storyboard: None,
                list: String::new(),
                tracks: Tracks::default(),
            })
        }

        fn save(
            &self,
            stream: &Stream,
            _: Saving,
            path: &Path,
            _: Option<&Path>,
            _: &AtomicBool,
            _: &dyn Fn(f32),
        ) -> some_core::Result<()> {
            Ok(fs::write(path, &stream.id)?)
        }

        fn file(&self, _: &str) -> some_core::Result<Vec<u8>> {
            Err(Error::Status(404))
        }
    }

    #[test]
    fn a_link_says_what_it_leads_to() {
        fn read(link: &str) -> Result<To, &'static str> {
            Link::read(link).map(|link| link.to)
        }
        let list = |id: &str| read(&format!("https://www.youtube.com/playlist?list={id}"));
        let video = read("youtu.be/a-Video_123");
        assert!(matches!(video, Ok(To::One(Linked::Video(_)))));
        for id in ["PLabc", "OLAK5uy_abc", "RDCLAK5uy_abc"] {
            assert!(matches!(list(id), Ok(To::All(_))), "{id}");
        }
        assert!(list("RDabc").unwrap_err().contains("no end"));
        for page in [
            "https://www.youtube.com/@example",
            "youtu.be",
            "m.youtube.com/feed",
        ] {
            assert!(read(page).unwrap_err().contains("YouTube"), "{page}");
        }
        for link in ["https://example.com/a.zip?b=1", "notyoutube.com/a.mp4"] {
            assert!(matches!(read(link), Ok(To::Other(_))), "{link}");
        }
        for typed in ["example", r"C:\Example\a.zip", "ftp://example.com/a.zip"] {
            assert!(read(typed).is_err(), "{typed}");
        }
    }

    #[test]
    fn a_quality_is_a_number_of_lines() {
        assert_eq!(lines("720"), Ok(720));
        assert_eq!(lines("1080p"), Ok(1080));
        for typed in ["", "p", "best", "4k", "-720", "7"] {
            assert!(lines(typed).is_err(), "{typed}");
        }
    }

    #[test]
    fn what_is_there_isnt_saved_again() {
        let dir = std::env::temp_dir().join(format!("some-cli-there-{}", std::process::id()));
        let how = How {
            dir: Some(dir.clone()),
            quality: None,
        };
        let videos = |ids: &[&str]| {
            ids.iter()
                .map(|id| Wanted::Video((*id).into()))
                .collect::<Vec<_>>()
        };
        let content = |name: &str| fs::read_to_string(dir.join(name)).ok();
        let [first, second] = ["Example_ a video.mp4", "Example_ a video (2).mp4"];

        // Asked for twice, it is still one.
        save_all(&Same, &videos(&["one", "one"]), &how).unwrap();
        assert_eq!(
            (content(first).as_deref(), content(second)),
            (Some("one"), None)
        );
        // Another one with the same name isn't it, and what fails doesn't stop the rest.
        let some = videos(&["one", "gone", "live", "other"]);
        assert_eq!(save_all(&Same, &some, &how), Err(Trouble::Said));
        assert_eq!(content(second).as_deref(), Some("other"));
        fs::write(dir.join(first), "mine").unwrap();
        save_all(&Same, &videos(&["one", "other"]), &how).unwrap();
        assert_eq!(content(first).as_deref(), Some("mine"));
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 2);
        fs::remove_dir_all(dir).unwrap();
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
