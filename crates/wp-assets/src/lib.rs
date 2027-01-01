//! CPU-side rasterization: raster images, SVG (resvg) and text (ab_glyph with
//! system font fallback). Produces straight-alpha RGBA8 images sized in canvas
//! pixels.

use ab_glyph::{point, Font, FontVec, Glyph, PxScale, ScaleFont};
use std::sync::Arc;
use wp_core::Layer;

#[derive(Clone, Debug)]
pub struct RasterImage {
    pub width: u32,
    pub height: u32,
    /// Straight-alpha, row-major RGBA8.
    pub rgba: Vec<u8>,
    /// Distance from the top of the image to the first baseline (text only).
    pub baseline: f32,
    /// Font ascent in pixels (text only).
    pub ascent: f32,
    /// Non-fatal issues encountered while rasterizing (e.g. clamped sizes).
    pub warnings: Vec<String>,
}

impl RasterImage {
    pub fn new(width: u32, height: u32, rgba: Vec<u8>) -> Self {
        Self {
            width,
            height,
            rgba,
            baseline: 0.0,
            ascent: 0.0,
            warnings: Vec::new(),
        }
    }
    pub fn size_f32(&self) -> (f32, f32) {
        (self.width as f32, self.height as f32)
    }
}

fn un_premultiply(rgba: &mut [u8]) {
    for px in rgba.chunks_exact_mut(4) {
        let a = px[3];
        if a == 0 {
            px[0] = 0;
            px[1] = 0;
            px[2] = 0;
        } else if a < 255 {
            px[0] = ((px[0] as u32 * 255 + a as u32 / 2) / a as u32).min(255) as u8;
            px[1] = ((px[1] as u32 * 255 + a as u32 / 2) / a as u32).min(255) as u8;
            px[2] = ((px[2] as u32 * 255 + a as u32 / 2) / a as u32).min(255) as u8;
        }
    }
}

/// Rasterizes an SVG string at `scale` (the original uses 4x for logo layers).
pub fn rasterize_svg(svg: &str, scale: f32) -> Result<RasterImage, String> {
    let options = resvg::usvg::Options::default();
    let tree = resvg::usvg::Tree::from_str(svg, &options).map_err(|e| format!("SVG parse: {e}"))?;
    let size = tree.size();
    let scale = if scale > 0.0 { scale } else { 1.0 };
    let w = (size.width() * scale).ceil().max(1.0);
    let h = (size.height() * scale).ceil().max(1.0);
    let mut warnings = Vec::new();
    if w > 16384.0 || h > 16384.0 {
        warnings.push(format!(
            "SVG {w}×{h} exceeds the 16384 px texture limit and was clamped"
        ));
    }
    let width = w.min(16384.0) as u32;
    let height = h.min(16384.0) as u32;
    let mut pixmap = resvg::tiny_skia::Pixmap::new(width, height)
        .ok_or_else(|| "SVG: cannot allocate pixmap".to_string())?;
    let sx = width as f32 / size.width().max(1e-6);
    let sy = height as f32 / size.height().max(1e-6);
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::from_scale(sx, sy),
        &mut pixmap.as_mut(),
    );
    let mut rgba = pixmap.take();
    un_premultiply(&mut rgba);
    let mut image = RasterImage::new(width, height, rgba);
    image.warnings = warnings;
    Ok(image)
}

/// Rasterizes an SVG string to an exact pixel size, upscaling/downscaling the
/// document uniformly to fill `width` x `height`.
pub fn rasterize_svg_sized(svg: &str, width: u32, height: u32) -> Result<RasterImage, String> {
    let width = width.max(1);
    let height = height.max(1);
    let options = resvg::usvg::Options::default();
    let tree = resvg::usvg::Tree::from_str(svg, &options).map_err(|e| format!("SVG parse: {e}"))?;
    let size = tree.size();
    let mut pixmap = resvg::tiny_skia::Pixmap::new(width, height)
        .ok_or_else(|| "SVG: cannot allocate pixmap".to_string())?;
    let sx = width as f32 / size.width().max(1e-6);
    let sy = height as f32 / size.height().max(1e-6);
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::from_scale(sx, sy),
        &mut pixmap.as_mut(),
    );
    let mut rgba = pixmap.take();
    un_premultiply(&mut rgba);
    Ok(RasterImage::new(width, height, rgba))
}

/// Loads a raster image (PNG/JPEG/WebP) or SVG file (`.svg` extension).
/// Embedded `svg_source` takes precedence, matching the original renderer.
pub fn rasterize_layer_image(layer: &Layer) -> Result<RasterImage, String> {
    let path = layer.texture_path.trim();
    if !layer.svg_source.trim().is_empty() {
        return rasterize_svg(&layer.svg_source, 4.0);
    }
    if path.is_empty() {
        return Err("image layer has no texture_path".into());
    }
    if path.to_ascii_lowercase().ends_with(".svg") {
        let source = std::fs::read_to_string(path).map_err(|e| format!("SVG read {path}: {e}"))?;
        return rasterize_svg(&source, 4.0);
    }
    let img = image::open(path).map_err(|e| format!("cannot load image {path}: {e}"))?;
    let rgba = img.to_rgba8();
    let (width, height) = rgba.dimensions();
    Ok(RasterImage::new(width, height, rgba.into_raw()))
}

pub fn rasterize_svg_bytes(svg: &str, _mime: &str) -> Result<RasterImage, String> {
    rasterize_svg(svg, 4.0)
}

/// Loads a PNG/JPEG/WebP image from disk as straight-alpha RGBA8.
pub fn load_image_rgba(path: &std::path::Path) -> Result<RasterImage, String> {
    let img = image::open(path).map_err(|e| format!("load {}: {e}", path.display()))?;
    let rgba = img.to_rgba8();
    let (width, height) = rgba.dimensions();
    Ok(RasterImage::new(width, height, rgba.into_raw()))
}

// ---------------------------------------------------------------------------
// Text
// ---------------------------------------------------------------------------

struct FontSet {
    db: Arc<fontdb::Database>,
    primary: FontVec,
    fallbacks: Vec<FontVec>,
    fallback_tried: Vec<bool>,
}

struct GlyphRaster {
    offset_x: f32,
    offset_y: f32,
    width: usize,
    height: usize,
    coverage: Vec<u8>,
    advance: f32,
}

static FALLBACK_FAMILIES: &[&[&str]] = &[
    // Hiragino Sans GB is a much smaller CJK face than PingFang (~23MB vs
    // ~78MB); PingFang stays as a secondary choice.
    &["Hiragino Sans GB", "PingFang SC", "STHeiti"],
    &["Arial Unicode MS", "Apple Symbols"],
];

fn font_query(db: &fontdb::Database, families: &[&str]) -> Option<fontdb::ID> {
    let families: Vec<fontdb::Family<'_>> = families
        .iter()
        .map(|name| fontdb::Family::Name(name))
        .collect();
    db.query(&fontdb::Query {
        families: &families,
        weight: fontdb::Weight::NORMAL,
        stretch: fontdb::Stretch::Normal,
        style: fontdb::Style::Normal,
    })
}

fn load_face(db: &fontdb::Database, id: fontdb::ID) -> Option<FontVec> {
    db.with_face_data(id, |data, face_index| {
        FontVec::try_from_vec_and_index(data.to_vec(), face_index).ok()
    })?
}

fn load_font_file(path: &str) -> Option<FontVec> {
    let data = std::fs::read(path).ok()?;
    FontVec::try_from_vec_and_index(data, 0).ok()
}

fn build_font_set(font_path: &str, monospace: bool) -> Option<FontSet> {
    let db = system_db();
    let mut primary: Option<FontVec> = None;
    if !font_path.trim().is_empty() {
        primary = load_font_file(font_path.trim());
    }
    if primary.is_none() {
        let families: &[&str] = if monospace {
            &["Menlo", "Monaco", "Courier New", "Courier"]
        } else {
            &["Helvetica Neue", "Helvetica", "Arial", "Geneva"]
        };
        if let Some(id) = font_query(&db, families) {
            primary = load_face(&db, id);
        }
    }
    let primary = primary?;
    let fallback_tried = vec![false; FALLBACK_FAMILIES.len()];
    Some(FontSet {
        db,
        primary,
        fallbacks: Vec::new(),
        fallback_tried,
    })
}

impl FontSet {
    fn has_glyph(font: &FontVec, ch: char) -> bool {
        font.glyph_id(ch).0 != 0
    }

    /// Returns the index into `primary`/`fallbacks` covering `ch`, loading
    /// fallback faces lazily (most Latin-only text never touches the CJK font).
    fn font_index_for(&mut self, ch: char) -> usize {
        if Self::has_glyph(&self.primary, ch) {
            return 0;
        }
        for (slot, families) in FALLBACK_FAMILIES.iter().enumerate() {
            if !self.fallback_tried[slot] {
                self.fallback_tried[slot] = true;
                if let Some(id) = font_query(&self.db, families) {
                    if let Some(face) = load_face(&self.db, id) {
                        self.fallbacks.push(face);
                    }
                }
            }
        }
        for (i, face) in self.fallbacks.iter().enumerate() {
            if Self::has_glyph(face, ch) {
                return i + 1;
            }
        }
        0
    }

    fn font_at(&self, idx: usize) -> &FontVec {
        if idx == 0 {
            &self.primary
        } else {
            &self.fallbacks[idx - 1]
        }
    }

    fn advance(&mut self, ch: char, font_size: f32) -> f32 {
        let idx = self.font_index_for(ch);
        let face = self.font_at(idx);
        let scaled = face.as_scaled(PxScale::from(font_size));
        scaled.h_advance(face.glyph_id(ch))
    }

    fn line_metrics(&self, font_size: f32) -> (f32, f32) {
        let scaled = self.primary.as_scaled(PxScale::from(font_size));
        let ascent = scaled.ascent();
        let height = scaled.height() + scaled.line_gap();
        (ascent, height)
    }

    fn rasterize(&mut self, ch: char, font_size: f32) -> GlyphRaster {
        let idx = self.font_index_for(ch);
        let face = self.font_at(idx);
        let scale = PxScale::from(font_size);
        let scaled = face.as_scaled(scale);
        let id = face.glyph_id(ch);
        let advance = scaled.h_advance(id);
        let glyph = Glyph {
            id,
            scale,
            position: point(0.0, 0.0),
        };
        let Some(outline) = scaled.outline_glyph(glyph) else {
            return GlyphRaster {
                offset_x: 0.0,
                offset_y: 0.0,
                width: 0,
                height: 0,
                coverage: Vec::new(),
                advance,
            };
        };
        let bounds = outline.px_bounds();
        let width = bounds.width().ceil().max(0.0) as usize;
        let height = bounds.height().ceil().max(0.0) as usize;
        let mut coverage = Vec::new();
        if width > 0 && height > 0 {
            coverage.resize(width * height, 0u8);
            outline.draw(|x, y, value| {
                let (x, y) = (x as usize, y as usize);
                if x < width && y < height {
                    coverage[y * width + x] = (value.clamp(0.0, 1.0) * 255.0).round() as u8;
                }
            });
        }
        GlyphRaster {
            offset_x: bounds.min.x,
            offset_y: bounds.min.y,
            width,
            height,
            coverage,
            advance,
        }
    }
}

fn system_db() -> Arc<fontdb::Database> {
    use std::sync::OnceLock;
    static DB: OnceLock<Arc<fontdb::Database>> = OnceLock::new();
    DB.get_or_init(|| {
        let mut db = fontdb::Database::new();
        db.load_system_fonts();
        Arc::new(db)
    })
    .clone()
}

type SharedFontSet = std::rc::Rc<std::cell::RefCell<FontSet>>;
type FontCache = std::collections::HashMap<(String, bool), SharedFontSet>;

/// Loaded font sets, cached per thread. Fallback faces load lazily on the first
/// missing glyph, so startup only reads the primary face.
fn cached_font_set(font_path: &str, monospace: bool) -> Option<SharedFontSet> {
    use std::cell::RefCell;
    use std::rc::Rc;
    thread_local! {
        static CACHE: RefCell<FontCache> = RefCell::new(FontCache::new());
    }
    let key = (font_path.trim().to_string(), monospace);
    CACHE.with(|cache| {
        if let Some(set) = cache.borrow().get(&key) {
            return Some(set.clone());
        }
        let set = build_font_set(&key.0, monospace)?;
        let mut map = cache.borrow_mut();
        if map.len() > 8 {
            map.clear();
        }
        let rc = Rc::new(RefCell::new(set));
        map.insert(key, rc.clone());
        Some(rc)
    })
}

/// Horizontal alignment helper: offset of a line relative to the widest line.
fn align_offset(line_width: f32, widest: f32, align: &str) -> f32 {
    match align {
        "center" => (widest - line_width) * 0.5,
        "right" => widest - line_width,
        _ => 0.0,
    }
}

/// Rasterizes text into a white RGB + alpha coverage texture. `font_size` is in
/// canvas pixels. Extra padding leaves room for outline/glow shaders.
pub fn rasterize_text(layer: &Layer) -> Result<RasterImage, String> {
    let text = if layer.text.is_empty() {
        " "
    } else {
        &layer.text
    };
    let font_size = layer.font_size.clamp(4, 2048) as f32;
    let monospace = layer.device_info;
    let font_set = cached_font_set(&layer.font_path, monospace)
        .ok_or_else(|| "no usable font found".to_string())?;
    let mut fs = font_set.borrow_mut();
    let (ascent, raw_line_height) = fs.line_metrics(font_size);
    let line_height = raw_line_height.max(font_size * 0.95).max(1.0);

    // Split lines, keeping empty lines.
    let lines: Vec<&str> = text.split('\n').collect();
    let mut line_widths: Vec<f32> = Vec::with_capacity(lines.len());
    for line in &lines {
        let mut w = 0.0f32;
        for ch in line.chars() {
            w += fs.advance(ch, font_size);
        }
        line_widths.push(w);
    }
    let widest = line_widths.iter().cloned().fold(0.0f32, f32::max);
    let block_w = widest.max(1.0);
    let block_h = (lines.len() as f32) * line_height;
    // Extra padding leaves room for outline/glow/drop-shadow shaders. The
    // drop-shadow offsets/radius are UV fractions of the rasterized texture, so
    // approximate how many pixels they cover from the text block size.
    let mut pad = (font_size * 0.35).ceil() + 4.0;
    if wp_core::shaders::normalize_layer_shader(&layer.shader_path) == "drop_shadow" {
        let def = wp_core::shaders::layer_def("drop_shadow");
        let p = |name: &str| wp_core::shaders::layer_param_f32(layer, def, name);
        let reach = p("offset_x").abs().max(p("offset_y").abs()) + p("radius") * 1.2;
        let approx = block_w.max(block_h).max(font_size);
        pad += (reach * approx).ceil();
    }
    let want_w = (block_w + pad * 2.0).ceil();
    let want_h = (block_h + pad * 2.0).ceil();
    let mut warnings = Vec::new();
    const MAX_TEXT_TEX: f32 = 8192.0;
    if want_w > MAX_TEXT_TEX || want_h > MAX_TEXT_TEX {
        warnings.push(format!(
            "text layer {:.0}×{:.0} px exceeds the {MAX_TEXT_TEX:.0} px texture limit and was clamped",
            want_w, want_h
        ));
    }
    let img_w = want_w.min(MAX_TEXT_TEX) as u32;
    let img_h = want_h.min(MAX_TEXT_TEX) as u32;
    let mut rgba = vec![255u8; (img_w * img_h * 4) as usize];
    for px in rgba.chunks_exact_mut(4) {
        px[3] = 0;
    }

    for (line_idx, line) in lines.iter().enumerate() {
        let x_off = pad + align_offset(line_widths[line_idx], widest, &layer.h_align);
        let baseline_y = pad + ascent + line_idx as f32 * line_height;
        let mut pen_x = x_off;
        for ch in line.chars() {
            let glyph = fs.rasterize(ch, font_size);
            let gx = (pen_x + glyph.offset_x).round() as i32;
            let gy = (baseline_y + glyph.offset_y).round() as i32;
            for row in 0..glyph.height {
                let dy = gy + row as i32;
                if dy < 0 || dy >= img_h as i32 {
                    continue;
                }
                for col in 0..glyph.width {
                    let dx = gx + col as i32;
                    if dx < 0 || dx >= img_w as i32 {
                        continue;
                    }
                    let cov = glyph.coverage[row * glyph.width + col];
                    if cov == 0 {
                        continue;
                    }
                    let idx = ((dy as u32 * img_w + dx as u32) * 4 + 3) as usize;
                    rgba[idx] = rgba[idx].saturating_add(cov);
                }
            }
            pen_x += glyph.advance;
        }
    }

    Ok(RasterImage {
        width: img_w,
        height: img_h,
        rgba,
        baseline: pad + ascent,
        ascent,
        warnings,
    })
}

/// Text used by Device Info layers: refreshed on demand before rendering.
pub fn refresh_device_info_layers(project: &mut wp_core::Project) {
    let mut info: Option<String> = None;
    for layer in &mut project.layers {
        if layer.device_info {
            let text = info.get_or_insert_with(wp_core::device_info::device_info_text);
            if layer.text != *text {
                layer.text = text.clone();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ink_bbox(img: &RasterImage) -> Option<(u32, u32, u32, u32)> {
        ink_bbox_rows(img, 0, img.height)
    }

    fn ink_bbox_rows(img: &RasterImage, y0: u32, y1: u32) -> Option<(u32, u32, u32, u32)> {
        let mut bbox: Option<(u32, u32, u32, u32)> = None;
        for y in y0..y1.min(img.height) {
            for x in 0..img.width {
                let a = img.rgba[((y * img.width + x) * 4 + 3) as usize];
                if a > 0 {
                    bbox = Some(match bbox {
                        None => (x, y, x, y),
                        Some((x0, y0, x1, y1)) => (x0.min(x), y0.min(y), x1.max(x), y1.max(y)),
                    });
                }
            }
        }
        bbox
    }

    #[test]
    fn un_premultiply_recovers_straight_alpha() {
        // half-transparent orange, premultiplied: (128, 64, 32, 128)
        let mut rgba = vec![128u8, 64, 32, 128];
        un_premultiply(&mut rgba);
        assert_eq!(&rgba[0..4], &[255, 128, 64, 128]);
        let mut clear = vec![99u8, 88, 77, 0];
        un_premultiply(&mut clear);
        assert_eq!(&clear[0..4], &[0, 0, 0, 0]);
        let mut opaque = vec![10u8, 20, 30, 255];
        un_premultiply(&mut opaque);
        assert_eq!(&opaque[0..4], &[10, 20, 30, 255]);
    }

    #[test]
    fn rasterize_svg_sized_uses_exact_dimensions_and_antialiases() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24">
            <path d="M2 2 L22 22" stroke="#ffffff" stroke-width="2"/>
        </svg>"##;
        let img = rasterize_svg_sized(svg, 24, 24).expect("svg renders");
        assert_eq!((img.width, img.height), (24, 24));
        assert!(
            img.rgba.chunks_exact(4).any(|px| px[3] > 0 && px[3] < 255),
            "expected partially transparent antialiased edge pixels"
        );
        assert!(rasterize_svg_sized("<svg", 24, 24).is_err());
    }

    #[test]
    fn rasterize_svg_scales_by_four_and_keeps_colour() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="5" viewBox="0 0 10 5">
            <rect x="0" y="0" width="10" height="5" fill="#ff8040"/>
        </svg>"##;
        let img = rasterize_svg(svg, 4.0).expect("svg renders");
        assert_eq!((img.width, img.height), (40, 20));
        assert!(img.warnings.is_empty());
        let px = &img.rgba[(10 * 40 + 20) * 4..][..4];
        assert_eq!(px[3], 255);
        assert!(px[0] > 240 && (120..=136).contains(&px[1]) && (56..=72).contains(&px[2]));
        // Bad SVG is an error, not a panic.
        assert!(rasterize_svg("<svg", 4.0).is_err());
    }

    #[test]
    fn rasterize_svg_warns_when_clamped() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="5000" height="2" viewBox="0 0 5000 2">
            <rect width="5000" height="2" fill="#123456"/>
        </svg>"##;
        let img = rasterize_svg(svg, 4.0).expect("clamped svg still renders");
        assert_eq!(img.width, 16384);
        assert_eq!(img.warnings.len(), 1);
        assert!(img.warnings[0].contains("clamped"));
    }

    #[test]
    fn align_offset_matches_alignment_modes() {
        assert_eq!(align_offset(40.0, 100.0, "left"), 0.0);
        assert_eq!(align_offset(40.0, 100.0, "center"), 30.0);
        assert_eq!(align_offset(40.0, 100.0, "right"), 60.0);
        assert_eq!(align_offset(40.0, 100.0, "anything-else"), 0.0);
    }

    #[test]
    fn rasterize_text_draws_ink_and_reports_metrics() {
        let mut layer = Layer::text_layer("Hg");
        layer.font_size = 64;
        let Ok(img) = rasterize_text(&layer) else {
            // No usable system font (non-macOS CI without fonts): skip.
            return;
        };
        assert!(img.width > 40 && img.height > 40);
        assert!(img.baseline > 0.0 && img.baseline < img.height as f32);
        assert!(img.ascent > 0.0);
        assert!(img.warnings.is_empty());
        assert!(ink_bbox(&img).is_some(), "text should leave ink");
    }

    #[test]
    fn rasterize_text_honours_horizontal_alignment() {
        let mut left = Layer::text_layer("I\nWWWWWWWW");
        left.font_size = 48;
        left.h_align = "left".into();
        let mut center = left.clone();
        center.h_align = "center".into();
        let (Ok(a), Ok(b)) = (rasterize_text(&left), rasterize_text(&center)) else {
            return;
        };
        let top = a.height / 2;
        let bbox_a = ink_bbox_rows(&a, 0, top).expect("top line ink");
        let bbox_b = ink_bbox_rows(&b, 0, top).expect("top line ink");
        // Width is the same; the short top line shifts right in center mode.
        assert_eq!(a.width, b.width);
        assert!(
            bbox_b.0 > bbox_a.0,
            "center aligned short line starts further right ({} vs {})",
            bbox_b.0,
            bbox_a.0
        );
    }

    #[test]
    fn rasterize_text_warns_instead_of_silently_truncating_oversized_text() {
        let mut layer = Layer::text_layer(&"\n".repeat(17));
        layer.font_size = 1024;
        let Ok(img) = rasterize_text(&layer) else {
            return;
        };
        assert_eq!(img.height, 8192);
        assert_eq!(img.warnings.len(), 1);
        assert!(img.warnings[0].contains("clamped"));
    }

    #[test]
    fn drop_shadow_increases_text_padding() {
        let mut plain = Layer::text_layer("Shadow");
        plain.font_size = 64;
        let mut shadow = plain.clone();
        shadow.shader_path = "res://shaders/drop_shadow.gdshader".into();
        shadow.set_f32_param("offset_x", 0.05);
        shadow.set_f32_param("offset_y", 0.08);
        shadow.set_f32_param("radius", 0.03);
        let (Ok(a), Ok(b)) = (rasterize_text(&plain), rasterize_text(&shadow)) else {
            return;
        };
        assert!(
            b.width > a.width && b.height > a.height,
            "drop_shadow padding: {:?}x{:?} vs {:?}x{:?}",
            a.width,
            a.height,
            b.width,
            b.height
        );
        assert!(b.warnings.is_empty());
    }

    #[test]
    fn load_image_rgba_round_trips_a_png() {
        let dir = std::env::temp_dir();
        let path = dir.join(format!("wp-assets-test-{}.png", std::process::id()));
        let img = image::RgbaImage::from_raw(2, 1, vec![255, 0, 0, 255, 0, 255, 0, 128]).unwrap();
        img.save(&path).unwrap();
        let loaded = load_image_rgba(&path).expect("loads png");
        assert_eq!((loaded.width, loaded.height), (2, 1));
        assert_eq!(&loaded.rgba[0..4], &[255, 0, 0, 255]);
        let _ = std::fs::remove_file(&path);
        assert!(load_image_rgba(std::path::Path::new("/nonexistent/nope.png")).is_err());
    }

    #[test]
    fn empty_text_rasterizes_without_panicking() {
        let mut layer = Layer::text_layer("");
        layer.font_size = 4;
        let Ok(img) = rasterize_text(&layer) else {
            return;
        };
        assert!(img.width >= 1 && img.height >= 1);
    }
}
