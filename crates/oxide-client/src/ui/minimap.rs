//! Surface and cave maps of the chunks currently loaded by the client.
use crate::{
    block,
    chunk::{CHUNK_HEIGHT, Chunk},
    entities::{Entities, Kind},
    hud,
    mesh::Mesh,
    player_appearance::Look,
    terrain::Terrain,
};
use glam::{DVec3, IVec2, IVec3, Vec2};
use std::path::Path;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
    mpsc,
};
use web_time::{Duration, Instant};

pub const TEXTURE_SIDE: u32 = 384;
const SHALLOW_WATER: [f32; 3] = [0.08, 0.37, 0.69];
const DEEP_WATER: [f32; 3] = [0.025, 0.11, 0.36];
const ICE_COLOR: [f32; 3] = [0.57, 0.76, 0.91];
const WATER_SHADE_DEPTH: usize = 12;
pub const ZOOM: [f32; 6] = [0.5, 1., 1.5, 2., 4., 8.];
const ARROW_POINTS: [[f32; 2]; 3] = [[0., -5.], [-3., 3.], [3., 3.]];
pub const HEAD_ARROW: u8 = 4;
pub const PLAYER_MARKER_SHAPES: [(&str, &[[f32; 2]]); 5] = [
    ("Arrow", &ARROW_POINTS),
    ("Chevron", &[[0., 1.], [4., 3.], [0., -5.], [-4., 3.]]),
    ("Diamond", &[[0., -4.], [-3., 0.], [0., 4.], [3., 0.]]),
    (
        "Dot",
        &[
            [-1., -2.5],
            [-2.5, -1.],
            [-2.5, 1.],
            [-1., 2.5],
            [1., 2.5],
            [2.5, 1.],
            [2.5, -1.],
            [1., -2.5],
        ],
    ),
    (
        "Head Arrow",
        &[
            [0., -5.6],
            [1.7, -4.45],
            [2.3, -5.05],
            [0., -6.9],
            [-2.3, -5.05],
            [-1.7, -4.45],
        ],
    ),
];
pub const PLAYER_MARKER_COLORS: [(&str, [f32; 3]); 8] = [
    ("Red", [1., 0.22, 0.22]),
    ("Orange", [1., 0.5, 0.14]),
    ("Yellow", [1., 0.82, 0.32]),
    ("Green", [0.4, 0.95, 0.35]),
    ("Cyan", [0.25, 0.92, 1.]),
    ("Blue", [0.35, 0.58, 1.]),
    ("Purple", [0.78, 0.45, 1.]),
    ("White", [1.; 3]),
];
const WAYPOINT_LIMIT: usize = 128;
pub const RADAR_PLAYER: u8 = 1 << 1;
pub const RADAR_ANIMAL: u8 = 1 << 2;
pub const RADAR_MOB: u8 = 1 << 3;
pub const RADAR_SLIME: u8 = 1 << 4;
pub const RADAR_SQUID: u8 = 1 << 5;
pub const RADAR_ALL: u8 = 0b11_1110;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub struct Access(u8);

impl Access {
    pub const LOCAL: Self = Self(0b11_1111);

    pub fn multiplayer(grant: Option<Self>, unannounced: bool) -> Self {
        grant.unwrap_or(Self(if unannounced { RADAR_ALL } else { 0 }))
    }

    pub fn cave(self) -> bool {
        self.0 & 1 != 0
    }

    pub fn radar(self) -> bool {
        self.0 & RADAR_ALL != 0
    }

    pub fn radar_category(self, category: u8) -> bool {
        self.0 & category != 0
    }

    // Rei v1.8 ignores ordinary welcome text and checks the raw color-code sequence.
    pub fn from_welcome(message: &str) -> Option<Self> {
        for mut codes in message.split("§0§0").skip(1) {
            let mut access = 0;
            if let Some(end) = codes.find("§e§f") {
                codes = &codes[..end];
            } else {
                continue;
            }
            if codes.is_empty() {
                continue;
            }
            let mut valid = true;
            while !codes.is_empty() {
                let Some(code) = codes
                    .strip_prefix('§')
                    .and_then(|rest| rest.as_bytes().first().copied())
                else {
                    valid = false;
                    break;
                };
                match code {
                    b'1'..=b'6' => access |= 1 << (code - b'1'),
                    b'7'..=b'9' | b'a'..=b'd' => {}
                    _ => {
                        valid = false;
                        break;
                    }
                }
                codes = &codes['§'.len_utf8() + 1..];
            }
            if valid {
                return Some(Self(access));
            }
        }
        None
    }

    fn entity_color(self, kind: &Kind) -> Option<[f32; 3]> {
        let (flag, color) = match kind {
            Kind::Player(_) => (RADAR_PLAYER, [0., 1., 1.]),
            Kind::Mob(90..=93 | 95) => (RADAR_ANIMAL, [1.; 3]),
            Kind::Mob(94) => (RADAR_SQUID, [0., 0.25, 0.5]),
            Kind::Mob(55) => (RADAR_SLIME, [0.37, 0.63, 0.37]),
            Kind::Mob(48..=54 | 56..=57) => (RADAR_MOB, [1., 0., 0.]),
            _ => return None,
        };
        (self.0 & flag != 0).then_some(color)
    }
}

#[derive(Default)]
pub struct WorldOverlay<'a> {
    pub access: Access,
    pub entities: Option<&'a Entities>,
    pub appearances: Option<&'a crate::player_appearance::Appearances>,
    pub seed: Option<i64>,
}

pub struct Frame<'a> {
    pub size: (u32, u32),
    pub glyphs: &'a [u8; 256],
    pub now: Instant,
    pub world: WorldOverlay<'a>,
    pub palette: Option<&'a Palette>,
    pub local_look: Option<Look>,
}

#[derive(Clone)]
pub struct Palette(Vec<Option<[f32; 3]>>);

impl Palette {
    pub fn from_atlas(atlas: &image::RgbaImage) -> Self {
        // Square tiles, a 16th of the width (`assets::ATLAS_ROWS`): Beta's 256 are the first,
        // and the mods' blocks have theirs among them and in the rows below.
        let tile_width = atlas.width() / 16;
        let tile_height = tile_width;
        let tiles = (16 * atlas.height().checked_div(tile_height).unwrap_or(0)).max(256);
        let within = |tile: u32| (tile / 16 + 1) * tile_height <= atlas.height();
        Self(Vec::from_iter((0..tiles as usize).map(|tile| {
            if !within(tile as u32) {
                return None;
            }
            let mut sum = [0.; 3];
            let mut weight = 0.;
            let origin_x = tile as u32 % 16 * tile_width;
            let origin_y = tile as u32 / 16 * tile_height;
            for y in 0..tile_height.min(16) {
                for x in 0..tile_width.min(16) {
                    let pixel = atlas.get_pixel(
                        origin_x + (x * tile_width + tile_width / 2) / tile_width.min(16),
                        origin_y + (y * tile_height + tile_height / 2) / tile_height.min(16),
                    );
                    let alpha = f32::from(pixel[3]) / 255.;
                    for (out, channel) in sum.iter_mut().zip(pixel.0) {
                        *out += f32::from(channel) / 255. * alpha;
                    }
                    weight += alpha;
                }
            }
            (weight > 0.).then(|| sum.map(|value| value / weight))
        })))
    }
}

#[derive(Clone)]
pub struct Waypoint {
    pub name: String,
    pub position: [i32; 3],
    pub dimension: i8,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct View {
    zoom: u8,
    corner: u8,
    round: bool,
    heading_up: bool,
    player_marker_shape: u8,
    player_marker_color: u8,
    coordinates: bool,
    cave: bool,
    radar: bool,
    radar_heading: bool,
    radar_player_size: u8,
    radar_categories: u8,
    waypoints: bool,
    menu_hint: bool,
    transparent: bool,
    filtering: bool,
    map_scale: u8,
    compass_size: u8,
    coordinate_size: u8,
    menu_hint_size: u8,
    /// The minimap menu's key, which the hint names.
    menu_key: winit::keyboard::KeyCode,
    surface: SurfaceOptions,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct SurfaceOptions {
    relief: bool,
    biome: bool,
    depth: bool,
    lighting: bool,
    snow: bool,
    slime: bool,
}

impl Default for SurfaceOptions {
    fn default() -> Self {
        Self {
            relief: true,
            biome: true,
            depth: true,
            lighting: true,
            snow: true,
            slime: false,
        }
    }
}

impl Default for View {
    fn default() -> Self {
        Self {
            zoom: 1,
            corner: 1,
            round: false,
            heading_up: false,
            player_marker_shape: 0,
            player_marker_color: 0,
            coordinates: true,
            cave: false,
            radar: true,
            radar_heading: false,
            radar_player_size: 1,
            radar_categories: RADAR_PLAYER,
            waypoints: true,
            menu_hint: true,
            transparent: false,
            filtering: true,
            map_scale: 0,
            compass_size: 0,
            coordinate_size: 0,
            menu_hint_size: 0,
            menu_key: winit::keyboard::KeyCode::KeyM,
            surface: Default::default(),
        }
    }
}

#[derive(Default)]
pub struct Minimap {
    view: View,
    large: bool,
    sampled: Option<Sample>,
    raster_job: Option<RasterJob>,
    // Chunks inside the sampled or in-flight area changed after their snapshot.
    stale: bool,
    upload: Option<Upload>,
    zoom_notice: Option<Instant>,
    zoom: Option<(Instant, f32)>,
    scope: Option<String>,
    pub waypoints: Vec<Waypoint>,
}

#[derive(Clone, Copy)]
struct Sample {
    at: Instant,
    position: IVec2,
    side: u32,
    sky: u8,
    mode: RasterMode,
}

impl Sample {
    fn chunks(&self) -> (IVec2, IVec2) {
        let reach = IVec2::splat(self.side as i32 / 2 + 1);
        let chunk = |p: IVec2| IVec2::new(p.x.div_euclid(16), p.y.div_euclid(16));
        (chunk(self.position - reach), chunk(self.position + reach))
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct RasterMode {
    cave: bool,
    layer: Option<i32>,
    dimension: i8,
    surface: SurfaceOptions,
    seed: Option<i64>,
}

pub struct Upload {
    pub side: u32,
    pub rgba: Vec<u8>,
}

struct RasterJob {
    sample: Sample,
    done: mpsc::Receiver<(Sample, Upload)>,
    cancelled: Arc<AtomicBool>,
}

impl Drop for RasterJob {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }
}

impl Minimap {
    pub fn set_scope(&mut self, scope: String, path: &Path) -> anyhow::Result<()> {
        self.waypoints.clear();
        self.scope = Some(scope.clone());
        let all = read_waypoints(path)?;
        if let Some(points) = all.get(&scope).and_then(serde_json::Value::as_array) {
            self.waypoints.extend(
                points
                    .iter()
                    .filter_map(|point| {
                        let position = serde_json::from_value(point["position"].clone()).ok()?;
                        let name = point["name"]
                            .as_str()?
                            .chars()
                            .filter(|c| !c.is_control() && *c != '§')
                            .take(24)
                            .collect::<String>();
                        Some(Waypoint {
                            name,
                            position,
                            dimension: point["dimension"].as_i64()?.try_into().ok()?,
                        })
                    })
                    .take(WAYPOINT_LIMIT),
            );
        }
        Ok(())
    }

    pub fn add_waypoint(&mut self, waypoint: Waypoint, path: &Path) -> anyhow::Result<()> {
        anyhow::ensure!(
            self.waypoints.len() < WAYPOINT_LIMIT,
            "Waypoint limit reached"
        );
        let mut updated = self.waypoints.clone();
        updated.push(waypoint);
        self.save_waypoints(updated, path)
    }

    pub fn remove_waypoint(&mut self, index: usize, path: &Path) -> anyhow::Result<()> {
        let mut updated = self.waypoints.clone();
        anyhow::ensure!(index < updated.len(), "Waypoint has changed");
        updated.remove(index);
        self.save_waypoints(updated, path)
    }

    fn save_waypoints(&mut self, updated: Vec<Waypoint>, path: &Path) -> anyhow::Result<()> {
        let scope = self
            .scope
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("No world is open"))?;
        let mut all = read_waypoints(path)?;
        all.insert(scope.clone(), serde_json::Value::Array(updated.iter().map(|point| {
            serde_json::json!({"name":point.name, "position":point.position, "dimension":point.dimension})
        }).collect()));
        if let Some(parent) = path.parent() {
            crate::fs::create_dir_all(parent)?;
        }
        let temporary = path.with_extension("tmp");
        crate::fs::write(&temporary, serde_json::to_vec_pretty(&all)?)?;
        crate::fs::rename(temporary, path)?;
        self.waypoints = updated;
        Ok(())
    }

    pub fn configure(&mut self, settings: &crate::settings::Settings) {
        let view = View {
            zoom: settings.map_zoom,
            corner: settings.map_corner,
            round: settings.map_round,
            heading_up: settings.map_heading_up,
            player_marker_shape: settings.map_player_marker_shape,
            player_marker_color: settings.map_player_marker_color,
            coordinates: settings.map_coordinates,
            cave: settings.map_cave,
            radar: settings.map_radar,
            radar_heading: settings.map_radar_heading,
            radar_player_size: settings.map_radar_player_size,
            radar_categories: settings.map_radar_categories,
            waypoints: settings.map_waypoints,
            menu_hint: settings.map_menu_hint,
            transparent: settings.map_transparent,
            filtering: settings.map_filtering,
            map_scale: settings.map_scale,
            compass_size: settings.map_compass_size,
            coordinate_size: settings.map_coordinate_size,
            menu_hint_size: settings.map_menu_hint_size,
            menu_key: settings.bindings[crate::settings::MINIMAP_BINDINGS.start],
            surface: SurfaceOptions {
                relief: settings.map_relief,
                biome: settings.map_biome,
                depth: settings.map_depth,
                lighting: settings.map_lighting,
                snow: settings.map_snow,
                slime: settings.map_slime,
            },
        };
        self.view = view;
    }

    pub fn invalidate(&mut self) {
        self.sampled = None;
        self.upload = None;
        self.raster_job = None;
        self.stale = false;
    }

    /// Marks the map for redrawing when a changed chunk lies in its area.
    pub fn note_changed<'a>(&mut self, chunks: impl IntoIterator<Item = &'a (i32, i32)>) {
        let areas = [self.sampled, self.raster_job.as_ref().map(|job| job.sample)];
        let areas = areas
            .iter()
            .flatten()
            .map(Sample::chunks)
            .collect::<Vec<_>>();
        if self.stale || areas.is_empty() {
            return;
        }
        self.stale = chunks.into_iter().any(|&(x, z)| {
            areas.iter().any(|(first, last)| {
                (first.x..=last.x).contains(&x) && (first.y..=last.y).contains(&z)
            })
        });
    }

    pub fn toggle_large(&mut self) {
        self.large = !self.large;
    }

    pub fn take_upload(&mut self) -> Option<Upload> {
        self.upload.take()
    }

    fn prepare_raster(
        &mut self,
        terrain: &Terrain,
        palette: Option<&Palette>,
        sample: Sample,
        extent: f32,
    ) {
        if self.sampled.is_some_and(|old| old.mode != sample.mode) {
            self.sampled = None;
            self.upload = None;
        }
        if self
            .raster_job
            .as_ref()
            .is_some_and(|job| job.sample.mode != sample.mode)
        {
            self.raster_job = None;
        }
        self.poll_raster(sample.at);
        if self.raster_job.is_some() {
            return;
        }
        // Redraw when the view leaves the sampled margin, or (at most every 300 ms)
        // when chunks in the area or the sky darkness changed. An idle map stays put.
        if !self.sampled.is_none_or(|last| {
            (last.position - sample.position).abs().max_element() as f32 + extent + 3.
                > last.side as f32 / 2.
                || (self.stale || last.sky != sample.sky)
                    && sample.at.saturating_duration_since(last.at) >= Duration::from_millis(300)
        }) {
            return;
        }
        self.stale = false;
        // Reuse the world's immutable chunk snapshots while building the map on a worker.
        // The single pending job is cancelled on world or layer changes.
        let (first, last) = sample.chunks();
        let mut snapshot = Terrain::empty();
        snapshot.lighting = terrain.lighting.clone();
        for x in first.x..=last.x {
            for z in first.y..=last.y {
                if let Some(chunk) = terrain.chunks.get(&(x, z)) {
                    snapshot.chunks.insert((x, z), Arc::clone(chunk));
                }
            }
        }
        // The browser has no threads: the game thread draws the map itself.
        #[cfg(target_arch = "wasm32")]
        if let Some(upload) = rasterize(&snapshot, palette, sample, &AtomicBool::new(false)) {
            self.sampled = Some(sample);
            self.upload = Some(upload);
        }
        #[cfg(not(target_arch = "wasm32"))]
        self.start_raster_job(snapshot, palette, sample);
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn start_raster_job(&mut self, snapshot: Terrain, palette: Option<&Palette>, sample: Sample) {
        let palette = palette.cloned();
        let cancelled = Arc::new(AtomicBool::new(false));
        let stop = Arc::clone(&cancelled);
        let (send, done) = mpsc::sync_channel(1);
        if std::thread::Builder::new()
            .name("minimap-raster".into())
            .spawn(move || {
                if let Some(upload) = rasterize(&snapshot, palette.as_ref(), sample, &stop) {
                    let _ = send.send((sample, upload));
                }
            })
            .is_ok()
        {
            self.raster_job = Some(RasterJob {
                sample,
                done,
                cancelled,
            });
            self.poll_raster(sample.at);
        }
    }

    fn poll_raster(&mut self, now: Instant) {
        let Some(job) = &self.raster_job else { return };
        #[cfg(not(test))]
        let result = job.done.try_recv();
        // Keep frame-based tests deterministic while exercising the same snapshot and worker.
        #[cfg(test)]
        let result = job
            .done
            .recv()
            .map_err(|_| mpsc::TryRecvError::Disconnected);
        match result {
            Ok((sample, upload)) => {
                self.sampled = Some(Sample { at: now, ..sample });
                self.upload = Some(upload);
                self.raster_job = None;
            }
            Err(mpsc::TryRecvError::Empty) => {}
            Err(mpsc::TryRecvError::Disconnected) => self.raster_job = None,
        }
    }

    pub fn show_zoom(&mut self, now: Instant) {
        self.zoom_notice = Some(now + Duration::from_secs(3));
    }

    pub fn append_world_markers(
        &self,
        ui: &mut Mesh,
        camera: &crate::camera::Camera,
        dimension: i8,
        size: (u32, u32),
        glyphs: &[u8; 256],
    ) {
        if !self.view.waypoints {
            return;
        }
        let (scale, (width, height)) = hud::gui_size(size);
        let matrix = camera.relative_matrix(size.0 as f32 / size.1.max(1) as f32);
        let eye = camera.precise_position();
        let mut overlay = hud::Builder {
            mesh: std::mem::take(ui),
            scale,
            glyph_widths: glyphs,
        };
        for point in self
            .waypoints
            .iter()
            .filter(|point| point.dimension == dimension)
        {
            let target = IVec3::from_array(point.position).as_dvec3() + DVec3::new(0.5, 1.25, 0.5);
            let relative = (target - eye).as_vec3();
            let clip = matrix * relative.extend(1.);
            if clip.w <= 0. {
                continue;
            }
            let ndc = clip.truncate() / clip.w;
            if ndc.x.abs() > 0.85 || ndc.y.abs() > 0.82 {
                continue;
            }
            let screen = Vec2::new((ndc.x + 1.) * width / 2., (1. - ndc.y) * height / 2.);
            let label = format!("{} ({}m)", point.name, relative.length().round() as u32);
            let label_width = overlay.width(&label) + 6.;
            overlay.alpha(
                [
                    screen.x - label_width / 2.,
                    screen.y - 18.,
                    label_width,
                    11.,
                ],
                [0.06, 0.04, 0.1],
                0.7,
            );
            overlay.center(&label, screen.x, screen.y - 16., [0.96, 0.8, 1.]);
            overlay.solid([screen.x - 1., screen.y - 5., 2., 4.], [0.92, 0.52, 1.]);
        }
        *ui = overlay.mesh;
    }

    #[cfg(test)]
    pub fn append(
        &mut self,
        ui: &mut Mesh,
        terrain: &Terrain,
        pose: crate::protocol::Pose,
        size: (u32, u32),
        glyphs: &[u8; 256],
        now: Instant,
    ) {
        self.append_world(
            ui,
            terrain,
            pose,
            Frame {
                size,
                glyphs,
                now,
                world: WorldOverlay::default(),
                palette: None,
                local_look: None,
            },
        );
    }

    pub fn append_world(
        &mut self,
        ui: &mut Mesh,
        terrain: &Terrain,
        pose: crate::protocol::Pose,
        frame: Frame<'_>,
    ) {
        let Frame {
            size,
            glyphs,
            now,
            world,
            palette,
            local_look,
        } = frame;
        let cell = pose.feet.floor().as_ivec3();
        let (gui_scale, _) = hud::gui_size(size);
        let scale = match self.view.map_scale {
            0 => gui_scale,
            1 => (gui_scale / 2.).ceil(),
            fixed => f32::from(fixed),
        };
        let width = (size.0 as f32 / scale).ceil();
        let height = (size.1 as f32 / scale).ceil();
        let mut overlay = hud::Builder {
            mesh: std::mem::take(ui),
            scale,
            glyph_widths: glyphs,
        };
        let round = self.view.round && !self.large;
        let show_hint = self.view.menu_hint && !self.large;
        let coordinate_scale = text_scale(self.view.coordinate_size, scale);
        let hint_scale = text_scale(self.view.menu_hint_size, scale);
        let coordinate_height = if self.view.coordinates {
            9. * coordinate_scale
        } else {
            0.
        };
        let hint_height = if show_hint { 9. * hint_scale } else { 0. };
        let caption_height = coordinate_height
            + hint_height
            + if self.view.coordinates || show_hint {
                3.
            } else {
                0.
            };
        let map_width = if self.large {
            240_f32.min(width - 8.).min(height - 50.).max(1.)
        } else {
            64_f32.min(width - 8.).min(height - 10. - caption_height)
        };
        if map_width < 20. {
            *ui = overlay.mesh;
            return;
        }
        let radius = map_width / 2.;
        let left = if self.large {
            (width - map_width) / 2.
        } else if self.view.corner.is_multiple_of(2) {
            5.
        } else {
            width - map_width - 5.
        };
        let top = if self.large {
            (height - map_width) / 2. - 8.
        } else if self.view.corner < 2 {
            5.
        } else {
            height - map_width - 5. - caption_height
        };
        let center = Vec2::new(left + radius, top + radius);
        let position = IVec2::new(cell.x, cell.z);
        let show_cave = self.view.cave && world.access.cave();
        let cave_height = (pose.feet.y + crate::player::EYE_HEIGHT).floor() as i32;
        let layer = if show_cave {
            Some(cave_height)
        } else {
            (terrain.lighting.dimension == -1).then_some(cell.y)
        };
        let target_zoom = ZOOM[self.view.zoom as usize];
        let zoom = self.zoom.map_or(target_zoom, |(last, current)| {
            let elapsed = now.saturating_duration_since(last).as_secs_f32();
            let adjusted = current + (target_zoom - current) * (4. * elapsed).min(1.);
            if (adjusted - target_zoom).abs() < 0.0005 {
                target_zoom
            } else {
                adjusted
            }
        });
        self.zoom = Some((now, zoom));
        // Each source texel is a world column. The destination samples it in view space.
        let world_span = if self.large { 240. } else { 128. / zoom };
        let blocks_to_pixels = map_width / world_span;
        let rotating = self.view.heading_up && !self.large;
        let basis = if rotating {
            (pose.yaw + 180.).to_radians()
        } else {
            0.
        };
        let extent = world_span
            * 0.5
            * if rotating && !round {
                std::f32::consts::SQRT_2
            } else {
                1.
            };
        let side = ((extent * 2. + 24.).ceil() as u32)
            .next_multiple_of(16)
            .clamp(48, TEXTURE_SIDE);
        let sample = Sample {
            at: now,
            position,
            side,
            sky: terrain.lighting.sky_subtracted,
            mode: RasterMode {
                layer,
                cave: show_cave,
                dimension: terrain.lighting.dimension,
                surface: self.view.surface,
                seed: world.seed.filter(|_| self.view.surface.slime),
            },
        };
        self.prepare_raster(terrain, palette, sample, extent);
        let padded = radius + 2.;
        let corners = [
            Vec2::new(-padded, padded),
            Vec2::splat(padded),
            Vec2::new(padded, -padded),
            Vec2::splat(-padded),
        ];
        let (raster_side, uv) = self.sampled.map_or((0, [[0.; 2]; 4]), |sample| {
            let origin = sample.position - IVec2::splat(sample.side as i32 / 2);
            let offset = Vec2::new(
                (pose.feet.x - f64::from(origin.x)) as f32,
                (pose.feet.z - f64::from(origin.y)) as f32,
            );
            (
                sample.side,
                corners
                    .map(|corner| (offset + rotate(corner, basis) / blocks_to_pixels).to_array()),
            )
        });
        let first = overlay.mesh.vertices.len();
        // The HUD shader reads the shape, filtering, opacity and valid texture bounds.
        let flags = u32::from(round)
            | (u32::from(self.view.filtering) << 1)
            | (u32::from(self.view.transparent) << 2)
            | (raster_side << 3);
        overlay.quad(
            [left - 2., top - 2., map_width + 4., map_width + 4.],
            uv,
            53.,
            flags,
            [0.; 3],
        );
        for (vertex, corner) in overlay.mesh.vertices[first..].iter_mut().zip(corners) {
            vertex.tint = [corner.x, corner.y, radius];
            vertex.shade = 0.5 / scale;
            // The HUD flattens depth. Here Z carries the physical width of a terrain texel.
            vertex.position[2] = blocks_to_pixels * scale;
        }

        for waypoint in self
            .waypoints
            .iter()
            .filter(|point| self.view.waypoints && point.dimension == terrain.lighting.dimension)
        {
            let [x, _, z] = waypoint.position;
            let offset = rotate(
                Vec2::new(
                    (f64::from(x) + 0.5 - pose.feet.x) as f32,
                    (f64::from(z) + 0.5 - pose.feet.z) as f32,
                ),
                -basis,
            ) * blocks_to_pixels;
            let extent = if round {
                offset.length()
            } else {
                offset.abs().max_element()
            };
            let point = center + offset * ((radius - 8.) / extent.max(radius - 8.));
            overlay.solid([point.x - 2., point.y - 2., 4., 4.], [0.13, 0.12, 0.20]);
            overlay.solid([point.x - 1., point.y - 1., 2., 2.], [0.92, 0.52, 1.]);
            if self.large && extent < radius - 8. {
                overlay.center(&waypoint.name, point.x, point.y + 4., [0.96, 0.8, 1.]);
            }
        }
        if self.view.radar
            && let Some(entities) = world.entities
        {
            let access = Access(world.access.0 & self.view.radar_categories);
            let head_size = [4., 6., 8.][usize::from(self.view.radar_player_size)];
            for (id, entity) in &entities.tracked {
                if Some(*id) == entities.own_id || entity.dying() || entity.byte(0) & 0x20 != 0 {
                    continue;
                }
                let Some(color) = access.entity_color(&entity.kind) else {
                    continue;
                };
                let (feet, yaw) = entity.transform(now);
                let relative = (feet - pose.feet).as_vec3();
                let offset = rotate(Vec2::new(relative.x, relative.z), -basis) * blocks_to_pixels;
                let margin = if matches!(entity.kind, Kind::Player(_)) {
                    head_size
                        * if round {
                            std::f32::consts::FRAC_1_SQRT_2
                        } else {
                            0.5
                        }
                        + 1.5
                } else {
                    2.
                };
                if (if round {
                    offset.length()
                } else {
                    offset.abs().max_element()
                }) >= radius - margin
                {
                    continue;
                }
                let point = center + offset;
                let alpha = (1. - relative.y.abs() * 0.04).max(0.2);
                if let Kind::Player(name) = &entity.kind {
                    let look = world
                        .appearances
                        .and_then(|appearances| appearances.look(name));
                    skin_head(&mut overlay, point, head_size, look, alpha);
                } else if self.view.radar_heading {
                    let forward = rotate(Vec2::NEG_Y, yaw + std::f32::consts::PI - basis);
                    let angle = forward.y.atan2(forward.x) + std::f32::consts::FRAC_PI_2;
                    draw_marker(
                        &mut overlay,
                        point,
                        angle,
                        0.55,
                        color,
                        alpha,
                        &ARROW_POINTS,
                    );
                } else {
                    overlay.alpha([point.x - 1.5, point.y - 1.5, 3., 3.], color, alpha);
                }
            }
        }
        let heading = (pose.yaw + 180.).to_radians() - basis;
        draw_player_marker(
            &mut overlay,
            center,
            heading,
            1.,
            self.view.player_marker_shape,
            self.view.player_marker_color,
            local_look,
        );

        let compass_scale = text_scale(self.view.compass_size, scale);
        for (letter, direction) in [
            ("N", Vec2::NEG_Y),
            ("E", Vec2::X),
            ("S", Vec2::Y),
            ("W", Vec2::NEG_X),
        ] {
            let direction = rotate(direction, -basis);
            let point = center + direction * (radius - 5.);
            let color = if letter == "N" {
                [0.65, 0.94, 1.]
            } else {
                [1.; 3]
            };
            center_scaled_text(
                &mut overlay,
                letter,
                point - Vec2::Y * 4. * compass_scale,
                compass_scale,
                color,
            );
        }
        let caption = |overlay: &mut hud::Builder<'_>, text: &str, y: f32, size: f32, color| {
            let text_width = overlay.width(text).max(1.);
            let size = size.min((width - 6.) / text_width);
            let padding = (text_width * size / 2. + 3.).min(width / 2.);
            let anchor = Vec2::new(center.x.clamp(padding, width - padding), y);
            center_scaled_text(overlay, text, anchor, size, color);
        };
        let caption_y = top + map_width + 5.;
        if self.view.coordinates {
            caption(
                &mut overlay,
                &format!("X {:+}  Y {}  Z {:+}", cell.x, cell.y, cell.z),
                caption_y,
                coordinate_scale,
                [1.; 3],
            );
        }
        if show_hint {
            let hint_y = caption_y + coordinate_height;
            caption(
                &mut overlay,
                &format!("{} / Map", crate::gui::key_name(self.view.menu_key)),
                hint_y,
                hint_scale,
                [0.69, 0.85, 0.9],
            );
        }
        if self.zoom_notice.is_some_and(|until| now < until) && !self.large {
            let zoom = format!("{zoom:0.2}x");
            let label_width = overlay.width(&zoom) + 6.;
            overlay.alpha(
                [center.x - label_width / 2., top + 14., label_width, 11.],
                [0.03, 0.11, 0.15],
                0.83,
            );
            caption(&mut overlay, &zoom, top + 16., 1., [1.; 3]);
        }
        if show_cave && self.large {
            overlay.center(
                &format!("Cave level {cave_height}"),
                center.x,
                top - 11.,
                [0.8, 1., 0.8],
            );
        }
        *ui = overlay.mesh;
    }
}

fn text_scale(size: u8, gui_scale: f32) -> f32 {
    [0.5_f32, 0.75, 1.][usize::from(size)].max(0.625 / gui_scale)
}

pub(crate) fn draw_player_marker(
    overlay: &mut hud::Builder<'_>,
    center: Vec2,
    heading: f32,
    size: f32,
    shape: u8,
    color: u8,
    look: Option<Look>,
) {
    let (_, points) = PLAYER_MARKER_SHAPES[usize::from(shape)];
    let (_, tint) = PLAYER_MARKER_COLORS[usize::from(color)];
    draw_marker(overlay, center, heading, size, tint, 1., points);
    if shape == HEAD_ARROW {
        draw_head_ring(overlay, center, size, tint);
        skin_head(overlay, center, 4.5 * size, look, 1.);
    }
}

fn draw_head_ring(overlay: &mut hud::Builder<'_>, center: Vec2, size: f32, color: [f32; 3]) {
    const SIDES: u32 = 20;
    let scale = overlay.scale;
    let base = overlay.mesh.vertices.len() as u32;
    for i in 0..SIDES {
        let angle = std::f32::consts::TAU * i as f32 / SIDES as f32;
        let direction = Vec2::from_angle(angle);
        for radius in [4.1, 3.45] {
            let point = center + direction * (radius * size);
            overlay
                .mesh
                .vertices
                .push(marker_vertex(point, scale, color, 1.));
        }
        let outer = base + 2 * i;
        let next = base + 2 * ((i + 1) % SIDES);
        overlay
            .mesh
            .indices
            .extend([outer, outer + 1, next, next, outer + 1, next + 1]);
    }
}

fn skin_head(
    overlay: &mut hud::Builder<'_>,
    point: Vec2,
    size: f32,
    look: Option<Look>,
    alpha: f32,
) {
    let rect = [point.x - size / 2., point.y - size / 2., size, size];
    let layer = look.map_or((1 << 31) | crate::assets::Skin::Player as u32, |look| {
        look.layer
    });
    let first = overlay.mesh.vertices.len();
    for x in [8., 40.] {
        let uv =
            [[x, 16.], [x + 8., 16.], [x + 8., 8.], [x, 8.]].map(|uv| uv.map(|value| value / 64.));
        overlay.quad(rect, uv, 54., layer, [1.; 3]);
    }
    for vertex in &mut overlay.mesh.vertices[first..] {
        vertex.shade = alpha;
    }
}

fn center_scaled_text(
    overlay: &mut hud::Builder<'_>,
    text: &str,
    anchor: Vec2,
    size: f32,
    color: [f32; 3],
) {
    let first = overlay.mesh.vertices.len();
    overlay.center(text, anchor.x, anchor.y, color);
    let pivot = anchor * overlay.scale;
    for vertex in &mut overlay.mesh.vertices[first..] {
        vertex.position[0] = pivot.x + (vertex.position[0] - pivot.x) * size;
        vertex.position[1] = pivot.y + (vertex.position[1] - pivot.y) * size;
    }
}

fn rasterize(
    terrain: &Terrain,
    palette: Option<&Palette>,
    sample: Sample,
    cancelled: &AtomicBool,
) -> Option<Upload> {
    let side = sample.side as usize;
    let mode = sample.mode;
    let origin = sample.position - IVec2::splat(sample.side as i32 / 2);
    let mut rgba = vec![0; side * side * 4];
    let mut slime_chunks = std::collections::HashMap::new();
    // Relief reads the +X and -Z neighbours, so scan each column's height once.
    let limit = surface_limit(mode.layer);
    let heights = if mode.cave {
        Vec::new()
    } else {
        (-1..side as i32)
            .flat_map(|z| (0..=side as i32).map(move |x| IVec2::new(x, z)))
            .map(|offset| column_top(terrain, origin + offset, limit, mode.surface.snow))
            .collect()
    };
    let height_at = |pos: IVec2| {
        let local = pos - origin;
        heights[(local.y + 1) as usize * (side + 1) + local.x as usize]
    };
    for z in 0..side {
        if cancelled.load(Ordering::Relaxed) {
            return None;
        }
        for x in 0..side {
            let column = origin + IVec2::new(x as i32, z as i32);
            let color = if mode.cave {
                cave(terrain, column, mode.layer.unwrap())
            } else {
                surface(terrain, column, mode.surface, palette, height_at)
            };
            let Some(mut color) = color else { continue };
            if let Some(seed) = mode.seed.filter(|_| mode.dimension == 0 && !mode.cave) {
                let chunk = (column.x.div_euclid(16), column.y.div_euclid(16));
                if *slime_chunks
                    .entry(chunk)
                    .or_insert_with(|| crate::world_mobs::slime_chunk(seed, chunk.0, chunk.1))
                {
                    color[1] = (color[1] * 0.65 + 0.35).min(1.);
                }
            }
            let texel = &mut rgba[(z * side + x) * 4..][..4];
            for (dst, src) in texel.iter_mut().zip(color) {
                *dst = (src.clamp(0., 1.) * 255.).round() as u8;
            }
            texel[3] = 255;
        }
    }
    Some(Upload {
        side: sample.side,
        rgba,
    })
}

fn draw_marker(
    overlay: &mut hud::Builder<'_>,
    center: Vec2,
    angle: f32,
    size: f32,
    color: [f32; 3],
    alpha: f32,
    points: &[[f32; 2]],
) {
    let base = overlay.mesh.vertices.len() as u32;
    for &local in points {
        let point = center + rotate(Vec2::from_array(local) * size, angle);
        overlay
            .mesh
            .vertices
            .push(marker_vertex(point, overlay.scale, color, alpha));
    }
    for i in 1..points.len() as u32 - 1 {
        overlay.mesh.indices.extend([base, base + i, base + i + 1]);
    }
}

fn marker_vertex(point: Vec2, scale: f32, tint: [f32; 3], alpha: f32) -> crate::mesh::Vertex {
    crate::mesh::Vertex {
        #[cfg(debug_assertions)]
        prism: Default::default(),
        position: [point.x * scale, point.y * scale, 0.],
        position_low: [0.; 3],
        uv: [0.; 2],
        tint,
        shade: alpha,
        mode: 12.,
        tile: 0,
    }
}

fn read_waypoints(path: &Path) -> anyhow::Result<serde_json::Map<String, serde_json::Value>> {
    match crate::fs::read(path) {
        Ok(bytes) => Ok(serde_json::from_slice(&bytes)?),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(serde_json::Map::new()),
        Err(error) => Err(error.into()),
    }
}

fn rotate(vector: Vec2, angle: f32) -> Vec2 {
    let (sin, cos) = angle.sin_cos();
    Vec2::new(
        cos * vector.x - sin * vector.y,
        sin * vector.x + cos * vector.y,
    )
}

fn column(terrain: &Terrain, pos: IVec2) -> Option<(&Chunk, &[u8])> {
    let chunk = terrain
        .chunks
        .get(&(pos.x.div_euclid(16), pos.y.div_euclid(16)))?;
    let column = (pos.x.rem_euclid(16) * 16 + pos.y.rem_euclid(16)) as usize;
    let start = column * CHUNK_HEIGHT;
    Some((chunk, &chunk.block[start..start + CHUNK_HEIGHT]))
}

fn top(blocks: &[u8], limit: usize, snow: bool) -> Option<usize> {
    use block::*;
    blocks[..limit].iter().rposition(|&id| {
        (snow || id != SNOW)
            && !matches!(
                id,
                AIR | SAPLING
                    | TALL_GRASS
                    | DEAD_BUSH
                    | DANDELION
                    | POPPY
                    | BROWN_MUSHROOM
                    | RED_MUSHROOM
                    | TORCH
                    | REDSTONE_TORCH
                    | REDSTONE_TORCH_LIT
                    | FIRE
                    | RAIL
                    | POWERED_RAIL
                    | DETECTOR_RAIL
                    | REDSTONE
                    | LEVER
                    | WHEAT
                    | SIGN
                    | WALL_SIGN
            )
    })
}

// Below the Nether ceiling, sample the floor at the player's level.
fn surface_limit(layer: Option<i32>) -> usize {
    layer.map_or(CHUNK_HEIGHT, |y| y.clamp(1, CHUNK_HEIGHT as i32) as usize)
}

fn column_top(terrain: &Terrain, pos: IVec2, limit: usize, snow: bool) -> Option<usize> {
    column(terrain, pos).and_then(|(_, blocks)| top(blocks, limit, snow))
}

/// `height_at` gives `column_top` of any column from `pos - Z` to `pos + X`.
fn surface(
    terrain: &Terrain,
    pos: IVec2,
    options: SurfaceOptions,
    palette: Option<&Palette>,
    height_at: impl Fn(IVec2) -> Option<usize>,
) -> Option<[f32; 3]> {
    use block::*;
    let (chunk, blocks) = column(terrain, pos)?;
    let height = height_at(pos)?;
    let block_pos = IVec3::new(pos.x, height as i32, pos.y);
    let (id, metadata) = chunk.get_block(block_pos);
    let mut color = block_color(terrain, block_pos, id, metadata, options.biome, palette);
    if options.depth && matches!(id, WATER_MOVING | WATER_STILL) {
        // The top water block already uses the shallow color. Shade the water below it.
        let below_surface = blocks[..height]
            .iter()
            .rev()
            .take(WATER_SHADE_DEPTH - 1)
            .take_while(|&&id| matches!(id, WATER_MOVING | WATER_STILL))
            .count();
        let depth = below_surface as f32 / (WATER_SHADE_DEPTH - 1) as f32;
        for (channel, deep) in color.iter_mut().zip(DEEP_WATER) {
            *channel += (deep - *channel) * depth;
        }
    } else if options.depth && id == GLASS {
        let opaque = blocks[..height]
            .iter()
            .rposition(|&id| !matches!(id, AIR | WATER_MOVING | WATER_STILL | ICE | GLASS));
        if let Some(bottom) = opaque {
            let below = block_pos.with_y(bottom as i32);
            let (id, metadata) = chunk.get_block(below);
            let bottom_color = block_color(terrain, below, id, metadata, options.biome, palette);
            let depth = (height - bottom).min(12) as f32;
            let opacity = 0.25 + depth * 0.06;
            for (value, background) in color.iter_mut().zip(bottom_color) {
                *value = *value * opacity + background * (1. - opacity);
            }
        }
    }
    let relief = if options.relief {
        let neighbor = |delta| height_at(pos + delta).unwrap_or(height) as f32;
        let slope = neighbor(IVec2::X) - neighbor(IVec2::NEG_Y);
        0.9 + slope.clamp(-4., 4.) * 0.075
    } else {
        1.
    };
    let light = if options.lighting {
        terrain
            .stored_brightness(block_pos + IVec3::Y, id)
            .max(0.22)
    } else {
        1.
    };
    Some(color.map(|channel| (channel * relief * light).min(1.)))
}

fn block_color(
    terrain: &Terrain,
    pos: IVec3,
    id: u8,
    metadata: u8,
    biome: bool,
    palette: Option<&Palette>,
) -> [f32; 3] {
    use block::*;
    if id == ICE {
        return ICE_COLOR;
    }
    if !matches!(id, WATER_MOVING | WATER_STILL | LAVA_MOVING | LAVA_STILL) {
        let (tile, default_tint, _) = crate::mesh::material(id, metadata, &crate::mesh::FACES[2]);
        let known = |palette: &Palette| palette.0.get(usize::from(tile)).copied().flatten();
        if let Some(raw) = palette.and_then(known) {
            let tint = if biome && matches!(id, GRASS | LEAVES) {
                terrain.vegetation(pos, id == LEAVES, metadata)
            } else {
                default_tint
            };
            return std::array::from_fn(|i| raw[i] * tint[i]);
        }
    }
    match id {
        GRASS | LEAVES if biome => terrain
            .vegetation(pos, id == LEAVES, metadata)
            .map(|channel| channel * 0.75 + 0.09),
        GRASS | CACTUS | SUGAR_CANES => [0.43, 0.62, 0.25],
        LEAVES => [0.23, 0.42, 0.14],
        WATER_MOVING | WATER_STILL => SHALLOW_WATER,
        LAVA_MOVING | LAVA_STILL => [0.93, 0.36, 0.10],
        SNOW | SNOW_BLOCK => [0.94, 0.96, 0.98],
        GLASS => [0.55, 0.74, 0.91],
        SAND | SANDSTONE => [0.83, 0.77, 0.53],
        DIRT | FARMLAND => [0.51, 0.36, 0.24],
        LOG | WOOD | WOOD_STAIR | FENCE => [0.63, 0.48, 0.28],
        NETHERRACK | BRICK => [0.57, 0.25, 0.21],
        OBSIDIAN => [0.22, 0.17, 0.28],
        GLOWSTONE => [0.91, 0.76, 0.38],
        SOULSAND => [0.41, 0.32, 0.27],
        _ => [0.57, 0.56, 0.55],
    }
}

fn cave(terrain: &Terrain, pos: IVec2, height: i32) -> Option<[f32; 3]> {
    let (chunk, blocks) = column(terrain, pos)?;
    let mut openness = 0.;
    let mut weights = 0.;
    for depth in 0..10 {
        let weight = 1. / ((depth + 1) as f32).sqrt();
        weights += weight;
        for y in [height - depth, height + depth + 1] {
            if y >= CHUNK_HEIGHT as i32 && terrain.lighting.dimension == 0
                || (0..CHUNK_HEIGHT as i32).contains(&y) && blocks[y as usize] == block::AIR && {
                    let p = IVec3::new(pos.x, y, pos.y);
                    chunk.get_block_light(p) > 0
                        || terrain.lighting.dimension == 0 && chunk.get_sky_light(p) > 12
                }
            {
                openness += weight;
            }
        }
    }
    Some([0., 0.8 - 0.3 * openness / weights, 0.])
}

#[cfg(test)]
mod tests;
