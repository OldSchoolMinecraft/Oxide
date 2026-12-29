//! The Nether's terrain (ChunkProviderHell): netherrack over a lava sea below 32, soul sand
//! and gravel near 64, a bedrock floor and roof and MapGenCavesHell, then its decoration:
//! lava springs, fire, glowstone and mushrooms.
use crate::{
    biome::JavaRandom,
    block,
    block_update::{Blocks, ChunkKey, Level},
    chunk::Chunk,
    generation::{Octaves, caves},
};
use glam::IVec3;
use std::sync::{Arc, Mutex};

pub(crate) struct Hell {
    seed: i64,
    /// ChunkProviderHell.hellRNG: seeded again for each chunk it makes, and decoration goes
    /// on from wherever the last chunk the world took left it (`provided`). Chunks made
    /// ahead of time on the worker thread don't touch it.
    random: Mutex<JavaRandom>,
    low: Octaves,
    high: Octaves,
    selector: Octaves,
    sand_gravel: Octaves,
    depth: Octaves,
}

impl Hell {
    pub(crate) fn new(seed: i64) -> Self {
        let mut random = JavaRandom::new(seed);
        let mut octaves = |n| Octaves::new(&mut random, n);
        let (low, high, selector) = (octaves(16), octaves(16), octaves(8));
        let (sand_gravel, depth) = (octaves(4), octaves(4));
        // Two more octave sets are made, moving the random on, but their noise goes unused.
        octaves(10);
        octaves(16);
        Self {
            seed,
            random: Mutex::new(random),
            low,
            high,
            selector,
            sand_gravel,
            depth,
        }
    }

    /// ChunkProviderHell.provideChunk. Nothing lights the sky here.
    pub(crate) fn chunk(&self, cx: i32, cz: i32) -> Arc<Chunk> {
        let mut random = JavaRandom::new(
            i64::from(cx)
                .wrapping_mul(341_873_128_712)
                .wrapping_add(i64::from(cz).wrapping_mul(132_897_987_541)),
        );
        let mut blocks = vec![0u8; 32768];
        self.terrain(cx, cz, &mut blocks);
        self.surface(cx, cz, &mut blocks, &mut random);
        caves(self.seed, cx, cz, &mut blocks, true);
        let mut chunk = Chunk::new();
        let c = Arc::make_mut(&mut chunk);
        c.block.copy_from_slice(&blocks);
        c.sky_light.inner.fill(0);
        chunk
    }

    /// ChunkProviderHell.func_4057_a: a 5x17x5 density grid, closed off at the top and bottom.
    fn density(&self, cx: i32, cz: i32) -> Vec<f64> {
        let (x, z) = (f64::from(cx * 4), f64::from(cz * 4));
        let size = [5, 17, 5];
        let (horizontal, vertical) = (684.412, 2053.236);
        let selector = self.selector.generate(
            [x, 0., z],
            size,
            [horizontal / 80., vertical / 60., horizontal / 80.],
        );
        let low = self
            .low
            .generate([x, 0., z], size, [horizontal, vertical, horizontal]);
        let high = self
            .high
            .generate([x, 0., z], size, [horizontal, vertical, horizontal]);
        let mut profile = [0.; 17];
        for (j, p) in profile.iter_mut().enumerate() {
            *p = (j as f64 * std::f64::consts::PI * 6. / 17.).cos() * 2.;
            let d = if j > 8 { 16 - j } else { j } as f64;
            if d < 4. {
                let d = 4. - d;
                *p -= d * d * d * 10.;
            }
        }
        let mut out = vec![0.; 5 * 17 * 5];
        for (index, value) in out.iter_mut().enumerate() {
            let j = index % 17;
            let (a, b) = (low[index] / 512., high[index] / 512.);
            let mix = (selector[index] / 10. + 1.) / 2.;
            let mut v = if mix < 0. {
                a
            } else if mix > 1. {
                b
            } else {
                a + (b - a) * mix
            } - profile[j];
            if j > 13 {
                let top = f64::from((j - 13) as f32 / 3.);
                v = v * (1. - top) + -10. * top;
            }
            *value = v;
        }
        out
    }

    /// ChunkProviderHell.func_4059_a: netherrack where the density is above zero, and still
    /// lava below 32.
    fn terrain(&self, cx: i32, cz: i32, blocks: &mut [u8]) {
        let noise = self.density(cx, cz);
        let at = |x: usize, z: usize, y: usize| noise[(x * 5 + z) * 17 + y];
        for gx in 0..4 {
            for gz in 0..4 {
                for gy in 0..16 {
                    let mut n = [
                        at(gx, gz, gy),
                        at(gx, gz + 1, gy),
                        at(gx + 1, gz, gy),
                        at(gx + 1, gz + 1, gy),
                    ];
                    let step = [
                        (at(gx, gz, gy + 1) - n[0]) * 0.125,
                        (at(gx, gz + 1, gy + 1) - n[1]) * 0.125,
                        (at(gx + 1, gz, gy + 1) - n[2]) * 0.125,
                        (at(gx + 1, gz + 1, gy + 1) - n[3]) * 0.125,
                    ];
                    for sy in 0..8 {
                        let y = gy * 8 + sy;
                        let (mut a, mut b) = (n[0], n[1]);
                        let (da, db) = ((n[2] - n[0]) * 0.25, (n[3] - n[1]) * 0.25);
                        for sx in 0..4 {
                            let x = gx * 4 + sx;
                            let mut value = a;
                            let dz = (b - a) * 0.25;
                            for sz in 0..4 {
                                let z = gz * 4 + sz;
                                let mut id = if y < 32 {
                                    block::LAVA_STILL
                                } else {
                                    block::AIR
                                };
                                if value > 0. {
                                    id = block::NETHERRACK;
                                }
                                blocks[x << 11 | z << 7 | y] = id;
                                value += dz;
                            }
                            a += da;
                            b += db;
                        }
                        for (v, s) in n.iter_mut().zip(step) {
                            *v += s;
                        }
                    }
                }
            }
        }
    }

    /// ChunkProviderHell.func_4058_b: bedrock at both ends, then soul sand, gravel and lava
    /// on the surfaces near 64. Z outer, X inner, top to bottom.
    fn surface(&self, cx: i32, cz: i32, blocks: &mut [u8], random: &mut JavaRandom) {
        let s = 1. / 32.;
        let (x0, z0) = (f64::from(cx * 16), f64::from(cz * 16));
        let sand = self
            .sand_gravel
            .generate([x0, z0, 0.], [16, 16, 1], [s, s, 1.]);
        let gravel = self
            .sand_gravel
            .generate([x0, 109.0134, z0], [16, 1, 16], [s, 1., s]);
        let stone = self
            .depth
            .generate([x0, z0, 0.], [16, 16, 1], [s * 2., s * 2., s * 2.]);
        for z in 0..16 {
            for x in 0..16 {
                let i = x * 16 + z;
                let sandy = sand[i] + random.double() * 0.2 > 0.;
                let gravelly = gravel[i] + random.double() * 0.2 > 0.;
                let depth = (stone[i] / 3. + 3. + random.double() * 0.25) as i32;
                let mut remaining = -1;
                let (mut top, mut filler) = (block::NETHERRACK, block::NETHERRACK);
                for y in (0..128).rev() {
                    let index = i * 128 + y as usize;
                    if y >= 127 - random.int(5) as i32 || y <= random.int(5) as i32 {
                        blocks[index] = block::BEDROCK;
                        continue;
                    }
                    match blocks[index] {
                        block::AIR => remaining = -1,
                        block::NETHERRACK if remaining == -1 => {
                            if depth <= 0 {
                                (top, filler) = (block::AIR, block::NETHERRACK);
                            } else if (60..=65).contains(&y) {
                                (top, filler) = (block::NETHERRACK, block::NETHERRACK);
                                if gravelly {
                                    top = block::GRAVEL;
                                }
                                if sandy {
                                    (top, filler) = (block::SOULSAND, block::SOULSAND);
                                }
                            }
                            if y < 64 && top == block::AIR {
                                top = block::LAVA_STILL;
                            }
                            remaining = depth;
                            blocks[index] = if y >= 63 { top } else { filler };
                        }
                        block::NETHERRACK if remaining > 0 => {
                            remaining -= 1;
                            blocks[index] = filler;
                        }
                        _ => {}
                    }
                }
            }
        }
    }

    /// The world has taken the generated chunk (cx, cz): hellRNG stands where making it
    /// left off, whichever thread made it. The surface pass draws the same numbers over
    /// any blocks.
    pub(crate) fn provided(&self, cx: i32, cz: i32) {
        self.set_random(self.random_after(cx, cz));
    }

    /// hellRNG as making the chunk (cx, cz) leaves it.
    pub(crate) fn random_after(&self, cx: i32, cz: i32) -> JavaRandom {
        let mut random = JavaRandom::new(
            i64::from(cx)
                .wrapping_mul(341_873_128_712)
                .wrapping_add(i64::from(cz).wrapping_mul(132_897_987_541)),
        );
        self.surface(cx, cz, &mut vec![0u8; 32768], &mut random);
        random
    }

    pub(crate) fn random(&self) -> JavaRandom {
        self.random.lock().expect("hell random").clone()
    }

    pub(crate) fn set_random(&self, random: JavaRandom) {
        *self.random.lock().expect("hell random") = random;
    }

    /// ChunkProviderHell.populate, with hellRNG as it stands.
    pub(crate) fn populate(&self, level: &mut impl Level, (cx, cz): ChunkKey) {
        // A worker decorating ahead of the world has a hellRNG of its own to go on from.
        let random = match level.hell_random() {
            Some(own) => std::mem::replace(own, JavaRandom::new(0)),
            None => self.random(),
        };
        // World.rand stands in for itself as in the Overworld's decoration.
        let mixed = i64::from(cx)
            .wrapping_mul(341_873_128_712)
            .wrapping_add(i64::from(cz).wrapping_mul(132_897_987_541));
        let mut w = Blocks::new(
            level,
            random,
            JavaRandom::new(mixed ^ self.seed ^ 0x5DEE_CE66),
        );
        w.fall_instantly = true;
        let base = (cx * 16, cz * 16);
        for _ in 0..8 {
            let p = w.at(base, 8, |w| w.int(120) + 4);
            w.hell_lava(p);
        }
        let n = w.int(10) as u32 + 1;
        for _ in 0..w.int(n) + 1 {
            let p = w.at(base, 8, |w| w.int(120) + 4);
            w.hell_fire(p);
        }
        let n = w.int(10) as u32 + 1;
        for _ in 0..w.int(n) {
            let p = w.at(base, 8, |w| w.int(120) + 4);
            w.glowstone(p);
        }
        for _ in 0..10 {
            let p = w.at(base, 8, |w| w.int(128));
            w.glowstone(p);
        }
        for id in [block::BROWN_MUSHROOM, block::RED_MUSHROOM] {
            if w.int(1) == 0 {
                let p = w.at(base, 8, |w| w.int(128));
                w.flowers(p, id);
            }
        }
        let random = std::mem::replace(&mut w.random, JavaRandom::new(0));
        match level.hell_random() {
            Some(own) => *own = random,
            None => self.set_random(random),
        }
    }
}

impl<L: Level> Blocks<'_, L> {
    /// WorldGenHellLava: flowing lava in a netherrack wall open on one side, run at once.
    fn hell_lava(&mut self, p: IVec3) {
        if self.id(p + IVec3::Y) != block::NETHERRACK
            || !matches!(self.id(p), block::AIR | block::NETHERRACK)
        {
            return;
        }
        let around = [
            p - IVec3::X,
            p + IVec3::X,
            p - IVec3::Z,
            p + IVec3::Z,
            p - IVec3::Y,
        ];
        let rack = around
            .iter()
            .filter(|&&q| self.id(q) == block::NETHERRACK)
            .count();
        let open = around.iter().filter(|&&q| self.air(q)).count();
        if rack == 4 && open == 1 {
            self.set_notify(p, block::LAVA_MOVING);
            self.immediate = true;
            self.tick(p, block::LAVA_MOVING, false);
            self.immediate = false;
        }
    }

    /// WorldGenFire: 64 tries at fire on netherrack.
    fn hell_fire(&mut self, p: IVec3) {
        for _ in 0..64 {
            let q = self.scatter(p, 8, 4);
            if self.air(q) && self.id(q - IVec3::Y) == block::NETHERRACK {
                self.set_notify(q, block::FIRE);
            }
        }
    }

    /// WorldGenGlowStone1 and 2, which are the same: a cluster hanging from netherrack, grown
    /// where a block of air touches just one glowstone.
    fn glowstone(&mut self, p: IVec3) {
        if !self.air(p) || self.id(p + IVec3::Y) != block::NETHERRACK {
            return;
        }
        self.set_notify(p, block::GLOWSTONE);
        for _ in 0..1500 {
            let x = self.spread(p.x, 8);
            let y = p.y - self.int(12);
            let z = self.spread(p.z, 8);
            let q = IVec3::new(x, y, z);
            if self.id(q) != block::AIR {
                continue;
            }
            let touching = [
                q - IVec3::X,
                q + IVec3::X,
                q - IVec3::Y,
                q + IVec3::Y,
                q - IVec3::Z,
                q + IVec3::Z,
            ]
            .iter()
            .filter(|&&r| self.id(r) == block::GLOWSTONE)
            .count();
            if touching == 1 {
                self.set_notify(q, block::GLOWSTONE);
            }
        }
    }
}

#[cfg(test)]
mod tests;
