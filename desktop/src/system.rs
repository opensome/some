//! What Windows knows about its user, its clipboard for files, and its pointer.

use std::{
    cmp::Ordering, ffi::OsStr, io, mem::size_of, os::windows::ffi::OsStrExt, path::PathBuf, ptr,
};

use gpui_kit::Window;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows::{
    Win32::{
        Foundation::{HANDLE, HGLOBAL, HWND},
        Globalization::{
            CSTR_GREATER_THAN, CSTR_LESS_THAN, CompareStringEx, DATE_SHORTDATE, GetDateFormatEx,
            GetTimeFormatEx, GetUserPreferredUILanguages, LINGUISTIC_IGNORECASE, MUI_LANGUAGE_NAME,
            NORM_LINGUISTIC_CASING, TIME_FORMAT_FLAGS,
        },
        System::{
            DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData},
            Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock},
            Ole::CF_HDROP,
            Registry::{HKEY_CURRENT_USER, REG_SZ, RegSetKeyValueW},
        },
        UI::{
            Shell::DROPFILES,
            WindowsAndMessaging::{
                FLASHW_TIMERNOFG, FLASHW_TRAY, FLASHWINFO, FlashWindowEx, SetWindowDisplayAffinity,
                ShowCursor, WDA_EXCLUDEFROMCAPTURE, WDA_NONE,
            },
        },
    },
    core::{Error, HSTRING, Owned, PCWSTR, PWSTR, Result, w},
};

use crate::computer::text;

/// Hides the pointer while it is over the app's windows, or shows it again. Windows counts how often
/// each is asked for, so one has to follow the other. Only for the window's thread.
pub fn show_pointer(shown: bool) {
    // SAFETY: it takes nothing but that.
    unsafe { ShowCursor(shown) };
}

/// What Windows knows `window` by. There is nothing in tests.
pub fn handle(window: &Window) -> Option<HWND> {
    let handle = HasWindowHandle::window_handle(window).map(|handle| handle.as_raw());
    match handle {
        Ok(RawWindowHandle::Win32(handle)) => Some(HWND(handle.hwnd.get() as _)),
        _ => None,
    }
}

/// Keeps `window` out of what is recorded of the screen, although the user sees it, or lets it be in there
/// again.
pub fn hide_from_recordings(window: HWND, hidden: bool) {
    let what = match hidden {
        true => WDA_EXCLUDEFROMCAPTURE,
        false => WDA_NONE,
    };
    // SAFETY: the window is one of the app.
    if let Err(error) = unsafe { SetWindowDisplayAffinity(window, what) } {
        log::warn!("the window is in what is recorded: {error}");
    }
}

/// The date and the time as the user writes them, for the name of a file.
pub fn date_and_time() -> String {
    let (mut date, mut time) = ([0; 64], [0; 16]);
    // SAFETY: the bindings pass the length of the buffers along.
    unsafe {
        GetDateFormatEx(
            PCWSTR::null(),
            DATE_SHORTDATE,
            None,
            None,
            Some(&mut date),
            None,
        );
        GetTimeFormatEx(
            PCWSTR::null(),
            TIME_FORMAT_FLAGS(0),
            None,
            w!("HH.mm"),
            Some(&mut time),
        );
    }
    format!("{} {}", text(&date).replace(['/', ':'], "."), text(&time))
}

/// Has the button of `window` in the taskbar flash until the user comes to it.
pub fn call_attention(window: &Window) {
    let Some(hwnd) = handle(window) else {
        return;
    };
    let flash = FLASHWINFO {
        cbSize: size_of::<FLASHWINFO>() as u32,
        hwnd,
        dwFlags: FLASHW_TRAY | FLASHW_TIMERNOFG,
        uCount: u32::MAX,
        dwTimeout: 0,
    };
    // SAFETY: the window is open.
    let _ = unsafe { FlashWindowEx(&flash) };
}

/// Has the user's registry say `value` for `name` in `key`. Without a name it is what the key itself says.
pub fn register(key: &str, name: &str, value: impl AsRef<OsStr>) -> io::Result<()> {
    let (key, name) = (HSTRING::from(key), HSTRING::from(name));
    let value = HSTRING::from(value.as_ref());
    // With the zero at its end
    let size = (value.len() + 1) * size_of::<u16>();
    // SAFETY: the texts end with a zero and outlive the call, and the value is as long as it says.
    let set = unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            &key,
            &name,
            REG_SZ.0,
            Some(value.as_ptr().cast()),
            size as u32,
        )
    };
    Ok(set.ok()?)
}

/// The language the user has Windows in, such as "tr-TR".
pub fn language() -> String {
    let (mut count, mut length) = (0, 0);
    let mut names = |buffer| {
        // SAFETY: without a buffer it only says how long one has to be, and else gets that long a
        // one.
        unsafe { GetUserPreferredUILanguages(MUI_LANGUAGE_NAME, &mut count, buffer, &mut length) }
            .inspect_err(|error| log::warn!("couldn't get the language of Windows: {error}"))
            .map(|()| length)
    };
    let mut buffer = vec![0; names(None).unwrap_or(0) as usize];
    let _ = names(Some(PWSTR(buffer.as_mut_ptr())));
    // The one the user likes best is the first of the list.
    let language = text(&buffer);
    if language.is_empty() {
        "en".into()
    } else {
        language
    }
}

/// Compares text as the user's language orders it, whether in capitals or not.
pub fn compare(one: &str, other: &str) -> Ordering {
    let [one, other] = [one, other].map(|text| text.encode_utf16().collect::<Vec<u16>>());
    let flags = LINGUISTIC_IGNORECASE | NORM_LINGUISTIC_CASING;
    // SAFETY: the binding passes the lengths along. No name stands for the user's locale.
    let result = unsafe { CompareStringEx(PCWSTR::null(), flags, &one, &other, None, None, None) };
    match result {
        CSTR_LESS_THAN => Ordering::Less,
        CSTR_GREATER_THAN => Ordering::Greater,
        _ => Ordering::Equal,
    }
}

/// `files` as programs hand them to each other: where the names start, and the names, each ended by a
/// zero and all of them by another.
fn list_of(files: &[PathBuf]) -> Vec<u8> {
    let head = DROPFILES {
        pFiles: size_of::<DROPFILES>() as u32,
        fWide: true.into(),
        ..Default::default()
    };
    let mut list = vec![0; size_of::<DROPFILES>()];
    // SAFETY: it is as long as what is written there, which can be anywhere in memory.
    unsafe { ptr::write_unaligned(list.as_mut_ptr().cast(), head) };
    let names = files
        .iter()
        .flat_map(|file| file.as_os_str().encode_wide().chain([0]));
    list.extend(names.chain([0]).flat_map(u16::to_le_bytes));
    list
}

/// Puts `files` on the clipboard, as the Explorer does with those that are copied there. GPUI's own
/// clipboard leaves files out on Windows.
pub fn copy_files(files: &[PathBuf]) -> Result<()> {
    let list = list_of(files);
    // SAFETY: the memory is as long as the list, and belongs to Windows once it has taken it. The
    // clipboard is closed again.
    unsafe {
        let memory: Owned<HGLOBAL> = Owned::new(GlobalAlloc(GMEM_MOVEABLE, list.len())?);
        let start = GlobalLock(*memory);
        if start.is_null() {
            return Err(Error::from_thread());
        }
        ptr::copy_nonoverlapping(list.as_ptr(), start.cast(), list.len());
        // Says that it failed when nothing holds the memory any more, which is what is wanted.
        _ = GlobalUnlock(*memory);
        OpenClipboard(None)?;
        let given = EmptyClipboard()
            .and_then(|()| SetClipboardData(CF_HDROP.0.into(), Some(HANDLE(memory.0))));
        CloseClipboard()?;
        given?;
        std::mem::forget(memory);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn windows_answers_in_codes() {
        assert_eq!(crate::computer::region().len(), 2);
        let language = language();
        assert!((2..=3).contains(&language.split('-').next().unwrap().len()));
    }

    #[test]
    fn files_are_listed_as_windows_reads_them() {
        let files = [r"C:\Music\şarkı.mp3", r"D:\b.mp4"].map(PathBuf::from);
        let list = list_of(&files);
        assert_eq!(list[..4], 20_u32.to_le_bytes());
        // The names are in UTF-16.
        assert_eq!(list[16..20], 1_u32.to_le_bytes());
        let names: Vec<u16> = list[20..]
            .chunks(2)
            .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
            .collect();
        let names = String::from_utf16(&names).unwrap();
        assert_eq!(names, "C:\\Music\\şarkı.mp3\0D:\\b.mp4\0\0");
    }

    #[test]
    fn names_are_ordered_as_in_a_dictionary() {
        let mut names = ["Zebra", "élan", "apple", "Banana", "eleven", ""];
        names.sort_by(|a, b| compare(a, b));
        assert_eq!(names, ["", "apple", "Banana", "élan", "eleven", "Zebra"]);
    }
}
