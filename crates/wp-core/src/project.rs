use crate::color::Color;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

pub type Params = BTreeMap<String, Value>;

pub type BoxError = Box<dyn std::error::Error + Send + Sync>;

/// Reads a numeric parameter from a project/layer/effect parameter map,
/// falling back to `default` when the key is absent or not a number.
pub fn param_f32(params: &Params, key: &str, default: f32) -> f32 {
    params
        .get(key)
        .and_then(|v| v.as_f64())
        .map(|v| v as f32)
        .unwrap_or(default)
}

/// Reads a colour parameter from a parameter map. Both `#rrggbbaa` strings
/// (the canonical form) and legacy `{ r, g, b, a }` objects are accepted.
pub fn param_color(params: &Params, key: &str, default: Color) -> Color {
    match params.get(key) {
        Some(Value::String(s)) => Color::from_hex(s).unwrap_or(default),
        Some(Value::Object(_)) => {
            serde_json::from_value::<Color>(params[key].clone()).unwrap_or(default)
        }
        _ => default,
    }
}

/// A 2D vector serialized as `{ "x": .., "y": .. }` (same as the original
/// project's Vector2 dictionaries).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Vec2 {
    #[serde(default)]
    pub x: f32,
    #[serde(default)]
    pub y: f32,
}

impl Vec2 {
    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }
}

impl Default for Vec2 {
    fn default() -> Self {
        Self::new(0.5, 0.5)
    }
}

fn default_version() -> u32 {
    2
}
fn default_canvas() -> Canvas {
    Canvas::default()
}
fn default_global_shader() -> String {
    "res://shaders/post_processing.gdshader".into()
}
fn default_pos() -> Vec2 {
    Vec2::new(0.5, 0.5)
}
fn default_scale() -> Vec2 {
    Vec2::new(1.0, 1.0)
}
fn default_anchor() -> Vec2 {
    Vec2::new(0.5, 0.5)
}
fn default_one() -> f32 {
    1.0
}
fn default_fit() -> String {
    "custom".into()
}
fn default_layer_type() -> String {
    "logo".into()
}
fn default_font_size() -> i64 {
    64
}
fn default_white() -> Color {
    Color::white()
}
fn default_halign() -> String {
    "left".into()
}
fn default_bg_type() -> String {
    "linear_gradient".into()
}
fn default_color_a() -> Color {
    Color::new(17.0 / 255.0, 17.0 / 255.0, 17.0 / 255.0, 1.0)
}
fn default_color_b() -> Color {
    Color::new(37.0 / 255.0, 37.0 / 255.0, 37.0 / 255.0, 1.0)
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Canvas {
    #[serde(default = "default_canvas_w")]
    pub width: i64,
    #[serde(default = "default_canvas_h")]
    pub height: i64,
}

fn default_canvas_w() -> i64 {
    1920
}
fn default_canvas_h() -> i64 {
    1080
}

impl Default for Canvas {
    fn default() -> Self {
        Self {
            width: default_canvas_w(),
            height: default_canvas_h(),
        }
    }
}

impl Canvas {
    /// Preset resolutions (name, width, height) matching the original project.
    pub const PRESETS: &'static [(&'static str, i64, i64)] = &[
        ("1920x1080", 1920, 1080),
        ("2560x1440", 2560, 1440),
        ("3840x2160 (4K)", 3840, 2160),
        ("5120x2880 (5K)", 5120, 2880),
        ("2560x1664 (MacBook)", 2560, 1664),
    ];
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Effect {
    #[serde(rename = "type", default = "default_effect_type")]
    pub kind: String,
    #[serde(default)]
    pub params: Params,
}

fn default_effect_type() -> String {
    "noise".into()
}

impl Effect {
    pub fn enabled(&self) -> bool {
        self.params
            .get("enabled")
            .and_then(|v| v.as_bool())
            .unwrap_or(true)
    }
    pub fn set_enabled(&mut self, enabled: bool) {
        self.params.insert("enabled".into(), Value::Bool(enabled));
    }
    pub fn f32_param(&self, key: &str, default: f32) -> f32 {
        param_f32(&self.params, key, default)
    }
    pub fn set_f32(&mut self, key: &str, value: f32) {
        self.params.insert(key.into(), Value::from(value as f64));
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Layer {
    #[serde(rename = "type", default = "default_layer_type")]
    pub kind: String,
    #[serde(default)]
    pub texture_path: String,
    #[serde(default)]
    pub svg_source: String,
    #[serde(default = "default_pos")]
    pub position: Vec2,
    #[serde(default = "default_scale")]
    pub scale: Vec2,
    #[serde(default)]
    pub rotation: f32,
    #[serde(default = "default_one")]
    pub opacity: f32,
    #[serde(default = "default_anchor")]
    pub anchor: Vec2,
    #[serde(default = "default_fit")]
    pub fit_mode: String,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub font_path: String,
    #[serde(default = "default_font_size")]
    pub font_size: i64,
    #[serde(default = "default_white")]
    pub color: Color,
    #[serde(default = "default_halign")]
    pub h_align: String,
    #[serde(default)]
    pub baseline: bool,
    #[serde(default)]
    pub device_info: bool,
    #[serde(default)]
    pub shader_path: String,
    #[serde(default)]
    pub shader_params: Params,
    #[serde(default = "default_bg_type")]
    pub bg_type: String,
    #[serde(default = "default_color_a")]
    pub color_a: Color,
    #[serde(default = "default_color_b")]
    pub color_b: Color,
    #[serde(default)]
    pub angle: f32,
}

impl Default for Layer {
    fn default() -> Self {
        Self {
            kind: "text".into(),
            texture_path: String::new(),
            svg_source: String::new(),
            position: Vec2::new(0.5, 0.5),
            scale: Vec2::new(1.0, 1.0),
            rotation: 0.0,
            opacity: 1.0,
            anchor: Vec2::new(0.5, 0.5),
            fit_mode: "custom".into(),
            text: String::new(),
            font_path: String::new(),
            font_size: 64,
            color: Color::white(),
            h_align: "left".into(),
            baseline: false,
            device_info: false,
            shader_path: String::new(),
            shader_params: Params::new(),
            bg_type: "linear_gradient".into(),
            color_a: default_color_a(),
            color_b: default_color_b(),
            angle: 0.0,
        }
    }
}

impl Layer {
    pub fn is_background(&self) -> bool {
        self.kind == "background"
    }

    pub fn background() -> Self {
        Self {
            kind: "background".into(),
            ..Default::default()
        }
    }

    pub fn text_layer(text: &str) -> Self {
        Self {
            kind: "text".into(),
            text: text.into(),
            font_size: 96,
            color: Color::white(),
            ..Default::default()
        }
    }

    pub fn image(kind: &str) -> Self {
        Self {
            kind: kind.into(),
            fit_mode: "fit".into(),
            ..Default::default()
        }
    }

    pub fn f32_param(&self, key: &str, default: f32) -> f32 {
        param_f32(&self.shader_params, key, default)
    }

    pub fn color_param(&self, key: &str, default: Color) -> Color {
        param_color(&self.shader_params, key, default)
    }

    pub fn set_f32_param(&mut self, key: &str, value: f32) {
        self.shader_params
            .insert(key.into(), Value::from(value as f64));
    }

    pub fn set_color_param(&mut self, key: &str, value: Color) {
        self.shader_params
            .insert(key.into(), Value::String(value.to_hex()));
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Project {
    #[serde(default = "default_version")]
    pub version: u32,
    #[serde(default = "default_canvas")]
    pub canvas: Canvas,
    #[serde(default = "default_global_shader")]
    pub global_shader: String,
    #[serde(default)]
    pub global_shader_params: Params,
    #[serde(default)]
    pub effects: Vec<Effect>,
    #[serde(default)]
    pub layers: Vec<Layer>,
}

impl Default for Project {
    fn default() -> Self {
        Self::minimal_dark()
    }
}

impl Project {
    pub fn minimal_dark() -> Self {
        Project {
            version: 2,
            canvas: Canvas {
                width: 3840,
                height: 2160,
            },
            global_shader: default_global_shader(),
            global_shader_params: Params::new(),
            effects: vec![],
            layers: vec![
                Layer {
                    kind: "background".into(),
                    bg_type: "linear_gradient".into(),
                    color_a: Color::from_hex("#111111").unwrap(),
                    color_b: Color::from_hex("#252525").unwrap(),
                    ..Default::default()
                },
                Layer {
                    kind: "text".into(),
                    text: "MINIMAL".into(),
                    position: Vec2::new(0.5, 0.78),
                    font_size: 72,
                    color: Color::from_hex("#cccccc").unwrap(),
                    opacity: 0.85,
                    ..Default::default()
                },
            ],
        }
    }

    /// The demo project shown on first launch: aurora shader + gradient title.
    pub fn showcase() -> Self {
        crate::presets::load_named("showcase").unwrap_or_else(|_| Self::minimal_dark())
    }

    pub fn background_index(&self) -> Option<usize> {
        self.layers.iter().position(|l| l.is_background())
    }

    pub fn background_layer(&self) -> Option<&Layer> {
        self.layers.iter().find(|l| l.is_background())
    }

    pub fn background_layer_mut(&mut self) -> Option<&mut Layer> {
        self.layers.iter_mut().find(|l| l.is_background())
    }

    /// Ensures a background layer exists at index 0, inserting one if absent.
    pub fn ensure_background(&mut self) -> &mut Layer {
        if let Some(idx) = self.background_index() {
            if idx != 0 {
                let layer = self.layers.remove(idx);
                self.layers.insert(0, layer);
            }
            return &mut self.layers[0];
        }
        self.layers.insert(0, Layer::background());
        &mut self.layers[0]
    }

    pub fn add_layer(&mut self, layer: Layer) {
        self.layers.push(layer);
    }

    pub fn to_json_pretty(&self) -> String {
        let mut me = self.clone();
        me.version = 2;
        // Keep the background first and unique.
        let mut bgs: Vec<Layer> = me
            .layers
            .iter()
            .filter(|l| l.is_background())
            .cloned()
            .collect();
        if bgs.len() > 1 {
            // Merge duplicates into the first.
            let first = bgs.remove(0);
            me.layers.retain(|l| !l.is_background());
            me.layers.insert(0, first);
        }
        serde_json::to_string_pretty(&me).unwrap_or_default()
    }

    pub fn from_json_str(input: &str) -> Result<Self, String> {
        let value: Value = serde_json::from_str(input).map_err(|e| format!("invalid JSON: {e}"))?;
        Self::from_value(value)
    }

    /// Parses a project value, migrating schema v1 (`background` section) to v2.
    pub fn from_value(mut value: Value) -> Result<Self, String> {
        let obj = value
            .as_object_mut()
            .ok_or_else(|| "project root must be a JSON object".to_string())?;
        let version = obj.get("version").and_then(|v| v.as_i64()).unwrap_or(1) as u32;

        let mut layers: Vec<Value> = obj
            .get("layers")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();

        if let Some(bg) = obj.remove("background") {
            let has_bg_layer = layers
                .iter()
                .any(|l| l.get("type").and_then(|t| t.as_str()) == Some("background"));
            if !has_bg_layer {
                if let Some(bg_obj) = bg.as_object() {
                    let mut layer = serde_json::Map::new();
                    layer.insert("type".into(), Value::String("background".into()));
                    let bg_type = bg_obj
                        .get("type")
                        .and_then(|v| v.as_str())
                        .unwrap_or("linear_gradient");
                    layer.insert("bg_type".into(), Value::String(bg_type.into()));
                    for key in [
                        "color_a",
                        "color_b",
                        "angle",
                        "opacity",
                        "shader_path",
                        "shader_params",
                    ] {
                        if let Some(v) = bg_obj.get(key) {
                            layer.insert(key.into(), v.clone());
                        }
                    }
                    layers.insert(0, Value::Object(layer));
                }
            }
        }
        obj.insert("layers".into(), Value::Array(layers));
        obj.insert("version".into(), Value::from(2u32));
        if version < 2 {
            // v1 layer defaults are supplied by serde.
        }

        let mut project: Project =
            serde_json::from_value(value).map_err(|e| format!("invalid project: {e}"))?;
        project.version = 2;
        project.sanitize();
        Ok(project)
    }

    /// Clamps obviously invalid values and normalizes the layer list.
    pub fn sanitize(&mut self) {
        self.canvas.width = self.canvas.width.clamp(16, 16384);
        self.canvas.height = self.canvas.height.clamp(16, 16384);
        // Exactly one background layer, the first in the list.
        if let Some(idx) = self.layers.iter().position(|l| l.is_background()) {
            let first = self.layers.remove(idx);
            self.layers.retain(|l| !l.is_background());
            self.layers.insert(0, first);
        }
        for layer in &mut self.layers {
            if layer.kind.is_empty() {
                layer.kind = "text".into();
            }
            layer.opacity = layer.opacity.clamp(0.0, 1.0);
            layer.font_size = layer.font_size.clamp(4, 2048);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn color_hex_round_trip() {
        for hex in ["#000000ff", "#ffffffff", "#3366cc80", "#112233"] {
            let c = Color::from_hex(hex).expect("valid hex");
            let out = c.to_hex();
            let back = Color::from_hex(&out).unwrap();
            assert_eq!(c, back, "{hex} -> {out}");
        }
        assert!(Color::from_hex("not-a-color").is_none());
    }

    #[test]
    fn v1_presets_migrate_to_v2_with_background_layer() {
        for name in ["minimal_dark", "minimal_light"] {
            let p = crate::presets::load_named(name).expect("preset loads");
            assert_eq!(p.version, 2, "{name}");
            assert_eq!(p.background_index(), Some(0), "{name}");
            assert!(p.layers.iter().filter(|l| l.is_background()).count() == 1);
            assert_eq!(p.canvas.width, 3840);
            assert_eq!(p.canvas.height, 2160);
        }
    }

    #[test]
    fn showcase_json_round_trip() {
        let p = Project::showcase();
        let json = p.to_json_pretty();
        let back = Project::from_json_str(&json).expect("round trip");
        assert_eq!(p, back);
        assert!(json.contains("\"version\": 2"));
    }

    #[test]
    fn sanitize_keeps_single_background_first() {
        let mut p = Project::showcase();
        let mut second_bg = Layer::background();
        second_bg.color_a = Color::from_hex("#ff0000").unwrap();
        p.layers.push(second_bg);
        // move the real background to the end
        let bg = p.layers.remove(0);
        p.layers.push(bg);
        p.sanitize();
        assert_eq!(p.background_index(), Some(0));
        assert_eq!(p.layers.iter().filter(|l| l.is_background()).count(), 1);
    }

    #[test]
    fn sanitize_clamps_out_of_range_values() {
        let mut p = Project::showcase();
        p.canvas.width = 4;
        p.canvas.height = 999_999;
        p.layers[1].opacity = 4.0;
        p.layers[1].font_size = 1;
        p.layers[2].opacity = -1.0;
        p.layers[2].font_size = 99_999;
        p.layers[1].kind.clear();
        p.sanitize();
        assert_eq!((p.canvas.width, p.canvas.height), (16, 16384));
        assert_eq!(p.layers[1].opacity, 1.0);
        assert_eq!(p.layers[1].font_size, 4);
        assert_eq!(p.layers[2].opacity, 0.0);
        assert_eq!(p.layers[2].font_size, 2048);
        assert_eq!(p.layers[1].kind, "text");
    }

    #[test]
    fn param_helpers_handle_missing_invalid_and_both_color_forms() {
        let mut params = Params::new();
        assert_eq!(param_f32(&params, "scale", 2.5), 2.5);
        params.insert("scale".into(), Value::from(4.0));
        assert_eq!(param_f32(&params, "scale", 2.5), 4.0);
        params.insert("scale".into(), Value::String("nope".into()));
        assert_eq!(param_f32(&params, "scale", 2.5), 2.5);

        let fallback = Color::new(0.1, 0.2, 0.3, 1.0);
        let expected = Color::from_hex("#336699ff").unwrap();
        params.insert("c".into(), Value::String("#336699ff".into()));
        assert_eq!(param_color(&params, "c", fallback), expected);
        params.insert(
            "c".into(),
            serde_json::json!({ "r": expected.r, "g": expected.g, "b": expected.b, "a": expected.a }),
        );
        assert_eq!(param_color(&params, "c", fallback), expected);
        params.insert("c".into(), Value::String("zzzzzz".into()));
        assert_eq!(param_color(&params, "c", fallback), fallback);
        assert_eq!(param_color(&params, "absent", fallback), fallback);
    }

    #[test]
    fn from_value_rejects_non_object_and_defaults_missing_version_to_v1_migration() {
        assert!(Project::from_json_str("[]").is_err());
        let v1 = Project::from_json_str(
            r##"{ "canvas": { "width": 100, "height": 50 },
                  "background": { "type": "solid", "color_a": "#112233ff" } }"##,
        )
        .expect("legacy project without layers/version");
        assert_eq!(v1.version, 2);
        assert_eq!(v1.background_index(), Some(0));
        assert_eq!(v1.layers[0].bg_type, "solid");
    }
}
