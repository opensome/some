//! Opens songs, videos, and links in the app, which may be open already: then the one that is started
//! here hands them to that one.

use std::{
    env, io,
    path::{self, Path, PathBuf},
    process::{Command, Stdio},
};

use some_core::{Linked, Listed};
use windows::Win32::{
    Foundation::{HANDLE_FLAG_INHERIT, HANDLE_FLAGS, SetHandleInformation},
    System::Console::{GetStdHandle, STD_ERROR_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE},
};

use crate::{
    Trouble,
    files::{Form, form},
};

/// Opens `what` in the app, or only brings that to the front if there is nothing. If it `plays`, videos
/// take the whole screen, and music the small window.
pub fn run(what: Vec<PathBuf>, plays: bool) -> Result<(), Trouble> {
    let mut what = check(what)?;
    if plays {
        // As the app's `handed.rs` knows it.
        what.insert(0, "--play".into());
    }
    let app = env::current_exe().ok().and_then(|own| app(&own));
    let app = app.ok_or_else(|| Trouble::Failed("the app isn't beside this program".into()))?;
    start(&app, &what).map_err(|error| {
        Trouble::Failed(match error.kind() {
            // Windows starts a program with only so many letters.
            io::ErrorKind::InvalidFilename => "these are too many files to open at once".into(),
            _ => format!("couldn't start the app: {error}"),
        })
    })
}

/// `what` as the app can be told it from anywhere, if that is what it opens.
fn check(what: Vec<PathBuf>) -> Result<Vec<PathBuf>, Trouble> {
    let is_link = |what: &Path| {
        let read = |typed| Linked::read(typed).is_some() || Listed::read(typed).is_some();
        what.to_str().is_some_and(read)
    };
    if what.iter().any(|what| is_link(what)) {
        return if what.len() == 1 {
            Ok(what)
        } else {
            Err(Trouble::Misused("a link has to come alone".into()))
        };
    }
    let file = |file: PathBuf| {
        let name = file.display();
        if file.to_str().is_some_and(|name| name.contains("://")) {
            return Err(Trouble::Misused(format!(
                "{name} isn't a link to a video, a song, or a playlist on YouTube"
            )));
        }
        if !file.exists() {
            return Err(Trouble::Failed(format!("{name} doesn't exist")));
        }
        if file.is_dir() || !matches!(form(&file), Some(Form::Song | Form::Video)) {
            return Err(Trouble::Failed(format!("{name} isn't a song or a video")));
        }
        path::absolute(&file).map_err(|error| Trouble::Failed(format!("{name}: {error}")))
    };
    what.into_iter().map(file).collect()
}

/// Where the app is that belongs to the program at `own`: installed, this is bin\some.exe in the app's
/// folder, and built, it is some-cli.exe beside the app.
fn app(own: &Path) -> Option<PathBuf> {
    const APP: &str = "some.exe";
    let is_installed = own.file_name()?.eq_ignore_ascii_case(APP);
    let beside = if is_installed { own.parent()? } else { own };
    Some(beside.with_file_name(APP)).filter(|app| app.is_file())
}

/// Starts `app` with `what`, and leaves it alone.
fn start(app: &Path, what: &[PathBuf]) -> io::Result<()> {
    // The app would keep them open, and whoever reads what this writes would wait for the app to end.
    for which in [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE] {
        // SAFETY: the handles are this process' own, and one that isn't there is refused.
        unsafe {
            if let Ok(handle) = GetStdHandle(which) {
                _ = SetHandleInformation(handle, HANDLE_FLAG_INHERIT.0, HANDLE_FLAGS(0));
            }
        }
    }
    // The app brings itself to the front, or the one that is open already.
    Command::new(app)
        .args(what)
        // Windows lets nobody delete the folder a program is in.
        .current_dir(app.parent().unwrap_or(app))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(drop)
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn only_what_the_app_can_open_is_handed_to_it() {
        let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../core/tests/data");
        let check = |what: &[&str]| check(what.iter().map(PathBuf::from).collect());
        let [song, film] = ["song.mp3", "film.mp4"].map(|name| data.join(name));
        let files = [&song, &film].map(|file| file.to_str().unwrap());
        assert_eq!(check(&files).unwrap().len(), 2);
        assert_eq!(check(&[]), Ok(Vec::new()));
        for link in [
            "https://youtu.be/a-Video_123",
            "https://music.youtube.com/playlist?list=PLa&si=xyz",
        ] {
            assert_eq!(check(&[link]), Ok(vec![link.into()]));
            // The app would leave the rest out.
            for more in [&song.to_string_lossy(), link] {
                assert!(matches!(check(&[link, more]), Err(Trouble::Misused(_))));
            }
        }
        let other = check(&["https://example.com/a-Video_123"]);
        assert!(matches!(other, Err(Trouble::Misused(_))));
        let [gone, text] = ["gone.mp3", "Cargo.toml"].map(|name| check(&[files[0], name]));
        assert_eq!(gone, Err(Trouble::Failed("gone.mp3 doesn't exist".into())));
        let text_isnt = "Cargo.toml isn't a song or a video";
        assert_eq!(text, Err(Trouble::Failed(text_isnt.into())));
    }

    #[test]
    fn the_app_is_found_beside_and_above() {
        let folder = env::temp_dir().join(format!("some-open-{}", std::process::id()));
        fs::create_dir_all(folder.join("bin")).unwrap();
        let own = folder.join("bin/some.exe");
        fs::write(&own, "").unwrap();
        // It never takes itself for the app.
        assert_eq!(app(&own), None);
        let above = folder.join("some.exe");
        fs::write(&above, "").unwrap();
        assert_eq!(app(&own), Some(above.clone()));
        assert_eq!(app(&folder.join("some-cli.exe")), Some(above));
        fs::remove_dir_all(folder).unwrap();
    }
}
