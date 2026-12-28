//! What is said to whoever is at the terminal, and asked of them. Results go to the standard output, for
//! another program to read, and everything else to the error output.

use std::{
    io::{self, BufRead, IsTerminal, Write},
    sync::atomic::Ordering,
    time::Duration,
};

use console::{Alignment, Term, measure_text_width, pad_str, style, truncate_str};
use indicatif::{ProgressBar, ProgressStyle};
use serde::Serialize;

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

/// Whether `line` answers a question with yes. Anything else is a no.
pub fn agrees(line: &str) -> bool {
    ["y", "yes"].contains(&&*line.to_lowercase())
}

/// Something that turns while `what` is waited for. It is gone at the end, and not there at all where
/// nobody could see it.
pub fn waiting(what: String) -> ProgressBar {
    // Asking for the colors turns on the mode of the Windows terminals in which a full line doesn't begin the
    // next one. Without it, each turn would leave a line behind.
    console::colors_enabled_stderr();
    let spinner = ProgressBar::new_spinner().with_message(what);
    spinner.enable_steady_tick(EVERY);
    spinner
}

/// How far `what` is, in [`STEPS`].
pub fn progress(what: String) -> ProgressBar {
    let bar = filling("{bar:24}").with_message(what);
    bar.tick();
    bar
}

/// A line that says how far something is, with the `parts` of its template between the message and the
/// percentage.
pub fn filling(parts: &str) -> ProgressBar {
    // The last column stays empty: it isn't cleared in the Windows terminals.
    let style = ProgressStyle::with_template(&format!("{{wide_msg}} {parts} {{percent:>3}}% "));
    ProgressBar::new(STEPS).with_style(style.expect("the template is right"))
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

/// `text` without what would move the cursor or end the line it is in.
pub fn plain(text: impl AsRef<str>) -> String {
    let text = text.as_ref().chars();
    text.map(|letter| if letter.is_control() { ' ' } else { letter })
        .collect()
}

/// `value` as JSON in one line. It has only the letters of ASCII: PowerShell takes what a program writes
/// for text in the code page of the terminal, which has no others for sure.
pub fn json(value: &impl Serialize) -> String {
    let json = serde_json::to_string(value).expect("it has nothing that JSON doesn't");
    let mut plain = String::with_capacity(json.len());
    for letter in json.chars() {
        if letter.is_ascii() {
            plain.push(letter);
            continue;
        }
        for unit in letter.encode_utf16(&mut [0; 2]) {
            plain.push_str(&format!("\\u{unit:04x}"));
        }
    }
    plain
}

/// The most room a column takes that isn't the main one
const NARROW: usize = 32;

/// `rows` as lines of a table that fits the terminal. The column `main` is cut where there is no room.
pub fn columns<const COLUMNS: usize>(rows: &[[String; COLUMNS]], main: usize) -> Vec<String> {
    // Without a terminal nothing has to be cut.
    let width = Term::stdout().size_checked().map(|(_, width)| width.into());
    lay_out(rows, main, width.unwrap_or(usize::MAX))
}

fn lay_out<const COLUMNS: usize>(
    rows: &[[String; COLUMNS]],
    main: usize,
    width: usize,
) -> Vec<String> {
    const GAP: usize = 2;
    let mut widths: [usize; COLUMNS] = std::array::from_fn(|column| {
        let cells = rows.iter().map(|row| measure_text_width(&row[column]));
        let widest = cells.max().unwrap_or_default();
        if column == main {
            widest
        } else {
            widest.min(NARROW)
        }
    });
    let others: usize = widths.iter().sum::<usize>() - widths[main] + GAP * (COLUMNS - 1);
    // One letter less than there is room for: a full line would go on in the next one.
    let room = width.saturating_sub(others + 1).max(NARROW / 2);
    widths[main] = widths[main].min(room);
    let line = |row: &[String; COLUMNS]| {
        let cells = row.iter().zip(widths).map(|(cell, width)| {
            let cell = truncate_str(cell, width, "…");
            pad_str(&cell, width, Alignment::Left, None).into_owned()
        });
        let cells: Vec<_> = cells.collect();
        cells.join(&" ".repeat(GAP)).trim_end().to_owned()
    };
    rows.iter().map(line).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_is_read_whatever_the_code_page() {
        let read = json(&["ğ \"quoted\"", "🎵"]);
        assert_eq!(read, r#"["\u011f \"quoted\"","\ud83c\udfb5"]"#);
        let back: Vec<String> = serde_json::from_str(&read).unwrap();
        assert_eq!(back, ["ğ \"quoted\"", "🎵"]);
    }

    #[test]
    fn only_a_yes_is_one() {
        assert!(["y", "Y", "yes"].into_iter().all(agrees));
        assert!(!["", "n", "no", "yep"].into_iter().any(agrees));
    }

    #[test]
    fn a_table_fits_the_terminal() {
        let rows = [
            ["1", "Short", "Somebody"],
            ["2", "A title that is long", "音楽"],
        ];
        let rows = rows.map(|row| row.map(str::to_owned));
        let wide = [
            "1  Short                 Somebody",
            "2  A title that is long  音楽",
        ];
        assert_eq!(lay_out(&rows, 1, usize::MAX), wide);
        let narrow = ["1  Short             Somebody", "2  A title that is…  音楽"];
        assert_eq!(lay_out(&rows, 1, 30), narrow);
    }

    #[test]
    fn what_is_found_cant_move_the_cursor() {
        assert_eq!(plain("a\tb\u{1b}[2J\n"), "a b [2J ");
    }
}
