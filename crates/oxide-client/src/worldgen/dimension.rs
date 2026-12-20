//! Dimensions of a mod's own: what the land is made of and what grows on it, as a mod
//! describes them (`oxide.dimensions.add`). The game makes the chunks, on its workers, and
//! decorates them on its own thread, as it does the Overworld's and the Nether's; no script
//! runs while it does.
//!
//! The one kind of land so far is islands in an empty sky, which is Beta's own unused sky
//! dimension (ChunkProviderSky) and what the Aether mod built on.
use crate::{
    biome::JavaRandom,
    block,
    block_update::{Blocks, ChunkKey, Level, SIDES, in_height},
    chunk::Chunk,
    generation::{Octaves, cos, floor, sin},
};
use glam::IVec3;
use std::sync::Arc;

/// A dimension a mod adds.
#[derive(Clone, Debug, PartialEq)]
pub struct Dimension {
    /// What the loading screen calls it: "Entering the Aether".
    pub name: String,
    pub land: Land,
    /// What is put on the land, in this order, chunk by chunk.
    pub features: Vec<Feature>,
    /// The sky's colour and the fog's at noon, as `[r, g, b]` from 0 to 1; Beta's own for
    /// the Overworld if left out.
    pub sky: Option<[f32; 3]>,
    pub fog: Option<[f32; 3]>,
    /// The hour it always is, in ticks of the day (6000 noon); the world's own time if left out.
    pub time: Option<i64>,
    /// How high the clouds are; `None` for a sky without them.
    pub clouds: Option<f32>,
    /// It rains and storms as the Overworld does.
    pub weather: bool,
    /// Where a player who falls out of the bottom comes out: the dimension, and how high.
    pub below: Option<(i8, f64)>,
}

impl Default for Dimension {
    fn default() -> Self {
        Self {
            name: String::new(),
            land: Land::default(),
            features: Vec::new(),
            sky: None,
            fog: None,
            time: None,
            clouds: Some(108.),
            weather: true,
            below: None,
        }
    }
}

/// What the land of a dimension is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Land {
    /// What the islands are made of, what covers them and what lies just under that.
    pub stone: u8,
    pub top: u8,
    pub filler: u8,
}

impl Default for Land {
    fn default() -> Self {
        Self {
            stone: block::STONE,
            top: block::GRASS,
            filler: block::DIRT,
        }
    }
}

/// A block and its metadata.
pub type Placed = (u8, u8);

/// Something put on the land as a chunk is decorated. `chance` is one chunk in so many, and
/// `count` so many tries in each chunk.
#[derive(Clone, Debug, PartialEq)]
pub enum Feature {
    /// WorldGenLakes: a pool of a liquid.
    Lake { liquid: u8, chance: u32 },
    /// WorldGenMinable: a vein of a block in the land's stone, up to `below` high.
    Vein {
        block: Placed,
        size: i32,
        count: u32,
        below: u32,
    },
    /// WorldGenFlowers: a patch of a plant, where it can stand.
    Plants { block: u8, count: u32, chance: u32 },
    /// A drifting heap of blocks in the open air: a cloud. `flat` ones are wide and thin.
    Cloud {
        block: Placed,
        size: u32,
        flat: bool,
        chance: u32,
        /// The least height and how far above it one may start.
        from: u32,
        span: u32,
    },
    /// A shelf of a block under the edge of an island's top, below `below`.
    Shelf { block: u8, chance: u32, below: u32 },
    /// Trees on the land's top: so many a chunk and one more in ten chunks, each one of
    /// `kinds` by its weight.
    Trees { count: u32, kinds: Vec<(Tree, u32)> },
    /// WorldGenLiquids: a spring of a liquid in a wall of the land's stone.
    Spring { liquid: u8, count: u32 },
}

/// A tree, by how it grows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tree {
    pub log: Placed,
    pub leaves: Placed,
    /// WorldGenTrees' small round tree, or a tall trunk under a ball of leaves.
    pub tall: bool,
}

/// The chunks of a mod's dimension, for one world seed.
pub(crate) struct Islands {
    seed: i64,
    spec: Dimension,
    low: Octaves,
    high: Octaves,
    selector: Octaves,
    depth: Octaves,
    trees: Octaves,
}

impl Islands {
    pub(crate) fn new(seed: i64, spec: &Dimension) -> Self {
        let mut random = JavaRandom::new(seed);
        let mut octaves = |n| Octaves::new(&mut random, n);
        let (low, high, selector) = (octaves(16), octaves(16), octaves(8));
        // The fourth set's noise is made and never read.
        octaves(4);
        let depth = octaves(4);
        // Nor is the sixth's or the seventh's: what they shaped is multiplied away.
        octaves(10);
        octaves(16);
        let trees = octaves(8);
        Self {
            seed,
            spec: spec.clone(),
            low,
            high,
            selector,
            depth,
            trees,
        }
    }

    /// ChunkProviderSky.provideChunk: the islands, their covering, and the light of the sky.
    pub(crate) fn chunk(&self, cx: i32, cz: i32) -> Arc<Chunk> {
        let mut random = JavaRandom::new(
            i64::from(cx)
                .wrapping_mul(341_873_128_712)
                .wrapping_add(i64::from(cz).wrapping_mul(132_897_987_541)),
        );
        let mut blocks = vec![0u8; 32768];
        self.terrain(cx, cz, &mut blocks);
        self.surface(cx, cz, &mut blocks, &mut random);
        let mut chunk = Chunk::new();
        let c = Arc::make_mut(&mut chunk);
        c.block.copy_from_slice(&blocks);
        c.sky_light.inner.fill(0);
        // Chunk.generateSkylightMap, as the Overworld's chunks have it.
        for x in 0..16 {
            for z in 0..16 {
                let column = x << 11 | z << 7;
                let (mut light, mut y) = (15i32, 127usize);
                loop {
                    light -= i32::from(crate::lighting::properties(blocks[column + y]).opacity);
                    if light > 0 {
                        c.set_sky_light(IVec3::new(x as i32, y as i32, z as i32), light as u8);
                    }
                    y -= 1;
                    if y == 0 || light <= 0 {
                        break;
                    }
                }
            }
        }
        chunk
    }

    /// ChunkProviderSky.func_28073_a: a 3x33x3 density grid that falls away to nothing at
    /// the top and the bottom of the world, so that what is solid floats.
    fn density(&self, cx: i32, cz: i32) -> Vec<f64> {
        let (x, z) = (f64::from(cx * 2), f64::from(cz * 2));
        let size = [3, 33, 3];
        let horizontal = 684.412 * 2.;
        let vertical = 684.412;
        let selector = self.selector.generate(
            [x, 0., z],
            size,
            [horizontal / 80., vertical / 160., horizontal / 80.],
        );
        let low = self
            .low
            .generate([x, 0., z], size, [horizontal, vertical, horizontal]);
        let high = self
            .high
            .generate([x, 0., z], size, [horizontal, vertical, horizontal]);
        let mut out = vec![0.; 3 * 33 * 3];
        for (index, value) in out.iter_mut().enumerate() {
            let j = index % 33;
            let (a, b) = (low[index] / 512., high[index] / 512.);
            let mix = (selector[index] / 10. + 1.) / 2.;
            let mut density = if mix < 0. {
                a
            } else if mix > 1. {
                b
            } else {
                a + (b - a) * mix
            } - 8.;
            if j > 33 - 32 {
                let top = f64::from((j - (33 - 32)) as f32 / (32. - 1.));
                density = density * (1. - top) + -30. * top;
            }
            if j < 8 {
                let bottom = f64::from((8 - j) as f32 / (8. - 1.));
                density = density * (1. - bottom) + -30. * bottom;
            }
            *value = density;
        }
        out
    }

    /// ChunkProviderSky.func_28071_a: the density, eight blocks a cell across and four up.
    fn terrain(&self, cx: i32, cz: i32, blocks: &mut [u8]) {
        let noise = self.density(cx, cz);
        let at = |x: usize, z: usize, y: usize| noise[(x * 3 + z) * 33 + y];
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
                                let z = gz * 8 + sz;
                                blocks[x << 11 | z << 7 | y] =
                                    if value > 0. { self.spec.land.stone } else { 0 };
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

    /// ChunkProviderSky.func_28072_a: the top of each island and what lies under it.
    fn surface(&self, cx: i32, cz: i32, blocks: &mut [u8], random: &mut JavaRandom) {
        let s = 1. / 32.;
        let (x0, z0) = (f64::from(cx * 16), f64::from(cz * 16));
        let depths = self
            .depth
            .generate([x0, z0, 0.], [16, 16, 1], [s * 2., s * 2., s * 2.]);
        let Land { stone, top, filler } = self.spec.land;
        for z in 0..16 {
            for x in 0..16 {
                let i = x * 16 + z;
                let depth = (depths[i] / 3. + 3. + random.double() * 0.25) as i32;
                let mut remaining = -1;
                let (mut top, mut filler) = (top, filler);
                for y in (0..128).rev() {
                    let index = i * 128 + y;
                    let id = blocks[index];
                    if id == 0 {
                        remaining = -1;
                    } else if id == stone {
                        if remaining == -1 {
                            if depth <= 0 {
                                (top, filler) = (0, stone);
                            }
                            remaining = depth;
                            blocks[index] = top;
                        } else if remaining > 0 {
                            remaining -= 1;
                            blocks[index] = filler;
                        }
                    }
                }
            }
        }
    }

    /// The mob spawner noise at a chunk's corner, which counts its trees.
    fn tree_noise(&self, x: i32, z: i32) -> f64 {
        self.trees.at(f64::from(x) * 0.5, f64::from(z) * 0.5)
    }

    /// ChunkProviderSky.populate, with the features the mod listed in place of Beta's.
    pub(crate) fn populate(&self, level: &mut impl Level, (cx, cz): ChunkKey) {
        let seed = self.seed;
        let mut random = JavaRandom::new(seed);
        let salt_x = random.long() / 2 * 2 + 1;
        let salt_z = random.long() / 2 * 2 + 1;
        let mixed = i64::from(cx)
            .wrapping_mul(salt_x)
            .wrapping_add(i64::from(cz).wrapping_mul(salt_z));
        let mut w = Blocks::new(
            level,
            JavaRandom::new(mixed ^ seed),
            JavaRandom::new(mixed ^ seed ^ 0x5DEE_CE66),
        );
        w.fall_instantly = true;
        let base = (cx * 16, cz * 16);
        let land = self.spec.land;
        for feature in &self.spec.features {
            match feature {
                &Feature::Lake { liquid, chance } => {
                    if w.int(chance.max(1)) == 0 {
                        let p = w.at(base, 8, |w| w.int(128));
                        w.lake(p, liquid);
                    }
                }
                &Feature::Vein {
                    block,
                    size,
                    count,
                    below,
                } => {
                    for _ in 0..count {
                        let p = w.at(base, 0, |w| w.int(below.clamp(1, 128)));
                        w.vein_in(p, block, size, land.stone);
                    }
                }
                &Feature::Plants {
                    block,
                    count,
                    chance,
                } => {
                    for _ in 0..count {
                        if chance <= 1 || w.int(chance) == 0 {
                            let p = w.at(base, 8, |w| w.int(128));
                            w.flowers(p, block);
                        }
                    }
                }
                &Feature::Cloud {
                    block,
                    size,
                    flat,
                    chance,
                    from,
                    span,
                } => {
                    if w.int(chance.max(1)) == 0 {
                        let p = w.at(base, 0, |w| w.int(span.max(1)) + from as i32);
                        w.cloud(p, block, size, flat);
                    }
                }
                &Feature::Shelf {
                    block,
                    chance,
                    below,
                } => {
                    if w.int(chance.max(1)) == 0 {
                        for x in base.0..base.0 + 16 {
                            for z in base.1..base.1 + 16 {
                                let found = (0..below.min(125) as i32).find(|&y| {
                                    w.id(IVec3::new(x, y, z)) == block::AIR
                                        && w.id(IVec3::new(x, y + 1, z)) == land.top
                                        && w.id(IVec3::new(x, y + 2, z)) == block::AIR
                                });
                                if let Some(y) = found {
                                    w.shelf(IVec3::new(x, y, z), block);
                                }
                            }
                        }
                    }
                }
                Feature::Trees { count, kinds } => {
                    let noise = self.tree_noise(base.0, base.1);
                    let more = ((noise / 8. + w.random.double() * 4. + 4.) / 3.) as i32;
                    let mut trees = *count as i32 + more;
                    if w.int(10) == 0 {
                        trees += 1;
                    }
                    let weight: u32 = kinds.iter().map(|(_, weight)| *weight).sum();
                    for _ in 0..trees.max(0) {
                        let x = base.0 + w.int(16) + 8;
                        let z = base.1 + w.int(16) + 8;
                        if weight == 0 {
                            continue;
                        }
                        let mut roll = w.int(weight) as u32;
                        let Some(tree) = kinds.iter().find_map(|(tree, weight)| {
                            if roll < *weight {
                                Some(*tree)
                            } else {
                                roll -= weight;
                                None
                            }
                        }) else {
                            continue;
                        };
                        let y = w.height(x, z);
                        w.grow(tree, IVec3::new(x, y, z), land);
                    }
                }
                &Feature::Spring { liquid, count } => {
                    for _ in 0..count {
                        let p = w.at(base, 8, |w| {
                            let n = w.int(120) as u32 + 8;
                            w.int(n)
                        });
                        w.spring_in(p, liquid, land.stone);
                    }
                }
            }
        }
    }
}

impl<L: Level> Blocks<'_, L> {
    /// WorldGenMinable for any stone: a line of spheres of `ore` where `stone` was.
    fn vein_in(&mut self, p: IVec3, ore: Placed, size: i32, stone: u8) {
        let angle = self.random.float() * std::f32::consts::PI;
        let n = size as f32;
        let (s, c) = (sin(angle) * n / 8., cos(angle) * n / 8.);
        let (x, z) = ((p.x + 8) as f32, (p.z + 8) as f32);
        let a = [
            f64::from(x + s),
            f64::from(p.y + self.int(3) + 2),
            f64::from(z + c),
        ];
        let b = [
            f64::from(x - s),
            f64::from(p.y + self.int(3) + 2),
            f64::from(z - c),
        ];
        for i in 0..=size {
            let t = |k: usize| a[k] + (b[k] - a[k]) * f64::from(i) / f64::from(size);
            let centre = [t(0), t(1), t(2)];
            let spread = self.random.double() * f64::from(size) / 16.;
            let bulge = f64::from(sin(i as f32 * std::f32::consts::PI / size as f32) + 1.);
            let radius = bulge * spread + 1.;
            let lo = |k: usize| floor(centre[k] - radius / 2.);
            let hi = |k: usize| floor(centre[k] + radius / 2.);
            for x in lo(0)..=hi(0) {
                let nx = (f64::from(x) + 0.5 - centre[0]) / (radius / 2.);
                if nx * nx >= 1. {
                    continue;
                }
                for y in lo(1)..=hi(1) {
                    let ny = (f64::from(y) + 0.5 - centre[1]) / (radius / 2.);
                    if nx * nx + ny * ny >= 1. {
                        continue;
                    }
                    for z in lo(2)..=hi(2) {
                        let nz = (f64::from(z) + 0.5 - centre[2]) / (radius / 2.);
                        let q = IVec3::new(x, y, z);
                        if nx * nx + ny * ny + nz * nz < 1.
                            && in_height(q)
                            && self.id(q) == stone
                            && self.meta(q) <= 1
                        {
                            self.set_with_meta(q, ore.0, ore.1);
                        }
                    }
                }
            }
        }
    }

    /// The Aether's clouds: boxes of a block heaped along a wandering line through the air.
    fn cloud(&mut self, p: IVec3, block: Placed, size: u32, flat: bool) {
        let wide = if flat { 3 } else { 1 };
        let (mut x, mut y, mut z) = (p.x, p.y, p.z);
        let lean_x = self.int(3) - 1;
        let lean_z = self.int(3) - 1;
        for _ in 0..size {
            x += self.int(3) - 1 + lean_x;
            if (self.random.boolean() && !flat) || (flat && self.int(10) == 0) {
                y += self.int(3) - 1;
            }
            z += self.int(3) - 1 + lean_z;
            // The original draws each bound again every time its loop asks; once is as
            // good a cloud.
            let (dx, dz) = (self.int(4) + 3 * wide, self.int(4) + 3 * wide);
            for x1 in x..x + dx {
                for y1 in y..y + 2 {
                    for z1 in z..z + dz {
                        let q = IVec3::new(x1, y1, z1);
                        let far = (x1 - x).abs() + (y1 - y).abs() + (z1 - z).abs();
                        if in_height(q) && self.air(q) && far < 4 * wide + self.int(2) {
                            self.set_with_meta(q, block.0, block.1);
                        }
                    }
                }
            }
        }
    }

    /// AetherGenQuicksoil: a round shelf of a block in the air at one height.
    fn shelf(&mut self, p: IVec3, block: u8) {
        for x in p.x - 3..p.x + 4 {
            for z in p.z - 3..p.z + 4 {
                let q = IVec3::new(x, p.y, z);
                if self.air(q) && (x - p.x) * (x - p.x) + (z - p.z) * (z - p.z) < 12 {
                    self.set(q, block);
                }
            }
        }
    }

    /// WorldGenLiquids for any stone: a source in a wall with one open side, which flows
    /// at once.
    fn spring_in(&mut self, p: IVec3, liquid: u8, stone: u8) {
        if !in_height(p + IVec3::Y) || !in_height(p - IVec3::Y) {
            return;
        }
        let here = self.id(p);
        if self.id(p + IVec3::Y) != stone
            || self.id(p - IVec3::Y) != stone
            || (here != block::AIR && here != stone)
        {
            return;
        }
        let walls = SIDES.iter().filter(|&&s| self.id(p + s) == stone).count();
        let open = SIDES.iter().filter(|&&s| self.air(p + s)).count();
        if walls == 3 && open == 1 {
            self.set_notify(p, liquid);
            self.immediate = true;
            self.tick(p, liquid, false);
            self.immediate = false;
        }
    }

    /// A tree of a mod's own on the land's top or what lies under it, as a sapling of the
    /// mod's grows one too. Whether it grew.
    pub(crate) fn grow(&mut self, tree: Tree, p: IVec3, land: Land) -> bool {
        let below = self.id(p - IVec3::Y);
        if below != land.top && below != land.filler {
            return false;
        }
        if tree.tall {
            return self.tall_tree(tree, p);
        }
        // WorldGenTrees.
        let height = self.int(3) + 4;
        if p.y < 1 || p.y + height + 1 > 128 {
            return false;
        }
        for y in p.y..=p.y + 1 + height {
            let reach = if y == p.y {
                0
            } else if y >= p.y + 1 + height - 2 {
                2
            } else {
                1
            };
            for x in p.x - reach..=p.x + reach {
                for z in p.z - reach..=p.z + reach {
                    let q = IVec3::new(x, y, z);
                    let id = self.id(q);
                    if !in_height(q) || (id != block::AIR && id != tree.leaves.0) {
                        return false;
                    }
                }
            }
        }
        self.set(p - IVec3::Y, land.filler);
        for y in p.y - 3 + height..=p.y + height {
            let dy = y - (p.y + height);
            let reach = 1 - dy / 2;
            for x in p.x - reach..=p.x + reach {
                for z in p.z - reach..=p.z + reach {
                    let corner = (x - p.x).abs() == reach && (z - p.z).abs() == reach;
                    let q = IVec3::new(x, y, z);
                    if (!corner || self.int(2) != 0 && dy != 0)
                        && !crate::block_update::opaque(self.id(q))
                    {
                        self.set_with_meta(q, tree.leaves.0, tree.leaves.1);
                    }
                }
            }
        }
        for dy in 0..height {
            let q = p + IVec3::Y * dy;
            let id = self.id(q);
            if id == block::AIR || id == tree.leaves.0 {
                self.set_with_meta(q, tree.log.0, tree.log.1);
            }
        }
        true
    }

    /// AetherGenGoldenOak: a ball of leaves on a tall trunk with a few short branches.
    fn tall_tree(&mut self, tree: Tree, p: IVec3) -> bool {
        let height = self.int(5) + 6;
        if p.y + 12 >= 128 {
            return false;
        }
        for x in p.x - 3..p.x + 4 {
            for y in p.y + 5..p.y + 12 {
                for z in p.z - 3..p.z + 4 {
                    let (dx, dy, dz) = (x - p.x, y - p.y - 8, z - p.z);
                    let q = IVec3::new(x, y, z);
                    if dx * dx + dy * dy + dz * dz < 12 + self.int(5) && self.air(q) {
                        self.set_with_meta(q, tree.leaves.0, tree.leaves.1);
                    }
                }
            }
        }
        for dy in 0..height {
            if dy > 4 && self.int(3) > 0 {
                let step = IVec3::new(self.int(3) - 1, dy / 4 - 1, self.int(3) - 1);
                let mut q = p + IVec3::Y * dy;
                for _ in 0..self.int(2) + 1 {
                    q += step;
                    if in_height(q) && self.id(q) == tree.leaves.0 {
                        self.set_with_meta(q, tree.log.0, tree.log.1);
                    }
                }
            }
            self.set_with_meta(p + IVec3::Y * dy, tree.log.0, tree.log.1);
        }
        true
    }
}

#[cfg(test)]
mod tests;
