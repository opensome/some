//! What can be recorded, and its pictures, as Windows gives them (`Windows.Graphics.Capture`).

use std::{
    slice,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
    thread,
    time::{Duration, Instant},
};

use image::{RgbaImage, imageops};
use windows::{
    Foundation::{TimeSpan, TypedEventHandler},
    Graphics::{
        Capture::{
            Direct3D11CaptureFrame, Direct3D11CaptureFramePool, GraphicsCaptureAccess,
            GraphicsCaptureAccessKind, GraphicsCaptureItem, GraphicsCaptureSession,
        },
        DirectX::{Direct3D11::IDirect3DDevice, DirectXPixelFormat},
        SizeInt32,
    },
    Security::Authorization::AppCapabilityAccess::AppCapabilityAccessStatus,
    Win32::{
        Foundation::{HMODULE, HWND, LPARAM, RECT, TRUE},
        Graphics::{
            Direct3D::{D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_UNKNOWN},
            Direct3D11::*,
            Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute},
            Dxgi::{CreateDXGIFactory1, IDXGIAdapter, IDXGIDevice, IDXGIFactory1},
            Gdi::{
                EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITOR_DEFAULTTONEAREST,
                MONITORINFO, MonitorFromWindow,
            },
        },
        System::{
            Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize},
            Threading::GetCurrentProcessId,
            WinRT::{
                Direct3D11::{CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess},
                Graphics::Capture::IGraphicsCaptureItemInterop,
            },
        },
        UI::WindowsAndMessaging::{
            EnumWindows, GW_OWNER, GWL_EXSTYLE, GetWindow, GetWindowLongW, GetWindowTextW,
            GetWindowThreadProcessId, IsIconic, IsWindow, IsWindowVisible, MONITORINFOF_PRIMARY,
            SetForegroundWindow, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
        },
    },
    core::{BOOL, Interface, Result, factory},
};

use crate::computer;

/// How many frames Windows can have ready. One of them is held for as long as it is the newest.
const FRAMES: i32 = 3;

/// Has the thread among those that Windows answers on any other one, while it is there. A thread that
/// answers for itself, as [`computer::Shell`] makes it, would wait for itself here.
pub struct Free(bool);

impl Free {
    pub fn enter() -> Self {
        // SAFETY: it is undone on the same thread, once for each time that it worked.
        Self(unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok())
    }
}

impl Drop for Free {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: as above.
            unsafe { CoUninitialize() };
        }
    }
}

/// What is recorded: a screen or a window, by its handle.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Target {
    Screen(isize),
    Window(isize),
}

impl Target {
    fn monitor(self) -> HMONITOR {
        match self {
            Self::Screen(screen) => HMONITOR(screen as _),
            // SAFETY: it only asks for the screen, which is another one if the window is gone.
            Self::Window(window) => unsafe {
                MonitorFromWindow(HWND(window as _), MONITOR_DEFAULTTONEAREST)
            },
        }
    }

    /// Brings a window before the others, as it is recorded even where it is covered.
    pub fn come_forward(self) {
        if let Self::Window(window) = self {
            // SAFETY: it does nothing for one that is gone.
            _ = unsafe { SetForegroundWindow(HWND(window as _)) };
        }
    }

    fn item(self) -> Result<GraphicsCaptureItem> {
        let maker = factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()?;
        // SAFETY: a handle that leads nowhere is refused.
        unsafe {
            match self {
                Self::Screen(screen) => maker.CreateForMonitor(HMONITOR(screen as _)),
                Self::Window(window) => maker.CreateForWindow(HWND(window as _)),
            }
        }
    }
}

/// Every screen, the main one first.
pub fn screens() -> Vec<Target> {
    unsafe extern "system" fn add(screen: HMONITOR, _: HDC, _: *mut RECT, list: LPARAM) -> BOOL {
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        // SAFETY: it says how long it is, and the list is the one from below.
        unsafe {
            _ = GetMonitorInfoW(screen, &mut info);
            let list = &mut *(list.0 as *mut Vec<(bool, i32, Target)>);
            let is_main = info.dwFlags & MONITORINFOF_PRIMARY != 0;
            let place = info.rcMonitor.left;
            list.push((!is_main, place, Target::Screen(screen.0 as isize)));
        }
        TRUE
    }
    let mut list: Vec<(bool, i32, Target)> = Vec::new();
    // SAFETY: the list outlives the call.
    unsafe {
        _ = EnumDisplayMonitors(None, None, Some(add), LPARAM(&raw mut list as isize));
    }
    list.sort_by_key(|(later, place, _)| (*later, *place));
    list.into_iter().map(|(.., target)| target).collect()
}

/// The windows of other apps that the user sees or could see, the front one first, with their titles.
pub fn windows() -> Vec<(Target, String)> {
    unsafe extern "system" fn add(window: HWND, list: LPARAM) -> BOOL {
        // SAFETY: the list is the one from below, and the rest only asks about the window.
        unsafe {
            let list = &mut *(list.0 as *mut Vec<(Target, String)>);
            if let Some(title) = title_of(window) {
                list.push((Target::Window(window.0 as isize), title));
            }
        }
        TRUE
    }
    let mut list: Vec<(Target, String)> = Vec::new();
    // SAFETY: the list outlives the call.
    unsafe {
        _ = EnumWindows(Some(add), LPARAM(&raw mut list as isize));
    }
    list
}

/// What `window` is called, if it is one that Windows would list in its taskbar and that has a picture.
unsafe fn title_of(window: HWND) -> Option<String> {
    // SAFETY: a window that is gone by now has no answers.
    unsafe {
        if !IsWindowVisible(window).as_bool() || IsIconic(window).as_bool() {
            return None;
        }
        let style = GetWindowLongW(window, GWL_EXSTYLE) as u32;
        if style & (WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0) != 0 {
            return None;
        }
        if GetWindow(window, GW_OWNER).is_ok_and(|owner| !owner.is_invalid()) {
            return None;
        }
        // Apps of the Store that sleep have a window that nobody sees, as do those on other desktops.
        let mut cloaked = 0u32;
        let size = size_of::<u32>() as u32;
        _ = DwmGetWindowAttribute(window, DWMWA_CLOAKED, (&raw mut cloaked).cast(), size);
        let mut process = 0;
        GetWindowThreadProcessId(window, Some(&mut process));
        if cloaked != 0 || process == GetCurrentProcessId() {
            return None;
        }
        let mut title = [0; 256];
        let length = GetWindowTextW(window, &mut title);
        (length > 0).then(|| computer::text(&title))
    }
}

/// The graphics card that `target` is shown with, or else the one Windows would take.
pub fn device(target: Target) -> Result<(ID3D11Device, ID3D11DeviceContext)> {
    let screen = target.monitor();
    // SAFETY: Windows' own objects.
    unsafe {
        let factory: IDXGIFactory1 = CreateDXGIFactory1()?;
        let shows = |card: &IDXGIAdapter| {
            let outputs = (0..).map_while(|index| card.EnumOutputs(index).ok());
            let mut screens = outputs.filter_map(|output| output.GetDesc().ok());
            screens.any(|desc| desc.Monitor == screen)
        };
        let card = (0..)
            .map_while(|index| factory.EnumAdapters(index).ok())
            .find(shows);
        let kind = match card {
            Some(_) => D3D_DRIVER_TYPE_UNKNOWN,
            None => D3D_DRIVER_TYPE_HARDWARE,
        };
        let (mut device, mut context) = (None, None);
        D3D11CreateDevice(
            card.as_ref(),
            kind,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT,
            None,
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            Some(&mut context),
        )?;
        let (Some(device), Some(context)) = (device, context) else {
            return Err(windows::core::Error::empty());
        };
        // The encoder works with it on threads of its own.
        _ = context
            .cast::<ID3D11Multithread>()?
            .SetMultithreadProtected(true);
        Ok((device, context))
    }
}

/// A picture of the target, which is at the top left of `texture`.
pub struct Shot {
    pub texture: ID3D11Texture2D,
    pub width: u32,
    pub height: u32,
}

/// Gives the pictures of a target for as long as it lives.
pub struct Grab {
    target: Target,
    device: IDirect3DDevice,
    pool: Direct3D11CaptureFramePool,
    session: GraphicsCaptureSession,
    size: SizeInt32,
    newest: Option<Direct3D11CaptureFrame>,
    closed: Arc<AtomicBool>,
}

impl Grab {
    pub fn new(device: &ID3D11Device, target: Target) -> Result<Self> {
        let item = target.item()?;
        // SAFETY: the device outlives the call.
        let device =
            unsafe { CreateDirect3D11DeviceFromDXGIDevice(&device.cast::<IDXGIDevice>()?) };
        let device: IDirect3DDevice = device?.cast()?;
        let size = item.Size()?;
        let format = DirectXPixelFormat::B8G8R8A8UIntNormalized;
        let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(&device, format, FRAMES, size)?;
        let session = pool.CreateCaptureSession(&item)?;
        // Windows draws a yellow line around what is recorded, which isn't in the pictures. Older ones
        // always do, and others where the user doesn't let apps go without it.
        let bare = GraphicsCaptureAccess::RequestAccessAsync(GraphicsCaptureAccessKind::Borderless)
            .and_then(|asked| asked.join())
            .and_then(|answer| session.SetIsBorderRequired(false).map(|_| answer));
        if !matches!(bare, Ok(AppCapabilityAccessStatus::Allowed)) {
            log::info!("what is recorded has a border: {bare:?}");
        }
        // Otherwise it is 60 times a second at most, which leaves some out where they don't fit.
        _ = session.SetMinUpdateInterval(TimeSpan { Duration: 50_000 });
        let closed = Arc::new(AtomicBool::new(false));
        let its = closed.clone();
        item.Closed(&TypedEventHandler::new(move |_, _| {
            its.store(true, Relaxed);
            Ok(())
        }))?;
        session.StartCapture()?;
        Ok(Self {
            target,
            device,
            pool,
            session,
            size,
            newest: None,
            closed,
        })
    }

    /// Whether the window was closed, or the screen unplugged.
    pub fn is_closed(&self) -> bool {
        // SAFETY: any handle can be asked about.
        let is_gone = |window| unsafe { !IsWindow(Some(HWND(window as _))).as_bool() };
        // Windows doesn't always say so for a window whose app was ended.
        self.closed.load(Relaxed) || matches!(self.target, Target::Window(it) if is_gone(it))
    }

    /// The newest picture. Windows only makes one when something has changed.
    pub fn shot(&mut self) -> Result<Option<Shot>> {
        while let Ok(frame) = self.pool.TryGetNextFrame() {
            // The one before has to go first, as there are only so many.
            self.newest = None;
            self.newest = Some(frame);
        }
        let Some(frame) = &self.newest else {
            return Ok(None);
        };
        let size = frame.ContentSize()?;
        let access: IDirect3DDxgiInterfaceAccess = frame.Surface()?.cast()?;
        // SAFETY: the surface is a texture of the device from above.
        let texture: ID3D11Texture2D = unsafe { access.GetInterface()? };
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        // SAFETY: it only fills in the description.
        unsafe { texture.GetDesc(&mut desc) };
        let shot = Shot {
            texture,
            width: (size.Width.max(1) as u32).min(desc.Width),
            height: (size.Height.max(1) as u32).min(desc.Height),
        };
        if size != self.size && size.Width > 0 && size.Height > 0 {
            // The window has another size, which the next ones are made in.
            self.size = size;
            let format = DirectXPixelFormat::B8G8R8A8UIntNormalized;
            self.pool.Recreate(&self.device, format, FRAMES, size)?;
        }
        Ok(Some(shot))
    }
}

impl Drop for Grab {
    fn drop(&mut self) {
        self.newest = None;
        _ = self.session.Close();
        _ = self.pool.Close();
    }
}

/// What each of `targets` shows now, with no side longer than `longest`, as far as it has a picture.
pub fn stills(targets: &[Target], longest: u32) -> Vec<Option<RgbaImage>> {
    let _free = Free::enter();
    let Some(made) = targets.first().map(|target| device(*target)) else {
        return Vec::new();
    };
    let still = |target: &Target| -> Result<Option<RgbaImage>> {
        /// Windows has the first picture at once, unless the app shows nothing.
        const WAIT: Duration = Duration::from_millis(500);
        let (device, context) = made.as_ref().map_err(Clone::clone)?;
        let mut grab = Grab::new(device, *target)?;
        let since = Instant::now();
        loop {
            if let Some(shot) = grab.shot()? {
                return read(device, context, &shot).map(Some);
            }
            if since.elapsed() > WAIT {
                return Ok(None);
            }
            thread::sleep(Duration::from_millis(5));
        }
    };
    let small = |image: RgbaImage| {
        let (width, height) = image.dimensions();
        let scale = (longest as f32 / width.max(height) as f32).min(1.);
        let side = |side: u32| ((side as f32 * scale) as u32).max(1);
        imageops::thumbnail(&image, side(width), side(height))
    };
    let still = |target| match still(target) {
        Ok(image) => image.map(small),
        Err(error) => {
            log::info!("no picture of {target:?}: {error}");
            None
        }
    };
    targets.iter().map(still).collect()
}

/// The pixels of `shot`.
fn read(device: &ID3D11Device, context: &ID3D11DeviceContext, shot: &Shot) -> Result<RgbaImage> {
    let mut desc = D3D11_TEXTURE2D_DESC::default();
    let mut pixels = Vec::with_capacity((shot.width * shot.height * 4) as usize);
    // SAFETY: the texture has as many lines as it says, and is only read while it is mapped.
    unsafe {
        shot.texture.GetDesc(&mut desc);
        desc.Usage = D3D11_USAGE_STAGING;
        desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
        desc.BindFlags = 0;
        desc.MiscFlags = 0;
        let mut copy = None;
        device.CreateTexture2D(&desc, None, Some(&mut copy))?;
        let copy = copy.ok_or(windows::core::Error::empty())?;
        context.CopyResource(&copy, &shot.texture);
        let mut seen = D3D11_MAPPED_SUBRESOURCE::default();
        context.Map(&copy, 0, D3D11_MAP_READ, 0, Some(&mut seen))?;
        for line in 0..shot.height as usize {
            let line = seen.pData.cast::<u8>().add(line * seen.RowPitch as usize);
            let line = slice::from_raw_parts(line, shot.width as usize * 4);
            let opaque = |pixel: &[u8; 4]| [pixel[2], pixel[1], pixel[0], 255];
            pixels.extend(line.as_chunks().0.iter().flat_map(opaque));
        }
        context.Unmap(&copy, 0);
    }
    RgbaImage::from_raw(shot.width, shot.height, pixels).ok_or(windows::core::Error::empty())
}
