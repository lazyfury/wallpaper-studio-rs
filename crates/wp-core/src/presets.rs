use crate::project::Project;

pub const MINIMAL_DARK: &str = include_str!("../../../presets/minimal_dark.json");
pub const MINIMAL_LIGHT: &str = include_str!("../../../presets/minimal_light.json");
pub const SHOWCASE: &str = include_str!("../../../presets/showcase.json");

/// A preset from the bundled shader library (`presets/library/*.json`).
/// These are the app's default presets: shown on the Home gallery and used as
/// the baseline pool for the Random button.
#[derive(Clone, Copy, Debug)]
pub struct LibraryPreset {
    pub id: &'static str,
    pub label: &'static str,
    pub source: &'static str,
}

static LIBRARY: &[LibraryPreset] = &[
    LibraryPreset {
        id: "aurora",
        label: "Aurora",
        source: include_str!("../../../presets/library/wallpaper-aurora.json"),
    },
    LibraryPreset {
        id: "dots",
        label: "Dots",
        source: include_str!("../../../presets/library/wallpaper-dots.json"),
    },
    LibraryPreset {
        id: "dots-2",
        label: "Dots Fine",
        source: include_str!("../../../presets/library/wallpaper-dots-2.json"),
    },
    LibraryPreset {
        id: "gradient",
        label: "Gradient",
        source: include_str!("../../../presets/library/wallpaper-gradient.json"),
    },
    LibraryPreset {
        id: "grid",
        label: "Grid",
        source: include_str!("../../../presets/library/wallpaper-grid.json"),
    },
    LibraryPreset {
        id: "mesh_gradient",
        label: "Mesh Gradient",
        source: include_str!("../../../presets/library/wallpaper-mesh_gradient.json"),
    },
    LibraryPreset {
        id: "nebula",
        label: "Nebula",
        source: include_str!("../../../presets/library/wallpaper-nebula.json"),
    },
    LibraryPreset {
        id: "stripes",
        label: "Stripes",
        source: include_str!("../../../presets/library/wallpaper-stripes.json"),
    },
    LibraryPreset {
        id: "waves",
        label: "Waves",
        source: include_str!("../../../presets/library/wallpaper-waves.json"),
    },
    LibraryPreset {
        id: "new-default",
        label: "New Default",
        source: include_str!("../../../presets/library/wallpaper-new-default.json"),
    },
];

/// Bundled shader-library presets (in gallery order).
pub fn library_presets() -> &'static [LibraryPreset] {
    LIBRARY
}

/// Built-in presets plus library presets (names accepted by `load_named` and
/// exercised by `--selfcheck`).
pub fn preset_names() -> Vec<&'static str> {
    let mut names = vec!["showcase", "minimal_dark", "minimal_light"];
    names.extend(LIBRARY.iter().map(|p| p.id));
    names
}

pub fn load_named(name: &str) -> Result<Project, String> {
    let source = match name {
        "showcase" | "demo" => SHOWCASE,
        "minimal_dark" | "dark" => MINIMAL_DARK,
        "minimal_light" | "light" => MINIMAL_LIGHT,
        other => match LIBRARY.iter().find(|p| p.id == other) {
            Some(preset) => preset.source,
            None => return Err(format!("unknown preset {other:?}")),
        },
    };
    Project::from_json_str(source)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shaders::{background_shaders, normalize_background_shader};

    #[test]
    fn library_presets_are_embedded_and_valid() {
        assert!(LIBRARY.len() >= 10, "expected the bundled shader library");
        let mut ids: Vec<&str> = LIBRARY.iter().map(|p| p.id).collect();
        let count = ids.len();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), count, "library preset ids must be unique");
        for p in LIBRARY {
            assert!(!p.label.is_empty(), "{} has no label", p.id);
            let project = load_named(p.id).unwrap_or_else(|e| panic!("preset {}: {e}", p.id));
            assert_eq!(project.version, 2);
            assert_eq!(
                project.background_index(),
                Some(0),
                "{} should have a background layer first",
                p.id
            );
            assert!(!project.layers.is_empty(), "{} should contain layers", p.id);
            let bg = project.background_layer().unwrap();
            let shader = normalize_background_shader(&bg.shader_path);
            assert!(
                background_shaders().iter().any(|d| d.id == shader),
                "{} normalized to unknown shader {shader}",
                p.id
            );
        }
    }

    #[test]
    fn preset_names_include_builtins_and_library() {
        let names = preset_names();
        for expected in [
            "showcase",
            "minimal_dark",
            "minimal_light",
            "aurora",
            "dots-2",
            "new-default",
        ] {
            assert!(names.contains(&expected), "missing preset {expected}");
        }
        for name in names {
            load_named(name).unwrap_or_else(|e| panic!("preset {name}: {e}"));
        }
        assert!(load_named("nope").is_err());
    }
}
