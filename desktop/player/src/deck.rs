//! What plays, what comes after it, and mpv, which plays it. It sleeps until something happens.

use std::{
    collections::HashMap,
    ffi::c_void,
    mem,
    sync::mpsc::{Receiver, RecvTimeoutError, Sender},
    time::{Duration, Instant},
};

use some_core::{
    Error,
    music::{Song, Watch, names},
    youtube::YouTube,
};

use crate::{
    Message,
    mpv::{Event, Mpv, Value},
    note,
    online::{Answer, Online},
    shown::{Press, Shown},
    window::Handle,
};

/// How long the address of a song is used. YouTube takes it for six hours.
const ADDRESS_LASTS: Duration = Duration::from_secs(5 * 3600);
/// How few songs are left when more of the radio is asked for, as in the app.
const RADIO_LEFT: usize = 3;
/// How many songs that were played stay, to go back to.
const MOST_PLAYED: usize = 50;
/// How far into a song going back leads to its start instead.
const STARTS_OVER: f64 = 3.;
/// How long to wait before each time a song is tried again.
const TRIES: [u64; 3] = [1, 5, 20];
/// Nobody will go on with what was paused so long ago.
const FORGOTTEN: Duration = Duration::from_secs(60 * 60);

const LENGTH: u64 = 1;
const STARVED: u64 = 2;

unsafe extern "C" fn wake(sender: *mut c_void) {
    // SAFETY: it is the sender in `run`, which is dropped after mpv.
    _ = unsafe { &*sender.cast::<Sender<Message>>() }.send(Message::Sound);
}

struct Deck {
    mpv: Mpv,
    shown: Shown,
    online: Online,
    songs: Vec<Song>,
    at: usize,
    radio: Watch,
    /// What to ask for more of the radio with
    next: Option<String>,
    asking: bool,
    addresses: HashMap<String, (String, Instant)>,
    /// Whether the song waits for its address
    waiting: bool,
    /// Whether mpv has a song, and how many ends of others it still has to tell about
    open: bool,
    old_ends: u32,
    playing: bool,
    /// Whether mpv has nothing to play right now
    starved: bool,
    length: f64,
    /// Where it was, and when. It goes on from there while it plays.
    place: (f64, Instant),
    tries: usize,
    again: Option<Instant>,
    /// Where to go on in a song that broke off
    resume: Option<f64>,
}

/// Returns when nothing is left to play.
pub fn run(
    window: Handle,
    sender: Sender<Message>,
    messages: &Receiver<Message>,
) -> Result<(), String> {
    note!("starts");
    let volume = std::env::var("SOME_PLAYER_VOLUME").unwrap_or("100".into());
    let own = Box::new(sender.clone());
    // Tried out from outside, as "name=value;name=value".
    let tried = std::env::var("SOME_PLAYER_MPV").unwrap_or_default();
    let mut options = vec![
        ("idle", "yes"),
        ("ytdl", "no"),
        ("osd-level", "0"),
        ("load-scripts", "no"),
        ("audio-client-name", "Some"),
        ("vid", "no"),
        ("sid", "no"),
        ("audio-display", "no"),
        ("cache", "yes"),
        // Less than in the app, and one thread to decode with: together they save 4 MB.
        ("cache-secs", "20"),
        ("demuxer-max-bytes", "1MiB"),
        ("demuxer-max-back-bytes", "0"),
        ("ad-lavc-threads", "1"),
        (
            "demuxer-lavf-o",
            "protocol_whitelist=[file,http,https,tcp,tls,crypto,data],seg_max_retry=2",
        ),
        ("network-timeout", "20"),
        ("user-agent", YouTube::STREAM_AGENT),
        ("volume", &volume),
    ];
    options.extend(tried.split(';').filter_map(|option| option.split_once('=')));
    let mpv = Mpv::new(&options)?;
    note!("mpv is there");
    mpv.watch_number(LENGTH, c"duration")?;
    mpv.watch_flag(STARVED, c"paused-for-cache")?;
    // SAFETY: `own` is dropped after the deck, which has mpv.
    unsafe { mpv.on_events(wake, (&raw const *own).cast_mut().cast()) };
    let shown = Shown::new(window, sender.clone()).map_err(|error| error.to_string())?;
    note!("controls are there");
    let mut deck = Deck {
        mpv,
        shown,
        online: Online::new(sender),
        songs: Vec::new(),
        at: 0,
        radio: Watch::default(),
        next: None,
        asking: false,
        addresses: HashMap::new(),
        waiting: false,
        open: false,
        old_ends: 0,
        playing: true,
        starved: false,
        length: 0.,
        place: (0., Instant::now()),
        tries: 0,
        again: None,
        resume: None,
    };
    note!("ready");
    let mut paused = None;
    loop {
        let until = deck
            .again
            .or(paused.map(|since: Instant| since + FORGOTTEN));
        let message = match until {
            None => messages.recv().map_err(|_| RecvTimeoutError::Disconnected),
            Some(until) => messages.recv_timeout(until.saturating_duration_since(Instant::now())),
        };
        let goes_on = match message {
            Ok(Message::Quit) | Err(RecvTimeoutError::Disconnected) => false,
            Ok(message) => deck.take(message),
            Err(RecvTimeoutError::Timeout) if deck.again.take().is_some() => deck.open_song(),
            Err(RecvTimeoutError::Timeout) => false,
        };
        if !goes_on {
            break;
        }
        paused = (!deck.playing).then(|| paused.unwrap_or_else(Instant::now));
    }
    note!("ends");
    drop(deck);
    drop(own);
    Ok(())
}

impl Deck {
    /// Says whether there is anything left to play, as all that return a `bool` here.
    fn take(&mut self, message: Message) -> bool {
        match message {
            Message::Sound => {
                while let Some(event) = self.mpv.event() {
                    if !self.hear(event) {
                        return false;
                    }
                }
                true
            }
            Message::Play(song) => {
                self.online.start(song);
                self.asking = true;
                true
            }
            Message::Press(press) => self.press(press),
            Message::Songs(answer) => self.add(answer),
            Message::Address(id, address) => self.learn(id, address),
            Message::Quit => false,
        }
    }

    fn add(&mut self, answer: Answer) -> bool {
        self.asking = false;
        let songs = match answer.songs {
            Ok(songs) => songs,
            Err(_error) => {
                note!("songs: {_error}");
                // What plays goes on, but there may be nothing.
                self.next = answer.next.or(self.next.take());
                return !self.songs.is_empty();
            }
        };
        note!("songs: {} more", songs.len());
        (self.radio, self.next) = (answer.radio, answer.next);
        if answer.fresh {
            // Its radio is on the way.
            self.asking = true;
            self.songs = songs;
            self.playing = true;
            return self.go_to(0);
        }
        for song in songs {
            if !self.songs.iter().any(|known| known.id == song.id) {
                self.songs.push(song);
            }
        }
        let gone = self.at.saturating_sub(MOST_PLAYED);
        self.songs.drain(..gone);
        self.at -= gone;
        self.look_ahead();
        true
    }

    fn go_to(&mut self, at: usize) -> bool {
        self.at = at;
        self.tries = 0;
        self.resume = None;
        let Some(song) = self.songs.get(at) else {
            return false;
        };
        self.length = song.seconds.unwrap_or_default() as f64;
        self.place = (0., Instant::now());
        note!("song: {} by {}", song.title, names(&song.artists));
        _ = self.shown.song(song);
        self.open_song()
    }

    /// Plays the song, or finds out first where it is.
    fn open_song(&mut self) -> bool {
        self.again = None;
        let Some(song) = self.songs.get(self.at) else {
            return false;
        };
        let known = self
            .addresses
            .get(&song.id)
            .filter(|(_, since)| since.elapsed() < ADDRESS_LASTS);
        let Some((address, _)) = known else {
            self.waiting = true;
            self.online.address(song.id.clone());
            // What played before doesn't go on meanwhile.
            self.close();
            self.tell();
            return true;
        };
        let address = address.clone();
        self.waiting = false;
        self.old_ends += u32::from(mem::replace(&mut self.open, true));
        let start = format!("start={}", self.resume.unwrap_or_default());
        self.place = (self.resume.unwrap_or_default(), Instant::now());
        self.starved = true;
        if let Err(_error) = self
            .mpv
            .command(0, &["loadfile", &address, "replace", "-1", &start])
        {
            note!("{_error}");
            return false;
        }
        _ = self
            .mpv
            .set("pause", if self.playing { "no" } else { "yes" });
        self.tell();
        if !self.asking
            && self.songs.len() - self.at <= RADIO_LEFT + 1
            && let Some(next) = self.next.take()
        {
            self.asking = true;
            self.online.more(self.radio.clone(), next);
        }
        true
    }

    fn close(&mut self) {
        if mem::take(&mut self.open) {
            self.old_ends += 1;
            _ = self.mpv.command(0, &["stop"]);
        }
    }

    /// Finds out where the next song is, so that it starts at once.
    fn look_ahead(&self) {
        if let Some(song) = self.songs.get(self.at + 1)
            && !self.addresses.contains_key(&song.id)
        {
            self.online.address(song.id.clone());
        }
    }

    fn learn(&mut self, id: String, address: some_core::Result<String>) -> bool {
        let is_current = self.waiting && self.songs.get(self.at).is_some_and(|song| song.id == id);
        match address {
            Ok(address) => {
                note!("address of {id}");
                self.addresses
                    .retain(|_, (_, since)| since.elapsed() < ADDRESS_LASTS);
                self.addresses.insert(id, (address, Instant::now()));
                !is_current || self.open_song()
            }
            Err(_) if !is_current => true,
            Err(Error::Unavailable(_why)) => {
                note!("unavailable: {_why}");
                self.go_to(self.at + 1)
            }
            Err(_error) => {
                note!("address: {_error}");
                self.try_later()
            }
        }
    }

    fn try_later(&mut self) -> bool {
        if let Some(song) = self.songs.get(self.at) {
            self.addresses.remove(&song.id);
        }
        let Some(wait) = TRIES.get(self.tries) else {
            return false;
        };
        self.tries += 1;
        self.again = Some(Instant::now() + Duration::from_secs(*wait));
        true
    }

    fn hear(&mut self, event: Event) -> bool {
        match event {
            Event::Property(LENGTH, Value::Number(length)) if self.old_ends == 0 => {
                self.length = length;
                self.tell();
            }
            Event::Property(STARVED, Value::Flag(starved)) if starved != self.starved => {
                self.place = (self.at_second(), Instant::now());
                self.starved = starved;
                self.tell();
            }
            Event::Restarted if self.old_ends == 0 => {
                note!("plays");
                self.place.1 = Instant::now();
                self.starved = false;
                self.tell();
                self.look_ahead();
            }
            Event::Ended if self.old_ends > 0 => self.old_ends -= 1,
            Event::Ended => {
                self.open = false;
                return self.go_to(self.at + 1);
            }
            Event::Failed(_) if self.old_ends > 0 => self.old_ends -= 1,
            Event::Failed(_error) => {
                note!("failed: {_error}");
                self.open = false;
                self.resume = Some(self.at_second()).filter(|at| *at > 1.);
                return self.try_later();
            }
            Event::Warning {
                from: _from,
                text: _text,
            } => note!("mpv {_from}: {_text}"),
            _ => {}
        }
        true
    }

    fn at_second(&self) -> f64 {
        let (at, since) = self.place;
        let runs = self.playing && self.open && !self.starved;
        if runs {
            at + since.elapsed().as_secs_f64()
        } else {
            at
        }
    }

    fn press(&mut self, press: Press) -> bool {
        match press {
            Press::Play | Press::Pause => {
                self.place = (self.at_second(), Instant::now());
                self.playing = matches!(press, Press::Play);
                _ = self
                    .mpv
                    .set("pause", if self.playing { "no" } else { "yes" });
                self.tell();
            }
            Press::Next if self.at + 1 < self.songs.len() => return self.go_to(self.at + 1),
            Press::Previous if self.at > 0 && self.at_second() <= STARTS_OVER => {
                return self.go_to(self.at - 1);
            }
            Press::Previous => self.seek(0.),
            Press::To(second) => self.seek(second),
            Press::Next => {}
        }
        true
    }

    fn seek(&mut self, second: f64) {
        self.place = (second, Instant::now());
        if self.open {
            self.starved = true;
            _ = self
                .mpv
                .command(0, &["seek", &second.to_string(), "absolute"]);
        } else {
            self.resume = Some(second);
        }
        self.tell();
    }

    fn tell(&self) {
        _ = self
            .shown
            .state(self.playing, self.at_second(), self.length);
    }
}
