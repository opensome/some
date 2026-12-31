//! YouTube and YouTube Music, as the app reaches them.

use std::{fs::File, path::Path, sync::atomic::AtomicBool};

use some_core::{
    Http, Listed, Origin, Result, Saving, Wanted,
    music::{Collection, Music, Song},
    youtube::{Item, Playlist, Stream, YouTube},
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
        let list = Playlist {
            id: id.to_owned(),
            ..Playlist::default()
        };
        let list = Collection::from(list);
        if !list.is_album() {
            return Ok(list);
        }
        let page = self.youtube.playlist(id)?.playlist;
        let is_cover = page.square;
        let mut album = Collection::from(page);
        album.cover = album.cover.filter(|_| is_cover);
        Ok(album)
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
        kept: Option<&Path>,
        stop: &AtomicBool,
        progress: &dyn Fn(f32),
    ) -> Result<()> {
        let file = File::create(path)?;
        self.youtube
            .save(stream, saving, file, kept, stop, progress)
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
}
