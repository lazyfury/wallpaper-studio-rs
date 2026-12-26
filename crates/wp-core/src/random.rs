//! Random / empty project generators used by the editor's New and Random
//! buttons. Random projects are derived from the bundled shader-library
//! presets (the baseline pool): one preset is picked at random and its
//! background parameters are slightly jittered around the baseline values so
//! each roll stays close to a curated look.

use crate::project::{Canvas, Layer, Params, Project};
use crate::shaders::{background_def, layer_param_f32, normalize_background_shader, ParamKind};

const DEFAULT_CANVAS_W: i64 = 3840;
const DEFAULT_CANVAS_H: i64 = 2160;
const DEFAULT_GLOBAL_SHADER: &str = "res://shaders/post_processing.gdshader";

/// Small deterministic PRNG (xorshift64*) so random generation needs no extra
/// dependency and produces reproducible projects from a seed.
struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Self(seed.max(1) ^ 0x9E37_79B9_7F4A_7C15)
    }

    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    fn next_f32(&mut self) -> f32 {
        // 24 bits of precision in 0..1.
        ((self.next_u64() >> 40) as f32) / (1u64 << 24) as f32
    }

    fn range(&mut self, min: f32, max: f32) -> f32 {
        min + self.next_f32() * (max - min)
    }
}

fn time_seed() -> u64 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    nanos ^ n.wrapping_mul(0x9E37_79B9_7F4A_7C15)
}

fn snap(value: f32, min: f32, step: f32, lo: f32, hi: f32) -> f32 {
    let snapped = if step > 0.0 {
        ((value - min) / step).round() * step + min
    } else {
        value
    };
    snapped.clamp(lo, hi)
}

impl Project {
    /// An empty project: default canvas, a single default background layer and
    /// no text/image layers or effects.
    pub fn empty() -> Self {
        Project {
            version: 2,
            canvas: Canvas {
                width: DEFAULT_CANVAS_W,
                height: DEFAULT_CANVAS_H,
            },
            global_shader: DEFAULT_GLOBAL_SHADER.into(),
            global_shader_params: Params::new(),
            effects: Vec::new(),
            layers: vec![Layer::background()],
        }
    }

    /// Random project on the default canvas, derived from a shader-library
    /// preset baseline.
    pub fn random() -> Self {
        let canvas = Canvas {
            width: DEFAULT_CANVAS_W,
            height: DEFAULT_CANVAS_H,
        };
        Self::random_with_canvas(canvas)
    }

    /// Random project on the given canvas (used by the editor so a random roll
    /// keeps the current resolution).
    pub fn random_with_canvas(canvas: Canvas) -> Self {
        Self::random_from_seed(time_seed(), canvas)
    }

    /// Deterministic random project for tests / reproducible results. Picks a
    /// bundled library preset that has a background shader, keeps its layers,
    /// colours, global shader and effects, and jitters the background shader
    /// parameters + angle around the preset's baseline values.
    pub fn random_from_seed(seed: u64, canvas: Canvas) -> Self {
        let mut rng = Rng::new(seed);
        let mut candidates: Vec<Project> = Vec::new();
        for entry in crate::presets::library_presets() {
            if let Ok(project) = Project::from_json_str(entry.source) {
                let has_shader = project
                    .background_layer()
                    .map(|b| !b.shader_path.trim().is_empty())
                    .unwrap_or(false);
                if has_shader {
                    candidates.push(project);
                }
            }
        }
        let Some(project) = pick(&mut rng, &candidates).cloned() else {
            // No usable baselines: fall back to an empty gradient project.
            return Project {
                canvas,
                ..Project::empty()
            };
        };
        let mut project = project;
        project.version = 2;
        project.canvas = canvas;

        if let Some(bg) = project.background_layer_mut() {
            let id = normalize_background_shader(&bg.shader_path);
            if bg.shader_path.trim().is_empty() {
                bg.shader_path = format!("res://shaders/{id}.gdshader");
            }
            let def = background_def(id);
            bg.angle = (bg.angle + rng.range(-0.3, 0.3)).rem_euclid(std::f32::consts::TAU);
            for param in def.params {
                if param.kind == ParamKind::Float {
                    let base = layer_param_f32(bg, def, param.name);
                    let range = param.max - param.min;
                    let jitter = rng.range(-0.2, 0.2) * range;
                    let value = snap(
                        (base + jitter).clamp(param.min, param.max),
                        param.min,
                        param.step,
                        param.min,
                        param.max,
                    );
                    bg.set_f32_param(param.name, value);
                }
            }
        }
        project
    }
}

fn pick<'a, T>(rng: &mut Rng, items: &'a [T]) -> Option<&'a T> {
    if items.is_empty() {
        None
    } else {
        Some(&items[(rng.next_u64() as usize) % items.len()])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shaders::{
        background_def, background_shaders, normalize_background_shader, ParamKind,
    };

    #[test]
    fn empty_project_has_only_a_default_background() {
        let p = Project::empty();
        assert_eq!(p.version, 2);
        assert_eq!(p.layers.len(), 1);
        assert_eq!(p.layers[0].kind, "background");
        assert_eq!(p.background_index(), Some(0));
        assert_eq!((p.canvas.width, p.canvas.height), (3840, 2160));
        assert!(p.effects.is_empty());
        assert!(p.global_shader.contains("post_processing"));
        // Round-trips through JSON.
        let back = Project::from_json_str(&p.to_json_pretty()).unwrap();
        assert_eq!(p, back);
    }

    #[test]
    fn random_projects_are_derived_from_library_baselines() {
        let canvas = Canvas {
            width: 2560,
            height: 1440,
        };
        let library_shaders: std::collections::BTreeSet<String> = crate::presets::library_presets()
            .iter()
            .filter_map(|entry| {
                let p = Project::from_json_str(entry.source).ok()?;
                let bg = p.background_layer()?;
                (!bg.shader_path.trim().is_empty())
                    .then(|| normalize_background_shader(&bg.shader_path).to_string())
            })
            .collect();
        let mut seen_shaders = std::collections::BTreeSet::new();
        let mut first_json = String::new();
        for seed in 1..=60u64 {
            let p = Project::random_from_seed(seed, canvas.clone());
            assert_eq!(p.canvas, canvas);
            assert_eq!(p.background_index(), Some(0));
            let bg = p.background_layer().expect("background layer");
            assert!(
                !bg.shader_path.trim().is_empty(),
                "random baseline must have a background shader"
            );
            let id = normalize_background_shader(&bg.shader_path);
            assert!(background_shaders().iter().any(|d| d.id == id));
            assert!(
                library_shaders.contains(id),
                "seed {seed}: shader {id} is not from the bundled library"
            );
            seen_shaders.insert(id.to_string());
            let def = background_def(id);
            for param in def.params {
                if param.kind == ParamKind::Float {
                    let v = bg.f32_param(param.name, f32::NAN);
                    let (name, min, max) = (param.name, param.min, param.max);
                    assert!(
                        v.is_finite() && v >= min - 1e-4 && v <= max + 1e-4,
                        "seed {seed} {id} {name} = {v} out of [{min}, {max}]"
                    );
                }
            }
            // Deterministic from the seed.
            let again = Project::random_from_seed(seed, canvas.clone());
            assert_eq!(p, again);
            let json = p.to_json_pretty();
            if seed == 1 {
                first_json = json;
            } else {
                assert_ne!(json, first_json, "different seeds should differ");
            }
        }
        assert!(
            seen_shaders.len() >= 5,
            "random should exercise several library baselines, saw {seen_shaders:?}"
        );
    }

    #[test]
    fn random_uses_the_current_canvas_size_and_keeps_baseline_layers() {
        let p = Project::random_with_canvas(Canvas {
            width: 1920,
            height: 1080,
        });
        assert_eq!((p.canvas.width, p.canvas.height), (1920, 1080));
        assert!(p.background_index() == Some(0));
        assert!(!p.layers.is_empty());
        // Some library presets have text layers; random keeps the baseline
        // project structure, so across seeds we see multi-layer results.
        let has_multi_layer = (1..=30u64).any(|seed| {
            Project::random_from_seed(
                seed,
                Canvas {
                    width: 1920,
                    height: 1080,
                },
            )
            .layers
            .len()
                > 1
        });
        assert!(has_multi_layer);
    }
}
