use crate::config::EncoderKind;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::Command;
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIFactory1, DXGI_ADAPTER_DESC1};
use windows::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
use windows::Win32::System::Threading::{
    GetCurrentProcessId, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_VM_READ,
};
use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXSCREEN, SM_CYSCREEN};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, Clone)]
pub struct HardwareInfo {
    pub gpu_name: String,
    pub screen_width: u32,
    pub screen_height: u32,
    pub ffmpeg_path: Option<PathBuf>,
    pub recommended_encoder: EncoderKind,
}

impl HardwareInfo {
    pub fn detect() -> Self {
        let (gpu_name, gpu_vendor_id) = detect_primary_gpu();
        let (screen_width, screen_height) = detect_screen_resolution();
        let ffmpeg_path = find_ffmpeg();

        let (has_qsv, has_nvenc, has_amf) = if let Some(ref ff) = ffmpeg_path {
            probe_ffmpeg_encoders(ff)
        } else {
            (false, false, false)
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
            screen_width,
            screen_height,
            ffmpeg_path,
            recommended_encoder,
        }
    }

    pub fn resolve_encoder(&self, requested: EncoderKind) -> EncoderKind {
        match requested {
            EncoderKind::Auto => self.recommended_encoder,
            other => other,
        }
    }

    pub fn summary_line(&self) -> String {
        let enc = match self.recommended_encoder {
            EncoderKind::IntelQsv => "Intel QSV (Zero-Copy)",
            EncoderKind::NvidiaNvenc => "NVIDIA NVENC (Zero-Copy)",
            EncoderKind::AmdAmf => "AMD AMF (Zero-Copy)",
            EncoderKind::CpuX264 | EncoderKind::Auto => "CPU x264",
        };
        format!(
            "{}  |  {}x{}  |  {}",
            self.gpu_name, self.screen_width, self.screen_height, enc
        )
    }
}

pub fn detect_screen_resolution() -> (u32, u32) {
    unsafe {
        let w = GetSystemMetrics(SM_CXSCREEN).max(640) as u32;
        let h = GetSystemMetrics(SM_CYSCREEN).max(480) as u32;
        (w, h)
    }
}

fn detect_primary_gpu() -> (String, u32) {
    unsafe {
        let Ok(factory) = CreateDXGIFactory1::<IDXGIFactory1>() else {
            return ("Unknown GPU".to_string(), 0);
        };
        let mut fallback: Option<(String, u32)> = None;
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
            // Prefer non-software hardware adapter (skip Microsoft Basic Render Driver 0x1414)
            if vendor != 0x1414 && !name.is_empty() {
                return (name, vendor);
            }
            if fallback.is_none() && !name.is_empty() {
                fallback = Some((name, vendor));
            }
        }
        fallback.unwrap_or_else(|| ("Unknown GPU".to_string(), 0))
    }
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
