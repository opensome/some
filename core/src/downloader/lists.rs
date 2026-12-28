//! The HLS lists of any site, by RFC 8216. YouTube's own are read by [`hls`](crate::hls), which knows
//! more of them.

use url::Url;

use super::dash;
use crate::hls::attribute;

/// A list that names others, or the parts of one.
#[derive(Debug)]
pub(super) enum List {
    Main(Vec<Variant>),
    Parts(Parts),
}

/// A quality of a video.
#[derive(Debug, PartialEq)]
pub(super) struct Variant {
    pub url: Url,
    /// 0 if the list doesn't say it
    pub width: u32,
    pub height: u32,
    /// Frames a second, as 0 if the list doesn't say it
    pub rate: u32,
    /// Bits a second
    pub bits: u64,
    pub codecs: String,
    /// The names and lists of the sounds that go with it, the best first. It has its own if there are
    /// none.
    pub sounds: Vec<(String, Url)>,
}

/// What one list of parts says.
#[derive(Debug, Default)]
pub(super) struct Parts {
    pub parts: Vec<Part>,
    pub seconds: f64,
    /// Whether it has no end yet
    pub is_live: bool,
    /// Whether only the browser may have its key
    pub is_protected: bool,
}

/// A part of a stream.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Part {
    pub url: Url,
    /// Where it starts in the file at `url`, and how long it is, if it isn't all of that
    pub range: Option<(u64, u64)>,
    pub key: Option<Key>,
    /// When it starts, in seconds from the start of the stream
    pub start: f64,
    /// Parts of one group share a clock.
    pub group: u32,
    /// Whether it only says how to read those after it
    pub is_head: bool,
    /// Whether it only names the parts that come in its place
    pub is_index: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Key {
    pub url: Url,
    pub start: [u8; 16],
}

/// `text` without what may stand before a list
fn bare(text: &str) -> &str {
    text.trim_start_matches('\u{feff}').trim_start()
}

/// Whether `text`, or the start of one, is a list.
pub(super) fn is_list(text: &str) -> bool {
    let text = bare(text);
    text.starts_with("#EXTM3U") || dash::is_list(text)
}

/// Reads `text`, which came from `base`.
pub(super) fn read(text: &str, base: &Url) -> Option<List> {
    let text = bare(text);
    if !is_list(text) {
        return None;
    }
    if dash::is_list(text) {
        return dash::read(text, base);
    }
    let is_main = text
        .lines()
        .any(|line| line.starts_with("#EXT-X-STREAM-INF:"));
    Some(if is_main {
        List::Main(main(text, base))
    } else {
        List::Parts(parts(text, base))
    })
}

fn main(text: &str, base: &Url) -> Vec<Variant> {
    let sounds = text
        .lines()
        .filter(|line| line.starts_with("#EXT-X-MEDIA:"));
    let sounds = sounds.filter(|line| attribute(line, "TYPE") == Some("AUDIO"));
    let sounds: Vec<&str> = sounds.collect();
    // One without an address is in the pictures' parts.
    let sounds_of = |group: &str| {
        let group = sounds
            .iter()
            .filter(|line| attribute(line, "GROUP-ID") == Some(group));
        let mut group: Vec<&&str> = group.collect();
        group.sort_by_key(|line| attribute(line, "DEFAULT") != Some("YES"));
        let found = group.into_iter().filter_map(|line| {
            let url = base.join(attribute(line, "URI")?).ok()?;
            Some((attribute(line, "NAME").unwrap_or_default().to_owned(), url))
        });
        found.collect::<Vec<_>>()
    };
    let mut variants = Vec::new();
    let mut lines = text.lines().map(str::trim);
    while let Some(line) = lines.next() {
        if !line.starts_with("#EXT-X-STREAM-INF:") {
            continue;
        }
        let url = lines
            .by_ref()
            .find(|line| !line.starts_with('#') && !line.is_empty());
        let Some(url) = url.and_then(|url| base.join(url).ok()) else {
            continue;
        };
        let number = |name| attribute(line, name).and_then(|it| it.trim().parse::<f64>().ok());
        let sides = attribute(line, "RESOLUTION").and_then(|sides| sides.split_once('x'));
        let sides = sides.and_then(|(width, height)| {
            Some((width.trim().parse().ok()?, height.trim().parse().ok()?))
        });
        let (width, height) = sides.unwrap_or_default();
        let bits = number("AVERAGE-BANDWIDTH").or(number("BANDWIDTH"));
        variants.push(Variant {
            url,
            width,
            height,
            rate: number("FRAME-RATE").unwrap_or(0.).round() as u32,
            bits: bits.unwrap_or(0.) as u64,
            codecs: attribute(line, "CODECS").unwrap_or_default().to_owned(),
            sounds: attribute(line, "AUDIO").map(sounds_of).unwrap_or_default(),
        });
    }
    variants
}

/// The address of a key, and where the encryption starts if a line says it
type Named = (Url, Option<[u8; 16]>);

/// The key a line names, or nothing for those that aren't encrypted. `Err` if it can't be had.
fn key(line: &str, base: &Url) -> Result<Option<Named>, ()> {
    match attribute(line, "METHOD") {
        Some("NONE") => return Ok(None),
        Some("AES-128") => {}
        _ => return Err(()),
    }
    // Any other way of handing over keys belongs to a copy protection.
    if attribute(line, "KEYFORMAT").is_some_and(|format| format != "identity") {
        return Err(());
    }
    let url = attribute(line, "URI")
        .and_then(|url| base.join(url).ok())
        .ok_or(())?;
    let start = attribute(line, "IV").and_then(|number| {
        let digits = number.trim_start_matches("0x").trim_start_matches("0X");
        u128::from_str_radix(digits, 16).ok().map(u128::to_be_bytes)
    });
    Ok(Some((url, start)))
}

/// `length@start`, where the start is left out if it is `next`.
fn range(text: &str, next: u64) -> Option<(u64, u64)> {
    let (length, start) = text
        .split_once('@')
        .map_or((text, None), |(it, at)| (it, Some(at)));
    let start = start.map_or(Some(next), |start| start.trim().parse().ok())?;
    Some((start, length.trim().parse().ok()?))
}

fn parts(text: &str, base: &Url) -> Parts {
    let mut found = Parts {
        is_live: true,
        ..Parts::default()
    };
    let (mut seconds, mut number, mut group) = (0., 0u64, 0);
    let (mut own_key, mut own_range) = (None, None);
    let (mut is_gap, mut next) = (false, 0);
    let mut head: Option<Part> = None;
    for line in text.lines().map(str::trim) {
        let of = |key: &Option<Named>, number: u64| {
            key.as_ref().map(|(url, start)| Key {
                url: url.clone(),
                start: start.unwrap_or(u128::from(number).to_be_bytes()),
            })
        };
        if let Some(info) = line.strip_prefix("#EXTINF:") {
            let length = info.split(',').next().unwrap_or_default();
            seconds = length.trim().parse().unwrap_or(0.);
        } else if let Some(first) = line.strip_prefix("#EXT-X-MEDIA-SEQUENCE:") {
            number = first.trim().parse().unwrap_or(0);
        } else if line.starts_with("#EXT-X-KEY:") || line.starts_with("#EXT-X-SESSION-KEY:") {
            match key(line, base) {
                Ok(key) if line.starts_with("#EXT-X-KEY:") => own_key = key,
                Ok(_) => {}
                Err(()) => found.is_protected = true,
            }
        } else if line.starts_with("#EXT-X-MAP:") {
            let url = attribute(line, "URI").and_then(|url| base.join(url).ok());
            let Some(url) = url else { continue };
            let part = Part {
                url,
                range: attribute(line, "BYTERANGE").and_then(|text| range(text, 0)),
                key: of(&own_key, number),
                start: found.seconds,
                group,
                is_head: true,
                is_index: false,
            };
            let same = |it: &Part| (&it.url, it.range) == (&part.url, part.range);
            if !head.as_ref().is_some_and(same) {
                found.parts.push(part.clone());
                head = Some(part);
            }
        } else if let Some(text) = line.strip_prefix("#EXT-X-BYTERANGE:") {
            own_range = range(text, next);
        } else if line == "#EXT-X-DISCONTINUITY" {
            group += 1;
        } else if line == "#EXT-X-GAP" {
            is_gap = true;
        } else if line == "#EXT-X-ENDLIST" || line == "#EXT-X-PLAYLIST-TYPE:VOD" {
            found.is_live = false;
        } else if !line.starts_with('#') && !line.is_empty() {
            if let Ok(url) = base.join(line)
                && !is_gap
            {
                found.parts.push(Part {
                    url,
                    range: own_range,
                    key: of(&own_key, number),
                    start: found.seconds,
                    group,
                    is_head: false,
                    is_index: false,
                });
            }
            next = own_range.map_or(0, |(start, length)| start + length);
            (own_range, is_gap) = (None, false);
            found.seconds += seconds;
            number += 1;
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base() -> Url {
        Url::parse("https://example.com/film/list.m3u8?key=1").unwrap()
    }

    fn parts(text: &str) -> Parts {
        match read(&format!("#EXTM3U\n{text}"), &base()) {
            Some(List::Parts(parts)) => parts,
            list => panic!("{list:?}"),
        }
    }

    #[test]
    fn a_main_list_has_qualities_and_sounds() {
        let text = "#EXTM3U\r\n\
            #EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"a\",NAME=\"Commentary\",URI=\"more.m3u8\"\r\n\
            #EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"a\",NAME=\"English, 5.1\",DEFAULT=YES,URI=\"/en.m3u8\"\r\n\
            #EXT-X-STREAM-INF:BANDWIDTH=5000,AVERAGE-BANDWIDTH=4000,CODECS=\"avc1,mp4a\",RESOLUTION=1920x1080,FRAME-RATE=59.94,AUDIO=\"a\"\r\n\
            1080.m3u8\r\n\
            #EXT-X-STREAM-INF:BANDWIDTH=100\r\n\
            https://other.example.com/low\r\n";
        let Some(List::Main(variants)) = read(text, &base()) else {
            panic!("no main list");
        };
        assert_eq!(variants.len(), 2);
        let best = &variants[0];
        assert_eq!(best.url.as_str(), "https://example.com/film/1080.m3u8");
        assert_eq!((best.height, best.rate, best.bits), (1080, 60, 4000));
        let sounds: Vec<(&str, &str)> = best
            .sounds
            .iter()
            .map(|(name, url)| (name.as_str(), url.path()))
            .collect();
        assert_eq!(
            sounds,
            [
                ("English, 5.1", "/en.m3u8"),
                ("Commentary", "/film/more.m3u8")
            ]
        );
        assert_eq!((variants[1].width, variants[1].bits), (0, 100));
        assert!(variants[1].sounds.is_empty());
        assert!(read("<html>", &base()).is_none());
    }

    #[test]
    fn parts_have_their_place_and_their_key() {
        let list = parts(
            "#EXT-X-MEDIA-SEQUENCE:7\n#EXT-X-MAP:URI=\"head.mp4\",BYTERANGE=\"100@0\"\n\
             #EXT-X-KEY:METHOD=AES-128,URI=\"key\"\n#EXTINF:4.5,\n#EXT-X-BYTERANGE:50@100\nall.mp4\n\
             #EXTINF:5,\n#EXT-X-BYTERANGE:60\nall.mp4\n#EXT-X-DISCONTINUITY\n\
             #EXT-X-KEY:METHOD=AES-128,URI=\"key\",IV=0x0000000000000000000000000000000A\n#EXTINF:3,\nb.mp4\n\
             #EXT-X-KEY:METHOD=NONE\n#EXTINF:3,\n#EXT-X-GAP\ngone.mp4\n#EXTINF:2,\nc.mp4\n#EXT-X-ENDLIST\n",
        );
        assert_eq!(
            (list.seconds, list.is_live, list.is_protected),
            (17.5, false, false)
        );
        let ranges: Vec<_> = list.parts.iter().map(|part| part.range).collect();
        assert_eq!(
            ranges,
            [Some((0, 100)), Some((100, 50)), Some((150, 60)), None, None]
        );
        let starts: Vec<f64> = list.parts.iter().map(|part| part.start).collect();
        assert_eq!(starts, [0., 0., 4.5, 9.5, 15.5]);
        let groups: Vec<u32> = list.parts.iter().map(|part| part.group).collect();
        assert_eq!(groups, [0, 0, 0, 1, 1]);
        let keys = list
            .parts
            .iter()
            .map(|part| part.key.as_ref().map(|key| key.start[15]));
        assert_eq!(
            keys.collect::<Vec<_>>(),
            [None, Some(7), Some(8), Some(10), None]
        );
        assert!(list.parts[0].is_head && !list.parts[1].is_head);
    }

    #[test]
    fn a_copy_protection_is_told_from_encryption() {
        let is_protected = |line: &str| parts(&format!("{line}\n#EXTINF:4,\na.ts\n")).is_protected;
        assert!(!is_protected(
            "#EXT-X-KEY:METHOD=AES-128,URI=\"key\",KEYFORMAT=\"identity\""
        ));
        assert!(is_protected("#EXT-X-KEY:METHOD=SAMPLE-AES,URI=\"skd://a\""));
        assert!(is_protected(
            "#EXT-X-SESSION-KEY:METHOD=SAMPLE-AES-CTR,KEYFORMAT=\"urn:uuid:a\""
        ));
        assert!(is_protected(
            "#EXT-X-KEY:METHOD=AES-128,URI=\"a\",KEYFORMAT=\"com.example\""
        ));
        assert!(parts("#EXTINF:4,\na.ts\n").is_live);
    }
}
