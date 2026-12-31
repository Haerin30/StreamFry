use crate::config::EncoderKind;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::Command;
use windows::Win32::Foundation::{BOOL, CloseHandle, HWND, LPARAM, RECT};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIFactory1, DXGI_ADAPTER_DESC1};
use windows::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO,
};
use windows::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
use windows::Win32::System::Threading::{
    GetCurrentProcessId, OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_VM_READ,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetSystemMetrics, GetWindowLongW, GetWindowRect, GetWindowTextLengthW,
    GetWindowTextW, GetWindowThreadProcessId, IsIconic, IsWindowVisible, GWL_EXSTYLE, SM_CXSCREEN,
    SM_CYSCREEN, WS_EX_TOOLWINDOW,
};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, Clone)]
pub struct DisplayInfo {
    pub index: u32,
    pub name: String,
    pub left: i32,
    pub top: i32,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone)]
pub struct WindowInfo {
    pub hwnd: isize,
    pub title: String,
    pub exe_name: String,
}

impl WindowInfo {
    pub fn display_label(&self) -> String {
        if self.exe_name.is_empty() {
            self.title.clone()
        } else {
            format!("[{}]: {}", self.exe_name, self.title)
        }
    }
}

#[derive(Debug, Clone)]
pub struct HardwareInfo {
    pub gpu_name: String,
    pub ffmpeg_path: Option<PathBuf>,
    pub recommended_encoder: EncoderKind,
    pub displays: Vec<DisplayInfo>,
    pub webcams: Vec<String>,
}

impl HardwareInfo {
    pub fn detect() -> Self {
        let (gpu_name, gpu_vendor_id, displays) = detect_gpu_and_displays();
        let ffmpeg_path = find_ffmpeg();

        let (has_qsv, has_nvenc, has_amf) = if let Some(ref ff) = ffmpeg_path {
            probe_ffmpeg_encoders(ff)
        } else {
            (false, false, false)
        };

        let webcams = if let Some(ref ff) = ffmpeg_path {
            list_dshow_webcams(ff)
        } else {
            Vec::new()
        };

        let recommended_encoder = match gpu_vendor_id {
            0x10DE if has_nvenc => EncoderKind::NvidiaNvenc,
            0x1002 if has_amf => EncoderKind::AmdAmf,
            0x8086 if has_qsv => EncoderKind::IntelQsv,
            _ => {
                if has_nvenc {
                    EncoderKind::NvidiaNvenc
                } else if has_qsv {
                    EncoderKind::IntelQsv
                } else if has_amf {
                    EncoderKind::AmdAmf
                } else {
                    EncoderKind::CpuX264
                }
            }
        };

        Self {
            gpu_name,
            ffmpeg_path,
            recommended_encoder,
            displays,
            webcams,
        }
    }

    pub fn resolve_encoder(&self, requested: EncoderKind) -> EncoderKind {
        match requested {
            EncoderKind::Auto => self.recommended_encoder,
            other => other,
        }
    }

    pub fn display_by_index(&self, idx: u32) -> DisplayInfo {
        self.displays
            .get(idx as usize)
            .cloned()
            .or_else(|| self.displays.first().cloned())
            .unwrap_or_else(|| {
                let (w, h) = detect_screen_resolution();
                DisplayInfo {
                    index: 0,
                    name: format!("Display 1 ({w}x{h})"),
                    left: 0,
                    top: 0,
                    width: w,
                    height: h,
                }
            })
    }
}

pub fn detect_screen_resolution() -> (u32, u32) {
    unsafe {
        let w = GetSystemMetrics(SM_CXSCREEN).max(640) as u32;
        let h = GetSystemMetrics(SM_CYSCREEN).max(480) as u32;
        (w, h)
    }
}

fn detect_gpu_and_displays() -> (String, u32, Vec<DisplayInfo>) {
    unsafe {
        let Ok(factory) = CreateDXGIFactory1::<IDXGIFactory1>() else {
            let (w, h) = detect_screen_resolution();
            return (
                "Unknown GPU".to_string(),
                0,
                vec![DisplayInfo {
                    index: 0,
                    name: format!("Display 1 ({w}x{h})"),
                    left: 0,
                    top: 0,
                    width: w,
                    height: h,
                }],
            );
        };

        let mut best_gpu: Option<(String, u32)> = None;
        let mut fallback_gpu: Option<(String, u32)> = None;

        for idx in 0..8 {
            let Ok(adapter) = factory.EnumAdapters1(idx) else {
                break;
            };
            let Ok(desc): Result<DXGI_ADAPTER_DESC1, _> = adapter.GetDesc1() else {
                continue;
            };
            let len = desc
                .Description
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(desc.Description.len());
            let name = String::from_utf16_lossy(&desc.Description[..len])
                .trim()
                .to_string();
            let vendor = desc.VendorId;

            if vendor != 0x1414 && !name.is_empty() && best_gpu.is_none() {
                best_gpu = Some((name.clone(), vendor));
            }
            if fallback_gpu.is_none() && !name.is_empty() {
                fallback_gpu = Some((name, vendor));
            }
        }

        let displays = detect_monitors();

        let (gpu_name, vendor) = best_gpu
            .or(fallback_gpu)
            .unwrap_or_else(|| ("Unknown GPU".to_string(), 0));
        (gpu_name, vendor, displays)
    }
}

fn detect_monitors() -> Vec<DisplayInfo> {
    struct MonCtx {
        raw: Vec<(bool, RECT)>,
    }

    unsafe extern "system" fn mon_cb(
        hmon: HMONITOR,
        _hdc: HDC,
        _rc: *mut RECT,
        lparam: LPARAM,
    ) -> BOOL {
        let ctx = &mut *(lparam.0 as *mut MonCtx);
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(hmon, &mut info).as_bool() {
            let is_primary = (info.dwFlags & 1) != 0; // MONITORINFOF_PRIMARY
            ctx.raw.push((is_primary, info.rcMonitor));
        }
        BOOL(1)
    }

    let mut ctx = MonCtx { raw: Vec::new() };
    unsafe {
        let _ = EnumDisplayMonitors(
            HDC::default(),
            None,
            Some(mon_cb),
            LPARAM(&mut ctx as *mut MonCtx as isize),
        );
    }

    // Place primary display first so Display 1 matches ddagrab output_idx=0
    ctx.raw.sort_by_key(|(primary, _)| !*primary);

    let mut out = Vec::new();
    for (idx, (_, r)) in ctx.raw.into_iter().enumerate() {
        let w = (r.right - r.left).max(640) as u32;
        let h = (r.bottom - r.top).max(480) as u32;
        out.push(DisplayInfo {
            index: idx as u32,
            name: format!("Display {} ({}x{})", idx + 1, w, h),
            left: r.left,
            top: r.top,
            width: w,
            height: h,
        });
    }

    if out.is_empty() {
        let (w, h) = detect_screen_resolution();
        out.push(DisplayInfo {
            index: 0,
            name: format!("Display 1 ({w}x{h})"),
            left: 0,
            top: 0,
            width: w,
            height: h,
        });
    }
    out
}

pub fn list_capturable_windows(exclude_hwnd: HWND) -> Vec<WindowInfo> {
    struct Ctx {
        exclude: isize,
        out: Vec<WindowInfo>,
    }

    unsafe extern "system" fn enum_cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let ctx = &mut *(lparam.0 as *mut Ctx);
        if hwnd.0 as isize == ctx.exclude {
            return BOOL(1);
        }
        if !IsWindowVisible(hwnd).as_bool() {
            return BOOL(1);
        }
        // Skip invisible DWM-cloaked UWP/system background windows
        let mut cloaked: u32 = 0;
        let _ = DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            &mut cloaked as *mut u32 as *mut _,
            std::mem::size_of::<u32>() as u32,
        );
        if cloaked != 0 {
            return BOOL(1);
        }
        let ex = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
        if (ex & WS_EX_TOOLWINDOW.0) != 0 {
            return BOOL(1);
        }
        let len = GetWindowTextLengthW(hwnd);
        if len <= 0 {
            return BOOL(1);
        }
        let iconic = IsIconic(hwnd).as_bool();
        if !iconic {
            let mut rc = RECT::default();
            if GetWindowRect(hwnd, &mut rc).is_err()
                || (rc.right - rc.left) < 120
                || (rc.bottom - rc.top) < 80
            {
                return BOOL(1);
            }
        }
        let mut buf = vec![0u16; (len + 1) as usize];
        let copied = GetWindowTextW(hwnd, &mut buf);
        let title = String::from_utf16_lossy(&buf[..copied as usize])
            .trim()
            .to_string();
        if title.is_empty()
            || title == "Program Manager"
            || title == "Windows Input Experience"
            || title == "Default IME"
            || title == "MSCTFIME UI"
            || title.starts_with("StreamFry")
        {
            return BOOL(1);
        }
        let exe_name = get_window_exe_name(hwnd);
        ctx.out.push(WindowInfo {
            hwnd: hwnd.0 as isize,
            title,
            exe_name,
        });
        BOOL(1)
    }

    let mut ctx = Ctx {
        exclude: exclude_hwnd.0 as isize,
        out: Vec::new(),
    };
    unsafe {
        let _ = EnumWindows(Some(enum_cb), LPARAM(&mut ctx as *mut Ctx as isize));
    }
    ctx.out.sort_by(|a, b| a.display_label().to_lowercase().cmp(&b.display_label().to_lowercase()));
    ctx.out
}

unsafe fn get_window_exe_name(hwnd: HWND) -> String {
    let mut pid = 0u32;
    let _ = GetWindowThreadProcessId(hwnd, Some(&mut pid));
    if pid == 0 {
        return String::new();
    }
    let Ok(handle) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
        return String::new();
    };
    let mut buf = [0u16; 260];
    let mut len = buf.len() as u32;
    let ok = QueryFullProcessImageNameW(
        handle,
        PROCESS_NAME_WIN32,
        windows::core::PWSTR(buf.as_mut_ptr()),
        &mut len,
    )
    .is_ok();
    let _ = CloseHandle(handle);
    if !ok || len == 0 {
        return String::new();
    }
    let full = String::from_utf16_lossy(&buf[..len as usize]);
    std::path::Path::new(&full)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_string()
}

pub fn list_dshow_webcams(ffmpeg: &PathBuf) -> Vec<String> {
    let output = Command::new(ffmpeg)
        .args(["-hide_banner", "-list_devices", "true", "-f", "dshow", "-i", "dummy"])
        .creation_flags(CREATE_NO_WINDOW)
        .output();
    let Ok(out) = output else {
        return Vec::new();
    };
    // FFmpeg prints DirectShow device list to stderr
    let text = String::from_utf8_lossy(&out.stderr);
    let mut cams = Vec::new();
    for line in text.lines() {
        if line.contains("(video)") {
            if let Some(first_q) = line.find('"') {
                let rest = &line[first_q + 1..];
                if let Some(end_q) = rest.find('"') {
                    let name = rest[..end_q].trim();
                    if !name.is_empty() && !cams.iter().any(|c| c == name) {
                        cams.push(name.to_string());
                    }
                }
            }
        }
    }
    cams
}

fn find_ffmpeg() -> Option<PathBuf> {
    // 1. Next to streamfry.exe
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let local = dir.join("ffmpeg.exe");
            if local.is_file() {
                return Some(local);
            }
        }
    }
    // 2. PATH lookup
    if let Some(path_var) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path_var) {
            let candidate = dir.join("ffmpeg.exe");
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

fn probe_ffmpeg_encoders(ffmpeg: &PathBuf) -> (bool, bool, bool) {
    let output = Command::new(ffmpeg)
        .args(["-hide_banner", "-encoders"])
        .creation_flags(CREATE_NO_WINDOW)
        .output();
    match output {
        Ok(out) => {
            let stdout = String::from_utf8_lossy(&out.stdout);
            (
                stdout.contains("h264_qsv"),
                stdout.contains("h264_nvenc"),
                stdout.contains("h264_amf"),
            )
        }
        Err(_) => (false, false, false),
    }
}

pub fn process_ram_mb(pid: u32) -> f64 {
    unsafe {
        let Ok(handle) = OpenProcess(
            PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_VM_READ,
            false,
            pid,
        ) else {
            return 0.0;
        };
        let mut counters = PROCESS_MEMORY_COUNTERS::default();
        counters.cb = std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
        let ok = K32GetProcessMemoryInfo(handle, &mut counters, counters.cb).as_bool();
        let _ = CloseHandle(handle);
        if ok {
            counters.WorkingSetSize as f64 / (1024.0 * 1024.0)
        } else {
            0.0
        }
    }
}

pub fn self_ram_mb() -> f64 {
    let pid = unsafe { GetCurrentProcessId() };
    process_ram_mb(pid)
}
