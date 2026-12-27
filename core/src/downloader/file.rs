//! Downloads a file over several connections. Which of its bytes have come is written down all the time,
//! so that only the others are asked for after whatever has happened.

use std::{
    fs::{self, File},
    io::{self, Read},
    path::Path,
    sync::{
        Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed},
    },
    thread,
    time::{Duration, Instant},
};

use serde::{Deserialize, Serialize};
use url::Url;

use super::{
    Failure, Kind, lists, names, stream,
    web::{Answer, Trouble, Wanted},
    work::{End, Job},
};

/// How many connections fetch one file. Most servers give each the same share of what they have, and
/// some take offence at more.
const CONNECTIONS: usize = 5;
/// The pieces a connection takes at a time. They are taken in their order, since Windows fills whatever
/// lies before the first byte that is written with zeros.
const PIECE: std::ops::RangeInclusive<u64> = 8 * MB..=64 * MB;
const MB: u64 = 1 << 20;
/// What is left of a piece is shared with a connection that has nothing to do, down to this much.
const SHARED: u64 = 2 * MB;
/// How much is read at once
const BUFFER: usize = 256 * 1024;
/// How often it is written down what has come
const KEPT: Duration = Duration::from_secs(4);
/// The seconds to wait before asking again
const WAITS: [u64; 5] = [1, 2, 4, 8, 15];
/// How many times the first bytes are asked for, and how many times a server may refuse the last
/// connection
pub(super) const TRIES: usize = 4;
/// How many times a file may turn out to be another one on the way
const CHANGES: usize = 3;

/// The largest list of a video that is looked for in a text
const LARGEST_LIST: u64 = 4 * MB;

/// Bytes of a file that one connection fetches.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Span {
    start: u64,
    /// Behind the last one, or `None` for as many as come
    end: Option<u64>,
    got: u64,
}

impl Span {
    fn left(&self) -> u64 {
        self.end
            .map_or(u64::MAX, |end| end.saturating_sub(self.start + self.got))
    }
}

/// What a file is made of, and what of it has come.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Plan {
    /// Whether the server gives out any part of it
    pub ranged: bool,
    /// What tells this file from a later one at the same address
    mark: Option<String>,
    size: Option<u64>,
    spans: Vec<Span>,
}

impl Plan {
    fn new(size: Option<u64>, mark: Option<String>, ranged: bool) -> Self {
        let whole = Span {
            start: 0,
            end: size,
            got: 0,
        };
        let spans = match size.filter(|_| ranged) {
            Some(size) => {
                let piece = (size / 100).clamp(*PIECE.start(), *PIECE.end());
                let starts = (0..size).step_by(piece as usize);
                let spans = starts.map(|start| Span {
                    start,
                    end: Some((start + piece).min(size)),
                    got: 0,
                });
                spans.collect()
            }
            None => vec![whole],
        };
        Self {
            ranged,
            mark,
            size,
            spans,
        }
    }

    pub fn got(&self) -> u64 {
        self.spans.iter().map(|span| span.got).sum()
    }
}

/// What the first answer says about the file.
struct Found {
    name: String,
    size: Option<u64>,
    mark: Option<String>,
    ranged: bool,
}

impl Found {
    fn new(answer: &Answer, given: Option<&str>) -> Result<Self, End> {
        let disposition = answer.raw("content-disposition");
        let kind = answer.kind();
        let is_attached = disposition.is_some_and(|it| {
            it.trim_ascii_start()
                .to_ascii_lowercase()
                .starts_with(b"attachment")
        });
        let is_page = kind.starts_with("text/html") || kind.starts_with("application/xhtml");
        if is_page && !is_attached {
            return Err(End::Failed(Failure::Page));
        }
        let range = answer.range().filter(|_| answer.status == 206);
        let size = match range {
            Some((_, whole)) => whole,
            None => answer.length(),
        };
        // A weak mark stays the same for files that aren't the same byte by byte.
        let strong = answer.header("etag").filter(|it| it.starts_with('"'));
        Ok(Self {
            name: names::name(given, disposition, &kind, &answer.url),
            size,
            mark: strong.or(answer.header("last-modified")).map(str::to_owned),
            ranged: size.is_some() && matches!(range, Some((0, _))) && !answer.is_packed(),
        })
    }
}

/// The first bytes, asked for again if the connection or the server fails. `patient` if some have come
/// before, so that it isn't given up.
fn first(job: &Job, patient: bool) -> Result<Answer, End> {
    let mut range = Some((0, None));
    let mut tries = 0;
    loop {
        let wanted = Wanted {
            range,
            unless_changed: None,
        };
        let trouble = match job.web.get(&job.entry.url, wanted) {
            // Packed pieces don't fit together.
            Ok(answer) if answer.status == 206 && answer.is_packed() => {
                range = None;
                continue;
            }
            Ok(answer) => return Ok(answer),
            // An empty file has no first byte.
            Err(Trouble::Status(416, _)) if range.is_some() => {
                range = None;
                continue;
            }
            Err(trouble) => trouble,
        };
        if job.work.is_stopped() {
            return Err(End::Stopped);
        }
        log::info!("a download can't start: {trouble:?}");
        let (failure, wait) = match trouble {
            Trouble::Network(_) => (Failure::Unreachable, None),
            Trouble::Status(429 | 500.., wait) => (Failure::Refused, wait),
            Trouble::Status(..) => return Err(End::Failed(Failure::Refused)),
        };
        if tries >= TRIES && !(patient && failure == Failure::Unreachable) {
            return Err(End::Failed(failure));
        }
        if tries > 0 {
            job.work.set_troubled();
        }
        rest(job, tries, wait)?;
        tries += 1;
    }
}

/// Waits before it is tried again after `tries` times, or as long as the server wants.
pub(super) fn rest(job: &Job, tries: usize, wanted: Option<Duration>) -> Result<(), End> {
    let wait = Duration::from_secs(WAITS[tries.min(WAITS.len() - 1)]);
    let wait = wanted.map_or(wait, |wanted| wanted.clamp(wait, Duration::from_secs(60)));
    if job.work.sleep(wait) {
        Ok(())
    } else {
        Err(End::Stopped)
    }
}

/// The list of a video that `answer` turns out to be, if it is one.
fn list(answer: &mut Answer) -> Result<Option<(Url, String)>, End> {
    let kind = answer.kind();
    let is_named = stream::is_list(&kind, &answer.url);
    if kind.contains("dash+xml") || answer.url.path().to_ascii_lowercase().ends_with(".mpd") {
        return Err(End::Failed(Failure::Unsupported));
    }
    // Some servers call it a text, or nothing at all.
    let is_plain =
        kind.is_empty() || kind.starts_with("text/plain") || kind.contains("octet-stream");
    let is_small = answer.length().is_none_or(|length| length <= LARGEST_LIST);
    if !is_named && !(is_plain && is_small) {
        return Ok(None);
    }
    let mut start = Vec::new();
    let mut body = answer.body().take(LARGEST_LIST);
    let lost = |_| End::Failed(Failure::Unreachable);
    body.by_ref()
        .take(16)
        .read_to_end(&mut start)
        .map_err(lost)?;
    if !lists::is_list(&String::from_utf8_lossy(&start)) {
        return if is_named {
            Err(End::Failed(Failure::Unreadable))
        } else {
            Ok(None)
        };
    }
    body.read_to_end(&mut start).map_err(lost)?;
    drop(body);
    Ok(Some((
        answer.url.clone(),
        String::from_utf8_lossy(&start).into_owned(),
    )))
}

/// Finds out what a link leads to that somebody has typed in.
pub(super) fn look(job: &Job) -> Result<End, End> {
    let mut answer = first(job, false)?;
    let found = Found::new(&answer, job.entry.given.as_deref());
    if let Some(list) = list(&mut answer)? {
        return stream::look(job, Some(list));
    }
    let found = found?;
    job.note(|entry| {
        entry.kind = Some(Kind::File);
        entry.name = found.name;
        entry.size = found.size;
    });
    Ok(End::Found)
}

/// Downloads the file, and puts it where the user finds it.
pub(super) fn save(job: &Job) -> Result<End, End> {
    let mut plan = job.entry.plan.clone();
    let mut name = job.entry.name.clone();
    let part = job.entry.part.as_deref().unwrap_or(Path::new(""));
    let mut ranged = true;
    let mut has_begun = plan.as_ref().is_some_and(|plan| plan.got() > 0);
    for _ in 0..=CHANGES {
        let whole = |plan: &Plan| {
            let length = fs::metadata(part).ok().map(|about| about.len());
            plan.ranged && length == plan.size
        };
        let (kept, answer) = match plan.take().filter(whole) {
            Some(plan) => (plan, None),
            None => {
                let answer = first(job, has_begun)?;
                let found = Found::new(&answer, job.entry.given.as_deref())?;
                name = found.name.clone();
                (
                    Plan::new(found.size, found.mark, found.ranged),
                    Some(answer),
                )
            }
        };
        let file = open(part, &kept, answer.is_some())?;
        job.work.set_got(kept.got());
        job.note(|entry| {
            entry.name = name.clone();
            entry.size = kept.size;
            entry.plan = Some(kept.clone());
        });
        has_begun = true;
        ranged = kept.ranged;
        let fetch = Fetch::new(job, &file, kept);
        match fetch.all(answer) {
            Ok(()) => {
                file.sync_all()?;
                drop(file);
                return job.place(part, &name, None);
            }
            Err(Halt::End(end)) => return Err(end),
            // From the start, then
            Err(Halt::Changed) => log::info!("a file has changed while it was downloaded"),
        }
    }
    Err(End::Failed(if ranged {
        Failure::Unreadable
    } else {
        Failure::Unreachable
    }))
}

fn open(part: &Path, plan: &Plan, is_new: bool) -> io::Result<File> {
    fs::create_dir_all(part.parent().unwrap_or(Path::new(".")))?;
    let mut options = File::options();
    let options = options.read(true).write(true).create(true).truncate(is_new);
    let file = options.open(part)?;
    // Tells right away whether there is room for it.
    if let Some(size) = plan.size.filter(|_| is_new) {
        file.set_len(size)?;
    }
    Ok(file)
}

#[cfg(windows)]
fn write_at(file: &File, mut bytes: &[u8], mut at: u64) -> io::Result<()> {
    use std::os::windows::fs::FileExt;
    while !bytes.is_empty() {
        let written = file.seek_write(bytes, at)?;
        if written == 0 {
            return Err(io::ErrorKind::WriteZero.into());
        }
        bytes = &bytes[written..];
        at += written as u64;
    }
    Ok(())
}

#[cfg(unix)]
fn write_at(file: &File, bytes: &[u8], at: u64) -> io::Result<()> {
    std::os::unix::fs::FileExt::write_all_at(file, bytes, at)
}

/// Why a file isn't fetched to its end.
enum Halt {
    End(End),
    /// It isn't the same file as before, so nothing of it fits together.
    Changed,
}

/// Why a connection stopped before the end of its span.
enum Broken {
    Trouble(Trouble),
    Halt(Halt),
}

impl From<Trouble> for Broken {
    fn from(trouble: Trouble) -> Self {
        Self::Trouble(trouble)
    }
}

/// A plan being carried out.
struct Fetch<'a> {
    job: &'a Job,
    file: &'a File,
    /// The plan, and which of its spans some connection is at
    plan: Mutex<(Plan, Vec<bool>)>,
    /// Where the address leads. It may stop working before the address does.
    leads: Mutex<Option<Url>>,
    /// How many connections there are, and how many of them wait for the network to come back
    open: AtomicUsize,
    waiting: AtomicUsize,
    over: AtomicBool,
    halt: Mutex<Option<Halt>>,
}

fn held<T>(lock: &Mutex<T>) -> MutexGuard<'_, T> {
    lock.lock().unwrap_or_else(PoisonError::into_inner)
}

impl<'a> Fetch<'a> {
    fn new(job: &'a Job, file: &'a File, plan: Plan) -> Self {
        let taken = vec![false; plan.spans.len()];
        Self {
            job,
            file,
            plan: Mutex::new((plan, taken)),
            leads: Mutex::new(None),
            open: AtomicUsize::new(0),
            waiting: AtomicUsize::new(0),
            over: AtomicBool::new(false),
            halt: Mutex::new(None),
        }
    }

    fn all(&self, first: Option<Answer>) -> Result<(), Halt> {
        let connections = if held(&self.plan).0.ranged {
            CONNECTIONS
        } else {
            1
        };
        *held(&self.leads) = first.as_ref().map(|answer| answer.url.clone());
        self.open.store(connections, Relaxed);
        let left = AtomicUsize::new(connections);
        thread::scope(|scope| {
            // It takes the first span before anybody else can.
            let mut first = first.and_then(|answer| Some((self.take()?, answer)));
            for _ in 0..connections {
                let (first, left) = (first.take(), &left);
                scope.spawn(move || {
                    self.connect(first);
                    left.fetch_sub(1, Relaxed);
                });
            }
            let mut kept = Instant::now();
            while left.load(Relaxed) > 0 {
                thread::sleep(Duration::from_millis(50));
                self.job.work.set_got(held(&self.plan).0.got());
                if kept.elapsed() >= KEPT {
                    self.keep();
                    kept = Instant::now();
                }
            }
        });
        self.job.work.set_got(held(&self.plan).0.got());
        self.keep();
        if let Some(halt) = held(&self.halt).take() {
            return Err(halt);
        }
        let whole = held(&self.plan)
            .0
            .spans
            .iter()
            .all(|span| span.end.is_none() || span.left() == 0);
        if self.job.work.is_stopped() || !whole {
            return Err(Halt::End(End::Stopped));
        }
        Ok(())
    }

    /// Writes down what has come, once it is sure to be on the disk.
    fn keep(&self) {
        let plan = held(&self.plan).0.clone();
        if self.file.sync_data().is_ok() {
            self.job.note(|entry| entry.plan = Some(plan));
        }
    }

    fn is_over(&self) -> bool {
        self.over.load(Relaxed) || self.job.work.is_stopped()
    }

    fn stop(&self, halt: Halt) {
        held(&self.halt).get_or_insert(halt);
        self.over.store(true, Relaxed);
    }

    /// The next span that nobody is at, or half of what is left of the largest one.
    fn take(&self) -> Option<usize> {
        let (plan, taken) = &mut *held(&self.plan);
        let free = |at: &usize| !taken[*at] && plan.spans[*at].left() > 0;
        if let Some(at) = (0..plan.spans.len()).find(free) {
            taken[at] = true;
            return Some(at);
        }
        let largest = (0..plan.spans.len()).max_by_key(|at| plan.spans[*at].left())?;
        let span = &mut plan.spans[largest];
        let left = span.left();
        let end = span.end.filter(|_| plan.ranged && left >= 2 * SHARED)?;
        let middle = end - left / 2;
        span.end = Some(middle);
        plan.spans.push(Span {
            start: middle,
            end: Some(end),
            got: 0,
        });
        taken.push(true);
        Some(taken.len() - 1)
    }

    /// Fetches one span after another, until there is none left.
    fn connect(&self, mut first: Option<(usize, Answer)>) {
        let mut tries = 0;
        while !self.is_over() {
            let (mut at, answer) = match first.take() {
                Some((at, answer)) => (at, Some(answer)),
                None => match self.take() {
                    Some(at) => (at, None),
                    None => break,
                },
            };
            let mut has_more = false;
            let fetched = self.fetch(&mut at, answer, &mut has_more);
            let ranged = {
                let (plan, taken) = &mut *held(&self.plan);
                taken[at] = false;
                plan.ranged
            };
            if has_more {
                tries = 0;
            }
            let trouble = match fetched {
                Ok(()) => continue,
                _ if self.is_over() => break,
                Err(Broken::Halt(halt)) => return self.stop(halt),
                // It only ever comes from the start.
                Err(Broken::Trouble(_)) if !ranged => return self.stop(Halt::Changed),
                Err(Broken::Trouble(trouble)) => trouble,
            };
            log::info!("a connection of a download broke off: {trouble:?}");
            // Where the address led may have run out.
            *held(&self.leads) = None;
            let wait = match trouble {
                Trouble::Status(status, wait) => {
                    // Too many at a time for this server, most likely
                    let one_less = |open: usize| (open > 1).then(|| open - 1);
                    if self.open.try_update(Relaxed, Relaxed, one_less).is_ok() {
                        return;
                    }
                    let is_passing = matches!(status, 429 | 500..);
                    if tries >= if is_passing { 2 * TRIES } else { 2 } {
                        return self.stop(Halt::End(End::Failed(Failure::Refused)));
                    }
                    wait
                }
                Trouble::Network(_) => None,
            };
            if self.waiting.fetch_add(1, Relaxed) + 1 >= self.open.load(Relaxed) && tries > 0 {
                self.job.work.set_troubled();
            }
            let rested = rest(self.job, tries, wait);
            self.waiting.fetch_sub(1, Relaxed);
            if rested.is_err() {
                break;
            }
            tries += 1;
        }
        self.open.fetch_sub(1, Relaxed);
    }

    /// Fetches what is left of the span `at`, which may become less meanwhile, and notes whether anything
    /// came.
    ///
    /// The `first` answer has the rest of the file, too, so it goes on with the spans behind that one as
    /// long as nobody else is at them. Some links only work once.
    fn fetch(
        &self,
        at: &mut usize,
        first: Option<Answer>,
        has_more: &mut bool,
    ) -> Result<(), Broken> {
        let (span, mark, size, ranged) = {
            let plan = &held(&self.plan).0;
            (
                plan.spans[*at].clone(),
                plan.mark.clone(),
                plan.size,
                plan.ranged,
            )
        };
        let mut place = span.start + span.got;
        let is_first = first.is_some();
        let mut answer = match first {
            Some(answer) => answer,
            None => {
                let url = held(&self.leads).clone();
                let url = url.unwrap_or_else(|| self.job.entry.url.clone());
                let wanted = Wanted {
                    range: Some((place, span.end.map(|end| end - 1))),
                    unless_changed: mark.as_deref(),
                };
                let answer = self.job.web.get(&url, wanted)?;
                let same = |(start, whole): (u64, Option<u64>)| {
                    start == place && (whole.is_none() || whole == size)
                };
                if answer.status != 206 || !answer.range().is_some_and(same) {
                    return Err(Broken::Halt(Halt::Changed));
                }
                *held(&self.leads) = Some(answer.url.clone());
                answer
            }
        };
        let mut body = answer.body();
        let mut buffer = vec![0; BUFFER];
        loop {
            if self.is_over() {
                return Err(Broken::Halt(Halt::End(End::Stopped)));
            }
            let read = match body.read(&mut buffer) {
                Ok(read) => read,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) => return Err(Trouble::Network(error.to_string()).into()),
            };
            if read == 0 {
                let whole = size.is_none() && !ranged;
                return if whole {
                    {
                        self.has_ended(*at);
                        Ok(())
                    }
                } else {
                    Err(Trouble::Network("it broke off".to_owned()).into())
                };
            }
            self.job.work.came(read as u64);
            let written = write_at(self.file, &buffer[..read], place);
            written.map_err(|error| Broken::Halt(Halt::End(error.into())))?;
            place += read as u64;
            *has_more = true;
            let (plan, taken) = &mut *held(&self.plan);
            let span = &mut plan.spans[*at];
            // Somebody else may have taken what is behind the end by now, and writes the same there.
            let end = span.end.unwrap_or(u64::MAX);
            span.got = place.min(end) - span.start;
            if place < end {
                continue;
            }
            let next = plan.spans.iter().position(|span| span.start == end);
            let next = next.filter(|next| is_first && !taken[*next] && plan.spans[*next].got == 0);
            let Some(next) = next else {
                return Ok(());
            };
            (taken[*at], taken[next]) = (false, true);
            *at = next;
            let span = &mut plan.spans[next];
            span.got = (place - end).min(span.left());
        }
    }

    /// Notes that a file has ended of which nobody knew how long it is.
    fn has_ended(&self, at: usize) {
        let plan = &mut held(&self.plan).0;
        let span = &mut plan.spans[at];
        span.end = Some(span.start + span.got);
        plan.size = span.end;
    }
}
