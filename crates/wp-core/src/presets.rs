use crate::project::Project;

pub const MINIMAL_DARK: &str = include_str!("../../../presets/minimal_dark.json");
pub const MINIMAL_LIGHT: &str = include_str!("../../../presets/minimal_light.json");
pub const SHOWCASE: &str = include_str!("../../../presets/showcase.json");

pub fn preset_names() -> &'static [&'static str] {
    &["showcase", "minimal_dark", "minimal_light"]
}

pub fn load_named(name: &str) -> Result<Project, String> {
    let source = match name {
        "showcase" | "demo" => SHOWCASE,
        "minimal_dark" | "dark" => MINIMAL_DARK,
        "minimal_light" | "light" => MINIMAL_LIGHT,
        other => return Err(format!("unknown preset {other:?}")),
    };
    Project::from_json_str(source)
}
