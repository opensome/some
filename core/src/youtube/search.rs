use serde_json::{Value, json};

use super::{Item, YouTube, items};
use crate::innertube::Client;
use crate::json::Json;
use crate::{Error, Page, Result};

/// What a search finds.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Found {
    pub list: Page<Item>,
    /// What stands between the results under a title of its own, where everything is searched for
    pub shelves: Vec<Shelf>,
}

/// Things YouTube puts beside each other between the results of a search.
#[derive(Clone, Debug, PartialEq)]
pub struct Shelf {
    /// Which of the results of the same [`Found`] it comes before
    pub at: usize,
    pub of: ShelfOf,
    pub items: Vec<Item>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ShelfOf {
    /// The newest videos of the channel of this name
    Newest(String),
    RelatedPlaylists,
}

/// What a search looks for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Search {
    /// Videos, live streams, Shorts, channels, and playlists, in YouTube's order
    #[default]
    All,
    /// Videos and live streams
    Videos,
    Shorts,
    /// What is live now
    Live,
    Channels,
    /// Playlists, courses, and podcasts
    Playlists,
}

impl Search {
    /// The filter as YouTube's address for it holds it. The last field turns off correcting the
    /// words, so what is asked for is what is searched for.
    fn filter(self) -> &'static str {
        match self {
            Self::All => "8AEB",
            Self::Videos => "EgIQAfABAQ%3D%3D",
            Self::Shorts => "EgIQCfABAQ%3D%3D",
            Self::Live => "EgJAAfABAQ%3D%3D",
            Self::Channels => "EgIQAvABAQ%3D%3D",
            Self::Playlists => "EgIQA_ABAQ%3D%3D",
        }
    }

    /// Whether the search is for what `item` is. YouTube puts the channel it thinks is meant
    /// above any kind of results.
    fn wants(self, item: &Item) -> bool {
        match self {
            Self::All => true,
            Self::Videos => matches!(item, Item::Video(_)),
            Self::Shorts => matches!(item, Item::Video(video) if video.short),
            Self::Live => matches!(item, Item::Video(video) if video.live),
            Self::Channels => matches!(item, Item::Channel(_)),
            Self::Playlists => matches!(item, Item::Playlist(_)),
        }
    }
}

impl YouTube {
    /// What YouTube finds for `words`.
    pub fn search(&self, words: &str, kind: Search) -> Result<Found> {
        let answer = self.0.ask(
            Client::Web,
            "en",
            "search",
            json!({"query": words, "params": kind.filter()}),
        )?;
        first(&answer, kind)
    }

    /// The results of `kind` that follow a [`Page`] of them.
    pub fn search_after(&self, next: &str, kind: Search) -> Result<Found> {
        let answer = self
            .0
            .ask(Client::Web, "en", "search", json!({"continuation": next}))?;
        after(&answer, kind)
    }
}

/// Reads `sections`, which hold the results and what to ask for the rest with.
fn read(sections: &[Value], kind: Search) -> Found {
    let mut found = Found::default();
    for section in sections {
        let results = section.list("itemSectionRenderer.contents");
        let parts = if results.is_empty() {
            std::slice::from_ref(section)
        } else {
            results
        };
        for part in parts {
            let shelf = part.at("shelfRenderer");
            if !shelf.is_null() {
                let shelf = shelf_in(shelf, found.list.items.len());
                found.shelves.extend(shelf.filter(|_| kind == Search::All));
                continue;
            }
            let mut page = items::page(std::slice::from_ref(part));
            page.items.retain(|item| kind.wants(item));
            found.list.items.extend(page.items);
            found.list.next = page.next.or(found.list.next);
        }
    }
    found
}

/// The shelf in `body`, unless it is of something the app doesn't show, such as posts.
fn shelf_in(body: &Value, at: usize) -> Option<Shelf> {
    let title = body.words("title")?;
    let of = match title.strip_prefix("Latest from ") {
        Some(channel) => ShelfOf::Newest(channel.to_owned()),
        None if title == "Related playlists" => ShelfOf::RelatedPlaylists,
        None => return None,
    };
    let list = ["verticalListRenderer", "horizontalListRenderer"]
        .into_iter()
        .map(|kind| body.list(&format!("content.{kind}.items")))
        .find(|list| !list.is_empty())?;
    let items = items::page(list).items;
    (!items.is_empty()).then_some(Shelf { at, of, items })
}

fn first(answer: &Value, kind: Search) -> Result<Found> {
    let sections =
        "contents.twoColumnSearchResultsRenderer.primaryContents.sectionListRenderer.contents";
    if !answer.has(sections) {
        return Err(Error::unreadable("no search results"));
    }
    Ok(read(answer.list(sections), kind))
}

fn after(answer: &Value, kind: Search) -> Result<Found> {
    let list =
        items::following_list(answer).ok_or_else(|| Error::unreadable("no more search results"))?;
    Ok(read(list, kind))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::numbers::now;
    use crate::youtube::{Channel, ListKind, Playlist, Video, tests::read as answer};

    fn videos(page: &Page<Item>) -> Vec<&Video> {
        page.items
            .iter()
            .filter_map(|item| {
                if let Item::Video(video) = item {
                    Some(video)
                } else {
                    None
                }
            })
            .collect()
    }

    #[test]
    fn a_video_by_several_channels_leads_to_the_first() {
        let answer = json!([{"videoRenderer": {
            "videoId": "WhWc3b3KhnY",
            "title": {"simpleText": "Spring"},
            "longBylineText": {"runs": [{
                "text": "Blender Studio and Blender",
                "navigationEndpoint": {"showDialogCommand": {}},
            }]},
            "channelThumbnailSupportedRenderers": {"channelThumbnailWithLinkRenderer": {
                "navigationEndpoint": {"browseEndpoint": {"browseId": "UCz75RVbH8q2jdBJ4SnwuZZQ"}},
            }},
        }}]);
        let page = items::page(answer.as_array().unwrap());
        let video = videos(&page)[0];
        assert_eq!(
            (video.channel.as_deref(), video.channel_id.as_deref()),
            (
                Some("Blender Studio and Blender"),
                Some("UCz75RVbH8q2jdBJ4SnwuZZQ")
            )
        );
    }

    #[test]
    fn everything_found_is_read_in_order() {
        let page = first(&answer("search"), Search::All).unwrap().list;
        let ids: Vec<&str> = page.items.iter().map(Item::id).collect();
        assert_eq!(
            ids,
            [
                "PL6B3937A5D230E335",
                "WhWc3b3KhnY",
                "PLav47HAVZMjnTFVZL-aImCQIC0uLZtNCz",
                "UXqq0ZvbOnk",
                "UCz75RVbH8q2jdBJ4SnwuZZQ",
                // From two shelves of Shorts
                "TsdCVxe2lP0",
                "fpMFjdEtMMY",
                "SZ3PLC6Q8Ao",
                "PL8FR6dB_X4",
            ]
        );
        assert!(page.next.is_some());

        let spring = videos(&page)[0];
        assert_eq!(spring.title, "Spring - Blender Open Movie");
        assert_eq!(spring.channel.as_deref(), Some("Blender Studio"));
        assert_eq!(
            spring.channel_id.as_deref(),
            Some("UCz75RVbH8q2jdBJ4SnwuZZQ")
        );
        assert!(
            spring
                .avatar
                .as_deref()
                .unwrap()
                .starts_with("https://yt3.ggpht.com/")
        );
        assert!(
            spring
                .thumbnail
                .as_deref()
                .unwrap()
                .starts_with("https://i.ytimg.com/vi/WhWc3b3KhnY/")
        );
        assert_eq!(
            (spring.seconds, spring.views, spring.live),
            (Some(465), Some(11_080_308), false)
        );
        let years = (now() - spring.published.unwrap()) / (365 * 24 * 60 * 60);
        assert_eq!(years, 7);

        let Item::Playlist(movies) = &page.items[0] else {
            panic!("not a playlist")
        };
        assert_eq!(movies.title, "Official Blender Open Movies");
        assert_eq!(movies.channel.as_deref(), Some("Blender"));
        assert_eq!(
            movies.channel_id.as_deref(),
            Some("UCSMOQeBJ2RAnuFungnQOxLg")
        );
        assert_eq!(
            (movies.videos, movies.mix, movies.square),
            (Some(17), false, false)
        );

        let Item::Channel(studio) = &page.items[4] else {
            panic!("not a channel")
        };
        let Channel {
            name,
            subscribers,
            verified,
            about,
            ..
        } = studio;
        assert_eq!(
            (name.as_str(), *subscribers, *verified),
            ("Blender Studio", Some(579_000), true)
        );
        assert!(
            about
                .as_deref()
                .unwrap()
                .starts_with("Welcome to the official Blender Studio channel!")
        );
    }

    #[test]
    fn only_what_is_looked_for_is_kept() {
        for (kind, found) in [
            (Search::Videos, 6),
            (Search::Shorts, 4),
            (Search::Live, 0),
            (Search::Channels, 1),
            (Search::Playlists, 2),
        ] {
            let page = first(&answer("search"), kind).unwrap().list;
            assert_eq!(page.items.len(), found, "{kind:?}");
            assert!(page.next.is_some());
        }
    }

    #[test]
    fn shorts_are_found_in_shelves_and_between_videos() {
        let short = |id: &str, title: &str| {
            json!({"shortsLockupViewModel": {
                "onTap": {"innertubeCommand": {"reelWatchEndpoint": {"videoId": id}}},
                "overlayMetadata": {
                    "primaryText": {"content": title},
                    "secondaryText": {"content": "32K views"},
                },
            }})
        };
        let list = json!([
            {"itemSectionRenderer": {"contents": [
                {"gridShelfViewModel": {"contents": [short("one", "A cube"), short("two", "Two")]}},
                {"videoRenderer": {"videoId": "long", "title": {"simpleText": "A film"}}},
                {"videoRenderer": {
                    "videoId": "three",
                    "title": {"simpleText": "Three"},
                    "navigationEndpoint": {"reelWatchEndpoint": {"videoId": "three"}},
                }},
                {"gridShelfViewModel": {"contents": [short("four", "Four")]}},
            ]}},
            {"continuationItemRenderer": {
                "continuationEndpoint": {"continuationCommand": {"token": "the rest"}},
            }},
        ]);
        let first_part = json!({"contents": {"twoColumnSearchResultsRenderer": {
            "primaryContents": {"sectionListRenderer": {"contents": list}},
        }}});
        let next_part = json!({"onResponseReceivedCommands": [
            {"appendContinuationItemsAction": {"continuationItems": list}},
        ]});
        for page in [
            first(&first_part, Search::Shorts).unwrap().list,
            after(&next_part, Search::Shorts).unwrap().list,
        ] {
            let ids: Vec<&str> = page.items.iter().map(Item::id).collect();
            assert_eq!(ids, ["one", "two", "three", "four"]);
            assert_eq!(page.next.as_deref(), Some("the rest"));
            let cube = videos(&page)[0];
            assert_eq!((cube.title.as_str(), cube.views), ("A cube", Some(32_000)));
        }
        // Among everything they are where YouTube has them.
        let page = first(&first_part, Search::All).unwrap().list;
        let shorts: Vec<bool> = videos(&page).iter().map(|video| video.short).collect();
        assert_eq!(shorts, [true, true, false, true, true]);
    }

    /// A list of videos as YouTube puts it among the results.
    fn lockup(kind: &str, id: &str, count: &str) -> Value {
        json!({"lockupViewModel": {
            "contentType": format!("LOCKUP_CONTENT_TYPE_{kind}"),
            "contentId": id,
            "contentImage": {"collectionThumbnailViewModel": {"primaryThumbnail": {"thumbnailViewModel": {
                "overlays": [{"thumbnailOverlayBadgeViewModel": {"thumbnailBadges": [
                    {"thumbnailBadgeViewModel": {"text": count}},
                ]}}],
            }}}},
            "metadata": {"lockupMetadataViewModel": {"title": {"content": "All about cubes"}}},
        }})
    }

    /// An answer with `results` as YouTube puts them.
    fn found(results: Value, kind: Search) -> Found {
        read(
            &[json!({"itemSectionRenderer": {"contents": results}})],
            kind,
        )
    }

    #[test]
    fn courses_and_podcasts_are_playlists_of_their_kind() {
        let results = json!([
            lockup("PLAYLIST", "PLa", "17 videos"),
            lockup("COURSE", "PLb", "26 lessons"),
            lockup("PODCAST", "PLc", "1 episode"),
        ]);
        let lists = found(results, Search::Playlists).list.items;
        let lists = lists.iter().map(|item| match item {
            Item::Playlist(list) => (list.kind, list.videos),
            other => panic!("not a playlist: {other:?}"),
        });
        assert_eq!(
            lists.collect::<Vec<_>>(),
            [
                (ListKind::Playlist, Some(17)),
                (ListKind::Course, Some(26)),
                (ListKind::Podcast, Some(1)),
            ]
        );
    }

    #[test]
    fn shelves_are_told_where_they_stand() {
        let video =
            |id: &str| json!({"videoRenderer": {"videoId": id, "title": {"simpleText": id}}});
        let shelf = |title: &str, kind: &str, items: Value| {
            json!({"shelfRenderer": {
                "title": {"simpleText": title},
                "content": {kind: {"items": items}},
            }})
        };
        let results = json!([
            {"channelRenderer": {"channelId": "UCa", "title": {"simpleText": "Cubes"}}},
            shelf("Latest from Cubes", "verticalListRenderer", json!([video("a"), video("b")])),
            shelf("Latest posts from Cubes", "horizontalListRenderer", json!([{"postRenderer": {}}])),
            video("c"),
            shelf("Related playlists", "horizontalListRenderer", json!([lockup("PLAYLIST", "PLa", "2 videos")])),
            video("d"),
        ]);
        let everything = found(results.clone(), Search::All);
        assert_eq!(everything.list.items.len(), 3);
        let shelves = everything.shelves.iter();
        let shelves: Vec<_> = shelves
            .map(|shelf| (shelf.at, shelf.of.clone(), shelf.items.len()))
            .collect();
        assert_eq!(
            shelves,
            [
                (1, ShelfOf::Newest("Cubes".into()), 2),
                (2, ShelfOf::RelatedPlaylists, 1),
            ]
        );
        assert!(found(results, Search::Videos).shelves.is_empty());
    }

    #[test]
    fn the_next_page_is_read() {
        let page = after(&answer("search_more"), Search::All).unwrap().list;
        assert!(!videos(&page).is_empty());
        assert!(page.next.is_some());
    }

    #[test]
    fn live_streams_and_mixes_are_told_apart() {
        let page = first(&answer("search_live"), Search::All).unwrap().list;
        let live = videos(&page)[0];
        assert!(live.live);
        assert_eq!(
            (live.seconds, live.views, live.published),
            (None, Some(13_253), None)
        );
        assert!(!videos(&page)[1].live);

        let mixes: Vec<&Playlist> = page
            .items
            .iter()
            .filter_map(|item| {
                if let Item::Playlist(playlist) = item {
                    Some(playlist)
                } else {
                    None
                }
            })
            .collect();
        assert!(mixes[0].mix);
        assert_eq!((mixes[0].channel.as_deref(), mixes[0].videos), (None, None));
        assert!(!mixes[1].mix);
        assert!(mixes[1].channel.is_some());
    }

    #[test]
    fn an_answer_laid_out_differently_is_an_error() {
        assert!(matches!(
            first(&json!({"contents": {}}), Search::All),
            Err(Error::Unreadable(_))
        ));
        assert!(matches!(
            after(&json!({}), Search::All),
            Err(Error::Unreadable(_))
        ));
    }

    #[test]
    #[ignore = "asks YouTube"]
    fn youtube_still_answers_searches_this_way() {
        let youtube = YouTube::new(crate::Http::default(), "US");
        let page = youtube
            .search("blender open movie", Search::All)
            .unwrap()
            .list;
        assert!(videos(&page).len() > 5, "{page:?}");
        let more = youtube
            .search_after(page.next.as_deref().unwrap(), Search::All)
            .unwrap()
            .list;
        assert!(!more.items.is_empty());
        for (kind, is) in [
            (
                Search::Videos,
                (|item| matches!(item, Item::Video(_))) as fn(&Item) -> bool,
            ),
            (Search::Channels, |item| matches!(item, Item::Channel(_))),
            (Search::Playlists, |item| matches!(item, Item::Playlist(_))),
        ] {
            let page = youtube.search("daft punk", kind).unwrap().list;
            assert!(
                !page.items.is_empty() && page.items.iter().all(is),
                "{kind:?}: {page:?}"
            );
        }
    }
}
