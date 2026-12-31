use crate::audio::{list_microphones, AudioControls, AudioDevice};
use crate::config::{
    build_publish_url, AppConfig, AspectMode, EncoderKind, Platform, QualityPreset,
};
use crate::hardware::HardwareInfo;
use crate::streamer::{StreamEngine, StreamJobConfig, StreamState, StreamTarget, StreamTelemetry};
use std::cell::RefCell;
use std::mem::size_of;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use windows::core::{w, PCWSTR};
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
    CBS_HASSTRINGS, CB_ADDSTRING, CB_GETCURSEL, CB_SETCURSEL, CS_HREDRAW, CS_VREDRAW,
    ES_AUTOHSCROLL, ES_PASSWORD, HICON, HMENU, ICONINFO, MB_ICONERROR, MB_OK, MF_SEPARATOR,
    MF_STRING, MSG, SM_CXSCREEN, SM_CYSCREEN, SWP_NOZORDER, SW_HIDE, SW_RESTORE, SW_SHOW,
    TPM_BOTTOMALIGN, TPM_RIGHTBUTTON, WINDOW_EX_STYLE, WINDOW_STYLE, WM_APP, WM_CLOSE,
    WM_COMMAND, WM_CREATE, WM_CTLCOLORBTN, WM_CTLCOLOREDIT, WM_CTLCOLORLISTBOX,
    WM_CTLCOLORSTATIC, WM_DESTROY, WM_DRAWITEM, WM_HOTKEY, WM_HSCROLL, WM_LBUTTONDBLCLK,
    WM_LBUTTONUP, WM_PAINT, WM_RBUTTONUP, WM_SETFONT, WM_SIZE, WM_TIMER, WNDCLASSW, WS_BORDER,
    WS_CAPTION, WS_CHILD, WS_CLIPCHILDREN, WS_MINIMIZEBOX, WS_SYSMENU, WS_TABSTOP, WS_VISIBLE,
    WS_VSCROLL,
};

const TBM_GETPOS: u32 = 0x0400;
const EM_SETPASSWORDCHAR: u32 = 0x00CC;
const SS_LEFT: u32 = 0x0000;

// Palette (Dark Slate)
const COL_BG: COLORREF = COLORREF(0x001C_1613); // #13161C (BGR)
const COL_CARD: COLORREF = COLORREF(0x002B_211C); // #1C212B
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
const ID_COMBO_PLATFORM: i32 = 101;
const ID_EDIT_URL: i32 = 102;
const ID_EDIT_KEY: i32 = 103;
const ID_BTN_SHOW_KEY: i32 = 104;
const ID_COMBO_QUALITY: i32 = 105;
const ID_COMBO_ASPECT: i32 = 106;
const ID_COMBO_ENCODER: i32 = 107;
const ID_CHK_GAME_AUDIO: i32 = 108;
const ID_SLIDER_GAME: i32 = 109;
const ID_LBL_GAME_PCT: i32 = 110;
const ID_CHK_MIC_AUDIO: i32 = 111;
const ID_SLIDER_MIC: i32 = 112;
const ID_LBL_MIC_PCT: i32 = 113;
const ID_COMBO_MIC_DEV: i32 = 114;
const ID_CHK_NOISE_GATE: i32 = 115;
const ID_CHK_TRAY: i32 = 116;
const ID_CHK_BEEP: i32 = 117;
const ID_CHK_CURSOR: i32 = 118;
const ID_CHK_RECONNECT: i32 = 119;
const ID_BTN_GO_LIVE: i32 = 120;
const ID_BTN_TEST: i32 = 121;
const ID_LBL_STATUS: i32 = 122;

// Tray menu IDs
const ID_TRAY_SHOW: usize = 501;
const ID_TRAY_TOGGLE_LIVE: usize = 502;
const ID_TRAY_TOGGLE_MIC: usize = 503;
const ID_TRAY_QUIT: usize = 504;

// Custom messages, timers, hotkeys
const WM_TRAY_ICON: u32 = WM_APP + 1;
const TIMER_TELEMETRY: usize = 1;
const HOTKEY_LIVE: i32 = 1;
const HOTKEY_MIC: i32 = 2;
const SIZE_MINIMIZED: usize = 1;

// Separate immutable paint/style resources from mutable app state so synchronous
// Win32 callbacks (WM_CTLCOLOR*, WM_DRAWITEM) can NEVER cause a RefCell borrow conflict.
thread_local! {
    static UI_STYLE: RefCell<Option<UiStyle>> = const { RefCell::new(None) };
    static APP_STATE: RefCell<Option<AppUi>> = const { RefCell::new(None) };
}

struct UiStyle {
    brush_bg: HBRUSH,
    brush_card: HBRUSH,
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
    btn_live_active: AtomicBool,
    btn_test_active: AtomicBool,
}

impl Drop for UiStyle {
    fn drop(&mut self) {
        unsafe {
            let _ = DeleteObject(HGDIOBJ(self.brush_bg.0));
            let _ = DeleteObject(HGDIOBJ(self.brush_card.0));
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
    combo_platform: HWND,
    edit_url: HWND,
    edit_key: HWND,
    btn_show_key: HWND,
    combo_quality: HWND,
    combo_aspect: HWND,
    combo_encoder: HWND,
    chk_game: HWND,
    slider_game: HWND,
    lbl_game_pct: HWND,
    chk_mic: HWND,
    slider_mic: HWND,
    lbl_mic_pct: HWND,
    combo_mic_dev: HWND,
    chk_noise_gate: HWND,
    chk_tray: HWND,
    chk_beep: HWND,
    chk_cursor: HWND,
    chk_reconnect: HWND,
    btn_go_live: HWND,
    btn_test: HWND,
    lbl_status: HWND,
}

/// Deferred Win32 UI updates applied AFTER `APP_STATE` borrow is released.
#[derive(Default)]
struct DeferredUi {
    set_texts: Vec<(HWND, String)>,
    set_checks: Vec<(HWND, bool)>,
    repaint_rects: Vec<RECT>,
    repaint_hwnds: Vec<HWND>,
    error_popup: Option<String>,
    hide_to_tray: bool,
    restore_from_tray: bool,
    tray_tip: Option<(String, Option<u8>)>,
    destroy_window: bool,
}

impl DeferredUi {
    fn apply(self, main_hwnd: HWND) {
        unsafe {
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
            if self.hide_to_tray {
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
    mics: Vec<AudioDevice>,
    audio_controls: Arc<AudioControls>,
    engine: StreamEngine,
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
            left: self.s(16),
            top: self.s(14),
            right: self.s(524),
            bottom: self.s(98),
        }
    }

    fn game_meter_rect(&self) -> RECT {
        RECT {
            left: self.s(398),
            top: self.s(412),
            right: self.s(510),
            bottom: self.s(424),
        }
    }

    fn mic_meter_rect(&self) -> RECT {
        RECT {
            left: self.s(398),
            top: self.s(448),
            right: self.s(510),
            bottom: self.s(460),
        }
    }

    fn sync_config_from_ui(&mut self) {
        let p = self.config.platform;
        let url = get_window_text(self.ctrls.edit_url);
        let key = get_window_text(self.ctrls.edit_key);
        self.config.set_ingest_url(p, url);
        self.config.set_stream_key(p, &key);

        let q_idx = combo_get_sel(self.ctrls.combo_quality);
        self.config.quality = QualityPreset::from_index(q_idx);

        let a_idx = combo_get_sel(self.ctrls.combo_aspect);
        self.config.aspect_mode = AspectMode::from_index(a_idx);

        let e_idx = combo_get_sel(self.ctrls.combo_encoder);
        self.config.encoder = EncoderKind::from_index(e_idx);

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
            ui.set_texts
                .push((self.ctrls.lbl_status, msg.to_string()));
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
            ui.set_texts
                .push((self.ctrls.lbl_status, msg.to_string()));
        }
    }

    fn collect_telemetry_updates(&mut self, ui: &mut DeferredUi) {
        self.telemetry = self.engine.snapshot();

        let active = self.engine.is_active();
        let is_testing = matches!(self.telemetry.state, StreamState::Testing);
        let live_btn_red = active && !is_testing;

        // Publish button style atomics so WM_DRAWITEM never touches APP_STATE
        UI_STYLE.with(|s| {
            if let Some(st) = s.borrow().as_ref() {
                st.btn_live_active.store(live_btn_red, Ordering::Relaxed);
                st.btn_test_active.store(is_testing, Ordering::Relaxed);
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

        let base_w = 556;
        let base_h = 678;
        let scr_w = GetSystemMetrics(SM_CXSCREEN);
        let scr_h = GetSystemMetrics(SM_CYSCREEN);
        let x = ((scr_w - base_w) / 2).max(40);
        let y = ((scr_h - base_h) / 2).max(30);

        let style = WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_CLIPCHILDREN | WS_VISIBLE;
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            class_name,
            w!("StreamFry — Zero-Bloat Gameplay Streamer"),
            style,
            x,
            y,
            base_w,
            base_h,
            None,
            None,
            hinstance,
            None,
        )
        .expect("CreateWindowExW failed");

        // Enable Windows 11 dark title bar
        let dark = BOOL(1);
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            &dark as *const _ as *const _,
            size_of::<BOOL>() as u32,
        );

        // Resize to exact DPI-scaled client size
        let dpi = GetDpiForWindow(hwnd).max(96);
        let scaled_w = (556 * dpi as i32 + 48) / 96;
        let scaled_h = (678 * dpi as i32 + 48) / 96;
        let cx = ((scr_w - scaled_w) / 2).max(20);
        let cy = ((scr_h - scaled_h) / 2).max(20);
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
    let config = AppConfig::load();
    let mics = list_microphones();

    let audio_controls = Arc::new(AudioControls::new(
        config.game_audio_enabled,
        config.game_volume_pct,
        config.mic_enabled,
        config.mic_volume_pct,
        config.mic_noise_gate,
    ));

    let f_title = make_font(s(19), FW_BOLD.0 as i32);
    let f_section = make_font(s(13), FW_SEMIBOLD.0 as i32);
    let f_body = make_font(s(14), FW_NORMAL.0 as i32);
    let f_small = make_font(s(12), FW_NORMAL.0 as i32);
    let f_btn = make_font(s(14), FW_BOLD.0 as i32);
    let icon_ready = create_dot_icon(0x10, 0xB9, 0x81);
    let icon_live = create_dot_icon(0xEF, 0x44, 0x44);
    let icon_test = create_dot_icon(0xF5, 0x9E, 0x0B);

    // --- Section 1: Destination ---
    let _ = make_label(hwnd, "Platform", s(30), s(142), s(90), s(22), f_body, 0);
    let combo_platform = make_combo(hwnd, s(124), s(138), s(386), s(180), ID_COMBO_PLATFORM, f_body);
    for p in Platform::ALL {
        combo_add(combo_platform, p.label());
    }
    combo_set_sel(combo_platform, config.platform.to_index());

    let _ = make_label(hwnd, "Ingest URL", s(30), s(176), s(90), s(22), f_body, 0);
    let edit_url = make_edit(
        hwnd,
        &config.ingest_url(config.platform),
        s(124),
        s(172),
        s(386),
        s(24),
        ID_EDIT_URL,
        f_body,
        false,
    );

    let _ = make_label(hwnd, "Stream Key", s(30), s(210), s(90), s(22), f_body, 0);
    let edit_key = make_edit(
        hwnd,
        &config.get_stream_key(config.platform),
        s(124),
        s(206),
        s(324),
        s(24),
        ID_EDIT_KEY,
        f_body,
        true,
    );
    let btn_show_key = make_owner_btn(
        hwnd,
        "Show",
        s(454),
        s(205),
        s(56),
        s(26),
        ID_BTN_SHOW_KEY,
        f_small,
    );

    // --- Section 2: Zero-Copy Video ---
    let _ = make_label(hwnd, "Quality", s(30), s(286), s(90), s(22), f_body, 0);
    let combo_quality = make_combo(hwnd, s(124), s(282), s(386), s(180), ID_COMBO_QUALITY, f_body);
    for q in QualityPreset::ALL {
        combo_add(combo_quality, q.label());
    }
    combo_set_sel(combo_quality, config.quality.to_index());

    let _ = make_label(hwnd, "Aspect", s(30), s(318), s(90), s(22), f_body, 0);
    let combo_aspect = make_combo(hwnd, s(124), s(314), s(182), s(140), ID_COMBO_ASPECT, f_body);
    for a in AspectMode::ALL {
        combo_add(combo_aspect, a.label());
    }
    combo_set_sel(combo_aspect, config.aspect_mode.to_index());

    let _ = make_label(hwnd, "Encoder", s(314), s(318), s(56), s(22), f_body, 0);
    let combo_encoder = make_combo(hwnd, s(372), s(314), s(138), s(180), ID_COMBO_ENCODER, f_body);
    for e in EncoderKind::ALL {
        combo_add(combo_encoder, e.label());
    }
    combo_set_sel(combo_encoder, config.encoder.to_index());

    // --- Section 3: Native WASAPI Audio ---
    let chk_game = make_checkbox(
        hwnd,
        "Game Audio",
        s(30),
        s(408),
        s(110),
        s(22),
        ID_CHK_GAME_AUDIO,
        f_body,
        config.game_audio_enabled,
    );
    let slider_game = make_trackbar(
        hwnd,
        s(146),
        s(406),
        s(200),
        s(26),
        ID_SLIDER_GAME,
        config.game_volume_pct,
    );
    let lbl_game_pct = make_label(
        hwnd,
        &format!("{}%", config.game_volume_pct),
        s(350),
        s(409),
        s(42),
        s(20),
        f_small,
        ID_LBL_GAME_PCT,
    );

    let chk_mic = make_checkbox(
        hwnd,
        "Microphone",
        s(30),
        s(444),
        s(110),
        s(22),
        ID_CHK_MIC_AUDIO,
        f_body,
        config.mic_enabled,
    );
    let slider_mic = make_trackbar(
        hwnd,
        s(146),
        s(442),
        s(200),
        s(26),
        ID_SLIDER_MIC,
        config.mic_volume_pct,
    );
    let lbl_mic_pct = make_label(
        hwnd,
        &format!("{}%", config.mic_volume_pct),
        s(350),
        s(445),
        s(42),
        s(20),
        f_small,
        ID_LBL_MIC_PCT,
    );

    let _ = make_label(hwnd, "Mic Device", s(30), s(480), s(86), s(22), f_small, 0);
    let combo_mic_dev = make_combo(hwnd, s(124), s(476), s(270), s(180), ID_COMBO_MIC_DEV, f_small);
    combo_add(combo_mic_dev, "Default System Microphone");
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
        s(404),
        s(479),
        s(106),
        s(22),
        ID_CHK_NOISE_GATE,
        f_small,
        config.mic_noise_gate,
    );

    // --- Section 4: Options row ---
    let chk_tray = make_checkbox(
        hwnd,
        "Minimize to Tray",
        s(26),
        s(524),
        s(132),
        s(22),
        ID_CHK_TRAY,
        f_small,
        config.minimize_to_tray,
    );
    let chk_beep = make_checkbox(
        hwnd,
        "Hotkey Beep",
        s(164),
        s(524),
        s(108),
        s(22),
        ID_CHK_BEEP,
        f_small,
        config.beep_on_hotkey,
    );
    let chk_cursor = make_checkbox(
        hwnd,
        "Show Cursor",
        s(278),
        s(524),
        s(108),
        s(22),
        ID_CHK_CURSOR,
        f_small,
        config.draw_mouse,
    );
    let chk_reconnect = make_checkbox(
        hwnd,
        "Auto-Reconnect",
        s(392),
        s(524),
        s(124),
        s(22),
        ID_CHK_RECONNECT,
        f_small,
        config.auto_reconnect,
    );

    // --- Action Buttons ---
    let btn_go_live = make_owner_btn(
        hwnd,
        "GO LIVE (F9)",
        s(16),
        s(564),
        s(298),
        s(42),
        ID_BTN_GO_LIVE,
        f_btn,
    );
    let btn_test = make_owner_btn(
        hwnd,
        "Local Test Clip (No Upload)",
        s(326),
        s(564),
        s(198),
        s(42),
        ID_BTN_TEST,
        f_small,
    );

    // --- Bottom Status Line ---
    let initial_status = if hardware.ffmpeg_path.is_some() {
        "Ready  |  Hotkeys: F9 = Start/Stop Live,  F10 = Mute/Unmute Mic".to_string()
    } else {
        "FFmpeg missing — run: winget install Gyan.FFmpeg".to_string()
    };
    let lbl_status = make_label(
        hwnd,
        &initial_status,
        s(18),
        s(614),
        s(506),
        s(20),
        f_small,
        ID_LBL_STATUS,
    );

    // Store read-only GDI/style resources first
    let style_res = UiStyle {
        brush_bg: CreateSolidBrush(COL_BG),
        brush_card: CreateSolidBrush(COL_CARD),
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
        btn_live_active: AtomicBool::new(false),
        btn_test_active: AtomicBool::new(false),
    };
    UI_STYLE.with(|cell| {
        *cell.borrow_mut() = Some(style_res);
    });

    // Register global hotkeys (F9 = Live toggle, F10 = Mic mute toggle)
    let _ = RegisterHotKey(hwnd, HOTKEY_LIVE, HOT_KEY_MODIFIERS(0), VK_F9.0 as u32);
    let _ = RegisterHotKey(hwnd, HOTKEY_MIC, HOT_KEY_MODIFIERS(0), VK_F10.0 as u32);

    // Add system tray icon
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

    let ui = AppUi {
        dpi,
        ctrls: Controls {
            combo_platform,
            edit_url,
            edit_key,
            btn_show_key,
            combo_quality,
            combo_aspect,
            combo_encoder,
            chk_game,
            slider_game,
            lbl_game_pct,
            chk_mic,
            slider_mic,
            lbl_mic_pct,
            combo_mic_dev,
            chk_noise_gate,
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
        mics,
        audio_controls,
        engine: StreamEngine::new(),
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

    APP_STATE.with(|cell| {
        *cell.borrow_mut() = Some(ui);
    });
}

unsafe fn handle_command(hwnd: HWND, id: i32, notif: u32) {
    let mut ui = DeferredUi::default();
    let mut toggle_mask: Option<(HWND, usize)> = None;

    match id as usize {
        ID_TRAY_SHOW => {
            APP_STATE.with(|c| {
                if let Ok(mut b) = c.try_borrow_mut() {
                    if let Some(app) = b.as_mut() {
                        app.in_tray = false;
                        ui.restore_from_tray = true;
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

    APP_STATE.with(|cell| {
        let Ok(mut borrow) = cell.try_borrow_mut() else {
            return;
        };
        let Some(app) = borrow.as_mut() else {
            return;
        };

        match id {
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
            ID_CHK_GAME_AUDIO
            | ID_CHK_MIC_AUDIO
            | ID_CHK_NOISE_GATE
            | ID_CHK_TRAY
            | ID_CHK_BEEP
            | ID_CHK_CURSOR
            | ID_CHK_RECONNECT => {
                app.sync_config_from_ui();
                let _ = app.config.save();
            }
            ID_COMBO_QUALITY | ID_COMBO_ASPECT | ID_COMBO_ENCODER | ID_COMBO_MIC_DEV
                if notif == CBN_SELCHANGE =>
            {
                app.sync_config_from_ui();
                let _ = app.config.save();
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

        // Always fill background cleanly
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
                (s(16), s(14), s(524), s(98), None),
                (s(16), s(110), s(524), s(246), Some("STREAM DESTINATION")),
                (s(16), s(256), s(524), s(354), Some("ZERO-COPY GPU VIDEO")),
                (s(16), s(364), s(524), s(512), Some("NATIVE WASAPI AUDIO MIXER")),
                (s(16), s(518), s(524), s(554), None),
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
                        left: l + s(14),
                        top: t + s(8),
                        right: r - s(14),
                        bottom: t + s(26),
                    };
                    let mut wide = to_wide(lbl);
                    DrawTextW(hdc, &mut wide, &mut rc, DT_LEFT | DT_SINGLELINE);
                }
            }

            // Header title & hardware summary
            SetBkMode(hdc, TRANSPARENT);
            let _ = SelectObject(hdc, HGDIOBJ(st.font_title.0));
            SetTextColor(hdc, COL_TEXT);
            let mut rc_title = RECT {
                left: s(30),
                top: s(22),
                right: s(320),
                bottom: s(48),
            };
            let mut w_title = to_wide("StreamFry");
            DrawTextW(hdc, &mut w_title, &mut rc_title, DT_LEFT | DT_SINGLELINE);

            let _ = SelectObject(hdc, HGDIOBJ(st.font_small.0));
            SetTextColor(hdc, COL_MUTED);
            let mut rc_hw = RECT {
                left: s(30),
                top: s(48),
                right: s(400),
                bottom: s(68),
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
            let _ = RoundRect(hdc, s(404), s(24), s(512), s(48), s(12), s(12));
            let _ = SelectObject(hdc, HGDIOBJ(st.font_small.0));
            SetTextColor(hdc, COLORREF(0x00FF_FFFF));
            let mut rc_pill = RECT {
                left: s(404),
                top: s(24),
                right: s(512),
                bottom: s(48),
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

            // Live stats bar inside header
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
                left: s(30),
                top: s(72),
                right: s(512),
                bottom: s(92),
            };
            let mut w_stats = to_wide(&stats_line);
            DrawTextW(hdc, &mut w_stats, &mut rc_stats, DT_LEFT | DT_SINGLELINE);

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
            _ => COL_BTN_SEC,
        };

        let fill = CreateSolidBrush(bg_col);
        let pen = CreatePen(PS_SOLID, 1, COL_BORDER);
        let old_b = SelectObject(hdc, HGDIOBJ(fill.0));
        let old_p = SelectObject(hdc, HGDIOBJ(pen.0));
        let _ = RoundRect(hdc, rc.left, rc.top, rc.right, rc.bottom, 8, 8);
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
