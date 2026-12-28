//! The lists the pages show, which come a part at a time. A page asks for its list by drawing it.

use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    rc::Rc,
    time::{Duration, Instant},
};

use gpui_kit::{prelude::*, *};
use some_core::{Result, youtube::Search};

use crate::{
    app::{Page, SomeApp},
    language::texts,
    media::{Items, Media},
    source::{About, Between, Of, Part, Query, Shelf},
};

/// How many lists are kept to show them at once when their page comes back.
const KEPT: usize = 40;
/// How long a list is shown again as it was, before a page that comes back asks for a new one.
const FRESH: Duration = Duration::from_secs(30 * 60);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum State {
    Loading,
    Failed,
    Ready,
}

/// How many Shorts a search has to find at once for them to stand in a shelf of their own. Fewer would
/// leave it empty.
const SHELF: usize = 5;

/// A list as far as it is there.
#[derive(Clone)]
pub struct Feed {
    /// What the list is of, for a page that says something about it.
    pub about: Option<Rc<About>>,
    pub items: Items,
    pub shelves: Rc<Vec<Shelf>>,
    /// The shelves that stand between the `items`, in their order.
    pub between: Rc<Vec<Between>>,
    /// How it is with the part asked for last.
    pub state: State,
    /// Whether more follows what is there.
    pub more: bool,
}

struct Entry {
    about: Option<Rc<About>>,
    items: Items,
    shelves: Rc<Vec<Shelf>>,
    between: Rc<Vec<Between>>,
    state: State,
    next: Option<String>,
    asked: Instant,
    /// The frame it was drawn in last.
    drawn: u64,
    /// Gone with the entry, which cancels what it waits for.
    task: Option<Task<()>>,
}

impl Default for Entry {
    fn default() -> Self {
        Self {
            about: None,
            items: Items::default(),
            shelves: Rc::default(),
            between: Rc::default(),
            state: State::Loading,
            next: None,
            asked: Instant::now(),
            drawn: 0,
            task: None,
        }
    }
}

impl Entry {
    /// Takes the Shorts out of `new`, which comes after what is there, if they fill a shelf. There is only
    /// one, which the later ones go to. What was there before it stays as it is, for nothing should move
    /// that somebody is looking at.
    fn shelve(&mut self, new: &mut Vec<Media>, between: &mut Vec<Between<Vec<Media>>>) {
        let is_short = |media: &Media| media.video().is_some_and(|video| video.short);
        let count = new.iter().filter(|media| is_short(media)).count();
        let is_there = self.between.iter().any(|shelf| shelf.of == Of::Shorts);
        if !is_there && count < SHELF {
            return;
        }
        let at = new.iter().take_while(|media| !is_short(media)).count();
        let items = take_out(new, between, is_short);
        if is_there {
            let shelves = Rc::make_mut(&mut self.between).iter_mut();
            for shelf in shelves.filter(|shelf| shelf.of == Of::Shorts) {
                Items::make_mut(&mut shelf.items).extend(items.iter().cloned());
            }
        } else {
            let of = Of::Shorts;
            between.push(Between { at, of, items });
        }
    }
}

/// Takes those that are `unwanted` out of `items`, and moves up what is `between` them.
fn take_out(
    items: &mut Vec<Media>,
    between: &mut [Between<Vec<Media>>],
    mut unwanted: impl FnMut(&Media) -> bool,
) -> Vec<Media> {
    let all = std::mem::take(items);
    let count = all.len();
    let mut taken = Vec::new();
    // How many of the items before each place stay.
    let mut places = Vec::with_capacity(count + 1);
    for media in all {
        places.push(items.len());
        if unwanted(&media) {
            taken.push(media);
        } else {
            items.push(media);
        }
    }
    places.push(items.len());
    for shelf in between {
        shelf.at = places[shelf.at.min(count)];
    }
    taken
}

#[derive(Default)]
pub struct Feeds {
    entries: RefCell<HashMap<Query, Entry>>,
    /// Counts the frames.
    frame: u64,
}

impl Feeds {
    /// The list for `query`, which is asked for after this frame unless it is there.
    pub fn get(&self, query: &Query) -> Feed {
        let mut entries = self.entries.borrow_mut();
        if let Some(entry) = entries.get(query) {
            let back = entry.drawn + 1 < self.frame;
            let old = entry.state == State::Failed || entry.asked.elapsed() > FRESH;
            if back && old && entry.task.is_none() {
                entries.remove(query);
            }
        }
        let entry = entries.entry(query.clone()).or_default();
        entry.drawn = self.frame;
        Feed {
            about: entry.about.clone(),
            items: entry.items.clone(),
            shelves: entry.shelves.clone(),
            between: entry.between.clone(),
            state: entry.state,
            more: entry.next.is_some(),
        }
    }

    /// The list for `query` as far as it is there, to go on from there without asking again.
    pub fn known(&self, query: &Query) -> Option<Part> {
        let entries = self.entries.borrow();
        let entry = entries.get(query).filter(|entry| !entry.items.is_empty())?;
        Some(Part {
            items: entry.items.to_vec(),
            next: entry.next.clone(),
            ..Part::default()
        })
    }

    /// Puts `answer` at the end of the list for `query`.
    fn receive(&mut self, query: &Query, answer: Result<Part>) {
        let Some(entry) = self.entries.get_mut().get_mut(query) else {
            return;
        };
        entry.task = None;
        let part = match answer {
            Ok(part) => part,
            Err(error) => {
                log::warn!("couldn't get {}: {error}", query.name());
                entry.state = State::Failed;
                return;
            }
        };
        if let Some(about) = part.about {
            entry.about = Some(Rc::new(about));
        }
        let about = entry.about.clone();
        // Parts can overlap.
        let shorts = entry.between.iter().filter(|shelf| shelf.of == Of::Shorts);
        let shelved = shorts.flat_map(|shorts| shorts.items.iter());
        let mut known: HashSet<String> = entry
            .items
            .iter()
            .chain(shelved)
            .map(|item| item.id().to_owned())
            .collect();
        let (mut new, mut between) = (part.items, part.between);
        take_out(&mut new, &mut between, |item| {
            !known.insert(item.id().to_owned())
        });
        if let Some(about) = &about {
            new.iter_mut().for_each(|item| about.complete(item));
        }
        let is_new = !new.is_empty();
        if matches!(query, Query::Videos(_, Search::All)) {
            entry.shelve(&mut new, &mut between);
        }
        between.sort_by_key(|shelf| shelf.at);
        let before = entry.items.len();
        Rc::make_mut(&mut entry.between).extend(between.into_iter().map(|shelf| Between {
            at: before + shelf.at,
            of: shelf.of,
            items: Items::new(shelf.items),
        }));
        let shelf = |shelf: Shelf<_>| Shelf {
            title: shelf.title,
            items: Items::new(shelf.items),
            whole: shelf.whole,
        };
        Rc::make_mut(&mut entry.shelves).extend(part.shelves.into_iter().map(shelf));
        Items::make_mut(&mut entry.items).extend(new);
        // A part with nothing new would be asked for again and again.
        entry.next = part.next.filter(|_| is_new);
        entry.state = State::Ready;
    }
}

impl Feeds {
    /// Whether `items` are a list of which more can be asked for.
    pub fn has_more_than(&self, items: &Items) -> bool {
        let entries = self.entries.borrow();
        let mut entries = entries.values();
        entries.any(|entry| Rc::ptr_eq(&entry.items, items) && entry.next.is_some())
    }

    /// Whether a list is being asked for again.
    fn is_renewing(&self) -> bool {
        let entries = self.entries.borrow();
        let renewing = |entry: &Entry| entry.state != State::Loading && entry.task.is_some();
        entries.values().any(renewing)
    }

    /// Puts `answer`, the start of the list for `query`, in the place of what is there, and says
    /// whether it came.
    fn renew(&mut self, query: &Query, answer: Result<Part>) -> bool {
        let Some(entry) = self.entries.get_mut().get_mut(query) else {
            return true;
        };
        if let Err(error) = answer {
            log::warn!("couldn't refresh {}: {error}", query.name());
            entry.task = None;
            return false;
        }
        *entry = Entry {
            drawn: entry.drawn,
            ..Entry::default()
        };
        self.receive(query, answer);
        true
    }
}

/// Runs `work`, which waits for the network or the disk, away from the window's thread.
pub async fn away<T: Send + 'static>(
    cx: &AsyncApp,
    work: impl FnOnce() -> T + Send + 'static,
) -> T {
    if cfg!(test) {
        // Where a test waits for it.
        return cx.background_spawn(async move { work() }).await;
    }
    blocking::unblock(work).await
}

impl SomeApp {
    /// Asks for the lists that were drawn and aren't there yet. Called once in every frame.
    pub fn load_feeds(&mut self, cx: &mut Context<Self>) {
        self.feeds.frame += 1;
        let entries = self.feeds.entries.get_mut();
        if entries.len() > KEPT {
            let mut drawn: Vec<u64> = entries.values().map(|entry| entry.drawn).collect();
            drawn.sort();
            let limit = drawn[drawn.len() - KEPT];
            entries.retain(|_, entry| entry.drawn >= limit);
        }
        let new: Vec<Query> = entries
            .iter()
            .filter(|(_, entry)| entry.state == State::Loading && entry.task.is_none())
            .map(|(query, _)| query.clone())
            .collect();
        for query in new {
            self.load(query, cx);
        }
    }

    /// Asks for the part of the list for `query` that follows what is there.
    fn load(&mut self, query: Query, cx: &mut Context<Self>) {
        let Some(entry) = self.feeds.entries.get_mut().get_mut(&query) else {
            return;
        };
        entry.state = State::Loading;
        entry.asked = Instant::now();
        let after = entry.next.clone();
        let source = self.services.source.clone();
        entry.task = Some(cx.spawn(async move |app, cx| {
            let asked = query.clone();
            let answer = away(cx, move || {
                let kept = after.is_none().then(|| source.kept(&asked)).flatten();
                match kept {
                    Some((part, is_old)) => (Ok(part), is_old),
                    None => (source.part(&asked, after.as_deref()), false),
                }
            });
            let (answer, is_old) = answer.await;
            let _ = app.update(cx, |app, cx| {
                app.change_feed(&query, |feeds| feeds.receive(&query, answer));
                if is_old {
                    app.renew(query, cx);
                }
                cx.notify();
            });
        }));
    }

    /// Changes the list for `query` with `change`, and what is selected in it along with it.
    fn change_feed<T>(&mut self, query: &Query, change: impl FnOnce(&mut Feeds) -> T) -> T {
        let list = |feeds: &Feeds| Some(feeds.entries.borrow().get(query)?.items.clone());
        let before = self.selection.as_ref().and_then(|_| list(&self.feeds));
        let done = change(&mut self.feeds);
        if let (Some(selection), Some(before)) = (&mut self.selection, before)
            && Rc::ptr_eq(&before, selection.items())
        {
            selection.follow(list(&self.feeds).unwrap_or_default());
            self.selection.take_if(|selection| selection.is_empty());
        }
        done
    }

    /// Asks for more of a list as its end comes into view.
    pub fn load_more(&mut self, query: &Query, cx: &mut Context<Self>) {
        let entry = self.feeds.entries.get_mut().get(query);
        let more = |entry: &Entry| entry.state == State::Ready && entry.next.is_some();
        if entry.is_some_and(|entry| more(entry) && entry.task.is_none()) {
            self.load(query.clone(), cx);
            cx.notify();
        }
    }

    /// Asks again for what didn't come.
    pub fn retry(&mut self, query: &Query, cx: &mut Context<Self>) {
        let entry = self.feeds.entries.get_mut().get(query);
        if entry.is_some_and(|entry| entry.state == State::Failed) {
            self.load(query.clone(), cx);
        }
    }
}

/// How long it shows that a page is refreshed, at least. The answer can be there at once.
const REFRESH: Duration = Duration::from_millis(800);
const LOOK_AGAIN: Duration = Duration::from_millis(100);

/// What a page shows that can be asked for again.
#[derive(Default, PartialEq)]
struct Shown {
    lists: Vec<Query>,
    subscriptions: bool,
    device: bool,
    screens: bool,
    nearby: bool,
}

impl SomeApp {
    fn refreshable(&self) -> Shown {
        if self.player_open {
            return Shown::default();
        }
        let entries = self.feeds.entries.borrow();
        let lists = entries.iter().filter(|(_, entry)| {
            // It was drawn before the frame was counted.
            entry.drawn + 1 >= self.feeds.frame
                && entry.state != State::Loading
                && entry.task.is_none()
        });
        Shown {
            lists: lists.map(|(query, _)| query.clone()).collect(),
            subscriptions: self.subscriptions.is_shown() || self.pages == [Page::Subscriptions],
            device: self.shows_device(),
            screens: self.shows_recorder(),
            nearby: self.can_refresh_devices(),
        }
    }

    /// Whether the page shows something that [`Self::refresh`] would ask for again now.
    pub fn can_refresh(&self) -> bool {
        self.refreshing.is_none() && self.refreshable() != Shown::default()
    }

    /// Asks again for what the page shows, which stays until the answer is there.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        let shown = self.refreshable();
        if shown == Shown::default() {
            return;
        }
        if shown.nearby {
            // They say themselves for how long.
            return self.refresh_devices(cx);
        }
        if shown.screens {
            self.list_recordings(cx);
            return self.look_at_screens(cx);
        }
        if shown.device {
            self.look_through_device(cx);
        }
        if shown.subscriptions && !self.is_updating() {
            self.update_subscriptions(cx);
        }
        for query in shown.lists {
            // Nothing of it has to stay if none of it came.
            if self.feeds.get(&query).items.is_empty() {
                self.retry(&query, cx);
            }
            self.renew(query, cx);
        }
        self.refreshing = Some(cx.spawn(async move |app, cx| {
            let mut time = REFRESH;
            loop {
                cx.background_executor().timer(time).await;
                let busy = app.update(cx, |app, cx| {
                    if app.feeds.is_renewing() || app.is_updating() || app.device.is_looking() {
                        return true;
                    }
                    app.refreshing = None;
                    cx.notify();
                    false
                });
                if !busy.unwrap_or(false) {
                    return;
                }
                time = LOOK_AGAIN;
            }
        }));
        cx.notify();
    }

    fn renew(&mut self, query: Query, cx: &mut Context<Self>) {
        let entry = self.feeds.entries.get_mut().get_mut(&query);
        // The start of one that loads is on its way.
        let Some(entry) = entry.filter(|entry| entry.state != State::Loading) else {
            return;
        };
        let source = self.services.source.clone();
        entry.task = Some(cx.spawn(async move |app, cx| {
            let asked = query.clone();
            let answer = away(cx, move || source.part(&asked, None)).await;
            let _ = app.update(cx, |app, cx| {
                if !app.change_feed(&query, |feeds| feeds.renew(&query, answer)) {
                    app.say(texts::home_refresh_failed(), cx);
                }
                cx.notify();
            });
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sample;
    use core::prelude::v1::test;
    use some_core::Error;

    fn part(videos: std::ops::Range<usize>, next: Option<&str>) -> Result<Part> {
        Ok(Part {
            items: videos
                .map(|index| Media::Video(sample::a_video(index)))
                .collect(),
            next: next.map(str::to_owned),
            ..Part::default()
        })
    }

    #[test]
    fn parts_follow_each_other_without_repeating() {
        let query = Query::Videos("words".into(), Search::All);
        let mut feeds = Feeds::default();
        let feed = feeds.get(&query);
        assert_eq!((feed.items.len(), feed.state), (0, State::Loading));
        feeds.receive(&query, part(0..3, Some("a")));
        feeds.receive(&query, part(2..5, Some("b")));
        let feed = feeds.get(&query);
        assert_eq!(
            (feed.items.len(), feed.state, feed.more),
            (5, State::Ready, true)
        );

        // What is there stays when the next part doesn't come.
        feeds.receive(&query, Err(Error::Status(500)));
        let feed = feeds.get(&query);
        assert_eq!(
            (feed.items.len(), feed.state, feed.more),
            (5, State::Failed, true)
        );

        // A part that brings nothing new is the last.
        feeds.receive(&query, part(1..4, Some("c")));
        assert!(!feeds.get(&query).more);
    }

    #[test]
    fn many_shorts_go_to_one_shelf() {
        // The numbers of its videos, those of Shorts with a minus.
        let found = |ids: &[i32]| {
            let video = |id: &i32| {
                Media::Video(some_core::youtube::Video {
                    id: id.to_string(),
                    short: *id < 0,
                    ..Default::default()
                })
            };
            Ok(Part {
                items: ids.iter().map(video).collect(),
                next: Some("more".into()),
                ..Part::default()
            })
        };
        let ids = |items: &Items| -> Vec<i32> {
            let ids = items.iter().map(|item| item.id().parse().unwrap());
            ids.collect()
        };
        let all = Query::Videos("words".into(), Search::All);
        let mut feeds = Feeds::default();
        feeds.get(&all);
        // Four aren't enough, and stay where they are for good.
        feeds.receive(&all, found(&[1, -1, -2, 2, -3, -4]));
        assert!(feeds.get(&all).between.is_empty());
        feeds.receive(&all, found(&[3, -5, 4, -6, -7, -8, 5, -9]));
        // The next ones join them, each once.
        feeds.receive(&all, found(&[-9, -10, 6]));
        let feed = feeds.get(&all);
        assert_eq!(ids(&feed.items), [1, -1, -2, 2, -3, -4, 3, 4, 5, 6]);
        let [shorts] = &feed.between[..] else {
            panic!("not one shelf")
        };
        assert_eq!(shorts.at, 7);
        assert_eq!(ids(&shorts.items), [-5, -6, -7, -8, -9, -10]);
        // Nothing but Shorts isn't the end.
        feeds.receive(&all, found(&[-11]));
        assert!(feeds.get(&all).more);

        // Where only they were asked for, they are the list.
        let only = Query::Videos("words".into(), Search::Shorts);
        feeds.get(&only);
        feeds.receive(&only, found(&[-1, -2, -3, -4, -5]));
        let feed = feeds.get(&only);
        assert_eq!((feed.items.len(), feed.between.len()), (5, 0));
    }

    #[test]
    fn a_shelf_stays_where_it_was_between_the_others() {
        let video = |id: usize, short| {
            Media::Video(some_core::youtube::Video {
                id: id.to_string(),
                short,
                ..Default::default()
            })
        };
        let shelf = |at, name: &str| Between {
            at,
            of: Of::Newest(name.into()),
            items: vec![video(100, false)],
        };
        let query = Query::Videos("words".into(), Search::All);
        let mut feeds = Feeds::default();
        feeds.get(&query);
        feeds.receive(&query, part(0..2, Some("a")));
        // Five Shorts and a video that is there already are before the second shelf.
        let mut items = part(1..3, None).unwrap().items;
        items.extend((0..5).map(|id| video(id, true)));
        items.push(video(9, false));
        feeds.receive(
            &query,
            Ok(Part {
                between: vec![shelf(1, "one"), shelf(7, "two"), shelf(8, "three")],
                items,
                ..Part::default()
            }),
        );
        let feed = feeds.get(&query);
        assert_eq!(feed.items.len(), 4);
        let shelves = feed.between.iter();
        let shelves: Vec<_> = shelves.map(|shelf| (shelf.at, shelf.of.clone())).collect();
        let newest = |name: &str| Of::Newest(name.into());
        assert_eq!(
            shelves,
            [
                (2, newest("one")),
                (3, newest("two")),
                (3, Of::Shorts),
                (4, newest("three")),
            ]
        );
    }

    #[test]
    fn a_refreshed_list_stays_until_the_new_one_is_there() {
        let query = Query::Videos("words".into(), Search::All);
        let mut feeds = Feeds::default();
        feeds.get(&query);
        feeds.receive(&query, part(0..5, Some("a")));
        assert!(!feeds.renew(&query, Err(Error::Status(500))));
        assert_eq!(feeds.get(&query).items.len(), 5);
        assert!(feeds.renew(&query, part(4..7, None)));
        let feed = feeds.get(&query);
        assert_eq!((feed.items.len(), feed.more), (3, false));
        assert_eq!(feed.items[0].id(), "video-4");
    }

    #[test]
    fn a_page_that_comes_back_tries_again() {
        let query = Query::Videos("words".into(), Search::All);
        let mut feeds = Feeds::default();
        feeds.get(&query);
        feeds.receive(&query, Err(Error::Status(500)));
        feeds.frame += 1;
        assert_eq!(
            feeds.get(&query).state,
            State::Failed,
            "not while it is shown"
        );
        feeds.frame += 5;
        assert_eq!(feeds.get(&query).state, State::Loading);
    }
}
