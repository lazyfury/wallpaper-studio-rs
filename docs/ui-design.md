# UI Design System & Audit

This document records the UI/design audit of Wallpaper Studio and the
Compact Minimal Desktop UI refactor (shadcn/ui + Linear + Raycast principles).

## 1. Audit (before refactor)

### Architecture boundaries

Wallpaper Studio's UI is built on the external `igui` framework (pinned git
revision). That framework already provides the infrastructure the design spec
calls for at the engine level:

- retained-mode scene tree with layout (`Flex`, `Grid`, anchors/offsets),
  clipping and scroll containers (`ScrollView`, `List`);
- centralized overlay manager (`Overlays`: menus/popovers/confirm/messages),
  modal scopes, focus + keyboard routing, pointer capture/hover/pressed states,
  and GPU-rendered draw lists (`PaintContext`, textures, SVG icons).

The application layer (`crates/wp-app`) had accumulated its own debt:

| Issue | Before |
|---|---|
| No app design-system module | `compact_theme(Mode::Dark)` used directly; all custom widgets carried their own constants |
| Dark only | Light theme existed in `igui_theme` but the app had no way to switch (the `Dark`/`Light` header buttons are *presets*, not themes) |
| Palette drift | igui defaults (`#0A0A0A` base, `#3B82F6` accent) instead of the spec palette (`#141414`, `#7189FF`, etc.) |
| Typography drift | igui default type scale (34/22/17/15/13/11.5) instead of the compact spec (20/16/14/13/12/11) |
| Hardcoded colors | Preview/thumbnail backdrop `#0c0e12`, color picker checkerboard `#606060/#3a3a3a`, swatch checkerboard `#555555/#333333` |
| Arbitrary geometry | Spacing 3/5/10/14 px, radii 5/6 px, inspector width 344 px, layer rows 22 px, icon sizes ad hoc |
| Inconsistent control metrics | Custom `IconButton` 24 px vs igui compact 24/28 vs spec 30 px default / 26 small / 22 xs |

### What was kept

- igui's layout/overlay/focus/scroll/event routing was not rewritten — it is a
  working, tested engine and the task's audit found no concrete reason to fork it.
- Functional behavior (Home gallery, editor interactions, undo/redo, export)
  is unchanged.

## 2. Implemented design system (`crates/wp-app/src/design.rs`)

### Tokens

- **Spacing (4px base)**: 2 / 4 / 6 / 8 / 12 / 16 / 24 / 32 (`SPACE_*`).
- **Radius**: 0 / 2 / 3 / 4 / 6 / 8 (`RADIUS_*`); defaults: buttons/inputs 4,
  cards 6, dialogs 8, badges 3 (pill only where semantically required).
- **Control heights**: XS 22 / SM 26 / MD 30 / LG 34 / XL 38 (`CONTROL_*`);
  default 30, inspector rows 26, pills / chevrons 22.
- **Typography**: Page title 20/600, section title 16/600, subheading 14/600,
  body 13/400, label 12/500, caption 11/400, code 12/400.
  Exposed through `Theme::font_size` / `Theme::font_weight` so every igui
  `Text` role follows automatically.
- **Layout**: sidebar width 320, field label width 76, input min width 150,
  textarea min width 220, gallery columns 3 / gap 12 / padding 16 / thumbnail
  height 190, header/status paddings.
- **Fixed content overlays**: Device Guide dim/line/badge/text/border colors are
  intentionally theme-independent so they stay legible over any wallpaper.

### Themes

`design::theme(mode)` returns a static `AppTheme` implementing `igui_theme::Theme`:

- **Dark**: background `#141414`, surface `#1C1C1E`, raised `#29292C`,
  hover `#303034`, border `#333336`, border-subtle `#2A2A2D`,
  foreground `#F2F2F3`, muted `#A1A1AA`, disabled `#606066`,
  accent `#7189FF`, success `#35C98B`, warning `#E8B44B`, error `#F06A6A`.
- **Light**: background `#FFFFFF`, surface `#F7F7F8`, raised `#FFFFFF`,
  hover `#EFEFF2`, border `#E5E5E7`, border-subtle `#EFEFF1`,
  foreground `#202124`, muted `#707178`, disabled `#A5A5AA`,
  accent `#4F6BED`, success `#16A36A`, warning `#D99A28`, error `#DC4545`.
- `accent-foreground` = white; focus ring and selection are accent-derived
  translucent tokens; `code_surface` uses the secondary surface.
- Contrast is covered by unit tests (foreground ≥ 7:1, muted ≥ 4.5:1,
  semantic colors ≥ 3:1, on-accent ≥ 3:1 in both modes).

### Theme switching

- `Shared.mode: Mode` (default Dark) is the source of truth.
- Both Home and Editor headers have a Sun/Moon toggle button; the app calls
  `StudioApp::sync_theme()` each frame, swaps `design::theme(mode)`, recreates
  the overlay manager with the new theme and rebuilds the UI.
- Widgets read only semantic theme tokens, so no widget needs mode-specific code.

## 3. Widget refactors

- **Custom `Slider`**: token height 30, caption-size label/value, radius derived
  from track height; palette-only colors.
- **Custom `IconButton`**: default height 26 (SM), spacing tokens, radius 4,
  semantic hover/pressed/primary/danger states from palette.
- **Custom `ColorPicker`**: 6 px card radius, token padding/gaps, adaptive
  checkerboard (`design::checker_colors`), tokenized bar geometry.
- **Custom `ColorSwatch`**: XS height 22, radius 4, adaptive checkerboard.
- **Headers / Home / Inspector / status bar / layer list / rows / grids**:
  all spacing, paddings, radii, control heights and icon sizes now come from
  `design` tokens; preview/thumbnail backdrops use `design::preview_backdrop`.
- **Editor header & Home top bar**: added theme toggle; app title typography
  uses the new hierarchy (Home title 16/600, editor title 14/600).
- **Clipping audit fixes**:
  - Gallery thumbnail foreground drawing intersects its card rect with the
    inherited scroll-viewport clip, so scrolled thumbnails cannot paint over the
    Home top bar/hint; verified visually and with a unit test.
  - Hit testing after scrolling does not route clicks to clipped-out cards
    (regression test added).
  - Editor preview overlays (preview image, Device Guide frame/label, selection
    border/handles/rotation knob) are now clipped to the preview panel rect, so
    a handle near the edge cannot paint over the header, inspector or status
    bar.
  - Audited all custom `PaintContext` clip/save usages in `wp-app`; overlays
    (menus) intentionally render above the tree via the Overlays layer, while
    in-tree custom painting now never overrides an inherited clip.

## 4. Validation

- Unit tests: palette equality with spec values, contrast ratios in both modes,
  token ordering, type scale/weights/control heights, theme toggle helpers,
  Light+Dark editor & Home layout tests, theme sync rebuild test, plus all
  existing UI interaction/scroll/gallery/undo tests.
- `cargo test --workspace`, `cargo clippy --workspace --all-targets`,
  `cargo fmt --check`, GPU `--selfcheck`, `perf --check` all pass.
- Manual screenshot check of the refactored Home and Editor windows.

## 5. Remaining framework-level items (upstream `igui` or future)

The design spec spans a full framework; items below are outside the app layer
or need larger infrastructure work:

1. **Built-in component radii**: igui's built-in Button/Input/Menu components
   use fixed `igui_theme::radius::*` constants directly rather than
   `Theme::radius()`, so Button radius remains 6 px (spec asks 4). Fixing this
   requires an upstream igui change (or replacing built-ins with app widgets).
2. **Control size scale**: igui exposes only Regular/Mini; XS/LG/XL need wider
   component adoption or upstream API.
3. **Overlay/focus/scroll polish**: igui provides menus/popovers, focus and
   scroll containers, but advanced pieces from the spec (submenu stacking
   rules, tooltips, toasts, modal focus traps, nested scroll propagation,
   edge auto-scroll during drag) are not all exposed by its public API yet.
4. **Accessibility**: platform accessibility tree/roles (NSAccessibility,
   AT-SPI, UIA) are not integrated; keyboard navigation and visible focus
   states come from igui only where components implement them.
5. **Animation system**: igui has motion tokens but the app does not run
   transition animations (menus/pickers open instantly); reduced-motion and
   interruption handling would be a follow-up.
6. **DPI/multi-window**: single window at fixed 1280×720; DPR is read for
   preview resolution only. Multi-window isolation and fractional scaling
   audits are future work.
