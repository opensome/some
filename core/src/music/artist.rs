use std::collections::HashSet;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::home::{page, shelf};
use super::{Artist, Item, Link, Music, Shelf, Song, Watch, rows};
use crate::json::Json;
use crate::youtube::following_list;
use crate::{Error, Page, Result};

/// The page of an artist. What it has none of is left out.
#[derive(Clone, Debug, PartialEq)]
pub struct ArtistPage {
    pub artist: Artist,
    /// What plays the artist's songs in any order
    pub shuffle: Option<Watch>,
    /// What plays songs like the artist's
    pub mix: Option<Watch>,
    pub songs: Option<TopSongs>,
    /// Albums, music videos, and other artists
    pub shelves: Vec<Shelf>,
    pub about: Option<Biography>,
}

/// An artist's most played songs.
#[derive(Clone, Debug, PartialEq)]
pub struct TopSongs {
    pub title: String,
    pub songs: Vec<Song>,
    /// The playlist with the rest of them
    pub list: Option<String>,
}

/// What asks for all of a shelf on an artist's page.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Whole {
    /// Whose it is, which albums don't say there
    pub artist: Link,
    pub id: String,
    pub params: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Biography {
    pub title: String,
    pub text: String,
    /// Such as "6,128,496,727 views"
    pub views: Option<String>,
}

impl Music {
    /// The page of the artist `id`.
    pub fn artist(&self, id: &str) -> Result<ArtistPage> {
        artist(&self.ask("browse", json!({"browseId": id}))?, id)
    }

    /// All albums or videos of a shelf on an artist's page, or what follows `after` among them.
    pub fn whole(&self, whole: &Whole, after: Option<&str>) -> Result<Page<Item>> {
        let fields = match after {
            Some(after) => json!({"continuation": after}),
            None => json!({"browseId": whole.id, "params": whole.params}),
        };
        let page = everything(&self.ask("browse", fields)?, &whole.artist)?;
        // There is more of it than its shelf holds, so YouTube Music left it out this time.
        if after.is_none() && page.items.is_empty() {
            return Err(Error::unreadable("a shelf without anything"));
        }
        Ok(page)
    }
}

fn artist(answer: &Value, id: &str) -> Result<ArtistPage> {
    // The second belongs to those who aren't known as artists, and to some who are.
    let header = ["musicImmersiveHeaderRenderer", "musicVisualHeaderRenderer"]
        .map(|header| answer.at("header").at(header))
        .into_iter()
        .find(|header| !header.is_null())
        .ok_or_else(|| Error::unreadable("no artist"))?;
    let name = header.words("title");
    let name = name.ok_or_else(|| Error::unreadable("an artist without a name"))?;
    let picture = ["thumbnail", "foregroundThumbnail"]
        .iter()
        .find_map(|picture| rows::picture(header.at(picture)));
    let sections = page(answer)?.list("contents");
    let by = Link {
        id: Some(id.to_owned()),
        name: name.clone(),
    };
    Ok(ArtistPage {
        artist: Artist {
            id: id.to_owned(),
            name,
            details: header.words("monthlyListenerCount"),
            picture,
        },
        shuffle: watch(header.at("playButton.buttonRenderer")),
        mix: watch(header.at("startRadioButton.buttonRenderer")),
        songs: sections
            .iter()
            .find_map(|section| top_songs(section.at("musicShelfRenderer"))),
        shelves: sections
            .iter()
            .filter_map(|section| {
                let mut shelf = shelf(section)?;
                name_artist(&mut shelf.items, &by);
                shelf.whole = whole(section, &by);
                Some(shelf)
            })
            .collect(),
        about: sections
            .iter()
            .find_map(|section| biography(section.at("musicDescriptionShelfRenderer"))),
    })
}

/// What a button starts, unless it is turned off.
fn watch(button: &Value) -> Option<Watch> {
    if button.at("isDisabled").as_bool() == Some(true) {
        return None;
    }
    let endpoint = ["watchEndpoint", "watchPlaylistEndpoint"]
        .map(|endpoint| button.at("navigationEndpoint").at(endpoint))
        .into_iter()
        .find(|endpoint| !endpoint.is_null())?;
    Some(Watch {
        song: endpoint.string("videoId"),
        playlist: Some(endpoint.string("playlistId")?),
        // Written as in an address, where the only thing to escape in it is its padding.
        params: endpoint
            .string("params")
            .map(|params| params.replace("%3D", "=")),
    })
}

/// What the button beside a shelf's title leads to.
fn whole(section: &Value, artist: &Link) -> Option<Whole> {
    let header = "musicCarouselShelfRenderer.header.musicCarouselShelfBasicHeaderRenderer";
    let button = section
        .at(header)
        .at("moreContentButton.buttonRenderer.navigationEndpoint.browseEndpoint");
    let id = button.string("browseId")?;
    // Those of live performances and of the artist's own playlists lead to a page that is empty for
    // whoever isn't signed in. The others lead to albums, or to a playlist.
    ["MPAD", "VL"]
        .iter()
        .any(|start| id.starts_with(start))
        .then(|| Whole {
            artist: artist.clone(),
            id,
            params: button.string("params"),
        })
}

/// The albums or the videos in `answer`, which are `artist`'s.
fn everything(answer: &Value, artist: &Link) -> Result<Page<Item>> {
    let list = match following_list(answer) {
        Some(list) => list.as_slice(),
        None => page(answer)?
            .list("contents")
            .iter()
            .flat_map(|section| {
                [
                    section.list("gridRenderer.items"),
                    section.list("musicPlaylistShelfRenderer.contents"),
                ]
            })
            .find(|list| !list.is_empty())
            .unwrap_or_default(),
    };
    let read = |entry: &Value| {
        let row = entry.at("musicResponsiveListItemRenderer");
        if row.is_null() {
            return rows::tile(entry.at("musicTwoRowItemRenderer"));
        }
        let mut item = rows::found(row, false)?;
        if let Item::Video(clip) = &mut item {
            clip.video.seconds = clip.video.seconds.or_else(|| rows::length(row));
        }
        Some(item)
    };
    let mut items: Vec<Item> = list
        .iter()
        .filter_map(read)
        .filter(|item| matches!(item, Item::Collection(_) | Item::Video(_)))
        .collect();
    name_artist(&mut items, artist);
    let next = list.iter().find_map(|entry| {
        entry.string("continuationItemRenderer.continuationEndpoint.continuationCommand.token")
    });
    Ok(Page { items, next })
}

/// Albums on the page of `artist` don't name whose they are.
fn name_artist(items: &mut [Item], artist: &Link) {
    for item in items {
        if let Item::Collection(album) = item
            && album.is_album()
            && album.artists.is_empty()
        {
            album.artists.push(artist.clone());
        }
    }
}

fn top_songs(shelf: &Value) -> Option<TopSongs> {
    let mut known = HashSet::new();
    let songs: Vec<Song> = shelf
        .list("contents")
        .iter()
        .filter_map(|entry| rows::song(entry.at("musicResponsiveListItemRenderer"), false))
        .filter(|song| known.insert(song.id.clone()))
        .collect();
    let list = shelf
        .string("bottomEndpoint.browseEndpoint.browseId")
        .or_else(|| shelf.string("title.runs.0.navigationEndpoint.browseEndpoint.browseId"));
    Some(TopSongs {
        title: shelf.words("title")?,
        songs,
        list: list.map(|list| list.trim_start_matches("VL").to_owned()),
    })
    .filter(|top| !top.songs.is_empty())
}

fn biography(shelf: &Value) -> Option<Biography> {
    Some(Biography {
        title: shelf.words("header")?,
        text: shelf.words("description")?,
        views: shelf.words("subheader"),
    })
}

#[cfg(test)]
mod tests {
    use super::super::tests::read as answer;
    use super::*;

    const DAFT_PUNK: &str = "UCRr1xG_2WIDs18a6cIiCxeA";

    #[test]
    fn a_shelf_leads_to_all_of_it() {
        let by = Link {
            id: Some("UCa".into()),
            name: "Example".into(),
        };
        let shelf = |id: &str| {
            let button = json!({"buttonRenderer": {"navigationEndpoint": {
                "browseEndpoint": {"browseId": id, "params": "p"},
            }}});
            json!({"musicCarouselShelfRenderer": {"header": {
                "musicCarouselShelfBasicHeaderRenderer": {"moreContentButton": button},
            }}})
        };
        let albums = whole(&shelf("MPADUCa"), &by).unwrap();
        assert_eq!(
            (albums.id.as_str(), albums.params.as_deref()),
            ("MPADUCa", Some("p"))
        );
        assert!(whole(&shelf("VLPLa"), &by).is_some());
        // The empty page.
        assert!(whole(&shelf("UCa"), &by).is_none());

        let sections = |section: Value| {
            json!({"contents": {"singleColumnBrowseResultsRenderer": {"tabs": [
                {"tabRenderer": {"content": {"sectionListRenderer": {"contents": [section]}}}},
            ]}}})
        };
        let grid = sections(
            json!({"gridRenderer": {"items": [{"musicTwoRowItemRenderer": {
                "title": {"runs": [{"text": "Cubes"}]},
                "subtitle": {"runs": [{"text": "Album"}, {"text": " • "}, {"text": "2023"}]},
                "thumbnailOverlay": {"musicItemThumbnailOverlayRenderer": {"content": {
                    "musicPlayButtonRenderer": {"playNavigationEndpoint": {
                        "watchPlaylistEndpoint": {"playlistId": "OLAK5uy_a"},
                    }},
                }}},
            }}]}}),
        );
        let page = everything(&grid, &by).unwrap();
        let [Item::Collection(album)] = &page.items[..] else {
            panic!("not an album: {page:?}")
        };
        assert_eq!((&album.artists[0], page.next), (&by, None));

        let video = json!({"musicResponsiveListItemRenderer": {
            "overlay": {"musicItemThumbnailOverlayRenderer": {"content": {
                "musicPlayButtonRenderer": {"playNavigationEndpoint": {"watchEndpoint": {
                    "videoId": "a",
                    "watchEndpointMusicSupportedConfigs": {"watchEndpointMusicConfig": {
                        "musicVideoType": "MUSIC_VIDEO_TYPE_OMV",
                    }},
                }}},
            }}},
            "flexColumns": [{"musicResponsiveListItemFlexColumnRenderer": {
                "text": {"runs": [{"text": "Cubes"}]},
            }}],
            "fixedColumns": [{"musicResponsiveListItemFixedColumnRenderer": {
                "text": {"runs": [{"text": "3:45"}]},
            }}],
        }});
        let more = json!({"continuationItemRenderer": {
            "continuationEndpoint": {"continuationCommand": {"token": "the rest"}},
        }});
        let list = json!([video, more]);
        for answer in [
            sections(json!({"musicPlaylistShelfRenderer": {"contents": list}})),
            json!({"onResponseReceivedActions": [
                {"appendContinuationItemsAction": {"continuationItems": list}},
            ]}),
        ] {
            let page = everything(&answer, &by).unwrap();
            let [Item::Video(clip)] = &page.items[..] else {
                panic!("not a video: {page:?}")
            };
            assert_eq!(clip.video.seconds, Some(225));
            assert_eq!(page.next.as_deref(), Some("the rest"));
        }
    }

    #[test]
    fn an_artists_page_has_songs_and_shelves() {
        let page = artist(&answer("music_artist"), DAFT_PUNK).unwrap();
        assert_eq!(page.artist.name, "Daft Punk");
        assert_eq!(
            page.artist.details.as_deref(),
            Some("75.7M monthly audience")
        );
        assert!(page.artist.picture.is_some());
        let shuffle = page.shuffle.unwrap();
        assert_eq!(shuffle.song.as_deref(), Some("qe8Q7mjxjig"));
        assert_eq!(shuffle.params.as_deref(), Some("wAEB8gECGAE="));
        let mix = page.mix.unwrap();
        assert_eq!(mix.song, None);
        assert_eq!(mix.playlist.as_deref(), Some("RDEMni3jl65KF37F9JYsJM8DGg"));

        let top = page.songs.unwrap();
        assert_eq!(top.title, "Top songs");
        assert_eq!(
            top.list.as_deref(),
            Some("OLAK5uy_lNVBcjNtiCwq-n95uoxJ-Gd4vsfMkyZNs")
        );
        assert!(top.songs[0].album.is_some());
        assert_eq!(top.songs[0].artists[0].name, "Daft Punk");

        let titles: Vec<&str> = page
            .shelves
            .iter()
            .map(|shelf| shelf.title.as_str())
            .collect();
        assert_eq!(
            titles,
            [
                "Albums",
                "Singles & EPs",
                "Videos",
                "Live performances",
                "Featured on",
                "Playlists by Daft Punk",
                "Fans might also like"
            ]
        );
        let first = |shelf: usize| &page.shelves[shelf].items[0];
        let Item::Collection(album) = first(0) else {
            panic!("an album");
        };
        assert_eq!(album.artists[0].id.as_deref(), Some(DAFT_PUNK));
        let Item::Video(clip) = first(2) else {
            panic!("a video");
        };
        assert_eq!(clip.video.channel.as_deref(), Some("Daft Punk"));
        assert!(clip.video.remark.as_deref().unwrap().ends_with("views"));
        assert_eq!(clip.artists[0].id.as_deref(), Some(DAFT_PUNK));
        let Item::Collection(playlist) = first(4) else {
            panic!("a playlist");
        };
        assert!(playlist.artists.is_empty());
        let Item::Artist(other) = first(6) else {
            panic!("an artist");
        };
        assert!(other.details.is_some());

        let about = page.about.unwrap();
        assert!(about.text.starts_with("Daft Punk"));
        assert!(about.views.unwrap().ends_with("views"));
    }

    #[test]
    #[ignore = "asks YouTube Music"]
    fn youtube_music_still_answers_artists_this_way() {
        let music = Music::new(crate::Http::default(), "TR").speaking("tr");
        let page = music.artist(DAFT_PUNK).unwrap();
        assert_eq!(page.artist.name, "Daft Punk");
        assert!(page.songs.is_some() && page.about.is_some());
        assert!(page.shelves.len() > 3);
        for watch in [page.shuffle.unwrap(), page.mix.unwrap()] {
            assert!(music.queue(&watch, None).unwrap().items.len() > 10);
        }
        let whole: Vec<&Whole> = page
            .shelves
            .iter()
            .filter_map(|it| it.whole.as_ref())
            .collect();
        assert_eq!(whole.len(), 3);
        for whole in whole {
            assert!(music.whole(whole, None).unwrap().items.len() > 3);
        }
        assert!(music.artist("UCaaaaaaaaaaaaaaaaaaaaaa").is_err());
    }
}
