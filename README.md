# StreamFry

An ultra-lightweight, zero-copy GPU gameplay live streamer for Windows written in **Rust** — built so you can live-stream **War Thunder** and other games to **YouTube Live, Twitch, Facebook Live, and Custom RTMP/RTMPS** without the heavy FPS drops or RAM bloat of OBS and Streamlabs.

## Why StreamFry?
- **Zero-Copy GPU Capture (`ddagrab`)**: Captures directly in GPU memory using Windows Desktop Duplication API — **anti-cheat friendly (BattlEye / EAC safe)** with zero DLL injection.
- **Dedicated Hardware Encoding**: Automatically selects **Intel QuickSync (`h264_qsv`)**, **NVIDIA NVENC**, or **AMD AMF** so encoding runs on your GPU's dedicated media silicon instead of stealing 3D shader/CPU cycles from your game.
- **Tiny Native Win32 App (~400 KB `.exe`, ~30 MB RAM, 0% GPU)**: No Chromium/Electron, no WebView2, no scene compositor, and no live preview rendering.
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
   - **Quality**: `720p 60fps — 4500 kbps` (or `720p 30fps — 3000 kbps` for maximum in-game FPS).
   - **Aspect**: `16:9 Center Crop` on `16:10` screens (like `1920×1200`) to avoid stretching on YouTube/Twitch/Facebook.
   - **Encoder**: `Auto (Best Hardware GPU)`.
   - Keep **Minimize to Tray** enabled before launching your game.
3. Use **Local Test Clip (No Upload)** to save `%USERPROFILE%\Videos\StreamFry_Test.mp4` and check FPS + audio balance before going live.

## Prerequisites & Building from Source
- Windows 10/11 (x64)
- [FFmpeg](https://ffmpeg.org/) in `PATH` or placed next to `streamfry.exe` (`winget install Gyan.FFmpeg`)
- Rust toolchain (`x86_64-pc-windows-msvc`)

```powershell
cargo build --release
```

The standalone release binary is produced at `target\release\streamfry.exe`.
