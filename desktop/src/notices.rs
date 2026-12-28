//! The notifications of Windows, which say what happens while no window is open. One that is pressed opens
//! the downloads.

use std::{env, fs, io};

use windows::{
    Data::Xml::Dom::XmlDocument,
    UI::Notifications::{ToastNotification, ToastNotificationManager},
    core::{HSTRING, Result},
};

use crate::{handed::DOWNLOADS, system::register};

/// Who sends them, as Windows knows the app. The installer takes it out of the registry.
const SENDER: &str = match cfg!(debug_assertions) {
    true => "opensome.Some.debug",
    false => "opensome.Some",
};

/// The kind of link that one opens when it is pressed. Nothing in such a link is looked at.
const LINK: &str = match cfg!(debug_assertions) {
    true => "opensome-some-debug",
    false => "opensome-some",
};

/// Its picture, beside what else is kept on this computer
const PICTURE: &str = "notification.png";

/// What all of them belong to: without it Windows doesn't take one away.
const GROUP: &str = "downloads";

/// What a notification is about. A new one takes the place of the last one of its kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Going,
    Done,
    Failed,
}

impl Kind {
    fn tag(self) -> &'static str {
        match self {
            Self::Going => "going",
            Self::Done => "done",
            Self::Failed => "failed",
        }
    }
}

#[derive(Debug)]
pub struct Notice {
    pub kind: Kind,
    pub title: String,
    pub body: String,
}

/// Tells Windows who sends them, and what to open when one is pressed.
pub fn introduce() -> io::Result<()> {
    let nowhere = || io::Error::other("there is no folder for it");
    let folder = dirs::data_local_dir().ok_or_else(nowhere)?.join("Some");
    let picture = folder.join(PICTURE);
    fs::create_dir_all(&folder)?;
    fs::write(&picture, include_bytes!("../assets/notification.png"))?;
    let sender = format!(r"Software\Classes\AppUserModelId\{SENDER}");
    register(&sender, "DisplayName", "Some")?;
    register(&sender, "IconUri", picture)?;
    let link = format!(r"Software\Classes\{LINK}");
    register(&link, "", "URL:Some")?;
    register(&link, "URL Protocol", "")?;
    // Without the link, which anybody can write.
    let command = format!("\"{}\" {DOWNLOADS}", env::current_exe()?.display());
    register(&format!(r"{link}\shell\open\command"), "", command)
}

/// Shows `notice`. Without it the downloads go on all the same.
pub fn show(notice: &Notice) {
    if let Err(error) = try_show(notice) {
        log::warn!("couldn't show a notification: {error}");
    }
}

fn try_show(notice: &Notice) -> Result<()> {
    let content = XmlDocument::new()?;
    content.LoadXml(&HSTRING::from(written(notice)))?;
    let toast = ToastNotification::CreateToastNotification(&content)?;
    toast.SetTag(&HSTRING::from(notice.kind.tag()))?;
    toast.SetGroup(&HSTRING::from(GROUP))?;
    ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(SENDER))?.Show(&toast)
}

/// Takes the one of this `kind` away.
pub fn hide(kind: Kind) {
    let hidden = ToastNotificationManager::History().and_then(|history| {
        history.RemoveGroupedTagWithId(
            &HSTRING::from(kind.tag()),
            &HSTRING::from(GROUP),
            &HSTRING::from(SENDER),
        )
    });
    if let Err(error) = hidden {
        log::warn!("couldn't take a notification away: {error}");
    }
}

/// `notice` as Windows reads it.
fn written(notice: &Notice) -> String {
    // The user just did that themselves.
    let sound = match notice.kind {
        Kind::Going => r#"<audio silent="true"/>"#,
        _ => "",
    };
    format!(
        concat!(
            r#"<toast activationType="protocol" launch="{}:"><visual><binding template="ToastGeneric">"#,
            "<text>{}</text><text>{}</text></binding></visual>{}</toast>"
        ),
        LINK,
        escaped(&notice.title),
        escaped(&notice.body),
        sound
    )
}

fn escaped(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for letter in text.chars() {
        match letter {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '\n' => escaped.push('\n'),
            // They can't be in it at all.
            '\0'..='\x1f' | '\u{fffe}' | '\u{ffff}' => {}
            _ => escaped.push(letter),
        }
    }
    escaped
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_can_read_any_name() {
        let content = XmlDocument::new().unwrap();
        let notice = Notice {
            kind: Kind::Going,
            title: "Example".into(),
            body: "a & b <c> \"d\" 'e'\u{1}\u{ffff} 🎵.mp4\nExample".into(),
        };
        content
            .LoadXml(&HSTRING::from(written(&notice)))
            .expect("it is well-formed");
        let texts = content.GetElementsByTagName(&HSTRING::from("text"));
        let body = texts.unwrap().Item(1).unwrap().InnerText().unwrap();
        assert_eq!(body.to_string(), "a & b <c> \"d\" 'e' 🎵.mp4\nExample");
    }

    #[test]
    fn the_installer_takes_everything_out_again() {
        let installer = include_str!("../installer/some.iss");
        for it in [
            r#"Subkey: "Software\Classes\AppUserModelId\opensome.Some""#,
            r#"Subkey: "Software\Classes\opensome-some""#,
            &format!(r"{{localappdata}}\Some\{PICTURE}"),
        ] {
            assert!(installer.contains(it), "{it} would stay");
        }
    }
}
