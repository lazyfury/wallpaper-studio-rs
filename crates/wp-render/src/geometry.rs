//! Layer geometry: CPU-side quad computation (normalized/canvas coordinates)
//! shared by the renderer and the editor's hit-testing / drag handles.

use wp_core::Layer;

#[derive(Clone, Debug)]
pub struct LayerGeometry {
    /// Index into `Project::layers`.
    pub layer_index: usize,
    /// Corners in normalized canvas coordinates, order: TL, TR, BR, BL.
    pub corners: [[f32; 2]; 4],
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub struct QuadVertex {
    pub pos: [f32; 2],
    pub uv: [f32; 2],
}

pub struct Geometry {
    /// Canvas pixels TL, TR, BR, BL.
    pub canvas_corners: [[f32; 2]; 4],
    /// Normalized canvas coords TL, TR, BR, BL.
    pub norm_corners: [[f32; 2]; 4],
}

impl Geometry {
    pub fn vertices_ncd(&self, width: f32, height: f32, cw: f32, ch: f32) -> Vec<QuadVertex> {
        let _ = (width, height);
        let ndc = |p: [f32; 2]| -> [f32; 2] {
            let nx = p[0] / cw * 2.0 - 1.0;
            let ny = 1.0 - p[1] / ch * 2.0;
            [nx, ny]
        };
        let c = self.canvas_corners;
        let uvs = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
        let v = |i: usize| QuadVertex {
            pos: ndc(c[i]),
            uv: uvs[i],
        };
        vec![v(0), v(1), v(2), v(0), v(2), v(3)]
    }
}

/// Computes a layer's quad from its transform + fit mode.
///
/// `cw`/`ch` are the canvas dimensions (pixels), `tex_w`/`tex_h` the
/// rasterized layer size (pixels), and `baseline`/`ascent` the text metrics
/// used by baseline mode.
pub fn compute_layer_geometry(
    layer: &Layer,
    tex_w: u32,
    tex_h: u32,
    cw: f32,
    ch: f32,
    baseline: f32,
    ascent: f32,
) -> Geometry {
    let tw = tex_w as f32;
    let th = tex_h as f32;
    let is_text = layer.kind == "text";
    let mut pos = layer.position;
    let mut scale = layer.scale;
    let mut rot = layer.rotation;

    if layer.fit_mode != "custom" && !is_text {
        let mode = layer.fit_mode.as_str();
        let sx = cw / tw;
        let sy = ch / th;
        let mut s = 0.0;
        match mode {
            "fit" => s = sx.min(sy),
            "fill" => s = sx.max(sy),
            "stretch" => {
                scale.x = sx;
                scale.y = sy;
            }
            "center" => s = 1.0,
            "keep_aspect" => s = sx.min(sy).min(1.0),
            _ => {
                s = 0.0;
            }
        }
        if mode != "stretch" && mode != "custom" && !mode.is_empty() {
            scale.x = s;
            scale.y = s;
        }
        rot = 0.0;
        pos.x = 0.5 - scale.x * ((0.5 - layer.anchor.x) * tw) / cw;
        pos.y = 0.5 - scale.y * ((0.5 - layer.anchor.y) * th) / ch;
    }

    let baseline_mode = layer.baseline && layer.kind == "text";
    let ax = if baseline_mode { 0.0 } else { layer.anchor.x };
    let ay = if baseline_mode { 0.0 } else { layer.anchor.y };
    let shift = if baseline_mode {
        baseline.max(ascent)
    } else {
        0.0
    };

    let c = rot.cos();
    let s = rot.sin();
    let uvs = [(0.0f32, 0.0f32), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)];
    let mut canvas_corners = [[0.0f32; 2]; 4];
    let mut norm_corners = [[0.0f32; 2]; 4];
    for (i, (u, v)) in uvs.iter().enumerate() {
        let lx = (*u - ax) * tw * scale.x;
        let ly = (*v - ay) * th * scale.y - shift * scale.y;
        let rx = c * lx - s * ly;
        let ry = s * lx + c * ly;
        let cx = pos.x * cw + rx;
        let cy = pos.y * ch + ry;
        canvas_corners[i] = [cx, cy];
        norm_corners[i] = [cx / cw, cy / ch];
    }
    Geometry {
        canvas_corners,
        norm_corners,
    }
}

fn point_in_quad(p: [f32; 2], q: &[[f32; 2]; 4]) -> bool {
    let mut sign = 0.0f32;
    for i in 0..4 {
        let a = q[i];
        let b = q[(i + 1) % 4];
        let cross = (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0]);
        if cross.abs() < 1e-7 {
            continue;
        }
        let s = cross.signum();
        if sign == 0.0 {
            sign = s;
        } else if s != sign {
            return false;
        }
    }
    true
}

/// Topmost layer (index into `Project::layers`) containing the normalized point.
pub fn hit_test(geometries: &[LayerGeometry], nx: f32, ny: f32) -> Option<usize> {
    for g in geometries.iter().rev() {
        if point_in_quad([nx, ny], &g.corners) {
            return Some(g.layer_index);
        }
    }
    None
}

/// Corners of a layer in normalized canvas coordinates: TL, TR, BR, BL.
pub fn geometry_for_layer(
    geometries: &[LayerGeometry],
    layer_index: usize,
) -> Option<[[f32; 2]; 4]> {
    geometries
        .iter()
        .find(|g| g.layer_index == layer_index)
        .map(|g| g.corners)
}

#[cfg(test)]
mod tests {
    use super::*;
    use wp_core::Vec2;

    fn layer(kind: &str, tex: (u32, u32)) -> Layer {
        let mut l = Layer {
            kind: kind.into(),
            ..Default::default()
        };
        l.position = Vec2::new(0.5, 0.5);
        l.anchor = Vec2::new(0.5, 0.5);
        l.scale = Vec2::new(1.0, 1.0);
        let _ = tex;
        l
    }

    fn approx(a: f32, b: f32) {
        assert!((a - b).abs() < 1e-4, "{a} != {b}");
    }

    #[test]
    fn custom_layer_centers_quad_around_position() {
        let l = layer("image", (200, 100));
        let g = compute_layer_geometry(&l, 200, 100, 1000.0, 500.0, 0.0, 0.0);
        assert_eq!(
            g.canvas_corners,
            [
                [400.0, 200.0],
                [600.0, 200.0],
                [600.0, 300.0],
                [400.0, 300.0]
            ]
        );
        approx(g.norm_corners[0][0], 0.4);
        approx(g.norm_corners[2][1], 0.6);
    }

    #[test]
    fn custom_anchor_and_scale() {
        let mut l = layer("image", (200, 100));
        l.anchor = Vec2::new(0.0, 0.0);
        l.scale = Vec2::new(2.0, 0.5);
        let g = compute_layer_geometry(&l, 200, 100, 1000.0, 500.0, 0.0, 0.0);
        // top-left pinned at (0.5, 0.5) canvas; size 400x50
        assert_eq!(g.canvas_corners[0], [500.0, 250.0]);
        assert_eq!(g.canvas_corners[1], [900.0, 250.0]);
        assert_eq!(g.canvas_corners[3], [500.0, 300.0]);
    }

    #[test]
    fn fit_modes_compute_expected_scale() {
        let mut l = layer("image", (200, 100));
        // canvas 1000x500: sx=5, sy=5
        l.fit_mode = "fit".into();
        let g = compute_layer_geometry(&l, 200, 100, 1000.0, 500.0, 0.0, 0.0);
        approx(g.norm_corners[0][0], 0.0);
        approx(g.norm_corners[2][0], 1.0);
        approx(g.norm_corners[0][1], 0.0);
        approx(g.norm_corners[2][1], 1.0);

        // canvas 1000x1000 with 200x100 texture: sx=5, sy=10
        l.fit_mode = "fill".into();
        let g = compute_layer_geometry(&l, 200, 100, 1000.0, 1000.0, 0.0, 0.0);
        // scale 10 => 2000x1000 centered: x from -0.5 to 1.5
        approx(g.norm_corners[0][0], -0.5);
        approx(g.norm_corners[2][0], 1.5);
        approx(g.norm_corners[0][1], 0.0);

        l.fit_mode = "fit".into();
        let g = compute_layer_geometry(&l, 200, 100, 1000.0, 1000.0, 0.0, 0.0);
        // scale 5 => 1000x500 centered vertically: y 0.25..0.75
        approx(g.norm_corners[0][1], 0.25);
        approx(g.norm_corners[2][1], 0.75);

        l.fit_mode = "stretch".into();
        let g = compute_layer_geometry(&l, 200, 100, 1000.0, 1000.0, 0.0, 0.0);
        approx(g.norm_corners[0][0], 0.0);
        approx(g.norm_corners[2][0], 1.0);
        approx(g.norm_corners[0][1], 0.0);
        approx(g.norm_corners[2][1], 1.0);

        l.fit_mode = "center".into();
        let g = compute_layer_geometry(&l, 200, 100, 1000.0, 1000.0, 0.0, 0.0);
        // scale 1 => 200x100 centered in 1000x1000
        approx(g.norm_corners[0][0], 0.4);
        approx(g.norm_corners[2][0], 0.6);
        approx(g.norm_corners[0][1], 0.45);
        approx(g.norm_corners[2][1], 0.55);

        // keep_aspect never upscales
        l.fit_mode = "keep_aspect".into();
        let g = compute_layer_geometry(&l, 200, 100, 4000.0, 4000.0, 0.0, 0.0);
        approx(g.norm_corners[2][0] - g.norm_corners[0][0], 200.0 / 4000.0);
    }

    #[test]
    fn fit_mode_ignores_rotation_and_text_layers_ignore_fit() {
        let mut l = layer("image", (200, 100));
        l.fit_mode = "fit".into();
        l.rotation = 0.7;
        let g = compute_layer_geometry(&l, 200, 100, 1000.0, 500.0, 0.0, 0.0);
        approx(g.norm_corners[0][1], 0.0);
        approx(g.norm_corners[1][1], 0.0);

        let mut t = layer("text", (200, 100));
        t.kind = "text".into();
        t.fit_mode = "fit".into();
        t.rotation = 0.5;
        let g = compute_layer_geometry(&t, 200, 100, 1000.0, 500.0, 0.0, 0.0);
        let rotated = compute_layer_geometry(
            &{
                let mut t2 = t.clone();
                t2.rotation = 0.5;
                t2
            },
            200,
            100,
            1000.0,
            500.0,
            0.0,
            0.0,
        );
        assert_eq!(g.canvas_corners, rotated.canvas_corners);
        // Rotated quad's top corners are no longer horizontal.
        assert!((g.canvas_corners[0][1] - g.canvas_corners[1][1]).abs() > 1.0);
    }

    #[test]
    fn rotation_keeps_anchor_fixed() {
        let mut l = layer("image", (100, 100));
        l.rotation = std::f32::consts::FRAC_PI_2;
        let g = compute_layer_geometry(&l, 100, 100, 1000.0, 1000.0, 0.0, 0.0);
        // anchor (0.5,0.5) at canvas (500,500) stays put.
        let cx = (g.canvas_corners[0][0] + g.canvas_corners[2][0]) * 0.5;
        let cy = (g.canvas_corners[0][1] + g.canvas_corners[2][1]) * 0.5;
        approx(cx, 500.0);
        approx(cy, 500.0);
    }

    #[test]
    fn baseline_mode_anchors_baseline_to_position() {
        let mut t = layer("text", (200, 100));
        t.kind = "text".into();
        t.baseline = true;
        t.anchor = Vec2::new(0.5, 0.5);
        t.position = Vec2::new(0.25, 0.5);
        t.scale = Vec2::new(2.0, 1.0);
        let g = compute_layer_geometry(&t, 200, 100, 1000.0, 1000.0, 80.0, 60.0);
        // baseline anchor is (0,0) of the layer plus shift 80 px in y, scaled by 1.
        // TL corner: x = 250, y = 500 - 80 + 0*... => anchor top-left = (250, 420)
        approx(g.canvas_corners[0][0], 250.0);
        approx(g.canvas_corners[0][1], 420.0);
    }

    #[test]
    fn hit_test_returns_topmost_and_handles_rotation() {
        let a = LayerGeometry {
            layer_index: 1,
            corners: [[0.0, 0.0], [0.5, 0.0], [0.5, 0.5], [0.0, 0.5]],
        };
        let b = LayerGeometry {
            layer_index: 2,
            corners: [[0.25, 0.25], [0.75, 0.25], [0.75, 0.75], [0.25, 0.75]],
        };
        assert_eq!(hit_test(&[a.clone(), b.clone()], 0.1, 0.1), Some(1));
        assert_eq!(hit_test(&[a.clone(), b.clone()], 0.4, 0.4), Some(2));
        assert_eq!(hit_test(&[a.clone(), b.clone()], 0.9, 0.9), None);
        assert_eq!(hit_test(&[], 0.5, 0.5), None);
        // Rotated 45° square around (0.5,0.5).
        let l = {
            let mut l = layer("image", (100, 100));
            l.rotation = std::f32::consts::FRAC_PI_4;
            l
        };
        let g = compute_layer_geometry(&l, 100, 100, 100.0, 100.0, 0.0, 0.0);
        let geo = [LayerGeometry {
            layer_index: 5,
            corners: g.norm_corners,
        }];
        assert_eq!(hit_test(&geo, 0.5, 0.5), Some(5));
        // Corner of the axis-aligned box is outside the rotated diamond.
        assert_eq!(hit_test(&geo, 0.02, 0.02), None);
        assert_eq!(geometry_for_layer(&geo, 5), Some(g.norm_corners));
        assert_eq!(geometry_for_layer(&geo, 6), None);
    }

    #[test]
    fn vertices_convert_canvas_to_ndc_with_top_left_origin() {
        let l = layer("image", (100, 100));
        let g = compute_layer_geometry(&l, 100, 100, 1000.0, 1000.0, 0.0, 0.0);
        let v = g.vertices_ncd(1000.0, 1000.0, 1000.0, 1000.0);
        assert_eq!(v.len(), 6);
        // TL corner (450,450) -> NDC (-0.1, 0.1)
        approx(v[0].pos[0], -0.1);
        approx(v[0].pos[1], 0.1);
        approx(v[0].uv[0], 0.0);
        approx(v[0].uv[1], 0.0);
        // BR corner (550,550) -> NDC (0.1, -0.1)
        approx(v[2].pos[0], 0.1);
        approx(v[2].pos[1], -0.1);
    }
}
