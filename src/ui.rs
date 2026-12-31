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
    WM_HOTKEY, WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_PAINT,
    WM_RBUTTONUP, WM_SIZE, WM_TIMER, WNDCLASSW, WS_CAPTION, WS_CLIPCHILDREN, WS_MINIMIZEBOX,
    WS_SYSMENU, WS_VISIBLE,
};

const CF_UNICODETEXT: u32 = 13;

// Clean, airy desktop proportions
const CLIENT_W: f32 = 1040.0;
const CLIENT_H: f32 = 660.0;
const SIDEBAR_W: f32 = 196.0;

// Tray menu IDs
const ID_TRAY_SHOW: usize = 501;
const ID_TRAY_TOGGLE_LIVE: usize = 502;
const ID_TRAY_TOGGLE_MIC: usize = 503;
const ID_TRAY_QUIT: usize = 504;

// Messages, timers, hotkeys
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
enum DropdownId {
    Scene,
    CaptureMode,
    CaptureTarget,
    WebcamDevice,
    WebcamCorner,
    WebcamSize,
    ImageCorner,
    ImageSize,
    MicDevice,
    Platform,
    Quality,
    Encoder,
    Aspect,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Action {
    Nav(NavTab),
    TogglePreview,
    ToggleTray,
    ToggleRec,
    ToggleLive,
    ToggleDropdown(DropdownId),
    PickDropdown(DropdownId, usize),
    ToggleSource(usize),
    RefreshWindows,
    ToggleWebcam,
    ToggleImage,
    BrowsePng,
    ClearPng,
    GameSlider,
    MicSlider,
    ToggleGameMute,
    ToggleMicMute,
    ToggleNoiseGate,
    PasteKey,
    ToggleShowKey,
    ClearKey,
    PasteUrl,
    ResetUrl,
    ToggleBeep,
    ToggleCursor,
    ToggleReconnect,
}

struct HitItem {
    rc: D2D_RECT_F,
    action: Action,
}

struct OpenMenuSpec {
    id: DropdownId,
    anchor: D2D_RECT_F,
    items: Vec<String>,
    selected: usize,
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
    open_dropdown: Option<DropdownId>,
    pending_menu: Option<OpenMenuSpec>,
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
                self.open_dropdown = None;
                self.toast(msg.clone());
                out.repaint = true;
                if !self.in_tray {
                    out.error_popup = Some(format!(
                        "{msg}\n\nCopy your Stream Key from {}, then click 'Paste Key' in Settings.",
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

    fn register_dropdown(
        &mut self,
        d: &D2dRenderer,
        id: DropdownId,
        rc: D2D_RECT_F,
        items: Vec<String>,
        selected: usize,
    ) {
        let is_open = self.open_dropdown == Some(id);
        let hovered = self.hover == Some(Action::ToggleDropdown(id));
        let label = items
            .get(selected)
            .cloned()
            .unwrap_or_else(|| "Select...".into());
        d.dropdown_trigger(rc, &label, is_open, hovered);
        self.push_hit(rc, Action::ToggleDropdown(id));
        if is_open {
            self.pending_menu = Some(OpenMenuSpec {
                id,
                anchor: rc,
                items,
                selected,
            });
        }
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
                        } else if app.open_dropdown.is_some() {
                            // Clicking outside closes any open dropdown
                            app.open_dropdown = None;
                            out.repaint = true;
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
        open_dropdown: None,
        pending_menu: None,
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
    // Close dropdown unless clicking its trigger or picking an option
    if !matches!(act, Action::ToggleDropdown(_) | Action::PickDropdown(_, _)) {
        app.open_dropdown = None;
    }

    match act {
        Action::ToggleDropdown(id) => {
            if app.open_dropdown == Some(id) {
                app.open_dropdown = None;
            } else {
                if id == DropdownId::CaptureTarget && app.config.capture_mode == CaptureMode::Window {
                    app.windows = list_capturable_windows(hwnd);
                }
                app.open_dropdown = Some(id);
            }
            out.repaint = true;
        }
        Action::PickDropdown(id, idx) => {
            app.open_dropdown = None;
            match id {
                DropdownId::Scene => {
                    if let Some(&sc) = ScenePreset::ALL.get(idx) {
                        app.apply_scene(sc);
                    }
                }
                DropdownId::CaptureMode => {
                    app.config.capture_mode = if idx == 0 {
                        CaptureMode::Display
                    } else {
                        app.windows = list_capturable_windows(hwnd);
                        if app.config.window_title.is_none() {
                            app.config.window_title = app.windows.first().map(|w| w.title.clone());
                        }
                        CaptureMode::Window
                    };
                }
                DropdownId::CaptureTarget => match app.config.capture_mode {
                    CaptureMode::Display => app.config.display_index = idx as u32,
                    CaptureMode::Window => {
                        if let Some(w) = app.windows.get(idx) {
                            app.config.window_title = Some(w.title.clone());
                        }
                    }
                },
                DropdownId::WebcamDevice => {
                    if let Some(cam) = app.hardware.webcams.get(idx) {
                        app.config.webcam_name = Some(cam.clone());
                    }
                }
                DropdownId::WebcamCorner => {
                    app.config.webcam_corner = OverlayCorner::from_pip_index(idx);
                }
                DropdownId::WebcamSize => {
                    app.config.webcam_size = OverlaySize::from_index(idx);
                }
                DropdownId::ImageCorner => {
                    app.config.image_overlay_corner = OverlayCorner::from_image_index(idx);
                }
                DropdownId::ImageSize => {
                    app.config.image_overlay_size = OverlaySize::from_index(idx);
                }
                DropdownId::MicDevice => {
                    app.config.mic_device_id = if idx == 0 {
                        None
                    } else {
                        app.mics.get(idx - 1).map(|m| m.id.clone())
                    };
                }
                DropdownId::Platform => {
                    app.config.platform = Platform::from_index(idx);
                }
                DropdownId::Quality => {
                    app.config.quality = QualityPreset::from_index(idx);
                }
                DropdownId::Encoder => {
                    app.config.encoder = EncoderKind::from_index(idx);
                }
                DropdownId::Aspect => {
                    app.config.aspect_mode = AspectMode::from_index(idx);
                }
            }
            let _ = app.config.save();
            app.update_preview_frame();
            out.repaint = true;
        }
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
        Action::PasteKey => {
            if let Some(clip) = read_clipboard_text(hwnd) {
                let trimmed = clip.trim();
                if !trimmed.is_empty() {
                    let p = app.config.platform;
                    app.config.set_stream_key(p, trimmed);
                    let _ = app.config.save();
                    app.toast("Stream key saved");
                }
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
                    app.toast("Server URL updated");
                } else {
                    app.toast("URL must start with rtmp:// or rtmps://");
                }
            }
            out.repaint = true;
        }
        Action::ResetUrl => {
            let p = app.config.platform;
            app.config
                .set_ingest_url(p, p.default_ingest_url().to_string());
            let _ = app.config.save();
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

        app.hits.clear();
        app.pending_menu = None;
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

        // Render open dropdown popover LAST so it floats crisply on top of all cards
        if let Some(menu) = app.pending_menu.take() {
            draw_dropdown_popover(app, d, &menu);
        }

        let _ = d.rt.EndDraw(None, None);
    });

    let _ = EndPaint(hwnd, &ps);
}

fn draw_dropdown_popover(app: &mut App, d: &D2dRenderer, menu: &OpenMenuSpec) {
    let row_h = 32.0;
    let pad = 6.0;
    let count = menu.items.len().min(7).max(1);
    let menu_h = count as f32 * row_h + pad * 2.0;

    // Flip upward if it would clip the bottom edge of the window
    let top = if menu.anchor.bottom + 6.0 + menu_h <= CLIENT_H - 12.0 {
        menu.anchor.bottom + 6.0
    } else {
        (menu.anchor.top - 6.0 - menu_h).max(12.0)
    };
    let box_rc = rect_f(menu.anchor.left, top, menu.anchor.right, top + menu_h);

    // Subtle dark halo + elevated popover surface
    d.fill_rounded(
        rect_f(box_rc.left - 2.0, box_rc.top - 2.0, box_rc.right + 2.0, box_rc.bottom + 4.0),
        12.0,
        C_BG,
    );
    d.card(box_rc, 10.0, C_ELEVATED, C_BORDER_STRONG);

    for (i, item) in menu.items.iter().take(7).enumerate() {
        let ry = box_rc.top + pad + i as f32 * row_h;
        let row = rect_f(box_rc.left + 6.0, ry, box_rc.right - 6.0, ry + row_h - 2.0);
        let sel = i == menu.selected;
        let hov = app.hover == Some(Action::PickDropdown(menu.id, i));
        if hov {
            d.fill_rounded(row, 6.0, C_BORDER_STRONG);
        } else if sel {
            d.fill_rounded(row, 6.0, C_HOVER);
        }
        d.text_left(
            item,
            rect_f(row.left + 10.0, row.top, row.right - 22.0, row.bottom),
            if sel { &d.fmt_small_med } else { &d.fmt_small },
            if sel || hov { C_TEXT } else { C_TEXT_SEC },
        );
        if sel {
            d.fill_circle(row.right - 12.0, (row.top + row.bottom) * 0.5, 3.0, C_GREEN);
        }
        app.push_hit(row, Action::PickDropdown(menu.id, i));
    }
}

fn draw_sidebar(app: &mut App, d: &D2dRenderer) {
    d.fill_rect(rect_f(0.0, 0.0, SIDEBAR_W, CLIENT_H), C_SIDEBAR);
    d.line(SIDEBAR_W, 0.0, SIDEBAR_W, CLIENT_H, C_BORDER, 1.0);

    // Brand mark + StreamFry
    d.icon_brand(20.0, 24.0);
    d.text_left(
        "StreamFry",
        rect_f(42.0, 16.0, 180.0, 46.0),
        &d.fmt_card_title,
        C_TEXT,
    );

    // Clean, minimal navigation
    let nav_items = [
        (NavTab::Studio, "Studio", 74.0),
        (NavTab::Sources, "Sources", 114.0),
        (NavTab::Audio, "Audio", 154.0),
        (NavTab::Settings, "Settings", 194.0),
    ];
    for (tab, label, y) in nav_items {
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
            NavTab::Settings => d.icon_gear(26.0, y + 10.0, col),
        }
        d.text_left(
            label,
            rect_f(48.0, y, rc.right - 10.0, y + 34.0),
            if active { &d.fmt_body_med } else { &d.fmt_body },
            col,
        );
        app.push_hit(rc, Action::Nav(tab));
    }

    // Single compact footer card (Platform + Hotkeys)
    let foot = rect_f(14.0, CLIENT_H - 76.0, SIDEBAR_W - 14.0, CLIENT_H - 16.0);
    d.card(
        foot,
        10.0,
        if app.hover == Some(Action::Nav(NavTab::Settings)) {
            C_ELEVATED
        } else {
            C_CARD
        },
        C_BORDER,
    );
    let short_plat = match app.config.platform {
        Platform::YouTube => "YouTube Live",
        Platform::Twitch => "Twitch",
        Platform::Facebook => "Facebook Live",
        Platform::Custom => "Custom RTMP",
    };
    let has_key = !app.config.get_stream_key(app.config.platform).is_empty();
    d.fill_circle(
        foot.left + 14.0,
        foot.top + 20.0,
        3.5,
        if has_key { C_GREEN } else { C_AMBER },
    );
    d.text_left(
        short_plat,
        rect_f(foot.left + 24.0, foot.top + 10.0, foot.right - 10.0, foot.top + 30.0),
        &d.fmt_small_med,
        C_TEXT,
    );
    d.text_left(
        "F9 Live  ·  F10 Mic",
        rect_f(foot.left + 12.0, foot.top + 34.0, foot.right - 10.0, foot.top + 52.0),
        &d.fmt_micro,
        C_TEXT_MUTED,
    );
    app.push_hit(foot, Action::Nav(NavTab::Settings));
}

fn draw_top_header(app: &mut App, d: &D2dRenderer) {
    let title = match app.tab {
        NavTab::Studio => "Studio",
        NavTab::Sources => "Sources",
        NavTab::Audio => "Audio",
        NavTab::Settings => "Settings",
    };
    d.text_left(
        title,
        rect_f(228.0, 20.0, 350.0, 52.0),
        &d.fmt_page_title,
        C_TEXT,
    );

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
        StreamState::Starting => (C_AMBER_BG, C_AMBER, C_AMBER, "Connecting".into()),
        StreamState::Reconnecting => (C_AMBER_BG, C_AMBER, C_AMBER, "Reconnecting".into()),
        StreamState::Error(_) => (C_RED_BG, C_RED, C_RED, "Error".into()),
        StreamState::Idle => (C_GREEN_BG, C_GREEN, C_GREEN, "Ready".into()),
    };
    let pill_w = if matches!(app.telemetry.state, StreamState::Live | StreamState::Testing) {
        112.0
    } else if matches!(
        app.telemetry.state,
        StreamState::Starting | StreamState::Reconnecting
    ) {
        104.0
    } else {
        70.0
    };
    d.badge_pill(
        rect_f(328.0, 25.0, 328.0 + pill_w, 47.0),
        &pill_lbl,
        pill_bg,
        pill_fg,
        Some(pill_dot),
    );

    // Only 2 crisp actions in top-right: REC Test + Go Live
    let is_testing = matches!(app.telemetry.state, StreamState::Testing);
    let is_live = app.engine.is_active() && !is_testing;

    let rec_rc = rect_f(774.0, 20.0, 878.0, 52.0);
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
    d.fill_circle(rec_rc.left + 16.0, 36.0, 4.0, C_RED);
    d.text_left(
        if is_testing { "Stop" } else { "Test REC" },
        rect_f(rec_rc.left + 28.0, rec_rc.top, rec_rc.right - 10.0, rec_rc.bottom),
        &d.fmt_small_med,
        if is_testing { C_RED } else { C_TEXT },
    );
    app.push_hit(rec_rc, Action::ToggleRec);

    let live_rc = rect_f(890.0, 20.0, 1012.0, 52.0);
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
    let left = 228.0;
    let right = 1012.0;

    // 1. Clean 3 KPI Cards (minimal, scannable)
    let k_w = (right - left - 28.0) / 3.0;
    let k_y0 = 68.0;
    let k_y1 = 136.0;

    let k1 = rect_f(left, k_y0, left + k_w, k_y1);
    d.card(k1, 12.0, C_CARD, C_BORDER);
    d.text_left(
        "FPS",
        rect_f(k1.left + 16.0, k1.top + 10.0, k1.right - 76.0, k1.top + 28.0),
        &d.fmt_micro,
        C_TEXT_MUTED,
    );
    let q_tag = format!("{}p{}", app.config.quality.dimensions().1, app.config.quality.fps());
    d.badge_pill(
        rect_f(k1.right - 68.0, k1.top + 10.0, k1.right - 12.0, k1.top + 28.0),
        &q_tag,
        C_GREEN_BG,
        C_GREEN,
        None,
    );
    let fps_str = if app.engine.is_active() {
        format!("{:.1}", app.telemetry.fps)
    } else {
        format!("{}", app.config.quality.fps())
    };
    d.text_left(
        &fps_str,
        rect_f(k1.left + 16.0, k1.top + 32.0, k1.right - 16.0, k1.bottom - 8.0),
        &d.fmt_kpi,
        C_TEXT,
    );

    let k2 = rect_f(k1.right + 14.0, k_y0, k1.right + 14.0 + k_w, k_y1);
    d.card(k2, 12.0, C_CARD, C_BORDER);
    d.text_left(
        "Bitrate",
        rect_f(k2.left + 16.0, k2.top + 10.0, k2.right - 84.0, k2.top + 28.0),
        &d.fmt_micro,
        C_TEXT_MUTED,
    );
    let drop_tag = format!("{} drop", app.telemetry.dropped_frames);
    d.badge_pill(
        rect_f(k2.right - 68.0, k2.top + 10.0, k2.right - 12.0, k2.top + 28.0),
        &drop_tag,
        if app.telemetry.dropped_frames == 0 {
            C_ELEVATED
        } else {
            C_RED_BG
        },
        if app.telemetry.dropped_frames == 0 {
            C_TEXT_SEC
        } else {
            C_RED
        },
        None,
    );
    let br_str = if app.engine.is_active() {
        format!("{:.0} kbps", app.telemetry.bitrate_kbps)
    } else {
        format!("{} kbps", app.config.quality.bitrate_kbps())
    };
    d.text_left(
        &br_str,
        rect_f(k2.left + 16.0, k2.top + 32.0, k2.right - 16.0, k2.bottom - 8.0),
        &d.fmt_kpi,
        C_TEXT,
    );

    let k3 = rect_f(k2.right + 14.0, k_y0, right, k_y1);
    d.card(k3, 12.0, C_CARD, C_BORDER);
    d.text_left(
        "Memory",
        rect_f(k3.left + 16.0, k3.top + 10.0, k3.right - 84.0, k3.top + 28.0),
        &d.fmt_micro,
        C_TEXT_MUTED,
    );
    let enc_tag = app.hardware.resolve_encoder(app.config.encoder).label();
    d.badge_pill(
        rect_f(k3.right - 84.0, k3.top + 10.0, k3.right - 12.0, k3.top + 28.0),
        enc_tag,
        C_GREEN_BG,
        C_GREEN,
        None,
    );
    let ram_str = format!("{:.0} MB", app.telemetry.total_ram_mb);
    d.text_left(
        &ram_str,
        rect_f(k3.left + 16.0, k3.top + 32.0, k3.right - 16.0, k3.bottom - 8.0),
        &d.fmt_kpi,
        C_TEXT,
    );

    // 2. Clean 16:9 Live Preview Card
    let pv = rect_f(left, 152.0, right, 434.0);
    d.card(pv, 12.0, C_CARD, C_BORDER);
    d.text_left(
        "Preview",
        rect_f(pv.left + 18.0, pv.top + 10.0, pv.left + 100.0, pv.top + 32.0),
        &d.fmt_card_title,
        C_TEXT,
    );
    d.text_right(
        if app.config.preview_enabled { "On" } else { "Paused" },
        rect_f(pv.right - 116.0, pv.top + 11.0, pv.right - 60.0, pv.top + 31.0),
        &d.fmt_micro,
        C_TEXT_MUTED,
    );
    let pv_sw = rect_f(pv.right - 52.0, pv.top + 12.0, pv.right - 16.0, pv.top + 30.0);
    d.toggle_switch(pv_sw, app.config.preview_enabled);
    app.push_hit(rect_f(pv.right - 112.0, pv.top + 6.0, pv.right - 12.0, pv.top + 36.0), Action::TogglePreview);

    let well = rect_f(pv.left + 16.0, pv.top + 40.0, pv.right - 16.0, pv.bottom - 14.0);
    d.card(well, 10.0, C_CARD_INNER, C_BORDER);
    // Exact 16:9 centered canvas (400 x 225)
    let canvas = rect_f(420.0, 194.0, 820.0, 419.0);
    if app.config.preview_enabled {
        d.draw_preview(canvas);
        d.stroke_rounded(canvas, 4.0, C_BORDER, 1.0);
    } else {
        d.text_center(
            "Preview Paused (0% GPU/CPU)",
            well,
            &d.fmt_body,
            C_TEXT_MUTED,
        );
    }

    // 3. Clean 2-Card Bottom Control Dock (Left: Scene & Sources | Right: Audio Mixer)
    let b_y0 = 448.0;
    let b_y1 = 638.0;

    let left_dock = rect_f(left, b_y0, 610.0, b_y1);
    d.card(left_dock, 12.0, C_CARD, C_BORDER);
    d.text_left(
        "Scene & Sources",
        rect_f(left_dock.left + 18.0, left_dock.top + 12.0, left_dock.left + 180.0, left_dock.top + 34.0),
        &d.fmt_card_title,
        C_TEXT,
    );

    // Scene dropdown (replaces 4 bulky rows!)
    let scene_names: Vec<String> = ScenePreset::ALL.iter().map(|s| s.label().into()).collect();
    let scene_idx = ScenePreset::ALL
        .iter()
        .position(|&s| s == app.config.active_scene)
        .unwrap_or(0);
    app.register_dropdown(
        d,
        DropdownId::Scene,
        rect_f(left_dock.left + 18.0, left_dock.top + 44.0, left_dock.right - 18.0, left_dock.top + 80.0),
        scene_names,
        scene_idx,
    );

    // 2x2 quick source toggle grid (clean & minimal)
    let src_tiles = [
        (app.config.capture_mode == CaptureMode::Display, "Display"),
        (app.config.capture_mode == CaptureMode::Window, "Window"),
        (app.config.webcam_enabled, "Webcam"),
        (app.config.image_overlay_enabled, "PNG Overlay"),
    ];
    let tile_w = (left_dock.right - left_dock.left - 46.0) / 2.0;
    for (i, (on, label)) in src_tiles.iter().enumerate() {
        let col = (i % 2) as f32;
        let row = (i / 2) as f32;
        let tr = rect_f(
            left_dock.left + 18.0 + col * (tile_w + 10.0),
            left_dock.top + 94.0 + row * 44.0,
            left_dock.left + 18.0 + col * (tile_w + 10.0) + tile_w,
            left_dock.top + 130.0 + row * 44.0,
        );
        let hov = app.hover == Some(Action::ToggleSource(i));
        d.card(
            tr,
            8.0,
            if *on {
                C_ELEVATED
            } else if hov {
                C_HOVER
            } else {
                C_CARD_INNER
            },
            if *on { C_BORDER_STRONG } else { C_BORDER },
        );
        d.fill_circle(
            tr.left + 14.0,
            (tr.top + tr.bottom) * 0.5,
            3.5,
            if *on { C_GREEN } else { C_TEXT_MUTED },
        );
        d.text_left(
            label,
            rect_f(tr.left + 26.0, tr.top, tr.right - 10.0, tr.bottom),
            if *on { &d.fmt_small_med } else { &d.fmt_small },
            if *on { C_TEXT } else { C_TEXT_SEC },
        );
        app.push_hit(tr, Action::ToggleSource(i));
    }

    // Right Dock: Audio Mixer
    let right_dock = rect_f(624.0, b_y0, right, b_y1);
    d.card(right_dock, 12.0, C_CARD, C_BORDER);
    d.text_left(
        "Audio",
        rect_f(right_dock.left + 18.0, right_dock.top + 12.0, right_dock.left + 120.0, right_dock.top + 34.0),
        &d.fmt_card_title,
        C_TEXT,
    );

    let g_sl = draw_mixer_strip(
        d,
        right_dock.left + 18.0,
        right_dock.top + 46.0,
        right_dock.right - 18.0,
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
        right_dock.left + 18.0,
        right_dock.top + 118.0,
        right_dock.right - 18.0,
        "Microphone",
        app.config.mic_enabled,
        app.config.mic_volume_pct,
        app.audio_controls.mic_peak(),
    );
    app.mic_slider_rc = m_sl.0;
    app.push_hit(m_sl.0, Action::MicSlider);
    app.push_hit(m_sl.1, Action::ToggleMicMute);
}

fn draw_sources_page(app: &mut App, d: &D2dRenderer) {
    let left = 228.0;
    let right = 1012.0;

    // Card 1: Capture Source (2 crisp dropdowns!)
    let c1 = rect_f(left, 68.0, right, 214.0);
    d.card(c1, 12.0, C_CARD, C_BORDER);
    d.text_left(
        "Capture",
        rect_f(left + 20.0, 82.0, left + 200.0, 106.0),
        &d.fmt_card_title,
        C_TEXT,
    );

    d.text_left("Mode", rect_f(left + 20.0, 118.0, 460.0, 136.0), &d.fmt_micro, C_TEXT_MUTED);
    app.register_dropdown(
        d,
        DropdownId::CaptureMode,
        rect_f(left + 20.0, 140.0, 480.0, 178.0),
        vec!["Display Capture".into(), "Window Capture".into()],
        if app.config.capture_mode == CaptureMode::Display { 0 } else { 1 },
    );

    d.text_left("Target", rect_f(500.0, 118.0, 880.0, 136.0), &d.fmt_micro, C_TEXT_MUTED);
    let (targets, t_sel) = match app.config.capture_mode {
        CaptureMode::Display => {
            let items: Vec<String> = app.hardware.displays.iter().map(|x| x.name.clone()).collect();
            let sel = (app.config.display_index as usize).min(items.len().saturating_sub(1));
            (items, sel)
        }
        CaptureMode::Window => {
            let items: Vec<String> = if app.windows.is_empty() {
                vec!["No windows found".into()]
            } else {
                app.windows.iter().map(|w| w.title.clone()).collect()
            };
            let sel = app
                .config
                .window_title
                .as_deref()
                .and_then(|t| app.windows.iter().position(|w| w.title == t))
                .unwrap_or(0);
            (items, sel)
        }
    };
    app.register_dropdown(
        d,
        DropdownId::CaptureTarget,
        rect_f(500.0, 140.0, 900.0, 178.0),
        targets,
        t_sel,
    );

    let ref_btn = rect_f(912.0, 140.0, right - 20.0, 178.0);
    d.card(
        ref_btn,
        8.0,
        if app.hover == Some(Action::RefreshWindows) { C_ELEVATED } else { C_CARD_INNER },
        C_BORDER_STRONG,
    );
    d.text_center("Refresh", ref_btn, &d.fmt_small_med, C_TEXT);
    app.push_hit(ref_btn, Action::RefreshWindows);

    // Card 2: Webcam PiP (toggle + 3 dropdowns!)
    let c2 = rect_f(left, 232.0, right, 396.0);
    d.card(c2, 12.0, C_CARD, C_BORDER);
    d.text_left(
        "Webcam PiP",
        rect_f(left + 20.0, 248.0, left + 220.0, 272.0),
        &d.fmt_card_title,
        C_TEXT,
    );
    let cam_sw = rect_f(right - 56.0, 250.0, right - 20.0, 270.0);
    d.toggle_switch(cam_sw, app.config.webcam_enabled);
    app.push_hit(cam_sw, Action::ToggleWebcam);

    d.text_left("Camera", rect_f(left + 20.0, 290.0, 560.0, 308.0), &d.fmt_micro, C_TEXT_MUTED);
    let cams = if app.hardware.webcams.is_empty() {
        vec!["No webcam detected".into()]
    } else {
        app.hardware.webcams.clone()
    };
    let cam_sel = app
        .config
        .webcam_name
        .as_deref()
        .and_then(|n| app.hardware.webcams.iter().position(|c| c == n))
        .unwrap_or(0);
    app.register_dropdown(
        d,
        DropdownId::WebcamDevice,
        rect_f(left + 20.0, 312.0, 560.0, 350.0),
        cams,
        cam_sel,
    );

    d.text_left("Corner", rect_f(578.0, 290.0, 770.0, 308.0), &d.fmt_micro, C_TEXT_MUTED);
    let pip_corners: Vec<String> = OverlayCorner::PIP_CORNERS.iter().map(|c| c.label().into()).collect();
    let pip_c_sel = OverlayCorner::PIP_CORNERS
        .iter()
        .position(|&c| c == app.config.webcam_corner)
        .unwrap_or(0);
    app.register_dropdown(
        d,
        DropdownId::WebcamCorner,
        rect_f(578.0, 312.0, 780.0, 350.0),
        pip_corners,
        pip_c_sel,
    );

    d.text_left("Size", rect_f(798.0, 290.0, right - 20.0, 308.0), &d.fmt_micro, C_TEXT_MUTED);
    let sizes: Vec<String> = OverlaySize::ALL.iter().map(|s| s.label().into()).collect();
    let w_sz_sel = OverlaySize::ALL
        .iter()
        .position(|&s| s == app.config.webcam_size)
        .unwrap_or(1);
    app.register_dropdown(
        d,
        DropdownId::WebcamSize,
        rect_f(798.0, 312.0, right - 20.0, 350.0),
        sizes.clone(),
        w_sz_sel,
    );

    // Card 3: PNG Overlay (toggle + Browse + 2 dropdowns!)
    let c3 = rect_f(left, 414.0, right, 594.0);
    d.card(c3, 12.0, C_CARD, C_BORDER);
    d.text_left(
        "PNG Overlay",
        rect_f(left + 20.0, 430.0, left + 220.0, 454.0),
        &d.fmt_card_title,
        C_TEXT,
    );
    let img_sw = rect_f(right - 56.0, 432.0, right - 20.0, 452.0);
    d.toggle_switch(img_sw, app.config.image_overlay_enabled);
    app.push_hit(img_sw, Action::ToggleImage);

    d.text_left("Image File", rect_f(left + 20.0, 472.0, 560.0, 490.0), &d.fmt_micro, C_TEXT_MUTED);
    let file_box = rect_f(left + 20.0, 494.0, 740.0, 532.0);
    d.card(file_box, 8.0, C_CARD_INNER, C_BORDER);
    let file_lbl = app
        .config
        .image_overlay_path
        .as_deref()
        .and_then(|p| Path::new(p).file_name().and_then(|n| n.to_str()))
        .map(|s| s.to_string())
        .unwrap_or_else(|| "No PNG selected".into());
    d.text_left(
        &file_lbl,
        rect_f(file_box.left + 12.0, file_box.top, file_box.right - 12.0, file_box.bottom),
        &d.fmt_small,
        if app.config.image_overlay_path.is_some() { C_TEXT } else { C_TEXT_MUTED },
    );

    let br_btn = rect_f(752.0, 494.0, 892.0, 532.0);
    d.fill_rounded(br_btn, 8.0, C_WHITE_BTN);
    d.text_center("Browse PNG", br_btn, &d.fmt_small_med, C_WHITE_BTN_FG);
    app.push_hit(br_btn, Action::BrowsePng);

    let cl_btn = rect_f(904.0, 494.0, right - 20.0, 532.0);
    d.card(cl_btn, 8.0, C_CARD_INNER, C_BORDER);
    d.text_center("Clear", cl_btn, &d.fmt_small, C_TEXT_SEC);
    app.push_hit(cl_btn, Action::ClearPng);

    let img_modes: Vec<String> = OverlayCorner::IMAGE_MODES.iter().map(|c| c.label().into()).collect();
    let img_m_sel = OverlayCorner::IMAGE_MODES
        .iter()
        .position(|&c| c == app.config.image_overlay_corner)
        .unwrap_or(0);
    app.register_dropdown(
        d,
        DropdownId::ImageCorner,
        rect_f(left + 20.0, 544.0, 560.0, 580.0),
        img_modes,
        img_m_sel,
    );

    let img_sz_sel = OverlaySize::ALL
        .iter()
        .position(|&s| s == app.config.image_overlay_size)
        .unwrap_or(0);
    app.register_dropdown(
        d,
        DropdownId::ImageSize,
        rect_f(578.0, 544.0, right - 20.0, 580.0),
        sizes,
        img_sz_sel,
    );
}

fn draw_audio_page(app: &mut App, d: &D2dRenderer) {
    let left = 228.0;
    let right = 1012.0;

    let c1 = rect_f(left, 68.0, right, 396.0);
    d.card(c1, 12.0, C_CARD, C_BORDER);
    d.text_left(
        "Audio Mixer",
        rect_f(left + 20.0, 84.0, left + 220.0, 108.0),
        &d.fmt_card_title,
        C_TEXT,
    );

    let g_sl = draw_mixer_strip(
        d,
        left + 20.0,
        124.0,
        right - 20.0,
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
        left + 20.0,
        214.0,
        right - 20.0,
        "Microphone",
        app.config.mic_enabled,
        app.config.mic_volume_pct,
        app.audio_controls.mic_peak(),
    );
    app.mic_slider_rc = m_sl.0;
    app.push_hit(m_sl.0, Action::MicSlider);
    app.push_hit(m_sl.1, Action::ToggleMicMute);

    // Mic Device dropdown + Noise Gate toggle side-by-side
    d.text_left("Microphone Device", rect_f(left + 20.0, 304.0, 560.0, 322.0), &d.fmt_micro, C_TEXT_MUTED);
    let mut mic_names = vec!["Default System Microphone".to_string()];
    let mut mic_sel = 0usize;
    for (idx, m) in app.mics.iter().enumerate() {
        mic_names.push(m.name.clone());
        if app.config.mic_device_id.as_deref() == Some(m.id.as_str()) {
            mic_sel = idx + 1;
        }
    }
    app.register_dropdown(
        d,
        DropdownId::MicDevice,
        rect_f(left + 20.0, 328.0, 720.0, 366.0),
        mic_names,
        mic_sel,
    );

    let gate_box = rect_f(738.0, 328.0, right - 20.0, 366.0);
    d.card(gate_box, 8.0, C_CARD_INNER, C_BORDER);
    d.text_left(
        "Noise Gate",
        rect_f(gate_box.left + 14.0, gate_box.top, gate_box.right - 56.0, gate_box.bottom),
        &d.fmt_small_med,
        C_TEXT,
    );
    d.toggle_switch(
        rect_f(gate_box.right - 48.0, gate_box.top + 9.0, gate_box.right - 12.0, gate_box.top + 29.0),
        app.config.mic_noise_gate,
    );
    app.push_hit(gate_box, Action::ToggleNoiseGate);
}

fn draw_settings_page(app: &mut App, d: &D2dRenderer) {
    let left = 228.0;
    let right = 1012.0;
    let is_custom = app.config.platform == Platform::Custom;

    // Card 1: Stream (Platform dropdown + Stream Key — Ingest URL only shown for Custom!)
    let c1_bot = if is_custom { 286.0 } else { 216.0 };
    let c1 = rect_f(left, 68.0, right, c1_bot);
    d.card(c1, 12.0, C_CARD, C_BORDER);
    d.text_left(
        "Stream",
        rect_f(left + 20.0, 82.0, left + 200.0, 106.0),
        &d.fmt_card_title,
        C_TEXT,
    );
    d.badge_pill(
        rect_f(right - 118.0, 83.0, right - 20.0, 103.0),
        "Encrypted",
        C_GREEN_BG,
        C_GREEN,
        None,
    );

    // Row 1: Platform dropdown (left) + Stream Key + Paste/Show/Clear (right)
    d.text_left("Platform", rect_f(left + 20.0, 120.0, 440.0, 138.0), &d.fmt_micro, C_TEXT_MUTED);
    let plats: Vec<String> = Platform::ALL.iter().map(|p| p.label().into()).collect();
    let p_sel = Platform::ALL
        .iter()
        .position(|&p| p == app.config.platform)
        .unwrap_or(0);
    app.register_dropdown(
        d,
        DropdownId::Platform,
        rect_f(left + 20.0, 142.0, 456.0, 180.0),
        plats,
        p_sel,
    );

    d.text_left("Stream Key", rect_f(476.0, 120.0, 740.0, 138.0), &d.fmt_micro, C_TEXT_MUTED);
    let key_box = rect_f(476.0, 142.0, 764.0, 180.0);
    d.card(key_box, 8.0, C_CARD_INNER, C_BORDER);
    let raw_key = app.config.get_stream_key(app.config.platform);
    let key_disp = if raw_key.is_empty() {
        "Paste your key".to_string()
    } else if app.key_visible {
        raw_key.clone()
    } else {
        "•".repeat(raw_key.len().clamp(10, 24))
    };
    d.text_left(
        &key_disp,
        rect_f(key_box.left + 12.0, key_box.top, key_box.right - 12.0, key_box.bottom),
        &d.fmt_small,
        if raw_key.is_empty() { C_TEXT_MUTED } else { C_TEXT },
    );

    let paste_k = rect_f(774.0, 142.0, 868.0, 180.0);
    d.fill_rounded(paste_k, 8.0, C_WHITE_BTN);
    d.text_center("Paste Key", paste_k, &d.fmt_small_med, C_WHITE_BTN_FG);
    app.push_hit(paste_k, Action::PasteKey);

    let show_k = rect_f(878.0, 142.0, 934.0, 180.0);
    d.card(show_k, 8.0, C_ELEVATED, C_BORDER_STRONG);
    d.text_center(if app.key_visible { "Hide" } else { "Show" }, show_k, &d.fmt_small, C_TEXT);
    app.push_hit(show_k, Action::ToggleShowKey);

    let clr_k = rect_f(942.0, 142.0, right - 20.0, 180.0);
    d.card(clr_k, 8.0, C_CARD_INNER, C_BORDER);
    d.text_center("Clear", clr_k, &d.fmt_small, C_TEXT_SEC);
    app.push_hit(clr_k, Action::ClearKey);

    // Only show Ingest URL when Custom RTMP is chosen!
    if is_custom {
        d.text_left("Custom Server URL", rect_f(left + 20.0, 198.0, 440.0, 216.0), &d.fmt_micro, C_TEXT_MUTED);
        let url_box = rect_f(left + 20.0, 220.0, 816.0, 258.0);
        d.card(url_box, 8.0, C_CARD_INNER, C_BORDER);
        let cur_url = app.config.ingest_url(app.config.platform);
        d.text_left(
            &cur_url,
            rect_f(url_box.left + 12.0, url_box.top, url_box.right - 12.0, url_box.bottom),
            &d.fmt_small,
            C_TEXT_SEC,
        );
        let paste_u = rect_f(826.0, 220.0, 916.0, 258.0);
        d.card(paste_u, 8.0, C_ELEVATED, C_BORDER_STRONG);
        d.text_center("Paste URL", paste_u, &d.fmt_small, C_TEXT);
        app.push_hit(paste_u, Action::PasteUrl);

        let rst_u = rect_f(926.0, 220.0, right - 20.0, 258.0);
        d.card(rst_u, 8.0, C_CARD_INNER, C_BORDER);
        d.text_center("Reset", rst_u, &d.fmt_small, C_TEXT_SEC);
        app.push_hit(rst_u, Action::ResetUrl);
    }

    // Card 2: Video (3 clean dropdowns side by side!)
    let c2_top = c1_bot + 16.0;
    let c2_bot = c2_top + 140.0;
    let c2 = rect_f(left, c2_top, right, c2_bot);
    d.card(c2, 12.0, C_CARD, C_BORDER);
    d.text_left(
        "Video",
        rect_f(left + 20.0, c2_top + 14.0, left + 200.0, c2_top + 38.0),
        &d.fmt_card_title,
        C_TEXT,
    );

    let col_w = (right - left - 68.0) / 3.0;
    let dd_y0 = c2_top + 74.0;
    let dd_y1 = dd_y0 + 38.0;

    d.text_left("Quality", rect_f(left + 20.0, c2_top + 52.0, left + 20.0 + col_w, dd_y0), &d.fmt_micro, C_TEXT_MUTED);
    let quals: Vec<String> = QualityPreset::ALL.iter().map(|q| q.label().into()).collect();
    let q_sel = QualityPreset::ALL.iter().position(|&q| q == app.config.quality).unwrap_or(0);
    app.register_dropdown(
        d,
        DropdownId::Quality,
        rect_f(left + 20.0, dd_y0, left + 20.0 + col_w, dd_y1),
        quals,
        q_sel,
    );

    let x2 = left + 20.0 + col_w + 14.0;
    d.text_left("Encoder", rect_f(x2, c2_top + 52.0, x2 + col_w, dd_y0), &d.fmt_micro, C_TEXT_MUTED);
    let encs: Vec<String> = EncoderKind::ALL.iter().map(|e| e.label().into()).collect();
    let e_sel = EncoderKind::ALL.iter().position(|&e| e == app.config.encoder).unwrap_or(0);
    app.register_dropdown(
        d,
        DropdownId::Encoder,
        rect_f(x2, dd_y0, x2 + col_w, dd_y1),
        encs,
        e_sel,
    );

    let x3 = x2 + col_w + 14.0;
    d.text_left("Aspect Ratio", rect_f(x3, c2_top + 52.0, right - 20.0, dd_y0), &d.fmt_micro, C_TEXT_MUTED);
    let asps: Vec<String> = AspectMode::ALL.iter().map(|a| a.label().into()).collect();
    let a_sel = AspectMode::ALL.iter().position(|&a| a == app.config.aspect_mode).unwrap_or(0);
    app.register_dropdown(
        d,
        DropdownId::Aspect,
        rect_f(x3, dd_y0, right - 20.0, dd_y1),
        asps,
        a_sel,
    );

    // Card 3: Preferences (clean 2x2 toggle grid, concise labels)
    let c3_top = c2_bot + 16.0;
    let c3_bot = c3_top + 166.0;
    let c3 = rect_f(left, c3_top, right, c3_bot);
    d.card(c3, 12.0, C_CARD, C_BORDER);
    d.text_left(
        "Preferences",
        rect_f(left + 20.0, c3_top + 14.0, left + 220.0, c3_top + 38.0),
        &d.fmt_card_title,
        C_TEXT,
    );

    let toggles = [
        ("Minimize to Tray", app.config.minimize_to_tray, Action::ToggleTray),
        ("Hotkey Beep (F9 / F10)", app.config.beep_on_hotkey, Action::ToggleBeep),
        ("Show Mouse Cursor", app.config.draw_mouse, Action::ToggleCursor),
        ("Auto-Reconnect", app.config.auto_reconnect, Action::ToggleReconnect),
    ];
    let tw = (right - left - 54.0) / 2.0;
    for (i, (lbl, on, act)) in toggles.iter().enumerate() {
        let cx = (i % 2) as f32;
        let cy = (i / 2) as f32;
        let tr = rect_f(
            left + 20.0 + cx * (tw + 14.0),
            c3_top + 52.0 + cy * 52.0,
            left + 20.0 + cx * (tw + 14.0) + tw,
            c3_top + 94.0 + cy * 52.0,
        );
        d.card(
            tr,
            8.0,
            if app.hover == Some(*act) { C_ELEVATED } else { C_CARD_INNER },
            C_BORDER,
        );
        d.text_left(
            lbl,
            rect_f(tr.left + 14.0, tr.top, tr.right - 58.0, tr.bottom),
            &d.fmt_small_med,
            C_TEXT,
        );
        d.toggle_switch(
            rect_f(tr.right - 48.0, tr.top + 11.0, tr.right - 12.0, tr.top + 31.0),
            *on,
        );
        app.push_hit(tr, *act);
    }

    if !app.status_note.is_empty() {
        d.text_left(
            &app.status_note,
            rect_f(left + 4.0, c3_bot + 10.0, right, c3_bot + 30.0),
            &d.fmt_micro,
            C_GREEN,
        );
    }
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

    d.meter_bar(rect_f(left, top + 24.0, right, top + 29.0), peak, enabled);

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
