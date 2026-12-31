use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{LocalFree, HLOCAL};
use windows::Win32::Security::Cryptography::{
    CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Platform {
    YouTube,
    Twitch,
    Facebook,
    Custom,
}

impl Platform {
    pub const ALL: [Platform; 4] = [
        Platform::YouTube,
        Platform::Twitch,
        Platform::Facebook,
        Platform::Custom,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Platform::YouTube => "YouTube Live (RTMPS)",
            Platform::Twitch => "Twitch (RTMPS)",
            Platform::Facebook => "Facebook Live (RTMPS)",
            Platform::Custom => "Custom RTMP / RTMPS",
        }
    }

    pub fn key_id(self) -> &'static str {
        match self {
            Platform::YouTube => "youtube",
            Platform::Twitch => "twitch",
            Platform::Facebook => "facebook",
            Platform::Custom => "custom",
        }
    }

    pub fn default_ingest_url(self) -> &'static str {
        match self {
            Platform::YouTube => "rtmps://a.rtmps.youtube.com/live2",
            Platform::Twitch => "rtmps://live.twitch.tv/app",
            Platform::Facebook => "rtmps://live-api-s.facebook.com:443/rtmp",
            Platform::Custom => "rtmps://",
        }
    }

    pub fn from_index(idx: usize) -> Self {
        Self::ALL.get(idx).copied().unwrap_or(Platform::YouTube)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum QualityPreset {
    P720_30,
    P720_60,
    P1080_30,
    P1080_60,
}

impl QualityPreset {
    pub const ALL: [QualityPreset; 4] = [
        QualityPreset::P720_60,
        QualityPreset::P720_30,
        QualityPreset::P1080_30,
        QualityPreset::P1080_60,
    ];

    pub fn label(self) -> &'static str {
        match self {
            QualityPreset::P720_60 => "720p 60fps — 4500 kbps (Recommended)",
            QualityPreset::P720_30 => "720p 30fps — 3000 kbps (Max Game FPS)",
            QualityPreset::P1080_30 => "1080p 30fps — 4500 kbps (Crisp)",
            QualityPreset::P1080_60 => "1080p 60fps — 6000 kbps (High Load)",
        }
    }

    pub fn dimensions(self) -> (u32, u32) {
        match self {
            QualityPreset::P720_30 | QualityPreset::P720_60 => (1280, 720),
            QualityPreset::P1080_30 | QualityPreset::P1080_60 => (1920, 1080),
        }
    }

    pub fn fps(self) -> u32 {
        match self {
            QualityPreset::P720_30 | QualityPreset::P1080_30 => 30,
            QualityPreset::P720_60 | QualityPreset::P1080_60 => 60,
        }
    }

    pub fn bitrate_kbps(self) -> u32 {
        match self {
            QualityPreset::P720_30 => 3000,
            QualityPreset::P720_60 => 4500,
            QualityPreset::P1080_30 => 4500,
            QualityPreset::P1080_60 => 6000,
        }
    }

    pub fn from_index(idx: usize) -> Self {
        Self::ALL.get(idx).copied().unwrap_or(QualityPreset::P720_60)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AspectMode {
    CenterCrop16x9,
    FullScreenScale,
}

impl AspectMode {
    pub const ALL: [AspectMode; 2] = [AspectMode::CenterCrop16x9, AspectMode::FullScreenScale];

    pub fn label(self) -> &'static str {
        match self {
            AspectMode::CenterCrop16x9 => "16:9 Center Crop",
            AspectMode::FullScreenScale => "Full Screen Fit",
        }
    }

    pub fn from_index(idx: usize) -> Self {
        Self::ALL
            .get(idx)
            .copied()
            .unwrap_or(AspectMode::CenterCrop16x9)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum EncoderKind {
    Auto,
    IntelQsv,
    NvidiaNvenc,
    AmdAmf,
    CpuX264,
}

impl EncoderKind {
    pub const ALL: [EncoderKind; 5] = [
        EncoderKind::Auto,
        EncoderKind::IntelQsv,
        EncoderKind::NvidiaNvenc,
        EncoderKind::AmdAmf,
        EncoderKind::CpuX264,
    ];

    pub fn label(self) -> &'static str {
        match self {
            EncoderKind::Auto => "Auto (GPU)",
            EncoderKind::IntelQsv => "Intel QSV",
            EncoderKind::NvidiaNvenc => "NVIDIA NVENC",
            EncoderKind::AmdAmf => "AMD AMF",
            EncoderKind::CpuX264 => "CPU x264",
        }
    }

    pub fn from_index(idx: usize) -> Self {
        Self::ALL.get(idx).copied().unwrap_or(EncoderKind::Auto)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CaptureMode {
    Display,
    Window,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SourceKind {
    DisplayCapture,
    WindowCapture,
    WebcamPip,
    PngOverlay,
}

impl SourceKind {
    pub const ALL: [SourceKind; 4] = [
        SourceKind::DisplayCapture,
        SourceKind::WindowCapture,
        SourceKind::WebcamPip,
        SourceKind::PngOverlay,
    ];

    pub fn label(self) -> &'static str {
        match self {
            SourceKind::DisplayCapture => "Display Capture",
            SourceKind::WindowCapture => "Window Capture",
            SourceKind::WebcamPip => "Webcam PiP",
            SourceKind::PngOverlay => "PNG Overlay",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            SourceKind::DisplayCapture => "Zero-copy full monitor (fastest FPS)",
            SourceKind::WindowCapture => "Capture a specific game or app window",
            SourceKind::WebcamPip => "Camera picture-in-picture overlay",
            SourceKind::PngOverlay => "Transparent logo or 16:9 stream frame",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceEntry {
    pub kind: SourceKind,
    pub visible: bool,
    pub locked: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ScenePreset {
    GameplayMaxFps,
    GameplayWebcam,
    FullStudio,
    WindowFocus,
}

impl ScenePreset {
    pub const ALL: [ScenePreset; 4] = [
        ScenePreset::GameplayMaxFps,
        ScenePreset::GameplayWebcam,
        ScenePreset::FullStudio,
        ScenePreset::WindowFocus,
    ];

    pub fn label(self) -> &'static str {
        match self {
            ScenePreset::GameplayMaxFps => "Gameplay (Max FPS)",
            ScenePreset::GameplayWebcam => "Gameplay + Webcam",
            ScenePreset::FullStudio => "Full Studio Overlay",
            ScenePreset::WindowFocus => "Window Focus",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum OverlayCorner {
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
    FullFrame,
}

impl OverlayCorner {
    pub const PIP_CORNERS: [OverlayCorner; 4] = [
        OverlayCorner::BottomRight,
        OverlayCorner::BottomLeft,
        OverlayCorner::TopRight,
        OverlayCorner::TopLeft,
    ];

    pub const IMAGE_MODES: [OverlayCorner; 5] = [
        OverlayCorner::TopLeft,
        OverlayCorner::TopRight,
        OverlayCorner::BottomLeft,
        OverlayCorner::BottomRight,
        OverlayCorner::FullFrame,
    ];

    pub fn label(self) -> &'static str {
        match self {
            OverlayCorner::TopLeft => "Top-Left",
            OverlayCorner::TopRight => "Top-Right",
            OverlayCorner::BottomLeft => "Bottom-Left",
            OverlayCorner::BottomRight => "Bottom-Right",
            OverlayCorner::FullFrame => "Full-Frame Border",
        }
    }

    pub fn from_pip_index(idx: usize) -> Self {
        Self::PIP_CORNERS
            .get(idx)
            .copied()
            .unwrap_or(OverlayCorner::BottomRight)
    }

    pub fn from_image_index(idx: usize) -> Self {
        Self::IMAGE_MODES
            .get(idx)
            .copied()
            .unwrap_or(OverlayCorner::TopLeft)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum OverlaySize {
    Small,
    Medium,
    Large,
}

impl OverlaySize {
    pub const ALL: [OverlaySize; 3] = [OverlaySize::Small, OverlaySize::Medium, OverlaySize::Large];

    pub fn label(self) -> &'static str {
        match self {
            OverlaySize::Small => "Small",
            OverlaySize::Medium => "Medium",
            OverlaySize::Large => "Large",
        }
    }

    /// Fraction of canvas width for the overlay/webcam.
    pub fn width_fraction(self) -> f32 {
        match self {
            OverlaySize::Small => 0.18,
            OverlaySize::Medium => 0.25,
            OverlaySize::Large => 0.33,
        }
    }

    pub fn from_index(idx: usize) -> Self {
        Self::ALL.get(idx).copied().unwrap_or(OverlaySize::Medium)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub platform: Platform,
    pub ingest_urls: HashMap<String, String>,
    /// DPAPI-protected base64 stream keys keyed by platform.key_id()
    pub encrypted_keys: HashMap<String, String>,
    pub quality: QualityPreset,
    pub aspect_mode: AspectMode,
    pub encoder: EncoderKind,
    pub active_scene: ScenePreset,
    // Sources
    pub sources: Vec<SourceEntry>,
    pub capture_mode: CaptureMode,
    pub display_index: u32,
    pub window_title: Option<String>,
    pub webcam_enabled: bool,
    pub webcam_name: Option<String>,
    pub webcam_corner: OverlayCorner,
    pub webcam_size: OverlaySize,
    pub image_overlay_enabled: bool,
    pub image_overlay_path: Option<String>,
    pub image_overlay_corner: OverlayCorner,
    pub image_overlay_size: OverlaySize,
    pub preview_enabled: bool,
    // Audio
    pub game_audio_enabled: bool,
    pub game_volume_pct: u32,
    pub mic_enabled: bool,
    pub mic_volume_pct: u32,
    pub mic_noise_gate: bool,
    pub mic_device_id: Option<String>,
    // Options
    pub minimize_to_tray: bool,
    pub beep_on_hotkey: bool,
    pub draw_mouse: bool,
    pub auto_reconnect: bool,
}

impl Default for AppConfig {
    fn default() -> Self {
        let mut ingest_urls = HashMap::new();
        for p in Platform::ALL {
            ingest_urls.insert(p.key_id().to_string(), p.default_ingest_url().to_string());
        }
        Self {
            platform: Platform::YouTube,
            ingest_urls,
            encrypted_keys: HashMap::new(),
            quality: QualityPreset::P720_60,
            aspect_mode: AspectMode::CenterCrop16x9,
            encoder: EncoderKind::Auto,
            active_scene: ScenePreset::GameplayMaxFps,
            sources: vec![SourceEntry {
                kind: SourceKind::DisplayCapture,
                visible: true,
                locked: false,
            }],
            capture_mode: CaptureMode::Display,
            display_index: 0,
            window_title: None,
            webcam_enabled: false,
            webcam_name: None,
            webcam_corner: OverlayCorner::BottomRight,
            webcam_size: OverlaySize::Medium,
            image_overlay_enabled: false,
            image_overlay_path: None,
            image_overlay_corner: OverlayCorner::TopLeft,
            image_overlay_size: OverlaySize::Small,
            preview_enabled: true,
            game_audio_enabled: true,
            game_volume_pct: 100,
            mic_enabled: true,
            mic_volume_pct: 100,
            mic_noise_gate: true,
            mic_device_id: None,
            minimize_to_tray: true,
            beep_on_hotkey: true,
            draw_mouse: true,
            auto_reconnect: true,
        }
    }
}

impl AppConfig {
    pub fn config_path() -> PathBuf {
        let base = std::env::var_os("APPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."));
        base.join("StreamFry").join("config.json")
    }

    pub fn load() -> Self {
        let path = Self::config_path();
        match fs::read_to_string(&path) {
            Ok(text) => serde_json::from_str::<AppConfig>(&text).unwrap_or_default(),
            Err(_) => Self::default(),
        }
    }

    pub fn save(&self) -> Result<(), String> {
        let path = Self::config_path();
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("Failed to create config dir: {e}"))?;
        }
        let json = serde_json::to_string_pretty(self)
            .map_err(|e| format!("Failed to serialize config: {e}"))?;
        fs::write(&path, json).map_err(|e| format!("Failed to write config: {e}"))
    }

    pub fn ingest_url(&self, platform: Platform) -> String {
        self.ingest_urls
            .get(platform.key_id())
            .cloned()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| platform.default_ingest_url().to_string())
    }

    pub fn set_ingest_url(&mut self, platform: Platform, url: String) {
        self.ingest_urls
            .insert(platform.key_id().to_string(), url.trim().to_string());
    }

    pub fn get_stream_key(&self, platform: Platform) -> String {
        match self.encrypted_keys.get(platform.key_id()) {
            Some(enc) if !enc.is_empty() => dpapi_unprotect(enc).unwrap_or_default(),
            _ => String::new(),
        }
    }

    pub fn set_stream_key(&mut self, platform: Platform, raw_key: &str) {
        let trimmed = raw_key.trim();
        if trimmed.is_empty() {
            self.encrypted_keys.remove(platform.key_id());
        } else if let Ok(protected) = dpapi_protect(trimmed) {
            self.encrypted_keys
                .insert(platform.key_id().to_string(), protected);
        }
    }
}

pub fn validate_rtmp_url(url: &str) -> Result<String, String> {
    let trimmed = url.trim().trim_end_matches('/');
    if trimmed.starts_with("rtmp://") || trimmed.starts_with("rtmps://") {
        if trimmed.len() <= 9 {
            return Err("RTMP ingest URL is incomplete.".into());
        }
        if trimmed.chars().any(|c| c.is_whitespace() || c.is_control()) {
            return Err("RTMP ingest URL cannot contain whitespace.".into());
        }
        Ok(trimmed.to_string())
    } else {
        Err("Ingest URL must start with rtmp:// or rtmps://".into())
    }
}

pub fn build_publish_url(ingest_url: &str, stream_key: &str) -> Result<String, String> {
    let cleaned_key: String = stream_key
        .chars()
        .filter(|&c| c != '\u{FEFF}' && c != '\u{200B}' && c != '\u{200C}' && c != '\u{200D}')
        .collect();
    let key = cleaned_key.trim();
    if key.is_empty() {
        return Err("Please enter your Stream Key before going live.".into());
    }
    if key.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err("Stream Key contains invalid whitespace or control characters.".into());
    }
    // If user pasted a complete rtmp:// or rtmps:// publish URL into Stream Key, use it directly
    if key.starts_with("rtmp://") || key.starts_with("rtmps://") {
        return validate_rtmp_url(key);
    }
    let base = validate_rtmp_url(ingest_url)?;
    let key_part = key.trim_start_matches('/');
    if key_part.is_empty() {
        return Err("Please enter your Stream Key before going live.".into());
    }
    Ok(format!("{base}/{key_part}"))
}

pub fn mask_secret(text: &str, secret: &str) -> String {
    if secret.is_empty() {
        return text.to_string();
    }
    text.replace(secret, "••••••••")
}

fn dpapi_protect(plaintext: &str) -> Result<String, String> {
    let bytes = plaintext.as_bytes();
    let in_blob = CRYPT_INTEGER_BLOB {
        cbData: bytes.len() as u32,
        pbData: bytes.as_ptr() as *mut u8,
    };
    let mut out_blob = CRYPT_INTEGER_BLOB::default();
    unsafe {
        CryptProtectData(
            &in_blob,
            PCWSTR::null(),
            None,
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut out_blob,
        )
        .map_err(|e| format!("DPAPI protect failed: {e}"))?;
        let slice = std::slice::from_raw_parts(out_blob.pbData, out_blob.cbData as usize);
        let encoded = B64.encode(slice);
        let _ = LocalFree(HLOCAL(out_blob.pbData as *mut _));
        Ok(encoded)
    }
}

fn dpapi_unprotect(encoded: &str) -> Result<String, String> {
    let bytes = B64
        .decode(encoded)
        .map_err(|e| format!("Base64 decode failed: {e}"))?;
    let in_blob = CRYPT_INTEGER_BLOB {
        cbData: bytes.len() as u32,
        pbData: bytes.as_ptr() as *mut u8,
    };
    let mut out_blob = CRYPT_INTEGER_BLOB::default();
    unsafe {
        CryptUnprotectData(
            &in_blob,
            None,
            None,
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut out_blob,
        )
        .map_err(|e| format!("DPAPI unprotect failed: {e}"))?;
        let slice = std::slice::from_raw_parts(out_blob.pbData, out_blob.cbData as usize);
        let plain = String::from_utf8_lossy(slice).into_owned();
        let _ = LocalFree(HLOCAL(out_blob.pbData as *mut _));
        Ok(plain)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dpapi_roundtrip_and_masking() {
        let secret = "live_test_key_12345_abcde";
        let enc = dpapi_protect(secret).expect("DPAPI protect should succeed");
        assert_ne!(enc, secret);
        let dec = dpapi_unprotect(&enc).expect("DPAPI unprotect should succeed");
        assert_eq!(dec, secret);

        let log = format!("Failed to connect rtmps://a.rtmps.youtube.com/live2/{secret}");
        let masked = mask_secret(&log, secret);
        assert!(!masked.contains(secret));
        assert!(masked.contains("••••••••"));
    }

    #[test]
    fn publish_url_validation() {
        let ok = build_publish_url("rtmps://live.twitch.tv/app/", "live_key_999").unwrap();
        assert_eq!(ok, "rtmps://live.twitch.tv/app/live_key_999");

        let fb = build_publish_url(
            "rtmps://live-api-s.facebook.com:443/rtmp",
            "/FB-123456-0-AbCd",
        )
        .unwrap();
        assert_eq!(fb, "rtmps://live-api-s.facebook.com:443/rtmp/FB-123456-0-AbCd");

        let full = build_publish_url(
            "rtmps://live-api-s.facebook.com:443/rtmp",
            "rtmps://live-api-s.facebook.com:443/rtmp/FB-123456-0-AbCd",
        )
        .unwrap();
        assert_eq!(full, "rtmps://live-api-s.facebook.com:443/rtmp/FB-123456-0-AbCd");

        assert!(build_publish_url("http://insecure.example.com", "abc").is_err());
        assert!(build_publish_url("rtmps://live.twitch.tv/app", "   ").is_err());
        assert!(build_publish_url("rtmps://live.twitch.tv/app", "bad key").is_err());
    }
}
