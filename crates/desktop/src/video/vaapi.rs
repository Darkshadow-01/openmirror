//! VA-API H.264 decode on Linux, through `kodecs-vaapi` (safe bindings, libva
//! loaded at runtime). Output is NV12 converted to RGBA for the Host.

use kodecs_vaapi::decode::{Config, Decoder};

use super::{yuv_to_rgba_pixel, DecodedFrame, VideoDecoder};
use openmirror_core::video::VideoPacket;

pub const HARDWARE_NAME: &str = "VA-API";

pub fn open_hardware_h264() -> Result<Box<dyn VideoDecoder>, String> {
    let decoder =
        Decoder::new(Config::new()).map_err(|err| format!("VA-API H.264 probe failed: {err}"))?;
    Ok(Box::new(VaapiH264Decoder {
        decoder: Some(decoder),
        nv12: Vec::new(),
    }))
}

struct VaapiH264Decoder {
    decoder: Option<Decoder>,
    nv12: Vec<u8>,
}

impl VaapiH264Decoder {
    fn reopen(&mut self) -> Result<&mut Decoder, String> {
        if self.decoder.is_none() {
            let decoder = Decoder::new(Config::new())
                .map_err(|err| format!("VA-API H.264 reopen failed: {err}"))?;
            self.decoder = Some(decoder);
        }
        Ok(self.decoder.as_mut().expect("decoder was opened"))
    }
}

impl VideoDecoder for VaapiH264Decoder {
    fn configure(&mut self, config: &VideoPacket) -> Result<(), String> {
        self.decoder = None;
        let decoder = self.reopen()?;
        // Parameter sets alone are a valid VA-API access unit.
        decoder
            .submit(&config.data, 0)
            .map_err(|err| format!("VA-API H.264 config rejected: {err}"))
    }

    fn decode(&mut self, frame: &VideoPacket) -> Result<Option<DecodedFrame>, String> {
        if self.decoder.is_none() {
            let decoder = Decoder::new(Config::new())
                .map_err(|err| format!("VA-API H.264 reopen failed: {err}"))?;
            self.decoder = Some(decoder);
        }
        let decoder = self.decoder.as_mut().expect("decoder was opened");
        let nv12 = &mut self.nv12;
        decoder
            .submit(&frame.data, frame.timestamp_us)
            .map_err(|err| format!("VA-API H.264 decode failed: {err}"))?;
        let mut latest = None;
        while let Some(decoded) = decoder
            .receive(nv12)
            .map_err(|err| format!("VA-API H.264 output failed: {err}"))?
        {
            latest = Some(decoded);
        }
        let Some(decoded) = latest else {
            return Ok(None);
        };
        let rgba = nv12_to_rgba(decoded.width, decoded.height, nv12)?;
        Ok(Some(DecodedFrame {
            width: decoded.width,
            height: decoded.height,
            rotation_quarter_turns: frame.rotation_quarter_turns,
            sequence: frame.sequence,
            timestamp_us: frame.timestamp_us,
            rgba,
        }))
    }

    fn reset(&mut self) {
        self.decoder = None;
        self.nv12.clear();
    }
}

/// BT.601 limited-range NV12 (tightly packed Y plane then interleaved UV) to RGBA8888.
fn nv12_to_rgba(width: u32, height: u32, data: &[u8]) -> Result<Vec<u8>, String> {
    if width == 0 || height == 0 || !width.is_multiple_of(2) || !height.is_multiple_of(2) {
        return Err(format!(
            "unsupported NV12 dimensions {width}x{height} (need nonzero even size)"
        ));
    }
    let (w, h) = (width as usize, height as usize);
    let expected = w * h * 3 / 2;
    if data.len() != expected {
        return Err(format!(
            "invalid NV12 frame length {} (expected {expected})",
            data.len()
        ));
    }
    let chroma_base = w * h;
    let mut rgba = vec![0u8; w * h * 4];
    for y in 0..h {
        for x in 0..w {
            let luma = data[y * w + x];
            let uv = chroma_base + (y / 2) * w + (x / 2) * 2;
            let pixel = yuv_to_rgba_pixel(luma, data[uv], data[uv + 1]);
            let out = (y * w + x) * 4;
            rgba[out..out + 4].copy_from_slice(&pixel);
        }
    }
    Ok(rgba)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nv12_to_rgba_primary_colors() {
        // 4x2: black, white, red, red per row; U/V shared by pixel pairs.
        let y = [16, 235, 81, 81, 16, 235, 81, 81];
        let uv = [128, 128, 90, 240];
        let mut data = y.to_vec();
        data.extend_from_slice(&uv);
        let rgba = nv12_to_rgba(4, 2, &data).unwrap();
        assert_eq!(&rgba[0..4], &[0, 0, 0, 255]);
        assert_eq!(&rgba[4..8], &[255, 255, 255, 255]);
        let red = &rgba[8..12];
        assert!(red[0] > 240 && red[1] < 15 && red[2] < 15 && red[3] == 255);
    }

    #[test]
    fn nv12_to_rgba_rejects_bad_dimensions_or_length() {
        assert!(nv12_to_rgba(3, 2, &[0; 9]).is_err());
        assert!(nv12_to_rgba(4, 2, &[0; 8]).is_err());
    }
}
