//! What the small window shows: the picture of what plays, and its buttons over it while the pointer
//! is there. It is dragged by whatever isn't a button.

use gpui_kit::{prelude::*, *};
use gpui_kit_material::{
    components::title_bar_control,
    motion::{self, MotionToken},
    prelude::*,
};

use super::music_player::{Playing, play_ring, skip_button};
use crate::{app::SomeApp, language::texts, theme, ui::*};

/// A button on the picture, with its name in a tooltip.
fn button(button: IconButton, id: &'static str, label: impl Into<SharedString>) -> Div {
    title_bar_control(div())
        .debug_selector(|| id.into())
        .child(tip(button, id, label))
}

fn small(id: &'static str, symbol: &'static str, label: &'static str) -> IconButton {
    IconButton::new(id, icon(symbol), label)
        .button_size(ButtonSize::ExtraSmall)
        .tone(ButtonTone::Neutral)
}

/// Gives the window its size back.
fn grow_button(ui: &Ui) -> Div {
    let label = texts::player_grow();
    let grow = small("grow", "open_in_full", label).on_click(ui.act(|app, _, cx| app.grow(cx)));
    button(grow, "grow", format!("{label} (Esc)"))
}

fn close_button(ui: &Ui) -> Div {
    let label = texts::close();
    let close = small("close-small", "close", label)
        .on_click(ui.act(|_, window, _| window.remove_window()));
    button(close, "close-small", label)
}

/// What a song has over its cover: the way back, its controls, and its name.
fn song_buttons(app: &SomeApp, ui: &Ui, playing: Playing) -> Div {
    let skip = |next: bool| {
        let (id, label) = if next {
            ("next", texts::next())
        } else {
            ("previous", texts::previous())
        };
        let skip = skip_button(app, ui, next)
            .button_size(ButtonSize::ExtraSmall)
            .tone(ButtonTone::Neutral);
        button(skip, id, label)
    };
    let name = |role: TypeRole, name: SharedString| {
        line(role, ColorRole::ON_SURFACE, name)
            .text_center()
            .px(rem(6.))
    };
    column()
        .size_full()
        .p(rem(8.))
        .justify_between()
        .bg(black().opacity(0.6))
        .child(
            row()
                .justify_between()
                .child(grow_button(ui))
                .child(close_button(ui)),
        )
        .child(
            row()
                .justify_center()
                .gap(rem(4.))
                .child(skip(false))
                .child(title_bar_control(play_ring(app, ui, playing.at / 100.)))
                .child(skip(true)),
        )
        .child(
            column()
                .child(name(TypeRole::TitleSmall, playing.title))
                .child(name(TypeRole::BodySmall, playing.details).opacity(0.8)),
        )
}

/// The whole of the small window.
pub fn small_window(app: &SomeApp, ui: &Ui, window: &mut Window, cx: &mut Context<SomeApp>) -> Div {
    // The keyboard finds them too.
    let reached = window.is_window_active() && window.last_input_was_keyboard();
    let over = window.is_window_hovered() || reached || cfg!(feature = "capture");
    let shown = motion::token_value(
        "small-buttons",
        if over { 1. } else { 0. },
        MotionToken::FastEffects,
        window,
        cx,
    )
    .clamp(0., 1.);
    let playing = Playing::of(app);
    let symbol = playing.picture.is_none();
    // The buttons take its place.
    let symbol = symbol.then(|| {
        div()
            .opacity(1. - shown)
            .child(stand_in("music_note", ui.height))
    });
    let picture = cover(playing.picture.as_deref(), 0.)
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .children(symbol);
    // It is as dark over a light cover, whatever the theme.
    let buttons = (shown > 0.).then(|| {
        theme::build_over_video("small-window", window, cx, |_, _| {
            song_buttons(app, ui, playing)
        })
    });
    div()
        .debug_selector(|| "small-window".into())
        .size_full()
        .relative()
        .window_control_area(WindowControlArea::Drag)
        .bg(black())
        .child(picture)
        .children(buttons.map(|buttons| div().absolute().inset_0().opacity(shown).child(buttons)))
}
