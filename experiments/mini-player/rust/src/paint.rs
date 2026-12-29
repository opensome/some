//! Draws the window with the processor alone. It is small and seldom drawn, and a graphics card would
//! want tens of megabytes for its driver in this process.

use std::{ffi::c_void, mem::size_of, ptr};

use windows::{
    Win32::{
        Foundation::{COLORREF, RECT},
        Graphics::{
            Gdi::{
                ANTIALIASED_QUALITY, AddFontMemResourceEx, BI_RGB, BITMAPINFO, BITMAPINFOHEADER,
                BitBlt, CLIP_DEFAULT_PRECIS, CreateCompatibleDC, CreateDIBSection, CreateFontW,
                DEFAULT_CHARSET, DIB_RGB_COLORS, DT_CENTER, DT_END_ELLIPSIS, DT_NOPREFIX,
                DT_SINGLELINE, DT_VCENTER, DeleteDC, DeleteObject, DrawTextW, FW_NORMAL,
                FW_SEMIBOLD, GGI_MARK_NONEXISTING_GLYPHS, GetGlyphIndicesW, HBITMAP, HDC,
                OUT_DEFAULT_PRECIS, SRCCOPY, SelectObject, SetBkMode, SetTextColor, TRANSPARENT,
            },
            Imaging::{
                CLSID_WICImagingFactory, GUID_WICPixelFormat32bppBGR, IWICBitmapSource,
                IWICImagingFactory, WICBitmapDitherTypeNone, WICBitmapInterpolationModeFant,
                WICBitmapPaletteTypeCustom, WICDecodeMetadataCacheOnDemand, WICRect,
            },
        },
        System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance},
        UI::Shell::SHCreateMemStream,
    },
    core::{PCWSTR, Result, w},
};

/// The colours, as red, green, and blue: the dark ones of the app.
const LEAF: u32 = 0xabd290;
const INK: u32 = 0x183706;
const LIGHT: u32 = 0xe1e4d9;
const BLANK: u32 = 0x1c211a;

/// Sizes in dp, those of the app's small window
const EDGE: f32 = 8.;
const BUTTON: f32 = 32.;
const SYMBOL: f32 = 20.;
const RING: f32 = 48.;
const DISC: f32 = 36.;
const STROKE: f32 = 3.;
const GAP: f32 = 4.;
const TITLE: (f32, f32) = (14., 20.);
const DETAILS: (f32, f32) = (12., 16.);

/// Letters are drawn this many times as large, and scaled down: Windows bends small ones to the pixels.
const FINER: i32 = 4;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Button {
    Grow,
    Close,
    Previous,
    Play,
    Next,
}

impl Button {
    const ALL: [Self; 5] = [
        Self::Grow,
        Self::Close,
        Self::Previous,
        Self::Play,
        Self::Next,
    ];
}

/// Pixels that Windows can draw on and copy to a window, from the top to the bottom.
struct Canvas {
    dc: HDC,
    bitmap: HBITMAP,
    pixels: *mut u32,
    width: i32,
    height: i32,
}

impl Canvas {
    fn new(width: i32, height: i32) -> Result<Self> {
        let about = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                biHeight: -height,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut pixels: *mut c_void = ptr::null_mut();
        // SAFETY: the header says how long it is, and the pixels stay until the bitmap is deleted.
        unsafe {
            let bitmap = CreateDIBSection(None, &about, DIB_RGB_COLORS, &mut pixels, None, 0)?;
            let dc = CreateCompatibleDC(None);
            SelectObject(dc, bitmap.into());
            Ok(Self {
                dc,
                bitmap,
                pixels: pixels.cast(),
                width,
                height,
            })
        }
    }

    /// The pixels, for as long as this is there. Only one may have them at a time.
    unsafe fn pixels<'a>(&self) -> &'a mut [u32] {
        // SAFETY: there are as many.
        unsafe { std::slice::from_raw_parts_mut(self.pixels, (self.width * self.height) as usize) }
    }
}

impl Drop for Canvas {
    fn drop(&mut self) {
        // SAFETY: both are its own.
        unsafe {
            _ = DeleteDC(self.dc);
            _ = DeleteObject(self.bitmap.into());
        }
    }
}

/// How much of each pixel something covers
#[derive(Default)]
struct Mask {
    cover: Vec<u8>,
    width: i32,
}

impl Mask {
    /// `text` in the middle of `width` and `height`, cut off if it is longer.
    fn new(text: &str, font: PCWSTR, weight: i32, em: f32, width: i32, height: i32) -> Self {
        // Windows doesn't take a text without letters.
        if text.is_empty() {
            return Self::default();
        }
        let draw = || -> Result<Self> {
            let large = Canvas::new(width * FINER, height * FINER)?;
            let mut letters: Vec<u16> = text.encode_utf16().collect();
            // SAFETY: the font is selected until it is deleted, and the letters outlive the calls.
            unsafe {
                let make = |font, weight| {
                    let em = -(em * FINER as f32).round() as i32;
                    let quality = ANTIALIASED_QUALITY;
                    let (charset, precision) = (DEFAULT_CHARSET, OUT_DEFAULT_PRECIS);
                    let clip = CLIP_DEFAULT_PRECIS;
                    CreateFontW(
                        em, 0, 0, 0, weight, 0, 0, 0, charset, precision, clip, quality, 0, font,
                    )
                };
                let mut made = make(font, FW_NORMAL.0 as i32);
                let before = SelectObject(large.dc, made.into());
                let mut known = vec![0; letters.len()];
                let ends = PCWSTR(letters.as_ptr());
                let count = letters.len() as i32;
                let marks = GGI_MARK_NONEXISTING_GLYPHS;
                GetGlyphIndicesW(large.dc, ends, count, known.as_mut_ptr(), marks);
                if known.contains(&0xffff) {
                    // Windows' own font has the others, and knows where to look for the rest.
                    let other = make(w!("Segoe UI"), weight);
                    SelectObject(large.dc, other.into());
                    _ = DeleteObject(made.into());
                    made = other;
                }
                SetBkMode(large.dc, TRANSPARENT);
                SetTextColor(large.dc, COLORREF(0xffffff));
                let mut room = RECT {
                    right: large.width,
                    bottom: large.height,
                    ..Default::default()
                };
                let how = DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS;
                DrawTextW(large.dc, &mut letters, &mut room, how);
                SelectObject(large.dc, before);
                _ = DeleteObject(made.into());
            }
            let row = large.width as usize;
            // SAFETY: Windows is done with them.
            let pixels = unsafe { large.pixels() };
            let finer = FINER as usize;
            let mut cover = Vec::with_capacity((width * height) as usize);
            for y in 0..height as usize {
                for x in 0..width as usize {
                    let lines = (y * finer..(y + 1) * finer).map(|y| &pixels[y * row..]);
                    let sum: u32 = lines
                        .flat_map(|line| &line[x * finer..(x + 1) * finer])
                        .map(|pixel| pixel & 0xff)
                        .sum();
                    cover.push((sum / (FINER * FINER) as u32) as u8);
                }
            }
            Ok(Self { cover, width })
        };
        draw().unwrap_or_default()
    }
}

/// `over` on `under`, with `alpha` of 256
fn mix(under: u32, over: u32, alpha: u32) -> u32 {
    let part = |mask: u32| {
        ((under & mask) as u64 * (256 - alpha) as u64 + (over & mask) as u64 * alpha as u64) >> 8
    };
    (part(0xff00ff) as u32 & 0xff00ff) | (part(0x00ff00) as u32 & 0x00ff00)
}

/// How much of a pixel is covered whose middle is `inside` pixels within an edge.
fn edge(inside: f32) -> f32 {
    (inside + 0.5).clamp(0., 1.)
}

/// What of the song shows, and how.
#[derive(Clone, Copy)]
pub struct Look {
    /// How far the buttons are there, from 0 to 1
    pub shown: f32,
    /// How far the song is, from 0 to 1
    pub progress: f32,
    pub playing: bool,
    pub has_next: bool,
    /// The button under the pointer, and whether it is pressed
    pub over: Option<(Button, bool)>,
}

/// All that is drawn, at one size.
pub struct Face {
    canvas: Canvas,
    /// The cover in the window's size
    picture: Vec<u32>,
    title: Mask,
    artist: Mask,
    /// The symbols: open, close, previous, next, pause, play, and the note
    symbols: [Mask; 7],
    scale: f32,
    side: i32,
}

/// Makes the fonts that are in the program known to it.
pub fn load_fonts() {
    for font in [
        include_bytes!("../../assets/title.ttf").as_slice(),
        include_bytes!("../../assets/text.ttf"),
        include_bytes!("../../assets/icons.ttf"),
    ] {
        let mut count = 0;
        // SAFETY: Windows copies the font.
        unsafe {
            AddFontMemResourceEx(
                font.as_ptr().cast(),
                font.len() as u32,
                None,
                &raw mut count,
            )
        };
    }
}

impl Face {
    pub fn new(side: i32, scale: f32, title: &str, artist: &str, cover: Option<&[u8]>) -> Self {
        let symbol = (SYMBOL * scale).round() as i32;
        let icons = w!("Some Mini Icons");
        let symbols = ["A", "B", "C", "D", "E", "F", "G"]
            .map(|letter| Mask::new(letter, icons, 0, SYMBOL * scale, symbol, symbol));
        let mut face = Self {
            canvas: Canvas::new(side, side).expect("there is memory for a small picture"),
            picture: Vec::new(),
            title: Mask::default(),
            artist: Mask::default(),
            symbols,
            scale,
            side,
        };
        face.change(title, artist, cover);
        face
    }

    /// Shows another song at the same size.
    pub fn change(&mut self, title: &str, artist: &str, cover: Option<&[u8]>) {
        self.name(title, artist);
        // The one before is given back first.
        self.picture = Vec::new();
        self.picture = cover
            .and_then(|cover| self::cover(cover, self.side).ok())
            .unwrap_or_else(|| self.note());
    }

    /// What a song without a cover has instead
    fn note(&self) -> Vec<u32> {
        let mut picture = vec![BLANK; (self.side * self.side) as usize];
        let note = &self.symbols[6];
        let start = (self.side - note.width) / 2;
        self.stamp(&mut picture, note, (start, start), LIGHT, 0.6);
        picture
    }

    fn name(&mut self, title: &str, artist: &str) {
        let scale = self.scale;
        let width = self.side - (2. * EDGE * scale) as i32;
        let line = |text, font, weight, (em, height): (f32, f32)| {
            let height = (height * scale).round() as i32;
            Mask::new(text, font, weight, em * scale, width, height)
        };
        let (bold, normal) = (FW_SEMIBOLD.0 as i32, FW_NORMAL.0 as i32);
        self.title = line(title, w!("Some Mini Title"), bold, TITLE);
        self.artist = line(artist, w!("Some Mini Text"), normal, DETAILS);
    }

    /// The middle of the ring
    fn middle(&self) -> f32 {
        let side = self.side as f32 / self.scale;
        // The rows stand as far from each other as they can.
        let free = side - 2. * EDGE - BUTTON - RING - TITLE.1 - DETAILS.1;
        (EDGE + BUTTON + free / 2. + RING / 2.) * self.scale
    }

    /// Where the middle of `button` is, and how large it is
    fn place(&self, button: Button) -> (f32, f32, f32) {
        let side = self.side as f32;
        let corner = (EDGE + BUTTON / 2.) * self.scale;
        let beside = (RING / 2. + GAP + BUTTON / 2.) * self.scale;
        let (x, y) = match button {
            Button::Grow => (corner, corner),
            Button::Close => (side - corner, corner),
            Button::Previous => (side / 2. - beside, self.middle()),
            Button::Play => (side / 2., self.middle()),
            Button::Next => (side / 2. + beside, self.middle()),
        };
        let size = if button == Button::Play { DISC } else { BUTTON };
        (x, y, size * self.scale)
    }

    /// The button at a place of the window
    pub fn button(&self, x: i32, y: i32) -> Option<Button> {
        Button::ALL.into_iter().find(|button| {
            let (left, top, size) = self.place(*button);
            (x as f32 - left).hypot(y as f32 - top) <= size / 2.
        })
    }

    /// Draws all of it.
    pub fn draw(&mut self, look: Look) {
        // SAFETY: nothing else here has them.
        let pixels = unsafe { self.canvas.pixels() };
        let shown = look.shown.clamp(0., 1.);
        if shown == 0. {
            pixels.copy_from_slice(&self.picture);
            return;
        }
        let dark = (0.6 * shown * 256.) as u32;
        for (pixel, picture) in pixels.iter_mut().zip(&self.picture) {
            *pixel = mix(*picture, 0, dark);
        }
        self.draw_ring(pixels, look, shown);
        if let Some((button, pressed)) = look.over {
            let ink = if button == Button::Play { INK } else { LIGHT };
            let (x, y, size) = self.place(button);
            let alpha = if pressed { 0.12 } else { 0.08 } * shown;
            self.shape(pixels, (x, y), size / 2., |far, _| {
                (edge(size / 2. - far) * alpha, ink)
            });
        }
        let symbols = [
            (Button::Grow, 0),
            (Button::Close, 1),
            (Button::Previous, 2),
            (Button::Next, 3),
            (Button::Play, if look.playing { 4 } else { 5 }),
        ];
        for (button, symbol) in symbols {
            let (x, y, _) = self.place(button);
            let mask = &self.symbols[symbol];
            let half = mask.width as f32 / 2.;
            let ink = if button == Button::Play { INK } else { LIGHT };
            let off = button == Button::Next && !look.has_next;
            let alpha = if off { 0.38 * shown } else { shown };
            let at = ((x - half).round() as i32, (y - half).round() as i32);
            self.stamp(pixels, mask, at, ink, alpha);
        }
        let left = (EDGE * self.scale) as i32;
        let foot = self.side as f32 - EDGE * self.scale;
        let artist = (foot - DETAILS.1 * self.scale).round() as i32;
        let title = (foot - (DETAILS.1 + TITLE.1) * self.scale).round() as i32;
        self.stamp(pixels, &self.title, (left, title), LIGHT, shown);
        self.stamp(pixels, &self.artist, (left, artist), LIGHT, 0.8 * shown);
    }

    /// The disc of the play button, and around it how far the song is.
    fn draw_ring(&self, pixels: &mut [u32], look: Look, shown: f32) {
        let (x, y, disc) = self.place(Button::Play);
        let half = STROKE / 2. * self.scale;
        let radius = (RING / 2. - 2.) * self.scale;
        let end = look.progress.clamp(0., 1.);
        let cap = |turn: f32, dx: f32, dy: f32| {
            let (sin, cos) = (turn * std::f32::consts::TAU).sin_cos();
            edge(half - (dx - radius * sin).hypot(dy + radius * cos))
        };
        self.shape(pixels, (x, y), radius + half, |far, (dx, dy)| {
            if far < disc / 2. + 1. {
                return (edge(disc / 2. - far) * shown, LEAF);
            }
            let line = edge(half - (far - radius).abs());
            let turn = dx.atan2(-dy) / std::f32::consts::TAU;
            let turn = if turn < 0. { turn + 1. } else { turn };
            // Its ends are round.
            let done = if turn <= end {
                line
            } else {
                cap(0., dx, dy).max(cap(end, dx, dy)).min(line)
            };
            let done = if end > 0. { done } else { 0. };
            let track = 0.35 * line * (1. - done);
            ((done + track) * shown, LEAF)
        });
    }

    /// Asks `cover` about each pixel up to `radius` from `middle`: how much of it is in which colour.
    fn shape(
        &self,
        pixels: &mut [u32],
        (x, y): (f32, f32),
        radius: f32,
        cover: impl Fn(f32, (f32, f32)) -> (f32, u32),
    ) {
        let range = |middle: f32| {
            let first = (middle - radius - 1.).max(0.) as i32;
            first..((middle + radius + 2.) as i32).min(self.side)
        };
        for row in range(y) {
            for column in range(x) {
                let (dx, dy) = (column as f32 + 0.5 - x, row as f32 + 0.5 - y);
                let (alpha, ink) = cover(dx.hypot(dy), (dx, dy));
                if alpha > 0. {
                    let pixel = &mut pixels[(row * self.side + column) as usize];
                    *pixel = mix(*pixel, ink, (alpha * 256.) as u32);
                }
            }
        }
    }

    fn stamp(&self, pixels: &mut [u32], mask: &Mask, at: (i32, i32), ink: u32, alpha: f32) {
        if mask.width == 0 {
            return;
        }
        let alpha = (alpha * 257.) as u32;
        for (row, line) in mask.cover.chunks(mask.width as usize).enumerate() {
            let start = ((at.1 + row as i32) * self.side + at.0) as usize;
            for (pixel, cover) in pixels[start..].iter_mut().zip(line) {
                if *cover > 0 {
                    *pixel = mix(*pixel, ink, (u32::from(*cover) * alpha) >> 8);
                }
            }
        }
    }

    /// Copies what was drawn to a window.
    pub fn show(&self, to: HDC) {
        // SAFETY: both are open.
        _ = unsafe {
            BitBlt(
                to,
                0,
                0,
                self.side,
                self.side,
                Some(self.canvas.dc),
                0,
                0,
                SRCCOPY,
            )
        };
    }
}

/// The middle of a picture, scaled to `side`.
fn cover(file: &[u8], side: i32) -> Result<Vec<u32>> {
    // SAFETY: the stream has a copy of the file, and the pixels have the room that is asked for.
    unsafe {
        let factory: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let stream = SHCreateMemStream(Some(file));
        let how = WICDecodeMetadataCacheOnDemand;
        let decoder = factory.CreateDecoderFromStream(stream.as_ref(), ptr::null(), how)?;
        let frame = decoder.GetFrame(0)?;
        let (mut width, mut height) = (0, 0);
        frame.GetSize(&mut width, &mut height)?;
        let least = width.min(height) as i32;
        let middle = WICRect {
            X: (width as i32 - least) / 2,
            Y: (height as i32 - least) / 2,
            Width: least,
            Height: least,
        };
        let clipper = factory.CreateBitmapClipper()?;
        clipper.Initialize(&frame, &middle)?;
        let scaler = factory.CreateBitmapScaler()?;
        scaler.Initialize(
            &clipper,
            side as u32,
            side as u32,
            WICBitmapInterpolationModeFant,
        )?;
        let converter = factory.CreateFormatConverter()?;
        converter.Initialize(
            &scaler,
            &GUID_WICPixelFormat32bppBGR,
            WICBitmapDitherTypeNone,
            None,
            0.,
            WICBitmapPaletteTypeCustom,
        )?;
        let mut pixels = vec![0u32; (side * side) as usize];
        let bytes = std::slice::from_raw_parts_mut(pixels.as_mut_ptr().cast(), pixels.len() * 4);
        let source: &IWICBitmapSource = &converter;
        source.CopyPixels(ptr::null(), side as u32 * 4, bytes)?;
        pixels.iter_mut().for_each(|pixel| *pixel &= 0xffffff);
        Ok(pixels)
    }
}
