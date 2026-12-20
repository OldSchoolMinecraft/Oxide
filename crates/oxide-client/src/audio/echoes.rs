//! What comes back at the listener from the blocks around: how long a place rings, and for
//! each sound in it how loud, how soon and how its echoes come.
//!
//! Rays go out from the listener and are followed from face to face (`Survey`). Sound goes
//! the same way in both directions, so wherever a ray has been is a place that a sound can
//! reach the listener from: for each sound (`Survey::echo`) a share of those places are
//! looked at from where it is, and each that it sees is one of its echoes. One set of rays
//! so does for every sound there is.
//!
//! It is done away from the game's thread (`Surveyor`), on the chunks as they were.
use crate::{
    acoustics::{self, BANDS},
    block::*,
    chunk::{CHUNK_HEIGHT, Chunk},
    terrain::Terrain,
};
use glam::{DVec3, IVec3, Vec3};
use std::sync::{Arc, OnceLock};

/// How closely the surroundings are looked at: the rays sent out, at most 1024, how many
/// times each is thrown back, and the places looked at for each sound.
#[derive(Clone, Copy, Debug)]
pub struct Detail {
    pub rays: usize,
    pub bounces: usize,
    pub looks: usize,
}
pub const DETAIL: Detail = Detail {
    rays: 1024,
    bounces: 8,
    looks: 512,
};

impl Detail {
    /// As close a look as may be for what is playing. What the shared ringing saves grows
    /// with the number of sounds, and no more than that is spent on rays: `steady` is for
    /// a listener who stands still, for whom a look lasts five times as long.
    pub fn for_sounds(sounds: usize, steady: bool) -> Self {
        let (rays, looks) = match (sounds, steady) {
            (0..4, false) => (128, 128),
            (0..4, true) | (4..12, false) => (512, 256),
            _ => return DETAIL,
        };
        Self {
            rays,
            looks,
            ..DETAIL
        }
    }
}
/// Metres a second, a block being a metre, through air and through water.
const AIR_SPEED: f32 = 343.;
const WATER_SPEED: f32 = 1480.;
/// What the air takes of a sound's energy a metre, by band.
const AIR_LOSS: [f32; BANDS] = [0.0002, 0.001, 0.005];
/// The share of what a face throws back that goes every way and not as from a mirror.
const SCATTER: f32 = 0.5;
/// Where water meets air nearly all of a sound is thrown back, from either side.
const SURFACE: f32 = 0.97;
/// Chunks around the listener's that rays go through, each way.
const REACH: i32 = 3;
const ACROSS: i32 = 2 * REACH + 1;

/// How loud rain is on a block, by band, beside grass.
fn patter(id: u8) -> [f32; BANDS] {
    let sound = crate::registry::block(id).map_or("", |block| block.sound.as_str());
    match (id, sound) {
        // It drips from leaf to leaf, rings on panes and metal, and drums on boards.
        (LEAVES, _) => [0.6, 1.1, 1.5],
        (GLASS | ICE | GLOWSTONE, _) => [0.9, 1.4, 2.2],
        (GOLD_BLOCK | IRON_BLOCK | DIAMOND_BLOCK, _) => [1.2, 1.8, 2.6],
        (WATER_MOVING | WATER_STILL, _) => [1., 1.5, 1.6],
        (WOOL | SPONGE | SNOW | SNOW_BLOCK, _) | (_, "step.cloth") => [0.5, 0.3, 0.15],
        (_, "step.sand") => [0.8, 0.7, 0.5],
        (_, "step.wood") => [1.6, 1.3, 0.9],
        (_, "step.grass" | "step.gravel") => [1., 1., 1.],
        _ => [0.8, 1., 1.3],
    }
}

/// What a ray does at a block.
#[derive(Clone, Copy)]
enum Kind {
    /// Goes on.
    Open,
    /// Is thrown back.
    Cube,
    /// Is thrown back where the block's shape is.
    Shaped,
    Liquid,
}
#[derive(Clone, Copy)]
struct Face {
    kind: Kind,
    back: [f32; BANDS],
}

fn faces() -> &'static [Face; 256] {
    static FACES: crate::content::Table<[Face; 256]> = crate::content::Table::new();
    FACES.get(|| {
        std::array::from_fn(|id| {
            let id = id as u8;
            let material = acoustics::material(id);
            let kind = if acoustics::liquid(id) {
                Kind::Liquid
            } else if material.reflection == 0. {
                Kind::Open
            } else if material.fills_its_cell() {
                Kind::Cube
            } else {
                Kind::Shaped
            };
            Face {
                kind,
                back: acoustics::reflection(id),
            }
        })
    })
}

/// The chunks around the listener, shared with the game and not copied. Places in it are
/// counted from its lowest corner.
pub struct View {
    corner: IVec3,
    chunks: [Option<Arc<Chunk>>; (ACROSS * ACROSS) as usize],
}

impl View {
    pub fn new(terrain: &Terrain, listener: DVec3) -> Self {
        let cell = listener.floor().as_ivec3();
        let (x, z) = ((cell.x >> 4) - REACH, (cell.z >> 4) - REACH);
        let mut chunks = [const { None }; (ACROSS * ACROSS) as usize];
        for row in 0..ACROSS {
            let keys = (x + row, z)..=(x + row, z + ACROSS - 1);
            for (key, chunk) in terrain.chunks.range(keys) {
                chunks[(row * ACROSS + key.1 - z) as usize] = Some(Arc::clone(chunk));
            }
        }
        Self {
            corner: IVec3::new(x << 4, 0, z << 4),
            chunks,
        }
    }

    fn place(&self, position: DVec3) -> Vec3 {
        (position - self.corner.as_dvec3()).as_vec3()
    }
}

impl acoustics::Ground for View {
    fn chunk(&self, (x, z): (i32, i32)) -> Option<&Chunk> {
        let (x, z) = (x - (self.corner.x >> 4), z - (self.corner.z >> 4));
        ((0..ACROSS).contains(&x) && (0..ACROSS).contains(&z))
            .then(|| self.chunks[(x * ACROSS + z) as usize].as_deref())
            .flatten()
    }
}

/// What a ray met.
struct Hit {
    distance: f32,
    axis: usize,
    back: [f32; BANDS],
}

/// A view with its chunks' blocks at hand.
struct Grid<'a> {
    view: &'a View,
    blocks: [&'a [u8]; (ACROSS * ACROSS) as usize],
    faces: &'static [Face; 256],
    /// The listener is under water or lava.
    submerged: bool,
}

impl<'a> Grid<'a> {
    fn new(view: &'a View, listener: Vec3) -> Self {
        let mut grid = Self {
            view,
            blocks: std::array::from_fn(|index| {
                view.chunks[index]
                    .as_ref()
                    .map_or(&[][..], |chunk| &chunk.block)
            }),
            faces: faces(),
            submerged: false,
        };
        let at = listener.floor().as_ivec3();
        grid.submerged = grid.block(at).is_some_and(acoustics::liquid);
        grid
    }

    /// `None` is out of the view.
    #[inline(always)]
    fn block(&self, cell: IVec3) -> Option<u8> {
        let side = (ACROSS * 16) as u32;
        if cell.x as u32 >= side || cell.z as u32 >= side || cell.y as u32 >= CHUNK_HEIGHT as u32 {
            return None;
        }
        let blocks = self.blocks[((cell.x >> 4) * ACROSS + (cell.z >> 4)) as usize];
        let index = (((cell.x & 15) << 11) | ((cell.z & 15) << 7) | cell.y) as usize;
        Some(blocks.get(index).copied().unwrap_or(AIR))
    }

    /// The first thing that throws a ray back, up to `length` off.
    #[inline]
    fn meet(&self, from: Vec3, direction: Vec3, length: f32) -> Option<Hit> {
        // Nothing sets out from below the world or beside the view, so this rounds down.
        let mut cell = [from.x as i32, from.y as i32, from.z as i32];
        let (from_, along) = (from.to_array(), direction.to_array());
        let (mut next, mut pace, mut step) = ([f32::INFINITY; 3], [f32::INFINITY; 3], [0; 3]);
        for axis in 0..3 {
            if along[axis].abs() > 1e-9 {
                let one = 1. / along[axis];
                let up = along[axis] > 0.;
                step[axis] = if up { 1 } else { -1 };
                next[axis] = (cell[axis] as f32 + f32::from(u8::from(up)) - from_[axis]) * one;
                pace[axis] = one.abs();
            }
        }
        loop {
            // Without a branch: which way it goes next cannot be foreseen.
            let first = (next[0] < next[1]) & (next[0] < next[2]);
            let second = !first & (next[1] < next[2]);
            let goes = [first, second, !(first | second)];
            let enter = next[0].min(next[1]).min(next[2]);
            if enter >= length {
                return None;
            }
            for axis in 0..3 {
                cell[axis] += step[axis] & -i32::from(goes[axis]);
                next[axis] = if goes[axis] {
                    next[axis] + pace[axis]
                } else {
                    next[axis]
                };
            }
            let axis = || usize::from(second) + 2 * usize::from(goes[2]);
            // Out of the view is the open; over the world so is all that goes up.
            let id = match self.block(IVec3::from_array(cell)) {
                Some(id) => id,
                None if cell[1] < 0 || cell[1] >= CHUNK_HEIGHT as i32 => {
                    let inward = (cell[1] < 0) == (step[1] > 0) && step[1] != 0;
                    if inward && self.within(cell) {
                        continue;
                    }
                    return None;
                }
                None => return None,
            };
            if id == AIR && !self.submerged {
                continue;
            }
            let face = &self.faces[usize::from(id)];
            let back = match face.kind {
                Kind::Liquid if self.submerged => continue,
                Kind::Liquid => [SURFACE; BANDS],
                Kind::Open if self.submerged => [SURFACE; BANDS],
                Kind::Open => continue,
                Kind::Cube => face.back,
                Kind::Shaped => {
                    let exit = next[0].min(next[1]).min(next[2]);
                    match self.shape(cell, id, from, direction, (enter, exit), axis()) {
                        Some((distance, axis)) if distance < length => {
                            return Some(Hit {
                                distance,
                                axis,
                                back: face.back,
                            });
                        }
                        _ => continue,
                    }
                }
            };
            return Some(Hit {
                distance: enter,
                axis: axis(),
                back,
            });
        }
    }

    fn within(&self, cell: [i32; 3]) -> bool {
        let side = 0..ACROSS * 16;
        side.contains(&cell[0]) && side.contains(&cell[2])
    }

    /// Where in a cell a ray meets the shape of the block there, and across which axis.
    #[cold]
    fn shape(
        &self,
        cell: [i32; 3],
        id: u8,
        from: Vec3,
        direction: Vec3,
        (enter, exit): (f32, f32),
        axis: usize,
    ) -> Option<(f32, usize)> {
        let cell = IVec3::from_array(cell);
        let chunk = self.view.chunks[((cell.x >> 4) * ACROSS + (cell.z >> 4)) as usize].as_ref()?;
        let (_, meta) = chunk.get_block(cell);
        let (from, direction) = (from.as_dvec3(), direction.as_dvec3());
        let mut met: Option<(f32, usize)> = None;
        for bounds in crate::shapes::collision(cell, id, meta) {
            let Some((near, far, face)) = acoustics::span(from, direction, bounds) else {
                continue;
            };
            let (near, far) = (near as f32, far as f32);
            let (near, face) = if near < enter {
                (enter, axis)
            } else {
                (near, face)
            };
            if near <= exit && far > enter && met.is_none_or(|(nearest, _)| near < nearest) {
                met = Some((near, face));
            }
        }
        met
    }

    /// Whether nothing that throws sound back stands between two places.
    fn clear(&self, from: Vec3, to: Vec3) -> bool {
        let offset = to - from;
        let length = offset.length();
        length < 1e-4 || self.meet(from, offset / length, length - 0.01).is_none()
    }
}

/// Directions spread evenly over the sphere, always the same: nothing changes for one who
/// stands still.
fn directions() -> &'static [Vec3; 1024] {
    static DIRECTIONS: OnceLock<[Vec3; 1024]> = OnceLock::new();
    DIRECTIONS.get_or_init(|| {
        let turn = std::f64::consts::PI * (3. - 5_f64.sqrt());
        std::array::from_fn(|index| {
            let y = 1. - (2 * index + 1) as f64 / 1024.;
            let radius = (1. - y * y).sqrt();
            let (sin, cos) = (turn * index as f64).sin_cos();
            DVec3::new(cos * radius, y, sin * radius).as_vec3()
        })
    })
}

/// Chance, the same every time.
fn dice(seed: u32) -> u32 {
    let mut x = seed.wrapping_mul(0x9E37_79B9) ^ 0x85EB_CA6B;
    x ^= x >> 15;
    x = x.wrapping_mul(0x2C1B_3C6D);
    x ^= x >> 12;
    x = x.wrapping_mul(0x297A_2D39);
    x ^ (x >> 15)
}

/// Where a ray was thrown back.
#[derive(Clone, Copy, Default)]
struct Place {
    at: Vec3,
    normal: Vec3,
    /// How far the ray had come by then, and what it had left going on from there.
    gone: f32,
    left: [f32; BANDS],
}

/// How a place rings, whatever sounds in it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Space {
    /// Seconds for the ringing to fall by 60 dB, by band.
    pub decay: [f32; BANDS],
    /// How loud the bands ring, as energy beside the middle one.
    pub tone: [f32; BANDS],
    /// What comes back, as energy beside what comes straight from a metre off: once from
    /// the faces about, and all that comes later, which is as loud wherever the sound is.
    pub once: f32,
    pub later: f32,
    /// The middle distance a ray goes between one face and the next.
    pub free_path: f32,
}

impl Space {
    /// The energy that comes back of a sound `away` from the listener, beside what comes
    /// of it straight.
    pub fn level(&self, away: f32) -> f32 {
        let near = 2. * self.free_path.min(6.);
        away * away * (self.later + self.once / (away * away + near * near))
    }
}

/// How rain falling all around is heard, as loudness beside rain on open grass, by band.
pub type Rain = [f32; BANDS];

/// Echoes sent one by one, before the ringing takes over.
pub const TAPS: usize = 6;

/// How a sound is thrown back at the listener. Loudness is as amplitude beside the sound
/// come straight, and time is counted from when that comes.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Echo {
    /// Seconds and loudness of each.
    pub taps: [(f32, f32); TAPS],
    /// When the ringing sets in, and how loud all of it is.
    pub ringing: (f32, f32),
}

impl Echo {
    fn energy(&self) -> f32 {
        self.taps
            .iter()
            .chain([&self.ringing])
            .map(|(_, loud)| loud * loud)
            .sum()
    }
    fn scale(&mut self, by: f32) {
        for (_, loud) in self.taps.iter_mut().chain([&mut self.ringing]) {
            *loud *= by;
        }
    }
    /// The echoes of what has no place of its own, the game's music: as of a sound far
    /// off, which rings the most, for music never stops to let its ringing be heard.
    pub fn around(space: &Space) -> Self {
        Self::plain(space, 16.)
    }
    /// The echoes a sound `away` from the listener has in `space`, going by nothing but how
    /// it rings: all of it as loud as it should be, and as soon as the walls are near.
    pub fn plain(space: &Space, away: f32) -> Self {
        let away = away.clamp(1., 16.);
        let loud = space.level(away).sqrt();
        let time = space.free_path / AIR_SPEED;
        let mut echo = Self::default();
        for (index, tap) in echo.taps.iter_mut().enumerate() {
            *tap = (
                (time * (0.5 + 0.4 * index as f32)).min(HANDOVER),
                loud * (EARLY_SHARE / TAPS as f32).sqrt(),
            );
        }
        echo.ringing = ((time * 2.5).min(HANDOVER), loud * (1. - EARLY_SHARE).sqrt());
        echo
    }
}

/// A bin of the early echoes, in seconds, and how many there are.
const BIN: f32 = 0.0005;
const BINS: usize = 240;
/// The ringing takes over from the single echoes by now at the latest, and once this share
/// of all that comes back has come.
const HANDOVER: f32 = 0.045;
const EARLY_SHARE: f32 = 0.6;

/// The listener's rays, as last followed.
pub struct Survey {
    detail: Detail,
    /// The lowest corner of the view they were followed in, which all places are from.
    corner: IVec3,
    listener: Vec3,
    /// Places by ray and then by bounce, `detail.bounces` to a ray, and how many each ray has.
    places: Vec<Place>,
    counts: Vec<u8>,
    speed: f32,
    space: Space,
    /// What is left of a sound's energy at each bounce once rays have settled, and the
    /// time one takes.
    kept: f32,
}

impl Default for Survey {
    fn default() -> Self {
        Self::new(DETAIL)
    }
}

impl Survey {
    pub fn new(detail: Detail) -> Self {
        Self {
            detail,
            corner: IVec3::ZERO,
            listener: Vec3::ZERO,
            places: vec![Place::default(); detail.rays * detail.bounces],
            counts: vec![0; detail.rays],
            speed: AIR_SPEED,
            space: Space::default(),
            kept: 0.,
        }
    }

    pub fn space(&self) -> Space {
        self.space
    }

    /// How closely to look from the next time on, up to how it was made to.
    pub fn set_detail(&mut self, detail: Detail) {
        let most = self.counts.len();
        self.detail = Detail {
            rays: detail.rays.min(most),
            bounces: self.detail.bounces,
            looks: detail.looks,
        };
    }

    /// Follows every ray.
    pub fn take(&mut self, view: &View, listener: DVec3) {
        self.follow(view, listener, 0..self.detail.rays);
        self.settle();
    }

    /// Follows some of the rays; `settle` once all have been.
    pub fn follow(&mut self, view: &View, listener: DVec3, rays: std::ops::Range<usize>) {
        self.corner = view.corner;
        self.listener = view.place(listener);
        let grid = Grid::new(view, self.listener);
        self.speed = if grid.submerged {
            WATER_SPEED
        } else {
            AIR_SPEED
        };
        let Detail {
            rays: all, bounces, ..
        } = self.detail;
        let directions = directions();
        for ray in rays {
            let (mut from, mut direction) = (self.listener, directions[ray * 1024 / all]);
            let (mut left, mut gone) = ([1.; BANDS], 0.);
            let places = &mut self.places[ray * bounces..][..bounces];
            let mut count = 0;
            while count < bounces {
                let Some(hit) = grid.meet(from, direction, f32::INFINITY) else {
                    break;
                };
                gone += hit.distance;
                for (left, back) in left.iter_mut().zip(hit.back) {
                    *left *= back;
                }
                let mut normal = Vec3::ZERO;
                normal[hit.axis] = -direction[hit.axis].signum();
                from += direction * hit.distance + normal * 1e-3;
                places[count] = Place {
                    at: from,
                    normal,
                    gone,
                    left,
                };
                count += 1;
                let dice = dice((ray * bounces + count) as u32);
                if ((dice >> 16) as f32) < SCATTER * 65536. {
                    direction = (normal * 1.001 + directions[(dice & 1023) as usize]).normalize();
                } else {
                    direction[hit.axis] = -direction[hit.axis];
                }
            }
            self.counts[ray] = count as u8;
        }
    }

    /// Works out how the place rings from where the rays have been.
    pub fn settle(&mut self) {
        // What is left after each bounce, and, for how fast the ringing falls, the time
        // the rays took from the middle bounce to the last.
        let Detail { rays, bounces, .. } = self.detail;
        let middle = bounces / 2;
        let mut left = vec![[0_f32; BANDS]; bounces];
        let (mut time, mut squares) = ([0_f32; BANDS], [0_f32; BANDS]);
        let (mut travelled, mut hits) = (0., 0);
        let (mut later, mut once) = (0., 0.);
        for (ray, &count) in self.counts[..self.detail.rays].iter().enumerate() {
            let places = &self.places[ray * bounces..][..usize::from(count)];
            for (sum, place) in left.iter_mut().zip(places) {
                for (sum, left) in sum.iter_mut().zip(place.left) {
                    *sum += left;
                }
            }
            once += places.first().map_or(0., |first| first.left[1]);
            // Those that come back by way of more than one face, seen from the listener.
            for place in places.iter().skip(1) {
                let offset = self.listener - place.at;
                let away = offset.length().max(1.);
                let facing = offset.dot(place.normal).max(0.) / away;
                later += place.left[1] * 4. * facing / (away * away);
            }
            if let Some(last) = places.last() {
                travelled += last.gone;
                hits += places.len();
            }
            if let Some(last) = places.get(bounces - 1) {
                let took = last.gone - places[middle - 1].gone;
                for band in 0..BANDS {
                    time[band] += last.left[band] * took;
                    squares[band] += last.left[band] * took * took;
                }
            }
        }
        let mut space = Space {
            free_path: if hits > 0 {
                travelled / hits as f32
            } else {
                48.
            },
            ..Space::default()
        };
        let mut kept = [0.; BANDS];
        for band in 0..BANDS {
            let (before, after) = (left[middle - 1][band], left[bounces - 1][band]);
            if after < 1e-9 * rays as f32 {
                space.decay[band] = 0.05;
                continue;
            }
            // The rate at which the rays' energy, weighed by when each has it, neither
            // grows nor shrinks: ln(after/before) + rate * mean + rate^2 * variance / 2 = 0.
            let lost = (after / before).ln().min(-1e-3);
            kept[band] = (lost / (bounces - middle) as f32).exp();
            let mean = time[band] / after;
            let spread = (squares[band] / after - mean * mean).max(1e-6 * mean * mean);
            let rate = ((mean * mean - 2. * spread * lost).sqrt() - mean) / spread;
            let rate = (rate + AIR_LOSS[band]) * self.speed;
            space.decay[band] = (6. * std::f32::consts::LN_10 / rate).clamp(0.05, 6.);
        }
        self.kept = kept[1];
        // All that is thrown back, from first to last and on from there.
        let sums: [f32; BANDS] = std::array::from_fn(|band| {
            left.iter().map(|left| left[band]).sum::<f32>()
                + left[bounces - 1][band] * kept[band] / (1. - kept[band])
        });
        let sums: [f32; BANDS] =
            std::array::from_fn(|band| sums[band] / (1. + AIR_LOSS[band] * space.free_path * 8.));
        space.tone = sums.map(|sum| {
            if sums[1] > 0. {
                (sum / sums[1]).clamp(0.05, 20.)
            } else {
                1.
            }
        });
        let after_one = sums[1] - left[0][1];
        let followed = left.iter().skip(1).map(|left| left[1]).sum::<f32>();
        space.once = once / rays as f32;
        space.later = if followed > 0. {
            later / rays as f32 * after_one / followed
        } else {
            0.
        };
        self.space = space;
    }

    /// How rain is heard where the listener is: each place a ray came to brings the patter
    /// of the rain that falls on it, or on the roof over it and the ground behind the wall
    /// through what is between. Every step toward shelter so takes a little more of it,
    /// and each roof has its own sound.
    pub fn rain(&self, view: &View) -> Rain {
        /// Rain is not heard through more blocks than this.
        const THICKEST: i32 = 5;
        /// What each time thrown back takes of it, beside what the face does: the game plays
        /// ringing far quieter than it is, and rain is not to be louder in a bare room.
        const HELD_BACK: f32 = 0.25;
        /// What the surface lets by of the energy of rain that falls on it, to one under it.
        const UNDER_WATER: [f32; BANDS] = [0.5, 0.03, 0.0002];
        let grid = Grid::new(view, self.listener);
        // The highest block in each column that keeps rain off, once it has been looked for.
        let mut tops = vec![i16::MIN; (ACROSS * 16 * ACROSS * 16) as usize];
        let mut top = |x: i32, z: i32| {
            let side = ACROSS * 16;
            if !(0..side).contains(&x) || !(0..side).contains(&z) {
                return None;
            }
            let held = &mut tops[(x * side + z) as usize];
            if *held == i16::MIN {
                *held = (0..CHUNK_HEIGHT as i32)
                    .rev()
                    .find(|&y| {
                        grid.block(IVec3::new(x, y, z)).is_some_and(|id| {
                            !matches!(grid.faces[usize::from(id)].kind, Kind::Open)
                        })
                    })
                    .map_or(-1, |y| y as i16);
            }
            Some(i32::from(*held))
        };
        let pass = |cell: IVec3, left: &mut [f32; BANDS]| {
            let id = grid.block(cell).unwrap_or(AIR);
            let absorption = acoustics::material(id).absorption;
            for (left, share) in left.iter_mut().zip(acoustics::taking(id)) {
                // Of loudness; of energy it is the square.
                *left *= (-2. * absorption * share).exp();
            }
        };
        let bounces = self.detail.bounces;
        let mut sum = [0.; BANDS];
        for (ray, &count) in self.counts[..self.detail.rays].iter().enumerate() {
            let (mut before, mut held) = ([1.; BANDS], 1.);
            for place in &self.places[ray * bounces..][..usize::from(count)] {
                let mut left = before;
                held *= HELD_BACK;
                before = place.left.map(|left| left * held);
                let cell = (place.at - place.normal * 0.01).floor().as_ivec3();
                let Some(roof) = top(cell.x, cell.z) else {
                    continue;
                };
                let struck = if place.normal.y > 0.5 {
                    // The ground, if nothing is over it.
                    if roof > cell.y {
                        continue;
                    }
                    cell
                } else if place.normal.y < -0.5 && grid.submerged && roof == cell.y - 1 {
                    // The surface from below, with nothing over it: the drops are heard,
                    // but little of them besides the lows.
                    for (left, through) in left.iter_mut().zip(UNDER_WATER) {
                        *left *= through;
                    }
                    IVec3::new(cell.x, roof, cell.z)
                } else if place.normal.y < -0.5 {
                    // A roof from below.
                    if roof < cell.y || roof - cell.y >= THICKEST {
                        continue;
                    }
                    for y in cell.y..=roof {
                        pass(IVec3::new(cell.x, y, cell.z), &mut left);
                    }
                    IVec3::new(cell.x, roof, cell.z)
                } else {
                    // A wall, with the open behind it.
                    let behind = cell - place.normal.as_ivec3();
                    let Some(ground) = top(behind.x, behind.z) else {
                        continue;
                    };
                    if ground >= behind.y {
                        continue;
                    }
                    pass(cell, &mut left);
                    // Half of what is seen from there is sky.
                    left = left.map(|left| left * 0.5);
                    IVec3::new(behind.x, ground.max(0), behind.z)
                };
                let patter = patter(grid.block(struck).unwrap_or(AIR));
                for band in 0..BANDS {
                    sum[band] += left[band] * patter[band];
                }
            }
        }
        // On open grass the half of the rays that go down each meet the ground once.
        sum.map(|sum| (sum / (0.5 * self.detail.rays as f32)).sqrt().min(1.6))
    }

    /// The echoes of a sound at `source`, in the view the rays were followed through.
    ///
    /// The sound is sent to ring as it is heard, `gain` as loud as it would be with nothing
    /// in its way. What reaches the listener from face to face is not muffled by what is on
    /// the straight line, so that much is made up for. A sound no ray has come near is
    /// heard through the wall alone, and rings with what comes through.
    pub fn echo(&self, view: &View, source: DVec3, gain: f32) -> Echo {
        let mut round = self.seen(view, source);
        if gain >= 1. {
            return round;
        }
        let moved = (self.corner - view.corner).as_vec3();
        let away = view.place(source).distance(self.listener + moved);
        let walled = self.space.level(away.clamp(1., 16.));
        let gain = (gain * gain).max(0.01);
        if round.energy() / gain < walled * 0.003 {
            return Echo::plain(&self.space, away);
        }
        round.scale(gain.sqrt().recip());
        round
    }

    fn seen(&self, view: &View, source: DVec3) -> Echo {
        // The view may have moved on since the rays were followed.
        let moved = (self.corner - view.corner).as_vec3();
        let listener = self.listener + moved;
        let source = view.place(source);
        let mut grid = Grid::new(view, listener);
        let here = source.floor().as_ivec3();
        grid.submerged |= grid.block(here).is_some_and(acoustics::liquid);
        let straight = source.distance(listener).max(0.5);
        let unit = 4. * straight * straight;
        let mut bins = [0_f32; BINS];
        let mut late = 0.;
        let Detail {
            rays,
            bounces,
            looks,
        } = self.detail;
        let mut by_bounce = [0_f32; 32];
        let mut add = |length: f32, energy: f32| {
            let energy = energy * (-AIR_LOSS[1] * length).exp();
            let bin = ((length - straight).max(0.) / self.speed / BIN) as usize;
            match bins.get_mut(bin) {
                Some(bin) => *bin += energy,
                None => late += energy,
            }
            energy
        };
        // Each look is at one bounce of one ray, and stands for those it passes over.
        let weight = unit * bounces as f32 / looks as f32;
        for look in 0..looks {
            let ray = look * rays / looks;
            let bounce = (look * 5 + look / bounces) % bounces;
            if bounce >= usize::from(self.counts[ray]) {
                continue;
            }
            let place = &self.places[ray * bounces + bounce];
            let at = place.at + moved;
            let offset = source - at;
            let away = offset.length();
            let facing = offset.dot(place.normal) / away;
            if facing <= 0. || !grid.clear(at, source) {
                continue;
            }
            // The first time back, what goes as from a mirror is found below.
            let share = match bounce {
                0 => SCATTER,
                1 => 1. - (1. - SCATTER) * (1. - SCATTER),
                _ => 1.,
            };
            let energy = share * weight * place.left[1] * facing / (away * away).max(0.25);
            by_bounce[bounce] += add(place.gone + away, energy);
        }
        // As from a mirror: the faces nearest the listener each way stand square to an
        // axis, so where each throws the sound back is known.
        let mut walls = [const { None }; 6];
        for axis in 0..3 {
            for side in [-1., 1.] {
                let mut direction = Vec3::ZERO;
                direction[axis] = side;
                let Some(wall) = grid.meet(listener, direction, f32::INFINITY) else {
                    continue;
                };
                let plane = listener[axis] + side * wall.distance;
                let mut image = source;
                image[axis] = 2. * plane - source[axis];
                // The sound must be on the same side of the face.
                if (plane - source[axis]) * side <= 0. {
                    continue;
                }
                let offset = image - listener;
                let length = offset.length();
                let Some(hit) = grid.meet(listener, offset / length, length) else {
                    continue;
                };
                let at = listener + offset * (hit.distance / length);
                if hit.axis != axis || (at[axis] - plane).abs() > 0.01 {
                    continue;
                }
                let mut at = at;
                at[axis] -= side * 1e-3;
                if grid.clear(at, source) {
                    let energy = (1. - SCATTER) * hit.back[1] * straight * straight;
                    add(length, energy / (length * length));
                    walls[2 * axis + usize::from(side > 0.)] = Some((axis, plane, hit.back[1]));
                }
            }
        }
        // And from two of them, one after the other: corners, and walls across from one another.
        for (one, first) in walls.iter().enumerate() {
            for (two, second) in walls.iter().enumerate() {
                let (Some(first), Some(second)) = (first, second) else {
                    continue;
                };
                // Round a corner it is the same either way; between two walls it is not.
                if one == two || (first.0 != second.0 && one > two) {
                    continue;
                }
                let mut image = source;
                image[first.0] = 2. * first.1 - image[first.0];
                image[second.0] = 2. * second.1 - image[second.0];
                let length = image.distance(listener);
                let energy = (1. - SCATTER) * (1. - SCATTER) * first.2 * second.2;
                add(length, energy * straight * straight / (length * length));
            }
        }
        // What the rays had yet to bring when they were dropped.
        let last = &by_bounce[bounces / 2..bounces];
        let mean = last.iter().sum::<f32>() / last.len() as f32;
        let middle = self.kept.powf((last.len() + 1) as f32 / 2.);
        let tail = mean * middle / (1. - self.kept).max(0.02);
        self.arrange(&bins, late + tail)
    }

    /// Picks the single echoes out of the early ones: each stands for a share of them, at
    /// the middle of when that share comes.
    fn arrange(&self, bins: &[f32; BINS], late: f32) -> Echo {
        let all = bins.iter().sum::<f32>() + late;
        if all < 1e-7 {
            return Echo::default();
        }
        // When so much of the early energy has come.
        let when = |share: f32| {
            let goal = share * all;
            let mut sum = 0.;
            for (bin, energy) in bins.iter().enumerate() {
                if *energy > 0. && sum + energy >= goal {
                    return (bin as f32 + (goal - sum) / energy) * BIN;
                }
                sum += energy;
            }
            BINS as f32 * BIN
        };
        let over = when(EARLY_SHARE).min(HANDOVER);
        let early = bins[..(over / BIN) as usize + 1].iter().sum::<f32>() / all;
        let early = if early > 0.98 { 1. } else { early };
        let mut echo = Echo::default();
        let mut from = 0.;
        for (index, tap) in echo.taps.iter_mut().enumerate() {
            // Finer about the first tenth, which is what tells the ear how near the walls are.
            let to = if early > 0.2 {
                [0.07_f32, 0.13, 0., 0., 0., 0.][index]
                    .max(0.13 + (early - 0.13) * (index as f32 - 1.) / 4.)
            } else {
                early * (index + 1) as f32 / TAPS as f32
            };
            *tap = (when((from + to) / 2.).min(over), ((to - from) * all).sqrt());
            from = to;
        }
        echo.ringing = (over, ((1. - early) * all).sqrt());
        echo
    }
}
