//! Writes pictures and sound into a video, with what Windows has for that (Media Foundation).
//!
//! Which encoder there is depends on the computer: see [`choose`].

use std::{mem::ManuallyDrop, path::Path, ptr, slice};

use windows::{
    Win32::{
        Foundation::{E_FAIL, RECT, TRUE},
        Graphics::{Direct3D11::*, Dxgi::Common::*},
        Media::MediaFoundation::*,
    },
    core::{Error, GUID, HSTRING, Interface, Result},
};

use super::{
    grab::Shot,
    timeline::{RATE, Sample},
};
use crate::files::PartFile;

/// A second, in the units of Media Foundation.
const SECOND: i64 = 10_000_000;
/// The most pixels a side can have in H.264, for the encoders of graphics cards.
const LONGEST: u32 = 4096;
/// Of 100. Fur and small letters begin to blur below it, and the file only grows above.
const QUALITY: u32 = 85;
/// How many pictures can be on their way through the encoder.
const POOL: u32 = 24;

/// Who makes the video. The first one that works is taken.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Route {
    /// The card that has the pictures, which they don't leave
    Card,
    /// Any card that can. The one a screen is plugged into may be without an encoder.
    AnyCard,
    /// The processor
    Processor,
}

/// How large the pictures of the video are, and how many a second has.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Shape {
    pub width: u32,
    pub height: u32,
    pub rate: u32,
}

impl Shape {
    /// For something that is `width` by `height`, with no side longer than `longest`.
    fn fitting(width: u32, height: u32, longest: u32, rate: u32) -> Self {
        let scale = (f64::from(longest) / f64::from(width.max(height).max(1))).min(1.);
        // Colours are kept for two pixels at a time.
        let side = |side: u32| ((f64::from(side) * scale / 2.).round() as u32 * 2).max(64);
        Self {
            width: side(width),
            height: side(height),
            rate,
        }
    }

    /// How many bits a second takes with an encoder that only goes by that.
    fn bits(self) -> u32 {
        let pixels = f64::from(self.width) * f64::from(self.height) * f64::from(self.rate);
        (pixels * 0.1).clamp(2e6, 60e6) as u32
    }

    /// Where a picture of this size goes, as large as it fits, with the same space on both sides.
    fn place(self, width: u32, height: u32) -> RECT {
        let (wide, high) = (f64::from(self.width), f64::from(self.height));
        let (width, height) = (f64::from(width.max(1)), f64::from(height.max(1)));
        let scale = (wide / width).min(high / height);
        let (width, height) = (width * scale, height * scale);
        let (left, top) = ((wide - width) / 2., (high - height) / 2.);
        RECT {
            left: left.round() as i32,
            top: top.round() as i32,
            right: (left + width).round() as i32,
            bottom: (top + height).round() as i32,
        }
    }
}

fn pair(high: u32, low: u32) -> u64 {
    u64::from(high) << 32 | u64::from(low)
}

/// Brings pictures into the size and the colours of the video, on the graphics card.
struct Fitter {
    device: ID3D11VideoDevice,
    context: ID3D11VideoContext,
    shape: Shape,
    /// For pictures of one size
    made: Option<(
        u32,
        u32,
        ID3D11VideoProcessorEnumerator,
        ID3D11VideoProcessor,
    )>,
}

impl Fitter {
    fn new(device: &ID3D11Device, context: &ID3D11DeviceContext, shape: Shape) -> Result<Self> {
        Ok(Self {
            device: device.cast()?,
            context: context.cast()?,
            shape,
            made: None,
        })
    }

    fn draw(&mut self, shot: &Shot, onto: &ID3D11Texture2D, slice: u32) -> Result<()> {
        let mut size = D3D11_TEXTURE2D_DESC::default();
        // SAFETY: Windows' own objects, all of one device. What is described to them outlives the calls.
        unsafe {
            shot.texture.GetDesc(&mut size);
            let known = self.made.take();
            let known = known.filter(|made| (made.0, made.1) == (size.Width, size.Height));
            let made = match known {
                Some(made) => made,
                None => {
                    let rate = DXGI_RATIONAL {
                        Numerator: self.shape.rate,
                        Denominator: 1,
                    };
                    let desc = D3D11_VIDEO_PROCESSOR_CONTENT_DESC {
                        InputFrameFormat: D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE,
                        InputFrameRate: rate,
                        InputWidth: size.Width,
                        InputHeight: size.Height,
                        OutputFrameRate: rate,
                        OutputWidth: self.shape.width,
                        OutputHeight: self.shape.height,
                        Usage: D3D11_VIDEO_USAGE_PLAYBACK_NORMAL,
                    };
                    let list = self.device.CreateVideoProcessorEnumerator(&desc)?;
                    let processor = self.device.CreateVideoProcessor(&list, 0)?;
                    (size.Width, size.Height, list, processor)
                }
            };
            let (_, _, list, processor) = self.made.insert(made);
            let from = D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC {
                ViewDimension: D3D11_VPIV_DIMENSION_TEXTURE2D,
                ..Default::default()
            };
            let mut input = None;
            self.device.CreateVideoProcessorInputView(
                &shot.texture,
                &*list,
                &from,
                Some(&mut input),
            )?;
            let to = D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC {
                ViewDimension: D3D11_VPOV_DIMENSION_TEXTURE2DARRAY,
                Anonymous: D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC_0 {
                    Texture2DArray: D3D11_TEX2D_ARRAY_VPOV {
                        MipSlice: 0,
                        FirstArraySlice: slice,
                        ArraySize: 1,
                    },
                },
            };
            let mut output = None;
            self.device
                .CreateVideoProcessorOutputView(onto, &*list, &to, Some(&mut output))?;
            let seen = RECT {
                left: 0,
                top: 0,
                right: shot.width as i32,
                bottom: shot.height as i32,
            };
            let place = self.shape.place(shot.width, shot.height);
            let context = &self.context;
            context.VideoProcessorSetStreamSourceRect(&*processor, 0, true, Some(&seen));
            context.VideoProcessorSetStreamDestRect(&*processor, 0, true, Some(&place));
            // From all shades of RGB to BT.709 with the shades that videos have.
            let full = D3D11_VIDEO_PROCESSOR_COLOR_SPACE { _bitfield: 0 };
            let video = D3D11_VIDEO_PROCESSOR_COLOR_SPACE {
                _bitfield: 1 << 2 | 1 << 4,
            };
            context.VideoProcessorSetStreamColorSpace(&*processor, 0, &full);
            context.VideoProcessorSetOutputColorSpace(&*processor, &video);
            let mut stream = D3D11_VIDEO_PROCESSOR_STREAM {
                Enable: TRUE,
                pInputSurface: ManuallyDrop::new(input),
                ..Default::default()
            };
            let output = output.ok_or(Error::empty())?;
            let drawn =
                context.VideoProcessorBlt(&*processor, &output, 0, slice::from_ref(&stream));
            ManuallyDrop::drop(&mut stream.pInputSurface);
            drawn
        }
    }
}

/// How the pictures come to the encoder.
enum Way {
    /// They stay on the card.
    Shared {
        samples: IMFVideoSampleAllocatorEx,
        _manager: IMFDXGIDeviceManager,
    },
    /// They are fetched from it.
    Fetched {
        drawn: ID3D11Texture2D,
        read: ID3D11Texture2D,
        context: ID3D11DeviceContext,
    },
}

pub struct Writer {
    sink: IMFSinkWriter,
    pictures: u32,
    sound: u32,
    way: Way,
    fitter: Fitter,
    shape: Shape,
}

/// A new list of settings.
fn attributes() -> Result<IMFAttributes> {
    let mut made = None;
    // SAFETY: it only makes the list.
    unsafe { MFCreateAttributes(&mut made, 4)? };
    made.ok_or(Error::empty())
}

fn video_type(shape: Shape, format: &GUID) -> Result<IMFMediaType> {
    // SAFETY: Windows' own object, which copies what it is told.
    unsafe {
        let kind = MFCreateMediaType()?;
        kind.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        kind.SetGUID(&MF_MT_SUBTYPE, format)?;
        kind.SetUINT64(&MF_MT_FRAME_SIZE, pair(shape.width, shape.height))?;
        kind.SetUINT64(&MF_MT_FRAME_RATE, pair(shape.rate, 1))?;
        kind.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pair(1, 1))?;
        kind.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
        kind.SetUINT32(&MF_MT_VIDEO_PRIMARIES, MFVideoPrimaries_BT709.0 as u32)?;
        kind.SetUINT32(&MF_MT_TRANSFER_FUNCTION, MFVideoTransFunc_709.0 as u32)?;
        kind.SetUINT32(&MF_MT_YUV_MATRIX, MFVideoTransferMatrix_BT709.0 as u32)?;
        kind.SetUINT32(&MF_MT_VIDEO_NOMINAL_RANGE, MFNominalRange_16_235.0 as u32)?;
        Ok(kind)
    }
}

fn sound_type(format: &GUID) -> Result<IMFMediaType> {
    // SAFETY: as above.
    unsafe {
        let kind = MFCreateMediaType()?;
        kind.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
        kind.SetGUID(&MF_MT_SUBTYPE, format)?;
        kind.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
        kind.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, RATE)?;
        kind.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 2)?;
        Ok(kind)
    }
}

impl Writer {
    /// A new video at `path`. It can be played up to where it is, even if the app is ended halfway.
    pub fn new(
        path: &Path,
        device: &ID3D11Device,
        context: &ID3D11DeviceContext,
        shape: Shape,
        route: Route,
    ) -> Result<Self> {
        // SAFETY: Windows' own objects, which hold on to each other for as long as they need to.
        unsafe {
            let way = match route {
                Route::Card => Self::shared(device, shape)?,
                _ => Self::fetched(device, context, shape)?,
            };
            let how = attributes()?;
            how.SetGUID(
                &MF_TRANSCODE_CONTAINERTYPE,
                &MFTranscodeContainerType_FMPEG4,
            )?;
            let cards = u32::from(route != Route::Processor);
            how.SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, cards)?;
            // It would hold up the pictures until their sound is there, which the same thread brings.
            how.SetUINT32(&MF_SINK_WRITER_DISABLE_THROTTLING, 1)?;
            if let Way::Shared { _manager, .. } = &way {
                how.SetUnknown(&MF_SINK_WRITER_D3D_MANAGER, _manager)?;
            }
            let sink = MFCreateSinkWriterFromURL(&HSTRING::from(path), None, &how)?;

            let out = video_type(shape, &MFVideoFormat_H264)?;
            out.SetUINT32(&MF_MT_AVG_BITRATE, shape.bits())?;
            out.SetUINT32(&MF_MT_MPEG2_PROFILE, eAVEncH264VProfile_High.0 as u32)?;
            let pictures = sink.AddStream(&out)?;
            let given = video_type(shape, &MFVideoFormat_NV12)?;
            // As much as it takes to look the same all the time, which is next to nothing for a screen
            // that stands still.
            let wishes = attributes()?;
            let mode = eAVEncCommonRateControlMode_Quality.0 as u32;
            wishes.SetUINT32(&CODECAPI_AVEncCommonRateControlMode, mode)?;
            wishes.SetUINT32(&CODECAPI_AVEncCommonQuality, QUALITY)?;
            // A part of it can start at any of these.
            wishes.SetUINT32(&CODECAPI_AVEncMPVGOPSize, shape.rate * 2)?;
            if sink.SetInputMediaType(pictures, &given, &wishes).is_err() {
                // Not every encoder knows them.
                sink.SetInputMediaType(pictures, &given, None)?;
            }

            let out = sound_type(&MFAudioFormat_AAC)?;
            out.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, 24_000)?;
            let sound = sink.AddStream(&out)?;
            let given = sound_type(&MFAudioFormat_PCM)?;
            given.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, 4)?;
            given.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, RATE * 4)?;
            sink.SetInputMediaType(sound, &given, None)?;
            sink.BeginWriting()?;
            Ok(Self {
                sink,
                pictures,
                sound,
                way,
                fitter: Fitter::new(device, context, shape)?,
                shape,
            })
        }
    }

    unsafe fn shared(device: &ID3D11Device, shape: Shape) -> Result<Way> {
        // SAFETY: as in `new`.
        unsafe {
            let (mut token, mut manager) = (0, None);
            MFCreateDXGIDeviceManager(&mut token, &mut manager)?;
            let manager = manager.ok_or(Error::empty())?;
            manager.ResetDevice(device, token)?;
            let mut samples = ptr::null_mut();
            MFCreateVideoSampleAllocatorEx(&IMFVideoSampleAllocatorEx::IID, &mut samples)?;
            let samples = IMFVideoSampleAllocatorEx::from_raw(samples);
            samples.SetDirectXManager(&manager)?;
            let how = attributes()?;
            let use_of = D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_VIDEO_ENCODER.0;
            how.SetUINT32(&MF_SA_D3D11_BINDFLAGS, use_of as u32)?;
            let kind = video_type(shape, &MFVideoFormat_NV12)?;
            samples.InitializeSampleAllocatorEx(4, POOL, &how, &kind)?;
            Ok(Way::Shared {
                samples,
                _manager: manager,
            })
        }
    }

    unsafe fn fetched(
        device: &ID3D11Device,
        context: &ID3D11DeviceContext,
        shape: Shape,
    ) -> Result<Way> {
        let desc = D3D11_TEXTURE2D_DESC {
            Width: shape.width,
            Height: shape.height,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_NV12,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: D3D11_BIND_RENDER_TARGET.0 as u32,
            ..Default::default()
        };
        let read = D3D11_TEXTURE2D_DESC {
            Usage: D3D11_USAGE_STAGING,
            BindFlags: 0,
            CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
            ..desc
        };
        let texture = |desc: &D3D11_TEXTURE2D_DESC| -> Result<ID3D11Texture2D> {
            let mut made = None;
            // SAFETY: the description outlives the call.
            unsafe { device.CreateTexture2D(desc, None, Some(&mut made))? };
            made.ok_or(Error::empty())
        };
        Ok(Way::Fetched {
            drawn: texture(&desc)?,
            read: texture(&read)?,
            context: context.clone(),
        })
    }

    /// The encoder's name, and whether it is one of a graphics card.
    fn encoder(&self) -> Result<(String, bool)> {
        let sink: IMFSinkWriterEx = self.sink.cast()?;
        for index in 0.. {
            let (mut kind, mut transform) = (GUID::zeroed(), None);
            // SAFETY: it fails after the last one, and otherwise fills in both.
            unsafe {
                sink.GetTransformForStream(self.pictures, index, Some(&mut kind), &mut transform)?;
                if let Some(transform) = transform.filter(|_| kind == MFT_CATEGORY_VIDEO_ENCODER) {
                    let about = transform.GetAttributes()?;
                    let mut name = [0; 128];
                    let is_card = about
                        .GetString(&MFT_ENUM_HARDWARE_URL_Attribute, &mut name, None)
                        .is_ok();
                    return Ok((crate::computer::text(&name), is_card));
                }
            }
        }
        Err(Error::empty())
    }

    /// Adds `shot` as the picture with this number. Says whether there was room for it: an encoder that
    /// can't keep up leaves some out.
    pub fn picture(&mut self, shot: &Shot, number: u64) -> Result<bool> {
        // SAFETY: the buffers are as long as asked for, and only written while they are locked.
        unsafe {
            let mut so_far = MF_SINK_WRITER_STATISTICS {
                cb: size_of::<MF_SINK_WRITER_STATISTICS>() as u32,
                ..Default::default()
            };
            self.sink.GetStatistics(self.pictures, &mut so_far)?;
            let waiting = so_far.qwNumSamplesReceived - so_far.qwNumSamplesEncoded;
            if waiting >= u64::from(POOL) {
                return Ok(false);
            }
            let sample = match &self.way {
                Way::Shared { samples, .. } => {
                    let sample = match samples.AllocateSample() {
                        Err(error) if error.code() == MF_E_SAMPLEALLOCATOR_EMPTY => {
                            return Ok(false);
                        }
                        sample => sample?,
                    };
                    let buffer = sample.GetBufferByIndex(0)?;
                    let surface: IMFDXGIBuffer = buffer.cast()?;
                    let mut texture = ptr::null_mut();
                    surface.GetResource(&ID3D11Texture2D::IID, &mut texture)?;
                    let texture = ID3D11Texture2D::from_raw(texture);
                    self.fitter
                        .draw(shot, &texture, surface.GetSubresourceIndex()?)?;
                    let length = buffer.cast::<IMF2DBuffer>()?.GetContiguousLength()?;
                    buffer.SetCurrentLength(length)?;
                    sample
                }
                Way::Fetched {
                    drawn,
                    read,
                    context,
                } => {
                    self.fitter.draw(shot, drawn, 0)?;
                    context.CopyResource(read, drawn);
                    let (wide, high) = (self.shape.width as usize, self.shape.height as usize);
                    let length = wide * high * 3 / 2;
                    let buffer = MFCreateMemoryBuffer(length as u32)?;
                    let mut seen = D3D11_MAPPED_SUBRESOURCE::default();
                    context.Map(read, 0, D3D11_MAP_READ, 0, Some(&mut seen))?;
                    let mut into = ptr::null_mut();
                    let locked = buffer.Lock(&mut into, None, None);
                    if locked.is_ok() {
                        // The brightness of all pixels, then the colours of every other line.
                        for line in 0..high * 3 / 2 {
                            let from = seen.pData.cast::<u8>().add(line * seen.RowPitch as usize);
                            ptr::copy_nonoverlapping(from, into.add(line * wide), wide);
                        }
                        _ = buffer.Unlock();
                    }
                    context.Unmap(read, 0);
                    locked?;
                    buffer.SetCurrentLength(length as u32)?;
                    let sample = MFCreateSample()?;
                    sample.AddBuffer(&buffer)?;
                    sample
                }
            };
            let at = |number: u64| number as i64 * SECOND / i64::from(self.shape.rate);
            sample.SetSampleTime(at(number))?;
            sample.SetSampleDuration(at(number + 1) - at(number))?;
            self.sink.WriteSample(self.pictures, &sample)?;
        }
        Ok(true)
    }

    /// Adds `mix`, which begins after this many samples.
    pub fn sound(&mut self, mix: &[Sample], after: u64) -> Result<()> {
        let at = |sample: u64| (sample as i128 * SECOND as i128 / RATE as i128) as i64;
        let length = size_of_val(mix) / 2;
        // SAFETY: the buffer is as long as asked for, and only written while it is locked.
        unsafe {
            let buffer = MFCreateMemoryBuffer(length as u32)?;
            let mut into = ptr::null_mut();
            buffer.Lock(&mut into, None, None)?;
            for (index, value) in mix.iter().flatten().enumerate() {
                let value = (value.clamp(-1., 1.) * f32::from(i16::MAX)) as i16;
                into.cast::<i16>().add(index).write_unaligned(value);
            }
            buffer.Unlock()?;
            buffer.SetCurrentLength(length as u32)?;
            let sample = MFCreateSample()?;
            sample.AddBuffer(&buffer)?;
            sample.SetSampleTime(at(after))?;
            sample.SetSampleDuration(at(after + mix.len() as u64) - at(after))?;
            self.sink.WriteSample(self.sound, &sample)
        }
    }

    /// Writes what is still on its way.
    pub fn finish(self) -> Result<()> {
        // SAFETY: nothing is written after it.
        unsafe { self.sink.Finalize() }
    }
}

/// The first way that works here to make a video of something that is `width` by `height`. An encoder can
/// be listed and still fail, such as for its size or because its card is busy, so each makes a short one.
pub fn choose(
    device: &ID3D11Device,
    context: &ID3D11DeviceContext,
    (width, height): (u32, u32),
) -> Result<(Route, Shape)> {
    let mut last = Error::from(E_FAIL);
    // The last ones are for encoders that are old, and for processors that are slow.
    let ways = [
        (Route::Card, LONGEST, 60),
        (Route::AnyCard, LONGEST, 60),
        (Route::Card, 1920, 60),
        (Route::AnyCard, 1920, 60),
        (Route::Processor, 1920, 30),
        (Route::Processor, 1280, 30),
    ];
    let mut tried = Vec::new();
    for (route, longest, rate) in ways {
        let shape = Shape::fitting(width, height, longest, rate);
        if tried.contains(&(route, shape)) {
            continue;
        }
        tried.push((route, shape));
        match try_out(device, context, shape, route) {
            Ok(name) => {
                log::info!("recording with {name:?} ({route:?}) as {shape:?}");
                return Ok((route, shape));
            }
            Err(error) => {
                log::info!("can't record this way ({route:?}, {shape:?}): {error}");
                last = error;
            }
        }
    }
    Err(last)
}

/// Makes a few black pictures into a video that nobody sees. Says which encoder did it.
fn try_out(
    device: &ID3D11Device,
    context: &ID3D11DeviceContext,
    shape: Shape,
    route: Route,
) -> Result<String> {
    let part = PartFile::new("mp4").map_err(Error::from)?;
    let mut writer = Writer::new(part.path(), device, context, shape, route)?;
    let (name, is_card) = writer.encoder()?;
    if is_card != (route != Route::Processor) {
        // Windows took another one than was asked for.
        return Err(Error::new(E_FAIL, name));
    }
    let desc = D3D11_TEXTURE2D_DESC {
        Width: 64,
        Height: 64,
        MipLevels: 1,
        ArraySize: 1,
        Format: DXGI_FORMAT_B8G8R8A8_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32,
        ..Default::default()
    };
    let mut texture = None;
    // SAFETY: the description outlives the call.
    unsafe { device.CreateTexture2D(&desc, None, Some(&mut texture))? };
    let shot = Shot {
        texture: texture.ok_or(Error::empty())?,
        width: 64,
        height: 64,
    };
    for number in 0..8 {
        writer.picture(&shot, number)?;
    }
    writer.sound(&[[0.; 2]; 6_400], 0)?;
    writer.finish()?;
    Ok(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sides_are_even_and_not_too_long() {
        let of = |width, height, longest| {
            let shape = Shape::fitting(width, height, longest, 60);
            (shape.width, shape.height)
        };
        assert_eq!(of(1920, 1080, LONGEST), (1920, 1080));
        assert_eq!(of(1281, 721, LONGEST), (1282, 722));
        assert_eq!(of(7680, 4320, LONGEST), (4096, 2304));
        assert_eq!(of(1080, 1920, 1280), (720, 1280));
        assert_eq!(of(10, 10, LONGEST), (64, 64));
    }

    #[test]
    fn another_size_is_put_in_the_middle() {
        let shape = Shape::fitting(1920, 1080, LONGEST, 60);
        let place = |width, height| {
            let place = shape.place(width, height);
            (place.left, place.top, place.right, place.bottom)
        };
        assert_eq!(place(960, 540), (0, 0, 1920, 1080));
        assert_eq!(place(1080, 1080), (420, 0, 1500, 1080));
        assert_eq!(place(1920, 540), (0, 270, 1920, 810));
    }

    /// Says which ways this computer has. The processor's is there on every one.
    #[test]
    #[ignore = "depends on the computer"]
    fn there_is_always_a_way() {
        use crate::recorder::grab;
        // SAFETY: as in `Shared::record`.
        unsafe { MFStartup(MF_VERSION, MFSTARTUP_FULL).unwrap() };
        let (device, context) = grab::device(grab::screens()[0]).unwrap();
        let mut worked = Vec::new();
        for route in [Route::Card, Route::AnyCard, Route::Processor] {
            for (width, height) in [(1920, 1080), (3840, 2160), (1282, 722), (300, 200)] {
                let shape = Shape::fitting(width, height, LONGEST, 30);
                let since = std::time::Instant::now();
                let tried = try_out(&device, &context, shape, route);
                println!(
                    "ready after {:?}: {route:?} {shape:?} {tried:?}",
                    since.elapsed()
                );
                worked.extend(tried.map(|_| route));
            }
        }
        assert!(worked.contains(&Route::Processor));
    }
}
