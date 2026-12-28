//! What the computer plays and what its microphone hears, for a recording.

use std::{
    mem::ManuallyDrop,
    ptr, slice,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering::Relaxed},
        mpsc,
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use windows::{
    Win32::{
        Media::Audio::{
            AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_BUFFERFLAGS_TIMESTAMP_ERROR,
            AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM,
            AUDCLNT_STREAMFLAGS_LOOPBACK, AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,
            AUDIOCLIENT_ACTIVATION_PARAMS, AUDIOCLIENT_ACTIVATION_PARAMS_0,
            AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK, AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS,
            ActivateAudioInterfaceAsync, IActivateAudioInterfaceAsyncOperation,
            IActivateAudioInterfaceCompletionHandler,
            IActivateAudioInterfaceCompletionHandler_Impl, IAudioCaptureClient, IAudioClient,
            IMMDeviceEnumerator, MMDeviceEnumerator,
            PROCESS_LOOPBACK_MODE_EXCLUDE_TARGET_PROCESS_TREE,
            VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK, WAVEFORMATEX, eCapture, eConsole, eRender,
        },
        System::{
            Com::{
                BLOB, CLSCTX_ALL, CoCreateInstance, CoTaskMemFree, StructuredStorage::PROPVARIANT,
            },
            Performance::{QueryPerformanceCounter, QueryPerformanceFrequency},
            Variant::VT_BLOB,
        },
    },
    core::{Error, HRESULT, Interface, Ref, Result, implement},
};

use super::timeline::{RATE, Sample, Track};
use crate::{computer::Shell, microphone::Failure};

/// How often what was heard is taken over.
const PAUSE: Duration = Duration::from_millis(20);
/// How much Windows keeps until then, in units of 100 ns: a second, so that a busy moment loses none.
const KEPT: i64 = 10_000_000;
/// How often it is looked whether the user went over to other speakers, and tried again if it failed.
const LOOK: Duration = Duration::from_secs(1);

/// What a clock says that Windows gives each packet of sound too, in units of 100 ns.
pub fn now() -> i64 {
    let (mut ticks, mut second) = (0, 0);
    // SAFETY: they only fill in the numbers, and never fail.
    unsafe {
        _ = QueryPerformanceCounter(&mut ticks);
        _ = QueryPerformanceFrequency(&mut second);
    }
    (i128::from(ticks) * 10_000_000 / i128::from(second.max(1))) as i64
}

/// How many samples are in this many units of 100 ns.
pub fn samples_in(time: i64) -> i64 {
    (i128::from(time) * i128::from(RATE) / 10_000_000) as i64
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Source {
    Computer,
    Microphone,
}

#[derive(Default)]
struct Shared {
    track: Mutex<Track>,
    wanted: AtomicBool,
    ended: AtomicBool,
    failure: Mutex<Option<Failure>>,
}

/// Listens to one source on a thread of its own while it is wanted.
pub struct Ear {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

impl Ear {
    /// Everything is placed from `began` on, as [`now`] says it.
    pub fn new(source: Source, began: i64, wanted: bool) -> Self {
        let shared = Arc::new(Shared::default());
        shared.wanted.store(wanted, Relaxed);
        let its = shared.clone();
        let thread = thread::spawn(move || {
            let _shell = Shell::enter();
            while !its.ended.load(Relaxed) {
                if !its.wanted.load(Relaxed) {
                    thread::sleep(PAUSE);
                    continue;
                }
                let listened = listen(source, began, &its);
                if let Err(error) = listened {
                    // Such as when the speakers were unplugged. There can be others by then.
                    *its.failure.lock().unwrap() = Some(error.into());
                    let since = Instant::now();
                    while since.elapsed() < LOOK && !its.ended.load(Relaxed) {
                        thread::sleep(PAUSE);
                    }
                }
            }
        });
        Self {
            shared,
            thread: Some(thread),
        }
    }

    /// Lets go of the source while it isn't wanted, so that Windows shows nobody listens.
    pub fn want(&self, wanted: bool) {
        self.shared.wanted.store(wanted, Relaxed);
    }

    pub fn track(&self) -> &Mutex<Track> {
        &self.shared.track
    }

    /// Why it can't be heard, once.
    pub fn failure(&self) -> Option<Failure> {
        self.shared.failure.lock().unwrap().take()
    }
}

impl Drop for Ear {
    fn drop(&mut self) {
        self.shared.ended.store(true, Relaxed);
        if let Some(thread) = self.thread.take() {
            _ = thread.join();
        }
    }
}

/// Tells the thread that waits for it that Windows has made something ready.
#[implement(IActivateAudioInterfaceCompletionHandler)]
struct Bell(mpsc::Sender<()>);

impl IActivateAudioInterfaceCompletionHandler_Impl for Bell_Impl {
    fn ActivateCompleted(&self, _: Ref<IActivateAudioInterfaceAsyncOperation>) -> Result<()> {
        _ = self.0.send(());
        Ok(())
    }
}

/// What all apps play, as loud as they play it. What the speakers get has the volume of the computer
/// in it on many of them, so that a recording would be silent if they are turned down. Not in every
/// Windows 10.
fn all_apps() -> Result<IAudioClient> {
    /// It gives everything but the sound of one process. None has this number.
    const NOBODY: u32 = u32::MAX;
    let mut asked = AUDIOCLIENT_ACTIVATION_PARAMS {
        ActivationType: AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
        Anonymous: AUDIOCLIENT_ACTIVATION_PARAMS_0 {
            ProcessLoopbackParams: AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS {
                TargetProcessId: NOBODY,
                ProcessLoopbackMode: PROCESS_LOOPBACK_MODE_EXCLUDE_TARGET_PROCESS_TREE,
            },
        },
    };
    // Not dropped, as it doesn't own what it points to.
    let mut given = ManuallyDrop::new(PROPVARIANT::default());
    let (rings, bell) = mpsc::channel();
    let handler: IActivateAudioInterfaceCompletionHandler = Bell(rings).into();
    // SAFETY: what is asked for outlives the wait for the answer.
    unsafe {
        let its = &mut *given.Anonymous.Anonymous;
        its.vt = VT_BLOB;
        its.Anonymous.blob = BLOB {
            cbSize: size_of_val(&asked) as u32,
            pBlobData: (&raw mut asked).cast(),
        };
        let operation = ActivateAudioInterfaceAsync(
            VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK,
            &IAudioClient::IID,
            Some(&*given),
            &handler,
        )?;
        _ = bell.recv();
        let (mut result, mut made) = (HRESULT(0), None);
        operation.GetActivateResult(&mut result, &mut made)?;
        result.ok()?;
        made.ok_or(Error::empty())?.cast()
    }
}

/// Puts what `source` gives on its track until it isn't wanted any more, or is another device.
fn listen(source: Source, began: i64, shared: &Shared) -> Result<()> {
    const FLOAT: u16 = 3;
    let bytes = size_of::<Sample>() as u16;
    let format = WAVEFORMATEX {
        wFormatTag: FLOAT,
        nChannels: 2,
        nSamplesPerSec: RATE,
        nAvgBytesPerSec: RATE * u32::from(bytes),
        nBlockAlign: bytes,
        wBitsPerSample: 32,
        cbSize: 0,
    };
    let (flow, more) = match source {
        Source::Computer => (eRender, AUDCLNT_STREAMFLAGS_LOOPBACK),
        Source::Microphone => (eCapture, 0),
    };
    // Windows makes that format of whatever the device has.
    let flags = AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY | more;
    // SAFETY: Windows' own objects, used on the thread they were made on. A packet has as many samples
    // as it says, and is only read until it is given back.
    unsafe {
        let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let device = || -> Result<_> {
            let device = devices.GetDefaultAudioEndpoint(flow, eConsole)?;
            let id = device.GetId()?;
            let name = id.to_string().unwrap_or_default();
            CoTaskMemFree(Some(id.0.cast()));
            Ok((device, name))
        };
        let start = |client: IAudioClient| -> Result<(IAudioClient, IAudioCaptureClient)> {
            client.Initialize(AUDCLNT_SHAREMODE_SHARED, flags, KEPT, 0, &format, None)?;
            let capture = client.GetService()?;
            client.Start()?;
            Ok((client, capture))
        };
        let (from, name) = device()?;
        let apps = match source {
            Source::Computer => all_apps().and_then(start),
            Source::Microphone => Err(Error::empty()),
        };
        if let (Source::Computer, Err(error)) = (source, &apps) {
            log::info!("recording what the speakers get: {error}");
        }
        let (client, capture) = apps.or_else(|_| start(from.Activate(CLSCTX_ALL, None)?))?;
        let mut looked = Instant::now();
        while shared.wanted.load(Relaxed) && !shared.ended.load(Relaxed) {
            thread::sleep(PAUSE);
            while capture.GetNextPacketSize()? > 0 {
                let (mut data, mut count, mut flags, mut time) = (ptr::null_mut(), 0, 0, 0);
                capture.GetBuffer(&mut data, &mut count, &mut flags, None, Some(&mut time))?;
                let has = |flag: i32| flags & flag as u32 != 0;
                let at = if has(AUDCLNT_BUFFERFLAGS_TIMESTAMP_ERROR.0) {
                    samples_in(now() - began) - i64::from(count)
                } else {
                    samples_in(time as i64 - began)
                };
                // Silence says nothing that a gap doesn't.
                if !has(AUDCLNT_BUFFERFLAGS_SILENT.0) {
                    let packet = slice::from_raw_parts(data.cast::<Sample>(), count as usize);
                    shared.track.lock().unwrap().put(at, packet);
                }
                capture.ReleaseBuffer(count)?;
            }
            if looked.elapsed() > LOOK {
                looked = Instant::now();
                if device()?.1 != name {
                    break;
                }
            }
        }
        _ = client.Stop();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::recorder::grab::Free;

    /// Both sources give sound here, however quiet it is: something has to play meanwhile.
    #[test]
    #[ignore = "listens to the microphone and what plays"]
    fn both_sources_are_heard() {
        let _free = Free::enter();
        for source in [Source::Computer, Source::Microphone] {
            let ear = Ear::new(source, now(), true);
            thread::sleep(Duration::from_secs(3));
            let mut heard = vec![[0.; 2]; 2 * RATE as usize];
            let range = u64::from(RATE)..3 * u64::from(RATE);
            ear.track().lock().unwrap().mix_into(&range, &mut heard);
            let loudest = heard
                .iter()
                .flatten()
                .fold(0f32, |most, it| most.max(it.abs()));
            println!(
                "Done {source:?}: loudest {loudest}, failure {:?}",
                ear.failure()
            );
            assert!(loudest > 0.);
        }
    }
}
