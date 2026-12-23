//! Beta 1.7.3 lighting and colour math. Numeric oracles live in data/vanilla-*.csv.
use crate::{
    biome::{Climate, ColorMaps, rgb},
    block,
    terrain::Terrain,
};
use glam::{DVec3, IVec3, Vec3};
use std::sync::{
    Arc,
    atomic::{AtomicU8, Ordering},
};

#[derive(Clone)]
pub struct Lighting {
    pub smooth: bool,
    pub fancy: bool,
    /// Merge equal faces of plain cubes into larger quads (`mesh::greedy`).
    pub greedy: bool,
    pub dimension: i8,
    pub sky_subtracted: u8,
    pub climate: Arc<Climate>,
    pub colors: Arc<ColorMaps>,
    /// Alpha 1.2.6's look: flat light only, and grass sides without their tinted overlay.
    pub alpha: bool,
}
impl Default for Lighting {
    fn default() -> Self {
        Self {
            smooth: true,
            fancy: true,
            greedy: true,
            dimension: 0,
            sky_subtracted: 0,
            climate: Arc::new(Climate::new(0)),
            colors: Arc::new(ColorMaps::default()),
            alpha: false,
        }
    }
}

#[derive(Clone, Copy, Default)]
pub struct Properties {
    pub opacity: u8,
    pub emission: u8,
    pub ao_transparent: bool,
}
pub fn properties(id: u8) -> Properties {
    static TABLE: crate::content::Table<[Properties; 256]> = crate::content::Table::new();
    TABLE.get(|| {
        let mut table = [Properties::default(); 256];
        for line in include_str!("../../../../data/vanilla-light-properties.csv")
            .lines()
            .skip(1)
        {
            let c: Vec<_> = line.split(',').collect();
            table[c[0].parse::<usize>().unwrap()] = Properties {
                opacity: c[1].parse().unwrap(),
                emission: c[2].parse().unwrap(),
                ao_transparent: c[3] == "true",
            };
        }
        // The mods' blocks: only a whole cube that hides what is behind it darkens the
        // corners beside it.
        if let Some(content) = crate::content::current() {
            for (&id, kind) in &content.blocks {
                table[usize::from(id)] = Properties {
                    opacity: kind.opacity,
                    emission: kind.emission,
                    ao_transparent: match kind.fixed {
                        // Material.getCanBlockGrass, which of these is the solid ones'.
                        Some(_) => !kind.solid,
                        None => kind.shape != crate::content::Shape::Cube,
                    },
                };
            }
        }
        table
    })[usize::from(id)]
}

pub fn brightness(level: u8, dimension: i8) -> f32 {
    // The End is lit by blocks alone, and is as light as this where they do not reach. Its
    // greenish cast is the shader's (`end_cast`).
    if crate::end::is(dimension) {
        return crate::end::lightmap(level).iter().sum::<f32>() / 3.;
    }
    let floor = if dimension == -1 { 0.1 } else { 0.05 };
    let dark = 1. - f32::from(level.min(15)) / 15.;
    (1. - dark) / (dark * 3. + 1.) * (1. - floor) + floor
}

/// The Brightness setting, 0 (Moody, Beta's own light) to 100 (Bright). It
/// changes how the world is drawn, never what the simulation reads.
static DISPLAY_GAMMA: AtomicU8 = AtomicU8::new(0);
/// Returns whether the value changed, so callers know to redraw baked light.
pub fn set_display_gamma(percent: u8) -> bool {
    let percent = percent.min(100);
    DISPLAY_GAMMA.swap(percent, Ordering::Relaxed) != percent
}
pub fn display_gamma() -> u8 {
    DISPLAY_GAMMA.load(Ordering::Relaxed)
}
// EntityRenderer.updateLightmap (release 1.6): light blends toward 1 - (1 - light)^4.
fn lifted(light: f32, gamma: u8) -> f32 {
    let dark = 1. - light;
    let gamma = f32::from(gamma.min(100)) / 100.;
    light * (1. - gamma) + (1. - dark * dark * dark * dark) * gamma
}
/// `brightness` as the world is drawn, lifted by the Brightness setting.
pub fn display_brightness(level: u8, dimension: i8) -> f32 {
    lifted(brightness(level, dimension), display_gamma())
}

/// RenderHelper's two directional lights and ambient material contribution.
/// Clamp after multiplying the material/world brightness, as fixed-function GL did.
pub fn model_light(normal: Vec3) -> f32 {
    // The two lights' directions, worked out once: every face of every model asks.
    static LIGHTS: std::sync::OnceLock<[Vec3; 2]> = std::sync::OnceLock::new();
    let [a, b] = *LIGHTS.get_or_init(|| {
        [
            Vec3::new(0.2, 1., -0.7).normalize(),
            Vec3::new(-0.2, 1., 0.7).normalize(),
        ]
    });
    0.4 + 0.6 * (normal.dot(a).max(0.) + normal.dot(b).max(0.))
}

pub fn entity_brightness(terrain: &Terrain, entity: &crate::entities::Entity) -> f32 {
    if !entity.dying()
        && let Some(bed) = entity.sleeping
    {
        let position = crate::entity_pose::bed_position(terrain, bed);
        let min = position - DVec3::new(0.1, 0.2, 0.1);
        let max = position + DVec3::new(0.1, 0., 0.1);
        if !terrain.area_loaded(min, max) {
            return 0.;
        }
        return terrain.brightness(
            (position - DVec3::Y * (f64::from(0.2_f32) * (1. - 0.66)))
                .floor()
                .as_ivec3(),
            0,
        );
    }
    // EntityBlaze, EntityMagmaCube and EntitySmallFireball are their own light.
    if matches!(
        entity.kind,
        crate::entities::Kind::Mob(61 | 62) | crate::entities::Kind::Object { kind: 64 }
    ) {
        return 1.;
    }
    // Entity.getEntityBrightness ignores render partial ticks and samples the
    // simulation position once for the complete model, including outer layers.
    let position = entity.current_position();
    let bounds = crate::targeting::entity_bounds(&entity.kind, entity.byte(16), position);
    let height = bounds.map_or(0.25, |b| f64::from((b.max.y - b.min.y) as f32));
    if let Some(bounds) = bounds
        && !terrain.area_loaded(bounds.min, bounds.max)
    {
        return 0.;
    }
    let sample = DVec3::new(position.x, position.y + height * 0.66, position.z)
        .floor()
        .as_ivec3();
    terrain.brightness(sample, 0)
}

pub fn celestial_angle(time: i64, dimension: i8) -> f32 {
    if dimension == -1 {
        return 0.5;
    }
    let mut phase = (time % 24000) as f32 / 24000. - 0.25;
    if phase < 0. {
        phase += 1.;
    }
    if phase > 1. {
        phase -= 1.;
    }
    let eased = 1. - ((f64::from(phase) * std::f64::consts::PI).cos() + 1.) as f32 / 2.;
    phase + (eased - phase) / 3.
}
pub(crate) fn java_sin(value: f32) -> f32 {
    let index = (value * 10430.378) as i32 & 65535;
    (f64::from(index) * std::f64::consts::TAU / 65536.).sin() as f32
}
pub(crate) fn java_cos(value: f32) -> f32 {
    // MathHelper's 65536-entry sine lookup, including integer truncation.
    let index = (value * 10430.378 + 16384.) as i32 & 65535;
    (f64::from(index) * std::f64::consts::TAU / 65536.).sin() as f32
}
pub fn daylight(time: i64, dimension: i8) -> f32 {
    (java_cos(celestial_angle(time, dimension) * std::f32::consts::PI * 2.) * 2. + 0.5)
        .clamp(0., 1.)
}
pub fn sky_subtracted(time: i64, dimension: i8, rain: f32, thunder: f32) -> u8 {
    let angle = celestial_angle(time, dimension);
    let darkness = (1. - (java_cos(angle * std::f32::consts::PI * 2.) * 2. + 0.5)).clamp(0., 1.);
    let light = (f64::from(1. - darkness) * (1. - f64::from(rain * 5.) / 16.)) as f32;
    let light = (f64::from(light) * (1. - f64::from(thunder * 5.) / 16.)) as f32;
    ((1. - light) * 11.) as u8
}

pub fn sky_rgb(temperature: f32) -> [f32; 3] {
    let t = (temperature / 3.).clamp(-1., 1.);
    let hue = (224. / 360. - t * 0.05) * 6.;
    let saturation = 0.5 + t * 0.1;
    let f = hue - hue.floor();
    let p = 1. - saturation;
    let q = 1. - saturation * f;
    let u = 1. - saturation * (1. - f);
    let channels = match hue as u32 % 6 {
        0 => [1., u, p],
        1 => [q, 1., p],
        2 => [p, 1., u],
        3 => [p, q, 1.],
        4 => [u, p, 1.],
        _ => [1., p, q],
    };
    channels.map(|c| (c * 255. + 0.5) as u32 as f32 / 255.)
}

impl Terrain {
    /// Relax server-confirmed block changes through the loaded light field.
    /// Full chunk packets keep their authoritative light arrays untouched.
    pub fn relight_changed(&mut self, changes: &[IVec3], dirty: &mut crate::terrain::Dirty) {
        use std::collections::{HashMap, HashSet, VecDeque};
        let directions = [
            IVec3::X,
            IVec3::NEG_X,
            IVec3::Y,
            IVec3::NEG_Y,
            IVec3::Z,
            IVec3::NEG_Z,
        ];
        let mut queue = VecDeque::new();
        let mut queued = HashSet::new();
        let mut heights = HashMap::new();
        for &pos in changes {
            // Changing a roof can change direct sky all the way to bedrock.
            for y in 0..128 {
                let p = IVec3::new(pos.x, y, pos.z);
                if queued.insert(p) {
                    queue.push_back(p);
                }
            }
        }
        while let Some(pos) = queue.pop_front() {
            queued.remove(&pos);
            let key = (pos.x.div_euclid(16), pos.z.div_euclid(16));
            if !(0..128).contains(&pos.y) || !self.chunks.contains_key(&key) {
                continue;
            }
            let height = *heights.entry((pos.x, pos.z)).or_insert_with(|| {
                (0..128)
                    .rev()
                    .find(|&y| properties(self.block(IVec3::new(pos.x, y, pos.z))).opacity > 0)
                    .unwrap_or(-1)
            });
            let prop = properties(self.block(pos));
            let attenuation = prop.opacity.max(1);
            let mut sky = if self.lighting.dimension != -1 && pos.y > height {
                15
            } else {
                0
            };
            let mut emitted = prop.emission;
            for direction in directions {
                let p = pos + direction;
                if let Some(chunk) = self.chunks.get(&(p.x.div_euclid(16), p.z.div_euclid(16)))
                    && (0..128).contains(&p.y)
                {
                    sky = sky.max(chunk.get_sky_light(p).saturating_sub(attenuation));
                    emitted = emitted.max(chunk.get_block_light(p).saturating_sub(attenuation));
                }
            }
            let chunk = self.chunks.get_mut(&key).unwrap();
            if chunk.get_sky_light(pos) != sky || chunk.get_block_light(pos) != emitted {
                let chunk = Arc::make_mut(chunk);
                chunk.set_sky_light(pos, sky);
                chunk.set_block_light(pos, emitted);
                crate::terrain::dirty_block(dirty, pos);
                for direction in directions {
                    let p = pos + direction;
                    if (0..128).contains(&p.y) && queued.insert(p) {
                        queue.push_back(p);
                    }
                }
            }
        }
    }
    #[cfg(debug_assertions)]
    pub(crate) fn prism_light(&self, pos: IVec3) -> Option<[u8; 2]> {
        match pos.y {
            ..0 => Some([0, 0]),
            128.. => Some([0, if self.lighting.dimension == -1 { 0 } else { 15 }]),
            _ => self
                .chunks
                .get(&(pos.x.div_euclid(16), pos.z.div_euclid(16)))
                .map(|chunk| [chunk.get_block_light(pos), chunk.get_sky_light(pos)]),
        }
    }

    fn raw_sample(&self, pos: IVec3) -> u8 {
        if pos.y < 0 {
            return 0;
        }
        if pos.y >= 128 {
            return 15;
        }
        self.chunks
            .get(&(pos.x.div_euclid(16), pos.z.div_euclid(16)))
            .map_or(0, |chunk| {
                light_sample(chunk.get_block_light(pos), chunk.get_sky_light(pos))
            })
    }
    /// Stored light before sky darkening. Slabs, farmland and stairs take the
    /// brightest neighbour, so their block and sky parts are maxed separately.
    pub fn light_sample(&self, pos: IVec3) -> u8 {
        if matches!(
            self.block(pos),
            block::SLAB | block::FARMLAND | block::WOOD_STAIR | block::COBBLESTONE_STAIR
        ) || crate::late::stair(self.block(pos))
        {
            [IVec3::Y, IVec3::X, IVec3::NEG_X, IVec3::Z, IVec3::NEG_Z]
                .into_iter()
                .map(|d| self.raw_sample(pos + d))
                .fold(0, max_sample)
        } else {
            self.raw_sample(pos)
        }
    }
    pub fn light_level(&self, pos: IVec3) -> u8 {
        sample_level(self.light_sample(pos), self.lighting.sky_subtracted)
    }
    /// Block.getBlockBrightness before sky darkening: a block's own emission
    /// raises its block light.
    pub fn brightness_sample(&self, pos: IVec3, source: u8) -> u8 {
        max_sample(self.light_sample(pos), properties(source).emission << 4)
    }
    pub fn brightness(&self, pos: IVec3, source: u8) -> f32 {
        lifted(self.stored_brightness(pos, source), display_gamma())
    }
    /// Beta's brightness without the Brightness setting, for the minimap.
    pub fn stored_brightness(&self, pos: IVec3, source: u8) -> f32 {
        brightness(
            sample_level(
                self.brightness_sample(pos, source),
                self.lighting.sky_subtracted,
            ),
            self.lighting.dimension,
        )
    }
    pub fn vegetation(&self, pos: IVec3, foliage: bool, metadata: u8) -> [f32; 3] {
        self.vegetation_in(|| self.vegetation_climate(pos), foliage, metadata)
    }
    /// Temperature and humidity that tint a column. The climate noise is costly,
    /// so meshing evaluates it once per column.
    pub fn vegetation_climate(&self, pos: IVec3) -> (f64, f64) {
        if self.lighting.dimension == -1 {
            (1., 0.)
        } else {
            self.lighting.climate.at(pos.x, pos.z)
        }
    }
    pub fn vegetation_in(
        &self,
        climate: impl FnOnce() -> (f64, f64),
        foliage: bool,
        metadata: u8,
    ) -> [f32; 3] {
        if foliage {
            if metadata & 1 != 0 {
                return rgb(6396257);
            }
            if metadata & 2 != 0 {
                return rgb(8431445);
            }
        }
        let (t, h) = climate();
        self.lighting.colors.color(foliage, t, h)
    }
    pub fn face_light(
        &self,
        pos: IVec3,
        id: u8,
        normal: IVec3,
        corner: [f32; 3],
        inset: bool,
    ) -> f32 {
        sample_brightness(
            self.face_light_samples(pos, id, normal, corner, inset),
            self.lighting.sky_subtracted,
            self.lighting.dimension,
        )
    }
    /// The four samples that RenderBlocks averages for one face corner. Flat
    /// lighting repeats its single sample, which averages to the same value.
    pub fn face_light_samples(
        &self,
        pos: IVec3,
        id: u8,
        normal: IVec3,
        corner: [f32; 3],
        inset: bool,
    ) -> [u8; 4] {
        let sample = |p| self.brightness_sample(p, id);
        if !self.lighting.smooth || self.lighting.alpha {
            // Beta's bottom face always samples below, including inset bounds.
            return [sample(if inset && normal != IVec3::NEG_Y {
                pos
            } else {
                pos + normal
            }); 4];
        }
        // Beta AO samples on the adjacent plane even for partial block bounds.
        let center = pos + normal;
        let (u, v) = if normal.y != 0 {
            (0, 2)
        } else if normal.x != 0 {
            (2, 1)
        } else {
            (0, 1)
        };
        let mut du = IVec3::ZERO;
        let mut dv = IVec3::ZERO;
        du[u] = if corner[u] < 0.5 { -1 } else { 1 };
        dv[v] = if corner[v] < 0.5 { -1 } else { 1 };
        let a = sample(center + du);
        let b = sample(center + dv);
        let diagonal = if !properties(self.block(center + du)).ao_transparent
            && !properties(self.block(center + dv)).ao_transparent
        {
            a
        } else {
            sample(center + du + dv)
        };
        [sample(center), a, b, diagonal]
    }
    /// The block at `p` and its `brightness_sample` for a source emitting `emission` (in the
    /// sample's block-light bits), with one chunk lookup, or none when `p` is in `home`.
    fn lit_cell(
        &self,
        home: Option<(crate::terrain::ChunkPos, &crate::chunk::Chunk)>,
        p: IVec3,
        emission: u8,
    ) -> (u8, u8) {
        if p.y < 0 {
            return (block::AIR, emission);
        }
        if p.y >= 128 {
            return (block::AIR, max_sample(15, emission));
        }
        let key = (p.x >> 4, p.z >> 4);
        let chunk = match home {
            Some((at, chunk)) if at == key => chunk,
            _ => match self.chunks.get(&key) {
                Some(chunk) => chunk,
                None => return (block::AIR, emission),
            },
        };
        let index = (((p.x & 15) * 16 + (p.z & 15)) * 128 + p.y) as usize;
        let id = chunk.block[index];
        let light = if matches!(
            id,
            block::SLAB | block::FARMLAND | block::WOOD_STAIR | block::COBBLESTONE_STAIR
        ) || crate::late::stair(id)
        {
            self.light_sample(p)
        } else {
            light_sample(chunk.block_light.get(index), chunk.sky_light.get(index))
        };
        (id, max_sample(light, emission))
    }
    /// `face_light_samples` for each of a face's corners. Corners share the
    /// centre and edge samples, so each is read once per face.
    pub fn face_light_corners(
        &self,
        pos: IVec3,
        id: u8,
        normal: IVec3,
        corners: &[[f32; 3]; 4],
        inset: bool,
    ) -> [[u8; 4]; 4] {
        let emission = properties(id).emission << 4;
        if !self.lighting.smooth || self.lighting.alpha {
            let p = if inset && normal != IVec3::NEG_Y {
                pos
            } else {
                pos + normal
            };
            return [[self.lit_cell(None, p, emission).1; 4]; 4];
        }
        let center = pos + normal;
        // Nearly every sample of a face is in the centre's chunk: find it once.
        let key = (center.x >> 4, center.z >> 4);
        let home = self.chunks.get(&key).map(|chunk| (key, &**chunk));
        let sample = |p| self.lit_cell(home, p, emission).1;
        let (u, v) = if normal.y != 0 {
            (0, 2)
        } else if normal.x != 0 {
            (2, 1)
        } else {
            (0, 1)
        };
        let step = |axis: usize, sign: i32| {
            let mut d = IVec3::ZERO;
            d[axis] = sign;
            d
        };
        let du = [step(u, -1), step(u, 1)];
        let dv = [step(v, -1), step(v, 1)];
        let edge = |d: IVec3| {
            let (block, light) = self.lit_cell(home, center + d, emission);
            (light, properties(block).ao_transparent)
        };
        let a = du.map(edge);
        let b = dv.map(edge);
        let middle = sample(center);
        corners.map(|corner| {
            let i = usize::from(corner[u] >= 0.5);
            let j = usize::from(corner[v] >= 0.5);
            let diagonal = if !a[i].1 && !b[j].1 {
                a[i].0
            } else {
                sample(center + du[i] + dv[j])
            };
            [middle, a[i].0, b[j].0, diagonal]
        })
    }
}

/// Packed stored light: block light in the high nibble, sky light in the low.
pub fn light_sample(block: u8, sky: u8) -> u8 {
    block.min(15) << 4 | sky.min(15)
}
pub fn max_sample(a: u8, b: u8) -> u8 {
    (a & 0xF0).max(b & 0xF0) | (a & 15).max(b & 15)
}
/// World.getBlockLightValue: the brighter of block light and darkened sky light.
pub fn sample_level(sample: u8, sky_subtracted: u8) -> u8 {
    (sample >> 4).max((sample & 15).saturating_sub(sky_subtracted))
}
/// Average of four brightness samples, summed in RenderBlocks' order.
pub fn sample_brightness(samples: [u8; 4], sky_subtracted: u8, dimension: i8) -> f32 {
    let [a, b, c, d] =
        samples.map(|s| display_brightness(sample_level(s, sky_subtracted), dimension));
    (a + b + c + d) / 4.
}

/// Directional face factors that terrain vertices index on the GPU.
pub const FACE_FACTORS: [f32; 4] = [1.0, 0.8, 0.6, 0.5];
pub const LIGHT_TABLE_SIZE: u32 = 512;
/// How a mod would have the faces of blocks shaded (`oxide.blocks.shading`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shading {
    /// In place of `FACE_FACTORS`: the top, the sides to the north and south, those to the
    /// east and west, and the bottom.
    pub faces: [f32; 4],
    /// How dark smooth lighting makes the corners: 1 as Beta has them, 0 not at all.
    pub corners: f32,
}
static SHADING: std::sync::RwLock<Option<Shading>> = std::sync::RwLock::new(None);
/// Sets the mods' shading; `None` for the game's. The renderer writes its table again.
pub fn set_shading(shading: Option<Shading>) {
    *SHADING
        .write()
        .unwrap_or_else(|poisoned| poisoned.into_inner()) = shading;
}
pub fn shading() -> Option<Shading> {
    *SHADING
        .read()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Shade for every face factor and four light levels: index
/// `factor << 16 | level0 | level1 << 4 | level2 << 8 | level3 << 12`.
/// Values match the CPU-baked `factor * sample_brightness`.
pub fn light_table(dimension: i8) -> Vec<f32> {
    shaded_table(dimension, shading())
}

/// `light_table` with a mod's shading, if one is given.
fn shaded_table(dimension: i8, shading: Option<Shading>) -> Vec<f32> {
    let curve: [f32; 16] = std::array::from_fn(|level| display_brightness(level as u8, dimension));
    let mut table = Vec::with_capacity((LIGHT_TABLE_SIZE * LIGHT_TABLE_SIZE) as usize);
    for (face, factor) in FACE_FACTORS.into_iter().enumerate() {
        for levels in 0..1_usize << 16 {
            let [a, b, c, d] = [0, 4, 8, 12].map(|shift| curve[levels >> shift & 15]);
            let light = (a + b + c + d) / 4.;
            table.push(match shading {
                None => factor * light,
                Some(shading) => {
                    let open = a.max(b).max(c).max(d);
                    shading.faces[face] * (open + (light - open) * shading.corners)
                }
            });
        }
    }
    table
}

#[cfg(test)]
mod tests;
