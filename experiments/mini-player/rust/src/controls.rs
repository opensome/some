//! What plays, as Windows shows it over its volume and on the lock screen, and the media keys.

use windows::{
    Foundation::{TimeSpan, TypedEventHandler},
    Media::{
        MediaPlaybackStatus, MediaPlaybackType, SystemMediaTransportControls,
        SystemMediaTransportControlsButton as Button,
        SystemMediaTransportControlsButtonPressedEventArgs,
        SystemMediaTransportControlsTimelineProperties,
    },
    Storage::Streams::{DataWriter, InMemoryRandomAccessStream, RandomAccessStreamReference},
    Win32::{
        Foundation::{HWND, LPARAM, WPARAM},
        System::WinRT::ISystemMediaTransportControlsInterop,
        UI::WindowsAndMessaging::{PostMessageW, WM_APP},
    },
    core::{HSTRING, Ref, Result, factory},
};

use crate::sound::Song;

/// What the window is told that is pressed, with one of [`Press`].
pub const PRESSED: u32 = WM_APP + 4;

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(usize)]
pub enum Press {
    Play,
    Pause,
    Next,
    Previous,
}

impl Press {
    pub fn of(number: usize) -> Option<Self> {
        let all = [Self::Play, Self::Pause, Self::Next, Self::Previous];
        all.into_iter().find(|press| *press as usize == number)
    }
}

pub struct Controls(SystemMediaTransportControls);

impl Controls {
    pub fn new(window: HWND) -> Result<Self> {
        let interop =
            factory::<SystemMediaTransportControls, ISystemMediaTransportControlsInterop>()?;
        // SAFETY: the window is open.
        let controls: SystemMediaTransportControls = unsafe { interop.GetForWindow(window) }?;
        controls.SetIsPlayEnabled(true)?;
        controls.SetIsPauseEnabled(true)?;
        controls.SetIsPreviousEnabled(true)?;
        let window = window.0 as isize;
        // It comes on a thread of Windows' own.
        type Pressed = SystemMediaTransportControlsButtonPressedEventArgs;
        controls.ButtonPressed(&TypedEventHandler::new(move |_, event: Ref<Pressed>| {
            let press = match event.ok()?.Button()? {
                Button::Play => Press::Play,
                Button::Pause => Press::Pause,
                Button::Next => Press::Next,
                Button::Previous => Press::Previous,
                _ => return Ok(()),
            };
            let press = WPARAM(press as usize);
            // SAFETY: a window that is gone only makes it fail.
            _ = unsafe { PostMessageW(Some(HWND(window as _)), PRESSED, press, LPARAM(0)) };
            Ok(())
        }))?;
        Ok(Self(controls))
    }

    /// Shows another song.
    pub fn show(&self, song: &Song, has_next: bool) -> Result<()> {
        let display = self.0.DisplayUpdater()?;
        display.SetType(MediaPlaybackType::Music)?;
        let about = display.MusicProperties()?;
        about.SetTitle(&HSTRING::from(&song.title))?;
        about.SetArtist(&HSTRING::from(&song.artist))?;
        let cover = song.cover.as_deref().and_then(|cover| picture(cover).ok());
        display.SetThumbnail(cover.as_ref())?;
        display.Update()?;
        self.0.SetIsNextEnabled(has_next)
    }

    pub fn tell(&self, playing: bool, at: f64, length: f64) -> Result<()> {
        self.0.SetPlaybackStatus(match playing {
            true => MediaPlaybackStatus::Playing,
            false => MediaPlaybackStatus::Paused,
        })?;
        let time = |seconds: f64| TimeSpan {
            Duration: (seconds * 1e7) as i64,
        };
        let line = SystemMediaTransportControlsTimelineProperties::new()?;
        line.SetPosition(time(at))?;
        line.SetMaxSeekTime(time(length))?;
        line.SetEndTime(time(length))?;
        self.0.UpdateTimelineProperties(&line)
    }
}

/// A picture as Windows takes it
fn picture(file: &[u8]) -> Result<RandomAccessStreamReference> {
    let stream = InMemoryRandomAccessStream::new()?;
    let writer = DataWriter::CreateDataWriter(&stream.GetOutputStreamAt(0)?)?;
    writer.WriteBytes(file)?;
    writer.StoreAsync()?.join()?;
    RandomAccessStreamReference::CreateFromStream(&stream)
}
