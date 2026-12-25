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
         \u{20} wallpaper-studio render <project.json|preset:NAME> <out.png|jpg> [--width W] [--height H]\n\
         \u{20} wallpaper-studio info                        print device info\n\
         \u{20} wallpaper-studio set-wallpaper <image>       set the macOS desktop wallpaper\n\
         \u{20} wallpaper-studio --selfcheck                headless renderer smoke test"
    );
}

fn render_project(
    project: &wp_core::Project,
    out: &str,
    width: u32,
    height: u32,
    compositor: &mut wp_render::Compositor,
) -> Result<(), String> {
    let result = compositor.render(project, width, height, None)?;
    for e in &result.errors {
        eprintln!("warning: {e}");
    }
    result.save(out)?;
    println!("rendered {}x{} -> {out}", result.width, result.height);
    Ok(())
}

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
    println!("selfcheck passed");
    Ok(())
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(|s| s.as_str()) {
        Some("render") => {
            if args.len() < 3 {
                usage();
                exit(2);
            }
            let src = &args[1];
            let out = &args[2];
            let project = if src.starts_with("preset:") {
                wp_core::presets::load_named(&src["preset:".len()..])
            } else {
                std::fs::read_to_string(src)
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
            let mut width = project.canvas.width as u32;
            let mut height = project.canvas.height as u32;
            let mut i = 3;
            while i + 1 < args.len() {
                match args[i].as_str() {
                    "--width" => width = args[i + 1].parse().unwrap_or(width),
                    "--height" => height = args[i + 1].parse().unwrap_or(height),
                    _ => {}
                }
                i += 2;
            }
            wp_assets::refresh_device_info_layers(&mut project);
            let mut comp = match wp_render::Compositor::new_headless() {
                Ok(c) => c,
                Err(e) => {
                    eprintln!("error: {e}");
                    exit(1);
                }
            };
            if let Err(e) = render_project(&project, out, width, height, &mut comp) {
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
        Some("-h") | Some("--help") => usage(),
        _ => {
            // Launch the editor; optional --project <path>.
            let mut project = wp_core::Project::showcase();
            let mut i = 0;
            while i < args.len() {
                if args[i] == "--project" && i + 1 < args.len() {
                    match std::fs::read_to_string(&args[i + 1])
                        .map_err(|e| format!("read {}: {e}", args[i + 1]))
                        .and_then(|s| wp_core::Project::from_json_str(&s))
                    {
                        Ok(mut p) => {
                            wp_assets::refresh_device_info_layers(&mut p);
                            project = p;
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
            gui::run(project);
        }
    }
}
