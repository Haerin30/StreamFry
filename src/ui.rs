use crate::audio::{list_microphones, AudioControls, AudioDevice};
use crate::config::{
    build_publish_url, AppConfig, AspectMode, CaptureMode, EncoderKind, OverlayCorner, OverlaySize,
    Platform, QualityPreset, ScenePreset, SourceEntry, SourceKind,
};
use crate::d2d_theme::{
    rect_f, rgba, D2dRenderer, C_AMBER, C_AMBER_BG, C_BG, C_BORDER, C_BORDER_STRONG, C_CARD,
    C_CARD_INNER, C_ELEVATED, C_GREEN, C_GREEN_BG, C_HOVER, C_PRESSED, C_RED, C_RED_BG,
    C_RED_HOVER, C_SCRIM_PILL, C_SIDEBAR, C_TEXT, C_TEXT_DISABLED, C_TEXT_MUTED, C_TEXT_SEC,
    C_WHITE_BTN, C_WHITE_BTN_FG, C_WHITE_HOVER, C_WHITE_PRESS,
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
use std::time::{Duration, Instant};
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
    GetKeyState, RegisterHotKey, ReleaseCapture, SetCapture, UnregisterHotKey, HOT_KEY_MODIFIERS,
    VK_BACK, VK_CONTROL, VK_DELETE, VK_DOWN, VK_ESCAPE, VK_F10, VK_F9, VK_LEFT, VK_RETURN,
    VK_RIGHT, VK_SHIFT, VK_SPACE, VK_TAB, VK_UP,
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
    IDC_ARROW, IDC_HAND, IDC_IBEAM, MB_ICONERROR, MB_OK, MF_SEPARATOR, MF_STRING, MSG,
    SM_CXSCREEN, SM_CYSCREEN, SWP_NOZORDER, SW_HIDE, SW_RESTORE, SW_SHOW, TPM_BOTTOMALIGN,
    TPM_RIGHTBUTTON, WINDOW_EX_STYLE, WM_APP, WM_CHAR, WM_CLOSE, WM_COMMAND, WM_CREATE,
    WM_DESTROY, WM_ERASEBKGND, WM_HOTKEY, WM_KEYDOWN, WM_LBUTTONDBLCLK, WM_LBUTTONDOWN,
    WM_LBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_PAINT, WM_RBUTTONUP, WM_SIZE, WM_TIMER,
    WNDCLASSW, WS_CAPTION, WS_CLIPCHILDREN, WS_MINIMIZEBOX, WS_SYSMENU, WS_VISIBLE,
};

const CF_UNICODETEXT: u32 = 13;

// 8px-rhythm balanced desktop canvas
const CLIENT_W: f32 = 1040.0;
const CLIENT_H: f32 = 664.0;
const SIDEBAR_W: f32 = 192.0;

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
const MAX_VISIBLE_DROPDOWN_ROWS: usize = 10;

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
enum TextField {
    StreamKey,
    IngestUrl,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Modal {
    AddSource,
    SourceSettings(SourceKind),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DropdownId {
    Scene,
    CaptureMode,
    DisplayTarget,
    WindowTarget,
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
    OpenAddSource,
    CloseModal,
    CloseModalScrim,
    ModalNoop,
    AddSourceKind(SourceKind),
    SelectSourceRow(usize),
    ToggleSourceLock(usize),
    ToggleSourceVisible(usize),
    RemoveSource(usize),
    OpenSourceSettings(SourceKind),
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
    FocusField(TextField),
    PasteUrl,
    ResetUrl,
    ToggleBeep,
    ToggleCursor,
    ToggleReconnect,
}

struct HitItem {
    rc: D2D_RECT_F,
    radius: f32,
    action: Action,
    focusable: bool,
}

struct OpenMenuSpec {
    id: DropdownId,
    anchor: D2D_RECT_F,
    items: Vec<String>,
    selected: usize,
}

struct ToastMsg {
    text: String,
    is_error: bool,
    expires: Instant,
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
                                app.ensure_source_visible(SourceKind::PngOverlay);
                                app.sync_flags_from_sources();
                                let _ = app.config.save();
                                app.update_preview_frame();
                                app.notify("PNG overlay loaded", false);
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
    modal: Option<Modal>,
    selected_source_idx: usize,
    open_dropdown: Option<DropdownId>,
    dropdown_scroll: usize,
    dropdown_kbd_idx: usize,
    dropdown_item_count: usize,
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
    pressed: Option<Action>,
    focused: Option<Action>,
    drag: DragTarget,
    game_slider_rc: D2D_RECT_F,
    mic_slider_rc: D2D_RECT_F,
    key_visible: bool,
    active_field: Option<TextField>,
    key_buf: String,
    url_buf: String,
    caret_tick: u32,
    toast: Option<ToastMsg>,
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
    fn notify(&mut self, msg: impl Into<String>, is_error: bool) {
        self.toast = Some(ToastMsg {
            text: msg.into(),
            is_error,
            expires: Instant::now() + Duration::from_millis(2800),
        });
    }

    fn sync_text_buffers(&mut self) {
        let p = self.config.platform;
        self.key_buf = self.config.get_stream_key(p);
        self.url_buf = self.config.ingest_url(p);
    }

    fn commit_active_field(&mut self) {
        let p = self.config.platform;
        match self.active_field {
            Some(TextField::StreamKey) => {
                self.config.set_stream_key(p, &self.key_buf);
                let _ = self.config.save();
            }
            Some(TextField::IngestUrl) => {
                self.config.set_ingest_url(p, self.url_buf.clone());
                let _ = self.config.save();
            }
            None => {}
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

    fn ensure_source_visible(&mut self, kind: SourceKind) {
        if let Some(entry) = self.config.sources.iter_mut().find(|s| s.kind == kind) {
            entry.visible = true;
        } else {
            self.config.sources.push(SourceEntry {
                kind,
                visible: true,
                locked: false,
            });
        }
    }

    fn sync_flags_from_sources(&mut self) {
        let has_win = self
            .config
            .sources
            .iter()
            .any(|s| s.kind == SourceKind::WindowCapture && s.visible);
        let has_disp = self
            .config
            .sources
            .iter()
            .any(|s| s.kind == SourceKind::DisplayCapture && s.visible);
        if has_win && !has_disp {
            self.config.capture_mode = CaptureMode::Window;
        } else if has_disp && !has_win {
            self.config.capture_mode = CaptureMode::Display;
        }
        self.config.webcam_enabled = self
            .config
            .sources
            .iter()
            .any(|s| s.kind == SourceKind::WebcamPip && s.visible);
        self.config.image_overlay_enabled = self
            .config
            .sources
            .iter()
            .any(|s| s.kind == SourceKind::PngOverlay && s.visible)
            && self.config.image_overlay_path.is_some();
        if self.selected_source_idx >= self.config.sources.len() {
            self.selected_source_idx = self.config.sources.len().saturating_sub(1);
        }
    }

    fn apply_scene(&mut self, scene: ScenePreset) {
        self.config.active_scene = scene;
        match scene {
            ScenePreset::GameplayMaxFps => {
                self.config.capture_mode = CaptureMode::Display;
                self.config.sources = vec![SourceEntry {
                    kind: SourceKind::DisplayCapture,
                    visible: true,
                    locked: false,
                }];
            }
            ScenePreset::GameplayWebcam => {
                self.config.capture_mode = CaptureMode::Display;
                self.config.sources = vec![
                    SourceEntry {
                        kind: SourceKind::DisplayCapture,
                        visible: true,
                        locked: false,
                    },
                    SourceEntry {
                        kind: SourceKind::WebcamPip,
                        visible: true,
                        locked: false,
                    },
                ];
            }
            ScenePreset::FullStudio => {
                self.config.capture_mode = CaptureMode::Display;
                let mut list = vec![
                    SourceEntry {
                        kind: SourceKind::DisplayCapture,
                        visible: true,
                        locked: false,
                    },
                    SourceEntry {
                        kind: SourceKind::WebcamPip,
                        visible: true,
                        locked: false,
                    },
                ];
                if self.config.image_overlay_path.is_some() {
                    list.push(SourceEntry {
                        kind: SourceKind::PngOverlay,
                        visible: true,
                        locked: false,
                    });
                }
                self.config.sources = list;
            }
            ScenePreset::WindowFocus => {
                self.config.capture_mode = CaptureMode::Window;
                if self.config.window_title.is_none() {
                    self.config.window_title = self.windows.first().map(|w| w.title.clone());
                }
                self.config.sources = vec![SourceEntry {
                    kind: SourceKind::WindowCapture,
                    visible: true,
                    locked: false,
                }];
            }
        }
        self.sync_flags_from_sources();
        let _ = self.config.save();
        self.update_preview_frame();
        self.notify(format!("Scene: {}", scene.label()), false);
    }

    fn toggle_live(&mut self, from_hotkey: bool, out: &mut Deferred) {
        if self.engine.is_active() {
            self.engine.stop();
            if from_hotkey && self.config.beep_on_hotkey {
                play_beep(440, 90);
            }
            self.notify("Stream stopped", false);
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
                self.notify(msg.clone(), true);
                out.repaint = true;
                if !self.in_tray {
                    out.error_popup = Some(format!(
                        "{msg}\n\nCopy your Stream Key from {}, then click 'Paste Key' or press Ctrl+V.",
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
        self.notify("Connecting to stream...", false);
        self.refresh_telemetry(out);
    }

    fn toggle_rec(&mut self, out: &mut Deferred) {
        if self.engine.is_active() {
            self.engine.stop();
            self.notify("Saved Videos\\StreamFry_Test.mp4", false);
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
        self.notify("Recording local test clip...", false);
        self.refresh_telemetry(out);
    }

    fn toggle_mic_mute(&mut self, from_hotkey: bool, out: &mut Deferred) {
        self.config.mic_enabled = !self.config.mic_enabled;
        self.push_audio_atomics();
        let _ = self.config.save();
        if from_hotkey && self.config.beep_on_hotkey {
            play_beep(if self.config.mic_enabled { 740 } else { 360 }, 65);
        }
        self.notify(
            if self.config.mic_enabled {
                "Microphone unmuted"
            } else {
                "Microphone muted"
            },
            false,
        );
        out.repaint = true;
    }

    fn refresh_telemetry(&mut self, out: &mut Deferred) {
        self.telemetry = self.engine.snapshot();
        self.caret_tick = self.caret_tick.wrapping_add(1);
        if let Some(ref t) = self.toast {
            if Instant::now() >= t.expires {
                self.toast = None;
            }
        }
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

    fn adjust_volume(&mut self, is_game: bool, delta: i32) {
        let cur = if is_game {
            self.config.game_volume_pct
        } else {
            self.config.mic_volume_pct
        };
        let next = (cur as i32 + delta).clamp(0, 200) as u32;
        if is_game {
            self.config.game_volume_pct = next;
            if next > 0 {
                self.config.game_audio_enabled = true;
            }
        } else {
            self.config.mic_volume_pct = next;
            if next > 0 {
                self.config.mic_enabled = true;
            }
        }
        self.push_audio_atomics();
        let _ = self.config.save();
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

    fn push_hit(&mut self, rc: D2D_RECT_F, radius: f32, action: Action) {
        self.hits.push(HitItem {
            rc,
            radius,
            action,
            focusable: true,
        });
    }

    fn cycle_focus(&mut self, reverse: bool) {
        let focusable: Vec<Action> = self
            .hits
            .iter()
            .filter(|h| h.focusable && !matches!(h.action, Action::PickDropdown(_, _)))
            .map(|h| h.action)
            .collect();
        if focusable.is_empty() {
            return;
        }
        let next = match self.focused.and_then(|f| focusable.iter().position(|&a| a == f)) {
            Some(idx) => {
                if reverse {
                    if idx == 0 {
                        focusable.len() - 1
                    } else {
                        idx - 1
                    }
                } else {
                    (idx + 1) % focusable.len()
                }
            }
            None => 0,
        };
        self.focused = Some(focusable[next]);
    }

    fn register_dropdown(
        &mut self,
        d: &D2dRenderer,
        id: DropdownId,
        rc: D2D_RECT_F,
        items: Vec<String>,
        selected: usize,
        disabled: bool,
    ) {
        let is_open = !disabled && self.open_dropdown == Some(id);
        let hovered = !disabled && self.hover == Some(Action::ToggleDropdown(id));
        let label = items
            .get(selected)
            .cloned()
            .unwrap_or_else(|| "Select...".into());
        d.dropdown_trigger(rc, &label, is_open, hovered, disabled);
        if !disabled {
            self.push_hit(rc, 8.0, Action::ToggleDropdown(id));
            if is_open {
                self.dropdown_item_count = items.len();
                self.pending_menu = Some(OpenMenuSpec {
                    id,
                    anchor: rc,
                    items,
                    selected,
                });
            }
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
            let mut cursor_kind: u8 = 0; // 0=arrow, 1=hand, 2=ibeam

            APP.with(|c| {
                if let Ok(mut b) = c.try_borrow_mut() {
                    if let Some(app) = b.as_mut() {
                        let (dx, dy) = app.px_to_dip(px, py);
                        if app.drag != DragTarget::None {
                            app.update_slider_from_dip_x(dx);
                            repaint = true;
                            cursor_kind = 1;
                        } else {
                            let h = app.hit_test(dx, dy);
                            cursor_kind = match h {
                                Some(Action::FocusField(_)) => 2,
                                Some(Action::CloseModalScrim) | Some(Action::ModalNoop) | None => 0,
                                Some(_) => 1,
                            };
                            if app.hover != h {
                                app.hover = h;
                                repaint = true;
                            }
                        }
                    }
                }
            });

            let cur_id = match cursor_kind {
                2 => IDC_IBEAM,
                1 => IDC_HAND,
                _ => IDC_ARROW,
            };
            if let Ok(cur) = LoadCursorW(None, cur_id) {
                let _ = SetCursor(cur);
            }
            if repaint {
                let _ = InvalidateRect(hwnd, None, false);
            }
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            let delta = ((wparam.0 >> 16) & 0xFFFF) as i16;
            let step = if delta > 0 { 1i32 } else { -1i32 };
            let mut repaint = false;

            APP.with(|c| {
                if let Ok(mut b) = c.try_borrow_mut() {
                    if let Some(app) = b.as_mut() {
                        if app.open_dropdown.is_some()
                            && app.dropdown_item_count > MAX_VISIBLE_DROPDOWN_ROWS
                        {
                            let max_scroll =
                                app.dropdown_item_count.saturating_sub(MAX_VISIBLE_DROPDOWN_ROWS);
                            if step < 0 {
                                app.dropdown_scroll = (app.dropdown_scroll + 1).min(max_scroll);
                            } else {
                                app.dropdown_scroll = app.dropdown_scroll.saturating_sub(1);
                            }
                            repaint = true;
                        } else if app.hover == Some(Action::GameSlider) {
                            app.adjust_volume(true, step * 5);
                            repaint = true;
                        } else if app.hover == Some(Action::MicSlider) {
                            app.adjust_volume(false, step * 5);
                            repaint = true;
                        }
                    }
                }
            });

            if repaint {
                let _ = InvalidateRect(hwnd, None, false);
            }
            LRESULT(0)
        }
        WM_CHAR => {
            let ch_u32 = wparam.0 as u32;
            let mut repaint = false;
            APP.with(|c| {
                if let Ok(mut b) = c.try_borrow_mut() {
                    if let Some(app) = b.as_mut() {
                        if let Some(field) = app.active_field {
                            if let Some(ch) = char::from_u32(ch_u32) {
                                // Ignore control chars & whitespace inside keys/URLs
                                if !ch.is_control() && !ch.is_whitespace() {
                                    match field {
                                        TextField::StreamKey => {
                                            if app.key_buf.len() < 256 {
                                                app.key_buf.push(ch);
                                                let p = app.config.platform;
                                                app.config.set_stream_key(p, &app.key_buf);
                                                let _ = app.config.save();
                                            }
                                        }
                                        TextField::IngestUrl => {
                                            if app.url_buf.len() < 512 {
                                                app.url_buf.push(ch);
                                                let p = app.config.platform;
                                                app.config.set_ingest_url(p, app.url_buf.clone());
                                                let _ = app.config.save();
                                            }
                                        }
                                    }
                                    app.caret_tick = 0;
                                    repaint = true;
                                }
                            }
                        }
                    }
                }
            });
            if repaint {
                let _ = InvalidateRect(hwnd, None, false);
            }
            LRESULT(0)
        }
        WM_KEYDOWN => {
            let vk = wparam.0 as u16;
            let ctrl = (GetKeyState(VK_CONTROL.0 as i32) as u16 & 0x8000) != 0;
            let shift = (GetKeyState(VK_SHIFT.0 as i32) as u16 & 0x8000) != 0;
            let mut out = Deferred::default();

            APP.with(|c| {
                if let Ok(mut b) = c.try_borrow_mut() {
                    if let Some(app) = b.as_mut() {
                        // Active text input handling first
                        if let Some(field) = app.active_field {
                            if vk == VK_ESCAPE.0 || vk == VK_RETURN.0 {
                                app.commit_active_field();
                                app.active_field = None;
                                app.notify(
                                    match field {
                                        TextField::StreamKey => "Stream key saved",
                                        TextField::IngestUrl => "Server URL saved",
                                    },
                                    false,
                                );
                                out.repaint = true;
                            } else if vk == VK_BACK.0 || vk == VK_DELETE.0 {
                                match field {
                                    TextField::StreamKey => {
                                        if ctrl {
                                            app.key_buf.clear();
                                        } else {
                                            app.key_buf.pop();
                                        }
                                        let p = app.config.platform;
                                        app.config.set_stream_key(p, &app.key_buf);
                                        let _ = app.config.save();
                                    }
                                    TextField::IngestUrl => {
                                        if ctrl {
                                            app.url_buf.clear();
                                        } else {
                                            app.url_buf.pop();
                                        }
                                        let p = app.config.platform;
                                        app.config.set_ingest_url(p, app.url_buf.clone());
                                        let _ = app.config.save();
                                    }
                                }
                                app.caret_tick = 0;
                                out.repaint = true;
                            } else if ctrl && (vk == b'V' as u16) {
                                let mut dummy = false;
                                let paste_act = match field {
                                    TextField::StreamKey => Action::PasteKey,
                                    TextField::IngestUrl => Action::PasteUrl,
                                };
                                handle_action(hwnd, app, paste_act, 0.0, &mut out, &mut dummy);
                            } else if vk == VK_TAB.0 {
                                app.commit_active_field();
                                app.active_field = None;
                                app.cycle_focus(shift);
                                out.repaint = true;
                            }
                            return;
                        }

                        if vk == VK_ESCAPE.0 {
                            if app.open_dropdown.is_some() {
                                app.open_dropdown = None;
                                out.repaint = true;
                            } else if app.modal.is_some() {
                                app.modal = None;
                                out.repaint = true;
                            } else if app.focused.is_some() {
                                app.focused = None;
                                out.repaint = true;
                            }
                        } else if ctrl && (vk == b'V' as u16) && app.tab == NavTab::Settings {
                            let mut dummy = false;
                            handle_action(hwnd, app, Action::PasteKey, 0.0, &mut out, &mut dummy);
                        } else if vk == VK_TAB.0 {
                            app.open_dropdown = None;
                            app.cycle_focus(shift);
                            out.repaint = true;
                        } else if let Some(dd_id) = app.open_dropdown {
                            if vk == VK_DOWN.0 && app.dropdown_item_count > 0 {
                                app.dropdown_kbd_idx =
                                    (app.dropdown_kbd_idx + 1) % app.dropdown_item_count;
                                if app.dropdown_kbd_idx
                                    >= app.dropdown_scroll + MAX_VISIBLE_DROPDOWN_ROWS
                                {
                                    app.dropdown_scroll = app
                                        .dropdown_kbd_idx
                                        .saturating_sub(MAX_VISIBLE_DROPDOWN_ROWS - 1);
                                } else if app.dropdown_kbd_idx < app.dropdown_scroll {
                                    app.dropdown_scroll = app.dropdown_kbd_idx;
                                }
                                out.repaint = true;
                            } else if vk == VK_UP.0 && app.dropdown_item_count > 0 {
                                app.dropdown_kbd_idx = if app.dropdown_kbd_idx == 0 {
                                    app.dropdown_item_count - 1
                                } else {
                                    app.dropdown_kbd_idx - 1
                                };
                                if app.dropdown_kbd_idx < app.dropdown_scroll {
                                    app.dropdown_scroll = app.dropdown_kbd_idx;
                                } else if app.dropdown_kbd_idx
                                    >= app.dropdown_scroll + MAX_VISIBLE_DROPDOWN_ROWS
                                {
                                    app.dropdown_scroll = app
                                        .dropdown_kbd_idx
                                        .saturating_sub(MAX_VISIBLE_DROPDOWN_ROWS - 1);
                                }
                                out.repaint = true;
                            } else if vk == VK_RETURN.0 || vk == VK_SPACE.0 {
                                let idx = app.dropdown_kbd_idx;
                                let mut dummy = false;
                                handle_action(
                                    hwnd,
                                    app,
                                    Action::PickDropdown(dd_id, idx),
                                    0.0,
                                    &mut out,
                                    &mut dummy,
                                );
                            }
                        } else if let Some(f_act) = app.focused {
                            if (vk == VK_LEFT.0 || vk == VK_DOWN.0)
                                && matches!(f_act, Action::GameSlider | Action::MicSlider)
                            {
                                app.adjust_volume(f_act == Action::GameSlider, -5);
                                out.repaint = true;
                            } else if (vk == VK_RIGHT.0 || vk == VK_UP.0)
                                && matches!(f_act, Action::GameSlider | Action::MicSlider)
                            {
                                app.adjust_volume(f_act == Action::GameSlider, 5);
                                out.repaint = true;
                            } else if vk == VK_RETURN.0 || vk == VK_SPACE.0 {
                                let mut dummy = false;
                                handle_action(hwnd, app, f_act, 0.0, &mut out, &mut dummy);
                            }
                        }
                    }
                }
            });

            out.apply(hwnd);
            LRESULT(0)
        }
        WM_LBUTTONDBLCLK => {
            let px = (lparam.0 & 0xFFFF) as i16 as i32;
            let py = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            let mut out = Deferred::default();
            APP.with(|c| {
                if let Ok(mut b) = c.try_borrow_mut() {
                    if let Some(app) = b.as_mut() {
                        let (dx, dy) = app.px_to_dip(px, py);
                        if let Some(Action::SelectSourceRow(idx)) = app.hit_test(dx, dy) {
                            if let Some(entry) = app.config.sources.get(idx) {
                                let kind = entry.kind;
                                let mut dummy = false;
                                handle_action(
                                    hwnd,
                                    app,
                                    Action::OpenSourceSettings(kind),
                                    dx,
                                    &mut out,
                                    &mut dummy,
                                );
                            }
                        }
                    }
                }
            });
            out.apply(hwnd);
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
                        app.focused = None;
                        if let Some(act) = app.hit_test(dx, dy) {
                            if !matches!(act, Action::FocusField(_)) && app.active_field.is_some() {
                                app.commit_active_field();
                                app.active_field = None;
                            }
                            app.pressed = Some(act);
                            handle_action(hwnd, app, act, dx, &mut out, &mut start_drag);
                        } else {
                            if app.active_field.is_some() {
                                app.commit_active_field();
                                app.active_field = None;
                                out.repaint = true;
                            }
                            if app.open_dropdown.is_some() {
                                app.open_dropdown = None;
                                out.repaint = true;
                            }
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
            let mut repaint = false;
            APP.with(|c| {
                if let Ok(mut b) = c.try_borrow_mut() {
                    if let Some(app) = b.as_mut() {
                        if app.pressed.take().is_some() {
                            repaint = true;
                        }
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
            if repaint {
                let _ = InvalidateRect(hwnd, None, false);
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
                            let show_preview = app.tab == NavTab::Studio
                                || matches!(app.modal, Some(Modal::SourceSettings(_)));
                            if app.config.preview_enabled && !app.in_tray && show_preview {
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
    if config.sources.is_empty() {
        config.sources.push(SourceEntry {
            kind: match config.capture_mode {
                CaptureMode::Display => SourceKind::DisplayCapture,
                CaptureMode::Window => SourceKind::WindowCapture,
            },
            visible: true,
            locked: false,
        });
        if config.webcam_enabled {
            config.sources.push(SourceEntry {
                kind: SourceKind::WebcamPip,
                visible: true,
                locked: false,
            });
        }
        if config.image_overlay_enabled {
            config.sources.push(SourceEntry {
                kind: SourceKind::PngOverlay,
                visible: true,
                locked: false,
            });
        }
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

    let init_key = config.get_stream_key(config.platform);
    let init_url = config.ingest_url(config.platform);
    let app = App {
        dpi,
        d2d,
        preview_label_font,
        icon_ready,
        icon_live,
        icon_test,
        tab: NavTab::Studio,
        modal: None,
        selected_source_idx: 0,
        open_dropdown: None,
        dropdown_scroll: 0,
        dropdown_kbd_idx: 0,
        dropdown_item_count: 0,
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
        pressed: None,
        focused: None,
        drag: DragTarget::None,
        game_slider_rc: rect_f(0.0, 0.0, 0.0, 0.0),
        mic_slider_rc: rect_f(0.0, 0.0, 0.0, 0.0),
        key_visible: false,
        active_field: None,
        key_buf: init_key,
        url_buf: init_url,
        caret_tick: 0,
        toast: None,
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
    if !matches!(act, Action::ToggleDropdown(_) | Action::PickDropdown(_, _)) {
        app.open_dropdown = None;
    }

    match act {
        Action::ToggleDropdown(id) => {
            if app.open_dropdown == Some(id) {
                app.open_dropdown = None;
            } else {
                if id == DropdownId::WindowTarget {
                    app.windows = list_capturable_windows(hwnd);
                }
                app.dropdown_scroll = 0;
                app.dropdown_kbd_idx = 0;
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
                        app.ensure_source_visible(SourceKind::DisplayCapture);
                        CaptureMode::Display
                    } else {
                        app.windows = list_capturable_windows(hwnd);
                        if app.config.window_title.is_none() {
                            app.config.window_title = app.windows.first().map(|w| w.title.clone());
                        }
                        app.ensure_source_visible(SourceKind::WindowCapture);
                        CaptureMode::Window
                    };
                }
                DropdownId::DisplayTarget => {
                    app.config.display_index = idx as u32;
                    app.config.capture_mode = CaptureMode::Display;
                }
                DropdownId::WindowTarget => {
                    if let Some(w) = app.windows.get(idx) {
                        app.config.window_title = Some(w.title.clone());
                        app.config.capture_mode = CaptureMode::Window;
                    }
                }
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
                    app.sync_text_buffers();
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
        Action::OpenAddSource => {
            app.modal = Some(Modal::AddSource);
            app.open_dropdown = None;
            out.repaint = true;
        }
        Action::CloseModal | Action::CloseModalScrim => {
            app.modal = None;
            app.open_dropdown = None;
            out.repaint = true;
        }
        Action::ModalNoop => {
            out.repaint = true;
        }
        Action::AddSourceKind(kind) => {
            let already = app.config.sources.iter().position(|s| s.kind == kind);
            let idx = if let Some(pos) = already {
                app.config.sources[pos].visible = true;
                pos
            } else {
                app.config.sources.push(SourceEntry {
                    kind,
                    visible: true,
                    locked: false,
                });
                app.config.sources.len() - 1
            };
            app.selected_source_idx = idx;
            match kind {
                SourceKind::DisplayCapture => {
                    app.config.capture_mode = CaptureMode::Display;
                }
                SourceKind::WindowCapture => {
                    app.config.capture_mode = CaptureMode::Window;
                    app.windows = list_capturable_windows(hwnd);
                    let valid = app
                        .config
                        .window_title
                        .as_deref()
                        .map(|t| app.windows.iter().any(|w| w.title == t))
                        .unwrap_or(false);
                    if !valid {
                        app.config.window_title = app.windows.first().map(|w| w.title.clone());
                    }
                }
                SourceKind::WebcamPip => {
                    app.config.webcam_enabled = true;
                }
                SourceKind::PngOverlay => {
                    if app.config.image_overlay_path.is_some() {
                        app.config.image_overlay_enabled = true;
                    }
                }
            }
            app.sync_flags_from_sources();
            let _ = app.config.save();
            app.update_preview_frame();
            app.modal = Some(Modal::SourceSettings(kind));
            app.notify(
                if already.is_some() {
                    format!("Opened {} settings", kind.label())
                } else {
                    format!("Added {}", kind.label())
                },
                false,
            );
            out.repaint = true;
        }
        Action::SelectSourceRow(idx) => {
            if let Some(entry) = app.config.sources.get(idx) {
                app.selected_source_idx = idx;
                match entry.kind {
                    SourceKind::DisplayCapture if entry.visible => {
                        app.config.capture_mode = CaptureMode::Display;
                        let _ = app.config.save();
                        app.update_preview_frame();
                    }
                    SourceKind::WindowCapture if entry.visible => {
                        app.config.capture_mode = CaptureMode::Window;
                        let _ = app.config.save();
                        app.update_preview_frame();
                    }
                    _ => {}
                }
            }
            out.repaint = true;
        }
        Action::ToggleSourceLock(idx) => {
            if let Some(entry) = app.config.sources.get_mut(idx) {
                entry.locked = !entry.locked;
                let msg = if entry.locked {
                    format!("{} locked", entry.kind.label())
                } else {
                    format!("{} unlocked", entry.kind.label())
                };
                let _ = app.config.save();
                app.notify(msg, false);
            }
            out.repaint = true;
        }
        Action::ToggleSourceVisible(idx) => {
            if let Some(entry) = app.config.sources.get_mut(idx) {
                if entry.locked {
                    app.notify("Unlock source first to change visibility", true);
                } else {
                    entry.visible = !entry.visible;
                    let kind = entry.kind;
                    let vis = entry.visible;
                    if vis {
                        match kind {
                            SourceKind::DisplayCapture => {
                                app.config.capture_mode = CaptureMode::Display;
                            }
                            SourceKind::WindowCapture => {
                                app.config.capture_mode = CaptureMode::Window;
                                app.windows = list_capturable_windows(hwnd);
                                if app.config.window_title.is_none() {
                                    app.config.window_title =
                                        app.windows.first().map(|w| w.title.clone());
                                }
                            }
                            SourceKind::PngOverlay => {
                                if app.config.image_overlay_path.is_none() {
                                    out.browse_png = true;
                                }
                            }
                            SourceKind::WebcamPip => {}
                        }
                    }
                    app.sync_flags_from_sources();
                    let _ = app.config.save();
                    app.update_preview_frame();
                }
            }
            out.repaint = true;
        }
        Action::RemoveSource(idx) => {
            if let Some(entry) = app.config.sources.get(idx).cloned() {
                if entry.locked {
                    app.notify("Unlock source first to delete", true);
                } else {
                    app.config.sources.remove(idx);
                    app.sync_flags_from_sources();
                    let _ = app.config.save();
                    app.update_preview_frame();
                    app.notify(format!("Removed {}", entry.kind.label()), false);
                }
            }
            out.repaint = true;
        }
        Action::OpenSourceSettings(kind) => {
            if kind == SourceKind::WindowCapture {
                app.windows = list_capturable_windows(hwnd);
                let valid = app
                    .config
                    .window_title
                    .as_deref()
                    .map(|t| app.windows.iter().any(|w| w.title == t))
                    .unwrap_or(false);
                if !valid {
                    app.config.window_title = app.windows.first().map(|w| w.title.clone());
                }
                app.config.capture_mode = CaptureMode::Window;
            } else if kind == SourceKind::DisplayCapture {
                app.config.capture_mode = CaptureMode::Display;
            }
            app.update_preview_frame();
            app.modal = Some(Modal::SourceSettings(kind));
            out.repaint = true;
        }
        Action::Nav(tab) => {
            app.commit_active_field();
            app.active_field = None;
            app.modal = None;
            app.tab = tab;
            app.focused = None;
            if tab == NavTab::Sources {
                app.windows = list_capturable_windows(hwnd);
            } else if tab == NavTab::Settings {
                app.sync_text_buffers();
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
        Action::RefreshWindows => {
            app.windows = list_capturable_windows(hwnd);
            app.notify(format!("Found {} open windows", app.windows.len()), false);
            out.repaint = true;
        }
        Action::ToggleWebcam => {
            app.config.webcam_enabled = !app.config.webcam_enabled;
            if app.config.webcam_enabled {
                app.ensure_source_visible(SourceKind::WebcamPip);
            } else if let Some(s) = app
                .config
                .sources
                .iter_mut()
                .find(|s| s.kind == SourceKind::WebcamPip)
            {
                s.visible = false;
            }
            let _ = app.config.save();
            app.update_preview_frame();
            out.repaint = true;
        }
        Action::ToggleImage => {
            if app.config.image_overlay_path.is_none() && !app.config.image_overlay_enabled {
                out.browse_png = true;
            } else {
                app.config.image_overlay_enabled = !app.config.image_overlay_enabled;
                if app.config.image_overlay_enabled {
                    app.ensure_source_visible(SourceKind::PngOverlay);
                } else if let Some(s) = app
                    .config
                    .sources
                    .iter_mut()
                    .find(|s| s.kind == SourceKind::PngOverlay)
                {
                    s.visible = false;
                }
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
            app.notify("PNG overlay cleared", false);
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
        Action::FocusField(field) => {
            app.sync_text_buffers();
            app.active_field = Some(field);
            app.caret_tick = 0;
            out.repaint = true;
        }
        Action::PasteKey => {
            if let Some(clip) = read_clipboard_text(hwnd) {
                let trimmed = clip.trim();
                if !trimmed.is_empty() {
                    let p = app.config.platform;
                    app.key_buf = trimmed.to_string();
                    app.config.set_stream_key(p, trimmed);
                    let _ = app.config.save();
                    app.notify("Stream key saved", false);
                } else {
                    app.notify("Clipboard is empty", true);
                }
            } else {
                app.notify("Nothing on clipboard", true);
            }
            out.repaint = true;
        }
        Action::ToggleShowKey => {
            app.key_visible = !app.key_visible;
            out.repaint = true;
        }
        Action::ClearKey => {
            let p = app.config.platform;
            app.key_buf.clear();
            app.config.set_stream_key(p, "");
            let _ = app.config.save();
            app.notify("Stream key cleared", false);
            out.repaint = true;
        }
        Action::PasteUrl => {
            if let Some(clip) = read_clipboard_text(hwnd) {
                let trimmed = clip.trim();
                if trimmed.starts_with("rtmp://") || trimmed.starts_with("rtmps://") {
                    let p = app.config.platform;
                    app.url_buf = trimmed.to_string();
                    app.config.set_ingest_url(p, trimmed.to_string());
                    let _ = app.config.save();
                    app.notify("Server URL saved", false);
                } else {
                    app.notify("URL must start with rtmp:// or rtmps://", true);
                }
            }
            out.repaint = true;
        }
        Action::ResetUrl => {
            let p = app.config.platform;
            let def = p.default_ingest_url().to_string();
            app.url_buf = def.clone();
            app.config.set_ingest_url(p, def);
            let _ = app.config.save();
            app.notify("Server URL reset", false);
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

        // Modal overlay (Add Source / Settings for Source) blocks background hits cleanly
        if let Some(modal) = app.modal {
            app.hits.clear();
            app.pending_menu = None;
            draw_modal_overlay(app, d, modal);
        }

        // Crisp 2px WCAG 2.2 focus ring for keyboard navigation
        if let Some(f_act) = app.focused {
            if let Some(hit) = app.hits.iter().find(|h| h.action == f_act) {
                d.focus_ring(hit.rc, hit.radius);
            }
        }

        // Floating dropdown popover on top of all content & modals
        if let Some(menu) = app.pending_menu.take() {
            draw_dropdown_popover(app, d, &menu);
        }

        // Floating confirmation toast (auto-expires cleanly)
        if let Some(ref toast) = app.toast {
            draw_toast(d, toast);
        }

        let _ = d.rt.EndDraw(None, None);
    });

    let _ = EndPaint(hwnd, &ps);
}

fn draw_source_kind_icon(
    d: &D2dRenderer,
    kind: SourceKind,
    x: f32,
    y: f32,
    col: windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F,
) {
    match kind {
        SourceKind::DisplayCapture => d.icon_monitor(x, y, col),
        SourceKind::WindowCapture => d.icon_window(x, y, col),
        SourceKind::WebcamPip => d.icon_camera(x, y, col),
        SourceKind::PngOverlay => d.icon_image(x, y, col),
    }
}

fn source_row_detail(app: &App, kind: SourceKind) -> String {
    match kind {
        SourceKind::DisplayCapture => app.hardware.display_by_index(app.config.display_index).name,
        SourceKind::WindowCapture => {
            if let Some(title) = app.config.window_title.as_deref() {
                if let Some(w) = app.windows.iter().find(|w| w.title == title) {
                    w.display_label()
                } else {
                    title.to_string()
                }
            } else {
                "Select window".into()
            }
        }
        SourceKind::WebcamPip => app
            .config
            .webcam_name
            .clone()
            .unwrap_or_else(|| "No camera".into()),
        SourceKind::PngOverlay => app
            .config
            .image_overlay_path
            .as_deref()
            .and_then(|p| Path::new(p).file_name().and_then(|n| n.to_str()))
            .map(|s| s.to_string())
            .unwrap_or_else(|| "No PNG".into()),
    }
}

fn draw_modal_overlay(app: &mut App, d: &D2dRenderer, modal: Modal) {
    // Dark modal scrim covering the whole window
    let full = rect_f(0.0, 0.0, CLIENT_W, CLIENT_H);
    d.fill_rect(full, rgba(0x00, 0x00, 0x00, 0.68));
    app.hits.push(HitItem {
        rc: full,
        radius: 0.0,
        action: Action::CloseModalScrim,
        focusable: false,
    });

    match modal {
        Modal::AddSource => draw_add_source_modal(app, d),
        Modal::SourceSettings(kind) => draw_source_settings_modal(app, d, kind),
    }
}

fn draw_add_source_modal(app: &mut App, d: &D2dRenderer) {
    let m = rect_f(230.0, 148.0, 810.0, 516.0);
    d.popover_shadow(m, 14.0);
    d.card(m, 14.0, C_CARD, C_BORDER_STRONG);
    app.hits.push(HitItem {
        rc: m,
        radius: 14.0,
        action: Action::ModalNoop,
        focusable: false,
    });

    // Header
    d.text_left(
        "Add Source",
        rect_f(m.left + 24.0, m.top + 14.0, m.left + 320.0, m.top + 38.0),
        &d.fmt_card_title,
        C_TEXT,
    );
    d.text_left(
        "Choose a capture or overlay source to add to your scene",
        rect_f(m.left + 24.0, m.top + 36.0, m.right - 72.0, m.top + 54.0),
        &d.fmt_micro,
        C_TEXT_MUTED,
    );
    let close_rc = rect_f(m.right - 46.0, m.top + 16.0, m.right - 18.0, m.top + 44.0);
    let close_hov = app.hover == Some(Action::CloseModal);
    if close_hov {
        d.fill_rounded(close_rc, 7.0, C_ELEVATED);
    }
    d.icon_close(
        (close_rc.left + close_rc.right) * 0.5,
        (close_rc.top + close_rc.bottom) * 0.5,
        if close_hov { C_TEXT } else { C_TEXT_SEC },
    );
    app.push_hit(close_rc, 7.0, Action::CloseModal);

    d.line(m.left, m.top + 62.0, m.right, m.top + 62.0, C_BORDER, 1.0);

    d.text_left(
        "Capture & Overlay Sources",
        rect_f(m.left + 24.0, m.top + 74.0, m.left + 300.0, m.top + 92.0),
        &d.fmt_micro,
        C_TEXT_MUTED,
    );

    let card_w = 258.0;
    let card_h = 86.0;
    let gap_x = 16.0;
    let gap_y = 14.0;
    for (i, kind) in SourceKind::ALL.iter().copied().enumerate() {
        let col = (i % 2) as f32;
        let row = (i / 2) as f32;
        let x0 = m.left + 24.0 + col * (card_w + gap_x);
        let y0 = m.top + 100.0 + row * (card_h + gap_y);
        let rc = rect_f(x0, y0, x0 + card_w, y0 + card_h);

        let added = app.config.sources.iter().any(|s| s.kind == kind);
        let hov = app.hover == Some(Action::AddSourceKind(kind));
        let prs = app.pressed == Some(Action::AddSourceKind(kind));

        d.card(
            rc,
            10.0,
            if prs {
                C_PRESSED
            } else if hov {
                C_ELEVATED
            } else {
                C_CARD_INNER
            },
            if hov { C_TEXT_SEC } else { C_BORDER },
        );

        let ibox = rect_f(rc.left + 14.0, rc.top + 14.0, rc.left + 46.0, rc.top + 46.0);
        d.card(ibox, 8.0, C_CARD, C_BORDER);
        draw_source_kind_icon(
            d,
            kind,
            ibox.left + 9.25,
            ibox.top + 9.25,
            if hov || added { C_TEXT } else { C_TEXT_SEC },
        );

        d.text_left(
            kind.label(),
            rect_f(rc.left + 58.0, rc.top + 16.0, rc.right - 68.0, rc.top + 42.0),
            &d.fmt_body_med,
            C_TEXT,
        );
        if added {
            d.badge_pill(
                rect_f(rc.right - 64.0, rc.top + 19.0, rc.right - 12.0, rc.top + 39.0),
                "Added",
                C_GREEN_BG,
                C_GREEN,
                None,
            );
        }
        d.text_left(
            kind.description(),
            rect_f(rc.left + 14.0, rc.top + 54.0, rc.right - 14.0, rc.bottom - 10.0),
            &d.fmt_micro,
            C_TEXT_MUTED,
        );
        app.push_hit(rc, 10.0, Action::AddSourceKind(kind));
    }

    // Footer
    d.line(m.left, m.bottom - 58.0, m.right, m.bottom - 58.0, C_BORDER, 1.0);
    d.text_left(
        "Hover any source in Studio to lock, hide, delete, or open settings",
        rect_f(m.left + 24.0, m.bottom - 44.0, m.right - 120.0, m.bottom - 14.0),
        &d.fmt_micro,
        C_TEXT_MUTED,
    );
    let done_rc = rect_f(m.right - 104.0, m.bottom - 44.0, m.right - 24.0, m.bottom - 12.0);
    d.card(
        done_rc,
        8.0,
        if app.hover == Some(Action::CloseModal) { C_ELEVATED } else { C_CARD_INNER },
        C_BORDER_STRONG,
    );
    d.text_center("Close", done_rc, &d.fmt_small_med, C_TEXT);
    app.push_hit(done_rc, 8.0, Action::CloseModal);
}

fn draw_source_settings_modal(app: &mut App, d: &D2dRenderer, kind: SourceKind) {
    let m = rect_f(230.0, 74.0, 810.0, 590.0);
    d.popover_shadow(m, 14.0);
    d.card(m, 14.0, C_CARD, C_BORDER_STRONG);
    app.hits.push(HitItem {
        rc: m,
        radius: 14.0,
        action: Action::ModalNoop,
        focusable: false,
    });

    // Header
    draw_source_kind_icon(d, kind, m.left + 22.0, m.top + 20.0, C_TEXT);
    d.text_left(
        &format!("Settings for {}", kind.label()),
        rect_f(m.left + 46.0, m.top + 12.0, m.right - 64.0, m.top + 42.0),
        &d.fmt_card_title,
        C_TEXT,
    );
    let close_rc = rect_f(m.right - 46.0, m.top + 13.0, m.right - 18.0, m.top + 41.0);
    let close_hov = app.hover == Some(Action::CloseModal);
    if close_hov {
        d.fill_rounded(close_rc, 7.0, C_ELEVATED);
    }
    d.icon_close(
        (close_rc.left + close_rc.right) * 0.5,
        (close_rc.top + close_rc.bottom) * 0.5,
        if close_hov { C_TEXT } else { C_TEXT_SEC },
    );
    app.push_hit(close_rc, 7.0, Action::CloseModal);
    d.line(m.left, m.top + 52.0, m.right, m.top + 52.0, C_BORDER, 1.0);

    // Live 16:9 mini preview (320 x 180) centered in inset well
    let well = rect_f(m.left + 24.0, m.top + 66.0, m.right - 24.0, m.top + 262.0);
    d.card(well, 10.0, C_CARD_INNER, C_BORDER);
    let mini = rect_f(360.0, well.top + 8.0, 680.0, well.top + 188.0);
    if app.config.preview_enabled {
        d.draw_preview(mini);
        d.stroke_rounded(mini, 4.0, C_BORDER, 1.0);
    } else {
        d.text_center("Preview paused", well, &d.fmt_small, C_TEXT_MUTED);
    }

    // Two-column property sheet (right-aligned label | crisp control)
    let lbl_l = m.left + 20.0;
    let lbl_r = m.left + 150.0;
    let ctl_l = m.left + 166.0;
    let ctl_r = m.right - 24.0;
    let r1_y = m.top + 280.0;
    let r2_y = r1_y + 52.0;
    let r3_y = r2_y + 52.0;

    match kind {
        SourceKind::WindowCapture => {
            d.text_right("Window", rect_f(lbl_l, r1_y, lbl_r, r1_y + 38.0), &d.fmt_small, C_TEXT_SEC);
            let win_items: Vec<String> = if app.windows.is_empty() {
                vec!["No open windows found".into()]
            } else {
                app.windows.iter().map(|w| w.display_label()).collect()
            };
            let win_sel = app
                .config
                .window_title
                .as_deref()
                .and_then(|t| app.windows.iter().position(|w| w.title == t))
                .unwrap_or(0);
            app.register_dropdown(
                d,
                DropdownId::WindowTarget,
                rect_f(ctl_l, r1_y, ctl_r - 82.0, r1_y + 38.0),
                win_items,
                win_sel,
                false,
            );
            let ref_rc = rect_f(ctl_r - 74.0, r1_y, ctl_r, r1_y + 38.0);
            d.card(
                ref_rc,
                8.0,
                if app.hover == Some(Action::RefreshWindows) { C_ELEVATED } else { C_CARD_INNER },
                C_BORDER_STRONG,
            );
            d.text_center("Refresh", ref_rc, &d.fmt_small_med, C_TEXT);
            app.push_hit(ref_rc, 8.0, Action::RefreshWindows);

            d.text_right("Capture Cursor", rect_f(lbl_l, r2_y, lbl_r, r2_y + 38.0), &d.fmt_small, C_TEXT_SEC);
            let cur_rc = rect_f(ctl_l, r2_y, ctl_r, r2_y + 38.0);
            let cur_hov = app.hover == Some(Action::ToggleCursor);
            d.card(cur_rc, 8.0, if cur_hov { C_HOVER } else { C_CARD_INNER }, C_BORDER);
            d.text_left(
                "Show mouse cursor in captured window",
                rect_f(cur_rc.left + 12.0, cur_rc.top, cur_rc.right - 56.0, cur_rc.bottom),
                &d.fmt_small,
                C_TEXT_SEC,
            );
            d.toggle_switch(
                rect_f(cur_rc.right - 48.0, cur_rc.top + 9.0, cur_rc.right - 12.0, cur_rc.top + 29.0),
                app.config.draw_mouse,
                cur_hov,
            );
            app.push_hit(cur_rc, 8.0, Action::ToggleCursor);

            d.text_left(
                "Tip: Game audio is mixed automatically via WASAPI Loopback.",
                rect_f(ctl_l, r3_y, ctl_r, r3_y + 34.0),
                &d.fmt_micro,
                C_TEXT_MUTED,
            );
        }
        SourceKind::DisplayCapture => {
            d.text_right("Display", rect_f(lbl_l, r1_y, lbl_r, r1_y + 38.0), &d.fmt_small, C_TEXT_SEC);
            let disps: Vec<String> = app.hardware.displays.iter().map(|x| x.name.clone()).collect();
            let d_sel = (app.config.display_index as usize).min(disps.len().saturating_sub(1));
            app.register_dropdown(
                d,
                DropdownId::DisplayTarget,
                rect_f(ctl_l, r1_y, ctl_r, r1_y + 38.0),
                disps,
                d_sel,
                false,
            );

            d.text_right("Aspect Ratio", rect_f(lbl_l, r2_y, lbl_r, r2_y + 38.0), &d.fmt_small, C_TEXT_SEC);
            let asps: Vec<String> = AspectMode::ALL.iter().map(|a| a.label().into()).collect();
            let a_sel = AspectMode::ALL
                .iter()
                .position(|&a| a == app.config.aspect_mode)
                .unwrap_or(0);
            app.register_dropdown(
                d,
                DropdownId::Aspect,
                rect_f(ctl_l, r2_y, ctl_r, r2_y + 38.0),
                asps,
                a_sel,
                false,
            );

            d.text_right("Capture Cursor", rect_f(lbl_l, r3_y, lbl_r, r3_y + 38.0), &d.fmt_small, C_TEXT_SEC);
            let cur_rc = rect_f(ctl_l, r3_y, ctl_r, r3_y + 38.0);
            let cur_hov = app.hover == Some(Action::ToggleCursor);
            d.card(cur_rc, 8.0, if cur_hov { C_HOVER } else { C_CARD_INNER }, C_BORDER);
            d.text_left(
                "Show mouse cursor on captured monitor",
                rect_f(cur_rc.left + 12.0, cur_rc.top, cur_rc.right - 56.0, cur_rc.bottom),
                &d.fmt_small,
                C_TEXT_SEC,
            );
            d.toggle_switch(
                rect_f(cur_rc.right - 48.0, cur_rc.top + 9.0, cur_rc.right - 12.0, cur_rc.top + 29.0),
                app.config.draw_mouse,
                cur_hov,
            );
            app.push_hit(cur_rc, 8.0, Action::ToggleCursor);
        }
        SourceKind::WebcamPip => {
            d.text_right("Camera", rect_f(lbl_l, r1_y, lbl_r, r1_y + 38.0), &d.fmt_small, C_TEXT_SEC);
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
                rect_f(ctl_l, r1_y, ctl_r, r1_y + 38.0),
                cams,
                cam_sel,
                false,
            );

            d.text_right("Placement", rect_f(lbl_l, r2_y, lbl_r, r2_y + 38.0), &d.fmt_small, C_TEXT_SEC);
            let corners: Vec<String> = OverlayCorner::PIP_CORNERS
                .iter()
                .map(|c| c.label().into())
                .collect();
            let c_sel = OverlayCorner::PIP_CORNERS
                .iter()
                .position(|&c| c == app.config.webcam_corner)
                .unwrap_or(0);
            app.register_dropdown(
                d,
                DropdownId::WebcamCorner,
                rect_f(ctl_l, r2_y, ctl_r, r2_y + 38.0),
                corners,
                c_sel,
                false,
            );

            d.text_right("Size", rect_f(lbl_l, r3_y, lbl_r, r3_y + 38.0), &d.fmt_small, C_TEXT_SEC);
            let sizes: Vec<String> = OverlaySize::ALL.iter().map(|s| s.label().into()).collect();
            let s_sel = OverlaySize::ALL
                .iter()
                .position(|&s| s == app.config.webcam_size)
                .unwrap_or(1);
            app.register_dropdown(
                d,
                DropdownId::WebcamSize,
                rect_f(ctl_l, r3_y, ctl_r, r3_y + 38.0),
                sizes,
                s_sel,
                false,
            );
        }
        SourceKind::PngOverlay => {
            d.text_right("Image File", rect_f(lbl_l, r1_y, lbl_r, r1_y + 38.0), &d.fmt_small, C_TEXT_SEC);
            let file_rc = rect_f(ctl_l, r1_y, ctl_r - 166.0, r1_y + 38.0);
            d.card(file_rc, 8.0, C_CARD_INNER, C_BORDER);
            let file_lbl = source_row_detail(app, SourceKind::PngOverlay);
            d.text_left(
                &file_lbl,
                rect_f(file_rc.left + 12.0, file_rc.top, file_rc.right - 12.0, file_rc.bottom),
                &d.fmt_small,
                if app.config.image_overlay_path.is_some() { C_TEXT } else { C_TEXT_MUTED },
            );
            let br_rc = rect_f(ctl_r - 158.0, r1_y, ctl_r - 70.0, r1_y + 38.0);
            d.fill_rounded(
                br_rc,
                8.0,
                if app.hover == Some(Action::BrowsePng) { C_WHITE_HOVER } else { C_WHITE_BTN },
            );
            d.text_center("Browse", br_rc, &d.fmt_small_med, C_WHITE_BTN_FG);
            app.push_hit(br_rc, 8.0, Action::BrowsePng);

            let cl_rc = rect_f(ctl_r - 62.0, r1_y, ctl_r, r1_y + 38.0);
            d.card(
                cl_rc,
                8.0,
                if app.hover == Some(Action::ClearPng) { C_HOVER } else { C_CARD_INNER },
                C_BORDER,
            );
            d.text_center("Clear", cl_rc, &d.fmt_small, C_TEXT_SEC);
            app.push_hit(cl_rc, 8.0, Action::ClearPng);

            d.text_right("Position", rect_f(lbl_l, r2_y, lbl_r, r2_y + 38.0), &d.fmt_small, C_TEXT_SEC);
            let modes: Vec<String> = OverlayCorner::IMAGE_MODES
                .iter()
                .map(|c| c.label().into())
                .collect();
            let m_sel = OverlayCorner::IMAGE_MODES
                .iter()
                .position(|&c| c == app.config.image_overlay_corner)
                .unwrap_or(0);
            app.register_dropdown(
                d,
                DropdownId::ImageCorner,
                rect_f(ctl_l, r2_y, ctl_r, r2_y + 38.0),
                modes,
                m_sel,
                false,
            );

            d.text_right("Size", rect_f(lbl_l, r3_y, lbl_r, r3_y + 38.0), &d.fmt_small, C_TEXT_SEC);
            let sizes: Vec<String> = OverlaySize::ALL.iter().map(|s| s.label().into()).collect();
            let s_sel = OverlaySize::ALL
                .iter()
                .position(|&s| s == app.config.image_overlay_size)
                .unwrap_or(0);
            app.register_dropdown(
                d,
                DropdownId::ImageSize,
                rect_f(ctl_l, r3_y, ctl_r, r3_y + 38.0),
                sizes,
                s_sel,
                false,
            );
        }
    }

    // Footer
    d.line(m.left, m.bottom - 62.0, m.right, m.bottom - 62.0, C_BORDER, 1.0);
    d.text_left(
        "Changes apply live to preview & broadcast",
        rect_f(m.left + 24.0, m.bottom - 48.0, m.right - 130.0, m.bottom - 14.0),
        &d.fmt_micro,
        C_TEXT_MUTED,
    );
    let done_rc = rect_f(m.right - 116.0, m.bottom - 48.0, m.right - 24.0, m.bottom - 14.0);
    let done_bg = if app.pressed == Some(Action::CloseModal) {
        C_WHITE_PRESS
    } else if app.hover == Some(Action::CloseModal) {
        C_WHITE_HOVER
    } else {
        C_WHITE_BTN
    };
    d.fill_rounded(done_rc, 8.0, done_bg);
    d.text_center("Done", done_rc, &d.fmt_small_med, C_WHITE_BTN_FG);
    app.push_hit(done_rc, 8.0, Action::CloseModal);
}

fn draw_toast(d: &D2dRenderer, toast: &ToastMsg) {
    let rc = rect_f(CLIENT_W - 296.0, CLIENT_H - 54.0, CLIENT_W - 24.0, CLIENT_H - 18.0);
    d.popover_shadow(rc, 10.0);
    d.card(
        rc,
        10.0,
        C_ELEVATED,
        if toast.is_error { C_RED } else { C_BORDER_STRONG },
    );
    let cy = (rc.top + rc.bottom) * 0.5;
    if toast.is_error {
        d.fill_circle(rc.left + 16.0, cy, 4.0, C_RED);
    } else {
        d.icon_check(rc.left + 16.0, cy, C_GREEN);
    }
    d.text_left(
        &toast.text,
        rect_f(rc.left + 30.0, rc.top, rc.right - 12.0, rc.bottom),
        &d.fmt_small_med,
        C_TEXT,
    );
}

fn draw_dropdown_popover(app: &mut App, d: &D2dRenderer, menu: &OpenMenuSpec) {
    let row_h = 34.0;
    let pad = 6.0;
    let total = menu.items.len();
    let visible = total.min(MAX_VISIBLE_DROPDOWN_ROWS).max(1);
    let menu_h = visible as f32 * row_h + pad * 2.0;

    let top = if menu.anchor.bottom + 6.0 + menu_h <= CLIENT_H - 12.0 {
        menu.anchor.bottom + 6.0
    } else {
        (menu.anchor.top - 6.0 - menu_h).max(12.0)
    };
    let min_w = if matches!(menu.id, DropdownId::WindowTarget | DropdownId::DisplayTarget) {
        340.0
    } else {
        0.0
    };
    let anchor_w = (menu.anchor.right - menu.anchor.left).max(min_w);
    let mut left = menu.anchor.left;
    if left + anchor_w > CLIENT_W - 16.0 {
        left = (CLIENT_W - 16.0 - anchor_w).max(SIDEBAR_W + 12.0);
    }
    let box_rc = rect_f(left, top, left + anchor_w, top + menu_h);

    d.popover_shadow(box_rc, 10.0);
    d.card(box_rc, 10.0, C_ELEVATED, C_BORDER_STRONG);

    let scroll = app
        .dropdown_scroll
        .min(total.saturating_sub(MAX_VISIBLE_DROPDOWN_ROWS));

    for (vis_i, item) in menu
        .items
        .iter()
        .enumerate()
        .skip(scroll)
        .take(MAX_VISIBLE_DROPDOWN_ROWS)
    {
        let offset = (vis_i - scroll) as f32;
        let ry = box_rc.top + pad + offset * row_h;
        let row = rect_f(box_rc.left + 6.0, ry, box_rc.right - 10.0, ry + row_h - 2.0);
        let sel = vis_i == menu.selected;
        let hov = app.hover == Some(Action::PickDropdown(menu.id, vis_i))
            || app.dropdown_kbd_idx == vis_i;
        if hov {
            d.fill_rounded(row, 6.0, C_PRESSED);
        } else if sel {
            d.fill_rounded(row, 6.0, C_HOVER);
        }
        d.text_left(
            item,
            rect_f(row.left + 12.0, row.top, row.right - 26.0, row.bottom),
            if sel { &d.fmt_small_med } else { &d.fmt_small },
            if sel || hov { C_TEXT } else { C_TEXT_SEC },
        );
        if sel {
            d.icon_check(row.right - 14.0, (row.top + row.bottom) * 0.5, C_GREEN);
        }
        app.push_hit(row, 6.0, Action::PickDropdown(menu.id, vis_i));
    }

    // Sleek scrollbar indicator when more items exist (e.g., many open windows)
    if total > MAX_VISIBLE_DROPDOWN_ROWS {
        let track_top = box_rc.top + pad + 2.0;
        let track_h = (menu_h - pad * 2.0 - 4.0).max(20.0);
        let thumb_h = (track_h * (MAX_VISIBLE_DROPDOWN_ROWS as f32 / total as f32)).max(18.0);
        let max_s = (total - MAX_VISIBLE_DROPDOWN_ROWS) as f32;
        let thumb_y = track_top + (track_h - thumb_h) * (scroll as f32 / max_s);
        d.fill_rounded(
            rect_f(box_rc.right - 5.0, thumb_y, box_rc.right - 2.0, thumb_y + thumb_h),
            1.5,
            C_TEXT_MUTED,
        );
    }
}

fn draw_sidebar(app: &mut App, d: &D2dRenderer) {
    d.fill_rect(rect_f(0.0, 0.0, SIDEBAR_W, CLIENT_H), C_SIDEBAR);
    d.line(SIDEBAR_W, 0.0, SIDEBAR_W, CLIENT_H, C_BORDER, 1.0);

    d.icon_brand(20.0, 25.0);
    d.text_left(
        "StreamFry",
        rect_f(42.0, 16.0, 176.0, 48.0),
        &d.fmt_card_title,
        C_TEXT,
    );

    let nav_items = [
        (NavTab::Studio, "Studio", 76.0),
        (NavTab::Sources, "Sources", 120.0),
        (NavTab::Audio, "Audio", 164.0),
        (NavTab::Settings, "Settings", 208.0),
    ];
    for (tab, label, y) in nav_items {
        let rc = rect_f(12.0, y, SIDEBAR_W - 12.0, y + 38.0);
        let active = app.tab == tab;
        let hov = app.hover == Some(Action::Nav(tab));
        let prs = app.pressed == Some(Action::Nav(tab));
        if active {
            d.fill_rounded(rc, 8.0, C_ELEVATED);
            // Crisp left active accent pill
            d.fill_rounded(rect_f(rc.left + 2.0, y + 9.0, rc.left + 5.0, y + 29.0), 1.5, C_TEXT);
        } else if prs {
            d.fill_rounded(rc, 8.0, C_PRESSED);
        } else if hov {
            d.fill_rounded(rc, 8.0, C_HOVER);
        }
        let col = if active { C_TEXT } else { C_TEXT_SEC };
        match tab {
            NavTab::Studio => d.icon_grid(26.0, y + 12.0, col),
            NavTab::Sources => d.icon_monitor(26.0, y + 12.0, col),
            NavTab::Audio => d.icon_audio(26.0, y + 12.0, col),
            NavTab::Settings => d.icon_gear(26.0, y + 12.0, col),
        }
        d.text_left(
            label,
            rect_f(48.0, y, rc.right - 10.0, y + 38.0),
            if active { &d.fmt_body_med } else { &d.fmt_body },
            col,
        );
        app.push_hit(rc, 8.0, Action::Nav(tab));
    }

    // Compact destination & hotkeys status card at bottom of sidebar
    let foot = rect_f(12.0, CLIENT_H - 76.0, SIDEBAR_W - 12.0, CLIENT_H - 16.0);
    let foot_hov = app.hover == Some(Action::Nav(NavTab::Settings));
    d.card(
        foot,
        10.0,
        if foot_hov { C_ELEVATED } else { C_CARD },
        if foot_hov { C_BORDER_STRONG } else { C_BORDER },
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
        "F9 Live, F10 Mic",
        rect_f(foot.left + 12.0, foot.top + 34.0, foot.right - 10.0, foot.top + 52.0),
        &d.fmt_micro,
        C_TEXT_MUTED,
    );
    app.push_hit(foot, 10.0, Action::Nav(NavTab::Settings));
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
        rect_f(224.0, 18.0, 340.0, 52.0),
        &d.fmt_page_title,
        C_TEXT,
    );

    let (pill_bg, pill_fg, pill_dot, pill_lbl) = match &app.telemetry.state {
        StreamState::Live => (
            C_RED_BG,
            C_RED,
            C_RED,
            format!("Live {}", format_uptime(app.telemetry.elapsed_secs)),
        ),
        StreamState::Testing => (
            C_AMBER_BG,
            C_AMBER,
            C_AMBER,
            format!("REC {}", format_uptime(app.telemetry.elapsed_secs)),
        ),
        StreamState::Starting => (C_AMBER_BG, C_AMBER, C_AMBER, "Connecting".into()),
        StreamState::Reconnecting => (C_AMBER_BG, C_AMBER, C_AMBER, "Reconnecting".into()),
        StreamState::Error(_) => (C_RED_BG, C_RED, C_RED, "Error".into()),
        StreamState::Idle => (C_GREEN_BG, C_GREEN, C_GREEN, "Ready".into()),
    };
    let pill_w = if matches!(app.telemetry.state, StreamState::Live | StreamState::Testing) {
        106.0
    } else if matches!(
        app.telemetry.state,
        StreamState::Starting | StreamState::Reconnecting
    ) {
        104.0
    } else {
        70.0
    };
    d.badge_pill(
        rect_f(324.0, 24.0, 324.0 + pill_w, 46.0),
        &pill_lbl,
        pill_bg,
        pill_fg,
        Some(pill_dot),
    );

    // Surface live connection error or reconnect reason clearly right beside the status pill
    if matches!(
        app.telemetry.state,
        StreamState::Reconnecting | StreamState::Error(_)
    ) && !app.telemetry.last_message.is_empty()
    {
        d.text_left(
            &app.telemetry.last_message,
            rect_f(336.0 + pill_w, 24.0, 762.0, 46.0),
            &d.fmt_micro,
            if matches!(app.telemetry.state, StreamState::Error(_)) {
                C_RED
            } else {
                C_AMBER
            },
        );
    }

    // Primary top-right broadcast controls (40px tall generous hit targets with hover/press states)
    let is_testing = matches!(app.telemetry.state, StreamState::Testing);
    let is_live = app.engine.is_active() && !is_testing;

    let rec_rc = rect_f(774.0, 17.0, 882.0, 53.0);
    let rec_hov = app.hover == Some(Action::ToggleRec);
    let rec_prs = app.pressed == Some(Action::ToggleRec);
    d.card(
        rec_rc,
        18.0,
        if is_testing {
            C_RED_BG
        } else if rec_prs {
            C_PRESSED
        } else if rec_hov {
            C_ELEVATED
        } else {
            C_CARD
        },
        if is_testing { C_RED } else { C_BORDER_STRONG },
    );
    d.fill_circle(rec_rc.left + 17.0, 35.0, 4.0, C_RED);
    d.text_left(
        if is_testing { "Stop REC" } else { "Test REC" },
        rect_f(rec_rc.left + 29.0, rec_rc.top, rec_rc.right - 10.0, rec_rc.bottom),
        &d.fmt_small_med,
        if is_testing { C_RED } else { C_TEXT },
    );
    app.push_hit(rec_rc, 18.0, Action::ToggleRec);

    let live_rc = rect_f(894.0, 17.0, 1016.0, 53.0);
    let live_hov = app.hover == Some(Action::ToggleLive);
    let live_prs = app.pressed == Some(Action::ToggleLive);
    let (live_bg, live_fg, live_txt) = if is_live {
        (
            if live_hov || live_prs { C_RED_HOVER } else { C_RED },
            C_TEXT,
            "End Stream",
        )
    } else {
        (
            if live_prs {
                C_WHITE_PRESS
            } else if live_hov {
                C_WHITE_HOVER
            } else {
                C_WHITE_BTN
            },
            C_WHITE_BTN_FG,
            "Go Live",
        )
    };
    d.fill_rounded(live_rc, 18.0, live_bg);
    d.text_center(live_txt, live_rc, &d.fmt_body_bold, live_fg);
    app.push_hit(live_rc, 18.0, Action::ToggleLive);
}

fn draw_studio_page(app: &mut App, d: &D2dRenderer) {
    let left = 224.0;
    let right = 1016.0;

    // 1. Hero Broadcast Monitor Card (Preview is the visual centerpiece!)
    let pv = rect_f(left, 68.0, right, 404.0);
    d.card(pv, 12.0, C_CARD, C_BORDER);

    // Inset cinema viewport with crisp 16:9 live feed (448 x 252)
    let well = rect_f(pv.left + 16.0, pv.top + 12.0, pv.right - 16.0, pv.top + 272.0);
    d.card(well, 10.0, C_CARD_INNER, C_BORDER);

    let canvas = rect_f(396.0, well.top + 4.0, 844.0, well.top + 256.0);
    if app.config.preview_enabled {
        d.draw_preview(canvas);
        d.stroke_rounded(canvas, 4.0, C_BORDER, 1.0);
    } else {
        d.text_center(
            "Preview paused — 0% GPU/CPU preview load",
            well,
            &d.fmt_body,
            C_TEXT_MUTED,
        );
    }

    // Subtle floating overlay source pill (top-left inside viewport)
    let src_tag = match app.config.capture_mode {
        CaptureMode::Display => app.hardware.display_by_index(app.config.display_index).name,
        CaptureMode::Window => app
            .config
            .window_title
            .clone()
            .unwrap_or_else(|| "No window selected".into()),
    };
    let tag_rc = rect_f(well.left + 12.0, well.top + 12.0, well.left + 216.0, well.top + 36.0);
    d.fill_rounded(tag_rc, 12.0, C_SCRIM_PILL);
    d.text_left(
        &src_tag,
        rect_f(tag_rc.left + 10.0, tag_rc.top, tag_rc.right - 10.0, tag_rc.bottom),
        &d.fmt_micro,
        C_TEXT_SEC,
    );

    // Floating Preview toggle (top-right inside viewport)
    let pv_pill = rect_f(well.right - 116.0, well.top + 12.0, well.right - 12.0, well.top + 36.0);
    d.fill_rounded(pv_pill, 12.0, C_SCRIM_PILL);
    d.text_left(
        "Preview",
        rect_f(pv_pill.left + 10.0, pv_pill.top, pv_pill.right - 44.0, pv_pill.bottom),
        &d.fmt_micro,
        C_TEXT_SEC,
    );
    d.toggle_switch(
        rect_f(pv_pill.right - 40.0, pv_pill.top + 4.0, pv_pill.right - 8.0, pv_pill.bottom - 4.0),
        app.config.preview_enabled,
        app.hover == Some(Action::TogglePreview),
    );
    app.push_hit(pv_pill, 12.0, Action::TogglePreview);

    // Unified Broadcast Telemetry Strip cleanly inside the bottom of the preview card
    let strip_y0 = well.bottom + 10.0; // 350.0
    let strip_y1 = pv.bottom - 10.0;   // 394.0 (44px tall)
    let seg_w = (right - left - 32.0) / 5.0;
    let fps_val = if app.engine.is_active() {
        format!("{:.1} fps", app.telemetry.fps)
    } else {
        format!("{} fps", app.config.quality.fps())
    };
    let br_val = if app.engine.is_active() {
        format!("{:.0} kbps", app.telemetry.bitrate_kbps)
    } else {
        format!("{} kbps", app.config.quality.bitrate_kbps())
    };
    let drop_val = format!("{}", app.telemetry.dropped_frames);
    let ram_val = format!("{:.0} MB", app.telemetry.total_ram_mb);
    let enc_val = app.hardware.resolve_encoder(app.config.encoder).label().to_string();

    let metrics = [
        ("Output", fps_val, C_TEXT),
        ("Bitrate", br_val, C_TEXT),
        (
            "Dropped",
            drop_val,
            if app.telemetry.dropped_frames == 0 { C_GREEN } else { C_RED },
        ),
        ("Memory", ram_val, C_TEXT),
        ("Encoder", enc_val, C_GREEN),
    ];
    for (i, (lbl, val, vcol)) in metrics.iter().enumerate() {
        let sx = pv.left + 16.0 + i as f32 * seg_w;
        if i > 0 {
            d.line(sx, strip_y0 + 4.0, sx, strip_y1 - 4.0, C_BORDER, 1.0);
        }
        d.text_left(
            lbl,
            rect_f(sx + 12.0, strip_y0, sx + seg_w - 8.0, strip_y0 + 16.0),
            &d.fmt_micro,
            C_TEXT_MUTED,
        );
        d.text_left(
            val,
            rect_f(sx + 12.0, strip_y0 + 18.0, sx + seg_w - 8.0, strip_y1),
            &d.fmt_metric,
            *vcol,
        );
    }

    // 2. Clean 2-Card Bottom Control Dock (Sources | Audio)
    let b_y0 = 418.0;
    let b_y1 = 646.0;

    let left_dock = rect_f(left, b_y0, 612.0, b_y1);
    d.card(left_dock, 12.0, C_CARD, C_BORDER);
    d.text_left(
        "Sources",
        rect_f(left_dock.left + 18.0, b_y0 + 12.0, left_dock.left + 94.0, b_y0 + 38.0),
        &d.fmt_card_title,
        C_TEXT,
    );

    // Compact "+ Add" button right beside Sources header (Streamlabs-style)
    let add_rc = rect_f(left_dock.left + 94.0, b_y0 + 13.0, left_dock.left + 158.0, b_y0 + 37.0);
    let add_hov = app.hover == Some(Action::OpenAddSource);
    let add_prs = app.pressed == Some(Action::OpenAddSource);
    d.card(
        add_rc,
        12.0,
        if add_prs {
            C_PRESSED
        } else if add_hov {
            C_ELEVATED
        } else {
            C_CARD_INNER
        },
        if add_hov { C_TEXT_SEC } else { C_BORDER_STRONG },
    );
    d.icon_plus(add_rc.left + 15.0, (add_rc.top + add_rc.bottom) * 0.5, C_TEXT);
    d.text_left(
        "Add",
        rect_f(add_rc.left + 26.0, add_rc.top, add_rc.right - 8.0, add_rc.bottom),
        &d.fmt_micro,
        C_TEXT,
    );
    app.push_hit(add_rc, 12.0, Action::OpenAddSource);

    // Compact Scene dropdown on top-right of Sources header
    let scene_names: Vec<String> = ScenePreset::ALL.iter().map(|s| s.label().into()).collect();
    let scene_idx = ScenePreset::ALL
        .iter()
        .position(|&s| s == app.config.active_scene)
        .unwrap_or(0);
    app.register_dropdown(
        d,
        DropdownId::Scene,
        rect_f(
            left_dock.right - 188.0,
            b_y0 + 11.0,
            left_dock.right - 16.0,
            b_y0 + 39.0,
        ),
        scene_names,
        scene_idx,
        false,
    );

    // Inset Sources list container
    let list_rc = rect_f(
        left_dock.left + 14.0,
        b_y0 + 48.0,
        left_dock.right - 14.0,
        b_y1 - 14.0,
    );
    d.card(list_rc, 8.0, C_CARD_INNER, C_BORDER);

    if app.config.sources.is_empty() {
        d.text_center(
            "No sources — click + Add to capture gameplay",
            list_rc,
            &d.fmt_small,
            C_TEXT_MUTED,
        );
    } else {
        let sources_snapshot = app.config.sources.clone();
        for (i, entry) in sources_snapshot.iter().enumerate().take(4) {
            let ry = list_rc.top + 5.0 + i as f32 * 39.0;
            let row_rc = rect_f(list_rc.left + 6.0, ry, list_rc.right - 6.0, ry + 35.0);
            let row_hovered = match app.hover {
                Some(Action::SelectSourceRow(idx))
                | Some(Action::ToggleSourceLock(idx))
                | Some(Action::ToggleSourceVisible(idx))
                | Some(Action::RemoveSource(idx)) => idx == i,
                Some(Action::OpenSourceSettings(k)) => k == entry.kind,
                _ => false,
            };
            let is_selected = i == app.selected_source_idx;

            if row_hovered {
                d.card(row_rc, 7.0, C_ELEVATED, C_BORDER_STRONG);
            } else if is_selected {
                d.card(row_rc, 7.0, C_HOVER, C_BORDER);
            }

            let icol = if entry.visible {
                if row_hovered || is_selected { C_TEXT } else { C_TEXT_SEC }
            } else {
                C_TEXT_DISABLED
            };
            let iy = (row_rc.top + row_rc.bottom) * 0.5 - 6.75;
            draw_source_kind_icon(d, entry.kind, row_rc.left + 11.0, iy, icol);

            let label_right = if row_hovered {
                row_rc.right - 120.0
            } else {
                row_rc.left + 158.0
            };
            d.text_left(
                entry.kind.label(),
                rect_f(row_rc.left + 32.0, row_rc.top, label_right, row_rc.bottom),
                if entry.visible { &d.fmt_small_med } else { &d.fmt_small },
                if entry.visible { C_TEXT } else { C_TEXT_MUTED },
            );

            // Push base row hit first (so individual icon buttons override it on top)
            app.push_hit(row_rc, 7.0, Action::SelectSourceRow(i));

            // 4 Streamlabs-style action icons on the right: Lock, Eye, Trash, Settings Gear
            let btn_s = 24.0;
            let btn_gap = 4.0;
            let gear_x = row_rc.right - 6.0 - btn_s;
            let trash_x = gear_x - btn_gap - btn_s;
            let eye_x = trash_x - btn_gap - btn_s;
            let lock_x = eye_x - btn_gap - btn_s;
            let by = (row_rc.top + row_rc.bottom - btn_s) * 0.5;

            let lock_rc = rect_f(lock_x, by, lock_x + btn_s, by + btn_s);
            let eye_rc = rect_f(eye_x, by, eye_x + btn_s, by + btn_s);
            let trash_rc = rect_f(trash_x, by, trash_x + btn_s, by + btn_s);
            let gear_rc = rect_f(gear_x, by, gear_x + btn_s, by + btn_s);

            if row_hovered {
                let lock_hov = app.hover == Some(Action::ToggleSourceLock(i));
                if lock_hov {
                    d.fill_rounded(lock_rc, 5.0, C_PRESSED);
                }
                d.icon_lock(
                    lock_rc.left + 5.2,
                    lock_rc.top + 5.2,
                    entry.locked,
                    if entry.locked {
                        C_AMBER
                    } else if lock_hov {
                        C_TEXT
                    } else {
                        C_TEXT_SEC
                    },
                );

                let eye_hov = app.hover == Some(Action::ToggleSourceVisible(i));
                if eye_hov {
                    d.fill_rounded(eye_rc, 5.0, C_PRESSED);
                }
                d.icon_eye(
                    eye_rc.left + 5.2,
                    eye_rc.top + 5.2,
                    entry.visible,
                    if !entry.visible {
                        C_TEXT_MUTED
                    } else if eye_hov {
                        C_TEXT
                    } else {
                        C_TEXT_SEC
                    },
                );

                let trash_hov = app.hover == Some(Action::RemoveSource(i));
                if trash_hov && !entry.locked {
                    d.fill_rounded(trash_rc, 5.0, C_RED_BG);
                }
                d.icon_trash(
                    trash_rc.left + 5.2,
                    trash_rc.top + 5.2,
                    if entry.locked {
                        C_TEXT_DISABLED
                    } else if trash_hov {
                        C_RED
                    } else {
                        C_TEXT_SEC
                    },
                );

                let gear_hov = app.hover == Some(Action::OpenSourceSettings(entry.kind));
                if gear_hov {
                    d.fill_rounded(gear_rc, 5.0, C_PRESSED);
                }
                d.icon_gear(
                    gear_rc.left + 5.2,
                    gear_rc.top + 5.2,
                    if gear_hov { C_TEXT } else { C_TEXT_SEC },
                );

                app.push_hit(lock_rc, 5.0, Action::ToggleSourceLock(i));
                app.push_hit(eye_rc, 5.0, Action::ToggleSourceVisible(i));
                app.push_hit(trash_rc, 5.0, Action::RemoveSource(i));
                app.push_hit(gear_rc, 5.0, Action::OpenSourceSettings(entry.kind));
            } else {
                // Unhovered: show concise live target detail + subtle locked/hidden badges
                let mut detail_right = row_rc.right - 10.0;
                if !entry.visible {
                    d.icon_eye(row_rc.right - 22.0, iy, false, C_TEXT_DISABLED);
                    detail_right -= 22.0;
                }
                if entry.locked {
                    d.icon_lock(detail_right - 16.0, iy, true, C_AMBER);
                    detail_right -= 20.0;
                }
                let detail = source_row_detail(app, entry.kind);
                d.text_right(
                    &detail,
                    rect_f(row_rc.left + 150.0, row_rc.top, detail_right, row_rc.bottom),
                    &d.fmt_micro,
                    if entry.visible { C_TEXT_MUTED } else { C_TEXT_DISABLED },
                );
            }
        }
    }

    // Right Dock: Audio
    let right_dock = rect_f(628.0, b_y0, right, b_y1);
    d.card(right_dock, 12.0, C_CARD, C_BORDER);
    d.text_left(
        "Audio",
        rect_f(right_dock.left + 20.0, b_y0 + 14.0, right_dock.left + 140.0, b_y0 + 36.0),
        &d.fmt_card_title,
        C_TEXT,
    );

    let g_active = app.hover == Some(Action::GameSlider) || app.drag == DragTarget::GameSlider;
    let g_sl = draw_mixer_strip(
        d,
        right_dock.left + 20.0,
        b_y0 + 54.0,
        right_dock.right - 20.0,
        "Game Audio",
        app.config.game_audio_enabled,
        app.config.game_volume_pct,
        app.audio_controls.game_peak(),
        g_active,
    );
    app.game_slider_rc = g_sl.0;
    app.push_hit(g_sl.0, 6.0, Action::GameSlider);
    app.push_hit(g_sl.1, 10.0, Action::ToggleGameMute);

    let m_active = app.hover == Some(Action::MicSlider) || app.drag == DragTarget::MicSlider;
    let m_sl = draw_mixer_strip(
        d,
        right_dock.left + 20.0,
        b_y0 + 142.0,
        right_dock.right - 20.0,
        "Microphone",
        app.config.mic_enabled,
        app.config.mic_volume_pct,
        app.audio_controls.mic_peak(),
        m_active,
    );
    app.mic_slider_rc = m_sl.0;
    app.push_hit(m_sl.0, 6.0, Action::MicSlider);
    app.push_hit(m_sl.1, 10.0, Action::ToggleMicMute);
}

fn draw_sources_page(app: &mut App, d: &D2dRenderer) {
    let left = 224.0;
    let right = 1016.0;

    // Card 1: Capture Source
    let c1 = rect_f(left, 68.0, right, 216.0);
    d.card(c1, 12.0, C_CARD, C_BORDER);
    d.text_left(
        "Capture",
        rect_f(left + 20.0, 84.0, left + 200.0, 108.0),
        &d.fmt_card_title,
        C_TEXT,
    );

    d.text_left("Mode", rect_f(left + 20.0, 118.0, 460.0, 136.0), &d.fmt_micro, C_TEXT_MUTED);
    app.register_dropdown(
        d,
        DropdownId::CaptureMode,
        rect_f(left + 20.0, 140.0, 476.0, 180.0),
        vec!["Display Capture".into(), "Window Capture".into()],
        if app.config.capture_mode == CaptureMode::Display { 0 } else { 1 },
        false,
    );

    d.text_left("Target", rect_f(496.0, 118.0, 880.0, 136.0), &d.fmt_micro, C_TEXT_MUTED);
    let (target_dd, targets, t_sel) = match app.config.capture_mode {
        CaptureMode::Display => {
            let items: Vec<String> = app.hardware.displays.iter().map(|x| x.name.clone()).collect();
            let sel = (app.config.display_index as usize).min(items.len().saturating_sub(1));
            (DropdownId::DisplayTarget, items, sel)
        }
        CaptureMode::Window => {
            let items: Vec<String> = if app.windows.is_empty() {
                vec!["No windows found".into()]
            } else {
                app.windows.iter().map(|w| w.display_label()).collect()
            };
            let sel = app
                .config
                .window_title
                .as_deref()
                .and_then(|t| app.windows.iter().position(|w| w.title == t))
                .unwrap_or(0);
            (DropdownId::WindowTarget, items, sel)
        }
    };
    app.register_dropdown(
        d,
        target_dd,
        rect_f(496.0, 140.0, 896.0, 180.0),
        targets,
        t_sel,
        false,
    );

    let ref_btn = rect_f(908.0, 140.0, right - 20.0, 180.0);
    let ref_hov = app.hover == Some(Action::RefreshWindows);
    let ref_prs = app.pressed == Some(Action::RefreshWindows);
    d.card(
        ref_btn,
        8.0,
        if ref_prs { C_PRESSED } else if ref_hov { C_ELEVATED } else { C_CARD_INNER },
        C_BORDER_STRONG,
    );
    d.text_center("Refresh", ref_btn, &d.fmt_small_med, C_TEXT);
    app.push_hit(ref_btn, 8.0, Action::RefreshWindows);

    // Card 2: Webcam PiP (dimmed when toggled OFF for clear disabled hierarchy)
    let c2 = rect_f(left, 232.0, right, 396.0);
    d.card(c2, 12.0, C_CARD, C_BORDER);
    d.text_left(
        "Webcam PiP",
        rect_f(left + 20.0, 248.0, left + 220.0, 272.0),
        &d.fmt_card_title,
        C_TEXT,
    );
    let cam_sw = rect_f(right - 56.0, 250.0, right - 20.0, 270.0);
    d.toggle_switch(cam_sw, app.config.webcam_enabled, app.hover == Some(Action::ToggleWebcam));
    app.push_hit(cam_sw, 10.0, Action::ToggleWebcam);

    let cam_off = !app.config.webcam_enabled;
    let cam_lbl_col = if cam_off { C_TEXT_DISABLED } else { C_TEXT_MUTED };
    d.text_left("Camera", rect_f(left + 20.0, 290.0, 560.0, 308.0), &d.fmt_micro, cam_lbl_col);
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
        rect_f(left + 20.0, 312.0, 560.0, 352.0),
        cams,
        cam_sel,
        cam_off,
    );

    d.text_left("Corner", rect_f(578.0, 290.0, 770.0, 308.0), &d.fmt_micro, cam_lbl_col);
    let pip_corners: Vec<String> = OverlayCorner::PIP_CORNERS.iter().map(|c| c.label().into()).collect();
    let pip_c_sel = OverlayCorner::PIP_CORNERS
        .iter()
        .position(|&c| c == app.config.webcam_corner)
        .unwrap_or(0);
    app.register_dropdown(
        d,
        DropdownId::WebcamCorner,
        rect_f(578.0, 312.0, 780.0, 352.0),
        pip_corners,
        pip_c_sel,
        cam_off,
    );

    d.text_left("Size", rect_f(798.0, 290.0, right - 20.0, 308.0), &d.fmt_micro, cam_lbl_col);
    let sizes: Vec<String> = OverlaySize::ALL.iter().map(|s| s.label().into()).collect();
    let w_sz_sel = OverlaySize::ALL
        .iter()
        .position(|&s| s == app.config.webcam_size)
        .unwrap_or(1);
    app.register_dropdown(
        d,
        DropdownId::WebcamSize,
        rect_f(798.0, 312.0, right - 20.0, 352.0),
        sizes.clone(),
        w_sz_sel,
        cam_off,
    );

    // Card 3: PNG Overlay
    let c3 = rect_f(left, 412.0, right, 600.0);
    d.card(c3, 12.0, C_CARD, C_BORDER);
    d.text_left(
        "PNG Overlay",
        rect_f(left + 20.0, 428.0, left + 220.0, 452.0),
        &d.fmt_card_title,
        C_TEXT,
    );
    let img_sw = rect_f(right - 56.0, 430.0, right - 20.0, 450.0);
    d.toggle_switch(img_sw, app.config.image_overlay_enabled, app.hover == Some(Action::ToggleImage));
    app.push_hit(img_sw, 10.0, Action::ToggleImage);

    let img_off = !app.config.image_overlay_enabled;
    d.text_left("Image file", rect_f(left + 20.0, 470.0, 560.0, 488.0), &d.fmt_micro, C_TEXT_MUTED);
    let file_box = rect_f(left + 20.0, 492.0, 740.0, 532.0);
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

    let br_btn = rect_f(752.0, 492.0, 892.0, 532.0);
    let br_bg = if app.pressed == Some(Action::BrowsePng) {
        C_WHITE_PRESS
    } else if app.hover == Some(Action::BrowsePng) {
        C_WHITE_HOVER
    } else {
        C_WHITE_BTN
    };
    d.fill_rounded(br_btn, 8.0, br_bg);
    d.text_center("Browse PNG", br_btn, &d.fmt_small_med, C_WHITE_BTN_FG);
    app.push_hit(br_btn, 8.0, Action::BrowsePng);

    let cl_btn = rect_f(904.0, 492.0, right - 20.0, 532.0);
    d.card(
        cl_btn,
        8.0,
        if app.hover == Some(Action::ClearPng) { C_HOVER } else { C_CARD_INNER },
        C_BORDER,
    );
    d.text_center("Clear", cl_btn, &d.fmt_small, C_TEXT_SEC);
    app.push_hit(cl_btn, 8.0, Action::ClearPng);

    let img_modes: Vec<String> = OverlayCorner::IMAGE_MODES.iter().map(|c| c.label().into()).collect();
    let img_m_sel = OverlayCorner::IMAGE_MODES
        .iter()
        .position(|&c| c == app.config.image_overlay_corner)
        .unwrap_or(0);
    app.register_dropdown(
        d,
        DropdownId::ImageCorner,
        rect_f(left + 20.0, 544.0, 560.0, 584.0),
        img_modes,
        img_m_sel,
        img_off,
    );

    let img_sz_sel = OverlaySize::ALL
        .iter()
        .position(|&s| s == app.config.image_overlay_size)
        .unwrap_or(0);
    app.register_dropdown(
        d,
        DropdownId::ImageSize,
        rect_f(578.0, 544.0, right - 20.0, 584.0),
        sizes,
        img_sz_sel,
        img_off,
    );
}

fn draw_audio_page(app: &mut App, d: &D2dRenderer) {
    let left = 224.0;
    let right = 1016.0;

    let c1 = rect_f(left, 68.0, right, 404.0);
    d.card(c1, 12.0, C_CARD, C_BORDER);
    d.text_left(
        "Audio Mixer",
        rect_f(left + 20.0, 84.0, left + 220.0, 108.0),
        &d.fmt_card_title,
        C_TEXT,
    );
    d.text_right(
        "Scroll wheel or arrow keys adjust by 5%",
        rect_f(560.0, 86.0, right - 20.0, 106.0),
        &d.fmt_micro,
        C_TEXT_MUTED,
    );

    let g_active = app.hover == Some(Action::GameSlider) || app.drag == DragTarget::GameSlider;
    let g_sl = draw_mixer_strip(
        d,
        left + 20.0,
        124.0,
        right - 20.0,
        "Game Audio",
        app.config.game_audio_enabled,
        app.config.game_volume_pct,
        app.audio_controls.game_peak(),
        g_active,
    );
    app.game_slider_rc = g_sl.0;
    app.push_hit(g_sl.0, 6.0, Action::GameSlider);
    app.push_hit(g_sl.1, 10.0, Action::ToggleGameMute);

    let m_active = app.hover == Some(Action::MicSlider) || app.drag == DragTarget::MicSlider;
    let m_sl = draw_mixer_strip(
        d,
        left + 20.0,
        214.0,
        right - 20.0,
        "Microphone",
        app.config.mic_enabled,
        app.config.mic_volume_pct,
        app.audio_controls.mic_peak(),
        m_active,
    );
    app.mic_slider_rc = m_sl.0;
    app.push_hit(m_sl.0, 6.0, Action::MicSlider);
    app.push_hit(m_sl.1, 10.0, Action::ToggleMicMute);

    d.text_left("Microphone device", rect_f(left + 20.0, 308.0, 560.0, 326.0), &d.fmt_micro, C_TEXT_MUTED);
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
        rect_f(left + 20.0, 332.0, 720.0, 372.0),
        mic_names,
        mic_sel,
        false,
    );

    let gate_box = rect_f(738.0, 332.0, right - 20.0, 372.0);
    let gate_hov = app.hover == Some(Action::ToggleNoiseGate);
    d.card(
        gate_box,
        8.0,
        if gate_hov { C_HOVER } else { C_CARD_INNER },
        if gate_hov { C_BORDER_STRONG } else { C_BORDER },
    );
    d.text_left(
        "Noise Gate",
        rect_f(gate_box.left + 14.0, gate_box.top, gate_box.right - 56.0, gate_box.bottom),
        &d.fmt_small_med,
        C_TEXT,
    );
    d.toggle_switch(
        rect_f(gate_box.right - 48.0, gate_box.top + 10.0, gate_box.right - 12.0, gate_box.top + 30.0),
        app.config.mic_noise_gate,
        gate_hov,
    );
    app.push_hit(gate_box, 8.0, Action::ToggleNoiseGate);
}

fn draw_settings_page(app: &mut App, d: &D2dRenderer) {
    let left = 224.0;
    let right = 1016.0;
    let is_custom = app.config.platform == Platform::Custom;

    // Card 1: Stream
    let c1_bot = if is_custom { 288.0 } else { 216.0 };
    let c1 = rect_f(left, 68.0, right, c1_bot);
    d.card(c1, 12.0, C_CARD, C_BORDER);
    d.text_left(
        "Stream",
        rect_f(left + 20.0, 82.0, left + 200.0, 106.0),
        &d.fmt_card_title,
        C_TEXT,
    );
    d.badge_pill(
        rect_f(right - 116.0, 83.0, right - 20.0, 103.0),
        "Encrypted",
        C_GREEN_BG,
        C_GREEN,
        None,
    );

    d.text_left("Platform", rect_f(left + 20.0, 118.0, 440.0, 136.0), &d.fmt_micro, C_TEXT_MUTED);
    let plats: Vec<String> = Platform::ALL.iter().map(|p| p.label().into()).collect();
    let p_sel = Platform::ALL
        .iter()
        .position(|&p| p == app.config.platform)
        .unwrap_or(0);
    app.register_dropdown(
        d,
        DropdownId::Platform,
        rect_f(left + 20.0, 140.0, 456.0, 180.0),
        plats,
        p_sel,
        false,
    );

    d.text_left("Stream key (type or Ctrl+V)", rect_f(476.0, 118.0, 740.0, 136.0), &d.fmt_micro, C_TEXT_MUTED);
    let key_box = rect_f(476.0, 140.0, 760.0, 180.0);
    let key_editing = app.active_field == Some(TextField::StreamKey);
    let key_hov = app.hover == Some(Action::FocusField(TextField::StreamKey));
    d.card(
        key_box,
        8.0,
        if key_editing { C_HOVER } else { C_CARD_INNER },
        if key_editing {
            C_TEXT
        } else if key_hov {
            C_BORDER_STRONG
        } else {
            C_BORDER
        },
    );
    let raw_key = if key_editing {
        app.key_buf.clone()
    } else {
        app.config.get_stream_key(app.config.platform)
    };
    let show_caret = key_editing && (app.caret_tick / 2) % 2 == 0;
    let key_disp = if raw_key.is_empty() {
        if key_editing {
            if show_caret { "|".to_string() } else { String::new() }
        } else {
            "Click to type or paste key".to_string()
        }
    } else {
        let base = if app.key_visible {
            let chars: Vec<char> = raw_key.chars().collect();
            if chars.len() > 28 && key_editing {
                format!("…{}", chars[chars.len() - 27..].iter().collect::<String>())
            } else {
                raw_key.clone()
            }
        } else {
            "•".repeat(raw_key.chars().count().min(28))
        };
        if show_caret {
            format!("{base}|")
        } else {
            base
        }
    };
    d.text_left(
        &key_disp,
        rect_f(key_box.left + 12.0, key_box.top, key_box.right - 12.0, key_box.bottom),
        &d.fmt_small,
        if raw_key.is_empty() && !key_editing { C_TEXT_MUTED } else { C_TEXT },
    );
    app.push_hit(key_box, 8.0, Action::FocusField(TextField::StreamKey));

    let paste_k = rect_f(770.0, 140.0, 868.0, 180.0);
    let pk_bg = if app.pressed == Some(Action::PasteKey) {
        C_WHITE_PRESS
    } else if app.hover == Some(Action::PasteKey) {
        C_WHITE_HOVER
    } else {
        C_WHITE_BTN
    };
    d.fill_rounded(paste_k, 8.0, pk_bg);
    d.text_center("Paste Key", paste_k, &d.fmt_small_med, C_WHITE_BTN_FG);
    app.push_hit(paste_k, 8.0, Action::PasteKey);

    let show_k = rect_f(878.0, 140.0, 936.0, 180.0);
    d.card(
        show_k,
        8.0,
        if app.hover == Some(Action::ToggleShowKey) { C_PRESSED } else { C_ELEVATED },
        C_BORDER_STRONG,
    );
    d.text_center(if app.key_visible { "Hide" } else { "Show" }, show_k, &d.fmt_small, C_TEXT);
    app.push_hit(show_k, 8.0, Action::ToggleShowKey);

    let clr_k = rect_f(944.0, 140.0, right - 20.0, 180.0);
    d.card(
        clr_k,
        8.0,
        if app.hover == Some(Action::ClearKey) { C_HOVER } else { C_CARD_INNER },
        C_BORDER,
    );
    d.text_center("Clear", clr_k, &d.fmt_small, C_TEXT_SEC);
    app.push_hit(clr_k, 8.0, Action::ClearKey);

    if is_custom {
        d.text_left("Custom server URL (type or paste)", rect_f(left + 20.0, 198.0, 440.0, 216.0), &d.fmt_micro, C_TEXT_MUTED);
        let url_box = rect_f(left + 20.0, 220.0, 816.0, 260.0);
        let url_editing = app.active_field == Some(TextField::IngestUrl);
        let url_hov = app.hover == Some(Action::FocusField(TextField::IngestUrl));
        d.card(
            url_box,
            8.0,
            if url_editing { C_HOVER } else { C_CARD_INNER },
            if url_editing {
                C_TEXT
            } else if url_hov {
                C_BORDER_STRONG
            } else {
                C_BORDER
            },
        );
        let cur_url = if url_editing {
            app.url_buf.clone()
        } else {
            app.config.ingest_url(app.config.platform)
        };
        let url_caret = url_editing && (app.caret_tick / 2) % 2 == 0;
        let url_disp = if url_caret {
            format!("{cur_url}|")
        } else {
            cur_url
        };
        d.text_left(
            &url_disp,
            rect_f(url_box.left + 12.0, url_box.top, url_box.right - 12.0, url_box.bottom),
            &d.fmt_small,
            if url_editing { C_TEXT } else { C_TEXT_SEC },
        );
        app.push_hit(url_box, 8.0, Action::FocusField(TextField::IngestUrl));
        let paste_u = rect_f(826.0, 220.0, 918.0, 260.0);
        d.card(
            paste_u,
            8.0,
            if app.hover == Some(Action::PasteUrl) { C_PRESSED } else { C_ELEVATED },
            C_BORDER_STRONG,
        );
        d.text_center("Paste URL", paste_u, &d.fmt_small, C_TEXT);
        app.push_hit(paste_u, 8.0, Action::PasteUrl);

        let rst_u = rect_f(928.0, 220.0, right - 20.0, 260.0);
        d.card(
            rst_u,
            8.0,
            if app.hover == Some(Action::ResetUrl) { C_HOVER } else { C_CARD_INNER },
            C_BORDER,
        );
        d.text_center("Reset", rst_u, &d.fmt_small, C_TEXT_SEC);
        app.push_hit(rst_u, 8.0, Action::ResetUrl);
    }

    // Card 2: Video (3 clean dropdowns + detected GPU readout)
    let c2_top = c1_bot + 16.0;
    let c2_bot = c2_top + 144.0;
    let c2 = rect_f(left, c2_top, right, c2_bot);
    d.card(c2, 12.0, C_CARD, C_BORDER);
    d.text_left(
        "Video",
        rect_f(left + 20.0, c2_top + 14.0, left + 160.0, c2_top + 38.0),
        &d.fmt_card_title,
        C_TEXT,
    );
    d.text_right(
        &app.hardware.gpu_name,
        rect_f(left + 200.0, c2_top + 16.0, right - 20.0, c2_top + 36.0),
        &d.fmt_micro,
        C_TEXT_MUTED,
    );

    let col_w = (right - left - 68.0) / 3.0;
    let dd_y0 = c2_top + 76.0;
    let dd_y1 = dd_y0 + 40.0;

    d.text_left("Quality", rect_f(left + 20.0, c2_top + 54.0, left + 20.0 + col_w, dd_y0), &d.fmt_micro, C_TEXT_MUTED);
    let quals: Vec<String> = QualityPreset::ALL.iter().map(|q| q.label().into()).collect();
    let q_sel = QualityPreset::ALL.iter().position(|&q| q == app.config.quality).unwrap_or(0);
    app.register_dropdown(
        d,
        DropdownId::Quality,
        rect_f(left + 20.0, dd_y0, left + 20.0 + col_w, dd_y1),
        quals,
        q_sel,
        false,
    );

    let x2 = left + 20.0 + col_w + 14.0;
    d.text_left("Encoder", rect_f(x2, c2_top + 54.0, x2 + col_w, dd_y0), &d.fmt_micro, C_TEXT_MUTED);
    let encs: Vec<String> = EncoderKind::ALL.iter().map(|e| e.label().into()).collect();
    let e_sel = EncoderKind::ALL.iter().position(|&e| e == app.config.encoder).unwrap_or(0);
    app.register_dropdown(
        d,
        DropdownId::Encoder,
        rect_f(x2, dd_y0, x2 + col_w, dd_y1),
        encs,
        e_sel,
        false,
    );

    let x3 = x2 + col_w + 14.0;
    d.text_left("Aspect ratio", rect_f(x3, c2_top + 54.0, right - 20.0, dd_y0), &d.fmt_micro, C_TEXT_MUTED);
    let asps: Vec<String> = AspectMode::ALL.iter().map(|a| a.label().into()).collect();
    let a_sel = AspectMode::ALL.iter().position(|&a| a == app.config.aspect_mode).unwrap_or(0);
    app.register_dropdown(
        d,
        DropdownId::Aspect,
        rect_f(x3, dd_y0, right - 20.0, dd_y1),
        asps,
        a_sel,
        false,
    );

    // Card 3: Preferences (clean 2x2 grid)
    let c3_top = c2_bot + 16.0;
    let c3_bot = c3_top + 170.0;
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
            c3_top + 54.0 + cy * 54.0,
            left + 20.0 + cx * (tw + 14.0) + tw,
            c3_top + 98.0 + cy * 54.0,
        );
        let hov = app.hover == Some(*act);
        d.card(
            tr,
            8.0,
            if hov { C_HOVER } else { C_CARD_INNER },
            if hov { C_BORDER_STRONG } else { C_BORDER },
        );
        d.text_left(
            lbl,
            rect_f(tr.left + 14.0, tr.top, tr.right - 58.0, tr.bottom),
            &d.fmt_small_med,
            C_TEXT,
        );
        d.toggle_switch(
            rect_f(tr.right - 48.0, tr.top + 12.0, tr.right - 12.0, tr.top + 32.0),
            *on,
            hov,
        );
        app.push_hit(tr, 8.0, *act);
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
    slider_active: bool,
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

    let mute_rc = rect_f(right - 48.0, top + 38.0, right, top + 62.0);
    let slider_rc = rect_f(left, top + 39.0, mute_rc.left - 12.0, top + 61.0);
    d.slider(slider_rc, vol_pct.min(200) as f32 / 200.0, enabled, slider_active);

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
