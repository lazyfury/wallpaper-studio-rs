# Shader 类型扩展调查

> 目的：在动手加新 shader 之前，盘点现有 shader 体系的能力边界、可扩展点、
> 候选类型与成本，给出可排期的落地路线。对比对象为原 Godot 项目
> `~/Code/wallpaper-studio/shaders/*.gdshader`。

## 1. 现状盘点（与原项目 100% 对齐）

| 类别 | 当前 shader | 参数（registry） | 备注 |
|---|---|---|---|
| 背景 | `gradient` | bg_type(solid/linear/radial) + color_a/b/angle/opacity | 默认/兜底 shader |
| 背景 | `mesh_gradient` | scale | |
| 背景 | `aurora` | scale | |
| 背景 | `dots` | scale, dot_ratio | |
| 背景 | `stripes` | scale, stripe_ratio | |
| 背景 | `nebula` | scale, time, brightness | 唯一 `heavy + has_time`，fragment 极重 |
| 图层 | `none` | — | 直接 alpha 采样 |
| 图层 | `text_outline` | outline_color, width, strength | UV 空间 8 次采样，任意 alpha 纹理可用 |
| 图层 | `text_glow` | glow_color, intensity, radius | UV 空间 24 次采样 |
| 图层 | `text_gradient_fill` | color_a, color_b, angle | 用 UV 渐变替换 RGB、保留 alpha |
| 全局 | `post_processing` | noise/grain/vignette 6 参数 | 兼容 `.effects[]`，default |
| 全局 | `duotone` | color_a, color_b, amount | 亮度映射双色 |

原项目没有更多 shader 文件；Rust 版完整覆盖了原有 shader 集合（emoji 层是功能差异，不是 shader 差异）。

### 新增一个 shader 当前需要改动的 5 处

1. `crates/wp-core/src/shaders.rs`：`normalize_*` 的 `match` + 注册表 `ShaderDef`/`ParamDef`。
2. `crates/wp-render/src/shaders.wgsl`：新增 `@fragment` entry。
3. `crates/wp-render/src/lib.rs`：`for (id, entry) in [...]` 管线列表（漏改会静默不绘制！背景 pass 用 `if let Some(pipeline)`）。
4. `crates/wp-render/src/globals.rs`：`background_globals` / `layer_globals` / `post_globals` 参数打包（契约测试会强制每个注册参数被使用）。
5. `crates/wp-app/src/gui.rs`：**无需改**——控件由 `def.params` 自动生成（Float→Slider、Color→颜色行），背景/图层/全局 shader 列表由 `background_shaders()` 等自动驱动。

> 结论：现有三类 shader 的扩展成本很低；真正限制扩展的是**参数类型**、
> **Globals 槽位**、**单 pass 单 shader** 这几个架构约束。

## 2. 架构边界与限制

| 维度 | 现状 | 对扩展的影响 |
|---|---|---|
| Uniform | 全局共用一个 `Globals`（10×vec4 = 160B），动态偏移 arena，每 draw 一个槽 | 背景约用 13/40 floats；`color_c`、`v4`（背景/post）、`v0/v1/v2` 多数槽闲置。新增参数可塞现有槽，但语义靠注释/手动索引；参数变多应改 typed uniform 或扩槽 |
| 绑定 | group 0 uniform（动态偏移），group 1 单个 texture + sampler | 背景 pass 绑 1×1 白纹理；**背景不能采样噪声/LUT/用户图片**（可加，但需要新绑定与纹理资源） |
| 参数类型 | `ParamKind::{Float, Color}` | 无法表达 bool、枚举（pattern 形状/混合模式）、vec2；UI 也无对应控件。加类型需同步 `shaders.rs`、`build_inspector`、颜色/文本 target |
| 采样器 | 全局一个 clamp-to-edge + linear，mip=nearest | 纹理采样越界会被夹边；repeat 图案需在 shader 内 `fract`；无 mip 采样（缩小文字/logo 可能闪烁） |
| 渲染结构 | 背景 1 pass → 图层 1 pass（每层单 quad + 单 shader）→ 全局 1 pass，无中间纹理 | **不能多 pass**：bloom、大半径模糊、LUT、需要 ping-pong 的效果做不了（只能用单 pass 有限 tap 近似） |
| 图层 shader | 每层只能选 1 个 shader，纯 UV 空间采样 alpha 纹理 | 不能同时 "glow + gradient fill"；层内大偏移效果受栅格图 padding 限制（`rasterize_text` pad = 0.35·font_size+4，`text_glow` radius 上限 0.3 已接近边界） |
| 时间动画 | 仅背景：`time` 参数 + 播放时 `time_override`（固定 30fps 步进，导出用存储值），`ShaderDef.has_time/heavy` | 图层/全局 shader 没有 time 槽；要做星空闪烁/波纹需把 time_override 扩展到其他 pass |
| 颜色空间 | 全程 `Rgba8Unorm`（gamma 直通），alpha blending 在 gamma 空间 | 视觉风格统一；新增调色类效果按此空间定义即可，不建议单独引入 sRGB 转换 |
| 自定义 shader | 所有 WGSL `include_str!` 进单个模块 + 固定 entry 列表，编译期确定 | 不支持用户外部 `.wgsl` / `.gdshader`；动态加载需要运行时建 pipeline + 参数元数据 + 校验 |
| 兼容性 | `normalize_*` 未知 id 回退默认；`shader_path` 用 `res://shaders/<id>.gdshader` 命名 | 新增 id 对旧项目零影响，无需升 schema；只要不改已有 id 语义即可 |

## 3. 候选扩展类型（按类别）

### A. 背景 shader（低风险，复用现有约定，无需 GUI 改动）

| 候选 | 参数（Float/Color） | 实现要点 | 开销 |
|---|---|---|---|
| `conic_gradient` | angle, start_angle | `atan2(uv-0.5)` 映射到 0..1，color_a/b 插值；也可并入 `gradient` 的 `bg_type=conic` | 极轻 |
| `waves` | scale, amplitude, frequency, angle | 2-3 层 sin 相位叠加后 mix color_a/b；确定性 | 极轻 |
| `grid` | scale, line_ratio, major_every, major_ratio | 横竖 `fract` 线 + 主线；dots/stripes 的兄弟实现 | 极轻 |
| `starfield` | density, brightness, twinkle, seed | cell hash 星点（无 TIME，用固定 `time` 参数控制闪烁相位）；需 `has_time=true` | 轻 |
| `plasma` | scale, contrast, phase(time) | 多 sin/fbm 混合；可复用 nebula 的 hash/noise；可做 `heavy` 可选 | 中 |
| `voronoi` | scale, jitter, edge_width, softness | 3×3 邻域 cell hash 距离场；双色/边缘高亮 | 中 |
| `halftone` | scale, angle, contrast | 在 dots 基础上让点大小随位置/渐变变化 | 轻 |
| `bokeh` | density, size, softness | 随机圆斑 + 淡出；可用 hash 替代模糊 | 中 |
| `mountains` | layers, height, seed, haze | 2-3 层噪声山脊线；偏主题化，优先级低 | 中 |

> 说明：`gradient` 增加 `conic` 只需在 `background_globals` 的 `kind` 里多一个常量 + WGSL 分支，不需要新 shader id。

### B. 图层 shader（作用于 text/image/logo，纯 UV 采样 alpha 纹理）

| 候选 | 参数 | 实现要点 / 风险 | 开销 |
|---|---|---|---|
| `drop_shadow` | offset_x, offset_y, radius, opacity, shadow_color | 对 alpha 做偏移+邻域采样；**需要扩大 text/logo 栅格 padding**，否则大偏移/模糊被裁切 | 轻-中 |
| `tint` / `gradient_map` | color_a, color_b, amount | 用亮度或 alpha 映射双色，保留 alpha；任意图片/文字通用 | 极轻 |
| `color_adjust` | brightness, contrast, saturation | 对 RGB 做线性调色；图片/logo 常用 | 极轻 |
| `threshold` / `posterize` | levels / threshold, softness | 风格化；极轻 | 极轻 |
| `scanlines` / `halftone` | scale, angle, amount | 叠加线条/半调遮罩，保留 alpha | 轻 |
| `blur`（小半径） | radius | 单 pass 9-tap；图像可用，文字效果差；大半径受 padding 限制 | 中 |
| `text_shadow` 别名 | 同 drop_shadow | 与 drop_shadow 合并即可，避免同质 shader | — |

> 注意：现有 `text_outline`/`text_glow` 名称带 `text_`，实现其实对任意 alpha 纹理都成立；
> 新 shader 建议用通用命名（`layer_*` 或直接语义名），避免误以为只能用于文字。

### C. 全局 shader / 后期（单 pass 可做轻量版）

| 候选 | 参数 | 说明 | 开销 |
|---|---|---|---|
| `color_grading` | brightness, contrast, saturation, temperature, tint | 单 pass 调色，最实用；UI 全滑杆零改动 | 极轻 |
| `chromatic_aberration` | amount, angle | RGB 通道按方向偏移采样 3 次；轻 | 轻 |
| `scanlines` / `crt` | intensity, density, curvature? | 扫描线 + 暗角叠加；轻 | 轻 |
| `bloom`（轻量版） | threshold, intensity, radius | 单 pass 多 tap 近似，半径大时很贵；真正 bloom 需多 pass，建议标记 `heavy` | 中-重 |
| `blur`（背景虚化） | radius | 单 pass 9~13 tap；大半径需多 pass | 中-重 |
| `posterize` / `levels` | levels / black, white | 轻量风格化 | 极轻 |
| `matte/paper` | strength, scale | 在 post_processing 的 noise/grain 上做纸张纹理；可考虑直接扩展现有 post_processing 参数 | 轻 |

> 现有 `post_processing` 已覆盖 noise/grain/vignette；新增独立全局 shader 是
> "二选一"（global_shader 单选），未选项的参数不会生效——这与原项目模型一致。
> 如果要叠加（比如 duotone + grain），需要后面的 shader 链/多 pass 基础设施。

### D. 架构级扩展（成本高，作为后续阶段）

1. **参数类型升级**：`ParamKind::{Float, Color, Bool, Choice, Vec2}`；
   同步 `shaders.rs`、`build_inspector`（checkbox / cycle 行）、`globals.rs` 打包、
   颜色/文本 target（Bool/Choice 可用 `shared` 回调直接写 `shader_params`）。
   解锁 pattern/mode/开关类参数；建议在加 voronoi/bloom 等复杂 shader 前完成。
2. **Shader 链 / 组合**：每层 `shaders: Vec<ShaderRef>` 或全局多 pass 链；
   需要中间纹理 ping-pong、每 pass 参数集；schema v2 可向后兼容（单 shader 读取时升成 1 元素数组）。
   解锁 `outline + gradient`、`glow + gradient`、`bloom + duotone`。
3. **多 pass 中间纹理**：bloom、大半径 blur、LUT、drop shadow 大半径；
   同时可解决 `rasterize_text` padding 问题（在离屏层做效果再合成）。
4. **时间动画泛化**：把 `time_override` 从背景扩展到图层/全局 shader（`Globals.v0[2]` 或新槽位），
   星空闪烁、波纹动画、CRT 抖动可实现；导出仍用固定 `time` 参数保证确定性。
5. **外部自定义 shader**：运行时加载 `.wgsl`（+ 可选参数声明 JSON），动态创建 pipeline；
   或兼容 `.gdshader` 子集（解析成本高，收益低，不建议首期）。
6. **背景纹理输入**：允许背景 shader 采样用户提供的纹理/噪声 LUT（需扩展绑定与资源缓存）。

## 4. 兼容性与规则

- 新 shader 沿用 `res://shaders/<id>.gdshader` 的 `shader_path` 命名即可，旧项目/预设零影响，
  **不需要升 schema 版本**。
- 保持确定性：禁止 built-in TIME；动画走固定 `time` 参数 + preview override（与 nebula 一致）。
- 背景 shader 沿用 `color_a/color_b/angle` 约定；颜色参数必须注册 `ParamDef::color` 才能自动出取色器。
- 新的重 shader 在 `ShaderDef` 标记 `heavy: true`（编辑器自动走 900px 快速预览 + 110ms 细化），
  并在 `examples/perf.rs` 加场景与预算（写入 `docs/performance.md`）。
- 契约测试 `every_registered_param_affects_packed_globals` 会自动检查新参数是否真的被 renderer 打包，
  但 layer/global shader 的解包逻辑仍需在 `globals.rs` 手动写。

## 5. 落地进度

### S1（已完成，2026-12-26）
- **减摩擦重构**：`ShaderDef` 增加 `entry` 字段；`normalize_*` 改为查注册表；
  `wp-render` 的管线列表由注册表驱动（新增 shader 只改 registry + WGSL + globals 3 处）。
- **新增背景**：`conic_gradient`、`waves`、`grid`、`starfield`（`has_time`，time 参数确定性动画）。
- **新增图层**：`drop_shadow`（单 pass 7×7 高斯采样；文本栅格按参数自动扩 padding）、
  `gradient_map`、`color_adjust`。
- **新增全局**：`color_grading`、`chromatic_aberration`。
- **验证**：`--selfcheck` 覆盖全部背景/图层/全局 shader；契约测试自动覆盖新参数；
  perf 新增 `starfield preview` 场景；CLI 渲染抽查图像。

### 后续 S2 / S3（尚未做）

### S1 原始规划（低风险）：轻量纯函数 shader 扩展 + 减摩擦重构
- 先把"改 5 处"减到"改 3 处"：给 `ShaderDef` 增加 `entry: &'static str`，
  `normalize_*` 改为查注册表（未命中回退），`lib.rs` 管线列表由注册表驱动，
  避免漏注册/漏 entry 导致静默黑屏。
- 背景：`conic`（并入 gradient 或独立）、`waves`、`grid`、`starfield`（time）。
- 图层：`drop_shadow`（同时解决 text padding：在 `rasterize_text` 读取 shader 参数扩大 pad）、
  `tint`/`gradient_map`、`color_adjust`。
- 全局：`color_grading`、`chromatic_aberration`。
- 每个新增：`--selfcheck` 背景自动覆盖；为图层/全局在 selfcheck 里补遍历；perf 加对应场景。

### S2（1–2 周）：参数系统 + 中型效果
- `ParamKind::{Bool, Choice}` 与 UI；typed/扩容 uniform 打包。
- 背景：`voronoi`、`plasma`、`halftone`、`bokeh`。
- 全局：`bloom-lite`（标记 heavy）、`blur-lite`、`crt/scanlines`。
- 图层：`blur`（小半径）、`posterize/threshold`、`scanlines`。

### S3（较大）：多 pass / 链式 / 自定义
- 中间纹理与多 pass 管线（真实 bloom/大模糊/LUT）；
- 图层/全局 shader 链或叠加；时间动画泛化到全 pass；
- 运行时自定义 WGSL（含参数元数据与安全校验）；.gdshader 兼容层评估（优先级最低）。

## 6. 每新增一个 shader 的检查清单

- [ ] `shaders.rs`：注册 `ShaderDef`（label、params、`has_time`、`heavy`、entry）、更新 `normalize_*`；
- [ ] `shaders.wgsl`：`@fragment fn <entry>`（注意 `@group(0)` uniform / `@group(1)` texture）；
- [ ] `lib.rs`：管线列表（若未改为注册表驱动）；
- [ ] `globals.rs`：参数/颜色打包，并通过契约测试；
- [ ] `gui.rs`：仅当新增 `ParamKind` 或需要特殊控件时修改；
- [ ] 测试：契约测试、`--selfcheck`（背景自动；图层/全局补场景）、`perf` 预算、预设视觉验证；
- [ ] 文档：README 功能列表 + `docs/performance.md`（如标 heavy）。
