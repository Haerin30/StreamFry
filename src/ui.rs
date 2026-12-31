use crate::audio::{list_microphones, AudioControls, AudioDevice};
use crate::config::{
    build_publish_url, AppConfig, AspectMode, CaptureMode, EncoderKind, OverlayCorner, OverlaySize,
    Platform, QualityPreset, ScenePreset,
};
use crate::d2d_theme::{
    rect_f, D2dRenderer, C_AMBER, C_AMBER_BG, C_BG, C_BORDER, C_BORDER_STRONG, C_CARD,
    C_CARD_INNER, C_ELEVATED, C_GREEN, C_GREEN_BG, C_HOVER, C_RED, C_RED_BG, C_SIDEBAR, C_TEXT,
    C_TEXT_MUTED, C_TEXT_SEC, C_WHITE_BTN, C_WHITE_BTN_FG,
};
use crate::hardware::{list_capturable_windows, HardwareInfo, WindowInfo};
use crate::preview::{PreviewParams, PreviewSurface};
use crate::streamer::{
    StreamEngine, StreamJobConfig, StreamSources, StreamState, StreamTarget, StreamTelemetry,
};
use std::cell::RefCell;
use std::mem::size_of;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use windows::core::{w, PCWSTR, PWSTR};
use windows::Win32::Foundation::{BOOL, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_USE_IMMERSIVE_DARK_MODE};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreateBitmap, CreateFontW, DeleteObject, EndPaint, InvalidateRect,
    CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET, DEFAULT_PITCH, FF_SWISS, FW_NORMAL,
    HBRUSH, HFONT, HGDIOBJ, OUT_DEFAULT_PRECIS, PAINTSTRUCT,
};
use windows::Win32::System::DataExchange::{CloseClipboard, GetClipboardData, OpenClipboard};
use windows::Win32::System::Diagnostics::Debug::Beep;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Memory::{GlobalLock, GlobalUnlock};
use windows::Win32::UI::Controls::Dialogs::{
    GetOpenFileNameW, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR, OFN_PATHMUSTEXIST, OPENFILENAMEW,
};
use windows::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetDpiForWindow};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    RegisterHotKey, ReleaseCapture, SetCapture, UnregisterHotKey, HOT_KEY_MODIFIERS, VK_F10, VK_F9,
};
use windows::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY,
    NOTIFYICONDATAW, NOTIFY_ICON_DATA_FLAGS,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreateIconIndirect, CreatePopupMenu, CreateWindowExW, DefWindowProcW,
    DestroyIcon, DestroyMenu, DestroyWindow, DispatchMessageW, GetClientRect, GetCursorPos,
    GetMessageW, GetSystemMetrics, KillTimer, LoadCursorW, MessageBoxW, PostQuitMessage,
    RegisterClassW, SetCursor, SetForegroundWindow, SetTimer, SetWindowPos, ShowWindow,
    TrackPopupMenu, TranslateMessage, CS_DBLCLKS, CS_HREDRAW, CS_VREDRAW, HICON, ICONINFO,
    IDC_ARROW, IDC_HAND, MB_ICONERROR, MB_OK, MF_SEPARATOR, MF_STRING, MSG, SM_CXSCREEN,
    SM_CYSCREEN, SWP_NOZORDER, SW_HIDE, SW_RESTORE, SW_SHOW, TPM_BOTTOMALIGN, TPM_RIGHTBUTTON,
    WINDOW_EX_STYLE, WM_APP, WM_CLOSE, WM_COMMAND, WM_CREATE, WM_DESTROY, WM_ERASEBKGND,
    WM_HOTKEY, WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_PAINT, WM_RBUTTONUP, WM_SIZE,
    WM_TIMER, WNDCLASSW, WS_CAPTION, WS_CLIPCHILDREN, WS_MINIMIZEBOX, WS_SYSMENU, WS_VISIBLE,
};

const CF_UNICODETEXT: u32 = 13;

// Base DIP canvas size (modern Obsidian Dashboard proportions)
const CLIENT_W: f32 = 1120.0;
const CLIENT_H: f32 = 700.0;
const SIDEBAR_W: f32 = 220.0;

// Tray menu IDs
const ID_TRAY_SHOW: usize = 501;
const ID_TRAY_TOGGLE_LIVE: usize = 502;
const ID_TRAY_TOGGLE_MIC: usize = 503;
const ID_TRAY_QUIT: usize = 504;

// Custom messages, timers, hotkeys
const WM_TRAY_ICON: u32 = WM_APP + 1;
const TIMER_TELEMETRY: usize = 1;
const TIMER_PREVIEW: usize = 2;
const PREVIEW_INTERVAL_MS: u32 = 90;
const HOTKEY_LIVE: i32 = 1;
const HOTKEY_MIC: i32 = 2;
const SIZE_MINIMIZED: usize = 1;

#[derive(Clone, Copy, PartialEq, Eq)]
enum NavTab {
    Studio,
    Sources,
    Audio,
    Settings,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DragTarget {
    None,
    GameSlider,
    MicSlider,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Action {
    Nav(NavTab),
    TogglePreview,
    ToggleTray,
    ToggleRec,
    ToggleLive,
    SelectScene(usize),
    ToggleSource(usize),
    // Sources page
    SetCaptureMode(CaptureMode),
    SelectDisplay(usize),
    SelectWindow(usize),
    RefreshWindows,
    ToggleWebcam,
    SelectWebcam(usize),
    SetWebcamCorner(usize),
    SetWebcamSize(usize),
    ToggleImage,
    BrowsePng,
    ClearPng,
    SetImageCorner(usize),
    SetImageSize(usize),
    // Audio page / Mixer
    GameSlider,
    MicSlider,
    ToggleGameMute,
    ToggleMicMute,
    ToggleNoiseGate,
    SelectMic(usize),
    // Settings page
    SelectPlatform(usize),
    PasteKey,
    ToggleShowKey,
    ClearKey,
    PasteUrl,
    ResetUrl,
    SelectQuality(usize),
    SelectEncoder(usize),
    SelectAspect(usize),
    ToggleBeep,
    ToggleCursor,
    ToggleReconnect,
}

struct HitItem {
    rc: D2D_RECT_F,
    action: Action,
}

#[derive(Default)]
struct Deferred {
    browse_png: bool,
    error_popup: Option<String>,
    hide_to_tray: bool,
    restore_from_tray: bool,
    set_preview_timer: Option<bool>,
    tray_tip: Option<(String, Option<u8>)>,
    repaint: bool,
    destroy_window: bool,
}

impl Deferred {
    fn apply(self, hwnd: HWND) {
        unsafe {
            if let Some((tip, icon_state)) = self.tray_tip {
                update_tray_icon(hwnd, &tip, icon_state);
            }
            if let Some(en) = self.set_preview_timer {
                if en {
                    let _ = SetTimer(hwnd, TIMER_PREVIEW, PREVIEW_INTERVAL_MS, None);
                } else {
                    let _ = KillTimer(hwnd, TIMER_PREVIEW);
                }
            }
            if self.hide_to_tray {
                let _ = KillTimer(hwnd, TIMER_PREVIEW);
                let _ = ShowWindow(hwnd, SW_HIDE);
                let _ = SetTimer(hwnd, TIMER_TELEMETRY, 1500, None);
            }
            if self.restore_from_tray {
                let _ = SetTimer(hwnd, TIMER_TELEMETRY, 250, None);
                let _ = ShowWindow(hwnd, SW_RESTORE);
                let _ = ShowWindow(hwnd, SW_SHOW);
                let _ = SetForegroundWindow(hwnd);
            }
            if self.browse_png {
                if let Some(path) = pick_png_file(hwnd) {
                    APP.with(|c| {
                        if let Ok(mut b) = c.try_borrow_mut() {
                            if let Some(app) = b.as_mut() {
                                app.config.image_overlay_path = Some(path);
                                app.config.image_overlay_enabled = true;
                                let _ = app.config.save();
                                app.update_preview_frame();
                                app.toast("PNG overlay loaded");
                            }
                        }
                    });
                    let _ = InvalidateRect(hwnd, None, false);
                }
            }
            if self.repaint {
                let _ = InvalidateRect(hwnd, None, false);
            }
            if let Some(err) = self.error_popup {
                let wide = to_wide(&err);
                MessageBoxW(
                    hwnd,
                    PCWSTR(wide.as_ptr()),
                    w!("StreamFry"),
                    MB_OK | MB_ICONERROR,
                );
            }
            if self.destroy_window {
                let _ = DestroyWindow(hwnd);
            }
        }
    }
}

struct App {
    dpi: u32,
    d2d: Option<D2dRenderer>,
    preview_label_font: HFONT,
    icon_ready: HICON,
    icon_live: HICON,
    icon_test: HICON,
    tab: NavTab,
    config: AppConfig,
    hardware: HardwareInfo,
    windows: Vec<WindowInfo>,
    mics: Vec<AudioDevice>,
    audio_controls: Arc<AudioControls>,
    engine: StreamEngine,
    preview: Option<PreviewSurface>,
    telemetry: StreamTelemetry,
    hits: Vec<HitItem>,
    hover: Option<Action>,
    drag: DragTarget,
    game_slider_rc: D2D_RECT_F,
    mic_slider_rc: D2D_RECT_F,
    key_visible: bool,
    status_note: String,
    in_tray: bool,
    tray_added: bool,
    last_tray_state: u8,
    quitting: bool,
}

impl Drop for App {
    fn drop(&mut self) {
        unsafe {
            let _ = DeleteObject(HGDIOBJ(self.preview_label_font.0));
            let _ = DestroyIcon(self.icon_ready);
            let _ = DestroyIcon(self.icon_live);
            let _ = DestroyIcon(self.icon_test);
        }
    }
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

impl App {
    fn toast(&mut self, msg: impl Into<String>) {
        self.status_note = msg.into();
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

    fn selected_window_hwnd(&self) -> Option<isize> {
        let title = self.config.window_title.as_deref()?;
        self.windows.iter().find(|w| w.title == title).map(|w| w.hwnd)
    }

    fn update_preview_frame(&mut self) {
        if !self.config.preview_enabled || self.in_tray {
            return;
        }
        let disp = self.hardware.display_by_index(self.config.display_index);
        let win_hwnd = if self.config.capture_mode == CaptureMode::Window {
            self.selected_window_hwnd()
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
            surf.update_frame(&params, self.preview_label_font);
            if let Some(ref d2d) = self.d2d {
                d2d.upload_preview(surf.bgra_pixels());
            }
        }
    }

    fn build_stream_sources(&self) -> StreamSources {
        StreamSources {
            capture_mode: self.config.capture_mode,
            display: self.hardware.display_by_index(self.config.display_index),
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

    fn apply_scene(&mut self, scene: ScenePreset) {
        self.config.active_scene = scene;
        match scene {
            ScenePreset::GameplayMaxFps => {
                self.config.capture_mode = CaptureMode::Display;
                self.config.webcam_enabled = false;
                self.config.image_overlay_enabled = false;
            }
            ScenePreset::GameplayWebcam => {
                self.config.capture_mode = CaptureMode::Display;
                self.config.webcam_enabled = true;
                self.config.image_overlay_enabled = false;
            }
            ScenePreset::FullStudio => {
                self.config.capture_mode = CaptureMode::Display;
                self.config.webcam_enabled = true;
                if self.config.image_overlay_path.is_some() {
                    self.config.image_overlay_enabled = true;
                }
            }
            ScenePreset::WindowFocus => {
                self.config.capture_mode = CaptureMode::Window;
                if self.config.window_title.is_none() {
                    self.config.window_title = self.windows.first().map(|w| w.title.clone());
                }
            }
        }
        let _ = self.config.save();
        self.update_preview_frame();
        self.toast(format!("Switched scene: {}", scene.label()));
    }

    fn toggle_live(&mut self, from_hotkey: bool, out: &mut Deferred) {
        if self.engine.is_active() {
            self.engine.stop();
            if from_hotkey && self.config.beep_on_hotkey {
                play_beep(440, 90);
            }
            self.refresh_telemetry(out);
            return;
        }
        let Some(ffmpeg_path) = self.hardware.ffmpeg_path.clone() else {
            out.error_popup = Some("FFmpeg not found. Install via: winget install Gyan.FFmpeg".into());
            return;
        };
        let ingest = self.config.ingest_url(self.config.platform);
        let key = self.config.get_stream_key(self.config.platform);
        let publish_url = match build_publish_url(&ingest, &key) {
            Ok(u) => u,
            Err(msg) => {
                if from_hotkey && self.config.beep_on_hotkey {
                    play_beep(280, 140);
                }
                self.tab = NavTab::Settings;
                self.toast(msg.clone());
                out.repaint = true;
                if !self.in_tray {
                    out.error_popup = Some(format!(
                        "{msg}\n\nTip: Copy your Stream Key from {}, then click 'Paste Key' on the Settings tab.",
                        self.config.platform.label()
                    ));
                }
                return;
            }
        };

        let job = StreamJobConfig {
            ffmpeg_path,
            encoder: self.hardware.resolve_encoder(self.config.encoder),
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
            out.error_popup = Some(e);
            return;
        }
        if from_hotkey && self.config.beep_on_hotkey {
            play_beep(880, 80);
        }
        self.refresh_telemetry(out);
    }

    fn toggle_rec(&mut self, out: &mut Deferred) {
        if self.engine.is_active() {
            self.engine.stop();
            self.refresh_telemetry(out);
            return;
        }
        let Some(ffmpeg_path) = self.hardware.ffmpeg_path.clone() else {
            out.error_popup = Some("FFmpeg not found. Install via: winget install Gyan.FFmpeg".into());
            return;
        };
        let job = StreamJobConfig {
            ffmpeg_path,
            encoder: self.hardware.resolve_encoder(self.config.encoder),
            quality: self.config.quality,
            aspect_mode: self.config.aspect_mode,
            draw_mouse: self.config.draw_mouse,
            auto_reconnect: false,
            mic_device_id: self.config.mic_device_id.clone(),
            sources: self.build_stream_sources(),
            target: StreamTarget::LocalTest {
                save_mp4: Some(default_test_clip_path()),
            },
        };
        if let Err(e) = self.engine.start(job, Arc::clone(&self.audio_controls)) {
            out.error_popup = Some(e);
            return;
        }
        self.refresh_telemetry(out);
    }

    fn toggle_mic_mute(&mut self, from_hotkey: bool, out: &mut Deferred) {
        self.config.mic_enabled = !self.config.mic_enabled;
        self.push_audio_atomics();
        let _ = self.config.save();
        if from_hotkey && self.config.beep_on_hotkey {
            play_beep(if self.config.mic_enabled { 740 } else { 360 }, 65);
        }
        self.toast(if self.config.mic_enabled {
            "Microphone unmuted"
        } else {
            "Microphone muted"
        });
        out.repaint = true;
    }

    fn refresh_telemetry(&mut self, out: &mut Deferred) {
        self.telemetry = self.engine.snapshot();
        if self.tray_added {
            let (code, prefix) = match &self.telemetry.state {
                StreamState::Live => (1u8, "LIVE"),
                StreamState::Testing => (2u8, "REC"),
                StreamState::Starting | StreamState::Reconnecting => (2u8, "CONN"),
                StreamState::Error(_) => (3u8, "ERR"),
                StreamState::Idle => (0u8, "READY"),
            };
            let tip = if matches!(
                self.telemetry.state,
                StreamState::Live | StreamState::Testing
            ) {
                format!(
                    "StreamFry {prefix} | {} | {:.0} fps | {:.0} kbps | {:.0} MB",
                    format_uptime(self.telemetry.elapsed_secs),
                    self.telemetry.fps,
                    self.telemetry.bitrate_kbps,
                    self.telemetry.total_ram_mb
                )
            } else {
                format!(
                    "StreamFry ({prefix}) | RAM {:.0} MB | F9=Live F10=Mic",
                    self.telemetry.total_ram_mb
                )
            };
            let icon_change = if code != self.last_tray_state {
                self.last_tray_state = code;
                Some(code)
            } else {
                None
            };
            out.tray_tip = Some((tip, icon_change));
        }
        if !self.in_tray {
            out.repaint = true;
        }
    }

    fn update_slider_from_dip_x(&mut self, x: f32) {
        let rc = match self.drag {
            DragTarget::GameSlider => self.game_slider_rc,
            DragTarget::MicSlider => self.mic_slider_rc,
            DragTarget::None => return,
        };
        let w = (rc.right - rc.left).max(1.0);
        let frac = ((x - rc.left) / w).clamp(0.0, 1.0);
        let pct = (frac * 200.0).round() as u32;
        match self.drag {
            DragTarget::GameSlider => {
                self.config.game_volume_pct = pct;
                if pct > 0 && !self.config.game_audio_enabled {
                    self.config.game_audio_enabled = true;
                }
            }
            DragTarget::MicSlider => {
                self.config.mic_volume_pct = pct;
                if pct > 0 && !self.config.mic_enabled {
                    self.config.mic_enabled = true;
                }
            }
            DragTarget::None => {}
        }
        self.push_audio_atomics();
    }

    fn px_to_dip(&self, x: i32, y: i32) -> (f32, f32) {
        let scale = self.dpi.max(96) as f32 / 96.0;
        (x as f32 / scale, y as f32 / scale)
    }

    fn hit_test(&self, x: f32, y: f32) -> Option<Action> {
        for h in self.hits.iter().rev() {
            if x >= h.rc.left && x <= h.rc.right && y >= h.rc.top && y <= h.rc.bottom {
                return Some(h.action);
            }
        }
        None
    }

    fn push_hit(&mut self, rc: D2D_RECT_F, action: Action) {
        self.hits.push(HitItem { rc, action });
    }
}

pub fn run_app() {
    unsafe {
        let hinstance = GetModuleHandleW(None).unwrap_or_default();
        let class_name = w!("StreamFryMainWindow");
        let app_icon = create_dot_icon(0x22, 0xC5, 0x5E);

        let wc = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW | CS_DBLCLKS,
            lpfnWndProc: Some(wnd_proc),
            hInstance: hinstance.into(),
            hIcon: app_icon,
            hbrBackground: HBRUSH::default(),
            lpszClassName: class_name,
            ..Default::default()
        };
        RegisterClassW(&wc);

        let style = WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_CLIPCHILDREN | WS_VISIBLE;
        let scr_w = GetSystemMetrics(SM_CXSCREEN);
        let scr_h = GetSystemMetrics(SM_CYSCREEN);

        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            class_name,
            w!("StreamFry"),
            style,
            80,
            40,
            CLIENT_W as i32,
            CLIENT_H as i32,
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
        let mut adj = RECT {
            left: 0,
            top: 0,
            right: (CLIENT_W * dpi as f32 / 96.0).round() as i32,
            bottom: (CLIENT_H * dpi as f32 / 96.0).round() as i32,
        };
        let _ = AdjustWindowRectExForDpi(&mut adj, style, false, WINDOW_EX_STYLE(0), dpi);
        let win_w = adj.right - adj.left;
        let win_h = adj.bottom - adj.top;
        let cx = ((scr_w - win_w) / 2).max(8);
        let cy = ((scr_h - win_h) / 2).max(8);
        let _ = SetWindowPos(hwnd, None, cx, cy, win_w, win_h, SWP_NOZORDER);

        // Ensure Direct2D render target matches final resized client rect
        let mut cli = RECT::default();
        let _ = GetClientRect(hwnd, &mut cli);
        APP.with(|c| {
            if let Ok(mut b) = c.try_borrow_mut() {
                if let Some(app) = b.as_mut() {
                    app.dpi = dpi;
                    if let Some(ref d2d) = app.d2d {
                        d2d.resize(
                            (cli.right - cli.left).max(1) as u32,
                            (cli.bottom - cli.top).max(1) as u32,
                        );
                    }
                    if app.config.preview_enabled {
                        app.update_preview_frame();
                    }
                }
            }
        });
        let _ = InvalidateRect(hwnd, None, false);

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
            init_app(hwnd);
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            paint_d2d(hwnd);
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let px = (lparam.0 & 0xFFFF) as i16 as i32;
            let py = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            let mut repaint = false;
            let mut hand = false;

            APP.with(|c| {
                if let Ok(mut b) = c.try_borrow_mut() {
                    if let Some(app) = b.as_mut() {
                        let (dx, dy) = app.px_to_dip(px, py);
                        if app.drag != DragTarget::None {
                            app.update_slider_from_dip_x(dx);
                            repaint = true;
                            hand = true;
                        } else {
                            let h = app.hit_test(dx, dy);
                            hand = h.is_some();
                            if app.hover != h {
                                app.hover = h;
                                repaint = true;
                            }
                        }
                    }
                }
            });

            if let Ok(cur) = LoadCursorW(None, if hand { IDC_HAND } else { IDC_ARROW }) {
                let _ = SetCursor(cur);
            }
            if repaint {
                let _ = InvalidateRect(hwnd, None, false);
            }
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let px = (lparam.0 & 0xFFFF) as i16 as i32;
            let py = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            let mut out = Deferred::default();
            let mut start_drag = false;

            APP.with(|c| {
                if let Ok(mut b) = c.try_borrow_mut() {
                    if let Some(app) = b.as_mut() {
                        let (dx, dy) = app.px_to_dip(px, py);
                        if let Some(act) = app.hit_test(dx, dy) {
                            handle_action(hwnd, app, act, dx, &mut out, &mut start_drag);
                        }
                    }
                }
            });

            if start_drag {
                let _ = SetCapture(hwnd);
            }
            out.apply(hwnd);
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let mut end_drag = false;
            APP.with(|c| {
                if let Ok(mut b) = c.try_borrow_mut() {
                    if let Some(app) = b.as_mut() {
                        if app.drag != DragTarget::None {
                            app.drag = DragTarget::None;
                            let _ = app.config.save();
                            end_drag = true;
                        }
                    }
                }
            });
            if end_drag {
                let _ = ReleaseCapture();
            }
            LRESULT(0)
        }
        WM_HOTKEY => {
            let id = wparam.0 as i32;
            let mut out = Deferred::default();
            APP.with(|c| {
                if let Ok(mut b) = c.try_borrow_mut() {
                    if let Some(app) = b.as_mut() {
                        match id {
                            HOTKEY_LIVE => app.toggle_live(true, &mut out),
                            HOTKEY_MIC => app.toggle_mic_mute(true, &mut out),
                            _ => {}
                        }
                    }
                }
            });
            out.apply(hwnd);
            LRESULT(0)
        }
        WM_TIMER => {
            if wparam.0 == TIMER_TELEMETRY {
                let mut out = Deferred::default();
                APP.with(|c| {
                    if let Ok(mut b) = c.try_borrow_mut() {
                        if let Some(app) = b.as_mut() {
                            app.refresh_telemetry(&mut out);
                        }
                    }
                });
                out.apply(hwnd);
            } else if wparam.0 == TIMER_PREVIEW {
                let mut paint = false;
                APP.with(|c| {
                    if let Ok(mut b) = c.try_borrow_mut() {
                        if let Some(app) = b.as_mut() {
                            if app.config.preview_enabled
                                && !app.in_tray
                                && app.tab == NavTab::Studio
                            {
                                app.update_preview_frame();
                                paint = true;
                            }
                        }
                    }
                });
                if paint {
                    let _ = InvalidateRect(hwnd, None, false);
                }
            }
            LRESULT(0)
        }
        WM_COMMAND => {
            let id = (wparam.0 & 0xFFFF) as usize;
            let mut out = Deferred::default();
            match id {
                ID_TRAY_SHOW => {
                    APP.with(|c| {
                        if let Ok(mut b) = c.try_borrow_mut() {
                            if let Some(app) = b.as_mut() {
                                app.in_tray = false;
                                out.restore_from_tray = true;
                                out.set_preview_timer = Some(app.config.preview_enabled);
                                app.refresh_telemetry(&mut out);
                            }
                        }
                    });
                }
                ID_TRAY_TOGGLE_LIVE => {
                    APP.with(|c| {
                        if let Ok(mut b) = c.try_borrow_mut() {
                            if let Some(app) = b.as_mut() {
                                app.toggle_live(false, &mut out);
                            }
                        }
                    });
                }
                ID_TRAY_TOGGLE_MIC => {
                    APP.with(|c| {
                        if let Ok(mut b) = c.try_borrow_mut() {
                            if let Some(app) = b.as_mut() {
                                app.toggle_mic_mute(false, &mut out);
                            }
                        }
                    });
                }
                ID_TRAY_QUIT => {
                    APP.with(|c| {
                        if let Ok(mut b) = c.try_borrow_mut() {
                            if let Some(app) = b.as_mut() {
                                app.quitting = true;
                            }
                        }
                    });
                    out.destroy_window = true;
                }
                _ => {}
            }
            out.apply(hwnd);
            LRESULT(0)
        }
        WM_SIZE => {
            let w = (lparam.0 & 0xFFFF) as u32;
            let h = ((lparam.0 >> 16) & 0xFFFF) as u32;
            let mut out = Deferred::default();
            APP.with(|c| {
                if let Ok(mut b) = c.try_borrow_mut() {
                    if let Some(app) = b.as_mut() {
                        if wparam.0 == SIZE_MINIMIZED {
                            if app.config.minimize_to_tray && !app.in_tray {
                                app.in_tray = true;
                                out.hide_to_tray = true;
                            }
                        } else if w > 0 && h > 0 {
                            if let Some(ref d2d) = app.d2d {
                                d2d.resize(w, h);
                            }
                        }
                    }
                }
            });
            out.apply(hwnd);
            LRESULT(0)
        }
        WM_TRAY_ICON => {
            let ev = (lparam.0 & 0xFFFF) as u32;
            if ev == WM_LBUTTONDBLCLK || ev == WM_LBUTTONUP {
                let mut out = Deferred::default();
                APP.with(|c| {
                    if let Ok(mut b) = c.try_borrow_mut() {
                        if let Some(app) = b.as_mut() {
                            app.in_tray = false;
                            out.restore_from_tray = true;
                            out.set_preview_timer = Some(app.config.preview_enabled);
                            app.refresh_telemetry(&mut out);
                        }
                    }
                });
                out.apply(hwnd);
            } else if ev == WM_RBUTTONUP {
                show_tray_menu(hwnd);
            }
            LRESULT(0)
        }
        WM_CLOSE => {
            let mut out = Deferred::default();
            APP.with(|c| {
                if let Ok(mut b) = c.try_borrow_mut() {
                    if let Some(app) = b.as_mut() {
                        let _ = app.config.save();
                        if app.config.minimize_to_tray && !app.quitting {
                            app.in_tray = true;
                            out.hide_to_tray = true;
                        } else {
                            out.destroy_window = true;
                        }
                    } else {
                        out.destroy_window = true;
                    }
                }
            });
            out.apply(hwnd);
            LRESULT(0)
        }
        WM_DESTROY => {
            let _ = KillTimer(hwnd, TIMER_TELEMETRY);
            let _ = KillTimer(hwnd, TIMER_PREVIEW);
            let _ = UnregisterHotKey(hwnd, HOTKEY_LIVE);
            let _ = UnregisterHotKey(hwnd, HOTKEY_MIC);
            APP.with(|c| {
                if let Some(mut app) = c.borrow_mut().take() {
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
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

unsafe fn init_app(hwnd: HWND) {
    let dpi = GetDpiForWindow(hwnd).max(96);
    let mut cli = RECT::default();
    let _ = GetClientRect(hwnd, &mut cli);
    let d2d = D2dRenderer::new(
        hwnd,
        (cli.right - cli.left).max(1) as u32,
        (cli.bottom - cli.top).max(1) as u32,
        dpi,
    )
    .ok();

    let preview_label_font = CreateFontW(
        -12,
        0,
        0,
        0,
        FW_NORMAL.0 as i32,
        0,
        0,
        0,
        DEFAULT_CHARSET.0 as u32,
        OUT_DEFAULT_PRECIS.0 as u32,
        CLIP_DEFAULT_PRECIS.0 as u32,
        CLEARTYPE_QUALITY.0 as u32,
        (DEFAULT_PITCH.0 | FF_SWISS.0) as u32,
        w!("Segoe UI"),
    );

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

    let icon_ready = create_dot_icon(0x22, 0xC5, 0x5E);
    let icon_live = create_dot_icon(0xEF, 0x44, 0x44);
    let icon_test = create_dot_icon(0xF5, 0x9E, 0x0B);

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

    let app = App {
        dpi,
        d2d,
        preview_label_font,
        icon_ready,
        icon_live,
        icon_test,
        tab: NavTab::Studio,
        config,
        hardware,
        windows,
        mics,
        audio_controls,
        engine: StreamEngine::new(),
        preview: PreviewSurface::new(),
        telemetry: StreamTelemetry::default(),
        hits: Vec::with_capacity(64),
        hover: None,
        drag: DragTarget::None,
        game_slider_rc: rect_f(0.0, 0.0, 0.0, 0.0),
        mic_slider_rc: rect_f(0.0, 0.0, 0.0, 0.0),
        key_visible: false,
        status_note: String::new(),
        in_tray: false,
        tray_added,
        last_tray_state: 0,
        quitting: false,
    };

    APP.with(|c| *c.borrow_mut() = Some(app));
}

fn handle_action(
    hwnd: HWND,
    app: &mut App,
    act: Action,
    dip_x: f32,
    out: &mut Deferred,
    start_drag: &mut bool,
) {
    match act {
        Action::Nav(tab) => {
            app.tab = tab;
            if tab == NavTab::Sources {
                app.windows = list_capturable_windows(hwnd);
            } else if tab == NavTab::Studio && app.config.preview_enabled {
                app.update_preview_frame();
            }
            out.repaint = true;
        }
        Action::TogglePreview => {
            app.config.preview_enabled = !app.config.preview_enabled;
            let en = app.config.preview_enabled;
            out.set_preview_timer = Some(en);
            if en {
                app.update_preview_frame();
            }
            let _ = app.config.save();
            out.repaint = true;
        }
        Action::ToggleTray => {
            app.config.minimize_to_tray = !app.config.minimize_to_tray;
            let _ = app.config.save();
            out.repaint = true;
        }
        Action::ToggleRec => app.toggle_rec(out),
        Action::ToggleLive => app.toggle_live(false, out),
        Action::SelectScene(idx) => {
            if let Some(&sc) = ScenePreset::ALL.get(idx) {
                app.apply_scene(sc);
                out.repaint = true;
            }
        }
        Action::ToggleSource(idx) => {
            match idx {
                0 => app.config.capture_mode = CaptureMode::Display,
                1 => {
                    app.config.capture_mode = CaptureMode::Window;
                    if app.config.window_title.is_none() {
                        app.windows = list_capturable_windows(hwnd);
                        app.config.window_title = app.windows.first().map(|w| w.title.clone());
                    }
                }
                2 => app.config.webcam_enabled = !app.config.webcam_enabled,
                3 => {
                    if app.config.image_overlay_path.is_none() {
                        out.browse_png = true;
                    } else {
                        app.config.image_overlay_enabled = !app.config.image_overlay_enabled;
                    }
                }
                _ => {}
            }
            let _ = app.config.save();
            app.update_preview_frame();
            out.repaint = true;
        }
        Action::SetCaptureMode(mode) => {
            app.config.capture_mode = mode;
            if mode == CaptureMode::Window {
                app.windows = list_capturable_windows(hwnd);
                if app.config.window_title.is_none() {
                    app.config.window_title = app.windows.first().map(|w| w.title.clone());
                }
            }
            let _ = app.config.save();
            app.update_preview_frame();
            out.repaint = true;
        }
        Action::SelectDisplay(i) => {
            app.config.display_index = i as u32;
            app.config.capture_mode = CaptureMode::Display;
            let _ = app.config.save();
            app.update_preview_frame();
            out.repaint = true;
        }
        Action::SelectWindow(i) => {
            if let Some(w) = app.windows.get(i) {
                app.config.window_title = Some(w.title.clone());
                app.config.capture_mode = CaptureMode::Window;
                let _ = app.config.save();
                app.update_preview_frame();
                out.repaint = true;
            }
        }
        Action::RefreshWindows => {
            app.windows = list_capturable_windows(hwnd);
            app.toast("Refreshed open windows");
            out.repaint = true;
        }
        Action::ToggleWebcam => {
            app.config.webcam_enabled = !app.config.webcam_enabled;
            let _ = app.config.save();
            app.update_preview_frame();
            out.repaint = true;
        }
        Action::SelectWebcam(i) => {
            if let Some(cam) = app.hardware.webcams.get(i) {
                app.config.webcam_name = Some(cam.clone());
                let _ = app.config.save();
                app.update_preview_frame();
                out.repaint = true;
            }
        }
        Action::SetWebcamCorner(i) => {
            app.config.webcam_corner = OverlayCorner::from_pip_index(i);
            let _ = app.config.save();
            app.update_preview_frame();
            out.repaint = true;
        }
        Action::SetWebcamSize(i) => {
            app.config.webcam_size = OverlaySize::from_index(i);
            let _ = app.config.save();
            app.update_preview_frame();
            out.repaint = true;
        }
        Action::ToggleImage => {
            if app.config.image_overlay_path.is_none() && !app.config.image_overlay_enabled {
                out.browse_png = true;
            } else {
                app.config.image_overlay_enabled = !app.config.image_overlay_enabled;
                let _ = app.config.save();
                app.update_preview_frame();
                out.repaint = true;
            }
        }
        Action::BrowsePng => out.browse_png = true,
        Action::ClearPng => {
            app.config.image_overlay_path = None;
            app.config.image_overlay_enabled = false;
            let _ = app.config.save();
            app.update_preview_frame();
            out.repaint = true;
        }
        Action::SetImageCorner(i) => {
            app.config.image_overlay_corner = OverlayCorner::from_image_index(i);
            let _ = app.config.save();
            app.update_preview_frame();
            out.repaint = true;
        }
        Action::SetImageSize(i) => {
            app.config.image_overlay_size = OverlaySize::from_index(i);
            let _ = app.config.save();
            app.update_preview_frame();
            out.repaint = true;
        }
        Action::GameSlider => {
            app.drag = DragTarget::GameSlider;
            app.update_slider_from_dip_x(dip_x);
            *start_drag = true;
            out.repaint = true;
        }
        Action::MicSlider => {
            app.drag = DragTarget::MicSlider;
            app.update_slider_from_dip_x(dip_x);
            *start_drag = true;
            out.repaint = true;
        }
        Action::ToggleGameMute => {
            app.config.game_audio_enabled = !app.config.game_audio_enabled;
            app.push_audio_atomics();
            let _ = app.config.save();
            out.repaint = true;
        }
        Action::ToggleMicMute => app.toggle_mic_mute(false, out),
        Action::ToggleNoiseGate => {
            app.config.mic_noise_gate = !app.config.mic_noise_gate;
            app.push_audio_atomics();
            let _ = app.config.save();
            out.repaint = true;
        }
        Action::SelectMic(idx) => {
            app.config.mic_device_id = if idx == 0 {
                None
            } else {
                app.mics.get(idx - 1).map(|m| m.id.clone())
            };
            let _ = app.config.save();
            out.repaint = true;
        }
        Action::SelectPlatform(i) => {
            app.config.platform = Platform::from_index(i);
            let _ = app.config.save();
            out.repaint = true;
        }
        Action::PasteKey => {
            if let Some(clip) = read_clipboard_text(hwnd) {
                let trimmed = clip.trim();
                if !trimmed.is_empty() {
                    let p = app.config.platform;
                    app.config.set_stream_key(p, trimmed);
                    let _ = app.config.save();
                    app.toast(format!("Stream key saved & encrypted for {}", p.label()));
                } else {
                    app.toast("Clipboard is empty");
                }
            } else {
                app.toast("Clipboard has no text to paste");
            }
            out.repaint = true;
        }
        Action::ToggleShowKey => {
            app.key_visible = !app.key_visible;
            out.repaint = true;
        }
        Action::ClearKey => {
            let p = app.config.platform;
            app.config.set_stream_key(p, "");
            let _ = app.config.save();
            app.toast("Stream key cleared");
            out.repaint = true;
        }
        Action::PasteUrl => {
            if let Some(clip) = read_clipboard_text(hwnd) {
                let trimmed = clip.trim();
                if trimmed.starts_with("rtmp://") || trimmed.starts_with("rtmps://") {
                    let p = app.config.platform;
                    app.config.set_ingest_url(p, trimmed.to_string());
                    let _ = app.config.save();
                    app.toast("Ingest URL updated");
                } else {
                    app.toast("Clipboard URL must start with rtmp:// or rtmps://");
                }
            }
            out.repaint = true;
        }
        Action::ResetUrl => {
            let p = app.config.platform;
            app.config
                .set_ingest_url(p, p.default_ingest_url().to_string());
            let _ = app.config.save();
            app.toast("Reset to official ingest URL");
            out.repaint = true;
        }
        Action::SelectQuality(i) => {
            app.config.quality = QualityPreset::from_index(i);
            let _ = app.config.save();
            out.repaint = true;
        }
        Action::SelectEncoder(i) => {
            app.config.encoder = EncoderKind::from_index(i);
            let _ = app.config.save();
            out.repaint = true;
        }
        Action::SelectAspect(i) => {
            app.config.aspect_mode = AspectMode::from_index(i);
            let _ = app.config.save();
            app.update_preview_frame();
            out.repaint = true;
        }
        Action::ToggleBeep => {
            app.config.beep_on_hotkey = !app.config.beep_on_hotkey;
            let _ = app.config.save();
            out.repaint = true;
        }
        Action::ToggleCursor => {
            app.config.draw_mouse = !app.config.draw_mouse;
            let _ = app.config.save();
            out.repaint = true;
        }
        Action::ToggleReconnect => {
            app.config.auto_reconnect = !app.config.auto_reconnect;
            let _ = app.config.save();
            out.repaint = true;
        }
    }
}

unsafe fn paint_d2d(hwnd: HWND) {
    let mut ps = PAINTSTRUCT::default();
    let _ = BeginPaint(hwnd, &mut ps);

    APP.with(|c| {
        let Ok(mut b) = c.try_borrow_mut() else {
            return;
        };
        let Some(app) = b.as_mut() else {
            return;
        };
        if app.d2d.is_none() {
            return;
        }

        // Rebuild interactive hit regions in exact lockstep with rendering
        app.hits.clear();
        let d2d_ptr: *const D2dRenderer = app.d2d.as_ref().unwrap() as *const D2dRenderer;
        let d = &*d2d_ptr;

        d.rt.BeginDraw();
        d.rt.Clear(Some(&C_BG));

        draw_sidebar(app, d);
        draw_top_header(app, d);

        match app.tab {
            NavTab::Studio => draw_studio_page(app, d),
            NavTab::Sources => draw_sources_page(app, d),
            NavTab::Audio => draw_audio_page(app, d),
            NavTab::Settings => draw_settings_page(app, d),
        }

        let _ = d.rt.EndDraw(None, None);
    });

    let _ = EndPaint(hwnd, &ps);
}

fn draw_sidebar(app: &mut App, d: &D2dRenderer) {
    d.fill_rect(rect_f(0.0, 0.0, SIDEBAR_W, CLIENT_H), C_SIDEBAR);
    d.line(SIDEBAR_W, 0.0, SIDEBAR_W, CLIENT_H, C_BORDER, 1.0);

    // Brand mark + StreamFry
    d.icon_brand(20.0, 22.0);
    d.text_left(
        "StreamFry",
        rect_f(42.0, 14.0, 180.0, 44.0),
        &d.fmt_card_title,
        C_TEXT,
    );

    // Quick Action pill (echoing Search... ⌘K in reference photo)
    let is_live = matches!(app.telemetry.state, StreamState::Live);
    let quick_rc = rect_f(16.0, 58.0, SIDEBAR_W - 16.0, 90.0);
    let quick_hov = app.hover == Some(Action::ToggleLive);
    d.card(
        quick_rc,
        8.0,
        if quick_hov { C_ELEVATED } else { C_CARD },
        if is_live { C_RED } else { C_BORDER },
    );
    d.fill_circle(
        quick_rc.left + 14.0,
        (quick_rc.top + quick_rc.bottom) * 0.5,
        3.5,
        if is_live { C_RED } else { C_GREEN },
    );
    d.text_left(
        if is_live { "End Stream" } else { "Quick Go Live" },
        rect_f(quick_rc.left + 26.0, quick_rc.top, quick_rc.right - 38.0, quick_rc.bottom),
        &d.fmt_small,
        C_TEXT_SEC,
    );
    d.fill_rounded(
        rect_f(quick_rc.right - 34.0, quick_rc.top + 6.0, quick_rc.right - 8.0, quick_rc.bottom - 6.0),
        5.0,
        C_ELEVATED,
    );
    d.text_center(
        "F9",
        rect_f(quick_rc.right - 34.0, quick_rc.top + 6.0, quick_rc.right - 8.0, quick_rc.bottom - 6.0),
        &d.fmt_micro,
        C_TEXT_MUTED,
    );
    app.push_hit(quick_rc, Action::ToggleLive);

    // Section: Studio
    d.text_left(
        "Studio",
        rect_f(20.0, 108.0, SIDEBAR_W - 16.0, 128.0),
        &d.fmt_micro,
        C_TEXT_MUTED,
    );
    let studio_items = [
        (NavTab::Studio, "Studio", 132.0),
        (NavTab::Sources, "Sources", 170.0),
        (NavTab::Audio, "Audio Mixer", 208.0),
    ];
    for (tab, label, y) in studio_items {
        let rc = rect_f(14.0, y, SIDEBAR_W - 14.0, y + 34.0);
        let active = app.tab == tab;
        let hov = app.hover == Some(Action::Nav(tab));
        if active {
            d.fill_rounded(rc, 8.0, C_ELEVATED);
        } else if hov {
            d.fill_rounded(rc, 8.0, C_HOVER);
        }
        let col = if active { C_TEXT } else { C_TEXT_SEC };
        match tab {
            NavTab::Studio => d.icon_grid(26.0, y + 10.0, col),
            NavTab::Sources => d.icon_monitor(26.0, y + 10.0, col),
            NavTab::Audio => d.icon_audio(26.0, y + 10.0, col),
            NavTab::Settings => {}
        }
        d.text_left(
            label,
            rect_f(48.0, y, rc.right - 10.0, y + 34.0),
            if active { &d.fmt_body_med } else { &d.fmt_body },
            col,
        );
        app.push_hit(rc, Action::Nav(tab));
    }

    // Section: System
    d.text_left(
        "System",
        rect_f(20.0, 260.0, SIDEBAR_W - 16.0, 280.0),
        &d.fmt_micro,
        C_TEXT_MUTED,
    );
    let set_rc = rect_f(14.0, 284.0, SIDEBAR_W - 14.0, 318.0);
    let set_act = app.tab == NavTab::Settings;
    let set_hov = app.hover == Some(Action::Nav(NavTab::Settings));
    if set_act {
        d.fill_rounded(set_rc, 8.0, C_ELEVATED);
    } else if set_hov {
        d.fill_rounded(set_rc, 8.0, C_HOVER);
    }
    let scol = if set_act { C_TEXT } else { C_TEXT_SEC };
    d.icon_gear(26.0, 294.0, scol);
    d.text_left(
        "Settings",
        rect_f(48.0, 284.0, set_rc.right - 10.0, 318.0),
        if set_act { &d.fmt_body_med } else { &d.fmt_body },
        scol,
    );
    app.push_hit(set_rc, Action::Nav(NavTab::Settings));

    // Bottom info card (echoing "What's new?" card in reference photo)
    let info_rc = rect_f(16.0, 476.0, SIDEBAR_W - 16.0, 610.0);
    d.card(info_rc, 12.0, C_CARD, C_BORDER);
    d.text_left(
        "Zero-Bloat Engine",
        rect_f(28.0, 488.0, info_rc.right - 12.0, 508.0),
        &d.fmt_small_med,
        C_TEXT,
    );
    let enc_label = app.hardware.resolve_encoder(app.config.encoder).label();
    let bullets = [
        format!("•  {}", app.hardware.gpu_name),
        format!("•  {enc_label} hardware"),
        "•  F9 Live · F10 Mute Mic".to_string(),
        "•  Tray pauses preview".to_string(),
    ];
    for (idx, line) in bullets.iter().enumerate() {
        let y = 514.0 + idx as f32 * 22.0;
        d.text_left(
            line,
            rect_f(28.0, y, info_rc.right - 10.0, y + 20.0),
            &d.fmt_small,
            C_TEXT_SEC,
        );
    }

    // Bottom destination summary card (echoing bottom Customizer card in photo)
    let plat_rc = rect_f(16.0, 624.0, SIDEBAR_W - 16.0, 682.0);
    d.card(
        plat_rc,
        10.0,
        if app.hover == Some(Action::Nav(NavTab::Settings)) {
            C_ELEVATED
        } else {
            C_CARD
        },
        C_BORDER,
    );
    let has_key = !app.config.get_stream_key(app.config.platform).is_empty();
    d.text_left(
        app.config.platform.label(),
        rect_f(28.0, 632.0, plat_rc.right - 12.0, 652.0),
        &d.fmt_small_med,
        C_TEXT,
    );
    d.text_left(
        if has_key {
            "Stream key encrypted"
        } else {
            "Add stream key →"
        },
        rect_f(28.0, 654.0, plat_rc.right - 12.0, 672.0),
        &d.fmt_micro,
        if has_key { C_GREEN } else { C_AMBER },
    );
    app.push_hit(plat_rc, Action::Nav(NavTab::Settings));
}

fn draw_top_header(app: &mut App, d: &D2dRenderer) {
    let page_title = match app.tab {
        NavTab::Studio => "Studio",
        NavTab::Sources => "Sources",
        NavTab::Audio => "Audio Mixer",
        NavTab::Settings => "Settings",
    };
    d.text_left(
        page_title,
        rect_f(246.0, 18.0, 400.0, 52.0),
        &d.fmt_page_title,
        C_TEXT,
    );

    // Live status pill next to title
    let (pill_bg, pill_fg, pill_dot, pill_lbl) = match &app.telemetry.state {
        StreamState::Live => (
            C_RED_BG,
            C_RED,
            C_RED,
            format!("Live · {}", format_uptime(app.telemetry.elapsed_secs)),
        ),
        StreamState::Testing => (
            C_AMBER_BG,
            C_AMBER,
            C_AMBER,
            format!("REC · {}", format_uptime(app.telemetry.elapsed_secs)),
        ),
        StreamState::Starting => (C_AMBER_BG, C_AMBER, C_AMBER, "Connecting...".into()),
        StreamState::Reconnecting => (C_AMBER_BG, C_AMBER, C_AMBER, "Reconnecting...".into()),
        StreamState::Error(_) => (C_RED_BG, C_RED, C_RED, "Error".into()),
        StreamState::Idle => (C_GREEN_BG, C_GREEN, C_GREEN, "Ready".into()),
    };
    let pill_w = if matches!(app.telemetry.state, StreamState::Live | StreamState::Testing) {
        118.0
    } else if matches!(
        app.telemetry.state,
        StreamState::Starting | StreamState::Reconnecting
    ) {
        110.0
    } else {
        72.0
    };
    d.badge_pill(
        rect_f(386.0, 23.0, 386.0 + pill_w, 47.0),
        &pill_lbl,
        pill_bg,
        pill_fg,
        Some(pill_dot),
    );

    // Top-right controls: Preview toggle, Tray toggle, REC Test button, White Go Live pill
    d.text_right(
        "Preview",
        rect_f(636.0, 22.0, 690.0, 48.0),
        &d.fmt_small,
        C_TEXT_SEC,
    );
    let prev_sw = rect_f(698.0, 25.0, 734.0, 45.0);
    d.toggle_switch(prev_sw, app.config.preview_enabled);
    app.push_hit(rect_f(640.0, 20.0, 738.0, 50.0), Action::TogglePreview);

    d.text_right(
        "Tray",
        rect_f(744.0, 22.0, 780.0, 48.0),
        &d.fmt_small,
        C_TEXT_SEC,
    );
    let tray_sw = rect_f(788.0, 25.0, 824.0, 45.0);
    d.toggle_switch(tray_sw, app.config.minimize_to_tray);
    app.push_hit(rect_f(746.0, 20.0, 828.0, 50.0), Action::ToggleTray);

    let is_testing = matches!(app.telemetry.state, StreamState::Testing);
    let is_live = app.engine.is_active() && !is_testing;

    let rec_rc = rect_f(842.0, 19.0, 954.0, 51.0);
    d.card(
        rec_rc,
        16.0,
        if is_testing {
            C_RED_BG
        } else if app.hover == Some(Action::ToggleRec) {
            C_ELEVATED
        } else {
            C_CARD
        },
        if is_testing { C_RED } else { C_BORDER_STRONG },
    );
    d.fill_circle(rec_rc.left + 16.0, 35.0, 4.0, C_RED);
    d.text_left(
        if is_testing { "Stop REC" } else { "REC Test" },
        rect_f(rec_rc.left + 28.0, rec_rc.top, rec_rc.right - 10.0, rec_rc.bottom),
        &d.fmt_small_med,
        if is_testing { C_RED } else { C_TEXT },
    );
    app.push_hit(rec_rc, Action::ToggleRec);

    let live_rc = rect_f(966.0, 19.0, 1096.0, 51.0);
    let (live_bg, live_fg, live_txt) = if is_live {
        (C_RED, C_TEXT, "End Stream")
    } else {
        (C_WHITE_BTN, C_WHITE_BTN_FG, "Go Live")
    };
    d.fill_rounded(live_rc, 16.0, live_bg);
    d.text_center(live_txt, live_rc, &d.fmt_body_bold, live_fg);
    app.push_hit(live_rc, Action::ToggleLive);
}

fn draw_studio_page(app: &mut App, d: &D2dRenderer) {
    // --- Row 1: 3 Top KPI Metric Cards (mirroring Leads / Conversion Rate / CLV in photo) ---
    let kpi_y0 = 66.0;
    let kpi_y1 = 144.0;
    let card_w = (1096.0 - 246.0 - 28.0) / 3.0; // ~274px each

    // KPI 1: Output FPS
    let k1 = rect_f(246.0, kpi_y0, 246.0 + card_w, kpi_y1);
    d.card(k1, 12.0, C_CARD, C_BORDER);
    d.text_left(
        "Output FPS",
        rect_f(k1.left + 16.0, k1.top + 12.0, k1.right - 96.0, k1.top + 30.0),
        &d.fmt_small,
        C_TEXT_SEC,
    );
    let q_tag = format!("{}p{}", app.config.quality.dimensions().1, app.config.quality.fps());
    d.badge_pill(
        rect_f(k1.right - 72.0, k1.top + 12.0, k1.right - 14.0, k1.top + 32.0),
        &q_tag,
        C_GREEN_BG,
        C_GREEN,
        None,
    );
    let fps_val = if app.engine.is_active() {
        format!("{:.1}", app.telemetry.fps)
    } else {
        format!("{}", app.config.quality.fps())
    };
    d.text_left(
        &fps_val,
        rect_f(k1.left + 16.0, k1.top + 38.0, k1.left + 92.0, k1.bottom - 10.0),
        &d.fmt_kpi,
        C_TEXT,
    );
    let enc_sub = format!("{} · target", app.hardware.resolve_encoder(app.config.encoder).label());
    d.text_left(
        &enc_sub,
        rect_f(k1.left + 94.0, k1.top + 46.0, k1.right - 12.0, k1.bottom - 12.0),
        &d.fmt_small,
        C_GREEN,
    );

    // KPI 2: Bitrate & Drops
    let k2_l = k1.right + 14.0;
    let k2 = rect_f(k2_l, kpi_y0, k2_l + card_w, kpi_y1);
    d.card(k2, 12.0, C_CARD, C_BORDER);
    d.text_left(
        "Stream Bitrate",
        rect_f(k2.left + 16.0, k2.top + 12.0, k2.right - 92.0, k2.top + 30.0),
        &d.fmt_small,
        C_TEXT_SEC,
    );
    let br_badge = format!("{}k CBR", app.config.quality.bitrate_kbps());
    d.badge_pill(
        rect_f(k2.right - 84.0, k2.top + 12.0, k2.right - 14.0, k2.top + 32.0),
        &br_badge,
        C_ELEVATED,
        C_TEXT_SEC,
        None,
    );
    let br_val = if app.engine.is_active() {
        format!("{:.0}k", app.telemetry.bitrate_kbps)
    } else {
        "0k".into()
    };
    d.text_left(
        &br_val,
        rect_f(k2.left + 16.0, k2.top + 38.0, k2.left + 106.0, k2.bottom - 10.0),
        &d.fmt_kpi,
        C_TEXT,
    );
    let drop_lbl = format!("{} dropped", app.telemetry.dropped_frames);
    d.text_left(
        &drop_lbl,
        rect_f(k2.left + 108.0, k2.top + 46.0, k2.right - 12.0, k2.bottom - 12.0),
        &d.fmt_small,
        if app.telemetry.dropped_frames == 0 {
            C_GREEN
        } else {
            C_RED
        },
    );

    // KPI 3: Memory Footprint
    let k3_l = k2.right + 14.0;
    let k3 = rect_f(k3_l, kpi_y0, 1096.0, kpi_y1);
    d.card(k3, 12.0, C_CARD, C_BORDER);
    d.text_left(
        "Memory Usage",
        rect_f(k3.left + 16.0, k3.top + 12.0, k3.right - 92.0, k3.top + 30.0),
        &d.fmt_small,
        C_TEXT_SEC,
    );
    d.badge_pill(
        rect_f(k3.right - 84.0, k3.top + 12.0, k3.right - 14.0, k3.top + 32.0),
        "Low RAM",
        C_GREEN_BG,
        C_GREEN,
        None,
    );
    let ram_val = format!("{:.0}MB", app.telemetry.total_ram_mb);
    d.text_left(
        &ram_val,
        rect_f(k3.left + 16.0, k3.top + 38.0, k3.left + 114.0, k3.bottom - 10.0),
        &d.fmt_kpi,
        C_TEXT,
    );
    d.text_left(
        "vs ~1.2GB SLOBS",
        rect_f(k3.left + 116.0, k3.top + 46.0, k3.right - 12.0, k3.bottom - 12.0),
        &d.fmt_small,
        C_TEXT_MUTED,
    );

    // --- Row 2: Live Preview Card (y: 158..448) ---
    let pv_card = rect_f(246.0, 158.0, 1096.0, 448.0);
    d.card(pv_card, 12.0, C_CARD, C_BORDER);
    d.text_left(
        "Live Preview",
        rect_f(264.0, 168.0, 380.0, 190.0),
        &d.fmt_card_title,
        C_TEXT,
    );

    let active_src_desc = match app.config.capture_mode {
        CaptureMode::Display => format!(
            "{}  ·  {}",
            app.hardware.display_by_index(app.config.display_index).name,
            app.config.aspect_mode.label()
        ),
        CaptureMode::Window => format!(
            "Window: {}",
            app.config
                .window_title
                .as_deref()
                .unwrap_or("None selected")
        ),
    };
    d.text_left(
        &active_src_desc,
        rect_f(374.0, 169.0, 790.0, 190.0),
        &d.fmt_small,
        C_TEXT_MUTED,
    );

    let right_note = if !app.status_note.is_empty() {
        app.status_note.clone()
    } else if matches!(app.telemetry.state, StreamState::Error(_)) {
        app.telemetry.last_message.clone()
    } else {
        "Auto-pauses in tray for Max FPS".into()
    };
    d.text_right(
        &right_note,
        rect_f(790.0, 169.0, 1080.0, 190.0),
        &d.fmt_micro,
        if matches!(app.telemetry.state, StreamState::Error(_)) {
            C_RED
        } else {
            C_TEXT_MUTED
        },
    );

    // Inset dark bezel + centered 16:9 bitmap (424 x 238)
    let well = rect_f(262.0, 198.0, 1080.0, 438.0);
    d.card(well, 10.0, C_CARD_INNER, C_BORDER);
    let canvas = rect_f(459.0, 200.0, 883.0, 436.0);
    if app.config.preview_enabled {
        d.draw_preview(canvas);
        d.stroke_rounded(canvas, 4.0, C_BORDER, 1.0);
    } else {
        d.text_center(
            "Preview Paused  —  0% Preview GPU/CPU Overhead",
            well,
            &d.fmt_body,
            C_TEXT_MUTED,
        );
    }

    // --- Row 3: 3-Column Studio Dock (Scenes | Sources | Audio Mixer) (y: 462..682) ---
    let dock_y0 = 462.0;
    let dock_y1 = 682.0;

    // Dock 1: Scenes
    let sc_rc = rect_f(246.0, dock_y0, 246.0 + card_w, dock_y1);
    d.card(sc_rc, 12.0, C_CARD, C_BORDER);
    d.text_left(
        "Scenes",
        rect_f(sc_rc.left + 16.0, sc_rc.top + 12.0, sc_rc.right - 70.0, sc_rc.top + 32.0),
        &d.fmt_card_title,
        C_TEXT,
    );
    d.text_right(
        "Quick Presets",
        rect_f(sc_rc.right - 104.0, sc_rc.top + 12.0, sc_rc.right - 16.0, sc_rc.top + 32.0),
        &d.fmt_micro,
        C_TEXT_MUTED,
    );
    for (i, scene) in ScenePreset::ALL.iter().enumerate() {
        let ry = sc_rc.top + 42.0 + i as f32 * 41.0;
        let row = rect_f(sc_rc.left + 12.0, ry, sc_rc.right - 12.0, ry + 34.0);
        let active = app.config.active_scene == *scene;
        let hov = app.hover == Some(Action::SelectScene(i));
        if active {
            d.card(row, 8.0, C_ELEVATED, C_BORDER_STRONG);
        } else if hov {
            d.fill_rounded(row, 8.0, C_HOVER);
        }
        d.fill_circle(
            row.left + 14.0,
            (row.top + row.bottom) * 0.5,
            3.5,
            if active { C_GREEN } else { C_TEXT_MUTED },
        );
        d.text_left(
            scene.label(),
            rect_f(row.left + 26.0, row.top, row.right - 10.0, row.bottom),
            if active { &d.fmt_small_med } else { &d.fmt_small },
            if active { C_TEXT } else { C_TEXT_SEC },
        );
        app.push_hit(row, Action::SelectScene(i));
    }

    // Dock 2: Sources
    let sr_l = sc_rc.right + 14.0;
    let sr_rc = rect_f(sr_l, dock_y0, sr_l + card_w, dock_y1);
    d.card(sr_rc, 12.0, C_CARD, C_BORDER);
    d.text_left(
        "Sources",
        rect_f(sr_rc.left + 16.0, sr_rc.top + 12.0, sr_rc.right - 84.0, sr_rc.top + 32.0),
        &d.fmt_card_title,
        C_TEXT,
    );
    let mng_rc = rect_f(sr_rc.right - 84.0, sr_rc.top + 10.0, sr_rc.right - 12.0, sr_rc.top + 34.0);
    d.text_right(
        "Manage →",
        mng_rc,
        &d.fmt_micro,
        if app.hover == Some(Action::Nav(NavTab::Sources)) {
            C_TEXT
        } else {
            C_TEXT_SEC
        },
    );
    app.push_hit(mng_rc, Action::Nav(NavTab::Sources));

    let src_items = [
        (app.config.capture_mode == CaptureMode::Display, "Display Capture"),
        (app.config.capture_mode == CaptureMode::Window, "Window Capture"),
        (app.config.webcam_enabled, "Webcam PiP"),
        (app.config.image_overlay_enabled, "PNG Overlay"),
    ];
    for (i, (on, label)) in src_items.iter().enumerate() {
        let ry = sr_rc.top + 42.0 + i as f32 * 41.0;
        let row = rect_f(sr_rc.left + 12.0, ry, sr_rc.right - 12.0, ry + 34.0);
        let hov = app.hover == Some(Action::ToggleSource(i));
        if *on {
            d.fill_rounded(row, 8.0, if hov { C_ELEVATED } else { C_HOVER });
        } else if hov {
            d.fill_rounded(row, 8.0, C_HOVER);
        }
        let icol = if *on { C_TEXT } else { C_TEXT_MUTED };
        match i {
            0 => d.icon_monitor(row.left + 10.0, ry + 10.0, icol),
            1 => d.icon_window(row.left + 10.0, ry + 10.0, icol),
            2 => d.icon_camera(row.left + 10.0, ry + 10.0, icol),
            _ => d.icon_image(row.left + 10.0, ry + 10.0, icol),
        }
        d.text_left(
            label,
            rect_f(row.left + 32.0, row.top, row.right - 46.0, row.bottom),
            if *on { &d.fmt_small_med } else { &d.fmt_small },
            if *on { C_TEXT } else { C_TEXT_SEC },
        );
        d.badge_pill(
            rect_f(row.right - 42.0, ry + 7.0, row.right - 8.0, ry + 27.0),
            if *on { "ON" } else { "OFF" },
            if *on { C_GREEN_BG } else { C_ELEVATED },
            if *on { C_GREEN } else { C_TEXT_MUTED },
            None,
        );
        app.push_hit(row, Action::ToggleSource(i));
    }

    // Dock 3: Audio Mixer
    let mx_l = sr_rc.right + 14.0;
    let mx_rc = rect_f(mx_l, dock_y0, 1096.0, dock_y1);
    d.card(mx_rc, 12.0, C_CARD, C_BORDER);
    d.text_left(
        "Audio Mixer",
        rect_f(mx_rc.left + 16.0, mx_rc.top + 12.0, mx_rc.right - 80.0, mx_rc.top + 32.0),
        &d.fmt_card_title,
        C_TEXT,
    );
    let aud_rc = rect_f(mx_rc.right - 80.0, mx_rc.top + 10.0, mx_rc.right - 12.0, mx_rc.top + 34.0);
    d.text_right(
        "Config →",
        aud_rc,
        &d.fmt_micro,
        if app.hover == Some(Action::Nav(NavTab::Audio)) {
            C_TEXT
        } else {
            C_TEXT_SEC
        },
    );
    app.push_hit(aud_rc, Action::Nav(NavTab::Audio));

    let g_sl = draw_mixer_strip(
        d,
        mx_rc.left + 16.0,
        mx_rc.top + 48.0,
        mx_rc.right - 16.0,
        "Game Audio",
        app.config.game_audio_enabled,
        app.config.game_volume_pct,
        app.audio_controls.game_peak(),
    );
    app.game_slider_rc = g_sl.0;
    app.push_hit(g_sl.0, Action::GameSlider);
    app.push_hit(g_sl.1, Action::ToggleGameMute);

    let m_sl = draw_mixer_strip(
        d,
        mx_rc.left + 16.0,
        mx_rc.top + 132.0,
        mx_rc.right - 16.0,
        if app.config.mic_noise_gate {
            "Microphone (Gate)"
        } else {
            "Microphone"
        },
        app.config.mic_enabled,
        app.config.mic_volume_pct,
        app.audio_controls.mic_peak(),
    );
    app.mic_slider_rc = m_sl.0;
    app.push_hit(m_sl.0, Action::MicSlider);
    app.push_hit(m_sl.1, Action::ToggleMicMute);
}

fn draw_sources_page(app: &mut App, d: &D2dRenderer) {
    // Card 1: Capture Source (Display vs Window)
    let c1 = rect_f(246.0, 68.0, 1096.0, 324.0);
    d.card(c1, 12.0, C_CARD, C_BORDER);
    d.text_left(
        "Capture Source",
        rect_f(264.0, 82.0, 440.0, 106.0),
        &d.fmt_card_title,
        C_TEXT,
    );

    // Segmented mode pills
    let m_disp = rect_f(264.0, 114.0, 452.0, 148.0);
    let m_win = rect_f(462.0, 114.0, 650.0, 148.0);
    draw_choice_pill(
        d,
        m_disp,
        "Display / Monitor (Zero-Copy)",
        app.config.capture_mode == CaptureMode::Display,
        app.hover == Some(Action::SetCaptureMode(CaptureMode::Display)),
    );
    draw_choice_pill(
        d,
        m_win,
        "Specific Window Capture",
        app.config.capture_mode == CaptureMode::Window,
        app.hover == Some(Action::SetCaptureMode(CaptureMode::Window)),
    );
    app.push_hit(m_disp, Action::SetCaptureMode(CaptureMode::Display));
    app.push_hit(m_win, Action::SetCaptureMode(CaptureMode::Window));

    let ref_rc = rect_f(966.0, 114.0, 1078.0, 148.0);
    d.card(
        ref_rc,
        8.0,
        if app.hover == Some(Action::RefreshWindows) {
            C_ELEVATED
        } else {
            C_CARD_INNER
        },
        C_BORDER_STRONG,
    );
    d.text_center("Refresh List", ref_rc, &d.fmt_small_med, C_TEXT);
    app.push_hit(ref_rc, Action::RefreshWindows);

    // Selectable target list inside inset well
    let list_rc = rect_f(264.0, 160.0, 1078.0, 306.0);
    d.card(list_rc, 10.0, C_CARD_INNER, C_BORDER);

    match app.config.capture_mode {
        CaptureMode::Display => {
            let displays = app.hardware.displays.clone();
            for (i, disp) in displays.iter().take(4).enumerate() {
                let ry = list_rc.top + 8.0 + i as f32 * 33.0;
                let row = rect_f(list_rc.left + 8.0, ry, list_rc.right - 8.0, ry + 29.0);
                let sel = app.config.display_index as usize == i;
                let hov = app.hover == Some(Action::SelectDisplay(i));
                if sel {
                    d.fill_rounded(row, 6.0, C_ELEVATED);
                } else if hov {
                    d.fill_rounded(row, 6.0, C_HOVER);
                }
                d.fill_circle(
                    row.left + 14.0,
                    (row.top + row.bottom) * 0.5,
                    3.5,
                    if sel { C_GREEN } else { C_TEXT_MUTED },
                );
                d.text_left(
                    &disp.name,
                    rect_f(row.left + 28.0, row.top, row.right - 12.0, row.bottom),
                    if sel { &d.fmt_small_med } else { &d.fmt_small },
                    if sel { C_TEXT } else { C_TEXT_SEC },
                );
                app.push_hit(row, Action::SelectDisplay(i));
            }
        }
        CaptureMode::Window => {
            let wins = app.windows.clone();
            if wins.is_empty() {
                d.text_center(
                    "No open capturable windows found — click Refresh List",
                    list_rc,
                    &d.fmt_small,
                    C_TEXT_MUTED,
                );
            } else {
                for (i, w) in wins.iter().take(4).enumerate() {
                    let ry = list_rc.top + 8.0 + i as f32 * 33.0;
                    let row = rect_f(list_rc.left + 8.0, ry, list_rc.right - 8.0, ry + 29.0);
                    let sel = app.config.window_title.as_deref() == Some(w.title.as_str());
                    let hov = app.hover == Some(Action::SelectWindow(i));
                    if sel {
                        d.fill_rounded(row, 6.0, C_ELEVATED);
                    } else if hov {
                        d.fill_rounded(row, 6.0, C_HOVER);
                    }
                    d.fill_circle(
                        row.left + 14.0,
                        (row.top + row.bottom) * 0.5,
                        3.5,
                        if sel { C_GREEN } else { C_TEXT_MUTED },
                    );
                    d.text_left(
                        &w.title,
                        rect_f(row.left + 28.0, row.top, row.right - 12.0, row.bottom),
                        if sel { &d.fmt_small_med } else { &d.fmt_small },
                        if sel { C_TEXT } else { C_TEXT_SEC },
                    );
                    app.push_hit(row, Action::SelectWindow(i));
                }
            }
        }
    }

    // Bottom Left Card: Webcam PiP
    let c2 = rect_f(246.0, 340.0, 664.0, 682.0);
    d.card(c2, 12.0, C_CARD, C_BORDER);
    d.text_left(
        "Webcam Picture-in-Picture",
        rect_f(264.0, 354.0, 560.0, 378.0),
        &d.fmt_card_title,
        C_TEXT,
    );
    let cam_sw = rect_f(608.0, 356.0, 646.0, 376.0);
    d.toggle_switch(cam_sw, app.config.webcam_enabled);
    app.push_hit(cam_sw, Action::ToggleWebcam);

    d.text_left(
        "Camera Device",
        rect_f(264.0, 392.0, 420.0, 410.0),
        &d.fmt_micro,
        C_TEXT_MUTED,
    );
    let cam_box = rect_f(264.0, 414.0, 646.0, 504.0);
    d.card(cam_box, 8.0, C_CARD_INNER, C_BORDER);
    let cams = app.hardware.webcams.clone();
    if cams.is_empty() {
        d.text_center("No webcam detected", cam_box, &d.fmt_small, C_TEXT_MUTED);
    } else {
        for (i, cam) in cams.iter().take(3).enumerate() {
            let ry = cam_box.top + 6.0 + i as f32 * 26.0;
            let row = rect_f(cam_box.left + 6.0, ry, cam_box.right - 6.0, ry + 24.0);
            let sel = app.config.webcam_name.as_deref() == Some(cam.as_str());
            if sel {
                d.fill_rounded(row, 6.0, C_ELEVATED);
            }
            d.text_left(
                cam,
                rect_f(row.left + 10.0, row.top, row.right - 10.0, row.bottom),
                &d.fmt_small,
                if sel { C_TEXT } else { C_TEXT_SEC },
            );
            app.push_hit(row, Action::SelectWebcam(i));
        }
    }

    d.text_left(
        "Corner Placement",
        rect_f(264.0, 518.0, 440.0, 536.0),
        &d.fmt_micro,
        C_TEXT_MUTED,
    );
    for (i, corner) in OverlayCorner::PIP_CORNERS.iter().enumerate() {
        let col_i = (i % 2) as f32;
        let row_i = (i / 2) as f32;
        let pr = rect_f(
            264.0 + col_i * 194.0,
            540.0 + row_i * 34.0,
            450.0 + col_i * 194.0,
            568.0 + row_i * 34.0,
        );
        draw_choice_pill(
            d,
            pr,
            corner.label(),
            app.config.webcam_corner == *corner,
            app.hover == Some(Action::SetWebcamCorner(i)),
        );
        app.push_hit(pr, Action::SetWebcamCorner(i));
    }

    d.text_left(
        "Size",
        rect_f(264.0, 616.0, 420.0, 634.0),
        &d.fmt_micro,
        C_TEXT_MUTED,
    );
    for (i, sz) in OverlaySize::ALL.iter().enumerate() {
        let pw = 122.0;
        let pr = rect_f(
            264.0 + i as f32 * (pw + 8.0),
            638.0,
            264.0 + i as f32 * (pw + 8.0) + pw,
            668.0,
        );
        draw_choice_pill(
            d,
            pr,
            sz.label(),
            app.config.webcam_size == *sz,
            app.hover == Some(Action::SetWebcamSize(i)),
        );
        app.push_hit(pr, Action::SetWebcamSize(i));
    }

    // Bottom Right Card: PNG Image / Logo / Border Overlay
    let c3 = rect_f(678.0, 340.0, 1096.0, 682.0);
    d.card(c3, 12.0, C_CARD, C_BORDER);
    d.text_left(
        "PNG Image / Border Overlay",
        rect_f(696.0, 354.0, 990.0, 378.0),
        &d.fmt_card_title,
        C_TEXT,
    );
    let img_sw = rect_f(1040.0, 356.0, 1078.0, 376.0);
    d.toggle_switch(img_sw, app.config.image_overlay_enabled);
    app.push_hit(img_sw, Action::ToggleImage);

    let br_btn = rect_f(696.0, 396.0, 868.0, 430.0);
    d.fill_rounded(br_btn, 8.0, C_WHITE_BTN);
    d.text_center("Browse PNG...", br_btn, &d.fmt_small_med, C_WHITE_BTN_FG);
    app.push_hit(br_btn, Action::BrowsePng);

    let cl_btn = rect_f(878.0, 396.0, 964.0, 430.0);
    d.card(cl_btn, 8.0, C_CARD_INNER, C_BORDER_STRONG);
    d.text_center("Clear", cl_btn, &d.fmt_small, C_TEXT_SEC);
    app.push_hit(cl_btn, Action::ClearPng);

    let file_lbl = app
        .config
        .image_overlay_path
        .as_deref()
        .and_then(|p| Path::new(p).file_name().and_then(|n| n.to_str()))
        .map(|n| format!("Active file: {n}"))
        .unwrap_or_else(|| "No PNG file selected (supports transparent logos & 16:9 borders)".into());
    d.text_left(
        &file_lbl,
        rect_f(696.0, 440.0, 1078.0, 462.0),
        &d.fmt_small,
        C_TEXT_SEC,
    );

    d.text_left(
        "Position / Mode",
        rect_f(696.0, 480.0, 860.0, 498.0),
        &d.fmt_micro,
        C_TEXT_MUTED,
    );
    for (i, mode) in OverlayCorner::IMAGE_MODES.iter().enumerate() {
        let col_i = (i % 2) as f32;
        let row_i = (i / 2) as f32;
        let pr = if i == 4 {
            rect_f(696.0, 502.0 + 2.0 * 34.0, 1078.0, 530.0 + 2.0 * 34.0)
        } else {
            rect_f(
                696.0 + col_i * 194.0,
                502.0 + row_i * 34.0,
                882.0 + col_i * 194.0,
                530.0 + row_i * 34.0,
            )
        };
        draw_choice_pill(
            d,
            pr,
            mode.label(),
            app.config.image_overlay_corner == *mode,
            app.hover == Some(Action::SetImageCorner(i)),
        );
        app.push_hit(pr, Action::SetImageCorner(i));
    }

    d.text_left(
        "Logo Size",
        rect_f(696.0, 616.0, 860.0, 634.0),
        &d.fmt_micro,
        C_TEXT_MUTED,
    );
    for (i, sz) in OverlaySize::ALL.iter().enumerate() {
        let pw = 122.0;
        let pr = rect_f(
            696.0 + i as f32 * (pw + 8.0),
            638.0,
            696.0 + i as f32 * (pw + 8.0) + pw,
            668.0,
        );
        draw_choice_pill(
            d,
            pr,
            sz.label(),
            app.config.image_overlay_size == *sz,
            app.hover == Some(Action::SetImageSize(i)),
        );
        app.push_hit(pr, Action::SetImageSize(i));
    }
}

fn draw_audio_page(app: &mut App, d: &D2dRenderer) {
    let c1 = rect_f(246.0, 68.0, 1096.0, 344.0);
    d.card(c1, 12.0, C_CARD, C_BORDER);
    d.text_left(
        "Native WASAPI Audio Mixer",
        rect_f(264.0, 82.0, 560.0, 106.0),
        &d.fmt_card_title,
        C_TEXT,
    );
    d.text_right(
        "Zero Virtual Audio Cable needed — live updates while streaming",
        rect_f(580.0, 84.0, 1078.0, 104.0),
        &d.fmt_micro,
        C_TEXT_MUTED,
    );

    let g_sl = draw_mixer_strip(
        d,
        264.0,
        122.0,
        1078.0,
        "Game Audio (Windows WASAPI Loopback)",
        app.config.game_audio_enabled,
        app.config.game_volume_pct,
        app.audio_controls.game_peak(),
    );
    app.game_slider_rc = g_sl.0;
    app.push_hit(g_sl.0, Action::GameSlider);
    app.push_hit(g_sl.1, Action::ToggleGameMute);

    let m_sl = draw_mixer_strip(
        d,
        264.0,
        208.0,
        1078.0,
        "Microphone Input",
        app.config.mic_enabled,
        app.config.mic_volume_pct,
        app.audio_controls.mic_peak(),
    );
    app.mic_slider_rc = m_sl.0;
    app.push_hit(m_sl.0, Action::MicSlider);
    app.push_hit(m_sl.1, Action::ToggleMicMute);

    // Noise Gate toggle bar
    let gate_row = rect_f(264.0, 290.0, 1078.0, 326.0);
    d.card(gate_row, 8.0, C_CARD_INNER, C_BORDER);
    d.text_left(
        "Microphone Noise Gate  (filters laptop fan hum when you aren't speaking)",
        rect_f(278.0, 290.0, 990.0, 326.0),
        &d.fmt_small,
        C_TEXT_SEC,
    );
    let gate_sw = rect_f(1028.0, 298.0, 1064.0, 318.0);
    d.toggle_switch(gate_sw, app.config.mic_noise_gate);
    app.push_hit(gate_row, Action::ToggleNoiseGate);

    // Card 2: Microphone Device Picker
    let c2 = rect_f(246.0, 360.0, 1096.0, 682.0);
    d.card(c2, 12.0, C_CARD, C_BORDER);
    d.text_left(
        "Microphone Device",
        rect_f(264.0, 374.0, 560.0, 398.0),
        &d.fmt_card_title,
        C_TEXT,
    );
    let list_rc = rect_f(264.0, 408.0, 1078.0, 662.0);
    d.card(list_rc, 10.0, C_CARD_INNER, C_BORDER);

    let mut entries: Vec<(Option<String>, String)> =
        vec![(None, "Default System Microphone".into())];
    for m in &app.mics {
        entries.push((Some(m.id.clone()), m.name.clone()));
    }
    for (i, (id, name)) in entries.iter().take(7).enumerate() {
        let ry = list_rc.top + 8.0 + i as f32 * 34.0;
        let row = rect_f(list_rc.left + 8.0, ry, list_rc.right - 8.0, ry + 30.0);
        let sel = app.config.mic_device_id == *id;
        let hov = app.hover == Some(Action::SelectMic(i));
        if sel {
            d.fill_rounded(row, 6.0, C_ELEVATED);
        } else if hov {
            d.fill_rounded(row, 6.0, C_HOVER);
        }
        d.fill_circle(
            row.left + 14.0,
            (row.top + row.bottom) * 0.5,
            3.5,
            if sel { C_GREEN } else { C_TEXT_MUTED },
        );
        d.text_left(
            name,
            rect_f(row.left + 28.0, row.top, row.right - 12.0, row.bottom),
            if sel { &d.fmt_small_med } else { &d.fmt_small },
            if sel { C_TEXT } else { C_TEXT_SEC },
        );
        app.push_hit(row, Action::SelectMic(i));
    }
}

fn draw_settings_page(app: &mut App, d: &D2dRenderer) {
    // Card 1: Stream Destination & Key
    let c1 = rect_f(246.0, 68.0, 1096.0, 326.0);
    d.card(c1, 12.0, C_CARD, C_BORDER);
    d.text_left(
        "Stream Destination & Encrypted Key",
        rect_f(264.0, 82.0, 600.0, 106.0),
        &d.fmt_card_title,
        C_TEXT,
    );
    d.badge_pill(
        rect_f(944.0, 82.0, 1078.0, 104.0),
        "DPAPI Encrypted",
        C_GREEN_BG,
        C_GREEN,
        None,
    );

    // 4 platform selector pills
    let pw = (1078.0 - 264.0 - 30.0) / 4.0;
    for (i, p) in Platform::ALL.iter().enumerate() {
        let pr = rect_f(
            264.0 + i as f32 * (pw + 10.0),
            118.0,
            264.0 + i as f32 * (pw + 10.0) + pw,
            154.0,
        );
        draw_choice_pill(
            d,
            pr,
            p.label(),
            app.config.platform == *p,
            app.hover == Some(Action::SelectPlatform(i)),
        );
        app.push_hit(pr, Action::SelectPlatform(i));
    }

    // Stream Key row (1-click Paste from Clipboard!)
    d.text_left(
        "Stream Key",
        rect_f(264.0, 168.0, 420.0, 186.0),
        &d.fmt_micro,
        C_TEXT_MUTED,
    );
    let key_box = rect_f(264.0, 190.0, 804.0, 226.0);
    d.card(key_box, 8.0, C_CARD_INNER, C_BORDER);
    let raw_key = app.config.get_stream_key(app.config.platform);
    let key_disp = if raw_key.is_empty() {
        "No stream key set — copy from your dashboard & click Paste Key".to_string()
    } else if app.key_visible {
        raw_key.clone()
    } else {
        "•".repeat(raw_key.len().clamp(12, 32))
    };
    d.text_left(
        &key_disp,
        rect_f(key_box.left + 12.0, key_box.top, key_box.right - 12.0, key_box.bottom),
        &d.fmt_small,
        if raw_key.is_empty() { C_TEXT_MUTED } else { C_TEXT },
    );

    let paste_k = rect_f(814.0, 190.0, 924.0, 226.0);
    d.fill_rounded(paste_k, 8.0, C_WHITE_BTN);
    d.text_center("Paste Key", paste_k, &d.fmt_small_med, C_WHITE_BTN_FG);
    app.push_hit(paste_k, Action::PasteKey);

    let show_k = rect_f(934.0, 190.0, 1002.0, 226.0);
    d.card(show_k, 8.0, C_ELEVATED, C_BORDER_STRONG);
    d.text_center(
        if app.key_visible { "Hide" } else { "Show" },
        show_k,
        &d.fmt_small,
        C_TEXT,
    );
    app.push_hit(show_k, Action::ToggleShowKey);

    let clr_k = rect_f(1012.0, 190.0, 1078.0, 226.0);
    d.card(clr_k, 8.0, C_CARD_INNER, C_BORDER);
    d.text_center("Clear", clr_k, &d.fmt_small, C_TEXT_SEC);
    app.push_hit(clr_k, Action::ClearKey);

    // Ingest URL row (auto-filled, editable via Paste URL for Custom)
    d.text_left(
        "Ingest URL  (auto-filled for YouTube, Twitch & Facebook — only needed for Custom RTMP)",
        rect_f(264.0, 240.0, 900.0, 258.0),
        &d.fmt_micro,
        C_TEXT_MUTED,
    );
    let url_box = rect_f(264.0, 262.0, 880.0, 298.0);
    d.card(url_box, 8.0, C_CARD_INNER, C_BORDER);
    let cur_url = app.config.ingest_url(app.config.platform);
    d.text_left(
        &cur_url,
        rect_f(url_box.left + 12.0, url_box.top, url_box.right - 12.0, url_box.bottom),
        &d.fmt_small,
        C_TEXT_SEC,
    );
    let paste_u = rect_f(890.0, 262.0, 982.0, 298.0);
    d.card(paste_u, 8.0, C_ELEVATED, C_BORDER_STRONG);
    d.text_center("Paste URL", paste_u, &d.fmt_small, C_TEXT);
    app.push_hit(paste_u, Action::PasteUrl);

    let rst_u = rect_f(992.0, 262.0, 1078.0, 298.0);
    d.card(rst_u, 8.0, C_CARD_INNER, C_BORDER);
    d.text_center("Default", rst_u, &d.fmt_small, C_TEXT_SEC);
    app.push_hit(rst_u, Action::ResetUrl);

    // Bottom Left Card: Video & Encoding
    let c2 = rect_f(246.0, 342.0, 686.0, 682.0);
    d.card(c2, 12.0, C_CARD, C_BORDER);
    d.text_left(
        "Video & Hardware Encoding",
        rect_f(264.0, 356.0, 580.0, 380.0),
        &d.fmt_card_title,
        C_TEXT,
    );

    d.text_left(
        "Quality Preset",
        rect_f(264.0, 390.0, 420.0, 408.0),
        &d.fmt_micro,
        C_TEXT_MUTED,
    );
    for (i, q) in QualityPreset::ALL.iter().enumerate() {
        let ry = 412.0 + i as f32 * 34.0;
        let pr = rect_f(264.0, ry, 668.0, ry + 28.0);
        draw_choice_pill(
            d,
            pr,
            q.label(),
            app.config.quality == *q,
            app.hover == Some(Action::SelectQuality(i)),
        );
        app.push_hit(pr, Action::SelectQuality(i));
    }

    d.text_left(
        "Hardware Encoder",
        rect_f(264.0, 554.0, 420.0, 572.0),
        &d.fmt_micro,
        C_TEXT_MUTED,
    );
    let ew = (668.0 - 264.0 - 24.0) / 5.0;
    for (i, enc) in EncoderKind::ALL.iter().enumerate() {
        let pr = rect_f(
            264.0 + i as f32 * (ew + 6.0),
            576.0,
            264.0 + i as f32 * (ew + 6.0) + ew,
            606.0,
        );
        draw_choice_pill(
            d,
            pr,
            enc.label(),
            app.config.encoder == *enc,
            app.hover == Some(Action::SelectEncoder(i)),
        );
        app.push_hit(pr, Action::SelectEncoder(i));
    }

    d.text_left(
        "Monitor Aspect Framing",
        rect_f(264.0, 616.0, 440.0, 634.0),
        &d.fmt_micro,
        C_TEXT_MUTED,
    );
    for (i, a) in AspectMode::ALL.iter().enumerate() {
        let aw = (668.0 - 264.0 - 10.0) / 2.0;
        let pr = rect_f(
            264.0 + i as f32 * (aw + 10.0),
            638.0,
            264.0 + i as f32 * (aw + 10.0) + aw,
            668.0,
        );
        draw_choice_pill(
            d,
            pr,
            a.label(),
            app.config.aspect_mode == *a,
            app.hover == Some(Action::SelectAspect(i)),
        );
        app.push_hit(pr, Action::SelectAspect(i));
    }

    // Bottom Right Card: Behavior & Hotkeys
    let c3 = rect_f(700.0, 342.0, 1096.0, 682.0);
    d.card(c3, 12.0, C_CARD, C_BORDER);
    d.text_left(
        "Behavior & Hotkeys",
        rect_f(718.0, 356.0, 960.0, 380.0),
        &d.fmt_card_title,
        C_TEXT,
    );

    let toggles = [
        (
            "Minimize to System Tray",
            "Auto-pauses preview (0% GPU load)",
            app.config.minimize_to_tray,
            Action::ToggleTray,
        ),
        (
            "Hotkey Audio Cue",
            "Subtle beep when pressing F9 / F10",
            app.config.beep_on_hotkey,
            Action::ToggleBeep,
        ),
        (
            "Show Mouse Cursor",
            "Include cursor in gameplay capture",
            app.config.draw_mouse,
            Action::ToggleCursor,
        ),
        (
            "Auto-Reconnect",
            "Retry after 3s if internet drops",
            app.config.auto_reconnect,
            Action::ToggleReconnect,
        ),
    ];

    for (i, (title, sub, on, act)) in toggles.iter().enumerate() {
        let ry = 396.0 + i as f32 * 64.0;
        let row = rect_f(718.0, ry, 1078.0, ry + 54.0);
        d.card(
            row,
            10.0,
            if app.hover == Some(*act) {
                C_ELEVATED
            } else {
                C_CARD_INNER
            },
            C_BORDER,
        );
        d.text_left(
            title,
            rect_f(732.0, ry + 8.0, 1010.0, ry + 28.0),
            &d.fmt_small_med,
            C_TEXT,
        );
        d.text_left(
            sub,
            rect_f(732.0, ry + 28.0, 1010.0, ry + 46.0),
            &d.fmt_micro,
            C_TEXT_MUTED,
        );
        d.toggle_switch(rect_f(1026.0, ry + 17.0, 1064.0, ry + 37.0), *on);
        app.push_hit(row, *act);
    }

    if !app.status_note.is_empty() {
        d.text_left(
            &app.status_note,
            rect_f(718.0, 654.0, 1078.0, 674.0),
            &d.fmt_micro,
            C_GREEN,
        );
    }
}

fn draw_choice_pill(
    d: &D2dRenderer,
    rc: D2D_RECT_F,
    label: &str,
    selected: bool,
    hovered: bool,
) {
    let (bg, border, fg) = if selected {
        (C_ELEVATED, C_TEXT, C_TEXT)
    } else if hovered {
        (C_HOVER, C_BORDER_STRONG, C_TEXT)
    } else {
        (C_CARD_INNER, C_BORDER, C_TEXT_SEC)
    };
    d.card(rc, 8.0, bg, border);
    d.text_center(
        label,
        rc,
        if selected { &d.fmt_small_med } else { &d.fmt_small },
        fg,
    );
}

#[allow(clippy::too_many_arguments)]
fn draw_mixer_strip(
    d: &D2dRenderer,
    left: f32,
    top: f32,
    right: f32,
    label: &str,
    enabled: bool,
    vol_pct: u32,
    peak: f32,
) -> (D2D_RECT_F, D2D_RECT_F) {
    d.text_left(
        label,
        rect_f(left, top, right - 68.0, top + 18.0),
        &d.fmt_small_med,
        if enabled { C_TEXT } else { C_TEXT_MUTED },
    );
    d.text_right(
        &format_db(enabled, vol_pct),
        rect_f(right - 68.0, top, right, top + 18.0),
        &d.fmt_micro,
        C_TEXT_SEC,
    );

    // Peak meter bar
    d.meter_bar(rect_f(left, top + 24.0, right, top + 29.0), peak, enabled);

    // Slider + Mute pill
    let mute_rc = rect_f(right - 46.0, top + 38.0, right, top + 60.0);
    let slider_rc = rect_f(left, top + 39.0, mute_rc.left - 12.0, top + 59.0);
    d.slider(slider_rc, vol_pct.min(200) as f32 / 200.0, enabled);

    d.badge_pill(
        mute_rc,
        if enabled { "ON" } else { "MUTE" },
        if enabled { C_GREEN_BG } else { C_RED_BG },
        if enabled { C_GREEN } else { C_RED },
        None,
    );

    (slider_rc, mute_rc)
}

fn format_db(enabled: bool, pct: u32) -> String {
    if !enabled || pct == 0 {
        return "-Inf dB".into();
    }
    let db = 20.0 * (pct as f32 / 100.0).log10();
    if db.abs() < 0.05 {
        "0.0 dB".into()
    } else if db > 0.0 {
        format!("+{db:.1} dB")
    } else {
        format!("{db:.1} dB")
    }
}

fn read_clipboard_text(hwnd: HWND) -> Option<String> {
    unsafe {
        if OpenClipboard(hwnd).is_err() {
            return None;
        }
        let result = GetClipboardData(CF_UNICODETEXT).ok().and_then(|handle| {
            let hmem = windows::Win32::Foundation::HGLOBAL(handle.0 as *mut _);
            let ptr = GlobalLock(hmem) as *const u16;
            if ptr.is_null() {
                return None;
            }
            let mut len = 0usize;
            while *ptr.add(len) != 0 && len < 4096 {
                len += 1;
            }
            let slice = std::slice::from_raw_parts(ptr, len);
            let text = String::from_utf16_lossy(slice);
            let _ = GlobalUnlock(hmem);
            Some(text)
        });
        let _ = CloseClipboard();
        result
    }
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

unsafe fn update_tray_icon(hwnd: HWND, tip: &str, icon_state: Option<u8>) {
    APP.with(|c| {
        let Ok(b) = c.try_borrow() else {
            return;
        };
        let Some(app) = b.as_ref() else {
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
                1 | 3 => app.icon_live,
                2 => app.icon_test,
                _ => app.icon_ready,
            };
        }
        write_wide_buf(&mut nid.szTip, tip);
        let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
    });
}

unsafe fn show_tray_menu(hwnd: HWND) {
    let Ok(menu) = CreatePopupMenu() else {
        return;
    };
    let (is_live, mic_on) = APP.with(|c| {
        c.try_borrow()
            .ok()
            .and_then(|b| b.as_ref().map(|a| (a.engine.is_active(), a.config.mic_enabled)))
            .unwrap_or((false, true))
    });
    let live_txt = to_wide(if is_live {
        "End Stream (F9)"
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
    let _ = AppendMenuW(menu, MF_STRING, ID_TRAY_TOGGLE_LIVE, PCWSTR(live_txt.as_ptr()));
    let _ = AppendMenuW(menu, MF_STRING, ID_TRAY_TOGGLE_MIC, PCWSTR(mic_txt.as_ptr()));
    let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
    let _ = AppendMenuW(menu, MF_STRING, ID_TRAY_QUIT, w!("Quit StreamFry"));

    let mut pt = POINT::default();
    let _ = GetCursorPos(&mut pt);
    let _ = SetForegroundWindow(hwnd);
    let _ = TrackPopupMenu(menu, TPM_RIGHTBUTTON | TPM_BOTTOMALIGN, pt.x, pt.y, 0, hwnd, None);
    let _ = DestroyMenu(menu);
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
                let (pr, pg, pb) = if dist > 5.0 { (10, 10, 12) } else { (r, g, b) };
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
