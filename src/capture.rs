//! Finds a window and takes a picture of what is inside it. It only looks.

use std::path::Path;
use std::time::Duration;
use windows::core::{factory, Interface, Result, BOOL, PWSTR};
use windows::Graphics::Capture::*;
use windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
use windows::Graphics::DirectX::DirectXPixelFormat;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Dxgi::IDXGIDevice;
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::System::Threading::*;
use windows::Win32::System::WinRT::Direct3D11::*;
use windows::Win32::System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop;
use windows::Win32::UI::WindowsAndMessaging::*;

pub struct Picture {
    pub w: u32,
    pub h: u32,
    pub rgb: Vec<u8>,
}

impl Picture {
    pub fn save(&self, file: &Path) -> std::io::Result<()> {
        let mut e = png::Encoder::new(std::io::BufWriter::new(std::fs::File::create(file)?), self.w, self.h);
        e.set_color(png::ColorType::Rgb);
        e.set_compression(png::Compression::Fast);
        e.write_header()?.write_image_data(&self.rgb)?;
        Ok(())
    }

    /// Nothing but one flat colour: the picture did not work.
    pub fn blank(&self) -> bool {
        self.rgb.chunks_exact(3).all(|p| p == &self.rgb[..3])
    }
}

/// The program a window belongs to, for example "Warframe.x64.exe".
fn program(hwnd: HWND) -> String {
    unsafe {
        let mut pid = 0;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        let Ok(process) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return String::new() };
        let mut name = [0u16; 1024];
        let mut n = name.len() as u32;
        let ok = QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, PWSTR(name.as_mut_ptr()), &mut n).is_ok();
        let _ = CloseHandle(process);
        if !ok {
            return String::new();
        }
        String::from_utf16_lossy(&name[..n as usize]).rsplit('\\').next().unwrap_or_default().to_string()
    }
}

/// The biggest visible window whose program name starts with `name`.
pub fn find(name: &str) -> Option<HWND> {
    unsafe extern "system" fn each(hwnd: HWND, list: LPARAM) -> BOOL {
        if IsWindowVisible(hwnd).as_bool() && !IsIconic(hwnd).as_bool() {
            (*(list.0 as *mut Vec<HWND>)).push(hwnd);
        }
        true.into()
    }
    let mut all: Vec<HWND> = vec![];
    unsafe {
        let _ = EnumWindows(Some(each), LPARAM(&mut all as *mut _ as isize));
    }
    let name = name.to_lowercase();
    all.into_iter()
        .filter(|h| program(*h).to_lowercase().starts_with(&name))
        .filter_map(|h| inside(h).map(|r| (h, (r.right - r.left) * (r.bottom - r.top))))
        .filter(|(_, area)| *area > 10_000)
        .max_by_key(|(_, area)| *area)
        .map(|(h, _)| h)
}

/// Where the inside of the window (no title bar or border) is on screen.
pub fn inside(hwnd: HWND) -> Option<RECT> {
    unsafe {
        let mut r = RECT::default();
        GetClientRect(hwnd, &mut r).ok()?;
        let mut p = POINT::default();
        ClientToScreen(hwnd, &mut p).ok().ok()?;
        Some(RECT { left: p.x, top: p.y, right: p.x + r.right, bottom: p.y + r.bottom })
    }
}

/// Takes pictures of one window. Other windows on top of it do not show up.
pub struct Camera {
    hwnd: HWND,
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    pool: Direct3D11CaptureFramePool,
    session: GraphicsCaptureSession,
}

impl Camera {
    pub fn new(hwnd: HWND) -> Result<Camera> {
        unsafe {
            let (mut device, mut context) = (None, None);
            D3D11CreateDevice(None, D3D_DRIVER_TYPE_HARDWARE, HMODULE::default(), D3D11_CREATE_DEVICE_BGRA_SUPPORT, None, D3D11_SDK_VERSION, Some(&mut device), None, Some(&mut context))?;
            let (device, context): (ID3D11Device, ID3D11DeviceContext) = (device.unwrap(), context.unwrap());
            let winrt: IDirect3DDevice = CreateDirect3D11DeviceFromDXGIDevice(&device.cast::<IDXGIDevice>()?)?.cast()?;
            let item: GraphicsCaptureItem = factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()?.CreateForWindow(hwnd)?;
            let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(&winrt, DirectXPixelFormat::B8G8R8A8UIntNormalized, 2, item.Size()?)?;
            let session = pool.CreateCaptureSession(&item)?;
            let _ = session.SetIsCursorCaptureEnabled(false);
            // Without this Windows draws a yellow frame around the game.
            let _ = session.SetIsBorderRequired(false);
            session.StartCapture()?;
            Ok(Camera { hwnd, device, context, pool, session })
        }
    }

    /// The newest picture, waiting up to a second for the first one.
    pub fn shoot(&self) -> Result<Picture> {
        self.next(1000)?.ok_or_else(|| windows::core::Error::new(E_FAIL, "the window gave no picture"))
    }

    /// The newest picture, or None when the window drew nothing new in this many milliseconds.
    pub fn next(&self, wait: u32) -> Result<Option<Picture>> {
        // Frames that waited here since the last call are old, so give a new one a moment.
        let mut frame = None;
        while let Ok(f) = self.pool.TryGetNextFrame() {
            frame = Some(f);
        }
        for _ in 0..if frame.is_some() { 12 } else { wait / 10 } {
            if let Ok(f) = self.pool.TryGetNextFrame() {
                frame = Some(f);
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let Some(frame) = frame else { return Ok(None) };
        unsafe {
            let texture: ID3D11Texture2D = frame.Surface()?.cast::<IDirect3DDxgiInterfaceAccess>()?.GetInterface()?;
            let mut d = D3D11_TEXTURE2D_DESC::default();
            texture.GetDesc(&mut d);
            let (full_w, full_h) = (d.Width as i32, d.Height as i32);
            d.Usage = D3D11_USAGE_STAGING;
            d.BindFlags = 0;
            d.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
            d.MiscFlags = 0;
            let mut copy = None;
            self.device.CreateTexture2D(&d, None, Some(&mut copy))?;
            let copy = copy.unwrap();
            self.context.CopyResource(&copy, &texture);

            // The picture covers the whole window; keep only the inside.
            let mut outer = RECT::default();
            DwmGetWindowAttribute(self.hwnd, DWMWA_EXTENDED_FRAME_BOUNDS, &mut outer as *mut _ as _, size_of::<RECT>() as u32)?;
            let r = inside(self.hwnd).ok_or_else(|| windows::core::Error::new(E_FAIL, "the window is gone"))?;
            let (x0, y0) = ((r.left - outer.left).clamp(0, full_w), (r.top - outer.top).clamp(0, full_h));
            let (w, h) = ((r.right - r.left).min(full_w - x0), (r.bottom - r.top).min(full_h - y0));
            if w <= 0 || h <= 0 {
                return Err(windows::core::Error::new(E_FAIL, "the window has no inside"));
            }

            let mut m = D3D11_MAPPED_SUBRESOURCE::default();
            self.context.Map(&copy, 0, D3D11_MAP_READ, 0, Some(&mut m))?;
            let mut rgb = Vec::with_capacity((w * h * 3) as usize);
            for y in 0..h {
                let row = (m.pData as *const u8).add((y0 + y) as usize * m.RowPitch as usize + x0 as usize * 4);
                for p in std::slice::from_raw_parts(row, w as usize * 4).chunks_exact(4) {
                    rgb.extend_from_slice(&[p[2], p[1], p[0]]);
                }
            }
            self.context.Unmap(&copy, 0);
            Ok(Some(Picture { w: w as u32, h: h as u32, rgb }))
        }
    }
}

impl Drop for Camera {
    fn drop(&mut self) {
        let _ = self.session.Close();
        let _ = self.pool.Close();
    }
}

/// Closes a camera on a thread of its own. Closing can block for good when the watched window
/// has just gone away, and that must not stop the caller.
pub fn retire(camera: Camera) {
    struct Parcel(#[allow(dead_code)] Camera);
    // The capture objects are free-threaded, and nobody else uses them any more.
    unsafe impl Send for Parcel {}
    let parcel = Parcel(camera);
    std::thread::spawn(move || {
        let parcel = parcel;
        drop(parcel);
    });
}
