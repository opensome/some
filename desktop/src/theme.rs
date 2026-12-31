//! The app's colours: those of the wallpaper as on the phone, or others the user chose.

use std::{cell::Cell, sync::LazyLock};

use gpui_kit::{AnyElement, App, Hsla, IntoElement, Window};
use gpui_kit_material::{
    color::{
        Color, ColorRole, Scheme,
        dynamic::{SeedScheme, Variant},
    },
    scope::Scope,
    theme,
};
use serde::{Deserialize, Serialize};

use crate::{
    language::{TextFn, texts},
    wallpaper,
};

/// The app's own green.
static GREEN: LazyLock<Colors> = LazyLock::new(|| Colors::new(0x5B8C3E, Variant::TonalSpot));
/// None but black, white, and the grays between them.
static BLACK: LazyLock<Colors> = LazyLock::new(|| {
    let Colors { light, dark } = Colors::new(0x000000, Variant::Monochrome);
    // Material's are dark in the light theme and light in the dark one, where the check of a switch
    // can't be seen.
    let contained = |scheme: Scheme| {
        let fill = scheme.get(ColorRole::SECONDARY_CONTAINER);
        let ink = scheme.get(ColorRole::ON_SECONDARY_CONTAINER);
        scheme
            .with_role(ColorRole::PRIMARY_CONTAINER, fill)
            .with_role(ColorRole::ON_PRIMARY_CONTAINER, ink)
    };
    Colors {
        light: contained(light),
        dark: contained(blackened(dark)),
    }
});

/// Colours for both themes. Working them out takes a good part of a frame, so it is done once.
#[derive(Clone, Copy)]
pub struct Colors {
    light: Scheme,
    dark: Scheme,
}

impl Colors {
    fn new(seed: u32, variant: Variant) -> Self {
        let scheme = |dark| {
            let seed = SeedScheme::new(seed).variant(variant);
            quiet(seed.dark(dark).scheme())
        };
        Self {
            light: scheme(false),
            dark: scheme(true),
        }
    }

    /// Those of the wallpaper, or the app's own if it has none. Reading it takes a while, so not for
    /// the window's thread.
    #[cfg_attr(feature = "capture", allow(dead_code))]
    pub fn of_wallpaper() -> Self {
        wallpaper::seed().map_or_else(|| *GREEN, |seed| Self::new(seed, Variant::TonalSpot))
    }

    fn scheme(&self, dark: bool) -> Scheme {
        if dark { self.dark } else { self.light }
    }
}

fn quiet(scheme: Scheme) -> Scheme {
    // The library marks the picked item of a menu with the third colour, whose hue nothing else
    // here has. Everything else that is picked has the second.
    [
        (ColorRole::TERTIARY, ColorRole::SECONDARY),
        (ColorRole::ON_TERTIARY, ColorRole::ON_SECONDARY),
        (
            ColorRole::TERTIARY_CONTAINER,
            ColorRole::SECONDARY_CONTAINER,
        ),
        (
            ColorRole::ON_TERTIARY_CONTAINER,
            ColorRole::ON_SECONDARY_CONTAINER,
        ),
    ]
    .into_iter()
    .fold(scheme, |scheme, (role, other)| {
        scheme.with_role(role, scheme.get(other))
    })
}

/// What the colours are made from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Palette {
    /// The wallpaper
    #[default]
    Dynamic,
    /// The app's own green
    Some,
    /// No colour, with the dark theme on black
    Black,
}

impl Palette {
    pub const ALL: [(Self, &'static str, TextFn); 3] = [
        (Self::Dynamic, "dynamic", texts::settings_color_dynamic),
        (Self::Some, "some", || "Some"),
        (Self::Black, "black", texts::settings_color_monochrome),
    ];

    pub fn key(self) -> &'static str {
        Self::ALL
            .iter()
            .find(|(palette, ..)| *palette == self)
            .map_or("", |(_, key, _)| key)
    }

    fn colors(self) -> Colors {
        match self {
            Self::Dynamic => WALLPAPER.get().unwrap_or_else(|| *GREEN),
            Self::Some => *GREEN,
            Self::Black => *BLACK,
        }
    }
}

/// `scheme` on black, where the pixels of an OLED screen are off. What lies on it and around it is
/// nearly black, so it can still be told apart.
fn blackened(scheme: Scheme) -> Scheme {
    [
        (ColorRole::SURFACE, 0x000000),
        (ColorRole::SURFACE_DIM, 0x000000),
        (ColorRole::SURFACE_CONTAINER_LOWEST, 0x000000),
        (ColorRole::SURFACE_CONTAINER_LOW, 0x0C0C0C),
        (ColorRole::SURFACE_CONTAINER, 0x101010),
        (ColorRole::SURFACE_CONTAINER_HIGH, 0x1A1A1A),
        (ColorRole::SURFACE_CONTAINER_HIGHEST, 0x222222),
        (ColorRole::SURFACE_VARIANT, 0x222222),
    ]
    .into_iter()
    .fold(scheme, |scheme, (role, color)| {
        scheme.with_role(role, Color::hex(color))
    })
}

/// What the user chose of how the app looks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Look {
    pub mode: Mode,
    pub palette: Palette,
}

impl From<Mode> for Look {
    fn from(mode: Mode) -> Self {
        Self {
            mode,
            ..Self::default()
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Mode {
    #[default]
    System,
    Light,
    Dark,
}

impl Mode {
    pub const ALL: [(Self, &'static str, TextFn); 3] = [
        (Self::System, "system", texts::settings_theme_system),
        (Self::Light, "light", texts::settings_theme_light),
        (Self::Dark, "dark", texts::settings_theme_dark),
    ];

    pub fn key(self) -> &'static str {
        Self::ALL
            .iter()
            .find(|(mode, ..)| *mode == self)
            .map_or("", |(_, key, _)| key)
    }

    /// The one that looks other than this does now.
    pub fn turned(self, cx: &App) -> Self {
        if self.is_dark(cx) {
            Self::Light
        } else {
            Self::Dark
        }
    }

    fn is_dark(self, cx: &App) -> bool {
        match self {
            Self::System => theme::system_dark(cx),
            Self::Light => false,
            Self::Dark => true,
        }
    }
}

fn scheme(dark: bool) -> Scheme {
    LOOK.get().palette.colors().scheme(dark)
}

/// Has the wallpaper's colours be `colors` from the next frame on.
#[cfg_attr(feature = "capture", allow(dead_code))]
pub fn set_wallpaper(colors: Colors) {
    WALLPAPER.set(Some(colors));
}

/// Draws `child` in the dark colours whatever the mode, for what lies over a video.
pub fn over_video(id: &'static str, child: impl IntoElement) -> Scope {
    Scope::new(id).scheme(scheme(true)).child(child)
}

/// The same for what reads the colours as it is built, which `build` does.
pub fn build_over_video<E: IntoElement>(
    id: &'static str,
    window: &mut Window,
    cx: &mut App,
    build: impl FnOnce(&mut Window, &mut App) -> E,
) -> AnyElement {
    let scope = Scope::new(id).scheme(scheme(true)).resolve(window, cx);
    let child = scope.build(window, cx, build);
    scope.child(child).into_any_element()
}

/// The same for one colour that is drawn right away.
pub fn color_over_video(role: ColorRole) -> Hsla {
    theme::rgba(scheme(true).get(role)).into()
}

thread_local! {
    /// There is none until it is read.
    static WALLPAPER: Cell<Option<Colors>> = const { Cell::new(None) };
    static LOOK: Cell<Look> = Cell::default();
    /// What the colours are, or are on their way to.
    static SHOWN: Cell<Option<Scheme>> = const { Cell::new(None) };
}

fn target(look: Look, cx: &App) -> Scheme {
    LOOK.set(look);
    scheme(look.mode.is_dark(cx))
}

pub fn init(look: impl Into<Look>, cx: &mut App) {
    let target = target(look.into(), cx);
    SHOWN.set(Some(target));
    theme::init_component_theme(target, 1., cx);
}

/// Moves the colours toward those of `look` once they are others. Called each frame.
pub fn apply(look: Look, window: &mut Window, cx: &mut App) {
    let target = target(look, cx);
    if SHOWN.replace(Some(target)) != Some(target) {
        next_step(target, window);
    }
}

/// The library's inputs take their colours from it only between frames, so each step waits for
/// the next one.
fn next_step(target: Scheme, window: &mut Window) {
    window.on_next_frame(move |window, cx| {
        // Another change since has its own steps.
        if SHOWN.get() == Some(target) {
            if theme::advance_component_theme(target, 1., window, cx) {
                next_step(target, window);
            }
            window.refresh();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn black_is_without_color_and_on_black_in_the_dark() {
        let colors = Palette::Black.colors();
        assert_eq!(colors.dark.get(ColorRole::SURFACE), Color::hex(0));
        assert!(colors.dark.is_dark() && !colors.light.is_dark());
        for scheme in [colors.light, colors.dark] {
            for role in [
                ColorRole::PRIMARY,
                ColorRole::SECONDARY_CONTAINER,
                ColorRole::SURFACE_CONTAINER,
            ] {
                let color = theme::rgba(scheme.get(role));
                assert!((color.r - color.g).abs() < 0.01 && (color.g - color.b).abs() < 0.01);
            }
        }
    }

    #[test]
    fn dynamic_is_the_wallpaper_once_it_is_read() {
        let main = |palette: Palette| palette.colors().dark.get(ColorRole::PRIMARY);
        assert_eq!(main(Palette::Dynamic), main(Palette::Some));
        set_wallpaper(Colors::new(0x2196F3, Variant::TonalSpot));
        assert_ne!(main(Palette::Dynamic), main(Palette::Some));
    }
}
