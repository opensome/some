//! Sends files or a text to a device on the same network that has Some or LocalSend.

use std::{fs::File, io, path::PathBuf, thread};

use some_core::nearby::{
    Device, End, Failure, Fate, Local, Nearby, Outgoing, Sending, Stage, Transfer,
};

use crate::{
    Trouble,
    nearby::{choose, follow, join, named},
    terminal::{complain, counted},
};

/// Sends what is at `paths`, or the `text` if there is one.
pub fn run(paths: &[PathBuf], text: Option<String>, to: Option<&str>) -> Result<(), Trouble> {
    let files = pick(paths)?;
    if text.as_ref().is_some_and(|text| text.trim().is_empty()) {
        return Err(Trouble::Misused("the text is empty".into()));
    }
    let nearby = join(false)?;
    let device = match to {
        Some(name) => named(&nearby, name)?,
        None => choose(&nearby)?,
    };
    send(&nearby, &device, &files, text)
}

/// The files at `paths`, and all that are in the folders there.
fn pick(paths: &[PathBuf]) -> Result<Vec<Local>, Trouble> {
    let mut files = Vec::new();
    for path in paths {
        let failed = |why: &str| Trouble::Failed(format!("{} {why}", path.display()));
        // Without this one such as "." has no name.
        let whole = std::path::absolute(path).unwrap_or_else(|_| path.clone());
        if !whole.exists() {
            return Err(failed("doesn't exist"));
        }
        let found = Local::at(&whole);
        if found.is_empty() {
            return Err(failed("has no files in it"));
        }
        files.extend(found);
    }
    Ok(files)
}

/// Sends `files` or the `text` to `device` and says how that goes.
fn send(
    nearby: &Nearby,
    device: &Device,
    files: &[Local],
    text: Option<String>,
) -> Result<(), Trouble> {
    let is_text = text.is_some();
    let outgoing = files.iter();
    let outgoing = outgoing.map(|file| Outgoing::file(file.name.clone(), &file.path));
    let outgoing = outgoing.chain(text.map(Outgoing::text));
    let sending = nearby.send(&device.id, outgoing.collect());
    let gone = || Trouble::Failed(format!("{} isn't there anymore", device.name));
    let sending = sending.ok_or_else(gone)?;
    let transfer = thread::scope(|scope| {
        scope.spawn(|| move_all(&sending, files));
        follow(nearby, sending.id())
    });
    let transfer = transfer.ok_or_else(gone)?;
    if transfer.stage == Stage::Ended(End::StoppedHere) {
        // Tells the other side first.
        nearby.hide();
    }
    conclude(&transfer, is_text)
}

/// Waits for the other side to say what it wants of `files`, and sends that.
fn move_all(sending: &Sending, files: &[Local]) {
    for index in sending.answer() {
        // LocalSend can ask for a text as a file, which needs none here.
        let gone = || Err(io::ErrorKind::NotFound.into());
        let file = files.get(index);
        if !sending.send(index, file.map_or_else(gone, |file| File::open(&file.path))) {
            break;
        }
    }
}

/// Says what became of `transfer`, which is of files or of a text.
fn conclude(transfer: &Transfer, is_text: bool) -> Result<(), Trouble> {
    let name = &transfer.device.name;
    let failed = |why: &str| Err(Trouble::Failed(format!("{name} {why}")));
    let Stage::Ended(end) = transfer.stage else {
        unreachable!("it is only over once it has ended");
    };
    match end {
        End::Done => {}
        End::Refused => return failed("declined"),
        End::Busy => return failed("is busy with another transfer"),
        End::Locked => return failed("asks for a PIN, which isn't supported"),
        End::Unreachable => return failed("couldn't be reached"),
        End::Lost => return failed("was lost on the way"),
        End::StoppedThere => return failed("has stopped it"),
        End::Full => return failed("has no room for it"),
        End::StoppedHere => return Err(Trouble::Stopped),
    }
    for file in &transfer.files {
        let Fate::Failed(why) = file.fate else {
            continue;
        };
        let why = match why {
            Failure::Unread => "it couldn't be read, or has changed",
            _ => "the other side couldn't take it",
        };
        complain(&format!("couldn't send {}: {why}", file.name));
    }
    let (arrived, all) = (transfer.arrived(), transfer.files.len());
    let sent = match arrived == all {
        true if is_text => "the text".into(),
        true => counted(all, "file"),
        false => format!("{arrived} of {}", counted(all, "file")),
    };
    eprintln!("Sent {sent} to {name}");
    match transfer.failed() {
        0 => Ok(()),
        _ => Err(Trouble::Said),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use some_core::nearby::Kind;

    #[test]
    fn what_isnt_there_isnt_sent() {
        let gone = pick(&["gone.txt".into()]);
        assert_eq!(gone, Err(Trouble::Failed("gone.txt doesn't exist".into())));
        let here = pick(&[env!("CARGO_MANIFEST_DIR").into()]).unwrap();
        let names: Vec<_> = here.iter().map(|file| &*file.name).collect();
        assert_eq!(names[..2], ["cli/Cargo.toml", "cli/build.rs"]);
    }

    #[test]
    fn the_end_of_a_transfer_is_said() {
        let with = |end| {
            let tablet = Device {
                id: "id".into(),
                name: "Tablet".into(),
                model: None,
                kind: Kind::Phone,
                runs_some: true,
            };
            let transfer = Transfer {
                id: 1,
                device: tablet,
                sending: true,
                stage: Stage::Ended(end),
                files: Vec::new(),
                speed: 0,
            };
            conclude(&transfer, false)
        };
        assert_eq!(with(End::Done), Ok(()));
        assert_eq!(with(End::StoppedHere), Err(Trouble::Stopped));
        let declined = Trouble::Failed("Tablet declined".into());
        assert_eq!(with(End::Refused), Err(declined));
    }
}
