//! What the small window shows: the picture of what plays, and its buttons over it while the pointer
//! is there. It is dragged by whatever isn't a button.

use gpui_kit::{prelude::*, *};
use gpui_kit_material::{
    components::title_bar_control,
    motion::{self, MotionToken},
    prelude::*,
};

use super::{
    music_player::{Playing, play_ring, play_symbol, skip_button},
    video_player::{chapters_bar, elapsed, film_view, poster, whole_length},
};
use crate::{
    app::SomeApp,
    film::{Phase, STEP},
    keys::keyed,
    language::texts,
    theme,
    ui::*,
};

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
    button(grow, "grow", keyed(label, "Esc"))
}

fn close_button(ui: &Ui) -> Div {
    let label = texts::close();
    let close = small("close-small", "close", label)
        .on_click(ui.act(|_, window, _| window.remove_window()));
    button(close, "close-small", label)
}

/// What is over the window while a song is on its way: only the way back.
fn waiting_buttons(ui: &Ui) -> Div {
    row()
        .p(rem(8.))
        .justify_between()
        .child(grow_button(ui))
        .child(close_button(ui))
}

/// What a song has over its cover: the way back, its controls, and its name.
fn song_buttons(app: &SomeApp, ui: &Ui, playing: Playing) -> Div {
    let skip = |next: bool| {
        let (id, label) = if next {
            ("next", keyed(texts::next(), "Ctrl+→"))
        } else {
            ("previous", keyed(texts::previous(), "Ctrl+←"))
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

/// What a video has over itself: its name and the way back, its controls, and how far it is.
fn video_buttons(app: &SomeApp, ui: &Ui, playing: Playing) -> Div {
    let film = &app.film;
    let failed = film.phase == Phase::Failed;
    let live = film.is_live();
    let step = |id: &'static str, symbol: &'static str, label: &'static str, seconds: f64| {
        let step = IconButton::new(id, icon(symbol), label)
            .tone(ButtonTone::Neutral)
            .on_click(ui.act(move |app, _, cx| app.step(seconds, cx)));
        button(step, id, keyed(label, if seconds < 0. { "←" } else { "→" }))
    };
    let (symbol, label) = play_symbol(app);
    let play = IconButton::new("play-video", filled(symbol), label)
        .variant(IconButtonVariant::Filled)
        .button_size(ButtonSize::Medium)
        .shape(if app.playing {
            ButtonShape::Square
        } else {
            ButtonShape::Round
        })
        .on_click(ui.act(|app, _, cx| app.toggle_play(cx)));
    let middle = row()
        .absolute()
        .inset_0()
        .justify_center()
        .gap(rem(16.))
        .when(!live, |middle| {
            middle.child(step(
                "replay",
                "replay_10",
                texts::player_seek_back(),
                -STEP,
            ))
        })
        .child(button(play, "play-video", keyed(label, "Space")))
        .when(!live, |middle| {
            middle.child(step(
                "forward",
                "forward_10",
                texts::player_seek_forward(),
                STEP,
            ))
        });
    let top = row()
        .w_full()
        .gap(rem(4.))
        .child(
            line(
                TypeRole::TitleSmall,
                ColorRole::ON_SURFACE,
                playing.title.clone(),
            )
            .flex_1()
            .min_w_0()
            .pl(rem(8.)),
        )
        .child(grow_button(ui))
        .child(close_button(ui));
    let time =
        |time: String| text(TypeRole::LabelMedium, ColorRole::ON_SURFACE, time).flex_shrink_0();
    let foot = title_bar_control(row())
        .w_full()
        .px(rem(8.))
        .gap(rem(8.))
        .child(time(elapsed(app)))
        .child(chapters_bar(app))
        .child(time(whole_length(app)));
    div()
        .relative()
        .size_full()
        .when(!failed, |buttons| buttons.bg(black().opacity(0.5)))
        // Something else is there while nothing plays.
        .when(!failed && !is_loading(app), |buttons| buttons.child(middle))
        .child(
            column()
                .size_full()
                .p(rem(8.))
                .justify_between()
                .child(top)
                .when(!failed && !live, |buttons| buttons.child(foot)),
        )
        .when(!failed && live, |buttons| {
            buttons.child(live_badge().left(rem(16.)).right_auto())
        })
}

/// Whether the video is waited for.
fn is_loading(app: &SomeApp) -> bool {
    app.film.is_waiting() && app.playing
}

/// The middle of the window, for what stands there while nothing plays.
fn middle() -> Div {
    column()
        .absolute()
        .inset_0()
        .items_center()
        .justify_center()
        .gap(rem(8.))
}

/// The video, and that it doesn't play if it doesn't.
fn film(app: &SomeApp, ui: &Ui) -> Div {
    let failed = (app.film.phase == Phase::Failed).then(|| {
        let retry = material_button("retry-video", ButtonVariant::Tonal)
            .button_size(ButtonSize::ExtraSmall)
            .child(texts::retry())
            .on_click(ui.act(|app, _, cx| app.retry_film(cx)));
        middle()
            .bg(black().opacity(0.6))
            .text_center()
            .child(line(
                TypeRole::TitleSmall,
                ColorRole::ON_SURFACE,
                texts::video_load_error(),
            ))
            .child(title_bar_control(div()).child(retry))
    });
    div()
        .size_full()
        .relative()
        .child(film_view(app, ui, poster(app, ui.width, ui.height, 0.), 0.))
        .children(failed)
}

/// A song's cover. `note` is how much shows of what stands in for one.
fn song(playing: &Playing, ui: &Ui, note: f32) -> Div {
    let note = playing
        .picture
        .is_none()
        .then(|| div().opacity(note).child(stand_in("music_note", ui.height)));
    cover(playing.picture.as_deref(), 0.)
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .children(note)
}

/// The whole of the small window.
pub fn small_window(app: &SomeApp, ui: &Ui, window: &mut Window, cx: &mut Context<SomeApp>) -> Div {
    // The keyboard finds them too, and a drag along the seek bar can leave the window.
    let reached = window.is_window_active() && window.last_input_was_keyboard();
    let sought = app.film.scrub.is_some();
    let over = window.is_window_hovered() || reached || sought || cfg!(feature = "capture");
    let shown = motion::token_value(
        "small-buttons",
        if over { 1. } else { 0. },
        MotionToken::FastEffects,
        window,
        cx,
    )
    .clamp(0., 1.);
    // It is as dark over a light picture, whatever the theme.
    let content = theme::build_over_video("small-window", window, cx, |_, _| {
        let video = app.has_film();
        // What the app was started for isn't known yet.
        let waits = app.player.is_none();
        let playing = Playing::of(app);
        let picture = if video {
            film(app, ui)
        } else {
            // The buttons take its place.
            song(&playing, ui, if waits { 0. } else { 1. - shown })
        };
        let buttons = (shown > 0.).then(|| {
            let buttons = if waits {
                waiting_buttons(ui)
            } else if video {
                video_buttons(app, ui, playing)
            } else {
                song_buttons(app, ui, playing)
            };
            div().absolute().inset_0().opacity(shown).child(buttons)
        });
        let loading = (waits || video && is_loading(app)).then(|| {
            middle().child(LoadingIndicator::new("small-loading", texts::loading()).contained(true))
        });
        div()
            .size_full()
            .relative()
            .child(picture)
            .children(buttons)
            .children(loading)
    });
    div()
        .debug_selector(|| "small-window".into())
        .size_full()
        .window_control_area(WindowControlArea::Drag)
        .bg(black())
        .child(content)
}
