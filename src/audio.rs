use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;
use windows::core::{GUID, HSTRING, PCWSTR};
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Media::Audio::{
    eCapture, eConsole, eRender, IAudioCaptureClient, IAudioClient, IMMDevice, IMMDeviceEnumerator,
    MMDeviceEnumerator, AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED,
    AUDCLNT_STREAMFLAGS_LOOPBACK, DEVICE_STATE_ACTIVE, WAVEFORMATEX, WAVEFORMATEXTENSIBLE,
};
use windows::Win32::Media::KernelStreaming::{
    KSDATAFORMAT_SUBTYPE_PCM, WAVE_FORMAT_EXTENSIBLE,
};
use windows::Win32::Media::Multimedia::WAVE_FORMAT_IEEE_FLOAT;

const SUBTYPE_IEEE_FLOAT: GUID = GUID::from_u128(0x00000003_0000_0010_8000_00aa00389b71);
use windows::Win32::System::Com::StructuredStorage::PropVariantToStringAlloc;
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL,
    COINIT_MULTITHREADED, STGM_READ,
};

pub const TARGET_SAMPLE_RATE: u32 = 48_000;
pub const TARGET_CHANNELS: usize = 2;
/// Max buffered audio per source (~200ms) so latency can never drift upward
const MAX_RING_SAMPLES: usize = (TARGET_SAMPLE_RATE as usize) * TARGET_CHANNELS / 5;

const WAVE_FORMAT_PCM_TAG: u16 = 1;

#[derive(Debug, Clone)]
pub struct AudioDevice {
    pub id: String,
    pub name: String,
}

pub fn list_microphones() -> Vec<AudioDevice> {
    let mut result = Vec::new();
    unsafe {
        let hr = CoInitializeEx(None, COINIT_MULTITHREADED);
        let should_uninit = hr.is_ok();

        if let Ok(enumerator) =
            CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL)
        {
            if let Ok(collection) = enumerator.EnumAudioEndpoints(eCapture, DEVICE_STATE_ACTIVE) {
                if let Ok(count) = collection.GetCount() {
                    for i in 0..count {
                        if let Ok(dev) = collection.Item(i) {
                            let id = dev
                                .GetId()
                                .ok()
                                .map(|pw| {
                                    let s = pw.to_string().unwrap_or_default();
                                    CoTaskMemFree(Some(pw.0 as _));
                                    s
                                })
                                .unwrap_or_default();
                            let name = get_device_friendly_name(&dev)
                                .unwrap_or_else(|| format!("Microphone {}", i + 1));
                            if !id.is_empty() {
                                result.push(AudioDevice { id, name });
                            }
                        }
                    }
                }
            }
        }

        if should_uninit {
            CoUninitialize();
        }
    }
    result
}

unsafe fn get_device_friendly_name(dev: &IMMDevice) -> Option<String> {
    let store = dev.OpenPropertyStore(STGM_READ).ok()?;
    let prop = store.GetValue(&PKEY_Device_FriendlyName).ok()?;
    let pw = PropVariantToStringAlloc(&prop).ok()?;
    let s = pw.to_string().ok();
    CoTaskMemFree(Some(pw.0 as _));
    s
}

pub struct AudioControls {
    pub game_enabled: AtomicBool,
    pub game_volume_pct: AtomicU32,
    pub mic_enabled: AtomicBool,
    pub mic_volume_pct: AtomicU32,
    pub mic_noise_gate: AtomicBool,
    pub game_peak_bits: AtomicU32,
    pub mic_peak_bits: AtomicU32,
}

impl AudioControls {
    pub fn new(
        game_enabled: bool,
        game_volume_pct: u32,
        mic_enabled: bool,
        mic_volume_pct: u32,
        mic_noise_gate: bool,
    ) -> Self {
        Self {
            game_enabled: AtomicBool::new(game_enabled),
            game_volume_pct: AtomicU32::new(game_volume_pct),
            mic_enabled: AtomicBool::new(mic_enabled),
            mic_volume_pct: AtomicU32::new(mic_volume_pct),
            mic_noise_gate: AtomicBool::new(mic_noise_gate),
            game_peak_bits: AtomicU32::new(0),
            mic_peak_bits: AtomicU32::new(0),
        }
    }

    pub fn game_peak(&self) -> f32 {
        f32::from_bits(self.game_peak_bits.load(Ordering::Relaxed))
    }

    pub fn mic_peak(&self) -> f32 {
        f32::from_bits(self.mic_peak_bits.load(Ordering::Relaxed))
    }
}

pub struct AudioCaptureSession {
    stop_flag: Arc<AtomicBool>,
    game_ring: Arc<Mutex<VecDeque<f32>>>,
    mic_ring: Arc<Mutex<VecDeque<f32>>>,
    controls: Arc<AudioControls>,
    gate_gain: f32,
    gate_hold_frames: u32,
    handles: Vec<JoinHandle<()>>,
}

impl AudioCaptureSession {
    pub fn start(controls: Arc<AudioControls>, mic_device_id: Option<String>) -> Self {
        let stop_flag = Arc::new(AtomicBool::new(false));
        let game_ring = Arc::new(Mutex::new(VecDeque::with_capacity(MAX_RING_SAMPLES)));
        let mic_ring = Arc::new(Mutex::new(VecDeque::with_capacity(MAX_RING_SAMPLES)));

        let mut handles = Vec::new();

        // Thread 1: WASAPI Loopback (Desktop / War Thunder game audio)
        {
            let stop = Arc::clone(&stop_flag);
            let ring = Arc::clone(&game_ring);
            handles.push(
                thread::Builder::new()
                    .name("streamfry-wasapi-game".into())
                    .spawn(move || {
                        run_wasapi_capture_loop(stop, ring, true, None);
                    })
                    .expect("spawn game audio thread"),
            );
        }

        // Thread 2: WASAPI Microphone
        {
            let stop = Arc::clone(&stop_flag);
            let ring = Arc::clone(&mic_ring);
            handles.push(
                thread::Builder::new()
                    .name("streamfry-wasapi-mic".into())
                    .spawn(move || {
                        run_wasapi_capture_loop(stop, ring, false, mic_device_id);
                    })
                    .expect("spawn mic audio thread"),
            );
        }

        Self {
            stop_flag,
            game_ring,
            mic_ring,
            controls,
            gate_gain: 0.0,
            gate_hold_frames: 0,
            handles,
        }
    }

    /// Mix `frames` stereo frames (at 48 kHz) into little-endian f32 PCM bytes.
    pub fn mix_into_bytes(&mut self, frames: usize, out: &mut Vec<u8>) {
        let sample_count = frames * TARGET_CHANNELS;
        out.clear();
        out.reserve(sample_count * 4);

        let game_on = self.controls.game_enabled.load(Ordering::Relaxed);
        let mic_on = self.controls.mic_enabled.load(Ordering::Relaxed);
        let game_gain = if game_on {
            self.controls.game_volume_pct.load(Ordering::Relaxed) as f32 / 100.0
        } else {
            0.0
        };
        let mic_gain = if mic_on {
            self.controls.mic_volume_pct.load(Ordering::Relaxed) as f32 / 100.0
        } else {
            0.0
        };
        let use_gate = self.controls.mic_noise_gate.load(Ordering::Relaxed);

        let mut game_buf = vec![0.0f32; sample_count];
        let mut mic_buf = vec![0.0f32; sample_count];

        if let Ok(mut q) = self.game_ring.lock() {
            let take = q.len().min(sample_count);
            for slot in game_buf.iter_mut().take(take) {
                if let Some(s) = q.pop_front() {
                    *slot = s;
                }
            }
        }
        if let Ok(mut q) = self.mic_ring.lock() {
            let take = q.len().min(sample_count);
            for slot in mic_buf.iter_mut().take(take) {
                if let Some(s) = q.pop_front() {
                    *slot = s;
                }
            }
        }

        let mut game_peak = 0.0f32;
        let mut mic_peak = 0.0f32;

        // Threshold for gentle noise gate (~ -40 dBFS)
        const GATE_OPEN_THRESH: f32 = 0.010;
        const GATE_HOLD_SAMPLES: u32 = 7200; // 150ms hold at 48kHz

        for f in 0..frames {
            let i0 = f * 2;
            let i1 = i0 + 1;

            let gl = game_buf[i0] * game_gain;
            let gr = game_buf[i1] * game_gain;
            game_peak = game_peak.max(gl.abs()).max(gr.abs());

            let raw_ml = mic_buf[i0] * mic_gain;
            let raw_mr = mic_buf[i1] * mic_gain;
            let raw_m_level = raw_ml.abs().max(raw_mr.abs());

            let eff_gate = if use_gate && mic_on {
                if raw_m_level >= GATE_OPEN_THRESH {
                    self.gate_hold_frames = GATE_HOLD_SAMPLES;
                    self.gate_gain = (self.gate_gain + 0.02).min(1.0);
                } else if self.gate_hold_frames > 0 {
                    self.gate_hold_frames -= 1;
                    self.gate_gain = (self.gate_gain + 0.02).min(1.0);
                } else {
                    self.gate_gain = (self.gate_gain - 0.0025).max(0.0);
                }
                self.gate_gain
            } else {
                self.gate_gain = 1.0;
                1.0
            };

            let ml = raw_ml * eff_gate;
            let mr = raw_mr * eff_gate;
            mic_peak = mic_peak.max(ml.abs()).max(mr.abs());

            // Soft limiter so loud explosions + voice never harshly clip
            let mix_l = soft_limit(gl + ml);
            let mix_r = soft_limit(gr + mr);

            out.extend_from_slice(&mix_l.to_le_bytes());
            out.extend_from_slice(&mix_r.to_le_bytes());
        }

        // Smooth decay on visual peaks
        let prev_g = self.controls.game_peak();
        let prev_m = self.controls.mic_peak();
        let next_g = game_peak.max(prev_g * 0.72).min(1.0);
        let next_m = mic_peak.max(prev_m * 0.72).min(1.0);
        self.controls
            .game_peak_bits
            .store(next_g.to_bits(), Ordering::Relaxed);
        self.controls
            .mic_peak_bits
            .store(next_m.to_bits(), Ordering::Relaxed);
    }

    pub fn stop(mut self) {
        self.stop_flag.store(true, Ordering::Relaxed);
        for h in self.handles.drain(..) {
            let _ = h.join();
        }
        self.controls.game_peak_bits.store(0, Ordering::Relaxed);
        self.controls.mic_peak_bits.store(0, Ordering::Relaxed);
    }
}

impl Drop for AudioCaptureSession {
    fn drop(&mut self) {
        self.stop_flag.store(true, Ordering::Relaxed);
        for h in self.handles.drain(..) {
            let _ = h.join();
        }
    }
}

#[inline]
fn soft_limit(x: f32) -> f32 {
    if x.abs() <= 0.85 {
        x
    } else {
        x.tanh()
    }
}

#[derive(Clone, Copy)]
enum SampleFmt {
    Float32,
    Pcm16,
    Pcm24,
    Pcm32,
}

struct ParsedFormat {
    sample_rate: u32,
    channels: usize,
    fmt: SampleFmt,
    block_align: usize,
}

unsafe fn parse_wave_format(pwfx: *const WAVEFORMATEX) -> Option<ParsedFormat> {
    if pwfx.is_null() {
        return None;
    }
    let wf = *pwfx;
    let channels = wf.nChannels as usize;
    let sample_rate = wf.nSamplesPerSec;
    let bits = wf.wBitsPerSample;
    let block_align = wf.nBlockAlign as usize;
    if channels == 0 || sample_rate == 0 || block_align == 0 {
        return None;
    }

    let tag = wf.wFormatTag;
    let fmt = if tag == WAVE_FORMAT_IEEE_FLOAT as u16 {
        SampleFmt::Float32
    } else if tag == WAVE_FORMAT_PCM_TAG {
        match bits {
            16 => SampleFmt::Pcm16,
            24 => SampleFmt::Pcm24,
            32 => SampleFmt::Pcm32,
            _ => return None,
        }
    } else if tag == WAVE_FORMAT_EXTENSIBLE as u16 {
        let ext = &*(pwfx as *const WAVEFORMATEXTENSIBLE);
        let sub: GUID = ext.SubFormat;
        if sub == SUBTYPE_IEEE_FLOAT {
            SampleFmt::Float32
        } else if sub == KSDATAFORMAT_SUBTYPE_PCM {
            match bits {
                16 => SampleFmt::Pcm16,
                24 => SampleFmt::Pcm24,
                32 => SampleFmt::Pcm32,
                _ => return None,
            }
        } else {
            return None;
        }
    } else {
        return None;
    };

    Some(ParsedFormat {
        sample_rate,
        channels,
        fmt,
        block_align,
    })
}

fn run_wasapi_capture_loop(
    stop: Arc<AtomicBool>,
    ring: Arc<Mutex<VecDeque<f32>>>,
    loopback: bool,
    device_id: Option<String>,
) {
    unsafe {
        let hr = CoInitializeEx(None, COINIT_MULTITHREADED);
        let should_uninit = hr.is_ok();

        while !stop.load(Ordering::Relaxed) {
            if let Err(_) = capture_once(&stop, &ring, loopback, device_id.as_deref()) {
                // Retry calmly if audio device disconnects or is unavailable
                for _ in 0..20 {
                    if stop.load(Ordering::Relaxed) {
                        break;
                    }
                    thread::sleep(Duration::from_millis(50));
                }
            }
        }

        if should_uninit {
            CoUninitialize();
        }
    }
}

unsafe fn capture_once(
    stop: &AtomicBool,
    ring: &Mutex<VecDeque<f32>>,
    loopback: bool,
    device_id: Option<&str>,
) -> windows::core::Result<()> {
    let enumerator: IMMDeviceEnumerator =
        CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;

    let device: IMMDevice = if loopback {
        enumerator.GetDefaultAudioEndpoint(eRender, eConsole)?
    } else if let Some(id) = device_id {
        if !id.is_empty() {
            let wide = HSTRING::from(id);
            enumerator
                .GetDevice(PCWSTR(wide.as_ptr()))
                .or_else(|_| enumerator.GetDefaultAudioEndpoint(eCapture, eConsole))?
        } else {
            enumerator.GetDefaultAudioEndpoint(eCapture, eConsole)?
        }
    } else {
        enumerator.GetDefaultAudioEndpoint(eCapture, eConsole)?
    };

    let audio_client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
    let mix_fmt_ptr = audio_client.GetMixFormat()?;
    let parsed = match parse_wave_format(mix_fmt_ptr) {
        Some(p) => p,
        None => {
            CoTaskMemFree(Some(mix_fmt_ptr as _));
            return Ok(());
        }
    };

    // 100ms buffer duration in 100ns units
    let buffer_duration_hns: i64 = 1_000_000;
    let flags = if loopback {
        AUDCLNT_STREAMFLAGS_LOOPBACK
    } else {
        0
    };

    let init_res = audio_client.Initialize(
        AUDCLNT_SHAREMODE_SHARED,
        flags,
        buffer_duration_hns,
        0,
        mix_fmt_ptr,
        None,
    );
    CoTaskMemFree(Some(mix_fmt_ptr as _));
    init_res?;

    let capture_client: IAudioCaptureClient = audio_client.GetService()?;
    audio_client.Start()?;

    let mut stereo_scratch: Vec<f32> = Vec::with_capacity(4096);
    let mut resampled: Vec<f32> = Vec::with_capacity(4096);
    let mut frac_pos: f64 = 0.0;
    let mut last_l: f32 = 0.0;
    let mut last_r: f32 = 0.0;

    while !stop.load(Ordering::Relaxed) {
        let mut packet_len = capture_client.GetNextPacketSize()?;
        if packet_len == 0 {
            thread::sleep(Duration::from_millis(5));
            continue;
        }

        while packet_len > 0 && !stop.load(Ordering::Relaxed) {
            let mut data_ptr = std::ptr::null_mut();
            let mut frames_avail = 0u32;
            let mut buf_flags = 0u32;

            capture_client.GetBuffer(
                &mut data_ptr,
                &mut frames_avail,
                &mut buf_flags,
                None,
                None,
            )?;

            let frames = frames_avail as usize;
            stereo_scratch.clear();
            let silent = (buf_flags & (AUDCLNT_BUFFERFLAGS_SILENT.0 as u32)) != 0
                || data_ptr.is_null();

            if silent {
                stereo_scratch.resize(frames * 2, 0.0);
            } else {
                let raw = std::slice::from_raw_parts(data_ptr, frames * parsed.block_align);
                decode_to_stereo_f32(raw, frames, &parsed, &mut stereo_scratch);
            }

            capture_client.ReleaseBuffer(frames_avail)?;

            // Resample to 48 kHz if needed
            let out_slice: &[f32] = if parsed.sample_rate == TARGET_SAMPLE_RATE {
                &stereo_scratch
            } else {
                resample_stereo_linear(
                    &stereo_scratch,
                    parsed.sample_rate,
                    TARGET_SAMPLE_RATE,
                    &mut frac_pos,
                    &mut last_l,
                    &mut last_r,
                    &mut resampled,
                );
                &resampled
            };

            if let Ok(mut q) = ring.lock() {
                if q.len() + out_slice.len() > MAX_RING_SAMPLES {
                    let drop_n = (q.len() + out_slice.len() - MAX_RING_SAMPLES) & !1;
                    for _ in 0..drop_n.min(q.len()) {
                        q.pop_front();
                    }
                }
                q.extend(out_slice.iter().copied());
            }

            packet_len = capture_client.GetNextPacketSize()?;
        }
    }

    let _ = audio_client.Stop();
    Ok(())
}

fn decode_to_stereo_f32(raw: &[u8], frames: usize, fmt: &ParsedFormat, out: &mut Vec<f32>) {
    out.reserve(frames * 2);
    let ch = fmt.channels;
    let bps = match fmt.fmt {
        SampleFmt::Float32 | SampleFmt::Pcm32 => 4,
        SampleFmt::Pcm24 => 3,
        SampleFmt::Pcm16 => 2,
    };

    for f in 0..frames {
        let base = f * fmt.block_align;
        let sample_at = |c: usize| -> f32 {
            let off = base + c * bps;
            if off + bps > raw.len() {
                return 0.0;
            }
            match fmt.fmt {
                SampleFmt::Float32 => {
                    f32::from_le_bytes([raw[off], raw[off + 1], raw[off + 2], raw[off + 3]])
                }
                SampleFmt::Pcm16 => {
                    let v = i16::from_le_bytes([raw[off], raw[off + 1]]);
                    v as f32 / 32768.0
                }
                SampleFmt::Pcm24 => {
                    let b0 = raw[off] as i32;
                    let b1 = (raw[off + 1] as i32) << 8;
                    let b2 = (raw[off + 2] as i8 as i32) << 16;
                    (b0 | b1 | b2) as f32 / 8388608.0
                }
                SampleFmt::Pcm32 => {
                    let v =
                        i32::from_le_bytes([raw[off], raw[off + 1], raw[off + 2], raw[off + 3]]);
                    v as f32 / 2147483648.0
                }
            }
        };

        let (l, r) = if ch == 1 {
            let m = sample_at(0);
            (m, m)
        } else if ch == 2 {
            (sample_at(0), sample_at(1))
        } else {
            // Simple downmix for 5.1 / 7.1 surround
            let fl = sample_at(0);
            let fr = sample_at(1);
            let fc = if ch > 2 { sample_at(2) * 0.707 } else { 0.0 };
            let rl = if ch > 4 { sample_at(4) * 0.5 } else { 0.0 };
            let rr = if ch > 5 { sample_at(5) * 0.5 } else { 0.0 };
            ((fl + fc + rl).clamp(-1.0, 1.0), (fr + fc + rr).clamp(-1.0, 1.0))
        };

        out.push(l);
        out.push(r);
    }
}

fn resample_stereo_linear(
    input: &[f32],
    in_rate: u32,
    out_rate: u32,
    frac_pos: &mut f64,
    last_l: &mut f32,
    last_r: &mut f32,
    out: &mut Vec<f32>,
) {
    out.clear();
    let in_frames = input.len() / 2;
    if in_frames == 0 {
        return;
    }
    let step = in_rate as f64 / out_rate as f64;
    let mut pos = *frac_pos;

    while pos < in_frames as f64 {
        let idx = pos.floor() as isize;
        let t = (pos - pos.floor()) as f32;

        let (l0, r0) = if idx < 0 {
            (*last_l, *last_r)
        } else {
            let i = (idx as usize).min(in_frames - 1) * 2;
            (input[i], input[i + 1])
        };
        let (l1, r1) = {
            let i = ((idx + 1).max(0) as usize).min(in_frames - 1) * 2;
            (input[i], input[i + 1])
        };

        out.push(l0 + (l1 - l0) * t);
        out.push(r0 + (r1 - r0) * t);
        pos += step;
    }

    *frac_pos = pos - in_frames as f64;
    *last_l = input[(in_frames - 1) * 2];
    *last_r = input[(in_frames - 1) * 2 + 1];
}
