//! The benchmark's JSON record and the rules that mark a run invalid.
use super::{
    Benchmark, HEIGHT, PASSES, Pass, SCHEMA, SCHEMA_VERSION, Summary, WIDTH, Window, spread,
    system, utc,
};
use crate::{
    frame_metrics::{PHASE_NAMES, WAIT_PHASES},
    settings::Settings,
};
use serde_json::{Map, Value, json};
use std::path::Path;
use web_time::Instant;

/// What the game knows about where the run happened, gathered when it ends.
pub struct Environment {
    pub adapter: Option<wgpu::AdapterInfo>,
    pub surface: Option<((u32, u32), wgpu::PresentMode, u32)>,
    pub scale_factor: Option<f64>,
    pub refresh_millihertz: Option<u32>,
    pub monitor: Option<String>,
    pub textures: String,
    pub mesh_workers: Option<usize>,
    pub settings: Settings,
    pub backend_override: bool,
    /// What the device has allocated, where the backend can tell.
    pub gpu_allocated: Option<u64>,
}

fn round(v: f64, places: i32) -> f64 {
    let scale = 10f64.powi(places);
    (v * scale).round() / scale
}

/// A finding that makes a run invalid (`errors`) or only qualifies it (`warnings`).
struct Findings {
    errors: Vec<Value>,
    warnings: Vec<Value>,
}
impl Findings {
    fn error(&mut self, code: &str, detail: impl Into<String>) {
        self.errors
            .push(json!({"code": code, "detail": detail.into()}));
    }
    fn warning(&mut self, code: &str, detail: impl Into<String>) {
        self.warnings
            .push(json!({"code": code, "detail": detail.into()}));
    }
}

fn pass_json(index: usize, pass: &Pass, summary: Summary, threads: usize) -> Value {
    let frames = pass.frames_ms.len().max(1) as f64;
    let wall = pass.wall_s();
    let cpu = pass.cpu_start.zip(pass.cpu_end).map(|(a, b)| {
        let pct = |end: std::time::Duration, start: std::time::Duration| {
            end.saturating_sub(start).as_secs_f64() / wall.max(1e-3) * 100.
        };
        let process = pct(b.0, a.0);
        json!({
            "process_percent_of_one_core": round(process, 1),
            "process_percent_of_all_cores": round(process / threads as f64, 1),
            "main_thread_percent": round(pct(b.1, a.1), 1),
        })
    });
    let phases: Map<String, Value> = PHASE_NAMES
        .iter()
        .zip(pass.phase_sums)
        .map(|(name, sum)| ((*name).to_owned(), json!(round(sum / frames, 4))))
        .collect();
    let average = |sum: u64| round(sum as f64 / frames, 1);
    // The main thread waiting in surface acquisition and presentation: a portable
    // sign of a GPU- (or display-) bound frame where no utilisation counter exists.
    let waits: f64 = WAIT_PHASES.iter().map(|&i| pass.phase_sums[i]).sum();
    let frame_total: f64 = pass.frames_ms.iter().map(|&v| f64::from(v)).sum();
    json!({
        "index": index,
        "wall_s": round(wall, 4),
        "summary": summary.to_json(),
        "cpu": cpu,
        "gpu_wait_share": round(if frame_total > 0. { waits / frame_total } else { 0. }, 4),
        "phase_mean_ms": phases,
        "update_mean_ms": round(pass.update_ms / frames, 4),
        "render_mean": {
            "visible_chunks": average(pass.visible_chunks),
            "terrain_draws": average(pass.terrain_draws),
            "terrain_triangles": average(pass.terrain_triangles),
            "far_land_triangles": average(pass.far_land_triangles),
            "water_triangles": average(pass.water_triangles),
            "entities": average(pass.entities),
            "visible_entities": average(pass.visible_entities),
        },
        "world": {
            "chunks_start": pass.start.chunks,
            "chunks_end": pass.end.chunks,
            "meshes_accepted": pass.end.stream_accepted.saturating_sub(pass.start.stream_accepted),
            "chunks_generated_on_main_thread":
                pass.end.generated_main.saturating_sub(pass.start.generated_main),
            "ticks": pass.end.world_time - pass.start.world_time,
        },
        "chunks": pass.stretch.json(),
        "frame_times_ms": pass.frames_ms.iter().map(|&v| round(f64::from(v), 4)).collect::<Vec<_>>(),
    })
}

fn present_mode_name(mode: wgpu::PresentMode) -> &'static str {
    match mode {
        wgpu::PresentMode::AutoVsync => "auto_vsync",
        wgpu::PresentMode::AutoNoVsync => "auto_no_vsync",
        wgpu::PresentMode::Fifo => "fifo",
        wgpu::PresentMode::FifoRelaxed => "fifo_relaxed",
        wgpu::PresentMode::Immediate => "immediate",
        wgpu::PresentMode::Mailbox => "mailbox",
    }
}

fn settings_json(s: &Settings) -> Value {
    json!({
        "graphics_backend": s.graphics_backend.label(),
        "render_distance": s.render_distance,
        "local_chunk_budget": s.chunk_budget,
        "view_chunks": s.view_chunks(),
        "full_detail_chunks": s.far_land().map(|(_, full)| full),
        "distant_land": s.distant_land,
        "land_detail": s.land_detail_times(),
        "entity_distance": s.entity_distance_times(),
        "fancy": s.fancy,
        "smooth_lighting": s.smooth_lighting,
        "clouds": s.clouds,
        "entity_shadows": s.entity_shadows,
        "particles": s.particles,
        "animations": s.animations,
        "frustum_culling": s.frustum_culling,
        "render_scale_percent": s.render_scale,
        "vsync": s.vsync,
        "low_latency": s.low_latency,
        "frame_limit": s.frame_limit,
        "chunk_uploads": s.chunk_uploads,
        "mesh_threads": s.mesh_threads,
        "prefer_integrated_gpu": s.prefer_integrated_gpu,
        "fov": s.fov,
        "gui_scale": s.gui_scale,
        "view_bobbing": s.view_bobbing,
        "minimap": s.minimap,
        "anaglyph": s.anaglyph,
        "texture_pack": s.texture_pack,
    })
}

pub(super) fn build(b: &Benchmark, now: Instant, env: &Environment) -> Value {
    let threads = std::thread::available_parallelism().map_or(1, usize::from);
    let summaries: Vec<Summary> = b.passes.iter().map(|p| Summary::of(&p.frames_ms)).collect();
    let pooled: Vec<f32> = b
        .passes
        .iter()
        .flat_map(|p| p.frames_ms.iter().copied())
        .collect();
    let overall = Summary::of(&pooled);
    let pass_fps: Vec<f64> = summaries.iter().map(|s| s.avg_fps).collect();
    let pass_low: Vec<f64> = summaries.iter().map(|s| s.low_1_fps).collect();
    let (fps_mean, fps_sd, fps_cv) = spread(&pass_fps);
    let (_, _, low_cv) = spread(&pass_low);

    let gpu_samples: Vec<f64> = b
        .samples
        .iter()
        .filter_map(|s| s.gpu_busy)
        .map(f64::from)
        .collect();
    let resident: Vec<u64> = b.samples.iter().filter_map(|s| s.resident).collect();
    let memory = crate::debug_overlay::native_memory();
    let os = system::os();
    let power = system::on_battery();
    let total_memory = memory.map(|m| m.2).or_else(system::total_memory);
    let cpu_model = crate::debug_overlay::cpu_model();
    let world_ticks: i64 = b
        .passes
        .iter()
        .map(|p| p.end.world_time - p.start.world_time)
        .sum();
    let measured_wall: f64 = b.passes.iter().map(Pass::wall_s).sum();

    let mut f = Findings {
        errors: Vec::new(),
        warnings: Vec::new(),
    };
    if let Some(reason) = &b.aborted {
        f.error("aborted", reason.clone());
    }
    // The `shaders` profile is the release build with the client's debug assertions on,
    // which shader packs need; an unoptimized client is what makes a run meaningless.
    if matches!(env!("OXIDE_OPT_LEVEL"), "0" | "1") {
        f.error(
            "debug_build",
            "Benchmarks need an optimized build (--release, or --profile shaders)",
        );
    } else if cfg!(debug_assertions) {
        f.warning(
            "debug_assertions",
            "The client was built with debug assertions (the shaders profile)",
        );
    }
    if cfg!(feature = "alloc-stats") {
        f.error(
            "alloc_stats_enabled",
            "The alloc-stats feature counts every allocation",
        );
    }
    if !b.scenario.load && b.passes.len() < PASSES || b.passes.iter().any(|p| p.ended.is_none()) {
        f.error(
            "incomplete",
            format!(
                "{} of {PASSES} passes completed",
                b.passes.iter().filter(|p| p.ended.is_some()).count()
            ),
        );
    }
    if b.settle_timed_out {
        f.error("settle_timeout", "Meshing never went idle around spawn");
    }
    for (kind, code, detail) in [
        (
            Window::FocusLost,
            "focus_lost",
            "The window lost focus during the run",
        ),
        (
            Window::Occluded,
            "window_occluded",
            "The window was hidden during the run",
        ),
        (
            Window::Minimized,
            "window_minimized",
            "The window was minimized during the run",
        ),
        (
            Window::Resized,
            "window_resized",
            "The window was resized during the run",
        ),
    ] {
        let count = b.events_running.iter().filter(|&&e| e == kind).count();
        if count > 0 {
            f.error(code, format!("{detail} ({count}x)"));
        }
        // A new window can resize once before its surface settles; only the final
        // size, checked below, matters before the path starts.
        if kind != Window::Resized && b.events_idle.contains(&kind) {
            f.warning(code, format!("{detail} while loading"));
        }
    }
    match env.surface {
        Some((size, mode, _)) => {
            if size != (WIDTH, HEIGHT) {
                f.error(
                    "surface_size",
                    format!("Surface was {}x{}, not {WIDTH}x{HEIGHT}", size.0, size.1),
                );
            }
            if matches!(
                mode,
                wgpu::PresentMode::Fifo | wgpu::PresentMode::FifoRelaxed
            ) {
                f.error(
                    "present_mode_capped",
                    "No uncapped present mode: frame rate is limited by the display",
                );
            }
        }
        None => f.error("no_surface", "No window surface was configured"),
    }
    for (i, s) in summaries.iter().enumerate() {
        if s.frames < super::MIN_PASS_FRAMES {
            f.error(
                "insufficient_frames",
                format!("Pass {i} recorded {} frames", s.frames),
            );
        }
    }
    if summaries.len() > 1 {
        // Each pass of the flown route covers other land, so only the turning ones compare.
        if fps_cv > super::PASS_CV_LIMIT && !b.scenario.flight {
            f.error(
                "inconsistent_passes",
                format!("Pass average FPS varied by {:.1}%", fps_cv * 100.),
            );
        } else if fps_cv > super::PASS_CV_WARN {
            f.warning(
                "inconsistent_passes",
                format!("Pass average FPS varied by {:.1}%", fps_cv * 100.),
            );
        }
    }
    if let Some(refresh) = env.refresh_millihertz.filter(|&r| r > 0) {
        let interval = 1e6 / f64::from(refresh);
        if overall.frames > 0 && (overall.p50_ms - interval).abs() / interval < 0.02 {
            f.warning(
                "refresh_locked",
                "Median frame time matches the display refresh; a driver may force VSync",
            );
        }
    }
    let first_pass = b.passes.first();
    let last_pass = b.passes.last();
    if let (Some(a), Some(z)) = (first_pass, last_pass) {
        if a.start.chunks != z.end.chunks {
            f.warning(
                "chunks_changed",
                format!(
                    "Loaded chunks went from {} to {}",
                    a.start.chunks, z.end.chunks
                ),
            );
        }
        if z.end.generated_main > a.start.generated_main {
            f.warning(
                "main_thread_generation",
                "Chunks were generated on the game thread while measuring",
            );
        }
    }
    if measured_wall > 0. && (world_ticks as f64) < measured_wall * 20. * 0.95 {
        f.warning(
            "world_behind",
            format!(
                "The world ran {world_ticks} ticks in {measured_wall:.1}s (20 per second expected)"
            ),
        );
    }
    if b.ignored_input > 0 {
        f.warning(
            "input_ignored",
            format!("{} input events were ignored", b.ignored_input),
        );
    }
    if b.frame_log {
        f.warning(
            "frame_log_enabled",
            "--frame-log adds per-frame CSV writes and timings",
        );
    }
    if env.backend_override {
        f.warning("backend_override", "--graphics-backend chose the backend");
    }
    match env!("OXIDE_GIT_DIRTY") {
        "false" => {}
        "true" => f.warning(
            "dirty_build",
            "Built from a working tree with uncommitted changes",
        ),
        _ => f.warning("unknown_revision", "The build has no git revision"),
    }
    match power {
        Some(true) => f.warning("on_battery", "Running on battery power"),
        None => f.warning("power_unknown", "Power source could not be read"),
        Some(false) => {}
    }
    if crate::debug_overlay::cpu_times().is_none() {
        f.warning(
            "cpu_metrics_unavailable",
            "Process CPU time is not available on this OS",
        );
    }
    let status = if b.aborted.is_some() {
        "aborted"
    } else if f.errors.is_empty() {
        "valid"
    } else {
        "invalid"
    };

    let adapter = env.adapter.as_ref();
    let gpu = adapter.map(|a| {
        json!({
            "name": a.name.trim(),
            "vendor_id": format!("0x{:04x}", a.vendor),
            "device_id": format!("0x{:04x}", a.device),
            "device_type": format!("{:?}", a.device_type),
            "backend": a.backend.to_str(),
            "driver": a.driver,
            "driver_info": a.driver_info,
        })
    });
    let backend = adapter.map_or("unknown", |a| a.backend.to_str());
    let surface = env.surface.map(|(size, mode, latency)| {
        json!({
            "width": size.0,
            "height": size.1,
            "present_mode": present_mode_name(mode),
            "frame_latency": latency,
        })
    });
    let hardware_key = format!(
        "{}|{}|{}|{}",
        cpu_model.as_deref().unwrap_or("unknown"),
        adapter.map_or("unknown", |a| a.name.trim()),
        backend,
        os.name
    );
    let finished_wall = b.started_wall + (now - b.started);
    let first_started = first_pass.map(|p| p.started);
    let (gpu_mean, _, _) = spread(&gpu_samples);
    json!({
        "schema": SCHEMA,
        "schema_version": SCHEMA_VERSION,
        "run_id": format!(
            "{}-{:x}-{:x}",
            utc(b.started_wall).replace([':', '-', '.'], ""),
            std::process::id(),
            b.started_wall.duration_since(web_time::UNIX_EPOCH).map_or(0, |d| d.subsec_nanos())
        ),
        "benchmark": {
            "scenario": b.scenario.name(),
            "scenario_version": b.scenario.version(),
            "comparability_key": format!(
                "{}/v{}/{WIDTH}x{HEIGHT}/{backend}",
                b.scenario.name(),
                b.scenario.version()
            ),
            "hardware_key": hardware_key,
            "warmup_s": super::WARMUP.as_secs_f64(),
            "passes": PASSES,
            "pass_s": super::PASS.as_secs_f64(),
            "camera_rise_blocks": super::CAMERA_RISE,
            "world_seed": super::WORLD_SEED,
            "random_seed": super::RANDOM_SEED,
            "difficulty": super::DIFFICULTY,
            "shader_pack": b.shader_pack(),
        },
        "timestamp": {
            "started_utc": utc(b.started_wall),
            "finished_utc": utc(finished_wall),
            "started_unix_ms": b.started_wall.duration_since(web_time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64),
        },
        "timeline_s": {
            "load": b.load_s.map(|v| round(v, 3)),
            "settle": b.settle_s.map(|v| round(v, 3)),
            "measure": round(measured_wall, 3),
            "total": round((now - b.started).as_secs_f64(), 3),
            "measure_started_after": first_started.map(|t| round((t - b.started).as_secs_f64(), 3)),
        },
        "build": {
            "product": "Oxide",
            "package": env!("CARGO_PKG_NAME"),
            "version": env!("CARGO_PKG_VERSION"),
            "git_revision": env!("OXIDE_GIT_REVISION"),
            "git_dirty": match env!("OXIDE_GIT_DIRTY") { "true" => Value::Bool(true), "false" => Value::Bool(false), _ => Value::Null },
            "profile": env!("OXIDE_BUILD_PROFILE"),
            "opt_level": env!("OXIDE_OPT_LEVEL"),
            "debug_assertions": cfg!(debug_assertions),
            "features": if cfg!(feature = "alloc-stats") { vec!["alloc-stats"] } else { Vec::new() },
            "target": env!("OXIDE_BUILD_TARGET"),
            "rustc": env!("OXIDE_RUSTC_VERSION"),
        },
        "system": {
            "os": {
                "family": std::env::consts::OS,
                "name": os.name,
                "version": os.version,
                "kernel": os.kernel,
                "arch": std::env::consts::ARCH,
            },
            "cpu": {
                "model": cpu_model,
                "logical_cores": threads,
            },
            "memory": { "total_bytes": total_memory },
            "gpu": gpu,
            "power": { "on_battery": power },
            "display": {
                "monitor": env.monitor,
                "refresh_hz": env.refresh_millihertz.map(|m| round(f64::from(m) / 1000., 3)),
                "scale_factor": env.scale_factor,
            },
        },
        "configuration": {
            "settings": settings_json(&env.settings),
            "surface": surface,
            "requested_surface": { "width": WIDTH, "height": HEIGHT },
            "textures": env.textures,
            "mesh_workers": env.mesh_workers,
        },
        "world": {
            "spawn_eye": b.spawn.map(|p| [round(p.x, 3), round(p.y, 3), round(p.z, 3)]),
            "camera": b.anchor.map(|p| [round(p.x, 3), round(p.y, 3), round(p.z, 3)]),
            "chunks_at_measure_start": first_pass.map(|p| p.start.chunks),
            "time_at_measure_start": first_pass.map(|p| p.start.world_time),
            "ticks_measured": world_ticks,
        },
        "loading": {
            "drawn_s": b.loading.drawn_s.map(|v| round(v, 3)),
            "done_s": b.loading.done_s.map(|v| round(v, 3)),
            "until_done": b.loading.stretch.json(),
        },
        "results": {
            "overall": overall.to_json(),
            "consistency": {
                "pass_avg_fps": pass_fps.iter().map(|&v| round(v, 3)).collect::<Vec<_>>(),
                "pass_avg_fps_mean": round(fps_mean, 3),
                "pass_avg_fps_stddev": round(fps_sd, 3),
                "pass_avg_fps_cv": round(fps_cv, 5),
                "pass_low_1_fps_cv": round(low_cv, 5),
            },
            "gpu": {
                "busy_percent_mean": (!gpu_samples.is_empty()).then(|| round(gpu_mean, 1)),
                "busy_percent_max": gpu_samples.iter().copied().reduce(f64::max),
                "samples": gpu_samples.len(),
                "source": if gpu_samples.is_empty() { Value::Null } else { json!("amdgpu gpu_busy_percent") },
            },
            "memory": {
                "resident_start_bytes": b.resident_start,
                "resident_end_bytes": resident.last(),
                "resident_max_bytes": resident.iter().max(),
                "peak_resident_bytes": memory.map(|m| m.3),
                "gpu_allocated_bytes": env.gpu_allocated,
            },
            "passes": b.passes.iter().zip(&summaries).enumerate()
                .map(|(i, (p, s))| pass_json(i, p, *s, threads))
                .collect::<Vec<_>>(),
        },
        "validity": {
            "status": status,
            "errors": f.errors,
            "warnings": f.warnings,
        },
    })
}

pub(super) fn print_summary(record: &Value, path: &Path) {
    let overall = &record["results"]["overall"];
    let status = record["validity"]["status"].as_str().unwrap_or("unknown");
    println!(
        "Benchmark {status}: {} FPS average, {} FPS 1% low, p99 {} ms, {} frames (pass CV {}).",
        overall["avg_fps"],
        overall["low_1_fps"],
        overall["frame_time_ms"]["p99"],
        overall["frames"],
        record["results"]["consistency"]["pass_avg_fps_cv"],
    );
    for error in record["validity"]["errors"]
        .as_array()
        .into_iter()
        .flatten()
    {
        println!("  error {}: {}", error["code"], error["detail"]);
    }
    for warning in record["validity"]["warnings"]
        .as_array()
        .into_iter()
        .flatten()
    {
        println!("  warning {}: {}", warning["code"], warning["detail"]);
    }
    println!("Record written to {}", path.display());
}

#[cfg(test)]
mod tests;
