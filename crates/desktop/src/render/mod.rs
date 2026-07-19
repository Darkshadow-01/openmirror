// RENDERING ARCHITECTURE
// ----------------------
// Frames are rendered INSIDE the WebView using <canvas> + putImageData().
// GPU-accelerated NV12 → RGBA conversion via wgpu compute shader.
// No JPEG encoding — raw RGBA sent to frontend.
//
// DO NOT add: "transparent: true" to tauri.conf.json
// DO NOT add: wgpu::Surface::new() on the Tauri window
//
// The only rendering path is:
//   H.264 → ffmpeg decode → NV12 → wgpu compute shader → RGBA → Tauri event → <canvas>

mod decoder;
mod frame_queue;
pub mod gpu_convert;

pub use frame_queue::FrameQueue;

use decoder::FfmpegDecoder;
use gpu_convert::GpuConvert;
use std::sync::Arc;
use std::time::Instant;
use tauri::{AppHandle, Emitter};

const FRAME_QUEUE_CAPACITY: usize = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScaleMode {
    Fit,
}

/// Compute letterboxed render rectangle within a viewport.
/// ponytail: rotation support deferred — only Fit mode with no rotation.
pub fn compute_render_rect(
    viewport_w: u32,
    viewport_h: u32,
    frame_w: u32,
    frame_h: u32,
    scale: ScaleMode,
) -> (i32, i32, u32, u32) {
    if frame_w == 0 || frame_h == 0 {
        return (0, 0, viewport_w, viewport_h);
    }

    let (rw, rh) = match scale {
        ScaleMode::Fit => {
            let aspect = frame_w as f64 / frame_h as f64;
            let vp_aspect = viewport_w as f64 / viewport_h as f64;
            if vp_aspect > aspect {
                let rh = viewport_h;
                let rw = (rh as f64 * aspect) as u32;
                (rw, rh)
            } else {
                let rw = viewport_w;
                let rh = (rw as f64 / aspect) as u32;
                (rw, rh)
            }
        }
    };

    let x = (viewport_w.saturating_sub(rw) / 2) as i32;
    let y = (viewport_h.saturating_sub(rh) / 2) as i32;
    (x, y, rw, rh)
}

pub struct Renderer {
    decoder: std::sync::Mutex<Option<FfmpegDecoder>>,
    gpu_converter: std::sync::Mutex<Option<GpuConvert>>,
    frame_queue: Arc<FrameQueue>,
    app_handle: AppHandle,
    dropped_frames: std::sync::atomic::AtomicU64,
    frame_count: std::sync::atomic::AtomicU64,
    last_feed_ms: std::sync::atomic::AtomicU64,
}

impl Renderer {
    pub async fn new(app_handle: AppHandle) -> Result<Arc<Self>, String> {
        // ponytail: GPU converter init deferred to first frame — avoids blocking app startup
        let renderer = Arc::new(Self {
            decoder: std::sync::Mutex::new(None),
            gpu_converter: std::sync::Mutex::new(None),
            frame_queue: Arc::new(FrameQueue::new(FRAME_QUEUE_CAPACITY)),
            app_handle,
            dropped_frames: std::sync::atomic::AtomicU64::new(0),
            frame_count: std::sync::atomic::AtomicU64::new(0),
            last_feed_ms: std::sync::atomic::AtomicU64::new(0),
        });

        Ok(renderer)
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
        let mut dec = self.decoder.lock().unwrap();
        if dec.is_none() {
            tracing::debug!("[diag] creating decoder {}×{}", width, height);
            *dec = Some(FfmpegDecoder::new(width, height)?);
        }
        let decoder = dec.as_mut().unwrap();
        let decoded = decoder.decode(nal, pts)?;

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
            tracing::debug!("[diag] feed_nal: pushed to queue, depth={}", self.frame_queue.len());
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

        Ok(())
    }

    /// Wait for a frame to be available in the queue.
    pub async fn wait_for_frame(&self) {
        self.frame_queue.wait_for_frame().await;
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

        // Ensure GPU converter is initialized (lazy init) — drop lock before await
        {
            let needs_init = {
                let gpu = self.gpu_converter.lock().unwrap();
                gpu.is_none()
            };
            if needs_init {
                tracing::info!("[diag] render_frame: initializing GPU converter");
                let new_gpu = GpuConvert::new().await.map_err(|e| {
                    tracing::error!("[diag] GPU init failed: {e}");
                    e
                })?;
                let mut gpu = self.gpu_converter.lock().unwrap();
                *gpu = Some(new_gpu);
            }
        }

        // GPU: NV12 → RGBA
        let rgba = {
            let gpu = self.gpu_converter.lock().unwrap();
            let gpu = gpu.as_ref().ok_or("GPU converter not available")?;
            gpu.convert(&frame.nv12_data, frame.width, frame.height)?
        };

        let encode_us = start.elapsed().as_micros();

        // Base64 encode RGBA for Tauri event
        let b64 = base64::Engine::encode(&base64::engine::general_purpose::STANDARD, &rgba);

        let emit_result = self.app_handle.emit(
            "render:frame",
            serde_json::json!({
                "width": frame.width,
                "height": frame.height,
                "rgba": b64,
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
                rgba.len(),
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
            }),
        );

        Ok(())
    }

    pub async fn screenshot(&self) -> Result<Vec<u8>, String> {
        let frame = self.frame_queue.peek_latest().ok_or("no frame available")?;

        // GPU: NV12 → RGBA
        let gpu = self.gpu_converter.lock().unwrap();
        let gpu = gpu.as_ref().ok_or("GPU converter not available")?;
        let rgba = gpu.convert(&frame.nv12_data, frame.width, frame.height)?;

        // Convert RGBA to PNG using ffmpeg
        use ffmpeg_next::format::Pixel;
        use ffmpeg_next::frame::Video;

        let mut rgba_frame = Video::new(Pixel::RGBA, frame.width, frame.height);
        let stride = rgba_frame.stride(0);
        let data = rgba_frame.data_mut(0);
        for row in 0..frame.height as usize {
            let src_start = row * frame.width as usize * 4;
            let dst_start = row * stride;
            let copy_len = frame.width as usize * 4;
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
        enc.set_width(frame.width);
        enc.set_height(frame.height);
        enc.set_format(Pixel::RGBA);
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
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_compute_render_rect_fit_landscape() {
        let (x, y, w, h) = compute_render_rect(1920, 1080, 1280, 720, ScaleMode::Fit);
        assert_eq!(w, 1920);
        assert_eq!(h, 1080);
        assert_eq!(x, 0);
        assert_eq!(y, 0);
    }

    #[test]
    fn test_compute_render_rect_fit_portrait() {
        let (x, y, w, h) = compute_render_rect(800, 600, 480, 640, ScaleMode::Fit);
        assert_eq!(h, 600);
        assert_eq!(w, 450);
        assert_eq!(x, 175);
        assert_eq!(y, 0);
    }

    #[test]
    fn test_compute_render_rect_zero_frame() {
        let (x, y, w, h) = compute_render_rect(1920, 1080, 0, 0, ScaleMode::Fit);
        assert_eq!((x, y, w, h), (0, 0, 1920, 1080));
    }
}
