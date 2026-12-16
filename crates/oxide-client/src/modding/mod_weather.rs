//! The weather a mod puts in the game's place (`oxide.weather.set`): clouds with depth and
//! rain that falls only under the clouds that bring it, as paulevs' BetterWeather has them.
//!
//! A mod supplies the maps the weather is read from and the game does the rest, natively:
//! a script could not fill thousands of cloud cells a frame. `WeatherField` is the mod's
//! WeatherAPI, number for number; `cloud_chunk` its CloudRenderer.updateData and
//! CloudChunk.update; `precipitation` its WeatherRenderer. The clouds are built on a worker
//! and handed to the renderer a chunk at a time (`CloudVolume`).

use std::{
    collections::BTreeMap,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
};

use bytemuck::{Pod, Zeroable};
use glam::{DVec3, IVec3};

use crate::{
    biome::JavaRandom,
    mesh::{Mesh, Vertex},
    terrain::Terrain,
};

/// Dimension.getCloudHeight: where the clouds' floor is unless the mod or the player's
/// Cloud Height setting says otherwise.
pub const CLOUD_HEIGHT: i32 = 108;
/// Cloud chunks out from the one over the camera, each 32 blocks square and 64 high.
const RADIUS: i32 = 9;
/// A chunk is 16 cells by 32 by 16; a cell is two blocks.
const CELLS: usize = 16 * 32 * 16;

/// A map the weather is read from: one channel of an image, wrapped and smoothed between
/// its pixels (ImageSampler).
#[derive(Clone, Debug, PartialEq)]
pub struct Sampler {
    data: Vec<f32>,
    width: i32,
    /// ImageSampler reads the width for the height too: the maps are square.
    smooth: bool,
}

impl Sampler {
    /// From an image's blue channel. `None` unless it is square and not empty.
    pub fn new(image: &image::RgbaImage, smooth: bool) -> Option<Self> {
        (image.width() == image.height() && image.width() > 0).then(|| Self {
            data: image
                .pixels()
                .map(|pixel| f32::from(pixel[2]) / 255.)
                .collect(),
            width: image.width() as i32,
            smooth,
        })
    }

    fn wrap(&self, value: i32) -> usize {
        value.rem_euclid(self.width) as usize
    }

    pub fn sample(&self, x: f64, z: f64) -> f32 {
        let (x1, z1) = (x.floor() as i32, z.floor() as i32);
        let (x2, z2) = (self.wrap(x1.wrapping_add(1)), self.wrap(z1.wrapping_add(1)));
        let (mut dx, mut dz) = ((x - f64::from(x1)) as f32, (z - f64::from(z1)) as f32);
        let (x1, z1) = (self.wrap(x1), self.wrap(z1));
        let width = self.width as usize;
        let at = |x: usize, z: usize| self.data[z * width + x];
        let (a, b, c, d) = (at(x1, z1), at(x2, z1), at(x1, z2), at(x2, z2));
        if self.smooth {
            let step = |x: f32| x * x * x * (x * (x * 6. - 15.) + 10.);
            (dx, dz) = (step(dx), step(dz));
        }
        lerp(
            f64::from(dz),
            lerp(f64::from(dx), a, b),
            lerp(f64::from(dx), c, d),
        )
    }
}

/// MathHelper.lerp for floats: the difference is taken as a float, the rest as doubles.
fn lerp(delta: f64, start: f32, end: f32) -> f32 {
    (f64::from(start) + f64::from(end - start) * delta) as f32
}

/// MathHelper.hashCode.
fn hash(x: i32, y: i32, z: i32) -> i64 {
    let l =
        i64::from(x).wrapping_mul(3129871) ^ i64::from(z).wrapping_mul(116129781) ^ i64::from(y);
    l.wrapping_mul(l)
        .wrapping_mul(42317861)
        .wrapping_add(l.wrapping_mul(11))
        >> 16
}

/// What a mod's weather is made of: BetterWeather's maps and its config.
#[derive(Clone, Debug, PartialEq)]
pub struct WeatherSpec {
    pub main_shape: Sampler,
    pub large_details: Sampler,
    pub variation: Sampler,
    pub fronts: Sampler,
    pub rain_density: Sampler,
    /// The game's own cloud map as the base of the clouds (useVanillaClouds), if given.
    pub vanilla_clouds: Option<Sampler>,
    /// Chunks of cloud a tick (cloudsSpeed).
    pub clouds_speed: f64,
    pub eternal_rain: bool,
    pub frequent_rain: bool,
    /// The atlas tile of a cloud cell's picture, and of the six frames of the rings rain
    /// makes on water, if the mod draws them.
    pub cloud_tile: u8,
    pub circle_tiles: Option<[u8; 6]>,
    /// How strong a front the world's own rain lays over everything, from 0 to 1. At 1 the
    /// sky is one blanket of cloud; at a quarter a third of it stays open, and it rains
    /// under a third of the land.
    pub storm_front: f32,
    /// How much of its reach the fog loses in the thick of the rain, and how much of their
    /// light the sky and the fog lose, each from 0 to 1. The original has 0.75 for both.
    pub rain_fog: f32,
    pub rain_darkness: f32,
    /// How much of the low sun's colour the clouds take at sunrise and sunset, from 0 to 1.
    /// The original has none.
    pub sunset_glow: f32,
    /// The height of the clouds' floor, if the mod fixes it; otherwise it is the player's
    /// Cloud Height setting. The original has it at 108, where Beta's clouds are.
    pub cloud_height: Option<i32>,
}

impl WeatherSpec {
    /// The front the world's own rain brings, for rain of this strength (0 to 1): whole
    /// by the time the rain is half come on, so that it is not long in showing.
    pub fn front_of(&self, rain: f32) -> f32 {
        self.storm_front.clamp(0., 1.) * (rain.clamp(0., 1.) * 2.).min(1.)
    }

    /// Whether `other` would build the same cloud cells, drawn from the same tile: it
    /// differs at most in what the built clouds do not hold (how strong the world's rain
    /// makes the front, which each update is told; the fog, the dark and the sunset's
    /// colour; the height; the rings on water). A volume can take such a spec as it is
    /// (`CloudVolume::restyle`).
    pub fn same_clouds(&self, other: &Self) -> bool {
        let Self {
            main_shape,
            large_details,
            variation,
            fronts,
            rain_density,
            vanilla_clouds,
            clouds_speed,
            eternal_rain,
            frequent_rain,
            cloud_tile,
            circle_tiles: _,
            storm_front: _,
            rain_fog: _,
            rain_darkness: _,
            sunset_glow: _,
            cloud_height: _,
        } = self;
        *clouds_speed == other.clouds_speed
            && *eternal_rain == other.eternal_rain
            && *frequent_rain == other.frequent_rain
            && *cloud_tile == other.cloud_tile
            && *main_shape == other.main_shape
            && *large_details == other.large_details
            && *variation == other.variation
            && *fronts == other.fronts
            && *rain_density == other.rain_density
            && *vanilla_clouds == other.vanilla_clouds
    }
}

/// The weather at a moment: the maps, and how far the clouds have drifted.
#[derive(Clone)]
pub struct WeatherField {
    pub spec: Arc<WeatherSpec>,
    /// World.getWorldTime, with the part of a tick.
    pub time: f64,
    /// The front the world's own weather lays over everything while it rains, from 0 to 1
    /// (`WeatherSpec::front_of` the server's rain, or the singleplayer world's): the
    /// clouds thicken and rain falls under the thicker of them. The original had no such
    /// tie: on a server its rain came and went by its own maps alone.
    pub storm: f32,
    /// The height of the clouds' floor: rain falls from a little above it.
    pub height: i32,
}

impl WeatherField {
    fn shape(index: i32) -> f32 {
        let index = index.clamp(0, 63);
        let value = if index < 16 {
            (16 - index) as f32 / 16.
        } else {
            (index - 16) as f32 / 48.
        };
        value * value
    }

    /// How far the clouds have moved along z, in blocks.
    pub fn drift(&self) -> f64 {
        self.time * self.spec.clouds_speed * 32.
    }

    /// A column's z in the clouds' own place, as the original takes it: cut to a whole
    /// number.
    fn cloud_z(&self, z: i32) -> i32 {
        (f64::from(z) - self.drift()) as i32
    }

    /// WeatherAPI.sampleFront: how much of a rain front is over a place, from 0 to 1.
    pub fn sample_front(&self, x: i32, z: i32, scale: f64) -> f32 {
        let spec = &self.spec;
        if spec.eternal_rain {
            return 1.;
        }
        let mut front = spec
            .fronts
            .sample(f64::from(x) * scale, f64::from(z) * scale);
        if !spec.frequent_rain {
            let scale = scale * 0.7;
            front *= spec
                .rain_density
                .sample(f64::from(x) * scale, f64::from(z) * scale);
        }
        front.max(self.storm)
    }

    /// WeatherAPI.getCoverage: the density a place must pass to hold cloud.
    pub fn coverage(front: f32) -> f32 {
        lerp(f64::from(front), 1.3, 0.5)
    }

    /// WeatherAPI.getCloudDensity, in the clouds' own place: `y` blocks above their floor.
    pub fn cloud_density(&self, x: i32, y: i32, z: i32, front: f32) -> f32 {
        let spec = &self.spec;
        if let Some(vanilla) = &spec.vanilla_clouds {
            if y > 6 {
                return 0.;
            }
            let edge = if y != 0 && y != 5 { 0. } else { 1. };
            return vanilla.sample(f64::from(x) / 16., f64::from(z) / 16.) * 3. - edge;
        }
        let at = |value: i32, scale: f32| f64::from(value as f32 * scale);
        let mut density = spec.main_shape.sample(at(x, 0.75), at(z, 0.75));
        density += spec.large_details.sample(at(x, 2.5), at(z, 2.5));
        density -= spec.variation.sample(at(y, 2.5), at(x, 2.5)) * 0.05;
        density -= spec.variation.sample(at(z, 2.5), at(y, 2.5)) * 0.05;
        density -= spec.variation.sample(at(z, 2.5), at(x, 2.5)) * 0.05;
        density -= (hash(x, y, z) % 3) as i32 as f32 * 0.01;
        let fair = density - Self::shape(y << 1);
        let storm = density + spec.main_shape.sample(at(x, 1.5), at(z, 1.5)) - Self::shape(y) * 3.;
        lerp(f64::from(front), fair, storm)
    }

    /// WeatherAPI.getRainHeight: where rain falling on a column stops. `None` where the
    /// column is not loaded.
    pub fn rain_height(&self, terrain: &Terrain, x: i32, z: i32) -> Option<i32> {
        crate::weather::surface(terrain, x, z).map(|surface| surface.clamp(0, self.height + 4))
    }

    /// WeatherAPI.isRaining, for a place in the open at or above its column's rain height.
    pub fn raining_over(&self, x: i32, z: i32) -> bool {
        let spec = &self.spec;
        let z = self.cloud_z(z);
        if spec.eternal_rain {
            return spec.vanilla_clouds.is_none() || self.cloud_density(x, 2, z, 1.) > 0.5;
        }
        let front = self.sample_front(x, z, 0.1);
        if front < 0.2 {
            return false;
        }
        let height = if spec.vanilla_clouds.is_some() { 2 } else { 7 };
        self.cloud_density(x, height, z, front) > Self::coverage(front)
    }

    /// How far from the camera rain is drawn each way: every fourth column, this many times.
    const fn columns_drawn(fancy: bool) -> i32 {
        if fancy { 10 } else { 5 }
    }

    /// The same in blocks: rain further off is not to be seen.
    pub const fn rain_reach(fancy: bool) -> i32 {
        Self::columns_drawn(fancy) * 4
    }

    /// The height rain falls from.
    fn rain_top(&self) -> i32 {
        self.height
            + if self.spec.vanilla_clouds.is_some() {
                2
            } else {
                8
            }
    }

    /// Whether what falls on a column can be seen from a height: not from far over the
    /// clouds, nor where the ground is far overhead or stands above them.
    fn in_sight(&self, ground: i32, eye: i32) -> bool {
        eye - self.rain_top() <= 40 && ground - eye <= 40 && ground < self.rain_top()
    }

    /// Whether rain, and not snow, is drawn falling on a column that is near enough, for an
    /// eye at this height.
    pub fn rain_seen(&self, terrain: &Terrain, x: i32, z: i32, eye: i32) -> bool {
        terrain.lighting.dimension == 0
            && self.raining_over(x, z)
            && !snows(terrain, x, z)
            && self
                .rain_height(terrain, x, z)
                .is_some_and(|ground| self.in_sight(ground, eye))
    }

    /// WeatherAPI.isRaining.
    pub fn raining(&self, terrain: &Terrain, x: i32, y: i32, z: i32) -> bool {
        if terrain.lighting.dimension != 0 || y > self.height + 8 {
            return false;
        }
        match self.rain_height(terrain, x, z) {
            Some(height) if y >= height => self.raining_over(x, z),
            _ => false,
        }
    }

    /// WeatherAPI.getRainDensity: how much of the ground within six blocks of a place is
    /// rained on, from 0 to 1, smoothed between blocks. Without `snow`, places where it
    /// would fall as snow count for nothing.
    pub fn rain_density(&self, terrain: &Terrain, at: DVec3, snow: bool) -> f32 {
        if terrain.lighting.dimension != 0 {
            return 0.;
        }
        let (x1, y, z1) = (
            at.x.floor() as i32,
            at.y.floor() as i32,
            at.z.floor() as i32,
        );
        let (dx, dz) = ((at.x - f64::from(x1)) as f32, (at.z - f64::from(z1)) as f32);
        let corner = |x: i32, z: i32| -> f32 {
            if !snow && snows(terrain, x, z) {
                return 0.;
            }
            let mut count = 0;
            for (ox, oz) in offsets() {
                if self.raining(terrain, x + ox, y, z + oz) {
                    count += 1;
                    if count >= 64 {
                        return 1.;
                    }
                }
            }
            count as f32 / 64.
        };
        let (a, b, c, d) = (
            corner(x1, z1),
            corner(x1 + 1, z1),
            corner(x1, z1 + 1),
            corner(x1 + 1, z1 + 1),
        );
        lerp(
            f64::from(dz),
            lerp(f64::from(dx), a, b),
            lerp(f64::from(dx), c, d),
        )
    }

    fn cloud_at(&self, x: i32, y: i32, z: i32) -> bool {
        if !(self.height..=self.height + 64).contains(&y) {
            return false;
        }
        let front = self.sample_front(x, z, 0.1);
        self.cloud_density(x, y - self.height, z, front) > Self::coverage(front)
    }

    /// WeatherAPI.inCloud: how far inside a cloud a place is, from 0 to 1.
    pub fn in_cloud(&self, terrain: &Terrain, at: DVec3) -> f32 {
        if terrain.lighting.dimension != 0 {
            return 0.;
        }
        let z = at.z - self.drift();
        let cell = |value: f64| ((value / 2.).floor() as i32) << 1;
        let (x1, y1, z1) = (cell(at.x), cell(at.y), cell(z));
        let part = |value: f64, low: i32| f64::from((value - f64::from(low)) as f32 / 2.);
        let (dx, dy, dz) = (part(at.x, x1), part(at.y, y1), part(z, z1));
        let held = |x: i32, y: i32, z: i32| if self.cloud_at(x, y, z) { 1. } else { 0. };
        let layer = |z: i32| {
            lerp(
                dy,
                lerp(dx, held(x1, y1, z), held(x1 + 2, y1, z)),
                lerp(dx, held(x1, y1 + 2, z), held(x1 + 2, y1 + 2, z)),
            )
        };
        lerp(dz, layer(z1), layer(z1 + 2))
    }
}

/// Whether what falls on a column is snow: Biome.getEnableSnow, by the game's own rule.
fn snows(terrain: &Terrain, x: i32, z: i32) -> bool {
    let (temperature, _) = terrain.lighting.climate.at(x, z);
    (temperature * 63.) as i32 as f32 / 63. < 0.5
}

/// The places within six blocks, nearest first (WeatherAPI.OFFSETS).
fn offsets() -> &'static [(i32, i32)] {
    static OFFSETS: std::sync::OnceLock<Vec<(i32, i32)>> = std::sync::OnceLock::new();
    OFFSETS.get_or_init(|| {
        let mut offsets = Vec::new();
        for x in -6..=6 {
            for z in -6..=6 {
                if x * x + z * z <= 36 {
                    offsets.push((x, z));
                }
            }
        }
        offsets.sort_by_key(|(x, z)| x * x + z * z);
        offsets
    })
}

/// One cell of cloud as the renderer draws it: where, in cells from the volume's anchor,
/// and its colour.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
pub struct CloudCell {
    pub position: [f32; 3],
    pub color: [u8; 3],
    /// The sides with no cloud beside them, as bits of `side`: the renderer leaves out the
    /// cells a cloud hides behind itself.
    pub open: u8,
}

/// The bits of `CloudCell::open`.
pub mod side {
    pub const WEST: u8 = 1;
    pub const EAST: u8 = 2;
    pub const DOWN: u8 = 4;
    pub const UP: u8 = 8;
    pub const NORTH: u8 = 16;
    pub const SOUTH: u8 = 32;
}

/// CloudChunk's colours: a cell goes from the first toward the second as its rain front
/// grows, and from that toward white with the light it has.
const RAIN_COLOR: [f32; 3] = [0.25882354, 0.2901961, 0.2901961];
const DARK_COLOR: [f32; 3] = [0.5882353, 0.6901961, 0.827451];

/// The noise the clouds' light is roughened with: NoiseGeneratorPerlin of Random(0).
fn light_noise() -> &'static crate::generation::Perlin {
    static NOISE: std::sync::OnceLock<crate::generation::Perlin> = std::sync::OnceLock::new();
    NOISE.get_or_init(|| crate::generation::Perlin::new(&mut JavaRandom::new(0)))
}

/// The cells of the cloud chunk at `(cx, cz)` in the clouds' own place, each placed from
/// that chunk's corner: CloudRenderer.updateData, then CloudChunk.update. Only cells with
/// an open side are given.
pub fn cloud_chunk(field: &WeatherField, cx: i32, cz: i32) -> Vec<CloudCell> {
    // Bits 0 to 3 of a cell's index are x, 4 to 8 are y and the rest z.
    let mut front = vec![0_u8; CELLS];
    let mut held = vec![false; CELLS];
    // The front at a cell of the clouds' own place, if there is cloud in it.
    let cloud = |x: i32, y: i32, z: i32| {
        let rain = field.sample_front(x, z, 0.2);
        let density = field.cloud_density(x << 1, y << 1, z << 1, rain);
        (density >= WeatherField::coverage(rain)).then_some(((rain * 15.) as i32 & 15) as u8)
    };
    for index in 0..CELLS {
        let x = (index & 15) as i32 | cx << 4;
        let y = (index >> 4 & 31) as i32;
        let z = (index >> 9) as i32 | cz << 4;
        if let Some(rain) = cloud(x, y, z) {
            held[index] = true;
            front[index] = rain;
        }
    }
    let noise = light_noise();
    let mut light = vec![0_u8; CELLS];
    for index in 0..CELLS {
        if !held[index] {
            continue;
        }
        let y = (index >> 4 & 31) as i32;
        // A cell is darker for every cloud cell in the fourteen above it.
        let mut value = 15_i32;
        for above in 1..15 {
            if y + above > 31 {
                break;
            }
            if held[index + ((above as usize) << 4)] {
                value -= 1;
            }
        }
        if value > 0 {
            // The original mixes the cell's place with the chunk's number, not its corner.
            let x = (index & 15) as i32 | cx;
            let z = (index >> 9) as i32 | cz;
            value = (f64::from(value)
                - noise.point(f64::from(x) * 0.3, f64::from(y) * 0.3, f64::from(z) * 0.3))
                as i32;
        }
        light[index] = value.clamp(0, 15) as u8;
    }
    // The original keeps a cell's front and light in one number and reads -1 as "no
    // cloud": the wettest cell in full light is that number, and is not drawn.
    for index in 0..CELLS {
        if held[index] && front[index] == 15 && light[index] == 15 {
            held[index] = false;
        }
    }
    // Whether a cell holds cloud, for one in the chunk or a cell past its sides. One past
    // them in the thick of a front may be one that is not drawn (above): it counts as none.
    let mut past: BTreeMap<(i32, i32, i32), bool> = BTreeMap::new();
    let mut around = |x: i32, y: i32, z: i32| -> bool {
        if !(0..32).contains(&y) {
            false
        } else if (0..16).contains(&x) && (0..16).contains(&z) {
            held[(x | y << 4 | z << 9) as usize]
        } else {
            *past
                .entry((x, y, z))
                .or_insert_with(|| cloud(cx * 16 + x, y, cz * 16 + z).is_some_and(|rain| rain < 15))
        }
    };
    let mut cells = Vec::new();
    for index in 0..CELLS {
        if !held[index] {
            continue;
        }
        let (x, y, z) = (index & 15, index >> 4 & 31, index >> 9);
        let edge = x == 0 || x == 15 || y == 0 || y == 31 || z == 0 || z == 15;
        // Up and down the original looks two cells away, not one.
        let open = edge
            || [
                index + 1,
                index - 1,
                index + 32,
                index - 32,
                index + 512,
                index - 512,
            ]
            .into_iter()
            .any(|other| !held[other]);
        if !open {
            continue;
        }
        // Which of its sides are truly open: past the chunk's own sides the next chunk's
        // cloud is asked for. A cell's quads reach past the cells beside it, so a side
        // counts as open if any of the nine cells on it is, not only the one it touches.
        let mut open = 0;
        for at in 0..27 {
            let (dx, dy, dz) = (at % 3 - 1, at / 3 % 3 - 1, at / 9 - 1);
            let sides = [
                (dx < 0, side::WEST),
                (dx > 0, side::EAST),
                (dy < 0, side::DOWN),
                (dy > 0, side::UP),
                (dz < 0, side::NORTH),
                (dz > 0, side::SOUTH),
            ]
            .into_iter()
            .filter_map(|(on, side)| on.then_some(side))
            .fold(0, |sides, side| sides | side);
            let (x, y, z) = (x as i32 + dx, y as i32 + dy, z as i32 + dz);
            if open | sides != open && !around(x, y, z) {
                open |= sides;
            }
        }
        let mut random = JavaRandom::new(hash(x as i32, y as i32, z as i32));
        let mut brightness = (f32::from(light[index]) + random.float()) / 16.;
        let wetness = (f32::from(front[index]) + random.float()) / 16.;
        brightness *= (1. - wetness) * 0.5 + 0.5;
        let color: [f32; 3] = std::array::from_fn(|channel| {
            let base = lerp(f64::from(wetness), RAIN_COLOR[channel], DARK_COLOR[channel]);
            lerp(f64::from(brightness), base, 1.)
        });
        let mut jitter = |value: usize| value as f32 + random.float() * 0.1 - 0.05;
        cells.push(CloudCell {
            position: [jitter(x), jitter(y), jitter(z)],
            color: [
                (color[0].clamp(0., 1.) * 255.) as u8,
                (color[1].clamp(0., 1.) * 255.) as u8,
                (color[2].clamp(0., 1.) * 255.) as u8,
            ],
            open,
        });
    }
    cells
}

/// The corners of one cloud cell, in cells from the cell's place, with their texture
/// coordinates: six leaning quads (CloudChunk.makeCloudBlock).
pub fn cell_shape() -> [([f32; 3], [f32; 2]); 24] {
    const A: f32 = 0.207107;
    const B: f32 = 1.207107;
    let quad = |corners: [[f32; 3]; 4]| {
        let uv = [[0., 0.], [1., 0.], [1., 1.], [0., 1.]];
        std::array::from_fn::<_, 4, _>(|i| (corners[i], uv[i]))
    };
    let quads = [
        quad([[-A, B, 0.5], [B, -A, 0.5], [B, -A, -1.5], [-A, B, -1.5]]),
        quad([[B, B, 0.5], [-A, -A, 0.5], [-A, -A, -1.5], [B, B, -1.5]]),
        quad([[1.5, B, A], [1.5, -A, -B], [-0.5, -A, -B], [-0.5, B, A]]),
        quad([[1.5, B, -B], [1.5, -A, A], [-0.5, -A, A], [-0.5, B, -B]]),
        quad([[B, -0.5, A], [-A, -0.5, -B], [-A, 1.5, -B], [B, 1.5, A]]),
        quad([[B, -0.5, -B], [-A, -0.5, A], [-A, 1.5, A], [B, 1.5, -B]]),
    ];
    std::array::from_fn(|i| quads[i / 4][i % 4])
}

/// A cloud chunk as the renderer takes it: its key, its middle in cells from the volume's
/// anchor, and its cells, placed from the anchor too.
pub type BuiltChunk = ((i32, i32), [f32; 2], Vec<CloudCell>);
/// A chunk as the worker hands it back: its key, the weather and the storm it was built
/// for, its cells.
type WorkedChunk = ((i32, i32), Arc<WeatherSpec>, u8, Vec<CloudCell>);

/// The world's rain is taken in this many steps: the clouds are built again at each.
const STORM_STEPS: f32 = 40.;

/// What the renderer is to do with the clouds after an update.
#[derive(Default)]
pub struct CloudChanges {
    /// Chunks built since the last update: their key, their middle in cells from the
    /// volume's anchor, and their cells, placed from the anchor too.
    pub built: Vec<BuiltChunk>,
    /// Chunks out of reach, to forget.
    pub dropped: Vec<(i32, i32)>,
    /// Every chunk is to be forgotten first: the volume was moved or its weather changed.
    pub reset: bool,
    /// Where the anchor is from the camera, in blocks.
    pub origin: [f32; 3],
}

struct Job {
    key: (i32, i32),
    field: WeatherField,
    step: u8,
}

/// The clouds around the camera: which chunks are built, and the worker that builds them.
pub struct CloudVolume {
    spec: Arc<WeatherSpec>,
    /// The cloud chunk the cells' places are counted from.
    anchor: (i32, i32),
    /// The chunks the renderer holds, and the storm each was built for.
    built: BTreeMap<(i32, i32), u8>,
    waiting: Option<(i32, i32)>,
    /// Where the camera was and the storm when every chunk was last found built: until
    /// either changes there is nothing to look for.
    settled: Option<((i32, i32), u8)>,
    jobs: mpsc::Sender<Job>,
    done: mpsc::Receiver<WorkedChunk>,
    stop: Arc<AtomicBool>,
    reset: bool,
}

impl Drop for CloudVolume {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl CloudVolume {
    pub fn new(spec: Arc<WeatherSpec>) -> Self {
        let (jobs, work) = mpsc::channel::<Job>();
        let (send, done) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = Arc::clone(&stop);
        // If the thread cannot be made there are no clouds, and nothing else is the worse.
        let _ = std::thread::Builder::new()
            .name("mod-clouds".into())
            .spawn(move || {
                while let Ok(job) = work.recv() {
                    if stopped.load(Ordering::Relaxed) {
                        break;
                    }
                    let cells = cloud_chunk(&job.field, job.key.0, job.key.1);
                    if send
                        .send((job.key, job.field.spec, job.step, cells))
                        .is_err()
                    {
                        break;
                    }
                }
            });
        Self {
            spec,
            anchor: (0, 0),
            built: BTreeMap::new(),
            waiting: None,
            settled: None,
            jobs,
            done,
            stop,
            reset: true,
        }
    }

    pub fn spec(&self) -> &Arc<WeatherSpec> {
        &self.spec
    }

    /// Takes a spec that builds the same clouds (`WeatherSpec::same_clouds`) in place of
    /// its own: every chunk built stays as it is, where a new volume would start with an
    /// empty sky. Only a chunk the worker is on at that moment is built once more.
    pub fn restyle(&mut self, spec: Arc<WeatherSpec>) {
        debug_assert!(self.spec.same_clouds(&spec));
        self.spec = spec;
    }

    /// The clouds as they should be with the camera at `eye` at world time `time`, under
    /// the front `storm` that the world's own rain brings: asks the worker for the nearest chunk still missing or
    /// built for another storm, and takes what it has finished. A chunk stays as it was
    /// until its new cells are ready. `height` is where the clouds' floor is: the cells do
    /// not depend on it, so moving it builds nothing again.
    pub fn update(&mut self, eye: DVec3, time: f64, storm: f32, height: i32) -> CloudChanges {
        let step = (storm.clamp(0., 1.) * STORM_STEPS).round() as u8;
        let field = WeatherField {
            spec: Arc::clone(&self.spec),
            time,
            storm: f32::from(step) / STORM_STEPS,
            height,
        };
        let drift = field.drift();
        // The camera in the clouds' own place, and the chunk it is over.
        let center = (
            (eye.x / 32.).floor() as i32,
            ((eye.z - drift) / 32.).floor() as i32,
        );
        let mut changes = CloudChanges::default();
        // Far from the anchor a float no longer holds a cell's place: start again here.
        if self.reset
            || (center.0 - self.anchor.0).abs() > 128
            || (center.1 - self.anchor.1).abs() > 128
        {
            self.anchor = center;
            self.built.clear();
            self.waiting = None;
            self.settled = None;
            self.reset = false;
            changes.reset = true;
        }
        while let Ok((key, spec, built_for, mut cells)) = self.done.try_recv() {
            if self.waiting == Some(key) {
                self.waiting = None;
            }
            let near = (key.0 - center.0).abs() <= RADIUS && (key.1 - center.1).abs() <= RADIUS;
            if !Arc::ptr_eq(&spec, &self.spec) || built_for != step || !near || changes.reset {
                continue;
            }
            let offset = [
                ((key.0 - self.anchor.0) * 16) as f32,
                0.,
                ((key.1 - self.anchor.1) * 16) as f32,
            ];
            for cell in &mut cells {
                cell.position[0] += offset[0];
                cell.position[2] += offset[2];
            }
            self.built.insert(key, step);
            changes
                .built
                .push((key, [offset[0] + 8., offset[2] + 8.], cells));
        }
        let settled = self.settled == Some((center, step));
        if !settled {
            self.built.retain(|key, _| {
                let kept = (key.0 - center.0).abs() <= RADIUS + 1
                    && (key.1 - center.1).abs() <= RADIUS + 1;
                if !kept {
                    changes.dropped.push(*key);
                }
                kept
            });
        }
        if self.waiting.is_none() && !settled {
            let mut missing: Vec<_> = (-RADIUS..=RADIUS)
                .flat_map(|x| (-RADIUS..=RADIUS).map(move |z| (x, z)))
                .filter(|(x, z)| self.built.get(&(center.0 + x, center.1 + z)) != Some(&step))
                .collect();
            missing.sort_by_key(|(x, z)| x * x + z * z);
            if let Some((x, z)) = missing.first() {
                let key = (center.0 + x, center.1 + z);
                if self.jobs.send(Job { key, field, step }).is_ok() {
                    self.waiting = Some(key);
                }
            } else {
                self.settled = Some((center, step));
            }
        }
        changes.origin = [
            (f64::from(self.anchor.0) * 32. - eye.x) as f32,
            (f64::from(height) - eye.y) as f32,
            (f64::from(self.anchor.1) * 32. + drift - eye.z) as f32,
        ];
        changes
    }
}

/// WeatherRenderer's two tables: Random(0), a float and a number under four in turn.
fn rain_tables() -> &'static ([f32; 256], [u8; 256]) {
    static TABLES: std::sync::OnceLock<([f32; 256], [u8; 256])> = std::sync::OnceLock::new();
    TABLES.get_or_init(|| {
        let mut random = JavaRandom::new(0);
        let (mut offsets, mut indices) = ([0.; 256], [0; 256]);
        for i in 0..256 {
            offsets[i] = random.float();
            indices[i] = random.int(4) as u8;
        }
        (offsets, indices)
    })
}

/// Columns a side of `RainColumns`: more than the rain reaches across (every fourth column
/// out to forty blocks either way).
const COLUMNS: i32 = 96;

/// One column as the rain needs it. Where it stands says which column it is.
#[derive(Clone, Copy)]
struct RainColumn {
    x: i32,
    z: i32,
    /// Its place in the clouds, which drift over it a block at a time.
    cloud_z: i32,
    wet: bool,
    /// How thick the rain is, and whether it is snow: known only of a wet column.
    alpha: f32,
    snow: bool,
}

/// What `precipitation` keeps from one frame to the next: whether it rains on each column
/// about the camera. That changes when the clouds have drifted a block, or the world's rain
/// has, and is the same for the hundreds of frames between.
#[derive(Default)]
pub struct RainColumns {
    spec: Option<Arc<WeatherSpec>>,
    climate: Option<Arc<crate::biome::Climate>>,
    storm: f32,
    columns: Vec<Option<RainColumn>>,
}

impl RainColumns {
    /// Forgets what another weather, storm or world left.
    fn prepare(&mut self, field: &WeatherField, terrain: &Terrain) {
        let climate = &terrain.lighting.climate;
        let same = self.storm == field.storm
            && self
                .spec
                .as_ref()
                .is_some_and(|spec| Arc::ptr_eq(spec, &field.spec))
            && self
                .climate
                .as_ref()
                .is_some_and(|held| Arc::ptr_eq(held, climate));
        if !same {
            self.spec = Some(Arc::clone(&field.spec));
            self.climate = Some(Arc::clone(climate));
            self.storm = field.storm;
            self.columns.clear();
            self.columns.resize((COLUMNS * COLUMNS) as usize, None);
        }
    }

    /// The column at `(x, z)` if it rains or snows there.
    fn wet(
        &mut self,
        field: &WeatherField,
        terrain: &Terrain,
        x: i32,
        z: i32,
    ) -> Option<RainColumn> {
        let cloud_z = field.cloud_z(z);
        let slot = (x.rem_euclid(COLUMNS) * COLUMNS + z.rem_euclid(COLUMNS)) as usize;
        let column = match self.columns[slot] {
            Some(column) if (column.x, column.z, column.cloud_z) == (x, z, cloud_z) => column,
            _ => {
                let wet = field.raining_over(x, z);
                let column = RainColumn {
                    x,
                    z,
                    cloud_z,
                    wet,
                    alpha: if wet {
                        ((field.sample_front(x, z, 0.1) - 0.2) * 2.).clamp(0.5, 1.)
                    } else {
                        0.
                    },
                    // The climate is the dearest to ask for, so it is not asked of the dry.
                    snow: wet && snows(terrain, x, z),
                };
                self.columns[slot] = Some(column);
                column
            }
        };
        column.wet.then_some(column)
    }
}

/// WeatherRenderer.render: the rain and the snow that fall where the field says, as sheets
/// turned to the camera, and the rings rain makes on still water. Places are from `viewer`.
/// A vertex's `shade` is its alpha and `mode` what it is drawn from: 0 rain, 1 snow, 2 the
/// atlas tile in `tile`. `columns` is what it keeps for the next frame.
pub fn precipitation(
    field: &WeatherField,
    terrain: &Terrain,
    viewer: DVec3,
    fancy: bool,
    columns: &mut RainColumns,
) -> Mesh {
    let mut mesh = Mesh::default();
    if terrain.lighting.dimension != 0 {
        return mesh;
    }
    let center = viewer.floor().as_ivec3();
    let radius = WeatherField::columns_drawn(fancy);
    let middle = radius / 2 - 1;
    let top = field.rain_top();
    if center.y - top > 40 {
        return mesh;
    }
    columns.prepare(field, terrain);
    // Every fourth column out to forty blocks, then every column near by, where it rains.
    // Whether it does is asked first: it is remembered, and mostly it does not.
    let far = (-radius..=radius)
        .flat_map(|dx| (-radius..=radius).map(move |dz| (dx, dz)))
        .filter(|(dx, dz)| dx.abs() >= middle || dz.abs() >= middle)
        .map(|(dx, dz)| ((center.x & -4) + (dx << 2), (center.z & -4) + (dz << 2)));
    let near = (-radius..=radius)
        .flat_map(|dx| (-radius..=radius).map(move |dz| (center.x + dx, center.z + dz)));
    let falls: Vec<(RainColumn, i32)> = far
        .chain(near)
        .filter_map(|(x, z)| {
            let column = columns.wet(field, terrain, x, z)?;
            let ground = field.rain_height(terrain, x, z)?;
            field.in_sight(ground, center.y).then_some((column, ground))
        })
        .collect();
    let (offsets, indices) = rain_tables();
    let table = |x: i32, z: i32| ((x & 15) << 4 | z & 15) as usize;
    let mut quad = |corners: [[f64; 3]; 4],
                    uv: [[f32; 2]; 4],
                    light: f32,
                    alpha: f32,
                    mode: f32,
                    tile: u32| {
        let base = mesh.vertices.len() as u32;
        for (corner, uv) in corners.into_iter().zip(uv) {
            mesh.vertices.push(Vertex {
                #[cfg(debug_assertions)]
                prism: Default::default(),
                position_low: [0.; 3],
                position: (DVec3::from_array(corner) - viewer).as_vec3().to_array(),
                uv,
                tint: [light; 3],
                shade: alpha,
                mode,
                tile,
            });
        }
        mesh.indices
            .extend([base, base + 1, base + 2, base, base + 2, base + 3]);
    };
    for snow in [false, true] {
        let scroll = (field.time * if snow { 0.002 } else { 0.05 }).rem_euclid(1.) as f32;
        for &(RainColumn { x, z, alpha, .. }, ground) in
            falls.iter().filter(|(column, _)| column.snow == snow)
        {
            let v1 = offsets[table(x, z)] + scroll;
            let v2 = (top - ground) as f32 * 0.0625 + v1;
            let light = terrain.brightness(IVec3::new(x, ground, z), 0);
            let u1 = ((x + z) & 3) as f32 * 0.25;
            let u2 = u1 + 0.25;
            // Half a block either side of the column's middle, square to the camera.
            let (mut dx, mut dz) = (
                (viewer.x - (f64::from(x) + 0.5)) as f32,
                (viewer.z - (f64::from(z) + 0.5)) as f32,
            );
            let length = dx * dx + dz * dz;
            if length > 0. {
                let length = length.sqrt() / 0.5;
                (dx, dz) = (-dz / length, dx / length);
            } else {
                (dx, dz) = (0.5, 0.);
            }
            let (x1, x2) = (
                f64::from(x) + 0.5 + f64::from(dx),
                f64::from(x) + 0.5 - f64::from(dx),
            );
            let (z1, z2) = (
                f64::from(z) + 0.5 + f64::from(dz),
                f64::from(z) + 0.5 - f64::from(dz),
            );
            let (low, high) = (f64::from(ground), f64::from(top));
            quad(
                [[x1, low, z1], [x1, high, z1], [x2, high, z2], [x2, low, z2]],
                [[u1, v1], [u1, v2], [u2, v2], [u2, v1]],
                light,
                alpha,
                if snow { 1. } else { 0. },
                0,
            );
        }
        if snow {
            continue;
        }
        // The rings on still water, between the rain and the snow as the original draws.
        let Some(tiles) = field.spec.circle_tiles else {
            continue;
        };
        let scroll = (field.time * 0.07).rem_euclid(1.) as f32;
        for x in center.x - radius..=center.x + radius {
            for z in center.z - radius..=center.z + radius {
                if columns.wet(field, terrain, x, z).is_none() {
                    continue;
                }
                let Some(height) = crate::weather::surface(terrain, x, z) else {
                    continue;
                };
                if (height - center.y).abs() > 40
                    || terrain.block(IVec3::new(x, height - 1, z)) != crate::block::WATER_STILL
                    || height > field.height + 8
                {
                    continue;
                }
                let away = (IVec3::new(x, center.y, z).as_dvec3() - viewer).length() as f32;
                let alpha = ((1. - away / radius as f32) * 4.).min(1.);
                if alpha <= 0.01 {
                    continue;
                }
                let light = terrain.brightness(IVec3::new(x, height, z), 0);
                let frame = ((scroll + offsets[table(x, z)]) * 6.).floor() as usize % 6;
                let index = indices[table(x, z)];
                let (u1, u2) = if index & 1 == 0 { (1., 0.) } else { (0., 1.) };
                let (v1, v2) = if index > 1 { (1., 0.) } else { (0., 1.) };
                let (x, y, z) = (f64::from(x), f64::from(height), f64::from(z));
                quad(
                    [
                        [x, y, z],
                        [x, y, z + 1.],
                        [x + 1., y, z + 1.],
                        [x + 1., y, z],
                    ],
                    [[u1, v1], [u1, v2], [u2, v2], [u2, v1]],
                    light,
                    alpha,
                    2.,
                    u32::from(tiles[frame]),
                );
            }
        }
    }
    mesh
}

#[cfg(test)]
pub(crate) mod tests;
