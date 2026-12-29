// Opus 48 kHz decoder for Phase 2a `AudioFrame`s. Output is always interleaved
// stereo f32 (mono device audio is duplicated to both channels) so playback
// backends only deal with one PCM shape. Decode wall time is measured per
// packet and fed to the ABR controller.

use std::time::Instant;

use opus_decoder::OpusDecoder;

use crate::protocol::continuity::{
    AudioFrame, AUDIO_OPUS_FRAME_DURATION_MS, AUDIO_OPUS_SAMPLE_RATE_HZ,
};

pub const PCM_OUTPUT_CHANNELS: usize = 2;
pub const PCM_SAMPLES_PER_FRAME: usize =
    (AUDIO_OPUS_SAMPLE_RATE_HZ as usize * AUDIO_OPUS_FRAME_DURATION_MS as usize) / 1000;

/// 20 ms mono Opus packet encoded from a 440 Hz tone (opusenc, 48 kHz);
/// shared by decoder and desktop loopback tests.
pub const OPUS_MONO_20MS_FIXTURE: &[u8] = &[
    0xf8, 0x78, 0x72, 0xc1, 0xee, 0x9b, 0x7a, 0xc4, 0x53, 0x1b, 0x5c, 0xf3, 0x3b, 0x5b, 0xd6, 0x9a,
    0x40, 0x1a, 0x7f, 0xa9, 0x36, 0xbc, 0xc4, 0xbb, 0x2d, 0xc5, 0xba, 0x5a, 0x6f, 0x7b, 0x3f, 0x54,
    0x2b, 0xb3, 0xa3, 0x74, 0xb2, 0xb6, 0xe2, 0x82, 0x20, 0x60, 0xcd, 0x27, 0x47, 0x5b, 0xb5, 0x4b,
    0xf0, 0x03, 0x4c, 0xff, 0x9d, 0x28, 0x8e, 0x61, 0x8e, 0xfb, 0xce, 0xc2, 0x66, 0xe3, 0xa4, 0xd1,
    0xa5, 0x93, 0x20, 0xf8, 0x13, 0x0e, 0xc5, 0xfd, 0x4b, 0xed, 0xd0, 0xa4, 0x30, 0xda, 0xa8, 0xde,
    0xc8, 0x38, 0xee, 0x48, 0x55, 0xc2, 0x5f, 0x11, 0x61, 0x8e, 0x81, 0xd8, 0x45, 0x66, 0xef, 0xf5,
    0xfb, 0x58, 0x5a, 0x2c, 0x95, 0x6c, 0x00, 0x42, 0x74, 0x6a, 0x5b, 0xbf, 0x72, 0x3c, 0x4b, 0xca,
    0x63, 0x48, 0x1f, 0x73, 0x49, 0xb8, 0x8f, 0xd8, 0x2f, 0x09, 0xc5, 0x56, 0x0f, 0x3a, 0xed, 0x1d,
    0x9b, 0x9a, 0xa9, 0xd6, 0x00, 0x66, 0x38, 0x33, 0xfa, 0x9a, 0x30, 0xad, 0x5b, 0x06, 0x57, 0x27,
    0xed, 0x0c, 0xa8, 0xcf, 0x49, 0xc0, 0x48, 0x72, 0xc5, 0x8e, 0xb2, 0x64, 0xaf, 0x44, 0x05, 0x66,
    0x9b, 0x9c, 0x29, 0x40, 0x71, 0xd0, 0x38, 0xaa, 0x0a, 0x69, 0x83, 0xf2, 0x9a, 0x4f, 0x06, 0x2e,
    0xa1, 0xcb, 0x1d, 0xc2, 0x04, 0xaf, 0x11, 0xbf, 0x32, 0xff, 0xe9, 0xbd, 0x7b, 0x4f, 0xa5, 0x6d,
    0xf6, 0xed, 0x41, 0x99, 0x9d, 0xd4, 0xd2, 0x0b, 0x0e, 0xd0, 0x39, 0x22, 0x1c, 0xfa, 0x1f, 0xae,
    0xd1, 0xa2, 0x1c, 0xfa, 0x07, 0xd0, 0x3c, 0xdb, 0xc5, 0xba, 0xf5, 0x48, 0x94, 0xbe, 0x2b, 0xfd,
    0x2f, 0xbf, 0xf1, 0x91, 0xd4, 0xa9, 0x06, 0x83, 0xa8, 0xe3, 0x8f, 0xe2, 0x09, 0xed, 0xd4, 0x2a,
    0x81, 0xb3, 0x4c, 0x1d, 0x49, 0x24, 0xdf, 0x3f, 0x20, 0xcd, 0xba, 0xaf, 0xe7, 0x79, 0x84, 0x13,
    0xf0, 0x5a, 0xf5, 0x15, 0x9a, 0x43, 0xc2, 0xee, 0x16, 0x34, 0xb4, 0x0f, 0xb2, 0xde, 0x58, 0x0f,
    0x77, 0x0a, 0xdf, 0xbf, 0xfe, 0x4a, 0x46, 0x0d, 0xfe, 0xf6, 0x8b, 0x22, 0xe4, 0x5e, 0x81, 0x74,
    0x50, 0x3b, 0xd8, 0xa6, 0x52, 0x66, 0xc0, 0x64, 0x01, 0x68, 0x34, 0x32, 0x16, 0xd3, 0xec, 0xad,
    0x3a, 0xce, 0x78, 0xf8, 0xea, 0x8a, 0xac, 0xfd, 0x2f, 0x6c, 0x95, 0x11, 0x7f,
];

#[derive(Debug, thiserror::Error)]
pub enum AudioError {
    #[error("unsupported audio channel count: {0}")]
    UnsupportedChannels(u8),
    #[error("opus decoder init failed: {0}")]
    Init(String),
    #[error("invalid audio frame: {0}")]
    InvalidFrame(String),
    #[error("opus decode failed: {0}")]
    Decode(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct DecodedAudio {
    /// Interleaved stereo f32 samples at 48 kHz.
    pub samples: Vec<f32>,
    /// Wall-clock decode duration for the feedback loop.
    pub decode_us: u32,
}

pub struct AudioDecoder {
    channels: u8,
    decoder: OpusDecoder,
    scratch: Vec<f32>,
}

impl AudioDecoder {
    pub fn new(channels: u8) -> Result<Self, AudioError> {
        if !(1..=2).contains(&channels) {
            return Err(AudioError::UnsupportedChannels(channels));
        }
        let decoder = OpusDecoder::new(AUDIO_OPUS_SAMPLE_RATE_HZ, channels as usize)
            .map_err(|e| AudioError::Init(e.to_string()))?;
        Ok(Self {
            channels,
            decoder,
            scratch: vec![0.0; OpusDecoder::MAX_FRAME_SIZE_48K * channels as usize],
        })
    }

    pub fn channels(&self) -> u8 {
        self.channels
    }

    pub fn reset(&mut self) {
        self.decoder.reset();
    }

    /// Decode one validated 48 kHz Opus frame into interleaved stereo PCM.
    pub fn decode(&mut self, frame: &AudioFrame) -> Result<DecodedAudio, AudioError> {
        frame
            .validate()
            .map_err(|e| AudioError::InvalidFrame(e.to_string()))?;
        if frame.channels != self.channels {
            *self = Self::new(frame.channels)?;
        }
        let started = Instant::now();
        let per_channel = self
            .decoder
            .decode_float(&frame.opus, &mut self.scratch, false)
            .map_err(|e| AudioError::Decode(e.to_string()))?;
        let decode_us = started.elapsed().as_micros().min(u32::MAX as u128) as u32;
        let total = per_channel
            .checked_mul(self.channels as usize)
            .filter(|&n| n <= self.scratch.len())
            .ok_or_else(|| AudioError::Decode("decoded sample count out of bounds".into()))?;
        Ok(DecodedAudio {
            samples: upmix_to_stereo(&self.scratch[..total], self.channels),
            decode_us,
        })
    }

    /// Packet-loss concealment: ask Opus to extrapolate from decoder state.
    pub fn conceal(&mut self) -> Result<DecodedAudio, AudioError> {
        let started = Instant::now();
        let per_channel = self
            .decoder
            .decode_float(&[], &mut self.scratch, false)
            .map_err(|e| AudioError::Decode(e.to_string()))?;
        let decode_us = started.elapsed().as_micros().min(u32::MAX as u128) as u32;
        let total = per_channel
            .checked_mul(self.channels as usize)
            .filter(|&n| n <= self.scratch.len())
            .ok_or_else(|| AudioError::Decode("concealed sample count out of bounds".into()))?;
        Ok(DecodedAudio {
            samples: upmix_to_stereo(&self.scratch[..total], self.channels),
            decode_us,
        })
    }
}

fn upmix_to_stereo(samples: &[f32], channels: u8) -> Vec<f32> {
    match channels {
        1 => {
            let mut out = Vec::with_capacity(samples.len() * 2);
            for &s in samples {
                out.push(s);
                out.push(s);
            }
            out
        }
        2 => samples.to_vec(),
        _ => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(seq: u64, channels: u8, opus: &[u8]) -> AudioFrame {
        AudioFrame {
            seq,
            timestamp_us: seq * 20_000,
            sample_rate_hz: 48_000,
            channels,
            opus: opus.to_vec(),
        }
    }

    #[test]
    fn decodes_mono_opus_to_stereo_20ms_pcm() {
        let mut decoder = AudioDecoder::new(1).unwrap();
        let decoded = decoder
            .decode(&frame(0, 1, OPUS_MONO_20MS_FIXTURE))
            .expect("decode");
        assert_eq!(decoded.samples.len(), PCM_SAMPLES_PER_FRAME * 2);
        assert!(decoded.samples.iter().any(|&s| s.abs() > 0.001));
        // Mono is duplicated to both stereo channels.
        for pair in decoded.samples.as_chunks::<2>().0 {
            assert_eq!(pair[0], pair[1]);
        }
        assert!(decoded.decode_us < 5_000_000);
    }

    #[test]
    fn plc_returns_a_concealed_frame_after_a_packet() {
        let mut decoder = AudioDecoder::new(1).unwrap();
        decoder
            .decode(&frame(0, 1, OPUS_MONO_20MS_FIXTURE))
            .unwrap();
        let concealed = decoder.conceal().expect("plc");
        assert!(!concealed.samples.is_empty());
        assert_eq!(concealed.samples.len() % 2, 0);
    }

    #[test]
    fn rejects_invalid_frames_and_channels() {
        assert!(matches!(
            AudioDecoder::new(0),
            Err(AudioError::UnsupportedChannels(0))
        ));
        assert!(matches!(
            AudioDecoder::new(3),
            Err(AudioError::UnsupportedChannels(3))
        ));
        let mut decoder = AudioDecoder::new(1).unwrap();
        let bad_rate = AudioFrame {
            sample_rate_hz: 44_100,
            ..frame(0, 1, OPUS_MONO_20MS_FIXTURE)
        };
        assert!(matches!(
            decoder.decode(&bad_rate),
            Err(AudioError::InvalidFrame(_))
        ));
        let garbage = frame(0, 1, &[0xFF, 0xFF, 0xFF]);
        assert!(matches!(
            decoder.decode(&garbage),
            Err(AudioError::Decode(_)) | Err(AudioError::InvalidFrame(_))
        ));
    }
}
