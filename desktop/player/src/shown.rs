//! What Windows' media controls show, and what is pressed there. A Somedeck shows it from there too.

use std::sync::mpsc::Sender;

use some_core::music::{Song, names};
use windows::{
    Foundation::{TimeSpan, TypedEventHandler, Uri},
    Media::{
        MediaPlaybackStatus, MediaPlaybackType, PlaybackPositionChangeRequestedEventArgs,
        SystemMediaTransportControls, SystemMediaTransportControlsButton as Button,
        SystemMediaTransportControlsButtonPressedEventArgs,
        SystemMediaTransportControlsTimelineProperties,
    },
    Storage::Streams::RandomAccessStreamReference,
    Win32::System::WinRT::ISystemMediaTransportControlsInterop,
    core::{HSTRING, Ref, Result, factory},
};

use crate::{Message, window::Handle};

pub enum Press {
    Play,
    Pause,
    Next,
    Previous,
    /// To this second
    To(f64),
}

/// How large the cover is, as in the app.
const COVER: u32 = 544;

pub struct Shown(SystemMediaTransportControls);

fn span(seconds: f64) -> TimeSpan {
    TimeSpan {
        Duration: (seconds * 1e7) as i64,
    }
}

impl Shown {
    pub fn new(window: Handle, sender: Sender<Message>) -> Result<Self> {
        let interop =
            factory::<SystemMediaTransportControls, ISystemMediaTransportControlsInterop>()?;
        // SAFETY: the window is this program's, and is there until the deck has ended.
        let controls: SystemMediaTransportControls =
            unsafe { interop.GetForWindow(window.window())? };
        let presses = sender.clone();
        controls.ButtonPressed(&TypedEventHandler::new(
            move |_, event: Ref<SystemMediaTransportControlsButtonPressedEventArgs>| {
                let press = match event.ok()?.Button()? {
                    Button::Play => Press::Play,
                    Button::Pause => Press::Pause,
                    Button::Next => Press::Next,
                    Button::Previous => Press::Previous,
                    Button::Stop => {
                        _ = presses.send(Message::Quit);
                        return Ok(());
                    }
                    _ => return Ok(()),
                };
                _ = presses.send(Message::Press(press));
                Ok(())
            },
        ))?;
        controls.PlaybackPositionChangeRequested(&TypedEventHandler::new(
            move |_, event: Ref<PlaybackPositionChangeRequestedEventArgs>| {
                let to = event.ok()?.RequestedPlaybackPosition()?.Duration as f64 / 1e7;
                _ = sender.send(Message::Press(Press::To(to)));
                Ok(())
            },
        ))?;
        controls.SetIsPlayEnabled(true)?;
        controls.SetIsPauseEnabled(true)?;
        controls.SetIsNextEnabled(true)?;
        controls.SetIsPreviousEnabled(true)?;
        controls.SetIsStopEnabled(true)?;
        Ok(Self(controls))
    }

    pub fn song(&self, song: &Song) -> Result<()> {
        let display = self.0.DisplayUpdater()?;
        display.SetType(MediaPlaybackType::Music)?;
        let about = display.MusicProperties()?;
        about.SetTitle(&HSTRING::from(&song.title))?;
        about.SetArtist(&HSTRING::from(names(&song.artists)))?;
        about.SetAlbumTitle(&HSTRING::from(song.album.as_deref().unwrap_or_default()))?;
        // Whoever shows it fetches it, so it is never in the memory here.
        let cover = song.cover.as_ref().and_then(|url| {
            let url = some_core::sized(url, (COVER, COVER));
            let uri = Uri::CreateUri(&HSTRING::from(&*url)).ok()?;
            RandomAccessStreamReference::CreateFromUri(&uri).ok()
        });
        display.SetThumbnail(cover.as_ref())?;
        display.Update()?;
        self.0.SetIsEnabled(true)
    }

    pub fn state(&self, playing: bool, at: f64, length: f64) -> Result<()> {
        let status = if playing {
            MediaPlaybackStatus::Playing
        } else {
            MediaPlaybackStatus::Paused
        };
        self.0.SetPlaybackStatus(status)?;
        let line = SystemMediaTransportControlsTimelineProperties::new()?;
        line.SetStartTime(span(0.))?;
        line.SetMinSeekTime(span(0.))?;
        line.SetPosition(span(at.min(length)))?;
        line.SetMaxSeekTime(span(length))?;
        line.SetEndTime(span(length))?;
        self.0.UpdateTimelineProperties(&line)
    }
}

impl Drop for Shown {
    fn drop(&mut self) {
        _ = self.0.SetIsEnabled(false);
    }
}
