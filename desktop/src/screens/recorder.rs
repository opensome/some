//! The tool that records the screen or a window: what is recorded, what was, and the bar that the app is
//! while it records.

use std::sync::Arc;

use gpui_kit::{prelude::*, *};
use gpui_kit_material::{components::title_bar_control, prelude::*};

use super::{
    bench::card,
    transfer::{icon_button, place, titled},
};
use crate::{
    app::{Dialog, SomeApp},
    bench::Tool,
    dimens::*,
    media::{Items, Media},
    recorder::{Choice, Kind, Phase, Running},
    ui::*,
    words,
};

/// How wide the pane beside the preview is.
const PANE: f32 = 336.;
/// The least that is high where both are side by side.
const LEAST: f32 = 320.;
/// The picture of a recording in the list of them.
const THUMB: (f32, f32) = (92., 52.);

/// What can be recorded, how, and what was.
pub fn page(app: &SomeApp, ui: &Ui) -> Div {
    let width = ui.content();
    let top = if width < TWO_PANES {
        column()
            .w_full()
            .gap(rem(CARD_GAP))
            .child(shown(app, ui, width))
            .child(pane(app, ui))
    } else {
        let beside = width - PANE - CARD_GAP;
        let most = (ui.height - PAGE_BAR) * 0.68;
        let high = (beside * 9. / 16.).min(most).max(LEAST);
        let shown = shown(app, ui, beside).flex_1().min_w_0().h_full();
        row()
            .items_stretch()
            .w_full()
            .h(rem(high))
            .gap(rem(CARD_GAP))
            .child(shown)
            .child(pane(app, ui).w(rem(PANE)).h_full().flex_shrink_0())
    };
    let made = &app.recorder.made;
    let made = (!made.is_empty()).then(|| {
        let rows = long_list(ui, "recordings", made.len(), |index, corners| {
            recording(ui, index, &made[index], corners)
        });
        titled(texts::recorder_recordings(), Vec::new(), rows)
    });
    let content = column()
        .w_full()
        .gap(rem(GROUP_GAP))
        .child(top)
        .children(made);
    under_bar(
        page_bar(ui, texts::recorder_title(), None, None),
        scroll_page(ui, "recorder", 0., content),
    )
}

/// What can be recorded, in a card `width` dp wide: one alone fills it, and one of many is chosen.
fn shown(app: &SomeApp, ui: &Ui, width: f32) -> Div {
    let recorder = &app.recorder;
    let choices = recorder.choices();
    let ground = div()
        .relative()
        .w_full()
        .overflow_hidden()
        .rounded(rem(CONTAINER_CORNER))
        .bg(color(ColorRole::SURFACE_CONTAINER));
    let inner = width - 2. * CARD_INSET;
    let high = inner * 9. / 16. + 2. * CARD_INSET;
    let ground = match width < ui.content() {
        true => ground,
        // Under each other, it is as high as it needs to be.
        false => ground.h(rem(high.min(LEAST))),
    };
    match (choices, recorder.kind) {
        ([], _) if !recorder.looked => {
            let sign = LoadingIndicator::new("looking-at-screens", texts::loading());
            let middle = row().absolute().inset_0().justify_center();
            ground.child(middle.child(sign.contained(true)))
        }
        ([], kind) => {
            let (symbol, words) = match kind {
                Kind::Screen => ("desktop_windows", texts::recorder_no_screens()),
                Kind::Window => ("select_window", texts::recorder_no_windows()),
            };
            let sign = shaped_icon("nothing-to-record", ShapeKind::Cookie7Sided, symbol, 72.);
            let middle = row().absolute().inset_0().justify_center();
            ground.child(middle.child(place(sign, words, None)))
        }
        ([only], Kind::Screen) => {
            let picture = still(only.picture.clone(), "desktop_windows", CARD_COVER_CORNER);
            ground.child(
                div()
                    .size_full()
                    .p(rem(CARD_INSET))
                    .child(picture.size_full()),
            )
        }
        (choices, _) => {
            let columns = card_columns(inner, 200.).clamp(2, 3);
            let wide = (inner - ITEM_GAP * (columns - 1) as f32) / columns as f32;
            let target = recorder.target();
            let cards = choices.iter().enumerate().map(|(index, choice)| {
                choice_card(ui, index, choice, target == Some(choice.target), wide)
            });
            let grid = div()
                .grid()
                .grid_cols(columns as u16)
                .gap(rem(ITEM_GAP))
                .children(cards);
            // It is cut off before the round corners, which don't cut what is in the card.
            let scrolled = scroll_area(ui, "to-record", grid).size_full();
            ground.child(div().size_full().p(rem(CARD_INSET)).child(scrolled))
        }
    }
}

/// `picture` in a place of any shape, all of it, or a symbol if there is none.
fn still(picture: Option<Arc<RenderImage>>, symbol: &'static str, corner: f32) -> Div {
    let ground = div()
        .relative()
        .overflow_hidden()
        .rounded(rem(corner))
        .bg(color(ColorRole::SURFACE_CONTAINER_HIGHEST));
    let Some(picture) = picture else {
        let sign = glyph(icon(symbol), 40., ColorRole::ON_SURFACE_VARIANT);
        return ground.child(row().absolute().inset_0().justify_center().child(sign));
    };
    ground.child(
        img(picture)
            .size_full()
            .object_fit(ObjectFit::Contain)
            .rounded(rem(corner)),
    )
}

/// A window or one of several screens, `wide` dp wide.
fn choice_card(ui: &Ui, index: usize, choice: &Choice, chosen: bool, wide: f32) -> Div {
    let (ground, ink) = match chosen {
        true => (
            ColorRole::SECONDARY_CONTAINER,
            ColorRole::ON_SECONDARY_CONTAINER,
        ),
        false => (ColorRole::SURFACE_CONTAINER_HIGH, ColorRole::ON_SURFACE),
    };
    let target = choice.target;
    let inner = wide - 2. * ITEM_GAP;
    let picture = still(choice.picture.clone(), "select_window", COVER_CORNER - 4.);
    let name = line(TypeRole::LabelLarge, ink, choice.name.clone());
    column()
        .relative()
        .min_w_0()
        .p(rem(ITEM_GAP))
        .gap(rem(ITEM_GAP))
        .rounded(rem(CARD_COVER_CORNER))
        .bg(color(ground))
        .child(picture.w_full().h(rem(inner * 9. / 16.)))
        .child(div().w_full().px(rem(4.)).pb(rem(4.)).child(name))
        .child(tap(
            ("to-record", index),
            choice.name.clone(),
            all(CARD_COVER_CORNER),
            ui.act(move |app, _, _| app.recorder.choose(target)),
        ))
}

/// What is recorded, what is heard in it, and the button that begins.
fn pane(app: &SomeApp, ui: &Ui) -> Div {
    let (screen, window) = ("screen", "window");
    let kind = match app.recorder.kind {
        Kind::Screen => screen,
        Kind::Window => window,
    };
    let kinds = ConnectedButtonGroup::new("record-what", texts::recorder_title())
        .options([
            (screen, texts::recorder_screen()),
            (window, texts::recorder_window()),
        ])
        .icon(screen, icon("desktop_windows"))
        .icon(window, icon("select_window"))
        .selected(kind)
        .full_width()
        .on_change(ui.on(move |app, key: &SharedString, _, cx| {
            let kind = match key.as_ref() == window {
                true => Kind::Window,
                false => Kind::Screen,
            };
            app.record_kind(kind, cx);
        }));
    let settings = app.settings;
    let microphone = match settings.records_microphone {
        true => "mic",
        false => "mic_off",
    };
    let switches = column()
        .w_full()
        .child(switch_row(
            ui,
            ("record-sound", "record-sound-switch"),
            ("volume_up", texts::recorder_sound()),
            settings.records_sound,
            |app| app.set(|settings| settings.records_sound = !settings.records_sound),
        ))
        .child(switch_row(
            ui,
            ("record-microphone", "record-microphone-switch"),
            (microphone, texts::recorder_microphone()),
            settings.records_microphone,
            SomeApp::toggle_recorded_voice,
        ));
    let start = primary_button("start-recording", ButtonVariant::Filled)
        .icon(icon("radio_button_checked"))
        .child(texts::recorder_start())
        .w_full()
        .disabled(app.recorder.target().is_none())
        .on_click(ui.act(|app, window, cx| app.start_recording(window, cx)));
    card()
        .child(kinds)
        .child(switches)
        .child(div().flex_1())
        .child(start)
}

/// Something that is `on` or not, by its symbol and its name. All of the row toggles it.
fn switch_row(
    ui: &Ui,
    (id, switch): (&'static str, &'static str),
    (symbol, label): (&'static str, &'static str),
    on: bool,
    toggle: fn(&mut SomeApp),
) -> Div {
    let switch = MaterialSwitch::new(switch, label)
        .show_label(false)
        .checked(on)
        .icons(SwitchIcons::Selected)
        .on_change(ui.on(move |app, _: &bool, _, _| toggle(app)));
    let press = ui.act(move |app, _, _| toggle(app));
    row()
        .relative()
        .w_full()
        .h(rem(56.))
        .gap(rem(16.))
        .child(tap(id, label, all(COVER_CORNER), press))
        .child(glyph(icon(symbol), 24., ColorRole::ON_SURFACE_VARIANT))
        .child(line(TypeRole::BodyLarge, ColorRole::ON_SURFACE, label).flex_1())
        .child(actions().child(switch))
}

/// One that was made, which a click plays.
fn recording(ui: &Ui, index: usize, media: &Media, corners: Corners<Pixels>) -> Div {
    let Some((video, path)) = media
        .video()
        .zip(media.file().map(|file| file.path.clone()))
    else {
        return div();
    };
    let (cut, shown) = (path.clone(), path);
    let cut = icon_button(
        ("cut-recording", index),
        "content_cut",
        texts::media_cut(),
        ui.act(move |app, _, cx| {
            app.open_tool(Tool::Cut, cx);
            app.open_media(cut.clone(), cx);
        }),
    );
    let show = icon_button(
        ("show-recording", index),
        "folder_open",
        texts::media_show_in_folder(),
        move |_, _, cx| cx.reveal_path(&shown),
    );
    let items = Items::new(vec![media.clone()]);
    let delete = icon_button(
        ("delete-recording", index),
        "delete",
        texts::delete(),
        ui.act(move |app, _, _| app.ask_about(Dialog::DeleteFiles, items.clone())),
    );
    let picture = cover(media.picture(), COVER_CORNER)
        .w(rem(THUMB.0))
        .h(rem(THUMB.1));
    let video = video.clone();
    Row::new(("recording", index), media.title(), picture)
        .corners(corners)
        .trailing(row().child(cut).child(show).child(delete))
        .on_click(ui.act(move |app, _, cx| app.play_video(video.clone(), cx)))
}

/// All that the window is while it records. It is dragged by whatever isn't a button.
pub fn bar(app: &SomeApp, ui: &Ui) -> Div {
    let ground = row()
        .debug_selector(|| "recording-bar".into())
        .size_full()
        .pl(rem(24.))
        .pr(rem(12.))
        .gap(rem(4.))
        .window_control_area(WindowControlArea::Drag)
        .bg(color(ColorRole::SURFACE_CONTAINER_HIGH));
    match &app.recorder.running {
        Some(running) => ground.children(bar_parts(ui, running)),
        None => ground,
    }
}

fn bar_parts(ui: &Ui, running: &Running) -> Vec<AnyElement> {
    let phase = running.phase;
    let time = match phase {
        Phase::Counting(left) => left.to_string(),
        _ => words::length(running.seconds),
    };
    // It is only full while something is recorded.
    let dot = div()
        .size(rem(12.))
        .flex_shrink_0()
        .mr(rem(8.))
        .rounded_full()
        .border(rem(2.))
        .border_color(color(ColorRole::ERROR))
        .when(phase == Phase::Running, |dot| {
            dot.bg(color(ColorRole::ERROR))
        });
    let time = line(TypeRole::TitleMedium, ColorRole::ON_SURFACE, time).flex_1();
    // A button, where the window would be dragged otherwise.
    let control = |id: &'static str, button: AnyElement| {
        let place = title_bar_control(div()).debug_selector(|| id.into());
        place.child(button).into_any_element()
    };
    let (symbol, label) = match running.hears {
        true => ("mic", texts::recorder_microphone_off()),
        false => ("mic_off", texts::recorder_microphone_on()),
    };
    let microphone = || {
        let toggle = ui.act(|app, _, _| app.toggle_recorded_voice());
        let button = icon_button("bar-microphone", symbol, label, toggle);
        control("bar-microphone", button)
    };
    let mut parts = vec![dot.into_any_element(), time.into_any_element()];
    match phase {
        Phase::Counting(_) => {
            let call_off = ui.act(|app, _, _| app.call_off_recording());
            let close = icon_button("call-off", "close", texts::cancel(), call_off);
            parts.extend([microphone(), control("call-off", close)]);
        }
        Phase::Running | Phase::Paused => {
            let (symbol, label) = match phase {
                Phase::Paused => ("play_arrow", texts::recorder_resume()),
                _ => ("pause", texts::recorder_pause()),
            };
            let pause = ui.act(|app, _, _| app.pause_recording());
            let pause = icon_button("pause-recording", symbol, label, pause);
            let label = texts::recorder_stop();
            let stop = IconButton::new("stop-recording", filled("stop"), label)
                .variant(IconButtonVariant::Filled)
                .on_click(ui.act(|app, _, _| app.stop_recording()));
            let stop = tip(stop, "stop-recording", label).into_any_element();
            parts.extend([
                microphone(),
                control("pause-recording", pause),
                control("stop-recording", stop),
            ]);
        }
        Phase::Saving => {
            let saving = LoadingIndicator::new("saving-recording", texts::recorder_saving());
            parts.push(saving.into_any_element());
        }
    }
    parts
}
