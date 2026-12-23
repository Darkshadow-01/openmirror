// GPU-accelerated NV12 → RGBA conversion via wgpu compute shader.
//
// Runs offscreen — no window surface required, so Wayland-compatible.
// `cpu_convert` is the software fallback for hosts with no usable adapter.

/// WGSL compute shader: converts NV12 (Y plane + interleaved UV plane) to RGBA8.
/// Input planes are packed as u32 arrays (4 bytes per element).
const NV12_TO_RGBA_WGSL: &str = r#"
@group(0) @binding(0) var<storage, read> y_plane: array<u32>;
@group(0) @binding(1) var<storage, read> uv_plane: array<u32>;
@group(0) @binding(2) var<storage, read_write> rgba: array<u32>;
@group(0) @binding(3) var<uniform> dims: vec2<u32>;

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
    let px = gid.x;
    let py = gid.y;
    let w = dims.x;
    let h = dims.y;
    if (px >= w || py >= h) { return; }

    // Read Y value
    let y_idx = py * w + px;
    let y_word = y_plane[y_idx / 4u];
    let y_shift = (y_idx % 4u) * 8u;
    let y_val = f32((y_word >> y_shift) & 0xFFu) / 255.0;

    // Read U, V values
    let uv_x = (px / 2u) * 2u;
    let uv_row = py / 2u;
    let uv_idx = uv_row * w + uv_x;
    let uv_word = uv_plane[uv_idx / 4u];
    let uv_shift = (uv_idx % 4u) * 8u;
    let u_val = f32((uv_word >> uv_shift) & 0xFFu) / 255.0 - 0.5;
    let v_val = f32((uv_word >> (uv_shift + 8u)) & 0xFFu) / 255.0 - 0.5;

    // BT.601 YUV → RGB
    let r = clamp(y_val + 1.402 * v_val, 0.0, 1.0);
    let g = clamp(y_val - 0.344136 * u_val - 0.714136 * v_val, 0.0, 1.0);
    let b = clamp(y_val + 1.772 * u_val, 0.0, 1.0);

    let ri = u32(r * 255.0);
    let gi = u32(g * 255.0);
    let bi = u32(b * 255.0);
    let pixel = ri | (gi << 8u) | (bi << 16u) | (0xFFu << 24u);
    // Output is ONE u32 per pixel (w*h*4 bytes = w*h elements) — unlike the
    // packed input planes, no /4 packing here. The old `/4u` made every 4
    // threads race-write one slot: real-device frames rendered as 4 tiled
    // mini-screens in the top quarter (device test 2026-10-11).
    rgba[py * w + px] = pixel;
}
"#;

/// GPU pipeline for NV12 → RGBA conversion.
pub struct GpuConvert {
    device: wgpu::Device,
    queue: wgpu::Queue,
    pipeline: wgpu::ComputePipeline,
    bind_group_layout: wgpu::BindGroupLayout,
    /// Persistent per-size buffers (planes, output, staging, bind group).
    /// Recreated only when the frame size changes (device rotation); the
    /// per-frame path just re-uploads the planes. Allocating ~25MB of
    /// buffers per frame measured ~15ms of pure driver overhead on the
    /// device test rig (2026-10-11 latency investigation).
    cached: std::sync::Mutex<Option<CachedConvert>>,
}

/// Buffers + bind group for one frame size. Lives across frames.
struct CachedConvert {
    width: u32,
    height: u32,
    y_buf: wgpu::Buffer,
    uv_buf: wgpu::Buffer,
    rgba_buf: wgpu::Buffer,
    dims_buf: wgpu::Buffer,
    staging_buf: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
}

impl CachedConvert {
    fn create(
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        width: u32,
        height: u32,
    ) -> Self {
        let y_size = (width * height) as usize;
        let uv_size = (width * height / 2) as usize;
        let rgba_size = (width * height * 4) as usize;
        let mk = |label: &str, size: usize, usage: wgpu::BufferUsages| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: size as u64,
                usage,
                mapped_at_creation: false,
            })
        };
        let y_buf = mk(
            "y_plane",
            y_size,
            wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        );
        let uv_buf = mk(
            "uv_plane",
            uv_size,
            wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        );
        let rgba_buf = mk(
            "rgba_output",
            rgba_size,
            wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
        );
        let dims_buf = mk(
            "dims",
            8,
            wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        );
        let staging_buf = mk(
            "staging",
            rgba_size,
            wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        );
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("nv12_bind_group"),
            layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: y_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: uv_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: rgba_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: dims_buf.as_entire_binding(),
                },
            ],
        });
        Self {
            width,
            height,
            y_buf,
            uv_buf,
            rgba_buf,
            dims_buf,
            staging_buf,
            bind_group,
        }
    }
}

/// Software NV12 → RGBA8 fallback for hosts where wgpu cannot produce an
/// adapter (VMs, remote desktops, broken drivers) — without it the `frame://`
/// canvas path would paint nothing at all. Same BT.601 full-range math as the
/// compute shader (parity pinned by `test_cpu_convert_matches_gpu`), split
/// across the available cores because one core cannot keep up with 30 fps.
pub fn cpu_convert(nv12: &[u8], width: u32, height: u32) -> Result<Vec<u8>, String> {
    let w = width as usize;
    let h = height as usize;
    if w == 0 || h == 0 {
        return Err("zero frame size".into());
    }
    // The 2x2 chroma grid has no valid sample for an odd edge column/row.
    if !w.is_multiple_of(2) || !h.is_multiple_of(2) {
        return Err(format!("odd frame size {w}x{h} unsupported"));
    }
    let y_size = w * h;
    let uv_size = w * h / 2;
    if nv12.len() < y_size + uv_size {
        return Err(format!(
            "nv12 buffer too small: {} < {}",
            nv12.len(),
            y_size + uv_size
        ));
    }
    let (y_plane, uv_plane) = nv12.split_at(y_size);

    let mut out = vec![0u8; y_size * 4];
    let threads = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1)
        .min(h);
    let rows_per = h.div_ceil(threads);
    std::thread::scope(|scope| {
        for (chunk_idx, chunk) in out.chunks_mut(rows_per * w * 4).enumerate() {
            let row0 = chunk_idx * rows_per;
            scope.spawn(move || {
                for (r, row_out) in chunk.chunks_mut(w * 4).enumerate() {
                    let row = row0 + r;
                    let uv_row = (row / 2) * w;
                    let y_row = row * w;
                    for col in 0..w {
                        let y = y_plane[y_row + col] as f32;
                        let u = uv_plane[uv_row + (col & !1)] as f32 - 127.5;
                        let v = uv_plane[uv_row + (col & !1) + 1] as f32 - 127.5;
                        let px = &mut row_out[col * 4..col * 4 + 4];
                        px[0] = (y + 1.402 * v).clamp(0.0, 255.0) as u8;
                        px[1] = (y - 0.344_136 * u - 0.714_136 * v).clamp(0.0, 255.0) as u8;
                        px[2] = (y + 1.772 * u).clamp(0.0, 255.0) as u8;
                        px[3] = 255;
                    }
                }
            });
        }
    });
    Ok(out)
}

impl GpuConvert {
    pub async fn new() -> Result<Self, String> {
        let instance = wgpu::Instance::default();
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                compatible_surface: None,
                force_fallback_adapter: false,
            })
            .await
            .ok_or("wgpu: no adapter found")?;

        let (device, queue) = adapter
            .request_device(
                &wgpu::DeviceDescriptor {
                    label: Some("nv12_converter"),
                    required_features: wgpu::Features::empty(),
                    required_limits: wgpu::Limits::default(),
                    ..Default::default()
                },
                None,
            )
            .await
            .map_err(|e| format!("wgpu: device request failed: {e}"))?;

        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("nv12_to_rgba"),
            source: wgpu::ShaderSource::Wgsl(NV12_TO_RGBA_WGSL.into()),
        });

        let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("nv12_layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: false },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("nv12_pipeline_layout"),
            bind_group_layouts: &[&bind_group_layout],
            push_constant_ranges: &[],
        });

        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("nv12_to_rgba_pipeline"),
            layout: Some(&pipeline_layout),
            module: &module,
            entry_point: Some("main"),
            compilation_options: Default::default(),
            cache: None,
        });

        Ok(Self {
            device,
            queue,
            pipeline,
            bind_group_layout,
            cached: std::sync::Mutex::new(None),
        })
    }

    /// Convert NV12 data to RGBA8. Returns rgba bytes (width * height * 4).
    /// Width must be a multiple of 4 (shader reads planes as u32 words).
    pub fn convert(&self, nv12: &[u8], width: u32, height: u32) -> Result<Vec<u8>, String> {
        if !width.is_multiple_of(4) {
            return Err("width must be a multiple of 4 for GPU path".into());
        }

        let y_size = (width * height) as usize;
        let uv_size = (width * height / 2) as usize;
        if nv12.len() < y_size + uv_size {
            return Err(format!(
                "nv12 buffer too small: {} < {}",
                nv12.len(),
                y_size + uv_size
            ));
        }
        // The shader views the planes as `array<u32>` and extracts bytes via
        // word+shift — a raw little-endian byte view. Upload the NV12 bytes
        // as-is: a CPU-side u32 repack produces a byte-identical layout, and
        // the extra copy measured ~110ms/frame on the device test rig
        // (2026-10-11 latency investigation).
        if !y_size.is_multiple_of(4) || !uv_size.is_multiple_of(4) {
            return Err("plane sizes must be a multiple of 4".into());
        }

        // Reuse the per-size buffers when the frame size is unchanged;
        // recreate on rotation. Planes + dims are re-uploaded per frame.
        let rgba_size = (width * height * 4) as usize;
        let mut cache = self.cached.lock().unwrap_or_else(|e| e.into_inner());
        let stale = !matches!(
            cache.as_ref(),
            Some(c) if c.width == width && c.height == height
        );
        if stale {
            *cache = Some(CachedConvert::create(
                &self.device,
                &self.bind_group_layout,
                width,
                height,
            ));
        }
        let bufs = cache.as_ref().expect("cache populated above");

        self.queue.write_buffer(&bufs.y_buf, 0, &nv12[..y_size]);
        self.queue
            .write_buffer(&bufs.uv_buf, 0, &nv12[y_size..y_size + uv_size]);
        self.queue
            .write_buffer(&bufs.dims_buf, 0, bytemuck::bytes_of(&[width, height]));

        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("nv12_encode"),
            });

        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("nv12_pass"),
                ..Default::default()
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &bufs.bind_group, &[]);
            let workgroups_x = width.div_ceil(8);
            let workgroups_y = height.div_ceil(8);
            pass.dispatch_workgroups(workgroups_x, workgroups_y, 1);
        }

        encoder.copy_buffer_to_buffer(&bufs.rgba_buf, 0, &bufs.staging_buf, 0, rgba_size as u64);

        self.queue.submit(std::iter::once(encoder.finish()));

        let slice = bufs.staging_buf.slice(..);
        let (sender, receiver) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |result| {
            sender.send(result).ok();
        });
        self.device.poll(wgpu::Maintain::Wait);

        receiver
            .recv()
            .map_err(|_| "wgpu: map channel closed")?
            .map_err(|e| format!("wgpu: map failed: {e}"))?;

        let data = slice.get_mapped_range();
        let rgba = data.to_vec();
        drop(data);
        bufs.staging_buf.unmap();

        Ok(rgba)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn test_gpu_convert_basic() {
        let gpu = match GpuConvert::new().await {
            Ok(g) => g,
            Err(e) => {
                eprintln!("skipping GPU test: {e}");
                return;
            }
        };

        // 8x2 = 16 Y bytes, 8 UV bytes. Width multiple of 4.
        let width = 8u32;
        let height = 2u32;
        let mut nv12 = vec![128u8; (width * height) as usize];
        nv12.extend_from_slice(&vec![128u8; (width * height / 2) as usize]);

        let rgba = gpu.convert(&nv12, width, height).unwrap();
        assert_eq!(rgba.len(), (width * height * 4) as usize);

        // Y=128, U=128 (neutral 0), V=128 (neutral 0) → gray ≈ 128
        let r = rgba[0];
        let g = rgba[1];
        let b = rgba[2];
        let a = rgba[3];
        assert_eq!(a, 255);
        assert!((120..=136).contains(&r), "r={r}");
        assert!((120..=136).contains(&g), "g={g}");
        assert!((120..=136).contains(&b), "b={b}");
    }

    // The CPU converter is the transparent software fallback for hosts with no
    // usable wgpu adapter (VM / remote desktop / broken driver). It has no GPU
    // dependency, so these tests always run.

    #[test]
    fn test_cpu_convert_gray_and_pixel_positions() {
        // Same Y ramp as the GPU position test: with neutral chroma R == Y,
        // so this pins both the channel math and every pixel's position.
        let width = 8u32;
        let height = 2u32;
        let mut nv12 = Vec::new();
        for row in 0..height {
            for col in 0..width {
                nv12.push((col * 16 + row * 2) as u8);
            }
        }
        nv12.extend_from_slice(&vec![128u8; (width * height / 2) as usize]);

        let rgba = cpu_convert(&nv12, width, height).unwrap();
        assert_eq!(rgba.len(), (width * height * 4) as usize);
        for row in 0..height {
            for col in 0..width {
                let expected = (col * 16 + row * 2) as i32;
                let px = ((row * width + col) as usize) * 4;
                assert_eq!(rgba[px + 3], 255, "alpha must be opaque");
                let r = rgba[px] as i32;
                assert!(
                    (r - expected).abs() <= 1,
                    "pixel ({col},{row}): r={r}, expected ≈{expected}"
                );
            }
        }
    }

    #[test]
    fn test_cpu_convert_rejects_bad_input() {
        // Too small for its claimed size.
        assert!(cpu_convert(&[0u8; 16], 8, 2).is_err());
        // Odd dimensions cannot be sampled on the 2x2 chroma grid.
        assert!(cpu_convert(&[0u8; 12], 3, 2).is_err());
    }

    /// BT.601 full-range parity with the compute shader: the fallback must not
    /// shift colours when it takes over. Skipped without an adapter.
    #[tokio::test]
    async fn test_cpu_convert_matches_gpu() {
        let gpu = match GpuConvert::new().await {
            Ok(g) => g,
            Err(e) => {
                eprintln!("skipping CPU/GPU parity test: {e}");
                return;
            }
        };
        let (width, height) = (8u32, 4u32);
        let mut nv12 = Vec::new();
        for row in 0..height {
            for col in 0..width {
                nv12.push(((col * 13 + row * 21) % 256) as u8);
            }
        }
        for i in 0..(width * height / 2) as usize {
            nv12.push((i * 37 % 256) as u8);
        }

        let cpu = cpu_convert(&nv12, width, height).unwrap();
        let gpu_rgba = gpu.convert(&nv12, width, height).unwrap();
        assert_eq!(cpu.len(), gpu_rgba.len());
        for (i, (c, g)) in cpu.iter().zip(&gpu_rgba).enumerate() {
            assert!(
                (*c as i32 - *g as i32).abs() <= 1,
                "channel {i}: cpu={c} gpu={g}"
            );
        }
    }

    #[tokio::test]
    async fn test_gpu_convert_pixel_positions() {
        // Regression (device test 2026-10-11): the shader wrote the output as
        // rgba[(py*w+px)/4u] — treating the RGBA output like the packed input
        // planes. Every 4 threads raced one slot (last wins), so real frames
        // rendered as 4 tiled mini-screens in the top quarter of the canvas.
        // Uniform-gray input hides the bug (all pixels identical); this Y ramp
        // pins every pixel's POSITION.
        let gpu = match GpuConvert::new().await {
            Ok(g) => g,
            Err(e) => {
                eprintln!("skipping GPU test: {e}");
                return;
            }
        };
        let width = 8u32;
        let height = 2u32;
        let mut nv12 = Vec::with_capacity((width * height * 3 / 2) as usize);
        for row in 0..height {
            for col in 0..width {
                nv12.push((col * 16 + row * 2) as u8);
            }
        }
        nv12.extend_from_slice(&vec![128u8; (width * height / 2) as usize]);

        let rgba = gpu.convert(&nv12, width, height).unwrap();
        assert_eq!(rgba.len(), (width * height * 4) as usize);
        for row in 0..height {
            for col in 0..width {
                let expected = (col * 16 + row * 2) as i32; // U=V=128 → R == Y
                let r = rgba[((row * width + col) as usize) * 4] as i32;
                assert!(
                    (r - expected).abs() <= 2,
                    "pixel ({col},{row}): r={r}, expected ≈{expected}"
                );
            }
        }
    }
}
