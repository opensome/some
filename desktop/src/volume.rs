//! How loud the app plays, apart from what Windows is set to.

use gpui_base::slider::{SliderEvent, SliderState, SliderValue};
use gpui_kit::{prelude::*, *};

use crate::{app::SomeApp, language::texts, player::Player};

/// How far the keys turn it, in percent.
const STEP: u32 = 5;
/// What it goes to if it is turned on again after it was turned all the way down.
const HEARD: u32 = 50;

/// A slider for it, which stands at `volume` percent.
pub fn slider(volume: u32, cx: &mut Context<SomeApp>) -> Entity<SliderState> {
    let slider = cx.new(|_| {
        let slider = SliderState::new().min(0.).max(100.).step(1.);
        slider.default_value(volume as f32)
    });
    cx.subscribe(&slider, |app, _, event, cx| {
        let percent = |value: &SliderValue| match value {
            SliderValue::Single(at) | SliderValue::Range(at, _) => at.round() as u32,
        };
        app.muted = false;
        match event {
            // It is only kept once it is let go of.
            SliderEvent::Change(value) => app.settings.volume = percent(value),
            SliderEvent::Release(value) => app.set(|settings| settings.volume = percent(value)),
        }
        app.film.point();
        app.tell_players();
        cx.notify();
    })
    .detach();
    slider
}

impl SomeApp {
    /// How loud it plays, in percent, which is not at all while it is muted.
    pub fn volume(&self) -> u32 {
        if self.muted {
            0
        } else {
            self.settings.volume.min(100)
        }
    }

    /// Tells a new `player` how loud to play.
    pub fn tune(&self, player: &Player) {
        player.volume(self.volume());
    }

    fn tell_players(&self) {
        let preview = self
            .bench
            .job
            .as_ref()
            .and_then(|job| job.preview.player.as_ref());
        let players = [
            self.film.player.as_ref(),
            self.deck.player.as_ref(),
            preview,
        ];
        players
            .into_iter()
            .flatten()
            .for_each(|player| self.tune(player));
    }

    /// Mutes what plays, or lets it be heard again.
    pub fn toggle_mute(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let is_muted = self.volume() == 0;
        self.muted = !is_muted;
        let volume = match self.settings.volume {
            0 => HEARD,
            volume => volume,
        };
        self.turn_volume_to(volume, window, cx);
    }

    /// Plays louder by a step, or quieter. It is heard again if it was muted.
    pub fn turn_volume(&mut self, louder: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.muted = false;
        let volume = self.volume();
        let volume = if louder {
            (volume + STEP).min(100)
        } else {
            volume.saturating_sub(STEP)
        };
        self.turn_volume_to(volume, window, cx);
    }

    fn turn_volume_to(&mut self, volume: u32, window: &mut Window, cx: &mut Context<Self>) {
        if volume != self.settings.volume {
            self.set(|settings| settings.volume = volume);
        }
        self.tell_players();
        let now = self.volume();
        self.volume_slider
            .update(cx, |slider, cx| slider.set_value(now as f32, window, cx));
        let word = if now == 0 {
            texts::player_muted().into()
        } else {
            texts::percent(now)
        };
        self.tell(word, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sample;
    use core::prelude::v1::test;

    #[gpui_kit::test]
    fn keys_turn_the_volume(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            gpui_kit_material::init(cx);
        });
        let (app, cx) =
            cx.add_window_view(|window, cx| SomeApp::new(sample::services(), window, cx));
        cx.simulate_resize(size(px(1280.), px(840.)));
        cx.update(|window, _| window.activate_window());
        app.update(cx, |app, cx| {
            app.play_video(sample::a_video(1), cx);
            cx.notify();
        });
        cx.run_until_parked();
        let press = |keys: &str, cx: &mut VisualTestContext| {
            cx.simulate_keystrokes(keys);
            app.read_with(cx, |app, _| (app.volume(), app.film.told()))
        };
        assert_eq!(press("up", cx), (100, Some("100%".into())));
        assert_eq!(press("down ctrl-down", cx), (90, Some("90%".into())));
        assert_eq!(press("m", cx), (0, Some("Muted".into())));
        assert_eq!(press("m", cx), (90, Some("90%".into())));
        assert_eq!(press("m down", cx).0, 85, "it is heard again");
        assert_eq!(press(&"down ".repeat(18), cx).0, 0);
        assert_eq!(press("m", cx).0, HEARD, "there is something to hear");

        // What is kept is how loud it was, and not that it was muted.
        assert_eq!(press("m", cx).0, 0);
        assert_eq!(app.read_with(cx, |app, _| app.settings.volume), HEARD);
    }
}
