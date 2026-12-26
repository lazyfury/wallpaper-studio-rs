mod design;
mod gui;
mod icons;
mod widgets;

use std::process::exit;

fn usage() {
    eprintln!(
        "wallpaper-studio — procedural shader wallpaper editor\n\
         \n\
         usage:\n\
         \u{20} wallpaper-studio [--project <file.json>]     launch the editor\n\
         \u{20} wallpaper-studio render <project.json|preset:NAME> <out.png|jpg> [--width W] [--height H] [--time T]\n\
         \u{20} wallpaper-studio info                        print device info\n\
         \u{20} wallpaper-studio set-wallpaper <image>       set the macOS desktop wallpaper\n\
         \u{20} wallpaper-studio --selfcheck                headless renderer smoke test\n\
         \u{20} wallpaper-studio --version                  print version"
    );
}

#[derive(Clone, Debug, PartialEq)]
struct RenderOptions {
    width: Option<u32>,
    height: Option<u32>,
    time: Option<f32>,
}

/// Parses `render <src> <out> [flags]` arguments strictly: unknown flags and
/// malformed values are errors instead of being silently ignored.
fn parse_render_args(args: &[String]) -> Result<(String, String, RenderOptions), String> {
    if args.len() < 2 {
        return Err("render needs <project.json|preset:NAME> and <out.png|jpg>".into());
    }
    let src = args[0].clone();
    let out = args[1].clone();
    let mut opts = RenderOptions {
        width: None,
        height: None,
        time: None,
    };
    let mut i = 2;
    while i < args.len() {
        let flag = args[i].as_str();
        match flag {
            "--width" | "--height" | "--time" => {
                let raw = args
                    .get(i + 1)
                    .ok_or_else(|| format!("{flag} requires a value"))?;
                match flag {
                    "--width" => {
                        let v: u32 = raw
                            .parse()
                            .map_err(|_| format!("invalid --width value {raw:?}"))?;
                        if v == 0 {
                            return Err("--width must be at least 1".into());
                        }
                        opts.width = Some(v);
                    }
                    "--height" => {
                        let v: u32 = raw
                            .parse()
                            .map_err(|_| format!("invalid --height value {raw:?}"))?;
                        if v == 0 {
                            return Err("--height must be at least 1".into());
                        }
                        opts.height = Some(v);
                    }
                    "--time" => {
                        let v: f32 = raw
                            .parse()
                            .map_err(|_| format!("invalid --time value {raw:?}"))?;
                        if !v.is_finite() {
                            return Err("--time must be a finite number".into());
                        }
                        opts.time = Some(v);
                    }
                    _ => unreachable!(),
                }
                i += 2;
            }
            other => return Err(format!("unknown render option {other:?}")),
        }
    }
    Ok((src, out, opts))
}

fn render_project(
    project: &wp_core::Project,
    out: &str,
    width: u32,
    height: u32,
    time: Option<f32>,
    compositor: &mut wp_render::Compositor,
) -> Result<(), String> {
    let result = compositor.render(project, width, height, time)?;
    for e in &result.errors {
        eprintln!("warning: {e}");
    }
    result.save(out)?;
    println!("rendered {}x{} -> {out}", result.width, result.height);
    Ok(())
}

#[allow(clippy::chunks_exact_to_as_chunks)] // slice::as_chunks needs Rust 1.88 (MSRV 1.85)
fn selfcheck() -> Result<(), String> {
    let mut comp = wp_render::Compositor::new_headless()?;
    // 1. Every preset must load and render non-empty pixels.
    for name in wp_core::presets::preset_names() {
        let mut project =
            wp_core::presets::load_named(name).map_err(|e| format!("preset {name}: {e}"))?;
        wp_assets::refresh_device_info_layers(&mut project);
        let out = comp
            .render(&project, 480, 270, None)
            .map_err(|e| format!("render {name}: {e}"))?;
        if out.rgba.len() != 480 * 270 * 4 {
            return Err(format!("{name}: bad readback size"));
        }
        let first = &out.rgba[0..3];
        let varying = out.rgba.chunks_exact(4).any(|px| &px[0..3] != first);
        if !varying {
            return Err(format!("{name}: rendered a flat image"));
        }
        // Deterministic: second render identical.
        let out2 = comp
            .render(&project, 480, 270, None)
            .map_err(|e| e.to_string())?;
        if out.rgba != out2.rgba {
            return Err(format!("{name}: non-deterministic render"));
        }
        println!("ok preset {name} ({}x{})", out.width, out.height);
    }
    // 2. JSON round-trip (schema v2) + v1 migration.
    let p = wp_core::Project::showcase();
    let json = p.to_json_pretty();
    let p2 = wp_core::Project::from_json_str(&json).map_err(|e| format!("round-trip: {e}"))?;
    if p.layers.len() != p2.layers.len() {
        return Err("round-trip changed layer count".into());
    }
    let v1 = wp_core::Project::from_json_str(wp_core::presets::MINIMAL_DARK)?;
    if v1.version != 2 || v1.background_index() != Some(0) {
        return Err("v1 migration failed".into());
    }
    // 3. All background shaders render.
    for def in wp_core::shaders::background_shaders() {
        let mut proj = wp_core::Project::showcase();
        if let Some(bg) = proj.background_layer_mut() {
            bg.shader_path = format!("res://shaders/{}.gdshader", def.id);
        }
        let out = comp
            .render(&proj, 320, 180, None)
            .map_err(|e| format!("{}: {e}", def.id))?;
        if out
            .rgba
            .chunks_exact(4)
            .all(|px| px[0] == 0 && px[1] == 0 && px[2] == 0)
        {
            return Err(format!("{}: black output", def.id));
        }
        println!("ok shader {}", def.id);
    }
    // 4. All layer shaders render on a text layer.
    for def in wp_core::shaders::layer_shaders() {
        let mut proj = wp_core::Project::showcase();
        if let Some(layer) = proj.layers.iter_mut().find(|l| l.kind == "text") {
            layer.shader_path = if def.id == wp_core::shaders::NO_SHADER {
                String::new()
            } else {
                format!("res://shaders/{}.gdshader", def.id)
            };
        }
        let out = comp
            .render(&proj, 320, 180, None)
            .map_err(|e| format!("layer {}: {e}", def.id))?;
        if !out.errors.is_empty() {
            return Err(format!("layer {}: {}", def.id, out.errors.join("; ")));
        }
        println!("ok layer shader {}", def.id);
    }
    // 5. All global shaders render.
    for def in wp_core::shaders::global_shaders() {
        let mut proj = wp_core::Project::showcase();
        proj.global_shader = format!("res://shaders/{}.gdshader", def.id);
        let out = comp
            .render(&proj, 320, 180, None)
            .map_err(|e| format!("global {}: {e}", def.id))?;
        if !out.errors.is_empty() {
            return Err(format!("global {}: {}", def.id, out.errors.join("; ")));
        }
        println!("ok global shader {}", def.id);
    }
    println!("selfcheck passed");
    Ok(())
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(|s| s.as_str()) {
        Some("render") => {
            let (src, out, opts) = match parse_render_args(&args[1..]) {
                Ok(parsed) => parsed,
                Err(e) => {
                    eprintln!("error: {e}");
                    usage();
                    exit(2);
                }
            };
            let project = if let Some(name) = src.strip_prefix("preset:") {
                wp_core::presets::load_named(name)
            } else {
                std::fs::read_to_string(&src)
                    .map_err(|e| format!("read {src}: {e}"))
                    .and_then(|s| wp_core::Project::from_json_str(&s))
            };
            let mut project = match project {
                Ok(p) => p,
                Err(e) => {
                    eprintln!("error: {e}");
                    exit(1);
                }
            };
            let width = opts.width.unwrap_or(project.canvas.width as u32);
            let height = opts.height.unwrap_or(project.canvas.height as u32);
            wp_assets::refresh_device_info_layers(&mut project);
            let mut comp = match wp_render::Compositor::new_headless() {
                Ok(c) => c,
                Err(e) => {
                    eprintln!("error: {e}");
                    exit(1);
                }
            };
            if let Err(e) = render_project(&project, &out, width, height, opts.time, &mut comp) {
                eprintln!("error: {e}");
                exit(1);
            }
        }
        Some("info") => println!("{}", wp_core::device_info::device_info_text()),
        Some("set-wallpaper") | Some("wallpaper") => {
            if args.len() < 2 {
                usage();
                exit(2);
            }
            match wp_platform::set_wallpaper(std::path::Path::new(&args[1])) {
                Ok(()) => println!("wallpaper set: {}", args[1]),
                Err(e) => {
                    eprintln!("error: {e}");
                    exit(1);
                }
            }
        }
        Some("--selfcheck") | Some("selfcheck") => match selfcheck() {
            Ok(()) => {}
            Err(e) => {
                eprintln!("selfcheck failed: {e}");
                exit(1);
            }
        },
        Some("--version") | Some("-V") => {
            println!("wallpaper-studio {}", env!("CARGO_PKG_VERSION"))
        }
        Some("-h") | Some("--help") => usage(),
        _ => {
            // Launch the editor; optional --project <path> opens it directly
            // (otherwise start on the Home preset gallery).
            let mut project = wp_core::Project::showcase();
            let mut opened_project = false;
            let mut i = 0;
            while i < args.len() {
                if args[i] == "--project" {
                    let Some(path) = args.get(i + 1) else {
                        eprintln!("error: --project requires a path");
                        exit(2);
                    };
                    match std::fs::read_to_string(path)
                        .map_err(|e| format!("read {path}: {e}"))
                        .and_then(|s| wp_core::Project::from_json_str(&s))
                    {
                        Ok(mut p) => {
                            wp_assets::refresh_device_info_layers(&mut p);
                            project = p;
                            opened_project = true;
                        }
                        Err(e) => {
                            eprintln!("warning: {e}");
                        }
                    }
                    i += 2;
                } else {
                    i += 1;
                }
            }
            gui::run(project, !opened_project);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn render_args_defaults_are_none() {
        let (src, out, opts) = parse_render_args(&args(&["a.json", "out.png"])).unwrap();
        assert_eq!(src, "a.json");
        assert_eq!(out, "out.png");
        assert_eq!(
            opts,
            RenderOptions {
                width: None,
                height: None,
                time: None,
            }
        );
    }

    #[test]
    fn render_args_accept_all_flags_in_any_order() {
        let (_, _, opts) = parse_render_args(&args(&[
            "preset:showcase",
            "out.jpg",
            "--time",
            "2.5",
            "--width",
            "2560",
            "--height",
            "1440",
        ]))
        .unwrap();
        assert_eq!(opts.width, Some(2560));
        assert_eq!(opts.height, Some(1440));
        assert_eq!(opts.time, Some(2.5));
    }

    #[test]
    fn render_args_reject_missing_unknown_and_malformed_values() {
        assert!(parse_render_args(&args(&["only.json"])).is_err());
        assert!(parse_render_args(&args(&["a.json", "out.png", "--bogus"])).is_err());
        assert!(parse_render_args(&args(&["a.json", "out.png", "--width"])).is_err());
        assert!(parse_render_args(&args(&["a.json", "out.png", "--width", "x"])).is_err());
        assert!(parse_render_args(&args(&["a.json", "out.png", "--height", "0"])).is_err());
        assert!(parse_render_args(&args(&["a.json", "out.png", "--time", "NaN"])).is_err());
        assert!(parse_render_args(&args(&["a.json", "out.png", "--width", "-4"])).is_err());
    }
}
