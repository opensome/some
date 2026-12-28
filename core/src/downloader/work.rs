//! What is being done for one download.

use std::{
    io,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering::Relaxed},
    },
    thread,
    time::Duration,
};

use ureq::Agent;

use super::{Engine, Entry, Failure, Kind, Stage, file, stream, web::Web};
use crate::{Saving, http};

/// How much the last speed counts for the one that is shown, which would jump about otherwise
const NEWEST: f64 = 0.12;

/// How the work on a download ended.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum End {
    /// It is known now what it is.
    Found,
    Stopped,
    Failed(Failure),
    /// All of it is there.
    Placed(PathBuf),
}

/// How far the work on a download is, for everybody to see.
pub(super) struct Work {
    stopped: AtomicBool,
    pub agent: Agent,
    /// What came from the network, also if it came twice
    came: AtomicU64,
    /// What there is of the file
    got: AtomicU64,
    /// How large it becomes, as far as that can be told, or 0
    size: AtomicU64,
    /// Whether nothing comes, and it isn't known when something will
    troubled: AtomicBool,
    /// What had come when the speed was last measured
    measured: AtomicU64,
    speed: AtomicU64,
}

impl Work {
    pub fn new(got: u64) -> Self {
        Self {
            stopped: AtomicBool::new(false),
            agent: http::patient(),
            came: AtomicU64::new(0),
            got: AtomicU64::new(got),
            size: AtomicU64::new(0),
            troubled: AtomicBool::new(false),
            measured: AtomicU64::new(0),
            speed: AtomicU64::new(0),
        }
    }

    /// Ends whatever goes on, also what waits for a server.
    pub fn stop(&self) {
        if !self.stopped.swap(true, Relaxed) {
            self.agent.clone().shutdown();
        }
    }

    pub fn is_stopped(&self) -> bool {
        self.stopped.load(Relaxed)
    }

    /// Notes that `bytes` more have come over the network.
    pub fn came(&self, bytes: u64) {
        self.came.fetch_add(bytes, Relaxed);
        self.troubled.store(false, Relaxed);
    }

    pub fn all_came(&self) -> u64 {
        self.came.load(Relaxed)
    }

    pub fn set_got(&self, bytes: u64) {
        self.got.store(bytes, Relaxed);
    }

    pub fn got(&self) -> u64 {
        self.got.load(Relaxed)
    }

    pub fn set_size(&self, bytes: u64) {
        self.size.store(bytes, Relaxed);
    }

    pub fn size(&self) -> Option<u64> {
        Some(self.size.load(Relaxed)).filter(|size| *size > 0)
    }

    pub fn set_troubled(&self) {
        self.troubled.store(true, Relaxed);
    }

    pub fn is_troubled(&self) -> bool {
        self.troubled.load(Relaxed)
    }

    pub fn speed(&self) -> u64 {
        self.speed.load(Relaxed)
    }

    /// Measures how fast it was in the time `past` since the last measuring.
    pub fn measure(&self, past: Duration) {
        let came = self.all_came();
        let now = (came - self.measured.swap(came, Relaxed)) as f64 / past.as_secs_f64();
        let speed = match self.speed() {
            0 => now,
            before => before as f64 * (1. - NEWEST) + now * NEWEST,
        };
        self.speed.store(speed as u64, Relaxed);
    }

    /// Waits so long, unless it is stopped before. Says whether it wasn't.
    pub fn sleep(&self, time: Duration) -> bool {
        const STEP: Duration = Duration::from_millis(50);
        let mut left = time;
        while !self.is_stopped() && !left.is_zero() {
            let step = left.min(STEP);
            thread::sleep(step);
            left -= step;
        }
        !self.is_stopped()
    }
}

/// The work on one download, on a thread of its own.
pub(super) struct Job {
    engine: Arc<Engine>,
    /// The download as it was when this began
    pub entry: Entry,
    pub work: Arc<Work>,
    pub web: Web,
}

impl Job {
    pub fn new(engine: Arc<Engine>, entry: Entry, work: Arc<Work>) -> Self {
        let web = Web::new(work.agent.clone(), &entry.url, &entry.asked);
        Self {
            engine,
            entry,
            work,
            web,
        }
    }

    pub fn run(&self) -> End {
        let is_looking = self.entry.stage == Stage::Looking;
        let done = match self.entry.kind {
            Some(Kind::File) => file::save(self),
            Some(Kind::Stream) if is_looking => stream::look(self, None),
            Some(Kind::Stream) => stream::save(self),
            None => file::look(self),
        };
        match done {
            _ if self.work.is_stopped() && !matches!(done, Ok(End::Placed(_))) => End::Stopped,
            Ok(end) | Err(end) => end,
        }
    }

    /// Changes what is known of the download, and writes it down.
    pub fn note(&self, change: impl FnOnce(&mut Entry)) {
        self.engine.change_entry(&self.entry.id, change);
        self.engine.keep(&self.entry.id);
    }

    /// Has the download shown at `stage`, unless it was stopped.
    pub fn stage(&self, stage: Stage) {
        self.engine.change_entry(&self.entry.id, |entry| {
            if entry.stage.is_active() {
                entry.stage = stage;
            }
        });
    }

    /// Moves the whole file `part` to where the user finds it. It is a video or a song if it was put
    /// together here.
    pub fn place(&self, part: &Path, name: &str, made: Option<Saving>) -> Result<End, End> {
        let placed = self.engine.home.place(part, name, made);
        placed.map(End::Placed).map_err(End::from)
    }
}

impl From<io::Error> for End {
    fn from(error: io::Error) -> Self {
        log::warn!("a download can't be written: {error}");
        Self::Failed(match error.kind() {
            io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => Failure::Full,
            _ => Failure::Unwritable,
        })
    }
}
