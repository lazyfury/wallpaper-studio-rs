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
}

impl RasterImage {
    pub fn new(width: u32, height: u32, rgba: Vec<u8>) -> Self {
        Self {
            width,
            height,
            rgba,
            baseline: 0.0,
            ascent: 0.0,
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

// ---------------------------------------------------------------------------
// Text
// ---------------------------------------------------------------------------

struct FontSet {
    db: Arc<fontdb::Database>,
    primary: FontVec,
    fallbacks: Vec<FontVec>,
    fallback_tried: [bool; 2],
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
    Some(FontSet {
        db,
        primary,
        fallbacks: Vec::new(),
        fallback_tried: [false; 2],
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

/// Loaded font sets, cached per thread. Fallback faces load lazily on the first
/// missing glyph, so startup only reads the primary face.
fn cached_font_set(
    font_path: &str,
    monospace: bool,
) -> Option<std::rc::Rc<std::cell::RefCell<FontSet>>> {
    use std::cell::RefCell;
    use std::collections::HashMap;
    use std::rc::Rc;
    thread_local! {
        static CACHE: RefCell<HashMap<(String, bool), Rc<RefCell<FontSet>>>> =
            RefCell::new(HashMap::new());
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
    let pad = (font_size * 0.35).ceil() + 4.0;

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
    let img_w = (block_w + pad * 2.0).ceil().min(8192.0) as u32;
    let img_h = (block_h + pad * 2.0).ceil().min(8192.0) as u32;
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
