//! Looks for something to download on YouTube and YouTube Music.

use std::{collections::HashSet, io::IsTerminal};

use clap::Args;
use serde::Serialize;
use some_core::{
    Error, Page, Result,
    music::{self, names},
    youtube,
};

use crate::{
    Trouble,
    download::{self, How, Link},
    is_stopped,
    online::Online,
    terminal::{ask, columns, give, is_attended, json, plain, waiting},
};

/// What to look for, and where.
#[derive(Args, Debug)]
pub struct Search {
    /// What to look for
    #[arg(value_name = "WORDS", required = true)]
    words: Vec<String>,

    /// Look on YouTube Music, for songs
    #[arg(short, long)]
    music: bool,

    /// Look for albums on YouTube Music
    #[arg(short, long, conflicts_with = "playlists")]
    albums: bool,

    /// Look for playlists, with --music for those of YouTube Music
    #[arg(short, long)]
    playlists: bool,

    /// How many there are at most
    #[arg(short = 'n', long, value_name = "NUMBER", default_value_t = 10,
          value_parser = clap::value_parser!(u8).range(1..=100))]
    limit: u8,

    /// Give everything as JSON
    #[arg(long)]
    json: bool,
}

/// Something that was found.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Hit {
    pub title: String,
    /// Whose it is
    pub by: Option<String>,
    /// What else YouTube Music says of an album or a playlist, such as of which year it is
    details: Option<String>,
    seconds: Option<u64>,
    live: bool,
    /// How many videos a playlist has
    videos: Option<u64>,
    pub link: String,
}

impl Hit {
    /// What is shown beside the title.
    fn about(&self) -> &str {
        let about = self.details.as_deref().or(self.by.as_deref());
        about.unwrap_or_default()
    }

    /// How much of it there is.
    fn size(&self) -> String {
        match (self.seconds, self.videos) {
            _ if self.live => "live".into(),
            (Some(seconds), _) => length(seconds),
            (_, Some(videos)) => format!("{videos} videos"),
            _ => String::new(),
        }
    }
}

/// `seconds` as a clock shows them, such as "1:02:03".
pub fn length(seconds: u64) -> String {
    let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    match hours {
        0 => format!("{minutes}:{seconds:02}"),
        _ => format!("{hours}:{minutes:02}:{seconds:02}"),
    }
}

impl Search {
    /// Up to as many as are wanted of what is found.
    fn find(&self, online: &Online) -> Result<Vec<Hit>> {
        let words = self.words.join(" ");
        let kind = match (self.albums, self.music, self.playlists) {
            (true, ..) => Some(music::Search::Albums),
            (_, true, true) => Some(music::Search::Playlists),
            (_, true, false) => Some(music::Search::Songs),
            _ => None,
        };
        let limit = self.limit.into();
        if let Some(kind) = kind {
            let part = |after: Option<&str>| match after {
                None => online.music.search_for(&words, kind),
                Some(after) => online.music.search_after(after, kind),
            };
            return some(limit, part, of_music);
        }
        let kind = match self.playlists {
            true => youtube::Search::Playlists,
            false => youtube::Search::Videos,
        };
        let part = |after: Option<&str>| match after {
            None => online.youtube.search(&words, kind),
            Some(after) => online.youtube.search_after(after, kind),
        };
        let part = |after: Option<&str>| Ok(part(after)?.list);
        some(limit, part, of_youtube)
    }
}

/// The first `limit` of a list that comes a part at a time, each once.
fn some<T>(
    limit: usize,
    part: impl Fn(Option<&str>) -> Result<Page<T>>,
    hit: impl Fn(T) -> Option<Hit>,
) -> Result<Vec<Hit>> {
    let (mut hits, mut seen) = (Vec::new(), HashSet::new());
    let mut next: Option<String> = None;
    loop {
        if is_stopped() {
            return Err(Error::Stopped);
        }
        let page = part(next.as_deref())?;
        let is_over = page.items.is_empty() || page.next.is_none();
        let new = page.items.into_iter().filter_map(&hit);
        hits.extend(new.filter(|hit| seen.insert(hit.link.clone())));
        if is_over || hits.len() >= limit {
            hits.truncate(limit);
            return Ok(hits);
        }
        next = page.next;
    }
}

fn of_youtube(item: youtube::Item) -> Option<Hit> {
    match item {
        youtube::Item::Video(video) => Some(Hit {
            title: video.title,
            by: video.channel,
            details: None,
            seconds: video.seconds,
            live: video.live,
            videos: None,
            link: format!("https://www.youtube.com/watch?v={}", video.id),
        }),
        // A mix has no end.
        youtube::Item::Playlist(list) if !list.mix => Some(Hit {
            title: list.title,
            by: list.channel,
            details: None,
            seconds: None,
            live: false,
            videos: list.videos,
            link: format!("https://www.youtube.com/playlist?list={}", list.id),
        }),
        _ => None,
    }
}

fn of_music(item: music::Item) -> Option<Hit> {
    match item {
        music::Item::Song(song) => Some(Hit {
            by: by(&song.artists),
            details: None,
            title: song.title,
            seconds: song.seconds,
            live: false,
            videos: None,
            link: format!("https://music.youtube.com/watch?v={}", song.id),
        }),
        music::Item::Collection(list) => Some(Hit {
            by: by(&list.artists),
            title: list.title,
            details: list.details,
            seconds: None,
            live: false,
            videos: None,
            link: format!("https://music.youtube.com/playlist?list={}", list.id),
        }),
        _ => None,
    }
}

/// The names of `artists`, if there are any.
fn by(artists: &[music::Link]) -> Option<String> {
    Some(names(artists)).filter(|names| !names.is_empty())
}

/// The hits of `search`, while whoever waits for them sees that.
fn look(search: &Search) -> std::result::Result<Vec<Hit>, Trouble> {
    let looking = waiting(format!("Looking for {}", search.words.join(" ")));
    let found = search.find(&Online::new());
    looking.finish_and_clear();
    found.map_err(|error| match error {
        Error::Stopped => Trouble::Stopped,
        error => Trouble::Failed(format!("couldn't search: {error}")),
    })
}

/// The first song that YouTube Music finds for `name`, or the first `video` that YouTube does.
pub fn first(name: String, video: bool) -> std::result::Result<Hit, Trouble> {
    let search = Search {
        words: vec![name],
        music: !video,
        albums: false,
        playlists: false,
        limit: 1,
        json: false,
    };
    let hits = look(&search)?;
    if is_stopped() {
        // While the answer was on its way.
        return Err(Trouble::Stopped);
    }
    let first = hits.into_iter().next();
    first.ok_or_else(|| Trouble::Failed("nothing was found".into()))
}

pub fn run(search: &Search) -> std::result::Result<(), Trouble> {
    let hits = look(search)?;
    if search.json {
        give(json(&hits));
        return Ok(());
    }
    if hits.is_empty() {
        eprintln!("Nothing was found");
        return Ok(());
    }
    if !std::io::stdout().is_terminal() {
        for hit in &hits {
            let parts = [&hit.link, &hit.title, hit.about(), &hit.size()].map(plain);
            give(parts.join("\t"));
        }
        return Ok(());
    }
    let rows = hits.iter().enumerate().map(|(index, hit)| {
        [
            &format!("{:>2}", index + 1),
            &hit.title,
            hit.about(),
            &hit.size(),
        ]
        .map(plain)
    });
    for row in columns(&rows.collect::<Vec<_>>(), 1) {
        give(row);
    }
    if !is_attended() {
        return Ok(());
    }
    let links = loop {
        let line = ask("Download which? Such as 1 or 2 4-6, or Enter for none:")?;
        match numbers(&line, hits.len()) {
            Ok(numbers) => break numbers.into_iter().map(|number| &hits[number - 1].link),
            Err(what) => eprintln!("There is no {what}."),
        }
    };
    let links = links.filter_map(|link| Link::read(link).ok());
    let links: Vec<_> = links.collect();
    match links.is_empty() {
        true => Ok(()),
        false => download::run(&links, false, &How::default()),
    }
}

/// The numbers from 1 to `last` that `line` names, one by one or as from-to, or what isn't among them.
fn numbers(line: &str, last: usize) -> std::result::Result<Vec<usize>, &str> {
    let mut all = Vec::new();
    let words = line.split([' ', ',']).filter(|word| !word.is_empty());
    for word in words {
        let (from, to) = word.split_once('-').unwrap_or((word, word));
        let number = |text: &str| {
            text.parse()
                .ok()
                .filter(|number| (1..=last).contains(number))
        };
        match (number(from), number(to)) {
            (Some(from), Some(to)) if from <= to => all.extend(from..=to),
            _ => return Err(word),
        }
    }
    Ok(all)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hit(link: &str) -> Hit {
        Hit {
            title: link.into(),
            by: None,
            details: None,
            seconds: None,
            live: false,
            videos: None,
            link: link.into(),
        }
    }

    #[test]
    fn as_many_are_found_as_are_wanted() {
        let part = |after: Option<&str>| {
            let (items, next) = match after {
                None => (vec!["a", "b"], Some("2")),
                // Pages overlap.
                Some("2") => (vec!["b", "c", "d"], Some("3")),
                Some(_) => (vec!["e"], None),
            };
            let next = next.map(str::to_owned);
            Ok(Page { items, next })
        };
        let found = |limit| {
            let hits = some(limit, part, |item| Some(hit(item))).unwrap();
            hits.into_iter().map(|hit| hit.link).collect::<String>()
        };
        assert_eq!([1, 3, 9].map(found), ["a", "abc", "abcde"]);
    }

    #[test]
    fn some_are_picked_by_their_numbers() {
        assert_eq!(numbers("1", 9), Ok(vec![1]));
        assert_eq!(numbers("2 4-6,9", 9), Ok(vec![2, 4, 5, 6, 9]));
        assert_eq!(numbers("", 9), Ok(vec![]));
        for (line, wrong) in [("0", "0"), ("1 10", "10"), ("6-4", "6-4"), ("1 all", "all")] {
            assert_eq!(numbers(line, 9), Err(wrong));
        }
    }

    #[test]
    fn how_much_there_is_is_said() {
        assert_eq!([59, 60, 3723].map(length), ["0:59", "1:00", "1:02:03"]);
        let stream = Hit {
            live: true,
            ..hit("a")
        };
        assert_eq!(stream.size(), "live");
    }
}
