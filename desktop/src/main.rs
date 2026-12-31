#![windows_subsystem = "windows"]

mod about_file;
mod actions;
mod app;
mod arrivals;
#[cfg(not(feature = "capture"))]
mod background;
mod bench;
mod browser;
#[cfg(feature = "capture")]
mod capture;
mod computer;
mod controls;
mod deck;
mod details;
mod dimens;
mod downloader;
mod downloads;
mod feeds;
mod files;
mod film;
mod frame;
mod gather;
#[cfg(not(feature = "capture"))]
mod handed;
#[cfg(not(feature = "capture"))]
mod host;
mod icu;
mod keys;
mod language;
mod library;
mod links;
mod local;
mod logging;
mod media;
mod microphone;
#[cfg(not(feature = "capture"))]
mod notices;
mod pictures;
mod player;
mod queue;
mod recognition;
mod recorder;
#[cfg(any(test, feature = "capture"))]
mod sample;
mod saver;
mod screens;
mod settings;
mod shell;
mod small;
mod source;
mod subscriptions;
mod sync;
mod system;
mod theme;
mod tracks;
mod transfers;
mod ui;
mod updates;
mod views;
mod volume;
#[cfg_attr(feature = "capture", allow(dead_code))]
mod wallpaper;
mod words;
mod zoom;

use std::borrow::Cow;

use gpui_base::LayoutDirection;
use gpui_kit::{prelude::*, *};
use gpui_kit_material::{components::title_bar_window_options, icons::Assets};
use some_core::Store;

#[cfg(not(feature = "capture"))]
use crate::source::Services;
use crate::{app::SomeApp, settings::Settings};

fn main() {
    // Pictures of the design say nothing of how the app does.
    logging::init((!cfg!(feature = "capture")).then(logging::file).flatten());
    // The browser started it for its extension, which only wants an answer.
    #[cfg(not(feature = "capture"))]
    if host::answers() {
        return;
    }
    #[cfg(not(feature = "capture"))]
    if let [only] = &std::env::args_os().skip(1).collect::<Vec<_>>()[..] {
        if only == background::BACKGROUND {
            return background::run();
        }
        // The installer is about to take the app away.
        if only == handed::LEAVE {
            background::dismiss();
            return background::wait();
        }
    }
    // Before anything of the user's is opened, which another Some may have.
    #[cfg(not(feature = "capture"))]
    let given = handed::given();
    #[cfg(not(feature = "capture"))]
    let starts = handed::starts(&given);
    #[cfg(not(feature = "capture"))]
    let Some(given) = handed::claim(&handed::pipe(), given) else {
        return;
    };
    #[cfg(not(feature = "capture"))]
    let told = given.clone();
    #[cfg(not(feature = "capture"))]
    background::dismiss();
    #[cfg(not(feature = "capture"))]
    let services = Services::new();
    #[cfg(feature = "capture")]
    let services = capture::services();
    let stores = [services.store.clone(), services.cache.clone()];
    let library = services.library.clone();
    let (downloader, saver) = (services.downloader.clone(), services.saver.clone());
    if services.saved.is_some() {
        std::thread::spawn(downloads::clear_parts);
    }
    // While the rest starts. The pictures of the screens have the same colours on every computer.
    #[cfg(not(feature = "capture"))]
    let colors = std::thread::spawn(theme::Colors::of_wallpaper);
    let settings = Settings::new(&services.store);
    language::speak(settings.language);
    gpui_kit::application()
        .with_assets(Assets::new())
        .with_quit_mode(QuitMode::LastWindowClosed)
        .run(move |cx| {
            cx.text_system()
                .add_fonts(vec![
                    Cow::Borrowed(include_bytes!("../assets/fonts/Roboto-Regular.ttf")),
                    Cow::Borrowed(include_bytes!("../assets/fonts/Roboto-Medium.ttf")),
                    Cow::Borrowed(include_bytes!("../assets/fonts/Roboto-SemiBold.ttf")),
                ])
                .expect("the bundled fonts load");
            gpui_kit::init(cx);
            // It follows Windows' language, but the pages are only laid out from left to right.
            LayoutDirection::Ltr.set_global(cx);
            gpui_kit_material::init(cx);

            let window_size = size(px(1280.), px(840.));
            let mut options =
                title_bar_window_options("Some", px(dimens::TITLE_BAR), window_size, cx);
            options.window_min_size = Some(size(px(400.), px(480.)));
            #[cfg(not(feature = "capture"))]
            {
                // It shows once it is as large as it is to be.
                options.show = starts.is_none();
            }

            let opened = gpui_kit::open_window(options, cx, move |window, cx| {
                #[cfg(not(feature = "capture"))]
                {
                    if let Ok(colors) = colors.join() {
                        theme::set_wallpaper(colors);
                    }
                    wallpaper::follow(window, cx);
                }
                theme::init(settings.look(), cx);
                let app = cx.new(|cx| SomeApp::new(services, window, cx));
                #[cfg(not(feature = "capture"))]
                app.update(cx, |app, cx| {
                    if let Some(player) = starts {
                        app.start_for(player, window, cx);
                    }
                    app.follow_handed(given, cx);
                });
                #[cfg(feature = "capture")]
                capture::run(&app, window, cx);
                app
            });
            cx.spawn(async move |_| -> Result<()> {
                opened.await?;
                Ok(())
            })
            .detach_and_log_err(cx);
            cx.activate(true);
        });
    stores.iter().for_each(Store::flush);
    library.flush();
    #[cfg(not(feature = "capture"))]
    background::take_over(downloader.as_deref(), saver.as_deref(), &told, &stores[0]);
    #[cfg(feature = "capture")]
    drop((downloader, saver));
}
