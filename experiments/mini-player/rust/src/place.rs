//! Where the window is and how large: a square between two sizes, that stands beside the edges of the screen
//! it is dragged close to. The rules are those of the app's `frame.rs`.

use std::{cell::Cell, mem::size_of};

use windows::Win32::{
    Foundation::{HWND, POINT, RECT},
    Graphics::Gdi::{
        GetMonitorInfoW, HMONITOR, MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTOPRIMARY, MONITORINFO,
        MonitorFromPoint, MonitorFromWindow,
    },
    UI::{
        HiDpi::GetDpiForWindow,
        Input::KeyboardAndMouse::{GetKeyState, VK_LBUTTON},
        WindowsAndMessaging::{
            GetCursorPos, GetWindowRect, HTBOTTOM, HTBOTTOMLEFT, HTBOTTOMRIGHT, HTCAPTION,
            HTCLIENT, HTLEFT, HTRIGHT, HTTOP, HTTOPLEFT, HTTOPRIGHT, MINMAXINFO, WMSZ_BOTTOM,
            WMSZ_BOTTOMLEFT, WMSZ_LEFT, WMSZ_TOP, WMSZ_TOPLEFT, WMSZ_TOPRIGHT, WindowFromPoint,
        },
    },
};

/// In dp: the sizes it can have, how far it stands from the edges of the screen, how close it has to come
/// for that, and how wide its own edges are.
const LEAST: f32 = 148.;
const FIRST: f32 = 164.;
const MOST: f32 = 320.;
const MARGIN: f32 = 16.;
const PULL: f32 = 20.;
const EDGE: f32 = 5.;

thread_local! {
    /// Where the pointer has it while it is dragged, in widths and heights
    static GRIP: Cell<(f32, f32)> = const { Cell::new((0., 0.)) };
}

fn scale(window: HWND) -> f32 {
    // SAFETY: it only takes the window.
    unsafe { GetDpiForWindow(window) as f32 / 96. }
}

fn rect(window: HWND) -> RECT {
    let mut at = RECT::default();
    // SAFETY: it only asks for where the window is.
    _ = unsafe { GetWindowRect(window, &mut at) };
    at
}

/// The part of a screen that the taskbar leaves free
fn room(monitor: HMONITOR) -> RECT {
    let mut screen = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: it says how long it is.
    _ = unsafe { GetMonitorInfoW(monitor, &mut screen) };
    screen.rcWork
}

/// Where it opens: in the corner at the bottom right.
pub fn first(window: HWND) -> RECT {
    // SAFETY: it only asks for the screen.
    let room = room(unsafe { MonitorFromWindow(window, MONITOR_DEFAULTTOPRIMARY) });
    let scale = scale(window);
    let (side, margin) = ((FIRST * scale) as i32, (MARGIN * scale) as i32);
    RECT {
        left: room.right - margin - side,
        top: room.bottom - margin - side,
        right: room.right - margin,
        bottom: room.bottom - margin,
    }
}

pub fn limit(window: HWND, limits: &mut MINMAXINFO) {
    let size = |side: f32| {
        let side = (side * scale(window)) as i32;
        POINT { x: side, y: side }
    };
    limits.ptMinTrackSize = size(LEAST);
    limits.ptMaxTrackSize = size(MOST);
}

/// Keeps it a square while it is dragged by `side`. What is across from there stays where it is.
pub fn fit(window: HWND, side: u32, at: &mut RECT) {
    let scale = scale(window);
    let length = match side {
        WMSZ_TOP | WMSZ_BOTTOM => at.bottom - at.top,
        _ => at.right - at.left,
    };
    let length = length.clamp((LEAST * scale) as i32, (MOST * scale) as i32);
    match side {
        WMSZ_LEFT | WMSZ_TOPLEFT | WMSZ_BOTTOMLEFT => at.left = at.right - length,
        _ => at.right = at.left + length,
    }
    match side {
        WMSZ_TOP | WMSZ_TOPLEFT | WMSZ_TOPRIGHT => at.top = at.bottom - length,
        _ => at.bottom = at.top + length,
    }
}

/// Notes where the pointer was pressed. It has moved on by the time that counts as dragging.
pub fn grip(window: HWND, (x, y): (i32, i32)) {
    let at = rect(window);
    GRIP.set((
        (x - at.left) as f32 / (at.right - at.left).max(1) as f32,
        (y - at.top) as f32 / (at.bottom - at.top).max(1) as f32,
    ));
}

/// Puts it where it is dragged, or beside the edge that is close. Windows goes on from where it is, and so
/// it would never get away from an edge again.
pub fn drag(window: HWND, at: &mut RECT) -> bool {
    let mut pointer = POINT::default();
    // SAFETY: it only asks for the pointer and the screen.
    let room = unsafe {
        // The keyboard can move it too, step by step.
        if GetKeyState(VK_LBUTTON.0.into()) >= 0 || GetCursorPos(&mut pointer).is_err() {
            return false;
        }
        room(MonitorFromPoint(pointer, MONITOR_DEFAULTTONEAREST))
    };
    let (width, height) = (at.right - at.left, at.bottom - at.top);
    let (x, y) = GRIP.get();
    let scale = scale(window);
    let settle = |start: i32, length: i32, first: i32, last: i32| {
        let (margin, pull) = ((MARGIN * scale) as i32, (PULL * scale) as i32);
        let over = margin + length / 2;
        let to_first = Some(first + margin - start).filter(|step| (-pull..=over).contains(step));
        let to_last = Some(last - margin - start - length);
        let to_last = to_last.filter(|step| (-over..=pull).contains(step));
        let steps = to_first.into_iter().chain(to_last);
        start + steps.min_by_key(|step| step.abs()).unwrap_or(0)
    };
    let left = pointer.x - (x * width as f32).round() as i32;
    let top = pointer.y - (y * height as f32).round() as i32;
    at.left = settle(left, width, room.left, room.right);
    at.top = settle(top, height, room.top, room.bottom);
    at.right = at.left + width;
    at.bottom = at.top + height;
    true
}

/// What is at a place of the screen: an edge, a button, or what the window is dragged by.
pub fn hit(window: HWND, (x, y): (i32, i32), is_button: impl Fn(i32, i32) -> bool) -> u32 {
    let at = rect(window);
    let edge = (EDGE * scale(window)) as i32;
    let across = i32::from(x >= at.right - edge) - i32::from(x < at.left + edge);
    let down = i32::from(y >= at.bottom - edge) - i32::from(y < at.top + edge);
    match (across, down) {
        (-1, -1) => HTTOPLEFT,
        (0, -1) => HTTOP,
        (1, -1) => HTTOPRIGHT,
        (-1, 0) => HTLEFT,
        (1, 0) => HTRIGHT,
        (-1, 1) => HTBOTTOMLEFT,
        (0, 1) => HTBOTTOM,
        (1, 1) => HTBOTTOMRIGHT,
        _ if is_button(x - at.left, y - at.top) => HTCLIENT,
        _ => HTCAPTION,
    }
}

pub fn is_under_pointer(window: HWND) -> bool {
    let mut pointer = POINT::default();
    // SAFETY: it only asks.
    unsafe { GetCursorPos(&mut pointer).is_ok() && WindowFromPoint(pointer) == window }
}
