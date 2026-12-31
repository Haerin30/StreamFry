use crate::audio::{list_microphones, AudioControls, AudioDevice};
use crate::config::{
    build_publish_url, AppConfig, AspectMode, CaptureMode, EncoderKind, OverlayCorner, OverlaySize,
    Platform, QualityPreset,
};
use crate::hardware::{list_capturable_windows, HardwareInfo, WindowInfo};
use crate::preview::{PreviewParams, PreviewSurface};
use crate::streamer::{
    StreamEngine, StreamJobConfig, StreamSources, StreamState, StreamTarget, StreamTelemetry,
};
use std::cell::RefCell;
use std::mem::size_of;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use windows::core::{w, PCWSTR, PWSTR};
use windows::Win32::Foundation::{BOOL, COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_USE_IMMERSIVE_DARK_MODE};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreateBitmap, CreateFontW, CreatePen, CreateSolidBrush, DeleteObject, DrawTextW,
    EndPaint, FillRect, FrameRect, InvalidateRect, RoundRect, SelectObject, SetBkColor, SetBkMode,
    SetTextColor, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET, DEFAULT_PITCH,
    DT_CENTER, DT_END_ELLIPSIS, DT_LEFT, DT_SINGLELINE, DT_VCENTER, FF_SWISS, FW_BOLD,
    FW_NORMAL, FW_SEMIBOLD, HBRUSH, HDC, HFONT, HGDIOBJ, OUT_DEFAULT_PRECIS, PAINTSTRUCT,
    PS_SOLID, TRANSPARENT,
};
use windows::Win32::System::Diagnostics::Debug::Beep;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::Dialogs::{
    GetOpenFileNameW, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR, OFN_PATHMUSTEXIST, OPENFILENAMEW,
};
use windows::Win32::UI::Controls::{
    InitCommonControlsEx, DRAWITEMSTRUCT, ICC_BAR_CLASSES, ICC_STANDARD_CLASSES,
    INITCOMMONCONTROLSEX, TBM_SETPOS, TBM_SETRANGE, TBS_HORZ, TBS_NOTICKS,
};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    RegisterHotKey, UnregisterHotKey, HOT_KEY_MODIFIERS, VK_F10, VK_F9,
};
use windows::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY,
    NOTIFYICONDATAW, NOTIFY_ICON_DATA_FLAGS,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreateIconIndirect, CreatePopupMenu, CreateWindowExW, DefWindowProcW,
    DestroyIcon, DestroyMenu, DestroyWindow, DispatchMessageW, GetCursorPos, GetMessageW,
    GetSystemMetrics, GetWindowTextLengthW, GetWindowTextW, KillTimer, MessageBoxW,
    PostQuitMessage, RegisterClassW, SendMessageW, SetForegroundWindow, SetTimer, SetWindowPos,
    SetWindowTextW, ShowWindow, TrackPopupMenu, TranslateMessage, BM_GETCHECK, BM_SETCHECK,
    BS_AUTOCHECKBOX, BS_OWNERDRAW, BS_PUSHBUTTON, CBN_SELCHANGE, CBS_DROPDOWNLIST,
    CBS_HASSTRINGS, CB_ADDSTRING, CB_GETCURSEL, CB_RESETCONTENT, CB_SETCURSEL, CS_HREDRAW,
    CS_VREDRAW, ES_AUTOHSCROLL, ES_PASSWORD, HICON, HMENU, ICONINFO, MB_ICONERROR, MB_OK,
    MF_SEPARATOR, MF_STRING, MSG, SM_CXSCREEN, SM_CYSCREEN, SWP_NOZORDER, SW_HIDE, SW_RESTORE,
    SW_SHOW, TPM_BOTTOMALIGN, TPM_RIGHTBUTTON, WINDOW_EX_STYLE, WINDOW_STYLE, WM_APP, WM_CLOSE,
    WM_COMMAND, WM_CREATE, WM_CTLCOLORBTN, WM_CTLCOLOREDIT, WM_CTLCOLORLISTBOX,
    WM_CTLCOLORSTATIC, WM_DESTROY, WM_DRAWITEM, WM_HOTKEY, WM_HSCROLL, WM_LBUTTONDBLCLK,
    WM_LBUTTONUP, WM_PAINT, WM_RBUTTONUP, WM_SETFONT, WM_SIZE, WM_TIMER, WNDCLASSW, WS_BORDER,
    WS_CAPTION, WS_CHILD, WS_CLIPCHILDREN, WS_MINIMIZEBOX, WS_SYSMENU, WS_TABSTOP, WS_VISIBLE,
    WS_VSCROLL,
};

const TBM_GETPOS: u32 = 0x0400;
const EM_SETPASSWORDCHAR: u32 = 0x00CC;
const SS_LEFT: u32 = 0x0000;

// Palette (Dark Slate Studio)
const COL_BG: COLORREF = COLORREF(0x001C_1613); // #13161C (BGR)
const COL_CARD: COLORREF = COLORREF(0x002B_211C); // #1C212B
const COL_VIEWPORT: COLORREF = COLORREF(0x0014_100D); // #0D1014
const COL_INPUT: COLORREF = COLORREF(0x0036_2A24); // #242A36
const COL_BORDER: COLORREF = COLORREF(0x0046_362E); // #2E3646
const COL_TEXT: COLORREF = COLORREF(0x00F9_F5F1); // #F1F5F9
const COL_MUTED: COLORREF = COLORREF(0x00B8_A394); // #94A3B8
const COL_BLUE: COLORREF = COLORREF(0x00F6_823B); // #3B82F6
const COL_RED: COLORREF = COLORREF(0x0044_44EF); // #EF4444
const COL_GREEN: COLORREF = COLORREF(0x0081_B910); // #10B981
const COL_AMBER: COLORREF = COLORREF(0x000B_9EF5); // #F59E0B
const COL_BTN_SEC: COLORREF = COLORREF(0x003D_312A); // #2A313D

// Control IDs
const ID_BTN_PREVIEW_TOGGLE: i32 = 100;
// Sources (Left)
const ID_COMBO_CAP_MODE: i32 = 101;
const ID_COMBO_CAP_TARGET: i32 = 102;
const ID_BTN_REFRESH_SRC: i32 = 103;
const ID_CHK_WEBCAM: i32 = 104;
const ID_COMBO_WEBCAM: i32 = 105;
const ID_COMBO_WEBCAM_POS: i32 = 106;
const ID_COMBO_WEBCAM_SIZE: i32 = 107;
const ID_CHK_IMAGE: i32 = 108;
const ID_BTN_BROWSE_PNG: i32 = 109;
const ID_BTN_CLEAR_PNG: i32 = 110;
const ID_LBL_PNG_NAME: i32 = 111;
const ID_COMBO_IMG_POS: i32 = 112;
const ID_COMBO_IMG_SIZE: i32 = 113;
// Audio & Stream (Right)
const ID_CHK_GAME_AUDIO: i32 = 120;
const ID_SLIDER_GAME: i32 = 121;
const ID_LBL_GAME_PCT: i32 = 122;
const ID_CHK_MIC_AUDIO: i32 = 123;
const ID_SLIDER_MIC: i32 = 124;
const ID_LBL_MIC_PCT: i32 = 125;
const ID_COMBO_MIC_DEV: i32 = 126;
const ID_CHK_NOISE_GATE: i32 = 127;
const ID_COMBO_PLATFORM: i32 = 128;
const ID_EDIT_KEY: i32 = 129;
const ID_BTN_SHOW_KEY: i32 = 130;
const ID_EDIT_URL: i32 = 131;
const ID_COMBO_QUALITY: i32 = 132;
const ID_COMBO_ENCODER: i32 = 133;
const ID_COMBO_ASPECT: i32 = 134;
// Bottom bar
const ID_CHK_TRAY: i32 = 140;
const ID_CHK_BEEP: i32 = 141;
const ID_CHK_CURSOR: i32 = 142;
const ID_CHK_RECONNECT: i32 = 143;
const ID_BTN_GO_LIVE: i32 = 144;
const ID_BTN_TEST: i32 = 145;
const ID_LBL_STATUS: i32 = 146;

// Tray menu IDs
const ID_TRAY_SHOW: usize = 501;
const ID_TRAY_TOGGLE_LIVE: usize = 502;
const ID_TRAY_TOGGLE_MIC: usize = 503;
const ID_TRAY_QUIT: usize = 504;

// Custom messages, timers, hotkeys
const WM_TRAY_ICON: u32 = WM_APP + 1;
const TIMER_TELEMETRY: usize = 1;
const TIMER_PREVIEW: usize = 2;
const PREVIEW_INTERVAL_MS: u32 = 90; // ~11 FPS smooth preview, 0% load when paused/in tray
const HOTKEY_LIVE: i32 = 1;
const HOTKEY_MIC: i32 = 2;
const SIZE_MINIMIZED: usize = 1;

const BASE_WIN_W: i32 = 716;
const BASE_WIN_H: i32 = 736;

thread_local! {
    static UI_STYLE: RefCell<Option<UiStyle>> = const { RefCell::new(None) };
    static APP_STATE: RefCell<Option<AppUi>> = const { RefCell::new(None) };
}

struct UiStyle {
    brush_bg: HBRUSH,
    brush_card: HBRUSH,
    brush_viewport: HBRUSH,
    brush_input: HBRUSH,
    brush_border: HBRUSH,
    font_title: HFONT,
    font_section: HFONT,
    font_body: HFONT,
    font_small: HFONT,
    font_btn: HFONT,
    icon_ready: HICON,
    icon_live: HICON,
    icon_test: HICON,
    lbl_status: HWND,
    lbl_png_name: HWND,
    btn_live_active: AtomicBool,
    btn_test_active: AtomicBool,
    preview_active: AtomicBool,
}

impl Drop for UiStyle {
    fn drop(&mut self) {
        unsafe {
            let _ = DeleteObject(HGDIOBJ(self.brush_bg.0));
            let _ = DeleteObject(HGDIOBJ(self.brush_card.0));
            let _ = DeleteObject(HGDIOBJ(self.brush_viewport.0));
            let _ = DeleteObject(HGDIOBJ(self.brush_input.0));
            let _ = DeleteObject(HGDIOBJ(self.brush_border.0));
            let _ = DeleteObject(HGDIOBJ(self.font_title.0));
            let _ = DeleteObject(HGDIOBJ(self.font_section.0));
            let _ = DeleteObject(HGDIOBJ(self.font_body.0));
            let _ = DeleteObject(HGDIOBJ(self.font_small.0));
            let _ = DeleteObject(HGDIOBJ(self.font_btn.0));
            let _ = DestroyIcon(self.icon_ready);
            let _ = DestroyIcon(self.icon_live);
            let _ = DestroyIcon(self.icon_test);
        }
    }
}

struct Controls {
    btn_preview_toggle: HWND,
    combo_cap_mode: HWND,
    combo_cap_target: HWND,
    chk_webcam: HWND,
    combo_webcam: HWND,
    combo_webcam_pos: HWND,
    combo_webcam_size: HWND,
    chk_image: HWND,
    lbl_png_name: HWND,
    combo_img_pos: HWND,
    combo_img_size: HWND,
    chk_game: HWND,
    slider_game: HWND,
    lbl_game_pct: HWND,
    chk_mic: HWND,
    slider_mic: HWND,
    lbl_mic_pct: HWND,
    combo_mic_dev: HWND,
    chk_noise_gate: HWND,
    combo_platform: HWND,
    edit_key: HWND,
    btn_show_key: HWND,
    edit_url: HWND,
    combo_quality: HWND,
    combo_encoder: HWND,
    combo_aspect: HWND,
    chk_tray: HWND,
    chk_beep: HWND,
    chk_cursor: HWND,
    chk_reconnect: HWND,
    btn_go_live: HWND,
    btn_test: HWND,
    lbl_status: HWND,
}

#[derive(Default)]
struct DeferredUi {
    set_texts: Vec<(HWND, String)>,
    set_checks: Vec<(HWND, bool)>,
    repaint_rects: Vec<RECT>,
    repaint_hwnds: Vec<HWND>,
    repopulate_targets: Option<(HWND, Vec<String>, usize)>,
    error_popup: Option<String>,
    hide_to_tray: bool,
    restore_from_tray: bool,
    set_preview_timer: Option<bool>,
    tray_tip: Option<(String, Option<u8>)>,
    destroy_window: bool,
}

impl DeferredUi {
    fn apply(self, main_hwnd: HWND) {
        unsafe {
            if let Some((combo, items, sel)) = self.repopulate_targets {
                let _ = SendMessageW(combo, CB_RESETCONTENT, WPARAM(0), LPARAM(0));
                for item in &items {
                    combo_add(combo, item);
                }
                if !items.is_empty() {
                    combo_set_sel(combo, sel.min(items.len() - 1));
                }
            }
            for (h, checked) in self.set_checks {
                set_checked(h, checked);
            }
            for (h, text) in self.set_texts {
                set_window_text(h, &text);
            }
            for rc in self.repaint_rects {
                let _ = InvalidateRect(main_hwnd, Some(&rc), false);
            }
            for h in self.repaint_hwnds {
                let _ = InvalidateRect(h, None, false);
            }
            if let Some((tip, new_icon_state)) = self.tray_tip {
                update_tray_icon(main_hwnd, &tip, new_icon_state);
            }
            if let Some(enable) = self.set_preview_timer {
                if enable {
                    let _ = SetTimer(main_hwnd, TIMER_PREVIEW, PREVIEW_INTERVAL_MS, None);
                } else {
                    let _ = KillTimer(main_hwnd, TIMER_PREVIEW);
                }
            }
            if self.hide_to_tray {
                let _ = KillTimer(main_hwnd, TIMER_PREVIEW);
                let _ = ShowWindow(main_hwnd, SW_HIDE);
                let _ = SetTimer(main_hwnd, TIMER_TELEMETRY, 1500, None);
            }
            if self.restore_from_tray {
                let _ = SetTimer(main_hwnd, TIMER_TELEMETRY, 250, None);
                let _ = ShowWindow(main_hwnd, SW_RESTORE);
                let _ = ShowWindow(main_hwnd, SW_SHOW);
                let _ = SetForegroundWindow(main_hwnd);
            }
            if let Some(err) = self.error_popup {
                let wide_msg = to_wide(&err);
                MessageBoxW(
                    main_hwnd,
                    PCWSTR(wide_msg.as_ptr()),
                    w!("StreamFry"),
                    MB_OK | MB_ICONERROR,
                );
            }
            if self.destroy_window {
                let _ = DestroyWindow(main_hwnd);
            }
        }
    }
}

struct AppUi {
    dpi: u32,
    ctrls: Controls,
    config: AppConfig,
    hardware: HardwareInfo,
    windows: Vec<WindowInfo>,
    mics: Vec<AudioDevice>,
    audio_controls: Arc<AudioControls>,
    engine: StreamEngine,
    preview: Option<PreviewSurface>,
    telemetry: StreamTelemetry,
    key_visible: bool,
    in_tray: bool,
    tray_added: bool,
    last_tray_state: u8,
    last_live_label: String,
    last_test_label: String,
    last_status_label: String,
    quitting: bool,
}

impl AppUi {
    fn s(&self, px: i32) -> i32 {
        (px * self.dpi as i32 + 48) / 96
    }

    fn header_rect(&self) -> RECT {
        RECT {
            left: self.s(14),
            top: self.s(10),
            right: self.s(686),
            bottom: self.s(84),
        }
    }

    fn viewport_rect(&self) -> RECT {
        RECT {
            left: self.s(24),
            top: self.s(124),
            right: self.s(676),
            bottom: self.s(332),
        }
    }

    fn preview_canvas_rect(&self) -> RECT {
        // Exact 16:9 centered inside the viewport (368 x 207)
        RECT {
            left: self.s(166),
            top: self.s(125),
            right: self.s(534),
            bottom: self.s(332),
        }
    }

    fn game_meter_rect(&self) -> RECT {
        RECT {
            left: self.s(606),
            top: self.s(382),
            right: self.s(676),
            bottom: self.s(394),
        }
    }

    fn mic_meter_rect(&self) -> RECT {
        RECT {
            left: self.s(606),
            top: self.s(410),
            right: self.s(676),
            bottom: self.s(422),
        }
    }

    fn selected_window_info(&self) -> Option<&WindowInfo> {
        let idx = combo_get_sel(self.ctrls.combo_cap_target);
        self.windows.get(idx)
    }

    fn sync_config_from_ui(&mut self) {
        let p = self.config.platform;
        let url = get_window_text(self.ctrls.edit_url);
        let key = get_window_text(self.ctrls.edit_key);
        self.config.set_ingest_url(p, url);
        self.config.set_stream_key(p, &key);

        self.config.capture_mode = CaptureMode::from_index(combo_get_sel(self.ctrls.combo_cap_mode));
        let target_idx = combo_get_sel(self.ctrls.combo_cap_target);
        match self.config.capture_mode {
            CaptureMode::Display => {
                self.config.display_index = target_idx as u32;
            }
            CaptureMode::Window => {
                self.config.window_title = self.windows.get(target_idx).map(|w| w.title.clone());
            }
        }

        self.config.webcam_enabled = is_checked(self.ctrls.chk_webcam);
        let cam_idx = combo_get_sel(self.ctrls.combo_webcam);
        self.config.webcam_name = self.hardware.webcams.get(cam_idx).cloned();
        self.config.webcam_corner =
            OverlayCorner::from_pip_index(combo_get_sel(self.ctrls.combo_webcam_pos));
        self.config.webcam_size =
            OverlaySize::from_index(combo_get_sel(self.ctrls.combo_webcam_size));

        self.config.image_overlay_enabled = is_checked(self.ctrls.chk_image);
        self.config.image_overlay_corner =
            OverlayCorner::from_image_index(combo_get_sel(self.ctrls.combo_img_pos));
        self.config.image_overlay_size =
            OverlaySize::from_index(combo_get_sel(self.ctrls.combo_img_size));

        self.config.quality = QualityPreset::from_index(combo_get_sel(self.ctrls.combo_quality));
        self.config.aspect_mode = AspectMode::from_index(combo_get_sel(self.ctrls.combo_aspect));
        self.config.encoder = EncoderKind::from_index(combo_get_sel(self.ctrls.combo_encoder));

        let m_idx = combo_get_sel(self.ctrls.combo_mic_dev);
        self.config.mic_device_id = if m_idx == 0 {
            None
        } else {
            self.mics.get(m_idx - 1).map(|d| d.id.clone())
        };

        self.config.game_audio_enabled = is_checked(self.ctrls.chk_game);
        self.config.game_volume_pct = trackbar_pos(self.ctrls.slider_game);
        self.config.mic_enabled = is_checked(self.ctrls.chk_mic);
        self.config.mic_volume_pct = trackbar_pos(self.ctrls.slider_mic);
        self.config.mic_noise_gate = is_checked(self.ctrls.chk_noise_gate);
        self.config.minimize_to_tray = is_checked(self.ctrls.chk_tray);
        self.config.beep_on_hotkey = is_checked(self.ctrls.chk_beep);
        self.config.draw_mouse = is_checked(self.ctrls.chk_cursor);
        self.config.auto_reconnect = is_checked(self.ctrls.chk_reconnect);

        self.push_audio_atomics();
    }

    fn build_stream_sources(&self) -> StreamSources {
        let display = self.hardware.display_by_index(self.config.display_index);
        StreamSources {
            capture_mode: self.config.capture_mode,
            display,
            window_title: self.config.window_title.clone(),
            webcam_enabled: self.config.webcam_enabled,
            webcam_name: self.config.webcam_name.clone(),
            webcam_corner: self.config.webcam_corner,
            webcam_size: self.config.webcam_size,
            image_enabled: self.config.image_overlay_enabled,
            image_path: self.config.image_overlay_path.as_ref().map(PathBuf::from),
            image_corner: self.config.image_overlay_corner,
            image_size: self.config.image_overlay_size,
        }
    }

    fn push_audio_atomics(&self) {
        self.audio_controls
            .game_enabled
            .store(self.config.game_audio_enabled, Ordering::Relaxed);
        self.audio_controls
            .game_volume_pct
            .store(self.config.game_volume_pct, Ordering::Relaxed);
        self.audio_controls
            .mic_enabled
            .store(self.config.mic_enabled, Ordering::Relaxed);
        self.audio_controls
            .mic_volume_pct
            .store(self.config.mic_volume_pct, Ordering::Relaxed);
        self.audio_controls
            .mic_noise_gate
            .store(self.config.mic_noise_gate, Ordering::Relaxed);
    }

    fn load_platform_fields(&mut self, platform: Platform, ui: &mut DeferredUi) {
        self.config.platform = platform;
        let url = self.config.ingest_url(platform);
        let key = self.config.get_stream_key(platform);
        ui.set_texts.push((self.ctrls.edit_url, url));
        ui.set_texts.push((self.ctrls.edit_key, key));
    }

    fn prepare_target_dropdown(&mut self, main_hwnd: HWND, ui: &mut DeferredUi) {
        match self.config.capture_mode {
            CaptureMode::Display => {
                let items: Vec<String> = self
                    .hardware
                    .displays
                    .iter()
                    .map(|d| d.name.clone())
                    .collect();
                let sel = (self.config.display_index as usize).min(items.len().saturating_sub(1));
                ui.repopulate_targets = Some((self.ctrls.combo_cap_target, items, sel));
            }
            CaptureMode::Window => {
                self.windows = list_capturable_windows(main_hwnd);
                let items: Vec<String> = if self.windows.is_empty() {
                    vec!["(No capturable windows found — click Refresh)".into()]
                } else {
                    self.windows.iter().map(|w| w.title.clone()).collect()
                };
                let sel = self
                    .config
                    .window_title
                    .as_deref()
                    .and_then(|saved| self.windows.iter().position(|w| w.title == saved))
                    .unwrap_or(0);
                if let Some(w) = self.windows.get(sel) {
                    self.config.window_title = Some(w.title.clone());
                }
                ui.repopulate_targets = Some((self.ctrls.combo_cap_target, items, sel));
            }
        }
    }

    fn update_preview_frame(&mut self, label_font: HFONT) {
        if !self.config.preview_enabled || self.in_tray {
            return;
        }
        let disp = self.hardware.display_by_index(self.config.display_index);
        let win_hwnd = if self.config.capture_mode == CaptureMode::Window {
            self.selected_window_info().map(|w| w.hwnd)
        } else {
            None
        };
        let params = PreviewParams {
            capture_mode: self.config.capture_mode,
            display: &disp,
            window_hwnd: win_hwnd,
            aspect_mode: self.config.aspect_mode,
            webcam_enabled: self.config.webcam_enabled,
            webcam_name: self.config.webcam_name.as_deref(),
            webcam_corner: self.config.webcam_corner,
            webcam_size: self.config.webcam_size,
            image_enabled: self.config.image_overlay_enabled,
            image_path: self.config.image_overlay_path.as_deref(),
            image_corner: self.config.image_overlay_corner,
            image_size: self.config.image_overlay_size,
        };
        if let Some(ref mut surf) = self.preview {
            surf.update_frame(&params, label_font);
        }
    }

    fn toggle_live_stream(&mut self, from_hotkey: bool, ui: &mut DeferredUi) {
        if self.engine.is_active() {
            self.engine.stop();
            if from_hotkey && self.config.beep_on_hotkey {
                play_beep(440, 90);
            }
            self.collect_telemetry_updates(ui);
            return;
        }

        self.sync_config_from_ui();
        let _ = self.config.save();

        let Some(ffmpeg_path) = self.hardware.ffmpeg_path.clone() else {
            let msg = "FFmpeg was not found in PATH or beside streamfry.exe.\nInstall via: winget install Gyan.FFmpeg";
            ui.set_texts.push((self.ctrls.lbl_status, msg.to_string()));
            self.last_status_label = msg.to_string();
            ui.error_popup = Some(msg.to_string());
            return;
        };

        let ingest = self.config.ingest_url(self.config.platform);
        let key = self.config.get_stream_key(self.config.platform);
        let publish_url = match build_publish_url(&ingest, &key) {
            Ok(u) => u,
            Err(msg) => {
                if from_hotkey && self.config.beep_on_hotkey {
                    play_beep(280, 150);
                }
                ui.set_texts.push((self.ctrls.lbl_status, msg.clone()));
                self.last_status_label = msg.clone();
                if !self.in_tray {
                    ui.error_popup = Some(msg);
                }
                return;
            }
        };

        let resolved_encoder = self.hardware.resolve_encoder(self.config.encoder);
        let job = StreamJobConfig {
            ffmpeg_path,
            encoder: resolved_encoder,
            quality: self.config.quality,
            aspect_mode: self.config.aspect_mode,
            draw_mouse: self.config.draw_mouse,
            auto_reconnect: self.config.auto_reconnect,
            mic_device_id: self.config.mic_device_id.clone(),
            sources: self.build_stream_sources(),
            target: StreamTarget::Live {
                publish_url,
                secret_key: key,
                platform_label: self.config.platform.label().to_string(),
            },
        };

        if let Err(e) = self.engine.start(job, Arc::clone(&self.audio_controls)) {
            ui.set_texts.push((self.ctrls.lbl_status, e.clone()));
            self.last_status_label = e.clone();
            ui.error_popup = Some(e);
            return;
        }

        if from_hotkey && self.config.beep_on_hotkey {
            play_beep(880, 80);
        }
        self.collect_telemetry_updates(ui);
    }

    fn toggle_local_test(&mut self, ui: &mut DeferredUi) {
        if self.engine.is_active() {
            self.engine.stop();
            self.collect_telemetry_updates(ui);
            return;
        }

        self.sync_config_from_ui();
        let _ = self.config.save();

        let Some(ffmpeg_path) = self.hardware.ffmpeg_path.clone() else {
            let msg = "FFmpeg not found. Install via: winget install Gyan.FFmpeg";
            ui.error_popup = Some(msg.to_string());
            return;
        };

        let out_mp4 = default_test_clip_path();
        let resolved_encoder = self.hardware.resolve_encoder(self.config.encoder);
        let job = StreamJobConfig {
            ffmpeg_path,
            encoder: resolved_encoder,
            quality: self.config.quality,
            aspect_mode: self.config.aspect_mode,
            draw_mouse: self.config.draw_mouse,
            auto_reconnect: false,
            mic_device_id: self.config.mic_device_id.clone(),
            sources: self.build_stream_sources(),
            target: StreamTarget::LocalTest {
                save_mp4: Some(out_mp4),
            },
        };

        if let Err(e) = self.engine.start(job, Arc::clone(&self.audio_controls)) {
            ui.error_popup = Some(e);
            return;
        }
        self.collect_telemetry_updates(ui);
    }

    fn toggle_mic_mute(&mut self, from_hotkey: bool, ui: &mut DeferredUi) {
        let next = !self.config.mic_enabled;
        self.config.mic_enabled = next;
        ui.set_checks.push((self.ctrls.chk_mic, next));
        self.push_audio_atomics();
        let _ = self.config.save();

        if from_hotkey && self.config.beep_on_hotkey {
            play_beep(if next { 740 } else { 360 }, 65);
        }
        let msg = if next {
            "Microphone unmuted (F10)"
        } else {
            "Microphone MUTED (F10)"
        };
        if self.last_status_label != msg {
            self.last_status_label = msg.to_string();
            ui.set_texts.push((self.ctrls.lbl_status, msg.to_string()));
        }
    }

    fn collect_telemetry_updates(&mut self, ui: &mut DeferredUi) {
        self.telemetry = self.engine.snapshot();

        let active = self.engine.is_active();
        let is_testing = matches!(self.telemetry.state, StreamState::Testing);
        let live_btn_red = active && !is_testing;

        UI_STYLE.with(|s| {
            if let Ok(b) = s.try_borrow() {
                if let Some(st) = b.as_ref() {
                    st.btn_live_active.store(live_btn_red, Ordering::Relaxed);
                    st.btn_test_active.store(is_testing, Ordering::Relaxed);
                    st.preview_active
                        .store(self.config.preview_enabled, Ordering::Relaxed);
                }
            }
        });

        let live_lbl = if live_btn_red {
            "STOP STREAM (F9)"
        } else {
            "GO LIVE (F9)"
        };
        if self.last_live_label != live_lbl {
            self.last_live_label = live_lbl.to_string();
            ui.set_texts
                .push((self.ctrls.btn_go_live, live_lbl.to_string()));
            ui.repaint_hwnds.push(self.ctrls.btn_go_live);
        }

        let test_lbl = if is_testing {
            "STOP LOCAL TEST"
        } else {
            "Local Test Clip (No Upload)"
        };
        if self.last_test_label != test_lbl {
            self.last_test_label = test_lbl.to_string();
            ui.set_texts
                .push((self.ctrls.btn_test, test_lbl.to_string()));
            ui.repaint_hwnds.push(self.ctrls.btn_test);
        }

        if self.last_status_label != self.telemetry.last_message {
            self.last_status_label = self.telemetry.last_message.clone();
            ui.set_texts
                .push((self.ctrls.lbl_status, self.telemetry.last_message.clone()));
        }

        if self.tray_added {
            let (state_code, status_prefix) = match &self.telemetry.state {
                StreamState::Live => (1u8, "LIVE"),
                StreamState::Testing => (2u8, "TEST"),
                StreamState::Starting | StreamState::Reconnecting => (2u8, "CONN"),
                StreamState::Error(_) => (3u8, "ERR"),
                StreamState::Idle => (0u8, "READY"),
            };

            let tip = if matches!(
                self.telemetry.state,
                StreamState::Live | StreamState::Testing
            ) {
                format!(
                    "StreamFry {status_prefix} | {} | {:.0} fps | {:.0} kbps | {:.0} MB",
                    format_uptime(self.telemetry.elapsed_secs),
                    self.telemetry.fps,
                    self.telemetry.bitrate_kbps,
                    self.telemetry.total_ram_mb
                )
            } else {
                format!(
                    "StreamFry ({status_prefix}) | RAM {:.0} MB | F9=Live F10=Mic",
                    self.telemetry.total_ram_mb
                )
            };

            let icon_change = if state_code != self.last_tray_state {
                self.last_tray_state = state_code;
                Some(state_code)
            } else {
                None
            };
            ui.tray_tip = Some((tip, icon_change));
        }

        if !self.in_tray {
            ui.repaint_rects.push(self.header_rect());
            ui.repaint_rects.push(self.game_meter_rect());
            ui.repaint_rects.push(self.mic_meter_rect());
        }
    }
}

pub fn run_app() {
    unsafe {
        let icc = INITCOMMONCONTROLSEX {
            dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32,
            dwICC: ICC_BAR_CLASSES | ICC_STANDARD_CLASSES,
        };
        let _ = InitCommonControlsEx(&icc);

        let hinstance = GetModuleHandleW(None).unwrap_or_default();
        let class_name = w!("StreamFryMainWindow");
        let app_icon = create_dot_icon(0x10, 0xB9, 0x81);

        let wc = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(wnd_proc),
            hInstance: hinstance.into(),
            hIcon: app_icon,
            hbrBackground: CreateSolidBrush(COL_BG),
            lpszClassName: class_name,
            ..Default::default()
        };
        RegisterClassW(&wc);

        let scr_w = GetSystemMetrics(SM_CXSCREEN);
        let scr_h = GetSystemMetrics(SM_CYSCREEN);
        let x = ((scr_w - BASE_WIN_W) / 2).max(20);
        let y = ((scr_h - BASE_WIN_H) / 2).max(16);

        let style = WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_CLIPCHILDREN | WS_VISIBLE;
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            class_name,
            w!("StreamFry — Zero-Bloat Gameplay Studio"),
            style,
            x,
            y,
            BASE_WIN_W,
            BASE_WIN_H,
            None,
            None,
            hinstance,
            None,
        )
        .expect("CreateWindowExW failed");

        let dark = BOOL(1);
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            &dark as *const _ as *const _,
            size_of::<BOOL>() as u32,
        );

        let dpi = GetDpiForWindow(hwnd).max(96);
        let scaled_w = (BASE_WIN_W * dpi as i32 + 48) / 96;
        let scaled_h = (BASE_WIN_H * dpi as i32 + 48) / 96;
        let cx = ((scr_w - scaled_w) / 2).max(12);
        let cy = ((scr_h - scaled_h) / 2).max(12);
        let _ = SetWindowPos(hwnd, None, cx, cy, scaled_w, scaled_h, SWP_NOZORDER);
        let _ = InvalidateRect(hwnd, None, true);

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        let _ = DestroyIcon(app_icon);
    }
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_CREATE => {
            init_ui(hwnd);
            LRESULT(0)
        }
        WM_PAINT => {
            paint_window(hwnd);
            LRESULT(0)
        }
        WM_CTLCOLORSTATIC | WM_CTLCOLORBTN => {
            let hdc = HDC(wparam.0 as *mut _);
            let ctrl = HWND(lparam.0 as *mut _);
            SetBkMode(hdc, TRANSPARENT);
            let brush = UI_STYLE.with(|cell| {
                if let Ok(borrow) = cell.try_borrow() {
                    if let Some(st) = borrow.as_ref() {
                        if ctrl == st.lbl_status {
                            SetTextColor(hdc, COL_MUTED);
                            return st.brush_bg;
                        }
                        if ctrl == st.lbl_png_name {
                            SetTextColor(hdc, COL_MUTED);
                            SetBkColor(hdc, COL_CARD);
                            return st.brush_card;
                        }
                        SetTextColor(hdc, COL_TEXT);
                        SetBkColor(hdc, COL_CARD);
                        return st.brush_card;
                    }
                }
                HBRUSH::default()
            });
            LRESULT(brush.0 as isize)
        }
        WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX => {
            let hdc = HDC(wparam.0 as *mut _);
            SetTextColor(hdc, COL_TEXT);
            SetBkColor(hdc, COL_INPUT);
            let brush = UI_STYLE.with(|cell| {
                cell.try_borrow()
                    .ok()
                    .and_then(|b| b.as_ref().map(|s| s.brush_input))
                    .unwrap_or_default()
            });
            LRESULT(brush.0 as isize)
        }
        WM_DRAWITEM => {
            let dis = &*(lparam.0 as *const DRAWITEMSTRUCT);
            draw_owner_button(dis);
            LRESULT(1)
        }
        WM_HSCROLL => {
            let mut ui = DeferredUi::default();
            APP_STATE.with(|cell| {
                if let Ok(mut borrow) = cell.try_borrow_mut() {
                    if let Some(app) = borrow.as_mut() {
                        let g_pct = trackbar_pos(app.ctrls.slider_game);
                        let m_pct = trackbar_pos(app.ctrls.slider_mic);
                        if app.config.game_volume_pct != g_pct {
                            app.config.game_volume_pct = g_pct;
                            ui.set_texts
                                .push((app.ctrls.lbl_game_pct, format!("{g_pct}%")));
                        }
                        if app.config.mic_volume_pct != m_pct {
                            app.config.mic_volume_pct = m_pct;
                            ui.set_texts
                                .push((app.ctrls.lbl_mic_pct, format!("{m_pct}%")));
                        }
                        app.push_audio_atomics();
                    }
                }
            });
            ui.apply(hwnd);
            LRESULT(0)
        }
        WM_COMMAND => {
            let id = (wparam.0 & 0xFFFF) as i32;
            let notif = ((wparam.0 >> 16) & 0xFFFF) as u32;
            handle_command(hwnd, id, notif);
            LRESULT(0)
        }
        WM_HOTKEY => {
            let id = wparam.0 as i32;
            let mut ui = DeferredUi::default();
            APP_STATE.with(|cell| {
                if let Ok(mut borrow) = cell.try_borrow_mut() {
                    if let Some(app) = borrow.as_mut() {
                        match id {
                            HOTKEY_LIVE => app.toggle_live_stream(true, &mut ui),
                            HOTKEY_MIC => app.toggle_mic_mute(true, &mut ui),
                            _ => {}
                        }
                    }
                }
            });
            ui.apply(hwnd);
            LRESULT(0)
        }
        WM_TIMER => {
            if wparam.0 == TIMER_TELEMETRY {
                let mut ui = DeferredUi::default();
                APP_STATE.with(|cell| {
                    if let Ok(mut borrow) = cell.try_borrow_mut() {
                        if let Some(app) = borrow.as_mut() {
                            app.collect_telemetry_updates(&mut ui);
                        }
                    }
                });
                ui.apply(hwnd);
            } else if wparam.0 == TIMER_PREVIEW {
                let label_font = UI_STYLE.with(|c| {
                    c.try_borrow()
                        .ok()
                        .and_then(|b| b.as_ref().map(|s| s.font_small))
                        .unwrap_or_default()
                });
                let mut repaint_rc: Option<RECT> = None;
                APP_STATE.with(|cell| {
                    if let Ok(mut borrow) = cell.try_borrow_mut() {
                        if let Some(app) = borrow.as_mut() {
                            if app.config.preview_enabled && !app.in_tray {
                                app.update_preview_frame(label_font);
                                repaint_rc = Some(app.preview_canvas_rect());
                            }
                        }
                    }
                });
                if let Some(rc) = repaint_rc {
                    let _ = InvalidateRect(hwnd, Some(&rc), false);
                }
            }
            LRESULT(0)
        }
        WM_SIZE => {
            if wparam.0 == SIZE_MINIMIZED {
                let mut ui = DeferredUi::default();
                APP_STATE.with(|cell| {
                    if let Ok(mut borrow) = cell.try_borrow_mut() {
                        if let Some(app) = borrow.as_mut() {
                            if app.config.minimize_to_tray && !app.in_tray {
                                app.in_tray = true;
                                ui.hide_to_tray = true;
                            }
                        }
                    }
                });
                ui.apply(hwnd);
            }
            LRESULT(0)
        }
        WM_TRAY_ICON => {
            let ev = (lparam.0 & 0xFFFF) as u32;
            if ev == WM_LBUTTONDBLCLK || ev == WM_LBUTTONUP {
                let mut ui = DeferredUi::default();
                APP_STATE.with(|cell| {
                    if let Ok(mut borrow) = cell.try_borrow_mut() {
                        if let Some(app) = borrow.as_mut() {
                            app.in_tray = false;
                            ui.restore_from_tray = true;
                            ui.set_preview_timer = Some(app.config.preview_enabled);
                            app.collect_telemetry_updates(&mut ui);
                        }
                    }
                });
                ui.apply(hwnd);
            } else if ev == WM_RBUTTONUP {
                show_tray_menu(hwnd);
            }
            LRESULT(0)
        }
        WM_CLOSE => {
            let mut ui = DeferredUi::default();
            APP_STATE.with(|cell| {
                if let Ok(mut borrow) = cell.try_borrow_mut() {
                    if let Some(app) = borrow.as_mut() {
                        app.sync_config_from_ui();
                        let _ = app.config.save();
                        if app.config.minimize_to_tray && !app.quitting {
                            app.in_tray = true;
                            ui.hide_to_tray = true;
                        } else {
                            ui.destroy_window = true;
                        }
                    } else {
                        ui.destroy_window = true;
                    }
                }
            });
            ui.apply(hwnd);
            LRESULT(0)
        }
        WM_DESTROY => {
            let _ = KillTimer(hwnd, TIMER_TELEMETRY);
            let _ = KillTimer(hwnd, TIMER_PREVIEW);
            let _ = UnregisterHotKey(hwnd, HOTKEY_LIVE);
            let _ = UnregisterHotKey(hwnd, HOTKEY_MIC);

            APP_STATE.with(|cell| {
                if let Some(mut app) = cell.borrow_mut().take() {
                    app.sync_config_from_ui();
                    let _ = app.config.save();
                    app.engine.stop();
                    if app.tray_added {
                        let mut nid = NOTIFYICONDATAW::default();
                        nid.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
                        nid.hWnd = hwnd;
                        nid.uID = 1;
                        let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
                    }
                }
            });
            UI_STYLE.with(|cell| {
                let _ = cell.borrow_mut().take();
            });

            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

unsafe fn init_ui(hwnd: HWND) {
    let dpi = GetDpiForWindow(hwnd).max(96);
    let s = |px: i32| (px * dpi as i32 + 48) / 96;

    let hardware = HardwareInfo::detect();
    let mut config = AppConfig::load();
    let mics = list_microphones();
    let windows = list_capturable_windows(hwnd);

    if config.webcam_name.is_none() {
        config.webcam_name = hardware.webcams.first().cloned();
    }

    let audio_controls = Arc::new(AudioControls::new(
        config.game_audio_enabled,
        config.game_volume_pct,
        config.mic_enabled,
        config.mic_volume_pct,
        config.mic_noise_gate,
    ));

    let f_title = make_font(s(18), FW_BOLD.0 as i32);
    let f_section = make_font(s(12), FW_SEMIBOLD.0 as i32);
    let f_body = make_font(s(13), FW_NORMAL.0 as i32);
    let f_small = make_font(s(12), FW_NORMAL.0 as i32);
    let f_btn = make_font(s(14), FW_BOLD.0 as i32);
    let icon_ready = create_dot_icon(0x10, 0xB9, 0x81);
    let icon_live = create_dot_icon(0xEF, 0x44, 0x44);
    let icon_test = create_dot_icon(0xF5, 0x9E, 0x0B);

    // --- Preview toggle button inside Preview card header ---
    let btn_preview_toggle = make_owner_btn(
        hwnd,
        if config.preview_enabled {
            "Pause Preview"
        } else {
            "Enable Preview"
        },
        s(562),
        s(96),
        s(114),
        s(22),
        ID_BTN_PREVIEW_TOGGLE,
        f_small,
    );

    // --- LEFT DOCK: SOURCES (x: 14..344, y: 348..604) ---
    let combo_cap_mode = make_combo(hwnd, s(26), s(376), s(306), s(140), ID_COMBO_CAP_MODE, f_small);
    for m in CaptureMode::ALL {
        combo_add(combo_cap_mode, m.label());
    }
    combo_set_sel(combo_cap_mode, config.capture_mode.to_index());

    let combo_cap_target = make_combo(hwnd, s(26), s(404), s(238), s(180), ID_COMBO_CAP_TARGET, f_small);
    match config.capture_mode {
        CaptureMode::Display => {
            for d in &hardware.displays {
                combo_add(combo_cap_target, &d.name);
            }
            combo_set_sel(
                combo_cap_target,
                (config.display_index as usize).min(hardware.displays.len().saturating_sub(1)),
            );
        }
        CaptureMode::Window => {
            if windows.is_empty() {
                combo_add(combo_cap_target, "(No capturable windows)");
                combo_set_sel(combo_cap_target, 0);
            } else {
                for w in &windows {
                    combo_add(combo_cap_target, &w.title);
                }
                let sel = config
                    .window_title
                    .as_deref()
                    .and_then(|t| windows.iter().position(|w| w.title == t))
                    .unwrap_or(0);
                combo_set_sel(combo_cap_target, sel);
            }
        }
    }
    let _btn_refresh = make_owner_btn(
        hwnd,
        "Refresh",
        s(270),
        s(403),
        s(62),
        s(24),
        ID_BTN_REFRESH_SRC,
        f_small,
    );

    // Webcam PiP controls
    let chk_webcam = make_checkbox(
        hwnd,
        "Webcam PiP",
        s(26),
        s(438),
        s(102),
        s(22),
        ID_CHK_WEBCAM,
        f_small,
        config.webcam_enabled,
    );
    let combo_webcam = make_combo(hwnd, s(132), s(436), s(200), s(160), ID_COMBO_WEBCAM, f_small);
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

    let combo_webcam_pos = make_combo(hwnd, s(26), s(464), s(156), s(140), ID_COMBO_WEBCAM_POS, f_small);
    for c in OverlayCorner::PIP_CORNERS {
        combo_add(combo_webcam_pos, c.label());
    }
    combo_set_sel(combo_webcam_pos, config.webcam_corner.to_pip_index());

    let combo_webcam_size = make_combo(hwnd, s(190), s(464), s(142), s(140), ID_COMBO_WEBCAM_SIZE, f_small);
    for sz in OverlaySize::ALL {
        combo_add(combo_webcam_size, &format!("Size: {}", sz.label()));
    }
    combo_set_sel(combo_webcam_size, config.webcam_size.to_index());

    // PNG Image / Logo / Border Overlay controls
    let chk_image = make_checkbox(
        hwnd,
        "PNG Overlay",
        s(26),
        s(502),
        s(104),
        s(22),
        ID_CHK_IMAGE,
        f_small,
        config.image_overlay_enabled,
    );
    let _btn_browse = make_owner_btn(
        hwnd,
        "Browse PNG",
        s(136),
        s(500),
        s(118),
        s(24),
        ID_BTN_BROWSE_PNG,
        f_small,
    );
    let _btn_clear = make_owner_btn(
        hwnd,
        "Clear",
        s(260),
        s(500),
        s(72),
        s(24),
        ID_BTN_CLEAR_PNG,
        f_small,
    );

    let png_display = format_png_label(config.image_overlay_path.as_deref());
    let lbl_png_name = make_label(
        hwnd,
        &png_display,
        s(28),
        s(529),
        s(304),
        s(18),
        f_small,
        ID_LBL_PNG_NAME,
    );

    let combo_img_pos = make_combo(hwnd, s(26), s(552), s(156), s(160), ID_COMBO_IMG_POS, f_small);
    for c in OverlayCorner::IMAGE_MODES {
        combo_add(combo_img_pos, c.label());
    }
    combo_set_sel(combo_img_pos, config.image_overlay_corner.to_image_index());

    let combo_img_size = make_combo(hwnd, s(190), s(552), s(142), s(140), ID_COMBO_IMG_SIZE, f_small);
    for sz in OverlaySize::ALL {
        combo_add(combo_img_size, &format!("Size: {}", sz.label()));
    }
    combo_set_sel(combo_img_size, config.image_overlay_size.to_index());

    // --- RIGHT DOCK: AUDIO MIXER & STREAM (x: 356..686, y: 348..604) ---
    let chk_game = make_checkbox(
        hwnd,
        "Game",
        s(366),
        s(378),
        s(66),
        s(22),
        ID_CHK_GAME_AUDIO,
        f_small,
        config.game_audio_enabled,
    );
    let slider_game = make_trackbar(
        hwnd,
        s(434),
        s(376),
        s(128),
        s(24),
        ID_SLIDER_GAME,
        config.game_volume_pct,
    );
    let lbl_game_pct = make_label(
        hwnd,
        &format!("{}%", config.game_volume_pct),
        s(564),
        s(379),
        s(38),
        s(18),
        f_small,
        ID_LBL_GAME_PCT,
    );

    let chk_mic = make_checkbox(
        hwnd,
        "Mic",
        s(366),
        s(406),
        s(66),
        s(22),
        ID_CHK_MIC_AUDIO,
        f_small,
        config.mic_enabled,
    );
    let slider_mic = make_trackbar(
        hwnd,
        s(434),
        s(404),
        s(128),
        s(24),
        ID_SLIDER_MIC,
        config.mic_volume_pct,
    );
    let lbl_mic_pct = make_label(
        hwnd,
        &format!("{}%", config.mic_volume_pct),
        s(564),
        s(407),
        s(38),
        s(18),
        f_small,
        ID_LBL_MIC_PCT,
    );

    let combo_mic_dev = make_combo(hwnd, s(366), s(432), s(216), s(180), ID_COMBO_MIC_DEV, f_small);
    combo_add(combo_mic_dev, "Default Microphone");
    let mut selected_mic = 0usize;
    for (idx, m) in mics.iter().enumerate() {
        combo_add(combo_mic_dev, &m.name);
        if config.mic_device_id.as_deref() == Some(m.id.as_str()) {
            selected_mic = idx + 1;
        }
    }
    combo_set_sel(combo_mic_dev, selected_mic);

    let chk_noise_gate = make_checkbox(
        hwnd,
        "Noise Gate",
        s(590),
        s(434),
        s(88),
        s(22),
        ID_CHK_NOISE_GATE,
        f_small,
        config.mic_noise_gate,
    );

    // Stream Destination & Quality
    let combo_platform = make_combo(hwnd, s(366), s(464), s(310), s(160), ID_COMBO_PLATFORM, f_small);
    for p in Platform::ALL {
        combo_add(combo_platform, p.label());
    }
    combo_set_sel(combo_platform, config.platform.to_index());

    let _ = make_label(hwnd, "Key", s(366), s(495), s(32), s(18), f_small, 0);
    let edit_key = make_edit(
        hwnd,
        &config.get_stream_key(config.platform),
        s(400),
        s(492),
        s(216),
        s(22),
        ID_EDIT_KEY,
        f_small,
        true,
    );
    let btn_show_key = make_owner_btn(
        hwnd,
        "Show",
        s(622),
        s(491),
        s(54),
        s(24),
        ID_BTN_SHOW_KEY,
        f_small,
    );

    let _ = make_label(hwnd, "URL", s(366), s(523), s(32), s(18), f_small, 0);
    let edit_url = make_edit(
        hwnd,
        &config.ingest_url(config.platform),
        s(400),
        s(520),
        s(276),
        s(22),
        ID_EDIT_URL,
        f_small,
        false,
    );

    let combo_quality = make_combo(hwnd, s(366), s(548), s(182), s(160), ID_COMBO_QUALITY, f_small);
    for q in QualityPreset::ALL {
        combo_add(combo_quality, q.label());
    }
    combo_set_sel(combo_quality, config.quality.to_index());

    let combo_encoder = make_combo(hwnd, s(554), s(548), s(122), s(160), ID_COMBO_ENCODER, f_small);
    for e in EncoderKind::ALL {
        combo_add(combo_encoder, e.label());
    }
    combo_set_sel(combo_encoder, config.encoder.to_index());

    let combo_aspect = make_combo(hwnd, s(366), s(574), s(310), s(120), ID_COMBO_ASPECT, f_small);
    for a in AspectMode::ALL {
        combo_add(combo_aspect, a.label());
    }
    combo_set_sel(combo_aspect, config.aspect_mode.to_index());

    // --- BOTTOM BAR: OPTIONS & ACTIONS ---
    let chk_tray = make_checkbox(
        hwnd,
        "Minimize to Tray (Pauses Preview)",
        s(18),
        s(608),
        s(228),
        s(20),
        ID_CHK_TRAY,
        f_small,
        config.minimize_to_tray,
    );
    let chk_beep = make_checkbox(
        hwnd,
        "Hotkey Beep",
        s(258),
        s(608),
        s(110),
        s(20),
        ID_CHK_BEEP,
        f_small,
        config.beep_on_hotkey,
    );
    let chk_cursor = make_checkbox(
        hwnd,
        "Show Cursor",
        s(380),
        s(608),
        s(110),
        s(20),
        ID_CHK_CURSOR,
        f_small,
        config.draw_mouse,
    );
    let chk_reconnect = make_checkbox(
        hwnd,
        "Auto-Reconnect",
        s(504),
        s(608),
        s(132),
        s(20),
        ID_CHK_RECONNECT,
        f_small,
        config.auto_reconnect,
    );

    let btn_go_live = make_owner_btn(
        hwnd,
        "GO LIVE (F9)",
        s(14),
        s(632),
        s(436),
        s(38),
        ID_BTN_GO_LIVE,
        f_btn,
    );
    let btn_test = make_owner_btn(
        hwnd,
        "Local Test Clip (No Upload)",
        s(462),
        s(632),
        s(224),
        s(38),
        ID_BTN_TEST,
        f_small,
    );

    let initial_status = if hardware.ffmpeg_path.is_some() {
        "Ready  |  Hotkeys: F9 = Start/Stop Live,  F10 = Mute Mic  |  Minimize to tray for 0% preview overhead".to_string()
    } else {
        "FFmpeg missing — run: winget install Gyan.FFmpeg".to_string()
    };
    let lbl_status = make_label(
        hwnd,
        &initial_status,
        s(16),
        s(675),
        s(670),
        s(18),
        f_small,
        ID_LBL_STATUS,
    );

    let style_res = UiStyle {
        brush_bg: CreateSolidBrush(COL_BG),
        brush_card: CreateSolidBrush(COL_CARD),
        brush_viewport: CreateSolidBrush(COL_VIEWPORT),
        brush_input: CreateSolidBrush(COL_INPUT),
        brush_border: CreateSolidBrush(COL_BORDER),
        font_title: f_title,
        font_section: f_section,
        font_body: f_body,
        font_small: f_small,
        font_btn: f_btn,
        icon_ready,
        icon_live,
        icon_test,
        lbl_status,
        lbl_png_name,
        btn_live_active: AtomicBool::new(false),
        btn_test_active: AtomicBool::new(false),
        preview_active: AtomicBool::new(config.preview_enabled),
    };
    UI_STYLE.with(|cell| {
        *cell.borrow_mut() = Some(style_res);
    });

    let _ = RegisterHotKey(hwnd, HOTKEY_LIVE, HOT_KEY_MODIFIERS(0), VK_F9.0 as u32);
    let _ = RegisterHotKey(hwnd, HOTKEY_MIC, HOT_KEY_MODIFIERS(0), VK_F10.0 as u32);

    let mut nid = NOTIFYICONDATAW::default();
    nid.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
    nid.hWnd = hwnd;
    nid.uID = 1;
    nid.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
    nid.uCallbackMessage = WM_TRAY_ICON;
    nid.hIcon = icon_ready;
    write_wide_buf(&mut nid.szTip, "StreamFry (READY) | F9=Live F10=Mic");
    let tray_added = Shell_NotifyIconW(NIM_ADD, &nid).as_bool();

    let _ = SetTimer(hwnd, TIMER_TELEMETRY, 250, None);
    if config.preview_enabled {
        let _ = SetTimer(hwnd, TIMER_PREVIEW, PREVIEW_INTERVAL_MS, None);
    }

    let preview = PreviewSurface::new();
    let mut ui = AppUi {
        dpi,
        ctrls: Controls {
            btn_preview_toggle,
            combo_cap_mode,
            combo_cap_target,
            chk_webcam,
            combo_webcam,
            combo_webcam_pos,
            combo_webcam_size,
            chk_image,
            lbl_png_name,
            combo_img_pos,
            combo_img_size,
            chk_game,
            slider_game,
            lbl_game_pct,
            chk_mic,
            slider_mic,
            lbl_mic_pct,
            combo_mic_dev,
            chk_noise_gate,
            combo_platform,
            edit_key,
            btn_show_key,
            edit_url,
            combo_quality,
            combo_encoder,
            combo_aspect,
            chk_tray,
            chk_beep,
            chk_cursor,
            chk_reconnect,
            btn_go_live,
            btn_test,
            lbl_status,
        },
        config,
        hardware,
        windows,
        mics,
        audio_controls,
        engine: StreamEngine::new(),
        preview,
        telemetry: StreamTelemetry::default(),
        key_visible: false,
        in_tray: false,
        tray_added,
        last_tray_state: 0,
        last_live_label: "GO LIVE (F9)".into(),
        last_test_label: "Local Test Clip (No Upload)".into(),
        last_status_label: initial_status,
        quitting: false,
    };

    if ui.config.preview_enabled {
        ui.update_preview_frame(f_small);
    }

    APP_STATE.with(|cell| {
        *cell.borrow_mut() = Some(ui);
    });
}

unsafe fn handle_command(hwnd: HWND, id: i32, notif: u32) {
    let mut ui = DeferredUi::default();
    let mut toggle_mask: Option<(HWND, usize)> = None;
    let mut browse_png = false;

    match id as usize {
        ID_TRAY_SHOW => {
            APP_STATE.with(|c| {
                if let Ok(mut b) = c.try_borrow_mut() {
                    if let Some(app) = b.as_mut() {
                        app.in_tray = false;
                        ui.restore_from_tray = true;
                        ui.set_preview_timer = Some(app.config.preview_enabled);
                        app.collect_telemetry_updates(&mut ui);
                    }
                }
            });
            ui.apply(hwnd);
            return;
        }
        ID_TRAY_TOGGLE_LIVE => {
            APP_STATE.with(|c| {
                if let Ok(mut b) = c.try_borrow_mut() {
                    if let Some(app) = b.as_mut() {
                        app.toggle_live_stream(false, &mut ui);
                    }
                }
            });
            ui.apply(hwnd);
            return;
        }
        ID_TRAY_TOGGLE_MIC => {
            APP_STATE.with(|c| {
                if let Ok(mut b) = c.try_borrow_mut() {
                    if let Some(app) = b.as_mut() {
                        app.toggle_mic_mute(false, &mut ui);
                    }
                }
            });
            ui.apply(hwnd);
            return;
        }
        ID_TRAY_QUIT => {
            APP_STATE.with(|c| {
                if let Ok(mut b) = c.try_borrow_mut() {
                    if let Some(app) = b.as_mut() {
                        app.quitting = true;
                    }
                }
            });
            let _ = DestroyWindow(hwnd);
            return;
        }
        _ => {}
    }

    let label_font = UI_STYLE.with(|c| {
        c.try_borrow()
            .ok()
            .and_then(|b| b.as_ref().map(|s| s.font_small))
            .unwrap_or_default()
    });

    APP_STATE.with(|cell| {
        let Ok(mut borrow) = cell.try_borrow_mut() else {
            return;
        };
        let Some(app) = borrow.as_mut() else {
            return;
        };

        match id {
            ID_BTN_PREVIEW_TOGGLE => {
                app.config.preview_enabled = !app.config.preview_enabled;
                let en = app.config.preview_enabled;
                UI_STYLE.with(|s| {
                    if let Ok(b) = s.try_borrow() {
                        if let Some(st) = b.as_ref() {
                            st.preview_active.store(en, Ordering::Relaxed);
                        }
                    }
                });
                ui.set_texts.push((
                    app.ctrls.btn_preview_toggle,
                    if en { "Pause Preview" } else { "Enable Preview" }.to_string(),
                ));
                ui.repaint_hwnds.push(app.ctrls.btn_preview_toggle);
                ui.set_preview_timer = Some(en);
                if en {
                    app.update_preview_frame(label_font);
                }
                ui.repaint_rects.push(app.viewport_rect());
                let _ = app.config.save();
            }
            ID_COMBO_CAP_MODE if notif == CBN_SELCHANGE => {
                app.config.capture_mode =
                    CaptureMode::from_index(combo_get_sel(app.ctrls.combo_cap_mode));
                app.prepare_target_dropdown(hwnd, &mut ui);
                let _ = app.config.save();
                ui.repaint_rects.push(app.preview_canvas_rect());
            }
            ID_BTN_REFRESH_SRC => {
                app.prepare_target_dropdown(hwnd, &mut ui);
                ui.set_texts.push((
                    app.ctrls.lbl_status,
                    "Refreshed displays and open windows".into(),
                ));
            }
            ID_BTN_BROWSE_PNG => {
                browse_png = true;
            }
            ID_BTN_CLEAR_PNG => {
                app.config.image_overlay_path = None;
                app.config.image_overlay_enabled = false;
                ui.set_checks.push((app.ctrls.chk_image, false));
                ui.set_texts.push((
                    app.ctrls.lbl_png_name,
                    format_png_label(None),
                ));
                if app.config.preview_enabled {
                    app.update_preview_frame(label_font);
                }
                ui.repaint_rects.push(app.preview_canvas_rect());
                let _ = app.config.save();
            }
            ID_COMBO_PLATFORM if notif == CBN_SELCHANGE => {
                let prev = app.config.platform;
                let url = get_window_text(app.ctrls.edit_url);
                let key = get_window_text(app.ctrls.edit_key);
                app.config.set_ingest_url(prev, url);
                app.config.set_stream_key(prev, &key);

                let idx = combo_get_sel(app.ctrls.combo_platform);
                app.load_platform_fields(Platform::from_index(idx), &mut ui);
                let _ = app.config.save();
            }
            ID_BTN_SHOW_KEY => {
                app.key_visible = !app.key_visible;
                let mask_char = if app.key_visible { 0usize } else { '•' as usize };
                toggle_mask = Some((app.ctrls.edit_key, mask_char));
                ui.set_texts.push((
                    app.ctrls.btn_show_key,
                    if app.key_visible { "Hide" } else { "Show" }.to_string(),
                ));
                ui.repaint_hwnds.push(app.ctrls.edit_key);
                ui.repaint_hwnds.push(app.ctrls.btn_show_key);
            }
            ID_CHK_WEBCAM
            | ID_CHK_IMAGE
            | ID_CHK_GAME_AUDIO
            | ID_CHK_MIC_AUDIO
            | ID_CHK_NOISE_GATE
            | ID_CHK_TRAY
            | ID_CHK_BEEP
            | ID_CHK_CURSOR
            | ID_CHK_RECONNECT => {
                app.sync_config_from_ui();
                let _ = app.config.save();
                if app.config.preview_enabled {
                    app.update_preview_frame(label_font);
                    ui.repaint_rects.push(app.preview_canvas_rect());
                }
            }
            ID_COMBO_CAP_TARGET
            | ID_COMBO_WEBCAM
            | ID_COMBO_WEBCAM_POS
            | ID_COMBO_WEBCAM_SIZE
            | ID_COMBO_IMG_POS
            | ID_COMBO_IMG_SIZE
            | ID_COMBO_QUALITY
            | ID_COMBO_ASPECT
            | ID_COMBO_ENCODER
            | ID_COMBO_MIC_DEV
                if notif == CBN_SELCHANGE =>
            {
                app.sync_config_from_ui();
                let _ = app.config.save();
                if app.config.preview_enabled {
                    app.update_preview_frame(label_font);
                    ui.repaint_rects.push(app.preview_canvas_rect());
                }
            }
            ID_BTN_GO_LIVE => {
                app.toggle_live_stream(false, &mut ui);
            }
            ID_BTN_TEST => {
                app.toggle_local_test(&mut ui);
            }
            _ => {}
        }
    });

    if let Some((edit_key, mask_char)) = toggle_mask {
        let _ = SendMessageW(edit_key, EM_SETPASSWORDCHAR, WPARAM(mask_char), LPARAM(0));
    }
    ui.apply(hwnd);

    // Run native Windows file picker OUTSIDE any APP_STATE borrow
    if browse_png {
        if let Some(chosen) = pick_png_file_dialog(hwnd) {
            let mut post_ui = DeferredUi::default();
            APP_STATE.with(|cell| {
                if let Ok(mut b) = cell.try_borrow_mut() {
                    if let Some(app) = b.as_mut() {
                        app.config.image_overlay_path = Some(chosen.clone());
                        app.config.image_overlay_enabled = true;
                        post_ui.set_checks.push((app.ctrls.chk_image, true));
                        post_ui.set_texts.push((
                            app.ctrls.lbl_png_name,
                            format_png_label(Some(&chosen)),
                        ));
                        let _ = app.config.save();
                        if app.config.preview_enabled {
                            app.update_preview_frame(label_font);
                        }
                        post_ui.repaint_rects.push(app.preview_canvas_rect());
                    }
                }
            });
            post_ui.apply(hwnd);
        }
    }
}

unsafe fn pick_png_file_dialog(owner: HWND) -> Option<String> {
    let mut file_buf = vec![0u16; 512];
    let filter: Vec<u16> = "PNG Images (*.png)\0*.png\0All Files (*.*)\0*.*\0\0"
        .encode_utf16()
        .collect();
    let mut ofn = OPENFILENAMEW {
        lStructSize: size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: owner,
        lpstrFilter: PCWSTR(filter.as_ptr()),
        lpstrFile: PWSTR(file_buf.as_mut_ptr()),
        nMaxFile: file_buf.len() as u32,
        Flags: OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR,
        ..Default::default()
    };
    if GetOpenFileNameW(&mut ofn).as_bool() {
        let len = file_buf
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(file_buf.len());
        let path = String::from_utf16_lossy(&file_buf[..len]);
        if !path.is_empty() {
            return Some(path);
        }
    }
    None
}

unsafe fn update_tray_icon(hwnd: HWND, tip: &str, icon_state: Option<u8>) {
    UI_STYLE.with(|cell| {
        let Ok(borrow) = cell.try_borrow() else {
            return;
        };
        let Some(st) = borrow.as_ref() else {
            return;
        };
        let mut nid = NOTIFYICONDATAW::default();
        nid.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
        nid.hWnd = hwnd;
        nid.uID = 1;
        nid.uFlags = NIF_TIP
            | if icon_state.is_some() {
                NIF_ICON
            } else {
                NOTIFY_ICON_DATA_FLAGS(0)
            };
        if let Some(code) = icon_state {
            nid.hIcon = match code {
                1 | 3 => st.icon_live,
                2 => st.icon_test,
                _ => st.icon_ready,
            };
        }
        write_wide_buf(&mut nid.szTip, tip);
        let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
    });
}

unsafe fn paint_window(hwnd: HWND) {
    let mut ps = PAINTSTRUCT::default();
    let hdc = BeginPaint(hwnd, &mut ps);

    UI_STYLE.with(|style_cell| {
        let Ok(style_b) = style_cell.try_borrow() else {
            return;
        };
        let Some(st) = style_b.as_ref() else {
            return;
        };

        FillRect(hdc, &ps.rcPaint, st.brush_bg);

        APP_STATE.with(|app_cell| {
            let Ok(app_b) = app_cell.try_borrow() else {
                return;
            };
            let Some(app) = app_b.as_ref() else {
                return;
            };
            let s = |px: i32| app.s(px);

            let cards = [
                (s(14), s(10), s(686), s(84), None),
                (
                    s(14),
                    s(92),
                    s(686),
                    s(340),
                    Some("LIVE PREVIEW  (16:9 — auto-pauses in tray for Max Game FPS)"),
                ),
                (s(14), s(348), s(344), s(602), Some("SOURCES")),
                (s(356), s(348), s(686), s(602), Some("AUDIO MIXER & STREAM")),
            ];

            let pen = CreatePen(PS_SOLID, 1, COL_BORDER);
            let old_pen = SelectObject(hdc, HGDIOBJ(pen.0));
            let old_brush = SelectObject(hdc, HGDIOBJ(st.brush_card.0));
            let radius = s(8);

            for (l, t, r, b, title) in cards {
                let _ = RoundRect(hdc, l, t, r, b, radius, radius);
                if let Some(lbl) = title {
                    SetBkMode(hdc, TRANSPARENT);
                    SetTextColor(hdc, COL_MUTED);
                    let _ = SelectObject(hdc, HGDIOBJ(st.font_section.0));
                    let mut rc = RECT {
                        left: l + s(12),
                        top: t + s(7),
                        right: r - s(130),
                        bottom: t + s(24),
                    };
                    let mut wide = to_wide(lbl);
                    DrawTextW(hdc, &mut wide, &mut rc, DT_LEFT | DT_SINGLELINE);
                }
            }

            // Header Title & Hardware
            SetBkMode(hdc, TRANSPARENT);
            let _ = SelectObject(hdc, HGDIOBJ(st.font_title.0));
            SetTextColor(hdc, COL_TEXT);
            let mut rc_title = RECT {
                left: s(28),
                top: s(15),
                right: s(240),
                bottom: s(38),
            };
            let mut w_title = to_wide("StreamFry");
            DrawTextW(hdc, &mut w_title, &mut rc_title, DT_LEFT | DT_SINGLELINE);

            let _ = SelectObject(hdc, HGDIOBJ(st.font_small.0));
            SetTextColor(hdc, COL_MUTED);
            let mut rc_hw = RECT {
                left: s(28),
                top: s(38),
                right: s(552),
                bottom: s(56),
            };
            let mut w_hw = to_wide(&app.hardware.summary_line());
            DrawTextW(
                hdc,
                &mut w_hw,
                &mut rc_hw,
                DT_LEFT | DT_SINGLELINE | DT_END_ELLIPSIS,
            );

            // Status Pill
            let (pill_col, pill_txt) = match &app.telemetry.state {
                StreamState::Live => (COL_RED, "● LIVE"),
                StreamState::Testing => (COL_AMBER, "● LOCAL TEST"),
                StreamState::Starting => (COL_AMBER, "● STARTING"),
                StreamState::Reconnecting => (COL_AMBER, "● RECONNECTING"),
                StreamState::Error(_) => (COL_RED, "● ERROR"),
                StreamState::Idle => (COL_GREEN, "● READY"),
            };
            let pill_brush = CreateSolidBrush(pill_col);
            let pill_pen = CreatePen(PS_SOLID, 1, pill_col);
            let _ = SelectObject(hdc, HGDIOBJ(pill_brush.0));
            let _ = SelectObject(hdc, HGDIOBJ(pill_pen.0));
            let _ = RoundRect(hdc, s(564), s(18), s(674), s(40), s(11), s(11));
            let _ = SelectObject(hdc, HGDIOBJ(st.font_small.0));
            SetTextColor(hdc, COLORREF(0x00FF_FFFF));
            let mut rc_pill = RECT {
                left: s(564),
                top: s(18),
                right: s(674),
                bottom: s(40),
            };
            let mut w_pill = to_wide(pill_txt);
            DrawTextW(
                hdc,
                &mut w_pill,
                &mut rc_pill,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE,
            );
            let _ = SelectObject(hdc, old_brush);
            let _ = SelectObject(hdc, old_pen);
            let _ = DeleteObject(HGDIOBJ(pill_brush.0));
            let _ = DeleteObject(HGDIOBJ(pill_pen.0));
            let _ = DeleteObject(HGDIOBJ(pen.0));

            // Telemetry line
            let stats_line = format!(
                "Time: {}    |    {:.1} fps    |    {:.0} kbps    |    Drop: {}    |    RAM: {:.1} MB",
                format_uptime(app.telemetry.elapsed_secs),
                app.telemetry.fps,
                app.telemetry.bitrate_kbps,
                app.telemetry.dropped_frames,
                app.telemetry.total_ram_mb
            );
            let _ = SelectObject(hdc, HGDIOBJ(st.font_small.0));
            SetTextColor(hdc, COL_TEXT);
            let mut rc_stats = RECT {
                left: s(28),
                top: s(58),
                right: s(674),
                bottom: s(76),
            };
            let mut w_stats = to_wide(&stats_line);
            DrawTextW(hdc, &mut w_stats, &mut rc_stats, DT_LEFT | DT_SINGLELINE);

            // Live Preview Viewport & 16:9 Canvas
            let vp = app.viewport_rect();
            FillRect(hdc, &vp, st.brush_viewport);
            FrameRect(hdc, &vp, st.brush_border);

            let canvas = app.preview_canvas_rect();
            if app.config.preview_enabled {
                if let Some(ref surf) = app.preview {
                    surf.blit_to(hdc, canvas);
                }
                FrameRect(hdc, &canvas, st.brush_border);
            } else {
                SetBkMode(hdc, TRANSPARENT);
                SetTextColor(hdc, COL_MUTED);
                let _ = SelectObject(hdc, HGDIOBJ(st.font_body.0));
                let mut msg_rc = vp;
                let mut paused_txt = to_wide("Preview Paused — 0% Preview GPU/CPU Load (Max Game FPS)");
                DrawTextW(
                    hdc,
                    &mut paused_txt,
                    &mut msg_rc,
                    DT_CENTER | DT_VCENTER | DT_SINGLELINE,
                );
            }

            // Audio level meters
            draw_meter(
                hdc,
                app.game_meter_rect(),
                app.audio_controls.game_peak(),
                st.brush_input,
                st.brush_border,
            );
            draw_meter(
                hdc,
                app.mic_meter_rect(),
                app.audio_controls.mic_peak(),
                st.brush_input,
                st.brush_border,
            );
        });
    });

    let _ = EndPaint(hwnd, &ps);
}

unsafe fn draw_meter(
    hdc: HDC,
    rc: RECT,
    level: f32,
    bg_brush: HBRUSH,
    border_brush: HBRUSH,
) {
    FillRect(hdc, &rc, bg_brush);
    let clamped = level.clamp(0.0, 1.0);
    let width = ((rc.right - rc.left - 2) as f32 * clamped) as i32;
    if width > 0 {
        let col = if clamped > 0.88 {
            COL_RED
        } else if clamped > 0.65 {
            COL_AMBER
        } else {
            COL_GREEN
        };
        let fill_brush = CreateSolidBrush(col);
        let fill_rc = RECT {
            left: rc.left + 1,
            top: rc.top + 1,
            right: (rc.left + 1 + width).min(rc.right - 1),
            bottom: rc.bottom - 1,
        };
        FillRect(hdc, &fill_rc, fill_brush);
        let _ = DeleteObject(HGDIOBJ(fill_brush.0));
    }
    FrameRect(hdc, &rc, border_brush);
}

unsafe fn draw_owner_button(dis: &DRAWITEMSTRUCT) {
    let id = dis.CtlID as i32;
    let hdc = dis.hDC;
    let rc = dis.rcItem;

    UI_STYLE.with(|cell| {
        let Ok(borrow) = cell.try_borrow() else {
            return;
        };
        let Some(st) = borrow.as_ref() else {
            return;
        };

        let bg_col = match id {
            ID_BTN_GO_LIVE => {
                if st.btn_live_active.load(Ordering::Relaxed) {
                    COL_RED
                } else {
                    COL_BLUE
                }
            }
            ID_BTN_TEST => {
                if st.btn_test_active.load(Ordering::Relaxed) {
                    COL_AMBER
                } else {
                    COL_BTN_SEC
                }
            }
            ID_BTN_PREVIEW_TOGGLE => {
                if st.preview_active.load(Ordering::Relaxed) {
                    COL_BTN_SEC
                } else {
                    COL_GREEN
                }
            }
            _ => COL_BTN_SEC,
        };

        let fill = CreateSolidBrush(bg_col);
        let pen = CreatePen(PS_SOLID, 1, COL_BORDER);
        let old_b = SelectObject(hdc, HGDIOBJ(fill.0));
        let old_p = SelectObject(hdc, HGDIOBJ(pen.0));
        let _ = RoundRect(hdc, rc.left, rc.top, rc.right, rc.bottom, 6, 6);
        let _ = SelectObject(hdc, old_b);
        let _ = SelectObject(hdc, old_p);
        let _ = DeleteObject(HGDIOBJ(fill.0));
        let _ = DeleteObject(HGDIOBJ(pen.0));

        let label = get_window_text(dis.hwndItem);
        let font = if id == ID_BTN_GO_LIVE {
            st.font_btn
        } else {
            st.font_small
        };
        let _ = SelectObject(hdc, HGDIOBJ(font.0));
        SetBkMode(hdc, TRANSPARENT);
        SetTextColor(hdc, COLORREF(0x00FF_FFFF));
        let mut draw_rc = rc;
        let mut wide = to_wide(&label);
        DrawTextW(
            hdc,
            &mut wide,
            &mut draw_rc,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE,
        );
    });
}

unsafe fn show_tray_menu(hwnd: HWND) {
    let Ok(menu) = CreatePopupMenu() else {
        return;
    };

    let (is_live, mic_on) = APP_STATE.with(|c| {
        c.try_borrow()
            .ok()
            .and_then(|b| b.as_ref().map(|a| (a.engine.is_active(), a.config.mic_enabled)))
            .unwrap_or((false, true))
    });

    let live_txt = to_wide(if is_live {
        "Stop Stream (F9)"
    } else {
        "Go Live (F9)"
    });
    let mic_txt = to_wide(if mic_on {
        "Mute Microphone (F10)"
    } else {
        "Unmute Microphone (F10)"
    });

    let _ = AppendMenuW(menu, MF_STRING, ID_TRAY_SHOW, w!("Show StreamFry"));
    let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
    let _ = AppendMenuW(
        menu,
        MF_STRING,
        ID_TRAY_TOGGLE_LIVE,
        PCWSTR(live_txt.as_ptr()),
    );
    let _ = AppendMenuW(
        menu,
        MF_STRING,
        ID_TRAY_TOGGLE_MIC,
        PCWSTR(mic_txt.as_ptr()),
    );
    let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
    let _ = AppendMenuW(menu, MF_STRING, ID_TRAY_QUIT, w!("Quit StreamFry"));

    let mut pt = POINT::default();
    let _ = GetCursorPos(&mut pt);
    let _ = SetForegroundWindow(hwnd);
    let _ = TrackPopupMenu(
        menu,
        TPM_RIGHTBUTTON | TPM_BOTTOMALIGN,
        pt.x,
        pt.y,
        0,
        hwnd,
        None,
    );
    let _ = DestroyMenu(menu);
}

// --- Win32 Helper Builders ---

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

unsafe fn make_trackbar(
    parent: HWND,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    id: i32,
    pos: u32,
) -> HWND {
    let hwnd = CreateWindowExW(
        WINDOW_EX_STYLE(0),
        w!("msctls_trackbar32"),
        None,
        WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE(TBS_HORZ | TBS_NOTICKS),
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
    let range = (200isize << 16) | 0;
    let _ = SendMessageW(hwnd, TBM_SETRANGE, WPARAM(1), LPARAM(range));
    let _ = SendMessageW(hwnd, TBM_SETPOS, WPARAM(1), LPARAM(pos.min(200) as isize));
    hwnd
}

unsafe fn create_dot_icon(r: u8, g: u8, b: u8) -> HICON {
    let size = 16usize;
    let mut pixels = vec![0u32; size * size];
    let cx = 7.5f32;
    let cy = 7.5f32;
    for y in 0..size {
        for x in 0..size {
            let dx = x as f32 - cx;
            let dy = y as f32 - cy;
            let dist = (dx * dx + dy * dy).sqrt();
            if dist <= 6.2 {
                let (pr, pg, pb) = if dist > 5.0 { (20, 24, 32) } else { (r, g, b) };
                pixels[y * size + x] =
                    (0xFFu32 << 24) | ((pr as u32) << 16) | ((pg as u32) << 8) | (pb as u32);
            }
        }
    }
    let color_bmp = CreateBitmap(
        size as i32,
        size as i32,
        1,
        32,
        Some(pixels.as_ptr() as *const _),
    );
    let mask_bytes = vec![0u8; size * 2];
    let mask_bmp = CreateBitmap(
        size as i32,
        size as i32,
        1,
        1,
        Some(mask_bytes.as_ptr() as *const _),
    );
    let ii = ICONINFO {
        fIcon: BOOL(1),
        xHotspot: 0,
        yHotspot: 0,
        hbmMask: mask_bmp,
        hbmColor: color_bmp,
    };
    let icon = CreateIconIndirect(&ii).unwrap_or_default();
    let _ = DeleteObject(HGDIOBJ(color_bmp.0));
    let _ = DeleteObject(HGDIOBJ(mask_bmp.0));
    icon
}

fn format_png_label(path: Option<&str>) -> String {
    match path {
        Some(p) if !p.trim().is_empty() => {
            let name = Path::new(p)
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or(p);
            format!("File: {name}")
        }
        _ => "No PNG selected (logo or 16:9 frame)".into(),
    }
}

fn combo_add(hwnd: HWND, text: &str) {
    let wide = to_wide(text);
    unsafe {
        let _ = SendMessageW(
            hwnd,
            CB_ADDSTRING,
            WPARAM(0),
            LPARAM(wide.as_ptr() as isize),
        );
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
        let _ = SendMessageW(
            hwnd,
            BM_SETCHECK,
            WPARAM(if checked { 1 } else { 0 }),
            LPARAM(0),
        );
    }
}

fn trackbar_pos(hwnd: HWND) -> u32 {
    unsafe {
        let v = SendMessageW(hwnd, TBM_GETPOS, WPARAM(0), LPARAM(0)).0;
        v.clamp(0, 200) as u32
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

fn write_wide_buf(dst: &mut [u16], s: &str) {
    dst.fill(0);
    let max_len = dst.len().saturating_sub(1);
    for (slot, ch) in dst.iter_mut().take(max_len).zip(s.encode_utf16()) {
        *slot = ch;
    }
}

fn format_uptime(secs: u64) -> String {
    let h = secs / 3600;
    let m = (secs % 3600) / 60;
    let s = secs % 60;
    format!("{h:02}:{m:02}:{s:02}")
}

fn default_test_clip_path() -> PathBuf {
    let base = std::env::var_os("USERPROFILE")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    let videos = base.join("Videos");
    let _ = std::fs::create_dir_all(&videos);
    videos.join("StreamFry_Test.mp4")
}

fn play_beep(freq: u32, ms: u32) {
    std::thread::spawn(move || unsafe {
        let _ = Beep(freq, ms);
    });
}
