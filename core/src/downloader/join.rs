//! Makes one MP4 file of the parts of a stream, without touching its pictures and its sound.

use std::{
    collections::HashMap,
    fs::File,
    io::{BufReader, BufWriter, Read},
    path::Path,
};

use super::lists::Part;
use crate::{
    Error, Result, Saving, media,
    mp4::{Chunk, FRAME, Format, Frame, Mp4},
    segments::{self, PACKET, Pictures},
};

/// Where a disguise of a part may end. Some servers put a picture in front of it.
const DISGUISE: usize = 1 << 16;
/// A clock that is this many seconds off has started anew without the list saying so.
const JUMP: f64 = 10.;
/// Sound that is off by less than this many seconds follows on what was before it.
const NEAR: f64 = 0.05;
/// The kinds of pictures and sound in MPEG-TS other than H.264 and AAC, some of them protected
const OTHERS: [u8; 13] = [
    0x01, 0x02, 0x03, 0x04, 0x10, 0x11, 0x24, 0x33, 0x42, 0x81, 0x87, 0xcf, 0xdb,
];

/// The parts of one list, one after another in a file.
pub(super) struct Track<'a> {
    pub path: &'a Path,
    pub parts: &'a [Part],
    /// How long each of them is
    pub sizes: &'a [u32],
}

/// Whether packets of MPEG-TS start at the start of `bytes`.
fn is_packets(bytes: &[u8]) -> bool {
    let mut starts = (0..3).map(|number| bytes.get(number * PACKET));
    bytes.len() >= PACKET && starts.all(|start| start.is_none_or(|byte| *byte == 0x47))
}

fn is_piece(bytes: &[u8]) -> bool {
    let kind = bytes.get(4..8).unwrap_or_default();
    [
        &b"ftyp"[..],
        b"styp",
        b"moof",
        b"sidx",
        b"emsg",
        b"prft",
        b"moov",
    ]
    .contains(&kind)
}

fn is_sound(bytes: &[u8]) -> bool {
    bytes.starts_with(b"ID3") || matches!(bytes, [0xff, next, ..] if next & 0xf6 == 0xf0)
}

/// `bytes` without what they are disguised with, or `None` if they are no part of a stream.
pub(super) fn undisguised(mut bytes: Vec<u8>) -> Option<Vec<u8>> {
    if is_packets(&bytes) || is_piece(&bytes) || is_sound(&bytes) {
        return Some(bytes);
    }
    let start = (1..DISGUISE.min(bytes.len())).find(|at| is_packets(&bytes[*at..]))?;
    bytes.drain(..start);
    Some(bytes)
}

/// Pictures or sound of a part, with their times as they are in it.
struct Taken {
    format: Format,
    /// The time at which the file starts
    zero: i64,
    chunk: Chunk,
}

impl Taken {
    /// When it starts, in seconds
    fn start(&self) -> Option<f64> {
        let first = self.chunk.frames.first()?;
        Some((first.time as i64 - self.zero) as f64 / f64::from(self.format.units()))
    }
}

/// Reads the parts of one list.
struct Reader {
    /// How the MP4 file starts whose pieces the parts are
    head: Vec<u8>,
    pictures: Pictures,
    sound: Sound,
}

impl Reader {
    fn new() -> Self {
        Self {
            head: Vec::new(),
            pictures: Pictures::lenient(),
            sound: Sound::default(),
        }
    }

    fn read(&mut self, part: &Part, bytes: Vec<u8>) -> Result<Vec<Taken>> {
        if part.is_head {
            self.head = bytes;
            return Ok(Vec::new());
        }
        if is_piece(&bytes) {
            let file = [&self.head[..], &bytes].concat();
            let tracks = media::tracks(&file);
            let tracks = tracks.map_err(|error| Error::unreadable(error.to_string()))?;
            let tracks = tracks.into_iter().map(|(format, zero, chunk)| Taken {
                format,
                zero,
                chunk,
            });
            return Ok(tracks.collect());
        }
        let mut read = Vec::new();
        if is_packets(&bytes) {
            let (pictures, sounds) = packed(&bytes)?;
            let mut chunk = Chunk::default();
            self.pictures.read_packed(&pictures, &mut chunk)?;
            read.extend(self.pictures.format.clone().map(|format| (format, chunk)));
            read.extend(self.sound.read_packed(&sounds)?);
        } else {
            let (start, bytes) = segments::tagged(&bytes)?;
            read.extend(self.sound.read(start, bytes)?);
        }
        let read = read.into_iter().map(|(format, chunk)| Taken {
            format,
            zero: 0,
            chunk,
        });
        Ok(read.collect())
    }
}

type Packets = Vec<Vec<u8>>;

/// The table with the number `id` in the packet's content `bytes`, without its checksum.
fn table(bytes: &[u8], id: u8) -> Option<&[u8]> {
    let table = bytes.get(1 + usize::from(*bytes.first()?)..)?;
    if table.first() != Some(&id) {
        return None;
    }
    let size = usize::from(table[1] & 0xf) << 8 | usize::from(*table.get(2)?);
    // One that goes on in the next packet ends early here, which costs what is named last.
    let end = (3 + size).saturating_sub(4).min(table.len());
    table.get(8..end)
}

/// The packets of the pictures and of the sound in a transport stream, put together from those that
/// they are split into.
fn packed(part: &[u8]) -> Result<(Packets, Packets)> {
    let (mut tables, mut known) = (None, false);
    let (mut pictures, mut sound) = ((None, Packets::new()), (None, Packets::new()));
    // What is left at the end isn't whole.
    for packet in part.as_chunks::<PACKET>().0 {
        if packet[0] != 0x47 {
            return Err(Error::unreadable("a part isn't MPEG-TS"));
        }
        let id = u16::from_be_bytes([packet[1] & 0x1f, packet[2]]);
        let is_start = packet[1] & 0x40 != 0;
        if packet[3] & 0xc0 != 0 {
            return Err(Error::unreadable("a part is protected"));
        }
        let before = match packet[3] >> 4 & 3 {
            1 => 4,
            3 => 5 + usize::from(packet[4]),
            _ => continue,
        };
        let content = packet.get(before..).unwrap_or_default();
        if id == 0 && is_start {
            let programs = table(content, 0).unwrap_or_default().as_chunks::<4>().0;
            // The one with the number 0 isn't a program.
            let program = programs.iter().find(|it| it[..2] != [0, 0]);
            tables = program.map(|it| u16::from_be_bytes([it[2] & 0x1f, it[3]]));
        } else if Some(id) == tables && is_start && !known {
            let Some(streams) = table(content, 2) else {
                continue;
            };
            known = true;
            let length = |bytes: &[u8]| usize::from(bytes[0] & 0xf) << 8 | usize::from(bytes[1]);
            let mut rest = streams.get(2..4).map(|it| 4 + length(it));
            let mut other = false;
            while let Some([kind, high, low, more @ ..]) = rest.and_then(|at| streams.get(at..)) {
                let its_id = u16::from_be_bytes([high & 0x1f, *low]);
                match kind {
                    0x1b if pictures.0.is_none() => pictures.0 = Some(its_id),
                    0x0f if sound.0.is_none() => sound.0 = Some(its_id),
                    kind => other |= OTHERS.contains(kind),
                }
                let Some(more) = more.get(..2) else { break };
                rest = rest.map(|at| at + 5 + length(more));
            }
            // Something MP4 can't have, or that we can't put into it
            if other && (pictures.0.is_none() || sound.0.is_none()) {
                return Err(Error::unreadable("a stream in another format"));
            }
        }
        for (its_id, packets) in [&mut pictures, &mut sound] {
            if *its_id != Some(id) {
                continue;
            }
            if is_start && content.starts_with(&[0, 0, 1]) {
                packets.push(content.to_vec());
            } else if let Some(packet) = packets.last_mut() {
                packet.extend(content);
            }
        }
    }
    if !known {
        return Err(Error::unreadable("a part doesn't say what is in it"));
    }
    Ok((pictures.1, sound.1))
}

/// The sound of a stream in AAC, from one part to the next.
#[derive(Default)]
struct Sound {
    format: Option<Format>,
    /// The start of a frame whose end comes with the next part
    rest: Vec<u8>,
    /// When the last part started, on its own clock
    last: u64,
}

impl Sound {
    /// The sound in `packets`.
    fn read_packed(&mut self, packets: &[Vec<u8>]) -> Result<Option<(Format, Chunk)>> {
        let mut bytes = Vec::new();
        let mut start = None;
        for packet in packets {
            let head = packet.get(6..9);
            let head = head.ok_or_else(|| Error::unreadable("sound without a time"))?;
            if start.is_none() && head[1] & 0x80 != 0 {
                start = packet.get(9..14).map(segments::stamp);
            }
            bytes.extend(packet.get(9 + usize::from(head[2])..).unwrap_or_default());
        }
        self.read(start, &bytes)
    }

    /// The sound in `bytes`, which plays at `start`.
    fn read(&mut self, start: Option<u64>, bytes: &[u8]) -> Result<Option<(Format, Chunk)>> {
        let kept = std::mem::take(&mut self.rest);
        let before = kept.len();
        let bytes = [&kept[..], bytes].concat();
        let mut chunk = Chunk::default();
        let mut at = 0;
        while at + 7 <= bytes.len() {
            let rest = &bytes[at..];
            if !(rest[0] == 0xff && rest[1] & 0xf6 == 0xf0) {
                at += 1;
                continue;
            }
            let size = usize::from(rest[3] & 3) << 11
                | usize::from(rest[4]) << 3
                | usize::from(rest[5]) >> 5;
            if size > rest.len() {
                break;
            }
            let Ok((format, frame, _)) = segments::frame(rest) else {
                at += 1;
                continue;
            };
            if *self.format.get_or_insert_with(|| format.clone()) != format {
                return Err(Error::unreadable("sound that changes on the way"));
            }
            chunk.bytes.extend(frame);
            chunk.frames.push(Frame {
                size: frame.len() as u32,
                time: chunk.frames.len() as u64 * u64::from(FRAME),
                delay: 0,
                key: true,
            });
            at += size;
        }
        self.rest = bytes[at..].to_vec();
        let Some(format) = self.format.clone().filter(|_| !chunk.frames.is_empty()) else {
            return Ok(None);
        };
        let (rate, units) = (
            u64::from(format.units()),
            u64::from(crate::mp4::PICTURE_UNITS),
        );
        if let Some(start) = start {
            self.last = segments::unwrapped(start, self.last);
            // The time is that of the first frame that starts here.
            let start = self.last * rate / units;
            let early = if before > 0 { u64::from(FRAME) } else { 0 };
            let start = start.saturating_sub(early);
            chunk
                .frames
                .iter_mut()
                .for_each(|frame| frame.time += start);
        }
        Ok(Some((format, chunk)))
    }
}

/// Puts frames onto the clock of the file.
#[derive(Default)]
struct Clock {
    /// The last frame, and when the next one is due
    last: Option<(u64, u64)>,
}

impl Clock {
    fn set(&mut self, read: &mut Taken, offset: f64) {
        let units = f64::from(read.format.units());
        let mut offset = (offset * units).round() as i64 - read.zero;
        let is_picture = read.format.is_picture();
        if let (Some((_, due)), Some(first), false) =
            (self.last, read.chunk.frames.first(), is_picture)
        {
            let ahead = first.time as i64 + offset - due as i64;
            if (ahead as f64) < NEAR * units {
                offset -= ahead;
            }
        }
        for frame in &mut read.chunk.frames {
            let time = frame.time as i64 + offset;
            let shown = time + i64::from(frame.delay);
            let earliest = self.last.map_or(0, |(last, _)| last as i64 + 1);
            let time = time.max(earliest);
            frame.delay = (shown - time) as i32;
            frame.time = time as u64;
            let length = match (&read.format, self.last) {
                (Format::Aac { .. }, _) => u64::from(FRAME),
                (_, Some((last, _))) => frame.time - last,
                _ => 0,
            };
            self.last = Some((frame.time, frame.time + length));
        }
        if !is_picture {
            // It is never shown at another time than it is decoded at.
            read.chunk
                .frames
                .iter_mut()
                .for_each(|frame| frame.delay = 0);
        }
    }
}

/// Writes `tracks` into `out` as one file: of the sound alone, if that is what is saved.
pub(super) fn join(
    tracks: &[Track],
    out: File,
    saving: Saving,
    stopped: &dyn Fn() -> bool,
) -> Result<()> {
    let mut out = Mp4::new(
        BufWriter::with_capacity(1 << 20, out),
        saving == Saving::Sound,
    )?;
    let mut readers = Vec::new();
    let mut parts = Vec::new();
    for (number, track) in tracks.iter().enumerate() {
        let file = BufReader::with_capacity(1 << 20, File::open(track.path)?);
        readers.push((file, Reader::new(), None::<(u32, f64)>));
        parts.extend(
            track
                .parts
                .iter()
                .zip(track.sizes)
                .map(|(part, size)| (number, part, *size)),
        );
    }
    parts.sort_by(|one, other| one.1.start.total_cmp(&other.1.start));

    // How far the clock of each group is off
    let mut offsets: HashMap<u32, f64> = HashMap::new();
    let (mut pictures, mut sound) = (Clock::default(), Clock::default());
    let mut is_empty = true;
    for (number, part, size) in parts {
        if stopped() {
            return Err(Error::Stopped);
        }
        let (file, reader, own) = &mut readers[number];
        let mut bytes = vec![0; size as usize];
        file.read_exact(&mut bytes)?;
        let mut reads = reader.read(part, bytes)?;
        let first = reads.iter().filter_map(Taken::start).min_by(f64::total_cmp);
        let Some(first) = first else { continue };
        let shared = *offsets.entry(part.group).or_insert(part.start - first);
        let known = own.filter(|(group, _)| *group == part.group);
        let mut offset = known.map_or(shared, |(_, offset)| offset);
        if (first + offset - part.start).abs() > JUMP {
            offset = part.start - first;
            *own = Some((part.group, offset));
        }
        for read in &mut reads {
            let is_picture = read.format.is_picture();
            // Pictures and sound in lists of their own may each have the other one, too.
            let is_wanted = if is_picture {
                saving == Saving::Video && number == 0
            } else {
                number + 1 == tracks.len()
            };
            if !is_wanted || read.chunk.frames.is_empty() {
                continue;
            }
            let clock = if is_picture {
                &mut pictures
            } else {
                &mut sound
            };
            clock.set(read, offset);
            out.write(&read.format, &read.chunk)?;
            is_empty = false;
        }
    }
    if is_empty {
        return Err(Error::unreadable("nothing that can be saved"));
    }
    let out = out.finish()?;
    out.into_inner()
        .map_err(|error| error.into_error())?
        .sync_all()?;
    Ok(())
}
