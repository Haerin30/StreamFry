use crate::preview::{PREVIEW_H, PREVIEW_W};
use windows::core::w;
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_IGNORE, D2D1_COLOR_F, D2D1_PIXEL_FORMAT, D2D_POINT_2F, D2D_RECT_F, D2D_SIZE_U,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1Bitmap, ID2D1Factory, ID2D1HwndRenderTarget, ID2D1SolidColorBrush,
    D2D1_ANTIALIAS_MODE, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, D2D1_BITMAP_PROPERTIES,
    D2D1_ELLIPSE, D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_HWND_RENDER_TARGET_PROPERTIES,
    D2D1_PRESENT_OPTIONS_NONE, D2D1_RENDER_TARGET_PROPERTIES, D2D1_ROUNDED_RECT,
    D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE,
};
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat, DWRITE_FACTORY_TYPE_SHARED,
    DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT,
    DWRITE_FONT_WEIGHT_BOLD, DWRITE_FONT_WEIGHT_MEDIUM, DWRITE_FONT_WEIGHT_NORMAL,
    DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT,
    DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_ALIGNMENT_TRAILING,
    DWRITE_TRIMMING, DWRITE_TRIMMING_GRANULARITY_CHARACTER, DWRITE_WORD_WRAPPING_NO_WRAP,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;

// Obsidian Shadcn / Linear Dark Theme Tokens
pub const C_BG: D2D1_COLOR_F = rgb(0x09, 0x09, 0x0B); // #09090B main canvas
pub const C_SIDEBAR: D2D1_COLOR_F = rgb(0x0C, 0x0C, 0x0F); // #0C0C0F left rail
pub const C_CARD: D2D1_COLOR_F = rgb(0x12, 0x12, 0x16); // #121216 elevated card
pub const C_CARD_INNER: D2D1_COLOR_F = rgb(0x0D, 0x0D, 0x10); // #0D0D10 inset well
pub const C_ELEVATED: D2D1_COLOR_F = rgb(0x1B, 0x1B, 0x21); // #1B1B21 active pill / hover
pub const C_HOVER: D2D1_COLOR_F = rgb(0x16, 0x16, 0x1C); // #16161C subtle hover
pub const C_BORDER: D2D1_COLOR_F = rgb(0x21, 0x21, 0x28); // #212128 razor-thin card border
pub const C_BORDER_STRONG: D2D1_COLOR_F = rgb(0x32, 0x32, 0x3D); // #32323D focus/active border
pub const C_TEXT: D2D1_COLOR_F = rgb(0xFA, 0xFA, 0xFA); // #FAFAFA crisp white
pub const C_TEXT_SEC: D2D1_COLOR_F = rgb(0xA1, 0xA1, 0xAA); // #A1A1AA secondary gray
pub const C_TEXT_MUTED: D2D1_COLOR_F = rgb(0x6E, 0x6E, 0x78); // #6E6E78 muted caption
pub const C_WHITE_BTN: D2D1_COLOR_F = rgb(0xFA, 0xFA, 0xFA); // #FAFAFA primary CTA pill
pub const C_WHITE_BTN_FG: D2D1_COLOR_F = rgb(0x09, 0x09, 0x0B); // #09090B dark CTA label
pub const C_GREEN: D2D1_COLOR_F = rgb(0x22, 0xC5, 0x5E); // #22C55E emerald positive
pub const C_GREEN_BG: D2D1_COLOR_F = rgb(0x0F, 0x26, 0x18); // #0F2618 subtle emerald pill
pub const C_RED: D2D1_COLOR_F = rgb(0xEF, 0x44, 0x44); // #EF4444 live/record red
pub const C_RED_BG: D2D1_COLOR_F = rgb(0x2B, 0x13, 0x16); // #2B1316 subtle red pill
pub const C_AMBER: D2D1_COLOR_F = rgb(0xF5, 0x9E, 0x0B); // #F59E0B amber warning
pub const C_AMBER_BG: D2D1_COLOR_F = rgb(0x2A, 0x1F, 0x0D); // #2A1F0D subtle amber pill
pub const C_TRACK: D2D1_COLOR_F = rgb(0x27, 0x27, 0x30); // #272730 slider/toggle off track
pub const C_METER_G_DIM: D2D1_COLOR_F = rgb(0x16, 0x2A, 0x1E);
pub const C_METER_Y_DIM: D2D1_COLOR_F = rgb(0x2C, 0x24, 0x12);
pub const C_METER_R_DIM: D2D1_COLOR_F = rgb(0x2D, 0x16, 0x18);

pub const fn rgb(r: u8, g: u8, b: u8) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: r as f32 / 255.0,
        g: g as f32 / 255.0,
        b: b as f32 / 255.0,
        a: 1.0,
    }
}

pub const fn rect_f(l: f32, t: f32, r: f32, b: f32) -> D2D_RECT_F {
    D2D_RECT_F {
        left: l,
        top: t,
        right: r,
        bottom: b,
    }
}

pub struct D2dRenderer {
    _d2d_factory: ID2D1Factory,
    _dwrite: IDWriteFactory,
    pub rt: ID2D1HwndRenderTarget,
    brush: ID2D1SolidColorBrush,
    pub preview_bmp: ID2D1Bitmap,
    pub fmt_page_title: IDWriteTextFormat,
    pub fmt_kpi: IDWriteTextFormat,
    pub fmt_card_title: IDWriteTextFormat,
    pub fmt_body: IDWriteTextFormat,
    pub fmt_body_med: IDWriteTextFormat,
    pub fmt_body_bold: IDWriteTextFormat,
    pub fmt_small: IDWriteTextFormat,
    pub fmt_small_med: IDWriteTextFormat,
    pub fmt_micro: IDWriteTextFormat,
}

impl D2dRenderer {
    pub fn new(hwnd: HWND, pixel_w: u32, pixel_h: u32, dpi: u32) -> Result<Self, String> {
        unsafe {
            let d2d_factory: ID2D1Factory =
                D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)
                    .map_err(|e| format!("D2D1CreateFactory failed: {e}"))?;
            let dwrite: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)
                .map_err(|e| format!("DWriteCreateFactory failed: {e}"))?;

            let rt_props = D2D1_RENDER_TARGET_PROPERTIES::default();
            let hwnd_props = D2D1_HWND_RENDER_TARGET_PROPERTIES {
                hwnd,
                pixelSize: D2D_SIZE_U {
                    width: pixel_w.max(1),
                    height: pixel_h.max(1),
                },
                presentOptions: D2D1_PRESENT_OPTIONS_NONE,
            };
            let rt = d2d_factory
                .CreateHwndRenderTarget(&rt_props, &hwnd_props)
                .map_err(|e| format!("CreateHwndRenderTarget failed: {e}"))?;

            let dpi_f = dpi.max(96) as f32;
            rt.SetDpi(dpi_f, dpi_f);
            rt.SetAntialiasMode(D2D1_ANTIALIAS_MODE(0));
            rt.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);

            let brush = rt
                .CreateSolidColorBrush(&C_TEXT, None)
                .map_err(|e| format!("CreateSolidColorBrush failed: {e}"))?;

            let bmp_props = D2D1_BITMAP_PROPERTIES {
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_IGNORE,
                },
                dpiX: 96.0,
                dpiY: 96.0,
            };
            let preview_bmp = rt
                .CreateBitmap(
                    D2D_SIZE_U {
                        width: PREVIEW_W as u32,
                        height: PREVIEW_H as u32,
                    },
                    None,
                    0,
                    &bmp_props,
                )
                .map_err(|e| format!("CreateBitmap failed: {e}"))?;

            let fmt_page_title = make_fmt(&dwrite, 20.0, DWRITE_FONT_WEIGHT_SEMI_BOLD)?;
            let fmt_kpi = make_fmt(&dwrite, 24.0, DWRITE_FONT_WEIGHT_BOLD)?;
            let fmt_card_title = make_fmt(&dwrite, 14.0, DWRITE_FONT_WEIGHT_SEMI_BOLD)?;
            let fmt_body = make_fmt(&dwrite, 13.0, DWRITE_FONT_WEIGHT_NORMAL)?;
            let fmt_body_med = make_fmt(&dwrite, 13.0, DWRITE_FONT_WEIGHT_MEDIUM)?;
            let fmt_body_bold = make_fmt(&dwrite, 13.0, DWRITE_FONT_WEIGHT_BOLD)?;
            let fmt_small = make_fmt(&dwrite, 12.0, DWRITE_FONT_WEIGHT_NORMAL)?;
            let fmt_small_med = make_fmt(&dwrite, 12.0, DWRITE_FONT_WEIGHT_MEDIUM)?;
            let fmt_micro = make_fmt(&dwrite, 11.0, DWRITE_FONT_WEIGHT_MEDIUM)?;

            Ok(Self {
                _d2d_factory: d2d_factory,
                _dwrite: dwrite,
                rt,
                brush,
                preview_bmp,
                fmt_page_title,
                fmt_kpi,
                fmt_card_title,
                fmt_body,
                fmt_body_med,
                fmt_body_bold,
                fmt_small,
                fmt_small_med,
                fmt_micro,
            })
        }
    }

    pub fn resize(&self, pixel_w: u32, pixel_h: u32) {
        unsafe {
            let _ = self.rt.Resize(&D2D_SIZE_U {
                width: pixel_w.max(1),
                height: pixel_h.max(1),
            });
        }
    }

    pub fn upload_preview(&self, bgra: &[u8]) {
        unsafe {
            let _ = self.preview_bmp.CopyFromMemory(
                None,
                bgra.as_ptr() as *const _,
                (PREVIEW_W * 4) as u32,
            );
        }
    }

    pub fn draw_preview(&self, dst: D2D_RECT_F) {
        unsafe {
            self.rt.DrawBitmap(
                &self.preview_bmp,
                Some(&dst),
                1.0,
                D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                None,
            );
        }
    }

    pub fn set_color(&self, col: D2D1_COLOR_F) {
        unsafe {
            self.brush.SetColor(&col);
        }
    }

    pub fn fill_rect(&self, rc: D2D_RECT_F, col: D2D1_COLOR_F) {
        self.set_color(col);
        unsafe {
            self.rt.FillRectangle(&rc, &self.brush);
        }
    }

    pub fn fill_rounded(&self, rc: D2D_RECT_F, r: f32, col: D2D1_COLOR_F) {
        self.set_color(col);
        let rr = D2D1_ROUNDED_RECT {
            rect: rc,
            radiusX: r,
            radiusY: r,
        };
        unsafe {
            self.rt.FillRoundedRectangle(&rr, &self.brush);
        }
    }

    pub fn stroke_rounded(&self, rc: D2D_RECT_F, r: f32, col: D2D1_COLOR_F, width: f32) {
        self.set_color(col);
        let rr = D2D1_ROUNDED_RECT {
            rect: rc,
            radiusX: r,
            radiusY: r,
        };
        unsafe {
            self.rt.DrawRoundedRectangle(&rr, &self.brush, width, None);
        }
    }

    pub fn card(&self, rc: D2D_RECT_F, radius: f32, fill: D2D1_COLOR_F, border: D2D1_COLOR_F) {
        self.fill_rounded(rc, radius, fill);
        self.stroke_rounded(rc, radius, border, 1.0);
    }

    pub fn fill_circle(&self, cx: f32, cy: f32, r: f32, col: D2D1_COLOR_F) {
        self.set_color(col);
        let ell = D2D1_ELLIPSE {
            point: D2D_POINT_2F { x: cx, y: cy },
            radiusX: r,
            radiusY: r,
        };
        unsafe {
            self.rt.FillEllipse(&ell, &self.brush);
        }
    }

    pub fn stroke_circle(&self, cx: f32, cy: f32, r: f32, col: D2D1_COLOR_F, width: f32) {
        self.set_color(col);
        let ell = D2D1_ELLIPSE {
            point: D2D_POINT_2F { x: cx, y: cy },
            radiusX: r,
            radiusY: r,
        };
        unsafe {
            self.rt.DrawEllipse(&ell, &self.brush, width, None);
        }
    }

    pub fn line(&self, x0: f32, y0: f32, x1: f32, y1: f32, col: D2D1_COLOR_F, width: f32) {
        self.set_color(col);
        unsafe {
            self.rt.DrawLine(
                D2D_POINT_2F { x: x0, y: y0 },
                D2D_POINT_2F { x: x1, y: y1 },
                &self.brush,
                width,
                None,
            );
        }
    }

    pub fn text(
        &self,
        s: &str,
        rc: D2D_RECT_F,
        fmt: &IDWriteTextFormat,
        col: D2D1_COLOR_F,
        align: DWRITE_TEXT_ALIGNMENT,
    ) {
        let wide: Vec<u16> = s.encode_utf16().collect();
        self.set_color(col);
        unsafe {
            let _ = fmt.SetTextAlignment(align);
            self.rt.DrawText(
                &wide,
                fmt,
                &rc,
                &self.brush,
                windows::Win32::Graphics::Direct2D::D2D1_DRAW_TEXT_OPTIONS_CLIP,
                windows::Win32::Graphics::DirectWrite::DWRITE_MEASURING_MODE_NATURAL,
            );
        }
    }

    pub fn text_left(&self, s: &str, rc: D2D_RECT_F, fmt: &IDWriteTextFormat, col: D2D1_COLOR_F) {
        self.text(s, rc, fmt, col, DWRITE_TEXT_ALIGNMENT_LEADING);
    }

    pub fn text_center(&self, s: &str, rc: D2D_RECT_F, fmt: &IDWriteTextFormat, col: D2D1_COLOR_F) {
        self.text(s, rc, fmt, col, DWRITE_TEXT_ALIGNMENT_CENTER);
    }

    pub fn text_right(&self, s: &str, rc: D2D_RECT_F, fmt: &IDWriteTextFormat, col: D2D1_COLOR_F) {
        self.text(s, rc, fmt, col, DWRITE_TEXT_ALIGNMENT_TRAILING);
    }

    pub fn badge_pill(
        &self,
        rc: D2D_RECT_F,
        label: &str,
        bg: D2D1_COLOR_F,
        fg: D2D1_COLOR_F,
        dot: Option<D2D1_COLOR_F>,
    ) {
        let r = (rc.bottom - rc.top) * 0.5;
        self.fill_rounded(rc, r, bg);
        if let Some(dc) = dot {
            let cy = (rc.top + rc.bottom) * 0.5;
            self.fill_circle(rc.left + 11.0, cy, 3.5, dc);
            self.text_left(
                label,
                rect_f(rc.left + 20.0, rc.top, rc.right - 8.0, rc.bottom),
                &self.fmt_micro,
                fg,
            );
        } else {
            self.text_center(label, rc, &self.fmt_micro, fg);
        }
    }

    pub fn toggle_switch(&self, rc: D2D_RECT_F, on: bool) {
        let h = rc.bottom - rc.top;
        let r = h * 0.5;
        let bg = if on { C_GREEN } else { C_TRACK };
        self.fill_rounded(rc, r, bg);
        let knob_r = r - 3.0;
        let cx = if on {
            rc.right - r
        } else {
            rc.left + r
        };
        let cy = (rc.top + rc.bottom) * 0.5;
        self.fill_circle(cx, cy, knob_r, C_TEXT);
    }

    pub fn meter_bar(&self, rc: D2D_RECT_F, level: f32, active: bool) {
        let w = (rc.right - rc.left).max(1.0);
        let g_end = rc.left + w * 0.66;
        let y_end = rc.left + w * 0.86;
        let r = (rc.bottom - rc.top) * 0.5;

        self.fill_rounded(rc, r, C_METER_G_DIM);
        self.fill_rect(rect_f(g_end + 1.0, rc.top, y_end, rc.bottom), C_METER_Y_DIM);
        self.fill_rect(rect_f(y_end + 1.0, rc.top, rc.right, rc.bottom), C_METER_R_DIM);

        let lvl = if active { level.clamp(0.0, 1.0) } else { 0.0 };
        let lit = rc.left + w * lvl;
        if lit > rc.left + 1.0 {
            self.fill_rounded(rect_f(rc.left, rc.top, lit.min(g_end), rc.bottom), r, C_GREEN);
            if lit > g_end + 1.0 {
                self.fill_rect(rect_f(g_end + 1.0, rc.top, lit.min(y_end), rc.bottom), C_AMBER);
            }
            if lit > y_end + 1.0 {
                self.fill_rect(rect_f(y_end + 1.0, rc.top, lit.min(rc.right), rc.bottom), C_RED);
            }
        }
    }

    pub fn slider(&self, rc: D2D_RECT_F, frac: f32, enabled: bool) {
        let cy = (rc.top + rc.bottom) * 0.5;
        let f = if enabled { frac.clamp(0.0, 1.0) } else { 0.0 };
        let thumb_x = rc.left + (rc.right - rc.left) * f;
        self.fill_rounded(rect_f(rc.left, cy - 2.0, rc.right, cy + 2.0), 2.0, C_TRACK);
        if thumb_x > rc.left + 1.0 {
            self.fill_rounded(
                rect_f(rc.left, cy - 2.0, thumb_x, cy + 2.0),
                2.0,
                if enabled { C_TEXT } else { C_TEXT_MUTED },
            );
        }
        self.fill_circle(thumb_x, cy, 6.0, if enabled { C_TEXT } else { C_TEXT_SEC });
        self.stroke_circle(thumb_x, cy, 6.0, C_BG, 1.5);
    }

    // --- Crisp Lucide-style anti-aliased vector icons ---

    /// Geometric brand mark echoing the reference dashboard's top-left pixel glyph
    pub fn icon_brand(&self, x: f32, y: f32) {
        self.fill_rounded(rect_f(x, y, x + 6.0, y + 6.0), 1.5, C_TEXT);
        self.fill_rounded(rect_f(x + 8.0, y, x + 14.0, y + 6.0), 1.5, C_GREEN);
        self.fill_rounded(rect_f(x + 4.0, y + 8.0, x + 10.0, y + 14.0), 1.5, C_TEXT);
    }

    /// 4-square Dashboard / Studio grid icon
    pub fn icon_grid(&self, x: f32, y: f32, col: D2D1_COLOR_F) {
        self.stroke_rounded(rect_f(x, y, x + 5.5, y + 5.5), 1.2, col, 1.3);
        self.stroke_rounded(rect_f(x + 7.5, y, x + 13.0, y + 5.5), 1.2, col, 1.3);
        self.stroke_rounded(rect_f(x, y + 7.5, x + 5.5, y + 13.0), 1.2, col, 1.3);
        self.stroke_rounded(rect_f(x + 7.5, y + 7.5, x + 13.0, y + 13.0), 1.2, col, 1.3);
    }

    /// Monitor / Sources display icon
    pub fn icon_monitor(&self, x: f32, y: f32, col: D2D1_COLOR_F) {
        self.stroke_rounded(rect_f(x, y + 1.0, x + 13.5, y + 10.0), 2.0, col, 1.3);
        self.line(x + 6.75, y + 10.0, x + 6.75, y + 13.0, col, 1.3);
        self.line(x + 3.5, y + 13.0, x + 10.0, y + 13.0, col, 1.3);
    }

    /// Equalizer / Audio sliders icon
    pub fn icon_audio(&self, x: f32, y: f32, col: D2D1_COLOR_F) {
        self.line(x + 2.0, y + 3.0, x + 2.0, y + 12.0, col, 1.4);
        self.line(x + 6.75, y + 1.0, x + 6.75, y + 13.5, col, 1.4);
        self.line(x + 11.5, y + 4.5, x + 11.5, y + 11.0, col, 1.4);
    }

    /// Settings gear icon
    pub fn icon_gear(&self, x: f32, y: f32, col: D2D1_COLOR_F) {
        let cx = x + 6.75;
        let cy = y + 6.75;
        self.stroke_circle(cx, cy, 5.2, col, 1.3);
        self.stroke_circle(cx, cy, 2.0, col, 1.3);
    }

    /// Camera icon
    pub fn icon_camera(&self, x: f32, y: f32, col: D2D1_COLOR_F) {
        self.stroke_rounded(rect_f(x, y + 2.5, x + 9.5, y + 11.0), 2.0, col, 1.3);
        self.line(x + 9.5, y + 5.5, x + 13.5, y + 3.5, col, 1.3);
        self.line(x + 13.5, y + 3.5, x + 13.5, y + 10.0, col, 1.3);
        self.line(x + 13.5, y + 10.0, x + 9.5, y + 8.0, col, 1.3);
    }

    /// Image / PNG icon
    pub fn icon_image(&self, x: f32, y: f32, col: D2D1_COLOR_F) {
        self.stroke_rounded(rect_f(x, y + 1.0, x + 13.5, y + 12.5), 2.0, col, 1.3);
        self.fill_circle(x + 4.0, y + 4.5, 1.3, col);
        self.line(x + 2.0, y + 10.5, x + 6.0, y + 7.0, col, 1.2);
        self.line(x + 6.0, y + 7.0, x + 9.0, y + 9.5, col, 1.2);
        self.line(x + 9.0, y + 9.5, x + 11.5, y + 6.5, col, 1.2);
    }

    /// Window frame icon
    pub fn icon_window(&self, x: f32, y: f32, col: D2D1_COLOR_F) {
        self.stroke_rounded(rect_f(x, y + 1.5, x + 13.5, y + 12.0), 2.0, col, 1.3);
        self.line(x, y + 4.8, x + 13.5, y + 4.8, col, 1.2);
    }

    /// Crisp anti-aliased chevron-down (or up when open) for Shadcn-style dropdowns
    pub fn icon_chevron(&self, cx: f32, cy: f32, open: bool, col: D2D1_COLOR_F) {
        let dy = if open { -2.2 } else { 2.2 };
        self.line(cx - 4.0, cy - dy, cx, cy + dy, col, 1.5);
        self.line(cx, cy + dy, cx + 4.0, cy - dy, col, 1.5);
    }

    /// Shadcn-style closed dropdown trigger box
    pub fn dropdown_trigger(
        &self,
        rc: D2D_RECT_F,
        value: &str,
        open: bool,
        hovered: bool,
    ) {
        let border = if open {
            C_TEXT_SEC
        } else if hovered {
            C_BORDER_STRONG
        } else {
            C_BORDER
        };
        let bg = if open || hovered { C_HOVER } else { C_CARD_INNER };
        self.card(rc, 8.0, bg, border);
        self.text_left(
            value,
            rect_f(rc.left + 12.0, rc.top, rc.right - 30.0, rc.bottom),
            &self.fmt_small_med,
            C_TEXT,
        );
        self.icon_chevron(
            rc.right - 16.0,
            (rc.top + rc.bottom) * 0.5,
            open,
            C_TEXT_SEC,
        );
    }
}

unsafe fn make_fmt(
    dwrite: &IDWriteFactory,
    size: f32,
    weight: DWRITE_FONT_WEIGHT,
) -> Result<IDWriteTextFormat, String> {
    let fmt = dwrite
        .CreateTextFormat(
            w!("Segoe UI"),
            None,
            weight,
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            size,
            w!("en-us"),
        )
        .map_err(|e| format!("CreateTextFormat failed: {e}"))?;
    let _ = fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
    let _ = fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
    if let Ok(sign) = dwrite.CreateEllipsisTrimmingSign(&fmt) {
        let trim = DWRITE_TRIMMING {
            granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
            delimiter: 0,
            delimiterCount: 0,
        };
        let _ = fmt.SetTrimming(&trim, Some(&sign));
    }
    Ok(fmt)
}
