//! What there is to know about a song or a video on this computer.

use std::path::Path;

use gpui_kit::*;
use some_core::read_bitrate;

use crate::{
    app::{Dialog, SomeApp},
    feeds::away,
    icu,
    language::texts,
    media::{Items, Media},
    shell, words,
};

/// How good what is in a file is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Quality {
    /// How wide and how high the picture of a video is
    Picture(u32, u32),
    /// The kbit/s of a song
    Sound(u32),
}

impl Quality {
    /// What the file of `media` says, which has to be read for that.
    pub fn read(media: &Media) -> Option<Self> {
        let path = &media.file()?.path;
        match media {
            Media::Video(_) => {
                let (width, height) = shell::picture_size(path)?;
                Some(Self::Picture(width, height))
            }
            _ => read_bitrate(path).map(Self::Sound),
        }
    }
}

/// How good the file asked about is, once it is read.
#[derive(Default)]
pub struct AboutFile {
    quality: Option<Quality>,
    reading: Option<Task<()>>,
}

impl SomeApp {
    /// Says what there is to know about the only one of `items`.
    pub fn tell_of_file(&mut self, items: Items, cx: &mut Context<Self>) {
        let source = self.services.source.clone();
        let asked = items.first().cloned();
        self.ask_about(Dialog::AboutFile, items);
        self.about_file.quality = None;
        self.about_file.reading = Some(cx.spawn(async move |app, cx| {
            let quality = away(cx, move || source.quality(&asked?)).await;
            let _ = app.update(cx, |app, cx| {
                app.about_file = AboutFile {
                    quality,
                    reading: None,
                };
                cx.notify();
            });
        }));
    }

    /// What is known of the file asked about, each with its name.
    pub fn file_facts(&self) -> Vec<(&'static str, String)> {
        let Some((media, file)) = self
            .subject
            .first()
            .and_then(|media| Some((media, media.file()?)))
        else {
            return Vec::new();
        };
        let text = |part: Option<&std::ffi::OsStr>| {
            part.map(|part| part.to_string_lossy().into_owned())
                .unwrap_or_default()
        };
        let seconds = match media {
            Media::Song(song) => song.seconds,
            Media::Video(video) => video.seconds,
            _ => None,
        };
        let AboutFile { quality, reading } = &self.about_file;
        let quality = if let Media::Video(_) = media {
            let pixels = match quality {
                Some(Quality::Picture(width, height)) => {
                    texts::file_info_pixels(*width as u64, *height as u64)
                }
                // Keeps its place until it is known.
                _ if reading.is_some() => "…".into(),
                _ => String::new(),
            };
            (texts::file_info_resolution(), pixels)
        } else {
            let form = text(file.path.extension()).to_uppercase();
            let form = match quality {
                Some(Quality::Sound(rate)) => texts::file_info_sound(form, *rate as u64),
                _ => form,
            };
            (texts::file_info_format(), form)
        };
        let folder = file.path.parent().map(Path::as_os_str);
        let added = if file.added > 0 {
            icu::day(file.added)
        } else {
            String::new()
        };
        let facts = [
            (texts::file_info_name(), text(file.path.file_name())),
            (texts::list_sort_size(), words::size(file.size)),
            (
                texts::list_sort_length(),
                seconds.map(words::length).unwrap_or_default(),
            ),
            quality,
            (texts::file_info_folder(), text(folder)),
            (texts::list_sort_recent(), added),
        ];
        // Without what isn't known.
        facts
            .into_iter()
            .filter(|(_, fact)| !fact.is_empty())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::local::read_one;
    use core::prelude::v1::test;

    #[test]
    fn a_file_says_how_good_it_is() {
        // Windows only takes whole paths.
        let project = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let folder = project.join(r"core\tests\data");
        let quality = |name: &str| Quality::read(&read_one(&folder.join(name)).unwrap());
        assert!(matches!(quality("song.mp3"), Some(Quality::Sound(1..))));
        assert!(matches!(quality("song.flac"), Some(Quality::Sound(1..))));
        assert_eq!(quality("film.mp4"), Some(Quality::Picture(64, 48)));
    }
}
