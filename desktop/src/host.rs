//! What the browser's extension asks for. For each message the browser starts the app once more and writes
//! it to its standard input. That one hands it to the Some that is open, or opens it first, and answers.

use std::{
    env,
    ffi::OsString,
    io::{self, Read, Write},
    path::Path,
    thread,
    time::{Duration, Instant},
};

use gpui_kit::*;
use serde::Deserialize;
use some_core::downloader::Wish;

use crate::{app::SomeApp, browser, computer, handed, language::texts};

/// What stands before a message that is handed over.
const ASKED: &str = "--asked";

/// How long the app may take to open.
const PATIENCE: Duration = Duration::from_secs(20);
const REST: Duration = Duration::from_millis(50);

/// The most a message can have. Browsers allow no more either.
const LARGEST: u32 = 64 * 1024 * 1024;

/// What the extension can ask for.
#[derive(Debug, Deserialize)]
#[serde(tag = "do", rename_all = "lowercase")]
pub enum Asked {
    /// Whether the app is there
    Hello,
    /// To download something
    Add(Box<Wish>),
    /// Not to download it after all
    Drop { id: String },
    /// To show the downloads
    Open,
}

/// Answers the browser, if it is who started this process.
pub fn answers() -> bool {
    let from = env::args().nth(1);
    let is_extension = |from: &String| from.starts_with("chrome-extension://");
    let Some(from) = from.filter(is_extension) else {
        return false;
    };
    if from != browser::EXTENSION {
        log::warn!("another extension wants something");
        return true;
    }
    let answer = match read(&mut io::stdin()).and_then(|said| heed(&said)) {
        Ok(()) => serde_json::json!({ "ok": true }),
        Err(error) => {
            log::error!("couldn't do what the browser asked for: {error}");
            serde_json::json!({ "ok": false, "why": "refused" })
        }
    };
    if let Err(error) = write(&mut io::stdout(), &answer.to_string()) {
        log::warn!("couldn't answer the browser: {error}");
    }
    true
}

/// The message in `from`, which starts with its length.
fn read(from: &mut impl Read) -> io::Result<String> {
    let mut length = [0; 4];
    from.read_exact(&mut length)?;
    let length = u32::from_ne_bytes(length);
    if length > LARGEST {
        return Err(io::Error::other("the message is too long"));
    }
    let mut said = String::new();
    from.take(length.into()).read_to_string(&mut said)?;
    Ok(said)
}

fn write(to: &mut impl Write, said: &str) -> io::Result<()> {
    to.write_all(&(said.len() as u32).to_ne_bytes())?;
    to.write_all(said.as_bytes())?;
    to.flush()
}

/// Has the app do what was `said`, if that is something it knows.
fn heed(said: &str) -> io::Result<()> {
    if let Asked::Hello = serde_json::from_str(said)? {
        return Ok(());
    }
    let (pipe, given) = (handed::pipe(), [ASKED.into(), said.into()]);
    let mut opened = None;
    loop {
        let error = match handed::hand(&pipe, &given) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => error,
            answer => return answer,
        };
        let since = match opened {
            Some(since) => since,
            None => {
                computer::start(&env::current_exe()?, &[] as &[&Path])?;
                *opened.insert(Instant::now())
            }
        };
        if since.elapsed() > PATIENCE {
            return Err(error);
        }
        thread::sleep(REST);
    }
}

/// What the browser asked for, if that is what was `given`.
pub fn asked(given: &[OsString]) -> Option<Asked> {
    let [mark, said] = given else {
        return None;
    };
    let said = said.to_str().filter(|_| mark == ASKED)?;
    serde_json::from_str(said).ok()
}

impl SomeApp {
    /// Does what the browser `asked` for. Its user goes on there, unless there is something to say here.
    pub fn answer_browser(&mut self, asked: Asked, window: &mut Window, cx: &mut Context<Self>) {
        match asked {
            Asked::Hello => {}
            Asked::Add(wish) => {
                if self.fetch(*wish) && !self.shows_downloads() {
                    self.say_of_downloads(texts::download_notification_progress(), cx);
                }
            }
            Asked::Drop { id } => self.remove_download(&id),
            Asked::Open => {
                window.activate_window();
                self.open_downloads(cx);
            }
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;
    use some_core::downloader::Kind;

    #[test]
    fn messages_are_read_as_the_browser_writes_them() {
        let mut said = Vec::new();
        write(&mut said, r#"{"do":"hello"}"#).unwrap();
        assert_eq!(said[..4], 14u32.to_ne_bytes());
        assert_eq!(read(&mut &said[..]).unwrap(), r#"{"do":"hello"}"#);
        assert!(read(&mut &said[..2]).is_err());
        assert!(read(&mut &u32::MAX.to_ne_bytes()[..]).is_err());
    }

    #[test]
    fn the_app_knows_what_the_extension_asks_for() {
        let asked = |said: &str| asked(&[ASKED.into(), said.into()]);
        let add = r#"{"version":1,"do":"add","id":"7c2f7b0e-6f0c-4a53-9d0e-3a2b1c0d9e8f",
            "kind":"stream","url":"https://example.com/master.m3u8","size":null,
            "page":"https://example.com/","name":"Example",
            "headers":{"user-agent":"Example","referer":"https://example.com/"},
            "cookies":[{"host":"example.com","value":"a=b"}]}"#;
        let Some(Asked::Add(wish)) = asked(add) else {
            panic!("it isn't understood");
        };
        assert_eq!(wish.kind, Some(Kind::Stream));
        assert_eq!(wish.name.as_deref(), Some("Example"));
        assert!(matches!(asked(r#"{"do":"open"}"#), Some(Asked::Open)));
        assert!(matches!(
            asked(r#"{"do":"drop","id":"a"}"#),
            Some(Asked::Drop { .. })
        ));
        assert!(asked(r#"{"do":"other"}"#).is_none());
        // Files that are opened are no messages.
        assert!(super::asked(&["C:\\a.mp3".into(), "{}".into()]).is_none());
    }
}
