//! wgpu wallpaper compositor: background shader pass -> layer compositing pass
//! -> global post-processing pass, with offscreen readback for preview and
//! deterministic full-resolution export.

use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::mpsc;

use bytemuck::{Pod, Zeroable};
use igui_backend_wgpu::wgpu;
use igui_backend_wgpu::wgpu::util::DeviceExt;
use wp_assets::{rasterize_layer_image, rasterize_text, RasterImage};
use wp_core::shaders::{
    background_def, layer_def, layer_param_f32, normalize_background_shader,
    normalize_global_shader, normalize_layer_shader, ParamKind, NO_SHADER,
};
use wp_core::{Color, Layer, Project};

const SHADER: &str = include_str!("shaders.wgsl");

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Debug)]
pub struct Globals {
    pub color_a: [f32; 4],
    pub color_b: [f32; 4],
    pub color_c: [f32; 4],
    pub v0: [f32; 4],
    pub v1: [f32; 4],
    pub v2: [f32; 4],
    pub v3: [f32; 4],
    pub color_d: [f32; 4],
    pub color_e: [f32; 4],
    pub v4: [f32; 4],
}

impl Default for Globals {
    fn default() -> Self {
        Self {
            color_a: [0.0; 4],
            color_b: [0.0; 4],
            color_c: [0.0; 4],
            v0: [0.0; 4],
            v1: [0.0; 4],
            v2: [0.0; 4],
            v3: [0.0; 4],
            color_d: [1.0; 4],
            color_e: [0.0; 4],
            v4: [0.0; 4],
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct QuadVertex {
    pos: [f32; 2],
    uv: [f32; 2],
}

#[derive(Clone, Debug)]
pub struct LayerGeometry {
    /// Index into `Project::layers`.
    pub layer_index: usize,
    /// Corners in normalized canvas coordinates, order: TL, TR, BR, BL.
    pub corners: [[f32; 2]; 4],
}

#[derive(Clone, Debug)]
pub struct RenderOutput {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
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
    view: wgpu::TextureView,
}

#[derive(Clone)]
struct PreparedLayer {
    shader: String,
    globals: Globals,
    view: wgpu::TextureView,
    vertices: Vec<QuadVertex>,
}

struct RenderTargets {
    width: u32,
    height: u32,
    scene_view: wgpu::TextureView,
    out_tex: wgpu::Texture,
    out_view: wgpu::TextureView,
    _scene_tex: wgpu::Texture,
}

pub struct Compositor {
    device: wgpu::Device,
    queue: wgpu::Queue,
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    white_view: wgpu::TextureView,
    bg_pipelines: Vec<(&'static str, wgpu::RenderPipeline)>,
    layer_pipelines: Vec<(&'static str, wgpu::RenderPipeline)>,
    post_pipelines: Vec<(&'static str, wgpu::RenderPipeline)>,
    tex_cache: HashMap<String, CachedTexture>,
    tex_last_used: HashMap<String, u64>,
    tex_clock: u64,
    targets: Option<RenderTargets>,
    readback_buf: Option<(u64, wgpu::Buffer)>,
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
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("wp_render.bind_group_layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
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
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("wp_render.pipeline_layout"),
            bind_group_layouts: &[&layout],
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

        let (_white_tex, white_view) = make_texture(
            &device,
            &queue,
            1,
            1,
            &[255, 255, 255, 255],
            "wp_render.white",
        );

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

        let mut bg_pipelines = Vec::new();
        for (id, entry) in [
            ("gradient", "fs_gradient"),
            ("mesh_gradient", "fs_mesh"),
            ("aurora", "fs_aurora"),
            ("dots", "fs_dots"),
            ("stripes", "fs_stripes"),
            ("nebula", "fs_nebula"),
        ] {
            let p = make_pipeline(
                &device,
                &pipeline_layout,
                &shader,
                "vs_fullscreen",
                &[],
                entry,
                None,
            );
            bg_pipelines.push((id, p));
        }

        let mut layer_pipelines = Vec::new();
        for (id, entry) in [
            (NO_SHADER, "fs_layer"),
            ("text_outline", "fs_text_outline"),
            ("text_glow", "fs_text_glow"),
            ("text_gradient_fill", "fs_text_gradient"),
        ] {
            let p = make_pipeline(
                &device,
                &pipeline_layout,
                &shader,
                "vs_quad",
                &quad_layout,
                entry,
                Some(wgpu::BlendState::ALPHA_BLENDING),
            );
            layer_pipelines.push((id, p));
        }

        let mut post_pipelines = Vec::new();
        for (id, entry) in [
            ("post_processing", "fs_post"),
            ("duotone", "fs_duotone"),
            ("identity", "fs_identity"),
        ] {
            let p = make_pipeline(
                &device,
                &pipeline_layout,
                &shader,
                "vs_fullscreen",
                &[],
                entry,
                None,
            );
            post_pipelines.push((id, p));
        }

        Ok(Self {
            device,
            queue,
            layout,
            sampler,
            white_view,
            bg_pipelines,
            layer_pipelines,
            post_pipelines,
            tex_cache: HashMap::new(),
            tex_last_used: HashMap::new(),
            tex_clock: 0,
            targets: None,
            readback_buf: None,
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

        // ---- layer plan (also resolves and uploads textures) ----
        let mut layers: Vec<PreparedLayer> = Vec::new();
        for (idx, layer) in project.layers.iter().enumerate() {
            if layer.is_background() {
                continue;
            }
            let (view, tex_w, tex_h, baseline, ascent) = match self.get_layer_texture(layer) {
                Ok(tex) => tex,
                Err(e) => {
                    errors.push(format!("layer {idx} ({}): {e}", layer.kind));
                    continue;
                }
            };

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
                view,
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
            let out_tex = make_render_target(&self.device, width, height, "wp_render.output");
            let out_view = out_tex.create_view(&Default::default());
            self.targets = Some(RenderTargets {
                width,
                height,
                scene_view,
                out_tex,
                out_view,
                _scene_tex: scene_tex,
            });
        }
        let (scene_view, out_view) = {
            let t = self.targets.as_ref().unwrap();
            (t.scene_view.clone(), t.out_view.clone())
        };

        let mut keep_bind_groups: Vec<wgpu::BindGroup> = Vec::new();
        let mut keep_buffers: Vec<wgpu::Buffer> = Vec::new();
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("wp_render.encoder"),
            });

        // ---- pass 1: background ----
        let bg_uniform = self
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("wp_render.bg_uniform"),
                contents: bytemuck::bytes_of(&bg_globals),
                usage: wgpu::BufferUsages::UNIFORM,
            });
        keep_buffers.push(bg_uniform);
        let bg_bind = self.make_bind_group(keep_buffers.last().unwrap(), &self.white_view);
        keep_bind_groups.push(bg_bind);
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
                if let Some((_, pipeline)) =
                    self.bg_pipelines.iter().find(|(id, _)| *id == bg_shader)
                {
                    pass.set_pipeline(pipeline);
                    pass.set_bind_group(0, keep_bind_groups.last().unwrap(), &[]);
                    pass.draw(0..3, 0..1);
                }
            }
        }

        // ---- pass 2: layers ----
        let mut layer_binds: Vec<wgpu::BindGroup> = Vec::new();
        let mut layer_vbufs: Vec<wgpu::Buffer> = Vec::new();
        if !layers.is_empty() {
            for layer in &layers {
                let ub = self
                    .device
                    .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                        label: Some("wp_render.layer_uniform"),
                        contents: bytemuck::bytes_of(&layer.globals),
                        usage: wgpu::BufferUsages::UNIFORM,
                    });
                let bind = self.make_bind_group(&ub, &layer.view);
                let vb = self
                    .device
                    .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                        label: Some("wp_render.layer_vertices"),
                        contents: bytemuck::cast_slice(&layer.vertices),
                        usage: wgpu::BufferUsages::VERTEX,
                    });
                layer_binds.push(bind);
                layer_vbufs.push(vb);
                keep_buffers.push(ub);
            }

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
                    .iter()
                    .find(|(id, _)| *id == layer.shader.as_str())
                    .or_else(|| self.layer_pipelines.first())
                    .map(|(_, p)| p)
                    .unwrap();
                pass.set_pipeline(pipeline);
                pass.set_bind_group(0, &layer_binds[i], &[]);
                pass.set_vertex_buffer(0, layer_vbufs[i].slice(..));
                pass.draw(0..6, 0..1);
            }
        }

        // ---- pass 3: global post shader ----
        let post_uniform = self
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("wp_render.post_uniform"),
                contents: bytemuck::bytes_of(&post_globals),
                usage: wgpu::BufferUsages::UNIFORM,
            });
        keep_buffers.push(post_uniform);
        let post_bind = self.make_bind_group(keep_buffers.last().unwrap(), &scene_view);
        keep_bind_groups.push(post_bind);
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
                .iter()
                .find(|(id, _)| *id == post_shader)
                .or_else(|| {
                    self.post_pipelines
                        .iter()
                        .find(|(id, _)| *id == "post_processing")
                })
                .map(|(_, p)| p)
                .unwrap();
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, keep_bind_groups.last().unwrap(), &[]);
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
        let out_tex = &targets.as_ref().unwrap().out_tex;
        let rgba = read_texture_reuse(device, queue, readback_buf, out_tex, width, height)?;
        drop(layer_binds);
        drop(layer_vbufs);
        drop(keep_bind_groups);
        drop(keep_buffers);
        Ok(RenderOutput {
            width,
            height,
            rgba,
            errors,
        })
    }

    fn make_bind_group(
        &self,
        uniform: &wgpu::Buffer,
        texture_view: &wgpu::TextureView,
    ) -> wgpu::BindGroup {
        self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("wp_render.bind_group"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(texture_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
            ],
        })
    }

    /// Returns the GPU texture for a layer, rasterizing only on cache miss.
    #[allow(clippy::type_complexity)]
    fn get_layer_texture(
        &mut self,
        layer: &Layer,
    ) -> Result<(wgpu::TextureView, u32, u32, f32, f32), String> {
        let key = layer_cache_key(layer);
        self.tex_clock += 1;
        let clock = self.tex_clock;
        if let Some(cached) = self.tex_cache.get(&key) {
            self.tex_last_used.insert(key, clock);
            return Ok((
                cached.view.clone(),
                cached.width,
                cached.height,
                cached.baseline,
                cached.ascent,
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
        let cached = make_texture_cached(&self.device, &self.queue, &raster, &key)?;
        let result = (
            cached.view.clone(),
            cached.width,
            cached.height,
            cached.baseline,
            cached.ascent,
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

fn layer_cache_key(layer: &Layer) -> String {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    match layer.kind.as_str() {
        "text" => {
            layer.text.hash(&mut h);
            layer.font_path.hash(&mut h);
            layer.font_size.hash(&mut h);
            layer.h_align.hash(&mut h);
            layer.device_info.hash(&mut h);
            format!("text:{:x}", h.finish())
        }
        _ => {
            layer.texture_path.hash(&mut h);
            layer.svg_source.hash(&mut h);
            if !layer.texture_path.trim().is_empty() && layer.svg_source.trim().is_empty() {
                if let Ok(meta) = std::fs::metadata(layer.texture_path.trim()) {
                    if let Ok(modified) = meta.modified() {
                        modified.hash(&mut h);
                    }
                }
            }
            format!("img:{:x}", h.finish())
        }
    }
}

fn background_globals(
    layer: &Layer,
    shader: &str,
    width: u32,
    height: u32,
    time_override: Option<f32>,
) -> Globals {
    let def = background_def(shader);
    let mut g = Globals::default();
    g.color_a = layer.color_a.to_array();
    g.color_b = layer.color_b.to_array();
    g.v0[0] = layer.angle;
    g.v0[1] = layer_param_f32(layer, def, "scale");
    g.v0[2] = time_override.unwrap_or_else(|| layer_param_f32(layer, def, "time"));
    g.v0[3] = layer_param_f32(layer, def, "brightness");
    let extra = match shader {
        "dots" => layer_param_f32(layer, def, "dot_ratio"),
        "stripes" => layer_param_f32(layer, def, "stripe_ratio"),
        _ => 0.0,
    };
    g.v2[2] = extra;
    let kind = match layer.bg_type.as_str() {
        "solid" => 0.0,
        "radial_gradient" => 2.0,
        _ => 1.0,
    };
    g.v3 = [
        width as f32,
        height as f32,
        layer.opacity.clamp(0.0, 1.0),
        kind,
    ];
    g
}

fn layer_globals(layer: &Layer, shader: &str, width: u32, height: u32) -> Globals {
    let def = layer_def(shader);
    let mut g = Globals::default();
    let is_text = layer.kind == "text";
    g.color_d = if is_text {
        layer.color.to_array()
    } else {
        [1.0, 1.0, 1.0, 1.0]
    };
    g.v3[0] = width as f32;
    g.v3[1] = height as f32;
    g.v3[2] = layer.opacity.clamp(0.0, 1.0);
    let param = |name: &str| layer_param_f32(layer, def, name);
    let color_param = |name: &str| -> Color {
        let default = def
            .params
            .iter()
            .find(|p| p.name == name && p.kind == ParamKind::Color)
            .map(|p| p.color_default)
            .unwrap_or(Color::white());
        layer.color_param(name, default)
    };
    match shader {
        "text_outline" => {
            g.color_e = color_param("outline_color").to_array();
            g.v4 = [param("width"), param("strength"), 0.0, 0.0];
        }
        "text_glow" => {
            g.color_e = color_param("glow_color").to_array();
            g.v4 = [0.0, 0.0, param("intensity"), param("radius")];
        }
        "text_gradient_fill" => {
            g.color_a = color_param("color_a").to_array();
            g.color_b = color_param("color_b").to_array();
            g.v0[0] = param("angle");
        }
        _ => {}
    }
    g
}

fn post_globals(project: &Project, shader: &str) -> Globals {
    let def = wp_core::shaders::global_def(shader);
    let mut g = Globals::default();
    if shader == "duotone" {
        let color_default = |name: &str| -> Color {
            def.params
                .iter()
                .find(|p| p.name == name)
                .map(|p| p.color_default)
                .unwrap_or(Color::white())
        };
        let color_of = |name: &str| -> Color {
            match project.global_shader_params.get(name) {
                Some(serde_json::Value::String(s)) => {
                    Color::from_hex(s).unwrap_or_else(|| color_default(name))
                }
                _ => color_default(name),
            }
        };
        g.color_a = color_of("color_a").to_array();
        g.color_b = color_of("color_b").to_array();
        let amount = project
            .global_shader_params
            .get("amount")
            .and_then(|v| v.as_f64())
            .map(|v| v as f32)
            .unwrap_or(1.0);
        g.v2[2] = amount;
        return g;
    }
    // post_processing: start with effect defaults, then project effects, then
    // explicit global_shader_params overrides.
    let p = |name: &str| -> f32 {
        def.params
            .iter()
            .find(|d| d.name == name)
            .map(|d| d.default)
            .unwrap_or(0.0)
    };
    let mut noise_amount = 0.0f32;
    let mut noise_scale = p("noise_scale");
    let mut grain_amount = 0.0f32;
    let mut grain_scale = p("grain_scale");
    let mut vignette_amount = 0.0f32;
    let mut vignette_softness = p("vignette_softness");
    let _ = (&mut noise_amount, &mut grain_amount, &mut vignette_amount);
    for effect in &project.effects {
        if !effect.enabled() {
            continue;
        }
        match effect.kind.as_str() {
            "noise" => {
                noise_amount = effect.f32_param("amount", 0.5);
                noise_scale = effect.f32_param("scale", 8.0);
            }
            "grain" => {
                grain_amount = effect.f32_param("amount", 0.3);
                grain_scale = effect.f32_param("scale", 4.0);
            }
            "vignette" => {
                vignette_amount = effect.f32_param("amount", 0.5);
                vignette_softness = effect.f32_param("softness", 0.5);
            }
            _ => {}
        }
    }
    let override_f32 = |map: &wp_core::Params, key: &str, current: &mut f32| {
        if let Some(v) = map.get(key).and_then(|v| v.as_f64()) {
            *current = v as f32;
        }
    };
    override_f32(
        &project.global_shader_params,
        "noise_amount",
        &mut noise_amount,
    );
    override_f32(
        &project.global_shader_params,
        "noise_scale",
        &mut noise_scale,
    );
    override_f32(
        &project.global_shader_params,
        "grain_amount",
        &mut grain_amount,
    );
    override_f32(
        &project.global_shader_params,
        "grain_scale",
        &mut grain_scale,
    );
    override_f32(
        &project.global_shader_params,
        "vignette_amount",
        &mut vignette_amount,
    );
    override_f32(
        &project.global_shader_params,
        "vignette_softness",
        &mut vignette_softness,
    );
    g.v1 = [noise_amount, noise_scale, grain_amount, grain_scale];
    g.v2[0] = vignette_amount;
    g.v2[1] = vignette_softness;
    g
}

struct Geometry {
    /// Canvas pixels TL, TR, BR, BL.
    canvas_corners: [[f32; 2]; 4],
    /// Normalized canvas coords TL, TR, BR, BL.
    norm_corners: [[f32; 2]; 4],
}

impl Geometry {
    fn vertices_ncd(&self, width: f32, height: f32, cw: f32, ch: f32) -> Vec<QuadVertex> {
        let _ = (width, height);
        let ndc = |p: [f32; 2]| -> [f32; 2] {
            let nx = p[0] / cw * 2.0 - 1.0;
            let ny = 1.0 - p[1] / ch * 2.0;
            [nx, ny]
        };
        let c = self.canvas_corners;
        let uvs = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
        let v = |i: usize| QuadVertex {
            pos: ndc(c[i]),
            uv: uvs[i],
        };
        vec![v(0), v(1), v(2), v(0), v(2), v(3)]
    }
}

fn compute_layer_geometry(
    layer: &Layer,
    tex_w: u32,
    tex_h: u32,
    cw: f32,
    ch: f32,
    baseline: f32,
    ascent: f32,
) -> Geometry {
    let tw = tex_w as f32;
    let th = tex_h as f32;
    let is_text = layer.kind == "text";
    let mut pos = layer.position;
    let mut scale = layer.scale;
    let mut rot = layer.rotation;

    if layer.fit_mode != "custom" && !is_text {
        let mode = layer.fit_mode.as_str();
        let sx = cw / tw;
        let sy = ch / th;
        let mut s = 0.0;
        match mode {
            "fit" => s = sx.min(sy),
            "fill" => s = sx.max(sy),
            "stretch" => {
                scale.x = sx;
                scale.y = sy;
            }
            "center" => s = 1.0,
            "keep_aspect" => s = sx.min(sy).min(1.0),
            _ => {
                s = 0.0;
            }
        }
        if mode != "stretch" && mode != "custom" && mode != "" {
            scale.x = s;
            scale.y = s;
        }
        rot = 0.0;
        pos.x = 0.5 - scale.x * ((0.5 - layer.anchor.x) * tw) / cw;
        pos.y = 0.5 - scale.y * ((0.5 - layer.anchor.y) * th) / ch;
    }

    let baseline_mode = layer.baseline && layer.kind == "text";
    let ax = if baseline_mode { 0.0 } else { layer.anchor.x };
    let ay = if baseline_mode { 0.0 } else { layer.anchor.y };
    let shift = if baseline_mode {
        baseline.max(ascent)
    } else {
        0.0
    };

    let c = rot.cos();
    let s = rot.sin();
    let uvs = [(0.0f32, 0.0f32), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)];
    let mut canvas_corners = [[0.0f32; 2]; 4];
    let mut norm_corners = [[0.0f32; 2]; 4];
    for (i, (u, v)) in uvs.iter().enumerate() {
        let lx = (*u - ax) * tw * scale.x;
        let ly = (*v - ay) * th * scale.y - shift * scale.y;
        let rx = c * lx - s * ly;
        let ry = s * lx + c * ly;
        let cx = pos.x * cw + rx;
        let cy = pos.y * ch + ry;
        canvas_corners[i] = [cx, cy];
        norm_corners[i] = [cx / cw, cy / ch];
    }
    Geometry {
        canvas_corners,
        norm_corners,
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

fn make_texture_cached(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    raster: &RasterImage,
    label: &str,
) -> Result<CachedTexture, String> {
    if raster.width == 0
        || raster.height == 0
        || raster.rgba.len() < (raster.width * raster.height * 4) as usize
    {
        return Err(format!("invalid raster for {label}"));
    }
    let (texture, view) = make_texture(
        device,
        queue,
        raster.width,
        raster.height,
        &raster.rgba,
        label,
    );
    let _ = texture;
    Ok(CachedTexture {
        width: raster.width,
        height: raster.height,
        baseline: raster.baseline,
        ascent: raster.ascent,
        view,
    })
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

fn read_texture_reuse(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    slot: &mut Option<(u64, wgpu::Buffer)>,
    texture: &wgpu::Texture,
    width: u32,
    height: u32,
) -> Result<Vec<u8>, String> {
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
    let mut out = Vec::with_capacity((unpadded * height) as usize);
    for row in 0..height {
        let start = (row * padded) as usize;
        out.extend_from_slice(&mapped[start..start + unpadded as usize]);
    }
    drop(mapped);
    buffer.unmap();
    Ok(out)
}

// ---------------------------------------------------------------------------
// Hit testing helpers (shared with the editor UI)
// ---------------------------------------------------------------------------

fn point_in_quad(p: [f32; 2], q: &[[f32; 2]; 4]) -> bool {
    let mut sign = 0.0f32;
    for i in 0..4 {
        let a = q[i];
        let b = q[(i + 1) % 4];
        let cross = (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0]);
        if cross.abs() < 1e-7 {
            continue;
        }
        let s = cross.signum();
        if sign == 0.0 {
            sign = s;
        } else if s != sign {
            return false;
        }
    }
    true
}

/// Topmost layer (index into `Project::layers`) containing the normalized point.
pub fn hit_test(geometries: &[LayerGeometry], nx: f32, ny: f32) -> Option<usize> {
    for g in geometries.iter().rev() {
        if point_in_quad([nx, ny], &g.corners) {
            return Some(g.layer_index);
        }
    }
    None
}

/// Corners of a layer in normalized canvas coordinates: TL, TR, BR, BL.
pub fn geometry_for_layer(
    geometries: &[LayerGeometry],
    layer_index: usize,
) -> Option<[[f32; 2]; 4]> {
    geometries
        .iter()
        .find(|g| g.layer_index == layer_index)
        .map(|g| g.corners)
}
