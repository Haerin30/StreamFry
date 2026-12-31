use crate::audio::{list_microphones, AudioControls, AudioDevice};
use crate::config::{
    build_publish_url, AppConfig, CaptureMode, ScenePreset,
};
use crate::dialogs::{show_settings_dialog, show_sources_dialog};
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
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{BOOL, COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_USE_IMMERSIVE_DARK_MODE};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, CreateBitmap, CreateCompatibleBitmap, CreateCompatibleDC, CreateFontW,
    CreatePen, CreateSolidBrush, DeleteDC, DeleteObject, DrawTextW, Ellipse, EndPaint, FillRect,
    InvalidateRect, RoundRect, SelectObject, SetBkMode, SetTextColor, CLEARTYPE_QUALITY,
    CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET, DEFAULT_PITCH, DT_CENTER, DT_END_ELLIPSIS, DT_LEFT,
    DT_RIGHT, DT_SINGLELINE, DT_VCENTER, FF_SWISS, FW_BOLD, FW_NORMAL, FW_SEMIBOLD, HBRUSH, HDC,
    HFONT, HGDIOBJ, OUT_DEFAULT_PRECIS, PAINTSTRUCT, PS_SOLID, SRCCOPY, TRANSPARENT,
};
use windows::Win32::System::Diagnostics::Debug::Beep;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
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

// Streamlabs Desktop Dark Teal-Slate Palette (Win32 COLORREF = 0x00BBGGRR)
const COL_CHROME: COLORREF = COLORREF(0x002D_2417); // #17242D top/bottom bars & chrome
const COL_WELL: COLORREF = COLORREF(0x001D_1609); // #09161D dark inner wells & lists
const COL_CANVAS: COLORREF = COLORREF(0x0000_0000); // #000000 pure black 16:9 canvas
const COL_ROW_SEL: COLORREF = COLORREF(0x003F_382B); // #2B383F selected scene/source
const COL_ROW_HOV: COLORREF = COLORREF(0x0033_2B1E); // #1E2B33 hover state
const COL_BORDER: COLORREF = COLORREF(0x003D_3424); // #24343D subtle divider
const COL_PILL_BG: COLORREF = COLORREF(0x0049_263E); // #3E2649 subtle purple chip (like screenshot)
const COL_MINT: COLORREF = COLORREF(0x00D2_F580); // #80F5D2 iconic Streamlabs mint-teal
const COL_MINT_TEXT: COLORREF = COLORREF(0x001D_1609); // #09161D dark text on mint
const COL_RED: COLORREF = COLORREF(0x0040_56F8); // #F85640 REC / End Stream
const COL_AMBER: COLORREF = COLORREF(0x000B_9EF5); // #F59E0B connecting/testing
const COL_TEXT: COLORREF = COLORREF(0x00F9_F6F0); // #F0F6F9 primary white
const COL_MUTED: COLORREF = COLORREF(0x00AD_A38F); // #8FA3AD muted slate
const COL_SLIDER_TRK: COLORREF = COLORREF(0x005E_5648); // #48565E slider track
const COL_TOGGLE_OFF: COLORREF = COLORREF(0x004A_4030); // #30404A off switch bg

// Meter colors (dim background + bright active)
const COL_M_G_DIM: COLORREF = COLORREF(0x0036_421E);
const COL_M_Y_DIM: COLORREF = COLORREF(0x001E_4048);
const COL_M_R_DIM: COLORREF = COLORREF(0x0024_244C);
const COL_M_G_ON: COLORREF = COLORREF(0x00A6_E62E);
const COL_M_Y_ON: COLORREF = COLORREF(0x0042_C5F5);
const COL_M_R_ON: COLORREF = COLORREF(0x0040_56F8);

// Base DIP dimensions (exact widescreen Streamlabs proportions)
const CLIENT_W: i32 = 1044;
const CLIENT_H: i32 = 636;
const WIN_W: i32 = 1060;
const WIN_H: i32 = 674;

// Tray menu IDs
const ID_TRAY_SHOW: usize = 501;
const ID_TRAY_TOGGLE_LIVE: usize = 502;
const ID_TRAY_TOGGLE_MIC: usize = 503;
const ID_TRAY_QUIT: usize = 504;

// Messages, Timers, Hotkeys
const WM_TRAY_ICON: u32 = WM_APP + 1;
const TIMER_TELEMETRY: usize = 1;
const TIMER_PREVIEW: usize = 2;
const PREVIEW_INTERVAL_MS: u32 = 90;
const HOTKEY_LIVE: i32 = 1;
const HOTKEY_MIC: i32 = 2;
const SIZE_MINIMIZED: usize = 1;

#[derive(Clone, Copy, PartialEq, Eq)]
enum DragTarget {
    None,
    GameSlider,
    MicSlider,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum HitAction {
    TogglePreview,
    ToggleTray,
    OpenSettings,
    OpenSources,
    RefreshSources,
    SelectScene(usize),
    ToggleSource(usize),
    ConfigureSource(usize),
    GameSlider,
    MicSlider,
    ToggleGameMute,
    ToggleMicMute,
    ToggleRec,
    ToggleLive,
}

struct HitBox {
    rc: RECT,
    action: HitAction,
}

struct StudioGdi {
    font_brand: HFONT,
    font_heading: HFONT,
    font_body: HFONT,
    font_small: HFONT,
    font_bold: HFONT,
    font_micro: HFONT,
    icon_ready: HICON,
    icon_live: HICON,
    icon_test: HICON,
}

impl StudioGdi {
    unsafe fn new(s: impl Fn(i32) -> i32) -> Self {
        Self {
            font_brand: make_font(s(16), FW_BOLD.0 as i32),
            font_heading: make_font(s(14), FW_SEMIBOLD.0 as i32),
            font_body: make_font(s(13), FW_NORMAL.0 as i32),
            font_small: make_font(s(12), FW_NORMAL.0 as i32),
            font_bold: make_font(s(13), FW_BOLD.0 as i32),
            font_micro: make_font(s(11), FW_SEMIBOLD.0 as i32),
            icon_ready: create_dot_icon(0x80, 0xF5, 0xD2),
            icon_live: create_dot_icon(0xF8, 0x56, 0x40),
            icon_test: create_dot_icon(0xF5, 0x9E, 0x0B),
        }
    }
}

impl Drop for StudioGdi {
    fn drop(&mut self) {
        unsafe {
            let _ = DeleteObject(HGDIOBJ(self.font_brand.0));
            let _ = DeleteObject(HGDIOBJ(self.font_heading.0));
            let _ = DeleteObject(HGDIOBJ(self.font_body.0));
            let _ = DeleteObject(HGDIOBJ(self.font_small.0));
            let _ = DeleteObject(HGDIOBJ(self.font_bold.0));
            let _ = DeleteObject(HGDIOBJ(self.font_micro.0));
            let _ = DestroyIcon(self.icon_ready);
            let _ = DestroyIcon(self.icon_live);
            let _ = DestroyIcon(self.icon_test);
        }
    }
}

#[derive(Default)]
struct DeferredAction {
    open_settings: bool,
    open_sources: bool,
    error_popup: Option<String>,
    hide_to_tray: bool,
    restore_from_tray: bool,
    set_preview_timer: Option<bool>,
    tray_tip: Option<(String, Option<u8>)>,
    repaint: bool,
    destroy_window: bool,
}

impl DeferredAction {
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
            if self.open_settings {
                open_settings_modal(hwnd);
            }
            if self.open_sources {
                open_sources_modal(hwnd);
            }
            if self.destroy_window {
                let _ = DestroyWindow(hwnd);
            }
        }
    }
}

struct StudioApp {
    dpi: u32,
    gdi: StudioGdi,
    config: AppConfig,
    hardware: HardwareInfo,
    windows: Vec<WindowInfo>,
    mics: Vec<AudioDevice>,
    audio_controls: Arc<AudioControls>,
    engine: StreamEngine,
    preview: Option<PreviewSurface>,
    telemetry: StreamTelemetry,
    hit_boxes: Vec<HitBox>,
    hover_action: Option<HitAction>,
    drag: DragTarget,
    game_slider_rc: RECT,
    mic_slider_rc: RECT,
    in_tray: bool,
    tray_added: bool,
    last_tray_state: u8,
    quitting: bool,
}

thread_local! {
    static APP: RefCell<Option<StudioApp>> = const { RefCell::new(None) };
}

impl StudioApp {
    fn s(&self, px: i32) -> i32 {
        (px * self.dpi as i32 + 48) / 96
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
        let font = self.gdi.font_small;
        if let Some(ref mut surf) = self.preview {
            surf.update_frame(&params, font);
        }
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

    fn toggle_live(&mut self, from_hotkey: bool, out: &mut DeferredAction) {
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
                if !self.in_tray {
                    out.open_settings = true;
                    out.error_popup = Some(msg);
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

    fn toggle_rec_test(&mut self, out: &mut DeferredAction) {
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

    fn toggle_mic_mute(&mut self, from_hotkey: bool, out: &mut DeferredAction) {
        self.config.mic_enabled = !self.config.mic_enabled;
        self.push_audio_atomics();
        let _ = self.config.save();
        if from_hotkey && self.config.beep_on_hotkey {
            play_beep(if self.config.mic_enabled { 740 } else { 360 }, 65);
        }
        out.repaint = true;
    }

    fn refresh_telemetry(&mut self, out: &mut DeferredAction) {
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

    fn update_slider_from_x(&mut self, x: i32) {
        let rc = match self.drag {
            DragTarget::GameSlider => self.game_slider_rc,
            DragTarget::MicSlider => self.mic_slider_rc,
            DragTarget::None => return,
        };
        let w = (rc.right - rc.left).max(1) as f32;
        let frac = ((x - rc.left) as f32 / w).clamp(0.0, 1.0);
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

    fn rebuild_layout_hitboxes(&mut self) {
        let dpi = self.dpi as i32;
        let s = |px: i32| (px * dpi + 48) / 96;
        self.hit_boxes.clear();

        // Top toolbar controls
        self.hit_boxes.push(HitBox {
            rc: RECT { left: s(740), top: s(10), right: s(846), bottom: s(34) },
            action: HitAction::TogglePreview,
        });
        self.hit_boxes.push(HitBox {
            rc: RECT { left: s(858), top: s(10), right: s(944), bottom: s(34) },
            action: HitAction::ToggleTray,
        });
        self.hit_boxes.push(HitBox {
            rc: RECT { left: s(956), top: s(9), right: s(1030), bottom: s(34) },
            action: HitAction::OpenSettings,
        });

        // Scenes header '+' & 4 scene rows
        self.hit_boxes.push(HitBox {
            rc: RECT { left: s(84), top: s(417), right: s(106), bottom: s(437) },
            action: HitAction::OpenSources,
        });
        for i in 0..ScenePreset::ALL.len() {
            let y0 = s(442 + i as i32 * 31);
            self.hit_boxes.push(HitBox {
                rc: RECT { left: s(16), top: y0, right: s(340), bottom: y0 + s(30) },
                action: HitAction::SelectScene(i),
            });
        }

        // Sources header '+' & Refresh
        self.hit_boxes.push(HitBox {
            rc: RECT { left: s(426), top: s(417), right: s(448), bottom: s(437) },
            action: HitAction::OpenSources,
        });
        self.hit_boxes.push(HitBox {
            rc: RECT { left: s(634), top: s(417), right: s(682), bottom: s(437) },
            action: HitAction::RefreshSources,
        });

        // 4 source rows (left eye toggle, right config click)
        for i in 0..4usize {
            let y0 = s(442 + i as i32 * 31);
            self.hit_boxes.push(HitBox {
                rc: RECT { left: s(358), top: y0, right: s(392), bottom: y0 + s(30) },
                action: HitAction::ToggleSource(i),
            });
            self.hit_boxes.push(HitBox {
                rc: RECT { left: s(392), top: y0, right: s(682), bottom: y0 + s(30) },
                action: HitAction::ConfigureSource(i),
            });
        }

        // Mixer header gear & 2 track sliders + mute buttons
        self.hit_boxes.push(HitBox {
            rc: RECT { left: s(998), top: s(417), right: s(1030), bottom: s(437) },
            action: HitAction::OpenSettings,
        });

        self.game_slider_rc = RECT {
            left: s(716),
            top: s(480),
            right: s(964),
            bottom: s(500),
        };
        self.hit_boxes.push(HitBox {
            rc: self.game_slider_rc,
            action: HitAction::GameSlider,
        });
        self.hit_boxes.push(HitBox {
            rc: RECT { left: s(972), top: s(476), right: s(1018), bottom: s(502) },
            action: HitAction::ToggleGameMute,
        });

        self.mic_slider_rc = RECT {
            left: s(716),
            top: s(540),
            right: s(964),
            bottom: s(560),
        };
        self.hit_boxes.push(HitBox {
            rc: self.mic_slider_rc,
            action: HitAction::MicSlider,
        });
        self.hit_boxes.push(HitBox {
            rc: RECT { left: s(972), top: s(536), right: s(1018), bottom: s(562) },
            action: HitAction::ToggleMicMute,
        });

        // Bottom bar: Platform pill (left), REC circle, Settings circle, Go Live button (right)
        self.hit_boxes.push(HitBox {
            rc: RECT { left: s(16), top: s(594), right: s(196), bottom: s(624) },
            action: HitAction::OpenSettings,
        });
        self.hit_boxes.push(HitBox {
            rc: RECT { left: s(788), top: s(592), right: s(826), bottom: s(626) },
            action: HitAction::ToggleRec,
        });
        self.hit_boxes.push(HitBox {
            rc: RECT { left: s(838), top: s(592), right: s(874), bottom: s(626) },
            action: HitAction::OpenSettings,
        });
        self.hit_boxes.push(HitBox {
            rc: RECT { left: s(886), top: s(592), right: s(1028), bottom: s(626) },
            action: HitAction::ToggleLive,
        });
    }

    fn hit_test(&self, x: i32, y: i32) -> Option<HitAction> {
        for hb in &self.hit_boxes {
            if x >= hb.rc.left && x <= hb.rc.right && y >= hb.rc.top && y <= hb.rc.bottom {
                return Some(hb.action);
            }
        }
        None
    }
}

pub fn run_app() {
    unsafe {
        let hinstance = GetModuleHandleW(None).unwrap_or_default();
        let class_name = w!("StreamFryMainWindow");
        let app_icon = create_dot_icon(0x80, 0xF5, 0xD2);

        let wc = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW | CS_DBLCLKS,
            lpfnWndProc: Some(wnd_proc),
            hInstance: hinstance.into(),
            hIcon: app_icon,
            hbrBackground: HBRUSH::default(), // double-buffered WM_PAINT
            lpszClassName: class_name,
            ..Default::default()
        };
        RegisterClassW(&wc);

        let scr_w = GetSystemMetrics(SM_CXSCREEN);
        let scr_h = GetSystemMetrics(SM_CYSCREEN);
        let x = ((scr_w - WIN_W) / 2).max(16);
        let y = ((scr_h - WIN_H) / 2).max(16);

        let style = WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_CLIPCHILDREN | WS_VISIBLE;
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            class_name,
            w!("StreamFry — Gameplay Studio"),
            style,
            x,
            y,
            WIN_W,
            WIN_H,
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
            right: (CLIENT_W * dpi as i32 + 48) / 96,
            bottom: (CLIENT_H * dpi as i32 + 48) / 96,
        };
        let _ = AdjustWindowRectExForDpi(&mut adj, style, false, WINDOW_EX_STYLE(0), dpi);
        let scaled_w = adj.right - adj.left;
        let scaled_h = adj.bottom - adj.top;
        let cx = ((scr_w - scaled_w) / 2).max(10);
        let cy = ((scr_h - scaled_h) / 2).max(10);
        let _ = SetWindowPos(hwnd, None, cx, cy, scaled_w, scaled_h, SWP_NOZORDER);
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
            init_studio(hwnd);
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1), // handled by double-buffered paint
        WM_PAINT => {
            paint_studio(hwnd);
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let x = (lparam.0 & 0xFFFF) as i16 as i32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            let mut need_repaint = false;
            let mut hand = false;

            APP.with(|c| {
                if let Ok(mut b) = c.try_borrow_mut() {
                    if let Some(app) = b.as_mut() {
                        if app.drag != DragTarget::None {
                            app.update_slider_from_x(x);
                            need_repaint = true;
                            hand = true;
                        } else {
                            let hit = app.hit_test(x, y);
                            hand = hit.is_some();
                            if app.hover_action != hit {
                                app.hover_action = hit;
                                need_repaint = true;
                            }
                        }
                    }
                }
            });

            if let Ok(cur) = LoadCursorW(None, if hand { IDC_HAND } else { IDC_ARROW }) {
                let _ = SetCursor(cur);
            }
            if need_repaint {
                let _ = InvalidateRect(hwnd, None, false);
            }
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let x = (lparam.0 & 0xFFFF) as i16 as i32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            let mut out = DeferredAction::default();
            let mut start_drag = false;

            APP.with(|c| {
                if let Ok(mut b) = c.try_borrow_mut() {
                    if let Some(app) = b.as_mut() {
                        if let Some(act) = app.hit_test(x, y) {
                            match act {
                                HitAction::TogglePreview => {
                                    app.config.preview_enabled = !app.config.preview_enabled;
                                    let en = app.config.preview_enabled;
                                    out.set_preview_timer = Some(en);
                                    if en {
                                        app.update_preview_frame();
                                    }
                                    let _ = app.config.save();
                                    out.repaint = true;
                                }
                                HitAction::ToggleTray => {
                                    app.config.minimize_to_tray = !app.config.minimize_to_tray;
                                    let _ = app.config.save();
                                    out.repaint = true;
                                }
                                HitAction::OpenSettings => {
                                    out.open_settings = true;
                                }
                                HitAction::OpenSources => {
                                    out.open_sources = true;
                                }
                                HitAction::RefreshSources => {
                                    app.windows = list_capturable_windows(hwnd);
                                    app.update_preview_frame();
                                    out.repaint = true;
                                }
                                HitAction::SelectScene(idx) => {
                                    if let Some(&scene) = ScenePreset::ALL.get(idx) {
                                        app.apply_scene(scene);
                                        out.repaint = true;
                                    }
                                }
                                HitAction::ToggleSource(idx) => {
                                    match idx {
                                        0 => app.config.capture_mode = CaptureMode::Display,
                                        1 => {
                                            app.config.capture_mode = CaptureMode::Window;
                                            if app.config.window_title.is_none() {
                                                app.windows = list_capturable_windows(hwnd);
                                                app.config.window_title =
                                                    app.windows.first().map(|w| w.title.clone());
                                            }
                                        }
                                        2 => app.config.webcam_enabled = !app.config.webcam_enabled,
                                        3 => {
                                            if app.config.image_overlay_path.is_none() {
                                                out.open_sources = true;
                                            } else {
                                                app.config.image_overlay_enabled =
                                                    !app.config.image_overlay_enabled;
                                            }
                                        }
                                        _ => {}
                                    }
                                    let _ = app.config.save();
                                    app.update_preview_frame();
                                    out.repaint = true;
                                }
                                HitAction::ConfigureSource(_) => {
                                    out.open_sources = true;
                                }
                                HitAction::GameSlider => {
                                    app.drag = DragTarget::GameSlider;
                                    app.update_slider_from_x(x);
                                    start_drag = true;
                                    out.repaint = true;
                                }
                                HitAction::MicSlider => {
                                    app.drag = DragTarget::MicSlider;
                                    app.update_slider_from_x(x);
                                    start_drag = true;
                                    out.repaint = true;
                                }
                                HitAction::ToggleGameMute => {
                                    app.config.game_audio_enabled = !app.config.game_audio_enabled;
                                    app.push_audio_atomics();
                                    let _ = app.config.save();
                                    out.repaint = true;
                                }
                                HitAction::ToggleMicMute => {
                                    app.toggle_mic_mute(false, &mut out);
                                }
                                HitAction::ToggleRec => {
                                    app.toggle_rec_test(&mut out);
                                }
                                HitAction::ToggleLive => {
                                    app.toggle_live(false, &mut out);
                                }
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
            let mut was_dragging = false;
            APP.with(|c| {
                if let Ok(mut b) = c.try_borrow_mut() {
                    if let Some(app) = b.as_mut() {
                        if app.drag != DragTarget::None {
                            app.drag = DragTarget::None;
                            let _ = app.config.save();
                            was_dragging = true;
                        }
                    }
                }
            });
            if was_dragging {
                let _ = ReleaseCapture();
            }
            LRESULT(0)
        }
        WM_LBUTTONDBLCLK => {
            let x = (lparam.0 & 0xFFFF) as i16 as i32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            let mut open_src = false;
            APP.with(|c| {
                if let Ok(b) = c.try_borrow() {
                    if let Some(app) = b.as_ref() {
                        if matches!(
                            app.hit_test(x, y),
                            Some(HitAction::ConfigureSource(_) | HitAction::SelectScene(_))
                        ) {
                            open_src = true;
                        }
                    }
                }
            });
            if open_src {
                open_sources_modal(hwnd);
            }
            LRESULT(0)
        }
        WM_HOTKEY => {
            let id = wparam.0 as i32;
            let mut out = DeferredAction::default();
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
                let mut out = DeferredAction::default();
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
                            if app.config.preview_enabled && !app.in_tray {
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
            let mut out = DeferredAction::default();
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
            if wparam.0 == SIZE_MINIMIZED {
                let mut out = DeferredAction::default();
                APP.with(|c| {
                    if let Ok(mut b) = c.try_borrow_mut() {
                        if let Some(app) = b.as_mut() {
                            if app.config.minimize_to_tray && !app.in_tray {
                                app.in_tray = true;
                                out.hide_to_tray = true;
                            }
                        }
                    }
                });
                out.apply(hwnd);
            }
            LRESULT(0)
        }
        WM_TRAY_ICON => {
            let ev = (lparam.0 & 0xFFFF) as u32;
            if ev == WM_LBUTTONDBLCLK || ev == WM_LBUTTONUP {
                let mut out = DeferredAction::default();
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
            let mut out = DeferredAction::default();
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

unsafe fn init_studio(hwnd: HWND) {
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

    let gdi = StudioGdi::new(s);

    let _ = RegisterHotKey(hwnd, HOTKEY_LIVE, HOT_KEY_MODIFIERS(0), VK_F9.0 as u32);
    let _ = RegisterHotKey(hwnd, HOTKEY_MIC, HOT_KEY_MODIFIERS(0), VK_F10.0 as u32);

    let mut nid = NOTIFYICONDATAW::default();
    nid.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
    nid.hWnd = hwnd;
    nid.uID = 1;
    nid.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
    nid.uCallbackMessage = WM_TRAY_ICON;
    nid.hIcon = gdi.icon_ready;
    write_wide_buf(&mut nid.szTip, "StreamFry (READY) | F9=Live F10=Mic");
    let tray_added = Shell_NotifyIconW(NIM_ADD, &nid).as_bool();

    let _ = SetTimer(hwnd, TIMER_TELEMETRY, 250, None);
    if config.preview_enabled {
        let _ = SetTimer(hwnd, TIMER_PREVIEW, PREVIEW_INTERVAL_MS, None);
    }

    let mut app = StudioApp {
        dpi,
        gdi,
        config,
        hardware,
        windows,
        mics,
        audio_controls,
        engine: StreamEngine::new(),
        preview: PreviewSurface::new(),
        telemetry: StreamTelemetry::default(),
        hit_boxes: Vec::new(),
        hover_action: None,
        drag: DragTarget::None,
        game_slider_rc: RECT::default(),
        mic_slider_rc: RECT::default(),
        in_tray: false,
        tray_added,
        last_tray_state: 0,
        quitting: false,
    };
    app.rebuild_layout_hitboxes();
    if app.config.preview_enabled {
        app.update_preview_frame();
    }

    APP.with(|c| *c.borrow_mut() = Some(app));
}

unsafe fn open_settings_modal(hwnd: HWND) {
    let snapshot = APP.with(|c| {
        c.try_borrow()
            .ok()
            .and_then(|b| b.as_ref().map(|a| (a.config.clone(), a.mics.clone())))
    });
    let Some((mut cfg, mics)) = snapshot else {
        return;
    };
    if show_settings_dialog(hwnd, &mut cfg, &mics) {
        let _ = cfg.save();
        APP.with(|c| {
            if let Ok(mut b) = c.try_borrow_mut() {
                if let Some(app) = b.as_mut() {
                    app.config = cfg;
                    app.push_audio_atomics();
                    app.update_preview_frame();
                }
            }
        });
        let _ = InvalidateRect(hwnd, None, false);
    }
}

unsafe fn open_sources_modal(hwnd: HWND) {
    let snapshot = APP.with(|c| {
        c.try_borrow().ok().and_then(|b| {
            b.as_ref()
                .map(|a| (a.config.clone(), a.hardware.clone(), a.windows.clone()))
        })
    });
    let Some((mut cfg, hw, mut wins)) = snapshot else {
        return;
    };
    if show_sources_dialog(hwnd, &mut cfg, &hw, &mut wins) {
        let _ = cfg.save();
        APP.with(|c| {
            if let Ok(mut b) = c.try_borrow_mut() {
                if let Some(app) = b.as_mut() {
                    app.config = cfg;
                    app.windows = wins;
                    app.update_preview_frame();
                }
            }
        });
        let _ = InvalidateRect(hwnd, None, false);
    }
}

unsafe fn paint_studio(hwnd: HWND) {
    let mut ps = PAINTSTRUCT::default();
    let screen_dc = BeginPaint(hwnd, &mut ps);
    let mut cli = RECT::default();
    let _ = GetClientRect(hwnd, &mut cli);
    let cw = (cli.right - cli.left).max(1);
    let ch = (cli.bottom - cli.top).max(1);

    // Double-buffered offscreen DC -> ZERO flicker
    let mem_dc = CreateCompatibleDC(screen_dc);
    let mem_bmp = CreateCompatibleBitmap(screen_dc, cw, ch);
    let old_bmp = SelectObject(mem_dc, HGDIOBJ(mem_bmp.0));

    APP.with(|c| {
        let Ok(b) = c.try_borrow() else {
            return;
        };
        let Some(app) = b.as_ref() else {
            return;
        };
        let s = |px: i32| app.s(px);

        // 1. Base studio chrome fill (#17242D)
        fill_solid(mem_dc, cli, COL_CHROME);

        // 2. Top Toolbar (y: 0..42)
        draw_hline(mem_dc, 0, cw, s(42), COL_BORDER);
        // Mint brand mark + title
        draw_circle(mem_dc, s(22), s(21), s(7), COL_MINT, COL_MINT);
        draw_text(
            mem_dc,
            "StreamFry",
            RECT { left: s(36), top: s(8), right: s(150), bottom: s(34) },
            app.gdi.font_brand,
            COL_TEXT,
            DT_LEFT | DT_VCENTER | DT_SINGLELINE,
        );
        // Hardware & Quality summary chip
        let hw_badge = format!(
            "{}  ·  {}  ·  {}",
            app.hardware.gpu_name,
            app.config.quality.dimensions().1.to_string() + "p" + &app.config.quality.fps().to_string(),
            app.hardware.resolve_encoder(app.config.encoder).label()
        );
        draw_text(
            mem_dc,
            &hw_badge,
            RECT { left: s(142), top: s(10), right: s(710), bottom: s(34) },
            app.gdi.font_small,
            COL_MUTED,
            DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
        );

        // Right toolbar pill switches (Streamlabs top-right look)
        draw_toggle_pill(
            mem_dc,
            s(740),
            s(12),
            s(106),
            s(20),
            "Preview",
            app.config.preview_enabled,
            app.gdi.font_small,
            s,
        );
        draw_toggle_pill(
            mem_dc,
            s(858),
            s(12),
            s(86),
            s(20),
            "Tray",
            app.config.minimize_to_tray,
            app.gdi.font_small,
            s,
        );
        // Settings button
        let set_bg = if app.hover_action == Some(HitAction::OpenSettings) {
            COL_ROW_SEL
        } else {
            COL_ROW_HOV
        };
        draw_round_rect(
            mem_dc,
            RECT { left: s(956), top: s(9), right: s(1030), bottom: s(34) },
            s(6),
            set_bg,
            COL_BORDER,
        );
        draw_text(
            mem_dc,
            "Settings",
            RECT { left: s(956), top: s(9), right: s(1030), bottom: s(34) },
            app.gdi.font_small,
            COL_TEXT,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE,
        );

        // 3. Wide Cinema Preview Well (y: 48..326)
        let well_rc = RECT {
            left: s(14),
            top: s(48),
            right: s(CLIENT_W - 14),
            bottom: s(326),
        };
        fill_solid(mem_dc, well_rc, COL_WELL);

        // Exact 16:9 black canvas centered inside the well (480x270)
        let canvas_rc = RECT {
            left: s(282),
            top: s(52),
            right: s(762),
            bottom: s(322),
        };
        fill_solid(mem_dc, canvas_rc, COL_CANVAS);

        if app.config.preview_enabled {
            if let Some(ref surf) = app.preview {
                surf.blit_to(mem_dc, canvas_rc);
            }
        } else {
            draw_text(
                mem_dc,
                "Preview Paused  —  0% GPU / CPU Preview Load",
                canvas_rc,
                app.gdi.font_body,
                COL_MUTED,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE,
            );
        }

        // Subtle Streamlabs grab handle pill under preview
        draw_round_rect(
            mem_dc,
            RECT { left: s(508), top: s(332), right: s(536), bottom: s(336) },
            s(2),
            COL_MUTED,
            COL_MUTED,
        );

        // 4. Mini Feed / Stream Telemetry Strip (y: 342..404)
        draw_text(
            mem_dc,
            "Stream Feed",
            RECT { left: s(16), top: s(342), right: s(180), bottom: s(362) },
            app.gdi.font_heading,
            COL_TEXT,
            DT_LEFT | DT_VCENTER | DT_SINGLELINE,
        );
        // Right side status indicator badge
        let (badge_col, badge_txt) = match &app.telemetry.state {
            StreamState::Live => (COL_RED, "● LIVE"),
            StreamState::Testing => (COL_AMBER, "● RECORDING TEST"),
            StreamState::Starting => (COL_AMBER, "● CONNECTING"),
            StreamState::Reconnecting => (COL_AMBER, "● RECONNECTING"),
            StreamState::Error(_) => (COL_RED, "● ERROR"),
            StreamState::Idle => (COL_MINT, "● READY"),
        };
        draw_text(
            mem_dc,
            badge_txt,
            RECT { left: s(820), top: s(342), right: s(1028), bottom: s(362) },
            app.gdi.font_micro,
            badge_col,
            DT_RIGHT | DT_VCENTER | DT_SINGLELINE,
        );

        let feed_rc = RECT {
            left: s(14),
            top: s(366),
            right: s(CLIENT_W - 14),
            bottom: s(398),
        };
        draw_round_rect(mem_dc, feed_rc, s(4), COL_WELL, COL_BORDER);
        let feed_text = if matches!(
            app.telemetry.state,
            StreamState::Live | StreamState::Testing
        ) {
            format!(
                "{}   |   Time: {}   |   {:.1} fps   |   {:.0} kbps   |   Dropped: {}   |   RAM: {:.1} MB",
                app.telemetry.last_message,
                format_uptime(app.telemetry.elapsed_secs),
                app.telemetry.fps,
                app.telemetry.bitrate_kbps,
                app.telemetry.dropped_frames,
                app.telemetry.total_ram_mb
            )
        } else if matches!(app.telemetry.state, StreamState::Error(_)) {
            app.telemetry.last_message.clone()
        } else {
            format!(
                "Ready to stream to {}   ·   Press F9 to Go Live, F10 to Mute Mic   ·   RAM: {:.1} MB",
                app.config.platform.label(),
                app.telemetry.total_ram_mb
            )
        };
        draw_text(
            mem_dc,
            &feed_text,
            feed_rc,
            app.gdi.font_small,
            if matches!(app.telemetry.state, StreamState::Live) {
                COL_TEXT
            } else {
                COL_MUTED
            },
            DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
        );

        // Grab handle pill under Stream Feed
        draw_round_rect(
            mem_dc,
            RECT { left: s(508), top: s(404), right: s(536), bottom: s(408) },
            s(2),
            COL_MUTED,
            COL_MUTED,
        );

        // 5. Three-Column Studio Dock: Scenes | Sources | Mixer (y: 414..574)
        // --- Column 1: Scenes ---
        draw_text(
            mem_dc,
            "v  Scenes",
            RECT { left: s(16), top: s(415), right: s(86), bottom: s(437) },
            app.gdi.font_heading,
            COL_TEXT,
            DT_LEFT | DT_VCENTER | DT_SINGLELINE,
        );
        draw_plus_badge(mem_dc, s(95), s(426), s(8), app.gdi.font_micro);

        let scenes_box = RECT { left: s(14), top: s(440), right: s(342), bottom: s(572) };
        draw_round_rect(mem_dc, scenes_box, s(5), COL_WELL, COL_BORDER);

        for (i, scene) in ScenePreset::ALL.iter().enumerate() {
            let y0 = s(442 + i as i32 * 31);
            let row_rc = RECT { left: s(16), top: y0, right: s(340), bottom: y0 + s(30) };
            let selected = app.config.active_scene == *scene;
            let hovered = app.hover_action == Some(HitAction::SelectScene(i));
            if selected {
                fill_solid(mem_dc, row_rc, COL_ROW_SEL);
            } else if hovered {
                fill_solid(mem_dc, row_rc, COL_ROW_HOV);
            }
            let text_rc = RECT { left: s(28), top: y0, right: s(332), bottom: y0 + s(30) };
            draw_text(
                mem_dc,
                scene.label(),
                text_rc,
                if selected { app.gdi.font_bold } else { app.gdi.font_body },
                if selected { COL_TEXT } else { COL_MUTED },
                DT_LEFT | DT_VCENTER | DT_SINGLELINE,
            );
        }

        // --- Column 2: Sources ---
        draw_text(
            mem_dc,
            "Sources",
            RECT { left: s(358), top: s(415), right: s(426), bottom: s(437) },
            app.gdi.font_heading,
            COL_TEXT,
            DT_LEFT | DT_VCENTER | DT_SINGLELINE,
        );
        draw_plus_badge(mem_dc, s(437), s(426), s(8), app.gdi.font_micro);
        draw_text(
            mem_dc,
            "Refresh",
            RECT { left: s(632), top: s(416), right: s(684), bottom: s(436) },
            app.gdi.font_micro,
            if app.hover_action == Some(HitAction::RefreshSources) {
                COL_MINT
            } else {
                COL_MUTED
            },
            DT_RIGHT | DT_VCENTER | DT_SINGLELINE,
        );

        let sources_box = RECT { left: s(356), top: s(440), right: s(684), bottom: s(572) };
        draw_round_rect(mem_dc, sources_box, s(5), COL_WELL, COL_BORDER);

        let disp_name = app.hardware.display_by_index(app.config.display_index).name;
        let win_name = app
            .config
            .window_title
            .clone()
            .unwrap_or_else(|| "Click to choose window".into());
        let cam_name = app
            .config
            .webcam_name
            .clone()
            .unwrap_or_else(|| "No webcam".into());
        let png_name = app
            .config
            .image_overlay_path
            .as_deref()
            .and_then(|p| Path::new(p).file_name().and_then(|n| n.to_str()))
            .map(|n| n.to_string())
            .unwrap_or_else(|| "Browse PNG...".into());

        let source_rows = [
            (
                app.config.capture_mode == CaptureMode::Display,
                "Display Capture",
                disp_name,
            ),
            (
                app.config.capture_mode == CaptureMode::Window,
                "Window Capture",
                win_name,
            ),
            (app.config.webcam_enabled, "Webcam PiP", cam_name),
            (app.config.image_overlay_enabled, "PNG Overlay", png_name),
        ];

        for (i, (active, title, sub)) in source_rows.iter().enumerate() {
            let y0 = s(442 + i as i32 * 31);
            let row_rc = RECT { left: s(358), top: y0, right: s(682), bottom: y0 + s(30) };
            let hovered = matches!(
                app.hover_action,
                Some(HitAction::ToggleSource(k) | HitAction::ConfigureSource(k)) if k == i
            );
            if hovered {
                fill_solid(mem_dc, row_rc, COL_ROW_HOV);
            } else if *active && i < 2 {
                fill_solid(mem_dc, row_rc, COL_ROW_SEL);
            }

            // Eye / active dot on left
            let dot_col = if *active { COL_MINT } else { COL_SLIDER_TRK };
            draw_circle(mem_dc, s(375), y0 + s(15), s(4), dot_col, dot_col);

            // Title + subtle right detail
            draw_text(
                mem_dc,
                title,
                RECT { left: s(390), top: y0, right: s(522), bottom: y0 + s(30) },
                if *active { app.gdi.font_body } else { app.gdi.font_small },
                if *active { COL_TEXT } else { COL_MUTED },
                DT_LEFT | DT_VCENTER | DT_SINGLELINE,
            );
            draw_text(
                mem_dc,
                sub,
                RECT { left: s(524), top: y0, right: s(674), bottom: y0 + s(30) },
                app.gdi.font_micro,
                COL_MUTED,
                DT_RIGHT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
            );
        }

        // --- Column 3: Mixer (Streamlabs-style mint sliders + segmented dB meters!) ---
        draw_text(
            mem_dc,
            "Mixer",
            RECT { left: s(700), top: s(415), right: s(820), bottom: s(437) },
            app.gdi.font_heading,
            COL_TEXT,
            DT_LEFT | DT_VCENTER | DT_SINGLELINE,
        );
        draw_text(
            mem_dc,
            "Config",
            RECT { left: s(980), top: s(416), right: s(1028), bottom: s(436) },
            app.gdi.font_micro,
            COL_MUTED,
            DT_RIGHT | DT_VCENTER | DT_SINGLELINE,
        );

        let mixer_box = RECT { left: s(698), top: s(440), right: s(1030), bottom: s(572) };
        draw_round_rect(mem_dc, mixer_box, s(5), COL_WELL, COL_BORDER);

        draw_mixer_channel(
            mem_dc,
            s(716),
            s(450),
            s(1014),
            "Game Audio (Desktop)",
            app.config.game_audio_enabled,
            app.config.game_volume_pct,
            app.audio_controls.game_peak(),
            app.game_slider_rc,
            &app.gdi,
            s,
        );

        draw_mixer_channel(
            mem_dc,
            s(716),
            s(510),
            s(1014),
            if app.config.mic_noise_gate {
                "Microphone  (Gate)"
            } else {
                "Microphone"
            },
            app.config.mic_enabled,
            app.config.mic_volume_pct,
            app.audio_controls.mic_peak(),
            app.mic_slider_rc,
            &app.gdi,
            s,
        );

        // 6. Bottom Action Bar (y: 582..636) — exact Streamlabs footer!
        draw_hline(mem_dc, 0, cw, s(582), COL_BORDER);

        // Subtle purple platform pill on bottom-left (echoes Streamlabs bottom-left chip)
        let plat_rc = RECT { left: s(16), top: s(594), right: s(196), bottom: s(624) };
        draw_round_rect(mem_dc, plat_rc, s(6), COL_PILL_BG, COL_BORDER);
        draw_text(
            mem_dc,
            app.config.platform.label(),
            plat_rc,
            app.gdi.font_micro,
            COL_TEXT,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
        );

        // Compact live telemetry & hotkeys next to pill
        let foot_info = format!(
            "RAM: {:.1} MB   ·   F9 Go Live   ·   F10 Mute Mic",
            app.telemetry.total_ram_mb
        );
        draw_text(
            mem_dc,
            &foot_info,
            RECT { left: s(210), top: s(594), right: s(660), bottom: s(624) },
            app.gdi.font_small,
            COL_MUTED,
            DT_LEFT | DT_VCENTER | DT_SINGLELINE,
        );

        // Right footer: "Test Clip" label + circular REC button + circular Settings + Mint Go Live!
        let is_testing = matches!(app.telemetry.state, StreamState::Testing);
        let is_live = app.engine.is_active() && !is_testing;

        draw_text(
            mem_dc,
            if is_testing { "Recording MP4" } else { "Test Clip" },
            RECT { left: s(680), top: s(594), right: s(780), bottom: s(624) },
            app.gdi.font_small,
            if is_testing { COL_AMBER } else { COL_MUTED },
            DT_RIGHT | DT_VCENTER | DT_SINGLELINE,
        );

        // Circular REC button (exact Streamlabs look)
        let rec_cx = s(807);
        let rec_cy = s(609);
        let rec_r = s(16);
        let rec_bg = if is_testing { COL_RED } else { COLORREF(0x002B_324E) };
        let rec_ring = if is_testing { COL_TEXT } else { COL_RED };
        draw_circle(mem_dc, rec_cx, rec_cy, rec_r, rec_bg, rec_ring);
        draw_text(
            mem_dc,
            if is_testing { "STOP" } else { "REC" },
            RECT {
                left: rec_cx - rec_r,
                top: rec_cy - rec_r,
                right: rec_cx + rec_r,
                bottom: rec_cy + rec_r,
            },
            app.gdi.font_micro,
            if is_testing { COL_TEXT } else { COL_RED },
            DT_CENTER | DT_VCENTER | DT_SINGLELINE,
        );

        // Circular Settings button
        let cfg_cx = s(856);
        let cfg_cy = s(609);
        draw_circle(
            mem_dc,
            cfg_cx,
            cfg_cy,
            s(16),
            if app.hover_action == Some(HitAction::OpenSettings) {
                COL_ROW_SEL
            } else {
                COL_ROW_HOV
            },
            COL_BORDER,
        );
        draw_text(
            mem_dc,
            "CFG",
            RECT {
                left: cfg_cx - s(16),
                top: cfg_cy - s(16),
                right: cfg_cx + s(16),
                bottom: cfg_cy + s(16),
            },
            app.gdi.font_micro,
            COL_TEXT,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE,
        );

        // Iconic Mint-Teal "Go Live" button (turns red "End Stream" when live!)
        let live_rc = RECT { left: s(886), top: s(592), right: s(1028), bottom: s(626) };
        let (btn_bg, btn_fg, btn_lbl) = if is_live {
            (COL_RED, COL_TEXT, "End Stream")
        } else {
            (COL_MINT, COL_MINT_TEXT, "Go Live")
        };
        draw_round_rect(mem_dc, live_rc, s(6), btn_bg, btn_bg);
        draw_text(
            mem_dc,
            btn_lbl,
            live_rc,
            app.gdi.font_bold,
            btn_fg,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE,
        );
    });

    let _ = BitBlt(screen_dc, 0, 0, cw, ch, mem_dc, 0, 0, SRCCOPY);
    let _ = SelectObject(mem_dc, old_bmp);
    let _ = DeleteObject(HGDIOBJ(mem_bmp.0));
    let _ = DeleteDC(mem_dc);
    let _ = EndPaint(hwnd, &ps);
}

#[allow(clippy::too_many_arguments)]
unsafe fn draw_mixer_channel(
    hdc: HDC,
    left: i32,
    top: i32,
    right: i32,
    name: &str,
    enabled: bool,
    volume_pct: u32,
    peak: f32,
    slider_rc: RECT,
    gdi: &StudioGdi,
    s: impl Fn(i32) -> i32,
) {
    // Channel label (left) + dB value (right)
    draw_text(
        hdc,
        name,
        RECT { left, top, right: right - s(64), bottom: top + s(18) },
        gdi.font_small,
        if enabled { COL_TEXT } else { COL_MUTED },
        DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
    );
    let db_str = format_db(enabled, volume_pct);
    draw_text(
        hdc,
        &db_str,
        RECT { left: right - s(64), top, right, bottom: top + s(18) },
        gdi.font_micro,
        COL_MUTED,
        DT_RIGHT | DT_VCENTER | DT_SINGLELINE,
    );

    // Segmented 3-zone dB peak meter bar (exact Streamlabs look)
    let m_top = top + s(21);
    let m_bot = m_top + s(5);
    let m_w = (right - left).max(10);
    let g_end = left + (m_w * 65) / 100;
    let y_end = left + (m_w * 86) / 100;

    fill_solid(hdc, RECT { left, top: m_top, right: g_end, bottom: m_bot }, COL_M_G_DIM);
    fill_solid(hdc, RECT { left: g_end + 1, top: m_top, right: y_end, bottom: m_bot }, COL_M_Y_DIM);
    fill_solid(hdc, RECT { left: y_end + 1, top: m_top, right, bottom: m_bot }, COL_M_R_DIM);

    let lvl = if enabled { peak.clamp(0.0, 1.0) } else { 0.0 };
    let lit_x = left + (m_w as f32 * lvl) as i32;
    if lit_x > left {
        fill_solid(
            hdc,
            RECT { left, top: m_top, right: lit_x.min(g_end), bottom: m_bot },
            COL_M_G_ON,
        );
        if lit_x > g_end + 1 {
            fill_solid(
                hdc,
                RECT { left: g_end + 1, top: m_top, right: lit_x.min(y_end), bottom: m_bot },
                COL_M_Y_ON,
            );
        }
        if lit_x > y_end + 1 {
            fill_solid(
                hdc,
                RECT { left: y_end + 1, top: m_top, right: lit_x.min(right), bottom: m_bot },
                COL_M_R_ON,
            );
        }
    }

    // Custom mint-teal slider bar + circular white thumb
    let cy = (slider_rc.top + slider_rc.bottom) / 2;
    let trk_h = s(3).max(2);
    let frac = if enabled {
        (volume_pct.min(200) as f32) / 200.0
    } else {
        0.0
    };
    let thumb_x = slider_rc.left + ((slider_rc.right - slider_rc.left) as f32 * frac) as i32;

    draw_round_rect(
        hdc,
        RECT {
            left: slider_rc.left,
            top: cy - trk_h / 2,
            right: slider_rc.right,
            bottom: cy + trk_h / 2 + 1,
        },
        s(2),
        COL_SLIDER_TRK,
        COL_SLIDER_TRK,
    );
    if thumb_x > slider_rc.left {
        draw_round_rect(
            hdc,
            RECT {
                left: slider_rc.left,
                top: cy - trk_h / 2,
                right: thumb_x,
                bottom: cy + trk_h / 2 + 1,
            },
            s(2),
            COL_MINT,
            COL_MINT,
        );
    }
    draw_circle(hdc, thumb_x, cy, s(6), COL_TEXT, COL_TEXT);

    // Mute button on right of slider
    let mute_rc = RECT {
        left: slider_rc.right + s(8),
        top: cy - s(10),
        right,
        bottom: cy + s(10),
    };
    draw_round_rect(
        hdc,
        mute_rc,
        s(4),
        if enabled { COL_ROW_HOV } else { COLORREF(0x0024_244C) },
        if enabled { COL_BORDER } else { COL_RED },
    );
    draw_text(
        hdc,
        if enabled { "ON" } else { "MUTE" },
        mute_rc,
        gdi.font_micro,
        if enabled { COL_MINT } else { COL_RED },
        DT_CENTER | DT_VCENTER | DT_SINGLELINE,
    );
}

#[allow(clippy::too_many_arguments)]
unsafe fn draw_toggle_pill(
    hdc: HDC,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    label: &str,
    on: bool,
    font: HFONT,
    s: impl Fn(i32) -> i32,
) {
    let pill_w = s(36);
    let lbl_rc = RECT {
        left: x,
        top: y,
        right: x + w - pill_w - s(6),
        bottom: y + h,
    };
    draw_text(
        hdc,
        label,
        lbl_rc,
        font,
        if on { COL_TEXT } else { COL_MUTED },
        DT_RIGHT | DT_VCENTER | DT_SINGLELINE,
    );
    let px = x + w - pill_w;
    let pill_rc = RECT {
        left: px,
        top: y + s(1),
        right: px + pill_w,
        bottom: y + h - s(1),
    };
    draw_round_rect(
        hdc,
        pill_rc,
        h / 2,
        if on { COL_MINT } else { COL_TOGGLE_OFF },
        if on { COL_MINT } else { COL_BORDER },
    );
    let knob_r = (h - s(6)) / 2;
    let kx = if on {
        pill_rc.right - knob_r - s(3)
    } else {
        pill_rc.left + knob_r + s(3)
    };
    let ky = (pill_rc.top + pill_rc.bottom) / 2;
    let knob_col = if on { COL_MINT_TEXT } else { COL_TEXT };
    draw_circle(hdc, kx, ky, knob_r.max(4), knob_col, knob_col);
}

unsafe fn draw_plus_badge(hdc: HDC, cx: i32, cy: i32, r: i32, font: HFONT) {
    draw_circle(hdc, cx, cy, r, COL_ROW_SEL, COL_MUTED);
    draw_text(
        hdc,
        "+",
        RECT {
            left: cx - r,
            top: cy - r - 1,
            right: cx + r,
            bottom: cy + r,
        },
        font,
        COL_TEXT,
        DT_CENTER | DT_VCENTER | DT_SINGLELINE,
    );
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
                1 | 3 => app.gdi.icon_live,
                2 => app.gdi.icon_test,
                _ => app.gdi.icon_ready,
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

// --- Low-level GDI drawing helpers ---

unsafe fn fill_solid(hdc: HDC, rc: RECT, col: COLORREF) {
    let br = CreateSolidBrush(col);
    FillRect(hdc, &rc, br);
    let _ = DeleteObject(HGDIOBJ(br.0));
}

unsafe fn draw_hline(hdc: HDC, x0: i32, x1: i32, y: i32, col: COLORREF) {
    fill_solid(hdc, RECT { left: x0, top: y, right: x1, bottom: y + 1 }, col);
}

unsafe fn draw_round_rect(hdc: HDC, rc: RECT, radius: i32, fill: COLORREF, border: COLORREF) {
    let br = CreateSolidBrush(fill);
    let pen = CreatePen(PS_SOLID, 1, border);
    let ob = SelectObject(hdc, HGDIOBJ(br.0));
    let op = SelectObject(hdc, HGDIOBJ(pen.0));
    let _ = RoundRect(hdc, rc.left, rc.top, rc.right, rc.bottom, radius * 2, radius * 2);
    let _ = SelectObject(hdc, ob);
    let _ = SelectObject(hdc, op);
    let _ = DeleteObject(HGDIOBJ(br.0));
    let _ = DeleteObject(HGDIOBJ(pen.0));
}

unsafe fn draw_circle(hdc: HDC, cx: i32, cy: i32, r: i32, fill: COLORREF, border: COLORREF) {
    let br = CreateSolidBrush(fill);
    let pen = CreatePen(PS_SOLID, 1, border);
    let ob = SelectObject(hdc, HGDIOBJ(br.0));
    let op = SelectObject(hdc, HGDIOBJ(pen.0));
    let _ = Ellipse(hdc, cx - r, cy - r, cx + r, cy + r);
    let _ = SelectObject(hdc, ob);
    let _ = SelectObject(hdc, op);
    let _ = DeleteObject(HGDIOBJ(br.0));
    let _ = DeleteObject(HGDIOBJ(pen.0));
}

unsafe fn draw_text(
    hdc: HDC,
    text: &str,
    mut rc: RECT,
    font: HFONT,
    col: COLORREF,
    flags: windows::Win32::Graphics::Gdi::DRAW_TEXT_FORMAT,
) {
    let old = SelectObject(hdc, HGDIOBJ(font.0));
    SetBkMode(hdc, TRANSPARENT);
    SetTextColor(hdc, col);
    let mut wide = to_wide(text);
    DrawTextW(hdc, &mut wide, &mut rc, flags);
    let _ = SelectObject(hdc, old);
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
                let (pr, pg, pb) = if dist > 5.0 { (9, 22, 29) } else { (r, g, b) };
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
