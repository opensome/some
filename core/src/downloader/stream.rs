//! Downloads a video that comes in the parts of HLS or DASH lists, and makes one file of them.

use std::{
    cmp::Reverse,
    collections::HashMap,
    fs::{self, File},
    io::{Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::{Mutex, PoisonError},
    time::{Duration, Instant},
};

use aes::cipher::{
    BlockModeDecrypt, KeyIvInit,
    block_padding::{NoPadding, Pkcs7},
};
use serde::{Deserialize, Serialize};
use url::{Position, Url};

use super::{
    Failure, Pick, Stage, dash,
    file::{TRIES, rest},
    join::{self, Track},
    lists::{self, Key, List, Part, Parts, Variant},
    names,
    web::{Trouble, Wanted},
    work::{End, Job},
};
use crate::{Error, Saving, download::in_order};

/// The largest list, and the largest part, that is read
const LARGEST_LIST: u64 = 16 << 20;
const LARGEST_PART: u64 = 1 << 30;
/// How often it is written down what has come
const KEPT: Duration = Duration::from_secs(8);
/// From how much of a video on its size is told from what has come
const TELLING: f32 = 0.03;

/// A video that can be downloaded.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Video {
    pub seconds: f64,
    /// The best first
    pub qualities: Vec<Quality>,
}

impl Video {
    /// The choice that comes closest to `pick`: its quality, or the next worse one there is.
    fn picked(&self, name: String, pick: &Pick) -> Choice {
        let place =
            |fits: &dyn Fn(u32) -> bool| self.qualities.iter().position(|it| fits(it.lines));
        let quality = match pick.lines {
            0 => 0,
            lines => place(&|it| it == lines)
                .or_else(|| place(&|it| it < lines))
                .unwrap_or(self.qualities.len().saturating_sub(1)),
        };
        let sounds = self.qualities.get(quality).map(|it| &it.sounds);
        let sound =
            sounds.and_then(|all| all.iter().position(|it| Some(it) == pick.sound.as_ref()));
        Choice {
            name,
            quality,
            sound: sound.unwrap_or(0),
            saving: Saving::Video,
        }
    }
}

/// A quality of a [`Video`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Quality {
    /// What it is called by, such as 1080, or 0 if nobody says it
    pub lines: u32,
    /// Frames a second, if they are more than usual
    pub rate: Option<u32>,
    /// About how many bytes it has
    pub size: Option<u64>,
    /// What its sounds are called, if it has more than one
    pub sounds: Vec<String>,
    pictures: Url,
    sound_lists: Vec<Url>,
}

/// What to download of a [`Video`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Choice {
    /// What to call it, without an ending
    pub name: String,
    /// Which of its qualities, and which sound of that
    pub quality: usize,
    pub sound: usize,
    pub saving: Saving,
}

/// What of a stream has come.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(super) struct Reel {
    /// The lists of the pictures and of the sound, or of both in one, as they came
    texts: Vec<(Url, String)>,
    /// How many parts each of them has, and how large those are that have come
    counts: Vec<usize>,
    sizes: Vec<Vec<u32>>,
    /// How much of it has come, from 0 to 1
    pub share: f32,
}

impl Reel {
    pub fn got(&self) -> u64 {
        self.sizes
            .iter()
            .flatten()
            .map(|size| u64::from(*size))
            .sum()
    }

    /// Forgets the lists, whose addresses don't work anymore.
    pub fn renew(&mut self) {
        self.texts.clear();
    }
}

/// The files a stream is put together in, besides `part`, which has its first list's parts.
pub(super) fn others(part: &Path) -> [PathBuf; 2] {
    ["sound", "whole"].map(|ending| part.with_extension(ending))
}

impl Quality {
    fn new(variant: Variant, seconds: f64) -> Self {
        let lines = |width: u32, height: u32| {
            let (shorter, longer) = (width.min(height), width.max(height));
            shorter.max((longer * 9 + 7) / 16)
        };
        let size = (variant.bits as f64 / 8. * seconds) as u64;
        let (names, sound_lists): (Vec<String>, Vec<Url>) = variant.sounds.into_iter().unzip();
        Self {
            lines: lines(variant.width, variant.height),
            rate: Some(variant.rate).filter(|rate| *rate > 30),
            size: Some(size).filter(|size| *size > 0),
            sounds: if names.len() > 1 { names } else { Vec::new() },
            pictures: variant.url,
            sound_lists,
        }
    }
}

/// The qualities to choose from, the best first: each once, as it plays in most places.
fn best(mut variants: Vec<Variant>) -> Vec<Variant> {
    // Some lists offer the sound alone, too.
    if variants.iter().any(|it| it.height > 0) {
        variants.retain(|it| it.height > 0);
    }
    let is_common = |it: &Variant| {
        it.codecs.is_empty() || (it.codecs.contains("avc1") && it.codecs.contains("mp4a"))
    };
    let sharp = |it: &Variant| (it.width.min(it.height), it.rate / 40);
    variants.sort_by_key(|it| Reverse((sharp(it), is_common(it), it.bits)));
    variants.dedup_by_key(|it| (it.height > 0).then(|| sharp(it)).ok_or(it.bits));
    variants
}

/// The text of the list at `url`, asked for again if the connection fails, unless the page gave it.
fn text(job: &Job, url: &Url) -> Result<(Url, String), End> {
    if !matches!(url.scheme(), "http" | "https") {
        let list = job.entry.lists.get(&url[..Position::AfterQuery]);
        let list = list.ok_or(End::Failed(Failure::Unreadable))?;
        return Ok((url.clone(), list.clone()));
    }
    let (mut found, bytes) = fetch(job, &|| job.work.is_stopped(), url, None, LARGEST_LIST)?;
    // Which part of the list is meant isn't sent.
    found.set_fragment(url.fragment());
    Ok((found, String::from_utf8_lossy(&bytes).into_owned()))
}

/// Whether both lead to the same list, if to other parts of it.
fn is_same(one: &Url, other: &Url) -> bool {
    one[..Position::AfterQuery] == other[..Position::AfterQuery]
}

/// Puts the parts that an index names in its place.
fn unfold(job: &Job, track: &mut Parts) -> Result<(), End> {
    let mut parts = Vec::new();
    for part in track.parts.drain(..) {
        if !part.is_index {
            parts.push(part);
            continue;
        }
        let stopped = || job.work.is_stopped();
        let (_, bytes) = fetch(job, &stopped, &part.url, part.range, LARGEST_LIST)?;
        let found = dash::indexed(&part, &bytes);
        parts.extend(found.ok_or(End::Failed(Failure::Unreadable))?);
    }
    track.parts = parts;
    Ok(())
}

/// Finds out what there is to choose from in the list `text` from `url`.
pub(super) fn look(job: &Job, known: Option<(Url, String)>) -> Result<End, End> {
    let (url, list) = match known.or_else(|| Some((job.entry.url.clone(), job.entry.list.clone()?)))
    {
        Some(known) => known,
        None => text(job, &job.entry.url)?,
    };
    let unreadable = || End::Failed(Failure::Unreadable);
    let (qualities, parts) = match lists::read(&list, &url).ok_or_else(unreadable)? {
        List::Main(variants) => {
            let variants = best(variants);
            let first = variants.first();
            let first = &first.ok_or(End::Failed(Failure::Unsupported))?.url;
            let (first, list) = if is_same(first, &url) {
                (first.clone(), list)
            } else {
                text(job, first)?
            };
            let Some(List::Parts(parts)) = lists::read(&list, &first) else {
                return Err(unreadable());
            };
            let quality = |variant| Quality::new(variant, parts.seconds);
            (variants.into_iter().map(quality).collect(), parts)
        }
        List::Parts(parts) => {
            let quality = Quality {
                lines: 0,
                rate: None,
                size: None,
                sounds: Vec::new(),
                pictures: url,
                sound_lists: Vec::new(),
            };
            (vec![quality], parts)
        }
    };
    let failure = if parts.is_protected {
        Some(Failure::Protected)
    } else if parts.is_live {
        Some(Failure::Live)
    } else {
        parts.parts.is_empty().then_some(Failure::Unreadable)
    };
    if let Some(failure) = failure {
        return Err(End::Failed(failure));
    }
    let video = Video {
        seconds: parts.seconds,
        qualities,
    };
    job.note(|entry| {
        entry.kind = Some(super::Kind::Stream);
        entry.size = None;
        // One that was chosen before goes on as it was, if there still is something like it.
        if let (Some(choice), Some(before)) = (&mut entry.choice, &entry.video) {
            let lines = before.qualities.get(choice.quality).map(|it| it.lines);
            let same = video
                .qualities
                .iter()
                .position(|it| Some(it.lines) == lines);
            choice.quality = same.unwrap_or(0);
        }
        if let (None, Some(pick)) = (&entry.choice, &entry.pick) {
            let name = entry.given.as_deref();
            let name = name
                .unwrap_or_else(|| names::split(&entry.name).0)
                .to_owned();
            entry.name = names::whole(&name, "mp4");
            entry.choice = Some(video.picked(name, pick));
        }
        entry.video = Some(video);
        entry.list = None;
    });
    Ok(End::Found)
}

/// What is at `url`, or the part of it that `range` names, and where it came from. A connection that is
/// lost is waited for.
fn fetch(
    job: &Job,
    stopped: &dyn Fn() -> bool,
    url: &Url,
    range: Option<(u64, u64)>,
    largest: u64,
) -> Result<(Url, Vec<u8>), End> {
    if !matches!(url.scheme(), "http" | "https") {
        return Err(End::Failed(Failure::Unreadable));
    }
    let (mut tries, mut refused) = (0, 0);
    let wanted = Wanted {
        range: range.map(|(start, length)| (start, Some(start + length.max(1) - 1))),
        unless_changed: None,
    };
    loop {
        let trouble = match once(job, stopped, url, wanted, largest) {
            Ok((url, status, bytes)) => {
                // Not every server gives out a part of a file.
                let cut = range.filter(|_| status == 200);
                let bytes = match cut {
                    Some((start, length)) => {
                        let bytes = bytes.get(start as usize..(start + length) as usize);
                        bytes.ok_or(End::Failed(Failure::Unreadable))?.to_vec()
                    }
                    None => bytes,
                };
                return Ok((url, bytes));
            }
            Err(trouble) => trouble,
        };
        if stopped() {
            return Err(End::Stopped);
        }
        log::info!("a part of a stream didn't come: {trouble:?}");
        let wait = match trouble {
            Trouble::Network(_) => None,
            Trouble::Status(status, wait) => {
                refused += 1;
                let most = if matches!(status, 429 | 500..) {
                    2 * TRIES
                } else {
                    3
                };
                if refused >= most {
                    return Err(End::Failed(Failure::Refused));
                }
                wait
            }
        };
        if tries > 0 {
            job.work.set_troubled();
        }
        // Before anything has come, the address may be wrong as well.
        if tries >= TRIES && job.work.all_came() == 0 && job.entry.got() == 0 {
            return Err(End::Failed(Failure::Unreachable));
        }
        rest(job, tries, wait)?;
        tries += 1;
    }
}

fn once(
    job: &Job,
    stopped: &dyn Fn() -> bool,
    url: &Url,
    wanted: Wanted,
    largest: u64,
) -> super::web::Result<(Url, u16, Vec<u8>)> {
    let mut answer = job.web.get(url, wanted)?;
    let length = answer.length();
    let mut bytes = Vec::with_capacity(length.unwrap_or(0).min(64 << 20) as usize);
    let mut body = answer.body().take(largest);
    loop {
        if stopped() {
            return Err(Trouble::Network("it was stopped".to_owned()));
        }
        let read = body.by_ref().take(64 << 10).read_to_end(&mut bytes);
        let read = read.map_err(|error| Trouble::Network(error.to_string()))?;
        job.work.came(read as u64);
        if read == 0 {
            break;
        }
    }
    drop(body);
    if length.is_some_and(|length| (bytes.len() as u64) < length.min(largest)) {
        return Err(Trouble::Network("it broke off".to_owned()));
    }
    Ok((answer.url.clone(), answer.status, bytes))
}

/// The keys of a stream, each of which is fetched once.
type Keys = Mutex<HashMap<Url, [u8; 16]>>;

fn decrypted(
    job: &Job,
    stopped: &dyn Fn() -> bool,
    keys: &Keys,
    key: &Key,
    bytes: &[u8],
) -> Result<Vec<u8>, End> {
    let unreadable = || End::Failed(Failure::Unreadable);
    let known = {
        let mut keys = keys.lock().unwrap_or_else(PoisonError::into_inner);
        match keys.get(&key.url) {
            Some(known) => *known,
            None => {
                let (_, found) = fetch(job, stopped, &key.url, None, 1 << 10)?;
                let found: [u8; 16] = found.try_into().map_err(|_| unreadable())?;
                keys.insert(key.url.clone(), found);
                found
            }
        }
    };
    let cipher = || cbc::Decryptor::<aes::Aes128>::new(&known.into(), &key.start.into());
    // Some leave out what should fill up the last block.
    let plain = cipher().decrypt_padded_vec::<Pkcs7>(bytes);
    plain
        .or_else(|_| cipher().decrypt_padded_vec::<NoPadding>(bytes))
        .map_err(|_| unreadable())
}

/// Downloads what was chosen, and puts it where the user finds it.
pub(super) fn save(job: &Job) -> Result<End, End> {
    let entry = &job.entry;
    let unreadable = || End::Failed(Failure::Unreadable);
    let (video, choice) = entry
        .video
        .as_ref()
        .zip(entry.choice.as_ref())
        .ok_or_else(unreadable)?;
    let quality = video
        .qualities
        .get(choice.quality)
        .or(video.qualities.first());
    let quality = quality.ok_or_else(unreadable)?;
    let sound = quality
        .sound_lists
        .get(choice.sound)
        .or(quality.sound_lists.first());
    let urls: Vec<&Url> = match (choice.saving, sound) {
        (Saving::Sound, Some(sound)) => vec![sound],
        (_, sound) => [&quality.pictures].into_iter().chain(sound).collect(),
    };
    let mut reel = entry.reel.clone().unwrap_or_default();
    let part = entry.part.as_deref().ok_or_else(unreadable)?;
    let [second, whole] = others(part);
    let paths = [part, &second];

    let mut renewed_at = None;
    let tracks = loop {
        if reel.texts.len() != urls.len() {
            let mut texts: Vec<(Url, String)> = Vec::new();
            for url in &urls {
                let known = urls.iter().zip(&texts).find(|(it, _)| is_same(it, url));
                let known = known.map(|(_, (from, text))| {
                    let mut from = from.clone();
                    from.set_fragment(url.fragment());
                    (from, text.clone())
                });
                texts.push(known.map_or_else(|| text(job, url), Ok)?);
            }
            reel.texts = texts;
        }
        let read = |(url, text): &(Url, String)| match lists::read(text, url) {
            Some(List::Parts(parts)) => Ok(parts),
            _ => Err(unreadable()),
        };
        let mut tracks: Vec<Parts> = reel.texts.iter().map(read).collect::<Result<_, End>>()?;
        if tracks.iter().any(|track| track.is_protected) {
            return Err(End::Failed(Failure::Protected));
        }
        for track in &mut tracks {
            unfold(job, track)?;
        }
        let counts: Vec<usize> = tracks.iter().map(|track| track.parts.len()).collect();
        if reel.counts != counts {
            // Parts that were cut elsewhere don't fit together.
            reel.sizes = vec![Vec::new(); counts.len()];
            reel.counts = counts;
        }
        match gather(job, &mut reel, &tracks, &paths, quality.size) {
            Ok(()) => break tracks,
            // The addresses may only have run out. New ones help once, unless more has come with them.
            Err(End::Failed(Failure::Refused)) if renewed_at != Some(reel.got()) => {
                renewed_at = Some(reel.got());
                reel.renew();
            }
            Err(end) => return Err(end),
        }
    };

    job.stage(Stage::Joining);
    let tracks: Vec<Track> = (tracks.iter().zip(&reel.sizes).zip(paths))
        .map(|((track, sizes), path)| Track {
            path,
            parts: &track.parts,
            sizes,
        })
        .collect();
    let stopped = || job.work.is_stopped();
    let joined = File::create(&whole).map_err(Error::from);
    let joined = joined.and_then(|out| join::join(&tracks, out, choice.saving, &stopped));
    let (made, ending) = match joined {
        Ok(()) => match choice.saving {
            Saving::Video => (whole.as_path(), "mp4"),
            Saving::Sound => (whole.as_path(), "m4a"),
        },
        Err(Error::Stopped) => return Err(End::Stopped),
        // Its parts play as they are, too, if they have everything.
        Err(error) if tracks.len() == 1 && choice.saving == Saving::Video => {
            log::warn!("a stream stays as it came: {error}");
            let is_packets = !tracks[0].parts.iter().any(|part| part.is_head);
            (part, if is_packets { "ts" } else { "mp4" })
        }
        Err(error) => {
            log::warn!("a stream can't be put together: {error}");
            return Err(unreadable());
        }
    };
    job.place(
        made,
        &names::whole(&choice.name, ending),
        Some(choice.saving),
    )
}

/// Fetches what is missing of `tracks`, each into the file of `paths` that is its own.
fn gather(
    job: &Job,
    reel: &mut Reel,
    tracks: &[Parts],
    paths: &[&Path; 2],
    size: Option<u64>,
) -> Result<(), End> {
    let mut files = Vec::new();
    for (path, sizes) in paths.iter().zip(&mut reel.sizes) {
        fs::create_dir_all(path.parent().unwrap_or(Path::new(".")))?;
        let mut options = File::options();
        let options = options.write(true).create(true).truncate(false);
        let mut file = options.open(path)?;
        let known: u64 = sizes.iter().map(|size| u64::from(*size)).sum();
        if file.metadata()?.len() < known {
            sizes.clear();
        }
        let known = if sizes.is_empty() { 0 } else { known };
        // What was written after it was last written down comes again.
        file.set_len(known)?;
        file.seek(SeekFrom::Start(known))?;
        files.push(file);
    }
    let mut parts: Vec<(usize, &Part)> = Vec::new();
    for ((number, track), sizes) in tracks.iter().enumerate().zip(&reel.sizes) {
        parts.extend(
            track
                .parts
                .iter()
                .skip(sizes.len())
                .map(|part| (number, part)),
        );
    }
    parts.sort_by(|one, other| one.1.start.total_cmp(&other.1.start));
    let seconds = tracks.iter().map(|track| track.seconds).fold(1., f64::max);
    let all = tracks.iter().flat_map(|track| &track.parts);
    let exact: Option<u64> = all.map(|part| part.range.map(|(_, size)| size)).sum();

    let keys = Keys::default();
    let bytes = |(_, part): &(usize, &Part), stopped: &dyn Fn() -> bool| {
        let (_, bytes) = fetch(job, stopped, &part.url, part.range, LARGEST_PART)?;
        let bytes = match &part.key {
            Some(key) => decrypted(job, stopped, &keys, key, &bytes)?,
            None => bytes,
        };
        if part.is_head {
            return Ok(bytes);
        }
        // An error page, for example
        join::undisguised(bytes).ok_or(End::Failed(Failure::Unreadable))
    };
    let mut kept = Instant::now();
    let keep = |reel: &Reel, files: &[File]| {
        if files.iter().all(|file| file.sync_data().is_ok()) {
            job.note(|entry| entry.reel = Some(reel.clone()));
        }
    };
    keep(reel, &files);
    let result = in_order(
        &parts,
        &|| job.work.is_stopped(),
        bytes,
        |(number, part), bytes| {
            files[*number].write_all(&bytes)?;
            reel.sizes[*number].push(bytes.len() as u32);
            reel.share = (part.start / seconds).clamp(0., 1.) as f32;
            let got = reel.got();
            job.work.set_got(got);
            let told = (reel.share > TELLING).then(|| (got as f64 / f64::from(reel.share)) as u64);
            job.work.set_size(exact.or(told).or(size).unwrap_or(0));
            if kept.elapsed() >= KEPT {
                keep(reel, &files);
                kept = Instant::now();
            }
            Ok(())
        },
        || End::Stopped,
    );
    keep(reel, &files);
    result
}

/// Whether what is at `url`, which came as `kind`, says that it is a list.
pub(super) fn is_list(kind: &str, url: &Url) -> bool {
    let path = url.path().to_ascii_lowercase();
    kind.contains("mpegurl")
        || kind.contains("dash+xml")
        || path.ends_with(".m3u8")
        || path.ends_with(".mpd")
}
