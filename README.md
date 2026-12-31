# StreamFry

An ultra-lightweight, zero-copy GPU gameplay live streamer for Windows written in **Rust** — built with an OBS-style compact studio layout so you can live-stream **War Thunder** and other games to **YouTube Live, Twitch, Facebook Live, and Custom RTMP/RTMPS** without the heavy FPS drops or RAM bloat of OBS and Streamlabs.

## Features
- **Auto-Pausing Live 16:9 Preview**: Verify your monitor/window framing, webcam PiP placement, and transparent PNG overlays right inside the studio window. Minimizing to the system tray (or clicking **Pause Preview**) halts preview rendering completely (`0%` preview GPU/CPU load while playing).
- **Sources (Zero Electron/Browser Bloat)**:
  - **Display / Monitor Capture** (`ddagrab` zero-copy GPU, multi-monitor support, **anti-cheat friendly — BattlEye / EAC safe**)
  - **Specific Window Capture** (refreshable list of open windows)
  - **Webcam Picture-in-Picture** (DirectShow webcam selector, corner & size controls)
  - **Image / Logo / Border Overlay** (transparent PNG support in any corner or full-frame 16:9 border)
- **Dedicated Hardware Encoding**: Automatically selects **Intel QuickSync (`h264_qsv`)**, **NVIDIA NVENC**, or **AMD AMF** so encoding runs on dedicated media silicon instead of stealing 3D shader/CPU cycles from your game.
- **Built-in Native WASAPI Audio Mixer**: Captures desktop/game audio via WASAPI Loopback (no Stereo Mix or Virtual Audio Cable needed) and mixes your microphone live with independent 0–200% sliders, live level meters, a gentle mic noise gate, and a soft limiter.
- **Secure Encrypted Stream Keys**: Per-platform stream keys are encrypted at rest with Windows DPAPI (`%APPDATA%\StreamFry\config.json`) and masked from all logs/status messages.
- **In-Game Global Hotkeys & System Tray**: Control your stream and mic without Alt-Tabbing.

## Hotkeys
- **`F9`** — Start / Stop Live Stream
- **`F10`** — Mute / Unmute Microphone

## Supported Platforms
- **YouTube Live** (`rtmps://a.rtmps.youtube.com/live2`)
- **Twitch** (`rtmps://live.twitch.tv/app`)
- **Facebook Live** (`rtmps://live-api-s.facebook.com:443/rtmp`)
- **Custom RTMP / RTMPS**

## Recommended Settings for Low-Power Laptops / Integrated GPUs (e.g., Intel Iris Xe)
1. Run your game in **Fullscreen Window (Borderless)** mode for smooth Desktop Duplication capture.
2. In **StreamFry**:
   - **Capture Mode**: `Display / Monitor (Zero-Copy GPU)` (fastest possible path).
   - **Quality**: `720p 60fps — 4500 kbps` (or `720p 30fps — 3000 kbps` for maximum in-game FPS).
   - **Aspect**: `16:9 Center Crop` on `16:10` screens (like `1920×1200`) to avoid stretching on YouTube/Twitch/Facebook.
   - **Minimize to Tray (Pauses Preview)** enabled before launching your game.
3. Click **Local Test Clip (No Upload)** to record `%USERPROFILE%\Videos\StreamFry_Test.mp4` and check FPS, framing, and audio balance before going live.

## Prerequisites & Building from Source
- Windows 10/11 (x64)
- [FFmpeg](https://ffmpeg.org/) in `PATH` or placed next to `streamfry.exe` (`winget install Gyan.FFmpeg`)
- Rust toolchain (`x86_64-pc-windows-msvc`)

```powershell
cargo build --release
```

The standalone release binary is produced at `target\release\streamfry.exe`.
