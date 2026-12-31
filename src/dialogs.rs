use crate::audio::AudioDevice;
use crate::config::{
    AppConfig, AspectMode, CaptureMode, EncoderKind, OverlayCorner, OverlaySize, Platform,
    QualityPreset,
};
use crate::hardware::{list_capturable_windows, HardwareInfo, WindowInfo};
use std::cell::RefCell;
use std::mem::size_of;
use std::path::Path;
use windows::core::{w, PCWSTR, PWSTR};
use windows::Win32::Foundation::{BOOL, COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_USE_IMMERSIVE_DARK_MODE};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreateFontW, CreatePen, CreateSolidBrush, DeleteObject, DrawTextW, EndPaint,
    FillRect, InvalidateRect, RoundRect, SelectObject, SetBkColor, SetBkMode, SetTextColor,
    CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET, DEFAULT_PITCH, DT_CENTER,
    DT_SINGLELINE, DT_VCENTER, FF_SWISS, FW_BOLD, FW_NORMAL, HBRUSH, HDC, HFONT, HGDIOBJ,
    OUT_DEFAULT_PRECIS, PAINTSTRUCT, PS_SOLID, TRANSPARENT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::Dialogs::{
    GetOpenFileNameW, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR, OFN_PATHMUSTEXIST, OPENFILENAMEW,
};
use windows::Win32::UI::Controls::DRAWITEMSTRUCT;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::EnableWindow;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW, GetWindowRect,
    GetWindowTextLengthW, GetWindowTextW, PostQuitMessage, RegisterClassW, SendMessageW,
    SetForegroundWindow, SetWindowPos, SetWindowTextW, TranslateMessage, BM_GETCHECK, BM_SETCHECK,
    BS_AUTOCHECKBOX, BS_OWNERDRAW, BS_PUSHBUTTON, CBN_SELCHANGE, CBS_DROPDOWNLIST, CBS_HASSTRINGS,
    CB_ADDSTRING, CB_GETCURSEL, CB_RESETCONTENT, CB_SETCURSEL, CS_HREDRAW, CS_VREDRAW,
    ES_AUTOHSCROLL, ES_PASSWORD, HMENU, MSG, SWP_NOZORDER, WINDOW_EX_STYLE, WINDOW_STYLE,
    WM_CLOSE, WM_COMMAND, WM_CTLCOLORBTN, WM_CTLCOLOREDIT, WM_CTLCOLORLISTBOX, WM_CTLCOLORSTATIC,
    WM_DRAWITEM, WM_PAINT, WM_SETFONT, WNDCLASSW, WS_BORDER, WS_CAPTION, WS_CHILD, WS_CLIPCHILDREN,
    WS_SYSMENU, WS_TABSTOP, WS_VISIBLE, WS_VSCROLL,
};

const EM_SETPASSWORDCHAR: u32 = 0x00CC;
const SS_LEFT: u32 = 0x0000;

// Streamlabs-matched Dark Teal-Slate palette
const COL_CHROME: COLORREF = COLORREF(0x002D_2417); // #17242D
const COL_INPUT: COLORREF = COLORREF(0x001D_1609); // #09161D
const COL_BORDER: COLORREF = COLORREF(0x003D_3424); // #24343D
const COL_MINT: COLORREF = COLORREF(0x00D2_F580); // #80F5D2
const COL_MINT_TEXT: COLORREF = COLORREF(0x001D_1609); // #09161D
const COL_BTN_SEC: COLORREF = COLORREF(0x003F_382B); // #2B383F
const COL_TEXT: COLORREF = COLORREF(0x00F9_F6F0); // #F0F6F9
const COL_MUTED: COLORREF = COLORREF(0x00AD_A38F); // #8FA3AD

// Settings dialog IDs
const ID_SET_PLATFORM: i32 = 1001;
const ID_SET_KEY: i32 = 1002;
const ID_SET_SHOW_KEY: i32 = 1003;
const ID_SET_URL: i32 = 1004;
const ID_SET_QUALITY: i32 = 1005;
const ID_SET_ENCODER: i32 = 1006;
const ID_SET_ASPECT: i32 = 1007;
const ID_SET_MIC: i32 = 1008;
const ID_SET_GATE: i32 = 1009;
const ID_SET_TRAY: i32 = 1010;
const ID_SET_BEEP: i32 = 1011;
const ID_SET_CURSOR: i32 = 1012;
const ID_SET_RECONNECT: i32 = 1013;
const ID_SET_SAVE: i32 = 1014;
const ID_SET_CANCEL: i32 = 1015;

// Sources dialog IDs
const ID_SRC_MODE: i32 = 1101;
const ID_SRC_TARGET: i32 = 1102;
const ID_SRC_REFRESH: i32 = 1103;
const ID_SRC_WEBCAM_CHK: i32 = 1104;
const ID_SRC_WEBCAM_DEV: i32 = 1105;
const ID_SRC_WEBCAM_POS: i32 = 1106;
const ID_SRC_WEBCAM_SZ: i32 = 1107;
const ID_SRC_IMG_CHK: i32 = 1108;
const ID_SRC_IMG_BROWSE: i32 = 1109;
const ID_SRC_IMG_CLEAR: i32 = 1110;
const ID_SRC_IMG_LBL: i32 = 1111;
const ID_SRC_IMG_POS: i32 = 1112;
const ID_SRC_IMG_SZ: i32 = 1113;
const ID_SRC_SAVE: i32 = 1114;
const ID_SRC_CANCEL: i32 = 1115;

struct DialogGdi {
    brush_bg: HBRUSH,
    brush_input: HBRUSH,
    font_body: HFONT,
    font_bold: HFONT,
    font_small: HFONT,
}

impl DialogGdi {
    unsafe fn new(s: impl Fn(i32) -> i32) -> Self {
        Self {
            brush_bg: CreateSolidBrush(COL_CHROME),
            brush_input: CreateSolidBrush(COL_INPUT),
            font_body: make_font(s(13), FW_NORMAL.0 as i32),
            font_bold: make_font(s(13), FW_BOLD.0 as i32),
            font_small: make_font(s(12), FW_NORMAL.0 as i32),
        }
    }
}

impl Drop for DialogGdi {
    fn drop(&mut self) {
        unsafe {
            let _ = DeleteObject(HGDIOBJ(self.brush_bg.0));
            let _ = DeleteObject(HGDIOBJ(self.brush_input.0));
            let _ = DeleteObject(HGDIOBJ(self.font_body.0));
            let _ = DeleteObject(HGDIOBJ(self.font_bold.0));
            let _ = DeleteObject(HGDIOBJ(self.font_small.0));
        }
    }
}

struct SettingsModal {
    gdi: DialogGdi,
    cfg: AppConfig,
    mics: Vec<AudioDevice>,
    key_visible: bool,
    saved: bool,
    combo_platform: HWND,
    edit_key: HWND,
    btn_show_key: HWND,
    edit_url: HWND,
    combo_quality: HWND,
    combo_encoder: HWND,
    combo_aspect: HWND,
    combo_mic: HWND,
    chk_gate: HWND,
    chk_tray: HWND,
    chk_beep: HWND,
    chk_cursor: HWND,
    chk_reconnect: HWND,
}

struct SourcesModal {
    gdi: DialogGdi,
    cfg: AppConfig,
    hardware: HardwareInfo,
    windows: Vec<WindowInfo>,
    owner_hwnd: HWND,
    saved: bool,
    combo_mode: HWND,
    combo_target: HWND,
    chk_webcam: HWND,
    combo_webcam: HWND,
    combo_webcam_pos: HWND,
    combo_webcam_sz: HWND,
    chk_img: HWND,
    lbl_img: HWND,
    combo_img_pos: HWND,
    combo_img_sz: HWND,
}

thread_local! {
    static SETTINGS_MODAL: RefCell<Option<SettingsModal>> = const { RefCell::new(None) };
    static SOURCES_MODAL: RefCell<Option<SourcesModal>> = const { RefCell::new(None) };
    static DIALOG_CLASSES_REGISTERED: RefCell<bool> = const { RefCell::new(false) };
}

unsafe fn ensure_dialog_classes() {
    let already = DIALOG_CLASSES_REGISTERED.with(|c| *c.borrow());
    if already {
        return;
    }
    let hinst = GetModuleHandleW(None).unwrap_or_default();
    let bg = CreateSolidBrush(COL_CHROME);
    let wc1 = WNDCLASSW {
        style: CS_HREDRAW | CS_VREDRAW,
        lpfnWndProc: Some(settings_wnd_proc),
        hInstance: hinst.into(),
        hbrBackground: bg,
        lpszClassName: w!("StreamFrySettingsDlg"),
        ..Default::default()
    };
    RegisterClassW(&wc1);

    let wc2 = WNDCLASSW {
        style: CS_HREDRAW | CS_VREDRAW,
        lpfnWndProc: Some(sources_wnd_proc),
        hInstance: hinst.into(),
        hbrBackground: bg,
        lpszClassName: w!("StreamFrySourcesDlg"),
        ..Default::default()
    };
    RegisterClassW(&wc2);

    DIALOG_CLASSES_REGISTERED.with(|c| *c.borrow_mut() = true);
}

pub fn show_settings_dialog(owner: HWND, config: &mut AppConfig, mics: &[AudioDevice]) -> bool {
    unsafe {
        ensure_dialog_classes();
        let dpi = GetDpiForWindow(owner).max(96);
        let s = |px: i32| (px * dpi as i32 + 48) / 96;
        let w = s(490);
        let h = s(476);
        let (x, y) = center_over_owner(owner, w, h);

        let hinst = GetModuleHandleW(None).unwrap_or_default();
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("StreamFrySettingsDlg"),
            w!("StreamFry — Stream & Audio Settings"),
            WS_CAPTION | WS_SYSMENU | WS_CLIPCHILDREN | WS_VISIBLE,
            x,
            y,
            w,
            h,
            owner,
            None,
            hinst,
            None,
        )
        .unwrap_or_default();
        if hwnd.0.is_null() {
            return false;
        }

        let dark = BOOL(1);
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            &dark as *const _ as *const _,
            size_of::<BOOL>() as u32,
        );

        let gdi = DialogGdi::new(s);
        let f = gdi.font_body;
        let fb = gdi.font_bold;
        let fs = gdi.font_small;

        let _ = make_label(hwnd, "Platform", s(20), s(20), s(96), s(20), f, 0);
        let combo_platform = make_combo(hwnd, s(120), s(16), s(336), s(160), ID_SET_PLATFORM, f);
        for p in Platform::ALL {
            combo_add(combo_platform, p.label());
        }
        combo_set_sel(combo_platform, config.platform.to_index());

        let _ = make_label(hwnd, "Stream Key", s(20), s(56), s(96), s(20), f, 0);
        let edit_key = make_edit(
            hwnd,
            &config.get_stream_key(config.platform),
            s(120),
            s(52),
            s(272),
            s(24),
            ID_SET_KEY,
            f,
            true,
        );
        let btn_show_key = make_owner_btn(hwnd, "Show", s(398), s(51), s(58), s(26), ID_SET_SHOW_KEY, fs);

        let _ = make_label(hwnd, "Ingest URL", s(20), s(92), s(96), s(20), f, 0);
        let edit_url = make_edit(
            hwnd,
            &config.ingest_url(config.platform),
            s(120),
            s(88),
            s(336),
            s(24),
            ID_SET_URL,
            f,
            false,
        );

        let _ = make_label(hwnd, "Quality", s(20), s(134), s(96), s(20), f, 0);
        let combo_quality = make_combo(hwnd, s(120), s(130), s(336), s(160), ID_SET_QUALITY, f);
        for q in QualityPreset::ALL {
            combo_add(combo_quality, q.label());
        }
        combo_set_sel(combo_quality, config.quality.to_index());

        let _ = make_label(hwnd, "Encoder", s(20), s(170), s(96), s(20), f, 0);
        let combo_encoder = make_combo(hwnd, s(120), s(166), s(164), s(160), ID_SET_ENCODER, f);
        for e in EncoderKind::ALL {
            combo_add(combo_encoder, e.label());
        }
        combo_set_sel(combo_encoder, config.encoder.to_index());

        let combo_aspect = make_combo(hwnd, s(292), s(166), s(164), s(120), ID_SET_ASPECT, f);
        for a in AspectMode::ALL {
            combo_add(combo_aspect, a.label());
        }
        combo_set_sel(combo_aspect, config.aspect_mode.to_index());

        let _ = make_label(hwnd, "Microphone", s(20), s(212), s(96), s(20), f, 0);
        let combo_mic = make_combo(hwnd, s(120), s(208), s(336), s(180), ID_SET_MIC, f);
        combo_add(combo_mic, "Default System Microphone");
        let mut sel_mic = 0usize;
        for (idx, m) in mics.iter().enumerate() {
            combo_add(combo_mic, &m.name);
            if config.mic_device_id.as_deref() == Some(m.id.as_str()) {
                sel_mic = idx + 1;
            }
        }
        combo_set_sel(combo_mic, sel_mic);

        let chk_gate = make_checkbox(
            hwnd,
            "Mic Noise Gate (reduces laptop fan noise)",
            s(120),
            s(244),
            s(336),
            s(22),
            ID_SET_GATE,
            fs,
            config.mic_noise_gate,
        );
        let chk_tray = make_checkbox(
            hwnd,
            "Minimize to System Tray (auto-pauses preview)",
            s(120),
            s(272),
            s(336),
            s(22),
            ID_SET_TRAY,
            fs,
            config.minimize_to_tray,
        );
        let chk_beep = make_checkbox(
            hwnd,
            "Beep on F9 / F10 Hotkeys",
            s(120),
            s(300),
            s(180),
            s(22),
            ID_SET_BEEP,
            fs,
            config.beep_on_hotkey,
        );
        let chk_cursor = make_checkbox(
            hwnd,
            "Show Mouse Cursor",
            s(308),
            s(300),
            s(150),
            s(22),
            ID_SET_CURSOR,
            fs,
            config.draw_mouse,
        );
        let chk_reconnect = make_checkbox(
            hwnd,
            "Auto-Reconnect on network drop",
            s(120),
            s(328),
            s(300),
            s(22),
            ID_SET_RECONNECT,
            fs,
            config.auto_reconnect,
        );

        let _ = make_owner_btn(hwnd, "Save Settings", s(212), s(382), s(140), s(34), ID_SET_SAVE, fb);
        let _ = make_owner_btn(hwnd, "Cancel", s(362), s(382), s(94), s(34), ID_SET_CANCEL, f);

        SETTINGS_MODAL.with(|cell| {
            *cell.borrow_mut() = Some(SettingsModal {
                gdi,
                cfg: config.clone(),
                mics: mics.to_vec(),
                key_visible: false,
                saved: false,
                combo_platform,
                edit_key,
                btn_show_key,
                edit_url,
                combo_quality,
                combo_encoder,
                combo_aspect,
                combo_mic,
                chk_gate,
                chk_tray,
                chk_beep,
                chk_cursor,
                chk_reconnect,
            });
        });

        let _ = SetWindowPos(hwnd, None, x, y, w, h, SWP_NOZORDER);
        let _ = InvalidateRect(hwnd, None, true);
        let _ = EnableWindow(owner, false);

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        let _ = EnableWindow(owner, true);
        let _ = SetForegroundWindow(owner);

        let result = SETTINGS_MODAL.with(|cell| {
            if let Some(m) = cell.borrow_mut().take() {
                if m.saved {
                    *config = m.cfg;
                    return true;
                }
            }
            false
        });
        result
    }
}

pub fn show_sources_dialog(
    owner: HWND,
    config: &mut AppConfig,
    hardware: &HardwareInfo,
    windows: &mut Vec<WindowInfo>,
) -> bool {
    unsafe {
        ensure_dialog_classes();
        let dpi = GetDpiForWindow(owner).max(96);
        let s = |px: i32| (px * dpi as i32 + 48) / 96;
        let w = s(490);
        let h = s(436);
        let (x, y) = center_over_owner(owner, w, h);

        let hinst = GetModuleHandleW(None).unwrap_or_default();
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("StreamFrySourcesDlg"),
            w!("StreamFry — Configure Sources"),
            WS_CAPTION | WS_SYSMENU | WS_CLIPCHILDREN | WS_VISIBLE,
            x,
            y,
            w,
            h,
            owner,
            None,
            hinst,
            None,
        )
        .unwrap_or_default();
        if hwnd.0.is_null() {
            return false;
        }

        let dark = BOOL(1);
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            &dark as *const _ as *const _,
            size_of::<BOOL>() as u32,
        );

        let gdi = DialogGdi::new(s);
        let f = gdi.font_body;
        let fb = gdi.font_bold;
        let fs = gdi.font_small;

        let _ = make_label(hwnd, "Capture Mode", s(20), s(20), s(100), s(20), f, 0);
        let combo_mode = make_combo(hwnd, s(124), s(16), s(332), s(140), ID_SRC_MODE, f);
        for m in CaptureMode::ALL {
            combo_add(combo_mode, m.label());
        }
        combo_set_sel(combo_mode, config.capture_mode.to_index());

        let _ = make_label(hwnd, "Source Target", s(20), s(56), s(100), s(20), f, 0);
        let combo_target = make_combo(hwnd, s(124), s(52), s(258), s(180), ID_SRC_TARGET, f);
        let _ = make_owner_btn(hwnd, "Refresh", s(388), s(51), s(68), s(26), ID_SRC_REFRESH, fs);

        *windows = list_capturable_windows(owner);
        populate_source_target(combo_target, config, hardware, windows);

        // Webcam PiP
        let chk_webcam = make_checkbox(
            hwnd,
            "Enable Webcam PiP",
            s(20),
            s(102),
            s(164),
            s(22),
            ID_SRC_WEBCAM_CHK,
            fb,
            config.webcam_enabled,
        );
        let combo_webcam = make_combo(hwnd, s(124), s(132), s(332), s(160), ID_SRC_WEBCAM_DEV, f);
        if hardware.webcams.is_empty() {
            combo_add(combo_webcam, "(No webcam detected)");
            combo_set_sel(combo_webcam, 0);
        } else {
            for cam in &hardware.webcams {
                combo_add(combo_webcam, cam);
            }
            let sel = config
                .webcam_name
                .as_deref()
                .and_then(|n| hardware.webcams.iter().position(|c| c == n))
                .unwrap_or(0);
            combo_set_sel(combo_webcam, sel);
        }
        let _ = make_label(hwnd, "Camera", s(20), s(136), s(96), s(20), f, 0);

        let _ = make_label(hwnd, "Placement", s(20), s(170), s(96), s(20), f, 0);
        let combo_webcam_pos = make_combo(hwnd, s(124), s(166), s(164), s(140), ID_SRC_WEBCAM_POS, f);
        for c in OverlayCorner::PIP_CORNERS {
            combo_add(combo_webcam_pos, c.label());
        }
        combo_set_sel(combo_webcam_pos, config.webcam_corner.to_pip_index());

        let combo_webcam_sz = make_combo(hwnd, s(296), s(166), s(160), s(140), ID_SRC_WEBCAM_SZ, f);
        for sz in OverlaySize::ALL {
            combo_add(combo_webcam_sz, &format!("Size: {}", sz.label()));
        }
        combo_set_sel(combo_webcam_sz, config.webcam_size.to_index());

        // PNG Overlay
        let chk_img = make_checkbox(
            hwnd,
            "Enable PNG Image / Border Overlay",
            s(20),
            s(216),
            s(260),
            s(22),
            ID_SRC_IMG_CHK,
            fb,
            config.image_overlay_enabled,
        );
        let _ = make_owner_btn(hwnd, "Browse PNG", s(124), s(246), s(128), s(26), ID_SRC_IMG_BROWSE, fs);
        let _ = make_owner_btn(hwnd, "Clear", s(260), s(246), s(74), s(26), ID_SRC_IMG_CLEAR, fs);
        let lbl_img = make_label(
            hwnd,
            &format_png_name(config.image_overlay_path.as_deref()),
            s(124),
            s(278),
            s(332),
            s(20),
            fs,
            ID_SRC_IMG_LBL,
        );

        let _ = make_label(hwnd, "Position", s(20), s(306), s(96), s(20), f, 0);
        let combo_img_pos = make_combo(hwnd, s(124), s(302), s(164), s(160), ID_SRC_IMG_POS, f);
        for c in OverlayCorner::IMAGE_MODES {
            combo_add(combo_img_pos, c.label());
        }
        combo_set_sel(combo_img_pos, config.image_overlay_corner.to_image_index());

        let combo_img_sz = make_combo(hwnd, s(296), s(302), s(160), s(140), ID_SRC_IMG_SZ, f);
        for sz in OverlaySize::ALL {
            combo_add(combo_img_sz, &format!("Size: {}", sz.label()));
        }
        combo_set_sel(combo_img_sz, config.image_overlay_size.to_index());

        let _ = make_owner_btn(hwnd, "Apply Sources", s(212), s(346), s(140), s(34), ID_SRC_SAVE, fb);
        let _ = make_owner_btn(hwnd, "Cancel", s(362), s(346), s(94), s(34), ID_SRC_CANCEL, f);

        SOURCES_MODAL.with(|cell| {
            *cell.borrow_mut() = Some(SourcesModal {
                gdi,
                cfg: config.clone(),
                hardware: hardware.clone(),
                windows: windows.clone(),
                owner_hwnd: owner,
                saved: false,
                combo_mode,
                combo_target,
                chk_webcam,
                combo_webcam,
                combo_webcam_pos,
                combo_webcam_sz,
                chk_img,
                lbl_img,
                combo_img_pos,
                combo_img_sz,
            });
        });

        let _ = SetWindowPos(hwnd, None, x, y, w, h, SWP_NOZORDER);
        let _ = InvalidateRect(hwnd, None, true);
        let _ = EnableWindow(owner, false);

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        let _ = EnableWindow(owner, true);
        let _ = SetForegroundWindow(owner);

        let result = SOURCES_MODAL.with(|cell| {
            if let Some(m) = cell.borrow_mut().take() {
                *windows = m.windows;
                if m.saved {
                    *config = m.cfg;
                    return true;
                }
            }
            false
        });
        result
    }
}

unsafe fn populate_source_target(
    combo: HWND,
    cfg: &AppConfig,
    hardware: &HardwareInfo,
    windows: &[WindowInfo],
) {
    let _ = SendMessageW(combo, CB_RESETCONTENT, WPARAM(0), LPARAM(0));
    match cfg.capture_mode {
        CaptureMode::Display => {
            for d in &hardware.displays {
                combo_add(combo, &d.name);
            }
            combo_set_sel(
                combo,
                (cfg.display_index as usize).min(hardware.displays.len().saturating_sub(1)),
            );
        }
        CaptureMode::Window => {
            if windows.is_empty() {
                combo_add(combo, "(No open windows — click Refresh)");
                combo_set_sel(combo, 0);
            } else {
                for w in windows {
                    combo_add(combo, &w.title);
                }
                let sel = cfg
                    .window_title
                    .as_deref()
                    .and_then(|t| windows.iter().position(|w| w.title == t))
                    .unwrap_or(0);
                combo_set_sel(combo, sel);
            }
        }
    }
}

unsafe extern "system" fn settings_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let hdc = BeginPaint(hwnd, &mut ps);
            SETTINGS_MODAL.with(|c| {
                if let Ok(b) = c.try_borrow() {
                    if let Some(m) = b.as_ref() {
                        FillRect(hdc, &ps.rcPaint, m.gdi.brush_bg);
                    }
                }
            });
            let _ = EndPaint(hwnd, &ps);
            LRESULT(0)
        }
        WM_CTLCOLORSTATIC | WM_CTLCOLORBTN => {
            let hdc = HDC(wparam.0 as *mut _);
            SetBkMode(hdc, TRANSPARENT);
            SetTextColor(hdc, COL_TEXT);
            SetBkColor(hdc, COL_CHROME);
            let br = SETTINGS_MODAL.with(|c| {
                c.try_borrow()
                    .ok()
                    .and_then(|b| b.as_ref().map(|m| m.gdi.brush_bg))
                    .unwrap_or_default()
            });
            LRESULT(br.0 as isize)
        }
        WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX => {
            let hdc = HDC(wparam.0 as *mut _);
            SetTextColor(hdc, COL_TEXT);
            SetBkColor(hdc, COL_INPUT);
            let br = SETTINGS_MODAL.with(|c| {
                c.try_borrow()
                    .ok()
                    .and_then(|b| b.as_ref().map(|m| m.gdi.brush_input))
                    .unwrap_or_default()
            });
            LRESULT(br.0 as isize)
        }
        WM_DRAWITEM => {
            let dis = &*(lparam.0 as *const DRAWITEMSTRUCT);
            let is_primary = dis.CtlID as i32 == ID_SET_SAVE;
            let font = SETTINGS_MODAL.with(|c| {
                c.try_borrow()
                    .ok()
                    .and_then(|b| {
                        b.as_ref()
                            .map(|m| if is_primary { m.gdi.font_bold } else { m.gdi.font_small })
                    })
                    .unwrap_or_default()
            });
            draw_dialog_btn(dis, is_primary, font);
            LRESULT(1)
        }
        WM_COMMAND => {
            let id = (wparam.0 & 0xFFFF) as i32;
            let notif = ((wparam.0 >> 16) & 0xFFFF) as u32;
            let mut close = false;
            let mut set_texts: Vec<(HWND, String)> = Vec::new();
            let mut mask_update: Option<(HWND, usize)> = None;

            SETTINGS_MODAL.with(|c| {
                if let Ok(mut b) = c.try_borrow_mut() {
                    if let Some(m) = b.as_mut() {
                        match id {
                            ID_SET_PLATFORM if notif == CBN_SELCHANGE => {
                                let prev = m.cfg.platform;
                                m.cfg.set_ingest_url(prev, get_window_text(m.edit_url));
                                m.cfg.set_stream_key(prev, &get_window_text(m.edit_key));
                                let next = Platform::from_index(combo_get_sel(m.combo_platform));
                                m.cfg.platform = next;
                                set_texts.push((m.edit_url, m.cfg.ingest_url(next)));
                                set_texts.push((m.edit_key, m.cfg.get_stream_key(next)));
                            }
                            ID_SET_SHOW_KEY => {
                                m.key_visible = !m.key_visible;
                                mask_update = Some((
                                    m.edit_key,
                                    if m.key_visible { 0 } else { '•' as usize },
                                ));
                                set_texts.push((
                                    m.btn_show_key,
                                    if m.key_visible { "Hide" } else { "Show" }.into(),
                                ));
                            }
                            ID_SET_SAVE => {
                                let p = Platform::from_index(combo_get_sel(m.combo_platform));
                                m.cfg.platform = p;
                                m.cfg.set_ingest_url(p, get_window_text(m.edit_url));
                                m.cfg.set_stream_key(p, &get_window_text(m.edit_key));
                                m.cfg.quality =
                                    QualityPreset::from_index(combo_get_sel(m.combo_quality));
                                m.cfg.encoder =
                                    EncoderKind::from_index(combo_get_sel(m.combo_encoder));
                                m.cfg.aspect_mode =
                                    AspectMode::from_index(combo_get_sel(m.combo_aspect));
                                let mi = combo_get_sel(m.combo_mic);
                                m.cfg.mic_device_id = if mi == 0 {
                                    None
                                } else {
                                    m.mics.get(mi - 1).map(|d| d.id.clone())
                                };
                                m.cfg.mic_noise_gate = is_checked(m.chk_gate);
                                m.cfg.minimize_to_tray = is_checked(m.chk_tray);
                                m.cfg.beep_on_hotkey = is_checked(m.chk_beep);
                                m.cfg.draw_mouse = is_checked(m.chk_cursor);
                                m.cfg.auto_reconnect = is_checked(m.chk_reconnect);
                                m.saved = true;
                                close = true;
                            }
                            ID_SET_CANCEL => {
                                close = true;
                            }
                            _ => {}
                        }
                    }
                }
            });

            if let Some((h, ch)) = mask_update {
                let _ = SendMessageW(h, EM_SETPASSWORDCHAR, WPARAM(ch), LPARAM(0));
                let _ = InvalidateRect(h, None, true);
            }
            for (h, t) in set_texts {
                set_window_text(h, &t);
                let _ = InvalidateRect(h, None, false);
            }
            if close {
                let _ = DestroyWindow(hwnd);
                PostQuitMessage(0);
            }
            LRESULT(0)
        }
        WM_CLOSE => {
            let _ = DestroyWindow(hwnd);
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

unsafe extern "system" fn sources_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let hdc = BeginPaint(hwnd, &mut ps);
            SOURCES_MODAL.with(|c| {
                if let Ok(b) = c.try_borrow() {
                    if let Some(m) = b.as_ref() {
                        FillRect(hdc, &ps.rcPaint, m.gdi.brush_bg);
                    }
                }
            });
            let _ = EndPaint(hwnd, &ps);
            LRESULT(0)
        }
        WM_CTLCOLORSTATIC | WM_CTLCOLORBTN => {
            let hdc = HDC(wparam.0 as *mut _);
            let ctrl = HWND(lparam.0 as *mut _);
            SetBkMode(hdc, TRANSPARENT);
            let (col, br) = SOURCES_MODAL.with(|c| {
                c.try_borrow()
                    .ok()
                    .and_then(|b| {
                        b.as_ref().map(|m| {
                            let tc = if ctrl == m.lbl_img { COL_MUTED } else { COL_TEXT };
                            (tc, m.gdi.brush_bg)
                        })
                    })
                    .unwrap_or((COL_TEXT, HBRUSH::default()))
            });
            SetTextColor(hdc, col);
            SetBkColor(hdc, COL_CHROME);
            LRESULT(br.0 as isize)
        }
        WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX => {
            let hdc = HDC(wparam.0 as *mut _);
            SetTextColor(hdc, COL_TEXT);
            SetBkColor(hdc, COL_INPUT);
            let br = SOURCES_MODAL.with(|c| {
                c.try_borrow()
                    .ok()
                    .and_then(|b| b.as_ref().map(|m| m.gdi.brush_input))
                    .unwrap_or_default()
            });
            LRESULT(br.0 as isize)
        }
        WM_DRAWITEM => {
            let dis = &*(lparam.0 as *const DRAWITEMSTRUCT);
            let is_primary = dis.CtlID as i32 == ID_SRC_SAVE;
            let font = SOURCES_MODAL.with(|c| {
                c.try_borrow()
                    .ok()
                    .and_then(|b| {
                        b.as_ref()
                            .map(|m| if is_primary { m.gdi.font_bold } else { m.gdi.font_small })
                    })
                    .unwrap_or_default()
            });
            draw_dialog_btn(dis, is_primary, font);
            LRESULT(1)
        }
        WM_COMMAND => {
            let id = (wparam.0 & 0xFFFF) as i32;
            let notif = ((wparam.0 >> 16) & 0xFFFF) as u32;
            let mut close = false;
            let mut browse_png = false;
            let mut repop: Option<(HWND, AppConfig, HardwareInfo, Vec<WindowInfo>)> = None;
            let mut set_texts: Vec<(HWND, String)> = Vec::new();
            let mut set_checks: Vec<(HWND, bool)> = Vec::new();

            SOURCES_MODAL.with(|c| {
                if let Ok(mut b) = c.try_borrow_mut() {
                    if let Some(m) = b.as_mut() {
                        match id {
                            ID_SRC_MODE if notif == CBN_SELCHANGE => {
                                m.cfg.capture_mode =
                                    CaptureMode::from_index(combo_get_sel(m.combo_mode));
                                m.windows = list_capturable_windows(m.owner_hwnd);
                                repop = Some((
                                    m.combo_target,
                                    m.cfg.clone(),
                                    m.hardware.clone(),
                                    m.windows.clone(),
                                ));
                            }
                            ID_SRC_REFRESH => {
                                m.windows = list_capturable_windows(m.owner_hwnd);
                                repop = Some((
                                    m.combo_target,
                                    m.cfg.clone(),
                                    m.hardware.clone(),
                                    m.windows.clone(),
                                ));
                            }
                            ID_SRC_IMG_BROWSE => {
                                browse_png = true;
                            }
                            ID_SRC_IMG_CLEAR => {
                                m.cfg.image_overlay_path = None;
                                m.cfg.image_overlay_enabled = false;
                                set_checks.push((m.chk_img, false));
                                set_texts.push((m.lbl_img, format_png_name(None)));
                            }
                            ID_SRC_SAVE => {
                                m.cfg.capture_mode =
                                    CaptureMode::from_index(combo_get_sel(m.combo_mode));
                                let ti = combo_get_sel(m.combo_target);
                                match m.cfg.capture_mode {
                                    CaptureMode::Display => m.cfg.display_index = ti as u32,
                                    CaptureMode::Window => {
                                        m.cfg.window_title =
                                            m.windows.get(ti).map(|w| w.title.clone());
                                    }
                                }
                                m.cfg.webcam_enabled = is_checked(m.chk_webcam);
                                let ci = combo_get_sel(m.combo_webcam);
                                m.cfg.webcam_name = m.hardware.webcams.get(ci).cloned();
                                m.cfg.webcam_corner =
                                    OverlayCorner::from_pip_index(combo_get_sel(m.combo_webcam_pos));
                                m.cfg.webcam_size =
                                    OverlaySize::from_index(combo_get_sel(m.combo_webcam_sz));
                                m.cfg.image_overlay_enabled = is_checked(m.chk_img);
                                m.cfg.image_overlay_corner =
                                    OverlayCorner::from_image_index(combo_get_sel(m.combo_img_pos));
                                m.cfg.image_overlay_size =
                                    OverlaySize::from_index(combo_get_sel(m.combo_img_sz));
                                m.saved = true;
                                close = true;
                            }
                            ID_SRC_CANCEL => {
                                close = true;
                            }
                            _ => {}
                        }
                    }
                }
            });

            if let Some((combo, cfg, hw, wins)) = repop {
                populate_source_target(combo, &cfg, &hw, &wins);
            }
            for (h, ch) in set_checks {
                set_checked(h, ch);
            }
            for (h, t) in set_texts {
                set_window_text(h, &t);
            }
            if browse_png {
                if let Some(path) = pick_png_file(hwnd) {
                    let mut lbl_h = HWND::default();
                    let mut chk_h = HWND::default();
                    SOURCES_MODAL.with(|c| {
                        if let Ok(mut b) = c.try_borrow_mut() {
                            if let Some(m) = b.as_mut() {
                                m.cfg.image_overlay_path = Some(path.clone());
                                m.cfg.image_overlay_enabled = true;
                                lbl_h = m.lbl_img;
                                chk_h = m.chk_img;
                            }
                        }
                    });
                    set_checked(chk_h, true);
                    set_window_text(lbl_h, &format_png_name(Some(&path)));
                }
            }
            if close {
                let _ = DestroyWindow(hwnd);
                PostQuitMessage(0);
            }
            LRESULT(0)
        }
        WM_CLOSE => {
            let _ = DestroyWindow(hwnd);
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

unsafe fn draw_dialog_btn(dis: &DRAWITEMSTRUCT, primary: bool, font: HFONT) {
    let hdc = dis.hDC;
    let rc = dis.rcItem;
    let bg = if primary { COL_MINT } else { COL_BTN_SEC };
    let fg = if primary { COL_MINT_TEXT } else { COL_TEXT };

    let fill = CreateSolidBrush(bg);
    let pen = CreatePen(PS_SOLID, 1, if primary { COL_MINT } else { COL_BORDER });
    let old_b = SelectObject(hdc, HGDIOBJ(fill.0));
    let old_p = SelectObject(hdc, HGDIOBJ(pen.0));
    let _ = RoundRect(hdc, rc.left, rc.top, rc.right, rc.bottom, 6, 6);
    let _ = SelectObject(hdc, old_b);
    let _ = SelectObject(hdc, old_p);
    let _ = DeleteObject(HGDIOBJ(fill.0));
    let _ = DeleteObject(HGDIOBJ(pen.0));

    let label = get_window_text(dis.hwndItem);
    let _ = SelectObject(hdc, HGDIOBJ(font.0));
    SetBkMode(hdc, TRANSPARENT);
    SetTextColor(hdc, fg);
    let mut draw_rc = rc;
    let mut wide = to_wide(&label);
    DrawTextW(
        hdc,
        &mut wide,
        &mut draw_rc,
        DT_CENTER | DT_VCENTER | DT_SINGLELINE,
    );
}

unsafe fn pick_png_file(owner: HWND) -> Option<String> {
    let mut buf = vec![0u16; 512];
    let filter: Vec<u16> = "PNG Images (*.png)\0*.png\0All Files (*.*)\0*.*\0\0"
        .encode_utf16()
        .collect();
    let mut ofn = OPENFILENAMEW {
        lStructSize: size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: owner,
        lpstrFilter: PCWSTR(filter.as_ptr()),
        lpstrFile: PWSTR(buf.as_mut_ptr()),
        nMaxFile: buf.len() as u32,
        Flags: OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR,
        ..Default::default()
    };
    if GetOpenFileNameW(&mut ofn).as_bool() {
        let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        let s = String::from_utf16_lossy(&buf[..len]);
        if !s.is_empty() {
            return Some(s);
        }
    }
    None
}

unsafe fn center_over_owner(owner: HWND, w: i32, h: i32) -> (i32, i32) {
    let mut rc = RECT::default();
    if GetWindowRect(owner, &mut rc).is_ok() {
        let cx = rc.left + ((rc.right - rc.left) - w) / 2;
        let cy = rc.top + ((rc.bottom - rc.top) - h) / 2;
        (cx.max(20), cy.max(20))
    } else {
        (120, 120)
    }
}

fn format_png_name(path: Option<&str>) -> String {
    match path {
        Some(p) if !p.trim().is_empty() => {
            let name = Path::new(p)
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or(p);
            format!("File: {name}")
        }
        _ => "No PNG file selected".into(),
    }
}

unsafe fn make_font(height: i32, weight: i32) -> HFONT {
    CreateFontW(
        -height,
        0,
        0,
        0,
        weight,
        0,
        0,
        0,
        DEFAULT_CHARSET.0 as u32,
        OUT_DEFAULT_PRECIS.0 as u32,
        CLIP_DEFAULT_PRECIS.0 as u32,
        CLEARTYPE_QUALITY.0 as u32,
        (DEFAULT_PITCH.0 | FF_SWISS.0) as u32,
        w!("Segoe UI"),
    )
}

unsafe fn make_label(
    parent: HWND,
    text: &str,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    font: HFONT,
    id: i32,
) -> HWND {
    let wide = to_wide(text);
    let hwnd = CreateWindowExW(
        WINDOW_EX_STYLE(0),
        w!("STATIC"),
        PCWSTR(wide.as_ptr()),
        WS_CHILD | WS_VISIBLE | WINDOW_STYLE(SS_LEFT),
        x,
        y,
        w,
        h,
        parent,
        HMENU(id as isize as *mut _),
        None,
        None,
    )
    .unwrap_or_default();
    let _ = SendMessageW(hwnd, WM_SETFONT, WPARAM(font.0 as usize), LPARAM(1));
    hwnd
}

unsafe fn make_edit(
    parent: HWND,
    text: &str,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    id: i32,
    font: HFONT,
    password: bool,
) -> HWND {
    let wide = to_wide(text);
    let mut st =
        WS_CHILD | WS_VISIBLE | WS_TABSTOP | WS_BORDER | WINDOW_STYLE(ES_AUTOHSCROLL as u32);
    if password {
        st |= WINDOW_STYLE(ES_PASSWORD as u32);
    }
    let hwnd = CreateWindowExW(
        WINDOW_EX_STYLE(0),
        w!("EDIT"),
        PCWSTR(wide.as_ptr()),
        st,
        x,
        y,
        w,
        h,
        parent,
        HMENU(id as isize as *mut _),
        None,
        None,
    )
    .unwrap_or_default();
    let _ = SendMessageW(hwnd, WM_SETFONT, WPARAM(font.0 as usize), LPARAM(1));
    if password {
        let _ = SendMessageW(hwnd, EM_SETPASSWORDCHAR, WPARAM('•' as usize), LPARAM(0));
    }
    hwnd
}

unsafe fn make_combo(
    parent: HWND,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    id: i32,
    font: HFONT,
) -> HWND {
    let hwnd = CreateWindowExW(
        WINDOW_EX_STYLE(0),
        w!("COMBOBOX"),
        None,
        WS_CHILD
            | WS_VISIBLE
            | WS_TABSTOP
            | WS_VSCROLL
            | WINDOW_STYLE((CBS_DROPDOWNLIST | CBS_HASSTRINGS) as u32),
        x,
        y,
        w,
        h,
        parent,
        HMENU(id as isize as *mut _),
        None,
        None,
    )
    .unwrap_or_default();
    let _ = SendMessageW(hwnd, WM_SETFONT, WPARAM(font.0 as usize), LPARAM(1));
    hwnd
}

unsafe fn make_checkbox(
    parent: HWND,
    text: &str,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    id: i32,
    font: HFONT,
    checked: bool,
) -> HWND {
    let wide = to_wide(text);
    let hwnd = CreateWindowExW(
        WINDOW_EX_STYLE(0),
        w!("BUTTON"),
        PCWSTR(wide.as_ptr()),
        WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE(BS_AUTOCHECKBOX as u32),
        x,
        y,
        w,
        h,
        parent,
        HMENU(id as isize as *mut _),
        None,
        None,
    )
    .unwrap_or_default();
    let _ = SendMessageW(hwnd, WM_SETFONT, WPARAM(font.0 as usize), LPARAM(1));
    set_checked(hwnd, checked);
    hwnd
}

unsafe fn make_owner_btn(
    parent: HWND,
    text: &str,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    id: i32,
    font: HFONT,
) -> HWND {
    let wide = to_wide(text);
    let hwnd = CreateWindowExW(
        WINDOW_EX_STYLE(0),
        w!("BUTTON"),
        PCWSTR(wide.as_ptr()),
        WS_CHILD
            | WS_VISIBLE
            | WS_TABSTOP
            | WINDOW_STYLE((BS_PUSHBUTTON | BS_OWNERDRAW) as u32),
        x,
        y,
        w,
        h,
        parent,
        HMENU(id as isize as *mut _),
        None,
        None,
    )
    .unwrap_or_default();
    let _ = SendMessageW(hwnd, WM_SETFONT, WPARAM(font.0 as usize), LPARAM(1));
    hwnd
}

fn combo_add(hwnd: HWND, text: &str) {
    let wide = to_wide(text);
    unsafe {
        let _ = SendMessageW(hwnd, CB_ADDSTRING, WPARAM(0), LPARAM(wide.as_ptr() as isize));
    }
}

fn combo_set_sel(hwnd: HWND, idx: usize) {
    unsafe {
        let _ = SendMessageW(hwnd, CB_SETCURSEL, WPARAM(idx), LPARAM(0));
    }
}

fn combo_get_sel(hwnd: HWND) -> usize {
    unsafe {
        let res = SendMessageW(hwnd, CB_GETCURSEL, WPARAM(0), LPARAM(0)).0;
        if res < 0 { 0 } else { res as usize }
    }
}

fn is_checked(hwnd: HWND) -> bool {
    unsafe { SendMessageW(hwnd, BM_GETCHECK, WPARAM(0), LPARAM(0)).0 == 1 }
}

fn set_checked(hwnd: HWND, checked: bool) {
    unsafe {
        let _ = SendMessageW(hwnd, BM_SETCHECK, WPARAM(if checked { 1 } else { 0 }), LPARAM(0));
    }
}

fn set_window_text(hwnd: HWND, text: &str) {
    let wide = to_wide(text);
    unsafe {
        let _ = SetWindowTextW(hwnd, PCWSTR(wide.as_ptr()));
    }
}

fn get_window_text(hwnd: HWND) -> String {
    unsafe {
        let len = GetWindowTextLengthW(hwnd);
        if len <= 0 {
            return String::new();
        }
        let mut buf = vec![0u16; (len + 1) as usize];
        let copied = GetWindowTextW(hwnd, &mut buf);
        String::from_utf16_lossy(&buf[..copied as usize])
    }
}

fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}
