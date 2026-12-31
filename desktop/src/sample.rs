//! Made-up content for the tests and the pictures of the design. The app itself has none of it.

use std::{
    path::Path,
    rc::Rc,
    sync::{Arc, atomic::AtomicBool},
};

use image::{Rgba, RgbaImage};
use some_core::{
    File, Origin, Page, Saving, Store, Subscription, downloader,
    hls::{Subtitles, Tracks},
    library::Library,
    music::{Artist, ArtistPage, Biography, Collection, Link, Mood, Song, TopSongs, Watch, Whole},
    nearby::{self, Device, End, Failure, Fate, Kind, Offer, Offered, Stage, Transfer},
    recognition::{Listening, Recognized},
    releases::Release,
    sponsorblock::{self, Skip},
    youtube::{
        Channel, ChannelPage, Chapter, Details, ListKind, Newest, Playlist, Stream, Tab, Video,
    },
};

#[cfg(feature = "capture")]
use some_core::sync;

#[cfg(feature = "capture")]
use crate::transfers::{Picked, What};
use crate::{
    about_file::Quality,
    app::{Kept, SomeApp},
    library::Keeper,
    local::{self, Found},
    media::{Items, Media},
    pictures::to_image,
    recorder::{Choice, Recorder, Target},
    source::{About, Between, Of, Part, Query, Services, Shelf, Source},
    words,
};

/// The ID of what YouTube never plays because it takes the app for a bot
pub const REFUSED: &str = "refused";

/// Answers everything with made-up content, and keeps nothing.
struct Samples;

pub fn services() -> Services {
    Services {
        source: Arc::new(Samples),
        store: Store::default(),
        cache: Store::default(),
        library: Keeper::new(Library::passing()),
        plays: false,
        folders: None,
        saved: None,
        recordings: None,
        nearby: None,
        downloader: None,
        saver: None,
        sync: None,
        microphone: |_| Ok(()),
    }
}

/// A screen and windows with nothing real on them, and what was recorded of them.
pub fn recorder() -> Recorder {
    let picture = |hue: u32| {
        let mut picture = RgbaImage::from_pixel(640, 360, Rgba([32, 34, 44, 255]));
        for (x, y, pixel) in picture.enumerate_pixels_mut() {
            if (40..600).contains(&x) && (40..300).contains(&y) {
                let part = (x / 4 + y / 3 + hue * 60) as u8;
                *pixel = Rgba([60 + part / 3, 80 + part / 4, 150 - part / 5, 255]);
            }
        }
        Some(Arc::new(to_image(picture)))
    };
    let choice = |target, name: &str, hue| Choice {
        target,
        name: name.to_owned().into(),
        picture: picture(hue),
    };
    let names = [
        "Example browser",
        "Example game",
        "Notes",
        "Example editor",
        "Files",
    ];
    let windows = names.iter().enumerate();
    let made = videos(3)
        .to_vec()
        .into_iter()
        .enumerate()
        .map(|(index, media)| {
            let Media::Video(video) = media else {
                return media;
            };
            Media::Video(Video {
                title: format!("Screen recording 12.28.2026 12.{}", 40 - index),
                file: Some(File {
                    path: format!("C:/Example/{index}.mp4").into(),
                    size: 48_000_000,
                    added: 0,
                }),
                ..video
            })
        });
    let mut recorder = Recorder::default();
    recorder.screens = vec![choice(Target::Screen(1), "Screen 1", 0)];
    recorder.windows = windows
        .map(|(index, name)| choice(Target::Window(index as isize), name, index as u32))
        .collect();
    recorder.looked = true;
    recorder.made = made.collect();
    recorder
}

/// Downloads in each state one can be in, of files that nobody has.
pub fn downloads() -> downloader::State {
    use downloader::{Download, Failure, Stage};
    let quality = |lines: u32, size: u64, sounds: &[&str]| {
        serde_json::json!({
            "lines": lines, "rate": null, "size": size, "sounds": sounds,
            "pictures": "https://example.com/", "sound_lists": [],
        })
    };
    let sounds = ["English", "Turkish"];
    let video = serde_json::json!({
        "seconds": 5400.,
        "qualities": [
            quality(1080, 2_900_000_000, &sounds),
            quality(720, 1_600_000_000, &sounds),
            quality(480, 820_000_000, &[]),
        ],
    });
    let video = serde_json::from_value(video).expect("it is one");
    let there = |name: &str| Stage::Done(format!("C:/Example/{name}").into());
    let downloads = [
        ("Example film.mp4", Stage::Choosing, 0, None),
        ("example-4.2.1-x64.iso", Stage::Running, 1_240, Some(5_800)),
        ("Example lecture 3.mp4", Stage::Running, 96, Some(280)),
        ("Example archive.zip", Stage::Reconnecting, 310, Some(740)),
        ("Example episode.mp4", Stage::Joining, 612, Some(612)),
        ("Example backup.7z", Stage::Paused, 2_050, Some(8_300)),
        ("Example data.csv", Stage::Waiting, 0, Some(64)),
        ("example.com", Stage::Looking, 0, None),
        (
            "Example game.zip",
            Stage::Failed(Failure::Refused),
            0,
            Some(900),
        ),
        (
            "Example setup.exe",
            there("Example setup.exe"),
            88,
            Some(88),
        ),
        (
            "Example report.pdf",
            there("Example report.pdf"),
            12,
            Some(12),
        ),
        (
            "Example song.flac",
            there("Example song.flac"),
            31,
            Some(31),
        ),
    ];
    let download = |(index, (name, stage, got, size)): (usize, (&str, Stage, u64, Option<u64>))| {
        let is_running = stage == Stage::Running;
        Download {
            id: format!("download-{index}"),
            since: 100 - index as u64,
            name: name.into(),
            size: size.map(|size| size * 1_000_000),
            // It comes in parts.
            guessed: index == 2,
            got: got * 1_000_000,
            speed: if is_running { 11_400_000 } else { 0 },
            // Not every server lets a download go on.
            resumes: index != 2,
            video: (stage == Stage::Choosing).then(|| downloader::Video::clone(&video)),
            stage,
        }
    };
    downloader::State {
        downloads: downloads.into_iter().enumerate().map(download).collect(),
    }
}

/// Made-up devices nearby.
pub fn devices(count: usize) -> Vec<Device> {
    let devices = [
        ("Example phone", Some("Example"), Kind::Phone),
        ("Living room", Some("Windows"), Kind::Computer),
        ("Example server", None, Kind::Other),
    ];
    let devices = devices.into_iter().cycle().take(count).enumerate();
    let device = |(index, (name, model, kind)): (usize, (&str, Option<&str>, Kind))| Device {
        id: format!("device-{index}"),
        name: name.into(),
        model: model.map(str::to_owned),
        kind,
        runs_some: model.is_some(),
    };
    devices.map(device).collect()
}

/// Devices the library is the same on, in each state one can be in.
#[cfg(feature = "capture")]
pub fn synced() -> sync::State {
    use sync::Link as Synced;
    let ago = |minutes: i64| Some((words::now() - 60 * minutes) * 1000);
    let states = [
        (Synced::Here, ago(0)),
        (Synced::Syncing, ago(5)),
        (Synced::Away, ago(3000)),
        (Synced::Old { here: false }, None),
    ];
    let devices = devices(states.len()).into_iter().zip(states);
    let device = |(device, (link, synced)): (Device, _)| sync::Paired {
        id: device.id,
        name: device.name,
        kind: device.kind,
        link,
        synced,
    };
    sync::State {
        on: true,
        devices: devices.map(device).collect(),
        ..Default::default()
    }
}

/// Adding a device while `count` are around, the first of which is at `step`.
#[cfg(feature = "capture")]
pub fn adding(count: usize, step: Option<sync::Step>) -> sync::State {
    let device = devices(1).remove(0);
    let pairing = |step| sync::Pairing {
        device,
        asked_there: false,
        step,
    };
    sync::State {
        adding: true,
        around: devices(count),
        pairing: step.map(pairing),
        ..Default::default()
    }
}

/// Files of several kinds going to device `index`, or coming from it.
pub fn a_transfer(index: usize, sending: bool, stage: Stage) -> Transfer {
    let file = |(index, file): (usize, Offered)| {
        let fate = match (stage, index) {
            (Stage::Asking | Stage::Ended(End::Refused | End::Busy | End::Unreachable), _) => {
                Fate::Waiting
            }
            (Stage::Ended(End::Done), _) | (_, 0..3) => Fate::Arrived,
            (Stage::Moving, 3) => Fate::Moving,
            (Stage::Moving, _) => Fate::Waiting,
            _ => Fate::Failed(Failure::Left),
        };
        nearby::Part {
            name: file.name.into(),
            size: file.size,
            moved: match fate {
                Fate::Arrived => file.size,
                Fate::Moving => file.size / 3,
                _ => 0,
            },
            fate,
        }
    };
    Transfer {
        id: index as u64 + if sending { 0 } else { 100 },
        device: devices(index + 1).remove(index),
        sending,
        stage,
        files: files(12).enumerate().map(file).collect(),
        speed: 1_200_000,
    }
}

/// `count` files of several kinds.
fn files(count: usize) -> impl Iterator<Item = Offered> {
    let names = [
        "Example report.pdf",
        "Example photo.jpg",
        "Example song.m4a",
        "Example video with a name that takes more room than there is.mp4",
        "Example",
    ];
    let names = names.into_iter().cycle().take(count).enumerate();
    names.map(|(index, name)| Offered {
        name: name.into(),
        size: 1_700_000 * (index as u64 + 1),
    })
}

/// `count` files that a made-up device wants to send.
pub fn an_offer(count: usize) -> Arc<Offer> {
    Arc::new(Offer {
        id: format!("offer-{count}"),
        from: devices(1).remove(0),
        files: files(count).collect(),
    })
}

/// `text` from a made-up device.
#[cfg(feature = "capture")]
pub fn a_text(text: &str) -> Arc<nearby::Text> {
    Arc::new(nearby::Text {
        id: text.into(),
        from: devices(1).remove(0),
        text: text.into(),
    })
}

/// `count` files that were picked to be sent.
#[cfg(feature = "capture")]
pub fn picked(count: usize) -> Vec<Picked> {
    let file = |(index, file): (usize, Offered)| Picked {
        what: What::File(format!("C:/Example/{index}/{}", file.name).into()),
        name: file.name,
        size: file.size,
    };
    files(count).enumerate().map(file).collect()
}

/// Follows made-up channels.
pub fn subscribe(app: &mut SomeApp, cx: &mut gpui_kit::Context<SomeApp>) {
    let channels = (0..24).map(a_channel).map(|channel| Subscription {
        id: channel.id,
        name: channel.name,
    });
    app.add_subscriptions(channels.collect(), cx);
}

impl Origin for Samples {
    fn song(&self, id: &str) -> some_core::Result<Song> {
        if id.starts_with("gone") {
            return Err(some_core::Error::Status(404));
        }
        Ok(Song {
            id: id.into(),
            album: Some("Example album".into()),
            ..a_song(number_in(id))
        })
    }

    fn video_of(&self, id: &str) -> some_core::Result<Option<String>> {
        // Every other song has one.
        Ok(number_in(id)
            .is_multiple_of(2)
            .then(|| format!("video-{}", number_in(id))))
    }

    fn stream(&self, id: &str) -> some_core::Result<Stream> {
        if id == REFUSED {
            return Err(some_core::Error::Refused("not a bot".into()));
        }
        let sound = |name: &str, language: &str| {
            format!(
                "#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"234\",LANGUAGE=\"{language}\",NAME=\"{name}\",URI=\"s/clen%3D12000000\"\n"
            )
        };
        let subtitles = |name: &str, language: &str| {
            format!(
                "#EXT-X-MEDIA:TYPE=SUBTITLES,GROUP-ID=\"vtt\",LANGUAGE=\"{language}\",NAME=\"{name}\",URI=\"s\"\n"
            )
        };
        let qualities = [(2160, 60), (1080, 60), (720, 30), (480, 30), (360, 30)].map(
            |(lines, rate)| {
                format!(
                    "#EXT-X-STREAM-INF:BANDWIDTH={},CODECS=\"avc1.4D401F\",RESOLUTION={}x{lines},FRAME-RATE={rate},AUDIO=\"234\"\nq/clen%3D{}\n",
                    lines * 3_000,
                    lines * 16 / 9,
                    lines * 197_000,
                )
            },
        );
        let list = [
            sound("English (US) - original", "en-US"),
            sound("Türkçe - dubbed-auto", "tr"),
            subtitles("English", "en"),
            subtitles("Türkçe", "tr"),
        ]
        .concat()
            + &qualities.concat();
        let live = id.starts_with("stream");
        Ok(Stream {
            id: id.into(),
            title: "Example video title".into(),
            channel: None,
            channel_id: None,
            live,
            seconds: (!live).then_some(777),
            storyboard: None,
            list: String::new(),
            tracks: Tracks::read(&list),
        })
    }

    fn save(
        &self,
        _: &Stream,
        _: Saving,
        path: &Path,
        _: Option<&Path>,
        _: &AtomicBool,
        progress: &dyn Fn(f32),
    ) -> some_core::Result<()> {
        progress(0.5);
        std::fs::write(path, include_bytes!("../../core/tests/data/song.m4a"))?;
        progress(1.);
        Ok(())
    }

    fn file(&self, _: &str) -> some_core::Result<Vec<u8>> {
        Err(some_core::Error::Status(404))
    }
}

impl Source for Samples {
    fn part(&self, query: &Query, after: Option<&str>) -> some_core::Result<Part> {
        use some_core::music::Search as Kind;
        use some_core::youtube::Search;
        let of = |kind| match kind {
            Kind::Songs => songs(24),
            Kind::Videos => videos(18),
            Kind::Albums => collections(2, 24),
            Kind::Playlists => collections(0, 24),
            Kind::Artists => artists(24),
            Kind::Podcasts => playlists(4, 12),
        };
        let items = match query {
            Query::Music(_, kind) => of(*kind),
            Query::AllMusic(_) => {
                let shelf = |kind| Shelf {
                    title: words::kind(kind).to_owned(),
                    items: of(kind).to_vec(),
                    whole: None,
                };
                return Ok(Part {
                    items: songs(1).to_vec(),
                    shelves: [
                        Kind::Songs,
                        Kind::Albums,
                        Kind::Videos,
                        Kind::Artists,
                        Kind::Playlists,
                        Kind::Podcasts,
                    ]
                    .map(shelf)
                    .into(),
                    ..Part::default()
                });
            }
            Query::Songs(_) => songs(24),
            Query::MusicHome(mood) => return Ok(a_music_home(mood.as_deref())),
            Query::Artist(id) => return Ok(an_artist_page(id)),
            Query::Whole(_) => collections(2, 24),
            Query::Channel(id, tab) => return Ok(a_channel_page(id, *tab)),
            Query::Playlist(id) if id == "gone" => return Err(some_core::Error::Status(404)),
            // In two parts.
            Query::Playlist(_) if after.is_some() => {
                let videos = (16..24).map(|index| Media::Video(a_video(index)));
                return Ok(Part {
                    items: videos.collect(),
                    ..Part::default()
                });
            }
            Query::Playlist(id) => {
                return Ok(Part {
                    about: Some(About::Playlist(Playlist {
                        avatar: some_picture(),
                        ..a_playlist(number_in(id))
                    })),
                    items: videos(16).to_vec(),
                    next: Some("the rest".into()),
                    ..Part::default()
                });
            }
            Query::Live => streams(18),
            Query::Videos(_, Search::All) => {
                let shelf = |at, of, items: Items| Between {
                    at,
                    of,
                    items: items.to_vec(),
                };
                return Ok(Part {
                    items: found().to_vec(),
                    between: vec![
                        shelf(1, Of::Newest(channel(0).into()), videos(8)),
                        shelf(6, Of::RelatedPlaylists, playlists(0, 6)),
                    ],
                    ..Part::default()
                });
            }
            Query::Videos(_, Search::Videos) => videos(18),
            Query::Videos(_, Search::Shorts) => shorts(18),
            Query::Videos(_, Search::Live) => streams(18),
            Query::Videos(_, Search::Channels) => channels(12),
            Query::Videos(_, Search::Playlists) => playlists(0, 12),
        };
        Ok(Part {
            items: items.to_vec(),
            ..Part::default()
        })
    }

    fn kept(&self, _: &Query) -> Option<(Part, bool)> {
        None
    }

    fn suggestions(&self, words: &str) -> some_core::Result<Vec<String>> {
        let ends = ["", " example", " live", " playlist", " remix"];
        Ok(ends.map(|end| format!("{words}{end}")).into())
    }

    fn details(&self, _: &str) -> some_core::Result<Details> {
        let chapters = [
            (0, "Introduction"),
            (108, "The example so far"),
            (295, "A longer example chapter title"),
            (474, "What comes next"),
            (676, "Closing words"),
        ];
        Ok(Details {
            chapters: chapters
                .map(|(start, title)| Chapter {
                    title: title.into(),
                    start,
                    thumbnail: some_picture(),
                })
                .into(),
            ..Details::default()
        })
    }

    fn subtitles(&self, _: &Subtitles) -> some_core::Result<String> {
        Ok("WEBVTT\n".into())
    }

    fn queue(&self, watch: &Watch, _: Option<&str>) -> some_core::Result<Page<Song>> {
        let songs = (0..20).map(a_song);
        Ok(Page {
            items: songs
                .filter(|song| Some(&song.id) != watch.song.as_ref())
                .collect(),
            next: None,
        })
    }

    fn recognize(&self, listening: &Listening) -> some_core::Result<Option<Recognized>> {
        // Without waiting for anything to be heard, unless there is no use in that.
        if !listening.hear(&[]) {
            return Err(some_core::Error::Stopped);
        }
        Ok(Some(recognized()))
    }

    fn newest(&self, id: &str) -> some_core::Result<Newest> {
        if id.starts_with("gone") {
            return Err(some_core::Error::Status(404));
        }
        let of = |items: Items| {
            let video = items.get(number_in(id)).and_then(Media::video).cloned();
            let published = |time: Option<i64>| {
                let time = time.unwrap_or_else(|| words::now() - 7_200);
                // No two channels at once, or their order would hang on when they were asked.
                time - 5 * number_in(id) as i64
            };
            video.map(|video| Video {
                published: Some(published(video.published)),
                ..video
            })
        };
        Ok(Newest {
            videos: of(videos(24)).into_iter().collect(),
            shorts: of(shorts(24)).into_iter().collect(),
        })
    }

    fn skips(&self, _: &str) -> some_core::Result<Vec<Skip>> {
        let skip = |start, end, kind| Skip { start, end, kind };
        Ok(vec![
            skip(60., 95., sponsorblock::Kind::Sponsor),
            skip(600., 660., sponsorblock::Kind::Promotion),
        ])
    }

    fn quality(&self, media: &Media) -> Option<Quality> {
        Some(match media {
            Media::Video(_) => Quality::Picture(1920, 1080),
            _ => Quality::Sound(320),
        })
    }

    fn picture(&self, _: &str) -> some_core::Result<Option<String>> {
        Ok(some_picture())
    }

    fn update(&self) -> some_core::Result<Option<Release>> {
        Ok(None)
    }
}

/// A made-up version newer than any other.
pub fn an_update() -> Release {
    Release {
        version: "99.0.0".into(),
        page: "https://example.com".into(),
    }
}

/// The number at the end of a made-up ID.
fn number_in(id: &str) -> usize {
    let number = id.rsplit('-').next();
    number
        .and_then(|number| number.parse().ok())
        .unwrap_or_default()
}

/// A channel with every list, of which `tab` is open.
fn a_channel_page(id: &str, tab: Option<Tab>) -> Part {
    let tab = tab.unwrap_or(Tab::Videos);
    let items = match tab {
        Tab::Videos => videos(18),
        Tab::Shorts => shorts(18),
        Tab::Live => streams(18),
        Tab::Podcasts | Tab::Releases => {
            let mut covers = playlists(3, 12).to_vec();
            for list in &mut covers {
                if let Media::Videos(list) = list {
                    list.square = true;
                }
            }
            Items::new(covers)
        }
        Tab::Courses | Tab::Playlists => playlists(6, 12),
    };
    Part {
        about: Some(About::Channel(ChannelPage {
            channel: a_channel(number_in(id)),
            handle: Some("@example".into()),
            banner: some_picture(),
            tabs: Tab::ALL.into(),
            open: Some(tab),
            list: Page::default(),
        })),
        items: items.to_vec(),
        ..Part::default()
    }
}

/// A page of music with other shelves for each mood.
fn a_music_home(mood: Option<&str>) -> Part {
    const MOODS: [&str; 9] = [
        "Energize",
        "Relax",
        "Sad",
        "Sleep",
        "Romance",
        "Feel good",
        "Focus",
        "Workout",
        "Party",
    ];
    let seed = MOODS.iter().position(|known| Some(*known) == mood);
    let seed = seed.map_or(0, |place| place + 1);
    let titles = [
        "Example hits",
        "Cosy examples",
        "New albums & singles",
        "Example charts",
    ];
    let lists = titles.into_iter().enumerate().map(|(index, title)| Shelf {
        title: title.into(),
        items: collections(seed + 2 * index, 12).to_vec(),
        whole: None,
    });
    let picks = Shelf {
        title: "Quick picks".into(),
        items: songs(20).to_vec(),
        whole: None,
    };
    Part {
        about: Some(About::Moods(
            MOODS
                .map(|mood| Mood {
                    title: mood.into(),
                    key: mood.into(),
                })
                .into(),
        )),
        shelves: [picks].into_iter().chain(lists).collect(),
        ..Part::default()
    }
}

/// What asks for all albums of the artist at `index`.
pub fn albums_of(index: usize) -> Whole {
    let artist = an_artist(index);
    Whole {
        id: format!("albums-{index}"),
        artist: Link {
            id: Some(artist.id),
            name: artist.name,
        },
        params: None,
    }
}

fn an_artist_page(id: &str) -> Part {
    let shelf = |title: &str, items: Items| Shelf {
        title: title.into(),
        items: items.to_vec(),
        whole: None,
    };
    let albums = Shelf {
        whole: Some(albums_of(number_in(id))),
        ..shelf("Albums", collections(2, 12))
    };
    Part {
        about: Some(About::Artist(ArtistPage {
            artist: an_artist(number_in(id)),
            shuffle: Some(Watch::radio("song-1")),
            mix: Some(Watch::radio("song-2")),
            songs: Some(TopSongs {
                title: "Top songs".into(),
                songs: Vec::new(),
                list: Some("collection-3".into()),
            }),
            shelves: Vec::new(),
            about: Some(Biography {
                title: "About".into(),
                text: BIOGRAPHY.into(),
                views: Some("1,234,567,890 views".into()),
            }),
        })),
        items: songs(5).to_vec(),
        shelves: vec![
            albums,
            shelf("Singles & EPs", collections(4, 12)),
            shelf("Videos", videos(8)),
            shelf("Fans might also like", artists(10)),
        ],
        ..Part::default()
    }
}

/// Past searches.
pub fn searches() -> Vec<String> {
    [
        "example search",
        "another search",
        "example artist",
        "a longer example search",
        "song title",
    ]
    .map(str::to_owned)
    .into()
}

/// Stands for the address of the drawn picture.
pub const PICTURE: &str = "example";

/// A sun over two hills, as large as a video's picture. Its parts tell where it was cropped.
pub fn picture() -> RgbaImage {
    RgbaImage::from_fn(1280, 720, |x, y| {
        let (x, y) = (x as f32, y as f32);
        let hill = |middle: f32, top: f32| y > top + (x - middle).powi(2) / 1200.0;
        image::Rgba(if hill(380.0, 430.0) {
            [46, 92, 110, 255]
        } else if hill(960.0, 340.0) {
            [84, 142, 150, 255]
        } else if (x - 640.0).hypot(y - 230.0) < 120.0 {
            [244, 178, 102, 255]
        } else {
            [222, 232, 226, 255]
        })
    })
}

fn some_picture() -> Option<String> {
    Some(PICTURE.into())
}

fn items(count: usize, item: impl Fn(usize) -> Media) -> Items {
    Rc::new((0..count).map(item).collect())
}

fn number(list: &[u64], index: usize) -> u64 {
    list[index % list.len()]
}

pub fn a_video(index: usize) -> Video {
    const AGES: [i64; 5] = [10_800, 518_400, 86_400, 1_500, 1_209_600];
    Video {
        id: format!("video-{index}"),
        title: video(index).into(),
        channel: Some(channel(index).into()),
        channel_id: Some(format!("channel-{index}")),
        avatar: some_picture(),
        thumbnail: some_picture(),
        live: false,
        seconds: Some(number(&[777, 304, 4_846, 511, 1_450, 225], index)),
        views: Some(number(&[23_000, 1_300_000, 108_000, 4_200, 560_000], index)),
        published: Some(words::now() - AGES[index % AGES.len()]),
        remark: None,
        file: None,
        short: false,
    }
}

pub fn videos(count: usize) -> Items {
    items(count, |index| Media::Video(a_video(index)))
}

/// Live streams.
pub fn streams(count: usize) -> Items {
    items(count, |index| {
        Media::Video(Video {
            live: true,
            seconds: None,
            published: None,
            views: Some(number(&[1_200, 340, 56_000], index)),
            ..a_video(index)
        })
    })
}

pub fn shorts(count: usize) -> Items {
    items(count, |index| {
        Media::Video(Video {
            id: format!("short-{index}"),
            title: short(index).into(),
            seconds: None,
            views: Some(1_400_000),
            published: None,
            short: true,
            ..a_video(index)
        })
    })
}

fn a_file(index: usize, ending: &str) -> File {
    const SIZES: [u64; 5] = [
        124_000_000,
        1_200_000_000,
        86_000_000,
        640_000_000,
        2_400_000_000,
    ];
    File {
        path: format!(r"C:\{}\example-{index}.{ending}", folder(index)).into(),
        size: number(&SIZES, index),
        added: 1_750_000_000,
    }
}

/// Videos on the computer.
pub fn device_videos(count: usize) -> Items {
    items(count, |index| {
        Media::Video(Video {
            file: Some(a_file(index, "mp4")),
            ..a_video(index)
        })
    })
}

/// What is heard in the room.
pub fn recognized() -> Recognized {
    Recognized {
        title: song(0).into(),
        artist: artist(0).into(),
        cover: some_picture(),
    }
}

pub fn a_song(index: usize) -> Song {
    Song {
        id: format!("song-{index}"),
        title: song(index).into(),
        artists: vec![Link {
            id: Some(format!("artist-{index}")),
            name: artist(index).into(),
        }],
        album: None,
        cover: some_picture(),
        seconds: Some(number(&[225, 178, 252, 108, 367], index)),
        file: None,
    }
}

pub fn songs(count: usize) -> Items {
    items(count, |index| Media::Song(a_song(index)))
}

/// Songs on the computer.
pub fn device_songs(count: usize) -> Items {
    items(count, |index| {
        Media::Song(Song {
            album: Some(collection(index).into()),
            file: Some(a_file(index, "mp3")),
            ..a_song(index)
        })
    })
}

pub fn a_collection(index: usize) -> Collection {
    Collection {
        id: format!("collection-{index}"),
        title: collection(index).into(),
        details: Some(artist(index).into()),
        cover: some_picture(),
        artists: vec![Link {
            id: Some(format!("artist-{index}")),
            name: artist(index).into(),
        }],
    }
}

/// Albums and playlists of songs, from `seed` on.
pub fn collections(seed: usize, count: usize) -> Items {
    items(count, |index| Media::Music(a_collection(seed + index)))
}

pub fn a_playlist(index: usize) -> Playlist {
    Playlist {
        id: format!("playlist-{index}"),
        title: collection(index).into(),
        kind: match index % 4 {
            1 => ListKind::Course,
            2 => ListKind::Podcast,
            _ => ListKind::Playlist,
        },
        thumbnail: some_picture(),
        square: false,
        channel: Some(channel(index).into()),
        channel_id: Some(format!("channel-{index}")),
        avatar: None,
        videos: Some(12 + 5 * index as u64),
        mix: false,
    }
}

/// Playlists of videos, from `seed` on.
pub fn playlists(seed: usize, count: usize) -> Items {
    items(count, |index| Media::Videos(a_playlist(seed + index)))
}

pub fn a_channel(index: usize) -> Channel {
    Channel {
        id: format!("channel-{index}"),
        name: channel(index).into(),
        avatar: some_picture(),
        subscribers: Some(1_240_000),
        about: Some(
            "An example channel description, which says in a sentence what it is about.".into(),
        ),
        verified: true,
    }
}

pub fn channels(count: usize) -> Items {
    items(count, |index| Media::Channel(a_channel(index)))
}

pub fn an_artist(index: usize) -> Artist {
    Artist {
        id: format!("artist-{index}"),
        name: artist(index).into(),
        details: Some("2.4M monthly audience".into()),
        picture: some_picture(),
    }
}

pub fn artists(count: usize) -> Items {
    items(count, |index| Media::Artist(an_artist(index)))
}

/// What a search for everything finds: a channel, and videos with some playlists between them.
pub fn found() -> Items {
    items(19, |index| match index {
        0 => Media::Channel(a_channel(0)),
        4 | 9 | 14 => Media::Videos(a_playlist(index - 1)),
        _ => Media::Video(a_video(index - 1)),
    })
}

/// Fills the library with what a user could keep.
pub fn keep(app: &mut SomeApp) {
    app.device = local::Device::new(Found::of(&device_songs(18), &device_videos(18)));
    app.keep(Kept::LikedSongs, &songs(18), true);
    app.keep(Kept::LikedVideos, &videos(16), true);
    app.keep(Kept::WatchLater, &videos(5), true);
    app.save(&collections(1, 18), true);
    app.save(&playlists(1, 18), true);
    for index in 0..16 {
        let count = [24, 2, 0, 11][index % 4];
        let name = collection(index);
        app.make_playlist(false, name.into(), &songs(count));
        app.make_playlist(true, name.into(), &videos(count));
    }
}

/// The one at `index` of the user's own playlists of videos or of songs.
#[cfg(any(test, feature = "capture"))]
pub fn playlist(app: &SomeApp, videos: bool, index: usize) -> Kept {
    match &app.library.playlists(videos)[index] {
        Media::Own(own) => own.kept,
        _ => unreachable!("only those are listed"),
    }
}

fn pick(list: &[&'static str], index: usize) -> &'static str {
    list[index % list.len()]
}

pub fn video(index: usize) -> &'static str {
    pick(
        &[
            "Example video title that is long enough to take two lines on a card",
            "Example video title",
            "Another example video title with a few more words",
            "Example live coding session, part one of three",
            "A shorter example title",
            "Example documentary about something quite interesting",
        ],
        index,
    )
}

pub fn channel(index: usize) -> &'static str {
    pick(
        &[
            "Example Channel",
            "Channel Two",
            "Sample Studio",
            "Demo Labs",
            "Another Channel",
            "Placeholder TV",
            "Test Pattern",
            "Sample Kitchen",
            "Example Tech",
            "Daily Demo",
        ],
        index,
    )
}

pub fn short(index: usize) -> &'static str {
    pick(
        &[
            "Example Short title",
            "A Short with a longer example title",
            "Sample Short",
        ],
        index,
    )
}

pub fn song(index: usize) -> &'static str {
    pick(
        &[
            "Example Song",
            "Second Song",
            "Song Title (Example Remix)",
            "Another Track",
            "A longer example song title to show how it is cut off",
            "Interlude",
            "Closing Track",
        ],
        index,
    )
}

pub fn artist(index: usize) -> &'static str {
    pick(
        &[
            "Example Artist",
            "Sample Band",
            "Artist One, Artist Two",
            "The Placeholders",
            "Demo Duo",
        ],
        index,
    )
}

pub fn collection(index: usize) -> &'static str {
    pick(
        &[
            "Example Playlist",
            "Easy Mix",
            "Example Album",
            "Focus Session",
            "Sample Hits",
            "Evening Example",
        ],
        index,
    )
}

pub fn folder(index: usize) -> &'static str {
    pick(&["Music", "Downloads", "Example folder"], index)
}

const BIOGRAPHY: &str = "An example biography. It says where the artist comes from, when they started, and what they are known for. It goes on for a while, with the names of a few albums and the people they worked with along the way. The whole text shows once it is pressed, and until then it is cut off after four lines, so the page stays easy to look through. This sentence is only here to make it longer than that.";
