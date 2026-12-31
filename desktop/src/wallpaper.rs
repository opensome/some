//! The colour of the desktop's wallpaper, which the app's colours are made from as on the phone.

mod source_color;

use std::{thread, time::Duration};

use async_channel::{Receiver, Sender};
use gpui_kit::{App, Window};
use windows::{
    Win32::{
        Foundation::GENERIC_READ,
        Graphics::Imaging::{
            CLSID_WICImagingFactory, GUID_WICPixelFormat32bppBGRA, IWICImagingFactory,
            WICBitmapInterpolationModeFant, WICConvertBitmapSource, WICDecodeMetadataCacheOnDemand,
        },
        System::{
            Com::{CLSCTX_ALL, CLSCTX_INPROC_SERVER, CoCreateInstance},
            Registry::{
                HKEY, HKEY_CURRENT_USER, KEY_NOTIFY, REG_NOTIFY_CHANGE_LAST_SET,
                RegNotifyChangeKeyValue, RegOpenKeyExW,
            },
        },
        UI::Shell::{DesktopWallpaper, IDesktopWallpaper},
    },
    core::{HSTRING, Owned, PCWSTR, Result, w},
};

use crate::{
    computer::{Shell, taken},
    theme::{self, Colors},
};

/// How many pixels the colour is taken from at most, as on Android.
const AREA: f64 = 112. * 112.;
/// How long Windows takes to write all of a change down.
const SETTLED: Duration = Duration::from_millis(300);

/// What is on the desktop.
enum Wallpaper {
    Picture(String),
    /// Nothing but this colour, as ARGB
    Color(u32),
}

fn wallpaper() -> Result<Wallpaper> {
    // SAFETY: the shell's own object, used on the thread it was made on.
    unsafe {
        let desktop: IDesktopWallpaper = CoCreateInstance(&DesktopWallpaper, None, CLSCTX_ALL)?;
        let picture = |monitor: PCWSTR| {
            let path = desktop.GetWallpaper(monitor).ok();
            path.and_then(|path| taken(path))
                .filter(|path| !path.is_empty())
        };
        // There is no answer for all monitors at once if they differ. The first one stands for them.
        let first = || {
            let monitor = taken(desktop.GetMonitorDevicePathAt(0).ok()?)?;
            picture(PCWSTR(HSTRING::from(monitor).as_ptr()))
        };
        if let Some(path) = picture(PCWSTR::null()).or_else(first) {
            return Ok(Wallpaper::Picture(path));
        }
        let [red, green, blue, _] = desktop.GetBackgroundColor()?.0.to_le_bytes();
        Ok(Wallpaper::Color(u32::from_be_bytes([
            255, red, green, blue,
        ])))
    }
}

/// The pixels of the picture at `path` once it is small, as ARGB. The thumbnails Windows keeps would be
/// quicker, but the first one it makes of a picture has other colours than those after it.
fn pixels(path: &str) -> Result<Vec<u32>> {
    // SAFETY: Windows' own objects, used on the thread they were made on, and a buffer that has room.
    unsafe {
        let factory: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let decoder = factory.CreateDecoderFromFilename(
            &HSTRING::from(path),
            None,
            GENERIC_READ,
            WICDecodeMetadataCacheOnDemand,
        )?;
        let picture = decoder.GetFrame(0)?;
        let (mut width, mut height) = (0, 0);
        picture.GetSize(&mut width, &mut height)?;
        let scale = (AREA / (f64::from(width) * f64::from(height)))
            .sqrt()
            .min(1.);
        let [width, height] = [width, height].map(|side| ((f64::from(side) * scale) as u32).max(1));
        let small = factory.CreateBitmapScaler()?;
        small.Initialize(&picture, width, height, WICBitmapInterpolationModeFant)?;
        let small = WICConvertBitmapSource(&GUID_WICPixelFormat32bppBGRA, &small)?;
        let mut bytes = vec![0; width as usize * height as usize * 4];
        small.CopyPixels(std::ptr::null(), width * 4, &mut bytes)?;
        let pixels = bytes.as_chunks().0.iter().copied().map(u32::from_le_bytes);
        // Google's code leaves out what can be seen through too.
        Ok(pixels.filter(|pixel| pixel >> 24 == 255).collect())
    }
}

/// The colour that stands for the wallpaper, as `0xRRGGBB`. There is none if it is gray or can't be read.
pub fn seed() -> Option<u32> {
    let _shell = Shell::enter();
    let pixels = wallpaper().and_then(|wallpaper| match wallpaper {
        Wallpaper::Picture(path) => pixels(&path),
        Wallpaper::Color(color) => Ok(vec![color]),
    });
    match pixels {
        Ok(pixels) => source_color::source_color(&pixels).map(|color| color & 0xff_ffff),
        Err(error) => {
            log::warn!("couldn't read the wallpaper: {error}");
            None
        }
    }
}

/// Tells `changed` whenever Windows writes something down where it keeps the wallpaper and the colour
/// behind it. It has a message for windows too, but doesn't send it when the shell sets the wallpaper.
fn watch(changed: &Sender<()>) -> Result<()> {
    let mut settings = HKEY::default();
    // SAFETY: the key is the caller's, which closes it.
    let settings = unsafe {
        let name = w!("Control Panel");
        RegOpenKeyExW(HKEY_CURRENT_USER, name, None, KEY_NOTIFY, &mut settings).ok()?;
        Owned::new(settings)
    };
    while !changed.is_closed() {
        // SAFETY: the key is open. This waits for the next change.
        unsafe {
            RegNotifyChangeKeyValue(*settings, true, REG_NOTIFY_CHANGE_LAST_SET, None, false)
        }
        .ok()?;
        // One that waits stands for all that come before it is taken.
        _ = changed.try_send(());
    }
    Ok(())
}

fn changes() -> Receiver<()> {
    let (sender, receiver) = async_channel::bounded(1);
    thread::spawn(move || {
        if let Err(error) = watch(&sender) {
            log::warn!("the colours don't follow the wallpaper: {error}");
        }
    });
    receiver
}

/// Gives the app the colours of each wallpaper the user changes to.
pub fn follow(window: &Window, cx: &App) {
    let changes = changes();
    window
        .spawn(cx, async move |cx| {
            while changes.recv().await.is_ok() {
                cx.background_executor().timer(SETTLED).await;
                let colors = blocking::unblock(Colors::of_wallpaper).await;
                let shown = cx.update(|window, _| {
                    theme::set_wallpaper(colors);
                    window.refresh();
                });
                if shown.is_err() {
                    break;
                }
            }
        })
        .detach();
}
