//! Compact Minimal Desktop UI design system: tokens and Light/Dark themes.
//!
//! Every visual constant used by the application's custom widgets, headers,
//! inspector and gallery lives here. Widgets read semantic theme colors and
//! token values instead of hardcoding colors, spacing, radii or control heights.

#![allow(dead_code)] // token scales are intentionally complete even when not every step is used yet

use std::sync::LazyLock;

use igui_core::{Color, FontWeight};
use igui_theme::{
    ControlSize, DefaultTheme, Density, Mode, Palette, Radius, TextSize, Theme, TypeScale,
};

// ---------------------------------------------------------------------------
// Spacing (4px based, compact)
// ---------------------------------------------------------------------------

pub const SPACE_2XS: f32 = 2.0;
pub const SPACE_XS: f32 = 4.0;
pub const SPACE_SM: f32 = 6.0;
pub const SPACE_MD: f32 = 8.0;
pub const SPACE_LG: f32 = 12.0;
pub const SPACE_XL: f32 = 16.0;
pub const SPACE_2XL: f32 = 24.0;
pub const SPACE_3XL: f32 = 32.0;

// ---------------------------------------------------------------------------
// Radii
// ---------------------------------------------------------------------------

pub const RADIUS_NONE: f32 = 0.0;
pub const RADIUS_XS: f32 = 2.0;
pub const RADIUS_SM: f32 = 3.0;
pub const RADIUS_MD: f32 = 4.0;
pub const RADIUS_LG: f32 = 6.0;
pub const RADIUS_XL: f32 = 8.0;

// ---------------------------------------------------------------------------
// Control dimensions (logical px)
// ---------------------------------------------------------------------------

pub const CONTROL_XS: f32 = 22.0;
pub const CONTROL_SM: f32 = 26.0;
pub const CONTROL_MD: f32 = 30.0;
pub const CONTROL_LG: f32 = 34.0;
pub const CONTROL_XL: f32 = 38.0;

pub const CONTROL_PADDING_X: f32 = 10.0;
pub const CONTROL_PADDING_Y: f32 = 5.0;
pub const ROW_HEIGHT: f32 = 28.0;

/// Compact toolbar / inspector icons.
pub const ICON_XS: f32 = 12.0;
pub const ICON_SM: f32 = 13.0;
pub const ICON_MD: f32 = 16.0;

// ---------------------------------------------------------------------------
// Typography
// ---------------------------------------------------------------------------

pub const FONT_DISPLAY: f32 = 24.0;
pub const FONT_PAGE_TITLE: f32 = 20.0;
pub const FONT_SECTION_TITLE: f32 = 16.0;
pub const FONT_SUBHEADING: f32 = 14.0;
pub const FONT_BODY: f32 = 13.0;
pub const FONT_LABEL: f32 = 12.0;
pub const FONT_CAPTION: f32 = 11.0;
pub const FONT_CODE: f32 = 12.0;

// ---------------------------------------------------------------------------
// Application layout tokens
// ---------------------------------------------------------------------------

/// Inspector / sidebar width.
pub const SIDEBAR_WIDTH: f32 = 320.0;
/// Width of the label column in inspector rows.
pub const FIELD_LABEL_WIDTH: f32 = 76.0;
/// Minimum width of text inputs in inspector rows.
pub const FIELD_INPUT_MIN_WIDTH: f32 = 150.0;
/// Minimum width of multi-line text areas in the inspector.
pub const TEXTAREA_MIN_WIDTH: f32 = 220.0;
/// Width of the value text in inspector cycle rows (prev/next).
pub const CYCLE_VALUE_WIDTH: f32 = 126.0;
/// Gallery thumbnail height in points (textures are exported at 960x540).
pub const GALLERY_THUMB_HEIGHT: f32 = 190.0;
pub const GALLERY_COLUMNS: usize = 3;
pub const GALLERY_GAP: f32 = SPACE_LG;
pub const GALLERY_PADDING: f32 = SPACE_XL;
/// Header / toolbar heights.
pub const HEADER_PADDING_X: f32 = SPACE_LG;
pub const HEADER_PADDING_Y: f32 = SPACE_XS;
pub const STATUS_PADDING_X: f32 = SPACE_LG;
pub const STATUS_PADDING_Y: f32 = SPACE_2XS;

// ---------------------------------------------------------------------------
// Fixed content overlay colors (drawn over wallpaper preview; independent of
// app theme so the reference frame stays legible on any image)
// ---------------------------------------------------------------------------

pub const OVERLAY_DIM: Color = Color::new(0.0, 0.0, 0.0, 120.0 / 255.0);
pub const OVERLAY_LINE: Color = Color::new(1.0, 1.0, 1.0, 0xD8 as f32 / 255.0);
pub const OVERLAY_BADGE_BG: Color = Color::new(0.0, 0.0, 0.0, 155.0 / 255.0);
pub const OVERLAY_TEXT: Color = Color::new(1.0, 1.0, 1.0, 0xDD as f32 / 255.0);
pub const OVERLAY_BORDER: Color = Color::new(1.0, 1.0, 1.0, 0x22 as f32 / 255.0);

// ---------------------------------------------------------------------------
// Semantic palettes
// ---------------------------------------------------------------------------

fn hex(rgb: u32) -> Color {
    Color::from_rgba8((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8, 0xFF)
}

/// Semantic color system matching the Compact Minimal Desktop UI spec.
pub fn palette(mode: Mode) -> Palette {
    match mode {
        Mode::Light => {
            let accent = hex(0x4F6BED);
            Palette {
                background: hex(0xFFFFFF),
                foreground: hex(0x202124),
                surface: hex(0xF7F7F8),
                surface_raised: hex(0xFFFFFF),
                surface_hover: hex(0xEFEFF2),
                muted: hex(0x707178),
                subtle: hex(0xA5A5AA),
                border: hex(0xE5E5E7),
                border_subtle: hex(0xEFEFF1),
                code_surface: hex(0xF1F1F3),
                accent,
                success: hex(0x16A36A),
                warning: hex(0xD99A28),
                error: hex(0xDC4545),
                info: accent,
                on_accent: Color::WHITE,
                focus_ring: accent.with_alpha(0.45),
                selection: accent.with_alpha(0.12),
            }
        }
        Mode::Dark => {
            let accent = hex(0x7189FF);
            Palette {
                background: hex(0x141414),
                foreground: hex(0xF2F2F3),
                surface: hex(0x1C1C1E),
                surface_raised: hex(0x29292C),
                surface_hover: hex(0x303034),
                muted: hex(0xA1A1AA),
                subtle: hex(0x606066),
                border: hex(0x333336),
                border_subtle: hex(0x2A2A2D),
                code_surface: hex(0x242426),
                accent,
                success: hex(0x35C98B),
                warning: hex(0xE8B44B),
                error: hex(0xF06A6A),
                info: accent,
                on_accent: Color::WHITE,
                focus_ring: accent.with_alpha(0.55),
                selection: accent.with_alpha(0.18),
            }
        }
    }
}

pub const TYPE_SCALE: TypeScale = TypeScale {
    display: FONT_DISPLAY,
    title: FONT_PAGE_TITLE,
    heading: FONT_SECTION_TITLE,
    subheading: FONT_SUBHEADING,
    body: FONT_BODY,
    small: FONT_LABEL,
    caption: FONT_CAPTION,
};

/// Compact density matching the control height tokens.
pub const DENSITY: Density = Density {
    space_scale: 1.0,
    control_height: CONTROL_MD,
    control_height_mini: CONTROL_SM,
    control_padding_x: CONTROL_PADDING_X,
    control_padding_y: CONTROL_PADDING_Y,
    row_height: ROW_HEIGHT,
    default_control: ControlSize::Regular,
};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AppTheme {
    inner: DefaultTheme,
}

impl AppTheme {
    pub fn new(mode: Mode) -> Self {
        Self {
            inner: DefaultTheme {
                mode,
                palette: palette(mode),
                density: DENSITY,
                type_scale: TYPE_SCALE,
            },
        }
    }
}

impl Theme for AppTheme {
    fn palette(&self) -> &Palette {
        self.inner.palette()
    }

    fn mode(&self) -> Mode {
        self.inner.mode()
    }

    fn density(&self) -> Density {
        self.inner.density()
    }

    fn font_size(&self, size: TextSize) -> f32 {
        self.inner.font_size(size)
    }

    fn font_weight(&self, size: TextSize) -> FontWeight {
        match size {
            TextSize::Display | TextSize::Title | TextSize::Heading | TextSize::Subheading => {
                FontWeight::SEMI_BOLD
            }
            TextSize::Small => FontWeight::MEDIUM,
            TextSize::Body | TextSize::Caption => FontWeight::NORMAL,
        }
    }

    fn radius(&self, radius: Radius) -> f32 {
        match radius {
            Radius::None => RADIUS_NONE,
            Radius::Sm | Radius::Md => RADIUS_MD,
            Radius::Lg => RADIUS_LG,
            Radius::Panel => RADIUS_XL,
            Radius::Full => 9999.0,
        }
    }
}

static THEME_LIGHT: LazyLock<AppTheme> = LazyLock::new(|| AppTheme::new(Mode::Light));
static THEME_DARK: LazyLock<AppTheme> = LazyLock::new(|| AppTheme::new(Mode::Dark));

/// Application theme for `mode` as a static trait object.
pub fn theme(mode: Mode) -> &'static dyn Theme {
    match mode {
        Mode::Light => &*THEME_LIGHT,
        Mode::Dark => &*THEME_DARK,
    }
}

pub fn toggle_mode(mode: Mode) -> Mode {
    match mode {
        Mode::Light => Mode::Dark,
        Mode::Dark => Mode::Light,
    }
}

/// Neutral backdrop behind the rendered wallpaper preview and gallery
/// thumbnails (keeps image edges visible in both themes).
pub fn preview_backdrop(theme: &dyn Theme) -> Color {
    match theme.mode() {
        Mode::Dark => hex(0x0C0D0F),
        Mode::Light => hex(0xECECEF),
    }
}

/// Checkerboard colors used behind translucent colors in the picker/swatch.
pub fn checker_colors(theme: &dyn Theme) -> (Color, Color) {
    let p = theme.palette();
    match theme.mode() {
        Mode::Dark => (p.border_subtle, p.surface_raised),
        Mode::Light => (p.border_subtle, p.border),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn contrast(a: Color, b: Color) -> f32 {
        let lum = |c: Color| {
            let f = |v: f32| {
                if v <= 0.03928 {
                    v / 12.92
                } else {
                    ((v + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * f(c.r) + 0.7152 * f(c.g) + 0.0722 * f(c.b)
        };
        let (la, lb) = (lum(a), lum(b));
        let (hi, lo) = if la > lb { (la, lb) } else { (lb, la) };
        (hi + 0.05) / (lo + 0.05)
    }

    #[test]
    fn palettes_match_the_design_spec() {
        let light = palette(Mode::Light);
        assert_eq!(light.background.to_rgba8(), [0xFF, 0xFF, 0xFF, 0xFF]);
        assert_eq!(light.surface.to_rgba8(), [0xF7, 0xF7, 0xF8, 0xFF]);
        assert_eq!(light.border.to_rgba8(), [0xE5, 0xE5, 0xE7, 0xFF]);
        assert_eq!(light.foreground.to_rgba8(), [0x20, 0x21, 0x24, 0xFF]);
        assert_eq!(light.accent.to_rgba8(), [0x4F, 0x6B, 0xED, 0xFF]);

        let dark = palette(Mode::Dark);
        assert_eq!(dark.background.to_rgba8(), [0x14, 0x14, 0x14, 0xFF]);
        assert_eq!(dark.surface.to_rgba8(), [0x1C, 0x1C, 0x1E, 0xFF]);
        assert_eq!(dark.surface_raised.to_rgba8(), [0x29, 0x29, 0x2C, 0xFF]);
        assert_eq!(dark.border.to_rgba8(), [0x33, 0x33, 0x36, 0xFF]);
        assert_eq!(dark.foreground.to_rgba8(), [0xF2, 0xF2, 0xF3, 0xFF]);
        assert_eq!(dark.accent.to_rgba8(), [0x71, 0x89, 0xFF, 0xFF]);
    }

    #[test]
    fn text_contrast_is_readable_in_both_themes() {
        for mode in [Mode::Light, Mode::Dark] {
            let p = palette(mode);
            assert!(
                contrast(p.foreground, p.background) >= 7.0,
                "{mode:?} foreground contrast"
            );
            assert!(
                contrast(p.muted, p.background) >= 4.5,
                "{mode:?} muted contrast"
            );
            assert!(
                contrast(p.error, p.background) >= 3.0,
                "{mode:?} error contrast"
            );
            assert!(contrast(p.on_accent, p.accent) >= 3.0, "{mode:?} on-accent");
        }
    }

    #[test]
    fn theme_exposes_tokens_and_toggles() {
        assert_eq!(theme(Mode::Dark).mode(), Mode::Dark);
        assert_eq!(theme(Mode::Light).mode(), Mode::Light);
        assert_eq!(toggle_mode(Mode::Dark), Mode::Light);
        assert_eq!(toggle_mode(Mode::Light), Mode::Dark);

        let dark = theme(Mode::Dark);
        assert_eq!(dark.font_size(TextSize::Title), FONT_PAGE_TITLE);
        assert_eq!(dark.font_size(TextSize::Heading), FONT_SECTION_TITLE);
        assert_eq!(dark.font_size(TextSize::Subheading), FONT_SUBHEADING);
        assert_eq!(dark.font_size(TextSize::Body), FONT_BODY);
        assert_eq!(dark.font_size(TextSize::Small), FONT_LABEL);
        assert_eq!(dark.font_size(TextSize::Caption), FONT_CAPTION);
        assert_eq!(dark.control_height(ControlSize::Regular), CONTROL_MD);
        assert_eq!(dark.control_height(ControlSize::Mini), CONTROL_SM);
        assert_eq!(dark.font_weight(TextSize::Title), FontWeight::SEMI_BOLD);
        assert_eq!(dark.font_weight(TextSize::Small), FontWeight::MEDIUM);
        assert_eq!(dark.font_weight(TextSize::Body), FontWeight::NORMAL);
        assert_eq!(dark.radius(Radius::Lg), RADIUS_LG);
        assert_eq!(dark.radius(Radius::Panel), RADIUS_XL);
    }

    #[test]
    fn spacing_and_radius_scales_are_ordered() {
        let spaces = [
            SPACE_2XS, SPACE_XS, SPACE_SM, SPACE_MD, SPACE_LG, SPACE_XL, SPACE_2XL, SPACE_3XL,
        ];
        assert!(spaces.windows(2).all(|w| w[0] < w[1]));
        let radii = [
            RADIUS_NONE,
            RADIUS_XS,
            RADIUS_SM,
            RADIUS_MD,
            RADIUS_LG,
            RADIUS_XL,
        ];
        assert!(radii.windows(2).all(|w| w[0] < w[1]));
        let controls = [CONTROL_XS, CONTROL_SM, CONTROL_MD, CONTROL_LG, CONTROL_XL];
        assert!(controls.windows(2).all(|w| w[0] < w[1]));
        assert_eq!(CONTROL_MD, 30.0);
    }

    #[test]
    fn backdrop_and_checker_adapt_to_mode() {
        assert_ne!(
            preview_backdrop(theme(Mode::Dark)).to_rgba8(),
            preview_backdrop(theme(Mode::Light)).to_rgba8()
        );
        assert_ne!(
            checker_colors(theme(Mode::Dark)),
            checker_colors(theme(Mode::Light))
        );
    }
}
