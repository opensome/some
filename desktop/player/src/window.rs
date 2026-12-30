//! A window that nobody sees. Windows' media controls belong to one, and another start of the program
//! finds the one that runs by it.

use std::sync::{OnceLock, mpsc::Sender};

use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, WPARAM},
        System::{DataExchange::COPYDATASTRUCT, LibraryLoader::GetModuleHandleW},
        UI::WindowsAndMessaging::{
            CreateWindowExW, DefWindowProcW, DispatchMessageW, FindWindowW, GetMessageW, MSG,
            PostMessageW, PostQuitMessage, RegisterClassW, SendMessageW, WINDOW_EX_STYLE, WM_CLOSE,
            WM_COPYDATA, WM_DESTROY, WM_ENDSESSION, WNDCLASSW, WS_OVERLAPPED,
        },
    },
    core::{PCWSTR, Result, w},
};

use crate::Message;

const CLASS: PCWSTR = w!("SomePlayer");

static SENDER: OnceLock<Sender<Message>> = OnceLock::new();

/// A window that other threads may name.
#[derive(Clone, Copy)]
pub struct Handle(isize);

impl Handle {
    pub fn of(window: HWND) -> Self {
        Self(window.0 as isize)
    }

    pub fn window(self) -> HWND {
        HWND(self.0 as *mut _)
    }
}

fn other() -> Option<HWND> {
    // SAFETY: the name is static.
    unsafe { FindWindowW(CLASS, None) }.ok()
}

/// Ends the one that runs. Says whether there was one.
pub fn close_other() -> bool {
    // SAFETY: a window that is gone meanwhile is refused.
    other().is_some_and(|window| {
        unsafe { PostMessageW(Some(window), WM_CLOSE, WPARAM(0), LPARAM(0)) }.is_ok()
    })
}

/// Has the one that runs play `song`. Says whether there is one.
pub fn hand(song: Option<&str>) -> bool {
    let Some(window) = other() else {
        return false;
    };
    let song = song.unwrap_or_default();
    let data = COPYDATASTRUCT {
        dwData: 0,
        cbData: song.len() as u32,
        lpData: song.as_ptr().cast_mut().cast(),
    };
    // SAFETY: Windows copies the text while this waits.
    let taken = unsafe {
        SendMessageW(
            window,
            WM_COPYDATA,
            Some(WPARAM(0)),
            Some(LPARAM(&raw const data as isize)),
        )
    };
    taken.0 == 1
}

pub fn open(sender: Sender<Message>) -> Result<HWND> {
    _ = SENDER.set(sender);
    // SAFETY: the class and its name are static.
    unsafe {
        let own = GetModuleHandleW(None)?.into();
        let class = WNDCLASSW {
            lpfnWndProc: Some(answer),
            hInstance: own,
            lpszClassName: CLASS,
            ..Default::default()
        };
        RegisterClassW(&class);
        let style = WINDOW_EX_STYLE::default();
        CreateWindowExW(
            style,
            CLASS,
            w!("Some"),
            WS_OVERLAPPED,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(own),
            None,
        )
    }
}

/// Answers Windows until the window is gone.
pub fn run() {
    let mut message = MSG::default();
    // SAFETY: the message is only written to.
    unsafe {
        while GetMessageW(&mut message, None, 0, 0).0 > 0 {
            DispatchMessageW(&message);
        }
    }
}

/// Lets [`run`] return, from any thread.
pub fn end(window: Handle) {
    /// Only this program sends it to its own window.
    const DONE: WPARAM = WPARAM(1);
    // SAFETY: as in `close_other`.
    _ = unsafe { PostMessageW(Some(window.window()), WM_CLOSE, DONE, LPARAM(0)) };
}

fn tell(message: Message) {
    if let Some(sender) = SENDER.get() {
        _ = sender.send(message);
    }
}

unsafe extern "system" fn answer(window: HWND, message: u32, one: WPARAM, two: LPARAM) -> LRESULT {
    match message {
        // The deck ends first, and closes the window then.
        WM_CLOSE if one.0 == 0 => {
            tell(Message::Quit);
            LRESULT(0)
        }
        WM_ENDSESSION if one.0 != 0 => {
            tell(Message::Quit);
            LRESULT(0)
        }
        WM_COPYDATA => {
            // SAFETY: Windows gives a copy of what was sent, which is there until this returns.
            let song = unsafe {
                let data = &*(two.0 as *const COPYDATASTRUCT);
                match data.cbData {
                    0 => Vec::new(),
                    size => {
                        std::slice::from_raw_parts(data.lpData.cast::<u8>(), size as usize).to_vec()
                    }
                }
            };
            let song = String::from_utf8(song).ok().filter(|song| !song.is_empty());
            tell(Message::Play(song));
            LRESULT(1)
        }
        WM_DESTROY => {
            // SAFETY: this is the thread of the window.
            unsafe { PostQuitMessage(0) };
            LRESULT(0)
        }
        // SAFETY: it gets what Windows gave.
        _ => unsafe { DefWindowProcW(window, message, one, two) },
    }
}
