//! The tool that downloads what links lead to.

use std::path::Path;

use gpui_kit::{prelude::*, *};
use gpui_kit_material::prelude::*;
use some_core::{
    Saving,
    downloader::{Download, Failure, Quality, Stage},
};

use crate::{
    app::{Dialog, SomeApp},
    browser,
    dimens::*,
    media::Items,
    saver,
    ui::*,
    words,
};

use super::bench::card;
use super::transfer::{BUTTON, SIGN, icon_button, place, thumb, titled};

/// A field for a link over what is being downloaded and what is there.
pub fn page(app: &SomeApp, ui: &Ui, cx: &App) -> Div {
    let downloads = &app.downloader.state.downloads;
    let is_done = |it: &&Download| matches!(it.stage, Stage::Done(_));
    let going: Vec<_> = downloads.iter().filter(|it| !is_done(it)).collect();
    let done = done(app);
    let content = column().gap(rem(GROUP_GAP)).child(link(app, ui, cx));
    let own = app.downloads.running.all();
    let has_any = !(going.is_empty() && own.is_empty() && done.is_empty());
    let content = if !has_any {
        let sign = shaped_icon("no-downloads", ShapeKind::Cookie6Sided, "download", SIGN);
        let message = texts::downloader_empty_message();
        let extension = material_button("get-extension", ButtonVariant::Tonal)
            .icon(icon("extension"))
            .child(texts::downloader_extension())
            .on_click(ui.act(|app, _, _| app.ask(Dialog::Extension)));
        let empty = place(sign, texts::downloader_empty(), Some(message.into()));
        content.child(empty.child(extension))
    } else {
        let count = own.len() + going.len();
        let going = (count > 0).then(|| {
            let rows = segments(count, |index, corners| match own.get(index) {
                Some(download) => own_row(ui, download, corners),
                None => going_row(ui, going[index - own.len()], corners),
            });
            titled(texts::downloader_going(), Vec::new(), rows)
        });
        let done = (!done.is_empty()).then(|| {
            let clear = material_button("clear-downloads", ButtonVariant::Text)
                .child(texts::clear())
                .on_click(ui.act(|app, _, _| app.clear_downloads()));
            let rows = long_list(ui, "downloaded", done.len(), |index, corners| {
                done_row(ui, &done[index], corners)
            });
            titled(
                texts::downloader_finished(),
                vec![clear.into_any_element()],
                rows,
            )
        });
        content.children(going).children(done)
    };
    under_bar(
        page_bar(
            ui,
            texts::downloader_title(),
            None,
            has_any.then(|| {
                icon_button(
                    "extension",
                    "extension",
                    texts::downloader_extension(),
                    ui.act(|app, _, _| app.ask(Dialog::Extension)),
                )
            }),
        ),
        scroll_page(ui, "downloader", 0., content),
    )
}

/// The field for a link, and the button that downloads what it leads to.
fn link(app: &SomeApp, ui: &Ui, cx: &App) -> Div {
    let is_empty = app.link_input.read(cx).value().trim().is_empty();
    let field = TextField::new("download-link", &app.link_input)
        .label(texts::downloader_link())
        .outlined()
        .density(TextFieldDensity::Compact)
        .w_full();
    let button = material_button("download-link-done", ButtonVariant::Filled)
        .child(texts::download())
        .disabled(is_empty)
        .on_click(ui.act(|app, window, cx| app.download_typed(window, cx)));
    card().child(
        row()
            .w_full()
            .gap(rem(ITEM_GAP))
            .child(div().flex_1().min_w_0().child(field))
            .child(div().flex_shrink_0().child(button)),
    )
}

/// How far `download` is, or what it waits for. How fast it goes is only said where there is room.
fn status(ui: &Ui, download: &Download) -> String {
    let so_far = || {
        let got = words::size(download.got);
        match (download.size, download.progress()) {
            // A size that is only guessed would go up and down.
            (_, Some(progress)) if download.guessed => {
                format!("{got} · {}", texts::percent((progress * 100.) as u32))
            }
            (Some(size), _) if !download.guessed => format!("{got} / {}", words::size(size)),
            _ => got,
        }
    };
    match &download.stage {
        Stage::Looking => texts::downloader_looking().into(),
        Stage::Choosing => texts::downloader_choosing().into(),
        Stage::Waiting => texts::transfer_queued().into(),
        Stage::Running => {
            let mut said = vec![so_far()];
            if ui.wide && download.speed > 0 {
                said.push(texts::transfer_speed_value(words::size(download.speed)));
            }
            let left = download.seconds_left().map(words::length);
            said.extend(left.map(texts::transfer_left));
            said.join(" · ")
        }
        Stage::Reconnecting => texts::downloader_reconnecting().into(),
        Stage::Joining => texts::downloader_joining().into(),
        Stage::Paused if download.got > 0 => {
            format!("{} · {}", texts::downloader_paused(), so_far())
        }
        Stage::Paused => texts::downloader_paused().into(),
        Stage::Failed(failure) => reason(*failure).into(),
        Stage::Done(_) => String::new(),
    }
}

/// Why a download failed.
pub fn reason(failure: Failure) -> &'static str {
    match failure {
        Failure::Page => texts::downloader_error_page(),
        Failure::Protected => texts::downloader_error_protected(),
        Failure::Live => texts::downloader_error_live(),
        Failure::Unsupported => texts::downloader_error_unsupported(),
        Failure::Refused => texts::downloader_error_refused(),
        Failure::Unreachable => texts::downloader_error_unreachable(),
        Failure::Unreadable => texts::downloader_error_unreadable(),
        Failure::Full => texts::storage_full(),
        Failure::Unwritable => texts::downloader_error_unwritable(),
    }
}

/// The ID of a part of the row of `download`, which stays the same while others come and go.
fn part(of: &'static str, download: &Download) -> ElementId {
    (ElementId::from(SharedString::from(download.id.clone())), of).into()
}

/// A download that isn't there yet.
fn going_row(ui: &Ui, download: &Download, corners: Corners<Pixels>) -> Div {
    let button = |of, symbol, label, act: fn(&mut SomeApp, &str)| {
        let id = download.id.clone();
        icon_button(
            part(of, download),
            symbol,
            label,
            ui.act(move |app, _, _| act(app, &id)),
        )
    };
    let control = match &download.stage {
        Stage::Running | Stage::Reconnecting if !download.resumes => None,
        Stage::Looking | Stage::Choosing | Stage::Joining | Stage::Done(_) => None,
        Stage::Waiting | Stage::Running | Stage::Reconnecting => Some(button(
            "pause-download",
            "pause",
            texts::player_pause(),
            |app, id| app.pause_download(id),
        )),
        Stage::Paused => Some(button(
            "resume-download",
            "play_arrow",
            texts::downloader_resume(),
            |app, id| app.resume_download(id),
        )),
        // It would be the same another time.
        Stage::Failed(Failure::Page | Failure::Protected | Failure::Unsupported) => None,
        Stage::Failed(_) => Some(button(
            "retry-download",
            "refresh",
            texts::retry(),
            |app, id| app.resume_download(id),
        )),
    };
    let label = match download.stage {
        Stage::Failed(_) => texts::downloader_remove(),
        _ => texts::download_cancel(),
    };
    let cancel = button("cancel-download", "close", label, SomeApp::drop_download);

    let bar = LinearProgress::new(part("download-progress", download), download.name.clone());
    let bar = match download.stage {
        Stage::Looking | Stage::Joining => Some(bar.wavy()),
        Stage::Running => Some(bar.wavy().value(download.progress())),
        Stage::Reconnecting | Stage::Paused | Stage::Waiting if download.got > 0 => {
            // Without its size there is nothing to say.
            download
                .progress()
                .map(|progress| bar.value(Some(progress)))
        }
        _ => None,
    };
    let line = Row::new(
        part("download", download),
        download.name.clone(),
        // A video has no ending before it is chosen as what to save it.
        match &download.video {
            Some(_) if download.stage == Stage::Choosing => thumb("video.mp4", None),
            _ => thumb(&download.name, None),
        },
    )
    .details(status(ui, download))
    .failed(matches!(download.stage, Stage::Failed(_)))
    .below(bar.map(|bar| row().w_full().h(rem(24.)).child(bar)))
    .corners(corners)
    .trailing(
        // The bars end below each other.
        row()
            .child(div().size(rem(BUTTON)).children(control))
            .child(cancel),
    );
    if download.stage == Stage::Choosing {
        let id = download.id.clone();
        return line.on_click(ui.act(move |app, window, cx| app.choose_download(&id, window, cx)));
    }
    line.still()
}

/// A song or a video of YouTube that is being saved.
fn own_row(ui: &Ui, download: &saver::Download, corners: Corners<Pixels>) -> Div {
    let (media, saving) = (&download.media, download.saving);
    let id = |of: &'static str| {
        let media = SharedString::from(format!("{saving:?} {}", media.id()));
        ElementId::from((ElementId::from(media), of))
    };
    let items = Items::new(vec![media.clone()]);
    let cancel = icon_button(
        id("cancel-own"),
        "close",
        texts::download_cancel(),
        ui.act(move |app, _, _| app.stop_downloads(&items, saving)),
    );
    // It first waits for its turn or for YouTube.
    let progress = Some(download.progress).filter(|progress| *progress > 0.);
    let bar = LinearProgress::new(id("own-progress"), media.title())
        .wavy()
        .value(progress);
    let what = match saving {
        _ if download.lost => texts::downloader_reconnecting(),
        _ if download.progress >= 1. => texts::downloader_joining(),
        Saving::Video => texts::video(),
        Saving::Sound => texts::downloader_sound(),
    };
    Row::new(
        id("own"),
        media.title(),
        row_cover(&Face::of(media), ROW_COVER),
    )
    .details(what)
    .below(Some(row().w_full().h(rem(24.)).child(bar)))
    .corners(corners)
    .trailing(row().child(div().size(rem(BUTTON))).child(cancel))
    .still()
}

/// A download that is there.
struct There<'a> {
    from: Origin,
    /// When it was wished for
    since: u64,
    path: &'a Path,
}

/// What a download came from.
#[derive(Clone)]
enum Origin {
    /// The link of the download with this ID
    Link(String),
    /// YouTube, with this number
    YouTube(u64),
}

/// All that is there, the newest first.
fn done(app: &SomeApp) -> Vec<There<'_>> {
    let linked = app.downloader.state.downloads.iter().filter_map(|it| {
        let Stage::Done(path) = &it.stage else {
            return None;
        };
        Some(There {
            from: Origin::Link(it.id.clone()),
            since: it.since,
            path,
        })
    });
    let saved = app.downloads.done.iter().map(|it| There {
        from: Origin::YouTube(it.number),
        since: it.since,
        path: &it.path,
    });
    let mut all: Vec<_> = linked.chain(saved).collect();
    all.sort_by_key(|it| std::cmp::Reverse(it.since));
    all
}

fn done_row(ui: &Ui, download: &There, corners: Corners<Pixels>) -> Div {
    let (path, from) = (download.path, download.from.clone());
    let id = match &from {
        Origin::Link(id) => id.clone(),
        Origin::YouTube(number) => format!("youtube {number}"),
    };
    let part = |name: &'static str| ElementId::from((SharedString::from(id.clone()).into(), name));
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let (opened, shown) = (path.to_owned(), path.to_owned());
    let show = icon_button(
        part("show-download"),
        "folder_open",
        texts::media_show_in_folder(),
        move |_, _, cx| cx.reveal_path(&shown),
    );
    let remove = icon_button(
        part("remove-download"),
        "close",
        texts::downloader_remove(),
        ui.act(move |app, _, _| match &from {
            Origin::Link(id) => app.remove_download(id),
            Origin::YouTube(number) => app.forget_saved(|it| it.number != *number),
        }),
    );
    Row::new(
        part("downloaded"),
        name.clone().into_owned(),
        thumb(&name, Some(path)),
    )
    .corners(corners)
    .trailing(row().child(show).child(remove))
    .on_click(ui.act(move |app, _, cx| app.open_downloaded(opened.clone(), cx)))
}

/// What a quality is called.
fn name_of(quality: &Quality) -> String {
    if quality.lines == 0 {
        // Nobody says how large it is.
        return texts::video().into();
    }
    let rate = quality.rate.map(|rate| rate.to_string());
    let name = format!("{}p{}", quality.lines, rate.unwrap_or_default());
    words::quality(&name, quality.lines)
}

/// What is asked about a video before it is downloaded: what it is to be called, and what of it.
pub fn choice(app: &SomeApp, ui: &Ui) -> Div {
    let Some(choosing) = &app.downloader.choosing else {
        return div();
    };
    let group = |title: &'static str, content: AnyElement| {
        let title = text(TypeRole::TitleSmall, ColorRole::ON_SURFACE_VARIANT, title);
        column()
            .w_full()
            .gap(rem(ITEM_GAP))
            .child(title)
            .child(content)
    };
    let name = TextField::new("download-name", &app.name_input)
        .label(texts::name())
        .w_full();
    let (video, sound) = ("video", "sound");
    let format = ConnectedButtonGroup::new("download-format", texts::downloader_format())
        .options([(video, texts::video()), (sound, texts::downloader_sound())])
        .icon(video, icon("movie"))
        .icon(sound, icon("music_note"))
        .selected(match choosing.saving {
            Saving::Video => video,
            Saving::Sound => sound,
        })
        .on_change(ui.on(move |app, picked: &SharedString, _, _| {
            app.pick_choice(|choosing| {
                choosing.saving = match picked.as_ref() == sound {
                    true => Saving::Sound,
                    false => Saving::Video,
                }
            });
        }));
    let option = |id: (&'static str, usize), name: String, end: Option<String>, picked, corners| {
        let symbol = match picked {
            true => "radio_button_checked",
            false => "radio_button_unchecked",
        };
        let row = icon_row(id, symbol, name)
            .title_role(TypeRole::BodyLarge)
            .corners(corners)
            .selected(picked);
        match end {
            Some(end) => row.ending(text(
                TypeRole::BodyMedium,
                ColorRole::ON_SURFACE_VARIANT,
                end,
            )),
            None => row,
        }
    };
    let all = app.downloader.qualities();
    // One that nobody knows anything of is nothing to choose.
    let is_choice = all.len() > 1 || all.iter().any(|it| it.lines > 0);
    let qualities = (choosing.saving == Saving::Video && is_choice).then(|| {
        let rows = segments(all.len(), |index, corners| {
            let picked = index == choosing.quality;
            let size = all[index].size.map(words::size);
            option(
                ("quality", index),
                name_of(&all[index]),
                size,
                picked,
                corners,
            )
            .on_click(ui.act(move |app, _, _| app.pick_choice(|choosing| choosing.quality = index)))
        });
        group(texts::downloader_quality(), rows.into_any_element())
    });
    let sounds = all.get(choosing.quality).map(|it| &it.sounds);
    let sounds = sounds.filter(|sounds| !sounds.is_empty()).map(|sounds| {
        let rows = segments(sounds.len(), |index, corners| {
            let picked = index == choosing.sound;
            let name = sounds[index].clone();
            option(("sound", index), name, None, picked, corners).on_click(
                ui.act(move |app, _, _| app.pick_choice(|choosing| choosing.sound = index)),
            )
        });
        group(texts::downloader_audio(), rows.into_any_element())
    });
    column()
        .w_full()
        .gap(rem(CARD_GAP))
        .child(name)
        .child(group(texts::downloader_format(), format.into_any_element()))
        .children(qualities)
        .children(sounds)
}

/// How the browser gets its extension, which has to be loaded from the folder it is in.
pub fn extension() -> Div {
    let step = |number: usize, said: &'static str| {
        let ink = ColorRole::ON_SECONDARY_CONTAINER;
        let sign = row()
            .size(rem(32.))
            .flex_shrink_0()
            .justify_center()
            .rounded_full()
            .bg(color(ColorRole::SECONDARY_CONTAINER))
            .child(text(TypeRole::LabelLarge, ink, number.to_string()));
        let said = text(TypeRole::BodyLarge, ColorRole::ON_SURFACE, said).flex_1();
        row().w_full().gap(rem(16.)).child(sign).child(said)
    };
    let folder = browser::extension().map(|folder| {
        text(
            TypeRole::BodyMedium,
            ColorRole::ON_SURFACE,
            folder.display().to_string(),
        )
        .w_full()
        .p(rem(16.))
        .rounded(rem(COVER_CORNER))
        .bg(color(ColorRole::SURFACE_CONTAINER_HIGHEST))
    });
    column()
        .w_full()
        .gap(rem(16.))
        .child(step(1, texts::downloader_extension_open()))
        .child(step(2, texts::downloader_extension_mode()))
        .child(step(3, texts::downloader_extension_load()))
        .children(folder)
}
