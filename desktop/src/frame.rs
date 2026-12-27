//! Holds the app's window small over all others: in its shape, between its sizes, and on top. GPUI
//! has nothing for that, so Windows is asked, and its questions to the window are answered here
//! before GPUI sees them.

use std::{cell::Cell, mem::size_of};

use serde::{Deserialize, Serialize};
use windows::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
    Graphics::Dwm::{DWMWA_CLOAK, DwmSetWindowAttribute},
    Graphics::Gdi::{
        ClientToScreen, GetMonitorInfoW, HMONITOR, MONITOR_DEFAULTTONEAREST, MONITORINFO,
        MonitorFromPoint, MonitorFromWindow,
    },
    UI::{
        HiDpi::{AdjustWindowRectExForDpi, GetDpiForWindow},
        Input::KeyboardAndMouse::{GetKeyState, VK_LBUTTON},
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
        WindowsAndMessaging::{
            GWL_EXSTYLE, GWL_STYLE, GetClientRect, GetCursorPos, GetWindowLongPtrW,
            GetWindowPlacement, GetWindowRect, HWND_NOTOPMOST, HWND_TOPMOST, IsIconic, IsZoomed,
            MINMAXINFO, SW_SHOWMAXIMIZED, SW_SHOWMINNOACTIVE, SW_SHOWNORMAL, SWP_FRAMECHANGED,
            SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SetWindowLongPtrW, SetWindowPlacement,
            SetWindowPos, WINDOW_EX_STYLE, WINDOW_STYLE, WINDOWPLACEMENT, WM_GETMINMAXINFO,
            WM_MOVING, WM_NCDESTROY, WM_NCLBUTTONDOWN, WM_SIZING, WMSZ_BOTTOM, WMSZ_BOTTOMLEFT,
            WMSZ_LEFT, WMSZ_TOP, WMSZ_TOPLEFT, WMSZ_TOPRIGHT, WPF_RESTORETOMAXIMIZED,
            WS_MAXIMIZEBOX,
        },
    },
};

/// How far from the edges of the screen a window is put that has no place yet, or that is dragged close to
/// them.
const MARGIN: f32 = 16.;
/// How close to there it has to be dragged from the middle of the screen.
const PULL: f32 = 20.;

/// The shape of what a small window shows, and how wide that can be. Widths are in pixels at 100 %.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shape {
    /// How high it is in widths
    pub height: f32,
    pub least: f32,
    pub most: f32,
}

/// Where a small window is.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Spot {
    /// The corner at its top left, in the pixels of the screen, or `None` for the screen's corner at
    /// the bottom right
    pub corner: Option<(i32, i32)>,
    /// In pixels at 100 %
    pub width: f32,
}

#[derive(Clone, Copy)]
struct Held {
    shape: Shape,
    /// How the window was before
    before: WINDOWPLACEMENT,
}

thread_local! {
    /// How the app's window is held, while it is. There is only one, and it lives on this thread.
    static HELD: Cell<Option<Held>> = const { Cell::new(None) };
    /// What it is to be held in, from before it is shown until it is.
    static COMING: Cell<Option<Shape>> = const { Cell::new(None) };
    /// Where the pointer has it while it is dragged, in widths and heights of the window.
    static GRIP: Cell<(f32, f32)> = const { Cell::new((0., 0.)) };
}

/// The edges Windows has around what a window shows, most of which nobody sees. There is none at its
/// top, where the app draws its own bar.
#[derive(Clone, Copy, Default)]
struct Edges {
    left: i32,
    right: i32,
    bottom: i32,
}

impl Edges {
    fn of(window: HWND) -> Self {
        let mut edges = RECT::default();
        // SAFETY: it only reads what the window is like, and writes to the rectangle.
        let known = unsafe {
            let style = WINDOW_STYLE(GetWindowLongPtrW(window, GWL_STYLE) as u32);
            let more = WINDOW_EX_STYLE(GetWindowLongPtrW(window, GWL_EXSTYLE) as u32);
            AdjustWindowRectExForDpi(&mut edges, style, false, more, GetDpiForWindow(window))
        };
        if let Err(error) = known {
            log::warn!("couldn't get the edges of the window: {error}");
        }
        Self {
            left: -edges.left,
            right: edges.right,
            bottom: edges.bottom,
        }
    }
}

/// How many of the screen's pixels one at 100 % is.
fn scale(window: HWND) -> f32 {
    // SAFETY: it only takes the window.
    unsafe { GetDpiForWindow(window) as f32 / 96. }
}

impl Shape {
    /// How large the window is with its edges, if what it shows is `width` of the screen's pixels wide.
    fn outside(self, width: f32, edges: Edges) -> (i32, i32) {
        let height = (width * self.height).round() as i32;
        (
            width.round() as i32 + edges.left + edges.right,
            height + edges.bottom,
        )
    }

    /// The window as large as it can be of what `asked` for, while it is dragged by `side`. What is
    /// across from there stays where it is.
    fn fit(self, asked: RECT, side: u32, edges: Edges, scale: f32) -> RECT {
        let width = if matches!(side, WMSZ_TOP | WMSZ_BOTTOM) {
            (asked.bottom - asked.top - edges.bottom) as f32 / self.height
        } else {
            (asked.right - asked.left - edges.left - edges.right) as f32
        };
        let width = width.clamp(self.least * scale, self.most * scale);
        let (width, height) = self.outside(width, edges);
        let mut fitted = asked;
        if matches!(side, WMSZ_LEFT | WMSZ_TOPLEFT | WMSZ_BOTTOMLEFT) {
            fitted.left = asked.right - width;
        } else {
            fitted.right = asked.left + width;
        }
        if matches!(side, WMSZ_TOP | WMSZ_TOPLEFT | WMSZ_TOPRIGHT) {
            fitted.top = asked.bottom - height;
        } else {
            fitted.bottom = asked.top + height;
        }
        fitted
    }

    /// Where the window goes for `spot`, all of it within `room`.
    fn place(self, spot: Spot, room: RECT, edges: Edges, scale: f32) -> RECT {
        let width = spot.width.clamp(self.least, self.most) * scale;
        let (width, height) = self.outside(width, edges);
        // What shows of it.
        let (wide, high) = (width - edges.left - edges.right, height - edges.bottom);
        let margin = (MARGIN * scale) as i32;
        let (x, y) = spot
            .corner
            .unwrap_or((room.right - margin - wide, room.bottom - margin - high));
        let left = x.min(room.right - wide).max(room.left) - edges.left;
        let top = y.min(room.bottom - high).max(room.top);
        RECT {
            left,
            top,
            right: left + width,
            bottom: top + height,
        }
    }
}

/// `at` moved to stand [`MARGIN`] from the edges of `room` that it is close to, or over with up to half of
/// it: thrown into a corner, it seldom stops in time.
fn settle(at: RECT, room: RECT, edges: Edges, scale: f32) -> RECT {
    let (margin, pull) = ((MARGIN * scale) as i32, (PULL * scale) as i32);
    // How far to go for what shows from `start` to `end`, between the edges `first` and `last`.
    let step = |start: i32, end: i32, first: i32, last: i32| {
        let over = margin + (end - start) / 2;
        let to_first = Some(first + margin - start).filter(|step| (-pull..=over).contains(step));
        let to_last = Some(last - margin - end).filter(|step| (-over..=pull).contains(step));
        let steps = to_first.into_iter().chain(to_last);
        steps.min_by_key(|step| step.abs()).unwrap_or(0)
    };
    let x = step(
        at.left + edges.left,
        at.right - edges.right,
        room.left,
        room.right,
    );
    let y = step(at.top, at.bottom - edges.bottom, room.top, room.bottom);
    RECT {
        left: at.left + x,
        top: at.top + y,
        right: at.right + x,
        bottom: at.bottom + y,
    }
}

/// The part of `monitor` that the taskbar leaves free.
fn room(monitor: HMONITOR) -> RECT {
    let mut screen = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: it says how long it is.
    _ = unsafe { GetMonitorInfoW(monitor, &mut screen) };
    screen.rcWork
}

/// Notes where on `window` the pointer was pressed. It has moved on by the time that counts as dragging.
fn grip(window: HWND, pressed: LPARAM) {
    let mut at = RECT::default();
    // SAFETY: it only asks for where the window is.
    let known = unsafe { GetWindowRect(window, &mut at) };
    if known.is_ok() && at.right > at.left && at.bottom > at.top {
        // Two numbers with a sign: a screen can be left of the first one, or above it.
        let (x, y) = (pressed.0 as i16, (pressed.0 >> 16) as i16);
        GRIP.set((
            (i32::from(x) - at.left) as f32 / (at.right - at.left) as f32,
            (i32::from(y) - at.top) as f32 / (at.bottom - at.top) as f32,
        ));
    }
}

/// Where the window goes that is dragged by the pointer. Windows goes on from where the window is, and so
/// it would never get away from an edge again: `asked` only says how large it is.
fn dragged(asked: RECT, edges: Edges, scale: f32) -> Option<RECT> {
    let mut pointer = POINT::default();
    // SAFETY: it only asks for the pointer and the screen.
    let room = unsafe {
        // The keyboard can move it too, step by step.
        if GetKeyState(VK_LBUTTON.0.into()) >= 0 {
            return None;
        }
        GetCursorPos(&mut pointer).ok()?;
        room(MonitorFromPoint(pointer, MONITOR_DEFAULTTONEAREST))
    };
    let (width, height) = (asked.right - asked.left, asked.bottom - asked.top);
    let (x, y) = GRIP.get();
    let left = pointer.x - (x * width as f32).round() as i32;
    let top = pointer.y - (y * height as f32).round() as i32;
    let at = RECT {
        left,
        top,
        right: left + width,
        bottom: top + height,
    };
    Some(settle(at, room, edges, scale))
}

/// Whether `window` can cover the screen, which it also does when it is dragged to its top.
fn let_maximize(window: HWND, can: bool) {
    // SAFETY: it changes nothing but that.
    unsafe {
        let style = GetWindowLongPtrW(window, GWL_STYLE);
        let button = WS_MAXIMIZEBOX.0 as isize;
        let style = if can { style | button } else { style & !button };
        SetWindowLongPtrW(window, GWL_STYLE, style);
    }
}

fn warn(what: &str, done: windows::core::Result<()>) {
    if let Err(error) = done {
        log::warn!("couldn't {what}: {error}");
    }
}

/// Hears what Windows asks `window` before GPUI does.
fn listen(window: HWND) {
    // SAFETY: the window is open, and `answer` stays for as long as the app runs.
    if !unsafe { SetWindowSubclass(window, Some(answer), 0, 0) }.as_bool() {
        log::warn!("the small window has no limits");
    }
}

/// Lets `window`, which isn't shown yet, be as small as `shape` once it is. A moment after Windows has
/// shown a window, it gives one that is smaller than it could be at first that size again.
#[cfg_attr(feature = "capture", allow(dead_code))]
pub fn foresee(window: HWND, shape: Shape) {
    COMING.set(Some(shape));
    listen(window);
}

/// Holds `window` in `shape` at `spot`, over all others. Windows asks the window while this runs, so
/// GPUI must not be in the middle of something.
pub fn hold(window: HWND, shape: Shape, spot: Spot) {
    let before = HELD.get().map(|held| held.before).unwrap_or_else(|| {
        let mut before = WINDOWPLACEMENT {
            length: size_of::<WINDOWPLACEMENT>() as u32,
            ..Default::default()
        };
        // SAFETY: it says how long it is.
        warn("get the window's place", unsafe {
            GetWindowPlacement(window, &mut before)
        });
        before
    });
    HELD.set(Some(Held { shape, before }));
    COMING.set(None);
    let_maximize(window, false);
    // SAFETY: it only asks for the screen.
    let monitor = unsafe {
        match spot.corner {
            Some((x, y)) => MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST),
            None => MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST),
        }
    };
    let room = room(monitor);
    let place = || shape.place(spot, room, Edges::of(window), scale(window));
    listen(window);
    // SAFETY: the window is open.
    unsafe {
        if IsZoomed(window).as_bool() {
            let small = WINDOWPLACEMENT {
                showCmd: SW_SHOWNORMAL.0 as u32,
                rcNormalPosition: place(),
                ..before
            };
            warn("restore the window", SetWindowPlacement(window, &small));
        }
        // Again if that leads to a screen with another scale, which changes its size once more.
        for _ in 0..2 {
            let scale_before = scale(window);
            let at = place();
            let moved = SetWindowPos(
                window,
                Some(HWND_TOPMOST),
                at.left,
                at.top,
                at.right - at.left,
                at.bottom - at.top,
                SWP_NOACTIVATE | SWP_FRAMECHANGED,
            );
            warn("shrink the window", moved);
            if scale(window) == scale_before {
                break;
            }
        }
    }
}

/// Gives `window` back what it was before it was held. As with [`hold`], GPUI must not be in the
/// middle of something.
pub fn release(window: HWND) {
    let Some(Held { mut before, .. }) = HELD.take() else {
        return;
    };
    let_maximize(window, true);
    // SAFETY: the window is open.
    unsafe {
        if IsIconic(window).as_bool() {
            // It stays away, and is what it was before once the user comes back to it.
            if before.showCmd == SW_SHOWMAXIMIZED.0 as u32 {
                before.flags |= WPF_RESTORETOMAXIMIZED;
            }
            before.showCmd = SW_SHOWMINNOACTIVE.0 as u32;
        }
        let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_FRAMECHANGED;
        let let_go = SetWindowPos(window, Some(HWND_NOTOPMOST), 0, 0, 0, 0, flags);
        warn("let go of the window", let_go);
        warn("restore the window", SetWindowPlacement(window, &before));
    }
}

/// Keeps `window` from the user's eyes although it is open, or shows it again.
#[cfg_attr(feature = "capture", allow(dead_code))]
pub fn veil(window: HWND, veiled: bool) {
    let veiled = i32::from(veiled);
    // SAFETY: it reads a BOOL, which is as long as this.
    warn("veil the window or show it", unsafe {
        DwmSetWindowAttribute(
            window,
            DWMWA_CLOAK,
            (&raw const veiled).cast(),
            size_of::<i32>() as u32,
        )
    });
}

/// Where `window` is, while it is held and not minimized.
pub fn spot(window: HWND) -> Option<Spot> {
    HELD.get()?;
    let (mut corner, mut inside) = (POINT::default(), RECT::default());
    // SAFETY: it only asks for where the window is.
    unsafe {
        if IsIconic(window).as_bool() {
            return None;
        }
        _ = ClientToScreen(window, &mut corner);
        GetClientRect(window, &mut inside).ok()?;
    }
    Some(Spot {
        corner: Some((corner.x, corner.y)),
        width: inside.right as f32 / scale(window),
    })
}

/// Answers what Windows asks the window about its size while it is held, and leaves the rest to GPUI.
unsafe extern "system" fn answer(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _: usize,
    _: usize,
) -> LRESULT {
    // SAFETY: Windows calls it with what belongs to the message, for as long as the window is there.
    unsafe {
        if message == WM_NCDESTROY {
            _ = RemoveWindowSubclass(window, Some(answer), 0);
        }
        if let Some(Held { shape, .. }) = HELD.get() {
            let (edges, scale) = (Edges::of(window), scale(window));
            if message == WM_GETMINMAXINFO {
                let limits = &mut *(lparam.0 as *mut MINMAXINFO);
                let size = |width| {
                    let (x, y) = shape.outside(width * scale, edges);
                    POINT { x, y }
                };
                limits.ptMinTrackSize = size(shape.least);
                limits.ptMaxTrackSize = size(shape.most);
                return LRESULT(0);
            }
            if message == WM_NCLBUTTONDOWN {
                grip(window, lparam);
            }
            if message == WM_MOVING {
                let asked = &mut *(lparam.0 as *mut RECT);
                if let Some(at) = dragged(*asked, edges, scale) {
                    *asked = at;
                    return LRESULT(1);
                }
            }
            if message == WM_SIZING {
                let asked = &mut *(lparam.0 as *mut RECT);
                *asked = shape.fit(*asked, wparam.0 as u32, edges, scale);
                return LRESULT(1);
            }
        }
        let answered = DefSubclassProc(window, message, wparam, lparam);
        if let Some(shape) = COMING.get().filter(|_| message == WM_GETMINMAXINFO) {
            let limits = &mut *(lparam.0 as *mut MINMAXINFO);
            let (x, y) = shape.outside(shape.least * scale(window), Edges::of(window));
            limits.ptMinTrackSize = POINT { x, y };
        }
        answered
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;
    use windows::Win32::UI::WindowsAndMessaging::WMSZ_RIGHT;

    const EDGES: Edges = Edges {
        left: 8,
        right: 8,
        bottom: 8,
    };
    const WIDE: Shape = Shape {
        height: 0.5,
        least: 200.,
        most: 600.,
    };

    fn rect(left: i32, top: i32, width: i32, height: i32) -> RECT {
        RECT {
            left,
            top,
            right: left + width,
            bottom: top + height,
        }
    }

    #[test]
    fn dragging_a_side_keeps_the_shape_and_what_is_across() {
        // 300 pixels show, and 150 below each other.
        let asked = rect(100, 100, 316, 500);
        let fitted = WIDE.fit(asked, WMSZ_RIGHT, EDGES, 1.);
        assert_eq!(fitted, rect(100, 100, 316, 158));
        let fitted = WIDE.fit(asked, WMSZ_TOPLEFT, EDGES, 1.);
        assert_eq!((fitted.right, fitted.bottom), (416, 600));
        assert_eq!((fitted.left, fitted.top), (100, 442));
        // The height leads where only that is dragged.
        let fitted = WIDE.fit(rect(0, 0, 900, 208), WMSZ_BOTTOM, EDGES, 1.);
        assert_eq!(fitted, rect(0, 0, 416, 208));
    }

    #[test]
    fn it_stays_between_its_sizes() {
        let widths = |asked: i32, scale: f32| {
            let fitted = WIDE.fit(rect(0, 0, asked, 100), WMSZ_LEFT, EDGES, scale);
            assert_eq!(fitted.right, asked, "it is held at its other side");
            fitted.right - fitted.left - 16
        };
        assert_eq!(widths(50, 1.), 200);
        assert_eq!(widths(2000, 1.), 600);
        assert_eq!(widths(50, 1.5), 300);
    }

    #[test]
    fn close_to_an_edge_it_stands_beside_it() {
        let room = rect(0, 40, 1000, 700);
        // By what shows, which is 300 pixels wide and 150 high.
        let settled = |x: i32, y: i32, scale: f32| {
            let at = settle(rect(x - 8, y, 316, 158), room, EDGES, scale);
            assert_eq!((at.right - at.left, at.bottom - at.top), (316, 158));
            (at.left + 8, at.top)
        };
        for (at, to) in [
            // Into the corners, from both sides of where it goes.
            ((30, 70), (16, 56)),
            ((0, 40), (16, 56)),
            ((700, 590), (684, 574)),
            // Along one edge it goes where it is dragged.
            ((400, 60), (400, 56)),
            ((670, 300), (684, 300)),
            // Over the edges with up to half of it.
            ((-150, -35), (16, 56)),
            ((850, 665), (684, 574)),
            // Neither away from the edges nor further over them.
            ((37, 77), (37, 77)),
            ((-151, -36), (-151, -36)),
            ((851, 666), (851, 666)),
        ] {
            assert_eq!(settled(at.0, at.1, 1.), to, "{at:?}");
        }
        // Twice as far where everything is twice as large.
        assert_eq!(settled(70, 300, 2.), (32, 300));
    }

    #[test]
    fn it_is_put_where_all_of_it_shows() {
        let room = rect(0, 0, 1000, 700);
        let at = |corner, width| {
            let placed = WIDE.place(Spot { corner, width }, room, EDGES, 1.);
            let shown = placed.right - placed.left - 16;
            assert_eq!(placed.bottom - placed.top - 8, shown / 2);
            (placed.left + 8, placed.top, shown)
        };
        assert_eq!(at(None, 300.), (684, 534, 300));
        assert_eq!(at(Some((20, 30)), 300.), (20, 30, 300));
        assert_eq!(at(Some((-90, 690)), 300.), (0, 550, 300));
        assert_eq!(at(Some((900, -5)), 5000.), (400, 0, 600));
    }
}
