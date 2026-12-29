//! Plays files on a thread of its own: Media Foundation decodes them, and WASAPI takes the sound. Two
//! seconds are handed over at a time, so the thread sleeps for most of that. Pausing doesn't wait for them.

use std::{
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        mpsc::{Receiver, RecvTimeoutError, Sender, channel},
    },
    thread,
    time::{Duration, Instant},
};

use windows::{
    Win32::{
        Foundation::{HANDLE, HWND, LPARAM, WPARAM},
        Media::{
            Audio::{
                AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_E_DEVICE_INVALIDATED, AUDCLNT_SHAREMODE_SHARED,
                AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM, AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,
                IAudioClient, IAudioClock, IAudioRenderClient, IMMDevice, IMMDeviceEnumerator,
                MMDeviceEnumerator, WAVEFORMATEX, eMultimedia, eRender,
            },
            MediaFoundation::{
                IMFSourceReader, MF_API_VERSION, MF_MT_MAJOR_TYPE, MF_MT_SUBTYPE, MF_PD_DURATION,
                MF_SOURCE_READER_ALL_STREAMS, MF_SOURCE_READER_FIRST_AUDIO_STREAM,
                MF_SOURCE_READER_MEDIASOURCE, MF_SOURCE_READERF_ENDOFSTREAM, MFAudioFormat_Float,
                MFCreateMediaType, MFCreateSourceReaderFromURL,
                MFCreateWaveFormatExFromMFMediaType, MFMediaType_Audio, MFSTARTUP_LITE, MFStartup,
            },
        },
        Storage::EnhancedStorage::{PKEY_Author, PKEY_ThumbnailStream, PKEY_Title},
        System::{
            Com::{
                CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
                IStream, STREAM_SEEK_SET, StructuredStorage::PROPVARIANT,
            },
            Performance::{QueryPerformanceCounter, QueryPerformanceFrequency},
            Threading::SetEvent,
            Variant::VT_STREAM,
        },
        UI::{
            Shell::PropertiesSystem::{
                GPS_DEFAULT, IPropertyStore, PDFF_DEFAULT, PSFormatForDisplayAlloc,
                SHGetPropertyStoreFromParsingName,
            },
            WindowsAndMessaging::{PostMessageW, WM_APP},
        },
    },
    core::{GUID, HSTRING, Result},
};

/// What the window is told: that the song is another one, that it is over, or that it can't be played.
pub const OPENED: u32 = WM_APP + 1;
pub const ENDED: u32 = WM_APP + 2;
pub const FAILED: u32 = WM_APP + 3;

/// How much sound Windows gets at a time, in seconds.
const BUFFER: f64 = 2.;
/// How much of it is left when more is handed over.
const RESERVE: f64 = 0.5;
/// How much of it there is before a song starts.
const START: f64 = 0.1;
/// How long it takes from asking for a place in a song to hearing it, in seconds. It may be wrong.
const LEAD: f64 = 0.06;
/// How far before a place it has to start decoding, in seconds: two packets of 2048 samples and more.
const WARM_UP: f64 = 0.1;
/// How long both programs are heard, in seconds, so that there is no gap between them.
const BOTH: f64 = 0.03;
/// How much silence there is before a song that is taken over.
const SILENCE: f64 = 0.03;
/// Media Foundation counts time in these.
const SECOND: f64 = 1e7;

pub enum Order {
    Open(PathBuf),
    /// Only opens it, for [`Order::Take`] to follow
    Ready(PathBuf),
    /// Goes on with it from another program, without a break
    Take(Taken),
    Pause(bool),
    /// To this second
    Seek(f64),
}

/// Where another program is in a song: at which second, and when, by Windows' clock
#[derive(Clone, Copy, Default)]
pub struct Taken {
    pub from: f64,
    pub since: i64,
    /// What is raised once this program is heard
    pub heard: isize,
}

impl Taken {
    /// At which second it is `ahead` from now
    fn then(&self, ahead: f64) -> f64 {
        self.from + (ticks() - self.since) as f64 / each_second() + ahead
    }
}

fn ticks() -> i64 {
    let mut now = 0;
    // SAFETY: it only writes the number.
    _ = unsafe { QueryPerformanceCounter(&mut now) };
    now
}

/// How often Windows' clock ticks in a second
fn each_second() -> f64 {
    let mut each = 0;
    // SAFETY: as above.
    _ = unsafe { QueryPerformanceFrequency(&mut each) };
    each as f64
}

#[derive(Clone, Default)]
pub struct Song {
    pub title: String,
    pub artist: String,
    /// The picture's file
    pub cover: Option<Arc<[u8]>>,
    /// In seconds
    pub length: f64,
}

#[derive(Default)]
struct Status {
    song: Song,
    /// Where it was, and when, while it plays
    at: f64,
    since: Option<Instant>,
}

pub struct Sound {
    orders: Sender<Order>,
    status: Arc<Mutex<Status>>,
}

impl Sound {
    /// Starts the thread, which tells `window` what happens.
    pub fn new(window: HWND) -> Self {
        let (orders, taken) = channel();
        let status = Arc::<Mutex<Status>>::default();
        let window = window.0 as isize;
        let known = status.clone();
        // It has no deep calls. The default is 2 MB, of which little would be used.
        let thread = thread::Builder::new().stack_size(256 * 1024);
        thread
            .spawn(move || run(&taken, &known, window))
            .expect("Windows has a thread left");
        Self { orders, status }
    }

    pub fn order(&self, order: Order) {
        _ = self.orders.send(order);
    }

    pub fn song(&self) -> Song {
        self.status.lock().unwrap().song.clone()
    }

    /// At which second the song is.
    pub fn time(&self) -> f64 {
        let status = self.status.lock().unwrap();
        let since = status
            .since
            .map_or(0., |since| since.elapsed().as_secs_f64());
        (status.at + since).min(status.song.length)
    }
}

fn tell(window: isize, message: u32) {
    // SAFETY: a window that is gone only makes it fail.
    _ = unsafe { PostMessageW(Some(HWND(window as _)), message, WPARAM(0), LPARAM(0)) };
}

fn run(orders: &Receiver<Order>, status: &Mutex<Status>, window: isize) {
    // SAFETY: it is the first thing this thread does, and it does all with Media Foundation.
    unsafe {
        _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        if MFStartup(MF_API_VERSION, MFSTARTUP_LITE).is_err() {
            return tell(window, FAILED);
        }
    }
    let mut speaker: Option<Speaker> = None;
    let mut playing: Option<Playing> = None;
    let mut paused = false;
    loop {
        let rest = match (&mut playing, &mut speaker) {
            (Some(song), Some(speaker)) if !paused => match song.fill(speaker) {
                Ok(Some(rest)) => Some(rest),
                Ok(None) => {
                    playing = None;
                    tell(window, ENDED);
                    None
                }
                // Such as headphones that were plugged in or out: it goes on with what is there now.
                Err(_) => {
                    let at = song.time(Some(speaker));
                    _ = speaker.empty();
                    match Speaker::new(song.format.0) {
                        Ok(next) => {
                            *speaker = next;
                            _ = song.seek(at, speaker);
                            Some(Duration::ZERO)
                        }
                        Err(_) => Some(Duration::from_secs(1)),
                    }
                }
            },
            (Some(song), None) if !paused => {
                speaker = Speaker::new(song.format.0).ok();
                Some(Duration::from_secs(u64::from(speaker.is_none())))
            }
            _ => None,
        };
        if let Some(song) = &playing {
            let mut status = status.lock().unwrap();
            status.at = song.time(speaker.as_ref());
            status.since = (!paused).then(Instant::now);
        }
        let order = match rest {
            Some(rest) => orders.recv_timeout(rest),
            None => orders.recv().map_err(|_| RecvTimeoutError::Disconnected),
        };
        let done = match order {
            Err(RecvTimeoutError::Timeout) => Ok(()),
            Err(RecvTimeoutError::Disconnected) => return,
            Ok(Order::Pause(pause)) => {
                paused = pause;
                speaker.as_ref().map_or(Ok(()), |it| it.run(!pause))
            }
            Ok(Order::Seek(to)) => match (&mut playing, &mut speaker) {
                (Some(song), Some(speaker)) => song.seek(to, speaker),
                _ => Ok(()),
            },
            Ok(Order::Ready(path)) => open(&path, &mut speaker).map(|(opened, song)| {
                playing = Some(opened);
                paused = true;
                *status.lock().unwrap() = Status {
                    song,
                    ..Status::default()
                };
                tell(window, OPENED);
            }),
            Ok(Order::Take(taken)) => {
                paused = false;
                match (&mut playing, &speaker) {
                    (Some(song), Some(speaker)) => song.take(taken, speaker),
                    _ => Ok(()),
                }
            }
            Ok(Order::Open(path)) => {
                // What played before shouldn't go on while the next is on its way.
                if let Some(speaker) = &speaker {
                    _ = speaker.empty();
                }
                playing = None;
                open(&path, &mut speaker).map(|(opened, song)| {
                    playing = Some(opened);
                    *status.lock().unwrap() = Status {
                        song,
                        ..Status::default()
                    };
                    tell(window, OPENED);
                })
            }
        };
        if done.is_err() && playing.is_none() {
            tell(window, FAILED);
        }
    }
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
                size: client.GetBufferSize()?,
                takes: takes(format),
                client,
            })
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

    /// Plays nothing for so many samples.
    fn be_silent(&self, count: u32) -> Result<u32> {
        // SAFETY: Windows makes the silence itself.
        unsafe {
            self.render.GetBuffer(count)?;
            let flags = AUDCLNT_BUFFERFLAGS_SILENT.0 as u32;
            self.render.ReleaseBuffer(count, flags)?;
        }
        Ok(count)
    }

    /// How many seconds were heard since it runs, and when that was, in Media Foundation's time.
    fn heard(&self) -> Result<(f64, u64)> {
        let (mut place, mut when) = (0, 0);
        // SAFETY: it only writes the numbers.
        unsafe {
            let clock: IAudioClock = self.client.GetService()?;
            clock.GetPosition(&mut place, Some(&mut when))?;
            Ok((place as f64 / clock.GetFrequency()? as f64, when))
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
    /// Decoded, but there was no room for it
    rest: Vec<u8>,
    /// How many samples were handed over since `from`
    given: u64,
    /// The second it was sent to last
    from: f64,
    read: bool,
    /// Up to which second what is decoded is left out
    skips: Option<f64>,
}

const AUDIO: u32 = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;
const SOURCE: u32 = MF_SOURCE_READER_MEDIASOURCE.0 as u32;

fn open(path: &Path, speaker: &mut Option<Speaker>) -> Result<(Playing, Song)> {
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
        let mut song = Song {
            length: u64::try_from(&length).unwrap_or_default() as f64 / SECOND,
            title: path
                .file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .into(),
            ..Song::default()
        };
        // A song without them is shown by the name of its file.
        _ = describe(path, &mut song);
        if speaker
            .as_ref()
            .is_none_or(|it| it.takes != takes(format.0))
        {
            // Without a device it is tried again while the song waits.
            *speaker = Speaker::new(format.0).ok();
        }
        let opened = Playing {
            reader,
            format,
            rest: Vec::new(),
            given: 0,
            from: 0.,
            read: false,
            skips: None,
        };
        Ok((opened, song))
    }
}

/// Reads the title, the artist, and the cover from the file, the way the Explorer does. Media Foundation has
/// them as well, but not the cover of an MP3.
fn describe(path: &Path, song: &mut Song) -> Result<()> {
    // SAFETY: what the store gives is freed by its owner.
    unsafe {
        let name = HSTRING::from(path);
        let store: IPropertyStore = SHGetPropertyStoreFromParsingName(&name, None, GPS_DEFAULT)?;
        let text = |key| -> Option<String> {
            let value = store.GetValue(key).ok()?;
            let text = PSFormatForDisplayAlloc(key, &value, PDFF_DEFAULT).ok()?;
            let read = text.to_string().ok().filter(|text| !text.is_empty());
            CoTaskMemFree(Some(text.0.cast()));
            read
        };
        if let Some(title) = text(&PKEY_Title) {
            song.title = title;
        }
        song.artist = text(&PKEY_Author).unwrap_or_default();
        song.cover = store
            .GetValue(&PKEY_ThumbnailStream)
            .ok()
            .and_then(|it| all(&it));
    }
    Ok(())
}

/// All that is in the stream that `value` is.
fn all(value: &PROPVARIANT) -> Option<Arc<[u8]>> {
    // SAFETY: the stream is only taken where there is one, and the buffer is as long as it says.
    unsafe {
        let inside = &value.Anonymous.Anonymous;
        if inside.vt != VT_STREAM {
            return None;
        }
        let stream: &IStream = (*inside.Anonymous.pStream).as_ref()?;
        stream.Seek(0, STREAM_SEEK_SET, None).ok()?;
        let mut bytes = Vec::new();
        loop {
            let start = bytes.len();
            bytes.resize(start + 64 * 1024, 0);
            let mut read = 0;
            let room = (bytes.len() - start) as u32;
            _ = stream.Read(bytes[start..].as_mut_ptr().cast(), room, Some(&mut read));
            bytes.truncate(start + read as usize);
            if read == 0 {
                break;
            }
        }
        // Windows leaves a byte of the text before it, if that is in UTF-16.
        if let [0, 0xff | 0x89, ..] = bytes[..] {
            bytes.remove(0);
        }
        (!bytes.is_empty()).then(|| bytes.into())
    }
}

impl Playing {
    /// At which second it is heard.
    fn time(&self, speaker: Option<&Speaker>) -> f64 {
        let waiting = speaker.and_then(|it| it.waiting().ok()).unwrap_or(0);
        let heard = self.given.saturating_sub(u64::from(waiting));
        self.from + heard as f64 / self.format.rate()
    }

    /// Plays each moment of the song when the other program does. Windows only says when something is heard while
    /// it plays, so there is silence at first, and the song is put where it belongs behind that.
    fn take(&mut self, taken: Taken, speaker: &Speaker) -> Result<()> {
        let rate = self.format.rate();
        let start = taken.then(LEAD);
        // The first packet after a jump is silent, as it needs the one before.
        self.seek((start - WARM_UP).max(0.), speaker)?;
        self.from = start;
        self.skips = Some(start);
        self.decode()?;
        let mut silence = speaker.be_silent((SILENCE * rate) as u32)?;
        speaker.run(true)?;
        let (mut heard, mut when) = (0., 0);
        for _ in 0..200 {
            (heard, when) = speaker.heard()?;
            if heard > 0. {
                break;
            }
            thread::sleep(Duration::from_millis(1));
        }
        // The other program is at the start then.
        let due = taken.since as f64 / each_second() + start - taken.from;
        let ahead = ((due - when as f64 / SECOND + heard) * rate) as i64 - i64::from(silence);
        if ahead > 0 {
            silence += speaker.be_silent(ahead as u32)?;
        } else {
            // It is late, and leaves out what was heard already.
            let mut late = ahead.unsigned_abs() as usize * self.format.block();
            self.from += ahead.unsigned_abs() as f64 / rate;
            while late > 0 && (!self.rest.is_empty() || self.decode()?) {
                let some = late.min(self.rest.len());
                self.rest.drain(..some);
                late -= some;
            }
        }
        self.hand_over(speaker, (START * rate) as u32)?;
        let left = f64::from(silence) / rate - speaker.heard()?.0 + BOTH;
        if left > 0. {
            thread::sleep(Duration::from_secs_f64(left));
        }
        // SAFETY: the event stays open for as long as the program runs.
        _ = unsafe { SetEvent(HANDLE(taken.heard as _)) };
        Ok(())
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
            let (mut flags, mut time, mut sample) = (0, 0, None);
            // SAFETY: the buffer is only read while it is locked.
            unsafe {
                let reader = &self.reader;
                reader.ReadSample(
                    AUDIO,
                    0,
                    None,
                    Some(&mut flags),
                    Some(&mut time),
                    Some(&mut sample),
                )?;
                self.read = flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0;
                if let Some(sample) = sample {
                    let buffer = sample.ConvertToContiguousBuffer()?;
                    let (mut start, mut length) = (std::ptr::null_mut(), 0);
                    buffer.Lock(&mut start, None, Some(&mut length))?;
                    let bytes = std::slice::from_raw_parts(start, length as usize);
                    // It starts with the whole packet the place is in.
                    let early = self
                        .skips
                        .map_or(0., |place| place - time as f64 / SECOND)
                        .max(0.);
                    let left_out = (early * self.format.rate()) as usize * self.format.block();
                    self.rest
                        .extend_from_slice(&bytes[left_out.min(bytes.len())..]);
                    buffer.Unlock()?;
                    if self.rest.is_empty() {
                        continue;
                    }
                    self.skips = None;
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
