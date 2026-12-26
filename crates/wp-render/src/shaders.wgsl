// Wallpaper compositor WGSL shader library.
// One module, many fragment entry points. Uniform layout is the universal
// `Globals` slot struct filled by the Rust side (see wp_render/src/lib.rs):
//   color_a/b/c  : colors
//   v0           : angle, scale, time, brightness
//   v1           : noise_amount, noise_scale, grain_amount, grain_scale
//   v2           : background extras, by shader (see background_globals in
//                  wp-render/src/globals.rs): dots/stripes dot|stripe_ratio in
//                  z; conic repeat in x; waves amplitude/frequency in xy; grid
//                  line_ratio/major_every/major_ratio in xyz; starfield
//                  density/twinkle/seed in xyz. post: vignette_amount/softness
//                  in xy (duotone amount in z, color_grading tint in x)
//   v3           : resolution.x, resolution.y, opacity, kind
//   color_d      : layer base color (text color; white for images)
//   color_e      : outline / glow color
//   v4           : text shader params (width, strength, intensity, radius)

struct Globals {
    color_a: vec4<f32>,
    color_b: vec4<f32>,
    color_c: vec4<f32>,
    v0: vec4<f32>,
    v1: vec4<f32>,
    v2: vec4<f32>,
    v3: vec4<f32>,
    color_d: vec4<f32>,
    color_e: vec4<f32>,
    v4: vec4<f32>,
};

@group(0) @binding(0) var<uniform> g: Globals;
@group(1) @binding(0) var tex: texture_2d<f32>;
@group(1) @binding(1) var samp: sampler;

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

// Fullscreen triangle with top-left origin UV (uv.y = 0 at the top).
@vertex fn vs_fullscreen(@builtin(vertex_index) vi: u32) -> VsOut {
    var pos = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>(3.0, -1.0),
        vec2<f32>(-1.0, 3.0),
    );
    var uv = array<vec2<f32>, 3>(
        vec2<f32>(0.0, 1.0),
        vec2<f32>(2.0, 1.0),
        vec2<f32>(0.0, -1.0),
    );
    var out: VsOut;
    out.pos = vec4<f32>(pos[vi], 0.0, 1.0);
    out.uv = uv[vi];
    return out;
}

// Layer quad from a CPU-computed vertex buffer: pos in NDC, uv 0..1 top-left.
@vertex fn vs_quad(@location(0) pos: vec2<f32>, @location(1) uv: vec2<f32>) -> VsOut {
    var out: VsOut;
    out.pos = vec4<f32>(pos, 0.0, 1.0);
    out.uv = uv;
    return out;
}

// Isometric canvas coordinates centered at (0, 0): one unit equals the shorter
// canvas side, so equal X/Y distances correspond to equal screen pixels
// regardless of the canvas aspect ratio. Keeps circles round and cells square.
fn iso_uv(uv: vec2<f32>, res: vec2<f32>) -> vec2<f32> {
    let min_dim = max(min(res.x, res.y), 1.0);
    return (uv * res - res * 0.5) / min_dim;
}

// ---------------------------------------------------------------------------
// Background shaders
// ---------------------------------------------------------------------------

@fragment fn fs_gradient(in: VsOut) -> @location(0) vec4<f32> {
    let op = g.v3.z;
    let kind = g.v3.w;
    if (kind < 0.5) {
        return vec4<f32>(g.color_a.rgb * op, 1.0);
    }
    if (kind > 1.5) {
        // Circular radial gradient in pixel space (reaches color_b at corners).
        let p = (in.uv - vec2<f32>(0.5)) * g.v3.xy;
        let radius = max(length(g.v3.xy * 0.5), 1.0);
        let t = clamp(length(p) / radius, 0.0, 1.0);
        return vec4<f32>(mix(g.color_a.rgb, g.color_b.rgb, t) * op, 1.0);
    }
    let angle = g.v0.x;
    let dir = vec2<f32>(cos(angle), sin(angle));
    let t = clamp(dot(in.uv, dir), 0.0, 1.0);
    return vec4<f32>(mix(g.color_a.rgb, g.color_b.rgb, t) * op, 1.0);
}

@fragment fn fs_mesh(in: VsOut) -> @location(0) vec4<f32> {
    var uv = iso_uv(in.uv, g.v3.xy);
    let angle = g.v0.x;
    let scale = g.v0.y;
    let c = cos(angle);
    let s = sin(angle);
    uv = vec2<f32>(c * uv.x - s * uv.y, s * uv.x + c * uv.y) * scale;
    var t = 0.5
        + 0.5 * sin(uv.x * 2.0 + sin(uv.y * 3.0) * 1.5)
        + 0.5 * cos(uv.y * 1.7 + sin(uv.x * 2.3) * 1.2);
    t = clamp(t * 0.5, 0.0, 1.0);
    return vec4<f32>(mix(g.color_a.rgb, g.color_b.rgb, t) * g.v3.z, 1.0);
}

@fragment fn fs_aurora(in: VsOut) -> @location(0) vec4<f32> {
    let uv = in.uv;
    let scale = g.v0.y;
    let angle = g.v0.x;
    var bands = 0.0;
    for (var i: i32 = 0; i < 5; i = i + 1) {
        let fi = f32(i);
        let y = uv.y * scale + sin(uv.x * (2.0 + fi * 0.8) + angle + fi * 1.3) * 0.05;
        let peak = 0.25 + fi * 0.16;
        let d = (y - peak) * 4.5;
        bands = bands + exp(-d * d);
    }
    let t = clamp(bands * 0.45, 0.0, 1.0);
    return vec4<f32>(mix(g.color_a.rgb, g.color_b.rgb, t * t) * g.v3.z, 1.0);
}

@fragment fn fs_dots(in: VsOut) -> @location(0) vec4<f32> {
    var p = iso_uv(in.uv, g.v3.xy);
    let angle = g.v0.x;
    let scale = g.v0.y;
    let c = cos(angle);
    let s = sin(angle);
    p = vec2<f32>(c * p.x - s * p.y, s * p.x + c * p.y) * scale + vec2<f32>(0.5);
    let f = fract(p);
    let d = distance(f, vec2<f32>(0.5));
    let dotv = step(d, 0.5 * g.v2.z);
    return vec4<f32>(mix(g.color_a.rgb, g.color_b.rgb, dotv) * g.v3.z, 1.0);
}

@fragment fn fs_stripes(in: VsOut) -> @location(0) vec4<f32> {
    var p = in.uv - vec2<f32>(0.5);
    let angle = g.v0.x;
    let scale = g.v0.y;
    let c = cos(angle);
    let s = sin(angle);
    p = vec2<f32>(c * p.x - s * p.y, s * p.x + c * p.y);
    let stripe = fract(p.x * scale);
    let is_stripe = step(stripe, g.v2.z);
    return vec4<f32>(mix(g.color_a.rgb, g.color_b.rgb, is_stripe) * g.v3.z, 1.0);
}

fn rand(n: vec2<f32>) -> f32 {
    return fract(sin(dot(n, vec2<f32>(12.9898, 4.1414))) * 43758.5453);
}

fn noise(p: vec2<f32>) -> f32 {
    let ip = floor(p);
    let u0 = fract(p);
    let u = u0 * u0 * (3.0 - 2.0 * u0);
    return mix(
        mix(rand(ip), rand(ip + vec2<f32>(1.0, 0.0)), u.x),
        mix(rand(ip + vec2<f32>(0.0, 1.0)), rand(ip + vec2<f32>(1.0, 1.0)), u.x),
        u.y,
    );
}

fn fbm(x0: vec2<f32>) -> f32 {
    var x = x0;
    var v = 0.0;
    var a = 0.5;
    let shift = vec2<f32>(100.0, 100.0);
    let rot = mat2x2<f32>(vec2<f32>(cos(0.5), sin(0.5)), vec2<f32>(-sin(0.5), cos(0.5)));
    for (var i: i32 = 0; i < 5; i = i + 1) {
        v = v + a * noise(x);
        x = rot * x * 2.0 + shift;
        a = a * 0.5;
    }
    return v;
}

@fragment fn fs_starfield(in: VsOut) -> @location(0) vec4<f32> {
    var p = iso_uv(in.uv, g.v3.xy);
    let angle = g.v0.x;
    let scale = g.v0.y;
    let time = g.v0.z;
    let density = g.v2.x;
    let twinkle = g.v2.y;
    let seed = g.v2.z;
    let c = cos(angle);
    let s = sin(angle);
    p = vec2<f32>(c * p.x - s * p.y, s * p.x + c * p.y) * scale;
    let cell = floor(p);
    let f = fract(p) - vec2<f32>(0.5);
    let h = rand(cell + vec2<f32>(seed, seed * 0.7));
    let h2 = rand(cell * 1.31 + vec2<f32>(seed + 17.0, seed * 0.3 + 5.0));
    let present = step(1.0 - density, h);
    let offset = (vec2<f32>(h2, rand(cell + vec2<f32>(3.0, 7.0))) - vec2<f32>(0.5)) * 0.5;
    let d = length(f - offset);
    let core = smoothstep(0.18, 0.0, d);
    let tw = 1.0 - twinkle * (0.5 + 0.5 * sin(time * 6.2831853 + h * 40.0));
    let star = clamp(core * present * tw, 0.0, 1.0);
    return vec4<f32>(mix(g.color_a.rgb, g.color_b.rgb, star) * g.v3.z, 1.0);
}

@fragment fn fs_conic_gradient(in: VsOut) -> @location(0) vec4<f32> {
    let p = iso_uv(in.uv, g.v3.xy);
    let ang = atan2(p.y, p.x) + g.v0.x;
    let repeat = max(g.v2.x, 1.0);
    let t = fract(ang / 6.2831853 * repeat);
    // Triangle wave gives a seamless wrap instead of a hard seam.
    let tri = 1.0 - abs(t * 2.0 - 1.0);
    return vec4<f32>(mix(g.color_a.rgb, g.color_b.rgb, tri) * g.v3.z, 1.0);
}

@fragment fn fs_waves(in: VsOut) -> @location(0) vec4<f32> {
    var p = iso_uv(in.uv, g.v3.xy);
    let angle = g.v0.x;
    let scale = g.v0.y;
    let amplitude = g.v2.x;
    let frequency = g.v2.y;
    let c = cos(angle);
    let s = sin(angle);
    p = vec2<f32>(c * p.x - s * p.y, s * p.x + c * p.y) * scale;
    let warp = sin(p.y * 6.2831853) * 1.5;
    let w1 = sin(p.x * frequency * 6.2831853 + warp);
    let w2 = sin(p.x * frequency * 3.7 - warp * 0.7 + 1.3);
    let t = clamp(
        0.5 + 0.5 * (w1 * amplitude + w2 * (1.0 - amplitude) * 0.6),
        0.0,
        1.0,
    );
    return vec4<f32>(mix(g.color_a.rgb, g.color_b.rgb, t) * g.v3.z, 1.0);
}

@fragment fn fs_grid(in: VsOut) -> @location(0) vec4<f32> {
    var p = iso_uv(in.uv, g.v3.xy);
    let angle = g.v0.x;
    let scale = g.v0.y;
    let line_ratio = g.v2.x;
    let major_every = max(g.v2.y, 1.0);
    let major_ratio = g.v2.z;
    let c = cos(angle);
    let s = sin(angle);
    p = vec2<f32>(c * p.x - s * p.y, s * p.x + c * p.y) * scale + vec2<f32>(0.5);
    let d = abs(fract(p - vec2<f32>(0.5)) - vec2<f32>(0.5));
    let minor_d = min(d.x, d.y);
    let half_w = line_ratio * 0.5;
    let minor = 1.0 - smoothstep(half_w * 0.6, half_w, minor_d);
    let pm = p / major_every;
    let dm = abs(fract(pm - vec2<f32>(0.5)) - vec2<f32>(0.5)) * major_every;
    let major_d = min(dm.x, dm.y);
    let major_half = max(half_w * major_ratio, half_w);
    let major = 1.0 - smoothstep(major_half * 0.6, major_half, major_d);
    let mask = clamp(max(minor, major), 0.0, 1.0);
    return vec4<f32>(mix(g.color_a.rgb, g.color_b.rgb, mask) * g.v3.z, 1.0);
}

@fragment fn fs_nebula(in: VsOut) -> @location(0) vec4<f32> {
    let resolution = g.v3.xy;
    var p = (in.uv * resolution - resolution * 0.5) / resolution.y;
    let angle = g.v0.x;
    let scale = g.v0.y;
    let time = g.v0.z;
    let brightness = g.v0.w;
    let c = cos(angle);
    let s = sin(angle);
    p = vec2<f32>(c * p.x - s * p.y, s * p.x + c * p.y) * (scale * 10.0);

    var v: vec2<f32>;
    var o = vec4<f32>(0.0);
    let f = 3.0 + fbm(p + vec2<f32>(time * 7.0, 0.0));
    for (var j: i32 = 0; j < 50; j = j + 1) {
        let i = f32(j);
        v = p
            + cos(i * i + (time + p.x * 0.1) * 0.03 + i * vec2<f32>(11.0, 9.0)) * 5.0
            + vec2<f32>(sin(time * 4.0 + i) * 0.005, cos(time * 4.5 - i) * 0.005);
        let tail_noise = fbm(v + vec2<f32>(time, i)) * (1.0 - i / 50.0);
        let hue = 0.5 + 0.5 * sin(i * 0.45 + 1.3);
        let streak_color = mix(g.color_a, g.color_b, hue);
        let limit = max(v, vec2<f32>(v.x * f * 0.02, v.y));
        let d = length(limit);
        let weight = exp(sin(i * i + time));
        let thinness = smoothstep(0.0, 1.0, i / 50.0);
        o = o + streak_color * weight / d * (1.0 + tail_noise * 2.0) * thinness;
    }
    o = tanh(pow(o * brightness / 100.0, vec4<f32>(1.5)));
    return vec4<f32>(o.rgb * g.v3.z, 1.0);
}

// ---------------------------------------------------------------------------
// Layer shaders (alpha-over blending is done by the pipeline)
// ---------------------------------------------------------------------------

@fragment fn fs_layer(in: VsOut) -> @location(0) vec4<f32> {
    let c = textureSample(tex, samp, in.uv);
    return vec4<f32>(c.rgb * g.color_d.rgb, c.a * g.color_d.a * g.v3.z);
}

@fragment fn fs_text_outline(in: VsOut) -> @location(0) vec4<f32> {
    let uv = in.uv;
    let width = g.v4.x;
    let strength = g.v4.y;
    let alpha = textureSample(tex, samp, uv).a;
    var outline = 0.0;
    for (var i: i32 = -1; i <= 1; i = i + 1) {
        for (var j: i32 = -1; j <= 1; j = j + 1) {
            let off = vec2<f32>(f32(i), f32(j)) * width;
            let s = textureSample(tex, samp, uv + off).a;
            if (!(i == 0 && j == 0)) {
                outline = outline + s;
            }
        }
    }
    let mask = clamp(outline * 0.5, 0.0, 1.0) * (1.0 - alpha) * strength;
    let base = textureSample(tex, samp, uv).rgb * g.color_d.rgb;
    let col = mix(base, g.color_e.rgb, mask);
    let a = max(alpha, mask);
    return vec4<f32>(col, a * g.v3.z);
}

@fragment fn fs_text_glow(in: VsOut) -> @location(0) vec4<f32> {
    let uv = in.uv;
    let intensity = g.v4.z;
    let radius = g.v4.w;
    let sample0 = textureSample(tex, samp, uv);
    let alpha = sample0.a;
    var glow = 0.0;
    for (var ring: i32 = 0; ring < 3; ring = ring + 1) {
        let rr = radius * (f32(ring) + 1.0) / 3.0;
        for (var k: i32 = 0; k < 8; k = k + 1) {
            let ang = f32(k) * 6.2831853 / 8.0;
            let off = vec2<f32>(cos(ang), sin(ang)) * rr;
            glow = glow + textureSample(tex, samp, uv + off).a;
        }
    }
    let glowv = clamp(glow / 12.0, 0.0, 1.0) * (1.0 - alpha) * intensity;
    let base = sample0.rgb * g.color_d.rgb;
    let col = mix(base, g.color_e.rgb, glowv);
    let a = max(alpha, glowv);
    return vec4<f32>(col, a * g.v3.z);
}

@fragment fn fs_text_gradient(in: VsOut) -> @location(0) vec4<f32> {
    let uv = in.uv;
    let alpha = textureSample(tex, samp, uv).a;
    let angle = g.v0.x;
    let dir = vec2<f32>(cos(angle), sin(angle));
    let t = clamp(dot(uv - vec2<f32>(0.5), dir) + 0.5, 0.0, 1.0);
    let grad = mix(g.color_a.rgb, g.color_b.rgb, t);
    return vec4<f32>(grad, alpha * g.v3.z);
}

@fragment fn fs_drop_shadow(in: VsOut) -> @location(0) vec4<f32> {
    let uv = in.uv;
    let shadow_color = g.color_e;
    let offset = vec2<f32>(g.v4.x, g.v4.y);
    let radius = g.v4.z;
    let shadow_opacity = g.v4.w;
    let base = textureSample(tex, samp, uv);
    let base_rgb = base.rgb * g.color_d.rgb;
    let base_a = base.a * g.color_d.a;
    var shadow = 0.0;
    var wsum = 0.0;
    let step = radius * 0.35;
    for (var j: i32 = -3; j <= 3; j = j + 1) {
        for (var i: i32 = -3; i <= 3; i = i + 1) {
            let fi = f32(i);
            let fj = f32(j);
            let w = exp(-(fi * fi + fj * fj) * 0.18);
            let off = offset + vec2<f32>(fi, fj) * step;
            shadow = shadow + textureSample(tex, samp, uv - off).a * w;
            wsum = wsum + w;
        }
    }
    shadow = clamp(shadow / wsum, 0.0, 1.0) * shadow_opacity * g.color_d.a;
    let out_a = base_a + shadow * (1.0 - base_a);
    let out_rgb = (base_rgb * base_a + shadow_color.rgb * shadow * (1.0 - base_a))
        / max(out_a, 1e-4);
    return vec4<f32>(out_rgb, out_a * g.v3.z);
}

@fragment fn fs_gradient_map(in: VsOut) -> @location(0) vec4<f32> {
    let c = textureSample(tex, samp, in.uv);
    let rgb = c.rgb * g.color_d.rgb;
    let luma = dot(rgb, vec3<f32>(0.299, 0.587, 0.114));
    let mapped = mix(g.color_a.rgb, g.color_b.rgb, clamp(luma, 0.0, 1.0));
    let amount = clamp(g.v0.x, 0.0, 1.0);
    return vec4<f32>(
        mix(rgb, mapped, amount),
        c.a * g.color_d.a * g.v3.z,
    );
}

@fragment fn fs_color_adjust(in: VsOut) -> @location(0) vec4<f32> {
    let c = textureSample(tex, samp, in.uv);
    let brightness = g.v0.x;
    let contrast = g.v0.y;
    let saturation = g.v0.z;
    var rgb = c.rgb * g.color_d.rgb;
    rgb = rgb * brightness;
    rgb = (rgb - vec3<f32>(0.5)) * contrast + vec3<f32>(0.5);
    let luma = dot(rgb, vec3<f32>(0.299, 0.587, 0.114));
    rgb = mix(vec3<f32>(luma), rgb, saturation);
    let alpha = c.a * g.color_d.a * g.v3.z;
    return vec4<f32>(clamp(rgb, vec3<f32>(0.0), vec3<f32>(3.0)), alpha);
}

// ---------------------------------------------------------------------------
// Global (post-processing) shaders
// ---------------------------------------------------------------------------

fn hash21(p: vec2<f32>) -> f32 {
    return fract(sin(dot(p, vec2<f32>(127.1, 311.7))) * 43758.5453123);
}

@fragment fn fs_post(in: VsOut) -> @location(0) vec4<f32> {
    let uv = in.uv;
    var col = textureSample(tex, samp, uv);
    let noise_amount = g.v1.x;
    let noise_scale = g.v1.y;
    let grain_amount = g.v1.z;
    let grain_scale = g.v1.w;
    let vignette_amount = g.v2.x;
    let vignette_softness = g.v2.y;

    if (noise_amount > 0.001) {
        let n = hash21(floor(uv * noise_scale));
        col = vec4<f32>(mix(col.rgb, col.rgb * (0.5 + n), noise_amount), col.a);
    }
    if (grain_amount > 0.001) {
        let gg = hash21(uv * grain_scale * vec2<f32>(1920.0, 1080.0));
        col = vec4<f32>(col.rgb + vec3<f32>((gg - 0.5) * grain_amount * 0.6), col.a);
    }
    if (vignette_amount > 0.001) {
        let d = distance(uv, vec2<f32>(0.5));
        let vig = 1.0 - smoothstep(0.15 + 0.2 * vignette_softness, 0.5 + 0.35 * vignette_softness, d);
        col = vec4<f32>(col.rgb * mix(1.0, vig, vignette_amount), col.a);
    }
    return vec4<f32>(col.rgb, 1.0);
}

@fragment fn fs_duotone(in: VsOut) -> @location(0) vec4<f32> {
    let col = textureSample(tex, samp, in.uv);
    let luma = dot(col.rgb, vec3<f32>(0.299, 0.587, 0.114));
    let mapped = mix(col.rgb, mix(g.color_a.rgb, g.color_b.rgb, luma), g.v2.z);
    return vec4<f32>(mapped, 1.0);
}

@fragment fn fs_color_grading(in: VsOut) -> @location(0) vec4<f32> {
    let col = textureSample(tex, samp, in.uv);
    let brightness = g.v1.x;
    let contrast = g.v1.y;
    let saturation = g.v1.z;
    let temperature = g.v1.w;
    let tint = g.v2.x;
    var rgb = col.rgb * brightness;
    rgb = (rgb - vec3<f32>(0.5)) * contrast + vec3<f32>(0.5);
    let luma = dot(rgb, vec3<f32>(0.299, 0.587, 0.114));
    rgb = mix(vec3<f32>(luma), rgb, saturation);
    // Positive temperature = warmer (red up, blue down); positive tint pushes
    // green up / magenta down.
    rgb = rgb + vec3<f32>(temperature * 0.12, tint * 0.06, -temperature * 0.12 - tint * 0.06);
    return vec4<f32>(clamp(rgb, vec3<f32>(0.0), vec3<f32>(1.0)), 1.0);
}

@fragment fn fs_chromatic_aberration(in: VsOut) -> @location(0) vec4<f32> {
    let amount = g.v0.x;
    let angle = g.v0.y;
    let dir = vec2<f32>(cos(angle), sin(angle)) * amount;
    let r = textureSample(tex, samp, in.uv + dir).r;
    let gc = textureSample(tex, samp, in.uv).g;
    let b = textureSample(tex, samp, in.uv - dir).b;
    return vec4<f32>(r, gc, b, 1.0);
}

@fragment fn fs_identity(in: VsOut) -> @location(0) vec4<f32> {
    let col = textureSample(tex, samp, in.uv);
    return vec4<f32>(col.rgb, 1.0);
}
