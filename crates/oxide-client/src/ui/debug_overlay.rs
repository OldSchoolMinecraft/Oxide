//! Beta F3 layout. Native process memory replaces the Java heap counters. An Oxide
//! performance panel sits on the right under the memory lines; Shift+F3 adds the
//! per-phase main-thread breakdown.
use crate::{
    frame_metrics::{self, FrameMeter, FrameSummary, PHASE_COUNT, PHASE_NAMES, WAIT_PHASES},
    hud::{Builder, fit},
    protocol::{Pose, Version},
    renderer::FrameStats,
};
use std::collections::VecDeque;
use web_time::{Duration, Instant};

const TEXT: [f32; 3] = [0.88; 3];
const DIM: [f32; 3] = [0.63; 3];
const WARN: [f32; 3] = [1., 1., 0.33];
const BAD: [f32; 3] = [1., 0.33, 0.33];
/// How often the panel's text and rates are rebuilt, so numbers stay readable.
const PANEL_REFRESH: f32 = 0.5;

/// A frame well above the median, with the phase that took longest in it.
#[derive(Clone, Copy)]
struct Spike {
    at: Instant,
    ms: f32,
    phase: usize,
    phase_ms: f32,
}

/// Values accumulated between panel refreshes, so they are averages, not one frame.
#[derive(Default)]
struct Interval {
    frames: u32,
    frame_ms: f64,
    phase_ms: [f64; PHASE_COUNT],
    phase_peak: [f32; PHASE_COUNT],
}

#[derive(Default)]
pub struct DebugOverlay {
    pub hide_watermark: bool,
    /// The Performance settings toggle for the performance panel. When off, F3 is
    /// Beta's layout only and none of the panel's sampling runs.
    pub performance: bool,
    /// Shift+F3: show the per-phase breakdown.
    pub detailed: bool,
    /// The joined server's protocol, named on the first line. Singleplayer is Beta 1.7.3.
    pub version: Version,
    /// The seed of the player's own world. None on a server.
    pub seed: Option<i64>,
    renderer_backend: Option<wgpu::Backend>,
    gpu_vendor: u32,
    gpu_busy_source: Option<Option<std::path::PathBuf>>,
    hardware: Option<[String; 2]>,
    frames: VecDeque<[f32; 2]>,
    elapsed: f32,
    accepted: u64,
    updates: u64,
    memory: Option<[String; 2]>,
    peak_resident: Option<u64>,
    panel_elapsed: f32,
    interval: Interval,
    summary: FrameSummary,
    spikes: VecDeque<Spike>,
    cpu_sample: Option<(Instant, Duration, Duration)>,
    allocation_sample: Option<(u64, u64)>,
    generation_sample: Option<(Instant, frame_metrics::LocalTiming)>,
    pub panel: Vec<(String, [f32; 3])>,
    pub lines: [String; 5],
    pub pose: Pose,
}
impl DebugOverlay {
    pub fn set_adapter(&mut self, adapter: wgpu::AdapterInfo) {
        self.renderer_backend = Some(adapter.backend);
        self.gpu_vendor = adapter.vendor;
        self.gpu_busy_source = None;
        let gpu = adapter.name.trim();
        let cpu = cpu_model();
        self.hardware = Some([
            format!("CPU: {}", cpu.as_deref().unwrap_or(std::env::consts::ARCH)),
            format!("GPU: {}", if gpu.is_empty() { "Unknown" } else { gpu }),
        ]);
    }

    /// Called every frame while F3 is shown. `stats` and `update_ms` are the work
    /// done since the previous redraw, which is what `seconds` measures.
    #[allow(clippy::too_many_arguments)]
    pub fn update(
        &mut self,
        seconds: f32,
        update_ms: f64,
        meter: &mut FrameMeter,
        stats: FrameStats,
        pose: Pose,
        counts: [usize; 2],
        (vsync, frame_limit): (bool, u16),
    ) {
        let [particles, chunks] = counts;
        let frame_ms = seconds * 1000.;
        if self.frames.len() == 512 {
            self.frames.pop_front();
        }
        self.frames.push_back([frame_ms, update_ms as f32]);
        self.elapsed += seconds;
        if self.elapsed >= 1. || self.memory.is_none() {
            self.updates = stats.stream.accepted.saturating_sub(self.accepted);
            self.accepted = stats.stream.accepted;
            let memory = native_memory();
            self.memory = memory.and_then(memory_lines);
            self.peak_resident = memory.map(|m| m.3);
            self.elapsed = 0.;
        }
        if self.performance {
            self.sample_performance(seconds, update_ms, meter, &stats, (vsync, frame_limit));
        } else if !self.panel.is_empty() {
            self.reset_performance();
        }
        self.pose = pose;
        self.lines = [
            format!(
                "Minecraft {} (Rust) ({:.0} fps, {} chunk updates)",
                self.version.name(),
                meter.fps,
                self.updates
            ),
            format!(
                "C: {}/{}. F: {}, O: 0, E: 0",
                stats.visible_chunks,
                stats.total_chunks,
                stats.total_chunks.saturating_sub(stats.visible_chunks)
            ),
            format!(
                "E: {}/{}. B: 0, I: {}",
                stats.visible_entities,
                stats.entities,
                stats.entities.saturating_sub(stats.visible_entities)
            ),
            format!("P: {particles}. T: All: {}", stats.entities),
            format!("MultiplayerChunkCache: {chunks}"),
        ];
    }

    /// The panel's per-frame work: phase totals, spike capture and, twice a
    /// second, the window statistics and OS counters.
    fn sample_performance(
        &mut self,
        seconds: f32,
        update_ms: f64,
        meter: &mut FrameMeter,
        stats: &FrameStats,
        (vsync, frame_limit): (bool, u16),
    ) {
        let frame_ms = seconds * 1000.;
        let phases = frame_metrics::phase_times(stats, update_ms);
        let interval = &mut self.interval;
        interval.frames += 1;
        interval.frame_ms += f64::from(frame_ms);
        for (i, &ms) in phases.iter().enumerate() {
            interval.phase_ms[i] += f64::from(ms);
            interval.phase_peak[i] = interval.phase_peak[i].max(ms);
        }
        let now = Instant::now();
        let median = self.summary.median_ms as f32;
        if self.summary.frames >= 30 && frame_ms > (median * 2.).max(median + 5.) {
            let (phase, &phase_ms) = phases
                .iter()
                .enumerate()
                .max_by(|a, b| a.1.total_cmp(b.1))
                .unwrap_or((0, &0.));
            if self.spikes.len() == 64 {
                self.spikes.pop_front();
            }
            self.spikes.push_back(Spike {
                at: now,
                ms: frame_ms,
                phase,
                phase_ms,
            });
        }
        let window = Duration::from_secs_f64(frame_metrics::WINDOW_MS / 1000.);
        while self.spikes.front().is_some_and(|s| now - s.at > window) {
            self.spikes.pop_front();
        }
        self.panel_elapsed += seconds;
        if self.panel_elapsed >= PANEL_REFRESH || self.panel.is_empty() {
            self.panel_elapsed = 0.;
            self.summary = meter.summary();
            self.refresh_panel(meter, stats, now, (vsync, frame_limit));
        }
    }

    /// Forgets the panel's samples, so turning it back on starts fresh.
    fn reset_performance(&mut self) {
        self.panel.clear();
        self.spikes.clear();
        self.interval = Interval::default();
        self.summary = FrameSummary::default();
        self.panel_elapsed = 0.;
        self.cpu_sample = None;
        self.allocation_sample = None;
        self.generation_sample = None;
    }

    fn refresh_panel(
        &mut self,
        meter: &FrameMeter,
        stats: &FrameStats,
        now: Instant,
        (vsync, frame_limit): (bool, u16),
    ) {
        let interval = std::mem::take(&mut self.interval);
        let frames = f64::from(interval.frames.max(1));
        let frame_avg = interval.frame_ms / frames;
        let phase_avg = interval.phase_ms.map(|ms| ms / frames);
        let s = self.summary;
        let panel = &mut self.panel;
        panel.clear();

        // Frame pacing: the 0.5 s rate, then rolling-window statistics.
        let low_color = if s.low_1_fps < 30. {
            BAD
        } else if s.low_1_fps < s.avg_fps() * 0.5 {
            WARN
        } else {
            TEXT
        };
        panel.push((
            format!(
                "FPS: {:.0} (avg {:.0}, 1% low {:.0})",
                meter.fps,
                s.avg_fps(),
                s.low_1_fps
            ),
            low_color,
        ));
        panel.push((
            format!(
                "Frame: {:.2} ms (avg {:.2}, median {:.2})",
                meter.last_ms, s.avg_ms, s.median_ms
            ),
            TEXT,
        ));
        panel.push((
            format!(
                "min {:.2} / p99 {:.2} / max {:.2} ms over {:.1}s",
                s.min_ms, s.p99_ms, s.max_ms, s.window_s
            ),
            if s.p99_ms > s.median_ms * 2. {
                WARN
            } else {
                DIM
            },
        ));

        // Process utilisation, sampled from the OS.
        let mut usage = Vec::new();
        if let Some((process, main)) = cpu_times() {
            if let Some((then, last_process, last_main)) = self.cpu_sample {
                let wall = (now - then).as_secs_f64().max(1e-3);
                // Threads' worth of work: CPU time used per second of wall time.
                let busy = |a: Duration, b: Duration| a.saturating_sub(b).as_secs_f64() / wall;
                let threads = std::thread::available_parallelism().map_or(1, usize::from);
                usage.push(cpu_line(
                    busy(process, last_process),
                    busy(main, last_main),
                    threads,
                ));
            }
            self.cpu_sample = Some((now, process, main));
        }
        if let Some(source) = self
            .gpu_busy_source
            .get_or_insert_with(|| gpu_busy_source(self.gpu_vendor))
            && let Some(busy) = std::fs::read_to_string(source)
                .ok()
                .and_then(|text| text.trim().parse::<u32>().ok())
        {
            usage.push(format!("GPU busy: {busy}%"));
        }
        for line in usage {
            panel.push((line, TEXT));
        }
        let mut memory = self
            .peak_resident
            .map(|peak| format!("Peak memory: {}MB", peak / (1024 * 1024)))
            .unwrap_or_default();
        if let Some(sample) = frame_metrics::allocations() {
            if let Some(last) = self.allocation_sample {
                let count = sample.0.saturating_sub(last.0) as f64 / frames;
                let bytes = sample.1.saturating_sub(last.1) as f64 / frames;
                if !memory.is_empty() {
                    memory.push_str(", ");
                }
                memory.push_str(&format!("allocs {count:.0}/frame ({:.1}KB)", bytes / 1024.));
            }
            self.allocation_sample = Some(sample);
        }
        if !memory.is_empty() {
            panel.push((memory, TEXT));
        }

        // World work.
        let stream = stats.stream;
        panel.push((
            format!(
                "Mesh: {} dirty, {}/s ({:.1}ms), latency {:.0}ms",
                stream.pending, self.updates, stream.mesh_ms, stream.latency_ms
            ),
            if stream.pending > 64 || stream.latency_ms > 500. {
                WARN
            } else {
                TEXT
            },
        ));
        panel.push((
            format!(
                "Workers: {}/{} busy; chunk data {:.1} MiB",
                stream.running,
                stream.workers,
                stats.chunk_payload_bytes as f64 / 1048576.
            ),
            TEXT,
        ));
        panel.push((
            format!(
                "Terrain: {} draws, {:.0}k tris; water {:.0}k tris",
                stats.terrain_draws,
                stats.terrain_triangles as f64 / 1000.,
                stats.water_triangles as f64 / 1000.
            ),
            TEXT,
        ));
        if stats.far_land_draws > 0 {
            panel.push((
                format!(
                    "Far land: {} draws, {:.0}k tris, {:.2}ms",
                    stats.far_land_draws,
                    stats.far_land_triangles as f64 / 1000.,
                    stats.far_land_ms
                ),
                TEXT,
            ));
        }
        let culling = stats.culling;
        panel.push((
            format!(
                "Culling: {}/{} sections, {} nodes, {} branches cut ({} sections)",
                stats.visible_chunks,
                stats.total_chunks,
                culling.nodes,
                culling.branches_culled,
                culling.sections_skipped
            ),
            TEXT,
        ));
        if stream.greedy.faces > 0 {
            panel.push((
                format!(
                    "Greedy: {} cube faces in {} quads (last mesh)",
                    stream.greedy.faces, stream.greedy.quads
                ),
                TEXT,
            ));
        }
        if let Some((width, height)) = stats.scaled_scene_size {
            panel.push((format!("World resolution: {width}x{height}"), TEXT));
        }
        let local = stats.local;
        let previous = self.generation_sample.replace((now, local));
        if local.stream_ms + local.tick_ms + local.light_ms > 0. || local.generated_worker.0 > 0 {
            let per_tick = local.tick_ms / f64::from(local.ticks.max(1));
            let mut line = format!(
                "World: tick {per_tick:.1}ms, load {:.1}ms, light {:.1}ms",
                local.stream_ms, local.light_ms
            );
            let mut color = if per_tick > 50. { BAD } else { TEXT };
            if let Some((then, last)) = previous {
                let wall = (now - then).as_secs_f64().max(1e-3);
                let made = local
                    .generated_worker
                    .0
                    .saturating_sub(last.generated_worker.0)
                    + local.generated_main.0.saturating_sub(last.generated_main.0);
                let here = local.generated_main.0.saturating_sub(last.generated_main.0);
                let worker_avg = local.generated_worker.1 / local.generated_worker.0.max(1) as f64;
                line.push_str(&format!(
                    ", gen {:.0}/s ({worker_avg:.0}ms)",
                    made as f64 / wall
                ));
                if here > 0 {
                    line.push_str(&format!(", {here} on main"));
                    color = WARN;
                }
            }
            panel.push((line, color));
        }

        // Where the frame went, averaged since the last refresh.
        let waits: f64 = WAIT_PHASES.iter().map(|&i| phase_avg[i]).sum();
        let measured: f64 = phase_avg.iter().sum();
        let busy = measured - waits;
        let other = (frame_avg - measured).max(0.);
        let (top, top_ms) = phase_avg
            .iter()
            .enumerate()
            .filter(|(i, _)| !WAIT_PHASES.contains(i))
            .max_by(|a, b| a.1.total_cmp(b.1))
            .map_or(("none", 0.), |(i, &ms)| (PHASE_NAMES[i], ms));
        let slow = frame_avg > 1000. / 60.;
        let (verdict, color) = if waits > frame_avg * 0.4 {
            (
                if vsync {
                    format!("Waiting on GPU or VSync: {waits:.1} of {frame_avg:.1}ms")
                } else {
                    format!("GPU bound: CPU waits {waits:.1} of {frame_avg:.1}ms")
                },
                if slow && !vsync { WARN } else { TEXT },
            )
        } else if busy > frame_avg * 0.6 {
            (
                format!("CPU bound: main thread {busy:.1}ms, top {top} {top_ms:.1}ms"),
                if slow { WARN } else { TEXT },
            )
        } else if other > frame_avg * 0.4 {
            (
                if frame_limit > 0 {
                    format!("Frame limiter: idle {other:.1} of {frame_avg:.1}ms")
                } else {
                    // Outside the update and the redraw the loop sleeps until the window
                    // system asks for the next frame.
                    format!("Display: idle {other:.1} of {frame_avg:.1}ms (awaiting redraw)")
                },
                TEXT,
            )
        } else {
            (
                format!("No single bottleneck; top {top} {top_ms:.1}ms"),
                TEXT,
            )
        };
        panel.push((format!("Bound: {verdict}"), color));
        match self.spikes.iter().max_by(|a, b| a.ms.total_cmp(&b.ms)) {
            Some(worst) => panel.push((
                format!(
                    "Spikes: {} in {:.0}s, worst {:.1}ms ({} {:.1}ms) {:.0}s ago",
                    self.spikes.len(),
                    frame_metrics::WINDOW_MS / 1000.,
                    worst.ms,
                    PHASE_NAMES[worst.phase],
                    worst.phase_ms,
                    (now - worst.at).as_secs_f64()
                ),
                WARN,
            )),
            None => panel.push((
                format!("Spikes: none in {:.0}s", frame_metrics::WINDOW_MS / 1000.),
                DIM,
            )),
        }

        if self.detailed {
            panel.push(("Main thread ms, avg/peak (Shift+F3)".into(), DIM));
            let mut rows: Vec<_> = (0..PHASE_COUNT)
                .map(|i| {
                    (
                        PHASE_NAMES[i],
                        phase_avg[i],
                        f64::from(interval.phase_peak[i]),
                    )
                })
                .collect();
            rows.push(("other", other, 0.));
            for pair in rows.chunks(2) {
                let cell = |(name, avg, peak): (&str, f64, f64)| {
                    if peak > 0. {
                        format!("{name} {avg:.2}/{peak:.1}")
                    } else {
                        format!("{name} {avg:.2}")
                    }
                };
                let hot = pair
                    .iter()
                    .any(|&(_, avg, peak)| avg > frame_avg * 0.25 || peak > 16.);
                let line = pair
                    .iter()
                    .map(|&row| cell(row))
                    .collect::<Vec<_>>()
                    .join("  ");
                panel.push((line, if hot { WARN } else { DIM }));
            }
        }
    }

    pub fn build(&self, b: &mut Builder<'_>, size: (u32, u32), logical: (f32, f32)) {
        for (i, line) in self.lines.iter().enumerate() {
            let plain;
            let line = if i == 0 && self.hide_watermark {
                plain = line.replacen(" (Rust)", "", 1);
                &plain
            } else {
                line
            };
            b.text(line, 2., 2. + i as f32 * 10., [1.; 3]);
        }
        if let Some(backend) = self.renderer_backend {
            let name = match backend {
                wgpu::Backend::Dx12 => "DX12",
                wgpu::Backend::Vulkan => "Vulkan",
                wgpu::Backend::Metal => "Metal",
                wgpu::Backend::Gl => "OpenGL",
                other => other.to_str(),
            };
            b.text(&format!("Renderer: {name}"), 2., 52., [1.; 3]);
        }
        let mut right_y = 2.;
        if let Some(lines) = &self.memory {
            for line in lines {
                b.text(line, logical.0 - b.width(line) - 2., right_y, [0.88; 3]);
                right_y += 10.;
            }
        }
        right_y += 2.;
        for (line, color) in &self.panel {
            b.text(line, logical.0 - b.width(line) - 2., right_y, *color);
            right_y += 10.;
        }
        let mut coordinates_y = 64.;
        if let Some(lines) = &self.hardware {
            for (i, line) in lines.iter().enumerate() {
                let line = fit(line, b, logical.0 - 4.);
                b.text(&line, 2., 62. + i as f32 * 10., [1.; 3]);
            }
            coordinates_y += 20.;
        }
        let seed = self.seed.map(|seed| format!("Seed: {seed}"));
        for (i, line) in [
            format!("x: {}", self.pose.feet.x),
            format!("y: {}", self.pose.feet.y + 1.62),
            format!("z: {}", self.pose.feet.z),
            format!(
                "f: {}",
                ((self.pose.yaw * 4. / 360. + 0.5).floor() as i32) & 3
            ),
        ]
        .iter()
        .chain(&seed)
        .enumerate()
        {
            b.text(line, 2., coordinates_y + i as f32 * 8., [0.88; 3]);
        }
        // Minecraft.displayDebugInfo uses physical pixels and 200,000 ns/pixel.
        let scale = b.scale;
        b.scale = 1.;
        let bottom = size.1 as f32;
        let width = 512_f32.min(size.0 as f32);
        b.alpha([0., bottom - 83., width, 83.], [0.; 3], 0.125);
        b.alpha([0., bottom - 166., width, 83.], [0.125, 0., 0.], 0.125);
        let average = self.frames.iter().map(|f| f[0]).sum::<f32>() / 512. * 5.;
        b.alpha(
            [0., bottom - average, width, average],
            [0., 0.25, 0.],
            0.125,
        );
        for (i, [frame, cpu]) in self.frames.iter().enumerate().take(size.0 as usize) {
            let brightness = (i as f32 / 512.).powi(4);
            let height = (frame * 5.).min(bottom);
            let tint = if *frame > 1000. / 60. {
                [brightness, 0., 0.]
            } else {
                [0., brightness, 0.]
            };
            b.solid([i as f32, bottom - height, 1., height], tint);
            b.solid(
                [i as f32, bottom - height, 1., (cpu * 5.).min(height)],
                [brightness; 3],
            );
        }
        b.scale = scale;
    }
}

/// The panel's CPU line. `process` and `main` are threads' worth of work (1.0 is one
/// hardware thread kept busy). The process is shown as its share of the whole machine, as
/// a task manager shows it: one busy thread of twelve is 8%, not 100%.
fn cpu_line(process: f64, main: f64, threads: usize) -> String {
    let threads = threads.max(1);
    format!(
        "CPU: {:.0}% ({:.1} of {threads} threads), main thread {:.0}%",
        (process / threads as f64 * 100.).min(100.),
        process.min(threads as f64),
        (main * 100.).min(100.)
    )
}

/// Process CPU time and the calling (main) thread's CPU time.
#[cfg(target_os = "linux")]
pub(crate) fn cpu_times() -> Option<(Duration, Duration)> {
    // utime and stime are fields 14 and 15, after the parenthesised command name.
    let ticks = |path: &str| -> Option<u64> {
        let stat = std::fs::read_to_string(path).ok()?;
        let mut fields = stat.rsplit_once(')')?.1.split_whitespace().skip(11);
        let user = fields.next()?.parse::<u64>().ok()?;
        Some(user + fields.next()?.parse::<u64>().ok()?)
    };
    // USER_HZ is 100 on every Linux ABI.
    let time = |ticks: u64| Duration::from_millis(ticks * 10);
    Some((
        time(ticks("/proc/self/stat")?),
        time(ticks("/proc/thread-self/stat")?),
    ))
}
#[cfg(target_os = "windows")]
pub(crate) fn cpu_times() -> Option<(Duration, Duration)> {
    #[repr(C)]
    #[derive(Default)]
    struct FileTime {
        low: u32,
        high: u32,
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentProcess() -> *mut std::ffi::c_void;
        fn GetCurrentThread() -> *mut std::ffi::c_void;
        fn GetProcessTimes(
            process: *mut std::ffi::c_void,
            creation: *mut FileTime,
            exit: *mut FileTime,
            kernel: *mut FileTime,
            user: *mut FileTime,
        ) -> i32;
        fn GetThreadTimes(
            thread: *mut std::ffi::c_void,
            creation: *mut FileTime,
            exit: *mut FileTime,
            kernel: *mut FileTime,
            user: *mut FileTime,
        ) -> i32;
    }
    let total = |kernel: &FileTime, user: &FileTime| {
        let value = |t: &FileTime| (u64::from(t.high) << 32) | u64::from(t.low);
        // FILETIME counts 100 ns intervals.
        Duration::from_nanos((value(kernel) + value(user)) * 100)
    };
    let mut times: [FileTime; 8] = Default::default();
    let [a, b, c, d, e, f, g, h] = &mut times;
    // Both calls fill caller-owned FILETIME structures for pseudo-handles.
    unsafe {
        if GetProcessTimes(GetCurrentProcess(), a, b, c, d) == 0
            || GetThreadTimes(GetCurrentThread(), e, f, g, h) == 0
        {
            return None;
        }
    }
    Some((total(c, d), total(g, h)))
}
#[cfg(not(any(target_os = "linux", target_os = "windows")))]
pub(crate) fn cpu_times() -> Option<(Duration, Duration)> {
    None
}

/// amdgpu exposes `gpu_busy_percent`; other drivers have no portable counter.
/// The card must match the adapter's PCI vendor, or be the only candidate.
#[cfg(target_os = "linux")]
pub(crate) fn gpu_busy_source(vendor: u32) -> Option<std::path::PathBuf> {
    let mut candidates = Vec::new();
    for entry in std::fs::read_dir("/sys/class/drm").ok()?.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if !name.starts_with("card") || name.contains('-') {
            continue;
        }
        let device = entry.path().join("device");
        let busy = device.join("gpu_busy_percent");
        if !busy.exists() {
            continue;
        }
        let card_vendor = std::fs::read_to_string(device.join("vendor"))
            .ok()
            .and_then(|v| u32::from_str_radix(v.trim().trim_start_matches("0x"), 16).ok());
        candidates.push((busy, card_vendor));
    }
    if vendor != 0
        && let Some((path, _)) = candidates.iter().find(|(_, v)| *v == Some(vendor))
    {
        return Some(path.clone());
    }
    (candidates.len() == 1).then(|| candidates.remove(0).0)
}
#[cfg(not(target_os = "linux"))]
pub(crate) fn gpu_busy_source(_vendor: u32) -> Option<std::path::PathBuf> {
    None
}

pub(crate) fn cpu_model() -> Option<String> {
    let model = native_cpu_model()?;
    let model = model.trim();
    (!model.is_empty()).then(|| model.to_owned())
}

#[cfg(target_os = "windows")]
fn native_cpu_model() -> Option<String> {
    use std::os::windows::process::CommandExt;

    let reg = std::path::PathBuf::from(std::env::var_os("SystemRoot")?)
        .join("System32")
        .join("reg.exe");
    let output = std::process::Command::new(reg)
        .args([
            "query",
            r"HKLM\HARDWARE\DESCRIPTION\System\CentralProcessor\0",
            "/v",
            "ProcessorNameString",
        ])
        .creation_flags(0x08000000) // CREATE_NO_WINDOW
        .output()
        .ok()?;
    output.status.success().then_some(())?;
    let text = String::from_utf8_lossy(&output.stdout);
    let (_, name) = text.split_once("REG_SZ")?;
    Some(name.to_owned())
}

#[cfg(target_os = "linux")]
fn native_cpu_model() -> Option<String> {
    let info = std::fs::read_to_string("/proc/cpuinfo").ok()?;
    ["model name", "Hardware", "Processor"]
        .into_iter()
        .find_map(|key| {
            info.lines()
                .filter_map(|line| line.split_once(':'))
                .find(|(name, value)| name.trim() == key && !value.trim().is_empty())
                .map(|(_, value)| value.to_owned())
        })
}

#[cfg(target_os = "macos")]
fn native_cpu_model() -> Option<String> {
    let output = std::process::Command::new("/usr/sbin/sysctl")
        .args(["-n", "machdep.cpu.brand_string"])
        .output()
        .ok()?;
    output.status.success().then_some(())?;
    String::from_utf8(output.stdout).ok()
}

#[cfg(not(any(target_os = "windows", target_os = "linux", target_os = "macos")))]
fn native_cpu_model() -> Option<String> {
    None
}

fn memory_lines((resident, allocated, total, _): (u64, u64, u64, u64)) -> Option<[String; 2]> {
    let mb = 1024 * 1024;
    Some([
        format!(
            "Used memory: {}% ({}MB) of {}MB",
            resident * 100 / total,
            resident / mb,
            total / mb
        ),
        format!(
            "Allocated memory: {}% ({}MB)",
            allocated * 100 / total,
            allocated / mb
        ),
    ])
}
#[cfg(target_os = "linux")]
pub(crate) fn native_memory() -> Option<(u64, u64, u64, u64)> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    let memory = std::fs::read_to_string("/proc/meminfo").ok()?;
    let kib = |text: &str, key: &str| {
        text.lines()
            .find_map(|line| line.strip_prefix(key))?
            .split_whitespace()
            .next()?
            .parse::<u64>()
            .ok()?
            .checked_mul(1024)
    };
    Some((
        kib(&status, "VmRSS:")?,
        kib(&status, "VmData:")?,
        kib(&memory, "MemTotal:")?.max(1),
        kib(&status, "VmHWM:")?,
    ))
}
#[cfg(target_os = "windows")]
pub(crate) fn native_memory() -> Option<(u64, u64, u64, u64)> {
    #[repr(C)]
    struct MemoryStatus {
        length: u32,
        load: u32,
        total: u64,
        available: u64,
        page_total: u64,
        page_available: u64,
        virtual_total: u64,
        virtual_available: u64,
        extended: u64,
    }
    #[repr(C)]
    struct ProcessMemory {
        size: u32,
        faults: u32,
        peak: usize,
        working: usize,
        paged_peak: usize,
        paged: usize,
        nonpaged_peak: usize,
        nonpaged: usize,
        pagefile: usize,
        pagefile_peak: usize,
        private: usize,
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GlobalMemoryStatusEx(status: *mut MemoryStatus) -> i32;
        fn GetCurrentProcess() -> *mut std::ffi::c_void;
    }
    #[link(name = "psapi")]
    unsafe extern "system" {
        fn GetProcessMemoryInfo(
            process: *mut std::ffi::c_void,
            counters: *mut ProcessMemory,
            size: u32,
        ) -> i32;
    }
    // Both Windows APIs initialize fixed-size C structures; sizes are provided explicitly.
    unsafe {
        let mut status: MemoryStatus = std::mem::zeroed();
        status.length = std::mem::size_of::<MemoryStatus>() as u32;
        let mut process: ProcessMemory = std::mem::zeroed();
        process.size = std::mem::size_of::<ProcessMemory>() as u32;
        if GlobalMemoryStatusEx(&mut status) == 0
            || GetProcessMemoryInfo(GetCurrentProcess(), &mut process, process.size) == 0
        {
            return None;
        }
        Some((
            process.working as u64,
            process.private as u64,
            status.total.max(1),
            process.peak as u64,
        ))
    }
}
#[cfg(not(any(target_os = "linux", target_os = "windows")))]
pub(crate) fn native_memory() -> Option<(u64, u64, u64, u64)> {
    None
}

#[cfg(test)]
mod tests;
