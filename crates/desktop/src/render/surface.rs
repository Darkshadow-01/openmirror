// Native GPU video surface — Phase 4 (#71).
//
// Path: H.264 NAL → FFmpeg decode → NV12 → GPU textures (Y + interleaved UV) →
// wgpu render pipeline (Vulkan / D3D12 / Metal) → surface composite
// (bezel + scale) → present. No RGBA CPU readback on this path.
//
// The WebView `<canvas>` (and its DOM frame/bezel/overlays) remains the
// accessible input layer: the native surface is aligned to that frame rect
// (Wayland: dedicated `wl_subsurface` at the aligned rect; X11/Windows/macOS:
// native child surface), so pointer mapping stays the pure CSS-ratio contract
// in `controls/input.rs`. If a surface cannot be created or presented, the
// renderer falls back to the `frame://` Canvas2D pull so headless builds and
// unsupported compositors still mirror.
//
// Geometry here is pure and unit-tested without a GPU/display; the wgpu parts
// compile and run headless tests against offscreen textures when an adapter is
// available, and skip cleanly otherwise.

use serde::{Deserialize, Serialize};

/// Bezel thickness (physical px) drawn around the composited frame when the
/// surface is not tightly aligned to the DOM frame rect.
pub const BEZEL_PX: u32 = 6;

/// Fit modes mirroring the frontend `default_scale_mode` setting.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ScaleMode {
    #[default]
    Fit,
    Native,
    Integer,
}

/// A rectangle in surface physical pixels (top-left origin).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PixelRect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

/// DOM-reported device-frame rect in CSS pixels, relative to the window client
/// area. Sent by the frontend over the `surface:rect` event whenever the frame
/// geometry settles (frame 1, resize, scale mode, rotation transition end).
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq)]
pub struct SurfaceRect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl SurfaceRect {
    /// Reject non-finite, negative, zero-size, or absurd values from the
    /// WebView before they can reach the compositor / Wayland alignment math.
    pub fn sanitized(self) -> Option<Self> {
        let valid = [self.x, self.y, self.width, self.height]
            .iter()
            .all(|v| v.is_finite())
            && self.x >= 0.0
            && self.y >= 0.0
            && self.width > 0.0
            && self.height > 0.0
            && self.x < 100_000.0
            && self.y < 100_000.0
            && self.width < 100_000.0
            && self.height < 100_000.0;
        valid.then_some(self)
    }
}

/// Letterboxed frame rectangle inside a surface of `surface_w × surface_h`,
/// with a `bezel` px border reserved on every side.
///
/// `Fit` scales uniformly to the largest rect inside the available area;
/// `Integer` snaps that scale down to an integer (at least 1×, falling back to
/// Fit when the frame does not fit); `Native` renders at 1:1 when it fits and
/// otherwise falls back to Fit so the whole frame stays reachable.
pub fn compute_surface_layout(
    surface_w: u32,
    surface_h: u32,
    frame_w: u32,
    frame_h: u32,
    mode: ScaleMode,
    bezel: u32,
) -> PixelRect {
    if surface_w == 0 || surface_h == 0 {
        return PixelRect::default();
    }
    let avail_w = surface_w.saturating_sub(bezel.saturating_mul(2));
    let avail_h = surface_h.saturating_sub(bezel.saturating_mul(2));
    if frame_w == 0 || frame_h == 0 || avail_w == 0 || avail_h == 0 {
        return PixelRect {
            x: 0,
            y: 0,
            width: avail_w,
            height: avail_h,
        };
    }

    let fit_scale = (avail_w as f64 / frame_w as f64).min(avail_h as f64 / frame_h as f64);
    let scale = match mode {
        ScaleMode::Fit => fit_scale,
        ScaleMode::Integer => {
            let snapped = fit_scale.floor();
            if snapped >= 1.0 {
                snapped.min(fit_scale)
            } else {
                fit_scale
            }
        }
        ScaleMode::Native => {
            if frame_w <= avail_w && frame_h <= avail_h {
                1.0
            } else {
                fit_scale
            }
        }
    };

    let width = ((frame_w as f64 * scale).floor() as u32).clamp(1, avail_w);
    let height = ((frame_h as f64 * scale).floor() as u32).clamp(1, avail_h);
    let x = bezel as i32 + (avail_w - width) as i32 / 2;
    let y = bezel as i32 + (avail_h - height) as i32 / 2;
    PixelRect {
        x,
        y,
        width,
        height,
    }
}

/// Align a Wayland subsurface to the DOM frame rectangle.
///
/// `css_x/y/w/h` are the frame rect in CSS px relative to the parent surface;
/// `scale_factor` converts CSS px to surface physical pixels. The result is the
/// subsurface position/size in parent-surface coordinates, rounded to whole
/// pixels and clamped inside the parent surface so a stale rect can never place
/// the child off-screen. A zero-sized or non-finite input yields an empty rect
/// at the origin.
pub fn align_subsurface(
    parent_w: u32,
    parent_h: u32,
    css_x: f64,
    css_y: f64,
    css_w: f64,
    css_h: f64,
    scale_factor: f64,
) -> PixelRect {
    if parent_w == 0
        || parent_h == 0
        || !scale_factor.is_finite()
        || scale_factor <= 0.0
        || ![css_x, css_y, css_w, css_h].iter().all(|v| v.is_finite())
        || css_w <= 0.0
        || css_h <= 0.0
    {
        return PixelRect::default();
    }

    let x = (css_x * scale_factor).round().clamp(0.0, parent_w as f64) as i32;
    let y = (css_y * scale_factor).round().clamp(0.0, parent_h as f64) as i32;
    let right = ((css_x + css_w) * scale_factor)
        .round()
        .clamp(0.0, parent_w as f64) as i32;
    let bottom = ((css_y + css_h) * scale_factor)
        .round()
        .clamp(0.0, parent_h as f64) as i32;
    PixelRect {
        x,
        y,
        width: (right - x).max(0) as u32,
        height: (bottom - y).max(0) as u32,
    }
}

/// Clip a pixel rect to a target of `target_w × target_h`.
pub fn clamp_rect(rect: PixelRect, target_w: u32, target_h: u32) -> PixelRect {
    if target_w == 0 || target_h == 0 {
        return PixelRect::default();
    }
    let x0 = rect.x.clamp(0, target_w as i32);
    let y0 = rect.y.clamp(0, target_h as i32);
    let x1 = (rect.x + rect.width as i32).clamp(0, target_w as i32);
    let y1 = (rect.y + rect.height as i32).clamp(0, target_h as i32);
    PixelRect {
        x: x0,
        y: y0,
        width: (x1 - x0).max(0) as u32,
        height: (y1 - y0).max(0) as u32,
    }
}

/// wgpu handles registered on the main thread before the renderer task spawns
/// (macOS Metal requires surface creation on the main thread).
pub struct SurfaceTargetHandle {
    instance: wgpu::Instance,
    surface: wgpu::Surface<'static>,
    width: u32,
    height: u32,
}

impl SurfaceTargetHandle {
    /// Create a wgpu surface for a window implementing raw-window-handle 0.6.
    /// Call on the UI thread. `width`/`height` are physical window dimensions.
    pub fn from_window<W>(window: W, width: u32, height: u32) -> Result<Self, String>
    where
        W: wgpu::rwh::HasWindowHandle + wgpu::rwh::HasDisplayHandle + Send + Sync + 'static,
    {
        let instance = wgpu::Instance::default();
        let surface = instance
            .create_surface(window)
            .map_err(|e| format!("native surface: {e}"))?;
        Ok(Self {
            instance,
            surface,
            width: width.max(1),
            height: height.max(1),
        })
    }
}

const COMPOSITE_WGSL: &str = r#"
struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) idx: u32) -> VsOut {
    var positions = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>(3.0, -1.0),
        vec2<f32>(-1.0, 3.0),
    );
    let p = positions[idx];
    var out: VsOut;
    out.pos = vec4<f32>(p, 0.0, 1.0);
    out.uv = vec2<f32>((p.x + 1.0) * 0.5, (1.0 - p.y) * 0.5);
    return out;
}

struct Uniforms {
    rect: vec4<f32>,
};

@group(0) @binding(0) var y_tex: texture_2d<f32>;
@group(0) @binding(1) var uv_tex: texture_2d<f32>;
@group(0) @binding(2) var samp: sampler;
@group(0) @binding(3) var<uniform> u: Uniforms;

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let p = in.uv;
    if (p.x < u.rect.x || p.x >= u.rect.z || p.y < u.rect.y || p.y >= u.rect.w) {
        // Bezel / letterbox band around the device frame.
        return vec4<f32>(0.043, 0.039, 0.035, 1.0);
    }
    let span = max(u.rect.zw - u.rect.xy, vec2<f32>(0.000001, 0.000001));
    let local = (p - u.rect.xy) / span;
    // textureSampleLevel: no implicit derivatives -> safe in varying control flow.
    let y = textureSampleLevel(y_tex, samp, local, 0.0).r;
    let uv = textureSampleLevel(uv_tex, samp, local, 0.0).rg;
    let u_val = uv.x - 0.5;
    let v_val = uv.y - 0.5;
    // BT.601 full-range, matching the compute-shader NV12→RGBA path.
    let r = clamp(y + 1.402 * v_val, 0.0, 1.0);
    let g = clamp(y - 0.344136 * u_val - 0.714136 * v_val, 0.0, 1.0);
    let b = clamp(y + 1.772 * u_val, 0.0, 1.0);
    return vec4<f32>(r, g, b, 1.0);
}
"#;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct CompositeUniform {
    rect: [f32; 4],
}

struct FramePlanes {
    width: u32,
    height: u32,
    y_tex: wgpu::Texture,
    uv_tex: wgpu::Texture,
    bind_group: wgpu::BindGroup,
}

/// Reusable wgpu NV12 → surface compositor. Owns the pipeline and per-frame
/// size plane textures; `NativeSurface` and the offscreen tests/bench share it.
pub struct SurfaceCompositor {
    device: wgpu::Device,
    queue: wgpu::Queue,
    pipeline: wgpu::RenderPipeline,
    bind_group_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    uniform_buf: wgpu::Buffer,
    planes: Option<FramePlanes>,
}

impl SurfaceCompositor {
    /// Headless compositor on a default adapter (tests / bench). Returns Err
    /// when no wgpu adapter is available instead of panicking.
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
                    label: Some("surface_compositor"),
                    required_features: wgpu::Features::empty(),
                    required_limits: wgpu::Limits::default(),
                    ..Default::default()
                },
                None,
            )
            .await
            .map_err(|e| format!("wgpu: device request failed: {e}"))?;
        Ok(Self::from_device(
            device,
            queue,
            wgpu::TextureFormat::Rgba8Unorm,
        ))
    }

    fn from_device(device: wgpu::Device, queue: wgpu::Queue, format: wgpu::TextureFormat) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("surface_composite_shader"),
            source: wgpu::ShaderSource::Wgsl(COMPOSITE_WGSL.into()),
        });
        let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("surface_composite_layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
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
            label: Some("surface_composite_pipeline_layout"),
            bind_group_layouts: &[&bind_group_layout],
            push_constant_ranges: &[],
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("surface_composite_pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::REPLACE),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            multiview: None,
            cache: None,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("surface_composite_sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::FilterMode::Nearest,
            ..Default::default()
        });
        let uniform_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("surface_composite_uniform"),
            size: std::mem::size_of::<CompositeUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Self {
            device,
            queue,
            pipeline,
            bind_group_layout,
            sampler,
            uniform_buf,
            planes: None,
        }
    }

    fn ensure_planes(&mut self, frame_w: u32, frame_h: u32) {
        let stale = !matches!(
            self.planes.as_ref(),
            Some(p) if p.width == frame_w && p.height == frame_h
        );
        if !stale {
            return;
        }
        let make_tex = |label: &str, width: u32, height: u32, format: wgpu::TextureFormat| {
            self.device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            })
        };
        let y_tex = make_tex("nv12_y", frame_w, frame_h, wgpu::TextureFormat::R8Unorm);
        let uv_tex = make_tex(
            "nv12_uv",
            frame_w / 2,
            frame_h / 2,
            wgpu::TextureFormat::Rg8Unorm,
        );
        let y_view = y_tex.create_view(&wgpu::TextureViewDescriptor::default());
        let uv_view = uv_tex.create_view(&wgpu::TextureViewDescriptor::default());
        let bind_group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("nv12_composite_bind_group"),
            layout: &self.bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&y_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&uv_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: self.uniform_buf.as_entire_binding(),
                },
            ],
        });
        self.planes = Some(FramePlanes {
            width: frame_w,
            height: frame_h,
            y_tex,
            uv_tex,
            bind_group,
        });
    }

    /// Offscreen target texture matching the compositor pipeline format
    /// (bench harness / headless checks; presentation still needs a surface).
    pub fn create_target(&self, width: u32, height: u32) -> Result<wgpu::Texture, String> {
        if width == 0 || height == 0 {
            return Err("surface: zero-sized target texture".into());
        }
        Ok(self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("surface_offscreen_target"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        }))
    }

    fn upload(&self, planes: &FramePlanes, nv12: &[u8], frame_w: u32, frame_h: u32) {
        let y_size = (frame_w * frame_h) as usize;
        let uv_size = (frame_w * frame_h / 2) as usize;
        self.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &planes.y_tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &nv12[..y_size],
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(frame_w),
                rows_per_image: Some(frame_h),
            },
            wgpu::Extent3d {
                width: frame_w,
                height: frame_h,
                depth_or_array_layers: 1,
            },
        );
        self.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &planes.uv_tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &nv12[y_size..y_size + uv_size],
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(frame_w),
                rows_per_image: Some(frame_h / 2),
            },
            wgpu::Extent3d {
                width: frame_w / 2,
                height: frame_h / 2,
                depth_or_array_layers: 1,
            },
        );
    }

    /// Upload NV12 planes and encode the scaled/letterboxed composite into
    /// `target_view` (`target_w × target_h` pixels). Returns the command buffer
    /// for the caller to submit.
    pub fn composite_into(
        &mut self,
        target_view: &wgpu::TextureView,
        target_size: (u32, u32),
        layout: PixelRect,
        nv12: &[u8],
        frame_size: (u32, u32),
    ) -> Result<wgpu::CommandBuffer, String> {
        let (target_w, target_h) = target_size;
        let (frame_w, frame_h) = frame_size;
        if frame_w == 0 || frame_h == 0 {
            return Err("surface: zero-sized frame".into());
        }
        if !frame_w.is_multiple_of(2) || !frame_h.is_multiple_of(2) {
            return Err("surface: NV12 frame dimensions must be even".into());
        }
        let y_size = (frame_w * frame_h) as usize;
        let uv_size = (frame_w * frame_h / 2) as usize;
        if nv12.len() < y_size + uv_size {
            return Err(format!(
                "surface: nv12 buffer too small: {} < {}",
                nv12.len(),
                y_size + uv_size
            ));
        }
        if target_w == 0 || target_h == 0 {
            return Err("surface: zero-sized target".into());
        }
        let clipped = clamp_rect(layout, target_w, target_h);
        if clipped.width == 0 || clipped.height == 0 {
            return Err("surface: empty composite rect".into());
        }

        self.ensure_planes(frame_w, frame_h);
        let planes = self.planes.as_ref().expect("planes initialized above");
        self.upload(planes, nv12, frame_w, frame_h);

        let x0 = clipped.x as f32 / target_w as f32;
        let y0 = clipped.y as f32 / target_h as f32;
        let x1 = (clipped.x + clipped.width as i32) as f32 / target_w as f32;
        let y1 = (clipped.y + clipped.height as i32) as f32 / target_h as f32;
        let uniform = CompositeUniform {
            rect: [x0, y0, x1, y1],
        };
        self.queue
            .write_buffer(&self.uniform_buf, 0, bytemuck::bytes_of(&uniform));

        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("surface_composite_encode"),
            });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("surface_composite_pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target_view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &planes.bind_group, &[]);
            pass.draw(0..3, 0..1);
        }
        Ok(encoder.finish())
    }

    pub fn submit(&self, command: wgpu::CommandBuffer) {
        self.queue.submit(std::iter::once(command));
    }

    /// Block until submitted GPU work completes (used by offscreen tests/bench).
    pub fn wait(&self) {
        self.device.poll(wgpu::Maintain::Wait);
    }
}

/// Native wgpu surface + NV12 compositor. Primary render path; creation or
/// presentation failures bubble up so `Renderer` can fall back to `frame://`.
pub struct NativeSurface {
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    compositor: SurfaceCompositor,
}

impl NativeSurface {
    /// Initialize from a surface handle pre-created on the UI thread.
    pub async fn from_target(target: SurfaceTargetHandle) -> Result<Self, String> {
        let SurfaceTargetHandle {
            instance,
            surface,
            width,
            height,
        } = target;
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                compatible_surface: Some(&surface),
                force_fallback_adapter: false,
            })
            .await
            .ok_or("native surface: no compatible wgpu adapter")?;
        let (device, queue) = adapter
            .request_device(
                &wgpu::DeviceDescriptor {
                    label: Some("native_surface"),
                    required_features: wgpu::Features::empty(),
                    required_limits: wgpu::Limits::default(),
                    ..Default::default()
                },
                None,
            )
            .await
            .map_err(|e| format!("native surface: device request failed: {e}"))?;
        let caps = surface.get_capabilities(&adapter);
        if caps.formats.is_empty() {
            return Err("native surface: no supported formats".into());
        }
        // Prefer a non-sRGB target: the YUV conversion emits display-referred
        // values, matching the RGBA values the WebView canvas used to receive.
        let format = caps
            .formats
            .iter()
            .copied()
            .find(|f| !f.is_srgb())
            .unwrap_or(caps.formats[0]);
        let present_mode = if caps.present_modes.contains(&wgpu::PresentMode::AutoVsync) {
            wgpu::PresentMode::AutoVsync
        } else {
            caps.present_modes
                .first()
                .copied()
                .unwrap_or(wgpu::PresentMode::Fifo)
        };
        let alpha_mode = caps
            .alpha_modes
            .first()
            .copied()
            .unwrap_or(wgpu::CompositeAlphaMode::Opaque);
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            width: width.max(1),
            height: height.max(1),
            present_mode,
            desired_maximum_frame_latency: 2,
            alpha_mode,
            view_formats: vec![],
        };
        surface.configure(&device, &config);
        let compositor = SurfaceCompositor::from_device(device, queue, format);
        Ok(Self {
            surface,
            config,
            compositor,
        })
    }

    pub fn size(&self) -> (u32, u32) {
        (self.config.width, self.config.height)
    }

    /// Reconfigure the swapchain when the window physical size changes.
    pub fn resize(&mut self, width: u32, height: u32) {
        if width == 0 || height == 0 {
            return;
        }
        if self.config.width == width && self.config.height == height {
            return;
        }
        self.config.width = width;
        self.config.height = height;
        self.surface
            .configure(&self.compositor.device, &self.config);
    }

    fn reconfigure(&self) {
        self.surface
            .configure(&self.compositor.device, &self.config);
    }

    /// Composite one NV12 frame and present it. When `aligned` is `Some`, the
    /// frame is drawn into that physical-pixel rect (Wayland subsurface/DOM
    /// aligned); otherwise it is fitted into the whole surface with bezel.
    pub fn present_nv12(
        &mut self,
        nv12: &[u8],
        frame_w: u32,
        frame_h: u32,
        mode: ScaleMode,
        aligned: Option<PixelRect>,
    ) -> Result<(), String> {
        let frame = match self.surface.get_current_texture() {
            Ok(frame) => frame,
            Err(wgpu::SurfaceError::Outdated | wgpu::SurfaceError::Lost) => {
                self.reconfigure();
                self.surface
                    .get_current_texture()
                    .map_err(|e| format!("native surface: acquire failed after reconfigure: {e}"))?
            }
            Err(e) => return Err(format!("native surface: acquire failed: {e}")),
        };
        let view = frame
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        let layout = aligned.unwrap_or_else(|| {
            compute_surface_layout(
                self.config.width,
                self.config.height,
                frame_w,
                frame_h,
                mode,
                BEZEL_PX,
            )
        });
        let cmd = self.compositor.composite_into(
            &view,
            (self.config.width, self.config.height),
            layout,
            nv12,
            (frame_w, frame_h),
        )?;
        self.compositor.submit(cmd);
        frame.present();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_rect(rect: PixelRect, x: i32, y: i32, width: u32, height: u32) {
        assert_eq!(
            rect,
            PixelRect {
                x,
                y,
                width,
                height
            }
        );
    }

    #[test]
    fn layout_fit_letterboxes_with_bezel() {
        // 1920×1080 surface, 5px-style bezel: 1280×720 frame scales 1:1 to fill
        // the inner area; portrait frame gets pillarboxed.
        assert_rect(
            compute_surface_layout(1280, 720, 1280, 720, ScaleMode::Fit, 0),
            0,
            0,
            1280,
            720,
        );
        // 1080×1920 portrait in 1920×1080 landscape: scale 0.5625 → 607×1080
        // (floor), centered at x = (1920 - 607) / 2 = 656.
        assert_rect(
            compute_surface_layout(1920, 1080, 1080, 1920, ScaleMode::Fit, 0),
            656,
            0,
            607,
            1080,
        );
    }

    #[test]
    fn layout_fit_matches_css_fit_formula() {
        // Same aspect/fit contract as `compute_render_rect` + `.device-frame` CSS.
        let cases = [
            (1280u32, 720u32, 540u32, 960u32),
            (800, 1200, 1920, 1080),
            (1000, 1000, 1170, 2532),
            (640, 480, 2400, 1080),
        ];
        for (sw, sh, fw, fh) in cases {
            let r = compute_surface_layout(sw, sh, fw, fh, ScaleMode::Fit, 0);
            let scale = (sw as f64 / fw as f64).min(sh as f64 / fh as f64);
            let exp_w = (fw as f64 * scale).floor() as u32;
            let exp_h = (fh as f64 * scale).floor() as u32;
            assert_eq!((r.width, r.height), (exp_w, exp_h));
            // Centered with at most 1px rounding slack on each axis.
            assert!(((sw - r.width) as i32 / 2 - r.x).abs() <= 1);
            assert!(((sh - r.height) as i32 / 2 - r.y).abs() <= 1);
            // Aspect preserved within 1px of rounding.
            let ar_frame = fw as f64 / fh as f64;
            let ar_rect = r.width as f64 / r.height as f64;
            assert!((ar_frame - ar_rect).abs() < 0.02, "{ar_frame} vs {ar_rect}");
        }
    }

    #[test]
    fn layout_bezel_inset_and_native_integer_modes() {
        // Fit with 6px bezel on 640×360 for a 320×180 frame: available 628×348,
        // scale = min(1.9625, 1.9333) = 1.9333 -> 618×348, centered inside.
        let r = compute_surface_layout(640, 360, 320, 180, ScaleMode::Fit, BEZEL_PX);
        assert_eq!((r.width, r.height), (618, 348));
        assert_eq!((r.x, r.y), (6 + (628 - 618) / 2, 6));

        // Integer: 640/320=2, 360/180=2 -> snapped 2× exactly fills.
        let r = compute_surface_layout(640, 360, 300, 300, ScaleMode::Integer, 0);
        assert_eq!((r.width, r.height), (300, 300));
        // 500/300=1.667 floors to 1×.
        let r = compute_surface_layout(500, 500, 300, 300, ScaleMode::Integer, 0);
        assert_eq!((r.width, r.height), (300, 300));
        assert_eq!((r.x, r.y), (100, 100));

        // Native stays 1:1 when it fits, falls back to fit when larger.
        let r = compute_surface_layout(800, 600, 320, 180, ScaleMode::Native, 0);
        assert_eq!((r.width, r.height), (320, 180));
        assert_eq!((r.x, r.y), (240, 210));
        let r = compute_surface_layout(160, 180, 320, 180, ScaleMode::Native, 0);
        assert_eq!((r.width, r.height), (160, 90));
        assert_eq!((r.x, r.y), (0, 45));
    }

    #[test]
    fn layout_degenerate_inputs_are_safe() {
        assert_rect(
            compute_surface_layout(0, 1080, 1280, 720, ScaleMode::Fit, 0),
            0,
            0,
            0,
            0,
        );
        assert_rect(
            compute_surface_layout(800, 600, 0, 0, ScaleMode::Fit, 0),
            0,
            0,
            800,
            600,
        );
        // Bezel larger than surface -> no available area, no panic.
        assert_eq!(
            compute_surface_layout(10, 10, 1280, 720, ScaleMode::Fit, 6),
            PixelRect::default()
        );
    }

    #[test]
    fn wayland_subsurface_alignment_scales_and_clamps() {
        // CSS frame rect (100, 92, 540, 960) at DPR 1.
        assert_rect(
            align_subsurface(1280, 720, 100.0, 92.0, 540.0, 400.0, 1.0),
            100,
            92,
            540,
            400,
        );
        // DPR 1.5 rounds to physical pixels on every edge.
        assert_rect(
            align_subsurface(1920, 1080, 100.5, 90.25, 500.0, 400.0, 1.5),
            151,
            135,
            750,
            600,
        );
        // DPR 2.
        assert_rect(
            align_subsurface(2560, 1440, 50.0, 100.0, 640.0, 480.0, 2.0),
            100,
            200,
            1280,
            960,
        );
        // Stale/oversized rect is clamped inside the parent surface.
        assert_rect(
            align_subsurface(1280, 720, -50.0, -10.0, 5000.0, 5000.0, 1.0),
            0,
            0,
            1280,
            720,
        );
        // Non-finite / zero inputs yield an empty rect at the origin.
        assert_eq!(
            align_subsurface(1280, 720, f64::NAN, 0.0, 540.0, 960.0, 1.0),
            PixelRect::default()
        );
        assert_eq!(
            align_subsurface(1280, 720, 0.0, 0.0, 0.0, 960.0, 1.0),
            PixelRect::default()
        );
        assert_eq!(
            align_subsurface(1280, 720, 0.0, 0.0, 540.0, 960.0, 0.0),
            PixelRect::default()
        );
    }

    #[test]
    fn surface_rect_validation_rejects_garbage() {
        let ok = SurfaceRect {
            x: 10.0,
            y: 20.0,
            width: 540.0,
            height: 960.0,
        };
        assert_eq!(ok.sanitized(), Some(ok));
        for bad in [
            SurfaceRect { x: f64::NAN, ..ok },
            SurfaceRect {
                y: f64::INFINITY,
                ..ok
            },
            SurfaceRect { x: -1.0, ..ok },
            SurfaceRect { width: 0.0, ..ok },
            SurfaceRect { height: -3.0, ..ok },
            SurfaceRect { x: 1e9, ..ok },
        ] {
            assert!(bad.sanitized().is_none(), "{bad:?} should be rejected");
        }
    }

    #[test]
    fn aligned_rect_tracks_touch_mapping_geometry() {
        use crate::controls::input::map_touch_coords;
        // The compositor destination for the reported canvas rect (CSS px at
        // DPR 2) is the exact physical canvas rect; normalized surface
        // coordinates and touch-map proportions agree.
        let parent = (2560u32, 2400u32);
        let css = SurfaceRect {
            x: 160.0,
            y: 140.0,
            width: 540.0,
            height: 960.0,
        };
        let rect = align_subsurface(parent.0, parent.1, css.x, css.y, css.width, css.height, 2.0);
        assert_eq!((rect.width, rect.height), (1080, 1920));
        // Tap at canvas CSS center maps to frame center regardless of rect.
        let (dx, dy) = map_touch_coords(270.0, 480.0, 540, 960, 1080, 1920);
        assert!((dx - 540.0).abs() < 1.0 && (dy - 960.0).abs() < 1.0);
        // Compositor maps the same local fraction into the aligned pixel rect.
        let local_x = 0.5;
        let px = rect.x as f64 + local_x * rect.width as f64;
        assert!((px - (160.0 * 2.0 + 1080.0 / 2.0)).abs() < 1.0);
    }

    #[cfg(feature = "ffmpeg")]
    #[test]
    fn hw_decode_candidates_are_platform_named() {
        // Pins the HW decode selection contract (VAAPI/D3D11VA/VideoToolbox)
        // without requiring a device: names must match FFmpeg's decoder names.
        assert_eq!(
            super::super::decoder::hw_candidates_for("linux"),
            &["h264_vaapi", "h264_vdpau", "h264_nvdec"]
        );
        assert_eq!(
            super::super::decoder::hw_candidates_for("windows"),
            &["h264_d3d11va", "h264_dxva2", "h264_cuvid"]
        );
        assert_eq!(
            super::super::decoder::hw_candidates_for("macos"),
            &["h264_videotoolbox"]
        );
    }

    #[tokio::test]
    async fn compositor_lettersboxes_nv12_into_offscreen_target() {
        let mut comp = match SurfaceCompositor::new().await {
            Ok(c) => c,
            Err(e) => {
                eprintln!("skipping surface compositor GPU test: {e}");
                return;
            }
        };
        let (target_w, target_h) = (64u32, 48u32);
        let target = comp.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("surface_test_target"),
            size: wgpu::Extent3d {
                width: target_w,
                height: target_h,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = target.create_view(&wgpu::TextureViewDescriptor::default());

        // 32×16 frame: top half dark (Y=64), bottom half bright (Y=192),
        // neutral chroma. Layout: fit into 64×48 with 4px bezel:
        // avail 56×40, scale min(1.75, 2.5) = 1.75 -> 56×28 at x=4, y=10.
        let (fw, fh) = (32u32, 16u32);
        let y_size = (fw * fh) as usize;
        let mut nv12 = vec![64u8; y_size];
        for row in (fh / 2) as usize..fh as usize {
            for col in 0..fw as usize {
                nv12[row * fw as usize + col] = 192;
            }
        }
        nv12.extend_from_slice(&vec![128u8; y_size / 2]);
        let layout = compute_surface_layout(target_w, target_h, fw, fh, ScaleMode::Fit, 4);
        assert_rect(layout, 4, 10, 56, 28);

        let cmd = comp
            .composite_into(&view, (target_w, target_h), layout, &nv12, (fw, fh))
            .expect("composite");
        comp.submit(cmd);
        comp.wait();

        let bytes_per_row = (target_w * 4).next_multiple_of(256);
        let readback = comp.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("surface_test_readback"),
            size: (bytes_per_row * target_h) as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = comp
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &target,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &readback,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(bytes_per_row),
                    rows_per_image: Some(target_h),
                },
            },
            wgpu::Extent3d {
                width: target_w,
                height: target_h,
                depth_or_array_layers: 1,
            },
        );
        comp.queue.submit(std::iter::once(encoder.finish()));
        let slice = readback.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        comp.wait();
        rx.recv().unwrap().unwrap();
        let data = slice.get_mapped_range().to_vec();
        readback.unmap();
        let px = |x: u32, y: u32| -> [u8; 4] {
            let o = (y * bytes_per_row + x * 4) as usize;
            [data[o], data[o + 1], data[o + 2], data[o + 3]]
        };

        // Outside the frame rect is the dark bezel band.
        let bezel = px(0, 0);
        assert!(
            bezel[0] <= 15 && bezel[1] <= 15 && bezel[2] <= 15,
            "bezel={bezel:?}"
        );
        // Inside: top half dark (~64), bottom half bright (~192), alpha 255.
        let top = px(32, layout.y as u32 + 2);
        let bottom = px(32, layout.y as u32 + layout.height - 3);
        assert_eq!(top[3], 255);
        assert!((top[0] as i32 - 64).abs() <= 8, "top={top:?}");
        assert!((bottom[0] as i32 - 192).abs() <= 8, "bottom={bottom:?}");
        assert!(top[0] < bottom[0], "vertical orientation flipped");
        // Just below the frame rect is bezel again.
        let after = px(32, layout.y as u32 + layout.height + 2);
        assert!(after[0] <= 15, "after={after:?}");
    }
}
