//! Oxide's standard benchmark: one fixed scenario, measured the same way on every
//! machine, written as a versioned JSON record. The scenario, metric definitions
//! and schema are in DocOps docs/BENCHMARK.md; changing any of them bumps a version here.
//!
//! The run opens a new native singleplayer world in a temporary folder, from a fixed
//! world seed and a fixed seed for the world's own randoms, with fixed settings and
//! window size. After the terrain around spawn is generated and meshed, the camera
//! turns on a scripted path above spawn: a warmup, then identical timed passes.
//! Input is ignored; Esc or closing the window aborts and still writes a record.
use crate::{frame_metrics, renderer::FrameStats, settings::Settings};
use glam::{DVec3, Vec3};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use web_time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub mod engines;
pub mod forest;
pub mod lights;
pub mod loading;
pub mod rehearsal;
mod report;
mod system;

pub use report::Environment;

/// The record format. Bump on any incompatible change to the JSON layout.
pub const SCHEMA: &str = "oxide-benchmark";
pub const SCHEMA_VERSION: u32 = 1;
/// The workload. Bump when the world, path, durations or settings change: results of
/// different scenario versions are not comparable.
pub const SCENARIO: &str = "spawn-orbit";
pub const SCENARIO_VERSION: u32 = 1;

/// The world: GuiCreateWorld text for seed 173, Peaceful, and the clock value that
/// seeds World.rand (the spawn search), the mobs' randoms and the weather.
pub const WORLD_NAME: &str = "Oxide Benchmark";
pub const WORLD_SEED: &str = "173";
pub const RANDOM_SEED: i64 = 0x0B7E_1A73;
pub const DIFFICULTY: u8 = 0;
pub const USERNAME: &str = "Oxide_Benchmark";
/// The surface size in physical pixels, independent of display scaling.
pub const WIDTH: u32 = 1280;
pub const HEIGHT: u32 = 720;

/// The view scenarios: the same world and durations at a chosen render distance
/// (`--benchmark-view`), turning above spawn or flying a straight route
/// (`--benchmark-flight`). Bumped apart from `spawn-orbit`, which they leave alone.
pub const VIEW_SCENARIO_VERSION: u32 = 1;
/// The route: along +X at this many blocks a second, this high, looking from side to side.
const FLIGHT_SPEED: f64 = 32.;
const FLIGHT_HEIGHT: f64 = 120.;

/// What is run: the standard scenario unless a view distance or the route is asked for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Scenario {
    /// Render distance in chunks, or the default settings' if not given.
    pub view: Option<i32>,
    pub flight: bool,
    /// Build the scene of lamps about the spawn, at night (`lights`).
    pub lights: bool,
    /// Build this many BuildCraft engines about the spawn (`engines`), and whether they idle.
    pub engines: Option<(u32, bool)>,
    /// Grow a forest about the spawn (`forest`), with its leaves or without a leaf in the world.
    pub forest: Option<bool>,
    /// Fast graphics in place of Fancy.
    pub fast: bool,
    /// Lua mods are loaded: the one `--mod-dev` names.
    pub mods: bool,
    /// A shader pack is loaded: the one `--benchmark-shaders` names.
    pub shaders: bool,
    /// The route turns back at the end of each pass (`--benchmark-return`).
    pub back: bool,
    /// The run ends once the world has loaded (`--benchmark-load`).
    pub load: bool,
    /// The world is one kept from an earlier run (`--benchmark-world`).
    pub saved: bool,
}

impl Scenario {
    pub fn name(self) -> String {
        let mut name = match (self.view, self.flight) {
            (None, false) => SCENARIO.into(),
            (view, flight) => format!(
                "view-{}-{}",
                if flight { "flight" } else { "orbit" },
                view.map_or("default".into(), |view| view.to_string())
            ),
        };
        if self.lights {
            name += "-lights";
        }
        if let Some((count, idle)) = self.engines {
            name += &format!("-engines-{count}{}", if idle { "-idle" } else { "" });
        }
        if let Some(leaves) = self.forest {
            name += if leaves { "-forest" } else { "-forest-bare" };
        }
        if self.fast {
            name += "-fast";
        }
        if self.mods {
            name += "-mods";
        }
        if self.shaders {
            name += "-shaders";
        }
        if self.back {
            name += "-return";
        }
        if self.load {
            name += "-load";
        }
        if self.saved {
            name += "-saved";
        }
        name
    }
    pub fn version(self) -> u32 {
        if self == Self::default() {
            SCENARIO_VERSION
        } else {
            VIEW_SCENARIO_VERSION
        }
    }
}

/// Where the route has led, and where it looks, after `t` in the air. One that turns back is
/// out for a pass and back for the next.
fn flight(anchor: DVec3, t: Duration, back: bool) -> Pose {
    let t = t.as_secs_f64();
    let out = PASS.as_secs_f64();
    let gone = if back {
        out - (t % (2. * out) - out).abs()
    } else {
        t
    };
    let yaw = (60. * (std::f64::consts::TAU * t / ORBIT.as_secs_f64()).sin()).to_radians();
    let pitch = -12_f64.to_radians();
    Pose {
        position: DVec3::new(anchor.x + FLIGHT_SPEED * gone, FLIGHT_HEIGHT, anchor.z),
        direction: DVec3::new(
            pitch.cos() * yaw.cos(),
            pitch.sin(),
            pitch.cos() * yaw.sin(),
        )
        .as_vec3(),
        flying: true,
    }
}

/// How far above the player's eyes at spawn the camera turns, in blocks.
const CAMERA_RISE: f64 = 12.;
/// One full turn of the path; every pass is exactly one turn.
const ORBIT: Duration = Duration::from_secs(20);
const WARMUP: Duration = Duration::from_secs(15);
pub const PASSES: usize = 3;
const PASS: Duration = ORBIT;
/// The world must open within this.
const LOAD_TIMEOUT: Duration = Duration::from_secs(180);
/// The loaded chunks must stay unchanged, with at most `SETTLE_BACKLOG` dirty meshes,
/// for this long. World ticks (flowing water, spreading grass) keep a trickle of
/// remeshes going in a running world, so the queue is never exactly empty...
const SETTLE_QUIET: Duration = Duration::from_secs(5);
const SETTLE_BACKLOG: usize = 8;
/// ...within this, or the run is invalid (it is still measured).
const SETTLE_TIMEOUT: Duration = Duration::from_secs(180);
/// Fewer frames than this in a pass makes its percentiles meaningless.
const MIN_PASS_FRAMES: usize = 200;
/// Coefficient of variation of the passes' average FPS: a warning above the first,
/// invalid above the second.
const PASS_CV_WARN: f64 = 0.03;
const PASS_CV_LIMIT: f64 = 0.10;
/// Utilisation and memory sampling interval while measuring.
const SAMPLE_INTERVAL: Duration = Duration::from_millis(500);

/// The benchmark's settings: Oxide's defaults (Far distance, Fancy, smooth lighting,
/// clouds, shadows, all particles, 100% resolution, Auto mesh threads), uncapped, muted
/// and never read from or written to the player's options file.
pub fn settings(backend: Option<crate::settings::GraphicsBackend>) -> Settings {
    Settings {
        graphics_backend: backend.unwrap_or_default(),
        vsync: false,
        frame_limit: 0,
        volumes: [0; crate::sound_rules::Category::ALL.len()],
        difficulty: DIFFICULTY,
        fullscreen: false,
        debug_performance: false,
        texture_pack: String::new(),
        ..Settings::default()
    }
}

/// The scripted view at `t` into a turn: a full yaw circle while the view dips
/// between 2 and 22 degrees below the horizon twice per turn.
pub fn path_direction(t: Duration) -> Vec3 {
    let phase = (t.as_secs_f64() / ORBIT.as_secs_f64()).fract();
    let yaw = std::f64::consts::TAU * phase;
    let pitch = (-12. + 10. * (2. * std::f64::consts::TAU * phase).sin()).to_radians();
    DVec3::new(
        pitch.cos() * yaw.cos(),
        pitch.sin(),
        pitch.cos() * yaw.sin(),
    )
    .as_vec3()
}

/// What the game reports to the benchmark each update.
#[derive(Clone, Copy, Debug, Default)]
pub struct Progress {
    /// The world is open and the game screen shown.
    pub in_game: bool,
    pub eye: DVec3,
    pub chunks: usize,
    pub stream_pending: usize,
    pub stream_accepted: u64,
    pub generated_main: u64,
    pub world_time: i64,
    /// The shader pack asked for is not drawing yet.
    pub shaders_pending: bool,
    /// Chunks in view and not drawn, when they were counted.
    pub missing: Option<usize>,
}

/// Where the camera should be this update, from the settling phase on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    pub position: DVec3,
    pub direction: Vec3,
    /// The player is taken along, so the world streams in around the route.
    pub flying: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Window {
    FocusLost,
    Occluded,
    Resized,
    Minimized,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Phase {
    Loading,
    Settling {
        quiet_since: Option<Instant>,
        chunks: usize,
    },
    Warmup,
    Measuring(usize),
    Done,
}

impl Phase {
    fn name(self) -> &'static str {
        match self {
            Self::Loading => "loading",
            Self::Settling { .. } => "settling",
            Self::Warmup => "warmup",
            Self::Measuring(_) => "measuring",
            Self::Done => "done",
        }
    }
}

/// One measured pass: every frame interval, plus averages of the per-frame counters.
#[derive(Debug)]
struct Pass {
    started: Instant,
    ended: Option<Instant>,
    frames_ms: Vec<f32>,
    phase_sums: [f64; frame_metrics::PHASE_COUNT],
    update_ms: f64,
    visible_chunks: u64,
    terrain_draws: u64,
    terrain_triangles: u64,
    far_land_triangles: u64,
    water_triangles: u64,
    entities: u64,
    visible_entities: u64,
    cpu_start: Option<(Duration, Duration)>,
    cpu_end: Option<(Duration, Duration)>,
    start: Progress,
    end: Progress,
    stretch: loading::Stretch,
}

impl Pass {
    fn new(now: Instant, progress: Progress) -> Self {
        Self {
            started: now,
            ended: None,
            // About 2,000 FPS for a pass, so a fast machine never reallocates mid-pass.
            frames_ms: Vec::with_capacity(PASS.as_secs() as usize * 2000),
            phase_sums: [0.; frame_metrics::PHASE_COUNT],
            update_ms: 0.,
            visible_chunks: 0,
            terrain_draws: 0,
            terrain_triangles: 0,
            far_land_triangles: 0,
            water_triangles: 0,
            entities: 0,
            visible_entities: 0,
            cpu_start: crate::debug_overlay::cpu_times(),
            cpu_end: None,
            start: progress,
            end: progress,
            stretch: Default::default(),
        }
    }
    fn wall_s(&self) -> f64 {
        self.ended
            .map_or(0., |end| (end - self.started).as_secs_f64())
    }
}

/// One timestamped sample of the OS counters taken while measuring.
#[derive(Clone, Copy, Debug, Default)]
struct Sample {
    gpu_busy: Option<u32>,
    resident: Option<u64>,
}

pub struct Benchmark {
    output: PathBuf,
    root: PathBuf,
    scenario: Scenario,
    started_wall: SystemTime,
    started: Instant,
    phase: Phase,
    phase_started: Instant,
    anchor: Option<DVec3>,
    spawn: Option<DVec3>,
    passes: Vec<Pass>,
    samples: Vec<Sample>,
    last_sample: Option<Instant>,
    gpu_busy_source: Option<Option<PathBuf>>,
    gpu_vendor: u32,
    /// Window events, split by whether they happened while the camera path ran.
    events_idle: Vec<Window>,
    events_running: Vec<Window>,
    ignored_input: u64,
    settle_timed_out: bool,
    load_s: Option<f64>,
    settle_s: Option<f64>,
    aborted: Option<String>,
    progress: Progress,
    resident_start: Option<u64>,
    frame_log: bool,
    /// When the route was set out on.
    airborne: Option<Instant>,
    /// The scene of lamps has been asked for.
    scene_built: bool,
    /// A picture of the frame to save beside the record, once the camera is on its path; and
    /// whether it was.
    shot: Option<PathBuf>,
    /// The pack of `--benchmark-shaders`, until it is handed to the game to load.
    shaders: Option<PathBuf>,
    shader_pack: Option<String>,
    loading: loading::Loading,
    /// Where the world is taken from, or kept if none is there.
    keep: Option<PathBuf>,
}

impl Benchmark {
    /// Prepares an empty folder for the world. The output's folder is created now, so a
    /// path that cannot be written fails before the run rather than after it.
    pub fn new(output: PathBuf, frame_log: bool) -> anyhow::Result<Self> {
        if let Some(parent) = output.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent)?;
        }
        let started_wall = SystemTime::now();
        let nanos = started_wall
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let root =
            std::env::temp_dir().join(format!("oxide-benchmark-{}-{nanos:x}", std::process::id()));
        std::fs::create_dir_all(&root)?;
        let now = Instant::now();
        Ok(Self {
            output,
            root,
            scenario: Scenario::default(),
            started_wall,
            started: now,
            phase: Phase::Loading,
            phase_started: now,
            anchor: None,
            spawn: None,
            passes: Vec::with_capacity(PASSES),
            samples: Vec::new(),
            last_sample: None,
            gpu_busy_source: None,
            gpu_vendor: 0,
            events_idle: Vec::new(),
            events_running: Vec::new(),
            ignored_input: 0,
            settle_timed_out: false,
            load_s: None,
            settle_s: None,
            aborted: None,
            progress: Progress::default(),
            resident_start: None,
            frame_log,
            airborne: None,
            scene_built: false,
            shot: None,
            shaders: None,
            shader_pack: None,
            loading: Default::default(),
            keep: None,
        })
    }

    pub fn scenario(mut self, scenario: Scenario) -> Self {
        self.scenario = scenario;
        self
    }

    /// Runs in the world kept in `keep` (`--benchmark-world`), or keeps this run's there if
    /// there is none yet.
    pub fn in_world(mut self, keep: Option<PathBuf>) -> anyhow::Result<Self> {
        if let Some(keep) = &keep
            && keep.join("level.dat").is_file()
        {
            loading::copy(keep, &self.world_dir())?;
            self.scenario.saved = true;
        }
        self.keep = keep.filter(|_| !self.scenario.saved);
        Ok(self)
    }

    /// Where this run's world is to be kept.
    pub fn take_keep(&mut self) -> Option<PathBuf> {
        self.keep.take()
    }

    /// Whether the chunks in view are to be counted now.
    pub fn count_due(&mut self, now: Instant) -> bool {
        self.phase != Phase::Loading && self.loading.due(now)
    }

    /// Saves a picture of a frame beside the record (`--benchmark-shot`): the record's path
    /// with `.png` in place of `.json`.
    pub fn with_shot(mut self, shot: bool) -> Self {
        self.shot = shot.then(|| self.output.with_extension("png"));
        self
    }

    /// Loads this shader pack for the run (`--benchmark-shaders`); the run settles only
    /// once it draws.
    pub fn with_shaders(mut self, pack: Option<PathBuf>) -> Self {
        self.shader_pack = pack
            .as_ref()
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().into_owned());
        self.shaders = pack;
        self
    }

    /// The shader pack to start loading now, once the world is open.
    #[cfg(debug_assertions)]
    pub fn take_shaders(&mut self) -> Option<PathBuf> {
        if matches!(self.phase, Phase::Settling { .. }) {
            return self.shaders.take();
        }
        None
    }

    pub fn shader_pack(&self) -> Option<&str> {
        self.shader_pack.as_deref()
    }

    /// Where to save the picture now, once: three seconds into the warmup.
    pub fn take_shot(&mut self, now: Instant) -> Option<PathBuf> {
        if self.phase == Phase::Warmup && now - self.phase_started >= Duration::from_secs(3) {
            return self.shot.take();
        }
        None
    }

    /// Whether the scene of lamps is to be built now: once, when the land it stands on has
    /// come to rest. The run settles again after it.
    pub fn take_scene(&mut self, now: Instant) -> bool {
        let Phase::Settling {
            quiet_since: Some(quiet),
            chunks,
        } = self.phase
        else {
            return false;
        };
        let scenario = self.scenario;
        if !(scenario.lights || scenario.engines.is_some() || scenario.forest.is_some())
            || self.scene_built
            || now - quiet < SETTLE_QUIET / 2
        {
            return false;
        }
        self.scene_built = true;
        self.phase = Phase::Settling {
            quiet_since: None,
            chunks,
        };
        true
    }

    /// The temporary folder holding the world and the run's statistics; removed afterwards.
    /// What the run builds and how it goes.
    pub fn scenario_run(&self) -> Scenario {
        self.scenario
    }

    pub fn root(&self) -> &Path {
        &self.root
    }
    pub fn world_dir(&self) -> PathBuf {
        self.root.join("world")
    }
    pub fn set_gpu_vendor(&mut self, vendor: u32) {
        self.gpu_vendor = vendor;
    }
    pub fn finished(&self) -> bool {
        self.phase == Phase::Done
    }
    fn running(&self) -> bool {
        matches!(self.phase, Phase::Warmup | Phase::Measuring(_))
    }

    pub fn window_event(&mut self, event: Window) {
        if self.running() {
            self.events_running.push(event);
        } else {
            self.events_idle.push(event);
        }
    }
    pub fn ignore_input(&mut self) {
        self.ignored_input += 1;
    }
    /// Stops the run; `finish` still writes the record, marked aborted.
    pub fn abort(&mut self, reason: impl Into<String>, now: Instant) {
        if self.phase != Phase::Done {
            let phase = self.phase.name();
            self.aborted
                .get_or_insert_with(|| format!("{} while {phase}", reason.into()));
            self.close_pass(now);
            self.phase = Phase::Done;
        }
    }

    /// Advances the phases and returns the camera pose to apply, if the path has started.
    pub fn update(&mut self, now: Instant, progress: Progress) -> Option<Pose> {
        self.progress = progress;
        let in_phase = now - self.phase_started;
        if let Some(missing) = progress.missing {
            let count = missing as u32;
            match self.phase {
                Phase::Settling { .. } => {
                    self.loading.stretch.missing.push(count);
                    if missing == 0 {
                        let after = in_phase.as_secs_f64();
                        self.loading.drawn_s.get_or_insert(after);
                        if progress.stream_pending <= SETTLE_BACKLOG {
                            self.loading.done_s.get_or_insert(after);
                        }
                    }
                }
                Phase::Measuring(_) => {
                    if let Some(pass) = self.passes.last_mut() {
                        pass.stretch.missing.push(count);
                    }
                }
                _ => {}
            }
        }
        match self.phase {
            Phase::Loading if progress.in_game => {
                self.load_s = Some((now - self.started).as_secs_f64());
                self.spawn = Some(progress.eye);
                self.anchor = Some(progress.eye + DVec3::Y * CAMERA_RISE);
                self.enter(
                    Phase::Settling {
                        quiet_since: None,
                        chunks: progress.chunks,
                    },
                    now,
                );
            }
            Phase::Loading if in_phase > LOAD_TIMEOUT => {
                self.abort("load_timeout", now);
            }
            Phase::Settling {
                quiet_since,
                chunks,
            } => {
                let idle = progress.stream_pending <= SETTLE_BACKLOG
                    && !progress.shaders_pending
                    && self.shaders.is_none()
                    && progress.chunks == chunks
                    && progress.chunks > 0;
                let quiet_since = if idle {
                    quiet_since.or(Some(now))
                } else {
                    None
                };
                let settled = quiet_since.is_some_and(|since| now - since >= SETTLE_QUIET);
                if settled || in_phase > SETTLE_TIMEOUT {
                    self.settle_timed_out = !settled;
                    self.settle_s = Some(in_phase.as_secs_f64());
                    let next = if self.scenario.load {
                        Phase::Done
                    } else {
                        Phase::Warmup
                    };
                    self.enter(next, now);
                } else {
                    self.phase = Phase::Settling {
                        quiet_since,
                        chunks: progress.chunks,
                    };
                }
            }
            Phase::Warmup if in_phase >= WARMUP => {
                self.resident_start = crate::debug_overlay::native_memory().map(|m| m.0);
                self.passes.push(Pass::new(now, progress));
                self.enter(Phase::Measuring(0), now);
            }
            Phase::Measuring(pass) if in_phase >= PASS => {
                self.close_pass(now);
                if pass + 1 < PASSES {
                    self.passes.push(Pass::new(now, progress));
                    self.enter(Phase::Measuring(pass + 1), now);
                } else {
                    self.enter(Phase::Done, now);
                }
            }
            _ => {}
        }
        if matches!(self.phase, Phase::Measuring(_))
            && self
                .last_sample
                .is_none_or(|last| now - last >= SAMPLE_INTERVAL)
        {
            self.last_sample = Some(now);
            self.sample();
        }
        let anchor = self.anchor?;
        if self.scenario.flight {
            return match self.phase {
                Phase::Settling { .. } => Some(flight(anchor, Duration::ZERO, false)),
                Phase::Warmup | Phase::Measuring(_) => {
                    let started = *self.airborne.get_or_insert(now);
                    Some(flight(anchor, now - started, self.scenario.back))
                }
                _ => None,
            };
        }
        let t = match self.phase {
            Phase::Warmup | Phase::Measuring(_) => now - self.phase_started,
            Phase::Settling { .. } => Duration::ZERO,
            _ => return None,
        };
        Some(Pose {
            position: anchor,
            direction: path_direction(t),
            flying: false,
        })
    }

    fn enter(&mut self, phase: Phase, now: Instant) {
        self.phase = phase;
        self.phase_started = now;
    }

    fn close_pass(&mut self, now: Instant) {
        if let Some(pass) = self.passes.last_mut().filter(|p| p.ended.is_none()) {
            pass.ended = Some(now);
            pass.cpu_end = crate::debug_overlay::cpu_times();
            pass.end = self.progress;
        }
    }

    fn sample(&mut self) {
        let vendor = self.gpu_vendor;
        let gpu_busy = self
            .gpu_busy_source
            .get_or_insert_with(|| crate::debug_overlay::gpu_busy_source(vendor))
            .as_ref()
            .and_then(|path| std::fs::read_to_string(path).ok())
            .and_then(|text| text.trim().parse().ok());
        self.samples.push(Sample {
            gpu_busy,
            resident: crate::debug_overlay::native_memory().map(|m| m.0),
        });
    }

    /// Records one redraw: `frame_s` is the interval since the previous redraw, which
    /// `stats` and `update_ms` (the work done in that interval) describe.
    pub fn frame(&mut self, frame_s: f64, stats: &FrameStats, update_ms: f64) {
        if matches!(self.phase, Phase::Settling { .. })
            && self.loading.done_s.is_none()
            && frame_s.is_finite()
        {
            let stretch = &mut self.loading.stretch;
            stretch.frames_ms.push((frame_s * 1000.) as f32);
            stretch.work.push(loading::Work::of(stats));
        }
        let Phase::Measuring(_) = self.phase else {
            return;
        };
        let Some(pass) = self.passes.last_mut() else {
            return;
        };
        if !frame_s.is_finite() || frame_s <= 0. {
            return;
        }
        pass.frames_ms.push((frame_s * 1000.) as f32);
        pass.stretch.work.push(loading::Work::of(stats));
        for (sum, ms) in pass
            .phase_sums
            .iter_mut()
            .zip(frame_metrics::phase_times(stats, update_ms))
        {
            *sum += f64::from(ms);
        }
        pass.update_ms += update_ms;
        pass.visible_chunks += stats.visible_chunks as u64;
        pass.terrain_draws += stats.terrain_draws as u64;
        pass.terrain_triangles += stats.terrain_triangles as u64;
        pass.far_land_triangles += stats.far_land_triangles as u64;
        pass.water_triangles += stats.water_triangles as u64;
        pass.entities += stats.entities as u64;
        pass.visible_entities += stats.visible_entities as u64;
    }

    /// Writes the record (atomically, through a temporary file) and prints a summary.
    /// Returns whether the run is valid.
    pub fn finish(mut self, now: Instant, environment: &Environment) -> anyhow::Result<bool> {
        if self.phase != Phase::Done {
            self.abort("incomplete", now);
        }
        let record = report::build(&self, now, environment);
        let valid = record["validity"]["status"] == "valid";
        let text = serde_json::to_string_pretty(&record)? + "\n";
        let tmp = self.output.with_extension("json.tmp");
        std::fs::write(&tmp, text)?;
        std::fs::rename(&tmp, &self.output)?;
        report::print_summary(&record, &self.output);
        Ok(valid)
    }
}

/// Frame-time statistics. Percentiles are nearest-rank over the sorted intervals; an
/// x% low is 1000 / the mean of the slowest x% of frames (at least one frame), as in F3.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Summary {
    pub frames: usize,
    pub duration_s: f64,
    pub avg_fps: f64,
    pub mean_ms: f64,
    pub stddev_ms: f64,
    pub min_ms: f64,
    pub p50_ms: f64,
    pub p90_ms: f64,
    pub p95_ms: f64,
    pub p99_ms: f64,
    pub p99_9_ms: f64,
    pub max_ms: f64,
    pub low_1_fps: f64,
    pub low_0_1_fps: f64,
    /// Frames over max(2 x median, median + 5 ms), the F3 spike rule, and their share of time.
    pub stutters: usize,
    pub stutter_time_share: f64,
}

impl Summary {
    pub fn of(frames_ms: &[f32]) -> Self {
        let n = frames_ms.len();
        if n == 0 {
            return Self::default();
        }
        let mut sorted: Vec<f64> = frames_ms.iter().map(|&v| f64::from(v)).collect();
        sorted.sort_unstable_by(f64::total_cmp);
        let total: f64 = sorted.iter().sum();
        let mean = total / n as f64;
        let variance = sorted.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / n as f64;
        // Nearest rank: the smallest value with at least q of the frames at or below it.
        let rank = |per_mille: usize| sorted[(n * per_mille).div_ceil(1000).saturating_sub(1)];
        let low = |per_mille: usize| {
            let slowest = (n * per_mille).div_ceil(1000).max(1);
            1000. / (sorted[n - slowest..].iter().sum::<f64>() / slowest as f64)
        };
        let median = rank(500);
        let threshold = (median * 2.).max(median + 5.);
        let stutter: Vec<f64> = sorted.iter().copied().filter(|&v| v > threshold).collect();
        Self {
            frames: n,
            duration_s: total / 1000.,
            avg_fps: if total > 0. {
                n as f64 * 1000. / total
            } else {
                0.
            },
            mean_ms: mean,
            stddev_ms: variance.sqrt(),
            min_ms: sorted[0],
            p50_ms: median,
            p90_ms: rank(900),
            p95_ms: rank(950),
            p99_ms: rank(990),
            p99_9_ms: rank(999),
            max_ms: sorted[n - 1],
            low_1_fps: low(10),
            low_0_1_fps: low(1),
            stutters: stutter.len(),
            stutter_time_share: if total > 0. {
                stutter.iter().sum::<f64>() / total
            } else {
                0.
            },
        }
    }

    pub fn to_json(self) -> Value {
        let r = |v: f64| (v * 1000.).round() / 1000.;
        json!({
            "frames": self.frames,
            "duration_s": r(self.duration_s),
            "avg_fps": r(self.avg_fps),
            "low_1_fps": r(self.low_1_fps),
            "low_0_1_fps": r(self.low_0_1_fps),
            "frame_time_ms": {
                "mean": r(self.mean_ms),
                "stddev": r(self.stddev_ms),
                "min": r(self.min_ms),
                "p50": r(self.p50_ms),
                "p90": r(self.p90_ms),
                "p95": r(self.p95_ms),
                "p99": r(self.p99_ms),
                "p99_9": r(self.p99_9_ms),
                "max": r(self.max_ms),
            },
            "stutters": self.stutters,
            "stutter_time_share": (self.stutter_time_share * 1e6).round() / 1e6,
        })
    }
}

/// Mean, sample standard deviation and coefficient of variation.
pub fn spread(values: &[f64]) -> (f64, f64, f64) {
    let n = values.len();
    if n == 0 {
        return (0., 0., 0.);
    }
    let mean = values.iter().sum::<f64>() / n as f64;
    let sd = if n > 1 {
        (values.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / (n - 1) as f64).sqrt()
    } else {
        0.
    };
    (mean, sd, if mean > 0. { sd / mean } else { 0. })
}

/// RFC 3339 UTC with milliseconds, from the Unix epoch (Hinnant's civil_from_days).
pub fn utc(time: SystemTime) -> String {
    let since = time.duration_since(UNIX_EPOCH).unwrap_or_default();
    let secs = since.as_secs() as i64;
    let (days, rem) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{:03}Z",
        rem / 3600,
        rem / 60 % 60,
        rem % 60,
        since.subsec_millis()
    )
}

#[cfg(test)]
mod tests;
