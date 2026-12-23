//! Beta Overworld terrain: density noise, biome surfaces, bedrock and caves for one chunk.
//! Decoration (trees, ores, lakes, ...) is applied later by `decoration`.
use crate::{
    biome::{Climate, JavaRandom},
    block,
    chunk::Chunk,
    rules::{TerrainKind, WorldGen},
};
use std::sync::Arc;

/// MathHelper.sin/cos: a 65536-entry table indexed by `(int)(value * 10430.378F [+ 16384F])`.
pub(crate) fn sin(value: f32) -> f32 {
    table((value * 10430.378) as i32)
}
pub(crate) fn cos(value: f32) -> f32 {
    table((value * 10430.378 + 16384.) as i32)
}
fn table(index: i32) -> f32 {
    (f64::from(index & 65535) * std::f64::consts::TAU / 65536.).sin() as f32
}
/// Java `(int)` of a double, then the floor correction NoiseGeneratorPerlin applies.
pub(crate) fn floor(value: f64) -> i32 {
    let i = value as i32;
    if value < f64::from(i) { i - 1 } else { i }
}
fn lerp(t: f64, a: f64, b: f64) -> f64 {
    a + t * (b - a)
}
fn fade(t: f64) -> f64 {
    t * t * t * (t * (t * 6. - 15.) + 10.)
}

/// NoiseGeneratorPerlin: improved Perlin noise with a seeded offset and permutation.
pub(crate) struct Perlin {
    offset: [f64; 3],
    p: [usize; 512],
}
impl Perlin {
    pub(crate) fn new(random: &mut JavaRandom) -> Self {
        let offset = [
            random.double() * 256.,
            random.double() * 256.,
            random.double() * 256.,
        ];
        let mut p = [0; 512];
        for (i, v) in p.iter_mut().take(256).enumerate() {
            *v = i;
        }
        for i in 0..256 {
            let j = random.int((256 - i) as u32) + i;
            p.swap(i, j);
            p[i + 256] = p[i];
        }
        Self { offset, p }
    }
    fn grad(hash: usize, x: f64, y: f64, z: f64) -> f64 {
        let h = hash & 15;
        let u = if h < 8 { x } else { y };
        let v = if h < 4 {
            y
        } else if h != 12 && h != 14 {
            z
        } else {
            x
        };
        (if h & 1 == 0 { u } else { -u }) + if h & 2 == 0 { v } else { -v }
    }
    /// The 2D variant used for one corner of the flat (sizeY 1) path only.
    fn grad2d(hash: usize, x: f64, z: f64) -> f64 {
        let h = hash & 15;
        let u = f64::from(1 - ((h as i32 & 8) >> 3)) * x;
        let v = if h < 4 {
            0.
        } else if h != 12 && h != 14 {
            z
        } else {
            x
        };
        (if h & 1 == 0 { u } else { -u }) + if h & 2 == 0 { v } else { -v }
    }
    /// NoiseGeneratorPerlin.generateNoise at one point.
    pub(crate) fn point(&self, x: f64, y: f64, z: f64) -> f64 {
        let p = &self.p;
        let (hx, x, u) = self.axis(x, 0);
        let (hy, y, v) = self.axis(y, 1);
        let (hz, z, w) = self.axis(z, 2);
        let (a, b) = (p[hx] + hy, p[hx + 1] + hy);
        let (aa, ab, ba, bb) = (p[a] + hz, p[a + 1] + hz, p[b] + hz, p[b + 1] + hz);
        lerp(
            w,
            lerp(
                v,
                lerp(
                    u,
                    Self::grad(p[aa], x, y, z),
                    Self::grad(p[ba], x - 1., y, z),
                ),
                lerp(
                    u,
                    Self::grad(p[ab], x, y - 1., z),
                    Self::grad(p[bb], x - 1., y - 1., z),
                ),
            ),
            lerp(
                v,
                lerp(
                    u,
                    Self::grad(p[aa + 1], x, y, z - 1.),
                    Self::grad(p[ba + 1], x - 1., y, z - 1.),
                ),
                lerp(
                    u,
                    Self::grad(p[ab + 1], x, y - 1., z - 1.),
                    Self::grad(p[bb + 1], x - 1., y - 1., z - 1.),
                ),
            ),
        )
    }
    fn axis(&self, value: f64, axis: usize) -> (usize, f64, f64) {
        let v = value + self.offset[axis];
        let i = floor(v);
        let v = v - f64::from(i);
        ((i & 255) as usize, v, fade(v))
    }
    /// NoiseGeneratorPerlin.populateNoiseArray: adds `noise / amplitude`, X outer, Z, then Y inner.
    #[allow(clippy::too_many_arguments)]
    fn add(
        &self,
        out: &mut [f64],
        origin: [f64; 3],
        size: [usize; 3],
        scale: [f64; 3],
        amplitude: f64,
    ) {
        let p = &self.p;
        let inverse = 1. / amplitude;
        let mut index = 0;
        if size[1] == 1 {
            for i in 0..size[0] {
                let (hx, x, u) = self.axis((origin[0] + i as f64) * scale[0], 0);
                for k in 0..size[2] {
                    let (hz, z, w) = self.axis((origin[2] + k as f64) * scale[2], 2);
                    let (a, b) = (p[hx], p[hx + 1]);
                    let (aa, ba) = (p[a] + hz, p[b] + hz);
                    let n0 = lerp(
                        u,
                        Self::grad2d(p[aa], x, z),
                        Self::grad(p[ba], x - 1., 0., z),
                    );
                    let n1 = lerp(
                        u,
                        Self::grad(p[aa + 1], x, 0., z - 1.),
                        Self::grad(p[ba + 1], x - 1., 0., z - 1.),
                    );
                    out[index] += lerp(w, n0, n1) * inverse;
                    index += 1;
                }
            }
            return;
        }
        let (mut last, mut n) = (usize::MAX, [0.; 4]);
        for i in 0..size[0] {
            let (hx, x, u) = self.axis((origin[0] + i as f64) * scale[0], 0);
            for k in 0..size[2] {
                let (hz, z, w) = self.axis((origin[2] + k as f64) * scale[2], 2);
                for j in 0..size[1] {
                    let (hy, y, v) = self.axis((origin[1] + j as f64) * scale[1], 1);
                    // Java reuses the corner lerps while the Y lattice cell is unchanged.
                    if j == 0 || hy != last {
                        last = hy;
                        let (a, b) = (p[hx] + hy, p[hx + 1] + hy);
                        let (aa, ab, ba, bb) = (p[a] + hz, p[a + 1] + hz, p[b] + hz, p[b + 1] + hz);
                        n = [
                            lerp(
                                u,
                                Self::grad(p[aa], x, y, z),
                                Self::grad(p[ba], x - 1., y, z),
                            ),
                            lerp(
                                u,
                                Self::grad(p[ab], x, y - 1., z),
                                Self::grad(p[bb], x - 1., y - 1., z),
                            ),
                            lerp(
                                u,
                                Self::grad(p[aa + 1], x, y, z - 1.),
                                Self::grad(p[ba + 1], x - 1., y, z - 1.),
                            ),
                            lerp(
                                u,
                                Self::grad(p[ab + 1], x, y - 1., z - 1.),
                                Self::grad(p[bb + 1], x - 1., y - 1., z - 1.),
                            ),
                        ];
                    }
                    out[index] += lerp(w, lerp(v, n[0], n[1]), lerp(v, n[2], n[3])) * inverse;
                    index += 1;
                }
            }
        }
    }
}

/// NoiseGeneratorOctaves: each octave doubles the wavelength and the weight.
pub(crate) struct Octaves(Vec<Perlin>);
impl Octaves {
    pub(crate) fn new(random: &mut JavaRandom, count: usize) -> Self {
        Self((0..count).map(|_| Perlin::new(random)).collect())
    }
    /// NoiseGeneratorOctaves.generateNoise(x, z): each octave samples (x, z, 0) as its (x, y, z).
    pub(crate) fn at(&self, x: f64, z: f64) -> f64 {
        let mut frequency = 1.;
        let mut sum = 0.;
        for octave in &self.0 {
            sum += octave.point(x * frequency, z * frequency, 0.) / frequency;
            frequency /= 2.;
        }
        sum
    }
    pub(crate) fn generate(&self, origin: [f64; 3], size: [usize; 3], scale: [f64; 3]) -> Vec<f64> {
        let mut out = vec![0.; size[0] * size[1] * size[2]];
        let mut frequency = 1.;
        for octave in &self.0 {
            octave.add(
                &mut out,
                origin,
                size,
                scale.map(|s| s * frequency),
                frequency,
            );
            frequency /= 2.;
        }
        out
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Biome {
    Rainforest,
    Swampland,
    SeasonalForest,
    Forest,
    Savanna,
    Shrubland,
    Taiga,
    Desert,
    Plains,
    Tundra,
}
impl Biome {
    /// BiomeGenBase.getBiomeFromLookup: the 64x64 table built from getBiome at i/63, j/63.
    pub fn at(temperature: f64, humidity: f64) -> Self {
        let t = (temperature * 63.) as i32 as f32 / 63.;
        let h = (humidity * 63.) as i32 as f32 / 63. * t;
        use Biome::*;
        if t < 0.1 {
            Tundra
        } else if h < 0.2 {
            if t < 0.5 {
                Tundra
            } else if t < 0.95 {
                Savanna
            } else {
                Desert
            }
        } else if h > 0.5 && t < 0.7 {
            Swampland
        } else if t < 0.5 {
            Taiga
        } else if t < 0.97 {
            if h < 0.35 { Shrubland } else { Forest }
        } else if h < 0.45 {
            Plains
        } else if h < 0.9 {
            SeasonalForest
        } else {
            Rainforest
        }
    }
    /// BiomeGenBase.biomeName.
    pub fn name(self) -> &'static str {
        use Biome::*;
        match self {
            Rainforest => "Rainforest",
            Swampland => "Swampland",
            SeasonalForest => "Seasonal Forest",
            Forest => "Forest",
            Savanna => "Savanna",
            Shrubland => "Shrubland",
            Taiga => "Taiga",
            Desert => "Desert",
            Plains => "Plains",
            Tundra => "Tundra",
        }
    }
    /// WorldChunkManager.getBiomeGenAt.
    /// A biome of layered terrain is given as the Beta biome nearest it.
    pub fn of(climate: &Climate, x: i32, z: i32) -> Self {
        climate.biome(x, z)
    }
    /// BiomeGenBase topBlock/fillerBlock: only the desert is sand.
    pub(crate) fn surface(self) -> (u8, u8) {
        if self == Biome::Desert {
            (block::SAND, block::SAND)
        } else {
            (block::GRASS, block::DIRT)
        }
    }
}

/// ChunkProviderGenerate for one world seed.
pub struct Generator {
    pub seed: i64,
    /// The world's rules of world generation. What is generated follows from the seed and
    /// these alone.
    pub rules: Arc<WorldGen>,
    /// Where the world's biomes come from: the climate's noise, or `land`'s layers.
    pub climate: Arc<Climate>,
    /// Beta 1.8's terrain, where the rules name it: its biome layers and noise, which then
    /// make the Overworld's land in place of the octaves below.
    pub land: Option<Arc<crate::layered::Land>>,
    low: Octaves,
    high: Octaves,
    selector: Octaves,
    sand_gravel: Octaves,
    stone_depth: Octaves,
    scale: Octaves,
    depth: Octaves,
    /// The mob spawner noise; populate uses it for tree counts.
    trees: Octaves,
    /// ChunkProviderHell, which the Nether uses instead.
    pub(crate) hell: Option<Box<crate::nether::Hell>>,
    /// A dimension of a mod's own, which is made in the Overworld's place.
    pub(crate) islands: Option<Box<crate::dimension::Islands>>,
    /// ChunkProviderEnd, in a world whose rules have the End.
    pub(crate) end: Option<Box<crate::end::TheEnd>>,
    /// The villages, strongholds, mineshafts and fortresses found so far, where the rules
    /// have any.
    pub(crate) structures: crate::worldgen::structures::Found,
}

/// MapGenBase.range.
pub(crate) const CAVE_RANGE: i32 = 8;

impl Generator {
    /// The Overworld's generator as Beta 1.7.3 has it: a world with no rules of its own.
    pub fn new(seed: i64) -> Self {
        Self::ruled(seed, WorldGen::shared())
    }

    /// The Overworld's generator for a world of these rules.
    pub fn ruled(seed: i64, rules: Arc<WorldGen>) -> Self {
        // WorldChunkManager's layers and ChunkProviderGenerate's noise, as Java makes them:
        // neither draws from the random numbers of the octaves below.
        let land = (rules.generator.is_layered())
            .then(|| Arc::new(crate::layered::Land::new(seed, &rules)));
        let climate = Arc::new(match &land {
            Some(land) => Climate::layered(seed, land.clone()),
            None => Climate::new(seed),
        });
        let mut random = JavaRandom::new(seed);
        let mut octaves = |n| Octaves::new(&mut random, n);
        Self {
            seed,
            rules,
            climate,
            land,
            low: octaves(16),
            high: octaves(16),
            selector: octaves(8),
            sand_gravel: octaves(4),
            stone_depth: octaves(4),
            scale: octaves(10),
            depth: octaves(16),
            trees: octaves(8),
            hell: None,
            islands: None,
            end: None,
            structures: Default::default(),
        }
    }

    /// The generator of a dimension by its number: Beta's own two, or one a mod added.
    /// `None` for a number no running mod knows.
    #[cfg(test)]
    pub fn of(seed: i64, dimension: i8) -> Option<Self> {
        Self::with(seed, dimension, WorldGen::shared())
    }

    /// `of` for a world of these rules, which every dimension's generator carries.
    pub fn with(seed: i64, dimension: i8, rules: Arc<WorldGen>) -> Option<Self> {
        Some(match dimension {
            0 => Self::ruled(seed, rules),
            -1 => Self {
                hell: Some(Box::new(crate::nether::Hell::new(seed))),
                ..Self::ruled(seed, rules)
            },
            // A mod's own dimension 1 comes before the End: it was there first.
            crate::end::DIMENSION
                if rules.end && crate::content::dimension(crate::end::DIMENSION).is_none() =>
            {
                Self {
                    end: Some(Box::new(crate::end::TheEnd::new(seed))),
                    ..Self::ruled(seed, rules)
                }
            }
            other => Self {
                islands: Some(Box::new(crate::dimension::Islands::new(
                    seed,
                    crate::content::dimension(other)?,
                ))),
                ..Self::ruled(seed, rules)
            },
        })
    }

    /// WorldProviderHell's generator, for the Nether of the world with `seed`.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn nether(seed: i64) -> Self {
        Self {
            hell: Some(Box::new(crate::nether::Hell::new(seed))),
            ..Self::new(seed)
        }
    }

    /// The world has taken the generated chunk (cx, cz); the Nether's decoration goes on from it.
    pub fn provided(&self, cx: i32, cz: i32) {
        if let Some(hell) = &self.hell {
            hell.provided(cx, cz);
        }
    }

    /// ChunkProviderGenerate.provideChunk: terrain, biome surfaces, caves, then the column skylight.
    pub fn chunk(&self, cx: i32, cz: i32) -> Arc<Chunk> {
        if let Some(hell) = &self.hell {
            return hell.chunk(cx, cz);
        }
        if let Some(islands) = &self.islands {
            return islands.chunk(cx, cz);
        }
        if let Some(end) = &self.end {
            return end.chunk(cx, cz);
        }
        // The Overworld's land, by the family of terrain the world's rules name.
        let blocks = match &self.land {
            None => self.climate_blocks(cx, cz),
            // Beta 1.8's: biomes, the noise field, its fill and surfaces, caves and ravines.
            Some(land) => land.blocks(&self.rules, cx, cz),
        };
        let mut chunk = Chunk::new();
        let c = Arc::make_mut(&mut chunk);
        c.block.copy_from_slice(&blocks);
        c.sky_light.inner.fill(0);
        // Chunk.generateSkylightMap: light falls through each column by opacity, down to y 1.
        for x in 0..16 {
            for z in 0..16 {
                let column = x << 11 | z << 7;
                let (mut light, mut y) = (15i32, 127usize);
                loop {
                    light -= i32::from(crate::lighting::properties(blocks[column + y]).opacity);
                    if light > 0 {
                        c.set_sky_light(
                            glam::IVec3::new(x as i32, y as i32, z as i32),
                            light as u8,
                        );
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

    /// The blocks of a chunk of Alpha and Beta's terrain, the one shaped by temperature and
    /// humidity: ChunkProviderGenerate.provideChunk's terrain, biome surfaces and caves, and
    /// Beta 1.8's ravines after them where the rules have them.
    fn climate_blocks(&self, cx: i32, cz: i32) -> Vec<u8> {
        let mut random = JavaRandom::new(
            i64::from(cx)
                .wrapping_mul(341_873_128_712)
                .wrapping_add(i64::from(cz).wrapping_mul(132_897_987_541)),
        );
        // WorldChunkManager.loadBlockGeneratorData, indexed x * 16 + z.
        let mut temperature = [0.; 256];
        let mut humidity = [0.; 256];
        for i in 0..256 {
            let (t, h) = self
                .climate
                .at(cx * 16 + (i / 16) as i32, cz * 16 + (i % 16) as i32);
            (temperature[i], humidity[i]) = (t, h);
        }
        let mut blocks = vec![0u8; 32768];
        self.terrain(cx, cz, &mut blocks, &temperature, &humidity);
        self.surface(cx, cz, &mut blocks, &temperature, &humidity, &mut random);
        self.caves(cx, cz, &mut blocks);
        if self.rules.ravines {
            // BiomeGenBase.topBlock at a block of this chunk, which is all a ravine asks of.
            let top = |x: i32, z: i32| {
                let i = ((x & 15) * 16 + (z & 15)) as usize;
                Biome::at(temperature[i], humidity[i]).surface().0
            };
            crate::ravine::ravines(
                self.seed,
                cx,
                cz,
                &mut blocks,
                self.rules.ravine_rarity,
                &top,
            );
        }
        blocks
    }

    /// Whether a column is snowy: where snow settles and water freezes in a storm, and what
    /// falls is snow. Beta 1.7.3's BiomeGenBase.enableSnow (taiga and tundra), or the
    /// temperature of layered terrain (World.func_40478_r).
    pub fn snows(&self, x: i32, z: i32) -> bool {
        match &self.land {
            Some(land) => land.snows(x, z),
            None => matches!(Biome::of(&self.climate, x, z), Biome::Taiga | Biome::Tundra),
        }
    }

    /// The mob spawner noise at a block position, as populate samples it.
    pub fn tree_noise(&self, x: i32, z: i32) -> f64 {
        self.trees.at(f64::from(x) * 0.5, f64::from(z) * 0.5)
    }

    /// How high the land stands at one point of the density grid, which is every fourth
    /// block: (`gx` * 4, `gz` * 4). It is the grid's own column of 17 densities, as
    /// `density` works them out for a chunk, and the height at which they turn from stone to
    /// air; caves, the surface's blocks and everything populate adds are left out. For
    /// drawing the land far off (`lod`), where a whole chunk would cost too much.
    pub fn grid_height(&self, gx: i32, gz: i32) -> f32 {
        if let Some(land) = &self.land {
            return land.grid_height(gx, gz);
        }
        let (t, h) = self.climate.at(gx * 4, gz * 4);
        let (x, z) = (f64::from(gx), f64::from(gz));
        let size = [1, 17, 1];
        let (horizontal, vertical) = (684.412, 684.412);
        let scale = self
            .scale
            .generate([x, 10., z], [1, 1, 1], [1.121, 1., 1.121])[0];
        let depth = self
            .depth
            .generate([x, 10., z], [1, 1, 1], [200., 1., 200.])[0];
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
        let mut dryness = 1. - h * t;
        dryness *= dryness;
        dryness *= dryness;
        dryness = 1. - dryness;
        let mut s = ((scale + 256.) / 512. * dryness).min(1.);
        let mut d = depth / 8000.;
        if d < 0. {
            d = -d * 0.3;
        }
        d = d * 3. - 2.;
        if d < 0. {
            d = (d / 2.).max(-1.) / 1.4 / 2.;
            s = 0.;
        } else {
            d = d.min(1.) / 8.;
        }
        s = s.max(0.) + 0.5;
        d = d * 17. / 16.;
        let centre = 17. / 2. + d * 4.;
        let value = |j: usize| {
            let mut falloff = (j as f64 - centre) * 12. / s;
            if falloff < 0. {
                falloff *= 4.;
            }
            let (a, b) = (low[j] / 512., high[j] / 512.);
            let mix = (selector[j] / 10. + 1.) / 2.;
            let mut value = a + (b - a) * mix.clamp(0., 1.) - falloff;
            if j > 13 {
                let top = f64::from((j - 13) as f32 / 3.);
                value = value * (1. - top) + -10. * top;
            }
            value
        };
        // The highest place the density turns positive, between two of the grid's levels,
        // which are 8 blocks apart.
        let mut above = value(16);
        if above > 0. {
            return 128.;
        }
        for j in (0..16).rev() {
            let here = value(j);
            if here > 0. {
                return ((j as f64 + here / (here - above)) * 8.) as f32;
            }
            above = here;
        }
        0.
    }

    /// Whether replaceBlocksForBiome lays sand at a shore here: its sand noise, without the
    /// little it adds at random.
    pub fn sandy(&self, x: i32, z: i32) -> bool {
        // Beta 1.8's surfaces have no shores of sand: its sand is the decorator's.
        if self.land.is_some() {
            return false;
        }
        let s = 1. / 32.;
        // Alpha's shores are turned round in each chunk (`surface`).
        let (x, z) = match self.rules.generator {
            TerrainKind::Alpha => ((x & !15) + (z & 15), (z & !15) + (x & 15)),
            _ => (x, z),
        };
        self.sand_gravel.at(f64::from(x) * s, f64::from(z) * s) > 0.
    }

    /// ChunkProviderGenerate.initializeNoiseField: a 5x17x5 density grid for the chunk.
    fn density(
        &self,
        cx: i32,
        cz: i32,
        temperature: &[f64; 256],
        humidity: &[f64; 256],
    ) -> Vec<f64> {
        let (x, z) = (f64::from(cx * 4), f64::from(cz * 4));
        let size = [5, 17, 5];
        let horizontal = 684.412;
        let vertical = 684.412;
        let scale = self
            .scale
            .generate([x, 10., z], [5, 1, 5], [1.121, 1., 1.121]);
        let depth = self
            .depth
            .generate([x, 10., z], [5, 1, 5], [200., 1., 200.]);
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
        let mut out = vec![0.; 5 * 17 * 5];
        let (mut index, mut column) = (0, 0);
        for i in 0..5 {
            let sample_x = i * 3 + 1;
            for k in 0..5 {
                let sample_z = k * 3 + 1;
                let t = temperature[sample_x * 16 + sample_z];
                let h = humidity[sample_x * 16 + sample_z] * t;
                let mut dryness = 1. - h;
                dryness *= dryness;
                dryness *= dryness;
                dryness = 1. - dryness;
                let mut s = ((scale[column] + 256.) / 512. * dryness).min(1.);
                let mut d = depth[column] / 8000.;
                if d < 0. {
                    d = -d * 0.3;
                }
                d = d * 3. - 2.;
                if d < 0. {
                    d = (d / 2.).max(-1.) / 1.4 / 2.;
                    s = 0.;
                } else {
                    d = d.min(1.) / 8.;
                }
                s = s.max(0.) + 0.5;
                d = d * 17. / 16.;
                let centre = 17. / 2. + d * 4.;
                column += 1;
                for j in 0..17 {
                    let mut falloff = (j as f64 - centre) * 12. / s;
                    if falloff < 0. {
                        falloff *= 4.;
                    }
                    let (a, b) = (low[index] / 512., high[index] / 512.);
                    let mix = (selector[index] / 10. + 1.) / 2.;
                    let mut value = if mix < 0. {
                        a
                    } else if mix > 1. {
                        b
                    } else {
                        a + (b - a) * mix
                    } - falloff;
                    if j > 13 {
                        let top = f64::from((j - 13) as f32 / 3.);
                        value = value * (1. - top) + -10. * top;
                    }
                    out[index] = value;
                    index += 1;
                }
            }
        }
        out
    }

    /// ChunkProviderGenerate.generateTerrain: trilinear density to stone; water below the sea
    /// level (its 64), ice on cold seas.
    fn terrain(
        &self,
        cx: i32,
        cz: i32,
        blocks: &mut [u8],
        temperature: &[f64; 256],
        humidity: &[f64; 256],
    ) {
        let noise = self.density(cx, cz, temperature, humidity);
        let at = |x: usize, z: usize, y: usize| noise[(x * 5 + z) * 17 + y];
        let sea = self.rules.sea_level as usize;
        let icy = self.rules.snow_and_ice;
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
                                let mut id = 0;
                                if y < sea {
                                    id = if icy && temperature[x * 16 + z] < 0.5 && y + 1 >= sea {
                                        block::ICE
                                    } else {
                                        block::WATER_STILL
                                    };
                                }
                                if value > 0. {
                                    id = block::STONE;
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

    /// ChunkProviderGenerate.replaceBlocksForBiome: Z outer, X inner, top to bottom.
    #[allow(clippy::too_many_arguments)]
    fn surface(
        &self,
        cx: i32,
        cz: i32,
        blocks: &mut [u8],
        temperature: &[f64; 256],
        humidity: &[f64; 256],
        random: &mut JavaRandom,
    ) {
        let s = 1. / 32.;
        let (x0, z0) = (f64::from(cx * 16), f64::from(cz * 16));
        let sand = self
            .sand_gravel
            .generate([x0, z0, 0.], [16, 16, 1], [s, s, 1.]);
        // Alpha's loops are X outer, Z inner, and it reads its noise the other way round: the
        // column at (x, z) of the chunk has what is at (z, x).
        let alpha = self.rules.generator == TerrainKind::Alpha;
        let gravel = self.sand_gravel.generate(
            if alpha { [z0, 109.0134, x0] } else { [x0, 109.0134, z0] },
            [16, 1, 16],
            [s, 1., s],
        );
        let stone = self
            .stone_depth
            .generate([x0, z0, 0.], [16, 16, 1], [s * 2., s * 2., s * 2.]);
        // Its 64, and what the rules leave out. What is left out still draws its random
        // numbers, so the rest of the chunk's surface is as it was.
        let rules = &*self.rules;
        let sea = rules.sea_level;
        for outer in 0..16 {
            for inner in 0..16 {
                let (x, z) = if alpha { (outer, inner) } else { (inner, outer) };
                let i = x * 16 + z;
                let n = if alpha { z * 16 + x } else { i };
                let biome = Biome::at(temperature[i], humidity[i]);
                let sandy = sand[n] + random.double() * 0.2 > 0.;
                let gravelly = gravel[n] + random.double() * 0.2 > 3.;
                let depth = (stone[n] / 3. + 3. + random.double() * 0.25) as i32;
                let mut remaining = -1;
                let (mut top, mut filler) = biome.surface();
                // Without sandstone the filler stays sand where Java's has become sandstone,
                // which draws no more: this is that it has.
                let mut spent = false;
                for y in (0..128).rev() {
                    let index = i * 128 + y as usize;
                    // Without bedrock the block is left the stone it is, and passed over as
                    // Java passes over its bedrock.
                    if y <= random.int(5) as i32 {
                        if rules.bedrock {
                            blocks[index] = block::BEDROCK;
                        }
                        continue;
                    }
                    match blocks[index] {
                        block::AIR => remaining = -1,
                        block::STONE if remaining == -1 => {
                            if depth <= 0 {
                                (top, filler) = (block::AIR, block::STONE);
                                spent = false;
                            } else if (sea - 4..=sea + 1).contains(&y) {
                                (top, filler) = biome.surface();
                                spent = false;
                                if gravelly && rules.beaches {
                                    (top, filler) = (block::AIR, block::GRAVEL);
                                }
                                if sandy && rules.beaches {
                                    (top, filler) = (block::SAND, block::SAND);
                                }
                            }
                            if y < sea && top == block::AIR {
                                top = block::WATER_STILL;
                            }
                            remaining = depth;
                            blocks[index] = if y >= sea - 1 { top } else { filler };
                        }
                        block::STONE if remaining > 0 => {
                            remaining -= 1;
                            blocks[index] = filler;
                            let sand = filler == block::SAND && (rules.sandstone || !alpha);
                            if remaining == 0 && sand && !spent {
                                let under = random.int(4) as i32;
                                if rules.sandstone {
                                    remaining = under;
                                    filler = block::SANDSTONE;
                                } else {
                                    spent = true;
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
    }

    /// MapGenBase.generate with MapGenCaves: every chunk within 8 may start tunnels that reach this one.
    /// None where the rules have no caves, or a frequency of none.
    fn caves(&self, cx: i32, cz: i32, blocks: &mut [u8]) {
        if self.rules.caves && self.rules.cave_frequency > 0 {
            carve_caves(self.seed, cx, cz, blocks, false, self.rules.cave_frequency);
        }
    }
}

/// MapGenBase.generate with MapGenCaves, or MapGenCavesHell when `hell`: every chunk within 8
/// may start tunnels that reach this one.
pub(crate) fn caves(seed: i64, cx: i32, cz: i32, blocks: &mut [u8], hell: bool) {
    carve_caves(seed, cx, cz, blocks, hell, if hell { 10 } else { 40 });
}

/// `caves` with `most` for recursiveGenerate's 40 (MapGenCavesHell's 10): the bound of the
/// first of the three draws that count a chunk's cave starts. At least 1, as nextInt asks.
fn carve_caves(seed: i64, cx: i32, cz: i32, blocks: &mut [u8], hell: bool, most: i32) {
    let mut random = JavaRandom::new(seed);
    let salt_x = random.long() / 2 * 2 + 1;
    let salt_z = random.long() / 2 * 2 + 1;
    let mut caves = Caves {
        cx,
        cz,
        blocks,
        random,
        hell,
        most,
    };
    for x in cx - CAVE_RANGE..=cx + CAVE_RANGE {
        for z in cz - CAVE_RANGE..=cz + CAVE_RANGE {
            let mixed = i64::from(x)
                .wrapping_mul(salt_x)
                .wrapping_add(i64::from(z).wrapping_mul(salt_z));
            caves.random = JavaRandom::new(mixed ^ seed);
            caves.start(x, z);
        }
    }
}

struct Caves<'a> {
    cx: i32,
    cz: i32,
    blocks: &'a mut [u8],
    random: JavaRandom,
    hell: bool,
    /// recursiveGenerate's 40, or the rules' own.
    most: i32,
}
const PI: f32 = std::f32::consts::PI;

impl Caves<'_> {
    fn int(&mut self, bound: i32) -> i32 {
        self.random.int(bound as u32) as i32
    }
    /// MapGenCaves.recursiveGenerate for the origin chunk `(ox, oz)`.
    fn start(&mut self, ox: i32, oz: i32) {
        // MapGenCavesHell: fewer, anywhere up the height, twice as wide and half as tall.
        let (most, rare) = (self.most, if self.hell { 5 } else { 15 });
        let a = self.int(most) + 1;
        let b = self.int(a) + 1;
        let mut count = self.int(b);
        if self.int(rare) != 0 {
            count = 0;
        }
        for _ in 0..count {
            let x = f64::from(ox * 16 + self.int(16));
            let y = if self.hell {
                f64::from(self.int(128))
            } else {
                let bound = self.int(120) + 8;
                f64::from(self.int(bound))
            };
            let z = f64::from(oz * 16 + self.int(16));
            let mut tunnels = 1;
            if self.int(4) == 0 {
                // generateLargeCaveNode: one round room.
                let radius = 1. + self.random.float() * 6.;
                self.tunnel([x, y, z], radius, 0., 0., -1, -1, 0.5);
                tunnels += self.int(4);
            }
            for _ in 0..tunnels {
                let yaw = self.random.float() * PI * 2.;
                let pitch = (self.random.float() - 0.5) * 2. / 8.;
                let radius = self.random.float() * 2. + self.random.float();
                if self.hell {
                    self.tunnel([x, y, z], radius * 2., yaw, pitch, 0, 0, 0.5);
                } else {
                    self.tunnel([x, y, z], radius, yaw, pitch, 0, 0, 1.);
                }
            }
        }
    }

    /// MapGenCaves.releaseEntitySkin: one winding tunnel, possibly forking into two.
    #[allow(clippy::too_many_arguments)]
    fn tunnel(
        &mut self,
        mut p: [f64; 3],
        radius: f32,
        mut yaw: f32,
        mut pitch: f32,
        mut step: i32,
        mut steps: i32,
        height_scale: f64,
    ) {
        let centre_x = f64::from(self.cx * 16 + 8);
        let centre_z = f64::from(self.cz * 16 + 8);
        let (mut yaw_delta, mut pitch_delta) = (0f32, 0f32);
        let mut random = JavaRandom::new(self.random.long());
        let int = |random: &mut JavaRandom, bound: i32| random.int(bound as u32) as i32;
        if steps <= 0 {
            let limit = CAVE_RANGE * 16 - 16;
            steps = limit - int(&mut random, limit / 4);
        }
        let single = step == -1;
        if single {
            step = steps / 2;
        }
        let branch = int(&mut random, steps / 2) + steps / 4;
        let steep = int(&mut random, 6) == 0;
        while step < steps {
            let width = 1.5 + f64::from(sin(step as f32 * PI / steps as f32) * radius * 1.);
            let height = width * height_scale;
            let (cos_pitch, sin_pitch) = (cos(pitch), sin(pitch));
            p[0] += f64::from(cos(yaw) * cos_pitch);
            p[1] += f64::from(sin_pitch);
            p[2] += f64::from(sin(yaw) * cos_pitch);
            pitch *= if steep { 0.92 } else { 0.7 };
            pitch += pitch_delta * 0.1;
            yaw += yaw_delta * 0.1;
            pitch_delta *= 0.9;
            yaw_delta *= 0.75;
            let (a, b, c) = (random.float(), random.float(), random.float());
            pitch_delta += (a - b) * c * 2.;
            let (a, b, c) = (random.float(), random.float(), random.float());
            yaw_delta += (a - b) * c * 4.;
            if !single && step == branch && radius > 1. {
                let r = random.float() * 0.5 + 0.5;
                self.tunnel(p, r, yaw - PI * 0.5, pitch / 3., step, steps, 1.);
                let r = random.float() * 0.5 + 0.5;
                self.tunnel(p, r, yaw + PI * 0.5, pitch / 3., step, steps, 1.);
                return;
            }
            if single || int(&mut random, 4) != 0 {
                let (dx, dz) = (p[0] - centre_x, p[2] - centre_z);
                let left = f64::from(steps - step);
                let reach = f64::from(radius + 2. + 16.);
                if dx * dx + dz * dz - left * left > reach * reach {
                    return;
                }
                if p[0] >= centre_x - 16. - width * 2.
                    && p[2] >= centre_z - 16. - width * 2.
                    && p[0] <= centre_x + 16. + width * 2.
                    && p[2] <= centre_z + 16. + width * 2.
                {
                    // Java `continue`s past a room next to water, so only a carved room ends a single one.
                    if self.carve(p, width, height) && single {
                        break;
                    }
                }
            }
            step += 1;
        }
    }

    /// The carving half of releaseEntitySkin, including Java's one-block index lag.
    /// Returns false when water (lava in the Nether) borders the room and nothing was carved.
    fn carve(&mut self, p: [f64; 3], width: f64, height: f64) -> bool {
        let fl = |v: f64| v.floor() as i32;
        let (bx, bz) = (self.cx * 16, self.cz * 16);
        let min_x = (fl(p[0] - width) - bx - 1).max(0);
        let max_x = (fl(p[0] + width) - bx + 1).min(16);
        let min_y = (fl(p[1] - height) - 1).max(1);
        let max_y = (fl(p[1] + height) + 1).min(120);
        let min_z = (fl(p[2] - width) - bz - 1).max(0);
        let max_z = (fl(p[2] + width) - bz + 1).min(16);
        let blocks = &mut *self.blocks;
        // Skip the room if water borders it: only the shell is scanned (Java jumps by to minY).
        let mut water = false;
        let mut x = min_x;
        while !water && x < max_x {
            let mut z = min_z;
            while !water && z < max_z {
                let mut y = max_y + 1;
                while !water && y >= min_y - 1 {
                    if (0..128).contains(&y) {
                        let id = blocks[((x * 16 + z) * 128 + y) as usize];
                        let border = if self.hell {
                            [block::LAVA_MOVING, block::LAVA_STILL]
                        } else {
                            [block::WATER_MOVING, block::WATER_STILL]
                        };
                        if border.contains(&id) {
                            water = true;
                        }
                        if y != min_y - 1
                            && x != min_x
                            && x != max_x - 1
                            && z != min_z
                            && z != max_z - 1
                        {
                            y = min_y;
                        }
                    }
                    y -= 1;
                }
                z += 1;
            }
            x += 1;
        }
        if water {
            return false;
        }
        for x in min_x..max_x {
            let nx = (f64::from(x + bx) + 0.5 - p[0]) / width;
            for z in min_z..max_z {
                let nz = (f64::from(z + bz) + 0.5 - p[2]) / width;
                if nx * nx + nz * nz >= 1. {
                    continue;
                }
                let mut index = ((x * 16 + z) * 128 + max_y) as usize;
                let mut grass = false;
                for y in (min_y..max_y).rev() {
                    let ny = (f64::from(y) + 0.5 - p[1]) / height;
                    if ny > -0.7 && nx * nx + ny * ny + nz * nz < 1. {
                        let id = blocks[index];
                        if self.hell {
                            if matches!(id, block::NETHERRACK | block::DIRT | block::GRASS) {
                                blocks[index] = block::AIR;
                            }
                            index -= 1;
                            continue;
                        }
                        if id == block::GRASS {
                            grass = true;
                        }
                        if matches!(id, block::STONE | block::DIRT | block::GRASS) {
                            if y < 10 {
                                blocks[index] = block::LAVA_MOVING;
                            } else {
                                blocks[index] = block::AIR;
                                if grass && blocks[index - 1] == block::DIRT {
                                    blocks[index - 1] = block::GRASS;
                                }
                            }
                        }
                    }
                    index -= 1;
                }
            }
        }
        true
    }
}

#[cfg(test)]
mod tests;
