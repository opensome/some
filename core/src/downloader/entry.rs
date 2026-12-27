//! What is known of a download, and how that outlasts the app.

use std::{
    fs, io,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};
use url::Url;
use uuid::Uuid;

use super::{Asked, Download, Stage, Wish, file::Plan, names, work::Work};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct Entry {
    pub id: String,
    /// When it was wished for, in milliseconds since 1970
    pub since: u64,
    pub url: Url,
    pub asked: Asked,
    /// What it should be called, without an ending
    pub given: Option<String>,
    /// The name of its file, as far as it is known
    pub name: String,
    pub stage: Stage,
    /// Whether it was looked at, or is known to be a file
    pub is_file: bool,
    pub size: Option<u64>,
    /// The file it is put together in
    pub part: Option<PathBuf>,
    /// What of it has come
    pub plan: Option<Plan>,
}

/// Where the download `id` is written down.
pub(super) fn place(folder: &Path, id: &str) -> PathBuf {
    folder.join(format!("{id}.json"))
}

/// The downloads in `folder`, the oldest first. Those that something was done for go on.
pub(super) fn kept(folder: &Path) -> Vec<Entry> {
    let files = fs::read_dir(folder).into_iter().flatten().flatten();
    let files = files.map(|file| file.path());
    let files = files.filter(|path| path.extension().is_some_and(|it| it == "json"));
    let entries = files.filter_map(|path| {
        let entry = fs::read(&path);
        let entry = entry.and_then(|it| Ok(serde_json::from_slice::<Entry>(&it)?));
        let mut entry = entry
            .inspect_err(|error| log::warn!("couldn't read a download: {error}"))
            .ok()?;
        if matches!(entry.stage, Stage::Running | Stage::Reconnecting) {
            entry.stage = Stage::Waiting;
        }
        Some(entry)
    });
    let mut entries: Vec<Entry> = entries.collect();
    entries.sort_by_key(|entry| entry.since);
    entries
}

/// An address without what is only good for one time
fn place_of(url: &Url) -> (Option<&str>, &str) {
    (url.host_str(), url.path())
}

impl Entry {
    pub fn new(url: Url, wish: Wish) -> Self {
        // It becomes the name of a file.
        let id = wish.id.and_then(|id| Uuid::parse_str(&id).ok());
        let since = SystemTime::now().duration_since(UNIX_EPOCH);
        let mut entry = Self {
            id: id.unwrap_or_else(Uuid::new_v4).to_string(),
            since: since.map_or(0, |since| since.as_millis() as u64),
            name: names::name(wish.name.as_deref(), None, "", &url),
            url,
            asked: wish.asked,
            given: wish.name,
            stage: Stage::Paused,
            is_file: wish.is_file,
            size: wish.size.filter(|size| *size > 0),
            part: None,
            plan: None,
        };
        entry.stage = entry.next();
        entry
    }

    /// What is done next for it if nothing keeps it from going on.
    pub fn next(&self) -> Stage {
        if self.is_file {
            Stage::Waiting
        } else {
            Stage::Looking
        }
    }

    /// Whether this is what `wish` is for, which is at `url`.
    pub fn is(&self, url: &Url, wish: &Wish) -> bool {
        if matches!(self.stage, Stage::Done(_)) {
            return false;
        }
        let same_size = wish.size.is_none() || self.size.is_none() || self.size == wish.size;
        let same_query = self.url.query() == url.query();
        // Another query may lead to another file, unless it has the same size.
        place_of(&self.url) == place_of(url)
            && same_size
            && (same_query || (wish.size.is_some() && self.size == wish.size))
    }

    /// Goes on with it from where `wish` says it is by now.
    pub fn renew(&mut self, url: Url, wish: &Wish) {
        self.url = url;
        self.asked = wish.asked.clone();
        self.stage = self.next();
    }

    /// How many of its bytes have come.
    pub fn got(&self) -> u64 {
        self.plan.as_ref().map_or(0, Plan::got)
    }

    /// Forgets what is only needed until it is there, such as the user's cookies.
    pub fn settle(&mut self) {
        self.size = self.size.or(Some(self.got()));
        self.asked = Asked::default();
        self.plan = None;
        self.part = None;
    }

    pub fn delete_parts(&self) {
        if let Some(part) = &self.part {
            _ = fs::remove_file(part);
        }
    }

    pub fn keep(&self, folder: &Path) -> io::Result<()> {
        fs::create_dir_all(folder)?;
        let path = place(folder, &self.id);
        // Written whole or not at all, even if the computer goes off right now
        let coming = path.with_extension("new");
        fs::write(&coming, serde_json::to_vec(self)?)?;
        fs::rename(coming, path)
    }

    pub fn shown(&self, work: Option<&Work>) -> Download {
        let is_done = matches!(self.stage, Stage::Done(_));
        let got = work.map_or_else(|| self.got(), Work::got);
        let speed = work
            .filter(|_| self.stage == Stage::Running)
            .map_or(0, Work::speed);
        Download {
            id: self.id.clone(),
            name: self.name.clone(),
            stage: self.stage.clone(),
            size: self.size,
            got: if is_done {
                self.size.unwrap_or(got)
            } else {
                got
            },
            speed,
            resumes: self.plan.as_ref().is_none_or(|plan| plan.ranged),
        }
    }
}
