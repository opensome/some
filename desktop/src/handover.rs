//! An experiment: the small window for music is a program of its own, which `SOME_WIDGET` names. The app gives it the
//! song and where it is in it, stays until it is seen and heard, and closes. With `SOME_WIDGET_WAITS` the widget is
//! started as soon as a song plays in the large window, and waits unseen. See `experiments/mini-player`.

use std::{
    cell::RefCell,
    io::Write,
    path::PathBuf,
    process::{Child, Command, Stdio},
    sync::{
        LazyLock,
        atomic::{AtomicU32, Ordering},
    },
    time::Instant,
};

use gpui_kit::{AppContext, Context, Window};
use windows::{
    Win32::{
        Foundation::{CloseHandle, HANDLE, HWND, WAIT_OBJECT_0},
        System::Threading::{CreateEventW, WaitForSingleObject},
        UI::WindowsAndMessaging::AllowSetForegroundWindow,
    },
    core::HSTRING,
};

use crate::{app::SomeApp, frame, system};

static WIDGET: LazyLock<Option<PathBuf>> =
    LazyLock::new(|| std::env::var_os("SOME_WIDGET").map(PathBuf::from));
static WAITS: LazyLock<bool> = LazyLock::new(|| std::env::var_os("SOME_WIDGET_WAITS").is_some());

/// How long the widget has to come, in milliseconds.
const COMES_IN: u32 = 5000;

thread_local! {
    /// The one that waits
    static WAITING: RefCell<Option<Widget>> = const { RefCell::new(None) };
}

/// An event that the widget raises.
struct Raised(isize);

impl Raised {
    fn new(name: &str) -> std::io::Result<Self> {
        // SAFETY: the name ends with a zero.
        let event = unsafe { CreateEventW(None, true, false, &HSTRING::from(name)) }?;
        Ok(Self(event.0 as isize))
    }

    fn wait(&self) -> bool {
        // SAFETY: the event is open.
        unsafe { WaitForSingleObject(HANDLE(self.0 as _), COMES_IN) == WAIT_OBJECT_0 }
    }
}

impl Drop for Raised {
    fn drop(&mut self) {
        // SAFETY: it is open, and nobody has it any more.
        _ = unsafe { CloseHandle(HANDLE(self.0 as _)) };
    }
}

/// A widget that isn't seen yet. It ends by itself once its input is closed.
struct Widget {
    songs: Vec<PathBuf>,
    child: Child,
    shown: Raised,
    heard: Raised,
}

impl Widget {
    fn start(songs: Vec<PathBuf>) -> std::io::Result<Self> {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let count = COUNT.fetch_add(1, Ordering::Relaxed);
        let events = format!("some-handover-{}-{count}", std::process::id());
        let shown = Raised::new(&format!("{events}-shown"))?;
        let heard = Raised::new(&format!("{events}-heard"))?;
        let child = Command::new(
            WIDGET
                .as_deref()
                .expect("it is only started if there is one"),
        )
        .arg("--app")
        .arg(std::env::current_exe()?)
        .args(["--after", &events])
        .args(&songs)
        .stdin(Stdio::piped())
        .spawn()?;
        Ok(Self {
            songs,
            child,
            shown,
            heard,
        })
    }
}

/// The files that play from here on, if they are ones the widget can play.
fn songs(app: &SomeApp) -> Vec<PathBuf> {
    let queue = &app.deck.queue;
    (queue.at()..queue.len())
        .map_while(|place| Some(queue.get(place)?.media.song()?.file.as_ref()?.path.clone()))
        .collect()
}

/// Has the widget wait for what plays now, in place of what played before.
pub fn prepare(app: &SomeApp) {
    if !*WAITS || WIDGET.is_none() || !app.playing || app.deck.player.is_none() {
        return;
    }
    let songs = songs(app);
    WAITING.with_borrow_mut(|waiting| {
        if songs.is_empty() || waiting.as_ref().is_some_and(|it| it.songs == songs) {
            return;
        }
        *waiting = Widget::start(songs)
            .inspect_err(|error| log::warn!("couldn't start the widget: {error}"))
            .ok();
    });
}

/// Has the widget take over, if there is one and it can play the song. Says whether it does.
pub fn to_widget(app: &mut SomeApp, window: &Window, cx: &mut Context<SomeApp>) -> bool {
    if WIDGET.is_none() || !app.playing {
        return false;
    }
    let songs = songs(app);
    let (Some(reins), Some(handle)) = (
        app.deck.player.as_ref().map(|player| player.reins()),
        system::handle(window),
    ) else {
        return false;
    };
    if songs.is_empty() {
        return false;
    }
    let begun = Instant::now();
    let waiting = WAITING.take().filter(|it| it.songs == songs);
    let waited = waiting.is_some();
    let handle = handle.0 as isize;
    let own = app.window;
    let passes = blocking::unblock(move || {
        let mut widget = match waiting {
            Some(widget) => widget,
            None => Widget::start(songs)
                .inspect_err(|error| log::warn!("couldn't start the widget: {error}"))
                .ok()?,
        };
        // SAFETY: it only takes the number.
        _ = unsafe { AllowSetForegroundWindow(widget.child.id()) };
        let started = begun.elapsed();
        let (second, tick) = reins.place()?;
        writeln!(widget.child.stdin.take()?, "take {second} {tick}").ok()?;
        let asked = begun.elapsed();
        if !widget.shown.wait() {
            return None;
        }
        // Without the time Windows takes to fade a window out
        frame::veil(HWND(handle as _), true);
        let seen = begun.elapsed();
        if !widget.heard.wait() {
            return None;
        }
        reins.stop();
        log::info!(
            "handed over: waited {waited}, started {started:?}, asked {asked:?}, seen {seen:?}, heard {:?}",
            begun.elapsed()
        );
        Some(())
    });
    cx.spawn(async move |_, cx| {
        if passes.await.is_some() {
            _ = cx.update_window(own, |_, window, _| window.remove_window());
        }
    })
    .detach();
    true
}
