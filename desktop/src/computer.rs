//! What Windows says of this computer and where its user keeps music and videos. Both programs ask for
//! that: the app, and the one for the terminal in `cli/`.

use std::{
    ffi::OsStr,
    io,
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

use some_core::Saving;
use windows::{
    Win32::{
        Foundation::{HANDLE_FLAG_INHERIT, HANDLE_FLAGS, SetHandleInformation},
        Globalization::GetUserDefaultGeoName,
        System::{
            Com::{
                CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
                CoTaskMemFree, CoUninitialize, STGM_READ,
            },
            Console::{GetStdHandle, STD_ERROR_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE},
            Power::{ES_CONTINUOUS, ES_SYSTEM_REQUIRED, SetThreadExecutionState},
            SystemInformation::{ComputerNamePhysicalDnsHostname, GetComputerNameExW},
        },
        UI::Shell::{
            DSFT_DETECT, FOLDERID_MusicLibrary, FOLDERID_VideosLibrary, IShellItem, IShellLibrary,
            SIGDN_FILESYSPATH, ShellLibrary,
        },
    },
    core::{PWSTR, Result},
};

/// Starts `app` with `what`, and leaves it alone.
pub fn start(app: &Path, what: &[impl AsRef<OsStr>]) -> io::Result<()> {
    /// It stays open when whoever started this, such as a browser, ends all it has started.
    const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x0100_0000;
    // The app would keep them open, and whoever reads what this writes would wait for the app to end.
    for which in [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE] {
        // SAFETY: the handles are this process' own, and one that isn't there is refused.
        unsafe {
            if let Ok(handle) = GetStdHandle(which) {
                _ = SetHandleInformation(handle, HANDLE_FLAG_INHERIT.0, HANDLE_FLAGS(0));
            }
        }
    }
    let mut command = Command::new(app);
    // The app brings itself to the front, or the one that is open already.
    command
        .args(what)
        // Windows lets nobody delete the folder a program is in.
        .current_dir(app.parent().unwrap_or(app))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    command.creation_flags(CREATE_BREAKAWAY_FROM_JOB);
    let started = command.spawn().or_else(|_| {
        // Not everybody allows that.
        command.creation_flags(0).spawn()
    });
    started.map(drop)
}

/// Keeps the computer from going to sleep by itself, or lets it again. The screen still turns off.
pub fn keep_awake(awake: bool) {
    let state = match awake {
        true => ES_CONTINUOUS | ES_SYSTEM_REQUIRED,
        false => ES_CONTINUOUS,
    };
    // SAFETY: it only takes what to do.
    unsafe { SetThreadExecutionState(state) };
}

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

/// Where recordings of the screen go: a folder beside the user's videos.
pub fn recordings_folder() -> Option<PathBuf> {
    Some(save_folder(Saving::Video)?.join("Screen recordings"))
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
