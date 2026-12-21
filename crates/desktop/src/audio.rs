// Phase 3 (#70): desktop audio output, Opus session pipeline and closed-loop
// ABR feedback (PHASE_2 §3.3).
//
// cpal's `Stream` is `!Send`/`!Sync`, so one dedicated std thread owns the
// output stream and every cpal object. The async runtime only pushes stereo
// 48 kHz f32 frames into a bounded ring (dropping the oldest under overload)
// and sends device-control requests to that thread.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SampleRate, SizedSample, StreamConfig};
use openmirror_core::audio::abr::ABR_QUEUE_CONGESTED_FRAMES;
use openmirror_core::audio::{
    AbrController, AudioDecoder, DecodeStats, JitterBuffer, JitterPop, JitterPush,
};
use openmirror_core::protocol::continuity::{
    AbrFeedback, AudioFrame, ABR_MAX_BITRATE_KBPS, ABR_MAX_DECODE_P50_US, ABR_MAX_RTT_US,
    ABR_MIN_BITRATE_KBPS,
};
use openmirror_core::storage::settings::{valid_audio_output_device, AppSettingsValues};
use serde::{Deserialize, Serialize};
use specta::Type;

/// 1 second of stereo frames — hard cap so a stalled device cannot grow memory
/// or accumulate unbounded latency.
const AUDIO_RING_MAX_FRAMES: usize = 48_000;
/// Send ABR feedback every 5 played 20 ms frames (100 ms).
pub const ABR_FEEDBACK_EVERY_FRAMES: u32 = 5;
const CONTROL_TIMEOUT: Duration = Duration::from_secs(2);

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct AudioOutputDevice {
    pub name: String,
    pub is_default: bool,
}

/// Playback + device control seam. Production uses `CpalSink`; tests record
/// interleaved stereo 48 kHz f32 samples without touching audio hardware.
pub trait AudioSink: Send + Sync {
    fn play(&self, samples: &[f32]);
    fn set_device(&self, device: &str) -> Result<(), String>;
    fn list_devices(&self) -> Vec<AudioOutputDevice>;
}

enum WorkerCmd {
    EnsureStarted,
    SetDevice {
        device: String,
        reply: Sender<Result<(), String>>,
    },
    ListDevices {
        reply: Sender<Vec<AudioOutputDevice>>,
    },
}

type FrameRing = Arc<Mutex<VecDeque<[f32; 2]>>>;

pub struct CpalSink {
    ring: FrameRing,
    control_tx: Sender<WorkerCmd>,
    started: AtomicBool,
}

impl CpalSink {
    pub fn new() -> Self {
        let (control_tx, control_rx) = mpsc::channel();
        let ring: FrameRing = Arc::default();
        let worker_ring = ring.clone();
        // The thread stays idle until the first play/device command, so
        // constructing the runtime never probes audio hardware.
        let _ = std::thread::Builder::new()
            .name("openmirror-audio".into())
            .spawn(move || audio_worker(control_rx, worker_ring));
        Self {
            ring,
            control_tx,
            started: AtomicBool::new(false),
        }
    }

    fn request<T>(&self, make: impl FnOnce(Sender<T>) -> WorkerCmd) -> Result<T, String> {
        let (tx, rx) = mpsc::channel();
        self.control_tx
            .send(make(tx))
            .map_err(|_| "audio output thread stopped".to_string())?;
        rx.recv_timeout(CONTROL_TIMEOUT)
            .map_err(|_| "audio output thread did not respond".to_string())
    }
}

impl Default for CpalSink {
    fn default() -> Self {
        Self::new()
    }
}

impl AudioSink for CpalSink {
    fn play(&self, samples: &[f32]) {
        if !self.started.swap(true, Ordering::AcqRel) {
            let _ = self.control_tx.send(WorkerCmd::EnsureStarted);
        }
        let mut ring = self.ring.lock().unwrap_or_else(|e| e.into_inner());
        for pair in samples.as_chunks::<2>().0 {
            if ring.len() >= AUDIO_RING_MAX_FRAMES {
                ring.pop_front();
            }
            ring.push_back(*pair);
        }
    }

    fn set_device(&self, device: &str) -> Result<(), String> {
        if !valid_audio_output_device(device) {
            return Err("invalid audio output device name".into());
        }
        let result = self.request(|reply| WorkerCmd::SetDevice {
            device: device.to_string(),
            reply,
        })?;
        if result.is_ok() {
            self.started.store(true, Ordering::Release);
        }
        result
    }

    fn list_devices(&self) -> Vec<AudioOutputDevice> {
        self.request(|reply| WorkerCmd::ListDevices { reply })
            .unwrap_or_default()
    }
}

fn audio_worker(rx: Receiver<WorkerCmd>, ring: FrameRing) {
    // cpal types stay on this thread for the whole worker lifetime.
    let host = cpal::default_host();
    let mut desired_device = String::new();
    let mut stream: Option<cpal::Stream> = None;

    while let Ok(cmd) = rx.recv() {
        match cmd {
            WorkerCmd::EnsureStarted => {
                if stream.is_none() {
                    match open_stream(&host, &desired_device, &ring) {
                        Ok((built, name)) => {
                            tracing::info!(device = %name, "[audio] output stream opened");
                            stream = Some(built);
                        }
                        Err(error) => {
                            tracing::warn!(error = %error, "[audio] output unavailable");
                        }
                    }
                }
            }
            WorkerCmd::SetDevice { device, reply } => {
                if !valid_audio_output_device(&device) {
                    let _ = reply.send(Err("invalid audio output device name".into()));
                    continue;
                }
                match open_stream(&host, &device, &ring) {
                    Ok((built, name)) => {
                        ring.lock().unwrap_or_else(|e| e.into_inner()).clear();
                        stream = Some(built);
                        desired_device = device;
                        tracing::info!(device = %name, "[audio] output device selected");
                        let _ = reply.send(Ok(()));
                    }
                    Err(error) => {
                        let _ = reply.send(Err(error));
                    }
                }
            }
            WorkerCmd::ListDevices { reply } => {
                let _ = reply.send(list_output_devices(&host));
            }
        }
    }
}

fn list_output_devices(host: &cpal::Host) -> Vec<AudioOutputDevice> {
    let default_name = host
        .default_output_device()
        .and_then(|device| device.name().ok());
    let mut devices = Vec::new();
    if let Ok(outputs) = host.output_devices() {
        for device in outputs {
            let Ok(name) = device.name() else {
                continue;
            };
            if devices.iter().any(|d: &AudioOutputDevice| d.name == name) {
                continue;
            }
            let is_default = default_name.as_deref() == Some(name.as_str());
            devices.push(AudioOutputDevice { name, is_default });
        }
    }
    if devices.is_empty() {
        if let Some(name) = default_name {
            devices.push(AudioOutputDevice {
                name,
                is_default: true,
            });
        }
    }
    devices
}

fn open_stream(
    host: &cpal::Host,
    device_name: &str,
    ring: &FrameRing,
) -> Result<(cpal::Stream, String), String> {
    let (device, name) = if device_name.is_empty() {
        let device = host
            .default_output_device()
            .ok_or_else(|| "no default audio output device".to_string())?;
        let name = device.name().map_err(|e| e.to_string())?;
        (device, name)
    } else {
        let device = host
            .output_devices()
            .map_err(|e| e.to_string())?
            .find(|d| d.name().ok().as_deref() == Some(device_name))
            .ok_or_else(|| format!("audio output device not found: {device_name}"))?;
        (device, device_name.to_string())
    };

    let default = device.default_output_config().map_err(|e| e.to_string())?;
    let (format, channels) =
        if default.sample_rate().0 == 48_000 && supported_format(default.sample_format()) {
            (default.sample_format(), default.channels())
        } else {
            // Prefer any 48 kHz range; device audio is always Opus 48 kHz.
            let configs = device
                .supported_output_configs()
                .map_err(|e| e.to_string())?;
            let mut chosen = None;
            for range in configs {
                if range.min_sample_rate().0 <= 48_000
                    && range.max_sample_rate().0 >= 48_000
                    && supported_format(range.sample_format())
                {
                    chosen = Some((range.sample_format(), range.channels()));
                    break;
                }
            }
            // shortcut: only 48 kHz output configs are opened; non-48 kHz-only
            // devices fail closed instead of resampling.
            chosen.ok_or_else(|| {
                format!("audio output device {name} has no supported 48 kHz configuration")
            })?
        };
    let config = StreamConfig {
        channels,
        sample_rate: SampleRate(48_000),
        buffer_size: cpal::BufferSize::Default,
    };

    let stream = match format {
        SampleFormat::F32 => build_stream::<f32>(&device, &config, ring),
        SampleFormat::F64 => build_stream::<f64>(&device, &config, ring),
        SampleFormat::I8 => build_stream::<i8>(&device, &config, ring),
        SampleFormat::I16 => build_stream::<i16>(&device, &config, ring),
        SampleFormat::I32 => build_stream::<i32>(&device, &config, ring),
        SampleFormat::I64 => build_stream::<i64>(&device, &config, ring),
        SampleFormat::U8 => build_stream::<u8>(&device, &config, ring),
        SampleFormat::U16 => build_stream::<u16>(&device, &config, ring),
        SampleFormat::U32 => build_stream::<u32>(&device, &config, ring),
        SampleFormat::U64 => build_stream::<u64>(&device, &config, ring),
        other => Err(format!("unsupported output sample format: {other:?}")),
    }?;
    stream.play().map_err(|e| e.to_string())?;
    Ok((stream, name))
}

fn supported_format(format: SampleFormat) -> bool {
    matches!(
        format,
        SampleFormat::F32
            | SampleFormat::F64
            | SampleFormat::I8
            | SampleFormat::I16
            | SampleFormat::I32
            | SampleFormat::I64
            | SampleFormat::U8
            | SampleFormat::U16
            | SampleFormat::U32
            | SampleFormat::U64
    )
}

fn build_stream<T>(
    device: &cpal::Device,
    config: &StreamConfig,
    ring: &FrameRing,
) -> Result<cpal::Stream, String>
where
    T: SizedSample + FromSample<f32> + 'static,
{
    let channels = config.channels as usize;
    let ring = ring.clone();
    let err_fn = |error| tracing::warn!(%error, "[audio] output stream error");
    device
        .build_output_stream(
            config,
            move |data: &mut [T], _: &cpal::OutputCallbackInfo| {
                let mut ring = ring.lock().unwrap_or_else(|e| e.into_inner());
                for frame in data.chunks_mut(channels) {
                    let [left, right] = ring.pop_front().unwrap_or([0.0, 0.0]);
                    if channels == 1 {
                        frame[0] = T::from_sample((left + right) * 0.5);
                        continue;
                    }
                    for (index, out) in frame.iter_mut().enumerate() {
                        *out = match index {
                            0 => T::from_sample(left),
                            1 => T::from_sample(right),
                            _ => T::from_sample(0.0),
                        };
                    }
                }
            },
            err_fn,
            None,
        )
        .map_err(|e| e.to_string())
}

impl From<&AppSettingsValues> for AudioRuntimeSettings {
    fn from(values: &AppSettingsValues) -> Self {
        Self {
            forwarding: values.audio_forwarding,
            muted: values.audio_muted,
            volume: values.audio_volume.min(100),
            output_device: values.audio_output_device.clone(),
            max_bitrate_kbps: values
                .max_bitrate_kbps
                .clamp(ABR_MIN_BITRATE_KBPS, ABR_MAX_BITRATE_KBPS),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AudioRuntimeSettings {
    pub forwarding: bool,
    pub muted: bool,
    pub volume: u8,
    pub output_device: String,
    pub max_bitrate_kbps: u32,
}

impl Default for AudioRuntimeSettings {
    fn default() -> Self {
        Self::from(&AppSettingsValues::default())
    }
}

/// Shared backend audio state: applies SQLite-backed settings and scales PCM
/// before it reaches the sink. Live settings changes apply from the next frame.
pub struct AudioRuntime {
    sink: Arc<dyn AudioSink>,
    settings: Mutex<AudioRuntimeSettings>,
}

impl AudioRuntime {
    pub fn new(sink: Arc<dyn AudioSink>) -> Self {
        Self {
            sink,
            settings: Mutex::new(AudioRuntimeSettings::default()),
        }
    }

    pub fn settings(&self) -> AudioRuntimeSettings {
        self.settings
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    pub fn list_devices(&self) -> Vec<AudioOutputDevice> {
        self.sink.list_devices()
    }

    pub fn apply_settings(&self, values: &AppSettingsValues) {
        let next = AudioRuntimeSettings::from(values);
        let device_changed = {
            let mut settings = self.settings.lock().unwrap_or_else(|e| e.into_inner());
            let changed = settings.output_device != next.output_device;
            *settings = next;
            changed
        };
        if device_changed {
            self.apply_device();
        }
    }

    pub fn set_forwarding(&self, forwarding: bool) {
        self.settings
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .forwarding = forwarding;
    }

    pub fn set_muted(&self, muted: bool) {
        self.settings
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .muted = muted;
    }

    pub fn set_volume(&self, volume: u8) {
        self.settings
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .volume = volume.min(100);
    }

    pub fn set_max_bitrate_kbps(&self, kbps: u32) {
        self.settings
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .max_bitrate_kbps = kbps.clamp(ABR_MIN_BITRATE_KBPS, ABR_MAX_BITRATE_KBPS);
    }

    pub fn set_output_device(&self, device: &str) -> Result<(), String> {
        if !valid_audio_output_device(device) {
            return Err("invalid audio output device name".into());
        }
        self.sink.set_device(device)?;
        self.settings
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .output_device = device.to_string();
        Ok(())
    }

    pub fn play(&self, samples: &[f32]) {
        let settings = self.settings();
        if !settings.forwarding {
            return;
        }
        let gain = if settings.muted {
            0.0
        } else {
            settings.volume as f32 / 100.0
        };
        if gain == 1.0 {
            self.sink.play(samples);
        } else {
            let scaled: Vec<f32> = samples.iter().map(|sample| sample * gain).collect();
            self.sink.play(&scaled);
        }
    }

    fn apply_device(&self) {
        let device = self.settings().output_device;
        if let Err(error) = self.sink.set_device(&device) {
            tracing::warn!(device = %device, error = %error, "[audio] device selection failed; keeping previous output");
        }
    }
}

/// Per-LAN-session audio pipeline: 20 ms jitter buffer drained on a 20 ms
/// playback tick, Opus decode/PLC, decode-time stats and ABR feedback.
pub struct AudioSession {
    jitter: JitterBuffer<AudioFrame>,
    decoder: Option<AudioDecoder>,
    stats: DecodeStats,
    abr: AbrController,
    frames_since_feedback: u32,
    max_queue_frames: u32,
    feedback_seq: u64,
}

impl Default for AudioSession {
    fn default() -> Self {
        Self::new()
    }
}

impl AudioSession {
    pub fn new() -> Self {
        Self {
            jitter: JitterBuffer::default(),
            decoder: None,
            stats: DecodeStats::default(),
            abr: AbrController::new(16_000),
            frames_since_feedback: 0,
            max_queue_frames: 0,
            feedback_seq: 0,
        }
    }

    /// Validate and enqueue one encrypted-channel audio payload. Drops frames
    /// fail-closed when forwarding is off or the frame is malformed.
    pub fn accept_frame(&mut self, payload: &[u8], runtime: &AudioRuntime) -> bool {
        if !runtime.settings().forwarding {
            self.reset_buffer();
            return false;
        }
        let frame = match AudioFrame::decode(payload) {
            Ok(frame) => frame,
            Err(error) => {
                tracing::warn!(%error, "[audio] dropping invalid audio frame");
                return false;
            }
        };
        let accepted = match self.jitter.push(frame.seq, frame) {
            JitterPush::Accepted => true,
            JitterPush::Late => {
                tracing::debug!("[audio] dropped late frame");
                false
            }
            JitterPush::Duplicate => {
                tracing::debug!("[audio] dropped duplicate frame");
                false
            }
            JitterPush::Overflow => {
                tracing::warn!("[audio] jitter buffer full; dropped frame");
                false
            }
        };
        self.max_queue_frames = self.max_queue_frames.max(self.jitter.len() as u32);
        accepted
    }

    /// One 20 ms playback tick: decode/play the next in-order frame, run Opus
    /// PLC across a gap, or stay silent while buffering/underrun.
    pub fn play_tick(&mut self, runtime: &AudioRuntime) -> bool {
        if !runtime.settings().forwarding {
            self.reset_buffer();
            return false;
        }
        match self.jitter.pop() {
            JitterPop::Frame { payload, .. } => {
                if self.decoder.is_none() {
                    match AudioDecoder::new(payload.channels) {
                        Ok(decoder) => self.decoder = Some(decoder),
                        Err(error) => {
                            tracing::warn!(%error, "[audio] decoder init failed");
                            return false;
                        }
                    }
                }
                let Some(decoder) = self.decoder.as_mut() else {
                    return false;
                };
                match decoder.decode(&payload) {
                    Ok(decoded) => {
                        self.stats.record(decoded.decode_us);
                        runtime.play(&decoded.samples);
                        self.frames_since_feedback += 1;
                        true
                    }
                    Err(error) => {
                        tracing::warn!(%error, "[audio] decode failed; dropping frame");
                        false
                    }
                }
            }
            JitterPop::Missing { seq } => {
                let Some(decoder) = self.decoder.as_mut() else {
                    return false;
                };
                match decoder.conceal() {
                    Ok(decoded) => {
                        tracing::debug!(seq, "[audio] concealed lost frame");
                        runtime.play(&decoded.samples);
                        self.frames_since_feedback += 1;
                        true
                    }
                    Err(error) => {
                        tracing::warn!(%error, "[audio] concealment failed");
                        false
                    }
                }
            }
            JitterPop::Underrun | JitterPop::Buffering => false,
        }
    }

    pub fn wants_feedback(&self) -> bool {
        self.frames_since_feedback >= ABR_FEEDBACK_EVERY_FRAMES
            || self.max_queue_frames > ABR_QUEUE_CONGESTED_FRAMES
    }

    /// Turn accumulated telemetry into one `AbrFeedback` (target clamped to
    /// the protocol range and the user's LAN bitrate ceiling).
    pub fn feedback(&mut self, runtime: &AudioRuntime, rtt_us: u32) -> AbrFeedback {
        let runtime_settings = runtime.settings();
        self.abr.set_max_kbps(runtime_settings.max_bitrate_kbps);
        let rtt_us = rtt_us.min(ABR_MAX_RTT_US);
        let decode_p50_us = self.stats.p50_us().min(ABR_MAX_DECODE_P50_US);
        let queue_frames = self.max_queue_frames;
        let target_bitrate_kbps = self.abr.feedback(rtt_us, decode_p50_us, queue_frames);
        let seq = self.feedback_seq;
        self.feedback_seq = self.feedback_seq.wrapping_add(1);
        self.frames_since_feedback = 0;
        self.max_queue_frames = self.jitter.len() as u32;
        AbrFeedback {
            seq,
            rtt_us,
            decode_p50_us,
            target_bitrate_kbps,
        }
    }

    fn reset_buffer(&mut self) {
        self.jitter = JitterBuffer::default();
        self.decoder = None;
        self.frames_since_feedback = 0;
        self.max_queue_frames = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct RecordingSink {
        samples: Mutex<Vec<f32>>,
        device: Mutex<String>,
        device_error: Mutex<Option<String>>,
    }

    impl AudioSink for RecordingSink {
        fn play(&self, samples: &[f32]) {
            self.samples
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .extend_from_slice(samples);
        }

        fn set_device(&self, device: &str) -> Result<(), String> {
            if let Some(error) = self
                .device_error
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone()
            {
                return Err(error);
            }
            *self.device.lock().unwrap_or_else(|e| e.into_inner()) = device.to_string();
            Ok(())
        }

        fn list_devices(&self) -> Vec<AudioOutputDevice> {
            vec![AudioOutputDevice {
                name: "Test Output".into(),
                is_default: true,
            }]
        }
    }

    #[test]
    fn runtime_scales_by_volume_and_mutes_playback() {
        let sink = Arc::new(RecordingSink::default());
        let runtime = AudioRuntime::new(sink.clone());
        runtime.set_forwarding(true);
        runtime.set_volume(50);
        runtime.play(&[1.0, -1.0]);
        let after_half = sink.samples.lock().unwrap().clone();
        assert_eq!(after_half, vec![0.5, -0.5]);

        runtime.set_muted(true);
        runtime.play(&[1.0, -1.0]);
        assert_eq!(
            sink.samples.lock().unwrap().as_slice(),
            &[0.5, -0.5, 0.0, 0.0]
        );

        runtime.set_muted(false);
        runtime.set_forwarding(false);
        runtime.play(&[1.0, 1.0]);
        assert_eq!(sink.samples.lock().unwrap().len(), 4);
    }

    #[test]
    fn runtime_applies_device_selection_and_fails_closed_when_unavailable() {
        let sink = Arc::new(RecordingSink::default());
        let runtime = AudioRuntime::new(sink.clone());
        let values = AppSettingsValues {
            audio_output_device: "HDMI 0".into(),
            audio_muted: true,
            audio_volume: 33,
            max_bitrate_kbps: 9_000,
            ..Default::default()
        };
        runtime.apply_settings(&values);
        let settings = runtime.settings();
        assert_eq!(settings.output_device, "HDMI 0");
        assert!(settings.muted);
        assert_eq!(settings.volume, 33);
        assert_eq!(settings.max_bitrate_kbps, 9_000);
        assert_eq!(*sink.device.lock().unwrap(), "HDMI 0");

        *sink.device_error.lock().unwrap() = Some("missing device".into());
        runtime.apply_settings(&AppSettingsValues::default());
        // Runtime keeps desired settings; sink failure is logged not fatal.
        assert_eq!(runtime.settings().output_device, "");
    }

    #[test]
    fn malformed_and_forwarding_off_audio_never_reach_the_sink() {
        let sink = Arc::new(RecordingSink::default());
        let runtime = AudioRuntime::new(sink.clone());
        let mut session = AudioSession::new();
        // Forwarding defaults off: valid/invalid payloads are dropped.
        assert!(!session.accept_frame(&[1, 2, 3], &runtime));
        runtime.set_forwarding(true);
        assert!(!session.accept_frame(&[1, 2, 3], &runtime));
        assert!(!session.play_tick(&runtime));
        assert!(sink.samples.lock().unwrap().is_empty());
    }
}
