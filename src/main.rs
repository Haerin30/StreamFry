#![windows_subsystem = "windows"]

mod audio;
mod config;
mod d2d_theme;
mod hardware;
mod preview;
mod streamer;
mod ui;

use std::fs;
use std::path::PathBuf;
use windows::core::w;
use windows::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::HiDpi::{
    SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowW, SetForegroundWindow, ShowWindow, SW_RESTORE,
};

fn install_panic_logger() {
    std::panic::set_hook(Box::new(|info| {
        let base = std::env::var_os("APPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."));
        let dir = base.join("StreamFry");
        let _ = fs::create_dir_all(&dir);
        let _ = fs::write(dir.join("crash.log"), format!("{info}\n"));
    }));
}

fn main() {
    install_panic_logger();

    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);

        // Enforce single instance so global hotkeys & tray icon stay unique
        let _mutex = CreateMutexW(None, true, w!("Local\\StreamFry_SingleInstance_v1"));
        if GetLastError() == ERROR_ALREADY_EXISTS {
            if let Ok(existing) = FindWindowW(w!("StreamFryMainWindow"), None) {
                if !existing.0.is_null() {
                    let _ = ShowWindow(existing, SW_RESTORE);
                    let _ = SetForegroundWindow(existing);
                }
            }
            return;
        }
    }

    ui::run_app();
}
