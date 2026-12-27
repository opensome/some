//! What is on this device and can be sent.

use std::{
    fs::DirEntry,
    path::{Path, PathBuf},
};

use super::Outgoing;

/// A file that is picked to be sent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Local {
    /// What the other side calls it, with `/` between the folders it is in
    pub name: String,
    pub path: PathBuf,
    pub size: u64,
}

impl Local {
    /// The file at `path`, or all that are in the folder there. There are none if it is gone.
    pub fn at(path: &Path) -> Vec<Self> {
        let mut found = Vec::new();
        if let Some(name) = path.file_name() {
            look_into(path, name.to_string_lossy().into(), &mut found);
        }
        found
    }
}

impl Outgoing {
    /// The file at `path` called `name`, as it is now. One that is gone fails when it is sent.
    pub fn file(name: String, path: &Path) -> Self {
        let about = path.metadata().ok();
        Self {
            name,
            size: about.as_ref().map_or(0, |about| about.len()),
            modified: about.and_then(|about| about.modified().ok()),
            text: None,
        }
    }
}

/// Puts the file at `path`, whose name is `name`, or those in the folder there into `found`.
fn look_into(path: &Path, name: String, found: &mut Vec<Local>) {
    let Ok(about) = path.metadata() else {
        return;
    };
    if !about.is_dir() {
        return found.push(Local {
            name,
            path: path.to_owned(),
            size: about.len(),
        });
    }
    let Ok(inside) = path.read_dir() else {
        return;
    };
    // A link could lead back to where it is.
    let is_link = |entry: &DirEntry| entry.file_type().is_ok_and(|it| it.is_symlink());
    let mut inside: Vec<_> = inside.flatten().filter(|entry| !is_link(entry)).collect();
    inside.sort_by_key(DirEntry::file_name);
    for entry in inside {
        let name = format!("{name}/{}", entry.file_name().to_string_lossy());
        look_into(&entry.path(), name, found);
    }
}
