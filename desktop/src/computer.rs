//! What Windows says of this computer and where its user keeps music and videos. Both programs ask for
//! that: the app, and the one for the terminal in `cli/`.

use std::path::PathBuf;

use some_core::Saving;
use windows::{
    Win32::{
        Globalization::GetUserDefaultGeoName,
        System::{
            Com::{
                CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
                CoTaskMemFree, CoUninitialize, STGM_READ,
            },
            SystemInformation::{ComputerNamePhysicalDnsHostname, GetComputerNameExW},
        },
        UI::Shell::{
            DSFT_DETECT, FOLDERID_MusicLibrary, FOLDERID_VideosLibrary, IShellItem, IShellLibrary,
            SIGDN_FILESYSPATH, ShellLibrary,
        },
    },
    core::{PWSTR, Result},
};

/// The text in a buffer Windows filled, up to its first zero.
pub fn text(buffer: &[u16]) -> String {
    let end = buffer.iter().position(|letter| *letter == 0);
    String::from_utf16_lossy(&buffer[..end.unwrap_or(buffer.len())])
}

/// What the user calls this computer.
pub fn name() -> String {
    let mut buffer = [0; 256];
    let mut length = buffer.len() as u32;
    let to = Some(PWSTR(buffer.as_mut_ptr()));
    // SAFETY: the length is the buffer's.
    let named = unsafe { GetComputerNameExW(ComputerNamePhysicalDnsHostname, to, &mut length) };
    let name = named.map(|()| text(&buffer)).unwrap_or_default();
    if name.is_empty() {
        "Windows".into()
    } else {
        name
    }
}

/// The country the user is in, such as "TR".
pub fn region() -> String {
    let mut buffer = [0; 16];
    // SAFETY: the binding passes the buffer's length along.
    unsafe { GetUserDefaultGeoName(&mut buffer) };
    let name = text(&buffer);
    // It can be a number too, for a part of the world instead of a country.
    if name.len() == 2 && name.chars().all(|letter| letter.is_ascii_alphabetic()) {
        name
    } else {
        "US".into()
    }
}

/// Lets this thread use the shell, which needs that said, until it is dropped.
pub struct Shell(bool);

impl Shell {
    pub fn enter() -> Self {
        // SAFETY: it only prepares this thread. Where that worked, `drop` undoes it.
        Self(unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok())
    }
}

impl Drop for Shell {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: the thread was prepared by `enter`, and what it used is gone by now.
            unsafe { CoUninitialize() };
        }
    }
}

/// The text Windows made at `text`, which is freed.
///
/// # Safety
///
/// `text` has to be a string that Windows allocated for its caller, or null.
pub unsafe fn taken(text: PWSTR) -> Option<String> {
    if text.is_null() {
        return None;
    }
    // SAFETY: the caller has it from Windows, which ends it with a zero.
    let copy = unsafe { text.to_string() }.ok();
    // SAFETY: nobody else has it.
    unsafe { CoTaskMemFree(Some(text.as_ptr().cast())) };
    copy
}

/// Where songs or videos are saved to: the folder Windows puts what is saved to their library in.
pub fn save_folder(saving: Saving) -> Option<PathBuf> {
    let (id, folder) = match saving {
        Saving::Sound => (FOLDERID_MusicLibrary, dirs::audio_dir as fn() -> _),
        Saving::Video => (FOLDERID_VideosLibrary, dirs::video_dir as _),
    };
    let _shell = Shell::enter();
    // SAFETY: the shell's own objects, used on the thread they were made on.
    let chosen = || unsafe {
        let library: IShellLibrary = CoCreateInstance(&ShellLibrary, None, CLSCTX_INPROC_SERVER)?;
        library.LoadLibraryFromKnownFolder(&id, STGM_READ.0)?;
        let folder: IShellItem = library.GetDefaultSaveFolder(DSFT_DETECT)?;
        Result::Ok(taken(folder.GetDisplayName(SIGDN_FILESYSPATH)?))
    };
    // There is none if the user deleted the library.
    chosen().ok().flatten().map(PathBuf::from).or_else(folder)
}
