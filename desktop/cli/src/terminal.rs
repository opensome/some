//! What is said to whoever is at the terminal, and asked of them. Results go to the standard output, for
//! another program to read, and everything else to the error output.

use std::{
    io::{self, BufRead, IsTerminal, Write},
    sync::atomic::Ordering,
    time::Duration,
};

use console::{Term, style};
use indicatif::{ProgressBar, ProgressStyle};

use crate::{ASKING, Trouble};

/// How often it is looked at what goes on
pub const EVERY: Duration = Duration::from_millis(100);
/// How fine the progress is told where it has no size
pub const STEPS: u64 = 1000;

/// Says what went wrong, below whatever is there.
pub fn complain(what: &str) {
    eprintln!("{} {what}", style("error:").red().bold().for_stderr());
}

/// Gives a line of what was asked for.
pub fn give(line: impl std::fmt::Display) {
    // Nobody may be reading it anymore, which is no reason to stop.
    _ = writeln!(io::stdout(), "{line}");
}

/// Whether there is somebody to look at what this writes, and to answer it.
pub fn is_attended() -> bool {
    Term::stderr().is_term() && io::stdin().is_terminal()
}

/// Asks `question` and gives the line that is typed.
pub fn ask(question: &str) -> Result<String, Trouble> {
    eprint!("{question} ");
    _ = io::stderr().flush();
    let mut line = String::new();
    ASKING.store(true, Ordering::Relaxed);
    let read = io::stdin().lock().read_line(&mut line);
    ASKING.store(false, Ordering::Relaxed);
    // Ctrl+Z says that nothing more will come.
    if read.is_err() || line.is_empty() {
        return Err(Trouble::Stopped);
    }
    Ok(line.trim().to_owned())
}

/// Something that turns while `what` is waited for. It is gone at the end, and not there at all where
/// nobody could see it.
pub fn waiting(what: String) -> ProgressBar {
    let spinner = ProgressBar::new_spinner().with_message(what);
    spinner.enable_steady_tick(EVERY);
    spinner
}

/// How far `what` is, in [`STEPS`].
pub fn progress(what: String) -> ProgressBar {
    let style = ProgressStyle::with_template("{wide_msg} {bar:24} {percent:>3}%");
    let bar = ProgressBar::new(STEPS)
        .with_style(style.expect("the template is right"))
        .with_message(what);
    bar.tick();
    bar
}

/// Moves `bar` to `share`, from 0 to 1.
pub fn advance(bar: &ProgressBar, share: f32) {
    bar.set_position((f64::from(share) * STEPS as f64) as u64);
}

/// `count` of something called `one`.
pub fn counted(count: usize, one: &str) -> String {
    match count {
        1 => format!("1 {one}"),
        _ => format!("{count} {one}s"),
    }
}
