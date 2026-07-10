use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{Device, SampleFormat, Stream, StreamConfig};
use opus::{Decoder, Channels};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

/// Desktop audio playback for received audio frames
pub struct AudioPlayback {
    device: Option<Device>,
    stream: Option<Stream>,
    decoder: Option<Decoder>,
    buffer: Arc<Mutex<Vec<i16>>>,
    volume: Arc<Mutex<f32>>,
    sample_rate: u32,
    channels: u16,
    /// Audio clock offset (device_time - local_time)
    clock_offset: Arc<Mutex<i64>>,
    /// Last received timestamp (microseconds)
    last_timestamp: Arc<Mutex<u64>>,
    /// Video presentation timestamp (set by renderer)
    video_pts: Arc<Mutex<u64>>,
    /// Sync drift threshold (microseconds)
    sync_threshold: i64,
    /// Jitter buffer size (samples)
    jitter_buffer_size: usize,
    /// Jitter buffer fill level
    jitter_fill: Arc<Mutex<usize>>,
}

impl AudioPlayback {
    pub fn new() -> Self {
        Self {
            device: None,
            stream: None,
            decoder: None,
            buffer: Arc::new(Mutex::new(Vec::new())),
            volume: Arc::new(Mutex::new(1.0)),
            sample_rate: 0,
            channels: 0,
            clock_offset: Arc::new(Mutex::new(0)),
            last_timestamp: Arc::new(Mutex::new(0)),
            video_pts: Arc::new(Mutex::new(0)),
            sync_threshold: 50_000, // 50ms threshold
            jitter_buffer_size: 4800, // 100ms at 48kHz
            jitter_fill: Arc::new(Mutex::new(0)),
        }
    }
    
    pub fn set_volume(&self, volume: f32) {
        let mut vol = self.volume.lock().unwrap();
        *vol = volume.clamp(0.0, 2.0);
    }
    
    pub fn volume(&self) -> f32 {
        *self.volume.lock().unwrap()
    }
    
    pub fn start(&mut self, sample_rate: u32, channels: u16) -> Result<(), String> {
        self.sample_rate = sample_rate;
        self.channels = channels;
        self.start_stream()
    }
    
    fn start_stream(&mut self) -> Result<(), String> {
        let host = cpal::default_host();
        let device = host.default_output_device()
            .ok_or("No output device available")?;
        
        let config = StreamConfig {
            channels: self.channels as u16,
            sample_rate: cpal::SampleRate(self.sample_rate),
            buffer_size: cpal::BufferSize::Default,
        };
        
        let decoder_channels = if self.channels == 1 { Channels::Mono } else { Channels::Stereo };
        let decoder = Decoder::new(self.sample_rate, decoder_channels)
            .map_err(|e| format!("Failed to create Opus decoder: {e}"))?;
        
        let buffer = self.buffer.clone();
        let volume = self.volume.clone();
        
        let stream = device.build_output_stream(
            &config,
            move |data: &mut [i16], _: &cpal::OutputCallbackInfo| {
                let mut buf = buffer.lock().unwrap();
                let vol = *volume.lock().unwrap();
                let len = std::cmp::min(data.len(), buf.len());
                for i in 0..len {
                    data[i] = (buf[i] as f32 * vol) as i16;
                }
                buf.drain(..len);
            },
            |err| eprintln!("Audio stream error: {err}"),
            None,
        ).map_err(|e| format!("Failed to build output stream: {e}"))?;
        
        stream.play().map_err(|e| format!("Failed to play stream: {e}"))?;
        
        self.device = Some(device);
        self.stream = Some(stream);
        self.decoder = Some(decoder);
        
        Ok(())
    }
    
    pub fn play_opus_frame(&mut self, data: &[u8], timestamp_us: u64) -> Result<(), String> {
        let decoder = self.decoder.as_mut()
            .ok_or("Decoder not initialized")?;
        
        let max_frames = 4800; // 100ms at 48kHz
        let mut pcm_buf = vec![0i16; max_frames];
        
        let decoded_frames = decoder.decode(data, &mut pcm_buf, false)
            .map_err(|e| format!("Opus decode error: {e}"))?;
        
        pcm_buf.truncate(decoded_frames);
        
        // Update clock offset on first frame
        let mut last_ts = self.last_timestamp.lock().unwrap();
        if *last_ts == 0 && timestamp_us > 0 {
            let local_us = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_micros() as u64;
            let mut offset = self.clock_offset.lock().unwrap();
            *offset = timestamp_us as i64 - local_us as i64;
        }
        *last_ts = timestamp_us;
        drop(last_ts);
        
        // Jitter buffer: drop frames if buffer is too full
        let mut fill = self.jitter_fill.lock().unwrap();
        if *fill + pcm_buf.len() > self.jitter_buffer_size * 2 {
            // Buffer is over 2x full, drop oldest frames
            let mut buffer = self.buffer.lock().unwrap();
            let drop_amount = std::cmp::min(buffer.len(), pcm_buf.len());
            buffer.drain(..drop_amount);
            *fill = fill.saturating_sub(drop_amount);
        }
        *fill += pcm_buf.len();
        drop(fill);
        
        let mut buffer = self.buffer.lock().unwrap();
        buffer.extend_from_slice(&pcm_buf);
        
        Ok(())
    }
    
    pub fn stop(&mut self) {
        self.stream = None;
        self.device = None;
        self.decoder = None;
        self.buffer.lock().unwrap().clear();
    }
    
    pub fn check_device_changed(&mut self) -> Result<bool, String> {
        let host = cpal::default_host();
        let current_device = host.default_output_device()
            .ok_or("No output device available")?;
        
        let device_changed = match &self.device {
            Some(old_device) => old_device.name() != current_device.name(),
            None => true,
        };
        
        if device_changed {
            self.stream = None;
            self.device = None;
            self.decoder = None;
            self.buffer.lock().unwrap().clear();
            self.start_stream()?;
            return Ok(true);
        }
        
        Ok(false)
    }
    
    /// Update video presentation timestamp for sync
    pub fn update_video_pts(&self, pts_us: u64) {
        let mut video_pts = self.video_pts.lock().unwrap();
        *video_pts = pts_us;
    }
    
    /// Get current audio-video sync drift (positive = audio ahead)
    pub fn get_sync_drift(&self) -> i64 {
        let audio_ts = *self.last_timestamp.lock().unwrap() as i64;
        let video_ts = *self.video_pts.lock().unwrap() as i64;
        let offset = *self.clock_offset.lock().unwrap();
        
        if audio_ts == 0 || video_ts == 0 {
            return 0;
        }
        
        // Adjust audio timestamp by clock offset
        let adjusted_audio = audio_ts - offset;
        adjusted_audio - video_ts
    }
    
    /// Check if audio is ahead of video (needs buffering)
    pub fn is_ahead(&self) -> bool {
        self.get_sync_drift() > self.sync_threshold
    }
    
    /// Check if audio is behind video (needs skipping)
    pub fn is_behind(&self) -> bool {
        self.get_sync_drift() < -self.sync_threshold
    }
}
