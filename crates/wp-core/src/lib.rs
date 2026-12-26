//! Core data model for Wallpaper Studio (schema v2 compatible with the original
//! Godot/C++ project) plus shader metadata and preset helpers.

pub mod color;
pub mod device_info;
pub mod presets;
pub mod project;
pub mod random;
pub mod shaders;

pub use color::Color;
pub use project::{param_color, param_f32, Canvas, Effect, Layer, Params, Project, Vec2};
pub use shaders::{
    background_shaders, global_shaders, layer_shaders, ParamDef, ParamKind, ShaderDef,
};
