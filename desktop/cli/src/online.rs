//! YouTube and YouTube Music, as the app reaches them.

use std::{fs::File, path::Path, sync::atomic::AtomicBool};

use some_core::{
    Http, Listed, Origin, Result, Saving, Wanted,
    music::{Collection, Music, Song},
    youtube::{Item, Stream, YouTube},
};

use crate::{computer, is_stopped};

pub struct Online {
    http: Http,
    pub youtube: YouTube,
    pub music: Music,
}

impl Online {
    pub fn new() -> Self {
        let (http, region) = (Http::default(), computer::region());
        Self {
            youtube: YouTube::new(http.clone(), &region),
            music: Music::new(http.clone(), &region),
            http,
        }
    }

    /// The album or the playlist `id` of YouTube Music, as far as its songs need it: many of an album name
    /// none, since their music video stands in their place.
    fn collection(&self, id: &str) -> Result<Collection> {
        let mut list = Collection {
            id: id.to_owned(),
            title: String::new(),
            details: None,
            cover: None,
            artists: Vec::new(),
        };
        if list.is_album() {
            let page = self.youtube.playlist(id)?.playlist;
            list.title = album(&page.title).to_owned();
            list.cover = page.thumbnail.filter(|_| page.square);
        }
        Ok(list)
    }

    /// Everything in `list`, of videos only the sound if that is wanted as `music`. `found` is told how
    /// many there are so far.
    pub fn all(&self, list: &Listed, music: bool, found: impl Fn(usize)) -> Result<Vec<Wanted>> {
        if list.music {
            let list = self.collection(&list.id)?;
            let songs = whole(found, |after| {
                let page = self.music.songs(&list, after)?;
                Ok((page.items, page.next))
            })?;
            return Ok(songs.into_iter().map(Wanted::Song).collect());
        }
        let items = whole(found, |after| {
            let page = match after {
                None => self.youtube.playlist(&list.id)?.list,
                Some(after) => self.youtube.after(after)?,
            };
            Ok((page.items, page.next))
        })?;
        let videos = items.into_iter().filter_map(|item| match item {
            Item::Video(video) if music => Some(Wanted::SoundOf(video.id)),
            Item::Video(video) => Some(Wanted::Video(video.id)),
            _ => None,
        });
        Ok(videos.collect())
    }
}

/// What YouTube calls an album, as in "Album - Example".
fn album(title: &str) -> &str {
    title.strip_prefix("Album - ").unwrap_or(title)
}

/// All of a list that comes a part at a time: `part` gives one, and what to ask for the next one with.
fn whole<T>(
    found: impl Fn(usize),
    part: impl Fn(Option<&str>) -> Result<(Vec<T>, Option<String>)>,
) -> Result<Vec<T>> {
    let (mut all, mut next) = part(None)?;
    found(all.len());
    while let Some(after) = next {
        if is_stopped() {
            return Err(some_core::Error::Stopped);
        }
        let (items, following) = part(Some(&after))?;
        if items.is_empty() {
            break;
        }
        all.extend(items);
        found(all.len());
        next = following;
    }
    Ok(all)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_list_is_read_to_its_end() {
        let parts = |after: Option<&str>| {
            Ok(match after {
                None => (vec![1, 2], Some("b".to_owned())),
                Some("b") => (vec![3], Some("c".into())),
                Some(_) => (vec![], Some("d".into())),
            })
        };
        assert_eq!(whole(|_| {}, parts).unwrap(), [1, 2, 3]);
    }

    #[test]
    fn an_album_is_called_what_it_is() {
        assert_eq!(album("Album - Example - Live"), "Example - Live");
        assert_eq!(album("Example"), "Example");
    }
}
