//! Makes new files of the user's songs and videos, as the tools of the app do: nothing is coded anew.

use std::{
    fs::File,
    io::ErrorKind,
    path::{Path, PathBuf},
};

use clap::{ArgGroup, Args};
use some_core::{
    Saving,
    media::{self, About, Error, Keep, Make, Media, Work, read_time},
};

use crate::{
    STOP, Trouble, computer, files,
    terminal::{advance, complain, counted, give, plain, progress},
};

/// How much earlier than asked a part may start without that being said, in seconds
const NEAR: f64 = 0.1;

/// Which part of what to keep.
#[derive(Args, Debug)]
#[command(group(ArgGroup::new("ends").args(["from", "to"]).required(true).multiple(true)))]
pub struct Cut {
    /// The song or the video
    #[arg(value_name = "FILE")]
    file: PathBuf,

    /// Where the part starts, such as 1:02 or 62.4, or else where the file does
    #[arg(long, value_name = "TIME", value_parser = time)]
    from: Option<f64>,

    /// Where it ends, or else where the file does
    #[arg(long, value_name = "TIME", value_parser = time)]
    to: Option<f64>,

    /// The new file, instead of one beside the old
    #[arg(short, long, value_name = "FILE")]
    output: Option<PathBuf>,
}

fn time(typed: &str) -> Result<f64, &'static str> {
    read_time(typed).ok_or("it isn't a time, such as 1:02:03 or 62.4")
}

/// `seconds` as they can be typed, such as "1:02.4".
fn clock(seconds: f64) -> String {
    let tenths = (seconds * 10.).round() as u64;
    let time = crate::search::length(tenths / 10);
    match tenths % 10 {
        0 => time,
        tenth => format!("{time}.{tenth}"),
    }
}

/// Where a new file goes, and what it is called there without its ending.
struct Place<'a> {
    folder: &'a Path,
    name: String,
    /// Whether it can be elsewhere if nothing can be written there
    moves: bool,
}

impl<'a> Place<'a> {
    /// Beside the one at `path`, called as that with what `mark` adds.
    fn beside(path: &'a Path, mark: &str) -> Self {
        let name = path.file_stem().unwrap_or_default().to_string_lossy();
        Self {
            folder: path.parent().unwrap_or(Path::new(".")),
            name: format!("{name}{mark}"),
            moves: true,
        }
    }
}

/// `error` for the end of a sentence, or that the user has stopped it.
pub fn said(error: Error) -> Trouble {
    Trouble::Failed(match error {
        Error::Stopped => return Trouble::Stopped,
        Error::Unsupported("this kind of file") => {
            "it isn't a kind of file that can be read".into()
        }
        Error::Io(error) if error.kind() == ErrorKind::NotFound => "there is no such file".into(),
        error => error.to_string(),
    })
}

/// Says that `what` failed if it did, so that others can go on, unless the user has stopped it.
pub fn told(what: &str, done: Result<(), Trouble>) -> Result<bool, Trouble> {
    match done {
        Err(Trouble::Failed(why)) => {
            complain(&format!("couldn't {what}: {why}"));
            Ok(false)
        }
        done => done.map(|()| true),
    }
}

/// Opens the file at `path`.
pub fn open(path: &Path) -> media::Result<File> {
    if path.is_dir() {
        return Err(Error::Unsupported("a folder"));
    }
    Ok(File::open(path)?)
}

/// Makes what `make` says of the file at `path` and gives where it is.
fn write(path: &Path, media: &Media, make: &Make, place: &Place) -> Result<(), Trouble> {
    let bar = progress(place.name.clone());
    let work = Work {
        stop: &STOP,
        progress: &|share| advance(&bar, share),
    };
    let is_song = !media.about().pictures || matches!(make.keep, Keep::Sound(_));
    let saving = if is_song {
        Saving::Sound
    } else {
        Saving::Video
    };
    let elsewhere = || computer::save_folder(saving).filter(|_| place.moves);
    let made = files::make(
        path,
        media,
        make,
        place.folder,
        &place.name,
        elsewhere,
        &work,
    );
    bar.finish_and_clear();
    give(made.map_err(said)?.display());
    Ok(())
}

/// `path` in full, as what is made of it is said so, too.
fn whole(path: &Path) -> PathBuf {
    std::path::absolute(path).unwrap_or_else(|_| path.to_owned())
}

pub fn cut(cut: &Cut) -> Result<(), Trouble> {
    let what = format!("cut {}", cut.file.display());
    match told(&what, part(cut))? {
        true => Ok(()),
        false => Err(Trouble::Said),
    }
}

fn part(cut: &Cut) -> Result<(), Trouble> {
    let path = whole(&cut.file);
    let media = open(&path).and_then(|mut file| Media::read(&mut file));
    let media = media.map_err(said)?;
    let length = media.about().seconds;
    let (from, to) = (cut.from.unwrap_or(0.), cut.to.unwrap_or(length).min(length));
    if from >= length {
        let what = format!("it is only {} long", clock(length));
        return Err(Trouble::Misused(what));
    }
    if from >= to {
        return Err(Trouble::Misused("the part ends before it starts".into()));
    }
    let output = cut.output.as_deref().map(whole);
    let place = match &output {
        Some(output) => named(output, media.ending(Keep::All))?,
        None => Place::beside(&path, " (cut)"),
    };
    let make = Make {
        keep: Keep::All,
        part: Some(from..to),
    };
    write(&path, &media, &make, &place)?;
    let start = media.start(Keep::All, from);
    if from - start > NEAR {
        eprintln!(
            "It starts at {}, since a video can only start at some of its pictures",
            clock(start)
        );
    }
    Ok(())
}

/// The place the user has named, for a file with this `ending`.
fn named<'a>(output: &'a Path, ending: &str) -> Result<Place<'a>, Trouble> {
    let misused = |what: String| Err(Trouble::Misused(what));
    if output.exists() {
        return misused(format!("{} is there already", output.display()));
    }
    let given = output.extension().unwrap_or_default().to_string_lossy();
    if !given.eq_ignore_ascii_case(ending) {
        return misused(format!(
            "the new file is of the same kind, so its name has to end in .{ending}"
        ));
    }
    Ok(Place {
        moves: false,
        ..Place::beside(output, "")
    })
}

/// What becomes of the sound of a video.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sound {
    /// It is all that stays: the one with this number, or else the first.
    Alone(Option<usize>),
    Gone,
}

/// Makes a new file of each of the videos at `paths`. One that fails doesn't keep the others from being
/// made.
pub fn sound(paths: &[PathBuf], sound: Sound) -> Result<(), Trouble> {
    let mut all_made = true;
    for path in paths {
        let what = match sound {
            Sound::Alone(_) => "take the sound out of",
            Sound::Gone => "remove the sound of",
        };
        let what = format!("{what} {}", path.display());
        all_made &= told(&what, parted(&whole(path), sound))?;
    }
    match all_made {
        true => Ok(()),
        false => Err(Trouble::Said),
    }
}

fn parted(path: &Path, sound: Sound) -> Result<(), Trouble> {
    let failed = |why: &str| Err(Trouble::Failed(why.into()));
    let media = open(path).and_then(|mut file| Media::read(&mut file));
    let media = media.map_err(said)?;
    let about = media.about();
    if !about.pictures {
        return failed("it is a song, not a video");
    }
    if about.sounds.is_empty() {
        return failed("it has none");
    }
    let (keep, mark) = match sound {
        Sound::Gone => (Keep::Silent, " (silent)"),
        Sound::Alone(number) => {
            let number = number.unwrap_or(1);
            if number > about.sounds.len() {
                return failed(&format!("it only has {}", tracks(&about)));
            }
            (Keep::Sound(number - 1), "")
        }
    };
    let make = Make { keep, part: None };
    write(path, &media, &make, &Place::beside(path, mark))?;
    if about.sounds.len() > 1 && sound == Sound::Alone(None) {
        eprintln!("That is its first track. It has {}", tracks(&about));
    }
    Ok(())
}

/// The sounds of a video with the numbers they are picked by, such as "track 1 (en), track 2 (de)".
fn tracks(about: &About) -> String {
    let tracks = about.sounds.iter().enumerate().map(|(index, sound)| {
        let known = [&sound.language, &sound.name].map(Option::as_deref);
        let mut known: Vec<_> = known.into_iter().flatten().map(plain).collect();
        if known.is_empty() {
            known.push(counted(sound.channels.into(), "channel"));
        }
        format!("track {} ({})", index + 1, known.join(", "))
    });
    let tracks: Vec<_> = tracks.collect();
    tracks.join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    /// A folder with some of the files the core is tested with, which is gone with it.
    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str, files: &[&str]) -> Self {
            let folder = std::env::temp_dir().join(format!("some-{name}-{}", std::process::id()));
            fs::create_dir_all(&folder).unwrap();
            let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../core/tests/data");
            for file in files {
                fs::copy(data.join(file), folder.join(file)).unwrap();
            }
            Self(folder)
        }

        fn at(&self, name: &str) -> PathBuf {
            self.0.join(name)
        }

        fn about(&self, name: &str) -> About {
            Media::read(&mut open(&self.at(name)).unwrap())
                .unwrap()
                .about()
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_part_is_cut_out() {
        let folder = Folder::new("cli-cut", &["song.mp3"]);
        let part = |from, to, output: Option<&str>| {
            cut(&Cut {
                file: folder.at("song.mp3"),
                from,
                to,
                output: output.map(|name| folder.at(name)),
            })
        };
        part(Some(0.5), Some(1.5), None).unwrap();
        assert!((folder.about("song (cut).mp3").seconds - 1.).abs() < 0.1);
        part(None, Some(1.), Some("start.MP3")).unwrap();
        assert!((folder.about("start.mp3").seconds - 1.).abs() < 0.1);
        for (from, to, output) in [
            (Some(1.), Some(0.5), None),
            (Some(600.), None, None),
            (Some(1.), None, Some("start.mp3")),
            (Some(1.), None, Some("start.wav")),
        ] {
            assert!(matches!(part(from, to, output), Err(Trouble::Misused(_))));
        }
        let gone = Cut {
            file: folder.at("gone.mp3"),
            from: Some(1.),
            to: None,
            output: None,
        };
        assert_eq!(
            super::part(&gone),
            Err(Trouble::Failed("there is no such file".into()))
        );
        assert_eq!(fs::read_dir(&folder.0).unwrap().count(), 3);
    }

    #[test]
    fn a_video_and_its_sound_are_parted() {
        let folder = Folder::new("cli-sound", &["film.mp4", "song.mp3"]);
        // The song has no pictures, which doesn't keep the video from being done.
        let files = ["song.mp3", "film.mp4"].map(|name| folder.at(name));
        assert_eq!(sound(&files, Sound::Alone(None)), Err(Trouble::Said));
        let about = folder.about("film.m4a");
        assert_eq!((about.pictures, about.sounds.len()), (false, 1));
        sound(&files[1..], Sound::Gone).unwrap();
        let about = folder.about("film (silent).mp4");
        assert_eq!((about.pictures, about.sounds.len()), (true, 0));
        assert_eq!(
            sound(&files[1..], Sound::Alone(Some(9))),
            Err(Trouble::Said)
        );
        assert_eq!(fs::read_dir(&folder.0).unwrap().count(), 4);
    }

    #[test]
    fn times_are_said_as_they_are_typed() {
        for time in ["0:07", "1:02.4", "1:00:05"] {
            assert_eq!(clock(read_time(time).unwrap()), time);
        }
    }
}
