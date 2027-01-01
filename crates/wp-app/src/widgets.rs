//! Custom igui widgets used by the editor: compact slider, SVG icon and
//! icon-button.

use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};

use igui_components::{Component, Spec, Text};
use igui_core::{Color as IColor, Cursor, Edges, Rect, Size, Vec2};
use igui_render::{Paint, PaintContext, TextAlign, TextureId};
use igui_svg::SvgDocument;
use igui_theme::{Theme, Tone};
use igui_ui::{
    Align, Container, FlexStyle, InteractState, Justify, MouseFilter, PointerPhase, SurfaceStyle,
};

use crate::design;

// ---------------------------------------------------------------------------
// Slider
// ---------------------------------------------------------------------------

pub struct Slider {
    spec: Spec,
    theme: &'static dyn Theme,
    label: String,
    min: f32,
    max: f32,
    step: f32,
    decimals: usize,
    get: Rc<dyn Fn() -> f32>,
    set: Rc<dyn Fn(f32)>,
}

impl Slider {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        theme: &'static dyn Theme,
        label: impl Into<String>,
        min: f32,
        max: f32,
        step: f32,
        decimals: usize,
        get: impl Fn() -> f32 + 'static,
        set: impl Fn(f32) + 'static,
    ) -> Self {
        Self {
            spec: Spec::leaf(),
            theme,
            label: label.into(),
            min,
            max: max.max(min + 1e-6),
            step: if step > 0.0 { step } else { 0.01 },
            decimals,
            get: Rc::new(get),
            set: Rc::new(set),
        }
    }
}

impl Component for Slider {
    fn spec(&mut self) -> &mut Spec {
        &mut self.spec
    }

    fn name(&self) -> &'static str {
        "Slider"
    }

    fn container(&self) -> Container {
        Container::Flex(FlexStyle::default().padding(Edges::ZERO))
    }

    fn prepare(&mut self) {
        self.spec.data.min_size = Size::new(80.0, design::CONTROL_MD);
        self.spec.data.layout.grow = 1.0;
        self.spec.data.mouse_filter = MouseFilter::Stop;
        self.spec.data.cursor = Cursor::Pointer;

        let theme = self.theme;
        let label = self.label.clone();
        let decimals = self.decimals;
        let min = self.min;
        let max = self.max;
        let step = self.step;
        let get = self.get.clone();

        self.spec.foreground = Some(Box::new(
            move |ctx: &mut PaintContext, rect: Rect, state: InteractState| {
                let value = (get)();
                let t = ((value - min) / (max - min)).clamp(0.0, 1.0);
                let palette = theme.palette();
                let label_color = if state.hovered {
                    palette.foreground
                } else {
                    palette.muted
                };
                let base_y = rect.top() + design::SPACE_LG;
                ctx.draw_text(
                    label.clone(),
                    Vec2::new(rect.left(), base_y),
                    design::FONT_CAPTION,
                    TextAlign::Left,
                    Paint::solid(label_color),
                );
                let value_text = format!("{:.*}", decimals, value);
                ctx.draw_text(
                    value_text,
                    Vec2::new(rect.right(), base_y),
                    design::FONT_CAPTION,
                    TextAlign::Right,
                    Paint::solid(palette.foreground),
                );
                let track_h = 3.0;
                let track_y = rect.top() + 20.0;
                let track = Rect::from_min_size(
                    Vec2::new(rect.left(), track_y),
                    Size::new(rect.size.width, track_h),
                );
                ctx.fill_rounded_rect(track, track_h * 0.5, palette.border);
                let knob_x = rect.left() + t * rect.size.width;
                if knob_x > rect.left() + 0.5 {
                    let fill = Rect::from_min_size(
                        Vec2::new(rect.left(), track_y),
                        Size::new(knob_x - rect.left(), track_h),
                    );
                    ctx.fill_rounded_rect(fill, track_h * 0.5, palette.accent);
                }
                let knob_color = if state.hovered || state.pressed {
                    palette.foreground
                } else {
                    palette.accent
                };
                ctx.fill_circle(Vec2::new(knob_x, track_y + track_h * 0.5), 4.5, knob_color);
            },
        ));

        let set_pointer = self.set.clone();
        let get_pointer = self.get.clone();
        self.spec.on_pointer = Some(Box::new(
            move |_tree, _id, phase, rect, point| match phase {
                PointerPhase::Down | PointerPhase::Move => {
                    let width = rect.size.width.max(1.0);
                    let x = ((point.x - rect.left()) / width).clamp(0.0, 1.0);
                    let raw = min + x * (max - min);
                    let snapped = ((raw / step).round() * step).clamp(min, max);
                    let current = (get_pointer)();
                    if (snapped - current).abs() > step * 0.25 {
                        (set_pointer)(snapped);
                    }
                }
                PointerPhase::Up | PointerPhase::DoubleClick => {}
            },
        ));
    }
}

// ---------------------------------------------------------------------------
// SVG icon
// ---------------------------------------------------------------------------

/// Rasterized icon texture ids start here (preview is 1, gallery is 100..).
const ICON_TEX_BASE: u32 = 1000;
/// Logical icon sizes emitted by the UI; each icon gets one texture per slot.
pub const ICON_SIZES: [f32; 4] = [12.0, 13.0, 14.0, 16.0];

static ICON_TEXTURES_READY: AtomicBool = AtomicBool::new(false);

/// Called once the rasterized icon textures have been registered on the GPU.
pub fn set_icon_textures_ready(ready: bool) {
    ICON_TEXTURES_READY.store(ready, Ordering::Relaxed);
}

fn icon_textures_ready() -> bool {
    ICON_TEXTURES_READY.load(Ordering::Relaxed)
}

fn icon_slot(size: f32) -> Option<usize> {
    ICON_SIZES
        .iter()
        .position(|slot| (*slot - size).abs() < 0.25)
}

/// Texture id for a built-in icon at `size`, or `None` when that size uses
/// the vector fallback.
pub fn icon_texture_id(icon_index: usize, size: f32) -> Option<TextureId> {
    let slot = icon_slot(size)?;
    Some(TextureId::new(
        ICON_TEX_BASE + (icon_index * ICON_SIZES.len() + slot) as u32,
    ))
}

pub struct SvgIcon {
    spec: Spec,
    theme: &'static dyn Theme,
    doc: SvgDocument,
    icon_index: Option<usize>,
    size: f32,
    color: Option<IColor>,
    tone: Tone,
}

impl SvgIcon {
    pub fn new(theme: &'static dyn Theme, svg: &str) -> Self {
        Self::from_parts(theme, parse_icon(svg), crate::icons::index_of(svg))
    }

    pub fn from_doc(theme: &'static dyn Theme, doc: SvgDocument) -> Self {
        Self::from_parts(theme, doc, None)
    }

    fn from_parts(theme: &'static dyn Theme, doc: SvgDocument, icon_index: Option<usize>) -> Self {
        Self {
            spec: Spec::leaf(),
            theme,
            doc,
            icon_index,
            size: 14.0,
            color: None,
            tone: Tone::Default,
        }
    }

    fn with_icon_index(mut self, icon_index: Option<usize>) -> Self {
        self.icon_index = icon_index;
        self
    }

    pub fn size(mut self, size: f32) -> Self {
        self.size = size;
        self
    }

    pub fn color(mut self, color: IColor) -> Self {
        self.color = Some(color);
        self
    }

    pub fn tone(mut self, tone: Tone) -> Self {
        self.tone = tone;
        self
    }
}

pub fn parse_icon(svg: &str) -> SvgDocument {
    SvgDocument::parse(svg).unwrap_or_else(|_| {
        SvgDocument::parse(
            r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><line x1="5" y1="12" x2="19" y2="12"/></svg>"##,
        )
        .expect("fallback icon parses")
    })
}

impl Component for SvgIcon {
    fn spec(&mut self) -> &mut Spec {
        &mut self.spec
    }

    fn name(&self) -> &'static str {
        "SvgIcon"
    }

    fn container(&self) -> Container {
        Container::Flex(FlexStyle::row().padding(Edges::ZERO).gap(0.0))
    }

    fn prepare(&mut self) {
        let theme = self.theme;
        let size = self.size.max(4.0);
        let doc = self.doc.clone();
        let icon_index = self.icon_index;
        let color = self.color.unwrap_or_else(|| self.tone.color(theme));
        self.spec.data.min_size = Size::new(size, size);
        self.spec.data.mouse_filter = MouseFilter::Ignore;
        self.spec.data.layout.grow = 0.0;
        self.spec.data.layout.shrink = 0.0;
        self.spec.foreground = Some(Box::new(
            move |ctx: &mut PaintContext, rect: Rect, _state: InteractState| {
                let side = rect.size.width.min(rect.size.height);
                let target = Rect::from_min_size(
                    Vec2::new(
                        rect.left() + (rect.size.width - side) * 0.5,
                        rect.top() + (rect.size.height - side) * 0.5,
                    ),
                    Size::splat(side),
                );
                if icon_textures_ready() {
                    if let Some(texture) = icon_index.and_then(|i| icon_texture_id(i, size)) {
                        ctx.draw_image(texture, target, None, Paint::solid(color));
                        return;
                    }
                }
                doc.draw(ctx, target, color);
            },
        ));
    }
}

// ---------------------------------------------------------------------------
// Icon button
// ---------------------------------------------------------------------------

pub struct IconButton {
    spec: Spec,
    theme: &'static dyn Theme,
    doc: SvgDocument,
    icon_index: Option<usize>,
    label: Option<String>,
    primary: bool,
    danger: bool,
    icon_size: f32,
    height: f32,
}

impl IconButton {
    /// Compact icon button with an optional text label.
    pub fn new(theme: &'static dyn Theme, svg: &str, label: Option<&str>) -> Self {
        Self {
            spec: Spec::leaf(),
            theme,
            doc: parse_icon(svg),
            icon_index: crate::icons::index_of(svg),
            label: label.map(|s| s.to_string()),
            primary: false,
            danger: false,
            icon_size: design::ICON_SM,
            height: design::CONTROL_SM,
        }
    }

    pub fn primary(mut self) -> Self {
        self.primary = true;
        self
    }

    pub fn danger(mut self) -> Self {
        self.danger = true;
        self
    }

    pub fn icon_size(mut self, size: f32) -> Self {
        self.icon_size = size;
        self
    }

    pub fn height(mut self, height: f32) -> Self {
        self.height = height;
        self
    }
}

impl Component for IconButton {
    fn spec(&mut self) -> &mut Spec {
        &mut self.spec
    }

    fn name(&self) -> &'static str {
        "IconButton"
    }

    fn container(&self) -> Container {
        Container::Flex(
            FlexStyle::row()
                .align(Align::Center)
                .justify(Justify::Center)
                .gap(design::SPACE_XS)
                .padding(Edges::new(
                    design::SPACE_SM,
                    design::SPACE_2XS,
                    design::SPACE_SM,
                    design::SPACE_2XS,
                )),
        )
    }

    fn prepare(&mut self) {
        let theme = self.theme;
        let primary = self.primary;
        let danger = self.danger;
        self.spec.data.min_size = Size::new(0.0, self.height);
        self.spec.data.mouse_filter = MouseFilter::Stop;
        self.spec.data.cursor = Cursor::Pointer;
        self.spec.focusable = true;

        self.spec.background = Some(Box::new(move |state: InteractState| {
            let palette = theme.palette();
            let bg = if primary {
                if state.pressed {
                    palette.accent.with_alpha(0.85)
                } else {
                    palette.accent
                }
            } else if danger {
                if state.hovered || state.pressed {
                    palette.error.with_alpha(0.16)
                } else {
                    IColor::TRANSPARENT
                }
            } else if state.pressed {
                palette.surface_hover
            } else if state.hovered {
                palette.surface_raised
            } else {
                IColor::TRANSPARENT
            };
            SurfaceStyle::new(bg).radius(design::RADIUS_MD)
        }));

        let palette = self.theme.palette();
        let (icon_color, text_color) = if primary {
            (palette.on_accent, palette.on_accent)
        } else if danger {
            (palette.error, palette.error)
        } else {
            (palette.foreground, palette.foreground)
        };
        self.spec.child(
            SvgIcon::from_doc(theme, self.doc.clone())
                .with_icon_index(self.icon_index)
                .size(self.icon_size)
                .color(icon_color),
        );
        if let Some(label) = &self.label {
            self.spec.child(
                Text::small(label.clone(), theme)
                    .color(text_color)
                    .max_lines(1),
            );
        }
    }
}

// ---------------------------------------------------------------------------
// Colour picker (HSV) + swatch
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Hsva {
    /// Hue 0..360.
    pub h: f32,
    /// Saturation 0..1.
    pub s: f32,
    /// Value 0..1.
    pub v: f32,
    /// Alpha 0..1.
    pub a: f32,
}

impl Hsva {
    pub fn from_color(c: IColor) -> Self {
        let (h, s, v) = rgb_to_hsv(c.r, c.g, c.b);
        Self { h, s, v, a: c.a }
    }

    pub fn to_color(self) -> IColor {
        let (r, g, b) = hsv_to_rgb(self.h, self.s, self.v);
        IColor::new(r, g, b, self.a)
    }
}

pub fn rgb_to_hsv(r: f32, g: f32, b: f32) -> (f32, f32, f32) {
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let d = max - min;
    let h = if d <= 1e-6 {
        0.0
    } else if (max - r).abs() <= 1e-6 {
        60.0 * (((g - b) / d).rem_euclid(6.0))
    } else if (max - g).abs() <= 1e-6 {
        60.0 * (((b - r) / d) + 2.0)
    } else {
        60.0 * (((r - g) / d) + 4.0)
    };
    let s = if max <= 1e-6 { 0.0 } else { d / max };
    (h.rem_euclid(360.0), s, max)
}

pub fn hsv_to_rgb(h: f32, s: f32, v: f32) -> (f32, f32, f32) {
    let h = h.rem_euclid(360.0);
    let c = v * s;
    let x = c * (1.0 - ((h / 60.0).rem_euclid(2.0) - 1.0).abs());
    let m = v - c;
    let (r, g, b) = match (h / 60.0) as i32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    (
        (r + m).clamp(0.0, 1.0),
        (g + m).clamp(0.0, 1.0),
        (b + m).clamp(0.0, 1.0),
    )
}

const PICKER_SV_HEIGHT: f32 = 84.0;
const PICKER_BAR_HEIGHT: f32 = 10.0;
const PICKER_MIN_HEIGHT: f32 = 138.0;

fn picker_regions(rect: Rect) -> (Rect, Rect, Rect) {
    let pad = design::SPACE_MD;
    let x = rect.left() + pad;
    let w = (rect.size.width - pad * 2.0).max(10.0);
    let sv = Rect::from_min_size(
        Vec2::new(x, rect.top() + pad),
        Size::new(w, PICKER_SV_HEIGHT),
    );
    let hue = Rect::from_min_size(
        Vec2::new(x, sv.bottom() + design::SPACE_MD),
        Size::new(w, PICKER_BAR_HEIGHT),
    );
    let alpha = Rect::from_min_size(
        Vec2::new(x, hue.bottom() + design::SPACE_MD),
        Size::new(w, PICKER_BAR_HEIGHT),
    );
    (sv, hue, alpha)
}

/// Inline HSV colour picker: saturation/value area, hue bar, alpha bar.
pub struct ColorPicker {
    spec: Spec,
    theme: &'static dyn Theme,
    get: Rc<dyn Fn() -> Hsva>,
    set: Rc<dyn Fn(Hsva)>,
}

impl ColorPicker {
    pub fn new(
        theme: &'static dyn Theme,
        get: impl Fn() -> Hsva + 'static,
        set: impl Fn(Hsva) + 'static,
    ) -> Self {
        Self {
            spec: Spec::leaf(),
            theme,
            get: Rc::new(get),
            set: Rc::new(set),
        }
    }
}

impl Component for ColorPicker {
    fn spec(&mut self) -> &mut Spec {
        &mut self.spec
    }

    fn name(&self) -> &'static str {
        "ColorPicker"
    }

    fn container(&self) -> Container {
        Container::Flex(FlexStyle::default().padding(Edges::ZERO))
    }

    fn prepare(&mut self) {
        let theme = self.theme;
        self.spec.data.min_size = Size::new(120.0, PICKER_MIN_HEIGHT);
        self.spec.data.layout.grow = 1.0;
        self.spec.data.mouse_filter = MouseFilter::Stop;
        self.spec.data.cursor = Cursor::Pointer;
        self.spec.background = Some(Box::new(move |_| {
            let palette = theme.palette();
            SurfaceStyle::new(palette.surface_raised)
                .border(palette.border)
                .radius(design::RADIUS_LG)
        }));

        let palette = theme.palette();
        let get = self.get.clone();
        self.spec.foreground = Some(Box::new(
            move |ctx: &mut PaintContext, rect: Rect, _state: InteractState| {
                let hsva = (get)();
                let (check_a, check_b) = design::checker_colors(theme);
                let (sv, hue, alpha) = picker_regions(rect);

                // Saturation / value field.
                let cols = 20;
                let rows = 10;
                let cw = sv.size.width / cols as f32;
                let ch = sv.size.height / rows as f32;
                for ix in 0..cols {
                    let s = (ix as f32 + 0.5) / cols as f32;
                    for iy in 0..rows {
                        let v = 1.0 - (iy as f32 + 0.5) / rows as f32;
                        let (r, g, b) = hsv_to_rgb(hsva.h, s, v);
                        let cell = Rect::from_min_size(
                            Vec2::new(sv.left() + ix as f32 * cw, sv.top() + iy as f32 * ch),
                            Size::new(cw + 0.5, ch + 0.5),
                        );
                        ctx.fill_rect(cell, IColor::new(r, g, b, 1.0));
                    }
                }
                ctx.stroke_rounded_rect(sv, design::RADIUS_SM, 1.0, palette.border);

                // Hue bar.
                let hue_cols = 24;
                let hw = hue.size.width / hue_cols as f32;
                for i in 0..hue_cols {
                    let (r, g, b) =
                        hsv_to_rgb((i as f32 + 0.5) / hue_cols as f32 * 360.0, 1.0, 1.0);
                    let cell = Rect::from_min_size(
                        Vec2::new(hue.left() + i as f32 * hw, hue.top()),
                        Size::new(hw + 0.5, hue.size.height),
                    );
                    ctx.fill_rect(cell, IColor::new(r, g, b, 1.0));
                }
                ctx.stroke_rect(hue, 1.0, palette.border);
                let hue_x = hue.left() + (hsva.h / 360.0).clamp(0.0, 1.0) * hue.size.width;
                ctx.fill_rect(
                    Rect::from_min_size(
                        Vec2::new(hue_x - 1.0, hue.top() - 1.0),
                        Size::new(2.0, hue.size.height + 2.0),
                    ),
                    IColor::WHITE,
                );

                // Alpha bar over a checkerboard.
                let checks = 14;
                let cw2 = alpha.size.width / checks as f32;
                for i in 0..checks {
                    let c = if i % 2 == 0 { check_a } else { check_b };
                    ctx.fill_rect(
                        Rect::from_min_size(
                            Vec2::new(alpha.left() + i as f32 * cw2, alpha.top()),
                            Size::new(cw2 + 0.5, alpha.size.height),
                        ),
                        c,
                    );
                }
                let (r, g, b) = hsv_to_rgb(hsva.h, hsva.s, hsva.v);
                for i in 0..20 {
                    let a = (i as f32 + 0.5) / 20.0;
                    let cell = Rect::from_min_size(
                        Vec2::new(
                            alpha.left() + i as f32 * alpha.size.width / 20.0,
                            alpha.top(),
                        ),
                        Size::new(alpha.size.width / 20.0 + 0.5, alpha.size.height),
                    );
                    ctx.fill_rect(cell, IColor::new(r, g, b, a));
                }
                ctx.stroke_rect(alpha, 1.0, palette.border);
                let ax = alpha.left() + hsva.a.clamp(0.0, 1.0) * alpha.size.width;
                ctx.fill_rect(
                    Rect::from_min_size(
                        Vec2::new(ax - 1.0, alpha.top() - 1.0),
                        Size::new(2.0, alpha.size.height + 2.0),
                    ),
                    IColor::WHITE,
                );

                // SV knob.
                let kx = sv.left() + hsva.s.clamp(0.0, 1.0) * sv.size.width;
                let ky = sv.top() + (1.0 - hsva.v.clamp(0.0, 1.0)) * sv.size.height;
                ctx.stroke_circle(Vec2::new(kx, ky), 5.0, 2.0, IColor::BLACK);
                ctx.stroke_circle(Vec2::new(kx, ky), 4.2, 2.0, IColor::WHITE);
                ctx.fill_circle(Vec2::new(kx, ky), 2.0, hsva.to_color());
            },
        ));

        let get = self.get.clone();
        let set = self.set.clone();
        let region = Rc::new(std::cell::Cell::new(0u8));
        let region_down = region.clone();
        let region_move = region.clone();
        let region_up = region.clone();
        self.spec.on_pointer = Some(Box::new(move |_tree, _id, phase, rect, point| {
            let (sv, hue, alpha) = picker_regions(rect);
            let detect = |p: Vec2| -> u8 {
                if p.x >= sv.left()
                    && p.x <= sv.right()
                    && p.y >= sv.top() - 2.0
                    && p.y <= sv.bottom() + 2.0
                {
                    1
                } else if p.x >= hue.left()
                    && p.x <= hue.right()
                    && p.y >= hue.top() - 4.0
                    && p.y <= hue.bottom() + 4.0
                {
                    2
                } else if p.x >= alpha.left()
                    && p.x <= alpha.right()
                    && p.y >= alpha.top() - 4.0
                    && p.y <= alpha.bottom() + 4.0
                {
                    3
                } else {
                    0
                }
            };
            match phase {
                PointerPhase::Down => {
                    let r = detect(point);
                    region_down.set(r);
                    if r != 0 {
                        apply_picker_point(&get, &set, r, point, sv, hue, alpha);
                    }
                }
                PointerPhase::Move => {
                    let r = region_move.get();
                    if r != 0 {
                        apply_picker_point(&get, &set, r, point, sv, hue, alpha);
                    }
                }
                PointerPhase::Up | PointerPhase::DoubleClick => {
                    region_up.set(0);
                }
            }
        }));
    }
}

fn apply_picker_point(
    get: &Rc<dyn Fn() -> Hsva>,
    set: &Rc<dyn Fn(Hsva)>,
    region: u8,
    point: Vec2,
    sv: Rect,
    hue: Rect,
    alpha: Rect,
) {
    let mut c = (get)();
    match region {
        1 => {
            c.s = ((point.x - sv.left()) / sv.size.width.max(1.0)).clamp(0.0, 1.0);
            c.v = (1.0 - (point.y - sv.top()) / sv.size.height.max(1.0)).clamp(0.0, 1.0);
        }
        2 => {
            c.h = ((point.x - hue.left()) / hue.size.width.max(1.0)).clamp(0.0, 1.0) * 360.0;
        }
        3 => {
            c.a = ((point.x - alpha.left()) / alpha.size.width.max(1.0)).clamp(0.0, 1.0);
        }
        _ => {}
    }
    (set)(c);
}

/// A clickable colour chip showing the live colour (reads through `get`).
pub struct ColorSwatch {
    spec: Spec,
    theme: &'static dyn Theme,
    get: Rc<dyn Fn() -> IColor>,
    active: bool,
}

impl ColorSwatch {
    pub fn new(
        theme: &'static dyn Theme,
        get: impl Fn() -> IColor + 'static,
        active: bool,
    ) -> Self {
        Self {
            spec: Spec::leaf(),
            theme,
            get: Rc::new(get),
            active,
        }
    }
}

impl Component for ColorSwatch {
    fn spec(&mut self) -> &mut Spec {
        &mut self.spec
    }

    fn name(&self) -> &'static str {
        "ColorSwatch"
    }

    fn container(&self) -> Container {
        Container::Flex(FlexStyle::default().padding(Edges::ZERO))
    }

    fn prepare(&mut self) {
        let theme = self.theme;
        let active = self.active;
        self.spec.data.min_size = Size::new(28.0, design::CONTROL_XS);
        self.spec.data.layout.grow = 0.0;
        self.spec.data.layout.shrink = 0.0;
        self.spec.data.mouse_filter = MouseFilter::Stop;
        self.spec.data.cursor = Cursor::Pointer;
        let get = self.get.clone();
        self.spec.foreground = Some(Box::new(
            move |ctx: &mut PaintContext, rect: Rect, state: InteractState| {
                let palette = theme.palette();
                let (check_a, check_b) = design::checker_colors(theme);
                let r = rect;
                // checkerboard behind translucent colors
                let checks = 4;
                let cw = r.size.width / checks as f32;
                for i in 0..checks {
                    for j in 0..3 {
                        let c = if (i + j) % 2 == 0 { check_a } else { check_b };
                        let h = r.size.height / 3.0;
                        ctx.fill_rect(
                            Rect::from_min_size(
                                Vec2::new(r.left() + i as f32 * cw, r.top() + j as f32 * h),
                                Size::new(cw + 0.5, h + 0.5),
                            ),
                            c,
                        );
                    }
                }
                let color = (get)();
                ctx.fill_rounded_rect(r, design::RADIUS_MD, color);
                let border = if active || state.hovered || state.pressed {
                    palette.accent
                } else {
                    palette.border
                };
                ctx.stroke_rounded_rect(
                    r,
                    design::RADIUS_MD,
                    if active { 2.0 } else { 1.0 },
                    border,
                );
            },
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use igui_components::{Column, Panel};
    use igui_core::{InputEvent, PointerButton, ViewportSize};
    use igui_scene::SceneChild;
    use igui_theme::Mode;
    use std::cell::Cell;

    #[test]
    fn dragging_updates_the_shared_value() {
        let theme = design::theme(Mode::Dark);
        let value = Rc::new(Cell::new(0.0f32));
        let v_get = value.clone();
        let v_set = value.clone();
        let slider = Slider::new(
            theme,
            "Test",
            0.0,
            1.0,
            0.01,
            2,
            move || v_get.get(),
            move |x| v_set.set(x),
        );
        let root = Panel::new()
            .border(None)
            .child(Column::new().padding(Edges::ZERO).child(slider));
        let mut tree = root.into_tree();
        let viewport = ViewportSize::new(Size::new(240.0, 80.0));
        igui_ui::layout(&mut tree, viewport);
        tree.update();
        let root_id = tree.children(tree.root()).unwrap()[0];
        let column = tree.children(root_id).unwrap()[0];
        let slider_id = tree.children(column).unwrap()[0];
        let rect = tree.data::<igui_ui::Control>(slider_id).unwrap().data.rect;
        assert!(
            rect.size.width > 100.0,
            "slider stretches across the column: {rect:?}"
        );
        let event = InputEvent::PointerDown {
            position: Vec2::new(rect.left() + rect.size.width * 0.75, rect.center().y),
            button: PointerButton::Left,
        };
        let _ = igui_ui::route_input(&mut tree, &event);
        assert!((value.get() - 0.75).abs() < 0.03, "got {}", value.get());
        let up = InputEvent::PointerUp {
            position: Vec2::new(rect.left() + rect.size.width * 0.25, rect.center().y),
            button: PointerButton::Left,
        };
        let _ = igui_ui::route_input(&mut tree, &up);
        assert!((value.get() - 0.75).abs() < 0.03);
    }

    #[test]
    fn color_conversions_round_trip() {
        for c in [
            IColor::new(1.0, 0.0, 0.0, 1.0),
            IColor::new(0.2, 0.7, 0.4, 0.5),
            IColor::new(0.05, 0.05, 0.05, 1.0),
            IColor::new(1.0, 0.9, 0.3, 0.8),
        ] {
            let back = Hsva::from_color(c).to_color();
            assert!((back.r - c.r).abs() < 0.01, "{c:?} -> {back:?}");
            assert!((back.g - c.g).abs() < 0.01, "{c:?} -> {back:?}");
            assert!((back.b - c.b).abs() < 0.01, "{c:?} -> {back:?}");
            assert!((back.a - c.a).abs() < 0.001);
        }
    }

    #[test]
    fn color_picker_pointer_updates_hsva() {
        use igui_core::InputEvent;
        use igui_core::PointerButton;
        let theme = design::theme(Mode::Dark);
        let value = Rc::new(Cell::new(Hsva {
            h: 0.0,
            s: 0.0,
            v: 1.0,
            a: 1.0,
        }));
        let v_get = value.clone();
        let v_set = value.clone();
        let picker = ColorPicker::new(theme, move || v_get.get(), move |h| v_set.set(h));
        let root = Panel::new()
            .border(None)
            .child(Column::new().padding(Edges::ZERO).child(picker));
        let mut tree = root.into_tree();
        let viewport = ViewportSize::new(Size::new(300.0, 200.0));
        igui_ui::layout(&mut tree, viewport);
        tree.update();
        let root_id = tree.children(tree.root()).unwrap()[0];
        let column = tree.children(root_id).unwrap()[0];
        let picker_id = tree.children(column).unwrap()[0];
        let rect = tree.data::<igui_ui::Control>(picker_id).unwrap().data.rect;
        let (sv, hue, alpha) = super::picker_regions(rect);
        // SV: right-top => full saturation, full value.
        let p = Vec2::new(sv.right() - 1.0, sv.top() + 1.0);
        let _ = igui_ui::route_input(
            &mut tree,
            &InputEvent::PointerDown {
                position: p,
                button: PointerButton::Left,
            },
        );
        let _ = igui_ui::route_input(
            &mut tree,
            &InputEvent::PointerUp {
                position: p,
                button: PointerButton::Left,
            },
        );
        let h = value.get();
        assert!(h.s > 0.9 && h.v > 0.9, "sv drag: {:?}", h);
        // Hue bar midpoint => ~180 degrees.
        let p = Vec2::new(hue.left() + hue.size.width * 0.5, hue.center().y);
        let _ = igui_ui::route_input(
            &mut tree,
            &InputEvent::PointerDown {
                position: p,
                button: PointerButton::Left,
            },
        );
        let _ = igui_ui::route_input(
            &mut tree,
            &InputEvent::PointerUp {
                position: p,
                button: PointerButton::Left,
            },
        );
        assert!(
            (value.get().h - 180.0).abs() < 10.0,
            "hue: {:?}",
            value.get()
        );
        // Alpha bar at quarter => 0.25.
        let p = Vec2::new(alpha.left() + alpha.size.width * 0.25, alpha.center().y);
        let _ = igui_ui::route_input(
            &mut tree,
            &InputEvent::PointerDown {
                position: p,
                button: PointerButton::Left,
            },
        );
        assert!(
            (value.get().a - 0.25).abs() < 0.06,
            "alpha: {:?}",
            value.get()
        );
    }

    #[test]
    fn every_icon_parses_and_draws() {
        for (name, svg) in crate::icons::ALL {
            let doc = SvgDocument::parse(svg).unwrap_or_else(|e| panic!("icon {name}: {e}"));
            let mut ctx = PaintContext::new();
            doc.draw(
                &mut ctx,
                Rect::from_min_size(Vec2::ZERO, Size::splat(16.0)),
                IColor::WHITE,
            );
            assert!(!ctx.into_draw_list().is_empty(), "icon {name} drew nothing");
        }
    }

    #[test]
    fn icon_texture_ids_are_unique_and_unknown_sizes_fall_back() {
        let mut seen = std::collections::HashSet::new();
        for (index, _) in crate::icons::ALL.iter().enumerate() {
            for size in ICON_SIZES {
                let id = icon_texture_id(index, size).expect("known icon size has a texture");
                assert!(seen.insert(id.raw()), "duplicate icon texture id {id:?}");
            }
            assert!(icon_texture_id(index, 17.5).is_none());
        }
    }

    #[test]
    fn icon_button_clicks() {
        let theme = design::theme(Mode::Dark);
        let clicks = Rc::new(Cell::new(0u32));
        let c = clicks.clone();
        let button = IconButton::new(theme, crate::icons::PLUS, Some("Add"))
            .on_click(move |_, _| c.set(c.get() + 1));
        let root = Panel::new()
            .border(None)
            .child(Column::new().padding(Edges::ZERO).child(button));
        let mut tree = root.into_tree();
        let viewport = ViewportSize::new(Size::new(240.0, 60.0));
        igui_ui::layout(&mut tree, viewport);
        tree.update();
        let root_id = tree.children(tree.root()).unwrap()[0];
        let column = tree.children(root_id).unwrap()[0];
        let button_id = tree.children(column).unwrap()[0];
        let rect = tree.data::<igui_ui::Control>(button_id).unwrap().data.rect;
        assert!(rect.size.height >= 24.0);
        let center = rect.center();
        let _ = igui_ui::route_input(
            &mut tree,
            &InputEvent::PointerDown {
                position: center,
                button: PointerButton::Left,
            },
        );
        let _ = igui_ui::route_input(
            &mut tree,
            &InputEvent::PointerUp {
                position: center,
                button: PointerButton::Left,
            },
        );
        assert_eq!(clicks.get(), 1);
    }
}
