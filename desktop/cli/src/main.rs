//! Some from the terminal. It does one thing with the shared core and ends, whether the app is open or
//! not.

#[path = "../../src/computer.rs"]
mod computer;
mod download;
#[path = "../../src/files.rs"]
#[allow(dead_code, reason = "the app needs more of it")]
mod files;
mod online;
mod search;
mod send;
mod terminal;

use std::{
    path::PathBuf,
    process::ExitCode,
    sync::atomic::{AtomicBool, Ordering},
};

use clap::{Parser, Subcommand};

use download::{How, Link};
use terminal::complain;

/// What a program ends with that Ctrl+C has stopped
const STOPPED: u8 = 130;
/// What it ends with if it was called in a way that it can't follow, as clap does
const MISUSED: u8 = 2;

const LINKS: &str = "\
Examples:
  some download \"https://www.youtube.com/watch?v=VIDEO\"
  some download --quality 720 \"https://www.youtube.com/playlist?list=PLAYLIST\"
  some download --music \"https://youtu.be/VIDEO\" --dir .

Links to YouTube Music are saved as music, others as videos in the quality set in the app.
What is there already isn't downloaded again, so a playlist that was stopped goes on where it was.
Put links in quotes: many have an & in them, which means something else to the terminal.";

const WORDS: &str = "\
Examples:
  some search example video
  some search --music \"example song\"
  some search --playlists example --limit 30 --json

In a terminal it asks which of them to download. Otherwise each line has the link,
the title, whose it is, and its length, with tabs between them.";

const FILES: &str = "\
Examples:
  some send photo.jpg
  some send *.pdf \"My folder\" --to \"My phone\"

The other device needs Some or LocalSend, open on the same network.";

/// Download from YouTube and YouTube Music, and send files to the devices nearby
#[derive(Parser)]
#[command(
    name = "some",
    bin_name = "some",
    version,
    after_help = "Report a problem: https://github.com/opensome/some/issues"
)]
struct Arguments {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Save videos, songs, albums, and playlists to this computer
    #[command(arg_required_else_help = true, after_help = LINKS)]
    Download {
        /// Links to videos, songs, albums, or playlists
        #[arg(value_name = "LINK", required = true, value_parser = Link::read)]
        links: Vec<Link>,

        /// Save only the sound of videos, as music
        #[arg(short, long)]
        music: bool,

        #[command(flatten)]
        how: How,
    },
    /// Look for videos, songs, albums, and playlists to download
    #[command(arg_required_else_help = true, after_help = WORDS)]
    Search(search::Search),
    /// Send files and folders to a device on the same network
    #[command(arg_required_else_help = true, after_help = FILES)]
    Send {
        /// Files or folders to send
        #[arg(value_name = "FILE", required = true)]
        files: Vec<PathBuf>,

        /// The name of the device, which is asked for otherwise
        #[arg(short, long, value_name = "DEVICE")]
        to: Option<String>,
    },
}

/// Why it ends without having done what it was asked for.
#[derive(Debug, PartialEq, Eq)]
enum Trouble {
    /// It has to be called in another way.
    Misused(String),
    Failed(String),
    /// What went wrong was said already.
    Said,
    /// The user has stopped it.
    Stopped,
}

/// Set once the user has pressed Ctrl+C.
static STOP: AtomicBool = AtomicBool::new(false);
/// Whether the user is being asked something. Ctrl+C doesn't end the waiting for a line.
static ASKING: AtomicBool = AtomicBool::new(false);

fn is_stopped() -> bool {
    STOP.load(Ordering::Relaxed)
}

fn main() -> ExitCode {
    // The Windows terminals leave names such as *.jpg as they are.
    let arguments = Arguments::parse_from(wild::args_os());
    let listening = ctrlc::set_handler(|| {
        // What goes on is ended properly, unless there is nothing or the user can't wait for that.
        if STOP.swap(true, Ordering::Relaxed) || ASKING.load(Ordering::Relaxed) {
            std::process::exit(STOPPED.into());
        }
    });
    if let Err(error) = listening {
        complain(&format!("Ctrl+C will leave things behind: {error}"));
    }
    let done = match arguments.command {
        Command::Download { links, music, how } => download::run(&links, music, &how),
        Command::Search(search) => search::run(&search),
        Command::Send { files, to } => send::run(&files, to.as_deref()),
    };
    let (what, code) = match done {
        Ok(()) => return ExitCode::SUCCESS,
        Err(Trouble::Misused(what)) => (what, MISUSED),
        Err(Trouble::Failed(what)) => (what, 1),
        Err(Trouble::Said) => return ExitCode::FAILURE,
        Err(Trouble::Stopped) => return STOPPED.into(),
    };
    complain(&what);
    code.into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::{CommandFactory, error::ErrorKind};

    fn read(line: &str) -> Result<Command, ErrorKind> {
        let read = Arguments::try_parse_from(line.split(' '));
        read.map(|read| read.command).map_err(|error| error.kind())
    }

    #[test]
    fn what_can_be_asked_for_fits_together() {
        Arguments::command().debug_assert();
    }

    #[test]
    fn options_can_come_before_and_after() {
        for line in [
            "some download -m youtu.be/a-Video_123 youtu.be/a-Video_124 -d here",
            "some download youtu.be/a-Video_123 --music --dir here youtu.be/a-Video_124",
        ] {
            let Ok(Command::Download { links, music, how }) = read(line) else {
                panic!("{line}");
            };
            assert_eq!((links.len(), music), (2, true));
            assert_eq!(how.dir, Some("here".into()));
        }
    }

    #[test]
    fn what_makes_no_sense_isnt_begun() {
        let error = |line| read(line).err();
        let link = "some download https://example.com/watch?v=a-Video_123";
        assert_eq!(error(link), Some(ErrorKind::ValueValidation));
        assert_eq!(error("some uplaod"), Some(ErrorKind::InvalidSubcommand));
        let help = ErrorKind::DisplayHelpOnMissingArgumentOrSubcommand;
        for line in ["some", "some download", "some search", "some send"] {
            assert_eq!(error(line), Some(help), "{line}");
        }
    }
}
