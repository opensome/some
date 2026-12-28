//! The files on this computer: what they are, by their endings, and how new ones are made so that nobody
//! ever finds half of one. Both programs do that, as with `computer.rs`.

use std::{
    fs::{self, File},
    io,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, AtomicU64, Ordering},
};

use some_core::{
    media::{self, Cover, Details, Keep, Make, Media, Work},
    place,
};
use windows::{
    Win32::Storage::FileSystem::{
        GetDiskFreeSpaceExW, REPLACEFILE_IGNORE_MERGE_ERRORS, ReplaceFileW,
    },
    core::{HSTRING, Result},
};

const SONGS: [&str; 18] = [
    "aac", "aif", "aiff", "ape", "flac", "m4a", "mka", "mp3", "mpc", "oga", "ogg", "opus", "spx",
    "wav", "wma", "wv", "m4b", "ac3",
];
const VIDEOS: [&str; 16] = [
    "3gp", "avi", "flv", "m2ts", "m4v", "mkv", "mov", "mp4", "mpeg", "mpg", "mts", "ogv", "ts",
    "vob", "webm", "wmv",
];
const PICTURES: [&str; 4] = ["jpeg", "jpg", "png", "webp"];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Form {
    Song,
    Video,
    Picture,
}

/// What the file at `path` has, by its ending.
pub fn form(path: &Path) -> Option<Form> {
    let ending = path.extension()?.to_str()?.to_ascii_lowercase();
    let is = |list: &[&str]| list.contains(&ending.as_str());
    if is(&SONGS) {
        Some(Form::Song)
    } else if is(&VIDEOS) {
        Some(Form::Video)
    } else {
        is(&PICTURES).then_some(Form::Picture)
    }
}

/// Where files are put together before they are moved to where the user finds them.
pub fn folder_of_parts() -> PathBuf {
    let folder = dirs::cache_dir().filter(|_| !cfg!(test));
    let folder = folder.unwrap_or_else(std::env::temp_dir);
    folder.join("Some").join("parts")
}

/// A file that is put together, and deleted unless it is moved away.
#[derive(Debug, PartialEq, Eq, Hash)]
pub struct PartFile(PathBuf);

impl PartFile {
    /// Its name has the `ending`, for what goes by that, or none if this is empty.
    pub fn new(ending: &str) -> io::Result<Self> {
        let folder = folder_of_parts();
        fs::create_dir_all(&folder)?;
        Ok(Self(folder.join(Self::name()).with_extension(ending)))
    }

    /// One for a file that will be in `folder`. It is on the same drive, if it can be, so that even
    /// a large one is moved there in no time.
    pub fn bound_for(folder: &Path) -> io::Result<Self> {
        if !is_same_drive(folder, &folder_of_parts()) {
            let part = folder.join(format!("{}.part", Self::name()));
            if File::create_new(&part).is_ok() {
                return Ok(Self(part));
            }
        }
        Self::new("")
    }

    fn name() -> String {
        static NUMBER: AtomicU64 = AtomicU64::new(0);
        let number = NUMBER.fetch_add(1, Ordering::Relaxed);
        format!("{}-{number}", std::process::id())
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for PartFile {
    fn drop(&mut self) {
        _ = fs::remove_file(&self.0);
    }
}

/// Whether a file can be moved from `one` folder to the `other` without being copied.
pub fn is_same_drive(one: &Path, other: &Path) -> bool {
    one.components().next() == other.components().next()
}

/// How much room is left for the user where `folder` is or will be, in bytes.
pub fn free_space(folder: &Path) -> Option<u64> {
    let folder = folder.ancestors().find(|folder| folder.is_dir())?;
    let mut free = 0;
    // SAFETY: the path outlives the call.
    let asked = unsafe { GetDiskFreeSpaceExW(&HSTRING::from(folder), Some(&mut free), None, None) };
    asked.ok().map(|()| free)
}

/// Puts the file `new` in the place of the one at `path`, whose name, permissions, and age it takes
/// over. Both have to be on the same drive. Whatever goes wrong, there is a whole file at `path`.
fn replace(path: &Path, new: &Path) -> Result<()> {
    // Without a place for the old one, Windows can lose it halfway.
    let old = new.with_extension("old");
    let [at, by, aside] = [path, new, &old].map(|path| HSTRING::from(path.as_os_str()));
    // SAFETY: the paths live until it returns.
    let replaced = unsafe {
        ReplaceFileW(
            &at,
            &by,
            &aside,
            REPLACEFILE_IGNORE_MERGE_ERRORS,
            None,
            None,
        )
    };
    if replaced.is_err() && !path.exists() {
        _ = fs::rename(&old, path);
    }
    _ = fs::remove_file(old);
    replaced
}

/// Makes the file at `path` say `details`. What it was stays until all of the new one is there.
pub fn correct(path: &Path, details: &Details, cover: Cover) -> media::Result<()> {
    let mut file = File::open(path)?;
    let part = PartFile::bound_for(path.parent().unwrap_or(Path::new(".")))?;
    let mut options = File::options();
    let options = options.read(true).write(true).create(true).truncate(true);
    let mut out = options.open(part.path())?;
    media::correct(&mut file, details, cover, &mut out)?;
    out.sync_all()?;
    drop((file, out));
    replace(path, part.path()).map_err(|error| media::Error::Io(error.into()))
}

/// Writes the video at `path` anew as it is, which puts what is spread over it together. What it was stays
/// until all of the new one is there.
pub fn rewrite(path: &Path, stop: &AtomicBool) -> media::Result<()> {
    let mut file = File::open(path)?;
    let part = PartFile::bound_for(path.parent().unwrap_or(Path::new(".")))?;
    let mut out = File::create(part.path())?;
    let make = Make {
        keep: Keep::All,
        part: None,
    };
    let progress = &|_| {};
    Media::read(&mut file)?.make(&mut file, &make, &mut out, &Work { stop, progress })?;
    out.sync_all()?;
    drop((file, out));
    replace(path, part.path()).map_err(|error| media::Error::Io(error.into()))
}

/// Writes what `make` says of the file at `path`, which `media` was read of, and puts it into `folder`
/// as `name`, or into `elsewhere` if nothing can be written there. Says where it is.
pub fn make(
    path: &Path,
    media: &Media,
    make: &Make,
    folder: &Path,
    name: &str,
    elsewhere: impl FnOnce() -> Option<PathBuf>,
    work: &Work,
) -> media::Result<PathBuf> {
    let mut file = File::open(path)?;
    let part = PartFile::bound_for(folder)?;
    let mut out = File::create(part.path())?;
    media.make(&mut file, make, &mut out, work)?;
    drop(out);
    let ending = media.ending(make.keep);
    let placed = place(part.path(), folder, name, ending).or_else(|error| {
        let folder = elsewhere().ok_or(error)?;
        place(part.path(), &folder, name, ending)
    });
    Ok(placed?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_installer_registers_what_the_app_plays() {
        let script = include_str!("../installer/some.iss");
        let listed = |name: &str| {
            let start = format!("#define {name} \"");
            let line = script.lines().find_map(|line| line.strip_prefix(&start));
            let list = line.expect("it is there").trim_end_matches('"');
            list.split(' ').collect::<Vec<_>>()
        };
        for (name, endings) in [("Songs", &SONGS[..]), ("Videos", &VIDEOS[..])] {
            let mut endings = endings.to_vec();
            endings.sort();
            assert_eq!(listed(name), endings);
        }
    }
}
