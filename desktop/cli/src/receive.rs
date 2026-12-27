//! Takes what a device on the same network sends: files, which are saved where the app does, or a text.

use std::{
    io::IsTerminal,
    path::{Path, PathBuf},
    sync::{Mutex, PoisonError},
    thread,
};

use indicatif::DecimalBytes;
use some_core::nearby::{
    Device, End, Failure, Fate, Nearby, Offer, Receiving, Stage, State, Text, Transfer,
};

use crate::{
    Trouble,
    arrivals::{self, room_for},
    is_stopped,
    nearby::{follow, join},
    terminal::{EVERY, ask, complain, counted, give, is_attended, plain, waiting},
};

/// The most files of an offer that are named
const NAMED: usize = 10;

/// Waits until something comes, and saves files in `dir` or else where the app does. The user is asked
/// about them first, unless `yes` was said before.
pub fn run(dir: Option<PathBuf>, yes: bool) -> Result<(), Trouble> {
    if !yes && !is_attended() {
        let what = "nobody can be asked here. Take whatever comes with --yes";
        return Err(Trouble::Misused(what.into()));
    }
    if let Some(dir) = dir.as_ref().filter(|dir| dir.is_file()) {
        let what = format!("{} is a file, not a folder", dir.display());
        return Err(Trouble::Misused(what));
    }
    let dir = dir.map(std::path::absolute).transpose();
    let dir = dir.map_err(|error| Trouble::Failed(error.to_string()))?;
    let nearby = join(true)?;
    let took = take(&nearby, dir, yes);
    // The other side still has to hear that all of it is here.
    nearby.hide();
    took
}

fn take(nearby: &Nearby, dir: Option<PathBuf>, yes: bool) -> Result<(), Trouble> {
    let wait = || {
        waiting(format!(
            "Waiting for something to be sent to {} (Ctrl+C to stop)",
            nearby.name()
        ))
    };
    let mut bar = wait();
    loop {
        if is_stopped() {
            bar.finish_and_clear();
            return Err(Trouble::Stopped);
        }
        let State {
            offline,
            offer,
            texts,
            ..
        } = nearby.state().1;
        if offline {
            bar.finish_and_clear();
            return Err(Trouble::Failed("this computer isn't on a network".into()));
        }
        if let Some(text) = texts.first() {
            bar.finish_and_clear();
            nearby.close_text(&text.id);
            read_out(text);
            return Ok(());
        }
        let Some(offer) = offer else {
            thread::sleep(EVERY);
            continue;
        };
        bar.finish_and_clear();
        if wants(nearby, &offer, dir.as_deref(), yes)? {
            match nearby.accept(&offer.id) {
                Some(receiving) => return save(nearby, &receiving, &offer.from, dir),
                None => eprintln!("{} has taken it back", plain(&offer.from.name)),
            }
        }
        bar = wait();
    }
}

/// Gives a text that came.
fn read_out(text: &Text) {
    eprintln!("From {}:", plain(&text.from.name));
    let is_shown = std::io::stdout().is_terminal();
    for line in text.text.lines() {
        // What somebody else has written doesn't get to do anything to the terminal.
        match is_shown {
            true => give(plain(line)),
            false => give(line),
        }
    }
}

/// Whether the user takes `offer`. It is refused if not.
fn wants(nearby: &Nearby, offer: &Offer, dir: Option<&Path>, yes: bool) -> Result<bool, Trouble> {
    let (name, size) = (plain(&offer.from.name), offer.size());
    eprintln!(
        "{name} wants to send {}, {}:",
        counted(offer.files.len(), "file"),
        DecimalBytes(size)
    );
    for file in offer.files.iter().take(NAMED) {
        eprintln!("  {}  {}", plain(&file.name), DecimalBytes(file.size));
    }
    if offer.files.len() > NAMED {
        eprintln!("  and {} more", offer.files.len() - NAMED);
    }
    let names: Vec<_> = offer.files.iter().map(|file| file.name.clone()).collect();
    let room = room_for(&names, dir);
    if let Some(room) = room.filter(|room| *room < size) {
        nearby.refuse(&offer.id);
        let what = format!("there is only room for {} here", DecimalBytes(room));
        return Err(Trouble::Failed(what));
    }
    let takes = yes || agrees(&ask("Take them? [y/N]")?);
    if !takes {
        nearby.refuse(&offer.id);
    }
    Ok(takes)
}

fn agrees(line: &str) -> bool {
    ["y", "yes"].contains(&&*line.to_lowercase())
}

/// Saves what comes with `receiving` and gives where each file is.
fn save(
    nearby: &Nearby,
    receiving: &Receiving,
    from: &Device,
    dir: Option<PathBuf>,
) -> Result<(), Trouble> {
    let saved = Mutex::new(Vec::new());
    let transfer = thread::scope(|scope| {
        scope.spawn(|| {
            arrivals::receive(receiving, dir, |index, file| {
                let mut saved = saved.lock().unwrap_or_else(PoisonError::into_inner);
                saved.push((index, file.path));
            });
        });
        follow(nearby, receiving.id())
    });
    let mut saved = saved.into_inner().unwrap_or_else(PoisonError::into_inner);
    saved.sort();
    for (_, path) in &saved {
        give(path.display());
    }
    let gone = || Trouble::Failed(format!("{} was lost on the way", plain(&from.name)));
    let transfer = transfer.ok_or_else(gone)?;
    conclude(&transfer)
}

/// Says what became of `transfer`.
fn conclude(transfer: &Transfer) -> Result<(), Trouble> {
    let name = plain(&transfer.device.name);
    let failed = |why: String| Err(Trouble::Failed(why));
    match transfer.stage {
        Stage::Ended(End::StoppedHere) => return Err(Trouble::Stopped),
        Stage::Ended(End::StoppedThere) => return failed(format!("{name} has stopped it")),
        Stage::Ended(End::Full) => return failed("there is no room left for it here".into()),
        Stage::Ended(End::Done) => {}
        _ => return failed(format!("{name} was lost on the way")),
    }
    for file in &transfer.files {
        let Fate::Failed(why) = file.fate else {
            continue;
        };
        let why = match why {
            Failure::Unsaved => "it couldn't be saved here",
            Failure::Damaged => "it came damaged",
            _ => "it didn't come",
        };
        complain(&format!("couldn't receive {}: {why}", plain(&file.name)));
    }
    let (arrived, all) = (transfer.arrived(), counted(transfer.count(), "file"));
    match transfer.failed() {
        0 => {
            eprintln!("Received {all} from {name}");
            Ok(())
        }
        _ => {
            eprintln!("Received {arrived} of {all} from {name}");
            Err(Trouble::Said)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_yes_is_one() {
        assert!(["y", "Y", "yes"].into_iter().all(agrees));
        assert!(!["", "n", "no", "yep"].into_iter().any(agrees));
    }
}
