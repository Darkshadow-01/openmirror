// Latency bench harness — render-stage components (Mirror_View_Plan U3 / M10).
//
// Measures what the desktop render path pays per frame off the queue, using
// the real product functions:
//   - `GpuConvert::convert`      — wgpu NV12→RGBA compute + readback
//                                  (budget row "GPU upload + render", 3 ms);
//                                  the default `frame://` fallback host leg
//   - `GpuConvert::cpu_convert`  — software NV12→RGBA fallback (used when no
//                                  wgpu adapter is available)
//   - `SurfaceCompositor`        — native NV12→surface composite (offscreen)
//   - `FrameQueue` push/pop       — queue overhead of the ffmpeg feed path
//
// Track C removed the base64/JSON `render:frame` payload: the event is now a
// dims-only ping and the WebView pulls the RGBA bytes from the in-memory slot
// over the `frame:` scheme, so there is no base64 row to measure.
//
// NOT measured here: H.264 decode (ffmpeg feature + real bitstream), the
// Tauri emit and WebView canvas draw (needs a live display), and every
// device-side stage — see docs/compatibility.md for status per stage.
// A missing GPU adapter, or a convert that fails (e.g. a software adapter
// on a runner), prints SKIPPED, not a failure.
//
// Usage:
//   cargo bench -p openmirror-desktop --bench latency             # full
//   cargo bench -p openmirror-desktop --bench latency -- --quick  # quick (local — CI runs the core bench only)

use std::sync::Arc;
use std::time::{Duration, Instant};

use openmirror_desktop::gpu_convert::{self, GpuConvert};
use openmirror_desktop::surface::{self, ScaleMode, SurfaceCompositor};
use openmirror_desktop::{DecodedFrame, FrameQueue};

const WIDTH: u32 = 1920;
const HEIGHT: u32 = 1080;

#[derive(Clone, Copy)]
struct Stats {
    n: usize,
    min: f64,
    p50: f64,
    p95: f64,
    max: f64,
}

/// Sample stats in milliseconds; percentiles take the sorted sample at
/// index `round((n-1) * p)` — not strict nearest-rank, but applied
/// identically to every table, so the bias is immaterial across rows.
fn stats(samples: &[f64]) -> Stats {
    assert!(!samples.is_empty(), "no samples collected");
    let mut sorted = samples.to_vec();
    sorted.sort_by(|a, b| a.partial_cmp(b).expect("NaN sample"));
    let at = |p: f64| {
        let idx = ((p * (sorted.len() - 1) as f64).round() as usize).min(sorted.len() - 1);
        sorted[idx]
    };
    Stats {
        n: sorted.len(),
        min: sorted[0],
        p50: at(0.5),
        p95: at(0.95),
        max: sorted[sorted.len() - 1],
    }
}

struct Row {
    stage: &'static str,
    payload: &'static str,
    stats: Stats,
}

fn run_sync(n: usize, warmup: usize, mut op: impl FnMut() -> Duration) -> Vec<f64> {
    for _ in 0..warmup {
        op();
    }
    (0..n).map(|_| op().as_secs_f64() * 1000.0).collect()
}

/// Warm up, then time `n` NV12→RGBA converts. A convert failure is
/// returned, never panicked on: a machine or runner that only gets a
/// software/fallback adapter should SKIP this stage, not crash the bench.
fn convert_samples(
    gpu: &GpuConvert,
    nv12: &[u8],
    n: usize,
    warmup: usize,
) -> Result<Vec<f64>, String> {
    for _ in 0..warmup {
        gpu.convert(nv12, WIDTH, HEIGHT)?;
    }
    let mut samples = Vec::with_capacity(n);
    for _ in 0..n {
        let t = Instant::now();
        let rgba = gpu.convert(nv12, WIDTH, HEIGHT)?;
        std::hint::black_box(&rgba);
        samples.push(t.elapsed().as_secs_f64() * 1000.0);
    }
    Ok(samples)
}

fn env_line() -> String {
    let cpu = std::fs::read_to_string("/proc/cpuinfo")
        .ok()
        .and_then(|s| {
            s.lines()
                .find(|l| l.starts_with("model name"))
                .map(|l| l.split(':').nth(1).unwrap_or("").trim().to_string())
        })
        .unwrap_or_else(|| "unknown CPU".to_string());
    let cores = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(0);
    format!(
        "{} {} ({cores} cores) | {} | power: {} | loadavg: {}",
        std::env::consts::OS,
        cpu,
        std::env::consts::ARCH,
        power_state(),
        loadavg()
    )
}

/// AC vs battery from sysfs — the dominant run-to-run variable on a
/// laptop-class host. Supply names differ per machine (`AC`, `AC0`); if
/// none is present (desktop box, CI runner), report that honestly rather
/// than guessing.
fn power_state() -> String {
    for name in ["AC", "AC0"] {
        if let Ok(v) = std::fs::read_to_string(format!("/sys/class/power_supply/{name}/online")) {
            return match v.trim() {
                "1" => "AC".to_string(),
                "0" => "battery".to_string(),
                other => format!("unknown ({other})"),
            };
        }
    }
    "unknown (no AC entry)".to_string()
}

/// 1/5/15-minute load averages, straight from `/proc/loadavg` so the run's
/// host load is reproducible from the bench output itself.
fn loadavg() -> String {
    std::fs::read_to_string("/proc/loadavg")
        .ok()
        .map(|s| {
            let parts: Vec<&str> = s.split_whitespace().take(3).collect();
            if parts.len() == 3 {
                parts.join(" ")
            } else {
                "unknown".to_string()
            }
        })
        .unwrap_or_else(|| "unknown".to_string())
}

/// (VmRSS, VmHWM) in kB from /proc/self/status; None off Linux.
fn process_rss_kb() -> Option<(u64, u64)> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    let read = |key: &str| {
        status
            .lines()
            .find(|l| l.starts_with(key))
            .and_then(|l| l.split_whitespace().nth(1))
            .and_then(|v| v.parse::<u64>().ok())
    };
    Some((read("VmRSS:")?, read("VmHWM:")?))
}

fn main() {
    let quick = std::env::args().any(|a| a == "--quick");
    let (n_sync, n_gpu) = if quick { (100, 30) } else { (2000, 200) };
    let warmup = if quick { 10 } else { 50 };
    println!(
        "openmirror-desktop render-stage latency bench — mode={}",
        if quick { "quick" } else { "full" }
    );
    println!("environment: {}", env_line());
    let rss_start = process_rss_kb();
    if let Some((rss, hwm)) = rss_start {
        println!("process RSS before stages: VmRSS={rss} kB VmHWM={hwm} kB");
    }
    let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
    // Adapter identity — the gpu_convert number is only interpretable with it
    // (same request options as `GpuConvert::new`).
    let adapter_info = rt.block_on(async {
        let instance = wgpu::Instance::default();
        instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                compatible_surface: None,
                force_fallback_adapter: false,
            })
            .await
            .map(|a| a.get_info())
    });
    match &adapter_info {
        Some(i) => println!(
            "gpu adapter: {} ({:?}, {:?})",
            i.name, i.device_type, i.backend
        ),
        None => println!("gpu adapter: none"),
    }
    println!();
    println!(
        "frame: {WIDTH}×{HEIGHT} (NV12 {} B → RGBA {} B)",
        WIDTH * HEIGHT * 3 / 2,
        WIDTH * HEIGHT * 4
    );
    println!();

    let mut rows: Vec<Row> = Vec::new();

    // --- wgpu NV12→RGBA convert (GPU upload + render, core of) ------------
    let nv12: Vec<u8> = vec![128u8; (WIDTH * HEIGHT * 3 / 2) as usize];
    match rt.block_on(GpuConvert::new()) {
        Err(e) => println!("gpu_convert … SKIPPED (no wgpu adapter: {e})"),
        Ok(gpu) => {
            print!("gpu_convert … ");
            match convert_samples(&gpu, &nv12, n_gpu, warmup.min(5)) {
                Err(e) => println!("SKIPPED (convert failed: {e})"),
                Ok(samples) => {
                    println!("{n_gpu} samples");
                    rows.push(Row {
                        stage: "gpu_convert_nv12_to_rgba",
                        payload: "1080p NV12 → RGBA8 + readback",
                        stats: stats(&samples),
                    });
                }
            }
        }
    }

    // --- native surface composite (offscreen, upload + render + GPU wait) --
    match rt.block_on(SurfaceCompositor::new()) {
        Err(e) => println!("surface_composite_nv12 … SKIPPED ({e})"),
        Ok(mut comp) => {
            let result = (|| -> Result<Stats, String> {
                let target = comp.create_target(WIDTH, HEIGHT)?;
                let view = target.create_view(&wgpu::TextureViewDescriptor::default());
                let layout = surface::compute_surface_layout(
                    WIDTH,
                    HEIGHT,
                    WIDTH,
                    HEIGHT,
                    ScaleMode::Fit,
                    surface::BEZEL_PX,
                );
                let step = |comp: &mut SurfaceCompositor| -> Result<Duration, String> {
                    let t = Instant::now();
                    let cmd = comp.composite_into(
                        &view,
                        (WIDTH, HEIGHT),
                        layout,
                        &nv12,
                        (WIDTH, HEIGHT),
                    )?;
                    comp.submit(cmd);
                    comp.wait();
                    Ok(t.elapsed())
                };
                for _ in 0..warmup.min(5) {
                    step(&mut comp)?;
                }
                let mut samples = Vec::with_capacity(n_gpu);
                for _ in 0..n_gpu {
                    samples.push(step(&mut comp)?.as_secs_f64() * 1000.0);
                }
                Ok(stats(&samples))
            })();
            match result {
                Err(e) => println!("surface_composite_nv12 … SKIPPED ({e})"),
                Ok(s) => {
                    println!("surface_composite_nv12 … {n_gpu} samples");
                    rows.push(Row {
                        stage: "surface_composite_nv12",
                        payload:
                            "1080p NV12 upload → GPU composite → GPU wait (offscreen, no present)",
                        stats: s,
                    });
                }
            }
        }
    }

    // --- software NV12→RGBA fallback (no wgpu adapter) ---------------------
    let samples = run_sync(n_sync, warmup, || {
        let t = Instant::now();
        let rgba = gpu_convert::cpu_convert(&nv12, WIDTH, HEIGHT).expect("cpu convert");
        std::hint::black_box(&rgba);
        t.elapsed()
    });
    rows.push(Row {
        stage: "cpu_convert_nv12_to_rgba",
        payload: "1080p NV12 → RGBA8 (std threads, no GPU)",
        stats: stats(&samples),
    });

    // --- frame queue push/pop (ffmpeg feed path overhead) -----------------
    // The frame handle is reused across iterations (pop returns it), so the
    // timed region is the product's lock + deque work with a moved Vec —
    // no pixel copy the product doesn't do.
    let queue = FrameQueue::new(4);
    let mut i = 0u64;
    // Held in an Option so ownership moves into `push` and back out of
    // `pop_latest` — no pixel copy inside the timed region.
    let mut frame = Some(DecodedFrame {
        pts: 0,
        width: WIDTH,
        height: HEIGHT,
        nv12_data: Arc::new(nv12),
        is_keyframe: false,
    });
    let samples = run_sync(n_sync, warmup, || {
        i += 1;
        let mut f = frame.take().expect("frame in flight");
        f.pts = i;
        f.is_keyframe = i.is_multiple_of(30);
        let t = Instant::now();
        let _dropped = queue.push(f);
        frame = queue.pop_latest();
        t.elapsed()
    });
    rows.push(Row {
        stage: "frame_queue_push_pop",
        payload: "1080p frame handle (no pixel copy)",
        stats: stats(&samples),
    });

    // --- the table ---------------------------------------------------------
    println!();
    println!("| Stage (measured) | Payload | n | min (ms) | P50 (ms) | P95 (ms) | max (ms) |");
    println!("|---|---|---:|---:|---:|---:|---:|");
    for r in &rows {
        println!(
            "| {} | {} | {} | {:.3} | {:.3} | {:.3} | {:.3} |",
            r.stage, r.payload, r.stats.n, r.stats.min, r.stats.p50, r.stats.p95, r.stats.max
        );
    }
    println!();
    if let (Some((rss0, hwm0)), Some((rss1, hwm1))) = (rss_start, process_rss_kb()) {
        println!(
            "process RSS after stages: VmRSS={rss1} kB VmHWM={hwm1} kB \
             (delta VmRSS={} kB, start HWM={hwm0} kB; bench process only — \
             full Tauri/WebView app RSS is pending display measurement)",
            rss1 as i64 - rss0 as i64
        );
    } else {
        println!("process RSS: SKIPPED (no /proc/self/status)");
    }
}
