// RENDERING ARCHITECTURE
// ----------------------
// Phase 4 (#71) reverses the old "no wgpu surface" prohibition documented
// here. The primary path is a native wgpu surface (default when a window
// handle and compatible adapter exist):
//   H.264 → FFmpeg decode → NV12 → wgpu GPU textures (Y + UV) → native surface
//   composite (bezel + scale, aligned to the DOM frame rect / Wayland subsurface)
//
// The legacy `frame://` Canvas2D pull is the deterministic fallback when the
// native surface cannot be created/presented (headless runs, unsupported
// window compositors, or opt-out `OPENMIRROR_DISABLE_NATIVE_SURFACE=1`):
//   H.264 → ffmpeg decode → NV12 → wgpu compute shader → RGBA → frame: slot → <canvas>
// Both paths emit `render:frame` {width,height,native_surface}; when native is
// true the WebView keeps its accessible/input `<canvas>` layer and skips the
// `frame://` fetch (no CPU readback, no event bytes, no base64).
//
// DO NOT add: "transparent: true" to tauri.conf.json
// (the native surface is a separate layer/sub-surface; the WebView stays opaque
//  except for the frame layer layered above it)

#[cfg(feature = "ffmpeg")]
mod decoder;
mod frame_queue;
pub mod gpu_convert;
pub mod surface;

// U3 bench seam (benches/latency.rs): surface the render-stage items that
// are already `pub` inside this module — smallest possible exposure for an
// app crate with no stable library API.
pub use frame_queue::{DecodedFrame, FrameQueue};

#[cfg(feature = "ffmpeg")]
use decoder::FfmpegDecoder;
use gpu_convert::GpuConvert;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Instant;
use tauri::{AppHandle, Emitter};

/// Opt out of the native wgpu surface and force the `frame://` fallback.
pub const DISABLE_NATIVE_SURFACE_ENV: &str = "OPENMIRROR_DISABLE_NATIVE_SURFACE";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NativeSurfaceSelection {
    Enabled,
    DisabledByEnv,
}

/// Native surface is the default; only an explicit truthy opt-out disables it.
pub fn native_surface_selection(disable_env: Option<&str>) -> NativeSurfaceSelection {
    match disable_env
        .map(str::trim)
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("1" | "true" | "yes" | "on") => NativeSurfaceSelection::DisabledByEnv,
        _ => NativeSurfaceSelection::Enabled,
    }
}

pub fn native_surface_requested() -> bool {
    native_surface_selection(std::env::var(DISABLE_NATIVE_SURFACE_ENV).ok().as_deref())
        == NativeSurfaceSelection::Enabled
}

/// Runtime state of the native surface, reported by `get_capabilities`.
/// Updated from what actually initialized/presented, never a build flag.
pub struct NativeSurfaceStatus(AtomicBool);

impl NativeSurfaceStatus {
    const fn new() -> Self {
        Self(AtomicBool::new(false))
    }

    fn active(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }

    fn set(&self, active: bool) {
        self.0.store(active, Ordering::Relaxed);
    }

    fn record_init(&self, result: &Result<(), String>) -> bool {
        let active = result.is_ok();
        self.set(active);
        active
    }
}

static NATIVE_SURFACE_STATUS: NativeSurfaceStatus = NativeSurfaceStatus::new();

/// True only while a native wgpu surface is actually initialized and active.
pub fn native_surface_active() -> bool {
    NATIVE_SURFACE_STATUS.active()
}

/// Native-surface setup created on the UI thread before the renderer task
/// spawns (see `surface::SurfaceTargetHandle`).
pub struct NativeSurfaceInit {
    pub target: Option<surface::SurfaceTargetHandle>,
    pub window: Option<tauri::WebviewWindow>,
    pub rect: Arc<std::sync::Mutex<Option<surface::SurfaceRect>>>,
}

const FRAME_QUEUE_CAPACITY: usize = 4;

/// Compute letterboxed render rectangle within a viewport (always Fit mode).
///
/// No longer in the touch path: visual fit is CSS now (canvas ≡ device rect), so
/// touch mapping is `map_touch_coords`' pure canvas→frame proportional scale.
/// Kept as the unit-tested reference implementation for viewport-rect-dependent
/// uses (e.g. screenshot annotations, future native overlay).
// ponytail: no in-crate caller since D1 removed it from the touch path; drop the
// allow when the first viewport-rect use lands (or delete it if that never does)
#[allow(dead_code)]
pub fn compute_render_rect(
    viewport_w: u32,
    viewport_h: u32,
    frame_w: u32,
    frame_h: u32,
) -> (i32, i32, u32, u32) {
    if frame_w == 0 || frame_h == 0 {
        return (0, 0, viewport_w, viewport_h);
    }

    let aspect = frame_w as f64 / frame_h as f64;
    let vp_aspect = viewport_w as f64 / viewport_h as f64;
    let (rw, rh) = if vp_aspect > aspect {
        let rh = viewport_h;
        let rw = (rh as f64 * aspect) as u32;
        (rw, rh)
    } else {
        let rw = viewport_w;
        let rh = (rw as f64 / aspect) as u32;
        (rw, rh)
    };

    let x = (viewport_w.saturating_sub(rw) / 2) as i32;
    let y = (viewport_h.saturating_sub(rh) / 2) as i32;
    (x, y, rw, rh)
}

/// One converted RGBA frame waiting for the WebView to pull it over the
/// `frame:` URI scheme (Track C — binary frame pipeline, no base64).
///
/// Newest-wins by construction: the render loop OVERWRITES the slot, the
/// protocol handler TAKES it — a stale frame is dropped here instead of
/// queueing in the WebView. Holds POST-decrypt device RGBA only; the handler
/// serves exactly this in-memory slot and ignores the request path entirely.
pub struct FrameSlot {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

pub struct Renderer {
    #[cfg(feature = "ffmpeg")]
    decoder: std::sync::Mutex<Option<FfmpegDecoder>>,
    gpu_converter: std::sync::Mutex<Option<GpuConvert>>,
    frame_queue: Arc<FrameQueue>,
    /// Shared with the `frame:` scheme handler (lib.rs) — one slot, one consumer.
    frame_slot: Arc<std::sync::Mutex<Option<FrameSlot>>>,
    app_handle: AppHandle,
    dropped_frames: std::sync::atomic::AtomicU64,
    frame_count: std::sync::atomic::AtomicU64,
    last_feed_ms: std::sync::atomic::AtomicU64,
    /// Primary GPU surface; `None` means the `frame://` fallback is active.
    native_surface: std::sync::Mutex<Option<surface::NativeSurface>>,
    native_window: Option<tauri::WebviewWindow>,
    surface_rect: Arc<std::sync::Mutex<Option<surface::SurfaceRect>>>,
}

impl Renderer {
    pub async fn new(
        app_handle: AppHandle,
        frame_slot: Arc<std::sync::Mutex<Option<FrameSlot>>>,
        native: NativeSurfaceInit,
    ) -> Result<Arc<Self>, String> {
        // Adapter/device creation is async; surface creation itself already ran
        // on the UI thread (macOS Metal requirement). Failure is non-fatal:
        // the renderer falls back to the frame:// Canvas2D pull.
        let native_init = match native.target {
            Some(target) => surface::NativeSurface::from_target(target)
                .await
                .map(|s| {
                    let (w, h) = s.size();
                    tracing::info!("[diag] native wgpu surface ready {w}x{h}");
                    s
                })
                .map_err(|e| {
                    tracing::warn!(
                        "[diag] native wgpu surface unavailable: {e}; using frame:// fallback"
                    );
                    e
                }),
            None => {
                tracing::info!("[diag] no native surface target; using frame:// fallback");
                Err("no native surface target".to_string())
            }
        };
        NATIVE_SURFACE_STATUS.record_init(&native_init.as_ref().map(|_| ()).map_err(Clone::clone));
        let native_surface = native_init.ok();
        // ponytail: GPU converter init deferred to first fallback/screenshot frame
        let renderer = Arc::new(Self {
            #[cfg(feature = "ffmpeg")]
            decoder: std::sync::Mutex::new(None),
            gpu_converter: std::sync::Mutex::new(None),
            frame_queue: Arc::new(FrameQueue::new(FRAME_QUEUE_CAPACITY)),
            frame_slot,
            app_handle,
            dropped_frames: std::sync::atomic::AtomicU64::new(0),
            frame_count: std::sync::atomic::AtomicU64::new(0),
            last_feed_ms: std::sync::atomic::AtomicU64::new(0),
            native_surface: std::sync::Mutex::new(native_surface),
            native_window: native.window,
            surface_rect: native.rect,
        });

        Ok(renderer)
    }

    async fn ensure_gpu(&self) -> Result<(), String> {
        let needs_init = {
            let gpu = self.gpu_converter.lock().unwrap_or_else(|e| e.into_inner());
            gpu.is_none()
        };
        if needs_init {
            tracing::info!("[diag] initializing GPU converter");
            let new_gpu = GpuConvert::new().await.map_err(|e| {
                tracing::error!("[diag] GPU init failed: {e}");
                e
            })?;
            let mut gpu = self.gpu_converter.lock().unwrap_or_else(|e| e.into_inner());
            *gpu = Some(new_gpu);
        }
        Ok(())
    }

    pub fn feed_nal(&self, nal: &[u8], width: u32, height: u32, pts: u64) -> Result<(), String> {
        tracing::debug!(
            "[diag] feed_nal {}×{} pts={} len={}",
            width,
            height,
            pts,
            nal.len()
        );
        self.last_feed_ms.store(
            std::time::UNIX_EPOCH
                .elapsed()
                .unwrap_or_default()
                .as_millis() as u64,
            std::sync::atomic::Ordering::Relaxed,
        );

        #[cfg(feature = "ffmpeg")]
        {
            let mut dec = self.decoder.lock().unwrap_or_else(|e| e.into_inner());
            if dec.is_none() {
                tracing::debug!("[diag] creating decoder {}×{}", width, height);
                *dec = Some(FfmpegDecoder::new(width, height)?);
            }
            let decoder = dec.as_mut().unwrap();
            let Some(decoded) = decoder.decode(nal, pts)? else {
                tracing::debug!("[diag] feed_nal: no frame yet (decoder buffering)");
                return Ok(());
            };

            tracing::debug!(
                "[diag] feed_nal: decoded {}x{} key={}",
                decoded.width,
                decoded.height,
                decoded.is_keyframe
            );

            let frame_count = self
                .frame_count
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            if let Some(dropped) = self.frame_queue.push(decoded) {
                tracing::debug!("[diag] feed_nal: dropped frame pts={}", dropped.pts);
                self.dropped_frames
                    .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            } else {
                tracing::debug!(
                    "[diag] feed_nal: pushed to queue, depth={}",
                    self.frame_queue.len()
                );
            }

            // Emit metrics every 30 frames
            if frame_count.is_multiple_of(30) {
                let _ = self.app_handle.emit(
                    "render:metrics",
                    serde_json::json!({
                        "queue_depth": self.frame_queue.len(),
                        "dropped_frames": self.dropped_frames.load(std::sync::atomic::Ordering::Relaxed),
                        "frame_count": frame_count,
                    }),
                );
            }
        }

        #[cfg(not(feature = "ffmpeg"))]
        {
            let _ = (nal, width, height, pts);
            return Err("ffmpeg feature not enabled".into());
        }

        #[allow(unreachable_code)]
        Ok(())
    }

    /// Wait for a frame to be available in the queue.
    pub async fn wait_for_frame(&self) {
        self.frame_queue.wait_for_frame().await;
    }

    /// Drop any queued/retained frames and the pull slot so a previous
    /// session's frame cannot be shown or screenshotted.
    pub fn clear_frame(&self) {
        self.frame_queue.clear();
        *self.frame_slot.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }

    pub async fn render_frame(&self) -> Result<(), String> {
        let queue_depth = self.frame_queue.len();
        tracing::debug!("[diag] render_frame: queue_depth={}", queue_depth);

        let Some(frame) = self.frame_queue.pop_latest() else {
            tracing::debug!("[diag] render_frame: no frame available");
            return Ok(());
        };

        tracing::debug!(
            "[diag] render_frame: popped frame {}x{} key={}",
            frame.width,
            frame.height,
            frame.is_keyframe
        );

        let start = Instant::now();

        // Primary path: composite NV12 directly into the native wgpu surface
        // aligned to the DOM frame rect (Wayland: subsurface) or fitted with
        // bezel. Any failure drops to the frame:// Canvas2D fallback below.
        let presented_native = {
            let mut guard = self
                .native_surface
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            if let Some(surface) = guard.as_mut() {
                if let Some(window) = &self.native_window {
                    if let Ok(size) = window.inner_size() {
                        surface.resize(size.width, size.height);
                    }
                }
                let aligned = {
                    let rect = *self.surface_rect.lock().unwrap_or_else(|e| e.into_inner());
                    rect.and_then(|css| {
                        let scale = self
                            .native_window
                            .as_ref()
                            .and_then(|w| w.scale_factor().ok())
                            .unwrap_or(1.0);
                        let (sw, sh) = surface.size();
                        let r = surface::align_subsurface(
                            sw, sh, css.x, css.y, css.width, css.height, scale,
                        );
                        (r.width > 0 && r.height > 0).then_some(r)
                    })
                };
                match surface.present_nv12(
                    &frame.nv12_data,
                    frame.width,
                    frame.height,
                    surface::ScaleMode::Fit,
                    aligned,
                ) {
                    Ok(()) => {
                        NATIVE_SURFACE_STATUS.set(true);
                        true
                    }
                    Err(e) => {
                        tracing::warn!(
                            "[diag] native surface present failed: {e}; using frame:// fallback"
                        );
                        *guard = None;
                        NATIVE_SURFACE_STATUS.set(false);
                        false
                    }
                }
            } else {
                false
            }
        };

        let (encode_us, rgba_len) = if presented_native {
            (start.elapsed().as_micros(), 0)
        } else {
            self.ensure_gpu().await?;

            // GPU: NV12 → RGBA (fallback path only)
            let rgba = {
                let gpu = self.gpu_converter.lock().unwrap_or_else(|e| e.into_inner());
                let gpu = gpu.as_ref().ok_or("GPU converter not available")?;
                gpu.convert(&frame.nv12_data, frame.width, frame.height)?
            };

            let encode_us = start.elapsed().as_micros();
            let rgba_len = rgba.len();

            // Track C: overwrite the newest-wins slot the WebView pulls over the
            // `frame:` scheme (zero-copy move — no base64, no 8 MB JSON eval),
            // then ping with dims only. Store BEFORE the ping so the fetch
            // triggered by this ping always sees at least this frame.
            *self.frame_slot.lock().unwrap_or_else(|e| e.into_inner()) = Some(FrameSlot {
                width: frame.width,
                height: frame.height,
                rgba,
            });
            (encode_us, rgba_len)
        };

        let emit_result = self.app_handle.emit(
            "render:frame",
            serde_json::json!({
                "width": frame.width,
                "height": frame.height,
                "native_surface": presented_native,
            }),
        );
        if let Err(e) = emit_result {
            tracing::error!("[diag] render_frame: Tauri emit failed: {}", e);
        } else {
            tracing::debug!("[diag] render_frame: Tauri emit ok");
        }

        let fc = self
            .frame_count
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        if fc < 5 || fc.is_multiple_of(60) {
            tracing::info!(
                "[diag] render_frame #{fc} {}x{} rgba={}B encode={}us",
                frame.width,
                frame.height,
                rgba_len,
                encode_us,
            );
        }

        // Emit metrics
        let now_ms = std::time::UNIX_EPOCH
            .elapsed()
            .unwrap_or_default()
            .as_millis() as u64;
        let last_feed = self.last_feed_ms.load(std::sync::atomic::Ordering::Relaxed);
        let latency_ms = if last_feed > 0 {
            Some(now_ms.saturating_sub(last_feed))
        } else {
            None
        };

        let _ = self.app_handle.emit(
            "render:metrics",
            serde_json::json!({
                "encode_us": encode_us,
                "latency_ms": latency_ms,
                "width": frame.width,
                "height": frame.height,
                "queue_depth": self.frame_queue.len(),
                "dropped_frames": self.dropped_frames.load(std::sync::atomic::Ordering::Relaxed),
                "native_surface": presented_native,
            }),
        );

        Ok(())
    }

    /// Capture the raw device frame as a PNG (F4.10 capture purity).
    ///
    /// Output is exactly `frame_w × frame_h` pixels of the decoded device
    /// frame — the same frame the WebView canvas draws. The presentation
    /// (backdrop / bezel / scale, Mirror View plan F4.9/F4.10) is WebView-only
    /// CSS and must NEVER be added to this path: screenshots contain the
    /// device frame only. Pinned by `test_screenshot_png_dims_match_frame_dims`
    /// and `test_screenshot_dims_chain_nv12_to_png`.
    #[cfg(feature = "ffmpeg")]
    pub async fn screenshot(&self) -> Result<Vec<u8>, String> {
        // Frame-size PNG capture is independent of presentation: it always
        // starts from the retained decoded NV12 frame (F4.10 purity) and can
        // initialize the GPU converter lazily when the native surface path
        // skipped the fallback RGBA conversion.
        self.ensure_gpu().await?;
        let frame = self.frame_queue.peek_latest().ok_or("no frame available")?;

        // GPU: NV12 → RGBA
        let gpu = self.gpu_converter.lock().unwrap_or_else(|e| e.into_inner());
        let gpu = gpu.as_ref().ok_or("GPU converter not available")?;
        let rgba = gpu.convert(&frame.nv12_data, frame.width, frame.height)?;

        encode_rgba_png(&rgba, frame.width, frame.height)
    }
}

/// Encode a raw RGBA buffer to a PNG at exactly `width × height` pixels.
///
/// F4.10 capture purity: the PNG dimensions come from the device frame
/// dimensions passed in by `Renderer::screenshot` and nothing else — no
/// viewport, backdrop, bezel, or scale ever enters this input.
#[cfg(feature = "ffmpeg")]
fn encode_rgba_png(rgba: &[u8], width: u32, height: u32) -> Result<Vec<u8>, String> {
    use ffmpeg_next::format::Pixel;
    use ffmpeg_next::frame::Video;

    let mut rgba_frame = Video::new(Pixel::RGBA, width, height);
    let stride = rgba_frame.stride(0);
    let data = rgba_frame.data_mut(0);
    for row in 0..height as usize {
        let src_start = row * width as usize * 4;
        let dst_start = row * stride;
        let copy_len = width as usize * 4;
        if src_start + copy_len <= rgba.len() && dst_start + copy_len <= data.len() {
            data[dst_start..dst_start + copy_len]
                .copy_from_slice(&rgba[src_start..src_start + copy_len]);
        }
    }

    let codec = ffmpeg_next::codec::encoder::find_by_name("png").ok_or("PNG encoder not found")?;
    let ctx = ffmpeg_next::codec::Context::new_with_codec(codec);
    let mut enc = ctx
        .encoder()
        .video()
        .map_err(|e| format!("video encoder: {e}"))?;
    enc.set_width(width);
    enc.set_height(height);
    enc.set_format(Pixel::RGBA);
    // libavcodec (this FFmpeg: 8.1) refuses to open a video encoder without a
    // valid time_base ("The encoder timebase is not set" → EINVAL). PNG is an
    // untimed image codec, so the value never affects the output bytes or
    // dimensions. D5 defect fix: without this, screenshot() always failed here.
    enc.set_time_base((1, 1));
    let mut encoder = enc.open().map_err(|e| format!("open encoder: {e}"))?;

    let mut png_data = Vec::new();
    let mut packet = ffmpeg_next::Packet::empty();
    encoder
        .send_frame(&rgba_frame)
        .map_err(|e| format!("send_frame: {e}"))?;
    while encoder.receive_packet(&mut packet).is_ok() {
        if let Some(data) = packet.data() {
            png_data.extend_from_slice(data);
        }
    }

    Ok(png_data)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_surface_defaults_on_and_honors_opt_out() {
        assert_eq!(
            native_surface_selection(None),
            NativeSurfaceSelection::Enabled
        );
        for value in ["0", "", "false", "no", "off"] {
            assert_eq!(
                native_surface_selection(Some(value)),
                NativeSurfaceSelection::Enabled,
                "{value:?} should not disable the native surface"
            );
        }
        for value in ["1", "true", "YES", " on "] {
            assert_eq!(
                native_surface_selection(Some(value)),
                NativeSurfaceSelection::DisabledByEnv,
                "{value:?} should disable the native surface"
            );
        }
    }

    #[test]
    fn native_init_failure_keeps_frame_fallback_status() {
        let status = NativeSurfaceStatus::new();
        assert!(!status.active(), "no surface until initialized");
        assert!(!status.record_init(&Err("no adapter".into())));
        assert!(!status.active(), "init failure must report fallback");
        assert!(status.record_init(&Ok(())));
        assert!(status.active(), "successful init reports native active");
        status.set(false);
        assert!(!status.active(), "present failure must revert to fallback");
    }

    #[test]
    fn test_compute_render_rect_fit_landscape() {
        let (x, y, w, h) = compute_render_rect(1920, 1080, 1280, 720);
        assert_eq!(w, 1920);
        assert_eq!(h, 1080);
        assert_eq!(x, 0);
        assert_eq!(y, 0);
    }

    #[test]
    fn test_compute_render_rect_fit_portrait() {
        let (x, y, w, h) = compute_render_rect(800, 600, 480, 640);
        assert_eq!(h, 600);
        assert_eq!(w, 450);
        assert_eq!(x, 175);
        assert_eq!(y, 0);
    }

    #[test]
    fn test_compute_render_rect_zero_frame() {
        let (x, y, w, h) = compute_render_rect(1920, 1080, 0, 0);
        assert_eq!((x, y, w, h), (0, 0, 1920, 1080));
    }

    /// Parse (width, height) out of a PNG's IHDR chunk (always the first).
    #[cfg(feature = "ffmpeg")]
    fn png_dims(png: &[u8]) -> (u32, u32) {
        assert!(
            png.len() >= 24,
            "PNG too short for IHDR: {} bytes",
            png.len()
        );
        assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n", "not a PNG signature");
        assert_eq!(&png[12..16], b"IHDR", "first chunk must be IHDR");
        let w = u32::from_be_bytes(png[16..20].try_into().expect("width bytes"));
        let h = u32::from_be_bytes(png[20..24].try_into().expect("height bytes"));
        (w, h)
    }

    /// F4.10 capture purity: the screenshot path's PNG is exactly
    /// `frame_w × frame_h` — the device frame dimensions and nothing else.
    /// The WebView viewport (backdrop, bezel, scale) is never an input to the
    /// encoder, so presentation can never appear in a screenshot.
    #[cfg(feature = "ffmpeg")]
    #[test]
    fn test_screenshot_png_dims_match_frame_dims() {
        // Non-square on purpose: a width/height swap or padded row fails here.
        let (width, height) = (64u32, 128u32);
        let rgba = vec![0x40u8; (width * height * 4) as usize];

        let png = encode_rgba_png(&rgba, width, height).expect("png encode");

        assert_eq!(png_dims(&png), (width, height));
    }

    /// F4.10 dims chain: NV12 device frame → GPU convert → RGBA → PNG keeps
    /// `frame_w × frame_h` at every step (GPU output is exactly w*h*4, the
    /// encoder is set from the same frame w/h). Together with
    /// `test_screenshot_png_dims_match_frame_dims` this pins the argument that
    /// a screenshot can only ever be the raw device frame — presentation is
    /// applied later in WebView CSS and is never part of this path.
    #[cfg(feature = "ffmpeg")]
    #[tokio::test]
    async fn test_screenshot_dims_chain_nv12_to_png() {
        let gpu = match GpuConvert::new().await {
            Ok(gpu) => gpu,
            Err(e) => {
                eprintln!("skipping GPU dims-chain test: {e}");
                return;
            }
        };

        // Non-square on purpose: catches any w/h swap down the chain.
        let (width, height) = (64u32, 128u32);
        let mut nv12 = vec![128u8; (width * height) as usize];
        nv12.extend_from_slice(&vec![128u8; (width * height / 2) as usize]);

        let rgba = gpu.convert(&nv12, width, height).expect("gpu convert");
        assert_eq!(rgba.len(), (width * height * 4) as usize);

        let png = encode_rgba_png(&rgba, width, height).expect("png encode");
        assert_eq!(png_dims(&png), (width, height));
    }

    /// Contract parity with the frontend CSS fit engine (Mirror View D2).
    ///
    /// The WebView fits the device frame with pure CSS: viewport div as size
    /// container, frame `width: min(100cqw, calc(100cqh * r))` +
    /// `aspect-ratio: r` where `r = frame_w / frame_h`. That computes
    /// `scale = min(VW/FW, VH/FH)` and size `(FW*scale, FH*scale)` — i.e. the
    /// exact fit `compute_render_rect` produces here. This test pins the two
    /// implementations together; drift beyond 1px (Rust floors f64→u32, CSS
    /// keeps fractional px) means the touch-reference and the visual fit disagree.
    #[test]
    fn test_compute_render_rect_matches_css_fit_formula() {
        // (viewport_w, viewport_h, frame_w, frame_h): portrait frame in landscape
        // viewport, landscape frame in portrait viewport, square viewport, and
        // common device sizes.
        let cases = [
            (1200u32, 800u32, 1080u32, 1920u32),
            (800, 1200, 1920, 1080),
            (1000, 1000, 1170, 2532),
            (1920, 1080, 720, 1280),
            (640, 480, 2400, 1080),
            (3440, 1440, 1080, 1920),
        ];
        for (vw, vh, fw, fh) in cases {
            let (_, _, rw, rh) = compute_render_rect(vw, vh, fw, fh);
            // The CSS-equivalent fit formula (what aspect-ratio + cq min() yields).
            let scale = (vw as f64 / fw as f64).min(vh as f64 / fh as f64);
            let exp_w = (fw as f64 * scale) as u32;
            let exp_h = (fh as f64 * scale) as u32;
            assert!(
                (rw as i64 - exp_w as i64).abs() <= 1 && (rh as i64 - exp_h as i64).abs() <= 1,
                "fit mismatch for viewport {vw}x{vh} frame {fw}x{fh}: \
                 compute_render_rect={rw}x{rh} css_formula={exp_w}x{exp_h}"
            );
        }
    }
}
