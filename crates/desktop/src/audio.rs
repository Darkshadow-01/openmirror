use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{Device, SampleFormat, Stream, StreamConfig};
use opus::{Decoder, Channels};
use std::sync::{Arc, Mutex};

/// Desktop audio playback for received audio frames
pub struct AudioPlayback {
    device: Option<Device>,
    stream: Option<Stream>,
    decoder: Option<Decoder>,
    buffer: Arc<Mutex<Vec<i16>>>,
    volume: Arc<Mutex<f32>>,
}

impl AudioPlayback {
    pub fn new() -> Self {
        Self {
            device: None,
            stream: None,
            decoder: None,
            buffer: Arc::new(Mutex::new(Vec::new())),
            volume: Arc::new(Mutex::new(1.0)),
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
        let host = cpal::default_host();
        let device = host.default_output_device()
            .ok_or("No output device available")?;
        
        let config = StreamConfig {
            channels: channels as u16,
            sample_rate: cpal::SampleRate(sample_rate),
            buffer_size: cpal::BufferSize::Default,
        };
        
        let decoder_channels = if channels == 1 { Channels::Mono } else { Channels::Stereo };
        let decoder = Decoder::new(sample_rate, decoder_channels)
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
    
    pub fn play_opus_frame(&mut self, data: &[u8]) -> Result<(), String> {
        let decoder = self.decoder.as_mut()
            .ok_or("Decoder not initialized")?;
        
        let max_frames = 4800; // 100ms at 48kHz
        let mut pcm_buf = vec![0i16; max_frames];
        
        let decoded_frames = decoder.decode(data, &mut pcm_buf, false)
            .map_err(|e| format!("Opus decode error: {e}"))?;
        
        pcm_buf.truncate(decoded_frames);
        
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
}
