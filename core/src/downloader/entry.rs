//! What is known of a download, and how that outlasts the app.

use std::{
    collections::BTreeMap,
    fs, io,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};
use url::Url;
use uuid::Uuid;

use super::{
    Asked, Choice, Download, Kind, Pick, Stage, Video, Wish,
    file::Plan,
    names,
    stream::{self, Reel},
    work::Work,
};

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
    /// What it is, once it was looked at
    pub kind: Option<Kind>,
    /// The page it was found on
    pub page: Option<String>,
    /// The list of a video, as the page got it
    pub list: Option<String>,
    /// The lists that nobody else can open, by their addresses
    #[serde(default)]
    pub lists: BTreeMap<String, String>,
    pub size: Option<u64>,
    /// The file it is put together in
    pub part: Option<PathBuf>,
    /// What of a file has come
    pub plan: Option<Plan>,
    /// What was picked of a video before it was looked at
    pub pick: Option<Pick>,
    /// What there is to choose from of a video, what was chosen, and what of that has come
    pub video: Option<Video>,
    pub choice: Option<Choice>,
    pub reel: Option<Reel>,
}

/// The lists of `wish`, which is at `url`, that only the page could open
fn made(url: &Url, wish: &Wish) -> BTreeMap<String, String> {
    let mut lists = wish.lists.clone();
    let own = wish.list.clone().filter(|_| url.scheme() == "blob");
    lists.extend(own.map(|list| (url.to_string(), list)));
    lists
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
        if matches!(
            entry.stage,
            Stage::Running | Stage::Reconnecting | Stage::Joining
        ) {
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
        let id = wish.id.as_deref().and_then(|id| Uuid::parse_str(id).ok());
        let since = SystemTime::now().duration_since(UNIX_EPOCH);
        let lists = made(&url, &wish);
        let mut entry = Self {
            id: id.unwrap_or_else(Uuid::new_v4).to_string(),
            since: since.map_or(0, |since| since.as_millis() as u64),
            name: names::name(wish.name.as_deref(), None, "", &url),
            url,
            asked: wish.asked,
            given: wish.name,
            stage: Stage::Paused,
            kind: wish.kind,
            page: wish.page,
            lists,
            list: wish.list,
            size: wish.size.filter(|size| *size > 0),
            part: None,
            plan: None,
            pick: wish.pick,
            video: None,
            choice: None,
            reel: None,
        };
        entry.stage = entry.next();
        entry
    }

    /// What is done next for it if nothing keeps it from going on.
    pub fn next(&self) -> Stage {
        match self.kind {
            Some(Kind::File) => Stage::Waiting,
            Some(Kind::Stream) if self.video.is_some() => match self.choice {
                Some(_) => Stage::Waiting,
                None => Stage::Choosing,
            },
            _ => Stage::Looking,
        }
    }

    /// Whether this is what `wish` is for, which is at `url`.
    pub fn is(&self, url: &Url, wish: &Wish) -> bool {
        if matches!(self.stage, Stage::Done(_)) {
            return false;
        }
        // Another quality is another file, if it is a video in parts.
        if self.kind != Some(Kind::File) && wish.pick.is_some() && self.pick != wish.pick {
            return false;
        }
        // Its address is another one each time. A page can have several videos, but they aren't all
        // stopped and called the same.
        let is_stream = self.kind == Some(Kind::Stream) && wish.kind == Some(Kind::Stream);
        let has_stopped = matches!(self.stage, Stage::Paused | Stage::Failed(_));
        if is_stream && has_stopped && self.page.is_some() {
            return self.page == wish.page && self.given == wish.name;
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
        if self.kind == Some(Kind::Stream) {
            // What was chosen of it stays, and is looked for among what there is now.
            self.lists = made(&self.url, wish);
            self.list = wish.list.clone();
            self.reel.iter_mut().for_each(Reel::renew);
            self.stage = Stage::Looking;
        } else {
            self.stage = self.next();
        }
    }

    /// How many of its bytes have come.
    pub fn got(&self) -> u64 {
        let file = self.plan.as_ref().map(Plan::got);
        file.or(self.reel.as_ref().map(Reel::got)).unwrap_or(0)
    }

    /// Notes that it is at `path`, and forgets and deletes what is only needed until then, such as the user's cookies.
    pub fn settle(&mut self, path: PathBuf) -> Stage {
        self.delete_parts();
        self.size = self.size.or(Some(self.got()));
        (self.list, self.video, self.choice, self.reel) = (None, None, None, None);
        self.lists.clear();
        // It may have got a number, or another ending. On Android it is no path that names it.
        let name = path.file_name().filter(|_| path.is_absolute());
        if let Some(name) = name.and_then(|name| name.to_str()) {
            self.name = name.to_owned();
        }
        self.asked = Asked::default();
        self.plan = None;
        self.part = None;
        Stage::Done(path)
    }

    pub fn delete_parts(&self) {
        if let Some(part) = &self.part {
            _ = fs::remove_file(part);
            for other in stream::others(part) {
                _ = fs::remove_file(other);
            }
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
        let told = || Some((self.got() as f64 / f64::from(self.reel.as_ref()?.share)) as u64);
        let told = || told().filter(|size| *size > 0 && *size < u64::MAX);
        let size = self.size.or_else(|| work?.size()).or_else(told);
        let got = work.map_or_else(|| self.got(), Work::got);
        let speed = work
            .filter(|_| self.stage == Stage::Running)
            .map_or(0, Work::speed);
        Download {
            id: self.id.clone(),
            since: self.since,
            name: self.name.clone(),
            stage: self.stage.clone(),
            size,
            guessed: self.kind == Some(Kind::Stream) && !is_done,
            got: if is_done { size.unwrap_or(got) } else { got },
            speed,
            resumes: self.plan.as_ref().is_none_or(|plan| plan.ranged),
            video: self.video.clone().filter(|_| self.stage == Stage::Choosing),
        }
    }
}
