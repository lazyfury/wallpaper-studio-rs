//! The igui editor application: preview, inspector, layer list and toolbar.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
#[cfg(target_os = "linux")]
use std::sync::mpsc::{self, Receiver};
use std::time::Instant;

use igui_app::{App, AppConfig, AppLogic, EventContext, FrameContext, InitContext};
use igui_backend_wgpu::FontConfig;
use igui_components::{
    Button, Card, Checkbox, Column, Component, Divider, Flex, Grid, Menu, MenuItem, NodeRef,
    Overlays, Panel, Row, ScrollView, ScrollViewState, Text, TextArea, TextInput,
};
use igui_core::{
    Color as IColor, Cursor, Edges, EventResult, InputEvent, Key, Modifiers, PointerButton, Rect,
    Size, Vec2,
};
use igui_render::{Paint, PaintContext, TextAlign, TextureId};
use igui_scene::{SceneChild, SceneTree};
use igui_theme::{ControlSize, Mode, Theme, Tone};
use igui_ui::{Align, Clipboard, Control, Justify, MouseFilter, SizeBasis, TextMeasurer, Track};
use igui_winit::{
    ClipboardPlugin, GpuConfig, ImePlugin, KeyboardPlugin, PointerPlugin, SharedBackend,
    SharedWindowState, TextMeasurePlugin, TitlebarMode, WgpuPlugin, WindowConfig, WinitPlugin,
};
use wp_core::shaders::{
    background_def, background_shaders, global_def, global_shaders, layer_def, layer_shaders,
    normalize_background_shader, normalize_global_shader, normalize_layer_shader, ParamKind,
    NO_SHADER,
};
use wp_core::{Color as WColor, Effect, Layer, Project, Vec2 as WVec2};
use wp_render::{geometry_for_layer, hit_test, Compositor};

use crate::design;
use crate::icons;
use crate::widgets::{
    icon_texture_id, set_icon_textures_ready, ColorPicker, ColorSwatch, Hsva, IconButton, Slider,
    SvgIcon, ICON_SIZES,
};

const PREVIEW_TEX: TextureId = TextureId::new(1);
/// Gallery thumbnails use TextureIds 100..100+library_len.
const GALLERY_TEX_BASE: u32 = 100;
/// 16:9 export-mode thumbnails (960x540 covers a ~406pt card at 2x DPR).
const GALLERY_W: u32 = 960;
const GALLERY_H: u32 = 540;
/// Bump when thumbnail rendering changes so cached PNGs are regenerated.
const GALLERY_CACHE_VERSION: u32 = 1;
const INSPECTOR_W: f32 = design::SIDEBAR_WIDTH;
/// Low-resolution pass used while editing heavy shaders (nebula) and during
/// playback so switching/first paint feels instant.
const FAST_MAX_DIM: u32 = 900;
/// Full-resolution preview pass (physical pixels of the preview area, capped).
const FULL_MAX_DIM: u32 = 2200;
/// Idle delay before refining the fast preview to full DPI resolution.
const REFINE_DELAY_MS: u64 = 110;

#[derive(Clone, Debug)]
enum Request {
    Preset(&'static str),
    Random,
    New,
    Open,
    Home,
    Save,
    Export(bool), // true = PNG, false = JPG
    SetWallpaper,
    AddImage(bool), // true = logo
    PickTexture(usize),
}

/// A file chooser action, run on a worker thread on Linux so the portal
/// dialog does not block the winit event loop.
#[derive(Clone, Debug)]
enum FileAction {
    Open,
    Save { default_name: String },
    Export { png: bool },
    AddImage { logo: bool },
    PickTexture { idx: usize },
}

#[derive(Clone, Copy, Debug)]
enum LayerAction {
    BringForward,
    SendBackward,
    BringToFront,
    SendToBack,
    Duplicate,
    Delete,
}

#[derive(Clone, Debug)]
enum DragMode {
    Move {
        last: [f32; 2],
    },
    Scale {
        anchor_px: [f32; 2],
        start_dist: f32,
        start_scale: [f32; 2],
    },
    Rotate {
        anchor_px: [f32; 2],
        start_angle: f32,
        start_rot: f32,
    },
}

#[derive(Clone, Debug)]
struct DragState {
    layer: usize,
    mode: DragMode,
}

#[derive(Clone)]
struct GuideState {
    preset: String,
    custom_w: i64,
    custom_h: i64,
    fit_canvas: bool,
    align_to_guide: bool,
}

impl Default for GuideState {
    fn default() -> Self {
        Self {
            preset: "display".into(),
            custom_w: 2560,
            custom_h: 1600,
            fit_canvas: true,
            align_to_guide: false,
        }
    }
}

/// Device Guide presets (preview-only reference frame, never changes the canvas).
const GUIDE_PRESETS: &[(&str, &str, i64, i64)] = &[
    ("16:9", "16:9 (1920×1080)", 1920, 1080),
    ("16:10", "16:10 (1920×1200)", 1920, 1200),
    ("21:9", "21:9 (2560×1080)", 2560, 1080),
    ("4:3", "4:3 (2048×1536)", 2048, 1536),
    ("2K", "2K QHD (2560×1440)", 2560, 1440),
    ("4K", "4K UHD (3840×2160)", 3840, 2160),
    ("5K", "5K (5120×2880)", 5120, 2880),
    ("air13", "MacBook Air 13\" (2560×1664)", 2560, 1664),
    ("mbp14", "MacBook Pro 14\" (3024×1964)", 3024, 1964),
    ("mbp16", "MacBook Pro 16\" (3456×2234)", 3456, 2234),
    ("ipad", "iPad Pro 12.9\" (2732×2048)", 2732, 2048),
    ("iphone", "iPhone 15 Pro (2556×1179)", 2556, 1179),
    ("custom", "Custom", 0, 0),
];

const HISTORY_LIMIT: usize = 100;
const MERGE_TIMEOUT_MS: u64 = 1500;
const TEXT_MERGE_TIMEOUT_MS: u64 = 800;

/// Snapshot-based undo/redo for `Project` edits. Edits are detected by diffing
/// the project against `last` once per frame (`sync_history`), so every mutation
/// path (inspector controls, sliders, preview drags, text fields, layer actions,
/// requests) is undoable without per-site bookkeeping. Consecutive changes made
/// during one pointer gesture or while typing are coalesced into a single step.
struct History {
    undo: Vec<Project>,
    redo: Vec<Project>,
    last: Project,
    merge_key: Option<&'static str>,
    merge_until: Instant,
}

impl History {
    fn new(project: &Project) -> Self {
        Self {
            undo: Vec::new(),
            redo: Vec::new(),
            last: project.clone(),
            merge_key: None,
            merge_until: Instant::now(),
        }
    }
}

struct Shared {
    project: Project,
    selected: usize,
    ui_dirty: bool,
    render_dirty: bool,
    status: String,
    playing: bool,
    preview_time: f32,
    play_accum: f32,
    pending: Option<Request>,
    drag: Option<DragState>,
    picker: Option<PickerState>,
    picker_changed: bool,
    guide: GuideState,
    context_menu: Option<(usize, Vec2)>,
    menu_action: Option<(LayerAction, usize)>,
    history: History,
    pointer_down: bool,
    end_gesture: bool,
    text_merge_until: Option<Instant>,
    /// UI theme mode (Light / Dark); switched from the header toggle.
    mode: Mode,
}

impl Shared {
    fn new(project: Project) -> Self {
        let history = History::new(&project);
        Self {
            project,
            selected: 0,
            ui_dirty: true,
            render_dirty: true,
            status: "Ready — drag layers in the preview, edit in the inspector.".into(),
            playing: false,
            preview_time: 0.0,
            play_accum: 0.0,
            pending: None,
            drag: None,
            picker: None,
            picker_changed: false,
            guide: GuideState::default(),
            context_menu: None,
            menu_action: None,
            history,
            pointer_down: false,
            end_gesture: false,
            text_merge_until: None,
            mode: Mode::Dark,
        }
    }

    /// Records any project change since the last call as an undo step,
    /// coalescing continuous edits (pointer gestures / typing).
    fn sync_history(&mut self, text_changed: bool) {
        let now = Instant::now();
        if self.project != self.history.last {
            let key: Option<&'static str> = if self.pointer_down {
                Some("pointer")
            } else if text_changed
                || self
                    .text_merge_until
                    .map(|until| now <= until)
                    .unwrap_or(false)
            {
                Some("text")
            } else if self.end_gesture
                && self.history.merge_key == Some("pointer")
                && now <= self.history.merge_until
            {
                Some("pointer")
            } else {
                None
            };
            let can_merge =
                key.is_some() && key == self.history.merge_key && now <= self.history.merge_until;
            if !can_merge {
                self.history.undo.push(self.history.last.clone());
                if self.history.undo.len() > HISTORY_LIMIT {
                    self.history.undo.remove(0);
                }
                self.history.redo.clear();
            }
            self.history.last = self.project.clone();
            self.history.merge_key = key;
            self.history.merge_until = now
                + std::time::Duration::from_millis(if key == Some("text") {
                    TEXT_MERGE_TIMEOUT_MS
                } else {
                    MERGE_TIMEOUT_MS
                });
            if key == Some("text") {
                self.text_merge_until =
                    Some(now + std::time::Duration::from_millis(TEXT_MERGE_TIMEOUT_MS));
            }
        } else if self.pointer_down && self.history.merge_key == Some("pointer") {
            self.history.merge_until = now + std::time::Duration::from_millis(MERGE_TIMEOUT_MS);
        }
        if self.end_gesture {
            self.end_gesture = false;
            self.history.merge_key = None;
            self.history.merge_until = now;
        }
    }

    /// Marks the current project as the history baseline without creating an
    /// undo step (used for non-user changes such as refreshing device info or
    /// writing the paused playback time back into the project).
    fn suppress_history(&mut self) {
        self.history.last = self.project.clone();
    }

    fn after_history_step(&mut self) {
        let len = self.project.layers.len();
        if len == 0 {
            self.selected = 0;
        } else {
            self.selected = self.selected.min(len - 1);
        }
        self.picker = None;
        self.picker_changed = false;
        self.drag = None;
        self.context_menu = None;
        self.menu_action = None;
        self.ui_dirty = true;
        self.render_dirty = true;
    }

    fn undo(&mut self) -> bool {
        self.sync_history(false);
        let Some(prev) = self.history.undo.pop() else {
            return false;
        };
        let current = self.project.clone();
        self.history.redo.push(current);
        self.project = prev;
        self.history.last = self.project.clone();
        self.history.merge_key = None;
        self.history.merge_until = Instant::now();
        self.text_merge_until = None;
        self.after_history_step();
        self.status = "Undo".into();
        true
    }

    fn redo(&mut self) -> bool {
        self.sync_history(false);
        let Some(next) = self.history.redo.pop() else {
            return false;
        };
        let current = self.project.clone();
        self.history.undo.push(current);
        self.project = next;
        self.history.last = self.project.clone();
        self.history.merge_key = None;
        self.history.merge_until = Instant::now();
        self.text_merge_until = None;
        self.after_history_step();
        self.status = "Redo".into();
        true
    }
}

#[derive(Clone, Debug, PartialEq)]
enum ColorTarget {
    BgA(usize),
    BgB(usize),
    LayerColor(usize),
    LayerParamColor(usize, String),
    GlobalParam(String),
}

#[derive(Clone)]
struct PickerState {
    target: ColorTarget,
    hsva: Hsva,
}

#[derive(Clone, Debug)]
enum TextTarget {
    LayerText(usize),
    LayerFontPath(usize),
    LayerTexturePath(usize),
    LayerColor(usize),
    BgColorA(usize),
    BgColorB(usize),
    LayerParamColor(usize, String),
    GlobalParam(String),
    GuideW,
    GuideH,
}

struct TextBinding {
    editor: Rc<RefCell<igui_ui::TextEdit>>,
    last: String,
    target: TextTarget,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Page {
    Home,
    Editor,
}

struct BuiltUi {
    scroll: ScrollViewState,
    preview_slot: NodeRef,
    status_slot: NodeRef,
    bindings: Vec<TextBinding>,
}

pub struct StudioApp {
    theme: &'static dyn Theme,
    shared: Rc<RefCell<Shared>>,
    tree: SceneTree,
    built: Option<BuiltUi>,
    compositor: Option<Compositor>,
    preview_ready: bool,
    status_shown: String,
    dpr: f32,
    preview_tex_size: (u32, u32),
    refine_at: Option<Instant>,
    last_preview_area: Rect,
    overlays: Overlays,
    modifiers: Modifiers,
    preview_buffer: Vec<u8>,
    page: Page,
    editor_scroll: ScrollViewState,
    home_scroll: ScrollViewState,
    thumbnails_uploaded: bool,
    icons_dpr: f32,
    icons_backend: usize,
    #[cfg(target_os = "linux")]
    pending_dialog: Option<Receiver<(FileAction, Option<PathBuf>)>>,
}

impl StudioApp {
    /// App instance starting on the Home gallery page (used by tests).
    #[cfg(test)]
    pub fn new(project: Project) -> Self {
        Self::new_with_page(project, Page::Home)
    }

    fn new_with_page(project: Project, page: Page) -> Self {
        let theme = design::theme(Mode::Dark);
        Self {
            theme,
            shared: Rc::new(RefCell::new(Shared::new(project))),
            tree: SceneTree::new(),
            built: None,
            compositor: None,
            preview_ready: false,
            status_shown: String::new(),
            dpr: 2.0,
            preview_tex_size: (0, 0),
            refine_at: None,
            last_preview_area: Rect::ZERO,
            overlays: Overlays::new(theme),
            modifiers: Modifiers::NONE,
            preview_buffer: Vec::new(),
            page,
            editor_scroll: ScrollViewState::new(),
            home_scroll: ScrollViewState::new(),
            thumbnails_uploaded: false,
            icons_dpr: 0.0,
            icons_backend: 0,
            #[cfg(target_os = "linux")]
            pending_dialog: None,
        }
    }
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

fn canvas_dims(project: &Project) -> (f32, f32) {
    (
        project.canvas.width.max(1) as f32,
        project.canvas.height.max(1) as f32,
    )
}

fn preview_size_for(area: Option<Rect>, project: &Project, dpr: f32, max_dim: u32) -> (u32, u32) {
    let (cw, ch) = canvas_dims(project);
    // Ideal physical pixel size of the displayed preview image.
    let (target_w, target_h) = match area {
        Some(area) if area.size.width > 1.0 && area.size.height > 1.0 => {
            let img = preview_image_rect(area, cw, ch);
            (img.size.width * dpr, img.size.height * dpr)
        }
        _ => (max_dim as f32, max_dim as f32 * ch / cw),
    };
    let scale = (target_w / cw).min(target_h / ch);
    let mut pw = (cw * scale).round().max(1.0);
    let mut ph = (ch * scale).round().max(1.0);
    let cur_max = pw.max(ph);
    if cur_max > max_dim as f32 {
        let k = max_dim as f32 / cur_max;
        pw = (pw * k).round().max(1.0);
        ph = (ph * k).round().max(1.0);
    }
    (pw as u32, ph as u32)
}

fn heavy_background(project: &Project) -> bool {
    project
        .background_layer()
        .map(|b| background_def(normalize_background_shader(&b.shader_path)).heavy)
        .unwrap_or(false)
}

fn preview_image_rect(area: Rect, cw: f32, ch: f32) -> Rect {
    let pad = design::SPACE_XL;
    let avail_w = (area.size.width - pad * 2.0).max(1.0);
    let avail_h = (area.size.height - pad * 2.0).max(1.0);
    let scale = (avail_w / cw).min(avail_h / ch);
    let w = (cw * scale).max(1.0);
    let h = (ch * scale).max(1.0);
    let x = area.left() + (area.size.width - w) * 0.5;
    let y = area.top() + (area.size.height - h) * 0.5;
    Rect::from_min_size(Vec2::new(x, y), Size::new(w, h))
}

fn ic_from_wc(c: WColor) -> IColor {
    let a = c.to_rgba8();
    IColor::from_rgba8(a[0], a[1], a[2], a[3])
}

fn wc_from_ic(c: IColor) -> WColor {
    WColor::new(c.r, c.g, c.b, c.a)
}

fn current_color(project: &Project, target: &ColorTarget) -> WColor {
    match target {
        ColorTarget::BgA(i) => project
            .layers
            .get(*i)
            .map(|l| l.color_a)
            .unwrap_or(WColor::white()),
        ColorTarget::BgB(i) => project
            .layers
            .get(*i)
            .map(|l| l.color_b)
            .unwrap_or(WColor::white()),
        ColorTarget::LayerColor(i) => project
            .layers
            .get(*i)
            .map(|l| l.color)
            .unwrap_or(WColor::white()),
        ColorTarget::LayerParamColor(i, name) => project
            .layers
            .get(*i)
            .map(|l| l.color_param(name, WColor::white()))
            .unwrap_or(WColor::white()),
        ColorTarget::GlobalParam(name) => match project.global_shader_params.get(name) {
            Some(serde_json::Value::String(s)) => WColor::from_hex(s).unwrap_or(WColor::white()),
            _ => WColor::white(),
        },
    }
}

fn apply_color_target(project: &mut Project, target: &ColorTarget, color: WColor) -> bool {
    match target {
        ColorTarget::BgA(i) => match project.layers.get_mut(*i) {
            Some(l) if l.color_a != color => {
                l.color_a = color;
                true
            }
            _ => false,
        },
        ColorTarget::BgB(i) => match project.layers.get_mut(*i) {
            Some(l) if l.color_b != color => {
                l.color_b = color;
                true
            }
            _ => false,
        },
        ColorTarget::LayerColor(i) => match project.layers.get_mut(*i) {
            Some(l) if l.color != color => {
                l.color = color;
                true
            }
            _ => false,
        },
        ColorTarget::LayerParamColor(i, name) => match project.layers.get_mut(*i) {
            Some(l) => {
                let old = l.color_param(name, WColor::white());
                if old != color {
                    l.set_color_param(name, color);
                    true
                } else {
                    false
                }
            }
            None => false,
        },
        ColorTarget::GlobalParam(name) => {
            let hex = color.to_hex();
            let entry = project
                .global_shader_params
                .entry(name.clone())
                .or_insert_with(|| serde_json::Value::String(String::new()));
            if entry.as_str() != Some(hex.as_str()) {
                *entry = serde_json::Value::String(hex);
                true
            } else {
                false
            }
        }
    }
}

fn color_target_of_text(target: &TextTarget) -> Option<ColorTarget> {
    match target {
        TextTarget::LayerColor(i) => Some(ColorTarget::LayerColor(*i)),
        TextTarget::BgColorA(i) => Some(ColorTarget::BgA(*i)),
        TextTarget::BgColorB(i) => Some(ColorTarget::BgB(*i)),
        TextTarget::LayerParamColor(i, name) => {
            Some(ColorTarget::LayerParamColor(*i, name.clone()))
        }
        TextTarget::GlobalParam(name) => Some(ColorTarget::GlobalParam(name.clone())),
        _ => None,
    }
}

fn text_target_of_color(target: &ColorTarget) -> TextTarget {
    match target {
        ColorTarget::BgA(i) => TextTarget::BgColorA(*i),
        ColorTarget::BgB(i) => TextTarget::BgColorB(*i),
        ColorTarget::LayerColor(i) => TextTarget::LayerColor(*i),
        ColorTarget::LayerParamColor(i, name) => TextTarget::LayerParamColor(*i, name.clone()),
        ColorTarget::GlobalParam(name) => TextTarget::GlobalParam(name.clone()),
    }
}

fn apply_text_target(shared: &mut Shared, target: &TextTarget, text: &str) -> bool {
    if let Some(ct) = color_target_of_text(target) {
        let Some(color) = WColor::from_hex(text) else {
            return false;
        };
        let changed = apply_color_target(&mut shared.project, &ct, color);
        if let Some(picker) = shared.picker.as_mut() {
            if picker.target == ct {
                picker.hsva = Hsva::from_color(ic_from_wc(color));
            }
        }
        return changed;
    }
    match target {
        TextTarget::LayerText(idx) => {
            if let Some(layer) = shared.project.layers.get_mut(*idx) {
                if layer.text != text {
                    layer.text = text.to_string();
                    return true;
                }
            }
            false
        }
        TextTarget::LayerFontPath(idx) => {
            if let Some(layer) = shared.project.layers.get_mut(*idx) {
                if layer.font_path != text {
                    layer.font_path = text.to_string();
                    return true;
                }
            }
            false
        }
        TextTarget::LayerTexturePath(idx) => {
            if let Some(layer) = shared.project.layers.get_mut(*idx) {
                if layer.texture_path != text {
                    layer.texture_path = text.to_string();
                    return true;
                }
            }
            false
        }
        TextTarget::GuideW | TextTarget::GuideH => {
            let Ok(v) = text.trim().parse::<i64>() else {
                return false;
            };
            let v = v.clamp(16, 20000);
            let g = &mut shared.guide;
            let changed = match target {
                TextTarget::GuideW => g.custom_w != v,
                TextTarget::GuideH => g.custom_h != v,
                _ => false,
            };
            if matches!(target, TextTarget::GuideW) {
                g.custom_w = v;
            } else {
                g.custom_h = v;
            }
            let was_custom = g.preset == "custom";
            g.preset = "custom".into();
            changed || !was_custom
        }
        _ => false,
    }
}

fn guide_cycle_ids() -> Vec<&'static str> {
    let mut ids = vec!["off", "display"];
    for (id, _, _, _) in GUIDE_PRESETS {
        ids.push(*id);
    }
    ids
}

fn guide_device(guide: &GuideState) -> Option<(String, i64, i64)> {
    match guide.preset.as_str() {
        "off" => None,
        "display" => wp_platform::main_display_size()
            .map(|(w, h)| ("This Display".to_string(), w as i64, h as i64)),
        "custom" => Some((
            "Custom".to_string(),
            guide.custom_w.max(1),
            guide.custom_h.max(1),
        )),
        id => GUIDE_PRESETS
            .iter()
            .find(|(pid, _, _, _)| *pid == id)
            .map(|(_, label, w, h)| {
                let name = label.split(" (").next().unwrap_or(label).to_string();
                (name, *w, *h)
            }),
    }
}

fn guide_label_short(guide: &GuideState) -> String {
    match guide.preset.as_str() {
        "off" => "Off".into(),
        "display" => "This Display".into(),
        "custom" => "Custom".into(),
        id => GUIDE_PRESETS
            .iter()
            .find(|(pid, _, _, _)| *pid == id)
            .map(|(_, label, _, _)| label.split(" (").next().unwrap_or(label).to_string())
            .unwrap_or_else(|| "Off".into()),
    }
}

/// Visible region of the device on the canvas, in normalized canvas coords.
/// `fit_canvas` reproduces the wallpaper cover fit: the device aspect is
/// contained in the canvas and centered, so the canvas is never cropped by the
/// guide itself. Returns `(name, device_w, device_h, rect)`.
fn guide_rect_norm(project: &Project, guide: &GuideState) -> Option<(String, i64, i64, Rect)> {
    let (name, dw, dh) = guide_device(guide)?;
    let (cw, ch) = canvas_dims(project);
    let (w, h) = if guide.fit_canvas {
        let s = (cw / dw as f32).min(ch / dh as f32);
        (dw as f32 * s, dh as f32 * s)
    } else {
        (dw as f32, dh as f32)
    };
    let x = (cw - w) * 0.5;
    let y = (ch - h) * 0.5;
    Some((
        name,
        dw,
        dh,
        Rect::from_min_size(Vec2::new(x / cw, y / ch), Size::new(w / cw, h / ch)),
    ))
}

fn shift_guide(shared: &Rc<RefCell<Shared>>, dir: i32) {
    let mut s = shared.borrow_mut();
    let ids = guide_cycle_ids();
    let cur = ids.iter().position(|id| *id == s.guide.preset).unwrap_or(1) as i32;
    let n = ids.len() as i32;
    let next_id = ids[(((cur + dir) % n + n) % n) as usize];
    if next_id == "custom" {
        if let Some((_, w, h)) = guide_device(&s.guide) {
            s.guide.custom_w = w;
            s.guide.custom_h = h;
        }
    }
    s.guide.preset = next_id.to_string();
    s.ui_dirty = true;
}

fn dashed_line(paint: &mut PaintContext, a: Vec2, b: Vec2, color: IColor, width: f32) {
    let dx = b.x - a.x;
    let dy = b.y - a.y;
    let len = (dx * dx + dy * dy).sqrt();
    if len <= 0.1 {
        return;
    }
    let (ux, uy) = (dx / len, dy / len);
    let mut t = 0.0;
    while t < len {
        let t2 = (t + 6.0).min(len);
        paint.draw_line(
            Vec2::new(a.x + ux * t, a.y + uy * t),
            Vec2::new(a.x + ux * t2, a.y + uy * t2),
            width,
            color,
        );
        t += 10.0;
    }
}

fn field_row(
    theme: &'static dyn Theme,
    label: &str,
    value: &str,
    bindings: &mut Vec<TextBinding>,
    target: TextTarget,
) -> Row {
    let input = TextInput::new(theme)
        .value(value)
        .min_width(design::FIELD_INPUT_MIN_WIDTH)
        .size(ControlSize::Mini)
        .grow(1.0);
    let editor = input.shared();
    bindings.push(TextBinding {
        editor,
        last: value.to_string(),
        target,
    });
    Row::new()
        .gap(design::SPACE_SM)
        .align(Align::Center)
        .min_size(0.0, design::CONTROL_SM)
        .grow(1.0)
        .child(
            Text::small(label, theme)
                .tone(Tone::Muted)
                .min_size(design::FIELD_LABEL_WIDTH, 0.0),
        )
        .child(input)
}

fn color_row(
    theme: &'static dyn Theme,
    shared: &Rc<RefCell<Shared>>,
    label: &str,
    target: ColorTarget,
    bindings: &mut Vec<TextBinding>,
) -> Column {
    let (current_hex, picker_open) = {
        let s = shared.borrow();
        let hex = current_color(&s.project, &target).to_hex();
        let open = s
            .picker
            .as_ref()
            .map(|p| p.target == target)
            .unwrap_or(false);
        (hex, open)
    };
    let input = TextInput::new(theme)
        .value(&current_hex)
        .min_width(design::FIELD_INPUT_MIN_WIDTH)
        .size(ControlSize::Mini)
        .grow(1.0);
    let editor = input.shared();
    bindings.push(TextBinding {
        editor,
        last: current_hex.clone(),
        target: text_target_of_color(&target),
    });

    // Clicking the swatch opens/closes the inline picker for this target.
    let sh_click = shared.clone();
    let target_click = target.clone();
    let sh_get = shared.clone();
    let target_get = target.clone();
    let swatch = ColorSwatch::new(
        theme,
        move || {
            let color = current_color(&sh_get.borrow().project, &target_get);
            ic_from_wc(color)
        },
        picker_open,
    )
    .on_click(move |_, _| {
        let mut s = sh_click.borrow_mut();
        if s.picker
            .as_ref()
            .map(|p| p.target == target_click)
            .unwrap_or(false)
        {
            s.picker = None;
        } else {
            let color = current_color(&s.project, &target_click);
            s.picker = Some(PickerState {
                target: target_click.clone(),
                hsva: Hsva::from_color(ic_from_wc(color)),
            });
        }
        s.ui_dirty = true;
    });

    let row = Row::new()
        .gap(design::SPACE_SM)
        .align(Align::Center)
        .min_size(0.0, design::CONTROL_SM)
        .grow(1.0)
        .child(
            Text::small(label, theme)
                .tone(Tone::Muted)
                .min_size(design::FIELD_LABEL_WIDTH, 0.0),
        )
        .child(input)
        .child(swatch);

    let mut col = Column::new().gap(design::SPACE_XS).grow(1.0).child(row);
    if picker_open {
        let sh_get = shared.clone();
        let target_set = target.clone();
        let sh_set = shared.clone();
        let picker = ColorPicker::new(
            theme,
            move || {
                sh_get
                    .borrow()
                    .picker
                    .as_ref()
                    .map(|p| p.hsva)
                    .unwrap_or_default()
            },
            move |hsva| {
                let mut s = sh_set.borrow_mut();
                if let Some(p) = s.picker.as_mut() {
                    p.hsva = hsva;
                }
                let color = wc_from_ic(hsva.to_color());
                apply_color_target(&mut s.project, &target_set, color);
                s.picker_changed = true;
                s.render_dirty = true;
            },
        );
        col = col.child(picker);
    }
    col
}

fn multi_line_row(
    theme: &'static dyn Theme,
    label: &str,
    value: &str,
    rows: usize,
    bindings: &mut Vec<TextBinding>,
    target: TextTarget,
) -> Column {
    let area = TextArea::new(theme)
        .value(value)
        .rows(rows)
        .min_width(design::TEXTAREA_MIN_WIDTH)
        .size(ControlSize::Mini)
        .grow(1.0);
    let editor = area.shared();
    bindings.push(TextBinding {
        editor,
        last: value.to_string(),
        target,
    });
    Column::new()
        .gap(design::SPACE_XS)
        .grow(1.0)
        .child(Text::small(label, theme).tone(Tone::Muted))
        .child(area)
}

fn cycle_row(
    theme: &'static dyn Theme,
    label: &str,
    value: &str,
    on_prev: impl FnMut(&mut SceneTree, igui_core::NodeId) + 'static,
    on_next: impl FnMut(&mut SceneTree, igui_core::NodeId) + 'static,
) -> Row {
    Row::new()
        .gap(design::SPACE_XS)
        .align(Align::Center)
        .min_size(0.0, design::CONTROL_SM)
        .grow(1.0)
        .child(
            Text::small(label, theme)
                .tone(Tone::Muted)
                .min_size(design::FIELD_LABEL_WIDTH, 0.0),
        )
        .child(
            IconButton::new(theme, icons::CHEVRON_LEFT, None)
                .icon_size(design::ICON_SM)
                .height(design::CONTROL_XS)
                .on_click(on_prev),
        )
        .child(
            Text::small(value, theme)
                .min_size(design::CYCLE_VALUE_WIDTH, 0.0)
                .max_lines(1),
        )
        .child(
            IconButton::new(theme, icons::CHEVRON_RIGHT, None)
                .icon_size(design::ICON_SM)
                .height(design::CONTROL_XS)
                .on_click(on_next),
        )
}

#[allow(clippy::too_many_arguments)]
fn slider_row(
    theme: &'static dyn Theme,
    label: &str,
    min: f32,
    max: f32,
    step: f32,
    decimals: usize,
    get: impl Fn() -> f32 + 'static,
    set: impl Fn(f32) + 'static,
) -> Slider {
    Slider::new(theme, label, min, max, step, decimals, get, set)
}

fn section_header(theme: &'static dyn Theme, icon: &str, text: &str) -> Row {
    Row::new()
        .gap(design::SPACE_XS)
        .align(Align::Center)
        .padding(Edges::new(0.0, design::SPACE_XS, 0.0, design::SPACE_2XS))
        .child(
            SvgIcon::new(theme, icon)
                .size(design::ICON_XS)
                .color(theme.palette().accent),
        )
        .child(
            Text::caption(text, theme)
                .bold()
                .color(theme.palette().foreground),
        )
}

fn group_divider(theme: &'static dyn Theme) -> Divider {
    Divider::horizontal(theme)
}

/// Persistent location for the desktop wallpaper render (replacing the old
/// temp-dir file, which the wallpaper agent may refuse to keep).
fn wallpaper_output_path() -> std::path::PathBuf {
    let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".into());
    let dir = std::path::PathBuf::from(home)
        .join("Pictures")
        .join("Wallpaper Studio");
    if std::fs::create_dir_all(&dir).is_err() {
        return std::env::temp_dir().join("wallpaper-studio-desktop.png");
    }
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    dir.join(format!("wallpaper-studio-{ts}.png"))
}

/// Keeps only the newest few wallpaper renders in the output folder.
fn cleanup_old_wallpapers(current: &std::path::Path) {
    let Some(dir) = current.parent() else { return };
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut files: Vec<std::path::PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .map(|n| n.starts_with("wallpaper-studio-") && n.ends_with(".png"))
                .unwrap_or(false)
        })
        .collect();
    files.sort();
    if files.len() > 3 {
        for old in &files[..files.len() - 3] {
            if old != current {
                let _ = std::fs::remove_file(old);
            }
        }
    }
}

fn effect_get(project: &Project, kind: &str, key: &str, default_if_missing: f32) -> f32 {
    match project.effects.iter().find(|e| e.kind == kind) {
        Some(e) if e.enabled() => e.f32_param(key, default_if_missing),
        _ => {
            if key == "amount" {
                0.0
            } else {
                default_if_missing
            }
        }
    }
}

fn effect_set(project: &mut Project, kind: &str, key: &str, value: f32) {
    if let Some(existing) = project.effects.iter_mut().find(|e| e.kind == kind) {
        existing.set_enabled(true);
        existing.set_f32(key, value);
        return;
    }
    let mut effect = Effect {
        kind: kind.to_string(),
        params: Default::default(),
    };
    effect.set_enabled(true);
    effect.set_f32(key, value);
    match kind {
        "noise" => {
            if key != "amount" {
                effect.set_f32("amount", 0.5);
            }
            if key != "scale" {
                effect.set_f32("scale", 8.0);
            }
        }
        "grain" => {
            if key != "amount" {
                effect.set_f32("amount", 0.3);
            }
            if key != "scale" {
                effect.set_f32("scale", 4.0);
            }
        }
        "vignette" => {
            if key != "amount" {
                effect.set_f32("amount", 0.5);
            }
            if key != "softness" {
                effect.set_f32("softness", 0.5);
            }
        }
        _ => {}
    }
    project.effects.push(effect);
}

/// Default filename for "Save": includes the background shader type so saved
/// presets are easy to tell apart and reuse as Random baselines.
fn default_save_filename(project: &Project) -> String {
    let shader = project
        .background_layer()
        .map(|b| normalize_background_shader(&b.shader_path))
        .unwrap_or("gradient");
    format!("wallpaper-{shader}.json")
}

fn file_name(path: &str) -> String {
    let p = path.trim();
    if p.is_empty() {
        return "(none)".into();
    }
    p.rsplit(['/', '\\']).next().unwrap_or(p).to_string()
}

fn grid3x3(
    theme: &'static dyn Theme,
    shared: &Rc<RefCell<Shared>>,
    selected: usize,
    anchor_mode: bool,
) -> Column {
    let labels = [["↖", "↑", "↗"], ["←", "•", "→"], ["↙", "↓", "↘"]];
    let mut col = Column::new().gap(design::SPACE_2XS).grow(1.0);
    for (row_i, row_labels) in labels.iter().enumerate() {
        let mut row = Row::new().gap(design::SPACE_2XS);
        for (col_i, label) in row_labels.iter().enumerate() {
            let sh = shared.clone();
            let cx = col_i as f32 * 0.5;
            let cy = row_i as f32 * 0.5;
            row = row.child(
                Button::ghost(*label, theme)
                    .mini()
                    .min_size(32.0, design::CONTROL_XS)
                    .on_click(move |_, _| {
                        let mut s = sh.borrow_mut();
                        let guide_rect = if !anchor_mode && s.guide.align_to_guide {
                            guide_rect_norm(&s.project, &s.guide).map(|(_, _, _, r)| r)
                        } else {
                            None
                        };
                        let (px, py) = match guide_rect {
                            Some(r) => (
                                r.origin.x + cx * r.size.width,
                                r.origin.y + cy * r.size.height,
                            ),
                            None => (cx, cy),
                        };
                        if let Some(l) = s.project.layers.get_mut(selected) {
                            if anchor_mode {
                                l.anchor = WVec2::new(cx, cy);
                            } else {
                                l.position = WVec2::new(px, py);
                                l.fit_mode = "custom".into();
                            }
                        }
                        s.ui_dirty = true;
                        s.render_dirty = true;
                    }),
            );
        }
        col = col.child(row);
    }
    col
}

// ---------------------------------------------------------------------------
// UI construction
// ---------------------------------------------------------------------------

/// Cache directory for gallery thumbnails exported as PNG.
fn gallery_cache_dir() -> Option<std::path::PathBuf> {
    let home = std::env::var_os("HOME")?;
    Some(
        std::path::PathBuf::from(home)
            .join("Library")
            .join("Caches")
            .join("Wallpaper Studio")
            .join("gallery"),
    )
}

/// Cache filename for a library preset's exported thumbnail. Includes a hash of
/// the preset source + render settings so edits/releases regenerate it.
fn gallery_thumb_filename(id: &str, source: &str) -> String {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    GALLERY_CACHE_VERSION.hash(&mut h);
    GALLERY_W.hash(&mut h);
    GALLERY_H.hash(&mut h);
    source.hash(&mut h);
    format!("{id}-{:016x}.png", h.finish())
}

/// Header/home theme toggle: Sun in dark mode (switch to light), Moon in light.
fn theme_toggle_button(theme: &'static dyn Theme, shared: &Rc<RefCell<Shared>>) -> IconButton {
    let icon = if theme.mode().is_dark() {
        icons::SUN
    } else {
        icons::MOON
    };
    let sh = shared.clone();
    IconButton::new(theme, icon, None).on_click(move |_, _| {
        let mut s = sh.borrow_mut();
        s.mode = design::toggle_mode(s.mode);
        s.ui_dirty = true;
    })
}

/// Intersects a control's own rect with the inherited paint clip so custom
/// foreground drawing (e.g. gallery thumbnails) never escapes a scroll
/// container's viewport.
fn clipped_rect(current: Option<Rect>, rect: Rect) -> Option<Rect> {
    match current {
        Some(clip) => clip.intersection(rect),
        None => Some(rect),
    }
}

/// Crops the 16:9 gallery thumbnail to cover `rect_w` × `rect_h` (texture
/// pixel source rect for `draw_image`).
fn gallery_cover_source(rect_w: f32, rect_h: f32) -> Option<Rect> {
    if rect_w <= 1.0 || rect_h <= 1.0 {
        return None;
    }
    let target_aspect = rect_w / rect_h;
    let tex_w = GALLERY_W as f32;
    let tex_h = GALLERY_H as f32;
    let tex_aspect = tex_w / tex_h;
    if target_aspect > tex_aspect {
        let h = tex_w / target_aspect;
        Some(Rect::from_min_size(
            Vec2::new(0.0, (tex_h - h) * 0.5),
            Size::new(tex_w, h),
        ))
    } else {
        let w = tex_h * target_aspect;
        Some(Rect::from_min_size(
            Vec2::new((tex_w - w) * 0.5, 0.0),
            Size::new(w, tex_h),
        ))
    }
}

/// Home page: preset gallery built from the bundled shader library
/// (`presets/library/*.json`). Clicking a card opens that preset in the editor.
fn build_home_ui(
    theme: &'static dyn Theme,
    shared: &Rc<RefCell<Shared>>,
    scroll_state: ScrollViewState,
) -> (SceneTree, BuiltUi) {
    // ---- top bar ----
    let mut buttons: Vec<IconButton> = Vec::new();
    let sh = shared.clone();
    buttons.push(
        IconButton::new(theme, icons::PLUS, Some("New")).on_click(move |_, _| {
            sh.borrow_mut().pending = Some(Request::New);
        }),
    );
    let sh = shared.clone();
    buttons.push(
        IconButton::new(theme, icons::SHUFFLE, Some("Random")).on_click(move |_, _| {
            sh.borrow_mut().pending = Some(Request::Random);
        }),
    );
    let sh = shared.clone();
    buttons.push(
        IconButton::new(theme, icons::FOLDER, Some("Open")).on_click(move |_, _| {
            sh.borrow_mut().pending = Some(Request::Open);
        }),
    );
    buttons.push(theme_toggle_button(theme, shared));
    let top = Row::new()
        .justify(Justify::SpaceBetween)
        .align(Align::Center)
        .gap(design::SPACE_XS)
        .padding(Edges::new(
            design::HEADER_PADDING_X,
            design::SPACE_SM,
            design::HEADER_PADDING_X,
            design::SPACE_SM,
        ))
        .background(theme.palette().surface_raised)
        .child(
            Row::new()
                .gap(design::SPACE_SM)
                .align(Align::Center)
                .child(
                    SvgIcon::new(theme, icons::LOGO)
                        .size(design::ICON_MD)
                        .color(theme.palette().accent),
                )
                .child(Text::heading("Wallpaper Studio", theme))
                .child(Text::caption("Shader Library", theme).tone(Tone::Muted)),
        )
        .child(
            Row::new()
                .gap(design::SPACE_XS)
                .align(Align::Center)
                .children(buttons),
        );

    // ---- gallery grid ----
    let presets = wp_core::presets::library_presets();
    let mut grid = Grid::new(vec![Track::Fr(1.0); design::GALLERY_COLUMNS])
        .gap(design::GALLERY_GAP)
        .padding(Edges::all(design::GALLERY_PADDING));
    for (idx, preset) in presets.iter().enumerate() {
        let tex = TextureId::new(GALLERY_TEX_BASE + idx as u32);
        let project = wp_core::presets::load_named(preset.id).ok();
        let shader_label = project
            .as_ref()
            .and_then(|p| p.background_layer())
            .map(|b| {
                background_def(normalize_background_shader(&b.shader_path))
                    .label
                    .to_string()
            })
            .unwrap_or_else(|| "Preset".into());
        let layer_count = project.as_ref().map(|p| p.layers.len()).unwrap_or(0);
        let meta = format!(
            "{shader_label} · {layer_count} layer{}",
            if layer_count == 1 { "" } else { "s" }
        );
        let id = preset.id;
        let sh = shared.clone();
        let card = Card::new(theme)
            .padding(Edges::all(design::SPACE_MD))
            .gap(design::SPACE_SM)
            .radius(design::RADIUS_LG)
            .cursor(Cursor::Pointer)
            .on_click(move |_, _| {
                sh.borrow_mut().pending = Some(Request::Preset(id));
            })
            .child(
                Panel::new()
                    .color(design::preview_backdrop(theme))
                    .border(None)
                    .mouse_filter(MouseFilter::Ignore)
                    .min_size(0.0, design::GALLERY_THUMB_HEIGHT)
                    .foreground(move |paint, rect, _state| {
                        let Some(clip) = clipped_rect(paint.current_clip(), rect) else {
                            return;
                        };
                        if let Some(src) = gallery_cover_source(rect.size.width, rect.size.height) {
                            paint.save();
                            paint.clip_rect(clip);
                            paint.draw_image(tex, rect, Some(src), Paint::solid(IColor::WHITE));
                            paint.restore();
                        }
                    }),
            )
            .child(Text::small(preset.label, theme).max_lines(1).ellipsis(true))
            .child(Text::caption(meta, theme).tone(Tone::Muted).max_lines(1));
        grid = grid.child(card);
    }

    let scroll = ScrollView::with_state(theme, scroll_state)
        .child(grid)
        .grow(1.0);
    let scroll_handle = scroll.state();

    let hint = Text::caption(
        "Pick a preset to open it in the editor — or start from New / Random.",
        theme,
    )
    .tone(Tone::Muted);
    let inner = Column::new()
        .gap(0.0)
        .padding(Edges::ZERO)
        .mouse_filter(MouseFilter::Ignore)
        .child(top)
        .child(
            Row::new()
                .padding(Edges::new(
                    design::GALLERY_PADDING,
                    design::SPACE_MD,
                    design::GALLERY_PADDING,
                    0.0,
                ))
                .child(hint),
        )
        .child(scroll);
    let root = Panel::new()
        .color(theme.palette().background)
        .border(None)
        .mouse_filter(MouseFilter::Ignore)
        .child(inner);
    let tree = root.into_tree();
    (
        tree,
        BuiltUi {
            scroll: scroll_handle,
            preview_slot: NodeRef::new(),
            status_slot: NodeRef::new(),
            bindings: Vec::new(),
        },
    )
}

fn build_ui(
    theme: &'static dyn Theme,
    shared: &Rc<RefCell<Shared>>,
    scroll_state: ScrollViewState,
) -> (SceneTree, BuiltUi) {
    let mut bindings: Vec<TextBinding> = Vec::new();
    let preview_slot = NodeRef::new();
    let status_slot = NodeRef::new();
    let (project, selected, status_text) = {
        let s = shared.borrow();
        let sel = s.selected.min(s.project.layers.len().saturating_sub(1));
        (s.project.clone(), sel, s.status.clone())
    };

    // ---- header ----
    let mut header_buttons: Vec<IconButton> = Vec::new();
    let sh = shared.clone();
    header_buttons.push(
        IconButton::new(theme, icons::HOME, None).on_click(move |_, _| {
            sh.borrow_mut().pending = Some(Request::Home);
        }),
    );
    let sh = shared.clone();
    header_buttons.push(
        IconButton::new(theme, icons::PLUS, Some("New")).on_click(move |_, _| {
            sh.borrow_mut().pending = Some(Request::New);
        }),
    );
    let sh = shared.clone();
    header_buttons.push(
        IconButton::new(theme, icons::SHUFFLE, Some("Random")).on_click(move |_, _| {
            sh.borrow_mut().pending = Some(Request::Random);
        }),
    );
    for (label, icon, preset) in [
        ("Dark", icons::MOON, "minimal_dark"),
        ("Light", icons::SUN, "minimal_light"),
    ] {
        let sh = shared.clone();
        header_buttons.push(
            IconButton::new(theme, icon, Some(label)).on_click(move |_, _| {
                sh.borrow_mut().pending = Some(Request::Preset(preset));
            }),
        );
    }
    let sh = shared.clone();
    header_buttons.push(
        IconButton::new(theme, icons::FOLDER, Some("Open")).on_click(move |_, _| {
            sh.borrow_mut().pending = Some(Request::Open);
        }),
    );
    let sh = shared.clone();
    header_buttons.push(
        IconButton::new(theme, icons::SAVE, Some("Save")).on_click(move |_, _| {
            sh.borrow_mut().pending = Some(Request::Save);
        }),
    );
    let sh = shared.clone();
    header_buttons.push(
        IconButton::new(theme, icons::DOWNLOAD, Some("PNG"))
            .primary()
            .on_click(move |_, _| {
                sh.borrow_mut().pending = Some(Request::Export(true));
            }),
    );
    let sh = shared.clone();
    header_buttons.push(
        IconButton::new(theme, icons::FILE_IMAGE, Some("JPG")).on_click(move |_, _| {
            sh.borrow_mut().pending = Some(Request::Export(false));
        }),
    );
    let sh = shared.clone();
    header_buttons.push(
        IconButton::new(theme, icons::MONITOR, Some("Wallpaper")).on_click(move |_, _| {
            sh.borrow_mut().pending = Some(Request::SetWallpaper);
        }),
    );
    let playing = shared.borrow().playing;
    let sh = shared.clone();
    header_buttons.push(
        IconButton::new(
            theme,
            if playing { icons::PAUSE } else { icons::PLAY },
            Some(if playing { "Pause" } else { "Play" }),
        )
        .on_click(move |_, _| {
            let mut s = sh.borrow_mut();
            if s.playing {
                s.playing = false;
                let t = s.preview_time.rem_euclid(10.0);
                if let Some(bg) = s.project.background_layer_mut() {
                    bg.set_f32_param("time", t);
                }
                s.suppress_history();
            } else {
                let t = s
                    .project
                    .background_layer()
                    .map(|b| {
                        let def = background_def(normalize_background_shader(&b.shader_path));
                        wp_core::shaders::layer_param_f32(b, def, "time")
                    })
                    .unwrap_or(0.0);
                s.preview_time = t;
                s.playing = true;
            }
            s.ui_dirty = true;
            s.render_dirty = true;
        }),
    );

    let sh = shared.clone();
    header_buttons.push(
        IconButton::new(theme, icons::UNDO, None).on_click(move |_, _| {
            let mut s = sh.borrow_mut();
            if !s.undo() {
                s.status = "Nothing to undo".into();
            }
        }),
    );
    let sh = shared.clone();
    header_buttons.push(
        IconButton::new(theme, icons::REDO, None).on_click(move |_, _| {
            let mut s = sh.borrow_mut();
            if !s.redo() {
                s.status = "Nothing to redo".into();
            }
        }),
    );
    header_buttons.push(theme_toggle_button(theme, shared));

    let header = Row::new()
        .justify(Justify::SpaceBetween)
        .align(Align::Center)
        .gap(design::SPACE_XS)
        .padding(Edges::new(
            design::HEADER_PADDING_X,
            design::HEADER_PADDING_Y,
            design::HEADER_PADDING_X,
            design::HEADER_PADDING_Y,
        ))
        .background(theme.palette().surface_raised)
        .child(
            Row::new()
                .gap(design::SPACE_SM)
                .align(Align::Center)
                .child(
                    SvgIcon::new(theme, icons::LOGO)
                        .size(design::ICON_MD)
                        .color(theme.palette().accent),
                )
                .child(Text::subheading("Wallpaper Studio", theme)),
        )
        .child(
            Row::new()
                .gap(design::SPACE_XS)
                .align(Align::Center)
                .children(header_buttons),
        );

    // ---- preview panel ----
    let preview_panel = Panel::new()
        .color(design::preview_backdrop(theme))
        .border(None)
        .grow(1.0)
        .clip(true)
        .mouse_filter(MouseFilter::Ignore)
        .ref_(&preview_slot);

    // ---- inspector ----
    let inspector_content = build_inspector(theme, shared, selected, &project, &mut bindings);
    let scroll = ScrollView::with_state(theme, scroll_state)
        .child(inspector_content)
        .grow(1.0);
    let scroll_handle = scroll.state();
    let inspector = Flex::column()
        .gap(0.0)
        .padding(Edges::ZERO)
        .basis(SizeBasis::Px(INSPECTOR_W))
        .shrink(0.0)
        .grow(0.0)
        .background(theme.palette().surface)
        .child(scroll);

    let main = Flex::row()
        .gap(0.0)
        .padding(Edges::ZERO)
        .grow(1.0)
        .mouse_filter(MouseFilter::Ignore)
        .child(preview_panel)
        .child(inspector);

    // ---- status bar ----
    let canvas_label = format!("{} × {}", project.canvas.width, project.canvas.height);
    let status_bar = Row::new()
        .justify(Justify::SpaceBetween)
        .align(Align::Center)
        .gap(design::SPACE_MD)
        .padding(Edges::new(
            design::STATUS_PADDING_X,
            design::STATUS_PADDING_Y,
            design::STATUS_PADDING_X,
            design::STATUS_PADDING_Y,
        ))
        .background(theme.palette().surface_raised)
        .child(
            Text::caption(status_text, theme)
                .tone(Tone::Muted)
                .max_lines(1)
                .ref_(&status_slot),
        )
        .child(
            Text::caption(format!("Canvas {canvas_label}"), theme)
                .tone(Tone::Subtle)
                .max_lines(1),
        );

    let inner = Column::new()
        .gap(0.0)
        .padding(Edges::ZERO)
        .mouse_filter(MouseFilter::Ignore)
        .child(header)
        .child(main)
        .child(status_bar);
    // The UI root's own container is ignored by `igui_ui::layout`; wrap the
    // flex column in a plain panel so the column is arranged as its child.
    let root = Panel::new()
        .color(theme.palette().background)
        .border(None)
        .mouse_filter(MouseFilter::Ignore)
        .child(inner);

    let tree = root.into_tree();
    (
        tree,
        BuiltUi {
            scroll: scroll_handle,
            preview_slot,
            status_slot,
            bindings,
        },
    )
}

fn build_inspector(
    theme: &'static dyn Theme,
    shared: &Rc<RefCell<Shared>>,
    selected: usize,
    project: &Project,
    bindings: &mut Vec<TextBinding>,
) -> Column {
    let mut col = Column::new()
        .gap(design::SPACE_XS)
        .padding(Edges::all(design::SPACE_MD))
        .grow(1.0);

    // ---- Canvas ----
    col = col.child(section_header(theme, icons::MONITOR, "CANVAS"));
    {
        let cur = format!("{} × {}", project.canvas.width, project.canvas.height);
        let sh_prev = shared.clone();
        let sh_next = shared.clone();
        let (w0, h0) = (project.canvas.width, project.canvas.height);
        col = col.child(cycle_row(
            theme,
            "Resolution",
            &cur,
            move |_, _| shift_canvas(&sh_prev, w0, h0, -1),
            move |_, _| shift_canvas(&sh_next, w0, h0, 1),
        ));
        let sh = shared.clone();
        col = col.child(
            Row::new().gap(design::SPACE_SM).child(
                Button::ghost("Canvas → Display (HD)", theme)
                    .mini()
                    .on_click(move |_, _| {
                        if let Some((w, h)) = wp_platform::main_display_size() {
                            let mut s = sh.borrow_mut();
                            s.project.canvas.width = w as i64;
                            s.project.canvas.height = h as i64;
                            s.ui_dirty = true;
                            s.render_dirty = true;
                            s.status = format!("Canvas set to display size {w} × {h}");
                        }
                    }),
            ),
        );
    }

    // ---- Device Guide (preview reference frame; keeps the canvas as-is) ----
    col = col.child(group_divider(theme));
    col = col.child(section_header(theme, icons::FRAME, "DEVICE GUIDE"));
    {
        let guide = shared.borrow().guide.clone();
        let label = guide_label_short(&guide);
        let sh_prev = shared.clone();
        let sh_next = shared.clone();
        col = col.child(cycle_row(
            theme,
            "Device",
            &label,
            move |_, _| shift_guide(&sh_prev, -1),
            move |_, _| shift_guide(&sh_next, 1),
        ));
        let (dw, dh) = match guide_device(&guide) {
            Some((_, w, h)) => (w, h),
            None => (guide.custom_w, guide.custom_h),
        };
        col = col.child(field_row(
            theme,
            "Size W",
            &dw.to_string(),
            bindings,
            TextTarget::GuideW,
        ));
        col = col.child(field_row(
            theme,
            "Size H",
            &dh.to_string(),
            bindings,
            TextTarget::GuideH,
        ));
        let sh_fit = shared.clone();
        let sh_align = shared.clone();
        col = col.child(
            Flex::row()
                .gap(design::SPACE_MD)
                .padding(Edges::ZERO)
                .align(Align::Center)
                .wrap(true)
                .child(
                    Checkbox::new("Fit canvas", theme)
                        .checked(guide.fit_canvas)
                        .on_change(move |v| {
                            let mut s = sh_fit.borrow_mut();
                            s.guide.fit_canvas = v;
                            s.ui_dirty = true;
                        }),
                )
                .child(
                    Checkbox::new("Align to guide", theme)
                        .checked(guide.align_to_guide)
                        .on_change(move |v| {
                            let mut s = sh_align.borrow_mut();
                            s.guide.align_to_guide = v;
                            s.ui_dirty = true;
                        }),
                ),
        );
        if let Some((_, _, _, r)) = guide_rect_norm(project, &guide) {
            let (cw, ch) = canvas_dims(project);
            let vw = (r.size.width * cw).round() as i64;
            let vh = (r.size.height * ch).round() as i64;
            col = col.child(
                Text::caption(
                    format!("Visible on device: {vw} × {vh} px (canvas kept)"),
                    theme,
                )
                .tone(Tone::Muted),
            );
        }
    }

    // ---- Layers ----
    col = col.child(group_divider(theme));
    col = col.child(section_header(theme, icons::LAYERS, "LAYERS"));
    {
        let mut add_buttons: Vec<IconButton> = Vec::new();
        let sh = shared.clone();
        add_buttons.push(IconButton::new(theme, icons::LAYERS, Some("BG")).on_click(
            move |_, _| {
                let mut s = sh.borrow_mut();
                if s.project.background_index().is_none() {
                    s.project.layers.insert(0, Layer::background());
                }
                s.selected = 0;
                s.picker = None;
                s.ui_dirty = true;
                s.render_dirty = true;
            },
        ));
        let sh = shared.clone();
        add_buttons.push(IconButton::new(theme, icons::TYPE, Some("Text")).on_click(
            move |_, _| {
                let mut s = sh.borrow_mut();
                s.project.add_layer(Layer::text_layer("Text"));
                s.selected = s.project.layers.len() - 1;
                s.picker = None;
                s.ui_dirty = true;
                s.render_dirty = true;
            },
        ));
        let sh = shared.clone();
        add_buttons.push(IconButton::new(theme, icons::LOGO, Some("Logo")).on_click(
            move |_, _| {
                sh.borrow_mut().pending = Some(Request::AddImage(true));
            },
        ));
        let sh = shared.clone();
        add_buttons.push(
            IconButton::new(theme, icons::IMAGE, Some("Image")).on_click(move |_, _| {
                sh.borrow_mut().pending = Some(Request::AddImage(false));
            }),
        );
        col = col.child(
            Flex::row()
                .gap(design::SPACE_2XS)
                .padding(Edges::ZERO)
                .wrap(true)
                .children(add_buttons),
        );
    }

    let mut list_col = Column::new().gap(design::SPACE_2XS).grow(1.0);
    for (i, layer) in project.layers.iter().enumerate() {
        let label = match layer.kind.as_str() {
            "background" => {
                let id = normalize_background_shader(&layer.shader_path);
                format!("BG · {}", background_def(id).label)
            }
            "text" => {
                let t = layer.text.lines().next().unwrap_or("").trim();
                let short: String = t.chars().take(18).collect();
                format!(
                    "Text · {}",
                    if short.is_empty() { "(empty)" } else { &short }
                )
            }
            "logo" => format!("Logo · {}", file_name(&layer.texture_path)),
            _ => format!("Image · {}", file_name(&layer.texture_path)),
        };
        let type_icon = match layer.kind.as_str() {
            "background" => icons::LAYERS,
            "text" => icons::TYPE,
            "logo" => icons::LOGO,
            _ => icons::IMAGE,
        };
        let sh_click = shared.clone();
        let sh_bg = shared.clone();
        let row = Flex::row()
            .gap(design::SPACE_XS)
            .align(Align::Center)
            .padding(Edges::new(
                design::SPACE_SM,
                design::SPACE_XS,
                design::SPACE_SM,
                design::SPACE_XS,
            ))
            .min_size(0.0, design::CONTROL_XS)
            .grow(1.0)
            .on_click(move |_, _| {
                let mut s = sh_click.borrow_mut();
                if s.selected != i {
                    s.selected = i;
                    s.picker = None;
                    s.ui_dirty = true;
                }
            })
            .dynamic_background(move |_| {
                if sh_bg.borrow().selected == i {
                    igui_ui::SurfaceStyle::new(theme.palette().selection).radius(design::RADIUS_MD)
                } else {
                    igui_ui::SurfaceStyle::new(IColor::TRANSPARENT)
                }
            })
            .on_secondary_click({
                let sh_sec = shared.clone();
                move |_, _, pos| {
                    let mut s = sh_sec.borrow_mut();
                    if s.selected != i {
                        s.selected = i;
                        s.ui_dirty = true;
                    }
                    s.context_menu = Some((i, pos));
                }
            })
            .child(
                SvgIcon::new(theme, type_icon)
                    .size(design::ICON_XS)
                    .tone(Tone::Muted),
            )
            .child(Text::small(label, theme).max_lines(1).ellipsis(true));
        list_col = list_col.child(row);
    }
    col = col.child(list_col);

    let Some(layer) = project.layers.get(selected).cloned() else {
        return col;
    };
    let is_bg = layer.is_background();
    let kind = layer.kind.clone();

    let (layer_icon, layer_title) = if is_bg {
        (icons::SPARKLES, "BACKGROUND".to_string())
    } else {
        let icon = match kind.as_str() {
            "text" => icons::TYPE,
            "logo" => icons::LOGO,
            _ => icons::IMAGE,
        };
        (icon, format!("LAYER · {}", kind.to_uppercase()))
    };
    col = col.child(group_divider(theme));
    col = col.child(section_header(theme, layer_icon, &layer_title));

    if is_bg {
        let bg_id = normalize_background_shader(&layer.shader_path);
        let def = background_def(bg_id);
        let sh_prev = shared.clone();
        let sh_next = shared.clone();
        col = col.child(cycle_row(
            theme,
            "Shader",
            def.label,
            move |_, _| shift_bg_shader(&sh_prev, -1),
            move |_, _| shift_bg_shader(&sh_next, 1),
        ));

        let bg_types = ["solid", "linear_gradient", "radial_gradient"];
        let cur_idx = bg_types
            .iter()
            .position(|t| *t == layer.bg_type)
            .unwrap_or(1);
        let sh_prev = shared.clone();
        let sh_next = shared.clone();
        col = col.child(cycle_row(
            theme,
            "Type",
            bg_types[cur_idx],
            move |_, _| shift_bg_type(&sh_prev, -1),
            move |_, _| shift_bg_type(&sh_next, 1),
        ));
        col = col.child(color_row(
            theme,
            shared,
            "Color A",
            ColorTarget::BgA(selected),
            bindings,
        ));
        col = col.child(color_row(
            theme,
            shared,
            "Color B",
            ColorTarget::BgB(selected),
            bindings,
        ));
        {
            let sh_get = shared.clone();
            let sh_set = shared.clone();
            col = col.child(slider_row(
                theme,
                "Angle (deg)",
                0.0,
                360.0,
                1.0,
                0,
                move || {
                    sh_get
                        .borrow()
                        .project
                        .layers
                        .get(selected)
                        .map(|l| l.angle.to_degrees())
                        .unwrap_or(0.0)
                },
                move |v| {
                    let mut s = sh_set.borrow_mut();
                    if let Some(l) = s.project.layers.get_mut(selected) {
                        l.angle = v.to_radians();
                    }
                    s.render_dirty = true;
                },
            ));
        }
        for p in def.params {
            let pname = p.name.to_string();
            match p.kind {
                ParamKind::Float => {
                    let sh_get = shared.clone();
                    let sh_set = shared.clone();
                    let get_name = pname.clone();
                    let set_name = pname.clone();
                    col = col.child(slider_row(
                        theme,
                        p.label,
                        p.min,
                        p.max,
                        p.step,
                        if p.step < 0.1 { 2 } else { 1 },
                        move || {
                            sh_get
                                .borrow()
                                .project
                                .layers
                                .get(selected)
                                .map(|l| wp_core::shaders::layer_param_f32(l, def, &get_name))
                                .unwrap_or(p.default)
                        },
                        move |v| {
                            let mut s = sh_set.borrow_mut();
                            if let Some(l) = s.project.layers.get_mut(selected) {
                                l.set_f32_param(&set_name, v);
                            }
                            s.render_dirty = true;
                        },
                    ));
                }
                ParamKind::Color => {
                    col = col.child(color_row(
                        theme,
                        shared,
                        p.label,
                        ColorTarget::LayerParamColor(selected, pname),
                        bindings,
                    ));
                }
            }
        }
        let sh_get = shared.clone();
        let sh_set = shared.clone();
        col = col.child(slider_row(
            theme,
            "Opacity",
            0.0,
            1.0,
            0.01,
            2,
            move || {
                sh_get
                    .borrow()
                    .project
                    .layers
                    .get(selected)
                    .map(|l| l.opacity)
                    .unwrap_or(1.0)
            },
            move |v| {
                let mut s = sh_set.borrow_mut();
                if let Some(l) = s.project.layers.get_mut(selected) {
                    l.opacity = v;
                }
                s.render_dirty = true;
            },
        ));
    } else {
        let is_text = kind == "text";
        let is_image = kind == "image" || kind == "logo";
        if is_text {
            col = col.child(multi_line_row(
                theme,
                "Text",
                &layer.text,
                2,
                bindings,
                TextTarget::LayerText(selected),
            ));
            let sh_get = shared.clone();
            let sh_set = shared.clone();
            col = col.child(slider_row(
                theme,
                "Font Size",
                8.0,
                600.0,
                1.0,
                0,
                move || {
                    sh_get
                        .borrow()
                        .project
                        .layers
                        .get(selected)
                        .map(|l| l.font_size as f32)
                        .unwrap_or(64.0)
                },
                move |v| {
                    let mut s = sh_set.borrow_mut();
                    if let Some(l) = s.project.layers.get_mut(selected) {
                        l.font_size = v.round() as i64;
                    }
                    s.render_dirty = true;
                },
            ));
            col = col.child(color_row(
                theme,
                shared,
                "Color",
                ColorTarget::LayerColor(selected),
                bindings,
            ));
            let aligns = ["left", "center", "right"];
            let cur = aligns.iter().position(|a| *a == layer.h_align).unwrap_or(0);
            let sh_prev = shared.clone();
            let sh_next = shared.clone();
            col = col.child(cycle_row(
                theme,
                "H Align",
                aligns[cur],
                move |_, _| shift_halign(&sh_prev, -1),
                move |_, _| shift_halign(&sh_next, 1),
            ));
            col = col.child(field_row(
                theme,
                "Font Path",
                &layer.font_path,
                bindings,
                TextTarget::LayerFontPath(selected),
            ));
            let sh = shared.clone();
            col = col.child(
                Row::new().gap(design::SPACE_SM).align(Align::Center).child(
                    Checkbox::new("Baseline mode", theme)
                        .checked(layer.baseline)
                        .on_change(move |v| {
                            let mut s = sh.borrow_mut();
                            if let Some(l) = s.project.layers.get_mut(selected) {
                                l.baseline = v;
                            }
                            s.render_dirty = true;
                        }),
                ),
            );
        }
        if is_image {
            col = col.child(field_row(
                theme,
                "Texture",
                &layer.texture_path,
                bindings,
                TextTarget::LayerTexturePath(selected),
            ));
            let sh = shared.clone();
            col = col.child(
                Row::new().gap(design::SPACE_SM).child(
                    Button::ghost("Choose File…", theme)
                        .mini()
                        .on_click(move |_, _| {
                            sh.borrow_mut().pending = Some(Request::PickTexture(selected));
                        }),
                ),
            );
        }

        let fit_modes = ["custom", "fit", "fill", "stretch", "center", "keep_aspect"];
        let cur = fit_modes
            .iter()
            .position(|f| *f == layer.fit_mode)
            .unwrap_or(0);
        let sh_prev = shared.clone();
        let sh_next = shared.clone();
        col = col.child(cycle_row(
            theme,
            "Fit Mode",
            fit_modes[cur],
            move |_, _| shift_fit_mode(&sh_prev, selected, -1),
            move |_, _| shift_fit_mode(&sh_next, selected, 1),
        ));

        for (label, key, min, max, step, decimals) in [
            ("Position X", "px", 0.0, 1.0, 0.005, 3),
            ("Position Y", "py", 0.0, 1.0, 0.005, 3),
            ("Scale X", "sx", 0.05, 4.0, 0.01, 2),
            ("Scale Y", "sy", 0.05, 4.0, 0.01, 2),
        ] {
            let sh_get = shared.clone();
            let sh_set = shared.clone();
            col = col.child(slider_row(
                theme,
                label,
                min,
                max,
                step,
                decimals,
                move || {
                    sh_get
                        .borrow()
                        .project
                        .layers
                        .get(selected)
                        .map(|l| match key {
                            "px" => l.position.x,
                            "py" => l.position.y,
                            "sx" => l.scale.x,
                            _ => l.scale.y,
                        })
                        .unwrap_or(0.0)
                },
                move |v| {
                    let mut s = sh_set.borrow_mut();
                    if let Some(l) = s.project.layers.get_mut(selected) {
                        match key {
                            "px" => l.position.x = v,
                            "py" => l.position.y = v,
                            "sx" => l.scale.x = v,
                            _ => l.scale.y = v,
                        }
                        l.fit_mode = "custom".into();
                    }
                    s.render_dirty = true;
                },
            ));
        }
        {
            let sh_get = shared.clone();
            let sh_set = shared.clone();
            col = col.child(slider_row(
                theme,
                "Rotation (deg)",
                -180.0,
                180.0,
                1.0,
                0,
                move || {
                    sh_get
                        .borrow()
                        .project
                        .layers
                        .get(selected)
                        .map(|l| l.rotation.to_degrees())
                        .unwrap_or(0.0)
                },
                move |v| {
                    let mut s = sh_set.borrow_mut();
                    if let Some(l) = s.project.layers.get_mut(selected) {
                        l.rotation = v.to_radians();
                        l.fit_mode = "custom".into();
                    }
                    s.render_dirty = true;
                },
            ));
        }
        {
            let sh_get = shared.clone();
            let sh_set = shared.clone();
            col = col.child(slider_row(
                theme,
                "Opacity",
                0.0,
                1.0,
                0.01,
                2,
                move || {
                    sh_get
                        .borrow()
                        .project
                        .layers
                        .get(selected)
                        .map(|l| l.opacity)
                        .unwrap_or(1.0)
                },
                move |v| {
                    let mut s = sh_set.borrow_mut();
                    if let Some(l) = s.project.layers.get_mut(selected) {
                        l.opacity = v;
                    }
                    s.render_dirty = true;
                },
            ));
        }
        col = col.child(Text::small("Anchor (pivot)", theme).tone(Tone::Muted));
        col = col.child(grid3x3(theme, shared, selected, true));
        col = col.child(Text::small("Align to canvas", theme).tone(Tone::Muted));
        col = col.child(grid3x3(theme, shared, selected, false));

        // per-layer shader
        let shader_id = normalize_layer_shader(&layer.shader_path);
        let def = layer_def(shader_id);
        let sh_prev = shared.clone();
        let sh_next = shared.clone();
        col = col.child(cycle_row(
            theme,
            "Shader",
            def.label,
            move |_, _| shift_layer_shader(&sh_prev, selected, -1),
            move |_, _| shift_layer_shader(&sh_next, selected, 1),
        ));
        for p in def.params {
            let pname = p.name.to_string();
            match p.kind {
                ParamKind::Float => {
                    let sh_get = shared.clone();
                    let sh_set = shared.clone();
                    let get_name = pname.clone();
                    let set_name = pname.clone();
                    col = col.child(slider_row(
                        theme,
                        p.label,
                        p.min,
                        p.max,
                        p.step,
                        if p.step < 0.1 { 2 } else { 1 },
                        move || {
                            sh_get
                                .borrow()
                                .project
                                .layers
                                .get(selected)
                                .map(|l| wp_core::shaders::layer_param_f32(l, def, &get_name))
                                .unwrap_or(p.default)
                        },
                        move |v| {
                            let mut s = sh_set.borrow_mut();
                            if let Some(l) = s.project.layers.get_mut(selected) {
                                l.set_f32_param(&set_name, v);
                            }
                            s.render_dirty = true;
                        },
                    ));
                }
                ParamKind::Color => {
                    col = col.child(color_row(
                        theme,
                        shared,
                        p.label,
                        ColorTarget::LayerParamColor(selected, pname),
                        bindings,
                    ));
                }
            }
        }
        let sh = shared.clone();
        col = col.child(
            Row::new().gap(design::SPACE_SM).child(
                IconButton::new(theme, icons::TRASH, Some("Delete Layer"))
                    .danger()
                    .on_click(move |_, _| {
                        let mut s = sh.borrow_mut();
                        let idx = s.selected;
                        let is_bg = s
                            .project
                            .layers
                            .get(idx)
                            .map(|l| l.is_background())
                            .unwrap_or(true);
                        if !is_bg {
                            s.project.layers.remove(idx);
                            s.selected = idx.min(s.project.layers.len().saturating_sub(1));
                            s.picker = None;
                            s.ui_dirty = true;
                            s.render_dirty = true;
                            s.status = "Layer deleted".into();
                        } else {
                            s.status = "The background layer cannot be deleted".into();
                        }
                    }),
            ),
        );
    }

    // ---- Global / post processing ----
    col = col.child(group_divider(theme));
    col = col.child(section_header(
        theme,
        icons::MOON,
        "GLOBAL SHADER & EFFECTS",
    ));
    let global_id = normalize_global_shader(&project.global_shader);
    let gdef = global_def(global_id);
    {
        let sh_prev = shared.clone();
        let sh_next = shared.clone();
        col = col.child(cycle_row(
            theme,
            "Global",
            gdef.label,
            move |_, _| shift_global_shader(&sh_prev, -1),
            move |_, _| shift_global_shader(&sh_next, 1),
        ));
    }
    if global_id == "duotone" {
        col = col.child(color_row(
            theme,
            shared,
            "Shadow Color",
            ColorTarget::GlobalParam("color_a".into()),
            bindings,
        ));
        col = col.child(color_row(
            theme,
            shared,
            "Light Color",
            ColorTarget::GlobalParam("color_b".into()),
            bindings,
        ));
        let sh_get = shared.clone();
        let sh_set = shared.clone();
        col = col.child(slider_row(
            theme,
            "Amount",
            0.0,
            1.0,
            0.01,
            2,
            move || {
                sh_get
                    .borrow()
                    .project
                    .global_shader_params
                    .get("amount")
                    .and_then(|v| v.as_f64())
                    .map(|v| v as f32)
                    .unwrap_or(1.0)
            },
            move |v| {
                sh_set
                    .borrow_mut()
                    .project
                    .global_shader_params
                    .insert("amount".into(), serde_json::Value::from(v as f64));
                sh_set.borrow_mut().render_dirty = true;
            },
        ));
    } else {
        for (label, kind, key, min, max, step, decimals, missing_default) in [
            ("Noise Amount", "noise", "amount", 0.0, 1.0, 0.01, 2, 0.0),
            ("Noise Scale", "noise", "scale", 1.0, 64.0, 0.5, 1, 8.0),
            ("Grain Amount", "grain", "amount", 0.0, 1.0, 0.01, 2, 0.0),
            ("Grain Scale", "grain", "scale", 1.0, 32.0, 0.5, 1, 4.0),
            (
                "Vignette Amount",
                "vignette",
                "amount",
                0.0,
                1.0,
                0.01,
                2,
                0.0,
            ),
            (
                "Vignette Softness",
                "vignette",
                "softness",
                0.0,
                1.0,
                0.01,
                2,
                0.5,
            ),
        ] {
            let sh_get = shared.clone();
            let sh_set = shared.clone();
            let kind_s = kind.to_string();
            let key_s = key.to_string();
            let kind_ss = kind.to_string();
            let key_ss = key.to_string();
            col = col.child(slider_row(
                theme,
                label,
                min,
                max,
                step,
                decimals,
                move || effect_get(&sh_get.borrow().project, &kind_s, &key_s, missing_default),
                move |v| {
                    effect_set(&mut sh_set.borrow_mut().project, &kind_ss, &key_ss, v);
                    sh_set.borrow_mut().render_dirty = true;
                },
            ));
        }
    }

    col
}

// Shader/setting cycling helpers -------------------------------------------------

fn shift_canvas(shared: &Rc<RefCell<Shared>>, w: i64, h: i64, dir: i32) {
    let presets = wp_core::Canvas::PRESETS;
    let cur = presets
        .iter()
        .position(|p| p.1 == w && p.2 == h)
        .unwrap_or(0) as i32;
    let n = presets.len() as i32;
    let next = ((cur + dir) % n + n) % n;
    let mut s = shared.borrow_mut();
    s.project.canvas.width = presets[next as usize].1;
    s.project.canvas.height = presets[next as usize].2;
    s.ui_dirty = true;
    s.render_dirty = true;
}

fn shift_bg_shader(shared: &Rc<RefCell<Shared>>, dir: i32) {
    let mut s = shared.borrow_mut();
    let defs = background_shaders();
    let cur = s
        .project
        .background_layer()
        .map(|b| normalize_background_shader(&b.shader_path))
        .unwrap_or("gradient");
    let idx = defs.iter().position(|d| d.id == cur).unwrap_or(0) as i32;
    let n = defs.len() as i32;
    let nid = defs[(((idx + dir) % n + n) % n) as usize].id;
    if let Some(bg) = s.project.background_layer_mut() {
        bg.shader_path = format!("res://shaders/{nid}.gdshader");
    }
    s.picker = None;
    s.ui_dirty = true;
    s.render_dirty = true;
}

fn shift_bg_type(shared: &Rc<RefCell<Shared>>, dir: i32) {
    let mut s = shared.borrow_mut();
    let types = ["solid", "linear_gradient", "radial_gradient"];
    if let Some(bg) = s.project.background_layer_mut() {
        let idx = types.iter().position(|t| *t == bg.bg_type).unwrap_or(1) as i32;
        let n = types.len() as i32;
        bg.bg_type = types[(((idx + dir) % n + n) % n) as usize].into();
    }
    s.ui_dirty = true;
    s.render_dirty = true;
}

fn shift_halign(shared: &Rc<RefCell<Shared>>, dir: i32) {
    let mut s = shared.borrow_mut();
    let aligns = ["left", "center", "right"];
    let selected = s.selected;
    if let Some(l) = s.project.layers.get_mut(selected) {
        let idx = aligns.iter().position(|a| *a == l.h_align).unwrap_or(0) as i32;
        let n = aligns.len() as i32;
        l.h_align = aligns[(((idx + dir) % n + n) % n) as usize].into();
    }
    s.user_after_layer_edit();
}

impl Shared {
    fn user_after_layer_edit(&mut self) {
        self.ui_dirty = true;
        self.render_dirty = true;
    }
}

fn shift_fit_mode(shared: &Rc<RefCell<Shared>>, selected: usize, dir: i32) {
    let mut s = shared.borrow_mut();
    let modes = ["custom", "fit", "fill", "stretch", "center", "keep_aspect"];
    if let Some(l) = s.project.layers.get_mut(selected) {
        let idx = modes.iter().position(|m| *m == l.fit_mode).unwrap_or(0) as i32;
        let n = modes.len() as i32;
        l.fit_mode = modes[(((idx + dir) % n + n) % n) as usize].into();
    }
    s.ui_dirty = true;
    s.render_dirty = true;
}

fn shift_layer_shader(shared: &Rc<RefCell<Shared>>, selected: usize, dir: i32) {
    let mut s = shared.borrow_mut();
    let defs = layer_shaders();
    let cur = s
        .project
        .layers
        .get(selected)
        .map(|l| normalize_layer_shader(&l.shader_path))
        .unwrap_or(NO_SHADER);
    let idx = defs.iter().position(|d| d.id == cur).unwrap_or(0) as i32;
    let n = defs.len() as i32;
    let nid = defs[(((idx + dir) % n + n) % n) as usize].id;
    if let Some(l) = s.project.layers.get_mut(selected) {
        l.shader_path = if nid == NO_SHADER {
            String::new()
        } else {
            format!("res://shaders/{nid}.gdshader")
        };
    }
    s.picker = None;
    s.ui_dirty = true;
    s.render_dirty = true;
}

fn shift_global_shader(shared: &Rc<RefCell<Shared>>, dir: i32) {
    let mut s = shared.borrow_mut();
    let defs = global_shaders();
    let cur = normalize_global_shader(&s.project.global_shader);
    let idx = defs.iter().position(|d| d.id == cur).unwrap_or(0) as i32;
    let n = defs.len() as i32;
    let nid = defs[(((idx + dir) % n + n) % n) as usize].id;
    s.project.global_shader = format!("res://shaders/{nid}.gdshader");
    s.picker = None;
    s.ui_dirty = true;
    s.render_dirty = true;
}

fn layer_action_label(action: LayerAction) -> &'static str {
    match action {
        LayerAction::BringForward => "Bring Forward",
        LayerAction::SendBackward => "Send Backward",
        LayerAction::BringToFront => "Bring to Front",
        LayerAction::SendToBack => "Send to Back",
        LayerAction::Duplicate => "Duplicate",
        LayerAction::Delete => "Delete Layer",
    }
}

/// Applies a layer-list context menu action. The background layer always stays
/// at index 0 and cannot be reordered/duplicated/deleted.
fn apply_layer_action(shared: &Rc<RefCell<Shared>>, action: LayerAction, idx: usize) {
    let mut s = shared.borrow_mut();
    let len = s.project.layers.len();
    if idx >= len {
        return;
    }
    let is_bg = s.project.layers[idx].is_background();
    if is_bg {
        return;
    }
    let min_idx = if s.project.background_index().is_some() {
        1
    } else {
        0
    };
    let new_selected = match action {
        LayerAction::BringForward => {
            if idx + 1 >= len {
                return;
            }
            s.project.layers.swap(idx, idx + 1);
            idx + 1
        }
        LayerAction::SendBackward => {
            if idx <= min_idx {
                return;
            }
            s.project.layers.swap(idx, idx - 1);
            idx - 1
        }
        LayerAction::BringToFront => {
            if idx + 1 >= len {
                return;
            }
            let layer = s.project.layers.remove(idx);
            s.project.layers.push(layer);
            s.project.layers.len() - 1
        }
        LayerAction::SendToBack => {
            if idx <= min_idx {
                return;
            }
            let layer = s.project.layers.remove(idx);
            s.project.layers.insert(min_idx, layer);
            min_idx
        }
        LayerAction::Duplicate => {
            let mut copy = s.project.layers[idx].clone();
            copy.position.x += 0.03;
            copy.position.y += 0.03;
            s.project.layers.insert(idx + 1, copy);
            idx + 1
        }
        LayerAction::Delete => {
            s.project.layers.remove(idx);
            idx.min(s.project.layers.len().saturating_sub(1))
        }
    };
    s.selected = new_selected;
    s.picker = None;
    s.ui_dirty = true;
    s.render_dirty = true;
    s.status = format!("Layer: {}", layer_action_label(action));
}

fn drain_menu_action(shared: &Rc<RefCell<Shared>>) -> bool {
    let action = shared.borrow_mut().menu_action.take();
    if let Some((action, idx)) = action {
        apply_layer_action(shared, action, idx);
        true
    } else {
        false
    }
}

// ---------------------------------------------------------------------------
// AppLogic
// ---------------------------------------------------------------------------

/// Runs the xdg-portal file chooser off the UI thread. The blocking
/// `FileDialog` parks the winit loop while the desktop's chooser is open, so
/// the compositor's ping goes unanswered and the window is reported as
/// "not responding".
#[cfg(target_os = "linux")]
fn spawn_file_dialog(action: FileAction) -> Receiver<(FileAction, Option<PathBuf>)> {
    let (tx, rx) = mpsc::channel();
    let thread_action = action.clone();
    std::thread::spawn(move || {
        let handle = match &thread_action {
            FileAction::Open => pollster::block_on(
                rfd::AsyncFileDialog::new()
                    .add_filter("Wallpaper project", &["json"])
                    .set_title("Open wallpaper project")
                    .pick_file(),
            ),
            FileAction::Save { default_name } => pollster::block_on(
                rfd::AsyncFileDialog::new()
                    .add_filter("Wallpaper project", &["json"])
                    .set_file_name(default_name)
                    .set_title("Save wallpaper project")
                    .save_file(),
            ),
            FileAction::Export { png } => {
                let ext = if *png { "png" } else { "jpg" };
                pollster::block_on(
                    rfd::AsyncFileDialog::new()
                        .add_filter(if *png { "PNG image" } else { "JPEG image" }, &[ext])
                        .set_file_name(format!("wallpaper.{ext}"))
                        .set_title("Export wallpaper")
                        .save_file(),
                )
            }
            FileAction::AddImage { .. } | FileAction::PickTexture { .. } => pollster::block_on(
                rfd::AsyncFileDialog::new()
                    .add_filter("Images & SVG", &["png", "jpg", "jpeg", "webp", "svg"])
                    .set_title("Choose image")
                    .pick_file(),
            ),
        };
        let _ = tx.send((action, handle.map(|file| file.path().to_path_buf())));
    });
    rx
}

#[cfg(not(target_os = "linux"))]
fn run_blocking_file_dialog(action: &FileAction) -> Option<PathBuf> {
    match action {
        FileAction::Open => rfd::FileDialog::new()
            .add_filter("Wallpaper project", &["json"])
            .set_title("Open wallpaper project")
            .pick_file(),
        FileAction::Save { default_name } => rfd::FileDialog::new()
            .add_filter("Wallpaper project", &["json"])
            .set_file_name(default_name)
            .set_title("Save wallpaper project")
            .save_file(),
        FileAction::Export { png } => {
            let ext = if *png { "png" } else { "jpg" };
            rfd::FileDialog::new()
                .add_filter(if *png { "PNG image" } else { "JPEG image" }, &[ext])
                .set_file_name(format!("wallpaper.{ext}"))
                .set_title("Export wallpaper")
                .save_file()
        }
        FileAction::AddImage { .. } | FileAction::PickTexture { .. } => rfd::FileDialog::new()
            .add_filter("Images & SVG", &["png", "jpg", "jpeg", "webp", "svg"])
            .set_title("Choose image")
            .pick_file(),
    }
}

impl StudioApp {
    /// Applies a pending Light/Dark theme switch from the shared state.
    fn sync_theme(&mut self) {
        let mode = self.shared.borrow().mode;
        if self.theme.mode() != mode {
            self.theme = design::theme(mode);
            self.overlays = Overlays::new(self.theme);
            self.shared.borrow_mut().ui_dirty = true;
        }
    }

    fn do_undo(&mut self) {
        let mut s = self.shared.borrow_mut();
        if !s.undo() {
            s.status = "Nothing to undo".into();
        }
    }

    fn do_redo(&mut self) {
        let mut s = self.shared.borrow_mut();
        if !s.redo() {
            s.status = "Nothing to redo".into();
        }
    }

    fn open_context_menu(&mut self, idx: usize, pos: Vec2) {
        let (can_forward, can_backward, can_front, can_back, can_dup, is_bg) = {
            let s = self.shared.borrow();
            let layers = &s.project.layers;
            if idx >= layers.len() {
                return;
            }
            let is_bg = layers[idx].is_background();
            let min_idx = if s.project.background_index().is_some() {
                1
            } else {
                0
            };
            let len = layers.len();
            (
                !is_bg && idx + 1 < len,
                !is_bg && idx > min_idx,
                !is_bg && idx + 1 < len,
                !is_bg && idx > min_idx,
                !is_bg,
                is_bg,
            )
        };
        let theme = self.theme;
        let shared = self.shared.clone();
        let item = move |label: &str, action: LayerAction, disabled: bool, destructive: bool| {
            let sh = shared.clone();
            let mut mi = MenuItem::new(label, theme).disabled(disabled);
            if destructive {
                mi = mi.destructive();
            }
            mi.on_click(move |_, _| {
                sh.borrow_mut().menu_action = Some((action, idx));
            })
        };
        self.overlays.menu_at(pos, move |tree, node| {
            let menu = Menu::new(theme)
                .min_width(190.0)
                .item(item(
                    "Bring Forward",
                    LayerAction::BringForward,
                    !can_forward,
                    false,
                ))
                .item(item(
                    "Send Backward",
                    LayerAction::SendBackward,
                    !can_backward,
                    false,
                ))
                .item(item(
                    "Bring to Front",
                    LayerAction::BringToFront,
                    !can_front,
                    false,
                ))
                .item(item(
                    "Send to Back",
                    LayerAction::SendToBack,
                    !can_back,
                    false,
                ))
                .separator()
                .item(item("Duplicate", LayerAction::Duplicate, !can_dup, false))
                .separator()
                .item(item("Delete Layer", LayerAction::Delete, is_bg, true));
            tree.add_child(node, menu);
        });
    }

    fn rebuild_ui(
        &mut self,
        measurer: Option<Rc<dyn TextMeasurer>>,
        clipboard: Option<Rc<RefCell<dyn Clipboard>>>,
    ) {
        let (scroll_state, prev_offset) = if self.page == Page::Home {
            (self.home_scroll.clone(), self.home_scroll.offset())
        } else {
            (self.editor_scroll.clone(), self.editor_scroll.offset())
        };
        let (mut tree, mut built) = if self.page == Page::Home {
            build_home_ui(self.theme, &self.shared, scroll_state)
        } else {
            build_ui(self.theme, &self.shared, scroll_state)
        };
        if let Some(m) = measurer {
            igui_ui::set_text_measurer(&mut tree, m.clone());
            self.overlays.set_text_measurer(m);
        }
        if let Some(cb) = clipboard {
            igui_ui::set_clipboard(&mut tree, cb.clone());
            self.overlays.set_clipboard(cb);
        }
        // The inspector content height depends on the selected layer/type and
        // shader params. ScrollViewState pins the measured content height, so a
        // rebuilt tree must be re-measured or taller panels (e.g. text layers)
        // cannot scroll all the way to the bottom. Keep the current offset.
        built.scroll.invalidate(&mut tree);
        if prev_offset > 0.0 {
            built.scroll.scroll_to(prev_offset);
        }
        self.tree = tree;
        self.built = Some(built);
        self.shared.borrow_mut().ui_dirty = false;
    }

    fn request_file_action(&mut self, action: FileAction) {
        #[cfg(target_os = "linux")]
        {
            if self.pending_dialog.is_none() {
                self.pending_dialog = Some(spawn_file_dialog(action));
            }
        }
        #[cfg(not(target_os = "linux"))]
        {
            if let Some(path) = run_blocking_file_dialog(&action) {
                self.apply_file_action(action, path);
            }
        }
    }

    #[cfg(target_os = "linux")]
    fn poll_dialog(&mut self) {
        use std::sync::mpsc::TryRecvError;
        let Some(rx) = self.pending_dialog.as_ref() else {
            return;
        };
        match rx.try_recv() {
            Ok((action, Some(path))) => {
                self.pending_dialog = None;
                self.apply_file_action(action, path);
            }
            Ok((_, None)) => self.pending_dialog = None,
            Err(TryRecvError::Empty) => {}
            Err(TryRecvError::Disconnected) => self.pending_dialog = None,
        }
    }

    fn apply_file_action(&mut self, action: FileAction, path: PathBuf) {
        match action {
            FileAction::Open => {
                match std::fs::read_to_string(&path)
                    .map_err(|e| e.to_string())
                    .and_then(|s| Project::from_json_str(&s))
                {
                    Ok(mut p) => {
                        wp_assets::refresh_device_info_layers(&mut p);
                        self.page = Page::Editor;
                        let mut s = self.shared.borrow_mut();
                        s.project = p;
                        s.selected = 0;
                        s.playing = false;
                        s.preview_time = 0.0;
                        s.play_accum = 0.0;
                        s.picker = None;
                        s.ui_dirty = true;
                        s.render_dirty = true;
                        s.status = format!("Opened {}", path.display());
                    }
                    Err(e) => self.set_status(format!("Open failed: {e}")),
                }
            }
            FileAction::Save { .. } => {
                let json = self.shared.borrow().project.to_json_pretty();
                match std::fs::write(&path, json) {
                    Ok(()) => self.set_status(format!("Saved {}", path.display())),
                    Err(e) => self.set_status(format!("Save failed: {e}")),
                }
            }
            FileAction::Export { .. } => {
                self.export_to(&path);
            }
            FileAction::AddImage { logo } => {
                let mut s = self.shared.borrow_mut();
                let mut layer = Layer::image(if logo { "logo" } else { "image" });
                layer.texture_path = path.to_string_lossy().to_string();
                s.project.add_layer(layer);
                s.selected = s.project.layers.len() - 1;
                s.picker = None;
                s.ui_dirty = true;
                s.render_dirty = true;
                s.status = format!("Added {}", path.display());
            }
            FileAction::PickTexture { idx } => {
                let mut s = self.shared.borrow_mut();
                if let Some(l) = s.project.layers.get_mut(idx) {
                    l.texture_path = path.to_string_lossy().to_string();
                }
                s.ui_dirty = true;
                s.render_dirty = true;
            }
        }
    }

    fn handle_requests(&mut self) {
        let Some(req) = self.shared.borrow_mut().pending.take() else {
            return;
        };
        match req {
            Request::Preset(name) => match wp_core::presets::load_named(name) {
                Ok(mut p) => {
                    wp_assets::refresh_device_info_layers(&mut p);
                    let label = wp_core::presets::library_presets()
                        .iter()
                        .find(|entry| entry.id == name)
                        .map(|entry| entry.label)
                        .unwrap_or(name);
                    self.page = Page::Editor;
                    let mut s = self.shared.borrow_mut();
                    s.project = p;
                    s.selected = 0;
                    s.playing = false;
                    s.preview_time = 0.0;
                    s.play_accum = 0.0;
                    s.picker = None;
                    s.ui_dirty = true;
                    s.render_dirty = true;
                    s.status = format!("Loaded preset: {label}");
                }
                Err(e) => self.set_status(format!("Preset error: {e}")),
            },
            Request::New => {
                self.page = Page::Editor;
                let mut s = self.shared.borrow_mut();
                s.project = Project::empty();
                s.selected = 0;
                s.playing = false;
                s.preview_time = 0.0;
                s.play_accum = 0.0;
                s.picker = None;
                s.ui_dirty = true;
                s.render_dirty = true;
                s.status = "New empty project".into();
            }
            Request::Random => {
                let canvas = self.shared.borrow().project.canvas.clone();
                let project = Project::random_with_canvas(canvas);
                let label = project
                    .background_layer()
                    .map(|b| background_def(normalize_background_shader(&b.shader_path)).label)
                    .unwrap_or("Random");
                self.page = Page::Editor;
                let mut s = self.shared.borrow_mut();
                s.project = project;
                s.selected = 0;
                s.playing = false;
                s.preview_time = 0.0;
                s.play_accum = 0.0;
                s.picker = None;
                s.ui_dirty = true;
                s.render_dirty = true;
                s.status = format!("Random background: {label}");
            }
            Request::Home => {
                self.page = Page::Home;
                self.refine_at = None;
                let mut s = self.shared.borrow_mut();
                s.playing = false;
                s.picker = None;
                s.drag = None;
                s.context_menu = None;
                s.menu_action = None;
                s.ui_dirty = true;
            }
            Request::Open => self.request_file_action(FileAction::Open),
            Request::Save => {
                let default_name = {
                    let s = self.shared.borrow();
                    default_save_filename(&s.project)
                };
                self.request_file_action(FileAction::Save { default_name });
            }
            Request::Export(png) => {
                self.request_file_action(FileAction::Export { png });
            }
            Request::SetWallpaper => {
                let path = wallpaper_output_path();
                if self.export_to(&path) {
                    match wp_platform::set_wallpaper(&path) {
                        Ok(()) => {
                            cleanup_old_wallpapers(&path);
                            self.set_status(format!(
                                "Desktop wallpaper updated: {}",
                                path.display()
                            ));
                        }
                        Err(e) => self.set_status(format!("Set wallpaper failed: {e}")),
                    }
                }
            }
            Request::AddImage(logo) => {
                self.request_file_action(FileAction::AddImage { logo });
            }
            Request::PickTexture(idx) => {
                self.request_file_action(FileAction::PickTexture { idx });
            }
        }
    }

    fn set_status(&mut self, text: String) {
        self.shared.borrow_mut().status = text;
    }

    /// Full-resolution render + save; refreshes device-info layers first.
    fn export_to(&mut self, path: &std::path::Path) -> bool {
        let mut project = self.shared.borrow().project.clone();
        wp_assets::refresh_device_info_layers(&mut project);
        {
            let mut s = self.shared.borrow_mut();
            s.project = project.clone();
            // Device info refresh is not a user edit: keep it out of undo.
            s.suppress_history();
        }
        let (w, h) = (
            project.canvas.width.max(1) as u32,
            project.canvas.height.max(1) as u32,
        );
        let result = match &mut self.compositor {
            Some(comp) => comp.render(&project, w, h, None),
            None => match Compositor::new_headless() {
                Ok(mut c) => {
                    let r = c.render(&project, w, h, None);
                    self.compositor = Some(c);
                    r
                }
                Err(e) => Err(e),
            },
        };
        match result {
            Ok(out) => {
                let extra = if out.errors.is_empty() {
                    String::new()
                } else {
                    format!(" ({} layer issue(s))", out.errors.len())
                };
                match out.save(&path.to_string_lossy()) {
                    Ok(()) => {
                        self.set_status(format!(
                            "Exported {}×{} → {}{}",
                            w,
                            h,
                            path.display(),
                            extra
                        ));
                        self.shared.borrow_mut().ui_dirty = true;
                        true
                    }
                    Err(e) => {
                        self.set_status(format!("Export failed: {e}"));
                        false
                    }
                }
            }
            Err(e) => {
                self.set_status(format!("Render failed: {e}"));
                false
            }
        }
    }

    fn ensure_icon_textures(&mut self, backend: Option<&SharedBackend>) {
        let Some(backend) = backend else {
            return;
        };
        let dpr = self.dpr.max(1.0);
        let backend_ptr = std::rc::Rc::as_ptr(backend) as usize;
        if self.icons_dpr > 0.0
            && (self.icons_dpr - dpr).abs() < 0.01
            && self.icons_backend == backend_ptr
        {
            return;
        }
        let mut uploaded = true;
        let mut b = backend.borrow_mut();
        for (index, (_, svg)) in crate::icons::ALL.iter().enumerate() {
            // Icons use `stroke="currentColor"`; rasterize them white and let
            // DrawImage tint them with the current theme colour.
            let white = svg.replace("currentColor", "#ffffff");
            for size in ICON_SIZES {
                let px = (size * dpr).round().max(1.0) as u32;
                let Some(id) = icon_texture_id(index, size) else {
                    continue;
                };
                match wp_assets::rasterize_svg_sized(&white, px, px) {
                    Ok(image) => {
                        if b.register_texture(id, image.width, image.height, &image.rgba)
                            .is_err()
                        {
                            uploaded = false;
                        }
                    }
                    Err(_) => uploaded = false,
                }
            }
        }
        drop(b);
        if uploaded {
            self.icons_dpr = dpr;
            self.icons_backend = backend_ptr;
            set_icon_textures_ready(true);
        }
    }

    fn ensure_compositor(&mut self, backend: Option<&SharedBackend>) -> bool {
        let Some(backend) = backend else {
            return self.compositor.is_some();
        };
        // Linux compositors/GPU drivers have shown MSAA 4x rendering issues,
        // so the editor runs its igui pass single-sampled there.
        #[cfg(target_os = "linux")]
        backend.borrow_mut().set_msaa_samples(1);
        if self.compositor.is_some() {
            return true;
        }
        let (device, queue) = {
            let b = backend.borrow();
            (b.device().clone(), b.queue().clone())
        };
        match Compositor::from_device(device, queue) {
            Ok(c) => {
                self.compositor = Some(c);
                true
            }
            Err(e) => {
                self.shared.borrow_mut().status = format!("GPU init failed: {e}");
                false
            }
        }
    }

    /// Builds the Home gallery thumbnails and registers them with igui under
    /// TextureIds `GALLERY_TEX_BASE..`.
    ///
    /// Thumbnails use the *export* pipeline (`Compositor::render` with
    /// `time_override = None`, the same call/arguments as PNG export — no Play
    /// mode, deterministic stored time). Each full-size RGBA export is saved as
    /// PNG under `~/Library/Caches/Wallpaper Studio/gallery/` and reused on
    /// later launches; only one RGBA buffer is held at a time.
    fn render_gallery_thumbnails(&mut self, backend: Option<SharedBackend>) {
        if self.thumbnails_uploaded {
            return;
        }
        let Some(backend) = backend else {
            return;
        };
        if !self.ensure_compositor(Some(&backend)) {
            return;
        }
        let cache_dir = gallery_cache_dir();
        if let Some(dir) = &cache_dir {
            let _ = std::fs::create_dir_all(dir);
        }
        let mut uploaded = 0usize;
        let mut expected = std::collections::HashSet::new();
        for (i, entry) in wp_core::presets::library_presets().iter().enumerate() {
            let filename = gallery_thumb_filename(entry.id, entry.source);
            expected.insert(filename.clone());
            let cache_path = cache_dir.as_ref().map(|dir| dir.join(&filename));
            let tex = TextureId::new(GALLERY_TEX_BASE + i as u32);

            // Reuse an exported cache PNG when present and the right size.
            let mut done = false;
            if let Some(path) = &cache_path {
                if let Ok(img) = wp_assets::load_image_rgba(path) {
                    if img.width == GALLERY_W && img.height == GALLERY_H {
                        let mut b = backend.borrow_mut();
                        if b.update_texture(tex, GALLERY_W, GALLERY_H, &img.rgba)
                            .is_ok()
                        {
                            uploaded += 1;
                            done = true;
                        }
                    }
                }
            }
            if done {
                continue;
            }

            let Ok(project) = wp_core::presets::load_named(entry.id) else {
                continue;
            };
            // Export mode: identical call/arguments to the PNG/JPG export path.
            let Ok(out) = self
                .compositor
                .as_mut()
                .unwrap()
                .render(&project, GALLERY_W, GALLERY_H, None)
            else {
                continue;
            };
            if let Some(path) = &cache_path {
                let _ = out.save(&path.to_string_lossy());
            }
            let mut b = backend.borrow_mut();
            if b.update_texture(tex, GALLERY_W, GALLERY_H, &out.rgba)
                .is_ok()
            {
                uploaded += 1;
            }
        }
        // Remove stale cache files for old preset hashes / render versions.
        if let Some(dir) = &cache_dir {
            if let Ok(entries) = std::fs::read_dir(dir) {
                for entry in entries.flatten() {
                    let path = entry.path();
                    if path.extension().and_then(|s| s.to_str()) != Some("png") {
                        continue;
                    }
                    let known = path
                        .file_name()
                        .and_then(|s| s.to_str())
                        .map(|name| expected.contains(name))
                        .unwrap_or(false);
                    if !known {
                        let _ = std::fs::remove_file(&path);
                    }
                }
            }
        }
        self.thumbnails_uploaded = true;
        if uploaded > 0 {
            self.shared.borrow_mut().ui_dirty = true;
        }
    }

    fn render_preview(&mut self, backend: Option<SharedBackend>, full_quality: bool) {
        if !self.ensure_compositor(backend.as_ref()) {
            return;
        }
        let (project, time, playing) = {
            let s = self.shared.borrow();
            (s.project.clone(), s.preview_time, s.playing)
        };
        let heavy = heavy_background(&project);
        let area = self.preview_area_rect();
        let full = preview_size_for(area, &project, self.dpr, FULL_MAX_DIM);
        let fast = preview_size_for(area, &project, self.dpr, FAST_MAX_DIM);

        // Progressive quality: heavy shaders (nebula) and playback use the fast
        // resolution immediately; idle edits are refined to full DPI after a
        // short debounce. Cheap shaders render full quality straight away.
        let (pw, ph, schedule_refine) = if full_quality {
            (full.0, full.1, false)
        } else if playing {
            (fast.0, fast.1, false)
        } else if heavy && full != fast {
            (fast.0, fast.1, true)
        } else {
            (full.0, full.1, false)
        };
        if full_quality {
            self.refine_at = None;
        } else if schedule_refine {
            self.refine_at =
                Some(Instant::now() + std::time::Duration::from_millis(REFINE_DELAY_MS));
        } else if !playing {
            self.refine_at = None;
        }

        let time_override = if playing { Some(time) } else { None };
        let result = self.compositor.as_mut().unwrap().render_into(
            &project,
            pw,
            ph,
            time_override,
            &mut self.preview_buffer,
        );
        match result {
            Ok(report) => {
                if let Some(backend) = backend.as_ref() {
                    let mut b = backend.borrow_mut();
                    let _ = b.update_texture(PREVIEW_TEX, pw, ph, &self.preview_buffer);
                }
                self.preview_ready = true;
                self.preview_tex_size = (pw, ph);
                if !report.errors.is_empty() {
                    self.shared.borrow_mut().status = format!("⚠ {}", report.errors.join(" · "));
                }
            }
            Err(e) => {
                self.shared.borrow_mut().status = format!("Render error: {e}");
            }
        }
        self.shared.borrow_mut().render_dirty = false;
    }

    fn preview_area_rect(&self) -> Option<Rect> {
        let id = self.built.as_ref()?.preview_slot.get()?;
        let ctrl = self.tree.data::<Control>(id)?;
        Some(ctrl.data.rect)
    }

    fn preview_image_rect_now(&self) -> Option<Rect> {
        let area = self.preview_area_rect()?;
        let (cw, ch) = {
            let s = self.shared.borrow();
            canvas_dims(&s.project)
        };
        Some(preview_image_rect(area, cw, ch))
    }

    fn norm_to_screen(img: Rect, p: [f32; 2]) -> Vec2 {
        Vec2::new(
            img.left() + p[0] * img.size.width,
            img.top() + p[1] * img.size.height,
        )
    }

    fn handle_preview_down(&mut self, pos: Vec2) -> bool {
        let Some(area) = self.preview_area_rect() else {
            return false;
        };
        let (cw, ch) = {
            let s = self.shared.borrow();
            canvas_dims(&s.project)
        };
        let img = preview_image_rect(area, cw, ch);
        if !img.contains(pos) {
            return false;
        }
        let n = [
            (pos.x - img.left()) / img.size.width,
            (pos.y - img.top()) / img.size.height,
        ];
        let selected = self.shared.borrow().selected;

        // Handles for the selected non-background layer.
        let mut arm: Option<DragMode> = None;
        {
            let s = self.shared.borrow();
            let is_bg = s
                .project
                .layers
                .get(selected)
                .map(|l| l.is_background())
                .unwrap_or(true);
            if !is_bg {
                if let Some(comp) = self.compositor.as_ref() {
                    if let Some(quad) = geometry_for_layer(&comp.last_geometries, selected) {
                        let sq: Vec<Vec2> =
                            quad.iter().map(|p| Self::norm_to_screen(img, *p)).collect();
                        let layer = &s.project.layers[selected];
                        let anchor_n = [
                            quad[0][0]
                                + layer.anchor.x * (quad[1][0] - quad[0][0])
                                + layer.anchor.y * (quad[3][0] - quad[0][0]),
                            quad[0][1]
                                + layer.anchor.x * (quad[1][1] - quad[0][1])
                                + layer.anchor.y * (quad[3][1] - quad[0][1]),
                        ];
                        let anchor_px = [anchor_n[0] * cw, anchor_n[1] * ch];
                        let mid = Vec2::new((sq[0].x + sq[1].x) * 0.5, (sq[0].y + sq[1].y) * 0.5);
                        let center =
                            Vec2::new((sq[0].x + sq[2].x) * 0.5, (sq[0].y + sq[2].y) * 0.5);
                        let mut dir = Vec2::new(mid.x - center.x, mid.y - center.y);
                        let len = (dir.x * dir.x + dir.y * dir.y).sqrt();
                        if len > 0.01 {
                            dir = Vec2::new(dir.x / len, dir.y / len);
                        }
                        let rot_pt = Vec2::new(mid.x + dir.x * 26.0, mid.y + dir.y * 26.0);
                        if (pos.x - rot_pt.x).powi(2) + (pos.y - rot_pt.y).powi(2) <= 12.0 * 12.0 {
                            let p_px = [n[0] * cw, n[1] * ch];
                            let start_angle =
                                (p_px[1] - anchor_px[1]).atan2(p_px[0] - anchor_px[0]);
                            arm = Some(DragMode::Rotate {
                                anchor_px,
                                start_angle,
                                start_rot: layer.rotation,
                            });
                        } else {
                            for corner in &sq {
                                if (pos.x - corner.x).powi(2) + (pos.y - corner.y).powi(2)
                                    <= 11.0 * 11.0
                                {
                                    let p_px = [n[0] * cw, n[1] * ch];
                                    let dist = ((p_px[0] - anchor_px[0]).powi(2)
                                        + (p_px[1] - anchor_px[1]).powi(2))
                                    .sqrt()
                                    .max(0.001);
                                    arm = Some(DragMode::Scale {
                                        anchor_px,
                                        start_dist: dist,
                                        start_scale: [layer.scale.x, layer.scale.y],
                                    });
                                    break;
                                }
                            }
                        }
                    }
                }
            }
        }
        if let Some(mode) = arm {
            self.begin_drag(selected, mode);
            return true;
        }

        // Hit test the layers (topmost first).
        let hit = self
            .compositor
            .as_ref()
            .and_then(|c| hit_test(&c.last_geometries, n[0], n[1]));
        if let Some(idx) = hit {
            let mut s = self.shared.borrow_mut();
            let changed = s.selected != idx;
            s.selected = idx;
            if changed {
                s.ui_dirty = true;
            }
            let is_bg = s
                .project
                .layers
                .get(idx)
                .map(|l| l.is_background())
                .unwrap_or(false);
            if !is_bg {
                s.drag = Some(DragState {
                    layer: idx,
                    mode: DragMode::Move { last: n },
                });
            }
            return true;
        }
        false
    }

    fn begin_drag(&mut self, layer: usize, mode: DragMode) {
        self.shared.borrow_mut().drag = Some(DragState { layer, mode });
    }

    fn handle_drag_move(&mut self, pos: Vec2) -> bool {
        let Some(img) = self.preview_image_rect_now() else {
            return false;
        };
        let img_w = img.size.width.max(1.0);
        let img_h = img.size.height.max(1.0);
        let n = [(pos.x - img.left()) / img_w, (pos.y - img.top()) / img_h];
        let (cw, ch) = {
            let s = self.shared.borrow();
            canvas_dims(&s.project)
        };
        let mut s = self.shared.borrow_mut();
        let Shared {
            project,
            drag,
            render_dirty,
            ..
        } = &mut *s;
        let Some(drag) = drag.as_mut() else {
            return false;
        };
        let Some(layer) = project.layers.get_mut(drag.layer) else {
            return false;
        };
        match &mut drag.mode {
            DragMode::Move { last } => {
                let dx = n[0] - last[0];
                let dy = n[1] - last[1];
                layer.position.x += dx;
                layer.position.y += dy;
                *last = n;
            }
            DragMode::Scale {
                anchor_px,
                start_dist,
                start_scale,
            } => {
                let p_px = [n[0] * cw, n[1] * ch];
                let dist =
                    ((p_px[0] - anchor_px[0]).powi(2) + (p_px[1] - anchor_px[1]).powi(2)).sqrt();
                let f = (dist / start_dist.max(0.001)).clamp(0.02, 20.0);
                layer.scale = WVec2::new(
                    (start_scale[0] * f).clamp(0.02, 20.0),
                    (start_scale[1] * f).clamp(0.02, 20.0),
                );
            }
            DragMode::Rotate {
                anchor_px,
                start_angle,
                start_rot,
            } => {
                let p_px = [n[0] * cw, n[1] * ch];
                let angle = (p_px[1] - anchor_px[1]).atan2(p_px[0] - anchor_px[0]);
                layer.rotation = *start_rot + (angle - *start_angle);
            }
        }
        layer.fit_mode = "custom".into();
        *render_dirty = true;
        true
    }

    fn handle_drag_end(&mut self) {
        let mut s = self.shared.borrow_mut();
        if s.drag.take().is_some() {
            s.ui_dirty = true;
            s.render_dirty = true;
        }
    }
}

impl AppLogic for StudioApp {
    fn init(&mut self, ctx: &InitContext<'_>) {
        let measurer = ctx.service::<Rc<dyn TextMeasurer>>().cloned();
        let clipboard = ctx.service::<Rc<RefCell<dyn Clipboard>>>().cloned();
        self.rebuild_ui(measurer, clipboard);
    }

    fn event(&mut self, _ctx: &EventContext<'_>, event: &InputEvent) -> EventResult {
        if let InputEvent::ModifiersChanged(modifiers) = event {
            self.modifiers = *modifiers;
        }
        // Track pointer gestures so continuous drags (preview transform, sliders,
        // colour picker) coalesce into a single undo step.
        match event {
            InputEvent::PointerDown { .. } => {
                self.shared.borrow_mut().pointer_down = true;
            }
            InputEvent::PointerUp { .. } => {
                let mut s = self.shared.borrow_mut();
                s.pointer_down = false;
                s.end_gesture = true;
            }
            _ => {}
        }
        // Undo / Redo shortcuts: Cmd/Ctrl+Z, Shift+Cmd/Ctrl+Z, Ctrl+Y.
        if self.page == Page::Editor {
            if let InputEvent::KeyDown {
                key: Key::Character(ch),
            } = event
            {
                let cmd = self.modifiers.meta || self.modifiers.ctrl;
                if cmd && matches!(ch, 'z' | 'Z') {
                    if self.modifiers.shift {
                        self.do_redo();
                    } else {
                        self.do_undo();
                    }
                    return EventResult::Handled;
                }
                if cmd && matches!(ch, 'y' | 'Y') {
                    self.do_redo();
                    return EventResult::Handled;
                }
            }
        }
        if self.overlays.handle_input(event).is_handled() {
            return EventResult::Handled;
        }
        if self.shared.borrow().drag.is_some() {
            match event {
                InputEvent::PointerMove { position } => {
                    self.handle_drag_move(*position);
                    return EventResult::Handled;
                }
                InputEvent::PointerUp { .. } => {
                    self.handle_drag_end();
                    return EventResult::Handled;
                }
                _ => {}
            }
        }
        if igui_ui::route_input(&mut self.tree, event).is_handled() {
            return EventResult::Handled;
        }
        if self.page != Page::Editor {
            return EventResult::Ignored;
        }
        if let InputEvent::PointerDown {
            position,
            button: PointerButton::Left,
        } = event
        {
            if self.handle_preview_down(*position) {
                return EventResult::Handled;
            }
        }
        if let InputEvent::PointerDown {
            position,
            button: PointerButton::Right,
        } = event
        {
            // Right click on a layer in the preview opens the same context menu.
            if let Some(img) = self.preview_image_rect_now() {
                if img.contains(*position) {
                    let n = [
                        (position.x - img.left()) / img.size.width.max(1.0),
                        (position.y - img.top()) / img.size.height.max(1.0),
                    ];
                    if let Some(idx) = self
                        .compositor
                        .as_ref()
                        .and_then(|c| hit_test(&c.last_geometries, n[0], n[1]))
                    {
                        let mut s = self.shared.borrow_mut();
                        if s.selected != idx {
                            s.selected = idx;
                            s.ui_dirty = true;
                        }
                        s.context_menu = Some((idx, *position));
                        return EventResult::Handled;
                    }
                }
            }
        }
        EventResult::Ignored
    }

    fn update(&mut self, ctx: &FrameContext<'_>) {
        self.sync_theme();
        self.overlays.update(ctx.delta());
        self.dpr = ctx
            .service::<SharedWindowState>()
            .map(|state| state.borrow().scale_factor.max(1.0) as f32)
            .unwrap_or(self.dpr);
        let backend = ctx.service::<SharedBackend>();
        self.ensure_icon_textures(backend);
        // 0. Sync the hex input when the colour picker changed a colour.
        if self.shared.borrow().picker_changed {
            self.shared.borrow_mut().picker_changed = false;
            let picker = self.shared.borrow().picker.clone();
            if let Some(picker) = picker {
                let hex = {
                    let s = self.shared.borrow();
                    current_color(&s.project, &picker.target).to_hex()
                };
                if let Some(built) = self.built.as_mut() {
                    for b in built.bindings.iter_mut() {
                        if color_target_of_text(&b.target).as_ref() == Some(&picker.target) {
                            if b.editor.borrow().text() != hex {
                                b.editor.borrow_mut().set_text(hex.clone());
                            }
                            b.last = hex.clone();
                        }
                    }
                }
            }
        }

        // 1. Drain live text-field edits into the project.
        let mut changed_lasts: Vec<(usize, String)> = Vec::new();
        let mut text_changed = false;
        if let Some(built) = self.built.as_ref() {
            for (i, binding) in built.bindings.iter().enumerate() {
                let current = binding.editor.borrow().text().to_string();
                if current != binding.last {
                    let mut s = self.shared.borrow_mut();
                    if apply_text_target(&mut s, &binding.target, &current) {
                        s.render_dirty = true;
                        text_changed = true;
                    }
                    changed_lasts.push((i, current));
                }
            }
        }
        if let (Some(built), false) = (self.built.as_mut(), changed_lasts.is_empty()) {
            for (i, current) in changed_lasts {
                if let Some(b) = built.bindings.get_mut(i) {
                    b.last = current;
                }
            }
        }

        // 2. Pending high-level requests (dialogs / export).
        #[cfg(target_os = "linux")]
        self.poll_dialog();
        self.handle_requests();

        // 3. Playback time advance (fixed 30fps step).
        if self.page == Page::Editor {
            let mut s = self.shared.borrow_mut();
            if s.playing {
                let step = 1.0 / 30.0;
                s.play_accum += ctx.delta().min(0.1);
                let mut advanced = false;
                while s.play_accum >= step {
                    s.play_accum -= step;
                    s.preview_time += step;
                    if s.preview_time > 10.0 {
                        s.preview_time -= 10.0;
                    }
                    advanced = true;
                }
                if advanced {
                    s.render_dirty = true;
                }
            }
        }

        // 3b. Drain a layer context-menu action (closes the menu + applies it).
        if drain_menu_action(&self.shared) {
            self.overlays.close_all();
        }

        // 3c. Record project changes (from this frame's events and update) as
        // one undo step, coalescing continuous gestures / typing.
        self.shared.borrow_mut().sync_history(text_changed);

        // 4. Structural rebuild.
        let ui_dirty = self.shared.borrow().ui_dirty;
        if ui_dirty {
            let measurer = ctx.service::<Rc<dyn TextMeasurer>>().cloned();
            let clipboard = ctx.service::<Rc<RefCell<dyn Clipboard>>>().cloned();
            self.rebuild_ui(measurer, clipboard);
        }

        // 4b. Open a requested layer context menu (right click on row/preview).
        let menu_req = self.shared.borrow_mut().context_menu.take();
        if let Some((idx, pos)) = menu_req {
            self.open_context_menu(idx, pos);
        }

        // 5. Status text.
        let status = self.shared.borrow().status.clone();
        if status != self.status_shown {
            self.status_shown = status.clone();
            if let Some(id) = self.built.as_ref().and_then(|b| b.status_slot.get()) {
                igui_components::set_text(&mut self.tree, id, status);
            }
        }

        // 6. Render preview (Editor) or gallery thumbnails (Home).
        if self.page == Page::Home {
            if !self.thumbnails_uploaded {
                let backend = ctx.service::<SharedBackend>().cloned();
                self.render_gallery_thumbnails(backend);
            }
            return;
        }
        let (playing, render_dirty) = {
            let s = self.shared.borrow();
            (s.playing, s.render_dirty)
        };
        if playing {
            self.refine_at = None;
        }
        if render_dirty {
            let backend = ctx.service::<SharedBackend>().cloned();
            self.render_preview(backend, false);
        }
        if let Some(at) = self.refine_at {
            if !playing && Instant::now() >= at {
                let backend = ctx.service::<SharedBackend>().cloned();
                self.render_preview(backend, true);
            }
        }
    }

    fn layout(&mut self, ctx: &FrameContext<'_>) {
        let viewport = ctx.viewport();
        igui_ui::layout(&mut self.tree, viewport);
        self.tree.update();
        if let Some(built) = self.built.as_mut() {
            if built.scroll.sync(&mut self.tree) {
                igui_ui::layout(&mut self.tree, viewport);
            }
        }
        self.overlays.layout(&self.tree, viewport);
        // Re-render the preview when the preview area size (or DPI) changes so
        // the texture matches the displayed physical pixels.
        if let Some(area) = self.preview_area_rect() {
            if area.size.width > 1.0
                && area.size.height > 1.0
                && (area.size.width != self.last_preview_area.size.width
                    || area.size.height != self.last_preview_area.size.height)
            {
                self.last_preview_area = area;
                if self.preview_ready {
                    self.shared.borrow_mut().render_dirty = true;
                }
            }
        }
    }

    fn paint(&mut self, ctx: &FrameContext<'_>, paint: &mut PaintContext) {
        igui_ui::paint(&self.tree, paint);
        if self.page == Page::Home {
            self.overlays.paint(paint);
            return;
        }
        let Some(area) = self.preview_area_rect() else {
            return;
        };
        // Preview image, Device Guide and selection handles live inside the
        // preview panel; clip them there so a layer handle/rotation knob near
        // the edge cannot paint over the header, inspector or status bar.
        paint.save();
        paint.clip_rect(area);
        let (cw, ch, selected) = {
            let s = self.shared.borrow();
            let (cw, ch) = canvas_dims(&s.project);
            (cw, ch, s.selected)
        };
        let img = preview_image_rect(area, cw, ch);
        if self.preview_ready {
            paint.draw_image(PREVIEW_TEX, img, None, Paint::solid(IColor::WHITE));
        } else {
            paint.draw_text(
                "Rendering preview…",
                Vec2::new(img.center().x, img.center().y),
                design::FONT_BODY,
                TextAlign::Center,
                Paint::solid(self.theme.palette().muted),
            );
        }

        // Device Guide overlay: dim everything outside the device's visible
        // region, dashed frame, and a size/aspect label. Preview-only — it is
        // never part of the exported image and never resizes the canvas.
        let guide_info = {
            let s = self.shared.borrow();
            guide_rect_norm(&s.project, &s.guide)
        };
        if let Some((name, dw, dh, r)) = guide_info {
            let gx0 = img.left() + r.origin.x * img.size.width;
            let gy0 = img.top() + r.origin.y * img.size.height;
            let gx1 = gx0 + r.size.width * img.size.width;
            let gy1 = gy0 + r.size.height * img.size.height;
            let vw = (r.size.width * cw).round() as i64;
            let vh = (r.size.height * ch).round() as i64;
            let dim = design::OVERLAY_DIM;
            paint.save();
            paint.clip_rect(img);
            // Dim outside strips (clamped to the preview image).
            let (il, it, ir, ib) = (img.left(), img.top(), img.right(), img.bottom());
            if gy0 > it {
                paint.fill_rect(
                    Rect::from_min_max(Vec2::new(il, it), Vec2::new(ir, gy0.min(ib))),
                    dim,
                );
            }
            if gy1 < ib {
                paint.fill_rect(
                    Rect::from_min_max(Vec2::new(il, gy1.max(it)), Vec2::new(ir, ib)),
                    dim,
                );
            }
            let mid_t = gy0.max(it);
            let mid_b = gy1.min(ib);
            if mid_b > mid_t {
                if gx0 > il {
                    paint.fill_rect(
                        Rect::from_min_max(Vec2::new(il, mid_t), Vec2::new(gx0.min(ir), mid_b)),
                        dim,
                    );
                }
                if gx1 < ir {
                    paint.fill_rect(
                        Rect::from_min_max(Vec2::new(gx1.max(il), mid_t), Vec2::new(ir, mid_b)),
                        dim,
                    );
                }
            }
            // Dashed reference frame.
            let line = design::OVERLAY_LINE;
            dashed_line(paint, Vec2::new(gx0, gy0), Vec2::new(gx1, gy0), line, 1.2);
            dashed_line(paint, Vec2::new(gx1, gy0), Vec2::new(gx1, gy1), line, 1.2);
            dashed_line(paint, Vec2::new(gx1, gy1), Vec2::new(gx0, gy1), line, 1.2);
            dashed_line(paint, Vec2::new(gx0, gy1), Vec2::new(gx0, gy0), line, 1.2);
            paint.restore();

            // Label pill at the top-left of the preview image.
            let label = format!(
                "{name} · {dw}×{dh} px · visible {vw}×{vh} px ({:.2}:1)",
                dw as f32 / dh.max(1) as f32
            );
            let font_size = design::FONT_CAPTION;
            let text_w = ctx
                .service::<Rc<dyn TextMeasurer>>()
                .map(|m| m.measure_run(&label, font_size))
                .unwrap_or(label.chars().count() as f32 * 6.2);
            // Label pill is horizontally centered on the preview image.
            let lx = (img.center().x - text_w * 0.5)
                .max(img.left() + 6.0)
                .min((img.right() - text_w - 6.0).max(img.left() + 6.0));
            let ly = img.top() + 8.0;
            paint.fill_rounded_rect(
                Rect::from_min_size(Vec2::new(lx - 4.0, ly - 3.0), Size::new(text_w + 8.0, 17.0)),
                4.0,
                design::OVERLAY_BADGE_BG,
            );
            paint.draw_text(
                label,
                Vec2::new(lx, ly + 10.0),
                font_size,
                TextAlign::Left,
                Paint::solid(design::OVERLAY_TEXT),
            );
        }
        let selected_is_bg = self
            .shared
            .borrow()
            .project
            .layers
            .get(selected)
            .map(|l| l.is_background())
            .unwrap_or(true);
        if !selected_is_bg {
            if let Some(comp) = self.compositor.as_ref() {
                if let Some(quad) = geometry_for_layer(&comp.last_geometries, selected) {
                    let sq: Vec<Vec2> =
                        quad.iter().map(|p| Self::norm_to_screen(img, *p)).collect();
                    let accent = self.theme.palette().accent;
                    for i in 0..4 {
                        paint.draw_line(sq[i], sq[(i + 1) % 4], 1.5, accent);
                    }
                    for c in &sq {
                        let handle = Rect::from_min_size(
                            Vec2::new(c.x - 4.5, c.y - 4.5),
                            Size::new(9.0, 9.0),
                        );
                        paint.fill_rect(handle, IColor::WHITE);
                        paint.stroke_rect(handle, 1.5, accent);
                    }
                    let mid = Vec2::new((sq[0].x + sq[1].x) * 0.5, (sq[0].y + sq[1].y) * 0.5);
                    let center = Vec2::new((sq[0].x + sq[2].x) * 0.5, (sq[0].y + sq[2].y) * 0.5);
                    let mut dir = Vec2::new(mid.x - center.x, mid.y - center.y);
                    let len = (dir.x * dir.x + dir.y * dir.y).sqrt();
                    if len > 0.01 {
                        dir = Vec2::new(dir.x / len, dir.y / len);
                    }
                    let rot_pt = Vec2::new(mid.x + dir.x * 26.0, mid.y + dir.y * 26.0);
                    paint.draw_line(mid, rot_pt, 1.5, accent);
                    paint.fill_circle(rot_pt, 5.0, accent);
                }
            }
        }
        paint.stroke_rect(img, 1.0, design::OVERLAY_BORDER);
        paint.restore();
        self.overlays.paint(paint);
    }

    fn needs_frame(&self) -> bool {
        // Keep frames (and compositor ping replies) flowing while a worker
        // thread's file chooser is open.
        #[cfg(target_os = "linux")]
        if self.pending_dialog.is_some() {
            return true;
        }
        if self.page == Page::Home {
            return !self.thumbnails_uploaded || self.shared.borrow().ui_dirty;
        }
        if self.refine_at.is_some() || self.overlays.is_animating() {
            return true;
        }
        let s = self.shared.borrow();
        s.playing
            || s.render_dirty
            || s.ui_dirty
            || s.context_menu.is_some()
            || s.menu_action.is_some()
    }
}

/// Header/toolbar host: launches the GUI event loop.
pub fn run(project: Project, start_home: bool) {
    let size = (1280.0, 720.0);
    App::new(AppConfig {
        title: "Wallpaper Studio".into(),
        size,
        ..Default::default()
    })
    .plugin(WinitPlugin::new(WindowConfig {
        title: "Wallpaper Studio".into(),
        size,
        titlebar: TitlebarMode::Native,
        ime: true,
    }))
    .plugin(WgpuPlugin::new(GpuConfig {
        font: FontConfig::default(),
        ..Default::default()
    }))
    .plugin(PointerPlugin)
    .plugin(KeyboardPlugin)
    .plugin(ImePlugin)
    .plugin(TextMeasurePlugin)
    .plugin(ClipboardPlugin)
    .logic(StudioApp::new_with_page(
        project,
        if start_home { Page::Home } else { Page::Editor },
    ))
    .build()
    .run();
}

#[cfg(test)]
mod tests {
    use super::*;
    use igui_core::ViewportSize;

    #[test]
    fn main_layout_has_header_preview_inspector_and_status() {
        let theme = design::theme(Mode::Dark);
        let shared = Rc::new(RefCell::new(Shared::new(Project::showcase())));
        let (mut tree, mut built) = build_ui(theme, &shared, ScrollViewState::new());
        let viewport = ViewportSize::new(Size::new(1280.0, 708.0));
        igui_ui::layout(&mut tree, viewport);
        tree.update();
        if built.scroll.sync(&mut tree) {
            igui_ui::layout(&mut tree, viewport);
        }
        let preview = tree
            .data::<Control>(built.preview_slot.get().expect("preview mounted"))
            .unwrap()
            .data
            .rect;
        assert_eq!(
            preview.size.width,
            1280.0 - INSPECTOR_W,
            "preview takes viewport minus the inspector"
        );
        assert_eq!(preview.left(), 0.0);
        assert!(
            preview.top() > 30.0,
            "preview starts below the header, got {:?}",
            preview
        );
        assert!(
            preview.size.height > 500.0,
            "preview fills most of the window"
        );
        let status = tree
            .data::<Control>(built.status_slot.get().expect("status mounted"))
            .unwrap()
            .data
            .rect;
        assert!(
            status.top() > preview.bottom(),
            "status sits below the preview"
        );
        assert!(
            built.bindings.len() >= 2,
            "background color inputs are bound"
        );
        // Clicking the preview area must fall through the UI so the editor can
        // select/drag layers there.
        let center = preview.center();
        let event = InputEvent::PointerDown {
            position: center,
            button: igui_core::PointerButton::Left,
        };
        assert_eq!(
            igui_ui::route_input(&mut tree, &event),
            igui_core::EventResult::Ignored,
            "preview area passes pointer input through to the editor"
        );
    }

    #[test]
    fn shared_actions_mutate_the_project() {
        let shared = Rc::new(RefCell::new(Shared::new(Project::showcase())));
        let before = normalize_background_shader(
            &shared
                .borrow()
                .project
                .background_layer()
                .unwrap()
                .shader_path,
        );
        shift_bg_shader(&shared, 1);
        let after = normalize_background_shader(
            &shared
                .borrow()
                .project
                .background_layer()
                .unwrap()
                .shader_path,
        );
        assert_ne!(before, after);
        assert!(shared.borrow().ui_dirty);
        // canvas cycling
        let w0 = shared.borrow().project.canvas.width;
        shift_canvas(&shared, w0, 2160, 1);
        assert_ne!(shared.borrow().project.canvas.width, w0);
        // text target application
        let mut s = Shared::new(Project::showcase());
        assert!(apply_text_target(
            &mut s,
            &TextTarget::BgColorA(0),
            "#ff0000"
        ));
        assert_eq!(s.project.layers[0].color_a.to_hex(), "#ff0000ff");
        assert!(!apply_text_target(
            &mut s,
            &TextTarget::BgColorA(0),
            "not-a-color"
        ));
        // Picker state follows hex edits and applies colours to the project.
        s.picker = Some(PickerState {
            target: ColorTarget::BgA(0),
            hsva: Hsva::from_color(ic_from_wc(s.project.layers[0].color_a)),
        });
        let _ = apply_text_target(&mut s, &TextTarget::BgColorA(0), "#00ff00");
        let picker = s.picker.as_ref().unwrap();
        assert!(
            (picker.hsva.h - 120.0).abs() < 1.0,
            "hex edit updates picker hue: {}",
            picker.hsva.h
        );
        assert!(apply_color_target(
            &mut s.project,
            &ColorTarget::BgB(0),
            WColor::from_hex("#3366cc").unwrap()
        ));
        assert_eq!(s.project.layers[0].color_b.to_hex(), "#3366ccff");
    }

    #[test]
    fn layer_context_actions_reorder_duplicate_and_delete() {
        let theme = design::theme(Mode::Dark);
        let shared = Rc::new(RefCell::new(Shared::new(Project::showcase())));
        // [bg, title(1), subtitle(2)]
        let n = shared.borrow().project.layers.len();
        assert_eq!(n, 3);
        apply_layer_action(&shared, LayerAction::BringForward, 1);
        assert_eq!(shared.borrow().selected, 2);
        assert!(shared.borrow().project.layers[2]
            .text
            .starts_with("WALLPAPER"));
        apply_layer_action(&shared, LayerAction::SendBackward, 2);
        assert!(shared.borrow().project.layers[1]
            .text
            .starts_with("WALLPAPER"));
        apply_layer_action(&shared, LayerAction::SendToBack, 1);
        assert_eq!(shared.borrow().selected, 1, "background stays at index 0");
        assert!(shared.borrow().project.layers[1]
            .text
            .starts_with("WALLPAPER"));
        apply_layer_action(&shared, LayerAction::BringToFront, 1);
        assert_eq!(
            shared.borrow().selected,
            shared.borrow().project.layers.len() - 1
        );
        // Duplicate
        let before = shared.borrow().project.layers.len();
        apply_layer_action(&shared, LayerAction::Duplicate, 1);
        assert_eq!(shared.borrow().project.layers.len(), before + 1);
        // Delete
        apply_layer_action(&shared, LayerAction::Delete, 1);
        assert_eq!(shared.borrow().project.layers.len(), before);
        // Background refuses every action
        let before = shared.borrow().project.layers.len();
        apply_layer_action(&shared, LayerAction::Delete, 0);
        apply_layer_action(&shared, LayerAction::BringForward, 0);
        assert_eq!(shared.borrow().project.layers.len(), before);
        assert!(shared.borrow().project.layers[0].is_background());

        // Right-clicking a layer row records a context-menu request.
        let (mut tree, mut built) = build_ui(theme, &shared, ScrollViewState::new());
        let viewport = ViewportSize::new(Size::new(1280.0, 708.0));
        igui_ui::layout(&mut tree, viewport);
        tree.update();
        if built.scroll.sync(&mut tree) {
            igui_ui::layout(&mut tree, viewport);
        }
        let mut row_rect = None;
        for id in tree.iter().collect::<Vec<_>>() {
            if let Some(c) = tree.data::<Control>(id) {
                if c.content
                    .as_ref()
                    .and_then(|content| content.as_text())
                    .map(|t| t.starts_with("Text · "))
                    .unwrap_or(false)
                {
                    row_rect = Some(c.data.rect);
                    break;
                }
            }
        }
        let rect = row_rect.expect("a text layer row exists");
        let _ = igui_ui::route_input(
            &mut tree,
            &InputEvent::PointerDown {
                position: rect.center(),
                button: igui_core::PointerButton::Right,
            },
        );
        assert!(
            shared.borrow().context_menu.is_some(),
            "right click requests a context menu"
        );
        let _ = built;
    }

    #[test]
    fn menu_action_deleting_text_layer_does_not_panic() {
        let shared = Rc::new(RefCell::new(Shared::new(Project::showcase())));
        assert_eq!(shared.borrow().project.layers[1].kind, "text");
        shared.borrow_mut().menu_action = Some((LayerAction::Delete, 1));
        assert!(drain_menu_action(&shared));
        let s = shared.borrow();
        assert_eq!(s.project.layers.len(), 2);
        assert_eq!(s.selected, 1);
        assert!(s.project.layers[1].text.starts_with("PROCEDURAL"));
    }

    #[test]
    fn header_buttons_wire_requests() {
        let theme = design::theme(Mode::Dark);
        let shared = Rc::new(RefCell::new(Shared::new(Project::showcase())));
        let (mut tree, mut built) = build_ui(theme, &shared, ScrollViewState::new());
        let viewport = ViewportSize::new(Size::new(1280.0, 708.0));
        igui_ui::layout(&mut tree, viewport);
        tree.update();
        if built.scroll.sync(&mut tree) {
            igui_ui::layout(&mut tree, viewport);
        }
        fn find_text(tree: &SceneTree, text: &str) -> Option<Rect> {
            for id in tree.iter().collect::<Vec<_>>() {
                if let Some(c) = tree.data::<Control>(id) {
                    if c.content.as_ref().and_then(|content| content.as_text()) == Some(text) {
                        return Some(c.data.rect);
                    }
                }
            }
            None
        }
        for (label, expect) in [
            ("Wallpaper", "set"),
            ("PNG", "export"),
            ("Open", "open"),
            ("Random", "random"),
            ("New", "new"),
        ] {
            let rect =
                find_text(&tree, label).unwrap_or_else(|| panic!("button label {label} found"));
            let center = rect.center();
            let _ = igui_ui::route_input(
                &mut tree,
                &InputEvent::PointerDown {
                    position: center,
                    button: igui_core::PointerButton::Left,
                },
            );
            let _ = igui_ui::route_input(
                &mut tree,
                &InputEvent::PointerUp {
                    position: center,
                    button: igui_core::PointerButton::Left,
                },
            );
            let pending = shared.borrow_mut().pending.take();
            let ok = match expect {
                "set" => matches!(pending, Some(Request::SetWallpaper)),
                "export" => matches!(pending, Some(Request::Export(true))),
                "open" => matches!(pending, Some(Request::Open)),
                "random" => matches!(pending, Some(Request::Random)),
                "new" => matches!(pending, Some(Request::New)),
                _ => false,
            };
            assert!(ok, "clicking {label} issued the expected request");
        }
    }

    #[test]
    fn device_guide_keeps_canvas_and_computes_cover_region() {
        let mut s = Shared::new(Project::showcase());
        s.project.canvas.width = 3840;
        s.project.canvas.height = 2160;
        s.guide.preset = "custom".into();
        s.guide.custom_w = 2560;
        s.guide.custom_h = 1600;
        s.guide.fit_canvas = true;
        let (name, dw, dh, r) = guide_rect_norm(&s.project, &s.guide).unwrap();
        assert_eq!(name, "Custom");
        assert_eq!((dw, dh), (2560, 1600));
        // 16:10 contained in 16:9: full height, centered horizontally.
        assert!((r.size.height - 1.0).abs() < 1e-5);
        assert!((r.size.width - 0.9).abs() < 1e-5);
        assert!((r.origin.x - 0.05).abs() < 1e-5);
        assert_eq!(
            s.project.canvas.width, 3840,
            "guide never mutates the canvas"
        );
        // Fit off: 1:1 device pixels centered in the canvas.
        s.guide.fit_canvas = false;
        let (_, _, _, r) = guide_rect_norm(&s.project, &s.guide).unwrap();
        assert!((r.size.width - 2560.0 / 3840.0).abs() < 1e-5);
        assert!((r.origin.x - (0.5 - 2560.0 / 7680.0)).abs() < 1e-5);
        // Editing guide width switches to Custom.
        let mut ch = Shared::new(Project::showcase());
        ch.guide.preset = "16:9".into();
        assert!(apply_text_target(&mut ch, &TextTarget::GuideW, "2560"));
        assert_eq!(ch.guide.preset, "custom");
        assert_eq!(ch.guide.custom_w, 2560);
    }

    #[test]
    fn undo_redo_restores_project_and_new_edit_clears_redo() {
        let mut s = Shared::new(Project::showcase());
        s.project.layers[1].text = "EDIT 1".into();
        s.sync_history(false);
        s.project.layers[1].text = "EDIT 2".into();
        s.sync_history(false);

        assert!(s.undo());
        assert_eq!(s.project.layers[1].text, "EDIT 1");
        assert_eq!(s.status, "Undo");
        assert!(s.undo());
        assert_eq!(s.project.layers[1].text, "WALLPAPER\nSTUDIO");
        assert!(!s.undo(), "nothing left to undo");

        assert!(s.redo());
        assert_eq!(s.project.layers[1].text, "EDIT 1");
        assert_eq!(s.status, "Redo");

        // A new edit clears the redo stack.
        s.project.layers[1].text = "EDIT 3".into();
        s.sync_history(false);
        assert!(!s.redo());
        assert!(s.undo());
        assert_eq!(s.project.layers[1].text, "EDIT 1");
    }

    #[test]
    fn continuous_pointer_gesture_coalesces_into_one_undo_step() {
        let mut s = Shared::new(Project::showcase());
        s.pointer_down = true;
        for i in 0..5 {
            s.project.layers[1].position.x = 0.1 * (i + 1) as f32;
            s.sync_history(false);
        }
        // Pointer release plus one last move in the same frame.
        s.pointer_down = false;
        s.end_gesture = true;
        s.project.layers[1].position.x = 0.9;
        s.sync_history(false);

        assert!(s.undo());
        assert_eq!(s.project.layers[1].position.x, 0.5);
        assert!(!s.undo(), "whole gesture is a single undo step");
    }

    #[test]
    fn typing_coalesces_and_pause_starts_new_step() {
        let mut s = Shared::new(Project::showcase());
        s.project.layers[1].text = "A".into();
        s.sync_history(true);
        s.project.layers[1].text = "AB".into();
        s.sync_history(true);
        // Simulate an idle pause longer than the text merge timeout.
        s.text_merge_until = Some(Instant::now() - std::time::Duration::from_millis(1));
        s.project.layers[1].text = "ABC".into();
        s.sync_history(false);

        assert!(s.undo());
        assert_eq!(s.project.layers[1].text, "AB");
        assert!(s.undo());
        assert_eq!(s.project.layers[1].text, "WALLPAPER\nSTUDIO");
    }

    #[test]
    fn discrete_actions_are_separate_undo_steps() {
        let shared = Rc::new(RefCell::new(Shared::new(Project::showcase())));
        let start = shared
            .borrow()
            .project
            .background_layer()
            .unwrap()
            .shader_path
            .clone();
        shift_bg_shader(&shared, 1);
        shared.borrow_mut().sync_history(false);
        let after_one = shared
            .borrow()
            .project
            .background_layer()
            .unwrap()
            .shader_path
            .clone();
        shift_bg_shader(&shared, 1);
        shared.borrow_mut().sync_history(false);
        let after_two = shared
            .borrow()
            .project
            .background_layer()
            .unwrap()
            .shader_path
            .clone();
        assert_ne!(start, after_one);
        assert_ne!(after_one, after_two);

        {
            let mut s = shared.borrow_mut();
            assert!(s.undo());
            assert_eq!(s.project.background_layer().unwrap().shader_path, after_one);
            assert!(s.undo());
            assert_eq!(s.project.background_layer().unwrap().shader_path, start);
        }
    }

    #[test]
    fn layer_actions_round_trip_through_undo_and_clamp_selection() {
        let shared = Rc::new(RefCell::new(Shared::new(Project::showcase())));
        let before = shared.borrow().project.layers.len();
        apply_layer_action(&shared, LayerAction::Delete, 2);
        shared.borrow_mut().sync_history(false);
        assert_eq!(shared.borrow().project.layers.len(), before - 1);
        {
            let mut s = shared.borrow_mut();
            s.selected = 1;
            assert!(s.undo());
            assert_eq!(s.project.layers.len(), before);
            assert!(s.selected < s.project.layers.len());
        }
    }

    #[test]
    fn suppressed_changes_do_not_create_undo_steps() {
        let mut s = Shared::new(Project::showcase());
        // Non-user change (e.g. device info refresh) on a clean project.
        s.project.layers[1].text = "DEVICE".into();
        s.suppress_history();
        s.sync_history(false);
        assert!(!s.undo());

        // User edit followed by a suppressed change: undo restores the pre-edit state.
        let mut s = Shared::new(Project::showcase());
        s.project.layers[1].text = "USER".into();
        s.sync_history(false);
        s.project.layers[1].text = "DEVICE".into();
        s.suppress_history();
        s.sync_history(false);
        assert!(s.undo());
        assert_eq!(s.project.layers[1].text, "WALLPAPER\nSTUDIO");
    }

    #[test]
    fn sync_theme_applies_light_and_dark_mode() {
        let mut app = StudioApp::new_with_page(Project::showcase(), Page::Editor);
        assert_eq!(app.theme.mode(), Mode::Dark);
        app.shared.borrow_mut().mode = Mode::Light;
        app.sync_theme();
        assert_eq!(app.theme.mode(), Mode::Light);
        assert!(app.shared.borrow().ui_dirty);
        app.rebuild_ui(None, None);
        assert_eq!(app.theme.mode(), Mode::Light);
        // Switching back to Dark also rebuilds cleanly.
        app.shared.borrow_mut().mode = Mode::Dark;
        app.sync_theme();
        assert_eq!(app.theme.mode(), Mode::Dark);
        app.rebuild_ui(None, None);
    }

    #[test]
    fn both_themes_build_home_and_editor_layouts() {
        let viewport = ViewportSize::new(Size::new(1280.0, 708.0));
        for mode in [Mode::Light, Mode::Dark] {
            let theme = design::theme(mode);
            let shared = Rc::new(RefCell::new(Shared::new(Project::showcase())));
            // Editor layout
            let (mut tree, mut built) = build_ui(theme, &shared, ScrollViewState::new());
            igui_ui::layout(&mut tree, viewport);
            tree.update();
            if built.scroll.sync(&mut tree) {
                igui_ui::layout(&mut tree, viewport);
                tree.update();
            }
            assert!(
                tree.data::<Control>(built.preview_slot.get().unwrap())
                    .map(|c| c.data.rect.size.height > 400.0)
                    .unwrap_or(false),
                "{mode:?} editor preview laid out"
            );
            // Home layout
            let (mut tree, mut home) = build_home_ui(theme, &shared, ScrollViewState::new());
            igui_ui::layout(&mut tree, viewport);
            tree.update();
            if home.scroll.sync(&mut tree) {
                igui_ui::layout(&mut tree, viewport);
                tree.update();
            }
            assert!(
                home.scroll.content_height() > viewport.logical_size().height,
                "{mode:?} gallery scrolls"
            );
        }
    }

    #[test]
    fn gallery_thumb_filename_is_stable_and_content_addressed() {
        let a = gallery_thumb_filename("aurora", "{}\n");
        let b = gallery_thumb_filename("aurora", "{}\n");
        let c = gallery_thumb_filename("aurora", "{}\n\n");
        let d = gallery_thumb_filename("grid", "{}\n");
        assert_eq!(a, b);
        assert_ne!(a, c, "source changes must change the cache key");
        assert_ne!(a, d, "preset id is part of the filename");
        assert!(a.starts_with("aurora-") && a.ends_with(".png"));
    }

    #[test]
    fn gallery_thumbnail_clip_stays_inside_scroll_viewport() {
        let card = Rect::from_min_size(Vec2::new(16.0, -120.0), Size::new(408.0, 246.0));
        let viewport = Rect::from_min_size(Vec2::new(0.0, 60.0), Size::new(1280.0, 648.0));
        // Scrolled above the viewport: clip to the visible portion, not the card.
        let clip = clipped_rect(Some(viewport), card).expect("visible part");
        assert_eq!(clip.top(), 60.0);
        assert_eq!(clip.bottom(), card.bottom());
        // Inside the viewport: full card rect.
        let inside = Rect::from_min_size(Vec2::new(16.0, 100.0), Size::new(408.0, 200.0));
        assert_eq!(clipped_rect(Some(viewport), inside), Some(inside));
        // Fully scrolled out: nothing drawn.
        let outside = Rect::from_min_size(Vec2::new(16.0, -300.0), Size::new(408.0, 200.0));
        assert!(clipped_rect(Some(viewport), outside).is_none());
        // No inherited clip: own rect.
        assert_eq!(clipped_rect(None, card), Some(card));
    }

    #[test]
    fn gallery_cover_source_crops_to_target_aspect() {
        // Target wider than 16:9: crop the top/bottom of the thumbnail.
        let wide = gallery_cover_source(384.0, 180.0).unwrap();
        assert_eq!(wide.size.width, GALLERY_W as f32);
        assert!(wide.size.height < GALLERY_H as f32);
        assert!((wide.origin.y - (GALLERY_H as f32 - wide.size.height) * 0.5).abs() < 1e-3);
        // Target taller than 16:9: crop the left/right.
        let tall = gallery_cover_source(200.0, 190.0).unwrap();
        assert_eq!(tall.size.height, GALLERY_H as f32);
        assert!(tall.size.width < GALLERY_W as f32);
        assert!((tall.origin.x - (GALLERY_W as f32 - tall.size.width) * 0.5).abs() < 1e-3);
        // Degenerate sizes are skipped.
        assert!(gallery_cover_source(0.0, 100.0).is_none());
    }

    #[test]
    fn home_gallery_lists_library_presets_and_click_opens_one() {
        let theme = design::theme(Mode::Dark);
        let shared = Rc::new(RefCell::new(Shared::new(Project::showcase())));
        let (mut tree, mut built) = build_home_ui(theme, &shared, ScrollViewState::new());
        let viewport = ViewportSize::new(Size::new(1280.0, 708.0));
        igui_ui::layout(&mut tree, viewport);
        tree.update();
        if built.scroll.sync(&mut tree) {
            igui_ui::layout(&mut tree, viewport);
            tree.update();
        }
        let labels: Vec<String> = wp_core::presets::library_presets()
            .iter()
            .map(|p| p.label.to_string())
            .collect();
        let mut found: std::collections::BTreeSet<String> = Default::default();
        let mut first_card_rect: Option<Rect> = None;
        for id in tree.iter().collect::<Vec<_>>() {
            if let Some(c) = tree.data::<Control>(id) {
                if let Some(text) = c.content.as_ref().and_then(|content| content.as_text()) {
                    let text = text.to_string();
                    if labels.contains(&text) {
                        if text == labels[0] {
                            first_card_rect = Some(c.data.rect);
                        }
                        found.insert(text);
                    }
                }
            }
        }
        assert_eq!(
            found.len(),
            labels.len(),
            "every library preset should appear in the gallery: missing {:?}",
            labels
                .iter()
                .filter(|l| !found.contains(*l))
                .collect::<Vec<_>>()
        );
        // The gallery is taller than the viewport and scrolls.
        assert!(built.scroll.content_height() > viewport.logical_size().height);
        assert!(built.scroll.max_offset() > 0.0);

        // Clicking the first card queues loading its preset.
        let rect = first_card_rect.expect("first card label");
        let center = rect.center();
        let down = InputEvent::PointerDown {
            position: center,
            button: PointerButton::Left,
        };
        let up = InputEvent::PointerUp {
            position: center,
            button: PointerButton::Left,
        };
        let _ = igui_ui::route_input(&mut tree, &down);
        let _ = igui_ui::route_input(&mut tree, &up);
        let pending = shared.borrow_mut().pending.take();
        assert!(
            matches!(pending, Some(Request::Preset("aurora"))),
            "expected Aurora preset request, got {pending:?}"
        );
    }

    #[test]
    fn scrolled_gallery_cards_do_not_capture_clicks_outside_viewport() {
        let theme = design::theme(Mode::Dark);
        let shared = Rc::new(RefCell::new(Shared::new(Project::showcase())));
        let scroll = ScrollViewState::new();
        let (mut tree, mut built) = build_home_ui(theme, &shared, scroll.clone());
        let viewport = ViewportSize::new(Size::new(1280.0, 708.0));
        igui_ui::layout(&mut tree, viewport);
        tree.update();
        if built.scroll.sync(&mut tree) {
            igui_ui::layout(&mut tree, viewport);
            tree.update();
        }
        // Scroll so the first row of cards lies partly above the scroll viewport.
        built.scroll.scroll_to(200.0);
        igui_ui::layout(&mut tree, viewport);
        if built.scroll.sync(&mut tree) {
            igui_ui::layout(&mut tree, viewport);
            tree.update();
        }
        // This point is in the top bar / hint area (y=20) but geometrically
        // inside a scrolled-out card's rect if clipping were ignored.
        let p = Vec2::new(120.0, 20.0);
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
        let pending = shared.borrow_mut().pending.take();
        assert!(
            !matches!(pending, Some(Request::Preset(_))),
            "clipped-out gallery card must not receive clicks: {pending:?}"
        );
    }

    #[test]
    fn preview_image_rect_stays_inside_preview_area() {
        let area = Rect::from_min_size(Vec2::new(0.0, 36.0), Size::new(936.0, 660.0));
        for (cw, ch) in [(3840.0, 2160.0), (1080.0, 1920.0), (1000.0, 1000.0)] {
            let img = preview_image_rect(area, cw, ch);
            assert!(area.contains_rect(img), "img {img:?} inside {area:?}");
        }
    }

    #[test]
    fn home_and_editor_pages_switch_through_requests() {
        let mut app = StudioApp::new_with_page(Project::showcase(), Page::Home);
        app.shared.borrow_mut().pending = Some(Request::Preset("dots-2"));
        app.handle_requests();
        assert_eq!(app.page, Page::Editor);
        {
            let s = app.shared.borrow();
            assert_eq!(s.project.layers.len(), 1);
            assert_eq!(
                normalize_background_shader(&s.project.layers[0].shader_path),
                "dots"
            );
            assert!(s.status.contains("Dots Fine"), "status: {}", s.status);
        }
        app.shared.borrow_mut().pending = Some(Request::Home);
        app.handle_requests();
        assert_eq!(app.page, Page::Home);
        {
            let s = app.shared.borrow();
            assert!(!s.playing);
            assert!(s.ui_dirty);
        }
        // New / Random from Home also land in the editor.
        app.shared.borrow_mut().pending = Some(Request::New);
        app.handle_requests();
        assert_eq!(app.page, Page::Editor);
        assert_eq!(app.shared.borrow().project.layers.len(), 1);
    }

    #[test]
    fn save_default_filename_includes_background_shader() {
        let mut p = Project::showcase();
        assert_eq!(default_save_filename(&p), "wallpaper-aurora.json");
        p.layers[0].shader_path = "res://shaders/dots.gdshader".into();
        assert_eq!(default_save_filename(&p), "wallpaper-dots.json");
        p.layers[0].shader_path = "unknown.gdshader".into();
        assert_eq!(default_save_filename(&p), "wallpaper-gradient.json");
        p.layers.clear();
        assert_eq!(default_save_filename(&p), "wallpaper-gradient.json");
    }

    #[test]
    fn new_and_random_requests_replace_the_project() {
        let mut app = StudioApp::new(Project::showcase());
        {
            let mut s = app.shared.borrow_mut();
            s.selected = 2;
            s.pending = Some(Request::New);
        }
        app.handle_requests();
        {
            let s = app.shared.borrow();
            assert_eq!(s.project.layers.len(), 1);
            assert!(s.project.layers[0].is_background());
            assert_eq!(s.selected, 0);
            assert!(s.project.effects.is_empty());
            assert!(s.ui_dirty && s.render_dirty);
            assert_eq!(s.status, "New empty project");
        }
        // Random keeps the current canvas and produces a registered background.
        {
            let mut s = app.shared.borrow_mut();
            s.project.canvas.width = 2560;
            s.project.canvas.height = 1440;
            s.pending = Some(Request::Random);
        }
        app.handle_requests();
        {
            let s = app.shared.borrow();
            assert!(!s.project.layers.is_empty());
            assert_eq!(s.project.background_index(), Some(0));
            assert_eq!(
                (s.project.canvas.width, s.project.canvas.height),
                (2560, 1440)
            );
            let bg = s.project.background_layer().unwrap();
            let id = normalize_background_shader(&bg.shader_path);
            assert!(background_shaders().iter().any(|d| d.id == id));
            assert!(s.status.starts_with("Random background:"));
            assert_eq!(s.selected, 0);
        }
    }

    #[test]
    fn text_layer_inspector_scrolls_to_anchor_at_the_bottom() {
        let theme = design::theme(Mode::Dark);
        let shared = Rc::new(RefCell::new(Shared::new(Project::showcase())));
        let scroll = ScrollViewState::new();
        let viewport = ViewportSize::new(Size::new(1280.0, 708.0));

        // First build: background layer selected (short inspector).
        let (mut tree, mut built) = build_ui(theme, &shared, scroll.clone());
        igui_ui::layout(&mut tree, viewport);
        tree.update();
        if built.scroll.sync(&mut tree) {
            igui_ui::layout(&mut tree, viewport);
            tree.update();
        }
        let bg_content_height = built.scroll.content_height();

        // Rebuild with a text layer selected (longer inspector).
        shared.borrow_mut().selected = 1;
        let prev_offset = built.scroll.offset();
        let (mut tree2, mut built2) = build_ui(theme, &shared, scroll.clone());
        built2.scroll.invalidate(&mut tree2);
        if prev_offset > 0.0 {
            built2.scroll.scroll_to(prev_offset);
        }
        igui_ui::layout(&mut tree2, viewport);
        tree2.update();
        if built2.scroll.sync(&mut tree2) {
            igui_ui::layout(&mut tree2, viewport);
            tree2.update();
        }
        let text_content_height = built2.scroll.content_height();
        assert!(
            text_content_height > bg_content_height,
            "text inspector should be taller than background inspector ({text_content_height} vs {bg_content_height})"
        );
        assert!(
            built2.scroll.max_offset() > 0.0,
            "text inspector content overflows and must scroll"
        );

        // Scroll all the way to the bottom; the bottom anchor grid must be
        // visible inside the viewport.
        let max = built2.scroll.max_offset();
        built2.scroll.scroll_to(max);
        igui_ui::layout(&mut tree2, viewport);
        if built2.scroll.sync(&mut tree2) {
            igui_ui::layout(&mut tree2, viewport);
            tree2.update();
        }
        let viewport_rect = tree2
            .data::<Control>(tree2.children(tree2.root()).unwrap()[0])
            .map(|c| c.data.rect)
            .unwrap_or(Rect::from_min_size(Vec2::ZERO, Size::new(1280.0, 708.0)));
        // Find the "Align to canvas" label and the second 3x3 grid below it.
        let mut align_label: Option<Rect> = None;
        for id in tree2.iter().collect::<Vec<_>>() {
            if let Some(c) = tree2.data::<Control>(id) {
                if c.content.as_ref().and_then(|content| content.as_text())
                    == Some("Align to canvas")
                {
                    align_label = Some(c.data.rect);
                    break;
                }
            }
        }
        let label_rect = align_label.expect("Align to canvas label exists");
        assert!(
            label_rect.top() >= 0.0 && label_rect.bottom() <= viewport_rect.size.height,
            "anchor section must be visible after scrolling to bottom: label {label_rect:?} in viewport {viewport_rect:?}"
        );
        assert!(built2.scroll.offset() >= max - 0.5, "offset reached bottom");
    }

    #[test]
    fn history_is_bounded() {
        let mut s = Shared::new(Project::showcase());
        for i in 0..(HISTORY_LIMIT + 5) {
            s.project.layers[1].font_size = 10 + i as i64;
            s.sync_history(false);
        }
        assert_eq!(s.history.undo.len(), HISTORY_LIMIT);
    }
}
