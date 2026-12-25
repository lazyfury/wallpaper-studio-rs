use std::time::Instant;
fn main() {
    let project = wp_core::Project::showcase();
    let mut comp = wp_render::Compositor::new_headless().unwrap();
    for (w, h) in [(1752u32, 986u32), (900, 506), (640, 360)] {
        // warmup
        let _ = comp.render(&project, w, h, None).unwrap();
        let t = Instant::now();
        let n = 10;
        for _ in 0..n {
            let _ = comp.render(&project, w, h, None).unwrap();
        }
        let ms = t.elapsed().as_secs_f64() * 1000.0 / n as f64;
        println!("showcase render {w}x{h}: {ms:.2} ms");
    }
    // nebula
    let mut p = project.clone();
    if let Some(bg) = p.background_layer_mut() {
        bg.shader_path = "res://shaders/nebula.gdshader".into();
    }
    for (w, h) in [(1752u32, 986u32), (900, 506)] {
        let _ = comp.render(&p, w, h, None).unwrap();
        let t = Instant::now();
        let n = 6;
        for _ in 0..n {
            let _ = comp.render(&p, w, h, None).unwrap();
        }
        let ms = t.elapsed().as_secs_f64() * 1000.0 / n as f64;
        println!("nebula render {w}x{h}: {ms:.2} ms");
    }
}
