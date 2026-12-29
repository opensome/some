//! Plays songs that are files with what Windows has: Media Foundation decodes them, and WASAPI takes the
//! sound, a second at a time. mpv takes over with the first thing that can't be played that way, such as
//! what comes from the network. Taken from the widget in `experiments/mini-player/rust`.

use std::{
    path::Path,
    sync::atomic::Ordering::Relaxed,
    time::{Duration, Instant},
};

use windows::{
    Win32::{
        Media::{
            Audio::{
                AUDCLNT_E_DEVICE_INVALIDATED, AUDCLNT_SHAREMODE_SHARED,
                AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM, AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,
                IAudioClient, IAudioRenderClient, IAudioStreamVolume, IMMDevice,
                IMMDeviceEnumerator, MMDeviceEnumerator, WAVEFORMATEX, eMultimedia, eRender,
            },
            MediaFoundation::{
                IMFSourceReader, MF_API_VERSION, MF_MT_MAJOR_TYPE, MF_MT_SUBTYPE, MF_PD_DURATION,
                MF_SOURCE_READER_ALL_STREAMS, MF_SOURCE_READER_FIRST_AUDIO_STREAM,
                MF_SOURCE_READER_MEDIASOURCE, MF_SOURCE_READERF_ENDOFSTREAM, MFAudioFormat_Float,
                MFCreateMediaType, MFCreateSourceReaderFromURL,
                MFCreateWaveFormatExFromMFMediaType, MFMediaType_Audio, MFSTARTUP_LITE, MFStartup,
            },
        },
        System::{
            Com::{
                CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
                StructuredStorage::PROPVARIANT,
            },
            Performance::QueryPerformanceCounter,
        },
    },
    core::{GUID, HSTRING, Result},
};

use super::{Media, Order, Shared, State, Status};

/// How much sound Windows gets at a time, in seconds.
const BUFFER: f64 = 1.;
/// How much of it is left when more is handed over.
const RESERVE: f64 = 0.3;
/// How much of it there is before a song starts.
const START: f64 = 0.1;
/// Media Foundation counts time in these.
const SECOND: f64 = 1e7;
/// How often it tells where it is, while someone sees that.
const TELLS: Duration = Duration::from_millis(250);

/// Plays until something can't be played this way, and leaves what was ordered to mpv then. Says whether
/// it is over instead.
pub fn run(shared: &Shared, tell: &async_channel::Sender<()>) -> bool {
    // SAFETY: it is the first thing this thread does.
    unsafe {
        _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        if MFStartup(MF_API_VERSION, MFSTARTUP_LITE).is_err() {
            return false;
        }
    }
    let mut speaker: Option<Speaker> = None;
    let mut playing: Option<Playing> = None;
    let (mut paused, mut ended, mut repeats, mut volume) = (false, false, false, 100);
    while !shared.stop.load(Relaxed) {
        let orders = std::mem::take(&mut *shared.orders.lock().unwrap());
        for (place, order) in orders.iter().enumerate() {
            let done = match order {
                Order::Open(media) if fits(media) => {
                    if let Some(speaker) = &speaker {
                        _ = speaker.empty();
                    }
                    (paused, ended, repeats) = (media.paused, false, media.repeats);
                    playing = open(Path::new(&media.source), &mut speaker).ok();
                    if let (Some(song), Some(speaker), Some(at)) =
                        (&mut playing, &speaker, media.start)
                    {
                        _ = song.seek(at, speaker);
                    }
                    playing.is_some()
                }
                Order::Open(_) | Order::Switch(..) => false,
                Order::Where(tell) => {
                    if let Some(song) = &playing {
                        let at = song.time(speaker.as_ref());
                        let mut now = 0;
                        // SAFETY: it only writes the number.
                        _ = unsafe { QueryPerformanceCounter(&mut now) };
                        tell.send((at, now)).ok();
                    }
                    true
                }
                Order::Speed(speed) => *speed == 1.,
                Order::Close => {
                    if let Some(speaker) = &speaker {
                        _ = speaker.empty();
                    }
                    playing = None;
                    true
                }
                Order::Pause(pause) => {
                    paused = *pause;
                    if let Some(speaker) = speaker.as_ref().filter(|_| playing.is_some()) {
                        _ = speaker.run(!paused);
                    }
                    true
                }
                Order::Seek(to) => {
                    if let (Some(song), Some(speaker)) = (&mut playing, &speaker) {
                        _ = song.seek(*to, speaker);
                        ended = false;
                    }
                    true
                }
                Order::Volume(to) => {
                    volume = *to;
                    true
                }
                Order::Subtitles(_) | Order::Pick(..) | Order::Show(_) | Order::Fill(_) => true,
            };
            if !done {
                if let Some(speaker) = &speaker {
                    _ = speaker.empty();
                }
                log::info!("mpv takes over");
                // It knows nothing yet of how loud it is to be.
                let mut left = vec![Order::Volume(volume)];
                left.extend(orders[place..].iter().cloned());
                let mut newer = shared.orders.lock().unwrap();
                left.append(&mut newer);
                *newer = left;
                return false;
            }
        }
        let mut rest = Duration::from_secs(3600);
        if let Some(song) = playing.as_mut().filter(|_| !paused && !ended) {
            let filled = match &speaker {
                Some(speaker) => {
                    _ = speaker.be_loud(volume);
                    song.fill(speaker)
                }
                None => Err(AUDCLNT_E_DEVICE_INVALIDATED.into()),
            };
            match filled {
                Ok(Some(enough)) => rest = enough,
                Ok(None) if repeats => {
                    if let Some(speaker) = &speaker {
                        _ = song.seek(0., speaker);
                    }
                    rest = Duration::ZERO;
                }
                Ok(None) => ended = true,
                // Such as headphones that were plugged in or out: it goes on with what is there now.
                Err(_) => {
                    let at = song.time(speaker.as_ref());
                    if let Some(speaker) = &speaker {
                        _ = speaker.empty();
                    }
                    speaker = Speaker::new(song.format.0).ok();
                    rest = Duration::from_secs(1);
                    if let Some(speaker) = &speaker {
                        _ = song.seek(at, speaker);
                        rest = Duration::ZERO;
                    }
                }
            }
        }
        if let Some(song) = &playing {
            let mut status = shared.status.lock().unwrap();
            // An open or a seek that was ordered meanwhile already says where it goes.
            if shared.orders.lock().unwrap().is_empty() {
                let state = if ended { State::Ended } else { State::Ready };
                let told = Status {
                    state,
                    position: song.time(speaker.as_ref()).min(song.length),
                    length: Some(song.length),
                    loaded: song.length,
                    channels: song.channels(),
                    ..Status::default()
                };
                let news = status.state != state || status.length != told.length;
                let watched = shared.watched.load(Relaxed);
                if news || (watched && status.position != told.position) {
                    tell.try_send(()).ok();
                }
                *status = told;
                if watched && !paused && !ended {
                    rest = rest.min(TELLS);
                }
            }
        }
        shared.signal.wait(rest);
    }
    if let Some(speaker) = &speaker {
        _ = speaker.empty();
    }
    true
}

/// Whether it is a song in a file, to be played as it is
fn fits(media: &Media) -> bool {
    media.speed == 1. && Path::new(&media.source).is_absolute()
}

/// How the sound is laid out, as Media Foundation says it.
struct Format(*mut WAVEFORMATEX);

impl Drop for Format {
    fn drop(&mut self) {
        // SAFETY: Media Foundation gave it away.
        unsafe { CoTaskMemFree(Some(self.0.cast())) };
    }
}

impl Format {
    fn rate(&self) -> f64 {
        // SAFETY: it stays until it is dropped.
        f64::from(unsafe { (*self.0).nSamplesPerSec })
    }

    /// How many bytes one sample of all channels has
    fn block(&self) -> usize {
        // SAFETY: as above.
        usize::from(unsafe { (*self.0).nBlockAlign })
    }
}

/// Where the sound goes.
struct Speaker {
    devices: IMMDeviceEnumerator,
    /// The name Windows has for the device
    device: Vec<u16>,
    client: IAudioClient,
    volume: IAudioStreamVolume,
    render: IAudioRenderClient,
    /// How many samples fit in
    size: u32,
    /// What it takes: channels and samples a second
    takes: (u16, u32),
}

fn takes(format: *const WAVEFORMATEX) -> (u16, u32) {
    // SAFETY: whoever calls it has the format.
    unsafe { ((*format).nChannels, (*format).nSamplesPerSec) }
}

/// The device Windows plays on, and its name.
fn standard(devices: &IMMDeviceEnumerator) -> Result<(IMMDevice, Vec<u16>)> {
    // SAFETY: Windows gives the name away.
    unsafe {
        let device = devices.GetDefaultAudioEndpoint(eRender, eMultimedia)?;
        let id = device.GetId()?;
        let name = id.as_wide().to_vec();
        CoTaskMemFree(Some(id.0.cast()));
        Ok((device, name))
    }
}

impl Speaker {
    fn new(format: *const WAVEFORMATEX) -> Result<Self> {
        // SAFETY: the format is valid, and everything else is of Windows.
        unsafe {
            let devices: IMMDeviceEnumerator =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let (device, name) = standard(&devices)?;
            let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
            client.Initialize(
                AUDCLNT_SHAREMODE_SHARED,
                // Windows brings it to the rate of the device, in its own process.
                AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,
                (BUFFER * SECOND) as i64,
                0,
                format,
                None,
            )?;
            Ok(Self {
                devices,
                device: name,
                render: client.GetService()?,
                volume: client.GetService()?,
                size: client.GetBufferSize()?,
                takes: takes(format),
                client,
            })
        }
    }

    /// How loud it plays, in percent of what the ear hears, which mpv counts the same way
    fn be_loud(&self, volume: u32) -> Result<()> {
        let gain = (volume as f32 / 100.).powi(3).min(1.);
        // SAFETY: it reads as many as there are channels.
        unsafe {
            self.volume
                .SetAllVolumes(&vec![gain; usize::from(self.takes.0)])
        }
    }

    /// Whether Windows still plays on this device
    fn is_standard(&self) -> bool {
        standard(&self.devices).is_ok_and(|(_, name)| name == self.device)
    }

    /// How many samples are still to be heard
    fn waiting(&self) -> Result<u32> {
        // SAFETY: it only asks.
        unsafe { self.client.GetCurrentPadding() }
    }

    fn run(&self, runs: bool) -> Result<()> {
        // SAFETY: it takes nothing. Starting what runs already fails, which is as good.
        unsafe {
            if runs {
                _ = self.client.Start();
                return Ok(());
            }
            self.client.Stop()
        }
    }

    fn empty(&self) -> Result<()> {
        // SAFETY: it takes nothing.
        unsafe {
            self.client.Stop()?;
            self.client.Reset()
        }
    }
}

/// The song that plays.
struct Playing {
    reader: IMFSourceReader,
    format: Format,
    /// In seconds
    length: f64,
    /// Decoded, but there was no room for it
    rest: Vec<u8>,
    /// How many samples were handed over since `from`
    given: u64,
    /// The second it was sent to last
    from: f64,
    read: bool,
}

const AUDIO: u32 = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;
const SOURCE: u32 = MF_SOURCE_READER_MEDIASOURCE.0 as u32;

fn open(path: &Path, speaker: &mut Option<Speaker>) -> Result<Playing> {
    let since = Instant::now();
    // SAFETY: what is asked for has the types that are given, and outlives the calls.
    unsafe {
        let reader = MFCreateSourceReaderFromURL(&HSTRING::from(path), None)?;
        // The cover is a stream of its own, which would be read as well.
        reader.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false)?;
        reader.SetStreamSelection(AUDIO, true)?;
        let wanted = MFCreateMediaType()?;
        wanted.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
        wanted.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_Float)?;
        reader.SetCurrentMediaType(AUDIO, None, &wanted)?;
        let mut format = std::ptr::null_mut();
        let given = reader.GetCurrentMediaType(AUDIO)?;
        MFCreateWaveFormatExFromMFMediaType(&given, &mut format, None, 0)?;
        let format = Format(format);
        let length = reader.GetPresentationAttribute(SOURCE, &MF_PD_DURATION)?;
        if speaker
            .as_ref()
            .is_none_or(|it| it.takes != takes(format.0))
        {
            // Without a device it is tried again while the song waits.
            *speaker = Speaker::new(format.0).ok();
        }
        log::info!("Windows plays the song, after {:?}", since.elapsed());
        Ok(Playing {
            reader,
            format,
            length: u64::try_from(&length).unwrap_or_default() as f64 / SECOND,
            rest: Vec::new(),
            given: 0,
            from: 0.,
            read: false,
        })
    }
}

impl Playing {
    fn channels(&self) -> u32 {
        u32::from(takes(self.format.0).0)
    }

    /// At which second it is heard.
    fn time(&self, speaker: Option<&Speaker>) -> f64 {
        let waiting = speaker.and_then(|it| it.waiting().ok()).unwrap_or(0);
        let heard = self.given.saturating_sub(u64::from(waiting));
        self.from + heard as f64 / self.format.rate()
    }

    /// Hands over as much as fits, and says how long that is enough, or nothing once all was heard.
    fn fill(&mut self, speaker: &Speaker) -> Result<Option<Duration>> {
        // Another device was chosen, or this one is gone.
        if !speaker.is_standard() {
            return Err(AUDCLNT_E_DEVICE_INVALIDATED.into());
        }
        let rate = self.format.rate();
        let mut waiting = speaker.waiting()?;
        // It is heard as soon as there is a little.
        if waiting == 0 {
            waiting = self.hand_over(speaker, (START * rate) as u32)?;
        }
        if waiting == 0 && self.read {
            speaker.empty()?;
            return Ok(None);
        }
        speaker.run(true)?;
        waiting += self.hand_over(speaker, speaker.size - waiting)?;
        let left = f64::from(waiting) / rate;
        let rest = if self.read { left } else { left - RESERVE };
        Ok(Some(Duration::from_secs_f64(rest.max(0.005))))
    }

    /// Hands over up to about `room` samples, and says how many.
    fn hand_over(&mut self, speaker: &Speaker, room: u32) -> Result<u32> {
        let mut done = 0;
        while done < room {
            if self.rest.is_empty() && !self.decode()? {
                break;
            }
            let block = self.format.block();
            let free = speaker.size - speaker.waiting()?;
            let count = free.min((self.rest.len() / block) as u32);
            if count == 0 {
                break;
            }
            let bytes = count as usize * block;
            // SAFETY: Windows gives room for as many samples as it is asked for.
            unsafe {
                let to = speaker.render.GetBuffer(count)?;
                to.copy_from_nonoverlapping(self.rest.as_ptr(), bytes);
                speaker.render.ReleaseBuffer(count, 0)?;
            }
            self.rest.drain(..bytes);
            self.given += u64::from(count);
            done += count;
        }
        Ok(done)
    }

    /// Decodes the next piece, if there is one.
    fn decode(&mut self) -> Result<bool> {
        while !self.read {
            let (mut flags, mut sample) = (0, None);
            // SAFETY: the buffer is only read while it is locked.
            unsafe {
                let reader = &self.reader;
                reader.ReadSample(AUDIO, 0, None, Some(&mut flags), None, Some(&mut sample))?;
                self.read = flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0;
                if let Some(sample) = sample {
                    let buffer = sample.ConvertToContiguousBuffer()?;
                    let (mut start, mut length) = (std::ptr::null_mut(), 0);
                    buffer.Lock(&mut start, None, Some(&mut length))?;
                    let bytes = std::slice::from_raw_parts(start, length as usize);
                    self.rest.extend_from_slice(bytes);
                    buffer.Unlock()?;
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }

    fn seek(&mut self, to: f64, speaker: &Speaker) -> Result<()> {
        speaker.empty()?;
        self.rest.clear();
        let place = PROPVARIANT::from((to * SECOND) as i64);
        // SAFETY: the null GUID stands for a time.
        unsafe { self.reader.SetCurrentPosition(&GUID::zeroed(), &place)? };
        self.from = to;
        self.given = 0;
        self.read = false;
        Ok(())
    }
}
