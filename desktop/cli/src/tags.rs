//! Shows what songs say about themselves, and corrects it in the files themselves.

use std::path::{Path, PathBuf};

use clap::{Args, ValueEnum};
use serde::Serialize;
use some_core::media::{self, Cover, Details};

use crate::{
    Trouble, files, is_stopped,
    media::{open, said, told},
    terminal::{columns, give, json, plain},
};

/// The files, and what is to be corrected in them.
#[derive(Args, Debug, Default)]
pub struct Tags {
    /// The songs
    #[arg(value_name = "FILE", required = true)]
    files: Vec<PathBuf>,

    /// Set the title
    #[arg(long, value_parser = text)]
    title: Option<String>,

    /// Set who made it, all in one line
    #[arg(long, value_parser = text)]
    artist: Option<String>,

    /// Set the album it is on
    #[arg(long, value_parser = text)]
    album: Option<String>,

    /// Set whose album that is
    #[arg(long, value_name = "ARTIST", value_parser = text)]
    album_artist: Option<String>,

    /// Set the year it came out
    #[arg(long, value_parser = clap::value_parser!(u16).range(1..=9999))]
    year: Option<u16>,

    /// Set its number on the album
    #[arg(long, value_name = "NUMBER", value_parser = clap::value_parser!(u32).range(1..))]
    track: Option<u32>,

    /// Set the cover, which is a JPEG or a PNG
    #[arg(long, value_name = "PICTURE")]
    cover: Option<PathBuf>,

    /// Remove something, or several with commas between them
    #[arg(long, value_name = "WHAT", value_delimiter = ',')]
    remove: Vec<Field>,

    /// Give what they say as JSON
    #[arg(long)]
    json: bool,
}

/// PowerShell leaves an empty text out, and the next word would take its place.
fn text(typed: &str) -> Result<String, &'static str> {
    match typed.trim() {
        "" => Err("it is empty. Say what goes with --remove"),
        text => Ok(text.to_owned()),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
enum Field {
    Title,
    Artist,
    Album,
    AlbumArtist,
    Year,
    Track,
    Cover,
}

/// What a song says.
#[derive(Debug, PartialEq, Serialize)]
struct Said {
    file: String,
    title: Option<String>,
    artist: Option<String>,
    album: Option<String>,
    album_artist: Option<String>,
    year: Option<u16>,
    track: Option<u32>,
    /// Whether it has one
    cover: bool,
}

impl Said {
    fn read(path: &Path) -> media::Result<Self> {
        let mut file = open(path)?;
        let details = Details::read(&mut file)?;
        Ok(Self {
            file: path.display().to_string(),
            title: details.title,
            artist: details.artist,
            album: details.album,
            album_artist: details.album_artist,
            year: details.year,
            track: details.track,
            cover: media::cover(&mut file)?.is_some(),
        })
    }

    /// It as lines with what each part is called.
    fn rows(&self) -> Vec<[String; 2]> {
        let number = |number: Option<u32>| number.map(|number| number.to_string());
        let parts = [
            ("Title", self.title.clone()),
            ("Artist", self.artist.clone()),
            ("Album", self.album.clone()),
            ("Album artist", self.album_artist.clone()),
            ("Year", number(self.year.map(Into::into))),
            ("Track", number(self.track)),
            ("Cover", self.cover.then(|| "yes".into())),
        ];
        let parts = parts.into_iter();
        parts
            .map(|(name, value)| [name.to_owned(), plain(value.unwrap_or("-".into()))])
            .collect()
    }
}

impl Tags {
    fn corrects(&self) -> bool {
        let texts = [&self.title, &self.artist, &self.album, &self.album_artist];
        texts.iter().any(|text| text.is_some())
            || self.year.is_some()
            || self.track.is_some()
            || self.cover.is_some()
            || !self.remove.is_empty()
    }

    /// What a song that says `details` is to say.
    fn corrected(&self, details: Details) -> Details {
        fn one<T: Clone>(new: &Option<T>, old: Option<T>, goes: bool) -> Option<T> {
            new.clone().or(old.filter(|_| !goes))
        }
        let goes = |field| self.remove.contains(&field);
        let album_artist = details.album_artist;
        Details {
            title: one(&self.title, details.title, goes(Field::Title)),
            artist: one(&self.artist, details.artist, goes(Field::Artist)),
            album: one(&self.album, details.album, goes(Field::Album)),
            album_artist: one(&self.album_artist, album_artist, goes(Field::AlbumArtist)),
            year: one(&self.year, details.year, goes(Field::Year)),
            track: one(&self.track, details.track, goes(Field::Track)),
        }
    }

    /// Corrects the file at `path`, with this picture as its cover if there is one.
    fn correct(&self, path: &Path, picture: Option<&[u8]>) -> media::Result<()> {
        let details = Details::read(&mut open(path)?)?;
        let cover = match picture {
            Some(picture) => Cover::Replace(picture),
            None if self.remove.contains(&Field::Cover) => Cover::Remove,
            None => Cover::Keep,
        };
        files::correct(path, &self.corrected(details), cover)
    }
}

/// The picture at `path`, if it can be a cover.
fn picture(path: &Path) -> Result<Vec<u8>, Trouble> {
    let failed = |why| {
        Trouble::Failed(format!(
            "couldn't use {} as the cover: {why}",
            path.display()
        ))
    };
    let picture = std::fs::read(path).map_err(|error| failed(error.to_string()))?;
    let is_picture = picture.starts_with(b"\xff\xd8") || picture.starts_with(b"\x89PNG");
    match is_picture {
        true => Ok(picture),
        false => Err(failed("it isn't a JPEG or a PNG".into())),
    }
}

pub fn run(tags: &Tags) -> Result<(), Trouble> {
    let picture = tags.cover.as_deref().map(picture).transpose()?;
    let mut all_done = true;
    let mut shown = Vec::new();
    for (index, path) in tags.files.iter().enumerate() {
        if is_stopped() {
            return Err(Trouble::Stopped);
        }
        let name = path.display();
        if tags.corrects() {
            // Relative to nothing, a file has no folder to be written in.
            let whole = std::path::absolute(path).unwrap_or_else(|_| path.clone());
            let corrected = tags.correct(&whole, picture.as_deref()).map_err(said);
            if told(&format!("correct {name}"), corrected)? {
                eprintln!("Corrected {name}");
            } else {
                all_done = false;
                continue;
            }
            if !tags.json {
                continue;
            }
        }
        match Said::read(path).map_err(said) {
            Ok(song) if tags.json => shown.push(song),
            Ok(song) => {
                if tags.files.len() > 1 {
                    let gap = if index > 0 { "\n" } else { "" };
                    give(format!("{gap}{name}"));
                }
                columns(&song.rows(), 1).iter().for_each(give);
            }
            Err(why) => all_done &= told(&format!("read {name}"), Err(why))?,
        }
    }
    if tags.json {
        give(json(&shown));
    }
    match all_done {
        true => Ok(()),
        false => Err(Trouble::Said),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn a_song_is_corrected_in_its_place() {
        let folder = std::env::temp_dir().join(format!("some-cli-tags-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let song = folder.join("song.mp3");
        let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../core/tests/data");
        fs::copy(data.join("song.mp3"), &song).unwrap();
        let cover = folder.join("cover.png");
        fs::write(&cover, b"\x89PNG\r\n\x1a\n and the rest of it").unwrap();
        let of = |tags: Tags| {
            let files = vec![song.clone()];
            run(&Tags { files, ..tags }).unwrap();
            Said::read(&song).unwrap()
        };

        let now = of(Tags {
            title: Some("Example title".into()),
            artist: Some("Example artist".into()),
            year: Some(2020),
            cover: Some(cover.clone()),
            ..Tags::default()
        });
        let [title, artist] = ["Example title", "Example artist"].map(|text| Some(text.into()));
        assert_eq!(
            (&now.title, &now.artist, now.year),
            (&title, &artist, Some(2020))
        );
        assert!(now.cover);
        // Everything else stays.
        let now = of(Tags {
            remove: vec![Field::Artist, Field::Cover],
            track: Some(3),
            ..Tags::default()
        });
        assert_eq!((&now.title, now.artist, now.track), (&title, None, Some(3)));
        assert!(!now.cover);

        let failed = run(&Tags {
            files: vec![folder.join("gone.mp3"), cover, song.clone()],
            ..Tags::default()
        });
        assert_eq!(failed, Err(Trouble::Said));
        fs::remove_dir_all(folder).unwrap();
    }
}
