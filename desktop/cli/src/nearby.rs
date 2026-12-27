//! This computer among the devices on its network, where it is another one than the app: that may be open
//! and receive something at the same time.

use std::{
    io::IsTerminal,
    thread,
    time::{Duration, Instant},
};

use indicatif::ProgressStyle;
use serde::Serialize;
use some_core::nearby::{Device, Kind, Me, Nearby, Stage, State, Transfer};

use crate::{
    Trouble, computer, is_stopped,
    terminal::{EVERY, ask, columns, give, is_attended, json, plain, waiting},
};

/// How long devices are looked for. After about three seconds every address of the network is asked.
const SEARCH: Duration = Duration::from_secs(12);
/// How long after the first one the others have, to be in the list with it
const OTHERS: Duration = Duration::from_millis(1500);
/// How long no other one may be found for the list to be whole
const QUIET: Duration = Duration::from_secs(3);

const NOBODY: &str =
    "no device was found. Open Some or LocalSend on it, and make sure it is on the same network";

/// Puts this computer on the network, where it refuses whatever is sent to it unless it `takes` that.
pub fn join(takes: bool) -> Result<Nearby, Trouble> {
    let failed = |why: String| Trouble::Failed(format!("couldn't get on the network: {why}"));
    let folder =
        dirs::data_local_dir().ok_or_else(|| failed("there is no folder for it".into()))?;
    let me = Me {
        name: computer::name(),
        // The app is called the same.
        model: "Windows terminal".into(),
        kind: Kind::Computer,
    };
    let nearby = Nearby::new(folder.join("Some").join("terminal"), me);
    let nearby = nearby.map_err(|error| failed(error.to_string()))?;
    if !takes {
        nearby.only_send();
    }
    nearby.show().map_err(|error| failed(error.to_string()))?;
    nearby.look(true);
    Ok(nearby)
}

/// A device as it is given to another program.
#[derive(Serialize)]
struct Shown<'a> {
    name: &'a str,
    model: Option<&'a str>,
    app: &'static str,
}

/// Gives the devices nearby, as JSON if that is wanted.
pub fn list(as_json: bool) -> Result<(), Trouble> {
    let nearby = join(false)?;
    let mut seen = Vec::new();
    let mut last = Instant::now();
    look(&nearby, "Looking for devices nearby".into(), |devices| {
        if devices.len() > seen.len() {
            last = Instant::now();
        }
        seen = devices.to_vec();
        (!seen.is_empty() && last.elapsed() >= QUIET).then_some(())
    })?;
    let shown = seen.iter().map(|device| Shown {
        name: &device.name,
        model: device.model.as_deref(),
        app: if device.runs_some {
            "Some"
        } else {
            "LocalSend"
        },
    });
    let shown: Vec<_> = shown.collect();
    if as_json {
        give(json(&shown));
        return Ok(());
    }
    if shown.is_empty() {
        return Err(Trouble::Failed(NOBODY.into()));
    }
    let rows = shown
        .iter()
        .map(|device| [device.name, device.model.unwrap_or_default(), device.app].map(plain));
    let rows: Vec<_> = rows.collect();
    match std::io::stdout().is_terminal() {
        true => columns(&rows, 0).iter().for_each(give),
        false => rows.iter().for_each(|row| give(row.join("\t"))),
    }
    Ok(())
}

/// Looks for devices until there is what `enough` wants of them, or for as long as is worth it.
fn look<T>(
    nearby: &Nearby,
    message: String,
    mut enough: impl FnMut(&[Device]) -> Option<T>,
) -> Result<Option<T>, Trouble> {
    // The app on this computer is no one to send to.
    let app = dirs::data_local_dir().and_then(|folder| Nearby::id_in(&folder.join("Some")));
    let looking = waiting(message);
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
pub fn named(nearby: &Nearby, name: &str) -> Result<Device, Trouble> {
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
pub fn choose(nearby: &Nearby) -> Result<Device, Trouble> {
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
        if let Some(device) = which(&seen)? {
            return Ok(device);
        }
    }
}

/// Asks which of `devices` it is to be, until that is said. `None` if they are to be looked for again.
fn which(devices: &[Device]) -> Result<Option<Device>, Trouble> {
    loop {
        let line = ask("Send to which one? Its number, or Enter to look again:")?;
        match picked(devices, &line) {
            Ok(device) => return Ok(device.cloned()),
            Err(()) => eprintln!("There is no {line}."),
        }
    }
}

/// Which of `devices` the `line` stands for, by its number or its name, or none if it is empty.
fn picked<'a>(devices: &'a [Device], line: &str) -> Result<Option<&'a Device>, ()> {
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

/// Shows how the transfer `id` goes, and gives it once it has ended.
pub fn follow(nearby: &Nearby, id: u64) -> Option<Transfer> {
    let bar = waiting(String::new());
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
                bar.set_message(match transfer.sending {
                    true => format!("Sending to {}", transfer.device.name),
                    false => format!("Receiving from {}", transfer.device.name),
                });
            }
            bar.set_position(transfer.moved());
        }
        thread::sleep(EVERY);
    };
    bar.finish_and_clear();
    ended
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
        assert_eq!(pick("1"), Ok(Some("Example phone")));
        assert_eq!(pick("example PHONE"), Ok(Some("Example phone")));
        // There aren't that many, but one is called so.
        assert_eq!(pick("7"), Ok(Some("7")));
        assert_eq!(pick(""), Ok(None));
        for line in ["0", "4", "phone"] {
            assert_eq!(pick(line), Err(()), "{line}");
        }
    }
}
