//! Sends files to a device on the same network that has Some or LocalSend.

use std::{
    fs::File,
    io::{self, BufRead, Write},
    path::PathBuf,
    sync::atomic::Ordering,
    thread,
    time::{Duration, Instant},
};

use console::Term;
use indicatif::{ProgressBar, ProgressStyle};
use some_core::nearby::{
    Device, End, Failure, Fate, Kind, Local, Me, Nearby, Outgoing, Sending, Stage, State, Transfer,
};

use crate::{ASKING, Trouble, complain, computer, is_stopped};

/// How long devices are looked for. After about three seconds every address of the network is asked.
const SEARCH: Duration = Duration::from_secs(12);
/// How long after the first one the others have, to be in the list with it
const OTHERS: Duration = Duration::from_millis(1500);
/// How often it is looked at what goes on
const EVERY: Duration = Duration::from_millis(100);

const NOBODY: &str =
    "no device was found. Open Some or LocalSend on it, and make sure it is on the same network";

pub fn run(paths: &[PathBuf], to: Option<&str>) -> Result<(), Trouble> {
    let files = pick(paths)?;
    let nearby = join()?;
    let device = match to {
        Some(name) => named(&nearby, name)?,
        None => choose(&nearby)?,
    };
    send(&nearby, &device, &files)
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

/// Puts this computer on the network. It is another device there than the app, which may be open and
/// receive something at the same time.
fn join() -> Result<Nearby, Trouble> {
    let failed = |why: String| Trouble::Failed(format!("couldn't get on the network: {why}"));
    let folder =
        dirs::data_local_dir().ok_or_else(|| failed("there is no folder for it".into()))?;
    let me = Me {
        name: computer::name(),
        model: "Windows".into(),
        kind: Kind::Computer,
    };
    let nearby = Nearby::new(folder.join("Some").join("terminal"), me);
    let nearby = nearby.map_err(|error| failed(error.to_string()))?;
    nearby.only_send();
    nearby.show().map_err(|error| failed(error.to_string()))?;
    nearby.look(true);
    Ok(nearby)
}

/// Whether there is somebody to look at what this writes, and to answer it.
fn is_attended() -> bool {
    Term::stderr().is_term() && io::IsTerminal::is_terminal(&io::stdin())
}

/// Looks for devices until there is what `enough` wants of them, or for as long as is worth it.
fn look<T>(
    nearby: &Nearby,
    message: String,
    mut enough: impl FnMut(&[Device]) -> Option<T>,
) -> Result<Option<T>, Trouble> {
    // The app on this computer is no one to send to.
    let app = dirs::data_local_dir().and_then(|folder| Nearby::id_in(&folder.join("Some")));
    let looking = ProgressBar::new_spinner().with_message(message);
    looking.enable_steady_tick(EVERY);
    let start = Instant::now();
    let found = loop {
        if is_stopped() {
            break Err(Trouble::Stopped);
        }
        let State {
            offline, devices, ..
        } = nearby.state().1;
        if offline {
            break Err(Trouble::Failed("this computer isn't on a network".into()));
        }
        let mut others = devices;
        others.retain(|device| Some(&device.id) != app.as_ref());
        let found = enough(&others);
        if found.is_some() || start.elapsed() >= SEARCH {
            break Ok(found);
        }
        thread::sleep(EVERY);
    };
    looking.finish_and_clear();
    found
}

/// The device called `name`, whatever its letters' case.
fn named(nearby: &Nearby, name: &str) -> Result<Device, Trouble> {
    let mut seen = Vec::new();
    let found = look(nearby, format!("Looking for {name}"), |devices| {
        seen = devices.to_vec();
        let called: Vec<_> = devices.iter().filter(|it| is_called(it, name)).collect();
        (!called.is_empty()).then(|| called.into_iter().cloned().collect::<Vec<_>>())
    })?;
    match found.as_deref() {
        Some([device]) => Ok(device.clone()),
        Some(_) => Err(Trouble::Failed(format!(
            "more than one device is called {name}. Leave out --to and pick one"
        ))),
        None if seen.is_empty() => Err(Trouble::Failed(NOBODY.into())),
        None => Err(Trouble::Failed(format!(
            "{name} wasn't found. Nearby: {}",
            names(&seen)
        ))),
    }
}

fn is_called(device: &Device, name: &str) -> bool {
    device.name.to_lowercase() == name.trim().to_lowercase()
}

fn names(devices: &[Device]) -> String {
    let names: Vec<_> = devices.iter().map(|device| &*device.name).collect();
    names.join(", ")
}

/// Has the user pick one of the devices that are found.
fn choose(nearby: &Nearby) -> Result<Device, Trouble> {
    loop {
        let mut first = None;
        let mut seen = Vec::new();
        look(nearby, "Looking for devices nearby".into(), |devices| {
            seen = devices.to_vec();
            if seen.is_empty() {
                return None;
            }
            let first = *first.get_or_insert_with(Instant::now);
            (first.elapsed() >= OTHERS).then_some(())
        })?;
        if seen.is_empty() {
            return Err(Trouble::Failed(NOBODY.into()));
        }
        if !is_attended() {
            let what = format!("name the device with --to. Nearby: {}", names(&seen));
            return Err(Trouble::Misused(what));
        }
        for (index, device) in seen.iter().enumerate() {
            let model = device.model.as_ref().map(|model| format!(" ({model})"));
            eprintln!(
                "{:>3}  {}{}",
                index + 1,
                device.name,
                model.unwrap_or_default()
            );
        }
        if let Some(device) = ask(&seen)? {
            return Ok(device);
        }
    }
}

/// Asks which of `devices` it is to be, until that is said. `None` if they are to be looked for again.
fn ask(devices: &[Device]) -> Result<Option<Device>, Trouble> {
    loop {
        eprint!("Send to which one? Its number, or Enter to look again: ");
        _ = io::stderr().flush();
        let mut line = String::new();
        ASKING.store(true, Ordering::Relaxed);
        let read = io::stdin().lock().read_line(&mut line);
        ASKING.store(false, Ordering::Relaxed);
        // Ctrl+Z says that nothing more will come.
        if read.is_err() || line.is_empty() {
            return Err(Trouble::Stopped);
        }
        match picked(devices, &line) {
            Ok(device) => return Ok(device.cloned()),
            Err(()) => eprintln!("There is no {}.", line.trim()),
        }
    }
}

/// Which of `devices` the `line` stands for, by its number or its name, or none if it is empty.
fn picked<'a>(devices: &'a [Device], line: &str) -> Result<Option<&'a Device>, ()> {
    let line = line.trim();
    if line.is_empty() {
        return Ok(None);
    }
    let number = line
        .parse()
        .ok()
        .and_then(|number: usize| number.checked_sub(1));
    let device = number.and_then(|index| devices.get(index));
    let device = device.or_else(|| devices.iter().find(|device| is_called(device, line)));
    device.map(Some).ok_or(())
}

/// Sends `files` to `device` and says how that goes.
fn send(nearby: &Nearby, device: &Device, files: &[Local]) -> Result<(), Trouble> {
    let outgoing = files.iter();
    let outgoing = outgoing.map(|file| Outgoing::file(file.name.clone(), &file.path));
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
    conclude(&transfer)
}

/// Waits for the other side to say what it wants of `files`, and sends that.
fn move_all(sending: &Sending, files: &[Local]) {
    for index in sending.answer() {
        if !sending.send(index, File::open(&files[index].path)) {
            break;
        }
    }
}

/// Shows how the transfer `id` goes, and gives it once it has ended.
fn follow(nearby: &Nearby, id: u64) -> Option<Transfer> {
    let bar = ProgressBar::new_spinner();
    bar.enable_steady_tick(EVERY);
    let mut is_moving = false;
    let ended = loop {
        let transfers = nearby.state().1.transfers;
        let Some(transfer) = transfers.into_iter().find(|transfer| transfer.id == id) else {
            break None;
        };
        if transfer.has_ended() {
            break Some(transfer);
        }
        if is_stopped() {
            nearby.stop(id);
        }
        if transfer.stage == Stage::Asking {
            bar.set_message(format!("Waiting for {} to accept", transfer.device.name));
        } else {
            if !is_moving {
                is_moving = true;
                let style = ProgressStyle::with_template(
                    "{wide_msg} {bar:24} {decimal_bytes} of {decimal_total_bytes}",
                );
                bar.set_style(style.expect("the template is right"));
                bar.set_length(transfer.size());
                bar.set_message(format!("Sending to {}", transfer.device.name));
            }
            bar.set_position(transfer.moved());
        }
        thread::sleep(EVERY);
    };
    bar.finish_and_clear();
    ended
}

fn files(count: usize) -> String {
    match count {
        1 => "1 file".into(),
        _ => format!("{count} files"),
    }
}

/// Says what became of `transfer`.
fn conclude(transfer: &Transfer) -> Result<(), Trouble> {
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
        true => files(all),
        false => format!("{arrived} of {}", files(all)),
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

    fn device(name: &str) -> Device {
        Device {
            id: name.into(),
            name: name.into(),
            model: None,
            kind: Kind::Phone,
            runs_some: true,
        }
    }

    #[test]
    fn a_device_is_picked_by_its_number_or_its_name() {
        let devices = ["Example phone", "7", "Tablet"].map(device);
        let pick = |line| picked(&devices, line).map(|it| it.map(|device| &*device.name));
        assert_eq!(pick("1\r\n"), Ok(Some("Example phone")));
        assert_eq!(pick("example PHONE\n"), Ok(Some("Example phone")));
        // There aren't that many, but one is called so.
        assert_eq!(pick("7\n"), Ok(Some("7")));
        assert_eq!(pick("\r\n"), Ok(None));
        for line in ["0\n", "4\n", "phone\n"] {
            assert_eq!(pick(line), Err(()), "{line}");
        }
    }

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
            conclude(&Transfer {
                id: 1,
                device: device("Tablet"),
                sending: true,
                stage: Stage::Ended(end),
                files: Vec::new(),
                speed: 0,
            })
        };
        assert_eq!(with(End::Done), Ok(()));
        assert_eq!(with(End::StoppedHere), Err(Trouble::Stopped));
        let declined = Trouble::Failed("Tablet declined".into());
        assert_eq!(with(End::Refused), Err(declined));
    }
}
