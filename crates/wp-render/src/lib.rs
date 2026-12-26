//! wgpu wallpaper compositor: background shader pass -> layer compositing pass
//! -> global post-processing pass, with offscreen readback for preview and
//! deterministic full-resolution export.
//!
//! Bind groups:
//!   group 0: one dynamic-offset uniform buffer sliced from a persistent arena
//!            (background / each layer / post each get a slot)
//!   group 1: sampled texture + sampler (white 1×1, cached layer raster, scene)

use std::collections::HashMap;
use std::num::NonZeroU64;
use std::sync::mpsc;

use igui_backend_wgpu::wgpu;
use wp_assets::{rasterize_layer_image, rasterize_text, RasterImage};
use wp_core::shaders::{
    normalize_background_shader, normalize_global_shader, normalize_layer_shader, NO_SHADER,
};
use wp_core::{Layer, Project};

mod geometry;
mod globals;

use geometry::QuadVertex;
pub use geometry::{compute_layer_geometry, geometry_for_layer, hit_test, LayerGeometry};
pub use globals::Globals;
use globals::{background_globals, layer_cache_key, layer_globals, post_globals};

const SHADER: &str = include_str!("shaders.wgsl");
const INITIAL_UNIFORM_SLOTS: usize = 16;
const VERTEX_BYTES_PER_LAYER: u64 = 6 * std::mem::size_of::<QuadVertex>() as u64;

#[derive(Clone, Debug)]
pub struct RenderOutput {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    /// Non-fatal errors for layers/assets that could not be drawn.
    pub errors: Vec<String>,
}

/// Result of a render that wrote pixels into a caller-provided buffer.
#[derive(Clone, Debug)]
pub struct RenderReport {
    pub width: u32,
    pub height: u32,
    /// Non-fatal errors for layers/assets that could not be drawn.
    pub errors: Vec<String>,
}

impl RenderOutput {
    pub fn save(&self, path: &str) -> Result<(), String> {
        let w = self.width;
        let h = self.height;
        let img = image::RgbaImage::from_raw(w, h, self.rgba.clone())
            .ok_or_else(|| "invalid RGBA buffer".to_string())?;
        let lower = path.to_ascii_lowercase();
        if lower.ends_with(".jpg") || lower.ends_with(".jpeg") {
            let rgb = image::DynamicImage::ImageRgba8(img).to_rgb8();
            let mut out = std::fs::File::create(path).map_err(|e| format!("create {path}: {e}"))?;
            let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 92);
            enc.encode_image(&rgb)
                .map_err(|e| format!("encode JPEG: {e}"))?;
        } else {
            img.save(path).map_err(|e| format!("encode {path}: {e}"))?;
        }
        Ok(())
    }
}

struct CachedTexture {
    width: u32,
    height: u32,
    baseline: f32,
    ascent: f32,
    bind_group: wgpu::BindGroup,
    warnings: Vec<String>,
}

struct PreparedLayer {
    shader: String,
    globals: Globals,
    bind_group: wgpu::BindGroup,
    vertices: Vec<QuadVertex>,
}

struct RenderTargets {
    width: u32,
    height: u32,
    scene_view: wgpu::TextureView,
    scene_bind_group: wgpu::BindGroup,
    out_tex: wgpu::Texture,
    out_view: wgpu::TextureView,
    _scene_tex: wgpu::Texture,
}

struct UniformArena {
    buffer: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
    capacity_slots: usize,
}

pub struct Compositor {
    device: wgpu::Device,
    queue: wgpu::Queue,
    uniform_layout: wgpu::BindGroupLayout,
    texture_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    white_bind_group: wgpu::BindGroup,
    _white_tex: wgpu::Texture,
    bg_pipelines: HashMap<&'static str, wgpu::RenderPipeline>,
    layer_pipelines: HashMap<&'static str, wgpu::RenderPipeline>,
    post_pipelines: HashMap<&'static str, wgpu::RenderPipeline>,
    tex_cache: HashMap<String, CachedTexture>,
    tex_last_used: HashMap<String, u64>,
    tex_clock: u64,
    targets: Option<RenderTargets>,
    readback_buf: Option<(u64, wgpu::Buffer)>,
    uniform_arena: Option<UniformArena>,
    uniform_stride: u32,
    uniform_scratch: Vec<u8>,
    vertex_buffers: Vec<wgpu::Buffer>,
    /// Geometry of the most recently rendered non-background layers.
    pub last_geometries: Vec<LayerGeometry>,
    /// Viewport size the geometries were computed for (canvas space).
    pub last_canvas_size: (f32, f32),
}

impl Compositor {
    /// Creates a headless compositor with its own wgpu device.
    pub fn new_headless() -> Result<Self, String> {
        let instance = wgpu::Instance::default();
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: None,
            force_fallback_adapter: false,
        }))
        .ok_or_else(|| "no compatible GPU adapter found".to_string())?;
        let (device, queue) = pollster::block_on(adapter.request_device(
            &wgpu::DeviceDescriptor {
                label: Some("wp_render.device"),
                required_features: wgpu::Features::empty(),
                required_limits: wgpu::Limits::default(),
                memory_hints: wgpu::MemoryHints::default(),
            },
            None,
        ))
        .map_err(|e| format!("request_device: {e}"))?;
        Self::from_device(device, queue)
    }

    /// Creates a compositor on an existing device/queue (e.g. igui's WgpuBackend).
    pub fn from_device(device: wgpu::Device, queue: wgpu::Queue) -> Result<Self, String> {
        let uniform_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("wp_render.uniform_layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: true,
                    min_binding_size: NonZeroU64::new(std::mem::size_of::<Globals>() as u64),
                },
                count: None,
            }],
        });
        let texture_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("wp_render.texture_layout"),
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
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("wp_render.pipeline_layout"),
            bind_group_layouts: &[&uniform_layout, &texture_layout],
            push_constant_ranges: &[],
        });

        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("wp_render.sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::FilterMode::Nearest,
            ..Default::default()
        });

        let (white_tex, white_view) = make_texture(
            &device,
            &queue,
            1,
            1,
            &[255, 255, 255, 255],
            "wp_render.white",
        );
        let white_bind_group =
            make_texture_bind_group(&device, &texture_layout, &white_view, &sampler);

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("wp_render.shaders"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });

        let quad_layout = [wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<QuadVertex>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &[
                wgpu::VertexAttribute {
                    format: wgpu::VertexFormat::Float32x2,
                    offset: 0,
                    shader_location: 0,
                },
                wgpu::VertexAttribute {
                    format: wgpu::VertexFormat::Float32x2,
                    offset: 8,
                    shader_location: 1,
                },
            ],
        }];

        // Pipelines are driven by the shader registry so a newly registered
        // shader cannot be silently missing from the renderer.
        let mut bg_pipelines = HashMap::new();
        for def in wp_core::shaders::background_shaders() {
            let p = make_pipeline(
                &device,
                &pipeline_layout,
                &shader,
                "vs_fullscreen",
                &[],
                def.entry,
                None,
            );
            bg_pipelines.insert(def.id, p);
        }

        let mut layer_pipelines = HashMap::new();
        for def in wp_core::shaders::layer_shaders() {
            let p = make_pipeline(
                &device,
                &pipeline_layout,
                &shader,
                "vs_quad",
                &quad_layout,
                def.entry,
                Some(wgpu::BlendState::ALPHA_BLENDING),
            );
            layer_pipelines.insert(def.id, p);
        }

        let mut post_pipelines = HashMap::new();
        for def in wp_core::shaders::global_shaders() {
            let p = make_pipeline(
                &device,
                &pipeline_layout,
                &shader,
                "vs_fullscreen",
                &[],
                def.entry,
                None,
            );
            post_pipelines.insert(def.id, p);
        }

        let align = device.limits().min_uniform_buffer_offset_alignment.max(1) as usize;
        let gsize = std::mem::size_of::<Globals>();
        let uniform_stride = gsize.div_ceil(align) * align;

        Ok(Self {
            device,
            queue,
            uniform_layout,
            texture_layout,
            sampler,
            white_bind_group,
            _white_tex: white_tex,
            bg_pipelines,
            layer_pipelines,
            post_pipelines,
            tex_cache: HashMap::new(),
            tex_last_used: HashMap::new(),
            tex_clock: 0,
            targets: None,
            readback_buf: None,
            uniform_arena: None,
            uniform_stride: uniform_stride as u32,
            uniform_scratch: Vec::new(),
            vertex_buffers: Vec::new(),
            last_geometries: Vec::new(),
            last_canvas_size: (1.0, 1.0),
        })
    }

    /// Renders `project` at `width` x `height` pixels and reads back RGBA8.
    /// `time_override` replaces the background shader's `time` uniform (used by
    /// preview playback); pass `None` for deterministic export.
    pub fn render(
        &mut self,
        project: &Project,
        width: u32,
        height: u32,
        time_override: Option<f32>,
    ) -> Result<RenderOutput, String> {
        let mut rgba = Vec::new();
        let report = self.render_into(project, width, height, time_override, &mut rgba)?;
        Ok(RenderOutput {
            width: report.width,
            height: report.height,
            rgba,
            errors: report.errors,
        })
    }

    /// Same as [`Compositor::render`], but writes the readback pixels into the
    /// caller's `rgba` buffer (cleared and reused) so interactive preview does
    /// not allocate a multi-megabyte buffer every frame.
    pub fn render_into(
        &mut self,
        project: &Project,
        width: u32,
        height: u32,
        time_override: Option<f32>,
        rgba: &mut Vec<u8>,
    ) -> Result<RenderReport, String> {
        let width = width.max(1);
        let height = height.max(1);
        let cw = project.canvas.width.max(1) as f32;
        let ch = project.canvas.height.max(1) as f32;
        let mut errors: Vec<String> = Vec::new();
        let mut geometries: Vec<LayerGeometry> = Vec::new();

        // ---- background plan ----
        let bg_layer = project.background_layer();
        let (bg_shader, bg_globals): (&'static str, Globals) = match bg_layer {
            Some(layer) => {
                let shader = normalize_background_shader(&layer.shader_path);
                let g = background_globals(layer, shader, width, height, time_override);
                (shader, g)
            }
            None => ("gradient", Globals::default()),
        };

        // ---- layer plan (resolves cached GPU textures + bind groups) ----
        let mut layers: Vec<PreparedLayer> = Vec::new();
        for (idx, layer) in project.layers.iter().enumerate() {
            if layer.is_background() {
                continue;
            }
            let (bind_group, tex_w, tex_h, baseline, ascent, warnings) =
                match self.get_layer_texture(layer) {
                    Ok(tex) => tex,
                    Err(e) => {
                        errors.push(format!("layer {idx} ({}): {e}", layer.kind));
                        continue;
                    }
                };
            for w in warnings {
                errors.push(format!("layer {idx} ({}): {w}", layer.kind));
            }

            let shader = normalize_layer_shader(&layer.shader_path).to_string();
            let globals = layer_globals(layer, &shader, width, height);
            let geometry = compute_layer_geometry(layer, tex_w, tex_h, cw, ch, baseline, ascent);
            geometries.push(LayerGeometry {
                layer_index: idx,
                corners: geometry.norm_corners,
            });
            let vertices = geometry.vertices_ncd(width as f32, height as f32, cw, ch);
            layers.push(PreparedLayer {
                shader,
                globals,
                bind_group,
                vertices,
            });
        }
        self.last_geometries = geometries;
        self.last_canvas_size = (cw, ch);

        // ---- post plan ----
        let post_shader = normalize_global_shader(&project.global_shader);
        let post_globals = post_globals(project, post_shader);

        // ---- render targets (reused across frames of the same size) ----
        let needs_targets = self
            .targets
            .as_ref()
            .map(|t| t.width != width || t.height != height)
            .unwrap_or(true);
        if needs_targets {
            let scene_tex = make_render_target(&self.device, width, height, "wp_render.scene");
            let scene_view = scene_tex.create_view(&Default::default());
            let scene_bind_group = make_texture_bind_group(
                &self.device,
                &self.texture_layout,
                &scene_view,
                &self.sampler,
            );
            let out_tex = make_render_target(&self.device, width, height, "wp_render.output");
            let out_view = out_tex.create_view(&Default::default());
            self.targets = Some(RenderTargets {
                width,
                height,
                scene_view,
                scene_bind_group,
                out_tex,
                out_view,
                _scene_tex: scene_tex,
            });
        }
        let (scene_view, scene_bind_group, out_view) = {
            let t = self.targets.as_ref().expect("targets created above");
            (
                t.scene_view.clone(),
                t.scene_bind_group.clone(),
                t.out_view.clone(),
            )
        };

        // ---- uniform slots: 0 = background, 1..=n = layers, n+1 = post ----
        let slots = layers.len() + 2;
        let stride = self.uniform_stride as usize;
        let gsize = std::mem::size_of::<Globals>();
        self.uniform_scratch.clear();
        self.uniform_scratch.resize(slots * stride, 0);
        {
            let scratch = &mut self.uniform_scratch;
            scratch[0..gsize].copy_from_slice(bytemuck::bytes_of(&bg_globals));
            for (i, layer) in layers.iter().enumerate() {
                let off = (i + 1) * stride;
                scratch[off..off + gsize].copy_from_slice(bytemuck::bytes_of(&layer.globals));
            }
            let off = (layers.len() + 1) * stride;
            scratch[off..off + gsize].copy_from_slice(bytemuck::bytes_of(&post_globals));
        }
        self.ensure_uniform_arena(slots);
        let (arena_buffer, uniform_bind) = {
            let arena = self.uniform_arena.as_ref().expect("arena created above");
            (arena.buffer.clone(), arena.bind_group.clone())
        };
        self.queue
            .write_buffer(&arena_buffer, 0, &self.uniform_scratch[..slots * stride]);

        // ---- vertex buffers (pooled per layer, reused across frames) ----
        let mut layer_vbufs: Vec<wgpu::Buffer> = Vec::with_capacity(layers.len());
        for (i, layer) in layers.iter().enumerate() {
            let bytes: &[u8] = bytemuck::cast_slice(&layer.vertices);
            let size = (bytes.len() as u64).max(VERTEX_BYTES_PER_LAYER);
            let buf = ensure_vertex_buffer(&self.device, &mut self.vertex_buffers, i, size);
            self.queue.write_buffer(&buf, 0, bytes);
            layer_vbufs.push(buf);
        }

        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("wp_render.encoder"),
            });

        // ---- pass 1: background ----
        {
            let pass = &mut encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("wp_render.bg_pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &scene_view,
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
            if bg_layer.is_some() {
                if let Some(pipeline) = self.bg_pipelines.get(bg_shader) {
                    pass.set_pipeline(pipeline);
                    pass.set_bind_group(0, &uniform_bind, &[0]);
                    pass.set_bind_group(1, &self.white_bind_group, &[]);
                    pass.draw(0..3, 0..1);
                }
            }
        }

        // ---- pass 2: layers ----
        if !layers.is_empty() {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("wp_render.layer_pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &scene_view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            for (i, layer) in layers.iter().enumerate() {
                let pipeline = self
                    .layer_pipelines
                    .get(layer.shader.as_str())
                    .or_else(|| self.layer_pipelines.get(NO_SHADER))
                    .expect("layer pipelines built at init");
                pass.set_pipeline(pipeline);
                pass.set_bind_group(0, &uniform_bind, &[((i + 1) * stride) as u32]);
                pass.set_bind_group(1, &layer.bind_group, &[]);
                pass.set_vertex_buffer(0, layer_vbufs[i].slice(..));
                pass.draw(0..6, 0..1);
            }
        }

        // ---- pass 3: global post shader ----
        {
            let pass = &mut encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("wp_render.post_pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &out_view,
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
            let pipeline = self
                .post_pipelines
                .get(post_shader)
                .or_else(|| self.post_pipelines.get("post_processing"))
                .expect("post pipelines built at init");
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, &uniform_bind, &[((layers.len() + 1) * stride) as u32]);
            pass.set_bind_group(1, &scene_bind_group, &[]);
            pass.draw(0..3, 0..1);
        }

        self.queue.submit(Some(encoder.finish()));

        let Self {
            device,
            queue,
            targets,
            readback_buf,
            ..
        } = self;
        let out_tex = &targets.as_ref().expect("targets exist").out_tex;
        read_texture_reuse(device, queue, readback_buf, out_tex, width, height, rgba)?;
        drop(layer_vbufs);
        Ok(RenderReport {
            width,
            height,
            errors,
        })
    }

    fn ensure_uniform_arena(&mut self, slots: usize) {
        let current_capacity = match &self.uniform_arena {
            Some(arena) if arena.capacity_slots >= slots => return,
            Some(arena) => arena.capacity_slots,
            None => 0,
        };
        let new_cap = (current_capacity.max(INITIAL_UNIFORM_SLOTS))
            .max(slots)
            .next_power_of_two();
        let size = (new_cap * self.uniform_stride as usize) as u64;
        let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("wp_render.uniform_arena"),
            size,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bind_group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("wp_render.uniform_bind_group"),
            layout: &self.uniform_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer: &buffer,
                    offset: 0,
                    size: wgpu::BufferSize::new(std::mem::size_of::<Globals>() as u64),
                }),
            }],
        });
        self.uniform_arena = Some(UniformArena {
            buffer,
            bind_group,
            capacity_slots: new_cap,
        });
    }

    /// Returns the bind group + metrics for a layer's cached texture,
    /// rasterizing only on cache miss.
    #[allow(clippy::type_complexity)]
    fn get_layer_texture(
        &mut self,
        layer: &Layer,
    ) -> Result<(wgpu::BindGroup, u32, u32, f32, f32, Vec<String>), String> {
        let key = layer_cache_key(layer);
        self.tex_clock += 1;
        let clock = self.tex_clock;
        if let Some(cached) = self.tex_cache.get(&key) {
            self.tex_last_used.insert(key, clock);
            return Ok((
                cached.bind_group.clone(),
                cached.width,
                cached.height,
                cached.baseline,
                cached.ascent,
                cached.warnings.clone(),
            ));
        }
        let raster = rasterize_layered(layer)?;
        // Bound GPU memory for long editing sessions: keep at most 24 layer
        // textures and evict the least recently used one.
        if self.tex_cache.len() >= 24 {
            if let Some(old) = self
                .tex_last_used
                .iter()
                .min_by_key(|(_, used)| **used)
                .map(|(k, _)| k.clone())
            {
                self.tex_last_used.remove(&old);
                self.tex_cache.remove(&old);
            }
        }
        let cached = make_texture_cached(
            &self.device,
            &self.queue,
            &self.texture_layout,
            &self.sampler,
            &raster,
            &key,
        )?;
        let result = (
            cached.bind_group.clone(),
            cached.width,
            cached.height,
            cached.baseline,
            cached.ascent,
            cached.warnings.clone(),
        );
        self.tex_last_used.insert(key.clone(), clock);
        self.tex_cache.insert(key, cached);
        Ok(result)
    }
}

/// Rasterizes a non-background layer on the CPU.
pub fn rasterize_layered(layer: &Layer) -> Result<RasterImage, String> {
    match layer.kind.as_str() {
        "text" => rasterize_text(layer),
        "image" | "logo" => rasterize_layer_image(layer),
        "emoji" => Err("emoji layers are not supported".into()),
        other => Err(format!("unknown non-background layer type {other:?}")),
    }
}

// ---------------------------------------------------------------------------
// wgpu helpers
// ---------------------------------------------------------------------------

fn make_texture(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    width: u32,
    height: u32,
    rgba: &[u8],
    label: &str,
) -> (wgpu::Texture, wgpu::TextureView) {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture: &texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        rgba,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(width * 4),
            rows_per_image: Some(height),
        },
        wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
    );
    let view = texture.create_view(&Default::default());
    (texture, view)
}

fn make_texture_bind_group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    view: &wgpu::TextureView,
    sampler: &wgpu::Sampler,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("wp_render.texture_bind_group"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(view),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::Sampler(sampler),
            },
        ],
    })
}

fn make_texture_cached(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    texture_layout: &wgpu::BindGroupLayout,
    sampler: &wgpu::Sampler,
    raster: &RasterImage,
    label: &str,
) -> Result<CachedTexture, String> {
    if raster.width == 0
        || raster.height == 0
        || raster.rgba.len() < (raster.width * raster.height * 4) as usize
    {
        return Err(format!("invalid raster for {label}"));
    }
    let (_texture, view) = make_texture(
        device,
        queue,
        raster.width,
        raster.height,
        &raster.rgba,
        label,
    );
    let bind_group = make_texture_bind_group(device, texture_layout, &view, sampler);
    Ok(CachedTexture {
        width: raster.width,
        height: raster.height,
        baseline: raster.baseline,
        ascent: raster.ascent,
        bind_group,
        warnings: raster.warnings.clone(),
    })
}

fn ensure_vertex_buffer(
    device: &wgpu::Device,
    pool: &mut Vec<wgpu::Buffer>,
    index: usize,
    size: u64,
) -> wgpu::Buffer {
    while pool.len() <= index {
        pool.push(device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("wp_render.layer_vertices"),
            size: VERTEX_BYTES_PER_LAYER,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        }));
    }
    if pool[index].size() < size {
        pool[index] = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("wp_render.layer_vertices"),
            size: size.next_power_of_two(),
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
    }
    pool[index].clone()
}

fn make_render_target(
    device: &wgpu::Device,
    width: u32,
    height: u32,
    label: &str,
) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    })
}

fn make_pipeline(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    shader: &wgpu::ShaderModule,
    vs_entry: &str,
    buffers: &[wgpu::VertexBufferLayout<'_>],
    fs_entry: &str,
    blend: Option<wgpu::BlendState>,
) -> wgpu::RenderPipeline {
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(&format!("wp_render.pipeline.{fs_entry}")),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some(vs_entry),
            compilation_options: Default::default(),
            buffers,
        },
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some(fs_entry),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format: wgpu::TextureFormat::Rgba8Unorm,
                blend,
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
            strip_index_format: None,
            front_face: wgpu::FrontFace::Ccw,
            cull_mode: None,
            unclipped_depth: false,
            polygon_mode: wgpu::PolygonMode::Fill,
            conservative: false,
        },
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        multiview: None,
        cache: None,
    })
}

#[allow(clippy::too_many_arguments)]
fn read_texture_reuse(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    slot: &mut Option<(u64, wgpu::Buffer)>,
    texture: &wgpu::Texture,
    width: u32,
    height: u32,
    out: &mut Vec<u8>,
) -> Result<(), String> {
    let unpadded = width * 4;
    let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
    let padded = unpadded.div_ceil(align) * align;
    let needed = padded as u64 * height as u64;
    let buffer = match slot {
        Some((size, buf)) if *size >= needed => buf.clone(),
        _ => {
            let buf = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("wp_render.readback"),
                size: needed,
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            });
            *slot = Some((needed, buf.clone()));
            buf
        }
    };
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("wp_render.readback_encoder"),
    });
    encoder.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo {
            texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(padded),
                rows_per_image: Some(height),
            },
        },
        wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
    );
    queue.submit(Some(encoder.finish()));
    let slice = buffer.slice(..);
    let (sender, receiver) = mpsc::channel();
    slice.map_async(wgpu::MapMode::Read, move |result| {
        let _ = sender.send(result);
    });
    let _ = device.poll(wgpu::Maintain::Wait);
    receiver
        .recv()
        .map_err(|e| format!("readback channel: {e}"))?
        .map_err(|e| format!("readback map: {e:?}"))?;
    let mapped = slice.get_mapped_range();
    out.clear();
    out.reserve((unpadded * height) as usize);
    if padded == unpadded {
        // Rows are already tightly packed: one memcpy.
        out.extend_from_slice(&mapped[..needed as usize]);
    } else {
        for row in 0..height {
            let start = (row * padded) as usize;
            out.extend_from_slice(&mapped[start..start + unpadded as usize]);
        }
    }
    drop(mapped);
    buffer.unmap();
    Ok(())
}
