//! Downloads what links of any site lead to, as the app's page for that does. What has come of one is kept
//! if it is stopped, and the same line goes on with it.

use std::{
    fs::{self, File},
    io,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, SystemTime},
};

use indicatif::{DecimalBytes, ProgressBar};
use some_core::{
    Saving,
    downloader::{Choice, Download, Downloader, Failure, Home, Pick, Stage, Wish},
};

use crate::{
    Trouble,
    arrivals::{destination, parts_for, put},
    computer,
    files::{Form, form},
    is_stopped,
    search::length,
    terminal::{EVERY, advance, complain, filling, give, waiting},
};

/// How long what has come of a download is kept for the same line to go on with it
const KEPT: Duration = Duration::from_secs(30 * 24 * 60 * 60);

/// What is wanted of all links.
#[derive(Clone, Debug)]
pub struct Wanted {
    /// Only the sound of videos
    pub music: bool,
    /// The most lines the picture of a video has
    pub lines: u32,
    /// Where everything goes, if not where the app saves it
    pub dir: Option<PathBuf>,
}

/// Why nothing came of a link.
#[derive(Debug, PartialEq)]
enum Why {
    Stopped,
    /// Another terminal downloads the same.
    Busy,
    /// Only its sound is wanted, but it is one file with its picture.
    OneFile,
    /// Only its sound is wanted, but it is something else.
    NoSound,
    Failed(Failure),
    Other(String),
}

#[derive(Debug, PartialEq)]
enum Saved {
    New(PathBuf),
    /// It was downloaded before.
    There(PathBuf),
}

/// Downloads what `links` lead to one after the other, and gives where each is. What fails doesn't keep the
/// others from being downloaded.
pub fn run(links: &[String], wanted: &Wanted) -> Result<(), Trouble> {
    let nowhere = || Trouble::Failed("there is no folder to keep what has come".into());
    let folder = dirs::data_local_dir().ok_or_else(nowhere)?;
    let folder = folder.join("Some").join("terminal").join("downloads");
    tidy(&folder);
    // It would break off the connection.
    computer::keep_awake(true);
    let done = all(links, wanted, &folder);
    computer::keep_awake(false);
    done
}

fn all(links: &[String], wanted: &Wanted, folder: &Path) -> Result<(), Trouble> {
    let mut is_whole = true;
    for (index, link) in links.iter().enumerate() {
        let place = match links.len() {
            1 => String::new(),
            count => format!("{}/{count} ", index + 1),
        };
        match save(link, wanted, folder, &place) {
            Ok(Saved::New(path)) => give(path.display()),
            Ok(Saved::There(path)) => {
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                eprintln!("{name} is there already");
                give(path.display());
            }
            Err(Why::Stopped) => return Err(Trouble::Stopped),
            Err(why) => {
                is_whole = false;
                complain(&format!("couldn't download {link}: {}", said(&why)));
            }
        }
    }
    if is_whole { Ok(()) } else { Err(Trouble::Said) }
}

/// `why` nothing came of a link, for the end of a sentence.
fn said(why: &Why) -> &str {
    match why {
        Why::Stopped => "it was stopped",
        Why::Busy => "another terminal is downloading it",
        Why::OneFile => {
            "its sound can't be downloaded alone. Download it without --music, and then use extract-sound"
        }
        Why::NoSound => "it is neither a song nor a video",
        Why::Other(reason) => reason,
        Why::Failed(failure) => match failure {
            Failure::Page => {
                "it leads to a page, not to a file. The app's browser extension finds the videos on one"
            }
            Failure::Protected => "it is protected against copying",
            Failure::Live => "it is a live stream, which can't be downloaded",
            Failure::Unsupported => "it is a video in a format that isn't supported",
            Failure::Refused => "the site doesn't give it out. The link may have expired",
            Failure::Unreachable => "the site can't be reached",
            Failure::Unreadable => "what came of it is damaged",
            Failure::Full => "there is no room left for it",
            Failure::Unwritable => "it can't be written to its folder",
        },
    }
}

/// Where the files go.
struct Folders {
    dir: Option<PathBuf>,
    music: bool,
    own: PathBuf,
    ends: Arc<Ends>,
    /// Locked for as long as this process has the download
    _lock: File,
}

/// What the downloader can't say of a file that came so quickly that nobody could look at it before
#[derive(Default)]
struct Ends {
    is_there: AtomicBool,
    is_no_song: AtomicBool,
}

impl Home for Folders {
    fn parts(&self) -> PathBuf {
        parts_for(self.dir.clone().or_else(dirs::download_dir), &self.own)
    }

    fn place(&self, part: &Path, name: &str, made: Option<Saving>) -> io::Result<PathBuf> {
        if self.music && !is_song(name) {
            self.ends.is_no_song.store(true, Ordering::Relaxed);
            return Err(io::Error::other("only its sound is wanted"));
        }
        // The size of a video that comes in parts is only known now.
        if let Some(path) = same(name, fs::metadata(part)?.len(), self.dir.as_deref()) {
            self.ends.is_there.store(true, Ordering::Relaxed);
            fs::remove_file(part)?;
            return Ok(path);
        }
        put(part, name, made, self.dir.as_deref())
    }
}

fn is_song(name: &str) -> bool {
    form(Path::new(name)) == Some(Form::Song)
}

/// Why the file `name`, which is no song, isn't saved as one.
fn no_song(name: &str) -> Why {
    match form(Path::new(name)) {
        Some(Form::Video) => Why::OneFile,
        _ => Why::NoSound,
    }
}

/// The file called `name` that was downloaded before, if it is as large as that one is. Many files of
/// different sites are called the same.
fn same(name: &str, size: u64, dir: Option<&Path>) -> Option<PathBuf> {
    let folder = dir.map(Path::to_owned).or_else(|| destination(name).0)?;
    let path = folder.join(name);
    let known = fs::metadata(&path).ok()?;
    (known.is_file() && known.len() == size).then_some(path)
}

/// Opens what is kept in `folder`, unless another process has it.
fn open(folder: &Path, wanted: &Wanted, ends: &Arc<Ends>) -> Result<Downloader, Why> {
    let other = |error: io::Error| Why::Other(format!("nothing can be kept of it: {error}"));
    fs::create_dir_all(folder).map_err(other)?;
    let lock = File::create(folder.join("lock")).map_err(other)?;
    lock.try_lock().map_err(|_| Why::Busy)?;
    let folders = Folders {
        dir: wanted.dir.clone(),
        music: wanted.music,
        own: folder.join("parts"),
        ends: ends.clone(),
        _lock: lock,
    };
    Ok(Downloader::new(folder, folders))
}

/// Deletes all that is kept in `folder`, which `downloader` has open.
fn forget(downloader: Downloader, folder: &Path) {
    for download in downloader.state().1.downloads {
        downloader.remove(&download.id);
    }
    downloader.close();
    drop(downloader);
    _ = fs::remove_dir_all(folder);
}

/// Deletes what nobody has gone on with for long in the folders within `folder`.
fn tidy(folder: &Path) {
    let old = |path: &Path| {
        let files = fs::read_dir(path).into_iter().flatten().flatten();
        let newest = files.filter_map(|file| file.metadata().ok()?.modified().ok());
        let newest = newest.max()?;
        SystemTime::now().duration_since(newest).ok()
    };
    for kept in fs::read_dir(folder).into_iter().flatten().flatten() {
        let path = kept.path();
        if old(&path).is_some_and(|age| age > KEPT) {
            let wanted = Wanted {
                music: false,
                lines: 0,
                dir: None,
            };
            if let Ok(downloader) = open(&path, &wanted, &Arc::default()) {
                forget(downloader, &path);
            }
        }
    }
}

/// What the folder is called in which this download is kept. Another quality is another file.
fn key(link: &str, wanted: &Wanted) -> String {
    let what = format!("{link} {} {}", wanted.music, wanted.lines);
    // FNV-1a, which is the same in every version of this program
    let hash = what.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    });
    format!("{hash:016x}")
}

/// Downloads what `link` leads to, whose `place` among the others is said before its name. What has come is
/// kept within `folder` until all of it is there.
fn save(link: &str, wanted: &Wanted, folder: &Path, place: &str) -> Result<Saved, Why> {
    let folder = folder.join(key(link, wanted));
    let ends = Arc::<Ends>::default();
    let downloader = open(&folder, wanted, &ends)?;
    let wish = Wish {
        url: link.to_owned(),
        // Only its sound has to be chosen once it is known that it is a video.
        pick: (!wanted.music).then_some(Pick {
            lines: wanted.lines,
            sound: None,
        }),
        ..Wish::default()
    };
    let Some(id) = downloader.add(wish) else {
        forget(downloader, &folder);
        return Err(Why::Other("it isn't a link".into()));
    };
    let mut line = Line::default();
    let mut is_known = false;
    loop {
        let (_, state) = downloader.state();
        let download = state.downloads.into_iter().find(|it| it.id == id);
        let Some(download) = download else {
            return Err(Why::Stopped);
        };
        if is_stopped() {
            line.clear();
            if download.got > 0 && download.resumes {
                downloader.close();
                eprintln!("Run the same line again to go on from {}.", much(&download));
            } else {
                forget(downloader, &folder);
            }
            return Err(Why::Stopped);
        }
        match &download.stage {
            Stage::Choosing => downloader.choose(&id, sound_of(&download, wanted.lines)),
            Stage::Done(path) => {
                line.clear();
                forget(downloader, &folder);
                return Ok(match ends.is_there.load(Ordering::Relaxed) {
                    true => Saved::There(path.clone()),
                    false => Saved::New(path.clone()),
                });
            }
            Stage::Failed(failure) => {
                line.clear();
                let can_go_on = matches!(
                    failure,
                    Failure::Refused | Failure::Unreachable | Failure::Full | Failure::Unwritable
                );
                if ends.is_no_song.load(Ordering::Relaxed) {
                    forget(downloader, &folder);
                    return Err(no_song(&download.name));
                }
                if !(can_go_on && download.got > 0) {
                    forget(downloader, &folder);
                }
                return Err(Why::Failed(*failure));
            }
            Stage::Looking | Stage::Paused => {}
            // What it is called and how large it is is known now, so not all of it has to come.
            _ if !is_known => {
                is_known = true;
                if wanted.music && !is_song(&download.name) {
                    line.clear();
                    forget(downloader, &folder);
                    return Err(no_song(&download.name));
                }
                let size = download.size.filter(|_| !download.guessed);
                let there = size.and_then(|it| same(&download.name, it, wanted.dir.as_deref()));
                if let Some(path) = there {
                    line.clear();
                    forget(downloader, &folder);
                    return Ok(Saved::There(path));
                }
            }
            _ => {}
        }
        line.show(&download, link, place);
        thread::sleep(EVERY);
    }
}

/// The sound of the video that `download` is, from its best quality of at most so many `lines`. The better
/// sound is mostly with the better picture.
fn sound_of(download: &Download, lines: u32) -> Choice {
    let qualities = download.video.as_ref().map(|video| &video.qualities[..]);
    let qualities = qualities.unwrap_or_default();
    let quality = qualities.iter().position(|it| it.lines <= lines);
    let name = Path::new(&download.name).file_stem().unwrap_or_default();
    Choice {
        name: name.to_string_lossy().into_owned(),
        quality: quality.unwrap_or(qualities.len().saturating_sub(1)),
        sound: 0,
        saving: Saving::Sound,
    }
}

/// How much of `download` has come.
fn much(download: &Download) -> String {
    match download.progress() {
        Some(share) => format!("{}%", (share * 100.) as u32),
        None => DecimalBytes(download.got).to_string(),
    }
}

/// The line in the terminal that says how a download is. Nobody sees it where there is none.
#[derive(Default)]
struct Line {
    bar: Option<ProgressBar>,
    /// Whether it has something to fill
    fills: bool,
}

impl Line {
    fn show(&mut self, download: &Download, link: &str, place: &str) {
        let name = &download.name;
        let share = download.progress();
        let (what, share) = match download.stage {
            Stage::Looking | Stage::Choosing => (format!("{place}Looking up {link}"), None),
            Stage::Reconnecting => {
                let what = format!("{place}{name}: the connection was lost, trying again");
                (what, None)
            }
            Stage::Joining => (format!("{place}Putting {name} together"), None),
            _ if download.got == 0 => (format!("{place}{name}"), share),
            _ if share.is_none() => (format!("{place}{name} {}", pace(download)), None),
            _ => (format!("{place}{name}"), share),
        };
        if self.bar.is_none() || self.fills != share.is_some() {
            self.clear();
            self.fills = share.is_some();
            self.bar = Some(match self.fills {
                true => filling("{prefix} {bar:16}"),
                false => waiting(String::new()),
            });
        }
        if let Some(bar) = &self.bar {
            bar.set_message(what);
            if let Some(share) = share {
                bar.set_prefix(pace(download));
                advance(bar, share);
            }
        }
    }

    fn clear(&mut self) {
        if let Some(bar) = self.bar.take() {
            bar.finish_and_clear();
        }
    }
}

/// How large `download` is, how fast it comes, and how long that still takes, as far as it is known.
fn pace(download: &Download) -> String {
    let size = download.size.filter(|_| !download.guessed);
    let mut said = vec![DecimalBytes(size.unwrap_or(download.got)).to_string()];
    if download.speed > 0 {
        said.push(format!("{}/s", DecimalBytes(download.speed)));
    }
    let left = download.seconds_left().map(length);
    said.extend(left.map(|left| format!("{left} left")));
    said.join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::{BufRead, BufReader, Write},
        net::TcpListener,
    };

    /// A server that gives `content` for whatever is asked for, and where it is.
    fn serve(kind: &'static str, content: &'static [u8]) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let at = format!("http://{}", listener.local_addr().unwrap());
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                thread::spawn(move || {
                    let lines = BufReader::new(&stream).lines().map_while(Result::ok);
                    lines.take_while(|line| !line.is_empty()).for_each(drop);
                    let head = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        content.len()
                    );
                    _ = (&stream).write_all(head.as_bytes());
                    _ = (&stream).write_all(content);
                });
            }
        });
        at
    }

    #[test]
    fn a_file_is_downloaded_once() {
        let own = std::env::temp_dir().join(format!("some-cli-links-{}", std::process::id()));
        let (kept, dir) = (own.join("kept"), own.join("dir"));
        let wanted = |music| Wanted {
            music,
            lines: 1080,
            dir: Some(dir.clone()),
        };
        let first = serve("application/zip", b"example");
        let link = format!("{first}/example.zip");
        let path = dir.join("example.zip");
        let save = |link: &str, music| save(link, &wanted(music), &kept, "");
        assert_eq!(save(&link, false), Ok(Saved::New(path.clone())));
        assert_eq!(fs::read(&path).unwrap(), b"example");
        assert_eq!(save(&link, false), Ok(Saved::There(path)));
        // Another one that is called the same isn't it.
        let other = format!(
            "{}/example.zip",
            serve("application/zip", b"another example")
        );
        let numbered = dir.join("example (2).zip");
        assert_eq!(save(&other, false), Ok(Saved::New(numbered)));

        assert_eq!(save(&link, true), Err(Why::NoSound));
        let video = format!("{first}/example.mp4");
        assert_eq!(save(&video, true), Err(Why::OneFile));
        let song = format!("{first}/example.mp3");
        assert_eq!(save(&song, true), Ok(Saved::New(dir.join("example.mp3"))));
        let page = format!("{}/watch", serve("text/html", b"<!doctype html>"));
        assert_eq!(save(&page, false), Err(Why::Failed(Failure::Page)));
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 3);
        assert_eq!(fs::read_dir(&kept).unwrap().count(), 0, "it isn't needed");
        fs::remove_dir_all(own).unwrap();
    }

    #[test]
    fn what_is_wanted_in_another_way_is_kept_apart() {
        let wanted = Wanted {
            music: false,
            lines: 1080,
            dir: None,
        };
        let one = key("https://example.com/a", &wanted);
        assert_eq!(one, key("https://example.com/a", &wanted));
        assert_ne!(one, key("https://example.com/b", &wanted));
        let smaller = Wanted {
            lines: 720,
            ..wanted
        };
        assert_ne!(one, key("https://example.com/a", &smaller));
    }

    #[test]
    fn only_what_is_open_elsewhere_or_new_stays() {
        let own = std::env::temp_dir().join(format!("some-cli-tidy-{}", std::process::id()));
        let wanted = Wanted {
            music: false,
            lines: 0,
            dir: None,
        };
        let age = |name: &str, days: u64| {
            let folder = own.join(name);
            fs::create_dir_all(&folder).unwrap();
            let file = File::create(folder.join("lock")).unwrap();
            let then = SystemTime::now() - Duration::from_secs(days * 24 * 60 * 60);
            file.set_modified(then).unwrap();
        };
        age("new", 1);
        age("old", 31);
        tidy(&own);
        assert!(own.join("new").exists() && !own.join("old").exists());
        let open = open(&own.join("new"), &wanted, &Arc::default()).unwrap();
        let again = super::open(&own.join("new"), &wanted, &Arc::default());
        assert_eq!(again.err(), Some(Why::Busy));
        drop(open);
        fs::remove_dir_all(own).unwrap();
    }
}
