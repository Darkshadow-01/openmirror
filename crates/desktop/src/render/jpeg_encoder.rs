use ffmpeg_next::format::Pixel;
use ffmpeg_next::frame::Video;

pub struct JpegEncoder {
    encoder: ffmpeg_next::encoder::video::Encoder,
    width: u32,
    height: u32,
}

impl JpegEncoder {
    pub fn new(width: u32, height: u32, quality: u32) -> Result<Self, String> {
        ffmpeg_next::init().map_err(|e| format!("ffmpeg init: {e}"))?;

        let codec =
            ffmpeg_next::codec::encoder::find_by_name("mjpeg").ok_or("MJPEG encoder not found")?;

        let ctx = ffmpeg_next::codec::Context::new_with_codec(codec);
        let mut encoder = ctx
            .encoder()
            .video()
            .map_err(|e| format!("video encoder: {e}"))?;

        encoder.set_width(width);
        encoder.set_height(height);
        encoder.set_format(Pixel::YUVJ420P);
        encoder.set_bit_rate(0);
        encoder.set_time_base(ffmpeg_next::Rational::new(1, 1));
        let q = 100 - quality.min(100);
        encoder.set_qmin((q as f64 * 0.24).max(1.0) as i32);
        encoder.set_qmax((q as f64 * 0.40).max(2.0) as i32);

        let encoder = encoder.open().map_err(|e| format!("open encoder: {e}"))?;

        Ok(Self {
            encoder,
            width,
            height,
        })
    }

    pub fn width(&self) -> u32 {
        self.width
    }
    pub fn height(&self) -> u32 {
        self.height
    }

    pub fn encode(&mut self, nv12_data: &[u8], width: u32, height: u32) -> Result<Vec<u8>, String> {
        let mut nv12_frame = Video::new(Pixel::NV12, width, height);
        nv12_frame.set_pts(Some(0));

        let y_size = (width * height) as usize;

        let y_stride = nv12_frame.stride(0) as usize;
        let y_data = nv12_frame.data_mut(0);
        for row in 0..height as usize {
            let src_start = row * width as usize;
            let dst_start = row * y_stride;
            let copy_len = width as usize;
            if src_start + copy_len <= nv12_data.len() && dst_start + copy_len <= y_data.len() {
                y_data[dst_start..dst_start + copy_len]
                    .copy_from_slice(&nv12_data[src_start..src_start + copy_len]);
            }
        }

        let uv_stride = nv12_frame.stride(1) as usize;
        let uv_data = nv12_frame.data_mut(1);
        for row in 0..height as usize / 2 {
            let src_start = y_size + row * width as usize;
            let dst_start = row * uv_stride;
            let copy_len = width as usize;
            if src_start + copy_len <= nv12_data.len() && dst_start + copy_len <= uv_data.len() {
                uv_data[dst_start..dst_start + copy_len]
                    .copy_from_slice(&nv12_data[src_start..src_start + copy_len]);
            }
        }

        let mut scaler = ffmpeg_next::software::scaling::Context::get(
            Pixel::NV12,
            width,
            height,
            Pixel::YUVJ420P,
            width,
            height,
            ffmpeg_next::software::scaling::flag::Flags::BILINEAR,
        )
        .map_err(|e| format!("scaler init: {e}"))?;

        let mut yuv_frame = Video::empty();
        scaler
            .run(&nv12_frame, &mut yuv_frame)
            .map_err(|e| format!("scale: {e}"))?;

        self.encoder
            .send_frame(&yuv_frame)
            .map_err(|e| format!("send_frame: {e}"))?;

        let mut encoded = Vec::new();
        let mut packet = ffmpeg_next::Packet::empty();
        while self.encoder.receive_packet(&mut packet).is_ok() {
            if let Some(data) = packet.data() {
                encoded.extend_from_slice(data);
            }
        }

        tracing::debug!(
            "[diag] jpeg encode: {}x{} → {} bytes",
            width,
            height,
            encoded.len()
        );
        Ok(encoded)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_encoder_creation() {
        let enc = JpegEncoder::new(1920, 1080, 80);
        assert!(enc.is_ok(), "encoder creation failed: {:?}", enc.err());
    }
}
