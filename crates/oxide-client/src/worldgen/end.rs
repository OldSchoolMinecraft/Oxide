//! Release 1.0's End (ChunkProviderEnd, WorldProviderEnd): one island of end stone in the
//! dark, with towers of obsidian that each hold a crystal (BiomeEndDecorator, WorldGenSpikes),
//! and the dragon over it. It is dimension 1, in the folder `DIM1`, of a world whose rules
//! have it (`structures.end`), unless a mod has that number for a dimension of its own.
use crate::{
    biome::JavaRandom,
    block,
    block_update::{Blocks, ChunkKey, Level},
    chunk::Chunk,
    late,
    layered::noise::Octaves,
};
use glam::{DVec3, IVec3};
use std::sync::Arc;

/// WorldProviderEnd.worldType.
pub(crate) const DIMENSION: i8 = 1;
/// WorldProviderEnd.func_40469_f: where whoever comes in stands.
pub(crate) const ENTRANCE: IVec3 = IVec3::new(100, 50, 0);
/// The hour its sky stands at: WorldProviderEnd.calculateCelestialAngle is always 0, noon's.
pub(crate) const HOUR: i64 = 6000;
/// WorldProviderEnd.getFogColor: 0x8080A0 at 0.15.
pub(crate) const FOG: [f32; 3] = [
    128. / 255. * 0.15,
    128. / 255. * 0.15,
    160. / 255. * 0.15,
];

/// Whether a dimension is the End. A mod's dimension 1 never is, nor is one of a world that
/// has nothing of Release 1.0's.
pub(crate) fn is(dimension: i8) -> bool {
    dimension == DIMENSION && crate::content::dimension(DIMENSION).is_none() && late::known()
}

/// What the End is made with that is no block.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Made {
    Crystal,
    Dragon,
}

/// EntityRenderer.updateLightmap's red, green and blue for the End, where a level of light
/// from blocks reaches, with the torches' flicker at rest.
pub(crate) fn lightmap(level: u8) -> [f32; 3] {
    let dark = 1. - f32::from(level.min(15)) / 15.;
    let v = (1. - dark) / (dark * 3. + 1.) * 1.5;
    [
        0.22 + v * 0.75,
        0.28 + v * ((v * 0.6 + 0.4) * 0.6 + 0.4) * 0.75,
        0.25 + v * (v * v * 0.6 + 0.4) * 0.75,
    ]
    .map(|c| c.min(1.) * 0.96 + 0.03)
}

pub(crate) struct TheEnd {
    seed: i64,
    low: Octaves,
    high: Octaves,
    selector: Octaves,
}

/// The cells of the density grid: 8 blocks across and 4 high, two by 32 by two a chunk.
const GRID: [usize; 3] = [3, 33, 3];

impl TheEnd {
    pub(crate) fn new(seed: i64) -> Self {
        let mut random = JavaRandom::new(seed);
        // Two more sets are made after these, whose noise is worked out and multiplied away.
        Self {
            seed,
            low: Octaves::new(&mut random, 16),
            high: Octaves::new(&mut random, 16),
            selector: Octaves::new(&mut random, 8),
        }
    }

    /// ChunkProviderEnd.provideChunk. Nothing lights the sky here (hasNoSky).
    pub(crate) fn chunk(&self, cx: i32, cz: i32) -> Arc<Chunk> {
        let mut chunk = Chunk::new();
        let c = Arc::make_mut(&mut chunk);
        self.terrain(cx, cz, &mut c.block);
        // func_40381_b then covers stone with end stone, and there is none to cover.
        c.sky_light.inner.fill(0);
        chunk
    }

    /// ChunkProviderEnd.func_40379_a: the density, which falls off with the distance from the
    /// middle of the world, and to the top and the bottom.
    fn density(&self, cx: i32, cz: i32) -> Vec<f64> {
        let (x, z) = (cx.wrapping_mul(2), cz.wrapping_mul(2));
        let (across, up) = (684.412 * 2., 684.412);
        let selector = self.selector.generate(
            [x, 0, z],
            GRID,
            [across / 80., up / 160., across / 80.],
        );
        let low = self.low.generate([x, 0, z], GRID, [across, up, across]);
        let high = self.high.generate([x, 0, z], GRID, [across, up, across]);
        let mut out = vec![0.; GRID[0] * GRID[1] * GRID[2]];
        let mut at = 0;
        for i in 0..GRID[0] as i32 {
            for k in 0..GRID[2] as i32 {
                let (dx, dz) = (i.wrapping_add(x) as f32, k.wrapping_add(z) as f32);
                let island = (100. - (dx * dx + dz * dz).sqrt() * 8.).clamp(-100., 80.);
                for j in 0..GRID[1] as i32 {
                    let (a, b) = (low[at] / 512., high[at] / 512.);
                    let mix = (selector[at] / 10. + 1.) / 2.;
                    let mut v = if mix < 0. {
                        a
                    } else if mix > 1. {
                        b
                    } else {
                        a + (b - a) * mix
                    };
                    v -= 8.;
                    v += f64::from(island);
                    let middle = GRID[1] as i32 / 2 - 2;
                    if j > middle {
                        let top = f64::from((j - middle) as f32 / 64.).clamp(0., 1.);
                        v = v * (1. - top) + -3000. * top;
                    }
                    if j < 8 {
                        let bottom = f64::from((8 - j) as f32 / 7.);
                        v = v * (1. - bottom) + -30. * bottom;
                    }
                    out[at] = v;
                    at += 1;
                }
            }
        }
        out
    }

    /// ChunkProviderEnd.func_40380_a: end stone where the density is above zero.
    fn terrain(&self, cx: i32, cz: i32, blocks: &mut [u8]) {
        let noise = self.density(cx, cz);
        let at = |x: usize, z: usize, y: usize| noise[(x * GRID[2] + z) * GRID[1] + y];
        for gx in 0..2 {
            for gz in 0..2 {
                for gy in 0..32 {
                    let mut n = [
                        at(gx, gz, gy),
                        at(gx, gz + 1, gy),
                        at(gx + 1, gz, gy),
                        at(gx + 1, gz + 1, gy),
                    ];
                    let step = [
                        (at(gx, gz, gy + 1) - n[0]) * 0.25,
                        (at(gx, gz + 1, gy + 1) - n[1]) * 0.25,
                        (at(gx + 1, gz, gy + 1) - n[2]) * 0.25,
                        (at(gx + 1, gz + 1, gy + 1) - n[3]) * 0.25,
                    ];
                    for sy in 0..4 {
                        let y = gy * 4 + sy;
                        let (mut a, mut b) = (n[0], n[1]);
                        let (da, db) = ((n[2] - n[0]) * 0.125, (n[3] - n[1]) * 0.125);
                        for sx in 0..8 {
                            let x = gx * 8 + sx;
                            let mut value = a;
                            let dz = (b - a) * 0.125;
                            for sz in 0..8 {
                                if value > 0. {
                                    blocks[x << 11 | (gz * 8 + sz) << 7 | y] = late::END_STONE;
                                }
                                value += dz;
                            }
                            a += da;
                            b += db;
                        }
                        for (n, step) in n.iter_mut().zip(step) {
                            *n += step;
                        }
                    }
                }
            }
        }
    }

    /// ChunkProviderEnd.populate and BiomeEndDecorator.decorate_do. Java draws from World.rand,
    /// which is not seeded by the world's seed: a chunk's own random stands in for it here,
    /// so that a world of one seed always has the same towers.
    pub(crate) fn populate(&self, level: &mut impl Level, (cx, cz): ChunkKey) {
        let mixed = i64::from(cx)
            .wrapping_mul(341_873_128_712)
            .wrapping_add(i64::from(cz).wrapping_mul(132_897_987_541))
            ^ self.seed;
        let mut w = Blocks::new(
            level,
            JavaRandom::new(mixed),
            JavaRandom::new(mixed ^ 0x5DEE_CE66),
        );
        w.fall_instantly = true;
        let base = (cx * 16, cz * 16);
        // BiomeDecorator.generateOres: veins in stone, of which there is none: only drawn.
        for (tries, size, below) in [
            (20, 32, 128),
            (10, 32, 128),
            (20, 16, 128),
            (20, 8, 64),
            (2, 8, 32),
            (8, 7, 16),
            (1, 7, 16),
        ] {
            for _ in 0..tries {
                let p = w.at(base, 0, |w| w.int(below));
                w.ore(p, block::STONE, size, false);
            }
        }
        let p = w.at(base, 0, |w| w.int(16) + w.int(16));
        w.ore(p, block::STONE, 6, false);
        if w.int(5) == 0 {
            let x = base.0 + w.int(16) + 8;
            let z = base.1 + w.int(16) + 8;
            let y = w.top_solid(x, z);
            w.spike(IVec3::new(x, y, z));
        }
        if (cx, cz) == (0, 0) {
            let yaw = w.random.float() * 360.;
            w.level.spawn_end(Made::Dragon, DVec3::new(0., 128., 0.), yaw);
        }
    }
}

impl<L: Level> Blocks<'_, L> {
    /// WorldGenSpikes: a round tower of obsidian on end stone that lies flat under all of it,
    /// a block of bedrock on its top, and a crystal on that.
    fn spike(&mut self, p: IVec3) {
        if !self.air(p) || self.id(p - IVec3::Y) != late::END_STONE {
            return;
        }
        let height = self.int(32) + 6;
        let radius = self.int(4) + 1;
        let round: Vec<IVec3> = (-radius..=radius)
            .flat_map(|x| (-radius..=radius).map(move |z| IVec3::new(x, 0, z)))
            .filter(|d| d.x * d.x + d.z * d.z <= radius * radius + 1)
            .collect();
        if (round.iter()).any(|&d| self.id(p + d - IVec3::Y) != late::END_STONE) {
            return;
        }
        for y in p.y..(p.y + height).min(128) {
            for d in &round {
                self.set_notify(IVec3::new(p.x + d.x, y, p.z + d.z), block::OBSIDIAN);
            }
        }
        let yaw = self.random.float() * 360.;
        let top = IVec3::new(p.x, p.y + height, p.z);
        let at = DVec3::new(
            f64::from(p.x as f32 + 0.5),
            f64::from(top.y),
            f64::from(p.z as f32 + 0.5),
        );
        self.level.spawn_end(Made::Crystal, at, yaw);
        self.set_notify(top, block::BEDROCK);
    }
}

#[cfg(test)]
mod tests;
