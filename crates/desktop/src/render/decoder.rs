use ffmpeg_next::codec::decoder::Video as VideoDecoder;
use ffmpeg_next::codec::Context;
use ffmpeg_next::format::Pixel;
use ffmpeg_next::frame::Video;
use ffmpeg_next::Packet;

use crate::render::frame_queue::DecodedFrame;

/// Try to find a platform-specific HW decoder, fall back to software H.264.
fn find_best_decoder() -> Result<(Context, String), String> {
    // Platform-specific HW decoder names
    let hw_candidates: &[&str] = if cfg!(target_os = "macos") {
        &["h264_videotoolbox"]
    } else if cfg!(target_os = "windows") {
        &["h264_d3d11va", "h264_dxva2", "h264_cuvid"]
    } else if cfg!(target_os = "linux") {
        &["h264_vaapi", "h264_vdpau", "h264_nvdec"]
    } else {
        &[]
    };

    for name in hw_candidates {
        if let Some(codec) = ffmpeg_next::codec::decoder::find_by_name(name) {
            let ctx = Context::new_with_codec(codec);
            // ponytail: HW decoder context needs hw_device_ctx setup which differs per platform.
            // ffmpeg_next doesn't expose set_hw_device_ctx directly — actual HW accel
            // requires platform-specific device setup (VAAPI display, VideoToolbox session, etc.).
            // For now, try the HW decoder and let it fail if device isn't available.
            return Ok((ctx, name.to_string()));
        }
    }

    let codec = ffmpeg_next::codec::decoder::find(ffmpeg_next::codec::Id::H264)
        .ok_or("H.264 decoder not found")?;
    let ctx = Context::new_with_codec(codec);
    Ok((ctx, "sw".into()))
}

pub struct FfmpegDecoder {
    decoder: VideoDecoder,
    _hw_accel: String,
}

impl FfmpegDecoder {
    pub fn new(_width: u32, _height: u32) -> Result<Self, String> {
        ffmpeg_next::init().map_err(|e| format!("ffmpeg init: {e}"))?;

        let (ctx, hw_accel) = find_best_decoder()?;
        tracing::info!("[diag] decoder hw_accel={hw_accel}");

        // ponytail: realtime decoding optimizations
        let mut decoder = ctx.decoder().video().map_err(|e| format!("decoder: {e}"))?;

        // Set thread count to 1 for lowest latency
        decoder.set_threading(ffmpeg_next::threading::Config {
            kind: ffmpeg_next::threading::Type::Frame,
            count: 1,
        });

        Ok(Self {
            decoder,
            _hw_accel: hw_accel,
        })
    }

    pub fn decode(&mut self, nal: &[u8], pts: u64) -> Result<DecodedFrame, String> {
        tracing::debug!("[diag] decoder: nal_len={} pts={}", nal.len(), pts);
        let packet = Packet::copy(nal);
        self.decoder
            .send_packet(&packet)
            .map_err(|e| format!("send_packet: {e}"))?;

        let mut frame = Video::empty();
        self.decoder
            .receive_frame(&mut frame)
            .map_err(|e| format!("receive_frame: {e}"))?;

        let width = frame.width();
        let height = frame.height();
        let is_keyframe = frame.is_key();
        let format = frame.format();

        tracing::debug!(
            "[diag] decoder: decoded {}x{} format={:?} key={}",
            width,
            height,
            format,
            is_keyframe
        );
        let nv12_frame = if format != Pixel::NV12 {
            let mut scaler = ffmpeg_next::software::scaling::Context::get(
                format,
                width,
                height,
                Pixel::NV12,
                width,
                height,
                ffmpeg_next::software::scaling::flag::Flags::BILINEAR,
            )
            .map_err(|e| format!("scaler init: {e}"))?;

            let mut dst = Video::empty();
            scaler
                .run(&frame, &mut dst)
                .map_err(|e| format!("convert: {e}"))?;
            dst
        } else {
            frame
        };

        let y_size = (width * height) as usize;
        let uv_size = (width * height / 2) as usize;
        let mut nv12_data = Vec::with_capacity(y_size + uv_size);

        let y_stride = nv12_frame.stride(0);
        let y_data = nv12_frame.data(0);
        for row in 0..height as usize {
            let src = &y_data[row * y_stride..row * y_stride + width as usize];
            nv12_data.extend_from_slice(src);
        }

        let uv_stride = nv12_frame.stride(1);
        let uv_data = nv12_frame.data(1);
        for row in 0..(height as usize / 2) {
            let src = &uv_data[row * uv_stride..row * uv_stride + width as usize];
            nv12_data.extend_from_slice(src);
        }

        Ok(DecodedFrame {
            pts,
            width,
            height,
            nv12_data,
            is_keyframe,
        })
    }
}
