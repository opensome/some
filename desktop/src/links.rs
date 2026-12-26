//! Links to YouTube and YouTube Music, which play when they are pasted where one searches.

use gpui_kit::*;
use some_core::{Error, youtube::Video};

use crate::{app::SomeApp, feeds::away, language::texts};

/// What a link leads to, by its ID.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Linked {
    Song(String),
    /// A video, a live stream, or a Short
    Video(String),
}

impl Linked {
    /// What `typed` leads to, if all of it is a link to something that plays. It can be without its
    /// `https://`. Nothing but the ID is taken from it, and only if it looks like one.
    pub fn read(typed: &str) -> Option<Self> {
        /// Those whose next part is the ID
        const PATHS: [&str; 4] = ["shorts", "live", "embed", "v"];
        let address = match typed.trim().split_once("://") {
            Some((scheme, rest)) if matches!(&*scheme.to_ascii_lowercase(), "https" | "http") => {
                rest
            }
            Some(_) => return None,
            None => typed.trim(),
        };
        let address = address.split('#').next()?;
        let (place, query) = address.split_once('?').unwrap_or((address, ""));
        let mut parts = place.split('/').filter(|part| !part.is_empty());
        let host = parts.next()?.to_ascii_lowercase();
        let host = host.strip_prefix("www.").unwrap_or(&host);
        let host = host.strip_prefix("m.").unwrap_or(host);
        let id = match (host, parts.next()?) {
            ("youtu.be", id) => id,
            ("youtube.com" | "music.youtube.com", "watch") => query
                .split('&')
                .find_map(|value| value.strip_prefix("v="))?,
            ("youtube.com" | "music.youtube.com", path) if PATHS.contains(&path) => parts.next()?,
            _ => return None,
        };
        let fits = |letter: u8| letter.is_ascii_alphanumeric() || b"-_".contains(&letter);
        if id.len() != 11 || !id.bytes().all(fits) {
            return None;
        }
        Some(if host == "music.youtube.com" {
            Self::Song(id.into())
        } else {
            Self::Video(id.into())
        })
    }
}

impl SomeApp {
    /// Plays what `linked` leads to, in place of a search.
    pub fn open_link(&mut self, linked: Linked, window: &mut Window, cx: &mut Context<Self>) {
        self.close_search(window, cx);
        let id = match linked {
            Linked::Song(id) => id,
            Linked::Video(id) => {
                // The player learns the rest with the video.
                let video = Video {
                    thumbnail: Some(format!("https://i.ytimg.com/vi/{id}/hqdefault.jpg")),
                    id,
                    ..Video::default()
                };
                return self.play_video(video, cx);
            }
        };
        let source = self.services.source.clone();
        self.gathering = Some(cx.spawn(async move |app, cx| {
            let answer = away(cx, move || source.song(&id)).await;
            let _ = app.update(cx, |app, cx| {
                match answer {
                    Ok(song) => app.play_song(song, cx),
                    Err(error) => {
                        log::warn!("couldn't get the song of a link: {error}");
                        let why = match error {
                            Error::Unavailable(_) => texts::track_unavailable(),
                            Error::Refused(_) => texts::track_refused(),
                            _ => texts::track_play_failed(),
                        };
                        app.say(why, cx);
                    }
                }
                cx.notify();
            });
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{app::Player, sample, theme};
    use core::prelude::v1::test;

    const ID: &str = "a-Video_123";

    #[test]
    fn links_to_what_plays_are_read() {
        let video = Some(Linked::Video(ID.into()));
        for link in [
            "https://www.youtube.com/watch?v=a-Video_123&t=42s",
            "https://m.youtube.com/watch?feature=share&v=a-Video_123#top",
            "https://youtu.be/a-Video_123?si=xyz",
            "https://youtube.com/shorts/a-Video_123",
            "https://www.youtube.com/live/a-Video_123?feature=shared",
            "  youtu.be/a-Video_123\n",
            "www.youtube.com/watch?v=a-Video_123",
            "HTTPS://YOUTU.BE/a-Video_123",
        ] {
            assert_eq!(Linked::read(link), video, "{link}");
        }
        let song = "https://music.youtube.com/watch?v=a-Video_123&si=abc";
        assert_eq!(Linked::read(song), Some(Linked::Song(ID.into())));
    }

    #[test]
    fn anything_else_is_searched_for() {
        for words in [
            "",
            "a song about links",
            ID,
            "see https://youtu.be/a-Video_123",
            "https://youtu.be/a-Video_123 again",
            "https://youtu.be/",
            "https://youtu.be/a-Video_12",
            "https://youtu.be/a-Video_1234",
            "https://youtu.be/a-Video%123",
            "https://www.youtube.com/playlist?list=a-Video_123",
            "https://www.youtube.com/@a-Video_123",
            // Places that only look like it.
            "https://example.com/watch?v=a-Video_123",
            "https://youtube.com@example.com/watch?v=a-Video_123",
            "https://youtube.com.example.com/watch?v=a-Video_123",
            "https://notyoutube.com/watch?v=a-Video_123",
            "https://example.com/?u=https://youtu.be/a-Video_123",
            "file://youtu.be/a-Video_123",
        ] {
            assert_eq!(Linked::read(words), None, "{words}");
        }
    }

    #[gpui_kit::test]
    fn a_pasted_link_plays(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            gpui_kit_material::init(cx);
            theme::init(theme::Mode::Dark, cx);
            cx.set_reduce_motion(true);
        });
        let (app, cx) =
            cx.add_window_view(|window, cx| SomeApp::new(sample::services(), window, cx));
        cx.update(|window, _| window.activate_window());
        let paste = |link: &str, cx: &mut VisualTestContext| {
            cx.write_to_clipboard(ClipboardItem::new_string(link.into()));
            cx.simulate_keystrokes("ctrl-f ctrl-v");
            cx.run_until_parked();
            app.read_with(cx, |app, cx| {
                assert!(!app.searching && app.query.is_none());
                assert!(app.search.read(cx).value().is_empty());
                assert!(app.searches.is_empty(), "it isn't a search");
            });
        };
        paste("https://youtu.be/a-Video_123", cx);
        app.read_with(cx, |app, _| {
            assert_eq!(app.player, Some(Player::Video));
            assert_eq!(app.film.video.id, ID);
        });
        paste("https://music.youtube.com/watch?v=a-Video_123", cx);
        app.read_with(cx, |app, _| assert_eq!(app.playing_song(), Some(ID)));
        paste("https://music.youtube.com/watch?v=gone-song_1", cx);
        app.read_with(cx, |app, _| {
            assert_eq!(app.message.as_deref(), Some(texts::track_play_failed()));
            assert_eq!(app.playing_song(), Some(ID), "what played plays on");
        });
    }
}
