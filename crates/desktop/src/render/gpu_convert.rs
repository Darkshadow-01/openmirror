// GPU-accelerated NV12 → RGBA conversion via wgpu compute shader.
//
// Runs offscreen — no window surface required, so Wayland-compatible.
// Used when the `gpu` feature is enabled; falls back to CPU otherwise.

use wgpu::util::DeviceExt;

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
    rgba[(py * w + px) / 4u] = pixel;
}
"#;

/// GPU pipeline for NV12 → RGBA conversion.
pub struct GpuConvert {
    device: wgpu::Device,
    queue: wgpu::Queue,
    pipeline: wgpu::ComputePipeline,
    bind_group_layout: wgpu::BindGroupLayout,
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

        let bind_group_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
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
        })
    }

    /// Convert NV12 data to RGBA8. Returns rgba bytes (width * height * 4).
    /// Width must be a multiple of 4 for correct u32 packing.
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

        let y_packed = pack_u8_to_u32(&nv12[..y_size]);
        let uv_packed = pack_u8_to_u32(&nv12[y_size..y_size + uv_size]);

        let y_buf = self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("y_plane"),
            contents: bytemuck::cast_slice(&y_packed),
            usage: wgpu::BufferUsages::STORAGE,
        });

        let uv_buf = self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("uv_plane"),
            contents: bytemuck::cast_slice(&uv_packed),
            usage: wgpu::BufferUsages::STORAGE,
        });

        let rgba_size = (width * height * 4) as usize;
        let rgba_buf = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("rgba_output"),
            size: rgba_size as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });

        let dims_buf = self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("dims"),
            contents: bytemuck::bytes_of(&[width, height]),
            usage: wgpu::BufferUsages::UNIFORM,
        });

        let bind_group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("nv12_bind_group"),
            layout: &self.bind_group_layout,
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
            pass.set_bind_group(0, &bind_group, &[]);
            let workgroups_x = width.div_ceil(8);
            let workgroups_y = height.div_ceil(8);
            pass.dispatch_workgroups(workgroups_x, workgroups_y, 1);
        }

        let staging_buf = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("staging"),
            size: rgba_size as u64,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        encoder.copy_buffer_to_buffer(&rgba_buf, 0, &staging_buf, 0, rgba_size as u64);

        self.queue.submit(std::iter::once(encoder.finish()));

        let slice = staging_buf.slice(..);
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
        staging_buf.unmap();

        Ok(rgba)
    }
}

/// Pack a byte slice into a u32 slice (little-endian, 4 bytes per u32).
fn pack_u8_to_u32(bytes: &[u8]) -> Vec<u32> {
    let mut out = Vec::with_capacity(bytes.len().div_ceil(4));
    for chunk in bytes.chunks(4) {
        let mut word = [0u8; 4];
        word[..chunk.len()].copy_from_slice(chunk);
        out.push(u32::from_le_bytes(word));
    }
    out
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

    #[test]
    fn test_pack_u8_to_u32() {
        let bytes = vec![1u8, 2, 3, 4, 5];
        let packed = pack_u8_to_u32(&bytes);
        assert_eq!(packed.len(), 2);
        assert_eq!(packed[0], 0x04030201);
        assert_eq!(packed[1], 0x00000005);
    }
}
