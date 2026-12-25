use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::fmt;

/// Straight-alpha RGBA color in 0..=1, serialized as `#rrggbbaa` like Godot's
/// `Color.to_html()`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Color {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl Color {
    pub const fn new(r: f32, g: f32, b: f32, a: f32) -> Self {
        Self { r, g, b, a }
    }

    pub const fn white() -> Self {
        Self::new(1.0, 1.0, 1.0, 1.0)
    }

    pub const fn black() -> Self {
        Self::new(0.0, 0.0, 0.0, 1.0)
    }

    pub const fn rgb(r: f32, g: f32, b: f32) -> Self {
        Self::new(r, g, b, 1.0)
    }

    pub fn to_array(self) -> [f32; 4] {
        [self.r, self.g, self.b, self.a]
    }

    pub fn from_hex(input: &str) -> Option<Self> {
        let s = input.trim().trim_start_matches('#');
        let parse = |s: &str| u8::from_str_radix(s, 16).ok();
        let (r, g, b, a) = match s.len() {
            3 => (
                parse(&s[0..1])? * 17,
                parse(&s[1..2])? * 17,
                parse(&s[2..3])? * 17,
                255,
            ),
            4 => (
                parse(&s[0..1])? * 17,
                parse(&s[1..2])? * 17,
                parse(&s[2..3])? * 17,
                parse(&s[3..4])? * 17,
            ),
            6 => (parse(&s[0..2])?, parse(&s[2..4])?, parse(&s[4..6])?, 255),
            8 => (
                parse(&s[0..2])?,
                parse(&s[2..4])?,
                parse(&s[4..6])?,
                parse(&s[6..8])?,
            ),
            _ => return None,
        };
        Some(Self::new(
            r as f32 / 255.0,
            g as f32 / 255.0,
            b as f32 / 255.0,
            a as f32 / 255.0,
        ))
    }

    pub fn to_hex(self) -> String {
        let c = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        format!(
            "#{:02x}{:02x}{:02x}{:02x}",
            c(self.r),
            c(self.g),
            c(self.b),
            c(self.a)
        )
    }

    pub fn to_rgba8(self) -> [u8; 4] {
        let c = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        [c(self.r), c(self.g), c(self.b), c(self.a)]
    }
}

impl Default for Color {
    fn default() -> Self {
        Color::white()
    }
}

impl fmt::Display for Color {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_hex())
    }
}

impl Serialize for Color {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_hex())
    }
}

impl<'de> Deserialize<'de> for Color {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = serde_json::Value::deserialize(deserializer)?;
        match value {
            serde_json::Value::String(s) => Color::from_hex(&s)
                .ok_or_else(|| serde::de::Error::custom(format!("invalid color {s:?}"))),
            serde_json::Value::Object(map) => {
                let get = |k: &str, d: f32| {
                    map.get(k)
                        .and_then(|v| v.as_f64())
                        .map(|v| v as f32)
                        .unwrap_or(d)
                };
                Ok(Color::new(
                    get("r", 1.0),
                    get("g", 1.0),
                    get("b", 1.0),
                    get("a", 1.0),
                ))
            }
            other => Err(serde::de::Error::custom(format!(
                "invalid color value {other}"
            ))),
        }
    }
}
