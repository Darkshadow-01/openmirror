use std::sync::Arc;

use ffmpeg_next::codec::decoder::Video as VideoDecoder;
use ffmpeg_next::codec::Context;
use ffmpeg_next::format::Pixel;
use ffmpeg_next::frame::Video;
use ffmpeg_next::Packet;

use crate::render::frame_queue::DecodedFrame;

/// `AVERROR(EAGAIN)` — "nothing ready right now"; never fatal.
fn is_eagain(e: &ffmpeg_next::util::error::Error) -> bool {
    matches!(
        e,
        ffmpeg_next::util::error::Error::Other { errno }
            if *errno == ffmpeg_next::util::error::EAGAIN
    )
}

/// Receive frames until `EAGAIN`, collecting every one. Non-EAGAIN errors
/// are fatal. Shared by both drain sites in `FfmpegDecoder::decode` so the
/// send-retry backlog is never discarded.
fn drain_into(decoder: &mut VideoDecoder, out: &mut Vec<Video>) -> Result<(), String> {
    loop {
        let mut frame = Video::empty();
        match decoder.receive_frame(&mut frame) {
            Ok(_) => out.push(frame),
            Err(ref e) if is_eagain(e) => return Ok(()),
            Err(e) => return Err(format!("receive_frame: {e}")),
        }
    }
}

/// Platform-specific HW decoder names. Kept as a pure function so selection is
/// testable on hosts without the named hardware.
pub(super) fn hw_candidates_for(os: &str) -> &'static [&'static str] {
    match os {
        "macos" => &["h264_videotoolbox"],
        "windows" => &["h264_d3d11va", "h264_dxva2", "h264_cuvid"],
        "linux" => &["h264_vaapi", "h264_vdpau", "h264_nvdec"],
        _ => &[],
    }
}

/// HW decode gate from `OPENMIRROR_HW_DECODE`: `off`/`0`/`false`/`no` forces
/// the software decoder; unset or anything else tries the platform HW decoder
/// first and falls back to software per candidate (and per frame).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum HwDecode {
    Auto,
    Off,
}

pub(super) fn hw_decode_mode(raw: Option<&str>) -> HwDecode {
    match raw.map(|v| v.trim().to_ascii_lowercase()).as_deref() {
        Some("off" | "0" | "false" | "no") => HwDecode::Off,
        _ => HwDecode::Auto,
    }
}

fn hw_device_type(name: &str) -> Option<ffmpeg_next::ffi::AVHWDeviceType> {
    use ffmpeg_next::ffi::AVHWDeviceType::*;
    match name {
        "h264_vaapi" => Some(AV_HWDEVICE_TYPE_VAAPI),
        "h264_vdpau" => Some(AV_HWDEVICE_TYPE_VDPAU),
        "h264_nvdec" | "h264_cuvid" => Some(AV_HWDEVICE_TYPE_CUDA),
        "h264_d3d11va" => Some(AV_HWDEVICE_TYPE_D3D11VA),
        "h264_dxva2" => Some(AV_HWDEVICE_TYPE_DXVA2),
        "h264_videotoolbox" => Some(AV_HWDEVICE_TYPE_VIDEOTOOLBOX),
        _ => None,
    }
}

/// Create the platform HW device and transfer it to the codec context, which
/// owns the `AVBufferRef` from here on (freed by `avcodec_free_context`).
#[allow(unsafe_code)]
fn attach_hw_device(ctx: &mut Context, name: &str) -> Result<(), String> {
    let device_type =
        hw_device_type(name).ok_or_else(|| format!("no HW device type for {name}"))?;
    let mut device: *mut ffmpeg_next::ffi::AVBufferRef = std::ptr::null_mut();
    let rc = unsafe {
        ffmpeg_next::ffi::av_hwdevice_ctx_create(
            &mut device,
            device_type,
            std::ptr::null(),
            std::ptr::null_mut(),
            0,
        )
    };
    if rc < 0 || device.is_null() {
        return Err(format!("av_hwdevice_ctx_create({name}) failed: {rc}"));
    }
    unsafe {
        (*ctx.as_mut_ptr()).hw_device_ctx = device;
    }
    Ok(())
}

fn make_video_decoder(name: Option<&str>) -> Result<VideoDecoder, String> {
    let (ctx, label) = match name {
        Some(name) => {
            let codec = ffmpeg_next::codec::decoder::find_by_name(name)
                .ok_or_else(|| format!("decoder {name} not found"))?;
            let mut ctx = Context::new_with_codec(codec);
            attach_hw_device(&mut ctx, name)?;
            (ctx, name.to_string())
        }
        None => {
            let codec = ffmpeg_next::codec::decoder::find(ffmpeg_next::codec::Id::H264)
                .ok_or("H.264 decoder not found")?;
            (Context::new_with_codec(codec), "sw".into())
        }
    };
    let mut decoder = ctx
        .decoder()
        .video()
        .map_err(|e| format!("decoder {label}: {e}"))?;
    decoder.set_threading(ffmpeg_next::threading::Config {
        kind: ffmpeg_next::threading::Type::Frame,
        count: 1,
        ..Default::default()
    });
    Ok(decoder)
}

fn find_best_decoder(mode: HwDecode) -> Result<(VideoDecoder, String), String> {
    // Tests pin decoder behaviour with software-only vectors. HW candidates
    // may be *listed* on hosts that can't use them (h264_vaapi with no
    // device), which would make the suite host-dependent — skip them under
    // test so the software decoder below is always the one constructed.
    #[cfg(test)]
    let hw_candidates: &[&str] = {
        let _ = mode;
        &[]
    };
    #[cfg(not(test))]
    let hw_candidates: &[&str] = match mode {
        HwDecode::Off => &[],
        HwDecode::Auto => hw_candidates_for(std::env::consts::OS),
    };

    for name in hw_candidates {
        if ffmpeg_next::codec::decoder::find_by_name(name).is_none() {
            continue;
        }
        match make_video_decoder(Some(name)) {
            Ok(decoder) => return Ok((decoder, (*name).to_string())),
            Err(e) => tracing::warn!("[diag] HW decoder {name} unavailable: {e}; trying next"),
        }
    }

    Ok((make_video_decoder(None)?, "sw".into()))
}

fn is_hw_pixel(format: Pixel) -> bool {
    // Compare through FFmpeg's C enum: ffmpeg-next gates some Pixel variants
    // on the linked FFmpeg version (e.g. VAAPI on < 5.0), so naming them
    // directly breaks builds against distro FFmpeg 4.4 (Ubuntu 22.04).
    use ffmpeg_next::ffi::AVPixelFormat;
    matches!(
        AVPixelFormat::from(format),
        AVPixelFormat::AV_PIX_FMT_VAAPI
            | AVPixelFormat::AV_PIX_FMT_VDPAU
            | AVPixelFormat::AV_PIX_FMT_CUDA
            | AVPixelFormat::AV_PIX_FMT_VIDEOTOOLBOX
            | AVPixelFormat::AV_PIX_FMT_DXVA2_VLD
            | AVPixelFormat::AV_PIX_FMT_D3D11
            | AVPixelFormat::AV_PIX_FMT_D3D11VA_VLD
    )
}

/// Copy a HW decoder frame back to system memory (NV12 or another software
/// format) before the existing NV12 packing/scaling path.
#[allow(unsafe_code)]
fn transfer_hw_frame(frame: &Video) -> Result<Video, String> {
    let mut sw = Video::empty();
    let rc =
        unsafe { ffmpeg_next::ffi::av_hwframe_transfer_data(sw.as_mut_ptr(), frame.as_ptr(), 0) };
    if rc < 0 {
        return Err(format!("av_hwframe_transfer_data failed: {rc}"));
    }
    Ok(sw)
}

/// Known-good H.264 vectors (Annex-B, openh264-encoded) shared by decoder
/// tests and the release smoke check.
const SPS: &[u8] = &[
    0x00, 0x00, 0x00, 0x01, 0x67, 0x42, 0xc0, 0x14, 0x8c, 0x68, 0x20, 0x44, 0xc0, 0x40, 0x78, 0x44,
    0x23, 0x50,
];
/// PPS + IDR frame — decodes once the SPS is known.
const PPS_IDR: &[u8] = &[
    0x00, 0x00, 0x00, 0x01, 0x68, 0xce, 0x3c, 0x80, 0x00, 0x00, 0x00, 0x01, 0x65, 0xb8, 0x00, 0x04,
    0x09, 0xe4, 0xc5, 0x00, 0x01, 0x19, 0xf9, 0x39, 0x39, 0x39, 0x39, 0x39, 0x39, 0x3a, 0xeb, 0xae,
    0xba, 0xeb, 0xae, 0xba, 0xeb, 0xae, 0xba, 0xeb, 0xae, 0xba, 0xeb, 0xae, 0xba, 0xeb, 0xae, 0xba,
    0xeb, 0xae, 0xba, 0xeb, 0xae, 0xba, 0xeb, 0xae, 0xba, 0xeb, 0xae, 0xba, 0xeb, 0xae, 0xba, 0xeb,
    0xae, 0xba, 0x92, 0xba, 0xeb, 0xae, 0xba, 0xeb, 0xc0,
];

/// Real software decode used by the release smoke binary. Hardware decode is
/// intentionally skipped there: a headless CI runner has no decoder device.
pub(super) fn decode_smoke_frame() -> Result<(u32, u32), String> {
    let mut decoder = FfmpegDecoder::new_with(HwDecode::Off)?;
    let mut packet = SPS.to_vec();
    packet.extend_from_slice(PPS_IDR);
    let frame = decoder
        .decode(&packet, 1)?
        .ok_or_else(|| "H.264 smoke frame produced no output".to_string())?;
    if (frame.width, frame.height) != (128, 128) {
        return Err(format!(
            "H.264 smoke frame decoded to {}x{}, expected 128x128",
            frame.width, frame.height
        ));
    }
    Ok((frame.width, frame.height))
}

pub struct FfmpegDecoder {
    decoder: VideoDecoder,
    hw_accel: String,
    /// Set after a HW→SW switch: the fresh software decoder cannot decode
    /// mid-GOP P-frames, so decode errors are swallowed until the next frame
    /// comes out (a keyframe).
    awaiting_keyframe: bool,
}

impl FfmpegDecoder {
    pub fn new(_width: u32, _height: u32) -> Result<Self, String> {
        Self::new_with(hw_decode_mode(
            std::env::var("OPENMIRROR_HW_DECODE").ok().as_deref(),
        ))
    }

    fn new_with(mode: HwDecode) -> Result<Self, String> {
        ffmpeg_next::init().map_err(|e| format!("ffmpeg init: {e}"))?;

        let (decoder, hw_accel) = find_best_decoder(mode)?;
        tracing::info!("[diag] decoder hw_accel={hw_accel}");

        Ok(Self {
            decoder,
            hw_accel,
            awaiting_keyframe: false,
        })
    }

    /// Decoder actually in use: `sw` or the platform HW decoder name.
    #[cfg(test)]
    fn hw_accel(&self) -> &str {
        &self.hw_accel
    }

    /// Rebuild as a software decoder after a HW frame transfer failure so a
    /// broken/unsupported HW configuration never kills the session.
    fn switch_to_software(&mut self) -> Result<(), String> {
        self.decoder = make_video_decoder(None)?;
        self.hw_accel = "sw".into();
        self.awaiting_keyframe = true;
        Ok(())
    }

    /// Decode one NAL into an NV12 frame.
    ///
    /// If a HW decoder is active and fails (unsupported profile/driver), switch
    /// to the software decoder and retry once — a HW problem must never kill
    /// the session. Falls back to `Ok(None)` when the fresh software decoder
    /// cannot decode the current packet (mid-GOP: no reference frames yet); it
    /// recovers at the next keyframe.
    ///
    /// Returns `Ok(None)` when the decoder buffers the input and has no frame
    /// ready yet (`AVERROR(EAGAIN)`) — normal when a mid-stream connect's
    /// first NAL is not independently decodable (SPS/PPS, or a P-frame with
    /// no reference). Treating that as an error killed the session before
    /// the reader task ever spawned. `send_packet` EAGAIN (undrained output)
    /// drains and reports the same `Ok(None)` instead of erroring.
    pub fn decode(&mut self, nal: &[u8], pts: u64) -> Result<Option<DecodedFrame>, String> {
        let hw_active = self.hw_accel != "sw";
        let result = match self.decode_inner(nal, pts) {
            Err(e) if hw_active => {
                tracing::warn!("[diag] HW decoder failed: {e}; switching decoder to software");
                self.switch_to_software()?;
                match self.decode_inner(nal, pts) {
                    Ok(frame) => Ok(frame),
                    Err(e) => {
                        tracing::warn!(
                            "[diag] software decode after HW fallback failed: {e}; waiting for keyframe"
                        );
                        Ok(None)
                    }
                }
            }
            Err(e) if self.awaiting_keyframe => {
                tracing::debug!("[diag] software decoder waiting for keyframe: {e}");
                Ok(None)
            }
            other => other,
        };
        if let Ok(Some(_)) = result {
            self.awaiting_keyframe = false;
        }
        result
    }

    fn decode_inner(&mut self, nal: &[u8], pts: u64) -> Result<Option<DecodedFrame>, String> {
        tracing::debug!("[diag] decoder: nal_len={} pts={}", nal.len(), pts);
        let packet = Packet::copy(nal);
        let mut frames = Vec::new();
        match self.decoder.send_packet(&packet) {
            Ok(_) => {}
            Err(ref e) if is_eagain(e) => {
                // send EAGAIN = undrained output is blocking input (reorder
                // streams hold >1 frame). Drain what's pending — those
                // frames are the newest pictures available — and retry the
                // send once; EAGAIN means the packet was NOT consumed. If
                // the decoder still refuses it, answer with the drained
                // backlog instead of killing the session.
                drain_into(&mut self.decoder, &mut frames)?;
                if let Err(e) = self.decoder.send_packet(&packet) {
                    if !is_eagain(&e) {
                        return Err(format!("send_packet: {e}"));
                    }
                    tracing::debug!("[diag] decoder: send still EAGAIN after drain");
                }
            }
            Err(e) => return Err(format!("send_packet: {e}")),
        }

        // Drain every frame available after the send: reorder (B-frame)
        // streams emit more than one per packet, and any frame left here
        // makes the NEXT send_packet return EAGAIN forever (black screen,
        // session looks "alive"). Newest wins — a mirror renders the latest
        // picture.
        drain_into(&mut self.decoder, &mut frames)?;
        let Some(frame) = frames.pop() else {
            return Ok(None);
        };

        let width = frame.width();
        let height = frame.height();
        let is_keyframe = frame.is_key();
        let format = frame.format();
        let frame = if is_hw_pixel(format) {
            match transfer_hw_frame(&frame) {
                Ok(frame) => frame,
                Err(e) => {
                    // Unsupported driver or failed hwframe transfer: never kill
                    // the session — switch to software and drop this frame; the
                    // fresh software decoder recovers at the next keyframe.
                    tracing::warn!(
                        "[diag] HW frame transfer failed: {e}; switching decoder to software"
                    );
                    self.switch_to_software()?;
                    return Ok(None);
                }
            }
        } else {
            frame
        };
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

        Ok(Some(DecodedFrame {
            pts,
            width,
            height,
            nv12_data: Arc::new(nv12_data),
            is_keyframe,
        }))
    }
}

// Not covered by default `cargo test --workspace` (module is behind `feature = "ffmpeg"`); runs under `--features ffmpeg` — CI: build.yml job `desktop-ffmpeg`.
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_hw_decode_mode_env_gate() {
        assert_eq!(hw_decode_mode(None), HwDecode::Auto);
        assert_eq!(hw_decode_mode(Some("")), HwDecode::Auto);
        assert_eq!(hw_decode_mode(Some("auto")), HwDecode::Auto);
        assert_eq!(hw_decode_mode(Some("1")), HwDecode::Auto);
        assert_eq!(hw_decode_mode(Some("on")), HwDecode::Auto);
        for off in ["off", "OFF", "0", "false", "No", " off "] {
            assert_eq!(hw_decode_mode(Some(off)), HwDecode::Off, "{off:?}");
        }
    }

    #[test]
    fn test_hw_disabled_builds_software_decoder() {
        let mut dec = FfmpegDecoder::new_with(HwDecode::Off).unwrap();
        assert_eq!(dec.hw_accel(), "sw");
        let mut packet = SPS.to_vec();
        packet.extend_from_slice(PPS_IDR);
        let frame = dec
            .decode(&packet, 1)
            .unwrap()
            .expect("software IDR must decode");
        assert_eq!((frame.width, frame.height), (128, 128));
    }

    #[test]
    fn test_switch_to_software_keeps_decoding() {
        // Whatever `new_with` picked, the runtime fallback used when a HW
        // frame transfer fails must leave a working software decoder.
        let mut dec = FfmpegDecoder::new_with(HwDecode::Auto).unwrap();
        dec.switch_to_software().unwrap();
        assert_eq!(dec.hw_accel(), "sw");
        let mut packet = SPS.to_vec();
        packet.extend_from_slice(PPS_IDR);
        assert!(dec.decode(&packet, 2).unwrap().is_some());
    }

    #[test]
    fn test_buffered_nal_returns_ok_none() {
        let mut dec = FfmpegDecoder::new(128, 128).unwrap();
        // Older libavcodec buffers a config-only NAL (Ok(None)); FFmpeg ≥ 6
        // rejects a packet with no VCL NAL as AVERROR_INVALIDDATA ("Invalid
        // data found when processing input"). Both are the same contract —
        // no frame, no crash — so accept either, but nothing else (a decoded
        // frame from an SPS, or any other error, still fails). decode()
        // stringifies the ffmpeg error, so match on that text.
        match dec.decode(SPS, 0) {
            Ok(None) => {}
            Err(ref e) if e.contains("Invalid data found") => {}
            other => panic!("SPS-only NAL must buffer or be rejected as invalid data: {other:?}"),
        }
    }

    #[test]
    fn test_idr_after_sps_returns_frame() {
        let mut dec = FfmpegDecoder::new(128, 128).unwrap();
        // Device I-frame packets carry in-band config; feed SPS+PPS+IDR as
        // one packet the way the wire format delivers keyframes.
        let mut packet = SPS.to_vec();
        packet.extend_from_slice(PPS_IDR);
        let frame = dec.decode(&packet, 1).unwrap().expect("IDR must decode");
        assert_eq!((frame.width, frame.height), (128, 128));
        assert_eq!(frame.nv12_data.len(), 128 * 128 * 3 / 2);
    }

    // drain_into must collect EVERY pending frame: anything left buffered
    // makes the next send_packet report EAGAIN forever (black screen, session
    // looks alive). Under FFmpeg's send/receive API at most 1 decoded frame +
    // 1 buffered packet can pend without a receive — fill to the EAGAIN
    // ceiling, then require drain_into to hand back the whole backlog (a
    // single-receive regression returns 1 and fails the >= 2 assertion).
    // Part 2 pins decode()'s own contract: a full AU decodes and leaves
    // nothing pending behind its back.
    #[test]
    fn test_decode_drains_all_producible_frames() {
        let mut dec = FfmpegDecoder::new(128, 128).unwrap();
        let mut au = SPS.to_vec();
        au.extend_from_slice(PPS_IDR);
        let mut sent = 0;
        for _ in 0..8 {
            if let Err(e) = dec.decoder.send_packet(&Packet::copy(&au)) {
                assert!(
                    is_eagain(&e),
                    "only EAGAIN is acceptable while filling: {e}"
                );
                break;
            }
            sent += 1;
        }
        assert!(sent >= 1, "at least one AU must queue");
        let mut frames = Vec::new();
        drain_into(&mut dec.decoder, &mut frames).unwrap();
        assert!(
            frames.len() >= 2,
            "drain_into must collect the whole backlog, got {} frame(s)",
            frames.len()
        );

        let mut dec2 = FfmpegDecoder::new(128, 128).unwrap();
        let mut packet = SPS.to_vec();
        packet.extend_from_slice(PPS_IDR);
        packet.extend_from_slice(PPS_IDR);
        let out = dec2.decode(&packet, 7).unwrap();
        assert!(out.is_some(), "at least one frame must decode");
        let mut extra = Video::empty();
        assert!(
            is_eagain(&dec2.decoder.receive_frame(&mut extra).unwrap_err()),
            "decode() left frames undrained"
        );
    }

    // Undrained output blocks further sends: avcodec_send_packet reports
    // EAGAIN while a decoded frame + buffered packet sit pending — the state
    // that used to kill sessions with a fatal "send_packet" error. decode()
    // must drain the backlog and answer with a frame; it must NEVER error
    // just because output is pending.
    #[test]
    fn test_send_eagain_returns_ok_none_not_error() {
        let mut dec = FfmpegDecoder::new(128, 128).unwrap();
        let mut au = SPS.to_vec();
        au.extend_from_slice(PPS_IDR);
        // Queue AUs without ever calling receive: fills the decoder's input
        // side until it refuses (EAGAIN) — whichever comes first.
        for _ in 0..16 {
            if let Err(e) = dec.decoder.send_packet(&Packet::copy(&au)) {
                assert!(
                    is_eagain(&e),
                    "only EAGAIN is acceptable under backlog: {e}"
                );
                break;
            }
        }
        // Feed a known-good AU, not a lone SPS: FFmpeg ≥ 6 rejects
        // config-only packets outright, which would error before the drain
        // path this test pins gets a chance to run.
        let out = dec.decode(&au, 2).expect("backlog must never be fatal");
        assert!(
            out.is_some(),
            "draining a loaded decoder must surface a frame"
        );
    }
}
