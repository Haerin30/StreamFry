use crate::audio::{AudioCaptureSession, AudioControls, TARGET_SAMPLE_RATE};
use crate::config::{
    mask_secret, AspectMode, CaptureMode, EncoderKind, OverlayCorner, OverlaySize, QualityPreset,
};
use crate::hardware::{process_ram_mb, self_ram_mb, DisplayInfo};
use std::io::{BufRead, BufReader, Write};
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StreamState {
    Idle,
    Starting,
    Live,
    Testing,
    Reconnecting,
    Error(String),
}

#[derive(Debug, Clone)]
pub struct StreamTelemetry {
    pub state: StreamState,
    pub fps: f32,
    pub bitrate_kbps: f32,
    pub dropped_frames: u64,
    pub elapsed_secs: u64,
    pub total_ram_mb: f64,
    pub ffmpeg_ram_mb: f64,
    pub app_ram_mb: f64,
    pub encoder_label: String,
    pub last_message: String,
}

impl Default for StreamTelemetry {
    fn default() -> Self {
        Self {
            state: StreamState::Idle,
            fps: 0.0,
            bitrate_kbps: 0.0,
            dropped_frames: 0,
            elapsed_secs: 0,
            total_ram_mb: self_ram_mb(),
            ffmpeg_ram_mb: 0.0,
            app_ram_mb: self_ram_mb(),
            encoder_label: String::new(),
            last_message: "Ready to stream".into(),
        }
    }
}

#[derive(Debug, Clone)]
pub enum StreamTarget {
    Live {
        publish_url: String,
        secret_key: String,
        platform_label: String,
    },
    LocalTest {
        save_mp4: Option<PathBuf>,
    },
}

#[derive(Debug, Clone)]
pub struct StreamSources {
    pub capture_mode: CaptureMode,
    pub display: DisplayInfo,
    pub window_title: Option<String>,
    pub webcam_enabled: bool,
    pub webcam_name: Option<String>,
    pub webcam_corner: OverlayCorner,
    pub webcam_size: OverlaySize,
    pub image_enabled: bool,
    pub image_path: Option<PathBuf>,
    pub image_corner: OverlayCorner,
    pub image_size: OverlaySize,
}

#[derive(Debug, Clone)]
pub struct StreamJobConfig {
    pub ffmpeg_path: PathBuf,
    pub encoder: EncoderKind,
    pub quality: QualityPreset,
    pub aspect_mode: AspectMode,
    pub draw_mouse: bool,
    pub auto_reconnect: bool,
    pub mic_device_id: Option<String>,
    pub sources: StreamSources,
    pub target: StreamTarget,
}

pub struct StreamEngine {
    telemetry: Arc<Mutex<StreamTelemetry>>,
    stop_flag: Arc<AtomicBool>,
    child_pid: Arc<AtomicU32>,
    worker: Option<JoinHandle<()>>,
}

impl StreamEngine {
    pub fn new() -> Self {
        Self {
            telemetry: Arc::new(Mutex::new(StreamTelemetry::default())),
            stop_flag: Arc::new(AtomicBool::new(false)),
            child_pid: Arc::new(AtomicU32::new(0)),
            worker: None,
        }
    }

    pub fn is_active(&self) -> bool {
        if let Ok(t) = self.telemetry.lock() {
            matches!(
                t.state,
                StreamState::Starting
                    | StreamState::Live
                    | StreamState::Testing
                    | StreamState::Reconnecting
            )
        } else {
            false
        }
    }

    pub fn snapshot(&self) -> StreamTelemetry {
        let app_mb = self_ram_mb();
        let pid = self.child_pid.load(Ordering::Relaxed);
        let ff_mb = if pid > 0 { process_ram_mb(pid) } else { 0.0 };

        let mut snap = self
            .telemetry
            .lock()
            .map(|t| t.clone())
            .unwrap_or_default();
        snap.app_ram_mb = app_mb;
        snap.ffmpeg_ram_mb = ff_mb;
        snap.total_ram_mb = app_mb + ff_mb;
        snap
    }

    pub fn start(
        &mut self,
        job: StreamJobConfig,
        audio_controls: Arc<AudioControls>,
    ) -> Result<(), String> {
        if self.is_active() {
            return Err("Stream is already running.".into());
        }
        if let Some(h) = self.worker.take() {
            let _ = h.join();
        }

        if job.sources.capture_mode == CaptureMode::Window
            && job
                .sources
                .window_title
                .as_deref()
                .map(|s| s.trim().is_empty())
                .unwrap_or(true)
        {
            return Err("Please select a Window source (or switch to Display Capture).".into());
        }

        self.stop_flag.store(false, Ordering::Relaxed);
        self.child_pid.store(0, Ordering::Relaxed);

        let is_test = matches!(job.target, StreamTarget::LocalTest { .. });
        if let Ok(mut t) = self.telemetry.lock() {
            t.state = StreamState::Starting;
            t.fps = 0.0;
            t.bitrate_kbps = 0.0;
            t.dropped_frames = 0;
            t.elapsed_secs = 0;
            t.encoder_label = short_encoder_name(job.encoder).to_string();
            t.last_message = if is_test {
                "Starting local GPU test...".into()
            } else {
                "Connecting to ingest server...".into()
            };
        }

        let telemetry = Arc::clone(&self.telemetry);
        let stop_flag = Arc::clone(&self.stop_flag);
        let child_pid = Arc::clone(&self.child_pid);

        let handle = thread::Builder::new()
            .name("streamfry-stream-worker".into())
            .spawn(move || {
                run_stream_supervisor(job, audio_controls, telemetry, stop_flag, child_pid);
            })
            .map_err(|e| format!("Failed to spawn stream worker: {e}"))?;

        self.worker = Some(handle);
        Ok(())
    }

    pub fn stop(&mut self) {
        self.stop_flag.store(true, Ordering::Relaxed);
        if let Some(h) = self.worker.take() {
            let _ = h.join();
        }
        self.child_pid.store(0, Ordering::Relaxed);
        if let Ok(mut t) = self.telemetry.lock() {
            if !matches!(t.state, StreamState::Error(_)) {
                t.state = StreamState::Idle;
                t.fps = 0.0;
                t.bitrate_kbps = 0.0;
                t.last_message = "Stream stopped cleanly".into();
            }
        }
    }
}

impl Drop for StreamEngine {
    fn drop(&mut self) {
        self.stop();
    }
}

fn short_encoder_name(enc: EncoderKind) -> &'static str {
    match enc {
        EncoderKind::IntelQsv => "Intel QSV",
        EncoderKind::NvidiaNvenc => "NVENC",
        EncoderKind::AmdAmf => "AMD AMF",
        EncoderKind::CpuX264 | EncoderKind::Auto => "x264",
    }
}

fn run_stream_supervisor(
    job: StreamJobConfig,
    audio_controls: Arc<AudioControls>,
    telemetry: Arc<Mutex<StreamTelemetry>>,
    stop_flag: Arc<AtomicBool>,
    child_pid: Arc<AtomicU32>,
) {
    let session_start = Instant::now();
    let is_live = matches!(job.target, StreamTarget::Live { .. });
    let secret = match &job.target {
        StreamTarget::Live { secret_key, .. } => secret_key.clone(),
        StreamTarget::LocalTest { .. } => String::new(),
    };

    let mut audio_session =
        AudioCaptureSession::start(Arc::clone(&audio_controls), job.mic_device_id.clone());

    loop {
        if stop_flag.load(Ordering::Relaxed) {
            break;
        }

        let args = build_ffmpeg_args(&job);
        let spawn_res = Command::new(&job.ffmpeg_path)
            .args(&args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn();

        let mut child: Child = match spawn_res {
            Ok(c) => c,
            Err(e) => {
                if let Ok(mut t) = telemetry.lock() {
                    t.state = StreamState::Error(format!("Failed to launch FFmpeg: {e}"));
                    t.last_message = format!("FFmpeg launch failed: {e}");
                }
                break;
            }
        };

        child_pid.store(child.id(), Ordering::Relaxed);

        let Some(mut stdin) = child.stdin.take() else {
            let _ = child.kill();
            break;
        };
        let stdout = child.stdout.take();
        let stderr = child.stderr.take();

        let tel_out = Arc::clone(&telemetry);
        let live_flag = is_live;
        let platform_desc = match &job.target {
            StreamTarget::Live { platform_label, .. } => format!("Live on {platform_label}"),
            StreamTarget::LocalTest { save_mp4: Some(p) } => {
                format!("Recording test clip: {}", p.display())
            }
            StreamTarget::LocalTest { save_mp4: None } => {
                "Local GPU Benchmark Active (No Upload)".into()
            }
        };

        let stdout_handle = thread::spawn(move || {
            if let Some(out) = stdout {
                let reader = BufReader::new(out);
                let mut cur_fps = 0.0f32;
                let mut cur_kbps = 0.0f32;
                let mut cur_drop = 0u64;

                for line in reader.lines().map_while(Result::ok) {
                    if let Some(val) = line.strip_prefix("fps=") {
                        if let Ok(v) = val.trim().parse::<f32>() {
                            cur_fps = v;
                        }
                    } else if let Some(val) = line.strip_prefix("bitrate=") {
                        let cleaned = val.trim().trim_end_matches("kbits/s").trim();
                        if let Ok(v) = cleaned.parse::<f32>() {
                            cur_kbps = v;
                        }
                    } else if let Some(val) = line.strip_prefix("drop_frames=") {
                        if let Ok(v) = val.trim().parse::<u64>() {
                            cur_drop = v;
                        }
                    } else if line.starts_with("progress=") {
                        if let Ok(mut t) = tel_out.lock() {
                            if matches!(
                                t.state,
                                StreamState::Starting | StreamState::Reconnecting
                            ) {
                                t.state = if live_flag {
                                    StreamState::Live
                                } else {
                                    StreamState::Testing
                                };
                                t.last_message = platform_desc.clone();
                            }
                            t.fps = cur_fps;
                            t.bitrate_kbps = cur_kbps;
                            t.dropped_frames = cur_drop;
                            t.elapsed_secs = session_start.elapsed().as_secs();
                        }
                    }
                }
            }
        });

        let err_lines = Arc::new(Mutex::new(Vec::<String>::new()));
        let err_lines_ref = Arc::clone(&err_lines);
        let secret_clone = secret.clone();
        let stderr_handle = thread::spawn(move || {
            if let Some(err) = stderr {
                let reader = BufReader::new(err);
                for line in reader.lines().map_while(Result::ok) {
                    let trimmed = line.trim();
                    if !trimmed.is_empty() {
                        let safe = mask_secret(trimmed, &secret_clone);
                        if let Ok(mut list) = err_lines_ref.lock() {
                            if list.len() < 40 {
                                list.push(safe);
                            }
                        }
                    }
                }
            }
        });

        const CHUNK_FRAMES: usize = (TARGET_SAMPLE_RATE as usize) / 50; // 20ms @ 48kHz
        let mut pcm_bytes = Vec::with_capacity(CHUNK_FRAMES * 2 * 4);
        let pump_origin = Instant::now();
        let mut chunk_index: u64 = 0;

        while !stop_flag.load(Ordering::Relaxed) {
            if chunk_index % 25 == 0 {
                if let Ok(mut t) = telemetry.lock() {
                    t.elapsed_secs = session_start.elapsed().as_secs();
                }
            }

            audio_session.mix_into_bytes(CHUNK_FRAMES, &mut pcm_bytes);
            if stdin.write_all(&pcm_bytes).is_err() {
                break;
            }

            chunk_index += 1;
            let next_deadline = pump_origin + Duration::from_millis(chunk_index * 20);
            let now = Instant::now();
            if next_deadline > now {
                thread::sleep(next_deadline - now);
            }
        }

        drop(stdin);

        let wait_start = Instant::now();
        let mut exit_code: Option<i32> = None;
        while wait_start.elapsed() < Duration::from_secs(3) {
            match child.try_wait() {
                Ok(Some(status)) => {
                    exit_code = status.code();
                    break;
                }
                Ok(None) => thread::sleep(Duration::from_millis(50)),
                Err(_) => break,
            }
        }
        if exit_code.is_none() {
            let _ = child.kill();
            let _ = child.wait();
        }
        child_pid.store(0, Ordering::Relaxed);

        let _ = stdout_handle.join();
        let _ = stderr_handle.join();

        if stop_flag.load(Ordering::Relaxed) {
            if let Ok(mut t) = telemetry.lock() {
                t.state = StreamState::Idle;
                t.fps = 0.0;
                t.bitrate_kbps = 0.0;
                t.last_message = match &job.target {
                    StreamTarget::LocalTest { save_mp4: Some(p) } => {
                        format!("Saved test clip to {}", p.display())
                    }
                    _ => "Stream stopped cleanly".into(),
                };
            }
            break;
        }

        let collected_errs = err_lines
            .lock()
            .map(|v| v.clone())
            .unwrap_or_default();
        if !collected_errs.is_empty() {
            write_stream_log(&collected_errs);
        }
        let err_msg = summarize_ffmpeg_error(&collected_errs);

        if is_live && job.auto_reconnect {
            if let Ok(mut t) = telemetry.lock() {
                t.state = StreamState::Reconnecting;
                t.fps = 0.0;
                t.bitrate_kbps = 0.0;
                t.last_message = if err_msg.is_empty() {
                    "Connection dropped — reconnecting in 3s...".into()
                } else {
                    format!("Reconnecting in 3s ({err_msg})")
                };
            }
            for _ in 0..30 {
                if stop_flag.load(Ordering::Relaxed) {
                    break;
                }
                thread::sleep(Duration::from_millis(100));
            }
            continue;
        } else {
            if let Ok(mut t) = telemetry.lock() {
                t.state = StreamState::Error(err_msg.clone());
                t.fps = 0.0;
                t.bitrate_kbps = 0.0;
                t.last_message = if err_msg.is_empty() {
                    "Stream ended unexpectedly".into()
                } else {
                    err_msg
                };
            }
            break;
        }
    }

    audio_session.stop();
}

fn build_ddagrab_spec(
    fps: u32,
    draw_mouse: bool,
    aspect: AspectMode,
    disp: &DisplayInfo,
) -> String {
    let mouse_flag = if draw_mouse { 1 } else { 0 };
    let mut spec = format!(
        "ddagrab=output_idx={}:framerate={fps}:draw_mouse={mouse_flag}",
        disp.index
    );

    if aspect == AspectMode::CenterCrop16x9 {
        let lhs = disp.width * 9;
        let rhs = disp.height * 16;
        if lhs > rhs {
            let crop_w = ((disp.height * 16 / 9) & !1).min(disp.width);
            let crop_h = disp.height & !1;
            let ox = (disp.width.saturating_sub(crop_w)) / 2;
            spec.push_str(&format!(
                ":video_size={crop_w}x{crop_h}:offset_x={ox}:offset_y=0"
            ));
        } else if lhs < rhs {
            let crop_w = disp.width & !1;
            let crop_h = ((disp.width * 9 / 16) & !1).min(disp.height);
            let oy = (disp.height.saturating_sub(crop_h)) / 2;
            spec.push_str(&format!(
                ":video_size={crop_w}x{crop_h}:offset_x=0:offset_y={oy}"
            ));
        }
    }
    spec
}

fn overlay_xy_expr(corner: OverlayCorner, margin: u32) -> (String, String) {
    match corner {
        OverlayCorner::TopLeft => (format!("{margin}"), format!("{margin}")),
        OverlayCorner::TopRight => (format!("W-w-{margin}"), format!("{margin}")),
        OverlayCorner::BottomLeft => (format!("{margin}"), format!("H-h-{margin}")),
        OverlayCorner::BottomRight => (format!("W-w-{margin}"), format!("H-h-{margin}")),
        OverlayCorner::FullFrame => ("0".into(), "0".into()),
    }
}

pub fn build_ffmpeg_args(job: &StreamJobConfig) -> Vec<String> {
    let (out_w, out_h) = job.quality.dimensions();
    let fps = job.quality.fps();
    let kbps = job.quality.bitrate_kbps();
    let gop = fps * 2;
    let src = &job.sources;

    let use_webcam = src.webcam_enabled
        && src
            .webcam_name
            .as_deref()
            .map(|s| !s.trim().is_empty())
            .unwrap_or(false);
    let use_image = src.image_enabled
        && src
            .image_path
            .as_ref()
            .map(|p| p.is_file())
            .unwrap_or(false);
    let has_overlays = use_webcam || use_image;
    let is_display = src.capture_mode == CaptureMode::Display;

    let mut args: Vec<String> = vec![
        "-hide_banner".into(),
        "-loglevel".into(),
        "error".into(),
        "-nostats".into(),
        "-progress".into(),
        "pipe:1".into(),
    ];

    // Hardware device init for Display Capture GPU acceleration
    if is_display {
        match job.encoder {
            EncoderKind::IntelQsv => {
                args.extend([
                    "-init_hw_device".into(),
                    "d3d11va=dx11".into(),
                    "-init_hw_device".into(),
                    "qsv=qsv@dx11".into(),
                    "-filter_hw_device".into(),
                    "qsv".into(),
                ]);
            }
            EncoderKind::NvidiaNvenc | EncoderKind::AmdAmf => {
                args.extend([
                    "-init_hw_device".into(),
                    "d3d11va=dx11".into(),
                    "-filter_hw_device".into(),
                    "dx11".into(),
                ]);
            }
            EncoderKind::CpuX264 | EncoderKind::Auto => {}
        }
    }

    // Input 0: Base capture (Zero-copy ddagrab Display OR gdigrab Window)
    if is_display {
        let dda_spec = build_ddagrab_spec(fps, job.draw_mouse, job.aspect_mode, &src.display);
        args.extend(["-f".into(), "lavfi".into(), "-i".into(), dda_spec]);
    } else {
        let title = src.window_title.as_deref().unwrap_or("desktop");
        args.extend([
            "-f".into(),
            "gdigrab".into(),
            "-framerate".into(),
            fps.to_string(),
            "-draw_mouse".into(),
            if job.draw_mouse { "1" } else { "0" }.into(),
            "-i".into(),
            format!("title={title}"),
        ]);
    }

    // Input 1: Continuous 48kHz stereo f32le PCM from StreamFry's WASAPI mixer
    // Note: Do NOT pass -thread_queue_size on inputs (rejected by FFmpeg 9.x).
    args.extend([
        "-f".into(),
        "f32le".into(),
        "-ar".into(),
        TARGET_SAMPLE_RATE.to_string(),
        "-ac".into(),
        "2".into(),
        "-ch_layout".into(),
        "stereo".into(),
        "-i".into(),
        "pipe:0".into(),
    ]);

    let mut next_input_idx: usize = 2;
    let webcam_idx = if use_webcam {
        let cam = src.webcam_name.as_deref().unwrap_or_default();
        args.extend([
            "-f".into(),
            "dshow".into(),
            "-rtbufsize".into(),
            "64M".into(),
            "-framerate".into(),
            "30".into(),
            "-i".into(),
            format!("video={cam}"),
        ]);
        let idx = next_input_idx;
        next_input_idx += 1;
        Some(idx)
    } else {
        None
    };

    let image_idx = if use_image {
        let path = src.image_path.as_ref().unwrap();
        args.extend([
            "-loop".into(),
            "1".into(),
            "-framerate".into(),
            fps.to_string(),
            "-i".into(),
            path.to_string_lossy().into_owned(),
        ]);
        let idx = next_input_idx;
        Some(idx)
    } else {
        None
    };

    // Build filtergraph:
    // Fast-path: Pure zero-copy GPU VRAM pipeline when Display Capture + NO overlays
    if is_display && !has_overlays {
        args.extend(["-map".into(), "0:v:0".into(), "-map".into(), "1:a:0".into()]);
        match job.encoder {
            EncoderKind::IntelQsv => {
                args.extend([
                    "-vf".into(),
                    format!(
                        "hwmap=derive_device=qsv,vpp_qsv=w={out_w}:h={out_h}:format=nv12:out_range=limited:out_color_matrix=bt709:out_color_primaries=bt709:out_color_transfer=bt709"
                    ),
                ]);
            }
            EncoderKind::NvidiaNvenc | EncoderKind::AmdAmf => {
                args.extend([
                    "-vf".into(),
                    format!("scale_d3d11=width={out_w}:height={out_h}:format=nv12"),
                ]);
            }
            EncoderKind::CpuX264 | EncoderKind::Auto => {
                args.extend([
                    "-vf".into(),
                    format!(
                        "hwdownload,format=bgra,scale={out_w}:{out_h}:out_color_matrix=bt709:out_range=tv,format=yuv420p"
                    ),
                ]);
            }
        }
    } else {
        // Multi-source composited filter_complex (GPU downscale first when possible!)
        let mut fc_parts: Vec<String> = Vec::new();
        let target_pix = if job.encoder == EncoderKind::CpuX264 {
            "yuv420p"
        } else {
            "nv12"
        };

        if is_display {
            match job.encoder {
                EncoderKind::IntelQsv => {
                    fc_parts.push(format!(
                        "[0:v]hwmap=derive_device=qsv,vpp_qsv=w={out_w}:h={out_h}:format=nv12:out_range=limited:out_color_matrix=bt709:out_color_primaries=bt709:out_color_transfer=bt709,hwdownload,format=nv12[base]"
                    ));
                }
                _ => {
                    fc_parts.push(format!(
                        "[0:v]hwdownload,format=bgra,scale={out_w}:{out_h}:out_color_matrix=bt709:out_range=tv,format={target_pix}[base]"
                    ));
                }
            }
        } else {
            // Window capture -> aspect-preserving fit inside 16:9 canvas
            fc_parts.push(format!(
                "[0:v]scale={out_w}:{out_h}:force_original_aspect_ratio=decrease:out_color_matrix=bt709:out_range=tv,pad={out_w}:{out_h}:(ow-iw)/2:(oh-ih)/2:black,format={target_pix}[base]"
            ));
        }

        let mut cur_label = "base".to_string();

        if let Some(wi) = webcam_idx {
            let pip_w = (((out_w as f32 * src.webcam_size.width_fraction()) as u32) & !1).max(160);
            let (ox, oy) = overlay_xy_expr(src.webcam_corner, 20);
            fc_parts.push(format!("[{wi}:v]scale={pip_w}:-2[cam]"));
            fc_parts.push(format!(
                "[{cur_label}][cam]overlay=x={ox}:y={oy}:eof_action=pass[withcam]"
            ));
            cur_label = "withcam".to_string();
        }

        if let Some(ii) = image_idx {
            if src.image_corner == OverlayCorner::FullFrame {
                fc_parts.push(format!("[{ii}:v]scale={out_w}:{out_h},format=rgba[img]"));
                fc_parts.push(format!(
                    "[{cur_label}][img]overlay=x=0:y=0:shortest=1[withimg]"
                ));
            } else {
                let ov_w =
                    (((out_w as f32 * src.image_size.width_fraction()) as u32) & !1).max(64);
                let (ox, oy) = overlay_xy_expr(src.image_corner, 20);
                fc_parts.push(format!("[{ii}:v]scale={ov_w}:-1,format=rgba[img]"));
                fc_parts.push(format!(
                    "[{cur_label}][img]overlay=x={ox}:y={oy}:shortest=1[withimg]"
                ));
            }
            cur_label = "withimg".to_string();
        }

        fc_parts.push(format!("[{cur_label}]format={target_pix}[vout]"));

        args.extend([
            "-filter_complex".into(),
            fc_parts.join(";"),
            "-map".into(),
            "[vout]".into(),
            "-map".into(),
            "1:a:0".into(),
        ]);
    }

    // Video encoder settings
    match job.encoder {
        EncoderKind::IntelQsv => {
            args.extend([
                "-c:v".into(),
                "h264_qsv".into(),
                "-preset".into(),
                "veryfast".into(),
                "-profile:v".into(),
                "high".into(),
                "-level".into(),
                "42".into(),
                "-async_depth".into(),
                "1".into(),
                "-bf".into(),
                "0".into(),
                "-forced_idr".into(),
                "1".into(),
                "-idr_interval".into(),
                "0".into(),
            ]);
        }
        EncoderKind::NvidiaNvenc => {
            args.extend([
                "-c:v".into(),
                "h264_nvenc".into(),
                "-preset".into(),
                "p1".into(),
                "-tune".into(),
                "ll".into(),
                "-rc".into(),
                "cbr".into(),
                "-bf".into(),
                "0".into(),
                "-forced-idr".into(),
                "1".into(),
            ]);
        }
        EncoderKind::AmdAmf => {
            args.extend([
                "-c:v".into(),
                "h264_amf".into(),
                "-usage".into(),
                "ultralowlatency".into(),
                "-quality".into(),
                "speed".into(),
                "-rc".into(),
                "cbr".into(),
                "-bf".into(),
                "0".into(),
            ]);
        }
        EncoderKind::CpuX264 | EncoderKind::Auto => {
            args.extend([
                "-c:v".into(),
                "libx264".into(),
                "-preset".into(),
                "ultrafast".into(),
                "-tune".into(),
                "zerolatency".into(),
                "-profile:v".into(),
                "high".into(),
                "-level".into(),
                "4.2".into(),
                "-bf".into(),
                "0".into(),
            ]);
        }
    }

    args.extend([
        "-flags".into(),
        "+global_header".into(),
        "-g".into(),
        gop.to_string(),
        "-b:v".into(),
        format!("{kbps}k"),
        "-maxrate".into(),
        format!("{kbps}k"),
        "-bufsize".into(),
        format!("{}k", kbps * 2),
        "-fps_mode".into(),
        "cfr".into(),
    ]);

    args.extend([
        "-c:a".into(),
        "aac".into(),
        "-b:a".into(),
        "128k".into(),
        "-ar".into(),
        "44100".into(),
        "-ac".into(),
        "2".into(),
        "-max_muxing_queue_size".into(),
        "1024".into(),
        "-shortest".into(),
    ]);

    match &job.target {
        StreamTarget::Live { publish_url, .. } => {
            args.extend([
                "-tcp_nodelay".into(),
                "1".into(),
                "-flvflags".into(),
                "no_duration_filesize".into(),
                "-f".into(),
                "flv".into(),
                publish_url.clone(),
            ]);
        }
        StreamTarget::LocalTest {
            save_mp4: Some(path),
        } => {
            args.extend([
                "-movflags".into(),
                "+faststart".into(),
                "-f".into(),
                "mp4".into(),
                "-y".into(),
                path.to_string_lossy().into_owned(),
            ]);
        }
        StreamTarget::LocalTest { save_mp4: None } => {
            args.extend(["-f".into(), "flv".into(), "NUL".into()]);
        }
    }

    args
}

fn summarize_ffmpeg_error(lines: &[String]) -> String {
    if lines.is_empty() {
        return "FFmpeg exited unexpectedly".into();
    }
    let joined = lines.join(" | ");
    if joined.contains("IO error: End of file") || joined.contains("Error in the pull function") {
        return "Ingest closed connection — verify Stream Key is active".into();
    }
    if joined.contains("Connection refused") || joined.contains("Failed to resolve hostname") {
        return "Cannot reach stream server — check internet/firewall".into();
    }
    for l in lines {
        if !l.starts_with("Error opening output files:")
            && !l.starts_with("Error opening input files:")
            && !l.starts_with("Error parsing options")
        {
            return l.clone();
        }
    }
    lines.first().cloned().unwrap_or_else(|| "FFmpeg error".into())
}

fn write_stream_log(lines: &[String]) {
    if let Some(base) = std::env::var_os("APPDATA") {
        let dir = PathBuf::from(base).join("StreamFry");
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("stream.log");
        let body = lines.join("\r\n");
        let _ = std::fs::write(path, body);
    }
}
