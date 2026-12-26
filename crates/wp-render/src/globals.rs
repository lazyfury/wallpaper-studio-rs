//! Uniform packing for the WGSL `Globals` struct (background, layer and post
//! passes) plus the layer texture cache key.

use std::hash::{Hash, Hasher};

use bytemuck::{Pod, Zeroable};
use wp_core::shaders::{background_def, global_def, layer_def, layer_param_f32, ParamKind};
use wp_core::{param_color, param_f32, Color, Layer, Project};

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

pub fn background_globals(
    layer: &Layer,
    shader: &str,
    width: u32,
    height: u32,
    time_override: Option<f32>,
) -> Globals {
    let def = background_def(shader);
    let p = |name: &str| layer_param_f32(layer, def, name);
    // Per-shader extra params in v2 slots (see shaders.wgsl header):
    //   dots: v2[2]=dot_ratio      stripes: v2[2]=stripe_ratio
    //   conic: v2[0]=repeat
    //   waves: v2[0]=amplitude     v2[1]=frequency
    //   grid: v2[0]=line_ratio     v2[1]=major_every   v2[2]=major_ratio
    //   starfield: v2[0]=density   v2[1]=twinkle       v2[2]=seed
    let mut v2 = [0.0f32; 4];
    match shader {
        "dots" => v2[2] = p("dot_ratio"),
        "stripes" => v2[2] = p("stripe_ratio"),
        "conic_gradient" => v2[0] = p("repeat"),
        "waves" => {
            v2[0] = p("amplitude");
            v2[1] = p("frequency");
        }
        "grid" => {
            v2[0] = p("line_ratio");
            v2[1] = p("major_every");
            v2[2] = p("major_ratio");
        }
        "starfield" => {
            v2[0] = p("density");
            v2[1] = p("twinkle");
            v2[2] = p("seed");
        }
        _ => {}
    }
    let kind = match layer.bg_type.as_str() {
        "solid" => 0.0,
        "radial_gradient" => 2.0,
        _ => 1.0,
    };
    Globals {
        color_a: layer.color_a.to_array(),
        color_b: layer.color_b.to_array(),
        v0: [
            layer.angle,
            p("scale"),
            time_override.unwrap_or_else(|| p("time")),
            p("brightness"),
        ],
        v2,
        v3: [
            width as f32,
            height as f32,
            layer.opacity.clamp(0.0, 1.0),
            kind,
        ],
        ..Default::default()
    }
}

pub fn layer_globals(layer: &Layer, shader: &str, width: u32, height: u32) -> Globals {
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
        "drop_shadow" => {
            g.color_e = color_param("shadow_color").to_array();
            g.v4 = [
                param("offset_x"),
                param("offset_y"),
                param("radius"),
                param("opacity"),
            ];
        }
        "gradient_map" => {
            g.color_a = color_param("color_a").to_array();
            g.color_b = color_param("color_b").to_array();
            g.v0[0] = param("amount");
        }
        "color_adjust" => {
            g.v0 = [
                param("brightness"),
                param("contrast"),
                param("saturation"),
                0.0,
            ];
        }
        _ => {}
    }
    g
}

pub fn post_globals(project: &Project, shader: &str) -> Globals {
    let def = global_def(shader);
    let mut g = Globals::default();
    if shader == "duotone" {
        let color_default = |name: &str| -> Color {
            def.params
                .iter()
                .find(|p| p.name == name)
                .map(|p| p.color_default)
                .unwrap_or(Color::white())
        };
        let color_of =
            |name: &str| param_color(&project.global_shader_params, name, color_default(name));
        g.color_a = color_of("color_a").to_array();
        g.color_b = color_of("color_b").to_array();
        g.v2[2] = param_f32(&project.global_shader_params, "amount", 1.0);
        return g;
    }
    let p = |name: &str| -> f32 {
        let default = def
            .params
            .iter()
            .find(|d| d.name == name)
            .map(|d| d.default)
            .unwrap_or(0.0);
        param_f32(&project.global_shader_params, name, default)
    };
    match shader {
        "color_grading" => {
            g.v1 = [
                p("brightness"),
                p("contrast"),
                p("saturation"),
                p("temperature"),
            ];
            g.v2[0] = p("tint");
            return g;
        }
        "chromatic_aberration" => {
            g.v0[0] = p("amount");
            g.v0[1] = p("angle");
            return g;
        }
        _ => {}
    }
    // post_processing: start with effect defaults, then project effects, then
    // explicit global_shader_params overrides.
    let default_of = |name: &str| -> f32 {
        def.params
            .iter()
            .find(|d| d.name == name)
            .map(|d| d.default)
            .unwrap_or(0.0)
    };
    let mut noise_amount = 0.0f32;
    let mut noise_scale = default_of("noise_scale");
    let mut grain_amount = 0.0f32;
    let mut grain_scale = default_of("grain_scale");
    let mut vignette_amount = 0.0f32;
    let mut vignette_softness = default_of("vignette_softness");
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
    let params = &project.global_shader_params;
    noise_amount = param_f32(params, "noise_amount", noise_amount);
    noise_scale = param_f32(params, "noise_scale", noise_scale);
    grain_amount = param_f32(params, "grain_amount", grain_amount);
    grain_scale = param_f32(params, "grain_scale", grain_scale);
    vignette_amount = param_f32(params, "vignette_amount", vignette_amount);
    vignette_softness = param_f32(params, "vignette_softness", vignette_softness);
    g.v1 = [noise_amount, noise_scale, grain_amount, grain_scale];
    g.v2[0] = vignette_amount;
    g.v2[1] = vignette_softness;
    g
}

/// Stable cache key for a layer's rasterized texture. Keyed on everything that
/// affects rasterization (not transforms/colour/fit mode).
pub fn layer_cache_key(layer: &Layer) -> String {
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

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;
    use wp_core::shaders::{background_shaders, global_shaders, layer_shaders, NO_SHADER};
    use wp_core::Effect;

    fn bg(shader: &str) -> Layer {
        let mut l = Layer::background();
        l.shader_path = format!("res://shaders/{shader}.gdshader");
        l
    }

    #[test]
    fn background_gradient_solid_linear_radial_pack_kind_and_opacity() {
        for (bg_type, kind) in [
            ("solid", 0.0),
            ("linear_gradient", 1.0),
            ("radial_gradient", 2.0),
        ] {
            let mut l = bg("gradient");
            l.bg_type = bg_type.into();
            l.opacity = 0.5;
            l.angle = 0.75;
            let g = background_globals(&l, "gradient", 800, 600, None);
            assert_eq!(g.v3, [800.0, 600.0, 0.5, kind]);
            assert_eq!(g.v0[0], 0.75);
        }
        // Unknown bg_type falls back to linear.
        let mut l = bg("gradient");
        l.bg_type = "bogus".into();
        assert_eq!(background_globals(&l, "gradient", 1, 1, None).v3[3], 1.0);
    }

    #[test]
    fn background_time_override_and_dot_stripe_ratios() {
        let mut l = bg("nebula");
        l.set_f32_param("time", 2.5);
        l.set_f32_param("brightness", 3.0);
        l.set_f32_param("scale", 1.5);
        let g = background_globals(&l, "nebula", 100, 100, None);
        assert_eq!(g.v0[1], 1.5);
        assert_eq!(g.v0[2], 2.5);
        assert_eq!(g.v0[3], 3.0);
        let g = background_globals(&l, "nebula", 100, 100, Some(0.25));
        assert_eq!(g.v0[2], 0.25, "preview playback overrides stored time");

        let mut d = bg("dots");
        d.set_f32_param("dot_ratio", 0.8);
        assert_eq!(background_globals(&d, "dots", 1, 1, None).v2[2], 0.8);
        let mut s = bg("stripes");
        s.set_f32_param("stripe_ratio", 0.15);
        assert_eq!(background_globals(&s, "stripes", 1, 1, None).v2[2], 0.15);
        assert_eq!(
            background_globals(&bg("aurora"), "aurora", 1, 1, None).v2[2],
            0.0
        );
    }

    #[test]
    fn background_params_default_set_used_from_project() {
        let l = bg("dots");
        let g = background_globals(&l, "dots", 1, 1, None);
        assert_eq!(g.v0[1], 14.0);
        assert_eq!(g.v2[2], 0.55);
    }

    #[test]
    fn layer_shader_globals_pack_params_and_colors() {
        let mut l = Layer::text_layer("x");
        l.scale = wp_core::Vec2::new(1.0, 1.0);
        l.opacity = 0.4;
        l.color = Color::from_hex("#112233ff").unwrap();

        let g = layer_globals(&l, NO_SHADER, 640, 480);
        assert_eq!(g.color_d, l.color.to_array());
        assert_eq!(g.v3, [640.0, 480.0, 0.4, 0.0]);

        // Image layers ignore the text colour (use white).
        let img = Layer::image("image");
        assert_eq!(layer_globals(&img, NO_SHADER, 1, 1).color_d, [1.0; 4]);

        l.shader_params
            .insert("outline_color".into(), Value::String("#ff0000ff".into()));
        l.set_f32_param("width", 0.1);
        l.set_f32_param("strength", 0.6);
        let g = layer_globals(&l, "text_outline", 10, 10);
        assert_eq!(g.color_e, [1.0, 0.0, 0.0, 1.0]);
        assert_eq!(g.v4, [0.1, 0.6, 0.0, 0.0]);

        let mut glow = Layer::text_layer("x");
        glow.set_f32_param("intensity", 1.7);
        glow.set_f32_param("radius", 0.2);
        let g = layer_globals(&glow, "text_glow", 10, 10);
        assert_eq!(g.v4, [0.0, 0.0, 1.7, 0.2]);

        let mut grad = Layer::text_layer("x");
        grad.set_color_param("color_a", Color::from_hex("#010203ff").unwrap());
        grad.set_color_param("color_b", Color::from_hex("#040506ff").unwrap());
        grad.set_f32_param("angle", 1.25);
        let g = layer_globals(&grad, "text_gradient_fill", 10, 10);
        assert_eq!(g.color_a, [1.0 / 255.0, 2.0 / 255.0, 3.0 / 255.0, 1.0]);
        assert_eq!(g.color_b, [4.0 / 255.0, 5.0 / 255.0, 6.0 / 255.0, 1.0]);
        assert_eq!(g.v0[0], 1.25);
    }

    #[test]
    fn post_processing_effects_and_overrides_precedence() {
        let mut p = Project::showcase();
        p.effects = vec![
            Effect {
                kind: "grain".into(),
                params: [
                    ("amount".to_string(), Value::from(0.25)),
                    ("scale".to_string(), Value::from(6.0)),
                ]
                .into_iter()
                .collect(),
            },
            Effect {
                kind: "vignette".into(),
                params: [
                    ("amount".to_string(), Value::from(0.4)),
                    ("softness".to_string(), Value::from(0.3)),
                ]
                .into_iter()
                .collect(),
            },
            Effect {
                kind: "noise".into(),
                params: [
                    ("enabled".to_string(), Value::Bool(false)),
                    ("amount".to_string(), Value::from(0.9)),
                ]
                .into_iter()
                .collect(),
            },
        ];
        p.global_shader_params
            .insert("grain_amount".into(), Value::from(0.75));
        let g = post_globals(&p, "post_processing");
        assert_eq!(g.v1[0], 0.0, "disabled noise effect is skipped");
        assert_eq!(g.v1[1], 8.0);
        assert_eq!(g.v1[2], 0.75, "global_shader_params override effects");
        assert_eq!(g.v1[3], 6.0);
        assert_eq!(g.v2[0], 0.4);
        assert_eq!(g.v2[1], 0.3);
    }

    #[test]
    fn duotone_accepts_hex_strings_and_legacy_color_objects() {
        let mut p = Project {
            global_shader: "res://shaders/duotone.gdshader".into(),
            ..Project::default()
        };
        p.global_shader_params
            .insert("color_a".into(), Value::String("#ff0000ff".into()));
        p.global_shader_params.insert(
            "color_b".into(),
            serde_json::json!({ "r": 0.0, "g": 0.0, "b": 1.0, "a": 1.0 }),
        );
        p.global_shader_params
            .insert("amount".into(), Value::from(0.5));
        let g = post_globals(&p, "duotone");
        assert_eq!(g.color_a, [1.0, 0.0, 0.0, 1.0]);
        assert_eq!(g.color_b, [0.0, 0.0, 1.0, 1.0]);
        assert_eq!(g.v2[2], 0.5);
        // Absent params fall back to registry defaults.
        let g = post_globals(&Project::default(), "duotone");
        assert_eq!(g.v2[2], 1.0);
        assert_ne!(g.color_a, [0.0; 4]);
    }

    #[test]
    fn every_registered_param_affects_packed_globals() {
        // Background shaders.
        for def in background_shaders() {
            for param in def.params {
                if param.kind != ParamKind::Float {
                    continue;
                }
                let default_val = param.default;
                let new_val = if default_val == param.max {
                    param.min
                } else {
                    param.max
                };
                let base = bg(def.id);
                let mut changed = base.clone();
                changed.set_f32_param(param.name, new_val);
                let a = background_globals(&base, def.id, 100, 100, None);
                let b = background_globals(&changed, def.id, 100, 100, None);
                assert_ne!(
                    bytemuck::bytes_of(&a),
                    bytemuck::bytes_of(&b),
                    "background shader {} param {} is registered but never packed",
                    def.id,
                    param.name
                );
            }
        }
        // Layer shaders.
        for def in layer_shaders() {
            for param in def.params {
                let base = Layer::text_layer("x");
                let mut changed = base.clone();
                changed.shader_params.insert(
                    param.name.into(),
                    match param.kind {
                        ParamKind::Float => {
                            let new_val = if param.default == param.max {
                                param.min
                            } else {
                                param.max
                            };
                            Value::from(new_val as f64)
                        }
                        ParamKind::Color => {
                            let new = if param.color_default == Color::white() {
                                Color::black()
                            } else {
                                Color::white()
                            };
                            Value::String(new.to_hex())
                        }
                    },
                );
                let a = layer_globals(&base, def.id, 100, 100);
                let b = layer_globals(&changed, def.id, 100, 100);
                assert_ne!(
                    bytemuck::bytes_of(&a),
                    bytemuck::bytes_of(&b),
                    "layer shader {} param {} is registered but never packed",
                    def.id,
                    param.name
                );
            }
        }
        // Global shaders.
        for def in global_shaders() {
            let base = Project::default();
            let mut changed = base.clone();
            for param in def.params {
                let mut c = base.clone();
                let value = match param.kind {
                    ParamKind::Float => {
                        let new_val = if param.default == param.max {
                            param.min
                        } else {
                            param.max
                        };
                        Value::from(new_val as f64)
                    }
                    ParamKind::Color => {
                        let new = if param.color_default == Color::white() {
                            Color::black()
                        } else {
                            Color::white()
                        };
                        Value::String(new.to_hex())
                    }
                };
                c.global_shader_params.insert(param.name.into(), value);
                let a = post_globals(&base, def.id);
                let b = post_globals(&c, def.id);
                assert_ne!(
                    bytemuck::bytes_of(&a),
                    bytemuck::bytes_of(&b),
                    "global shader {} param {} is registered but never packed",
                    def.id,
                    param.name
                );
                changed = c;
            }
            let _ = changed;
        }
    }

    #[test]
    fn new_background_shaders_pack_their_extra_params() {
        let mut c = bg("conic_gradient");
        c.set_f32_param("repeat", 3.0);
        let g = background_globals(&c, "conic_gradient", 10, 10, None);
        assert_eq!(g.v2[0], 3.0);
        assert_eq!(g.v0[0], c.angle, "layer angle is always v0.x");

        let mut w = bg("waves");
        w.set_f32_param("scale", 3.0);
        w.set_f32_param("amplitude", 0.8);
        w.set_f32_param("frequency", 4.0);
        let g = background_globals(&w, "waves", 10, 10, None);
        assert_eq!(g.v0[1], 3.0);
        assert_eq!(g.v2[0], 0.8);
        assert_eq!(g.v2[1], 4.0);

        let mut gr = bg("grid");
        gr.set_f32_param("scale", 20.0);
        gr.set_f32_param("line_ratio", 0.1);
        gr.set_f32_param("major_every", 5.0);
        gr.set_f32_param("major_ratio", 2.5);
        let g = background_globals(&gr, "grid", 10, 10, None);
        assert_eq!(g.v0[1], 20.0);
        assert_eq!(g.v2, [0.1, 5.0, 2.5, 0.0]);

        let mut st = bg("starfield");
        st.set_f32_param("density", 0.5);
        st.set_f32_param("twinkle", 0.9);
        st.set_f32_param("seed", 42.0);
        st.set_f32_param("time", 1.5);
        let g = background_globals(&st, "starfield", 10, 10, None);
        assert_eq!(g.v2, [0.5, 0.9, 42.0, 0.0]);
        assert_eq!(g.v0[2], 1.5);
        let g = background_globals(&st, "starfield", 10, 10, Some(4.0));
        assert_eq!(g.v0[2], 4.0, "starfield respects preview time override");
    }

    #[test]
    fn new_layer_shaders_pack_their_params() {
        let mut shadow = Layer::text_layer("x");
        shadow
            .shader_params
            .insert("shadow_color".into(), Value::String("#0000ffff".into()));
        shadow.set_f32_param("offset_x", -0.05);
        shadow.set_f32_param("offset_y", 0.1);
        shadow.set_f32_param("radius", 0.03);
        shadow.set_f32_param("opacity", 0.4);
        let g = layer_globals(&shadow, "drop_shadow", 10, 10);
        assert_eq!(g.color_e, [0.0, 0.0, 1.0, 1.0]);
        assert_eq!(g.v4, [-0.05, 0.1, 0.03, 0.4]);

        let mut map = Layer::text_layer("x");
        map.set_color_param("color_a", Color::from_hex("#112233ff").unwrap());
        map.set_color_param("color_b", Color::from_hex("#aabbccff").unwrap());
        map.set_f32_param("amount", 0.7);
        let g = layer_globals(&map, "gradient_map", 10, 10);
        assert_eq!(g.color_a, [17.0 / 255.0, 34.0 / 255.0, 51.0 / 255.0, 1.0]);
        assert_eq!(
            g.color_b,
            [170.0 / 255.0, 187.0 / 255.0, 204.0 / 255.0, 1.0]
        );
        assert_eq!(g.v0[0], 0.7);

        let mut adj = Layer::text_layer("x");
        adj.set_f32_param("brightness", 1.2);
        adj.set_f32_param("contrast", 0.8);
        adj.set_f32_param("saturation", 1.5);
        let g = layer_globals(&adj, "color_adjust", 10, 10);
        assert_eq!(g.v0, [1.2, 0.8, 1.5, 0.0]);
    }

    #[test]
    fn new_global_shaders_pack_their_params() {
        let mut p = Project::showcase();
        p.global_shader = "res://shaders/color_grading.gdshader".into();
        p.global_shader_params
            .insert("brightness".into(), Value::from(1.1));
        p.global_shader_params
            .insert("contrast".into(), Value::from(0.9));
        p.global_shader_params
            .insert("saturation".into(), Value::from(1.4));
        p.global_shader_params
            .insert("temperature".into(), Value::from(0.5));
        p.global_shader_params
            .insert("tint".into(), Value::from(-0.25));
        let g = post_globals(&p, "color_grading");
        assert_eq!(g.v1, [1.1, 0.9, 1.4, 0.5]);
        assert_eq!(g.v2[0], -0.25);
        // Defaults come from the registry when params are absent.
        let g = post_globals(&Project::default(), "color_grading");
        assert_eq!(g.v1, [1.0, 1.0, 1.0, 0.0]);
        assert_eq!(g.v2[0], 0.0);

        let mut p = Project::default();
        p.global_shader_params
            .insert("amount".into(), Value::from(0.02));
        p.global_shader_params
            .insert("angle".into(), Value::from(1.25));
        let g = post_globals(&p, "chromatic_aberration");
        assert_eq!(g.v0[0], 0.02);
        assert_eq!(g.v0[1], 1.25);
    }

    #[test]
    fn cache_keys_track_raster_inputs_only() {
        let mut a = Layer::text_layer("hello");
        let k = layer_cache_key(&a);
        // Transform/colour changes must not invalidate the rasterized texture.
        a.position = wp_core::Vec2::new(0.1, 0.9);
        a.color = Color::black();
        a.opacity = 0.2;
        assert_eq!(layer_cache_key(&a), k);
        // Rasterization inputs must invalidate it.
        a.text = "hello!".into();
        let k2 = layer_cache_key(&a);
        assert_ne!(k2, k);
        a.h_align = "center".into();
        assert_ne!(layer_cache_key(&a), k2);

        let mut img = Layer::image("image");
        img.texture_path = "/tmp/a.png".into();
        let ik = layer_cache_key(&img);
        assert_eq!(layer_cache_key(&img), ik);
        img.svg_source = "<svg/>".into();
        assert_ne!(layer_cache_key(&img), ik);
    }
}
