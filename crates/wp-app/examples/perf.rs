//! Performance benchmark for the wallpaper compositor.
//!
//! Measures end-to-end `Compositor::render_into` (GPU passes + readback into a
//! reused RGBA buffer, the same path used by the editor preview) for
//! representative projects and sizes. PNG/JPEG encoding and file I/O are not
//! included.
//! Each scenario has:
//!   * budget — regression guard; `--check` fails when the median exceeds it
//!   * goal   — optimization target; informational until met
//!
//! Usage:
//!   cargo run --release -p wp_app --example perf [-- --check] [--json] [--iters N]

use std::time::Instant;

use wp_core::Project;

struct Scenario {
    name: &'static str,
    project: Project,
    width: u32,
    height: u32,
    /// Regression guard in milliseconds (median).
    budget_ms: f64,
    /// Optimization target in millisecond (median).
    goal_ms: f64,
    iters: usize,
}

struct Result_ {
    median: f64,
    p95: f64,
    within_budget: bool,
    within_goal: bool,
}

fn showcase_project() -> Project {
    Project::showcase()
}

fn nebula_project() -> Project {
    let mut p = Project::showcase();
    if let Some(bg) = p.background_layer_mut() {
        bg.shader_path = "res://shaders/nebula.gdshader".into();
    }
    p
}

fn starfield_project() -> Project {
    let mut p = Project::showcase();
    if let Some(bg) = p.background_layer_mut() {
        bg.shader_path = "res://shaders/starfield.gdshader".into();
    }
    p
}

fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "showcase preview",
            project: showcase_project(),
            width: 1752,
            height: 986,
            budget_ms: 6.0,
            goal_ms: 2.0,
            iters: 15,
        },
        Scenario {
            name: "showcase fast pass",
            project: showcase_project(),
            width: 900,
            height: 506,
            budget_ms: 4.0,
            goal_ms: 1.0,
            iters: 15,
        },
        Scenario {
            name: "showcase export 4K",
            project: showcase_project(),
            width: 3840,
            height: 2160,
            budget_ms: 30.0,
            goal_ms: 8.0,
            iters: 7,
        },
        Scenario {
            name: "starfield preview",
            project: starfield_project(),
            width: 1752,
            height: 986,
            budget_ms: 8.0,
            goal_ms: 3.0,
            iters: 15,
        },
        Scenario {
            name: "nebula preview",
            project: nebula_project(),
            width: 1752,
            height: 986,
            budget_ms: 60.0,
            goal_ms: 15.0,
            iters: 7,
        },
        Scenario {
            name: "nebula fast pass",
            project: nebula_project(),
            width: 900,
            height: 506,
            budget_ms: 20.0,
            goal_ms: 5.0,
            iters: 7,
        },
        Scenario {
            name: "nebula export 4K",
            project: nebula_project(),
            width: 3840,
            height: 2160,
            budget_ms: 400.0,
            goal_ms: 80.0,
            iters: 5,
        },
    ]
}

fn percentile(sorted: &[f64], p: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    let idx = ((sorted.len() - 1) as f64 * p).ceil() as usize;
    sorted[idx.min(sorted.len() - 1)]
}

fn measure(comp: &mut wp_render::Compositor, s: &Scenario, iters: usize) -> Result_ {
    let mut rgba = Vec::new();
    // Warmup: pipelines, caches, readback buffer allocation.
    for _ in 0..2 {
        comp.render_into(&s.project, s.width, s.height, None, &mut rgba)
            .expect("render failed");
    }
    let mut times = Vec::with_capacity(iters);
    for _ in 0..iters {
        let t = Instant::now();
        let report = comp
            .render_into(&s.project, s.width, s.height, None, &mut rgba)
            .expect("render failed");
        times.push(t.elapsed().as_secs_f64() * 1000.0);
        std::hint::black_box((report.width, rgba.len()));
    }
    times.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let median = percentile(&times, 0.5);
    let p95 = percentile(&times, 0.95);
    Result_ {
        median,
        p95,
        within_budget: median <= s.budget_ms,
        within_goal: median <= s.goal_ms,
    }
}

fn main() {
    let mut check = false;
    let mut json = false;
    let mut iters_override: Option<usize> = None;
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--check" => check = true,
            "--json" => json = true,
            "--help" | "-h" => {
                println!("usage: perf [--check] [--json] [--iters N]");
                return;
            }
            "--iters" => {
                let raw = args.next().unwrap_or_else(|| {
                    eprintln!("--iters requires a value");
                    std::process::exit(2);
                });
                iters_override = Some(raw.parse().unwrap_or_else(|_| {
                    eprintln!("invalid --iters value {raw:?}");
                    std::process::exit(2);
                }));
            }
            other => {
                eprintln!("unknown option {other:?}");
                std::process::exit(2);
            }
        }
    }

    let mut comp = wp_render::Compositor::new_headless().expect("no GPU compositor");
    let list = scenarios();
    let mut results = Vec::new();
    let mut failed = false;
    for s in &list {
        let iters = iters_override.unwrap_or(s.iters).max(1);
        let r = measure(&mut comp, s, iters);
        if check && !r.within_budget {
            failed = true;
        }
        results.push((s, r));
    }

    if json {
        let rows: Vec<serde_json::Value> = results
            .iter()
            .map(|(s, r)| {
                serde_json::json!({
                    "scenario": s.name,
                    "width": s.width,
                    "height": s.height,
                    "median_ms": (r.median * 100.0).round() / 100.0,
                    "p95_ms": (r.p95 * 100.0).round() / 100.0,
                    "budget_ms": s.budget_ms,
                    "goal_ms": s.goal_ms,
                    "within_budget": r.within_budget,
                    "within_goal": r.within_goal,
                })
            })
            .collect();
        println!("{}", serde_json::to_string_pretty(&rows).unwrap());
    } else {
        println!(
            "{:<22} {:>10} {:>10} {:>9} {:>9} {:>9} {:>7}",
            "scenario", "size", "median", "p95", "budget", "goal", "status"
        );
        for (s, r) in &results {
            let status = if !r.within_budget {
                "OVER"
            } else if r.within_goal {
                "goal"
            } else {
                "ok"
            };
            println!(
                "{:<22} {:>10} {:>8.2}ms {:>7.2}ms {:>7.1}ms {:>7.1}ms {:>7}",
                s.name,
                format!("{}x{}", s.width, s.height),
                r.median,
                r.p95,
                s.budget_ms,
                s.goal_ms,
                status
            );
        }
        let over = results.iter().filter(|(_, r)| !r.within_budget).count();
        let met = results.iter().filter(|(_, r)| r.within_goal).count();
        println!(
            "\n{} scenario(s): {} over budget, {} meeting goal",
            results.len(),
            over,
            met
        );
    }
    if failed {
        eprintln!("perf check failed: one or more scenarios exceeded their budget");
        std::process::exit(1);
    }
}
