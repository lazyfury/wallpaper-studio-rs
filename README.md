# Wallpaper Studio

A macOS-first procedural wallpaper generator written in Rust: **WGSL shader
compositing** for high-resolution wallpapers plus an **[igui](https://github.com/lazyfury/igui)**
editor UI.

![Wallpaper Studio](docs/screenshot.jpg)

Rust rewrite / redesign of [lazyfury/wallpaper-studio](https://github.com/lazyfury/wallpaper-studio)
(Godot 4 + C++ GDExtension). Projects stay compatible with its `.wallpaper.json`
schema v2 format (and v1 files are migrated automatically).

## Features

- **Procedural background shaders** (WGSL): gradient (solid / linear / radial),
  mesh gradient, aurora, dots, stripes, nebula (with `time` + `brightness`).
- **Layers**
  - image / logo: PNG, JPEG, WebP, SVG (including embedded `svg_source`)
  - multi-line text: system fonts with lazy CJK fallback, custom font path,
    horizontal alignment, baseline mode
  - Device Info layer (neofetch-style, refreshed before export)
- **Transforms & fit**: normalized position, scale, rotation, pivot `anchor`,
  opacity, fit modes (`custom / fit / fill / stretch / center / keep_aspect`).
- **Per-layer shaders**: `text_outline`, `text_glow`, `text_gradient_fill`.
- **Global shaders & effects**: `post_processing` (noise / grain / vignette)
  and `duotone`.
- **Editor** (igui, compact theme, SVG icon buttons from `igui_svg`)
  - live preview, layer list, inspector with sliders
  - hex colour inputs with swatches and an inline **HSV colour picker**
    (saturation/value, hue, alpha)
  - right-click layer context menu: Bring Forward / Send Backward / Bring to
    Front / Send to Back / Duplicate / Delete Layer
  - preview interactions: click-select, drag to move, corner-drag scale,
    rotation handle
  - play/pause `time` preview (fixed 30 fps step, deterministic export)
  - presets, open/save project
- **Device Guide** (preview-only reference frame, never exported, never crops or
  resizes the canvas)
  - device presets (`This Display`, 16:9 … 5K, MacBook Air/Pro, iPad, iPhone)
  - editable device pixel size (switches to `Custom`)
  - **Fit canvas** reproduces wallpaper "cover" fit: the device's visible
    region is contained and centred inside the canvas; outside is dimmed
  - dashed frame + label with device size, visible region and aspect ratio
  - **Align to guide** makes the 3×3 alignment buttons align to the device's
    visible region instead of the canvas
- **Canvas → Display (HD)** sets the canvas to the display mode's **physical
  pixel resolution** (e.g. 2560×1664 on a 13" Retina MacBook, not 1280×832
  logical points), so exports are full-resolution wallpapers.
- **Export**: PNG / JPEG at the full canvas resolution, deterministic
  (preview and export share the same compositing pipeline).
- **macOS**: set the rendered image as the desktop wallpaper on all screens via
  `NSWorkspace` (Fill Screen options, persistent file in
  `~/Pictures/Wallpaper Studio/`, System Events fallback).

## Requirements

- macOS with a Metal-capable GPU (Apple Silicon or Intel)
- Rust 1.85+ (tested with 1.100.1) and Xcode Command Line Tools
- `igui` is fetched from GitHub at a pinned revision (`ff149c8`) — the first
  build needs network access.

## Build & run

```bash
cargo run --release -p wp_app --bin wallpaper-studio
```

The editor opens with the `showcase` preset (aurora shader + gradient text) and
the Device Guide set to `This Display`.

### CLI

```bash
# launch the editor, optionally loading a project file
cargo run --release -p wp_app --bin wallpaper-studio -- [--project file.wallpaper.json]

# render a project (or built-in preset) headlessly to PNG/JPEG
cargo run --release -p wp_app --bin wallpaper-studio -- render presets/showcase.json out.png
cargo run --release -p wp_app --bin wallpaper-studio -- render preset:showcase out.jpg --width 2560 --height 1440

# print device info text
cargo run --release -p wp_app --bin wallpaper-studio -- info

# set a macOS desktop wallpaper
cargo run --release -p wp_app --bin wallpaper-studio -- set-wallpaper out.png

# headless smoke test (presets, all background shaders, determinism, v1 migration)
cargo run --release -p wp_app --bin wallpaper-studio -- --selfcheck
```

## Editor controls

| Area | Action |
|---|---|
| Header | `Demo` / `Dark` / `Light` presets, `Open` / `Save`, `PNG` / `JPG` export, `Wallpaper` (set desktop), `Play` / `Pause` |
| Preview | Click a layer to select, drag to move, drag a corner handle to scale around the anchor, drag the top handle to rotate, right-click a layer for the layer menu |
| Layers | Click a row to select; right-click a row for Bring Forward / Send Backward / Bring to Front / Send to Back / Duplicate / Delete Layer (disabled for the background); `BG` `Text` `Logo` `Image` add buttons |
| Inspector | Canvas resolution (`Canvas → Display (HD)` physical pixels), Device Guide, layer properties / shader, background shader / type / colours / params, global shader & effects; scroll with wheel/trackpad |
| Status bar | Last status / render / export / wallpaper message |

## Workspace

```
crates/wp-core      project model (schema v2), colour, presets, shader registry, device info
crates/wp-assets    rasterization: images, SVG (resvg), text (ab_glyph + fontdb fallback)
crates/wp-render    wgpu compositor: WGSL shader library, offscreen render + readback, hit-test geometry
crates/wp-platform  macOS NSWorkspace wallpaper, physical display size
crates/wp-app       igui editor (igui_app + igui_winit + WgpuBackend), icons, widgets, CLI binary
presets/            showcase, minimal_dark (v1), minimal_light (v1)
```

### Rendering pipeline

```
Project ──► background pass (fullscreen triangle, WGSL)
        ──► layer pass (quads with affine transform, alpha blending, per-layer shader)
        ──► global pass (post_processing / duotone, samples scene texture)
        ──► RGBA8 offscreen texture
              ├─ preview: readback → WgpuBackend::update_texture → igui DrawImage
              └─ export : full-resolution readback → PNG / JPEG (or NSWorkspace wallpaper)
```

All shader parameters travel in one `Globals` uniform struct (documented at the
top of `crates/wp-render/src/shaders.wgsl`).

## Performance & energy

- **Idle is event-driven**: after the initial frames the app blocks in the winit
  event loop (`0% CPU`, `0` power in `top`, flat CPU time).
- **Preview rendering** (`cargo run --release -p wp_app --example perf`):
  showcase 1752×986 ≈ 3 ms, 900×506 ≈ 1.5 ms; nebula fast pass ≈ 9–11 ms, full
  1752×986 ≈ 31 ms.
- **Progressive preview**: heavy shaders (nebula) and playback use a 900 px pass
  immediately and refine to the preview area's physical DPI after ~110 ms idle;
  other shaders render sharp immediately.
- **Caches**
  - layer textures are keyed and checked *before* rasterization, with an LRU cap
    of 24 GPU textures
  - text font sets are cached per thread; fallback faces (CJK/symbols) load
    lazily with `ab_glyph`
  - render targets and the readback buffer are reused across frames
- **Measured**: startup CPU ≈ 0.2 s, editor RSS ≈ 220 MB; Latin-only CLI render
  ≈ 64 MB, CJK text project ≈ 100 MB.

## Testing

```bash
cargo test --workspace          # pure/UI tests, no GPU needed
cargo run --release -p wp_app --bin wallpaper-studio -- --selfcheck   # GPU smoke test
cargo run --release -p wp_app --example perf                          # render timings
cargo fmt --all -- --check
```

## Known limitations

- Emoji layers were removed (the text rasterizer does not render colour emoji
  fonts); projects containing `emoji` layers load but those layers are skipped
  with a warning.
- Text glow/outline are exact ports of the original UV-space shaders; large
  radii can produce soft echoes.
- Live wallpapers are out of scope (static export only).
- Interactive preview transfers pixels through CPU readback (only when the
  preview changes).
- Device Guide is preview-only; it is not part of exported images.

## Credits & license

- Original concept and project format: [lazyfury/wallpaper-studio](https://github.com/lazyfury/wallpaper-studio)
- UI framework: [lazyfury/igui](https://github.com/lazyfury/igui)

MIT — see [LICENSE](LICENSE).
