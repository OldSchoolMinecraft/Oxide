use crate::renderer::FrameStats;
use std::{
    collections::VecDeque,
    fs::File,
    io::{BufWriter, Write},
    path::Path,
};
use web_time::Instant;

/// Rolling frame times. `observe` is O(1) every frame; percentiles are only
/// computed when something asks for a `summary` (the F3 panel, twice a second).
pub struct FrameMeter {
    /// Frame times in ms, oldest first, covering at most `WINDOW_MS`.
    samples: VecDeque<f32>,
    window_sum: f64,
    sorted: Vec<f32>,
    since_refresh: f64,
    frames_since_refresh: u32,
    /// Frames per second over the last half-second refresh, like Beta's counter.
    pub fps: f64,
    /// The most recent frame time.
    pub last_ms: f64,
}

/// The rolling window percentiles cover, and its sample cap (enough for 1600 fps).
pub const WINDOW_MS: f64 = 10_000.;
const WINDOW_CAP: usize = 16_384;

/// Statistics over the rolling window, so they describe the last `window_s` seconds.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FrameSummary {
    pub frames: usize,
    pub window_s: f64,
    pub avg_ms: f64,
    pub min_ms: f64,
    pub median_ms: f64,
    pub p99_ms: f64,
    pub max_ms: f64,
    /// 1000 / the mean of the slowest 1% of frames (at least one frame).
    pub low_1_fps: f64,
}
impl FrameSummary {
    pub fn avg_fps(&self) -> f64 {
        if self.avg_ms > 0. {
            1000. / self.avg_ms
        } else {
            0.
        }
    }
}

impl Default for FrameMeter {
    fn default() -> Self {
        Self {
            samples: VecDeque::with_capacity(1024),
            window_sum: 0.,
            sorted: Vec::new(),
            since_refresh: 0.,
            frames_since_refresh: 0,
            fps: 0.,
            last_ms: 0.,
        }
    }
}
impl FrameMeter {
    pub fn observe(&mut self, seconds: f64) {
        if !seconds.is_finite() || seconds <= 0. {
            return;
        }
        let ms = seconds * 1000.;
        self.last_ms = ms;
        self.samples.push_back(ms as f32);
        self.window_sum += ms;
        while self.samples.len() > WINDOW_CAP
            || (self.samples.len() > 1 && self.window_sum > WINDOW_MS)
        {
            self.window_sum -= f64::from(self.samples.pop_front().unwrap_or_default());
        }
        self.since_refresh += seconds;
        self.frames_since_refresh += 1;
        if self.since_refresh + 1e-9 >= 0.5 || self.fps == 0. {
            self.fps = f64::from(self.frames_since_refresh) / self.since_refresh;
            self.since_refresh = 0.;
            self.frames_since_refresh = 0;
        }
    }

    /// Sorts a copy of the window into a reused buffer.
    pub fn summary(&mut self) -> FrameSummary {
        if self.samples.is_empty() {
            return FrameSummary::default();
        }
        self.sorted.clear();
        self.sorted.extend(self.samples.iter().copied());
        self.sorted.sort_unstable_by(f32::total_cmp);
        let sorted = &self.sorted;
        let n = sorted.len();
        // Re-sum exactly so the running sum cannot drift over a long session.
        self.window_sum = sorted.iter().map(|&v| f64::from(v)).sum();
        let at = |q: usize| f64::from(sorted[(n * q).div_ceil(100).saturating_sub(1)]);
        let slowest = n.div_ceil(100);
        let slow_mean = sorted[n - slowest..]
            .iter()
            .map(|&v| f64::from(v))
            .sum::<f64>()
            / slowest as f64;
        FrameSummary {
            frames: n,
            window_s: self.window_sum / 1000.,
            avg_ms: self.window_sum / n as f64,
            min_ms: f64::from(sorted[0]),
            median_ms: f64::from(sorted[(n - 1) / 2]),
            p99_ms: at(99),
            max_ms: f64::from(sorted[n - 1]),
            low_1_fps: 1000. / slow_mean,
        }
    }
}

/// Main-thread CPU work attributed to one frame, in ms. A frame's time (from one
/// redraw to the next) covers the previous redraw's work, recorded in
/// `FrameStats`, plus the update that ran between the two redraws.
pub const PHASE_NAMES: [&str; PHASE_COUNT] = [
    "update",
    "chunks",
    "local world",
    "entities",
    "particles",
    "signs",
    "textures",
    "water sort",
    "culling",
    "sky",
    "ui",
    "encode",
    "acquire",
    "present",
];
pub const PHASE_COUNT: usize = 14;
/// Phases where the main thread mostly waits on the GPU or the display.
pub const WAIT_PHASES: [usize; 2] = [12, 13];

pub fn phase_times(stats: &FrameStats, update_ms: f64) -> [f32; PHASE_COUNT] {
    let local = stats.local.stream_ms + stats.local.tick_ms + stats.local.light_ms;
    [
        (update_ms - stats.chunk_ms - local).max(0.),
        stats.chunk_ms,
        local,
        stats.entity_mesh_ms,
        stats.particles_ms,
        stats.sign_text_ms,
        stats.texture_animation_ms,
        stats.water_prepare_ms,
        stats.visibility_ms,
        stats.atmosphere_ms,
        stats.ui_ms,
        stats.encode_ms,
        stats.surface_acquire_ms,
        stats.present_ms,
    ]
    .map(|ms| ms as f32)
}

/// The local world's work in the last update, and cumulative chunk generation.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LocalTiming {
    pub stream_ms: f64,
    pub tick_ms: f64,
    pub ticks: u32,
    pub light_ms: f64,
    /// Chunks the generation worker made, and its total time.
    pub generated_worker: (u64, f64),
    /// Chunks generated on the game thread because the worker had not made them.
    pub generated_main: (u64, f64),
}

/// Heap allocation counters, only with the `alloc-stats` feature.
pub fn allocations() -> Option<(u64, u64)> {
    #[cfg(feature = "alloc-stats")]
    {
        use std::sync::atomic::Ordering::Relaxed;
        Some((
            counting::ALLOCS.load(Relaxed),
            counting::BYTES.load(Relaxed),
        ))
    }
    #[cfg(not(feature = "alloc-stats"))]
    {
        None
    }
}

#[cfg(feature = "alloc-stats")]
mod counting {
    use crate::alloc_report::Reporting;
    use std::alloc::{GlobalAlloc, Layout, System};
    use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
    pub static ALLOCS: AtomicU64 = AtomicU64::new(0);
    pub static BYTES: AtomicU64 = AtomicU64::new(0);
    struct Counting;
    // Forwards to the allocator that reports a failure; the counters are relaxed atomics.
    unsafe impl GlobalAlloc for Counting {
        unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
            ALLOCS.fetch_add(1, Relaxed);
            BYTES.fetch_add(layout.size() as u64, Relaxed);
            unsafe { Reporting.alloc(layout) }
        }
        unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
            ALLOCS.fetch_add(1, Relaxed);
            BYTES.fetch_add(layout.size() as u64, Relaxed);
            unsafe { Reporting.alloc_zeroed(layout) }
        }
        unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
            ALLOCS.fetch_add(1, Relaxed);
            BYTES.fetch_add(size as u64, Relaxed);
            unsafe { Reporting.realloc(ptr, layout, size) }
        }
        unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
            unsafe { System.dealloc(ptr, layout) }
        }
    }
    #[global_allocator]
    static GLOBAL: Counting = Counting;
}

pub mod mod_time;

pub struct FrameLog {
    writer: BufWriter<File>,
    started: Instant,
    frame: u64,
    refreshed: Instant,
    rss_bytes: Option<u64>,
    /// The part of a rehearsal the frames are of.
    pub part: String,
}

// Sample the kernel's resident-set counter, not virtual address space. Other
// platforms explicitly leave this CSV cell empty; chunk payload is portable.
fn resident_bytes() -> Option<u64> {
    #[cfg(target_os = "linux")]
    {
        let status = std::fs::read_to_string("/proc/self/status").ok()?;
        let kib = status
            .lines()
            .find_map(|line| line.strip_prefix("VmRSS:"))?
            .split_whitespace()
            .next()?
            .parse::<u64>()
            .ok()?;
        kib.checked_mul(1024)
    }
    #[cfg(not(target_os = "linux"))]
    {
        None
    }
}
impl FrameLog {
    pub fn create(path: &Path) -> std::io::Result<Self> {
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent)?;
        }
        let mut writer = BufWriter::new(File::create(path)?);
        writeln!(
            writer,
            "frame,elapsed_ms,frame_ms,redraw_wall_ms,update_cpu_ms,water_prepare_ms,visible_chunks,total_chunks,water_index_bytes,x,y,z,entity_mesh_ms,entities,visible_entities,entity_mesh_bytes,chunk_pending,chunk_running,chunk_latency_ms,chunk_mesh_ms,chunk_accepted,chunk_discarded,chunk_payload_bytes,rss_bytes,sign_text_ms,sign_text_upload_bytes,texture_animation_ms,ui_ms,ui_upload_bytes,atmosphere_ms,surface_acquire_ms,cloud_mesh_upload_bytes,chunk_ms,chunk_uploads,particles_ms,visibility_ms,encode_ms,present_ms,terrain_draws,terrain_triangles,water_triangles,local_tick_ms,local_ticks,local_stream_ms,local_light_ms,scene_encode_ms,queue_submit_ms,cull_nodes,cull_branches,cull_skipped_sections,greedy_faces,greedy_quads,far_land_ms,far_land_draws,far_land_triangles,part,mods_ms{},mods_scripts,mods_beside_ms,mods_beside",
            mod_time::STAGES
                .map(|(_, name)| format!(",mods_{name}_ms"))
                .concat()
        )?;
        mod_time::begin();
        Ok(Self {
            writer,
            started: Instant::now(),
            frame: 0,
            refreshed: Instant::now(),
            rss_bytes: resident_bytes(),
            part: String::new(),
        })
    }
    pub fn record(
        &mut self,
        frame_ms: f64,
        redraw_ms: f64,
        update_ms: f64,
        stats: FrameStats,
        position: glam::Vec3,
        beside: Option<mod_time::Spent>,
    ) -> std::io::Result<()> {
        self.frame += 1;
        if self.refreshed.elapsed().as_secs_f64() >= 1. {
            self.writer.flush()?;
            self.rss_bytes = resident_bytes();
            self.refreshed = Instant::now();
        }
        let mods = mod_time::take();
        write!(
            self.writer,
            "{},{:.3},{frame_ms:.3},{redraw_ms:.3},{update_ms:.3},{:.3},{},{},{},{:.3},{:.3},{:.3},{:.3},{},{},{},{},{},{:.3},{:.3},{},{},{},{},{:.3},{},{:.3},{:.3},{},{:.3},{:.3},{},{:.3},{},{:.3},{:.3},{:.3},{:.3},{},{},{},{:.3},{},{:.3},{:.3},{:.3},{:.3},{},{},{},{},{},{:.3},{},{},{},{:.5}",
            self.frame,
            self.started.elapsed().as_secs_f64() * 1000.,
            stats.water_prepare_ms,
            stats.visible_chunks,
            stats.total_chunks,
            stats.water_index_bytes,
            position.x,
            position.y,
            position.z,
            stats.entity_mesh_ms,
            stats.entities,
            stats.visible_entities,
            stats.entity_mesh_bytes,
            stats.stream.pending,
            stats.stream.running,
            stats.stream.latency_ms,
            stats.stream.mesh_ms,
            stats.stream.accepted,
            stats.stream.discarded,
            stats.chunk_payload_bytes,
            self.rss_bytes.map_or_else(String::new, |n| n.to_string()),
            stats.sign_text_ms,
            stats.sign_text_upload_bytes,
            stats.texture_animation_ms,
            stats.ui_ms,
            stats.ui_upload_bytes,
            stats.atmosphere_ms,
            stats.surface_acquire_ms,
            stats.cloud_mesh_upload_bytes,
            stats.chunk_ms,
            stats.chunk_uploads,
            stats.particles_ms,
            stats.visibility_ms,
            stats.encode_ms,
            stats.present_ms,
            stats.terrain_draws,
            stats.terrain_triangles,
            stats.water_triangles,
            stats.local.tick_ms,
            stats.local.ticks,
            stats.local.stream_ms,
            stats.local.light_ms,
            stats.scene_encode_ms,
            stats.queue_submit_ms,
            stats.culling.nodes,
            stats.culling.branches_culled,
            stats.culling.sections_skipped,
            stats.stream.greedy.faces,
            stats.stream.greedy.quads,
            stats.far_land_ms,
            stats.far_land_draws,
            stats.far_land_triangles,
            self.part,
            mods.total,
        )?;
        for spent in mods.stages {
            write!(self.writer, ",{spent:.5}")?;
        }
        // What the mods' own thread did beside this one, which it did not wait for all of.
        let beside = beside.unwrap_or_default();
        writeln!(
            self.writer,
            ",{},{:.5},{}",
            mods.scripts, beside.total, beside.scripts
        )
    }
}

#[cfg(test)]
mod tests;
