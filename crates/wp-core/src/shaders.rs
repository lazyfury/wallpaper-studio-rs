//! Shader registry metadata: the Rust equivalent of the original's `.gdshader`
//! uniform list, used by both the renderer (defaults/uniform packing) and the
//! editor UI (parameter controls).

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
    pub params: &'static [ParamDef],
    /// True when a `time` uniform is animated during preview playback.
    pub has_time: bool,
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

pub fn normalize_background_shader(path: &str) -> &'static str {
    match shader_id(path).as_str() {
        "mesh_gradient" => "mesh_gradient",
        "aurora" => "aurora",
        "dots" => "dots",
        "stripes" => "stripes",
        "nebula" => "nebula",
        "gradient" => "gradient",
        _ => "gradient",
    }
}

pub fn normalize_layer_shader(path: &str) -> &'static str {
    match shader_id(path).as_str() {
        "text_outline" => "text_outline",
        "text_glow" => "text_glow",
        "text_gradient_fill" => "text_gradient_fill",
        _ => NO_SHADER,
    }
}

pub fn normalize_global_shader(path: &str) -> &'static str {
    match shader_id(path).as_str() {
        "duotone" => "duotone",
        "post_processing" => "post_processing",
        _ => "post_processing",
    }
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

static BACKGROUND: &[ShaderDef] = &[
    ShaderDef {
        id: "gradient",
        label: "Gradient",
        params: GRADIENT_PARAMS,
        has_time: false,
    },
    ShaderDef {
        id: "mesh_gradient",
        label: "Mesh Gradient",
        params: MESH_PARAMS,
        has_time: false,
    },
    ShaderDef {
        id: "aurora",
        label: "Aurora",
        params: AURORA_PARAMS,
        has_time: false,
    },
    ShaderDef {
        id: "dots",
        label: "Dots",
        params: DOTS_PARAMS,
        has_time: false,
    },
    ShaderDef {
        id: "stripes",
        label: "Stripes",
        params: STRIPES_PARAMS,
        has_time: false,
    },
    ShaderDef {
        id: "nebula",
        label: "Nebula",
        params: NEBULA_PARAMS,
        has_time: true,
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

static LAYER: &[ShaderDef] = &[
    ShaderDef {
        id: NO_SHADER,
        label: "None",
        params: &[],
        has_time: false,
    },
    ShaderDef {
        id: "text_outline",
        label: "Text Outline",
        params: OUTLINE_PARAMS,
        has_time: false,
    },
    ShaderDef {
        id: "text_glow",
        label: "Text Glow",
        params: GLOW_PARAMS,
        has_time: false,
    },
    ShaderDef {
        id: "text_gradient_fill",
        label: "Gradient Fill",
        params: GRADIENT_FILL_PARAMS,
        has_time: false,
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

static GLOBAL: &[ShaderDef] = &[
    ShaderDef {
        id: "post_processing",
        label: "Post Processing",
        params: POST_PARAMS,
        has_time: false,
    },
    ShaderDef {
        id: "duotone",
        label: "Duotone",
        params: DUOTONE_PARAMS,
        has_time: false,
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
