//! Links to YouTube and YouTube Music, which play when they are pasted where one searches.

use gpui_kit::*;
use some_core::{Error, Linked, youtube::Video};

use crate::{app::SomeApp, feeds::away, language::texts};

impl SomeApp {
    /// Plays what `linked` leads to, in place of a search if there is one.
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
                        app.miss(why, cx);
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
