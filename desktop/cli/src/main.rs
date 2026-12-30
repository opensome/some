//! Some from the terminal. It does one thing with the shared core, or has the app open something, and
//! ends, whether the app is open or not.

#[path = "../../src/arrivals.rs"]
mod arrivals;
#[path = "../../src/computer.rs"]
mod computer;
mod download;
#[path = "../../src/files.rs"]
mod files;
mod identify;
mod links;
mod media;
#[path = "../../src/microphone.rs"]
mod microphone;
mod nearby;
mod online;
mod open;
mod receive;
mod search;
mod send;
mod tags;
mod terminal;

use std::{
    path::PathBuf,
    process::ExitCode,
    sync::atomic::{AtomicBool, Ordering},
};

use clap::{Parser, Subcommand};

use download::{How, Link};
use media::Sound;
use terminal::complain;

/// What a program ends with that Ctrl+C has stopped
const STOPPED: u8 = 130;
/// What it ends with if it was called in a way that it can't follow, as clap does
const MISUSED: u8 = 2;

const OPENED: &str = "\
Examples:
  some open film.mp4
  some open *.mp3
  some open \"https://youtu.be/VIDEO\"

Songs and videos play, several of them one after the other. A link to a playlist or an album
opens its page. Without anything the app opens, or comes to the front if it is open.";

const PLAYED: &str = "\
Examples:
  some play
  some play example song
  some play --video example film
  some play --background
  some play film.mp4
  some play *.mp3
  some play \"https://www.youtube.com/playlist?list=PLAYLIST\"

Without anything a song plays that you like, or one that YouTube Music suggests if you like none yet.
For a name it is the first song that YouTube Music finds. Songs like it come after it.
Files and links are what `some open` takes. Links to YouTube Music are music, others are videos.
Playlists and albums play from their start.
Put a name in quotes if it has an apostrophe or an &, which mean something else to the terminal.";

const LINKS: &str = "\
Examples:
  some download \"https://www.youtube.com/watch?v=VIDEO\"
  some download --quality 720 \"https://www.youtube.com/playlist?list=PLAYLIST\"
  some download --music \"https://youtu.be/VIDEO\" --dir .
  some download \"https://example.com/large-file.zip\"

Links to YouTube Music are saved as music, other videos in the quality set in the app.
Links of other sites have to lead to a file or a video itself, not to the page it is on.
What is there already isn't downloaded again, so a playlist that was stopped goes on where it was.
So does what comes from another site, if that can do it.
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
  some send --text \"https://example.com\"

The other device needs Some or LocalSend, open on the same network.";

const TAKEN: &str = "\
Examples:
  some receive
  some receive --yes --dir .

It waits until something is sent to this computer from Some or LocalSend, takes that, and ends.
Songs go to your music, videos to your videos, and everything else to your downloads.
A text is only shown.";

const PART: &str = "\
Examples:
  some cut film.mp4 --from 1:02 --to 2:30
  some cut song.mp3 --to 3:15.5 --output short.mp3

Nothing is coded anew, so it is quick and nothing of the quality is lost.
A video starts at the last picture before the time that can be shown on its own.";

const VIDEOS: &str = "\
The new file is beside the video. Nothing is coded anew, so nothing of the quality is lost.";

const SONGS: &str = "\
Examples:
  some tags song.mp3
  some tags song.mp3 --title \"Example song\" --year 2020 --cover cover.jpg
  some tags *.m4a --album \"Example album\" --remove album-artist

Without anything to set or remove it shows what the songs say.
The files themselves are changed, and everything else in them stays as it is.";

/// Download, share, and edit music and videos from the terminal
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
    /// Open songs, videos, or a link in the app
    #[command(after_help = OPENED)]
    Open {
        /// Songs and videos, or one link to YouTube or YouTube Music
        #[arg(value_name = "FILE OR LINK")]
        what: Vec<PathBuf>,
    },
    /// Play in the app at once: videos on the whole screen, music in the small window
    #[command(after_help = PLAYED)]
    Play {
        /// What a song is called, songs or videos, or one link to YouTube or YouTube Music
        #[arg(value_name = "NAME, FILE, OR LINK")]
        what: Vec<PathBuf>,

        /// Look for a video on YouTube, instead of a song on YouTube Music
        #[arg(long, requires = "what")]
        video: bool,

        /// Play a song of YouTube Music and its radio without a window
        #[arg(short, long, conflicts_with = "video")]
        background: bool,
    },
    /// End what plays in the background
    Stop,
    /// Save videos, songs, albums, playlists, and any other file to this computer
    #[command(arg_required_else_help = true, after_help = LINKS)]
    Download {
        /// Links to videos, songs, albums, or playlists on YouTube, or to files and videos of any site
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
    /// Send files, folders, or a text to a device on the same network
    #[command(arg_required_else_help = true, after_help = FILES)]
    Send {
        /// Files or folders to send
        #[arg(value_name = "FILE", required_unless_present = "text")]
        files: Vec<PathBuf>,

        /// A text to send instead, such as a link
        #[arg(long, conflicts_with = "files")]
        text: Option<String>,

        /// The name of the device, which is asked for otherwise
        #[arg(short, long, value_name = "DEVICE")]
        to: Option<String>,
    },
    /// Take files or a text that a device on the same network sends
    #[command(after_help = TAKEN)]
    Receive {
        /// The folder to save everything to, instead of where the app does
        #[arg(short, long, value_name = "FOLDER")]
        dir: Option<PathBuf>,

        /// Take whatever comes without asking
        #[arg(short, long)]
        yes: bool,
    },
    /// List the devices on the same network that have Some or LocalSend open
    Devices {
        /// Give everything as JSON
        #[arg(long)]
        json: bool,
    },
    /// Keep only a part of a song or a video, as a new file
    #[command(arg_required_else_help = true, after_help = PART)]
    Cut(media::Cut),
    /// Save the sound of videos as songs
    #[command(alias = "extract-audio", arg_required_else_help = true, after_help = VIDEOS)]
    ExtractSound {
        /// The videos
        #[arg(value_name = "FILE", required = true)]
        files: Vec<PathBuf>,

        /// Which of its sounds, if a video has more than one, instead of the first
        #[arg(short, long, value_name = "NUMBER", value_parser = track)]
        track: Option<usize>,
    },
    /// Save copies of videos without their sound
    #[command(alias = "remove-audio", arg_required_else_help = true, after_help = VIDEOS)]
    RemoveSound {
        /// The videos
        #[arg(value_name = "FILE", required = true)]
        files: Vec<PathBuf>,
    },
    /// Show or correct what songs say about themselves
    #[command(arg_required_else_help = true, after_help = SONGS)]
    Tags(tags::Tags),
    /// Find out which song is playing nearby, through the microphone
    Identify {
        /// Give it as JSON
        #[arg(long)]
        json: bool,
    },
}

fn track(typed: &str) -> Result<usize, &'static str> {
    let number = typed.parse().ok().filter(|number| *number > 0);
    number.ok_or("it isn't the number of a track, which start at 1")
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
        Command::Open { what } => open::run(what),
        Command::Play {
            what,
            background: true,
            ..
        } => open::background(&what),
        Command::Play { what, video, .. } => open::play(what, video),
        Command::Stop => open::stop(),
        Command::Download { links, music, how } => download::run(&links, music, &how),
        Command::Search(search) => search::run(&search),
        Command::Send { files, text, to } => send::run(&files, text, to.as_deref()),
        Command::Receive { dir, yes } => receive::run(dir, yes),
        Command::Cut(cut) => media::cut(&cut),
        Command::ExtractSound { files, track } => media::sound(&files, Sound::Alone(track)),
        Command::RemoveSound { files } => media::sound(&files, Sound::Gone),
        Command::Tags(tags) => tags::run(&tags),
        Command::Identify { json } => identify::run(json),
        Command::Devices { json } => nearby::list(json),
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
    fn a_name_needs_no_quotes() {
        for (line, wanted) in [
            ("some play an example song", false),
            ("some play --video an example song", true),
            ("some play an example song --video", true),
        ] {
            let Ok(Command::Play { what, video, .. }) = read(line) else {
                panic!("{line}");
            };
            assert_eq!((what.len(), video), (3, wanted), "{line}");
        }
    }

    #[test]
    fn what_makes_no_sense_isnt_begun() {
        let error = |line| read(line).err();
        let link = "some download https://www.youtube.com/@example";
        assert_eq!(error(link), Some(ErrorKind::ValueValidation));
        let missing = ErrorKind::MissingRequiredArgument;
        for line in [
            "some cut film.mp4",
            "some cut --from 1:02",
            "some play --video",
        ] {
            assert_eq!(error(line), Some(missing), "{line}");
        }
        assert_eq!(error("some cut film.mp4 --to 1:02"), None);
        assert_eq!(
            error("some send file.txt --text a"),
            Some(ErrorKind::ArgumentConflict)
        );
        // What PowerShell leaves an empty text out of.
        let empty = Arguments::try_parse_from(["some", "tags", "song.mp3", "--title", ""]);
        assert_eq!(empty.err().unwrap().kind(), ErrorKind::ValueValidation);
        assert_eq!(error("some uplaod"), Some(ErrorKind::InvalidSubcommand));
        let help = ErrorKind::DisplayHelpOnMissingArgumentOrSubcommand;
        for line in ["some", "some download", "some search", "some send"] {
            assert_eq!(error(line), Some(help), "{line}");
        }
        assert_eq!(error("some open"), None, "it only opens the app");
        assert_eq!(error("some play"), None, "the app picks a song");
    }
}
