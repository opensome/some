//! Files that come from another device or by a link, until each is where the user finds it. Both programs
//! take them in this way, as with `computer.rs`.

use std::{
    collections::HashMap,
    fs::File,
    io,
    path::{Path, PathBuf},
    sync::{Mutex, PoisonError},
    thread,
};

use some_core::{
    Saving,
    nearby::{Arriving, Receiving},
    place_file,
};

use crate::{
    computer,
    files::{Form, PartFile, folder_of_parts, form, free_space, is_same_drive},
};

/// Where a file that came is now.
#[derive(Clone, Debug, PartialEq)]
pub struct Saved {
    pub path: PathBuf,
    /// What it is, if it went to the user's music or videos
    pub form: Option<Form>,
}

/// Where a file with this `name` goes, unless the user wants all of them in one folder: songs and videos
/// to the user's others, as `form`, and the rest to the downloads.
pub fn destination(name: &str) -> (Option<PathBuf>, Option<Form>) {
    let form = form(Path::new(name)).filter(|_| !name.contains('/'));
    match form {
        Some(Form::Song) => (computer::save_folder(Saving::Sound), form),
        Some(Form::Video) => (computer::save_folder(Saving::Video), form),
        _ => (dirs::download_dir(), None),
    }
}

/// Where a file is put together that goes to `folder` in the end: in `own`, if a large one is moved from
/// there in no time.
pub fn parts_for(folder: Option<PathBuf>, own: &Path) -> PathBuf {
    let elsewhere = folder.filter(|folder| !is_same_drive(folder, own));
    elsewhere.unwrap_or_else(|| own.to_owned())
}

/// Puts the file `part` that came by a link where one called `name` goes, or into the folder for `all`. It
/// is a video or a song if it was `made` here.
pub fn put(
    part: &Path,
    name: &str,
    made: Option<Saving>,
    all: Option<&Path>,
) -> io::Result<PathBuf> {
    let folder = match (all, made) {
        (Some(all), _) => Some(all.to_owned()),
        (None, Some(saving)) => computer::save_folder(saving),
        (None, None) => destination(name).0,
    };
    let folder = folder.ok_or_else(|| io::Error::other("there is no folder for it"))?;
    let path = place_file(part, &folder, name)?;
    if made.is_none() {
        mark(&path);
    }
    Ok(path)
}

/// Has Windows know that the file at `path` came from the internet, as browsers do: it then looks at a
/// program before it runs. Not every drive can hold that.
fn mark(path: &Path) {
    let mut stream = path.as_os_str().to_owned();
    stream.push(":Zone.Identifier");
    // Not from where: the file may be given to somebody else.
    if let Err(error) = std::fs::write(stream, "[ZoneTransfer]\r\nZoneId=3\r\n") {
        log::warn!("couldn't mark a download: {error}");
    }
}

/// The folders that came with one transfer, by what they are called there. Each is put in a new one,
/// so that nothing gets mixed up with what is in a folder of that name already.
#[derive(Default)]
struct Folders {
    made: Mutex<HashMap<String, PathBuf>>,
    /// Where everything goes, if the user has said so
    all: Option<PathBuf>,
}

impl Folders {
    /// Where the folder `name` is, which is made in `within` when its first file comes.
    fn of(&self, name: &str, within: &Path) -> io::Result<PathBuf> {
        let mut made = self.made.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(folder) = made.get(name) {
            return Ok(folder.clone());
        }
        std::fs::create_dir_all(within)?;
        let mut number = 1;
        let folder = loop {
            let folder = within.join(match number {
                1 => name.to_owned(),
                _ => format!("{name} ({number})"),
            });
            match std::fs::create_dir(&folder) {
                Ok(()) => break folder,
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => number += 1,
                Err(error) => return Err(error),
            }
        };
        made.insert(name.to_owned(), folder.clone());
        Ok(folder)
    }

    /// Puts the file `part` where one goes that came as `name`: a folder stays together among the
    /// downloads, whatever is in it.
    fn place(&self, part: &Path, name: &str) -> io::Result<Saved> {
        let nowhere = || io::Error::other("there is no folder for it");
        let Some((folder, inside)) = name.split_once('/') else {
            let (folder, form) = match &self.all {
                Some(all) => (Some(all.clone()), None),
                None => destination(name),
            };
            let path = place_file(part, &folder.ok_or_else(nowhere)?, name)?;
            return Ok(Saved { path, form });
        };
        let within = self.all.clone().or_else(dirs::download_dir);
        let folder = self.of(folder, &within.ok_or_else(nowhere)?)?;
        let (folder, name) = match inside.rsplit_once('/') {
            Some((inner, name)) => (folder.join(inner), name),
            None => (folder, inside),
        };
        Ok(Saved {
            path: place_file(part, &folder, name)?,
            form: None,
        })
    }
}

/// Saves what comes with `receiving` until it has ended, all of it in one folder if there is one for
/// `all`, and gives `saved` each file that is there with its place among them.
pub fn receive(receiving: &Receiving, all: Option<PathBuf>, saved: impl Fn(usize, Saved) + Sync) {
    let folders = Folders {
        all,
        ..Folders::default()
    };
    thread::scope(|scope| {
        while let Some(arriving) = receiving.next() {
            let (saved, folders) = (&saved, &folders);
            scope.spawn(move || {
                let result = save(&arriving, folders);
                arriving.end(result.map(|file| saved(arriving.index(), file)));
            });
        }
    });
}

fn save(arriving: &Arriving, folders: &Folders) -> io::Result<Saved> {
    // It isn't seen where it goes before all of it is there.
    let part = PartFile::new("")?;
    arriving.write(File::create(part.path())?)?;
    folders.place(part.path(), arriving.name())
}

/// The least room there is on the way of files with these `names`, which go to `all` if there is one.
pub fn room_for(names: &[String], all: Option<&Path>) -> Option<u64> {
    let mut folders: Vec<_> = match all {
        Some(all) => vec![all.to_owned()],
        None => names
            .iter()
            .filter_map(|name| destination(name).0)
            .collect(),
    };
    folders.push(folder_of_parts());
    folders.sort();
    folders.dedup();
    let room = folders.iter().filter_map(|folder| free_space(folder));
    room.min()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_go_where_they_are_looked_for() {
        assert_eq!(destination("Example.MP3").1, Some(Form::Song));
        assert_eq!(destination("Example.mkv").1, Some(Form::Video));
        for name in ["Example.jpg", "Example", ".mp3", "Folder/Example.mp3"] {
            assert_eq!(destination(name), (dirs::download_dir(), None), "{name}");
        }
    }

    #[test]
    fn a_file_is_marked_as_from_the_internet() {
        let file = std::env::temp_dir().join(format!("some-marked-{}.txt", std::process::id()));
        std::fs::write(&file, "example").unwrap();
        mark(&file);
        let mut stream = file.clone().into_os_string();
        stream.push(":Zone.Identifier");
        assert!(
            std::fs::read_to_string(stream)
                .unwrap()
                .contains("ZoneId=3")
        );
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "example");
        std::fs::remove_file(file).unwrap();
    }

    #[test]
    fn a_folder_that_came_is_a_new_one() {
        let within = std::env::temp_dir().join(format!("some-arrivals-{}", std::process::id()));
        std::fs::create_dir_all(within.join("Example (2)")).unwrap();
        let named = |folders: &Folders, name| {
            let folder = folders.of(name, &within).unwrap();
            folder.file_name().unwrap().to_owned()
        };
        let folders = Folders::default();
        assert_eq!(named(&folders, "Example"), "Example");
        assert_eq!(named(&folders, "Example"), "Example");
        assert_eq!(named(&folders, "Other"), "Other");
        assert_eq!(named(&Folders::default(), "Example"), "Example (3)");
        std::fs::remove_dir_all(within).unwrap();
    }

    #[test]
    fn all_of_it_can_go_to_one_folder() {
        let all = std::env::temp_dir().join(format!("some-one-folder-{}", std::process::id()));
        let folders = Folders {
            all: Some(all.clone()),
            ..Folders::default()
        };
        let place = |name| {
            let part = PartFile::new("").unwrap();
            std::fs::write(part.path(), "example").unwrap();
            let Saved { path, form } = folders.place(part.path(), name).unwrap();
            assert_eq!(form, None, "nobody looks for it in the library");
            path.strip_prefix(&all).unwrap().to_owned()
        };
        assert_eq!(place("Example.mp3"), Path::new("Example.mp3"));
        assert_eq!(
            place("Folder/in/Example.mp3"),
            Path::new(r"Folder\in\Example.mp3")
        );
        std::fs::remove_dir_all(all).unwrap();
    }
}
