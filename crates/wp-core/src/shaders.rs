//! Shader registry metadata: the Rust equivalent of the original's `.gdshader`
//! uniform list, used by both the renderer (defaults/uniform packing/pipeline
//! entries) and the editor UI (parameter controls).

use crate::color::Color;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParamKind {
    Float,
    Color,
}

#[derive(Clone, Copy, Debug)]
pub struct ParamDef {
    pub name: &'static str,
    pub label: &'static str,
    pub kind: ParamKind,
    pub default: f32,
    pub min: f32,
    pub max: f32,
    pub step: f32,
    pub color_default: Color,
}

impl ParamDef {
    pub const fn float(
        name: &'static str,
        label: &'static str,
        default: f32,
        min: f32,
        max: f32,
        step: f32,
    ) -> Self {
        Self {
            name,
            label,
            kind: ParamKind::Float,
            default,
            min,
            max,
            step,
            color_default: Color::white(),
        }
    }
    pub const fn color(name: &'static str, label: &'static str, default: Color) -> Self {
        Self {
            name,
            label,
            kind: ParamKind::Color,
            default: 0.0,
            min: 0.0,
            max: 1.0,
            step: 0.0,
            color_default: default,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct ShaderDef {
    pub id: &'static str,
    pub label: &'static str,
    /// WGSL fragment entry point in `crates/wp-render/src/shaders.wgsl`.
    pub entry: &'static str,
    pub params: &'static [ParamDef],
    /// True when a `time` uniform is animated during preview playback.
    pub has_time: bool,
    /// True when the shader is expensive enough that interactive preview
    /// should first render a low-resolution pass and refine after idle.
    pub heavy: bool,
}

pub const NO_SHADER: &str = "none";

pub fn shader_id(path: &str) -> String {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let file = trimmed.rsplit(['/', '\\']).next().unwrap_or(trimmed);
    let file = file
        .strip_suffix(".gdshader")
        .or_else(|| file.strip_suffix(".wgsl"))
        .unwrap_or(file);
    file.to_string()
}

fn resolve_id(defs: &'static [ShaderDef], path: &str, fallback: &'static str) -> &'static str {
    let id = shader_id(path);
    defs.iter()
        .find(|d| d.id == id)
        .map(|d| d.id)
        .unwrap_or(fallback)
}

pub fn normalize_background_shader(path: &str) -> &'static str {
    resolve_id(BACKGROUND, path, "gradient")
}

pub fn normalize_layer_shader(path: &str) -> &'static str {
    resolve_id(LAYER, path, NO_SHADER)
}

pub fn normalize_global_shader(path: &str) -> &'static str {
    resolve_id(GLOBAL, path, "post_processing")
}

static DOT_RATIO_DEFAULT: ParamDef =
    ParamDef::float("dot_ratio", "Dot Ratio", 0.55, 0.1, 1.0, 0.01);
static STRIPE_RATIO_DEFAULT: ParamDef =
    ParamDef::float("stripe_ratio", "Stripe Ratio", 0.3, 0.05, 1.0, 0.01);

static GRADIENT_PARAMS: &[ParamDef] = &[];
static MESH_PARAMS: &[ParamDef] = &[ParamDef::float("scale", "Scale", 2.0, 0.5, 8.0, 0.05)];
static AURORA_PARAMS: &[ParamDef] = &[ParamDef::float("scale", "Scale", 1.6, 0.5, 8.0, 0.05)];
static DOTS_PARAMS: &[ParamDef] = &[
    ParamDef::float("scale", "Scale", 14.0, 2.0, 60.0, 0.5),
    DOT_RATIO_DEFAULT,
];
static STRIPES_PARAMS: &[ParamDef] = &[
    ParamDef::float("scale", "Scale", 8.0, 2.0, 60.0, 0.5),
    STRIPE_RATIO_DEFAULT,
];
static NEBULA_PARAMS: &[ParamDef] = &[
    ParamDef::float("scale", "Scale", 1.0, 0.25, 4.0, 0.05),
    ParamDef::float("time", "Export Time", 0.0, 0.0, 10.0, 0.05),
    ParamDef::float("brightness", "Brightness", 2.0, 0.25, 4.0, 0.05),
];
static CONIC_PARAMS: &[ParamDef] = &[ParamDef::float("repeat", "Repeat", 1.0, 1.0, 8.0, 1.0)];
static WAVES_PARAMS: &[ParamDef] = &[
    ParamDef::float("scale", "Scale", 2.0, 0.5, 8.0, 0.05),
    ParamDef::float("amplitude", "Amplitude", 0.6, 0.0, 1.0, 0.01),
    ParamDef::float("frequency", "Frequency", 2.0, 0.5, 8.0, 0.05),
];
static GRID_PARAMS: &[ParamDef] = &[
    ParamDef::float("scale", "Scale", 12.0, 2.0, 60.0, 0.5),
    ParamDef::float("line_ratio", "Line Width", 0.06, 0.01, 0.5, 0.005),
    ParamDef::float("major_every", "Major Every", 4.0, 2.0, 10.0, 1.0),
    ParamDef::float("major_ratio", "Major Width", 2.0, 1.0, 4.0, 0.1),
];
static STARFIELD_PARAMS: &[ParamDef] = &[
    ParamDef::float("scale", "Scale", 16.0, 4.0, 60.0, 0.5),
    ParamDef::float("density", "Density", 0.25, 0.0, 1.0, 0.01),
    ParamDef::float("twinkle", "Twinkle", 0.3, 0.0, 1.0, 0.01),
    ParamDef::float("time", "Export Time", 0.0, 0.0, 10.0, 0.05),
    ParamDef::float("seed", "Seed", 0.0, 0.0, 100.0, 1.0),
];

static BACKGROUND: &[ShaderDef] = &[
    ShaderDef {
        id: "gradient",
        label: "Gradient",
        entry: "fs_gradient",
        params: GRADIENT_PARAMS,
        has_time: false,
        heavy: false,
    },
    ShaderDef {
        id: "mesh_gradient",
        label: "Mesh Gradient",
        entry: "fs_mesh",
        params: MESH_PARAMS,
        has_time: false,
        heavy: false,
    },
    ShaderDef {
        id: "aurora",
        label: "Aurora",
        entry: "fs_aurora",
        params: AURORA_PARAMS,
        has_time: false,
        heavy: false,
    },
    ShaderDef {
        id: "dots",
        label: "Dots",
        entry: "fs_dots",
        params: DOTS_PARAMS,
        has_time: false,
        heavy: false,
    },
    ShaderDef {
        id: "stripes",
        label: "Stripes",
        entry: "fs_stripes",
        params: STRIPES_PARAMS,
        has_time: false,
        heavy: false,
    },
    ShaderDef {
        id: "nebula",
        label: "Nebula",
        entry: "fs_nebula",
        params: NEBULA_PARAMS,
        has_time: true,
        heavy: true,
    },
    ShaderDef {
        id: "conic_gradient",
        label: "Conic Gradient",
        entry: "fs_conic_gradient",
        params: CONIC_PARAMS,
        has_time: false,
        heavy: false,
    },
    ShaderDef {
        id: "waves",
        label: "Waves",
        entry: "fs_waves",
        params: WAVES_PARAMS,
        has_time: false,
        heavy: false,
    },
    ShaderDef {
        id: "grid",
        label: "Grid",
        entry: "fs_grid",
        params: GRID_PARAMS,
        has_time: false,
        heavy: false,
    },
    ShaderDef {
        id: "starfield",
        label: "Starfield",
        entry: "fs_starfield",
        params: STARFIELD_PARAMS,
        has_time: true,
        heavy: false,
    },
];

static OUTLINE_PARAMS: &[ParamDef] = &[
    ParamDef::color("outline_color", "Outline Color", Color::black()),
    ParamDef::float("width", "Width", 0.03, 0.0, 0.15, 0.005),
    ParamDef::float("strength", "Strength", 1.0, 0.0, 1.0, 0.01),
];
static GLOW_PARAMS: &[ParamDef] = &[
    ParamDef::color("glow_color", "Glow Color", Color::new(1.0, 0.6, 0.1, 1.0)),
    ParamDef::float("intensity", "Intensity", 0.9, 0.0, 2.0, 0.05),
    ParamDef::float("radius", "Radius", 0.08, 0.0, 0.3, 0.005),
];
static GRADIENT_FILL_PARAMS: &[ParamDef] = &[
    ParamDef::color("color_a", "Color A", Color::new(1.0, 0.9, 0.3, 1.0)),
    ParamDef::color("color_b", "Color B", Color::new(0.9, 0.2, 0.4, 1.0)),
    ParamDef::float("angle", "Angle", 0.0, 0.0, std::f32::consts::TAU, 0.02),
];
static DROP_SHADOW_PARAMS: &[ParamDef] = &[
    ParamDef::color("shadow_color", "Shadow Color", Color::black()),
    ParamDef::float("offset_x", "Offset X", 0.02, -0.25, 0.25, 0.005),
    ParamDef::float("offset_y", "Offset Y", 0.04, -0.25, 0.25, 0.005),
    ParamDef::float("radius", "Radius", 0.02, 0.0, 0.15, 0.005),
    ParamDef::float("opacity", "Shadow Opacity", 0.6, 0.0, 1.0, 0.01),
];
static GRADIENT_MAP_PARAMS: &[ParamDef] = &[
    ParamDef::color("color_a", "Shadow Color", Color::new(0.04, 0.04, 0.08, 1.0)),
    ParamDef::color(
        "color_b",
        "Highlight Color",
        Color::new(0.95, 0.85, 0.6, 1.0),
    ),
    ParamDef::float("amount", "Amount", 1.0, 0.0, 1.0, 0.01),
];
static COLOR_ADJUST_PARAMS: &[ParamDef] = &[
    ParamDef::float("brightness", "Brightness", 1.0, 0.0, 2.0, 0.01),
    ParamDef::float("contrast", "Contrast", 1.0, 0.0, 2.0, 0.01),
    ParamDef::float("saturation", "Saturation", 1.0, 0.0, 2.0, 0.01),
];

static LAYER: &[ShaderDef] = &[
    ShaderDef {
        id: NO_SHADER,
        label: "None",
        entry: "fs_layer",
        params: &[],
        has_time: false,
        heavy: false,
    },
    ShaderDef {
        id: "text_outline",
        label: "Text Outline",
        entry: "fs_text_outline",
        params: OUTLINE_PARAMS,
        has_time: false,
        heavy: false,
    },
    ShaderDef {
        id: "text_glow",
        label: "Text Glow",
        entry: "fs_text_glow",
        params: GLOW_PARAMS,
        has_time: false,
        heavy: false,
    },
    ShaderDef {
        id: "text_gradient_fill",
        label: "Gradient Fill",
        entry: "fs_text_gradient",
        params: GRADIENT_FILL_PARAMS,
        has_time: false,
        heavy: false,
    },
    ShaderDef {
        id: "drop_shadow",
        label: "Drop Shadow",
        entry: "fs_drop_shadow",
        params: DROP_SHADOW_PARAMS,
        has_time: false,
        heavy: false,
    },
    ShaderDef {
        id: "gradient_map",
        label: "Gradient Map",
        entry: "fs_gradient_map",
        params: GRADIENT_MAP_PARAMS,
        has_time: false,
        heavy: false,
    },
    ShaderDef {
        id: "color_adjust",
        label: "Color Adjust",
        entry: "fs_color_adjust",
        params: COLOR_ADJUST_PARAMS,
        has_time: false,
        heavy: false,
    },
];

static POST_PARAMS: &[ParamDef] = &[
    ParamDef::float("noise_amount", "Noise Amount", 0.0, 0.0, 1.0, 0.01),
    ParamDef::float("noise_scale", "Noise Scale", 8.0, 1.0, 64.0, 0.5),
    ParamDef::float("grain_amount", "Grain Amount", 0.0, 0.0, 1.0, 0.01),
    ParamDef::float("grain_scale", "Grain Scale", 4.0, 1.0, 32.0, 0.5),
    ParamDef::float("vignette_amount", "Vignette Amount", 0.0, 0.0, 1.0, 0.01),
    ParamDef::float(
        "vignette_softness",
        "Vignette Softness",
        0.5,
        0.0,
        1.0,
        0.01,
    ),
];

static DUOTONE_PARAMS: &[ParamDef] = &[
    ParamDef::color("color_a", "Shadow Color", Color::new(0.04, 0.04, 0.08, 1.0)),
    ParamDef::color(
        "color_b",
        "Highlight Color",
        Color::new(0.95, 0.85, 0.6, 1.0),
    ),
    ParamDef::float("amount", "Amount", 1.0, 0.0, 1.0, 0.01),
];
static COLOR_GRADING_PARAMS: &[ParamDef] = &[
    ParamDef::float("brightness", "Brightness", 1.0, 0.0, 2.0, 0.01),
    ParamDef::float("contrast", "Contrast", 1.0, 0.0, 2.0, 0.01),
    ParamDef::float("saturation", "Saturation", 1.0, 0.0, 2.0, 0.01),
    ParamDef::float("temperature", "Temperature", 0.0, -1.0, 1.0, 0.01),
    ParamDef::float("tint", "Tint", 0.0, -1.0, 1.0, 0.01),
];
static CHROMATIC_PARAMS: &[ParamDef] = &[
    ParamDef::float("amount", "Amount", 0.004, 0.0, 0.05, 0.001),
    ParamDef::float("angle", "Angle", 0.0, 0.0, std::f32::consts::TAU, 0.02),
];

static GLOBAL: &[ShaderDef] = &[
    ShaderDef {
        id: "post_processing",
        label: "Post Processing",
        entry: "fs_post",
        params: POST_PARAMS,
        has_time: false,
        heavy: false,
    },
    ShaderDef {
        id: "duotone",
        label: "Duotone",
        entry: "fs_duotone",
        params: DUOTONE_PARAMS,
        has_time: false,
        heavy: false,
    },
    ShaderDef {
        id: "color_grading",
        label: "Color Grading",
        entry: "fs_color_grading",
        params: COLOR_GRADING_PARAMS,
        has_time: false,
        heavy: false,
    },
    ShaderDef {
        id: "chromatic_aberration",
        label: "Chromatic Aberration",
        entry: "fs_chromatic_aberration",
        params: CHROMATIC_PARAMS,
        has_time: false,
        heavy: false,
    },
];

pub fn background_shaders() -> &'static [ShaderDef] {
    BACKGROUND
}
pub fn layer_shaders() -> &'static [ShaderDef] {
    LAYER
}
pub fn global_shaders() -> &'static [ShaderDef] {
    GLOBAL
}

pub fn find_shader(defs: &'static [ShaderDef], id: &str) -> Option<&'static ShaderDef> {
    defs.iter().find(|d| d.id == id)
}

pub fn background_def(id: &str) -> &'static ShaderDef {
    find_shader(BACKGROUND, id).unwrap_or(&BACKGROUND[0])
}
pub fn layer_def(id: &str) -> &'static ShaderDef {
    find_shader(LAYER, id).unwrap_or(&LAYER[0])
}
pub fn global_def(id: &str) -> &'static ShaderDef {
    find_shader(GLOBAL, id).unwrap_or(&GLOBAL[0])
}

/// Value of a numeric shader parameter using the registry default when absent.
pub fn layer_param_f32(layer: &crate::project::Layer, def: &ShaderDef, name: &str) -> f32 {
    let default = def
        .params
        .iter()
        .find(|p| p.name == name)
        .map(|p| p.default)
        .unwrap_or(0.0);
    layer.f32_param(name, default)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shader_id_strips_directories_and_extensions() {
        assert_eq!(shader_id("res://shaders/aurora.gdshader"), "aurora");
        assert_eq!(shader_id("text_glow.wgsl"), "text_glow");
        assert_eq!(shader_id("  "), "");
        assert_eq!(
            normalize_background_shader("res://shaders/nebula.gdshader"),
            "nebula"
        );
        assert_eq!(
            normalize_background_shader("res://shaders/starfield.gdshader"),
            "starfield"
        );
        assert_eq!(normalize_background_shader("unknown"), "gradient");
        assert_eq!(
            normalize_layer_shader("res://shaders/text_glow.gdshader"),
            "text_glow"
        );
        assert_eq!(
            normalize_layer_shader("res://shaders/drop_shadow.gdshader"),
            "drop_shadow"
        );
        assert_eq!(normalize_layer_shader(""), NO_SHADER);
        assert_eq!(
            normalize_global_shader("res://shaders/duotone.gdshader"),
            "duotone"
        );
        assert_eq!(
            normalize_global_shader("res://shaders/color_grading.gdshader"),
            "color_grading"
        );
        assert_eq!(normalize_global_shader("unknown"), "post_processing");
    }

    #[test]
    fn registry_ids_are_unique_and_params_are_unique_per_shader() {
        for defs in [background_shaders(), layer_shaders(), global_shaders()] {
            let mut ids: Vec<&str> = defs.iter().map(|d| d.id).collect();
            let count = ids.len();
            ids.sort_unstable();
            ids.dedup();
            assert_eq!(ids.len(), count, "duplicate shader id in registry");
            let mut entries: Vec<&str> = defs.iter().map(|d| d.entry).collect();
            entries.sort_unstable();
            entries.dedup();
            assert_eq!(entries.len(), count, "duplicate shader entry in registry");
            for def in defs {
                assert!(
                    !def.entry.is_empty() && def.entry.starts_with("fs_"),
                    "shader {} has invalid WGSL entry {:?}",
                    def.id,
                    def.entry
                );
                let mut names: Vec<&str> = def.params.iter().map(|p| p.name).collect();
                let n = names.len();
                names.sort_unstable();
                names.dedup();
                assert_eq!(names.len(), n, "duplicate param in {}", def.id);
                for p in def.params {
                    if matches!(p.kind, ParamKind::Float) {
                        assert!(
                            p.min <= p.default && p.default <= p.max,
                            "{} {}.{} out of range",
                            def.id,
                            p.name,
                            p.name
                        );
                        assert!(p.step > 0.0, "{} {} has no step", def.id, p.name);
                    }
                }
            }
        }
    }

    #[test]
    fn heavy_and_animated_shaders_are_marked() {
        let heavy: Vec<&str> = background_shaders()
            .iter()
            .filter(|d| d.heavy)
            .map(|d| d.id)
            .collect();
        assert_eq!(heavy, vec!["nebula"]);
        let animated: Vec<&str> = background_shaders()
            .iter()
            .filter(|d| d.has_time)
            .map(|d| d.id)
            .collect();
        assert_eq!(animated, vec!["nebula", "starfield"]);
        // Layer/global shaders are currently deterministic (no time uniform).
        for def in layer_shaders().iter().chain(global_shaders()) {
            assert!(!def.has_time, "{} unexpectedly animated", def.id);
        }
    }
}
