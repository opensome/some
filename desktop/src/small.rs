//! The small window, which stays over all others: the app's own, which shrinks to what plays or to the
//! bar of a recording, and grows back.

use gpui_kit::{Context, Window};
use gpui_kit_material::prelude::*;
use serde::{Deserialize, Serialize};

use crate::{
    app::{Player, SomeApp},
    dimens::RECORDING_BAR,
    frame::{self, Shape, Spot},
    system,
};

/// What the places are kept as.
pub const SPOTS: &str = "small-window";

/// What the small window shows.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Small {
    Music,
    Video,
    /// What controls the recording that runs, see [`crate::recorder`]
    Recording,
}

impl Small {
    /// The one for what plays in `player`. A Short has none.
    fn of(player: Player) -> Option<Self> {
        match player {
            Player::Music => Some(Self::Music),
            Player::Video => Some(Self::Video),
            Player::Shorts => None,
        }
    }

    /// Its shape, and how wide it is at first. In dp, so that its buttons, which don't grow with it, have
    /// their room.
    fn shape(self) -> (Shape, f32) {
        let shape = |height, least, first, most| {
            let shape = Shape {
                height,
                least,
                most,
            };
            (shape, first)
        };
        match self {
            Self::Music => shape(1., 148., 164., 320.),
            Self::Video => shape(9. / 16., 260., 320., 640.),
            Self::Recording => {
                let (width, height) = RECORDING_BAR;
                shape(height / width, width, width, width)
            }
        }
    }
}

/// Where the small window was left last, and how large.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Spots {
    music: Option<Spot>,
    video: Option<Spot>,
    recording: Option<Spot>,
}

impl Spots {
    fn of(&mut self, small: Small) -> &mut Option<Spot> {
        match small {
            Small::Music => &mut self.music,
            Small::Video => &mut self.video,
            Small::Recording => &mut self.recording,
        }
    }
}

impl SomeApp {
    /// Has the window, which was just made and isn't shown yet, open as it is for `player`: small for
    /// music, and over the whole screen for a video. What plays in it is on its way.
    #[cfg_attr(feature = "capture", allow(dead_code))]
    pub fn start_for(&mut self, player: Player, window: &mut Window, cx: &mut Context<Self>) {
        self.staged = true;
        self.starting = true;
        let small = (player == Player::Music).then_some(Small::Music);
        if small.is_some() {
            self.small = small;
        } else {
            self.full = true;
        }
        let Some(handle) = system::handle(window) else {
            return;
        };
        // GPUI shows a window as large as it was made before anything else can be done with it.
        frame::veil(handle, true);
        if let Some(small) = small {
            frame::foresee(handle, small.shape().0);
        }
        window.activate_window();
        let window = self.window;
        cx.spawn(async move |app, cx| {
            // By now it is as large as it was made, which it comes back to.
            if small.is_some() {
                let width = window.update(cx, |_, window, _| design_width(window));
                _ = app.update(cx, |app, cx| {
                    app.width = width.unwrap_or(app.width);
                    app.small = None;
                    app.turn_small(small, cx);
                });
            }
            // After the tasks that give it its size, which were all there before this one.
            cx.spawn(async |_| {}).await;
            frame::veil(handle, false);
        })
        .detach();
    }

    /// Gives the window its size back if it was opened for something that doesn't play: what is said of
    /// that has no room in the small one.
    pub fn stop_starting(&mut self, cx: &mut Context<Self>) {
        if std::mem::take(&mut self.starting) {
            self.full = false;
            self.grow(cx);
        }
    }

    /// Shrinks the window to the small one for what plays.
    pub fn shrink(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(small) = self.player.and_then(Small::of) {
            self.shrink_to(small, window, cx);
        }
    }

    /// Shrinks the window to `small`.
    pub fn shrink_to(&mut self, small: Small, window: &mut Window, cx: &mut Context<Self>) {
        if small == Small::Music && crate::handover::to_widget(self, window, cx) {
            return;
        }
        self.open_menu = None;
        self.panel = None;
        if self.searching {
            self.close_search(window, cx);
        }
        // First, as the window comes back to what it is before it shrinks.
        self.full = false;
        self.fit_screen(window);
        self.turn_small(Some(small), cx);
    }

    /// Gives the window its size from before it was small. The bar of a recording stays until that is
    /// over, as the window would be in the way.
    pub fn grow(&mut self, cx: &mut Context<Self>) {
        if self.small.is_some() && self.recorder.running.is_none() {
            // What is still waited for doesn't shrink it again.
            self.staged = false;
            self.turn_small(None, cx);
        }
    }

    /// Has the small window go with what is played from now on, if it is there.
    pub fn follow_player(&mut self, player: Player, cx: &mut Context<Self>) {
        let small = Small::of(player);
        if self.small.is_some() && self.small != small && self.recorder.running.is_none() {
            self.turn_small(small, cx);
        }
    }

    /// Notes where the small window is now, each time it is moved.
    pub fn note_spot(&mut self, window: &Window) {
        let spot = system::handle(window).and_then(frame::spot);
        if let (Some(small), Some(spot)) = (self.small, spot) {
            *self.spots.of(small) = Some(spot);
        }
    }

    /// Keeps where the small window was left.
    pub fn keep_spots(&self) {
        if self.small.is_some() {
            self.services.store.write(SPOTS, &self.spots);
        }
    }

    /// Has the window be `small`, or the large one.
    fn turn_small(&mut self, small: Option<Small>, cx: &mut Context<Self>) {
        self.keep_spots();
        let window = self.window;
        // Windows asks the window back at once, which GPUI only answers between two tasks.
        cx.spawn(async move |app, cx| {
            let known = window.update(cx, |_, window, _| {
                let dp = rem(1.).to_pixels(window.rem_size());
                (system::handle(window), f32::from(dp))
            });
            // What it shows changes together with its size: no frame is drawn before both have.
            let turned = app.update(cx, |app, _| {
                app.small = small;
                small.and_then(|small| *app.spots.of(small))
            });
            let (Ok((Some(handle), dp)), Ok(left)) = (known, turned) else {
                _ = app.update(cx, |_, cx| cx.notify());
                return;
            };
            match small.map(Small::shape) {
                Some((shape, first)) => {
                    let shape = Shape {
                        least: shape.least * dp,
                        most: shape.most * dp,
                        ..shape
                    };
                    let first = Spot {
                        corner: None,
                        width: first * dp,
                    };
                    frame::hold(handle, shape, left.unwrap_or(first));
                }
                None => frame::release(handle),
            }
            _ = app.update(cx, |_, cx| cx.notify());
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{language::texts, sample, theme};
    use core::prelude::v1::test;
    use gpui_kit::*;
    use some_core::nearby::State;
    use std::time::Duration;

    /// The app while it plays made-up songs.
    fn open(cx: &mut TestAppContext) -> (Entity<SomeApp>, &mut VisualTestContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            gpui_kit_material::init(cx);
            theme::init(theme::Mode::Dark, cx);
            cx.set_reduce_motion(true);
        });
        let (app, cx) =
            cx.add_window_view(|window, cx| SomeApp::new(sample::services(), window, cx));
        cx.simulate_resize(size(px(1280.), px(840.)));
        cx.update(|window, _| window.activate_window());
        app.update(cx, |app, cx| {
            app.play_songs(&sample::songs(5), 0, None, cx);
            cx.notify();
        });
        cx.run_until_parked();
        (app, cx)
    }

    fn click(cx: &mut VisualTestContext, id: &'static str) {
        let bounds = cx.debug_bounds(id);
        let bounds = bounds.unwrap_or_else(|| panic!("{id} is on screen"));
        cx.simulate_click(bounds.center(), Modifiers::default());
        cx.run_until_parked();
    }

    fn shrink(app: &Entity<SomeApp>, cx: &mut VisualTestContext) {
        app.update_in(cx, |app, window, cx| app.shrink(window, cx));
        cx.run_until_parked();
    }

    /// Presses the space bar, which plays or pauses and shows the buttons, and waits until they are
    /// there.
    fn reach(app: &Entity<SomeApp>, cx: &mut VisualTestContext) {
        cx.simulate_keystrokes("space");
        cx.run_until_parked();
        cx.executor().advance_clock(Duration::from_secs(1));
        app.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
    }

    #[gpui_kit::test]
    fn music_has_a_small_window(cx: &mut TestAppContext) {
        let (app, cx) = open(cx);
        assert!(cx.debug_bounds("small-window").is_none());
        shrink(&app, cx);
        cx.simulate_resize(size(px(148.), px(148.)));
        assert!(cx.debug_bounds("small-window").is_some());
        assert!(cx.debug_bounds("mini-player").is_none(), "no page is there");
        assert!(cx.debug_bounds("next").is_none(), "nothing is over it");

        reach(&app, cx);
        assert!(!app.read_with(cx, |app, _| app.playing));
        for id in ["grow", "close-small", "previous", "mini-play", "next"] {
            let bounds = cx.debug_bounds(id);
            let bounds = bounds.unwrap_or_else(|| panic!("{id} is over the cover"));
            let window = Bounds::new(point(px(0.), px(0.)), size(px(148.), px(148.)));
            assert!(window.contains(&bounds.origin), "{id}: {bounds:?}");
            assert!(window.contains(&bounds.bottom_right()), "{id}: {bounds:?}");
        }
        // Those of the pages have nowhere to go.
        cx.simulate_keystrokes("ctrl-f f");
        app.read_with(cx, |app, _| assert!(!app.searching && !app.full));

        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        cx.simulate_resize(size(px(1280.), px(840.)));
        assert!(cx.debug_bounds("small-window").is_none());
        assert!(cx.debug_bounds("mini-player").is_some());
        assert!(app.read_with(cx, |app, _| app.small.is_none()));
    }

    /// The app as it opens for `player`, with nothing playing yet.
    fn start(player: Player, cx: &mut TestAppContext) -> (Entity<SomeApp>, &mut VisualTestContext) {
        let (app, cx) = open(cx);
        app.update_in(cx, |app, window, cx| {
            app.player = None;
            app.start_for(player, window, cx);
            cx.notify();
        });
        cx.run_until_parked();
        (app, cx)
    }

    #[gpui_kit::test]
    fn it_can_be_there_before_the_music(cx: &mut TestAppContext) {
        let (app, cx) = start(Player::Music, cx);
        assert!(cx.debug_bounds("small-window").is_some());
        reach(&app, cx);
        assert!(cx.debug_bounds("grow").is_some());
        assert!(cx.debug_bounds("next").is_none(), "there is no song yet");
        app.update(cx, |app, cx| {
            app.play_songs(&sample::songs(2), 0, None, cx);
            cx.notify();
        });
        cx.run_until_parked();
        assert!(app.read_with(cx, |app, _| app.small == Some(Small::Music)));
        assert!(cx.debug_bounds("next").is_some());
    }

    #[gpui_kit::test]
    fn what_does_not_play_is_said_in_the_whole_window(cx: &mut TestAppContext) {
        for player in [Player::Music, Player::Video] {
            let (app, cx) = start(player, cx);
            app.read_with(cx, |app, _| {
                assert_eq!(app.small.is_some(), player == Player::Music);
                assert_eq!(app.full, player == Player::Video);
            });
            app.update(cx, |app, cx| app.miss(texts::load_failed(), cx));
            cx.run_until_parked();
            app.read_with(cx, |app, _| {
                assert!(app.small.is_none() && !app.full);
                assert_eq!(app.message.as_deref(), Some(texts::load_failed()));
            });
        }
    }

    #[gpui_kit::test]
    fn who_grows_it_early_keeps_the_whole_window(cx: &mut TestAppContext) {
        let (app, cx) = start(Player::Music, cx);
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        app.update(cx, |app, cx| app.play_songs(&sample::songs(2), 0, None, cx));
        cx.run_until_parked();
        assert!(app.read_with(cx, |app, _| app.small.is_none()));
    }

    #[gpui_kit::test]
    fn its_buttons_play_and_lead_back(cx: &mut TestAppContext) {
        let (app, cx) = open(cx);
        click(cx, "shrink");
        assert!(app.read_with(cx, |app, _| app.small == Some(Small::Music)));
        reach(&app, cx);
        click(cx, "mini-play");
        app.read_with(cx, |app, _| assert!(app.playing));
        reach(&app, cx);
        let first = app.read_with(cx, |app, _| app.playing_song().map(str::to_owned));
        click(cx, "next");
        let second = app.read_with(cx, |app, _| app.playing_song().map(str::to_owned));
        assert_ne!(first, second);
        reach(&app, cx);
        click(cx, "grow");
        assert!(app.read_with(cx, |app, _| app.small.is_none()));
    }

    #[gpui_kit::test]
    fn a_video_has_one_too(cx: &mut TestAppContext) {
        let (app, cx) = open(cx);
        shrink(&app, cx);
        // Such as a file that is opened with the app.
        app.update(cx, |app, cx| {
            app.play_video(sample::a_video(1), cx);
            cx.notify();
        });
        cx.run_until_parked();
        assert!(app.read_with(cx, |app, _| app.small == Some(Small::Video)));
        cx.simulate_resize(size(px(260.), px(146.)));
        reach(&app, cx);
        let window = Bounds::new(point(px(0.), px(0.)), size(px(260.), px(146.)));
        let buttons = [
            "grow",
            "close-small",
            "replay",
            "play-video",
            "forward",
            "seek-bar",
        ];
        let places = buttons.map(|id| {
            let bounds = cx.debug_bounds(id);
            let bounds = bounds.unwrap_or_else(|| panic!("{id} is over the video"));
            assert!(window.contains(&bounds.origin), "{id}: {bounds:?}");
            assert!(window.contains(&bounds.bottom_right()), "{id}: {bounds:?}");
            bounds
        });
        for (index, one) in places.iter().enumerate() {
            for (other, two) in places.iter().enumerate().skip(index + 1) {
                assert!(
                    !one.intersects(two),
                    "{} {}",
                    buttons[index],
                    buttons[other]
                );
            }
        }
        let at = |cx: &mut VisualTestContext| app.read_with(cx, |app, _| app.film.time());
        let start = at(cx);
        cx.simulate_keystrokes("right");
        assert_eq!(at(cx), start + crate::film::STEP);
        click(cx, "replay");
        assert_eq!(at(cx), start);
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        cx.simulate_resize(size(px(1280.), px(840.)));
        assert!(
            cx.debug_bounds("stage").is_some(),
            "its page is there again"
        );
    }

    #[gpui_kit::test]
    fn who_asks_something_gets_the_whole_window(cx: &mut TestAppContext) {
        let (app, cx) = open(cx);
        shrink(&app, cx);
        let asked = State {
            offer: Some(sample::an_offer(3)),
            ..State::default()
        };
        app.update(cx, |app, cx| app.nearby_is(asked, cx));
        cx.run_until_parked();
        app.read_with(cx, |app, _| {
            assert!(app.small.is_none() && app.is_addressed());
        });
    }

    #[gpui_kit::test]
    fn a_short_has_none(cx: &mut TestAppContext) {
        let (app, cx) = open(cx);
        shrink(&app, cx);
        app.update(cx, |app, cx| {
            app.play_short(&crate::ui::Item::new("short", 0, &sample::shorts(3)), cx);
        });
        cx.run_until_parked();
        assert!(app.read_with(cx, |app, _| app.small.is_none()));
        shrink(&app, cx);
        assert!(app.read_with(cx, |app, _| app.small.is_none()));
    }

    #[gpui_kit::test]
    fn a_recording_has_a_bar(cx: &mut TestAppContext) {
        use crate::recorder::{Phase, Running};
        let (app, cx) = open(cx);
        app.update_in(cx, |app, window, cx| {
            app.recorder.running = Some(Running::shown(Phase::Counting(3), 0, false));
            app.shrink_to(Small::Recording, window, cx);
        });
        cx.run_until_parked();
        let (width, height) = RECORDING_BAR;
        cx.simulate_resize(size(px(width), px(height)));
        assert!(cx.debug_bounds("recording-bar").is_some());
        // What is played meanwhile, or asked, doesn't take it away.
        app.update(cx, |app, cx| {
            app.play_video(sample::a_video(1), cx);
            app.grow(cx);
        });
        cx.run_until_parked();
        assert!(cx.debug_bounds("recording-bar").is_some());
        let window = Bounds::new(point(px(0.), px(0.)), size(px(width), px(height)));
        for (phase, buttons) in [
            (
                Phase::Counting(1),
                ["bar-microphone", "call-off"].as_slice(),
            ),
            (
                Phase::Running,
                &["bar-microphone", "pause-recording", "stop-recording"],
            ),
            (
                Phase::Paused,
                &["bar-microphone", "pause-recording", "stop-recording"],
            ),
        ] {
            app.update(cx, |app, cx| {
                // As long as one can get.
                app.recorder.running = Some(Running::shown(phase, 35_999, true));
                cx.notify();
            });
            cx.run_until_parked();
            for id in buttons {
                let bounds = cx.debug_bounds(id);
                let bounds = bounds.unwrap_or_else(|| panic!("{id} is in the bar"));
                assert!(window.contains(&bounds.origin), "{id}: {bounds:?}");
                assert!(window.contains(&bounds.bottom_right()), "{id}: {bounds:?}");
            }
        }
        click(cx, "bar-microphone");
        app.read_with(cx, |app, _| assert!(!app.settings.records_microphone));
        app.update(cx, |app, cx| {
            app.recorder.running = None;
            app.grow(cx);
        });
        cx.run_until_parked();
        assert!(app.read_with(cx, |app, _| app.small.is_none()));
    }
}
