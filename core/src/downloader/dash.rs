//! The lists of DASH (ISO/IEC 23009-1), as far as videos that have an end need them. Such a list has all
//! of a video in one text, so what of it is meant stands behind the `#` of its address.

use std::ops::Range;

use roxmltree::{Document, Node};
use url::Url;

use super::lists::{List, Part, Parts, Variant};

/// How the part of an address starts that says what of a list is meant
const PLACE: &str = "some-";
/// More parts than this has no video, only a list that is wrong.
const MOST: u64 = 200_000;

/// How large the pieces of a file are at least that are asked for at once, as each question takes time
const PIECE: u64 = 1 << 20;

/// Whether `text`, or the start of one, is a list.
pub(super) fn is_list(text: &str) -> bool {
    text.starts_with('<') && text.contains("<MPD")
}

/// Reads `text`, which came from `base`: what there is to choose from, or the parts of what `base` means.
pub(super) fn read(text: &str, base: &Url) -> Option<List> {
    let document = Document::parse(text).ok()?;
    let root = document.root_element();
    let periods: Vec<Period> = periods(root, base);
    let place = base.fragment().and_then(|it| it.strip_prefix(PLACE));
    let place = place.and_then(|it| it.split_once('-'));
    let place = place.and_then(|(set, own)| Some((set.parse().ok()?, own.parse().ok()?)));
    let Some((set, own)) = place else {
        return Some(List::Main(variants(periods.first()?, base)));
    };
    let wanted = periods.first()?.sets.get::<usize>(set)?;
    let wanted = (wanted, wanted.tracks.get::<usize>(own)?);
    let mut found = Parts {
        is_live: root.attribute("type") == Some("dynamic"),
        is_protected: root
            .descendants()
            .any(|node| node.tag_name().name() == "ContentProtection"),
        ..Parts::default()
    };
    for (group, period) in periods.iter().enumerate() {
        if let Some(track) = period.like(wanted) {
            track.parts(period, group as u32, found.seconds, &mut found.parts)?;
        }
        found.seconds += period.seconds;
    }
    Some(List::Parts(found))
}

/// A stretch of a video, such as what comes before an ad.
struct Period<'a> {
    seconds: f64,
    sets: Vec<Set<'a>>,
}

/// The same pictures or the same sound in several qualities.
struct Set<'a> {
    is_sound: bool,
    /// What it is called, or its language
    name: String,
    is_first: bool,
    tracks: Vec<Track<'a>>,
}

struct Track<'a> {
    /// Its own node, and those around it that say what it doesn't
    nodes: [Node<'a, 'a>; 3],
    base: Url,
    bits: u64,
}

fn children<'a>(node: Node<'a, 'a>, name: &'static str) -> impl Iterator<Item = Node<'a, 'a>> {
    node.children()
        .filter(move |child| child.tag_name().name() == name)
}

/// The address that those inside of `node` start from.
fn inner(node: Node, base: &Url) -> Url {
    let own = children(node, "BaseURL").find_map(|it| base.join(it.text()?.trim()).ok());
    own.unwrap_or_else(|| {
        let mut base = base.clone();
        base.set_fragment(None);
        base
    })
}

/// The seconds of a duration such as `PT1H2M3.5S`.
fn seconds(text: &str) -> Option<f64> {
    let (mut all, mut number, mut is_time) = (0., String::new(), false);
    for letter in text.strip_prefix('P')?.chars() {
        let unit = match letter {
            'T' => {
                is_time = true;
                continue;
            }
            'D' => 86400.,
            'H' => 3600.,
            'M' if is_time => 60.,
            'S' => 1.,
            _ => {
                number.push(letter);
                continue;
            }
        };
        all += std::mem::take(&mut number).parse::<f64>().ok()? * unit;
    }
    Some(all)
}

fn periods<'a>(root: Node<'a, 'a>, base: &Url) -> Vec<Period<'a>> {
    let base = inner(root, base);
    let time = |node: Node, name| node.attribute(name).and_then(seconds);
    let all: Vec<Node> = children(root, "Period").collect();
    let whole = time(root, "mediaPresentationDuration");
    let mut start = 0.;
    let mut found = Vec::new();
    for (number, node) in all.iter().enumerate() {
        start = time(*node, "start").unwrap_or(start);
        let next = all.get(number + 1).and_then(|next| time(*next, "start"));
        let last = whole.filter(|_| number + 1 == all.len());
        let length = time(*node, "duration").or(next.or(last).map(|end| end - start));
        let seconds = length.unwrap_or(0.).max(0.);
        start += seconds;
        let base = inner(*node, &base);
        let sets = children(*node, "AdaptationSet").filter_map(|set| Set::new(set, *node, &base));
        found.push(Period {
            seconds,
            sets: sets.collect(),
        });
    }
    found
}

impl<'a> Set<'a> {
    /// The set `node`, unless it has something that isn't put into a file.
    fn new(node: Node<'a, 'a>, period: Node<'a, 'a>, base: &Url) -> Option<Self> {
        let base = inner(node, base);
        let own: Vec<Node> = children(node, "Representation").collect();
        let first = own.first()?;
        let of = |name| first.attribute(name).or(node.attribute(name));
        let kind = of("mimeType").or(of("contentType")).unwrap_or_default();
        let is_sound = kind.starts_with("audio");
        let is_picture = kind.starts_with("video") || of("width").is_some();
        // Such as single pictures to look for a scene with
        let is_trick = children(node, "EssentialProperty").any(|it| {
            it.attribute("schemeIdUri")
                .is_some_and(|scheme| scheme.contains("trickmode"))
        });
        if !(is_sound || is_picture) || kind.contains("webm") || is_trick {
            return None;
        }
        let label = children(node, "Label").find_map(|it| it.text());
        let name = label.or(node.attribute("label")).or(node.attribute("lang"));
        let tracks = own.into_iter().map(|own| Track {
            nodes: [own, node, period],
            base: inner(own, &base),
            bits: own
                .attribute("bandwidth")
                .and_then(|bits| bits.parse().ok())
                .unwrap_or(0),
        });
        Some(Self {
            is_sound,
            name: name.unwrap_or_default().trim().to_owned(),
            is_first: children(node, "Role").any(|it| it.attribute("value") == Some("main")),
            tracks: tracks.collect(),
        })
    }
}

/// What there is to choose from in `period`, each with the best of every sound.
fn variants(period: &Period, base: &Url) -> Vec<Variant> {
    let url = |set: usize, own: usize| {
        let mut url = base.clone();
        url.set_fragment(Some(&format!("{PLACE}{set}-{own}")));
        url
    };
    let sets = || period.sets.iter().enumerate();
    let mut sounds = Vec::new();
    for (number, set) in sets().filter(|(_, set)| set.is_sound) {
        let best = set.tracks.iter().enumerate().max_by_key(|it| it.1.bits);
        if let Some((own, track)) = best {
            sounds.push((set, url(number, own), track));
        }
    }
    fn codecs<'a>(track: &'a Track) -> &'a str {
        track.of("codecs").unwrap_or_default()
    }
    sounds.sort_by_key(|(set, _, track)| (!set.is_first, !codecs(track).starts_with("mp4a")));
    let mut names: Vec<&str> = Vec::new();
    sounds.retain(|(set, ..)| {
        let is_new = !names.contains(&set.name.as_str());
        names.push(&set.name);
        is_new
    });
    let has_pictures = period.sets.iter().any(|set| !set.is_sound);
    let mut found = Vec::new();
    for (number, set) in sets().filter(|(_, set)| set.is_sound != has_pictures) {
        for (own, track) in set.tracks.iter().enumerate() {
            let side = |name| track.of(name).and_then(|it| it.parse().ok()).unwrap_or(0);
            let own_sounds = if has_pictures { &sounds[..] } else { &[] };
            let sound = own_sounds.first();
            let all_codecs = [Some(codecs(track)), sound.map(|it| codecs(it.2))];
            found.push(Variant {
                url: url(number, own),
                width: side("width"),
                height: side("height"),
                rate: track.of("frameRate").map_or(0, rate),
                bits: track.bits + sound.map_or(0, |it| it.2.bits),
                codecs: all_codecs
                    .into_iter()
                    .flatten()
                    .collect::<Vec<_>>()
                    .join(","),
                sounds: own_sounds
                    .iter()
                    .map(|(set, url, _)| (set.name.clone(), url.clone()))
                    .collect(),
            });
        }
    }
    found
}

/// Frames a second, which may be a fraction such as `30000/1001`
fn rate(text: &str) -> u32 {
    let (over, under) = text.split_once('/').unwrap_or((text, "1"));
    let number = |text: &str| text.trim().parse::<f64>().unwrap_or(0.);
    (number(over) / number(under).max(1.)).round() as u32
}

impl Period<'_> {
    /// What goes on here with the track that was chosen in the first one.
    fn like(&self, (set, track): (&Set, &Track)) -> Option<&Track<'_>> {
        let same = self.sets.iter().filter(|it| it.is_sound == set.is_sound);
        let is_named = same.clone().any(|it| it.name == set.name);
        let tracks = same
            .filter(|it| !is_named || it.name == set.name)
            .flat_map(|it| &it.tracks);
        let id = track.nodes[0].attribute("id");
        tracks.min_by_key(|it| {
            let is_other = it.nodes[0].attribute("id") != id;
            let is_other_size = it.of("height") != track.of("height");
            (is_other_size, is_other, it.bits.abs_diff(track.bits))
        })
    }
}

/// What `text` asks for between two `$`, such as `$Number%05d$`, from `track` for one part.
fn filled(text: &str, track: &Track, number: u64, time: u64) -> String {
    let mut filled = String::new();
    for (place, piece) in text.split('$').enumerate() {
        if place % 2 == 0 {
            filled += piece;
            continue;
        }
        let (name, width) = piece.split_once("%0").unwrap_or((piece, "0d"));
        let width = width.trim_end_matches('d').parse().unwrap_or(0).min(32);
        filled += &match name {
            "" => "$".to_owned(),
            "RepresentationID" => track.of("id").unwrap_or_default().to_owned(),
            "Number" => format!("{number:0width$}"),
            "Time" => format!("{time:0width$}"),
            "Bandwidth" => format!("{:0width$}", track.bits),
            _ => return text.to_owned(),
        };
    }
    filled
}

/// The start and the length of `first-last`
fn range(text: &str) -> Option<(u64, u64)> {
    let (first, last) = text.split_once('-')?;
    let (first, last): (u64, u64) = (first.trim().parse().ok()?, last.trim().parse().ok()?);
    Some((first, last.checked_sub(first)? + 1))
}

impl Track<'_> {
    fn of(&self, name: &str) -> Option<&str> {
        self.nodes[..2].iter().find_map(|node| node.attribute(name))
    }

    /// Adds its parts in `period`, which starts at `from`. `None` if they can't be known.
    fn parts(&self, period: &Period, group: u32, from: f64, found: &mut Vec<Part>) -> Option<()> {
        // What stands closer to it goes first.
        let about = |name: &'static str| -> Vec<Node> {
            let all = self.nodes.iter();
            all.filter_map(|node| children(*node, name).next())
                .collect()
        };
        let part = |url, range, start| Part {
            url,
            range,
            key: None,
            start,
            group,
            is_head: false,
            is_index: false,
        };
        let named = |nodes: &[Node], name: &str| {
            let found = nodes.iter().find_map(|node| node.attribute(name));
            found.map(str::to_owned)
        };
        let head = |nodes: &[Node]| {
            let node = nodes
                .iter()
                .find_map(|node| children(*node, "Initialization").next())?;
            let url = node.attribute("sourceURL");
            let url = url.map_or(Some(self.base.clone()), |url| self.base.join(url).ok())?;
            Some((url, node.attribute("range").and_then(range)))
        };
        let as_head = |(url, range)| Part {
            is_head: true,
            ..part(url, range, from)
        };

        let base = about("SegmentBase");
        if let Some(index) = named(&base, "indexRange") {
            let index = range(&index)?;
            let head = head(&base).unwrap_or((self.base.clone(), Some((0, index.0))));
            found.push(as_head(head));
            found.push(Part {
                is_index: true,
                ..part(self.base.clone(), Some(index), from)
            });
            return Some(());
        }

        let (templates, lists) = (about("SegmentTemplate"), about("SegmentList"));
        let nodes = if templates.is_empty() {
            &lists
        } else {
            &templates
        };
        let number = |name| named(nodes, name).and_then(|it| it.parse::<u64>().ok());
        let units = number("timescale").unwrap_or(1).max(1) as f64;
        let first = number("startNumber").unwrap_or(1);
        let listed: Vec<Node> = lists
            .first()
            .map(|list| children(*list, "SegmentURL").collect())
            .unwrap_or_default();
        let line = nodes
            .iter()
            .find_map(|node| children(*node, "SegmentTimeline").next());
        let times: Vec<Range<u64>> = match (line, number("duration")) {
            (Some(line), _) => times(line, (period.seconds * units) as u64)?,
            (None, Some(length)) if length > 0 => {
                let count = match listed.len() {
                    // What is over by less than a thousandth is only rounded.
                    0 => (period.seconds * units / length as f64 - 0.001).ceil() as u64,
                    count => count as u64,
                };
                let all = 0..count.min(MOST);
                all.map(|at| at * length..(at + 1) * length).collect()
            }
            _ => return None,
        };
        let start = times.first()?.start;
        let seconds = |time: u64| from + time.saturating_sub(start) as f64 / units;

        let Some(media) = named(&templates, "media") else {
            found.extend(head(&lists).map(as_head));
            for (node, time) in listed.iter().zip(&times) {
                let url = node.attribute("media");
                let url = url.map_or(Some(self.base.clone()), |url| self.base.join(url).ok())?;
                let range = node.attribute("mediaRange").and_then(range);
                found.push(part(url, range, seconds(time.start)));
            }
            return Some(());
        };
        let url = |text: &str, number, time| {
            let text = filled(text, self, number, time);
            self.base.join(&text).ok()
        };
        if let Some(head) = named(&templates, "initialization") {
            found.push(as_head((url(&head, first, 0)?, None)));
        }
        for (number, time) in (first..).zip(times) {
            let url = url(&media, number, time.start)?;
            found.push(part(url, None, seconds(time.start)));
        }
        Some(())
    }
}

/// When the parts in `line` play, whose period has the length `whole`.
fn times(line: Node, whole: u64) -> Option<Vec<Range<u64>>> {
    let mut found: Vec<Range<u64>> = Vec::new();
    let all: Vec<Node> = children(line, "S").collect();
    let number = |node: &Node, name| node.attribute(name).and_then(|it| it.parse::<i64>().ok());
    for (place, node) in all.iter().enumerate() {
        let due = found.last().map_or(0, |last| last.end);
        let mut start = number(node, "t").map_or(due, |start| start.max(0) as u64);
        let length = u64::try_from(number(node, "d")?).ok()?.max(1);
        let again = match number(node, "r").unwrap_or(0) {
            // Until the next one, or the end
            ..0 => {
                let next = all.get(place + 1).and_then(|next| number(next, "t"));
                let first = found.first().map_or(start, |first| first.start);
                let end = next.map_or(first + whole, |next| next.max(0) as u64);
                end.saturating_sub(start).div_ceil(length).max(1) - 1
            }
            again => again as u64,
        };
        for _ in 0..=again.min(MOST) {
            found.push(start..start + length);
            start += length;
        }
        if found.len() as u64 > MOST {
            return None;
        }
    }
    Some(found)
}

/// The parts that the index in `bytes` names, which came from the place of `index`.
pub(super) fn indexed(index: &Part, bytes: &[u8]) -> Option<Vec<Part>> {
    let number = |at: usize, size: usize| {
        let bytes = bytes.get(at..at + size)?;
        Some(bytes.iter().fold(0u64, |all, it| all << 8 | u64::from(*it)))
    };
    let mut at = 0;
    while bytes.get(at + 4..at + 8)? != b"sidx" {
        at += usize::try_from(number(at, 4)?).ok()?.max(8);
    }
    let end = index.range.map_or(0, |(start, _)| start) + at as u64 + number(at, 4)?;
    let units = number(at + 16, 4)?.max(1) as f64;
    let size = if number(at + 8, 1)? == 0 { 4 } else { 8 };
    let mut place = end + number(at + 20 + size, size)?;
    let count = number(at + 22 + 2 * size, 2)? as usize;
    let (mut time, mut found) = (0, Vec::<Part>::new());
    for number_of in 0..count {
        let at = at + 24 + 2 * size + 12 * number_of;
        // The first bit says whether another index is at its start, which plays no role.
        let length = number(at, 4)? & 0x7fff_ffff;
        let last = found.last_mut().and_then(|part| part.range.as_mut());
        match last.filter(|(_, before)| *before < PIECE) {
            Some((_, before)) => *before += length,
            None => found.push(Part {
                range: Some((place, length)),
                start: index.start + time as f64 / units,
                is_index: false,
                ..index.clone()
            }),
        }
        place += length;
        time += number(at + 4, 4)?;
    }
    Some(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base() -> Url {
        Url::parse("https://example.com/film/list.mpd?key=1").unwrap()
    }

    fn main(text: &str) -> Vec<Variant> {
        assert!(is_list(text));
        match read(text, &base()) {
            Some(List::Main(variants)) => variants,
            list => panic!("{list:?}"),
        }
    }

    fn parts(text: &str, url: &Url) -> Parts {
        match read(text, url) {
            Some(List::Parts(parts)) => parts,
            list => panic!("{list:?}"),
        }
    }

    #[test]
    fn a_list_has_qualities_and_sounds() {
        let text = r#"<?xml version="1.0"?><MPD type="static" mediaPresentationDuration="PT1H0M10.5S"><Period>
            <AdaptationSet mimeType="video/mp4">
              <Representation id="a" bandwidth="100" width="640" height="360" codecs="avc1.4d"><BaseURL>?a=1&amp;b=2</BaseURL><SegmentBase indexRange="100-199"/></Representation>
              <Representation id="b" bandwidth="900" width="1920" height="1080" frameRate="60000/1001" codecs="avc1.64"><BaseURL>b.mp4</BaseURL><SegmentBase indexRange="100-199"><Initialization range="0-89"/></SegmentBase></Representation>
            </AdaptationSet>
            <AdaptationSet contentType="audio" lang="en"><Representation id="c" bandwidth="10" codecs="mp4a.40.2"/></AdaptationSet>
            <AdaptationSet contentType="audio" lang="de"><Role value="main"/><Representation id="d" bandwidth="10" codecs="mp4a.40.2"/><Representation id="e" bandwidth="20" codecs="mp4a.40.2"/></AdaptationSet>
            <AdaptationSet mimeType="video/webm"><Representation id="f" height="2160"/></AdaptationSet>
            <AdaptationSet mimeType="text/vtt"><Representation id="g"/></AdaptationSet>
            </Period></MPD>"#;
        let found = main(text);
        assert_eq!(found.len(), 2);
        let best = &found[1];
        assert_eq!((best.height, best.rate, best.bits), (1080, 60, 920));
        assert_eq!(best.codecs, "avc1.64,mp4a.40.2");
        let sounds = best
            .sounds
            .iter()
            .map(|(name, url)| (&name[..], url.fragment()));
        let sounds: Vec<_> = sounds.collect();
        assert_eq!(sounds, [("de", Some("some-2-1")), ("en", Some("some-1-0"))]);

        let lowest = parts(text, &found[0].url);
        assert_eq!(lowest.seconds, 3610.5);
        assert!(!lowest.is_live && !lowest.is_protected);
        let [head, index] = &lowest.parts[..] else {
            panic!("{:?}", lowest.parts);
        };
        assert_eq!(
            head.url.as_str(),
            "https://example.com/film/list.mpd?a=1&b=2"
        );
        assert_eq!((head.range, head.is_head), (Some((0, 100)), true));
        assert_eq!((index.range, index.is_index), (Some((100, 100)), true));
        let best = parts(text, &best.url).parts;
        assert_eq!(best[0].range, Some((0, 90)));
    }

    #[test]
    fn parts_are_counted_or_timed() {
        let of = |about: &str| {
            let text = format!(
                r#"<MPD mediaPresentationDuration="PT10S"><BaseURL>/v/</BaseURL><Period><AdaptationSet mimeType="video/mp4">{about}<Representation id="hd" bandwidth="7"/></AdaptationSet></Period></MPD>"#
            );
            let found = parts(&text, &main(&text)[0].url).parts;
            let found = found
                .iter()
                .map(|part| (part.url.path().to_owned(), part.start));
            found.collect::<Vec<_>>()
        };
        let part = |name: &str, start| (format!("/v/{name}"), start);
        assert_eq!(
            of(
                r#"<SegmentTemplate initialization="$RepresentationID$/i" media="$RepresentationID$/$Number%03d$-$Bandwidth$" duration="400" timescale="100" startNumber="0"/>"#
            ),
            [
                part("hd/i", 0.),
                part("hd/000-7", 0.),
                part("hd/001-7", 4.),
                part("hd/002-7", 8.)
            ]
        );
        assert_eq!(
            of(
                r#"<SegmentTemplate media="$Time$"><SegmentTimeline><S t="50" d="2" r="1"/><S d="3" r="-1"/></SegmentTimeline></SegmentTemplate>"#
            ),
            [
                part("50", 0.),
                part("52", 2.),
                part("54", 4.),
                part("57", 7.)
            ]
        );
        assert_eq!(
            of(
                r#"<SegmentList duration="5"><Initialization sourceURL="i"/><SegmentURL media="a"/><SegmentURL media="b"/></SegmentList>"#
            ),
            [part("i", 0.), part("a", 0.), part("b", 5.)]
        );
    }

    #[test]
    fn a_video_goes_on_in_the_next_period() {
        let period = |id: &str, name: &str| {
            format!(
                r#"<Period duration="PT4S"><AdaptationSet mimeType="video/mp4"><SegmentTemplate media="{name}-$Number$" duration="4"/><Representation id="x{id}" height="360"/><Representation id="{id}" height="720"/></AdaptationSet></Period>"#
            )
        };
        let text = format!("<MPD>{}{}</MPD>", period("1", "a"), period("2", "b"));
        let found = parts(&text, &main(&text)[1].url);
        let own = |part: &Part| (part.url.path().to_owned(), part.start, part.group);
        assert_eq!(found.seconds, 8.);
        assert_eq!(own(&found.parts[0]), ("/film/a-1".to_owned(), 0., 0));
        assert_eq!(own(&found.parts[1]), ("/film/b-1".to_owned(), 4., 1));
    }

    #[test]
    fn what_is_protected_or_live_says_so() {
        let text = r#"<MPD type="dynamic"><Period><AdaptationSet mimeType="video/mp4"><ContentProtection schemeIdUri="urn:mpeg:dash:mp4protection:2011"/><Representation><SegmentTemplate media="a" duration="1"/></Representation></AdaptationSet></Period></MPD>"#;
        let url = base().join("#some-0-0").unwrap();
        // Without a length there are no parts to count.
        assert!(read(text, &url).is_none());
        let text = text.replace("<Period>", r#"<Period duration="PT2S">"#);
        let found = parts(&text, &url);
        assert!(found.is_live && found.is_protected);
    }
}
