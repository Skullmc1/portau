//! A see-through window over the game. Clicks pass through it and it never takes the keyboard.

use windows::core::w;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::*;

/// A picture with see-through parts. Colours are already multiplied by their opacity.
pub struct Canvas {
    pub w: i32,
    pub h: i32,
    px: Vec<[f32; 4]>,
}

impl Canvas {
    pub fn new(w: i32, h: i32) -> Canvas {
        Canvas { w, h, px: vec![[0.0; 4]; (w * h) as usize] }
    }

    fn blend(&mut self, x: i32, y: i32, c: [f32; 3], a: f32) {
        if a <= 0.0 || x < 0 || y < 0 || x >= self.w || y >= self.h {
            return;
        }
        let p = &mut self.px[(y * self.w + x) as usize];
        for i in 0..3 {
            p[i] = c[i] * a + p[i] * (1.0 - a);
        }
        p[3] = a + p[3] * (1.0 - a);
    }

    /// A filled box with round corners.
    pub fn panel(&mut self, x: f32, y: f32, w: f32, h: f32, round: f32, c: [f32; 3], a: f32) {
        let (cx, cy, hw, hh) = (x + w / 2.0, y + h / 2.0, w / 2.0 - round, h / 2.0 - round);
        for py in y as i32 - 1..(y + h) as i32 + 2 {
            for px in x as i32 - 1..(x + w) as i32 + 2 {
                let (dx, dy) = ((px as f32 + 0.5 - cx).abs() - hw, (py as f32 + 0.5 - cy).abs() - hh);
                let d = dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0) - round;
                self.blend(px, py, c, a * (0.5 - d).clamp(0.0, 1.0));
            }
        }
    }

    /// A line through these points, with a soft halo of its own colour around it.
    pub fn line(&mut self, points: &[[f32; 2]], width: f32, glow: f32, c: [f32; 3], a: f32) {
        let pad = width / 2.0 + glow + 2.0;
        let side = |i: usize, f: fn(f32, f32) -> f32, from: f32| points.iter().map(|p| p[i]).fold(from, f);
        for y in (side(1, f32::min, f32::MAX) - pad) as i32..(side(1, f32::max, f32::MIN) + pad) as i32 {
            for x in (side(0, f32::min, f32::MAX) - pad) as i32..(side(0, f32::max, f32::MIN) + pad) as i32 {
                let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
                let mut d = f32::MAX;
                for s in points.windows(2) {
                    let (vx, vy) = (s[1][0] - s[0][0], s[1][1] - s[0][1]);
                    let k = (((px - s[0][0]) * vx + (py - s[0][1]) * vy) / (vx * vx + vy * vy).max(1e-6)).clamp(0.0, 1.0);
                    d = d.min((px - s[0][0] - k * vx).hypot(py - s[0][1] - k * vy));
                }
                let solid = (width / 2.0 + 0.5 - d).clamp(0.0, 1.0);
                let soft = if glow > 0.0 { 0.6 * (1.0 - (d - width / 2.0).max(0.0) / glow).clamp(0.0, 1.0).powi(2) } else { 0.0 };
                self.blend(x, y, c, a * solid.max(soft));
            }
        }
    }

    /// Writes one line of text and returns its width. `x` and `y` are its top left corner.
    pub fn text(&mut self, x: f32, y: f32, size: f32, bold: bool, c: [f32; 3], s: &str) -> f32 {
        let (w, h, ink) = letters(s, size, bold);
        for r in 0..h {
            for k in 0..w {
                self.blend(x as i32 + k, y as i32 + r, c, ink[(r * w + k) as usize]);
            }
        }
        w as f32
    }

    /// What it looks like on top of a picture, for checking without a screen.
    pub fn over(&self, p: &mut crate::capture::Picture) {
        for (o, c) in p.rgb.chunks_exact_mut(3).zip(&self.px) {
            for i in 0..3 {
                o[i] = (c[i] * 255.0 + o[i] as f32 * (1.0 - c[3])).min(255.0) as u8;
            }
        }
    }
}

/// How much ink each pixel of a line of text has.
fn letters(s: &str, size: f32, bold: bool) -> (i32, i32, Vec<f32>) {
    let text: Vec<u16> = s.encode_utf16().collect();
    if text.is_empty() {
        return (0, 0, vec![]);
    }
    unsafe {
        let dc = CreateCompatibleDC(None);
        let weight = if bold { 600 } else { 400 };
        let font = CreateFontW(-size.round() as i32, 0, 0, 0, weight, 0, 0, 0, DEFAULT_CHARSET, OUT_TT_PRECIS, CLIP_DEFAULT_PRECIS, ANTIALIASED_QUALITY, 0, w!("Bahnschrift"));
        let old_font = SelectObject(dc, font.into());
        let mut e = SIZE::default();
        let _ = GetTextExtentPoint32W(dc, &text, &mut e);
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: e.cx, biHeight: -e.cy, biPlanes: 1, biBitCount: 32, ..Default::default() },
            ..Default::default()
        };
        let mut bits = std::ptr::null_mut();
        let mut ink = vec![0.0; (e.cx * e.cy) as usize];
        if let Ok(bitmap) = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0) {
            let old = SelectObject(dc, bitmap.into());
            SetBkColor(dc, COLORREF(0));
            SetTextColor(dc, COLORREF(0xFFFFFF));
            let _ = TextOutW(dc, 0, 0, &text);
            let _ = GdiFlush();
            for (o, p) in ink.iter_mut().zip(std::slice::from_raw_parts(bits as *const u8, (e.cx * e.cy * 4) as usize).chunks_exact(4)) {
                *o = p[1] as f32 / 255.0;
            }
            SelectObject(dc, old);
            let _ = DeleteObject(bitmap.into());
        }
        SelectObject(dc, old_font);
        let _ = DeleteObject(font.into());
        let _ = DeleteDC(dc);
        (e.cx, e.cy, ink)
    }
}

/// How wide a line of text comes out.
pub fn width(s: &str, size: f32, bold: bool) -> f32 {
    letters(s, size, bold).0 as f32
}

pub struct Overlay {
    pub hwnd: HWND,
}

impl Overlay {
    pub fn new() -> windows::core::Result<Overlay> {
        unsafe extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
            DefWindowProcW(h, m, w, l)
        }
        unsafe {
            let instance: HINSTANCE = GetModuleHandleW(None)?.into();
            let class = WNDCLASSW { lpfnWndProc: Some(proc), hInstance: instance, lpszClassName: w!("PortauOverlay"), ..Default::default() };
            RegisterClassW(&class);
            let hwnd = CreateWindowExW(WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW, w!("PortauOverlay"), w!("Portau overlay"), WS_POPUP, 0, 0, 1, 1, None, None, Some(instance), None)?;
            Ok(Overlay { hwnd })
        }
    }

    /// Shows the canvas with its top left corner at this place on screen.
    pub fn show(&self, x: i32, y: i32, canvas: &Canvas) -> windows::core::Result<()> {
        unsafe {
            let screen = GetDC(None);
            let dc = CreateCompatibleDC(Some(screen));
            let info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: canvas.w, biHeight: -canvas.h, biPlanes: 1, biBitCount: 32, ..Default::default() },
                ..Default::default()
            };
            let mut bits = std::ptr::null_mut();
            let made = CreateDIBSection(Some(screen), &info, DIB_RGB_COLORS, &mut bits, None, 0);
            let result = made.and_then(|bitmap| {
                let out = std::slice::from_raw_parts_mut(bits as *mut u8, canvas.px.len() * 4);
                for (o, p) in out.chunks_exact_mut(4).zip(&canvas.px) {
                    let b = |v: f32| (v * 255.0 + 0.5) as u8;
                    o.copy_from_slice(&[b(p[2]), b(p[1]), b(p[0]), b(p[3])]);
                }
                let old = SelectObject(dc, bitmap.into());
                let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA as u8, ..Default::default() };
                let done = UpdateLayeredWindow(self.hwnd, Some(screen), Some(&POINT { x, y }), Some(&SIZE { cx: canvas.w, cy: canvas.h }), Some(dc), Some(&POINT::default()), COLORREF(0), Some(&blend), ULW_ALPHA);
                SelectObject(dc, old);
                let _ = DeleteObject(bitmap.into());
                done
            });
            let _ = DeleteDC(dc);
            ReleaseDC(None, screen);
            let _ = SetWindowPos(self.hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW);
            result
        }
    }

    pub fn hide(&self) {
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_HIDE);
        }
    }
}
