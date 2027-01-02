//! H.264 hardware/software decode behind a seam, plus reference-safe ordered video pipeline.

use std::sync::Arc;

use openmirror_core::error::ProtocolError;
use openmirror_core::video::{decode_video_packet, VideoPacket, VideoPacketType};
use rusty_h264::{Decoder, YuvFrame};

#[cfg(target_os = "macos")]
mod macos;
#[cfg(any(target_os = "windows", target_os = "macos"))]
mod os_codec;
#[cfg(target_os = "linux")]
mod vaapi;
#[cfg(target_os = "windows")]
mod windows;

#[cfg(target_os = "macos")]
use macos as platform;
#[cfg(target_os = "linux")]
use vaapi as platform;
#[cfg(target_os = "windows")]
use windows as platform;

#[derive(Clone, Debug)]
pub struct DecodedFrame {
    pub width: u32,
    pub height: u32,
    pub rotation_quarter_turns: u8,
    pub sequence: u32,
    pub timestamp_us: u64,
    pub rgba: Vec<u8>,
}

impl PartialEq for DecodedFrame {
    fn eq(&self, other: &Self) -> bool {
        self.sequence == other.sequence
            && self.width == other.width
            && self.height == other.height
            && self.rotation_quarter_turns == other.rotation_quarter_turns
            && self.timestamp_us == other.timestamp_us
    }
}

impl Eq for DecodedFrame {}

/// Decoder seam shared by platform hardware backends and the software fallback.
pub trait VideoDecoder {
    fn configure(&mut self, config: &VideoPacket) -> Result<(), String>;
    fn decode(&mut self, frame: &VideoPacket) -> Result<Option<DecodedFrame>, String>;
    fn reset(&mut self);
}

pub struct SoftwareH264Decoder {
    decoder: Decoder,
}

impl SoftwareH264Decoder {
    pub fn new() -> Self {
        Self {
            decoder: Decoder::new(),
        }
    }
}

impl Default for SoftwareH264Decoder {
    fn default() -> Self {
        Self::new()
    }
}

impl VideoDecoder for SoftwareH264Decoder {
    fn configure(&mut self, config: &VideoPacket) -> Result<(), String> {
        self.decoder = Decoder::new();
        // SPS/PPS are cached inside the decoder; a config-only AU yields no picture.
        self.decoder
            .decode(&config.data)
            .map(|_| ())
            .map_err(|err| format!("H.264 config rejected: {err}"))
    }

    fn decode(&mut self, frame: &VideoPacket) -> Result<Option<DecodedFrame>, String> {
        let decoded = self
            .decoder
            .decode(&frame.data)
            .map_err(|err| format!("H.264 decode failed: {err}"))?;
        let Some(yuv) = decoded else {
            return Ok(None);
        };
        let rgba = yuv_to_rgba(&yuv);
        let decoded = DecodedFrame {
            width: yuv.width as u32,
            height: yuv.height as u32,
            rotation_quarter_turns: frame.rotation_quarter_turns,
            sequence: frame.sequence,
            timestamp_us: frame.timestamp_us,
            rgba,
        };
        // Let rusty_h264 reuse the three YUV plane allocations for the next picture.
        self.decoder.recycle_frame(yuv);
        Ok(Some(decoded))
    }

    fn reset(&mut self) {
        self.decoder = Decoder::new();
    }
}

fn clamp_u8(value: i32) -> u8 {
    value.clamp(0, 255) as u8
}

/// BT.601 limited-range YUV sample to RGBA8888.
fn yuv_to_rgba_pixel(luma: u8, u: u8, v: u8) -> [u8; 4] {
    let c = (i32::from(luma) - 16).max(0);
    let u = i32::from(u) - 128;
    let v = i32::from(v) - 128;
    let r = (298 * c + 409 * v + 128) >> 8;
    let g = (298 * c - 100 * u - 208 * v + 128) >> 8;
    let b = (298 * c + 516 * u + 128) >> 8;
    [clamp_u8(r), clamp_u8(g), clamp_u8(b), 255]
}

const fn luma_terms() -> [i32; 256] {
    let mut table = [0i32; 256];
    let mut i = 0;
    while i < 256 {
        let luma = i as i32 - 16;
        let c = if luma > 0 { luma } else { 0 };
        table[i] = 298 * c + 128;
        i += 1;
    }
    table
}

const fn chroma_terms(scale: i32) -> [i32; 256] {
    let mut table = [0i32; 256];
    let mut i = 0;
    while i < 256 {
        table[i] = scale * (i as i32 - 128);
        i += 1;
    }
    table
}

static LUMA_TERMS: [i32; 256] = luma_terms();
static R_CHROMA: [i32; 256] = chroma_terms(409);
static G_U_CHROMA: [i32; 256] = chroma_terms(-100);
static G_V_CHROMA: [i32; 256] = chroma_terms(-208);
static B_CHROMA: [i32; 256] = chroma_terms(516);

#[inline(always)]
pub(super) fn chroma_offsets(u: u8, v: u8) -> (i32, i32, i32) {
    (
        R_CHROMA[v as usize],
        G_U_CHROMA[u as usize] + G_V_CHROMA[v as usize],
        B_CHROMA[u as usize],
    )
}

#[inline(always)]
pub(super) fn write_rgb_pair(pair: &mut [u8; 8], luma: [u8; 2], chroma: (i32, i32, i32)) {
    for (pixel, luma) in pair.as_chunks_mut::<4>().0.iter_mut().zip(luma) {
        let base = LUMA_TERMS[luma as usize];
        *pixel = [
            clamp_u8((base + chroma.0) >> 8),
            clamp_u8((base + chroma.1) >> 8),
            clamp_u8((base + chroma.2) >> 8),
            255,
        ];
    }
}

/// BT.601 limited-range YUV 4:2:0 to RGBA8888.
fn yuv_to_rgba(frame: &YuvFrame) -> Vec<u8> {
    let width = frame.width;
    let height = frame.height;
    if width == 0 || height == 0 {
        return Vec::new();
    }
    let chroma_width = width / 2;
    if !width.is_multiple_of(2) || !height.is_multiple_of(2) {
        let chroma_height = height / 2;
        let mut rgba = vec![0u8; width * height * 4];
        for y in 0..height {
            for x in 0..width {
                // Clamp odd trailing rows/columns to the last chroma sample, and
                // fall back to neutral chroma when a sub-2px frame has no chroma plane.
                let (u, v) = if chroma_width == 0 || chroma_height == 0 {
                    (128, 128)
                } else {
                    let chroma_index = (y / 2).min(chroma_height - 1) * chroma_width
                        + (x / 2).min(chroma_width - 1);
                    (
                        frame.u.get(chroma_index).copied().unwrap_or(128),
                        frame.v.get(chroma_index).copied().unwrap_or(128),
                    )
                };
                let pixel = yuv_to_rgba_pixel(frame.y[y * width + x], u, v);
                let out = (y * width + x) * 4;
                rgba[out..out + 4].copy_from_slice(&pixel);
            }
        }
        return rgba;
    }

    // Share each chroma sample across its 2x2 luma block and write whole RGBA pixels.
    let mut rgba = vec![0u8; width * height * 4];
    let row_bytes = width * 4;
    let mut rows = rgba.chunks_exact_mut(row_bytes);
    for chroma_y in 0..height / 2 {
        let top = rows.next().expect("top row exists");
        let bottom = rows.next().expect("bottom row exists");
        let luma_top = &frame.y[chroma_y * 2 * width..][..width];
        let luma_bottom = &frame.y[(chroma_y * 2 + 1) * width..][..width];
        let u_row = &frame.u[chroma_y * chroma_width..][..chroma_width];
        let v_row = &frame.v[chroma_y * chroma_width..][..chroma_width];
        for (((top_pair, bottom_pair), (top_luma, bottom_luma)), (&u, &v)) in top
            .as_chunks_mut::<8>()
            .0
            .iter_mut()
            .zip(bottom.as_chunks_mut::<8>().0.iter_mut())
            .zip(
                luma_top
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .zip(luma_bottom.as_chunks::<2>().0),
            )
            .zip(u_row.iter().zip(v_row))
        {
            let chroma = chroma_offsets(u, v);
            write_rgb_pair(top_pair, *top_luma, chroma);
            write_rgb_pair(bottom_pair, *bottom_luma, chroma);
        }
    }
    rgba
}

/// Software H.264 fallback wrapped around an optional hardware backend.
/// Hardware is tried first and permanently replaced by the software decoder on
/// init, configure, or decode failure.
pub struct FallbackH264Decoder {
    hardware_name: &'static str,
    hardware: Option<Box<dyn VideoDecoder>>,
    hardware_active: bool,
    software: SoftwareH264Decoder,
    config: Option<VideoPacket>,
    log: Box<dyn FnMut(&str)>,
}

impl FallbackH264Decoder {
    pub fn new(
        hardware_name: &'static str,
        hardware: Result<Box<dyn VideoDecoder>, String>,
        mut log: impl FnMut(&str) + 'static,
    ) -> Self {
        let (hardware, hardware_active) = match hardware {
            Ok(decoder) => {
                log(&format!(
                    "video decoder: {hardware_name} hardware H.264 selected"
                ));
                (Some(decoder), true)
            }
            Err(err) => {
                log(&format!(
                    "video decoder: software (rusty_h264); {hardware_name} hardware unavailable: {err}"
                ));
                (None, false)
            }
        };
        Self {
            hardware_name,
            hardware,
            hardware_active,
            software: SoftwareH264Decoder::new(),
            config: None,
            log: Box::new(log),
        }
    }

    fn fallback_to_software(&mut self, reason: String) {
        self.hardware_active = false;
        self.hardware = None;
        (self.log)(&format!(
            "video decoder: {} hardware failed ({reason}); falling back to software (rusty_h264)",
            self.hardware_name
        ));
    }
}

impl VideoDecoder for FallbackH264Decoder {
    fn configure(&mut self, config: &VideoPacket) -> Result<(), String> {
        self.config = Some(config.clone());
        if self.hardware_active {
            let result = match self.hardware.as_mut() {
                Some(hardware) => hardware.configure(config),
                None => Err("hardware decoder missing".into()),
            };
            match result {
                Ok(()) => return Ok(()),
                Err(err) => self.fallback_to_software(err),
            }
        }
        self.software.configure(config)
    }

    fn decode(&mut self, frame: &VideoPacket) -> Result<Option<DecodedFrame>, String> {
        if self.hardware_active {
            let result = match self.hardware.as_mut() {
                Some(hardware) => hardware.decode(frame),
                None => Err("hardware decoder missing".into()),
            };
            match result {
                Ok(decoded) => return Ok(decoded),
                Err(err) => {
                    self.fallback_to_software(err);
                    if let Some(config) = self.config.clone() {
                        let _ = self.software.configure(&config);
                    }
                }
            }
        }
        self.software.decode(frame)
    }

    fn reset(&mut self) {
        if let Some(hardware) = self.hardware.as_mut() {
            hardware.reset();
        }
        self.software.reset();
        self.config = None;
    }
}

/// Select the platform hardware H.264 decoder when it probes/initializes,
/// wrapping it in automatic software fallback.
pub fn select_h264_decoder(log: impl FnMut(&str) + 'static) -> FallbackH264Decoder {
    let hardware = platform::open_hardware_h264();
    FallbackH264Decoder::new(platform::HARDWARE_NAME, hardware, log)
}

#[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "macos")))]
mod platform {
    pub const HARDWARE_NAME: &str = "platform";
    pub fn open_hardware_h264() -> Result<Box<dyn super::VideoDecoder>, String> {
        Err("no hardware H.264 backend for this platform".into())
    }
}

/// Fits a decoded frame inside an area without stretching (letterbox or pillarbox).
pub fn aspect_fit_size(frame: (u32, u32), area: (f32, f32)) -> (f32, f32) {
    let (fw, fh) = (frame.0.max(1) as f32, frame.1.max(1) as f32);
    let (aw, ah) = (area.0.max(1.0), area.1.max(1.0));
    if fw / fh > aw / ah {
        (aw, aw * fh / fw)
    } else {
        (ah * fw / fh, ah)
    }
}

/// Centered aspect-fit rectangle `(left, top, width, height)` inside `area`.
pub fn aspect_fit_rect(frame: (u32, u32), area: (f32, f32)) -> (f32, f32, f32, f32) {
    let (w, h) = aspect_fit_size(frame, area);
    let aw = area.0.max(1.0);
    let ah = area.1.max(1.0);
    ((aw - w) / 2.0, (ah - h) / 2.0, w, h)
}

/// Pre-session startup window size before the phone frame geometry is known.
pub const DEFAULT_WINDOW_SIZE: (f32, f32) = (400.0, 720.0);
/// Sensible minimum window inner size in logical points.
pub const MIN_WINDOW_SIZE: (f32, f32) = (320.0, 560.0);
/// Central panel margins (20px each side) and Host shell header height.
pub const LAYOUT_CHROME_X: f32 = 40.0;
pub const LAYOUT_CHROME_Y: f32 = 74.0;

/// Phone physical pixel dimensions mapped 1:1 to desktop logical points through
/// the OS scale factor (`pixels_per_point`).
pub fn native_phone_size(frame: (u32, u32), pixels_per_point: f32) -> (f32, f32) {
    let scale = if pixels_per_point.is_finite() && pixels_per_point > 0.0 {
        pixels_per_point
    } else {
        1.0
    };
    (frame.0.max(1) as f32 / scale, frame.1.max(1) as f32 / scale)
}

/// Window inner size that renders the phone at its native pixel size (1:1).
pub fn native_window_size(frame: (u32, u32), pixels_per_point: f32) -> (f32, f32) {
    let (screen_w, screen_h) = native_phone_size(frame, pixels_per_point);
    (screen_w + LAYOUT_CHROME_X, screen_h + LAYOUT_CHROME_Y)
}

/// Maximum window inner size: phone native 1:1, never upscaling past native.
pub fn max_window_size(frame: (u32, u32), pixels_per_point: f32) -> (f32, f32) {
    native_window_size(frame, pixels_per_point)
}

/// Sensible minimum window inner size, capped by the native maximum for tiny frames.
pub fn min_window_size(frame: (u32, u32), pixels_per_point: f32) -> (f32, f32) {
    let (max_w, max_h) = max_window_size(frame, pixels_per_point);
    (MIN_WINDOW_SIZE.0.min(max_w), MIN_WINDOW_SIZE.1.min(max_h))
}

/// Default window inner size for the current frame geometry: native 1:1 when it fits
/// `available_work_area` (logical points), otherwise scaled down uniformly preserving
/// the phone aspect ratio.
pub fn desired_window_size(
    frame: (u32, u32),
    pixels_per_point: f32,
    available_work_area: Option<(f32, f32)>,
) -> (f32, f32) {
    let (native_w, native_h) = native_phone_size(frame, pixels_per_point);
    let scale = match available_work_area {
        Some((area_w, area_h)) if area_w > 0.0 && area_h > 0.0 => {
            let max_screen_w = (area_w - LAYOUT_CHROME_X).max(1.0);
            let max_screen_h = (area_h - LAYOUT_CHROME_Y).max(1.0);
            (max_screen_w / native_w)
                .min(max_screen_h / native_h)
                .min(1.0)
        }
        _ => 1.0,
    };
    (
        native_w * scale + LAYOUT_CHROME_X,
        native_h * scale + LAYOUT_CHROME_Y,
    )
}

/// Aspect-fit phone rect `(left, top, width, height)` centered in `area`, capped at
/// the phone's native logical size so the image is never upscaled past native.
pub fn rendered_phone_rect(
    frame: (u32, u32),
    pixels_per_point: f32,
    area: (f32, f32),
) -> (f32, f32, f32, f32) {
    let (native_w, native_h) = native_phone_size(frame, pixels_per_point);
    let (w, h) = aspect_fit_size(frame, (area.0.min(native_w), area.1.min(native_h)));
    let (area_w, area_h) = (area.0.max(1.0), area.1.max(1.0));
    ((area_w - w) / 2.0, (area_h - h) / 2.0, w, h)
}

/// Center of a bottom-anchored Floating Capsule inside the rendered phone rect.
pub fn capsule_center(rendered: (f32, f32, f32, f32), bottom_inset: f32) -> (f32, f32) {
    (
        rendered.0 + rendered.2 / 2.0,
        rendered.1 + rendered.3 - bottom_inset,
    )
}

/// Idle delay before the Floating Capsule hides at rest.
pub const CAPSULE_IDLE_HIDE_MS: u64 = 1_600;
pub const CAPSULE_SIZE: (f32, f32) = (300.0, 48.0);
pub const CAPSULE_BOTTOM_MARGIN: f32 = 10.0;
pub const CAPSULE_SIDE_MARGIN: f32 = 10.0;
pub const CAPSULE_AVOID_GAP: f32 = 8.0;
pub const OVERFLOW_SIZE: (f32, f32) = (320.0, 44.0);

/// Hover/focus reveal state for the Floating Capsule. Hidden at rest, revealed by
/// pointer/keyboard activity, held while hovered or while overflow is open.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CapsuleReveal {
    visible: bool,
    last_activity_ms: u64,
}

impl CapsuleReveal {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_visible(&self) -> bool {
        self.visible
    }

    pub fn reset(&mut self) {
        *self = Self::default();
    }

    pub fn poke(&mut self, now_ms: u64) {
        self.visible = true;
        self.last_activity_ms = now_ms;
    }

    pub fn update(&mut self, now_ms: u64, activity: bool, keep_visible: bool) -> bool {
        if activity || keep_visible {
            self.poke(now_ms);
        } else if self.visible
            && now_ms.saturating_sub(self.last_activity_ms) >= CAPSULE_IDLE_HIDE_MS
        {
            self.visible = false;
        }
        self.visible
    }

    pub fn ms_until_hide(&self, now_ms: u64) -> u64 {
        if self.visible {
            CAPSULE_IDLE_HIDE_MS.saturating_sub(now_ms.saturating_sub(self.last_activity_ms))
        } else {
            0
        }
    }
}

fn rects_intersect(a: (f32, f32, f32, f32), b: (f32, f32, f32, f32)) -> bool {
    a.0 < b.0 + b.2 && a.0 + a.2 > b.0 && a.1 < b.1 + b.3 && a.1 + a.3 > b.1
}

/// Floating Capsule rect `(x, y, w, h)` anchored bottom-center inside the rendered
/// phone rect. Shrinks to narrow phone rects and moves clear of `avoid` (Mirror
/// Notification banners). Returns `None` when no full-size placement clears `avoid`.
pub fn capsule_rect(
    rendered: (f32, f32, f32, f32),
    desired_size: (f32, f32),
    bottom_margin: f32,
    avoid: Option<(f32, f32, f32, f32)>,
) -> Option<(f32, f32, f32, f32)> {
    let max_w = (rendered.2 - CAPSULE_SIDE_MARGIN * 2.0).max(1.0);
    let max_h = (rendered.3 - bottom_margin * 2.0).max(1.0);
    let w = desired_size.0.min(max_w).max(1.0);
    let h = desired_size.1.min(max_h).max(1.0);
    let x = rendered.0 + (rendered.2 - w) / 2.0;
    let top_limit = rendered.1 + bottom_margin;
    let bottom_limit = rendered.1 + rendered.3 - bottom_margin;
    let preferred_y = (rendered.1 + rendered.3 - bottom_margin - h).max(top_limit);
    let best = (x, preferred_y, w, h);
    let Some(avoid_rect) = avoid else {
        return Some(best);
    };
    if !rects_intersect(best, avoid_rect) {
        return Some(best);
    }
    let above = avoid_rect.1 - CAPSULE_AVOID_GAP - h;
    let below = avoid_rect.1 + avoid_rect.3 + CAPSULE_AVOID_GAP;
    let left = avoid_rect.0 - CAPSULE_AVOID_GAP - w;
    let right = avoid_rect.0 + avoid_rect.2 + CAPSULE_AVOID_GAP;
    let fits = |y: f32| y >= top_limit && y + h <= bottom_limit;
    let fits_x = |x: f32| {
        x >= rendered.0 + CAPSULE_SIDE_MARGIN
            && x + w <= rendered.0 + rendered.2 - CAPSULE_SIDE_MARGIN
    };
    let candidate = match (fits(above), fits(below)) {
        (true, true) => Some(
            if (above - preferred_y).abs() <= (below - preferred_y).abs() {
                (x, above)
            } else {
                (x, below)
            },
        ),
        (true, false) => Some((x, above)),
        (false, true) => Some((x, below)),
        (false, false)
            if fits_x(left) && !rects_intersect((left, preferred_y, w, h), avoid_rect) =>
        {
            Some((left, preferred_y))
        }
        (false, false)
            if fits_x(right) && !rects_intersect((right, preferred_y, w, h), avoid_rect) =>
        {
            Some((right, preferred_y))
        }
        _ => None,
    };
    candidate.map(|(cx, cy)| (cx, cy, w, h))
}

/// Overflow panel rect `(x, y, w, h)` centered above the Floating Capsule when it
/// fits inside `bounds`, otherwise below, clamped horizontally into `bounds`.
pub fn overflow_rect(
    capsule: (f32, f32, f32, f32),
    desired_size: (f32, f32),
    bounds: (f32, f32, f32, f32),
    gap: f32,
) -> (f32, f32, f32, f32) {
    let w = desired_size
        .0
        .min((bounds.2 - CAPSULE_SIDE_MARGIN * 2.0).max(1.0))
        .max(1.0);
    let h = desired_size
        .1
        .min((bounds.3 - CAPSULE_SIDE_MARGIN * 2.0).max(1.0))
        .max(1.0);
    let min_x = bounds.0 + CAPSULE_SIDE_MARGIN;
    let max_x = (bounds.0 + bounds.2 - CAPSULE_SIDE_MARGIN - w).max(min_x);
    let x = (capsule.0 + (capsule.2 - w) / 2.0).clamp(min_x, max_x);
    let above = capsule.1 - gap - h;
    let below = capsule.1 + capsule.3 + gap;
    let min_y = bounds.1 + CAPSULE_SIDE_MARGIN;
    let max_y = (bounds.1 + bounds.3 - CAPSULE_SIDE_MARGIN - h).max(min_y);
    let y = if above >= min_y {
        above.min(max_y)
    } else if below <= bounds.1 + bounds.3 - CAPSULE_SIDE_MARGIN {
        below
    } else {
        min_y
    };
    (x, y, w, h)
}

/// Bounded video path: each packet decodes in arrival order, retaining one decoded frame.
/// No unbounded queue exists; loss, config, or geometry changes gate decoding until a fresh keyframe.
pub struct VideoPipeline {
    decoder: Box<dyn VideoDecoder>,
    config: Option<VideoPacket>,
    current: Option<Arc<DecodedFrame>>,
    geometry: Option<(u16, u16, u8)>,
    last_sequence: Option<u32>,
    awaiting_keyframe: bool,
    stale_dropped: u64,
    decode_errors: u64,
    keyframe_requests: u64,
}

impl VideoPipeline {
    pub fn new(decoder: Box<dyn VideoDecoder>) -> Self {
        Self {
            decoder,
            config: None,
            current: None,
            geometry: None,
            last_sequence: None,
            awaiting_keyframe: true,
            stale_dropped: 0,
            decode_errors: 0,
            keyframe_requests: 0,
        }
    }

    pub fn offer_bytes(&mut self, payload: &[u8]) -> Result<(), ProtocolError> {
        match decode_video_packet(payload) {
            Ok(packet) => {
                self.offer(packet);
                Ok(())
            }
            Err(err) => {
                self.decode_errors += 1;
                self.lose_stream();
                Err(err)
            }
        }
    }

    pub fn offer(&mut self, packet: VideoPacket) {
        let geometry = (packet.width, packet.height, packet.rotation_quarter_turns);
        match packet.packet_type {
            VideoPacketType::Config => {
                let reconfigure = self.geometry.is_some();
                // Never show the previous frame after a reconfiguration.
                self.current = None;
                self.geometry = Some(geometry);
                self.last_sequence = None;
                self.awaiting_keyframe = true;
                if reconfigure {
                    self.keyframe_requests += 1;
                }
                self.config = Some(packet.clone());
                if self.decoder.configure(&packet).is_err() {
                    self.decode_errors += 1;
                }
            }
            VideoPacketType::Frame => {
                if self.geometry != Some(geometry) {
                    if self.geometry.is_some() {
                        // Never show the last frame at the old aspect after a rotation/resize.
                        self.current = None;
                        self.keyframe_requests += 1;
                    }
                    self.geometry = Some(geometry);
                    self.awaiting_keyframe = true;
                    self.last_sequence = None;
                    self.reset_decoder_with_config();
                }
                if let Some(last) = self.last_sequence {
                    let expected = last.wrapping_add(1);
                    if packet.sequence != expected {
                        let missing = if packet.sequence >= expected {
                            u64::from(packet.sequence - expected)
                        } else {
                            1
                        };
                        self.stale_dropped = self.stale_dropped.saturating_add(missing);
                        self.lose_stream();
                    }
                }
                self.last_sequence = Some(packet.sequence);
                if self.awaiting_keyframe && !packet.keyframe {
                    self.stale_dropped += 1;
                    return;
                }
                self.decode_frame(packet);
            }
        }
    }

    fn reset_decoder_with_config(&mut self) {
        self.decoder.reset();
        if let Some(config) = self.config.clone() {
            if self.decoder.configure(&config).is_err() {
                self.decode_errors += 1;
            }
        }
    }

    fn lose_stream(&mut self) {
        self.current = None;
        self.awaiting_keyframe = true;
        self.last_sequence = None;
        self.keyframe_requests += 1;
        self.reset_decoder_with_config();
    }

    fn decode_frame(&mut self, packet: VideoPacket) {
        let was_keyframe = packet.keyframe;
        match self.decoder.decode(&packet) {
            Ok(Some(frame)) => {
                if was_keyframe {
                    self.awaiting_keyframe = false;
                }
                if self.awaiting_keyframe {
                    self.stale_dropped += 1;
                } else {
                    self.current = Some(Arc::new(frame));
                }
            }
            Ok(None) => {
                if was_keyframe {
                    self.awaiting_keyframe = true;
                    self.keyframe_requests += 1;
                }
            }
            Err(_) => {
                self.decode_errors += 1;
                if was_keyframe {
                    // Keep the last good frame on screen while re-arming the keyframe gate.
                    self.awaiting_keyframe = true;
                    self.keyframe_requests += 1;
                    self.reset_decoder_with_config();
                } else {
                    self.lose_stream();
                }
            }
        }
    }

    pub fn current(&self) -> Option<Arc<DecodedFrame>> {
        self.current.clone()
    }

    pub fn decode_errors(&self) -> u64 {
        self.decode_errors
    }

    pub fn stale_dropped(&self) -> u64 {
        self.stale_dropped
    }

    pub fn keyframe_requests(&self) -> u64 {
        self.keyframe_requests
    }

    pub fn clear(&mut self) {
        self.config = None;
        self.current = None;
        self.geometry = None;
        self.last_sequence = None;
        self.awaiting_keyframe = true;
        self.stale_dropped = 0;
        self.decode_errors = 0;
        self.keyframe_requests = 0;
        self.decoder.reset();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use openmirror_core::video::encode_video_packet;
    use rusty_h264::{Encoder, EncoderConfig};

    fn packet(
        packet_type: VideoPacketType,
        keyframe: bool,
        sequence: u32,
        data: Vec<u8>,
    ) -> VideoPacket {
        VideoPacket {
            packet_type,
            keyframe,
            rotation_quarter_turns: 0,
            width: 64,
            height: 64,
            sequence,
            timestamp_us: sequence as u64 * 16_666,
            data,
        }
    }

    struct FakeHardware {
        fail_configure: bool,
        fail_decode: bool,
    }

    impl FakeHardware {
        fn new() -> Self {
            Self {
                fail_configure: false,
                fail_decode: false,
            }
        }
    }

    impl VideoDecoder for FakeHardware {
        fn configure(&mut self, _config: &VideoPacket) -> Result<(), String> {
            if self.fail_configure {
                Err("fake hardware configure failed".into())
            } else {
                Ok(())
            }
        }

        fn decode(&mut self, frame: &VideoPacket) -> Result<Option<DecodedFrame>, String> {
            if self.fail_decode {
                return Err("fake hardware decode failed".into());
            }
            Ok(Some(DecodedFrame {
                width: frame.width as u32,
                height: frame.height as u32,
                rotation_quarter_turns: frame.rotation_quarter_turns,
                sequence: frame.sequence,
                timestamp_us: frame.timestamp_us,
                rgba: vec![7; frame.width as usize * frame.height as usize * 4],
            }))
        }

        fn reset(&mut self) {}
    }

    fn log_sink() -> (
        Arc<std::sync::Mutex<Vec<String>>>,
        impl FnMut(&str) + 'static,
    ) {
        let logs = Arc::new(std::sync::Mutex::new(Vec::new()));
        let sink = logs.clone();
        (logs, move |message: &str| {
            sink.lock().unwrap().push(message.to_string())
        })
    }

    fn tiny_h264_packets() -> (VideoPacket, VideoPacket) {
        let width = 64u16;
        let height = 64u16;
        let mut config = EncoderConfig::new(width.into(), height.into());
        config.lookahead = 0;
        config.scenecut = 0;
        let mut encoder = Encoder::new(config).unwrap();
        let mut bitstream = encoder.encode(&YuvFrame::black(width.into(), height.into()));
        bitstream.extend_from_slice(&encoder.flush());
        let mut config_bytes = Vec::new();
        let mut frame_bytes = Vec::new();
        for nal in split_nals(&bitstream) {
            match nal[4] & 0x1f {
                7 | 8 => config_bytes.extend_from_slice(&nal),
                5 | 1 => frame_bytes.extend_from_slice(&nal),
                _ => {}
            }
        }
        assert!(!config_bytes.is_empty());
        assert!(!frame_bytes.is_empty());
        (
            packet(VideoPacketType::Config, false, 0, config_bytes),
            packet(VideoPacketType::Frame, true, 1, frame_bytes),
        )
    }

    fn assert_software_black(decoded: &DecodedFrame) {
        assert_eq!(&decoded.rgba[0..4], &[0, 0, 0, 255]);
        assert_eq!(decoded.rgba.len(), 64 * 64 * 4);
    }

    struct FakeDecoder {
        calls: Vec<u32>,
        fail_on: Option<u32>,
        configured: bool,
    }

    impl FakeDecoder {
        fn new() -> Self {
            Self {
                calls: Vec::new(),
                fail_on: None,
                configured: false,
            }
        }
    }

    impl VideoDecoder for FakeDecoder {
        fn configure(&mut self, _config: &VideoPacket) -> Result<(), String> {
            self.configured = true;
            Ok(())
        }

        fn decode(&mut self, frame: &VideoPacket) -> Result<Option<DecodedFrame>, String> {
            self.calls.push(frame.sequence);
            if self.fail_on == Some(frame.sequence) || !self.configured {
                return Err("decode failed".into());
            }
            Ok(Some(DecodedFrame {
                width: frame.width as u32,
                height: frame.height as u32,
                rotation_quarter_turns: frame.rotation_quarter_turns,
                sequence: frame.sequence,
                timestamp_us: frame.timestamp_us,
                rgba: vec![0; frame.width as usize * frame.height as usize * 4],
            }))
        }

        fn reset(&mut self) {
            self.configured = false;
        }
    }

    fn split_nals(stream: &[u8]) -> Vec<Vec<u8>> {
        let mut starts = Vec::new();
        let mut i = 0;
        while i + 3 <= stream.len() {
            if stream[i] == 0 && stream[i + 1] == 0 && stream[i + 2] == 1 {
                let start = if i > 0 && stream[i - 1] == 0 {
                    i - 1
                } else {
                    i
                };
                starts.push((start, i + 3));
                i += 3;
            } else {
                i += 1;
            }
        }
        let mut out = Vec::new();
        for (idx, &(start, body)) in starts.iter().enumerate() {
            let end = starts.get(idx + 1).map_or(stream.len(), |next| next.0);
            if body < end {
                let mut nal = vec![0, 0, 0, 1];
                nal.extend_from_slice(&stream[body..end]);
                let _ = start;
                out.push(nal);
            }
        }
        out
    }

    #[test]
    fn aspect_fit_letterboxes_and_pillarboxes() {
        assert_eq!(aspect_fit_size((1280, 720), (400.0, 700.0)), (400.0, 225.0));
        assert_eq!(
            aspect_fit_size((720, 1280), (400.0, 700.0)),
            (393.75, 700.0)
        );
        assert_eq!(aspect_fit_size((100, 100), (400.0, 700.0)), (400.0, 400.0));
    }

    #[test]
    fn native_phone_size_maps_phone_pixels_one_to_one_through_scale_factor() {
        assert_eq!(native_phone_size((1080, 2400), 2.0), (540.0, 1200.0));
        assert_eq!(
            max_window_size((1080, 2400), 2.0),
            (540.0 + LAYOUT_CHROME_X, 1200.0 + LAYOUT_CHROME_Y)
        );
        assert_eq!(native_phone_size((720, 1280), 1.0), (720.0, 1280.0));
    }

    #[test]
    fn desired_window_size_opens_at_native_one_to_one_when_it_fits() {
        // 1080x2400 phone at 2x desktop scale is 540x1200 logical points of screen.
        let available = Some((1600.0, 1800.0));
        assert_eq!(
            desired_window_size((1080, 2400), 2.0, available),
            (540.0 + LAYOUT_CHROME_X, 1200.0 + LAYOUT_CHROME_Y)
        );
    }

    #[test]
    fn desired_window_size_scales_down_uniformly_to_fit_available_work_area() {
        let frame = (1080u32, 2400u32);
        // Work area too short: height is the limiting dimension.
        let (w, h) = desired_window_size(frame, 2.0, Some((1600.0, 540.0)));
        assert!((h - 540.0).abs() < 0.001);
        assert!(w <= 1600.0);
        let screen = (w - LAYOUT_CHROME_X, h - LAYOUT_CHROME_Y);
        assert!((screen.0 / screen.1 - 1080.0 / 2400.0).abs() < 0.0001);

        // Work area too narrow: width is the limiting dimension.
        let (w, h) = desired_window_size(frame, 2.0, Some((300.0, 2000.0)));
        assert!((w - 300.0).abs() < 0.001);
        assert!(h <= 2000.0);
        let screen = (w - LAYOUT_CHROME_X, h - LAYOUT_CHROME_Y);
        assert!((screen.0 / screen.1 - 1080.0 / 2400.0).abs() < 0.0001);

        // No monitor information falls back to native 1:1.
        assert_eq!(
            desired_window_size(frame, 2.0, None),
            max_window_size(frame, 2.0)
        );
    }

    #[test]
    fn desired_window_size_re_fits_after_rotation() {
        let available = Some((1600.0, 1800.0));
        assert_eq!(
            desired_window_size((1080, 2400), 2.0, available),
            (540.0 + LAYOUT_CHROME_X, 1200.0 + LAYOUT_CHROME_Y)
        );
        assert_eq!(
            desired_window_size((2400, 1080), 2.0, available),
            (1200.0 + LAYOUT_CHROME_X, 540.0 + LAYOUT_CHROME_Y)
        );
        assert_eq!(
            max_window_size((2400, 1080), 2.0),
            (1200.0 + LAYOUT_CHROME_X, 540.0 + LAYOUT_CHROME_Y)
        );
    }

    #[test]
    fn window_bounds_enforce_sensible_minimum_and_native_one_to_one_maximum() {
        let frame = (720u32, 1280u32);
        let max = max_window_size(frame, 1.0);
        assert_eq!(max, (720.0 + LAYOUT_CHROME_X, 1280.0 + LAYOUT_CHROME_Y));
        assert_eq!(min_window_size(frame, 1.0), MIN_WINDOW_SIZE);
        assert!(min_window_size(frame, 1.0).0 <= max.0);
        assert!(min_window_size(frame, 1.0).1 <= max.1);

        // A tiny frame cannot produce a minimum larger than its native maximum.
        let tiny_max = max_window_size((100, 100), 1.0);
        assert_eq!(min_window_size((100, 100), 1.0), tiny_max);
    }

    #[test]
    fn rendered_phone_rect_aspect_fits_and_never_upscales_past_native() {
        let frame = (1080u32, 2400u32);
        // Exact native area fills edge to edge with no bars.
        let (left, top, w, h) = rendered_phone_rect(frame, 2.0, (540.0, 1200.0));
        assert!((left).abs() < 0.001 && (top).abs() < 0.001);
        assert!((w - 540.0).abs() < 0.001 && (h - 1200.0).abs() < 0.001);

        // A larger window keeps the phone at native 1:1, centered in the bars.
        let (left, top, w, h) = rendered_phone_rect(frame, 2.0, (800.0, 1600.0));
        assert!((left - 130.0).abs() < 0.001);
        assert!((top - 200.0).abs() < 0.001);
        assert!((w - 540.0).abs() < 0.001 && (h - 1200.0).abs() < 0.001);

        // A smaller window letterboxes/pillarboxes without stretching or cropping.
        let (left, top, w, h) = rendered_phone_rect((1280, 720), 1.0, (400.0, 700.0));
        assert!(left.abs() < 0.001);
        assert!((top - 237.5).abs() < 0.001);
        assert!((w - 400.0).abs() < 0.001 && (h - 225.0).abs() < 0.001);
        let (left, top, w, h) = rendered_phone_rect((720, 1280), 1.0, (400.0, 700.0));
        assert!((left - 3.125).abs() < 0.001);
        assert!(top.abs() < 0.001);
        assert!((w - 393.75).abs() < 0.001 && (h - 700.0).abs() < 0.001);
    }

    #[test]
    fn floating_capsule_anchor_follows_rendered_phone_rect() {
        let landscape = rendered_phone_rect((1280, 720), 1.0, (400.0, 700.0));
        let (cx, cy) = capsule_center(landscape, 30.0);
        assert!((cx - 200.0).abs() < 0.001);
        assert!((cy - (237.5 + 225.0 - 30.0)).abs() < 0.001);

        let portrait = rendered_phone_rect((720, 1280), 1.0, (400.0, 700.0));
        let (cx, cy) = capsule_center(portrait, 30.0);
        assert!((cx - 200.0).abs() < 0.001);
        assert!((cy - (700.0 - 30.0)).abs() < 0.001);
    }

    #[test]
    fn floating_capsule_hidden_at_rest_and_reveals_on_activity_then_hides() {
        let mut reveal = CapsuleReveal::new();
        assert!(!reveal.is_visible());
        assert!(!reveal.update(0, false, false));
        assert_eq!(reveal.ms_until_hide(0), 0);

        // Pointer movement, hover, focus, or a keyboard shortcut reveals it.
        assert!(reveal.update(100, true, false));
        assert!(reveal.is_visible());
        assert_eq!(reveal.ms_until_hide(100), CAPSULE_IDLE_HIDE_MS);
        assert!(reveal.update(100 + CAPSULE_IDLE_HIDE_MS - 1, false, false));
        assert!(!reveal.update(100 + CAPSULE_IDLE_HIDE_MS, false, false));

        // Hovering the capsule or keeping overflow open holds it past the idle timeout.
        let held = 5_000 + CAPSULE_IDLE_HIDE_MS - 1;
        assert!(reveal.update(held, false, true));
        assert!(reveal.update(held + 100, false, false));
        assert!(!reveal.update(held + CAPSULE_IDLE_HIDE_MS, false, false));

        // Disconnect/reset returns to hidden at rest.
        reveal.reset();
        assert!(!reveal.is_visible());
        assert!(!reveal.update(held + CAPSULE_IDLE_HIDE_MS + 1, false, false));
    }

    #[test]
    fn floating_capsule_follows_rendered_phone_rect_across_geometries() {
        for (frame, scale, area) in [
            ((720u32, 1280u32), 1.0f32, (400.0f32, 700.0f32)),
            ((1280, 720), 1.0, (400.0, 700.0)),
            ((1080, 2400), 2.0, (540.0, 1200.0)),
            ((720, 1280), 2.0, (300.0, 600.0)),
            ((2400, 1080), 2.0, (700.0, 360.0)),
        ] {
            let rendered = rendered_phone_rect(frame, scale, area);
            let rect = capsule_rect(rendered, CAPSULE_SIZE, CAPSULE_BOTTOM_MARGIN, None).unwrap();
            assert!(rect.0 >= rendered.0 - 0.001);
            assert!(rect.1 >= rendered.1 - 0.001);
            assert!(rect.0 + rect.2 <= rendered.0 + rendered.2 + 0.001);
            assert!(rect.1 + rect.3 <= rendered.1 + rendered.3 + 0.001);
            assert!((rect.0 + rect.2 / 2.0 - (rendered.0 + rendered.2 / 2.0)).abs() < 0.001);
            assert!(
                (rect.1 + rect.3 - (rendered.1 + rendered.3 - CAPSULE_BOTTOM_MARGIN)).abs() < 0.001
            );
        }
    }

    #[test]
    fn floating_capsule_shrinks_for_narrow_rendered_phone_rect() {
        let rendered = (10.0, 20.0, 160.0, 220.0);
        let rect = capsule_rect(rendered, CAPSULE_SIZE, CAPSULE_BOTTOM_MARGIN, None).unwrap();
        assert!(rect.2 <= rendered.2 - CAPSULE_SIDE_MARGIN * 2.0 + 0.001);
        assert!(rect.0 >= rendered.0 && rect.0 + rect.2 <= rendered.0 + rendered.2);
        assert!(rect.1 + rect.3 <= rendered.1 + rendered.3);
        assert!((rect.0 + rect.2 / 2.0 - (rendered.0 + rendered.2 / 2.0)).abs() < 0.001);
    }

    #[test]
    fn floating_capsule_never_overlaps_mirror_notification_banners() {
        let screen = (0.0, 0.0, 400.0, 300.0);
        let rendered = rendered_phone_rect((720, 1280), 1.0, (screen.2, screen.3));
        let preferred = capsule_rect(rendered, CAPSULE_SIZE, CAPSULE_BOTTOM_MARGIN, None).unwrap();
        let banners = (120.0, 180.0, 270.0, 170.0);
        assert!(rects_intersect(preferred, banners));

        let placed =
            capsule_rect(rendered, CAPSULE_SIZE, CAPSULE_BOTTOM_MARGIN, Some(banners)).unwrap();
        assert!(!rects_intersect(placed, banners));
        assert!(placed.1 >= rendered.1);
        assert!(placed.1 + placed.3 <= rendered.1 + rendered.3 + 0.001);

        // Typical top-right banners clear a bottom-anchored capsule without moving it.
        let banners = (108.0, 12.0, 280.0, 120.0);
        let unchanged =
            capsule_rect(rendered, CAPSULE_SIZE, CAPSULE_BOTTOM_MARGIN, Some(banners)).unwrap();
        let bottom = capsule_rect(rendered, CAPSULE_SIZE, CAPSULE_BOTTOM_MARGIN, None).unwrap();
        assert_eq!(unchanged, bottom);
        assert!(!rects_intersect(unchanged, banners));
    }

    #[test]
    fn floating_capsule_hides_when_no_avoid_clear_placement_fits() {
        let rendered = (0.0, 0.0, 400.0, 300.0);
        let banners = (0.0, 0.0, 400.0, 300.0);
        let placed = capsule_rect(rendered, CAPSULE_SIZE, CAPSULE_BOTTOM_MARGIN, Some(banners));
        assert!(placed.is_none());
    }

    #[test]
    fn floating_capsule_overflow_sits_above_and_flips_below_near_top() {
        let bounds = (0.0, 0.0, 400.0, 700.0);
        let bottom_capsule =
            capsule_rect((0.0, 0.0, 400.0, 700.0), CAPSULE_SIZE, 10.0, None).unwrap();
        let overflow = overflow_rect(bottom_capsule, OVERFLOW_SIZE, bounds, 10.0);
        assert!(overflow.1 + overflow.3 <= bottom_capsule.1 - 10.0 + 0.001);
        assert!(overflow.0 >= bounds.0 && overflow.0 + overflow.2 <= bounds.0 + bounds.2);
        assert!(
            (overflow.0 + overflow.2 / 2.0 - (bottom_capsule.0 + bottom_capsule.2 / 2.0)).abs()
                < 0.001
        );

        let top_capsule = (50.0, 10.0, 300.0, 48.0);
        let flipped = overflow_rect(top_capsule, OVERFLOW_SIZE, bounds, 10.0);
        assert!(flipped.1 >= top_capsule.1 + top_capsule.3 + 10.0 - 0.001);
        assert!(flipped.1 + flipped.3 <= bounds.1 + bounds.3);
        assert!(flipped.0 >= bounds.0 && flipped.0 + flipped.2 <= bounds.0 + bounds.2);
    }

    #[test]
    fn aspect_fit_rect_centers_the_never_stretched_frame() {
        let (left, top, w, h) = aspect_fit_rect((1280, 720), (400.0, 700.0));
        assert_eq!((left, top, w, h), (0.0, 237.5, 400.0, 225.0));
        let (left, top, w, h) = aspect_fit_rect((720, 1280), (400.0, 700.0));
        assert!((left - 3.125).abs() < 0.001);
        assert_eq!((top, w, h), (0.0, 393.75, 700.0));
    }

    #[test]
    fn yuv_to_rgba_primary_colors() {
        let frame = YuvFrame {
            width: 4,
            height: 2,
            y: vec![16, 235, 81, 81, 16, 235, 81, 81],
            u: vec![128, 90],
            v: vec![128, 240],
        };
        let rgba = yuv_to_rgba(&frame);
        assert_eq!(&rgba[0..4], &[0, 0, 0, 255]);
        assert_eq!(&rgba[4..8], &[255, 255, 255, 255]);
        let red = &rgba[8..12];
        assert!(red[0] > 240 && red[1] < 15 && red[2] < 15 && red[3] == 255);
    }

    #[test]
    fn yuv_to_rgba_matches_scalar_reference() {
        let width = 8;
        let height = 4;
        let mut y = Vec::with_capacity(width * height);
        for row in 0..height {
            for col in 0..width {
                y.push(((row * 53 + col * 29 + 16) % 256) as u8);
            }
        }
        let u: Vec<u8> = (0..8).map(|i| (40 + i * 61) as u8).collect();
        let v: Vec<u8> = (0..8).map(|i| (220 - i * 47) as u8).collect();
        let frame = YuvFrame {
            width,
            height,
            y,
            u,
            v,
        };
        let mut expected = Vec::new();
        for row in 0..height {
            for col in 0..width {
                let chroma = (row / 2) * (width / 2) + col / 2;
                expected.extend_from_slice(&yuv_to_rgba_pixel(
                    frame.y[row * width + col],
                    frame.u[chroma],
                    frame.v[chroma],
                ));
            }
        }
        assert_eq!(yuv_to_rgba(&frame), expected);
        assert!(yuv_to_rgba(&YuvFrame::black(0, 0)).is_empty());
    }

    #[test]
    fn yuv_to_rgba_handles_odd_and_tiny_dimensions_without_panicking() {
        let width = 5;
        let height = 3;
        let y: Vec<u8> = (0..width * height)
            .map(|i| ((i * 41 + 23) % 256) as u8)
            .collect();
        let u = vec![73, 191];
        let v = vec![201, 37];
        let frame = YuvFrame {
            width,
            height,
            y,
            u,
            v,
        };
        let mut expected = Vec::new();
        for row in 0..height {
            for col in 0..width {
                let chroma =
                    (row / 2).min(height / 2 - 1) * (width / 2) + (col / 2).min(width / 2 - 1);
                expected.extend_from_slice(&yuv_to_rgba_pixel(
                    frame.y[row * width + col],
                    frame.u[chroma],
                    frame.v[chroma],
                ));
            }
        }
        assert_eq!(yuv_to_rgba(&frame), expected);

        let tiny = YuvFrame {
            width: 1,
            height: 1,
            y: vec![81],
            u: Vec::new(),
            v: Vec::new(),
        };
        assert_eq!(yuv_to_rgba(&tiny), yuv_to_rgba_pixel(81, 128, 128));
    }

    struct RecordingDecoder {
        calls: Arc<std::sync::Mutex<Vec<u32>>>,
        configured: bool,
    }

    impl VideoDecoder for RecordingDecoder {
        fn configure(&mut self, _config: &VideoPacket) -> Result<(), String> {
            self.configured = true;
            Ok(())
        }

        fn decode(&mut self, frame: &VideoPacket) -> Result<Option<DecodedFrame>, String> {
            assert!(
                self.configured,
                "decoder must be configured before decoding"
            );
            self.calls.lock().unwrap().push(frame.sequence);
            Ok(Some(DecodedFrame {
                width: frame.width as u32,
                height: frame.height as u32,
                rotation_quarter_turns: frame.rotation_quarter_turns,
                sequence: frame.sequence,
                timestamp_us: frame.timestamp_us,
                rgba: vec![0; frame.width as usize * frame.height as usize * 4],
            }))
        }

        fn reset(&mut self) {
            self.configured = false;
        }
    }

    #[test]
    fn pipeline_decodes_contiguous_burst_in_reference_order() {
        let calls = Arc::new(std::sync::Mutex::new(Vec::new()));
        let mut pipeline = VideoPipeline::new(Box::new(RecordingDecoder {
            calls: calls.clone(),
            configured: false,
        }));
        pipeline.offer(packet(VideoPacketType::Config, false, 0, vec![0, 0, 0, 1]));
        pipeline.offer(packet(VideoPacketType::Frame, true, 1, vec![0, 0, 0, 1]));
        assert_eq!(pipeline.current().unwrap().sequence, 1);

        // A burst of motion frames must decode in reference order, never skipping a P-frame.
        for sequence in 2..=5 {
            pipeline.offer(packet(
                VideoPacketType::Frame,
                false,
                sequence,
                vec![0, 0, 0, 1],
            ));
        }
        assert_eq!(*calls.lock().unwrap(), vec![1, 2, 3, 4, 5]);
        assert_eq!(pipeline.current().unwrap().sequence, 5);
        assert_eq!(pipeline.decode_errors(), 0);
        assert_eq!(pipeline.stale_dropped(), 0);
    }

    #[test]
    fn pipeline_recovers_from_sequence_loss_only_via_fresh_keyframe() {
        let mut pipeline = VideoPipeline::new(Box::new(FakeDecoder::new()));
        pipeline.offer(packet(VideoPacketType::Config, false, 0, vec![0, 0, 0, 1]));
        pipeline.offer(packet(VideoPacketType::Frame, true, 1, vec![0, 0, 0, 1]));
        assert_eq!(pipeline.current().unwrap().sequence, 1);

        // Sequence 2 was lost on the wire: the next delta cannot be decoded safely.
        pipeline.offer(packet(VideoPacketType::Frame, false, 3, vec![0, 0, 0, 1]));
        assert!(pipeline.current().is_none(), "loss clears the stale frame");
        assert!(pipeline.stale_dropped() >= 1);
        assert_eq!(pipeline.keyframe_requests(), 1);

        // Further deltas stay gated until a fresh IDR keyframe decodes.
        pipeline.offer(packet(VideoPacketType::Frame, false, 4, vec![0, 0, 0, 1]));
        assert!(pipeline.current().is_none());
        assert_eq!(pipeline.keyframe_requests(), 1);
        pipeline.offer(packet(VideoPacketType::Frame, true, 5, vec![0, 0, 0, 1]));
        let recovered = pipeline.current().expect("fresh keyframe recovers");
        assert_eq!(recovered.sequence, 5);

        // Reference order resumes from the recovered keyframe.
        pipeline.offer(packet(VideoPacketType::Frame, false, 6, vec![0, 0, 0, 1]));
        assert_eq!(pipeline.current().unwrap().sequence, 6);
        assert_eq!(pipeline.decode_errors(), 0);
        assert_eq!(pipeline.keyframe_requests(), 1);
    }

    #[test]
    fn pipeline_malformed_packet_requests_one_keyframe_without_false_loss() {
        let mut pipeline = VideoPipeline::new(Box::new(FakeDecoder::new()));
        pipeline.offer(packet(VideoPacketType::Config, false, 0, vec![0, 0, 0, 1]));
        pipeline.offer(packet(VideoPacketType::Frame, true, 1, vec![0, 0, 0, 1]));
        assert_eq!(pipeline.keyframe_requests(), 0);

        // Malformed packet: its sequence is unknown, so it counts as a decode error,
        // clears stale state, and requests a keyframe once.
        assert!(pipeline.offer_bytes(&[0xFF; 8]).is_err());
        assert!(pipeline.current().is_none());
        assert_eq!(pipeline.decode_errors(), 1);
        assert_eq!(pipeline.keyframe_requests(), 1);

        // The next IDR (sequence 2 was the malformed packet) recovers without a false loss.
        pipeline.offer(packet(VideoPacketType::Frame, true, 3, vec![0, 0, 0, 1]));
        assert_eq!(pipeline.current().unwrap().sequence, 3);
        assert_eq!(pipeline.stale_dropped(), 0);
        assert_eq!(pipeline.keyframe_requests(), 1);
    }

    #[test]
    fn pipeline_delta_decode_failure_clears_state_until_keyframe() {
        let mut decoder = FakeDecoder::new();
        decoder.fail_on = Some(2);
        let mut pipeline = VideoPipeline::new(Box::new(decoder));
        pipeline.offer(packet(VideoPacketType::Config, false, 0, vec![0, 0, 0, 1]));
        pipeline.offer(packet(VideoPacketType::Frame, true, 1, vec![0, 0, 0, 1]));
        assert_eq!(pipeline.current().unwrap().sequence, 1);

        pipeline.offer(packet(VideoPacketType::Frame, false, 2, vec![0, 0, 0, 1]));
        assert_eq!(pipeline.decode_errors(), 1);
        assert!(
            pipeline.current().is_none(),
            "failed delta clears stale state"
        );

        pipeline.offer(packet(VideoPacketType::Frame, false, 3, vec![0, 0, 0, 1]));
        assert!(pipeline.current().is_none());
        pipeline.offer(packet(VideoPacketType::Frame, true, 4, vec![0, 0, 0, 1]));
        assert_eq!(pipeline.current().unwrap().sequence, 4);
    }

    #[test]
    fn pipeline_config_change_clears_stale_frame_and_requires_keyframe() {
        let mut pipeline = VideoPipeline::new(Box::new(FakeDecoder::new()));
        pipeline.offer(packet(VideoPacketType::Config, false, 0, vec![0, 0, 0, 1]));
        pipeline.offer(packet(VideoPacketType::Frame, true, 1, vec![0, 0, 0, 1]));
        assert_eq!(pipeline.current().unwrap().sequence, 1);

        assert_eq!(pipeline.keyframe_requests(), 0);
        pipeline.offer(packet(VideoPacketType::Config, false, 0, vec![0, 0, 0, 1]));
        assert!(pipeline.current().is_none());
        assert_eq!(pipeline.keyframe_requests(), 1);
        pipeline.offer(packet(VideoPacketType::Frame, false, 2, vec![0, 0, 0, 1]));
        assert!(pipeline.current().is_none());
        assert_eq!(pipeline.keyframe_requests(), 1);
        pipeline.offer(packet(VideoPacketType::Frame, true, 3, vec![0, 0, 0, 1]));
        assert_eq!(pipeline.current().unwrap().sequence, 3);
    }

    #[test]
    fn pipeline_decodes_burst_frames_and_clears_on_reset() {
        let mut pipeline = VideoPipeline::new(Box::new(FakeDecoder::new()));
        let config = packet(VideoPacketType::Config, false, 0, vec![0, 0, 0, 1, 0x67]);
        assert!(encode_video_packet(&config).is_ok());
        pipeline.offer(config);
        pipeline.offer(packet(
            VideoPacketType::Frame,
            true,
            1,
            vec![0, 0, 0, 1, 0x65],
        ));
        assert_eq!(pipeline.current().unwrap().sequence, 1);
        for sequence in 2..=5 {
            pipeline.offer(packet(
                VideoPacketType::Frame,
                false,
                sequence,
                vec![0, 0, 0, 1, 0x65],
            ));
        }
        let current = pipeline.current().expect("latest ordered frame");
        assert_eq!(current.sequence, 5);
        assert_eq!(current.width, 64);
        assert_eq!(pipeline.decode_errors(), 0);
        assert_eq!(pipeline.stale_dropped(), 0);

        pipeline.clear();
        assert!(pipeline.current().is_none());
        assert!(pipeline.current().is_none());
    }

    #[test]
    fn pipeline_blocks_delta_after_config_until_keyframe_decodes() {
        let mut pipeline = VideoPipeline::new(Box::new(FakeDecoder::new()));
        pipeline.offer(packet(VideoPacketType::Config, false, 0, vec![0, 0, 0, 1]));
        pipeline.offer(packet(VideoPacketType::Frame, false, 1, vec![0, 0, 0, 1]));
        pipeline.offer(packet(VideoPacketType::Frame, false, 2, vec![0, 0, 0, 1]));
        assert!(pipeline.current().is_none());
        assert_eq!(pipeline.stale_dropped(), 2);
        assert_eq!(pipeline.decode_errors(), 0);

        // Once the keyframe opens the gate, contiguous deltas decode in order.
        pipeline.offer(packet(VideoPacketType::Frame, true, 3, vec![0, 0, 0, 1]));
        assert_eq!(pipeline.current().unwrap().sequence, 3);
        pipeline.offer(packet(VideoPacketType::Frame, false, 4, vec![0, 0, 0, 1]));
        assert_eq!(pipeline.current().unwrap().sequence, 4);
        assert_eq!(pipeline.stale_dropped(), 2);
    }

    #[test]
    fn pipeline_blocks_delta_after_geometry_change_until_keyframe_decodes() {
        let mut pipeline = VideoPipeline::new(Box::new(FakeDecoder::new()));
        pipeline.offer(packet(VideoPacketType::Config, false, 0, vec![0, 0, 0, 1]));
        pipeline.offer(packet(VideoPacketType::Frame, true, 1, vec![0, 0, 0, 1]));
        assert_eq!(pipeline.current().unwrap().sequence, 1);

        pipeline.offer(VideoPacket {
            packet_type: VideoPacketType::Frame,
            keyframe: false,
            rotation_quarter_turns: 1,
            width: 1280,
            height: 720,
            sequence: 2,
            timestamp_us: 33_332,
            data: vec![0, 0, 0, 1],
        });
        assert!(pipeline.current().is_none());
        assert_eq!(pipeline.stale_dropped(), 1);
        assert_eq!(pipeline.keyframe_requests(), 1);

        pipeline.offer(VideoPacket {
            packet_type: VideoPacketType::Frame,
            keyframe: true,
            rotation_quarter_turns: 1,
            width: 1280,
            height: 720,
            sequence: 3,
            timestamp_us: 50_000,
            data: vec![0, 0, 0, 1],
        });
        let current = pipeline.current().expect("new geometry keyframe decoded");
        assert_eq!(current.sequence, 3);
        assert_eq!(current.rotation_quarter_turns, 1);
        pipeline.offer(VideoPacket {
            packet_type: VideoPacketType::Frame,
            keyframe: false,
            rotation_quarter_turns: 1,
            width: 1280,
            height: 720,
            sequence: 4,
            timestamp_us: 66_666,
            data: vec![0, 0, 0, 1],
        });
        assert_eq!(pipeline.current().unwrap().sequence, 4);
        assert_eq!(pipeline.stale_dropped(), 1);
    }

    #[test]
    fn pipeline_rearms_keyframe_gate_after_keyframe_decode_failure() {
        let mut decoder = FakeDecoder::new();
        decoder.fail_on = Some(2);
        let mut pipeline = VideoPipeline::new(Box::new(decoder));
        pipeline.offer(packet(VideoPacketType::Config, false, 0, vec![0, 0, 0, 1]));
        pipeline.offer(packet(VideoPacketType::Frame, true, 1, vec![0, 0, 0, 1]));
        assert_eq!(pipeline.current().unwrap().sequence, 1);

        // A failed later keyframe re-arms the gate without discarding the last good frame.
        pipeline.offer(packet(VideoPacketType::Frame, true, 2, vec![0, 0, 0, 1]));
        assert_eq!(pipeline.decode_errors(), 1);
        assert_eq!(pipeline.current().unwrap().sequence, 1);
        pipeline.offer(packet(VideoPacketType::Frame, false, 3, vec![0, 0, 0, 1]));
        assert_eq!(pipeline.current().unwrap().sequence, 1);
        assert_eq!(pipeline.stale_dropped(), 1);

        // A burst keyframe plus following delta decodes in reference order.
        pipeline.offer(packet(VideoPacketType::Frame, true, 4, vec![0, 0, 0, 1]));
        pipeline.offer(packet(VideoPacketType::Frame, false, 5, vec![0, 0, 0, 1]));
        assert_eq!(pipeline.current().unwrap().sequence, 5);
        assert_eq!(pipeline.stale_dropped(), 1);
    }

    #[test]
    fn pipeline_ignores_decode_errors_without_crashing() {
        let mut decoder = FakeDecoder::new();
        decoder.fail_on = Some(2);
        let mut pipeline = VideoPipeline::new(Box::new(decoder));
        pipeline.offer(packet(VideoPacketType::Config, false, 0, vec![0, 0, 0, 1]));
        pipeline.offer(packet(VideoPacketType::Frame, true, 1, vec![0, 0, 0, 1]));
        assert_eq!(pipeline.current().unwrap().sequence, 1);

        pipeline.offer(packet(VideoPacketType::Frame, false, 2, vec![0, 0, 0, 1]));
        assert!(pipeline.current().is_none());
        assert_eq!(pipeline.decode_errors(), 1);

        // Deltas stay ignored after a failed reference until a fresh keyframe.
        pipeline.offer(packet(VideoPacketType::Frame, false, 3, vec![0, 0, 0, 1]));
        assert!(pipeline.current().is_none());
        pipeline.offer(packet(VideoPacketType::Frame, true, 4, vec![0, 0, 0, 1]));
        assert_eq!(pipeline.current().unwrap().sequence, 4);
    }

    #[test]
    fn pipeline_clears_stale_frame_when_geometry_or_rotation_changes() {
        let mut pipeline = VideoPipeline::new(Box::new(FakeDecoder::new()));
        pipeline.offer(VideoPacket {
            packet_type: VideoPacketType::Config,
            keyframe: false,
            rotation_quarter_turns: 0,
            width: 720,
            height: 1280,
            sequence: 0,
            timestamp_us: 0,
            data: vec![0, 0, 0, 1, 0x67],
        });
        pipeline.offer(VideoPacket {
            packet_type: VideoPacketType::Frame,
            keyframe: true,
            rotation_quarter_turns: 0,
            width: 720,
            height: 1280,
            sequence: 1,
            timestamp_us: 16_666,
            data: vec![0, 0, 0, 1, 0x65],
        });
        let portrait = pipeline.current().expect("portrait frame");
        assert_eq!((portrait.width, portrait.height), (720, 1280));
        assert_eq!(portrait.rotation_quarter_turns, 0);

        // Rotation reconfigure: old frame at old aspect is gone until the new keyframe decodes.
        pipeline.offer(VideoPacket {
            packet_type: VideoPacketType::Config,
            keyframe: false,
            rotation_quarter_turns: 1,
            width: 1280,
            height: 720,
            sequence: 0,
            timestamp_us: 0,
            data: vec![0, 0, 0, 1, 0x67],
        });
        assert!(pipeline.current().is_none());
        pipeline.offer(VideoPacket {
            packet_type: VideoPacketType::Frame,
            keyframe: true,
            rotation_quarter_turns: 1,
            width: 1280,
            height: 720,
            sequence: 2,
            timestamp_us: 33_332,
            data: vec![0, 0, 0, 1, 0x65],
        });
        let landscape = pipeline.current().expect("landscape frame");
        assert_eq!((landscape.width, landscape.height), (1280, 720));
        assert_eq!(landscape.rotation_quarter_turns, 1);
        assert_eq!(landscape.sequence, 2);
        assert_eq!(pipeline.decode_errors(), 0);
        assert_eq!(pipeline.stale_dropped(), 0);

        // A non-keyframe geometry change without Config clears the stale frame and gates.
        pipeline.offer(VideoPacket {
            packet_type: VideoPacketType::Frame,
            keyframe: false,
            rotation_quarter_turns: 0,
            width: 720,
            height: 1280,
            sequence: 3,
            timestamp_us: 50_000,
            data: vec![0, 0, 0, 1, 0x65],
        });
        assert!(pipeline.current().is_none());
        pipeline.offer(VideoPacket {
            packet_type: VideoPacketType::Frame,
            keyframe: true,
            rotation_quarter_turns: 0,
            width: 720,
            height: 1280,
            sequence: 4,
            timestamp_us: 66_666,
            data: vec![0, 0, 0, 1, 0x65],
        });
        assert_eq!(pipeline.current().unwrap().sequence, 4);
    }

    #[test]
    fn pipeline_ignores_delta_frames_before_keyframe_after_config_or_geometry_change() {
        let mut pipeline = VideoPipeline::new(Box::new(FakeDecoder::new()));
        pipeline.offer(packet(VideoPacketType::Config, false, 0, vec![0, 0, 0, 1]));
        pipeline.offer(packet(VideoPacketType::Frame, false, 1, vec![0, 0, 0, 1]));
        assert!(pipeline.current().is_none());
        assert_eq!(pipeline.stale_dropped(), 1);
        assert_eq!(pipeline.decode_errors(), 0);

        pipeline.offer(packet(VideoPacketType::Frame, true, 2, vec![0, 0, 0, 1]));
        assert_eq!(pipeline.current().unwrap().sequence, 2);
        assert_eq!(pipeline.stale_dropped(), 1);

        // Geometry/rotation change without a new Config also requires a fresh keyframe.
        pipeline.offer(VideoPacket {
            packet_type: VideoPacketType::Frame,
            keyframe: false,
            rotation_quarter_turns: 1,
            width: 1280,
            height: 720,
            sequence: 3,
            timestamp_us: 50_000,
            data: vec![0, 0, 0, 1],
        });
        assert!(pipeline.current().is_none());
        assert_eq!(pipeline.stale_dropped(), 2);
        pipeline.offer(VideoPacket {
            packet_type: VideoPacketType::Frame,
            keyframe: true,
            rotation_quarter_turns: 1,
            width: 1280,
            height: 720,
            sequence: 4,
            timestamp_us: 66_666,
            data: vec![0, 0, 0, 1],
        });
        let current = pipeline.current().unwrap();
        assert_eq!(current.sequence, 4);
        assert_eq!(current.rotation_quarter_turns, 1);
    }

    #[test]
    fn pipeline_requires_new_keyframe_after_keyframe_decode_failure() {
        let mut decoder = FakeDecoder::new();
        decoder.fail_on = Some(1);
        let mut pipeline = VideoPipeline::new(Box::new(decoder));
        pipeline.offer(packet(VideoPacketType::Config, false, 0, vec![0, 0, 0, 1]));
        pipeline.offer(packet(VideoPacketType::Frame, true, 1, vec![0, 0, 0, 1]));
        assert_eq!(pipeline.decode_errors(), 1);
        assert!(pipeline.current().is_none());

        pipeline.offer(packet(VideoPacketType::Frame, false, 2, vec![0, 0, 0, 1]));
        assert!(pipeline.current().is_none());
        assert_eq!(pipeline.stale_dropped(), 1);

        pipeline.offer(packet(VideoPacketType::Frame, true, 3, vec![0, 0, 0, 1]));
        assert_eq!(pipeline.current().unwrap().sequence, 3);
    }

    #[test]
    fn pipeline_counts_stale_dropped_frames_and_clears_on_reset() {
        let mut pipeline = VideoPipeline::new(Box::new(FakeDecoder::new()));
        pipeline.offer(packet(VideoPacketType::Config, false, 0, vec![0, 0, 0, 1]));
        pipeline.offer(packet(VideoPacketType::Frame, false, 1, vec![0, 0, 0, 1]));
        pipeline.offer(packet(VideoPacketType::Frame, false, 2, vec![0, 0, 0, 1]));
        assert_eq!(pipeline.stale_dropped(), 2);
        pipeline.offer(packet(VideoPacketType::Frame, true, 3, vec![0, 0, 0, 1]));
        pipeline.offer(packet(VideoPacketType::Frame, false, 4, vec![0, 0, 0, 1]));
        assert_eq!(pipeline.current().unwrap().sequence, 4);
        pipeline.clear();
        assert_eq!(pipeline.stale_dropped(), 0);
        assert_eq!(pipeline.decode_errors(), 0);
    }

    #[test]
    fn fallback_selects_hardware_when_available() {
        let (logs, sink) = log_sink();
        let mut decoder =
            FallbackH264Decoder::new("FakeHW", Ok(Box::new(FakeHardware::new())), sink);
        let (config, frame) = tiny_h264_packets();
        decoder.configure(&config).unwrap();
        let decoded = decoder.decode(&frame).unwrap().expect("decoded frame");
        assert!(decoded.rgba.iter().all(|&byte| byte == 7));
        let logs = logs.lock().unwrap().join("\n");
        assert!(logs.contains("FakeHW hardware H.264 selected"), "{logs}");
        assert!(!logs.contains("falling back"), "{logs}");
    }

    #[test]
    fn fallback_uses_software_when_hardware_init_fails() {
        let (logs, sink) = log_sink();
        let mut decoder = FallbackH264Decoder::new("FakeHW", Err("no device".into()), sink);
        let (config, frame) = tiny_h264_packets();
        decoder.configure(&config).unwrap();
        let decoded = decoder.decode(&frame).unwrap().expect("decoded frame");
        assert_software_black(&decoded);
        let logs = logs.lock().unwrap().join("\n");
        assert!(logs.contains("software (rusty_h264)"), "{logs}");
        assert!(logs.contains("no device"), "{logs}");
    }

    #[test]
    fn fallback_uses_software_when_hardware_configure_fails() {
        let (logs, sink) = log_sink();
        let hardware = FakeHardware {
            fail_configure: true,
            ..FakeHardware::new()
        };
        let mut decoder = FallbackH264Decoder::new("FakeHW", Ok(Box::new(hardware)), sink);
        let (config, frame) = tiny_h264_packets();
        decoder.configure(&config).unwrap();
        let decoded = decoder.decode(&frame).unwrap().expect("decoded frame");
        assert_software_black(&decoded);
        let logs = logs.lock().unwrap().join("\n");
        assert!(logs.contains("falling back to software"), "{logs}");
    }

    #[test]
    fn fallback_uses_software_when_hardware_decode_fails() {
        let (logs, sink) = log_sink();
        let hardware = FakeHardware {
            fail_decode: true,
            ..FakeHardware::new()
        };
        let mut decoder = FallbackH264Decoder::new("FakeHW", Ok(Box::new(hardware)), sink);
        let (config, frame) = tiny_h264_packets();
        decoder.configure(&config).unwrap();
        let decoded = decoder.decode(&frame).unwrap().expect("decoded frame");
        assert_eq!(decoded.sequence, 1);
        assert_software_black(&decoded);
        let logs = logs.lock().unwrap().join("\n");
        assert!(logs.contains("FakeHW hardware failed"), "{logs}");
        assert!(logs.contains("fake hardware decode failed"), "{logs}");
        assert!(logs.contains("falling back to software"), "{logs}");
    }

    #[test]
    #[ignore = "manual host decode/perf measurement; run with --release --ignored --nocapture"]
    fn software_decode_and_convert_cost_measurement() {
        use std::time::Instant;

        // 720x1600 is a typical 20:9 phone encoded at the 720 short-side contract.
        let width = 720u32;
        let height = 1600u32;
        let frame_count = 30u32;
        let mut config = EncoderConfig::new(width as usize, height as usize);
        config.lookahead = 0;
        config.scenecut = 0;
        config.gop_size = frame_count;
        let mut encoder = Encoder::new(config).unwrap();
        let mut config_bytes = Vec::new();
        let mut frames = Vec::new();
        for frame_index in 0..frame_count {
            let mut y = vec![0u8; (width * height) as usize];
            for row in 0..height {
                for col in 0..width {
                    let block = ((col / 16 + row / 16 + frame_index) % 8) * 28 + 16;
                    y[(row * width + col) as usize] = block as u8;
                }
            }
            let yuv = YuvFrame {
                width: width as usize,
                height: height as usize,
                y,
                u: vec![128; ((width / 2) * (height / 2)) as usize],
                v: vec![128; ((width / 2) * (height / 2)) as usize],
            };
            let bitstream = encoder.encode(&yuv);
            let mut frame_bytes = Vec::new();
            for nal in split_nals(&bitstream) {
                match nal[4] & 0x1f {
                    7 | 8 => config_bytes.extend_from_slice(&nal),
                    5 | 1 => frame_bytes.extend_from_slice(&nal),
                    _ => {}
                }
            }
            if frame_bytes.is_empty() {
                frame_bytes.extend_from_slice(&bitstream);
            }
            frames.push(frame_bytes);
        }
        let tail = encoder.flush();
        if !tail.is_empty() {
            let mut frame_bytes = Vec::new();
            for nal in split_nals(&tail) {
                match nal[4] & 0x1f {
                    7 | 8 => config_bytes.extend_from_slice(&nal),
                    5 | 1 => frame_bytes.extend_from_slice(&nal),
                    _ => {}
                }
            }
            if !frame_bytes.is_empty() {
                frames.push(frame_bytes);
            }
        }
        assert!(!config_bytes.is_empty(), "encoder produced SPS/PPS");

        let config_packet = packet(VideoPacketType::Config, false, 0, config_bytes.clone());
        let frame_packets: Vec<VideoPacket> = frames
            .iter()
            .enumerate()
            .map(|(index, data)| {
                packet(
                    VideoPacketType::Frame,
                    index == 0,
                    index as u32 + 1,
                    data.clone(),
                )
            })
            .collect();

        const RUNS: usize = 5;
        fn median_ms(samples: &mut [f64]) -> f64 {
            samples.sort_by(f64::total_cmp);
            samples[samples.len() / 2]
        }

        // Host software decoder path including YUV -> RGBA conversion.
        let mut software_samples = Vec::with_capacity(RUNS);
        let mut decoded_frames = 0usize;
        for _ in 0..RUNS {
            let mut software = SoftwareH264Decoder::new();
            software.configure(&config_packet).unwrap();
            let started = Instant::now();
            let mut frame_count = 0usize;
            for frame in &frame_packets {
                if software.decode(frame).unwrap().is_some() {
                    frame_count += 1;
                }
            }
            let elapsed = started.elapsed().as_secs_f64() * 1000.0;
            software_samples.push(elapsed / frame_count.max(1) as f64);
            decoded_frames = frame_count;
        }

        // Raw rusty_h264 decode cost, and YUV -> RGBA conversion cost separately.
        let mut decode_samples = Vec::with_capacity(RUNS);
        let mut yuv_frames = Vec::new();
        for _ in 0..RUNS {
            let mut raw = Decoder::new();
            raw.decode(&config_bytes).unwrap();
            let started = Instant::now();
            let mut frames = Vec::new();
            for frame in &frame_packets {
                if let Some(yuv) = raw.decode(&frame.data).unwrap() {
                    frames.push(yuv);
                }
            }
            let elapsed = started.elapsed().as_secs_f64() * 1000.0;
            decode_samples.push(elapsed / frames.len().max(1) as f64);
            yuv_frames = frames;
        }

        let convert_iterations = 10;
        let mut convert_samples = Vec::with_capacity(RUNS);
        for _ in 0..RUNS {
            let started = Instant::now();
            let mut converted_bytes = 0usize;
            for _ in 0..convert_iterations {
                for yuv in &yuv_frames {
                    converted_bytes += yuv_to_rgba(yuv).len();
                }
            }
            assert!(converted_bytes > 0);
            let elapsed = started.elapsed().as_secs_f64() * 1000.0;
            convert_samples.push(elapsed / (yuv_frames.len() * convert_iterations) as f64);
        }

        assert!(decoded_frames > 0);
        let software_ms = median_ms(&mut software_samples);
        let decode_ms = median_ms(&mut decode_samples);
        let convert_ms = median_ms(&mut convert_samples);
        println!("median of {RUNS} runs on {width}x{height} ({decoded_frames} frames):");
        println!("software decode+convert: {software_ms:.2} ms/frame");
        println!("raw rusty_h264 decode: {decode_ms:.2} ms/frame");
        println!("yuv_to_rgba convert: {convert_ms:.2} ms/frame");
    }

    #[test]
    fn software_decoder_decodes_tiny_real_h264_stream() {
        let width = 64;
        let height = 64;
        let mut config = EncoderConfig::new(width, height);
        config.lookahead = 0;
        config.scenecut = 0;
        let mut encoder = Encoder::new(config).unwrap();
        let mut bitstream = encoder.encode(&YuvFrame::black(width, height));
        bitstream.extend_from_slice(&encoder.flush());
        assert!(!bitstream.is_empty(), "encoder produced a bitstream");

        let nals = split_nals(&bitstream);
        let mut config_bytes = Vec::new();
        let mut frame_bytes = Vec::new();
        for nal in &nals {
            assert!(nal.len() > 4);
            match nal[4] & 0x1f {
                7 | 8 => config_bytes.extend_from_slice(nal),
                5 | 1 => frame_bytes.extend_from_slice(nal),
                _ => {}
            }
        }
        assert!(!config_bytes.is_empty(), "SPS/PPS present");
        assert!(!frame_bytes.is_empty(), "IDR slice present");

        let mut decoder = SoftwareH264Decoder::new();
        let config_packet = VideoPacket {
            packet_type: VideoPacketType::Config,
            keyframe: false,
            rotation_quarter_turns: 0,
            width: width as u16,
            height: height as u16,
            sequence: 0,
            timestamp_us: 0,
            data: config_bytes,
        };
        decoder.configure(&config_packet).unwrap();
        let frame_packet = VideoPacket {
            packet_type: VideoPacketType::Frame,
            keyframe: true,
            rotation_quarter_turns: 0,
            width: width as u16,
            height: height as u16,
            sequence: 1,
            timestamp_us: 16_666,
            data: frame_bytes,
        };
        let decoded = decoder
            .decode(&frame_packet)
            .unwrap()
            .expect("decoded frame");
        assert_eq!(
            (decoded.width, decoded.height),
            (width as u32, height as u32)
        );
        assert_eq!(decoded.sequence, 1);
        assert_eq!(decoded.rgba.len(), width * height * 4);
        assert_eq!(&decoded.rgba[0..4], &[0, 0, 0, 255]);

        // Garbage input returns an error (never panics) and can be ignored.
        let bad = VideoPacket {
            data: vec![0, 0, 0, 1, 0x65, 0xff, 0xff],
            sequence: 2,
            ..frame_packet
        };
        assert!(decoder.decode(&bad).is_err());
    }
}
