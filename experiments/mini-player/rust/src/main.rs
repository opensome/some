//! A song's cover over all other windows, with its buttons while the pointer is there: the small window of
//! Some as a program of its own, made of nothing but what Windows has.
//!
//!     some-mini [--app <some.exe>] [--no-controls] [--after <events>] <song>...
//!
//! `--app` is what its first button opens, and `--no-controls` leaves out Windows' media controls.
//! With `--after` it goes on with the song another program plays. It gets ready and waits, unseen, for a line on its
//! input: `take <second> <tick>`, where that program was at that second at that tick of Windows' clock. It raises the
//! event `<events>-shown` once it is seen, and `<events>-heard` once it is heard. It ends if no line comes.

#![windows_subsystem = "windows"]

mod controls;
mod paint;
mod place;
mod sound;

use std::{cell::RefCell, mem::size_of, path::PathBuf, process::Command, time::Instant};

use windows::{
    Win32::{
        Foundation::{COLORREF, HANDLE, HWND, LPARAM, LRESULT, RECT, WPARAM},
        Graphics::{
            Dwm::{DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DwmFlush, DwmSetWindowAttribute},
            Gdi::{
                BeginPaint, CreateSolidBrush, EndPaint, InvalidateRect, PAINTSTRUCT, UpdateWindow,
            },
        },
        System::{
            Com::{COINIT_APARTMENTTHREADED, CoFreeUnusedLibrariesEx, CoInitializeEx},
            LibraryLoader::GetModuleHandleW,
            Memory::{HeapOptimizeResources, HeapSetInformation},
            Threading::{EVENT_MODIFY_STATE, OpenEventW, SetEvent},
        },
        UI::{
            Controls::WM_MOUSELEAVE,
            HiDpi::GetDpiForWindow,
            Input::KeyboardAndMouse::{
                GetKeyState, ReleaseCapture, SetCapture, TME_LEAVE, TME_NONCLIENT, TRACKMOUSEEVENT,
                TRACKMOUSEEVENT_FLAGS, TrackMouseEvent, VIRTUAL_KEY, VK_CONTROL, VK_ESCAPE, VK_K,
                VK_LEFT, VK_RIGHT, VK_SPACE,
            },
            WindowsAndMessaging::*,
        },
    },
    core::{HSTRING, Result, w},
};

use controls::{Controls, PRESSED, Press};
use paint::{Button, Face, Look};
use sound::{ENDED, FAILED, OPENED, Order, Sound, Taken};

/// The timers: of the buttons as they come and go, of the ring, and of what is done once a song plays
const FADE: usize = 1;
const TICK: usize = 2;
const TIDY: usize = 3;
/// What it tells itself when it takes over: to show itself, and that it is seen
const COME: u32 = WM_APP + 20;
const SHOWN: u32 = WM_APP + 21;
/// The other program has it take over, at the second in `wparam` and the tick in `lparam`.
const CALLED: u32 = WM_APP + 22;
/// Going back within this many seconds leads to the song before.
const STARTS_OVER: f64 = 3.;
/// How far the arrows go, in seconds
const STEP: f64 = 10.;

struct App {
    window: HWND,
    sound: Sound,
    controls: Option<Controls>,
    songs: Vec<PathBuf>,
    at: usize,
    playing: bool,
    face: Option<Face>,
    /// How far the buttons are there
    shown: f32,
    /// When they were drawn last, while they come or go
    faded: Option<Instant>,
    hovered: bool,
    /// Whether the keyboard was used last
    keyed: bool,
    over: Option<Button>,
    pressed: Option<Button>,
    app: Option<PathBuf>,
    /// The other program, until this one took over from it
    waits: Option<Waits>,
    has_controls: bool,
}

/// What it waits for before it shows.
struct Waits {
    shown: isize,
    heard: isize,
    is_opened: bool,
    is_called: bool,
}

impl Waits {
    fn new(events: &str, window: HWND) -> Self {
        let window = window.0 as isize;
        std::thread::spawn(move || {
            let mut line = String::new();
            _ = std::io::stdin().read_line(&mut line);
            let mut words = line.split_whitespace().skip(1);
            let mut next = || words.next();
            let taken = next().and_then(|it| it.parse::<f64>().ok());
            let since = next().and_then(|it| it.parse::<i64>().ok());
            let (message, from, since) = match (taken, since) {
                (Some(from), Some(since)) => (CALLED, from.to_bits(), since),
                _ => (WM_CLOSE, 0, 0),
            };
            let window = Some(HWND(window as _));
            // SAFETY: a window that is gone only makes it fail.
            _ = unsafe {
                PostMessageW(
                    window,
                    message,
                    WPARAM(from as usize),
                    LPARAM(since as isize),
                )
            };
        });
        Self {
            shown: event(events, "shown"),
            heard: event(events, "heard"),
            is_opened: false,
            is_called: false,
        }
    }
}

/// The event the other program waits for
fn event(events: &str, what: &str) -> isize {
    let name = HSTRING::from(format!("{events}-{what}"));
    // SAFETY: the name ends with a zero.
    unsafe { OpenEventW(EVENT_MODIFY_STATE, false, &name) }.map_or(0, |event| event.0 as isize)
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

fn main() -> Result<()> {
    let (mut songs, mut app, mut has_controls) = (Vec::new(), None, true);
    let mut events = None;
    let mut given = std::env::args_os().skip(1);
    while let Some(it) = given.next() {
        match it.to_str() {
            Some("--app") => app = given.next().map(PathBuf::from),
            Some("--no-controls") => has_controls = false,
            Some("--after") => events = given.next().and_then(|it| it.into_string().ok()),
            _ => songs.extend(std::path::absolute(it).ok()),
        }
    }
    // SAFETY: the calls get what they ask for, and the class and its name stay.
    unsafe {
        _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        paint::load_fonts();
        let instance = GetModuleHandleW(None)?;
        let class = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(answer),
            hInstance: instance.into(),
            hIcon: LoadIconW(Some(instance.into()), windows::core::PCWSTR(1 as _))
                .unwrap_or_default(),
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            hbrBackground: CreateSolidBrush(COLORREF(0)),
            lpszClassName: w!("SomeMini"),
            ..Default::default()
        };
        RegisterClassExW(&class);
        let window = CreateWindowExW(
            WS_EX_TOPMOST,
            class.lpszClassName,
            w!("Some"),
            // The frame gives it the shadow and lets it be resized. None of it is seen.
            WS_POPUP | WS_THICKFRAME | WS_SYSMENU | WS_MINIMIZEBOX,
            0,
            0,
            1,
            1,
            None,
            None,
            Some(instance.into()),
            None,
        )?;
        let round = DWMWCP_ROUND;
        let size = size_of_val(&round) as u32;
        let what = DWMWA_WINDOW_CORNER_PREFERENCE;
        _ = DwmSetWindowAttribute(window, what, (&raw const round).cast(), size);
        let sound = Sound::new(window);
        if let Some(first) = songs.first() {
            sound.order(match events {
                Some(_) => Order::Ready(first.clone()),
                None => Order::Open(first.clone()),
            });
        }
        let waits = events.map(|events| Waits::new(&events, window));
        // They can wait until the window is there.
        let now = has_controls && waits.is_none();
        let controls = now.then(|| Controls::new(window).ok()).flatten();
        let is_waiting = waits.is_some();
        APP.set(Some(App {
            window,
            sound,
            controls,
            songs,
            at: 0,
            playing: true,
            face: None,
            shown: 0.,
            faded: None,
            hovered: false,
            keyed: false,
            over: None,
            pressed: None,
            app,
            waits,
            has_controls,
        }));
        let at = place::first(window);
        let (width, height) = (at.right - at.left, at.bottom - at.top);
        SetWindowPos(
            window,
            None,
            at.left,
            at.top,
            width,
            height,
            SWP_FRAMECHANGED | SWP_NOZORDER,
        )?;
        if !is_waiting {
            _ = ShowWindow(window, SW_SHOW);
            _ = SetForegroundWindow(window);
        }
        let mut message = MSG::default();
        while GetMessageW(&mut message, None, 0, 0).as_bool() {
            DispatchMessageW(&message);
        }
    }
    Ok(())
}

/// Does something with the app, unless it is at something already.
fn with<T>(act: impl FnOnce(&mut App) -> T) -> Option<T> {
    APP.with(|app| app.try_borrow_mut().ok()?.as_mut().map(act))
}

fn point(lparam: LPARAM) -> (i32, i32) {
    // Two numbers with a sign: a screen can be left of the first one, or above it.
    let (x, y) = (lparam.0 as i16, (lparam.0 >> 16) as i16);
    (x.into(), y.into())
}

unsafe extern "system" fn answer(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    // SAFETY: Windows calls it with what belongs to the message.
    unsafe {
        match message {
            // The window shows all over what would be its frame.
            WM_NCCALCSIZE if wparam.0 != 0 => return LRESULT(0),
            // Windows would draw the frame as it was before Vista.
            WM_NCACTIVATE => return DefWindowProcW(window, message, wparam, LPARAM(-1)),
            WM_ERASEBKGND => return LRESULT(1),
            WM_GETMINMAXINFO => {
                place::limit(window, &mut *(lparam.0 as *mut MINMAXINFO));
                return LRESULT(0);
            }
            WM_SIZING => {
                place::fit(window, wparam.0 as u32, &mut *(lparam.0 as *mut RECT));
                return LRESULT(1);
            }
            WM_NCLBUTTONDOWN => place::grip(window, point(lparam)),
            WM_MOVING => {
                if place::drag(window, &mut *(lparam.0 as *mut RECT)) {
                    return LRESULT(1);
                }
            }
            WM_NCHITTEST => {
                let is_button = |x, y| with(|app| app.button(x, y).is_some()).unwrap_or(false);
                return LRESULT(place::hit(window, point(lparam), is_button) as isize);
            }
            WM_DPICHANGED => {
                let at = *(lparam.0 as *const RECT);
                let (width, height) = (at.right - at.left, at.bottom - at.top);
                let flags = SWP_NOZORDER | SWP_NOACTIVATE;
                _ = SetWindowPos(window, None, at.left, at.top, width, height, flags);
                return LRESULT(0);
            }
            WM_PAINT => {
                let mut paint = PAINTSTRUCT::default();
                let dc = BeginPaint(window, &mut paint);
                with(|app| app.face().show(dc));
                _ = EndPaint(window, &paint);
                return LRESULT(0);
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                return LRESULT(0);
            }
            WM_CLOSE => {}
            COME => {
                // Not while the app is at something, as showing the window asks it to draw.
                let raised = with(|app| app.waits.take()).flatten();
                _ = ShowWindow(window, SW_SHOW);
                _ = UpdateWindow(window);
                _ = DwmFlush();
                _ = SetEvent(HANDLE(raised.map_or(0, |waits| waits.shown) as _));
                _ = SetForegroundWindow(window);
                _ = PostMessageW(Some(window), SHOWN, WPARAM(0), LPARAM(0));
                return LRESULT(0);
            }
            _ => {
                let done = with(|app| app.hear(message, wparam, lparam));
                if done == Some(true) {
                    return LRESULT(0);
                }
            }
        }
        DefWindowProcW(window, message, wparam, lparam)
    }
}

impl App {
    /// Does what `message` asks for, and says whether that was all.
    fn hear(&mut self, message: u32, wparam: WPARAM, lparam: LPARAM) -> bool {
        match message {
            WM_SIZE => {
                self.face = None;
                self.redraw();
            }
            WM_NCMOUSEMOVE => self.point_at(None, TME_LEAVE | TME_NONCLIENT),
            WM_MOUSEMOVE => {
                let (x, y) = point(lparam);
                self.point_at(self.button(x, y), TME_LEAVE);
            }
            WM_MOUSELEAVE | WM_NCMOUSELEAVE => {
                // It goes from a button to the picture by leaving the one and entering the other.
                if !place::is_under_pointer(self.window) {
                    self.hovered = false;
                    self.over = None;
                    self.fade();
                }
            }
            WM_LBUTTONDOWN => {
                let (x, y) = point(lparam);
                self.pressed = self.button(x, y);
                // SAFETY: the window is open.
                unsafe { SetCapture(self.window) };
                self.redraw();
            }
            WM_LBUTTONUP => {
                let (x, y) = point(lparam);
                let pressed = self.pressed.take();
                // SAFETY: it takes nothing.
                _ = unsafe { ReleaseCapture() };
                if let Some(button) = pressed.filter(|_| pressed == self.button(x, y)) {
                    self.press(button);
                }
                self.redraw();
            }
            WM_KEYDOWN => return self.key(wparam.0 as u16),
            WM_KILLFOCUS => {
                self.keyed = false;
                self.fade();
            }
            WM_TIMER => match wparam.0 {
                FADE => self.fade(),
                TICK => self.redraw(),
                TIDY => self.tidy(),
                _ => return false,
            },
            OPENED => self.opened(),
            CALLED => {
                if let Some(waits) = &mut self.waits {
                    waits.is_called = true;
                    self.sound.order(Order::Take(Taken {
                        from: f64::from_bits(wparam.0 as u64),
                        since: lparam.0 as i64,
                        heard: waits.heard,
                    }));
                    self.come();
                }
            }
            SHOWN => {
                if self.has_controls && self.controls.is_none() {
                    self.controls = Controls::new(self.window).ok();
                }
                self.opened();
            }
            ENDED if self.at + 1 < self.songs.len() => self.go_to(self.at + 1),
            ENDED => {
                // The last one waits at its start.
                self.playing = false;
                self.sound.order(Order::Pause(true));
                self.sound.order(Order::Open(self.songs[self.at].clone()));
            }
            // One that doesn't play is passed over.
            FAILED if self.at + 1 < self.songs.len() => self.go_to(self.at + 1),
            FAILED => {
                self.playing = false;
                self.tell();
            }
            PRESSED => match Press::of(wparam.0) {
                Some(Press::Play) if !self.playing => self.toggle(),
                Some(Press::Pause) if self.playing => self.toggle(),
                Some(Press::Next) => self.press(Button::Next),
                Some(Press::Previous) => self.press(Button::Previous),
                _ => {}
            },
            _ => return false,
        }
        true
    }

    fn face(&mut self) -> &Face {
        if self.face.is_none() {
            let mut inside = RECT::default();
            // SAFETY: the window is open.
            let scale = unsafe {
                _ = GetClientRect(self.window, &mut inside);
                GetDpiForWindow(self.window) as f32 / 96.
            };
            let song = self.sound.song();
            let (title, artist, cover) = (&song.title, &song.artist, song.cover.as_deref());
            let side = inside.right.max(1);
            self.face = Some(Face::new(side, scale, title, artist, cover));
        }
        let look = self.look();
        let face = self.face.as_mut().expect("it was just made");
        face.draw(look);
        face
    }

    fn look(&self) -> Look {
        let length = self.sound.song().length;
        let progress = if length > 0. {
            self.sound.time() / length
        } else {
            0.
        };
        let button = self.pressed.or(self.over);
        Look {
            shown: self.shown,
            progress: progress as f32,
            playing: self.playing,
            has_next: self.at + 1 < self.songs.len(),
            over: button.map(|button| (button, self.pressed.is_some())),
        }
    }

    fn button(&self, x: i32, y: i32) -> Option<Button> {
        self.face.as_ref()?.button(x, y)
    }

    fn redraw(&self) {
        // SAFETY: the window is open.
        _ = unsafe { InvalidateRect(Some(self.window), None, false) };
    }

    fn point_at(&mut self, button: Option<Button>, how: TRACKMOUSEEVENT_FLAGS) {
        let mut track = TRACKMOUSEEVENT {
            cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
            dwFlags: how,
            hwndTrack: self.window,
            dwHoverTime: 0,
        };
        // SAFETY: it says how long it is.
        _ = unsafe { TrackMouseEvent(&mut track) };
        if self.over != button {
            self.over = button;
            self.redraw();
        }
        if !self.hovered {
            self.hovered = true;
            self.fade();
        }
    }

    /// Brings the buttons a step closer to where they are to be, and has the next one follow.
    fn fade(&mut self) {
        /// How long it takes for about two thirds of the way, in seconds
        const PACE: f32 = 0.035;
        let to = if self.hovered || self.keyed { 1. } else { 0. };
        let last = self.faded.replace(Instant::now());
        let step = last.map_or(0.016, |last| last.elapsed().as_secs_f32());
        self.shown += (to - self.shown) * (1. - (-step / PACE).exp());
        // SAFETY: the window is open.
        unsafe {
            if (to - self.shown).abs() < 0.01 {
                self.shown = to;
                self.faded = None;
                _ = KillTimer(Some(self.window), FADE);
            } else if last.is_none() {
                SetTimer(Some(self.window), FADE, USER_TIMER_MINIMUM, None);
            }
        }
        self.redraw();
        self.follow();
    }

    /// Has the ring drawn again each time it is half a pixel further, and only while it is seen.
    fn follow(&self) {
        // SAFETY: the window is open.
        unsafe {
            if self.shown > 0. && self.playing {
                let around =
                    22. * std::f64::consts::TAU * f64::from(GetDpiForWindow(self.window)) / 96.;
                let step = self.sound.song().length / around / 2.;
                let time = (step.clamp(0.1, 5.) * 1000.) as u32;
                SetCoalescableTimer(Some(self.window), TICK, time, None, time / 4);
            } else {
                _ = KillTimer(Some(self.window), TICK);
            }
        }
    }

    fn key(&mut self, key: u16) -> bool {
        // SAFETY: it only asks.
        let control = unsafe { GetKeyState(VK_CONTROL.0.into()) } < 0;
        let step = |by: f64| {
            let to = (self.sound.time() + by).clamp(0., self.sound.song().length);
            self.sound.order(Order::Seek(to));
        };
        match VIRTUAL_KEY(key) {
            VK_SPACE | VK_K => self.toggle(),
            VK_LEFT if control => self.press(Button::Previous),
            VK_RIGHT if control => self.press(Button::Next),
            VK_LEFT => step(-STEP),
            VK_RIGHT => step(STEP),
            VK_ESCAPE => self.press(Button::Grow),
            _ => return false,
        }
        self.keyed = true;
        self.fade();
        true
    }

    fn press(&mut self, button: Button) {
        match button {
            Button::Close => self.close(),
            Button::Grow => {
                if let (Some(app), Some(song)) = (&self.app, self.songs.get(self.at)) {
                    _ = Command::new(app).arg(song).spawn();
                    self.close();
                }
            }
            Button::Play => self.toggle(),
            Button::Next if self.at + 1 < self.songs.len() => self.go_to(self.at + 1),
            Button::Next => {}
            Button::Previous if self.at > 0 && self.sound.time() <= STARTS_OVER => {
                self.go_to(self.at - 1);
            }
            Button::Previous => {
                self.sound.order(Order::Seek(0.));
                self.redraw();
            }
        }
    }

    fn close(&self) {
        // SAFETY: it only leaves a message.
        _ = unsafe { PostMessageW(Some(self.window), WM_CLOSE, WPARAM(0), LPARAM(0)) };
    }

    fn toggle(&mut self) {
        self.playing = !self.playing;
        self.sound.order(Order::Pause(!self.playing));
        self.tell();
        self.follow();
        self.redraw();
    }

    fn go_to(&mut self, at: usize) {
        self.at = at;
        self.playing = true;
        self.sound.order(Order::Open(self.songs[at].clone()));
        self.sound.order(Order::Pause(false));
    }

    /// Shows the window once the other program asks for it and there is something to show.
    fn come(&self) {
        let is_ready = |waits: &Waits| waits.is_opened && waits.is_called;
        if self.waits.as_ref().is_some_and(is_ready) {
            // SAFETY: the window is open.
            _ = unsafe { PostMessageW(Some(self.window), COME, WPARAM(0), LPARAM(0)) };
        }
    }

    /// Shows the song that was opened.
    fn opened(&mut self) {
        let song = self.sound.song();
        if let Some(face) = &mut self.face {
            face.change(&song.title, &song.artist, song.cover.as_deref());
        }
        if let Some(waits) = &mut self.waits {
            waits.is_opened = true;
            // So that it only has to be shown
            self.face();
            return self.come();
        }
        if let Some(controls) = &self.controls {
            _ = controls.show(&song, self.at + 1 < self.songs.len());
        }
        self.tell();
        self.follow();
        self.redraw();
        // SAFETY: the window is open.
        unsafe { SetTimer(Some(self.window), TIDY, 2000, None) };
    }

    /// Tells Windows how it is.
    fn tell(&self) {
        if let Some(controls) = &self.controls {
            _ = controls.tell(self.playing, self.sound.time(), self.sound.song().length);
        }
    }

    /// Gives back what was only needed to open a song.
    fn tidy(&mut self) {
        // SAFETY: without a heap it is for all of them, and this is what it asks for: its version and no
        // flags.
        unsafe {
            _ = KillTimer(Some(self.window), TIDY);
            CoFreeUnusedLibrariesEx(0, None);
            let how = [1u32, 0];
            let what = HeapOptimizeResources;
            _ = HeapSetInformation(None, what, Some(how.as_ptr().cast()), size_of_val(&how));
        }
    }
}
