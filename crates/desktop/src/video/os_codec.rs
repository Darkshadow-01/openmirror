//! Windows Media Foundation / macOS VideoToolbox H.264 decode via
//! `kessel-video`'s safe OS codec wrappers. Only hardware sessions are
//! accepted (`HardwareOnly`); anything else is an error so the caller can fall
//! back to the software decoder.

use std::sync::Arc;
use std::time::{Duration, Instant};

use kessel_video::{
    DecoderConfig, EncodedInput, FrameBuffer, ImplPreference, PixelFormat, SystemConfig,
    VideoBackend, VideoCodec, VideoDecoder as KesselDecoder,
};

use super::{DecodedFrame, VideoDecoder};
use openmirror_core::video::VideoPacket;

pub fn open_hardware_h264() -> Result<Box<dyn VideoDecoder>, String> {
    let backend = kessel_video::system(SystemConfig::default())
        .map_err(|err| format!("OS codec backend unavailable: {err}"))?;
    let mut config = DecoderConfig::new(VideoCodec::H264);
    config.implementation = ImplPreference::HardwareOnly;
    config.output = PixelFormat::Rgba;
    let decoder = backend
        .decoder(config, kessel_video::no_wake())
        .map_err(|err| format!("hardware H.264 decoder unavailable: {err}"))?;
    Ok(Box::new(KesselH264Decoder {
        _backend: backend,
        decoder,
        config: Vec::new(),
    }))
}

struct KesselH264Decoder {
    // Keep the backend alive for as long as its decoder runs.
    _backend: Arc<dyn VideoBackend>,
    decoder: Box<dyn KesselDecoder>,
    config: Vec<u8>,
}

impl VideoDecoder for KesselH264Decoder {
    fn configure(&mut self, config: &VideoPacket) -> Result<(), String> {
        self.config = config.data.clone();
        KesselDecoder::reset(self.decoder.as_mut());
        Ok(())
    }

    fn decode(&mut self, frame: &VideoPacket) -> Result<Option<DecodedFrame>, String> {
        let mut data = Vec::new();
        if frame.keyframe && !self.config.is_empty() {
            data.extend_from_slice(&self.config);
        }
        data.extend_from_slice(&frame.data);
        let input = EncodedInput::new(VideoCodec::H264, data, frame.keyframe, frame.timestamp_us);
        KesselDecoder::submit(self.decoder.as_mut(), input)
            .map_err(|err| format!("hardware H.264 submit failed: {err}"))?;
        let deadline = Instant::now() + Duration::from_millis(500);
        let decoded = loop {
            match KesselDecoder::poll(self.decoder.as_mut()) {
                Some(Ok(decoded)) => break decoded,
                Some(Err(err)) => return Err(format!("hardware H.264 decode failed: {err}")),
                None if Instant::now() >= deadline => {
                    return Err("hardware H.264 decode timed out".into())
                }
                None => std::thread::sleep(Duration::from_millis(1)),
            }
        };
        let planes = match decoded.buffer {
            FrameBuffer::Planes(planes) => planes,
            _ => return Err("hardware decoder returned a non-CPU frame".into()),
        };
        if planes.format != PixelFormat::Rgba {
            return Err(format!(
                "hardware decoder returned {:?}, expected RGBA",
                planes.format
            ));
        }
        let width = decoded.width;
        let height = decoded.height;
        let rgba = planes.to_tight(width, height).data.to_vec();
        Ok(Some(DecodedFrame {
            width,
            height,
            rotation_quarter_turns: frame.rotation_quarter_turns,
            sequence: frame.sequence,
            timestamp_us: frame.timestamp_us,
            rgba,
        }))
    }

    fn reset(&mut self) {
        KesselDecoder::reset(self.decoder.as_mut());
        self.config.clear();
    }
}
