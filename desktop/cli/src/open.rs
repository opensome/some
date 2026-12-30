//! Opens songs, videos, and links in the app, which may be open already: then the one that is started
//! here hands them to that one.

use std::{
    env, io,
    path::{self, Path, PathBuf},
    process,
};

use some_core::{Linked, Listed};

use crate::{
    Trouble, computer,
    files::{Form, form},
    search,
    terminal::{give, plain},
};

/// Opens `what` in the app, or only brings that to the front if there is nothing.
pub fn run(what: Vec<PathBuf>) -> Result<(), Trouble> {
    hand(&check(what)?)
}

/// Plays `what` in the app: videos on the whole screen, and music in the small window. If there is nothing,
/// the app picks a song, as it knows which ones the user likes. If it is a name, that is the first song that
/// is found for it, or the first `video`. Files and links say themselves which they are.
pub fn play(what: Vec<PathBuf>, video: bool) -> Result<(), Trouble> {
    // As the app's `handed.rs` knows it.
    let staged = |what: Vec<PathBuf>| [vec!["--play".into()], what].concat();
    let Some(name) = name(&what) else {
        let what = check(what)?;
        if video && what.iter().any(|what| is_music(what)) {
            let why = "this is music, not a video. Its video can be found by its name";
            return Err(Trouble::Misused(why.into()));
        }
        return hand(&staged(what));
    };
    let found = search::first(name, video)?;
    hand(&staged(vec![found.link.into()]))?;
    let by = found.by.map(|by| format!(" by {by}")).unwrap_or_default();
    give(plain(format!("Playing {}{by}", found.title)));
    Ok(())
}

/// Plays a song without a window, and songs like it after it: the one `what` names or links to, or if there
/// is nothing, any that the user likes.
pub fn background(what: &[PathBuf]) -> Result<(), Trouble> {
    let only = || Trouble::Misused("only songs of YouTube Music play in the background".into());
    let mut playing = "Playing a song you like in the background".to_owned();
    let link = match name(what) {
        _ if what.is_empty() => None,
        Some(name) => {
            let found = search::first(name, false)?;
            let by = found.by.map(|by| format!(" by {by}")).unwrap_or_default();
            playing = format!("Playing {}{by} in the background", found.title);
            Some(found.link)
        }
        None => {
            playing = "Playing in the background".into();
            let [link] = what else { return Err(only()) };
            Some(link.to_str().ok_or_else(only)?.to_owned())
        }
    };
    let song = link.map(|link| match Linked::read(&link) {
        Some(Linked::Song(id)) => Ok(id),
        _ => Err(only()),
    });
    let song: Vec<String> = song.transpose()?.into_iter().collect();
    computer::start(&player()?, &song)
        .map_err(|error| Trouble::Failed(format!("couldn't start the player: {error}")))?;
    give(plain(format!("{playing}. `some stop` ends it")));
    Ok(())
}

/// Ends what plays without a window.
pub fn stop() -> Result<(), Trouble> {
    match process::Command::new(player()?).arg("--stop").status() {
        Ok(status) if status.success() => Ok(()),
        Ok(_) => Err(Trouble::Failed("nothing plays in the background".into())),
        Err(error) => Err(Trouble::Failed(format!(
            "couldn't reach the player: {error}"
        ))),
    }
}

fn player() -> Result<PathBuf, Trouble> {
    let player = env::current_exe()
        .ok()
        .and_then(|own| beside(&own, "some-player.exe"));
    player.ok_or_else(|| Trouble::Failed("the player isn't beside this program".into()))
}

/// The name of something to look for that `what` is, word by word, unless it is links or files. A file that
/// isn't there is no name either: something else would play in its place.
fn name(what: &[PathBuf]) -> Option<String> {
    let words: Option<Vec<_>> = what.iter().map(|word| word.to_str()).collect();
    let name = words?.join(" ");
    // A slash can be in a name.
    let is_file = |what: &PathBuf| form(what).is_some() || what.is_file();
    let is_other = name.contains("://") || name.contains('\\');
    let is_other = is_other || what.iter().any(|what| is_link(what) || is_file(what));
    (!is_other && !name.trim().is_empty()).then_some(name)
}

/// Whether the app can open `what` as a link.
fn is_link(what: &Path) -> bool {
    let read = |typed| Linked::read(typed).is_some() || Listed::read(typed).is_some();
    what.to_str().is_some_and(read)
}

/// Whether `what`, which the app can open, is music.
fn is_music(what: &Path) -> bool {
    let link = what.to_str().and_then(|typed| {
        let linked = Linked::read(typed).map(|linked| matches!(linked, Linked::Song(_)));
        linked.or_else(|| Listed::read(typed).map(|listed| listed.music))
    });
    link.unwrap_or_else(|| form(what) == Some(Form::Song))
}

/// Has the app take `what`.
fn hand(what: &[PathBuf]) -> Result<(), Trouble> {
    let app = env::current_exe().ok().and_then(|own| app(&own));
    let app = app.ok_or_else(|| Trouble::Failed("the app isn't beside this program".into()))?;
    computer::start(&app, what).map_err(|error| {
        Trouble::Failed(match error.kind() {
            // Windows starts a program with only so many letters.
            io::ErrorKind::InvalidFilename => "these are too many files to open at once".into(),
            _ => format!("couldn't start the app: {error}"),
        })
    })
}

/// `what` as the app can be told it from anywhere, if that is what it opens.
fn check(what: Vec<PathBuf>) -> Result<Vec<PathBuf>, Trouble> {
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
    beside(own, APP)
}

const APP: &str = "some.exe";

fn beside(own: &Path, name: &str) -> Option<PathBuf> {
    let is_installed = own.file_name()?.eq_ignore_ascii_case(APP);
    let beside = if is_installed { own.parent()? } else { own };
    Some(beside.with_file_name(name)).filter(|program| program.is_file())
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
    fn what_is_neither_a_file_nor_a_link_is_a_name() {
        let name = |what: &[&str]| name(&what.iter().map(PathBuf::from).collect::<Vec<_>>());
        for words in [
            &["an", "example", "song"][..],
            &["an example song"],
            &["one/two"],
            &["song", "no.", "5"],
            &["v2.0"],
            // A folder, as it is where the tests run.
            &["src"],
        ] {
            assert_eq!(name(words), Some(words.join(" ")));
        }
        for other in [
            // It isn't there.
            &["gone.mp3"][..],
            &["example", "gone.MP4"],
            &[r"music\example"],
            &["Cargo.toml"],
            &["https://example.com/a-Video_123"],
            &["youtu.be/a-Video_123"],
            &["example", "https://youtu.be/a-Video_123"],
            &[" "],
        ] {
            assert_eq!(name(other), None, "{other:?}");
        }
    }

    #[test]
    fn files_and_links_say_whether_they_are_music() {
        for (what, music) in [
            ("song.mp3", true),
            ("film.mp4", false),
            ("https://music.youtube.com/watch?v=a-Video_123", true),
            ("https://music.youtube.com/playlist?list=PLa", true),
            ("https://youtu.be/a-Video_123", false),
            ("https://www.youtube.com/playlist?list=PLa", false),
        ] {
            assert_eq!(is_music(Path::new(what)), music, "{what}");
        }
        let song = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../core/tests/data/song.mp3");
        assert!(matches!(play(vec![song], true), Err(Trouble::Misused(_))));
        // That it isn't there matters more.
        let gone = play(vec!["gone.mp3".into()], true);
        assert_eq!(gone, Err(Trouble::Failed("gone.mp3 doesn't exist".into())));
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
