// RENDERING ARCHITECTURE
// ----------------------
// Frames are rendered INSIDE the WebView using <canvas> + drawImage().
// WGPU/native-window rendering is NOT used — it requires transparent
// top-level windows which break on Wayland (Error 71 protocol error).
//
// DO NOT add: "transparent: true" to tauri.conf.json
// DO NOT add: body { background: transparent } for rendering
// DO NOT add: wgpu::Surface::new() on the Tauri window
//
// The only rendering path is:
//   H.264 → ffmpeg decode → NV12 → ffmpeg JPEG encode → Tauri event → <canvas>

mod decoder;
mod frame_queue;
mod jpeg_encoder;

pub use frame_queue::FrameQueue;

use decoder::FfmpegDecoder;
use jpeg_encoder::JpegEncoder;
use std::sync::Arc;
use std::time::Instant;
use tauri::{AppHandle, Emitter};

const FRAME_QUEUE_CAPACITY: usize = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(dead_code)]
pub enum ScaleMode {
    Fit,
    Native,
    Integer,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(dead_code)]
pub enum Rotation {
    Deg0,
    Deg90,
    Deg180,
    Deg270,
}

/// Compute letterboxed render rectangle within a viewport.
pub fn compute_render_rect(
    viewport_w: u32,
    viewport_h: u32,
    frame_w: u32,
    frame_h: u32,
    scale: ScaleMode,
    rotation: Rotation,
) -> (i32, i32, u32, u32) {
    let (fw, fh) = match rotation {
        Rotation::Deg0 | Rotation::Deg180 => (frame_w, frame_h),
        Rotation::Deg90 | Rotation::Deg270 => (frame_h, frame_w),
    };

    if fw == 0 || fh == 0 {
        return (0, 0, viewport_w, viewport_h);
    }

    let (rw, rh) = match scale {
        ScaleMode::Fit => {
            let aspect = fw as f64 / fh as f64;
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
        ScaleMode::Native => (fw, fh),
        ScaleMode::Integer => {
            let scale_x = viewport_w / fw;
            let scale_y = viewport_h / fh;
            let s = scale_x.min(scale_y).max(1);
            (fw * s, fh * s)
        }
    };

    let x = (viewport_w.saturating_sub(rw) / 2) as i32;
    let y = (viewport_h.saturating_sub(rh) / 2) as i32;
    (x, y, rw, rh)
}

pub struct Renderer {
    decoder: std::sync::Mutex<Option<FfmpegDecoder>>,
    jpeg_encoder: tokio::sync::Mutex<Option<JpegEncoder>>,
    frame_queue: Arc<FrameQueue>,
    app_handle: AppHandle,
    dropped_frames: std::sync::atomic::AtomicU64,
    frame_count: std::sync::atomic::AtomicU64,
    last_feed_ms: std::sync::atomic::AtomicU64,
}

impl Renderer {
    pub async fn new(app_handle: AppHandle) -> Result<Arc<Self>, String> {
        let renderer = Arc::new(Self {
            decoder: std::sync::Mutex::new(None),
            jpeg_encoder: tokio::sync::Mutex::new(None),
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

        let frame_count = self
            .frame_count
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        if let Some(dropped) = self.frame_queue.push(decoded) {
            let _ = dropped;
            self.dropped_frames
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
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

    pub async fn render_frame(&self) -> Result<(), String> {
        let Some(frame) = self.frame_queue.pop_latest() else {
            return Ok(());
        };

        let start = Instant::now();

        // Encode NV12 → JPEG (recreate encoder if dimensions change)
        let mut enc = self.jpeg_encoder.lock().await;
        let needs_recreate = match enc.as_ref() {
            Some(e) => e.width() != frame.width || e.height() != frame.height,
            None => true,
        };
        if needs_recreate {
            *enc = Some(JpegEncoder::new(frame.width, frame.height, 80)?);
        }
        let encoder = enc.as_mut().unwrap();

        let jpeg_bytes = encoder.encode(&frame.nv12_data, frame.width, frame.height)?;
        let b64 = base64::Engine::encode(&base64::engine::general_purpose::STANDARD, &jpeg_bytes);

        let encode_us = start.elapsed().as_micros();

        let _ = self.app_handle.emit(
            "render:frame",
            serde_json::json!({
                "width": frame.width,
                "height": frame.height,
                "jpeg": b64,
            }),
        );

        let fc = self
            .frame_count
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        if fc < 5 || fc.is_multiple_of(60) {
            tracing::info!(
                "[diag] render_frame #{fc} {}x{} jpeg={}B encode={}us",
                frame.width,
                frame.height,
                jpeg_bytes.len(),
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

    #[allow(dead_code)]
    pub fn frame_queue(&self) -> Arc<FrameQueue> {
        self.frame_queue.clone()
    }
}
