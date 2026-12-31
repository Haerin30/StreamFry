use crate::config::{AspectMode, CaptureMode, OverlayCorner, OverlaySize};
use crate::hardware::DisplayInfo;
use std::fs::File;
use std::io::BufReader;
use std::mem::size_of;
use std::path::Path;
use windows::Win32::Foundation::{COLORREF, HWND, RECT};
use windows::Win32::Graphics::Gdi::{
    BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, CreateDIBSection, CreatePen,
    CreateSolidBrush, DeleteDC, DeleteObject, DrawTextW, FillRect, GetDC, ReleaseDC, RoundRect,
    SelectObject, SetBkMode, SetStretchBltMode, SetTextColor, StretchBlt, BITMAPINFO,
    BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, DT_CENTER, DT_END_ELLIPSIS, DT_SINGLELINE,
    DT_VCENTER, HALFTONE, HDC, HFONT, HGDIOBJ, PS_SOLID, SRCCOPY, TRANSPARENT,
};
use windows::Win32::Storage::Xps::{PrintWindow, PRINT_WINDOW_FLAGS};
use windows::Win32::UI::WindowsAndMessaging::{GetWindowRect, IsIconic, IsWindow};

pub const PREVIEW_W: i32 = 480;
pub const PREVIEW_H: i32 = 270;

struct CachedPng {
    path: String,
    width: u32,
    height: u32,
    rgba: Vec<u8>,
}

pub struct PreviewSurface {
    mem_dc: HDC,
    dib_bmp: windows::Win32::Graphics::Gdi::HBITMAP,
    old_bmp: HGDIOBJ,
    pixels: *mut u8,
    cached_png: Option<CachedPng>,
}

pub struct PreviewParams<'a> {
    pub capture_mode: CaptureMode,
    pub display: &'a DisplayInfo,
    pub window_hwnd: Option<isize>,
    pub aspect_mode: AspectMode,
    pub webcam_enabled: bool,
    pub webcam_name: Option<&'a str>,
    pub webcam_corner: OverlayCorner,
    pub webcam_size: OverlaySize,
    pub image_enabled: bool,
    pub image_path: Option<&'a str>,
    pub image_corner: OverlayCorner,
    pub image_size: OverlaySize,
}

impl PreviewSurface {
    pub fn new() -> Option<Self> {
        unsafe {
            let screen_dc = GetDC(HWND::default());
            let mem_dc = CreateCompatibleDC(screen_dc);
            let _ = ReleaseDC(HWND::default(), screen_dc);
            if mem_dc.0.is_null() {
                return None;
            }

            let mut bmi = BITMAPINFO::default();
            bmi.bmiHeader = BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: PREVIEW_W,
                biHeight: -PREVIEW_H, // top-down DIB
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            };

            let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
            let Ok(dib_bmp) =
                CreateDIBSection(mem_dc, &bmi, DIB_RGB_COLORS, &mut bits, None, 0)
            else {
                let _ = DeleteDC(mem_dc);
                return None;
            };
            if bits.is_null() {
                let _ = DeleteObject(HGDIOBJ(dib_bmp.0));
                let _ = DeleteDC(mem_dc);
                return None;
            }

            let old_bmp = SelectObject(mem_dc, HGDIOBJ(dib_bmp.0));
            let _ = SetStretchBltMode(mem_dc, HALFTONE);

            Some(Self {
                mem_dc,
                dib_bmp,
                old_bmp,
                pixels: bits as *mut u8,
                cached_png: None,
            })
        }
    }

    pub fn update_frame(&mut self, params: &PreviewParams<'_>, label_font: HFONT) {
        unsafe {
            // Clear to dark slate black
            let clear_brush = CreateSolidBrush(COLORREF(0x0012_0E0B));
            let full = RECT {
                left: 0,
                top: 0,
                right: PREVIEW_W,
                bottom: PREVIEW_H,
            };
            FillRect(self.mem_dc, &full, clear_brush);
            let _ = DeleteObject(HGDIOBJ(clear_brush.0));

            let (captured, empty_hint) = match params.capture_mode {
                CaptureMode::Display => (
                    self.capture_display(params.display, params.aspect_mode),
                    "Display capture unavailable",
                ),
                CaptureMode::Window => {
                    let minimized = params
                        .window_hwnd
                        .map(|h| IsIconic(HWND(h as *mut _)).as_bool())
                        .unwrap_or(false);
                    if minimized {
                        (false, "Selected window is minimized — restore it to preview")
                    } else {
                        (
                            self.capture_window(params.window_hwnd),
                            "Select an open window from the Target dropdown",
                        )
                    }
                }
            };

            if !captured {
                SetBkMode(self.mem_dc, TRANSPARENT);
                SetTextColor(self.mem_dc, COLORREF(0x00B8_A394));
                let _ = SelectObject(self.mem_dc, HGDIOBJ(label_font.0));
                let mut rc = full;
                let mut msg = to_wide(empty_hint);
                DrawTextW(
                    self.mem_dc,
                    &mut msg,
                    &mut rc,
                    DT_CENTER | DT_VCENTER | DT_SINGLELINE,
                );
            }

            // Composite Webcam PiP framing guide (keeps webcam unlocked for FFmpeg!)
            if params.webcam_enabled {
                self.draw_webcam_pip_guide(
                    params.webcam_name,
                    params.webcam_corner,
                    params.webcam_size,
                    label_font,
                );
            }

            // Composite PNG Logo / Border overlay with true alpha blending
            if params.image_enabled {
                if let Some(path) = params.image_path {
                    if !path.trim().is_empty() {
                        self.ensure_png_loaded(path);
                        self.blend_cached_png(params.image_corner, params.image_size);
                    }
                }
            }
        }
    }

    pub fn bgra_pixels(&self) -> &[u8] {
        unsafe {
            std::slice::from_raw_parts(self.pixels, (PREVIEW_W * PREVIEW_H * 4) as usize)
        }
    }

    #[allow(dead_code)]
    pub fn blit_to(&self, dst_hdc: HDC, dst_rc: RECT) {
        unsafe {
            let w = (dst_rc.right - dst_rc.left).max(1);
            let h = (dst_rc.bottom - dst_rc.top).max(1);
            let _ = SetStretchBltMode(dst_hdc, HALFTONE);
            let _ = StretchBlt(
                dst_hdc,
                dst_rc.left,
                dst_rc.top,
                w,
                h,
                self.mem_dc,
                0,
                0,
                PREVIEW_W,
                PREVIEW_H,
                SRCCOPY,
            );
        }
    }

    unsafe fn capture_display(&self, disp: &DisplayInfo, aspect: AspectMode) -> bool {
        let screen_dc = GetDC(HWND::default());
        if screen_dc.0.is_null() {
            return false;
        }

        let (src_x, src_y, src_w, src_h) = compute_display_crop(disp, aspect);
        let _ = SetStretchBltMode(self.mem_dc, HALFTONE);
        let ok = StretchBlt(
            self.mem_dc,
            0,
            0,
            PREVIEW_W,
            PREVIEW_H,
            screen_dc,
            src_x,
            src_y,
            src_w,
            src_h,
            SRCCOPY,
        )
        .as_bool();

        let _ = ReleaseDC(HWND::default(), screen_dc);
        ok
    }

    unsafe fn capture_window(&self, window_hwnd: Option<isize>) -> bool {
        let Some(raw) = window_hwnd else {
            return false;
        };
        let target = HWND(raw as *mut _);
        if !IsWindow(target).as_bool() {
            return false;
        }
        let mut rc = RECT::default();
        if GetWindowRect(target, &mut rc).is_err() {
            return false;
        }
        let win_w = (rc.right - rc.left).max(1);
        let win_h = (rc.bottom - rc.top).max(1);
        if win_w < 16 || win_h < 16 {
            return false;
        }

        let screen_dc = GetDC(HWND::default());
        let tmp_dc = CreateCompatibleDC(screen_dc);
        let tmp_bmp = CreateCompatibleBitmap(screen_dc, win_w, win_h);
        let old = SelectObject(tmp_dc, HGDIOBJ(tmp_bmp.0));

        // PW_RENDERFULLCONTENT = 2 captures DWM / DX windows accurately
        let printed = PrintWindow(target, tmp_dc, PRINT_WINDOW_FLAGS(2)).as_bool();
        if !printed {
            let _ = BitBlt(tmp_dc, 0, 0, win_w, win_h, screen_dc, rc.left, rc.top, SRCCOPY);
        }

        // Aspect-preserving letterbox fit into 16:9 PREVIEW_W x PREVIEW_H
        let scale_x = PREVIEW_W as f32 / win_w as f32;
        let scale_y = PREVIEW_H as f32 / win_h as f32;
        let scale = scale_x.min(scale_y);
        let dst_w = ((win_w as f32 * scale) as i32).max(1);
        let dst_h = ((win_h as f32 * scale) as i32).max(1);
        let dst_x = (PREVIEW_W - dst_w) / 2;
        let dst_y = (PREVIEW_H - dst_h) / 2;

        let _ = SetStretchBltMode(self.mem_dc, HALFTONE);
        let ok = StretchBlt(
            self.mem_dc,
            dst_x,
            dst_y,
            dst_w,
            dst_h,
            tmp_dc,
            0,
            0,
            win_w,
            win_h,
            SRCCOPY,
        )
        .as_bool();

        let _ = SelectObject(tmp_dc, old);
        let _ = DeleteObject(HGDIOBJ(tmp_bmp.0));
        let _ = DeleteDC(tmp_dc);
        let _ = ReleaseDC(HWND::default(), screen_dc);
        ok
    }

    unsafe fn draw_webcam_pip_guide(
        &self,
        cam_name: Option<&str>,
        corner: OverlayCorner,
        size: OverlaySize,
        font: HFONT,
    ) {
        let pip_w = ((PREVIEW_W as f32 * size.width_fraction()) as i32).max(60);
        let pip_h = (pip_w * 9 / 16).max(36);
        let margin = 10;
        let (x, y) = match corner {
            OverlayCorner::TopLeft => (margin, margin),
            OverlayCorner::TopRight => (PREVIEW_W - pip_w - margin, margin),
            OverlayCorner::BottomLeft => (margin, PREVIEW_H - pip_h - margin),
            OverlayCorner::BottomRight | OverlayCorner::FullFrame => {
                (PREVIEW_W - pip_w - margin, PREVIEW_H - pip_h - margin)
            }
        };

        let fill = CreateSolidBrush(COLORREF(0x002B_211C));
        let pen = CreatePen(PS_SOLID, 2, COLORREF(0x00F6_823B)); // Accent blue frame
        let old_b = SelectObject(self.mem_dc, HGDIOBJ(fill.0));
        let old_p = SelectObject(self.mem_dc, HGDIOBJ(pen.0));
        let _ = RoundRect(self.mem_dc, x, y, x + pip_w, y + pip_h, 6, 6);
        let _ = SelectObject(self.mem_dc, old_b);
        let _ = SelectObject(self.mem_dc, old_p);
        let _ = DeleteObject(HGDIOBJ(fill.0));
        let _ = DeleteObject(HGDIOBJ(pen.0));

        SetBkMode(self.mem_dc, TRANSPARENT);
        SetTextColor(self.mem_dc, COLORREF(0x00F9_F5F1));
        let _ = SelectObject(self.mem_dc, HGDIOBJ(font.0));
        let mut rc = RECT {
            left: x + 4,
            top: y + 2,
            right: x + pip_w - 4,
            bottom: y + pip_h - 2,
        };
        let txt = match cam_name {
            Some(name) if !name.is_empty() => format!("CAM: {name}"),
            _ => "WEBCAM PiP".to_string(),
        };
        let mut wide = to_wide(&txt);
        DrawTextW(
            self.mem_dc,
            &mut wide,
            &mut rc,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
        );
    }

    fn ensure_png_loaded(&mut self, path: &str) {
        if let Some(ref c) = self.cached_png {
            if c.path == path {
                return;
            }
        }
        self.cached_png = decode_png_rgba(path);
    }

    unsafe fn blend_cached_png(&self, corner: OverlayCorner, size: OverlaySize) {
        let Some(ref img) = self.cached_png else {
            return;
        };
        if img.width == 0 || img.height == 0 {
            return;
        }

        let (dst_x, dst_y, dst_w, dst_h) = if corner == OverlayCorner::FullFrame {
            (0i32, 0i32, PREVIEW_W, PREVIEW_H)
        } else {
            let target_w = ((PREVIEW_W as f32 * size.width_fraction()) as i32).max(24);
            let target_h =
                ((target_w as f32 * (img.height as f32 / img.width as f32)) as i32).clamp(16, PREVIEW_H - 16);
            let margin = 10;
            let (x, y) = match corner {
                OverlayCorner::TopLeft => (margin, margin),
                OverlayCorner::TopRight => (PREVIEW_W - target_w - margin, margin),
                OverlayCorner::BottomLeft => (margin, PREVIEW_H - target_h - margin),
                OverlayCorner::BottomRight => (PREVIEW_W - target_w - margin, PREVIEW_H - target_h - margin),
                OverlayCorner::FullFrame => (0, 0),
            };
            (x, y, target_w, target_h)
        };

        let dst_buf = std::slice::from_raw_parts_mut(
            self.pixels,
            (PREVIEW_W * PREVIEW_H * 4) as usize,
        );

        for py in 0..dst_h {
            let out_y = dst_y + py;
            if out_y < 0 || out_y >= PREVIEW_H {
                continue;
            }
            let src_y = ((py as u64 * img.height as u64) / dst_h as u64).min(img.height as u64 - 1) as usize;
            for px in 0..dst_w {
                let out_x = dst_x + px;
                if out_x < 0 || out_x >= PREVIEW_W {
                    continue;
                }
                let src_x = ((px as u64 * img.width as u64) / dst_w as u64).min(img.width as u64 - 1) as usize;
                let si = (src_y * img.width as usize + src_x) * 4;
                let sr = img.rgba[si] as u32;
                let sg = img.rgba[si + 1] as u32;
                let sb = img.rgba[si + 2] as u32;
                let sa = img.rgba[si + 3] as u32;
                if sa == 0 {
                    continue;
                }

                let di = ((out_y * PREVIEW_W + out_x) * 4) as usize;
                // DIB is BGRA
                let inv = 255 - sa;
                dst_buf[di] = ((sb * sa + dst_buf[di] as u32 * inv) / 255) as u8;
                dst_buf[di + 1] = ((sg * sa + dst_buf[di + 1] as u32 * inv) / 255) as u8;
                dst_buf[di + 2] = ((sr * sa + dst_buf[di + 2] as u32 * inv) / 255) as u8;
                dst_buf[di + 3] = 255;
            }
        }
    }
}

impl Drop for PreviewSurface {
    fn drop(&mut self) {
        unsafe {
            let _ = SelectObject(self.mem_dc, self.old_bmp);
            let _ = DeleteObject(HGDIOBJ(self.dib_bmp.0));
            let _ = DeleteDC(self.mem_dc);
        }
    }
}

fn compute_display_crop(disp: &DisplayInfo, aspect: AspectMode) -> (i32, i32, i32, i32) {
    let w = disp.width as i32;
    let h = disp.height as i32;
    if aspect == AspectMode::FullScreenScale {
        return (disp.left, disp.top, w, h);
    }
    let lhs = disp.width * 9;
    let rhs = disp.height * 16;
    if lhs > rhs {
        let crop_w = ((disp.height * 16 / 9) & !1).min(disp.width) as i32;
        let ox = (w - crop_w) / 2;
        (disp.left + ox, disp.top, crop_w, h)
    } else if lhs < rhs {
        let crop_h = ((disp.width * 9 / 16) & !1).min(disp.height) as i32;
        let oy = (h - crop_h) / 2;
        (disp.left, disp.top + oy, w, crop_h)
    } else {
        (disp.left, disp.top, w, h)
    }
}

fn decode_png_rgba(path: &str) -> Option<CachedPng> {
    let file = File::open(Path::new(path)).ok()?;
    let mut decoder = png::Decoder::new(BufReader::new(file));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().ok()?;
    let mut buf = vec![0u8; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buf).ok()?;
    let raw = &buf[..info.buffer_size()];

    let px_count = (info.width * info.height) as usize;
    let mut rgba = Vec::with_capacity(px_count * 4);
    match info.color_type {
        png::ColorType::Rgba => rgba.extend_from_slice(raw),
        png::ColorType::Rgb => {
            for chunk in raw.chunks_exact(3) {
                rgba.extend_from_slice(&[chunk[0], chunk[1], chunk[2], 255]);
            }
        }
        png::ColorType::GrayscaleAlpha => {
            for chunk in raw.chunks_exact(2) {
                rgba.extend_from_slice(&[chunk[0], chunk[0], chunk[0], chunk[1]]);
            }
        }
        png::ColorType::Grayscale => {
            for &g in raw {
                rgba.extend_from_slice(&[g, g, g, 255]);
            }
        }
        png::ColorType::Indexed => return None,
    }

    Some(CachedPng {
        path: path.to_string(),
        width: info.width,
        height: info.height,
        rgba,
    })
}

fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}
