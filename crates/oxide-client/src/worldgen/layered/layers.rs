//! The GenLayer stack and WorldChunkManager's queries.
//!
//! Java keeps the per-cell random state in the layer object and its scratch arrays in the global
//! IntCache. Here the random state is a local value and every array is a fresh `Vec`, so all
//! queries take `&self` and can run on many threads at once. No layer reads a cell of an IntCache
//! array that it did not write during the same query, so results do not change. (The one Java
//! caller that does read stale cells is WorldChunkManager.func_35556_a; see `find_biome_position`.)

// The whole of the checked port is kept, though the terrain reads a part of it: the rest is
// what decoration, structures and spawning ask.
#![allow(dead_code)]

use std::sync::Arc;

use crate::biome::JavaRandom;
use super::table::BIOMES;

const OCEAN: i32 = 0;
const RIVER: i32 = 7;
const FROZEN_OCEAN: i32 = 10;
const FROZEN_RIVER: i32 = 11;
const ICE_PLAINS: i32 = 12;
const MUSHROOM_ISLAND: i32 = 14;
const MUSHROOM_SHORE: i32 = 15;

/// GenLayerVillageLandscape.allowedBiomes: desert, forest, hills, swampland, plains, taiga.
const LAND_BIOMES: [i32; 6] = [2, 4, 3, 6, 1, 5];

const MULTIPLIER: i64 = 6364136223846793005;
const INCREMENT: i64 = 1442695040888963407;

/// One step of the GenLayer generator: `seed *= seed * 6364136223846793005L + 1442695040888963407L;
/// seed += add`.
fn mix(seed: i64, add: i64) -> i64 {
    seed.wrapping_mul(seed.wrapping_mul(MULTIPLIER).wrapping_add(INCREMENT)).wrapping_add(add)
}

/// GenLayer.<init>(long): the layer's base seed from its constructor argument.
fn base_seed(id: i64) -> i64 {
    let mut seed = id;
    seed = mix(seed, id);
    seed = mix(seed, id);
    seed = mix(seed, id);
    seed
}

/// GenLayer.func_35496_b: the layer's world seed from the world seed and its base seed.
fn world_seed(seed: i64, base: i64) -> i64 {
    let mut value = seed;
    value = mix(value, base);
    value = mix(value, base);
    value = mix(value, base);
    value
}

/// The per-cell random state of a GenLayer (Java fields worldGendSeed and chunkSeed).
struct CellRandom {
    world: i64,
    chunk: i64,
}

impl CellRandom {
    /// GenLayer.func_35499_a(long, long): start the sequence for one cell. The arguments are the
    /// Java ints already computed with int wrap-around, widened to long.
    fn new(world: i64, x: i32, z: i32) -> Self {
        let (x, z) = (i64::from(x), i64::from(z));
        let mut chunk = world;
        chunk = mix(chunk, x);
        chunk = mix(chunk, z);
        chunk = mix(chunk, x);
        chunk = mix(chunk, z);
        Self { world, chunk }
    }

    /// GenLayer.nextInt(int): `(chunkSeed >> 24) % bound`, made non-negative, then one step.
    fn next_int(&mut self, bound: i32) -> i32 {
        let mut value = ((self.chunk >> 24) % i64::from(bound)) as i32;
        if value < 0 {
            value += bound;
        }
        self.chunk = mix(self.chunk, self.world);
        value
    }
}

/// Which GenLayer subclass a layer is.
enum Kind {
    /// LayerIsland.
    Base,
    /// GenLayerZoomFuzzy.
    ZoomFuzzy,
    /// GenLayerZoom.
    Zoom,
    /// GenLayerIsland.
    Island,
    /// GenLayerIsland of Beta 1.8.1, which knows only land and sea.
    OldIsland,
    /// GenLayerSnow.
    Snow,
    /// GenLayerMushroomIsland.
    Mushroom,
    /// GenLayerRiverInit.
    RiverInit,
    /// GenLayerRiver.
    River,
    /// GenLayerSmooth.
    Smooth,
    /// GenLayerVillageLandscape.
    Landscape,
    /// GenLayerVillageLandscape of Beta 1.8.1: any land is one of the six biomes.
    OldLandscape,
    /// GenLayerTemperature.
    Temperature,
    /// GenLayerDownfall.
    Downfall,
    /// GenLayerSmoothZoom.
    SmoothZoom,
    /// GenLayerTemperatureMix(field_35505_b, parent, field_35506_c).
    TemperatureMix(Arc<Layer>, i32),
    /// GenLayerDownfallMix(field_35507_b, parent, field_35508_c).
    DownfallMix(Arc<Layer>, i32),
    /// GenLayerShore.
    Shore,
    /// GenLayerRiverMix: parent here is field_35512_b (biomes), the value is field_35513_c (rivers).
    RiverMix(Arc<Layer>),
    /// GenLayerZoomVoronoi.
    Voronoi,
}

/// One GenLayer: its kind, its seeded world seed and its parent.
struct Layer {
    kind: Kind,
    /// GenLayer.worldGendSeed after func_35496_b, or 0 for layers func_35496_b never reaches.
    world: i64,
    parent: Option<Arc<Layer>>,
}

/// Builds the layers the way GenLayer.func_35497_a does.
struct Builder {
    seed: i64,
}

impl Builder {
    /// A layer that GenLayer.func_35496_b reaches: constructor seed `id`, seeded with the world seed.
    fn layer(&self, kind: Kind, id: i64, parent: Option<&Arc<Layer>>) -> Arc<Layer> {
        Arc::new(Layer { kind, world: world_seed(self.seed, base_seed(id)), parent: parent.cloned() })
    }

    /// A layer that GenLayer.func_35496_b never reaches, so its worldGendSeed stays 0.
    fn unseeded(&self, kind: Kind, parent: &Arc<Layer>) -> Arc<Layer> {
        Arc::new(Layer { kind, world: 0, parent: Some(parent.clone()) })
    }

    /// GenLayerZoom.func_35515_a: `count` zooms with seeds id, id + 1, ...
    fn zooms(&self, id: i64, parent: &Arc<Layer>, count: i64) -> Arc<Layer> {
        let mut layer = parent.clone();
        for i in 0..count {
            layer = self.layer(Kind::Zoom, id + i, Some(&layer));
        }
        layer
    }

    /// GenLayerSmoothZoom.func_35517_a: `count` smooth zooms with seeds id, id + 1, ...
    fn smooth_zooms(&self, id: i64, parent: &Arc<Layer>, count: i64) -> Arc<Layer> {
        let mut layer = parent.clone();
        for i in 0..count {
            layer = self.layer(Kind::SmoothZoom, id + i, Some(&layer));
        }
        layer
    }
}

/// WorldChunkManager for the overworld: the four layers GenLayer.func_35497_a returns.
pub struct Layers {
    /// WorldChunkManager.field_34903_b: biomes at quarter scale (GenLayerRiverMix).
    quarter: Arc<Layer>,
    /// WorldChunkManager.field_34902_c: biomes at block scale (GenLayerZoomVoronoi).
    block: Arc<Layer>,
    /// WorldChunkManager.temperatureLayer: block scale, 16.16 fixed point.
    temperature: Arc<Layer>,
    /// WorldChunkManager.rainfallLayer: block scale, 16.16 fixed point.
    rainfall: Arc<Layer>,
}

impl Layers {
    /// GenLayer.func_35497_a and WorldChunkManager.<init>(World): build the stack for a world seed.
    pub fn new(seed: i64) -> Self {
        let b = Builder { seed };
        let mut layer = b.layer(Kind::Base, 1, None);
        layer = b.layer(Kind::ZoomFuzzy, 2000, Some(&layer));
        layer = b.layer(Kind::Island, 1, Some(&layer));
        layer = b.layer(Kind::Zoom, 2001, Some(&layer));
        layer = b.layer(Kind::Island, 2, Some(&layer));
        layer = b.layer(Kind::Snow, 2, Some(&layer));
        layer = b.layer(Kind::Zoom, 2002, Some(&layer));
        layer = b.layer(Kind::Island, 3, Some(&layer));
        layer = b.layer(Kind::Zoom, 2003, Some(&layer));
        layer = b.layer(Kind::Island, 4, Some(&layer));
        let continents = b.layer(Kind::Mushroom, 5, Some(&layer));
        Self::over(&b, &continents, false)
    }

    /// GenLayer.func_35497_a of Beta 1.8.1: one zoom more, and no snow, mushroom islands or
    /// shores.
    pub fn adventure(seed: i64) -> Self {
        let b = Builder { seed };
        let mut layer = b.layer(Kind::Base, 1, None);
        layer = b.layer(Kind::ZoomFuzzy, 2000, Some(&layer));
        for (zoom, island) in [(None, 1), (Some(2001), 2), (Some(2002), 3), (Some(2003), 3), (Some(2004), 3)] {
            if let Some(id) = zoom {
                layer = b.layer(Kind::Zoom, id, Some(&layer));
            }
            layer = b.layer(Kind::OldIsland, island, Some(&layer));
        }
        Self::over(&b, &layer, true)
    }

    /// The layers a world of these rules has.
    pub fn of(kind: crate::rules::TerrainKind, seed: i64) -> Self {
        match kind {
            crate::rules::TerrainKind::Adventure => Self::adventure(seed),
            _ => Self::new(seed),
        }
    }

    /// The rest of the stack, over the map of land and sea. `old`: Beta 1.8.1's.
    fn over(b: &Builder, continents: &Arc<Layer>, old: bool) -> Self {
        // Rivers: func_35515_a(1000L, var16, 0) adds no layer.
        let mut river = b.layer(Kind::RiverInit, 100, Some(continents));
        river = b.zooms(1000, &river, 6);
        river = b.layer(Kind::River, 1, Some(&river));
        river = b.layer(Kind::Smooth, 1000, Some(&river));

        // Biomes.
        let landscape = if old { Kind::OldLandscape } else { Kind::Landscape };
        let mut biomes = b.layer(landscape, 200, Some(continents));
        biomes = b.zooms(1000, &biomes, 2);
        // GenLayerTemperature and GenLayerDownfall draw no random numbers.
        let mut temperature = b.unseeded(Kind::Temperature, &biomes);
        let mut rainfall = b.unseeded(Kind::Downfall, &biomes);
        for i in 0..4_i32 {
            biomes = b.layer(Kind::Zoom, 1000 + i64::from(i), Some(&biomes));
            if i == 0 {
                let island = if old { Kind::OldIsland } else { Kind::Island };
                biomes = b.layer(island, 3, Some(&biomes));
                if !old {
                    biomes = b.layer(Kind::Shore, 1000, Some(&biomes));
                }
            }
            // GenLayerTemperatureMix and GenLayerDownfallMix do not override func_35496_b, and
            // their `parent` is the biome layer, so the smooth zooms made here are never seeded:
            // their worldGendSeed stays 0 for every world.
            let zoomed = b.unseeded(Kind::SmoothZoom, &temperature);
            temperature = b.unseeded(Kind::TemperatureMix(zoomed, i), &biomes);
            let zoomed = b.unseeded(Kind::SmoothZoom, &rainfall);
            rainfall = b.unseeded(Kind::DownfallMix(zoomed, i), &biomes);
        }
        biomes = b.layer(Kind::Smooth, 1000, Some(&biomes));
        let quarter = b.layer(Kind::RiverMix(river), 100, Some(&biomes));
        let temperature = b.smooth_zooms(1000, &temperature, 2);
        let rainfall = b.smooth_zooms(1000, &rainfall, 2);
        let block = b.layer(Kind::Voronoi, 10, Some(&quarter));
        Self { quarter, block, temperature, rainfall }
    }

    /// WorldChunkManager.func_35555_a / loadBlockGeneratorData / func_4069_a: biome ids at block
    /// scale for the rectangle at block (x, z), `w` wide and `h` deep, indexed `[dx + dz * w]`.
    pub fn biomes(&self, x: i32, z: i32, w: i32, h: i32) -> Vec<u8> {
        self.block.get(x, z, w, h).into_iter().map(|id| id as u8).collect()
    }

    /// WorldChunkManager.func_35557_b: biome ids at quarter scale (one cell is 4x4 blocks) for the
    /// rectangle at cell (x, z), indexed `[dx + dz * w]`. ChunkProviderGenerate asks for
    /// (chunkX * 4 - 2, chunkZ * 4 - 2, 10, 10). Cell (x, z) is NOT simply block (4x, 4z): the
    /// block-scale layer shifts by 2 and jitters cell borders.
    pub fn biomes_quarter(&self, x: i32, z: i32, w: i32, h: i32) -> Vec<u8> {
        self.quarter.get(x, z, w, h).into_iter().map(|id| id as u8).collect()
    }

    /// The raw output of WorldChunkManager.temperatureLayer (GenLayer.func_35500_a): 16.16 fixed point.
    pub fn temperatures_raw(&self, x: i32, z: i32, w: i32, h: i32) -> Vec<i32> {
        self.temperature.get(x, z, w, h)
    }

    /// The raw output of WorldChunkManager.rainfallLayer (GenLayer.func_35500_a): 16.16 fixed point.
    pub fn rainfall_raw(&self, x: i32, z: i32, w: i32, h: i32) -> Vec<i32> {
        self.rainfall.get(x, z, w, h)
    }

    /// WorldChunkManager.getTemperatures / func_40539_b: block-scale temperatures, `raw / 65536.0F`
    /// capped at 1.0 (so the desert's 2.0 reads as 1.0). Not capped below.
    pub fn temperatures(&self, x: i32, z: i32, w: i32, h: i32) -> Vec<f32> {
        self.temperature.get(x, z, w, h).into_iter().map(fixed_to_float).collect()
    }

    /// WorldChunkManager.getRainfall: block-scale rainfall, `raw / 65536.0F` capped at 1.0.
    pub fn rainfall(&self, x: i32, z: i32, w: i32, h: i32) -> Vec<f32> {
        self.rainfall.get(x, z, w, h).into_iter().map(fixed_to_float).collect()
    }

    /// WorldChunkManager.getBiomeGenAt (BiomeCache.func_35725_a): the biome id of one block column.
    /// Java computes the whole 16x16 chunk and caches it; a 1x1 query gives the same value.
    pub fn biome_at(&self, x: i32, z: i32) -> u8 {
        self.block.get(x, z, 1, 1)[0] as u8
    }

    /// WorldChunkManager.func_35554_b(x, y, z) (BiomeCache.func_35722_b): the temperature of one
    /// block column. `y` is ignored in this version (func_40540_a returns its argument unchanged).
    pub fn temperature_at(&self, x: i32, z: i32) -> f32 {
        fixed_to_float(self.temperature.get(x, z, 1, 1)[0])
    }

    /// WorldChunkManager.func_35558_c (BiomeCache.func_35727_c): the rainfall of one block column.
    pub fn rainfall_at(&self, x: i32, z: i32) -> f32 {
        fixed_to_float(self.rainfall.get(x, z, 1, 1)[0])
    }

    /// The biome half of World.func_40476_b (func_40471_p, func_40481_q) and World.func_40478_r:
    /// water may freeze and snow may settle in this column only if the temperature is not above
    /// 0.15F. The block checks are `can_freeze` and `can_snow`.
    pub fn is_cold_at(&self, x: i32, z: i32) -> bool {
        is_cold(self.temperature_at(x, z))
    }

    /// WorldChunkManager.areBiomesViable: whether every quarter-scale cell of the square of
    /// `radius` blocks around block (x, z) has a biome id in `allowed`.
    pub fn are_biomes_viable(&self, x: i32, z: i32, radius: i32, allowed: &[u8]) -> bool {
        let x0 = x.wrapping_sub(radius) >> 2;
        let z0 = z.wrapping_sub(radius) >> 2;
        let x1 = x.wrapping_add(radius) >> 2;
        let z1 = z.wrapping_add(radius) >> 2;
        let w = x1 - x0 + 1;
        let h = z1 - z0 + 1;
        let ids = self.quarter.get(x0, z0, w, h);
        ids.iter().all(|&id| allowed.contains(&(id as u8)))
    }

    /// WorldChunkManager.func_35556_a: a random quarter-scale cell with an allowed biome in the
    /// square of `radius` blocks around block (x, z), as block (x, z) of the cell's corner, or
    /// None. Draws `nextInt(found + 1)` for every allowed cell after the first.
    ///
    /// Java loops to the LENGTH OF THE IntCache ARRAY, not to w * h, so it also reads whatever
    /// earlier queries left behind the rectangle (or zeros, i.e. ocean, in a fresh array). This
    /// port stops at w * h, which is what Java does when those extra cells hold no allowed biome.
    pub fn find_biome_position(&self, x: i32, z: i32, radius: i32, allowed: &[u8], random: &mut JavaRandom) -> Option<(i32, i32)> {
        let x0 = x.wrapping_sub(radius) >> 2;
        let z0 = z.wrapping_sub(radius) >> 2;
        let x1 = x.wrapping_add(radius) >> 2;
        let z1 = z.wrapping_add(radius) >> 2;
        let w = x1 - x0 + 1;
        let h = z1 - z0 + 1;
        let ids = self.quarter.get(x0, z0, w, h);
        let mut found = None;
        let mut count: u32 = 0;
        for (i, &id) in ids.iter().enumerate() {
            let i = i as i32;
            let cell_x = x0.wrapping_add(i % w) << 2;
            let cell_z = z0.wrapping_add(i / w) << 2;
            if allowed.contains(&(id as u8)) && (found.is_none() || random.int(count + 1) == 0) {
                found = Some((cell_x, cell_z));
                count += 1;
            }
        }
        found
    }
}

/// WorldChunkManager.getTemperatures / getRainfall: `(float)raw / 65536.0F`, capped at 1.0F.
fn fixed_to_float(raw: i32) -> f32 {
    let value = raw as f32 / 65536.0f32;
    if value > 1.0 {
        1.0
    } else {
        value
    }
}

/// World.func_40476_b / func_40478_r, first test: `temperature > 0.15F` forbids ice and snow.
pub fn is_cold(temperature: f32) -> bool {
    !(temperature > 0.15f32)
}

/// World.func_40476_b(x, y, z, edge_only) after the temperature test: whether the water block at
/// (x, y, z) freezes. ChunkProviderGenerate.populate calls func_40471_p (edge_only = false) on
/// the block below the top one; the world tick calls func_40481_q (edge_only = true).
/// `block_light` is the saved Block-type light, `is_still_or_flowing_water` means block id 8 or 9,
/// `all_four_neighbours_water` means the materials at x-1, x+1, z-1 and z+1 are all water.
#[allow(clippy::too_many_arguments)]
pub fn can_freeze(
    temperature: f32,
    y: i32,
    world_height: i32,
    block_light: i32,
    is_still_or_flowing_water: bool,
    metadata: i32,
    edge_only: bool,
    all_four_neighbours_water: bool,
) -> bool {
    if temperature > 0.15f32 {
        return false;
    }
    if y >= 0 && y < world_height && block_light < 10 && is_still_or_flowing_water && metadata == 0 {
        if !edge_only {
            return true;
        }
        if !all_four_neighbours_water {
            return true;
        }
    }
    false
}

/// World.func_40478_r after the temperature test: whether a snow layer settles at (x, y, z).
/// `block_id` is the block there, `below_id` the block under it, `below_is_opaque_cube` and
/// `below_material_is_solid` describe that lower block (BlockSnow.canPlaceBlockAt needs both, and
/// func_40478_r tests the material again); `ice_id` is Block.ice.blockID (79).
#[allow(clippy::too_many_arguments)]
pub fn can_snow(
    temperature: f32,
    y: i32,
    world_height: i32,
    block_light: i32,
    block_id: i32,
    below_id: i32,
    below_is_opaque_cube: bool,
    below_material_is_solid: bool,
    ice_id: i32,
) -> bool {
    if temperature > 0.15f32 {
        return false;
    }
    if y >= 0 && y < world_height && block_light < 10 {
        let can_place = below_id != 0 && below_is_opaque_cube && below_material_is_solid;
        if block_id == 0 && can_place && below_id != 0 && below_id != ice_id && below_material_is_solid {
            return true;
        }
    }
    false
}

/// The index of cell (x, z) in a row-major array `w` wide.
fn at(x: i32, z: i32, w: i32) -> usize {
    (x + z * w) as usize
}

impl Layer {
    /// GenLayer.func_35500_a: the layer's values for the rectangle (x, z, w, h), `[dx + dz * w]`.
    fn get(&self, x: i32, z: i32, w: i32, h: i32) -> Vec<i32> {
        match &self.kind {
            Kind::Base => self.base(x, z, w, h),
            Kind::ZoomFuzzy => self.zoom(x, z, w, h, true),
            Kind::Zoom => self.zoom(x, z, w, h, false),
            Kind::Island => self.island(x, z, w, h),
            Kind::OldIsland => self.old_island(x, z, w, h),
            Kind::Snow => self.snow(x, z, w, h),
            Kind::Mushroom => self.mushroom(x, z, w, h),
            Kind::RiverInit => self.river_init(x, z, w, h),
            Kind::River => self.river(x, z, w, h),
            Kind::Smooth => self.smooth(x, z, w, h),
            Kind::Landscape => self.landscape(x, z, w, h),
            Kind::OldLandscape => self.old_landscape(x, z, w, h),
            Kind::Temperature => self.climate(x, z, w, h, true),
            Kind::Downfall => self.climate(x, z, w, h, false),
            Kind::SmoothZoom => self.smooth_zoom(x, z, w, h),
            Kind::TemperatureMix(other, n) => self.climate_mix(other, x, z, w, h, true, n * 2 + 1),
            Kind::DownfallMix(other, n) => self.climate_mix(other, x, z, w, h, false, n + 1),
            Kind::Shore => self.shore(x, z, w, h),
            Kind::RiverMix(rivers) => self.river_mix(rivers, x, z, w, h),
            Kind::Voronoi => self.voronoi(x, z, w, h),
        }
    }

    /// The parent layer's values (GenLayer.parent.func_35500_a).
    fn parent(&self, x: i32, z: i32, w: i32, h: i32) -> Vec<i32> {
        self.parent.as_ref().expect("layer has a parent").get(x, z, w, h)
    }

    /// The random sequence for one cell (GenLayer.func_35499_a).
    fn random(&self, x: i32, z: i32) -> CellRandom {
        CellRandom::new(self.world, x, z)
    }

    /// LayerIsland.func_35500_a: land in one cell of ten, and always at cell (0, 0).
    fn base(&self, x: i32, z: i32, w: i32, h: i32) -> Vec<i32> {
        let mut out = vec![0; (w * h) as usize];
        for dz in 0..h {
            for dx in 0..w {
                let mut random = self.random(x.wrapping_add(dx), z.wrapping_add(dz));
                out[at(dx, dz, w)] = if random.next_int(10) == 0 { 1 } else { 0 };
            }
        }
        if x > -w && x <= 0 && z > -h && z <= 0 {
            out[at(-x, -z, w)] = 1;
        }
        out
    }

    /// GenLayerZoom.func_35500_a and GenLayerZoomFuzzy.func_35500_a: double the resolution.
    /// The two differ only in how the diagonal cell picks among its four parents.
    fn zoom(&self, x: i32, z: i32, w: i32, h: i32, fuzzy: bool) -> Vec<i32> {
        let px = x >> 1;
        let pz = z >> 1;
        let pw = (w >> 1) + 3;
        let ph = (h >> 1) + 3;
        let parent = self.parent(px, pz, pw, ph);
        let zw = pw << 1;
        let mut zoomed = vec![0; (pw * 2 * ph * 2) as usize];
        for j in 0..ph - 1 {
            let mut index = ((j << 1) * zw) as usize;
            let mut a = parent[at(0, j, pw)];
            let mut c = parent[at(0, j + 1, pw)];
            for i in 0..pw - 1 {
                let mut random = self.random(i.wrapping_add(px) << 1, j.wrapping_add(pz) << 1);
                let b = parent[at(i + 1, j, pw)];
                let d = parent[at(i + 1, j + 1, pw)];
                zoomed[index] = a;
                zoomed[index + zw as usize] = if random.next_int(2) == 0 { a } else { c };
                index += 1;
                zoomed[index] = if random.next_int(2) == 0 { a } else { b };
                zoomed[index + zw as usize] = if fuzzy { choose_fuzzy(&mut random, a, b, c, d) } else { choose_mode(&mut random, a, b, c, d) };
                index += 1;
                a = b;
                c = d;
            }
        }
        crop(&zoomed, zw, x & 1, z & 1, w, h)
    }

    /// GenLayerIsland.func_35500_a: grow land into ocean and erode coasts.
    fn island(&self, x: i32, z: i32, w: i32, h: i32) -> Vec<i32> {
        let pw = w + 2;
        let parent = self.parent(x.wrapping_sub(1), z.wrapping_sub(1), pw, h + 2);
        let mut out = vec![0; (w * h) as usize];
        for dz in 0..h {
            for dx in 0..w {
                let nw = parent[at(dx, dz, pw)];
                let ne = parent[at(dx + 2, dz, pw)];
                let sw = parent[at(dx, dz + 2, pw)];
                let se = parent[at(dx + 2, dz + 2, pw)];
                let centre = parent[at(dx + 1, dz + 1, pw)];
                let mut random = self.random(dx.wrapping_add(x), dz.wrapping_add(z));
                let value;
                if centre != 0 || nw == 0 && ne == 0 && sw == 0 && se == 0 {
                    if centre > 0 && (nw == 0 || ne == 0 || sw == 0 || se == 0) {
                        if random.next_int(5) == 0 {
                            value = if centre == ICE_PLAINS { FROZEN_OCEAN } else { 0 };
                        } else {
                            value = centre;
                        }
                    } else {
                        value = centre;
                    }
                } else {
                    // Reservoir pick among the land corners: nextInt(1), nextInt(2), ... The
                    // bound grows only when a corner is land, and nextInt(1) still advances.
                    let mut bound = 1;
                    let mut pick = 1;
                    for corner in [nw, ne, sw, se] {
                        if corner != 0 {
                            let roll = random.next_int(bound);
                            bound += 1;
                            if roll == 0 {
                                pick = corner;
                            }
                        }
                    }
                    if random.next_int(3) == 0 {
                        value = pick;
                    } else if pick == ICE_PLAINS {
                        value = FROZEN_OCEAN;
                    } else {
                        value = 0;
                    }
                }
                out[at(dx, dz, w)] = value;
            }
        }
        out
    }

    /// GenLayerIsland.func_35500_a of Beta 1.8.1: a coast of land goes under one time in
    /// five, and a sea cell with land at a corner comes up one time in three.
    fn old_island(&self, x: i32, z: i32, w: i32, h: i32) -> Vec<i32> {
        let pw = w + 2;
        let parent = self.parent(x.wrapping_sub(1), z.wrapping_sub(1), pw, h + 2);
        let mut out = vec![0; (w * h) as usize];
        for dz in 0..h {
            for dx in 0..w {
                let corners = [(0, 0), (2, 0), (0, 2), (2, 2)].map(|(i, j)| parent[at(dx + i, dz + j, pw)]);
                let centre = parent[at(dx + 1, dz + 1, pw)];
                let mut random = self.random(dx.wrapping_add(x), dz.wrapping_add(z));
                out[at(dx, dz, w)] = if centre == 0 && corners != [0; 4] {
                    random.next_int(3) / 2
                } else if centre == 1 && corners != [1; 4] {
                    1 - random.next_int(5) / 4
                } else {
                    centre
                };
            }
        }
        out
    }

    /// GenLayerSnow.func_35500_a: one land cell in five becomes ice plains, the rest become 1.
    fn snow(&self, x: i32, z: i32, w: i32, h: i32) -> Vec<i32> {
        let pw = w + 2;
        let parent = self.parent(x.wrapping_sub(1), z.wrapping_sub(1), pw, h + 2);
        let mut out = vec![0; (w * h) as usize];
        for dz in 0..h {
            for dx in 0..w {
                let centre = parent[at(dx + 1, dz + 1, pw)];
                let mut random = self.random(dx.wrapping_add(x), dz.wrapping_add(z));
                out[at(dx, dz, w)] = if centre == 0 {
                    0
                } else if random.next_int(5) == 0 {
                    ICE_PLAINS
                } else {
                    1
                };
            }
        }
        out
    }

    /// GenLayerMushroomIsland.func_35500_a: one open-ocean cell in a hundred becomes mushroom island.
    fn mushroom(&self, x: i32, z: i32, w: i32, h: i32) -> Vec<i32> {
        let pw = w + 2;
        let parent = self.parent(x.wrapping_sub(1), z.wrapping_sub(1), pw, h + 2);
        let mut out = vec![0; (w * h) as usize];
        for dz in 0..h {
            for dx in 0..w {
                let nw = parent[at(dx, dz, pw)];
                let ne = parent[at(dx + 2, dz, pw)];
                let sw = parent[at(dx, dz + 2, pw)];
                let se = parent[at(dx + 2, dz + 2, pw)];
                let centre = parent[at(dx + 1, dz + 1, pw)];
                let mut random = self.random(dx.wrapping_add(x), dz.wrapping_add(z));
                // The draw happens only when all five cells are ocean (Java's && short-circuits).
                out[at(dx, dz, w)] = if centre == 0 && nw == 0 && ne == 0 && sw == 0 && se == 0 && random.next_int(100) == 0 {
                    MUSHROOM_ISLAND
                } else {
                    centre
                };
            }
        }
        out
    }

    /// GenLayerRiverInit.func_35500_a: land cells get a random 2 or 3, ocean stays 0.
    fn river_init(&self, x: i32, z: i32, w: i32, h: i32) -> Vec<i32> {
        let parent = self.parent(x, z, w, h);
        let mut out = vec![0; (w * h) as usize];
        for dz in 0..h {
            for dx in 0..w {
                let mut random = self.random(dx.wrapping_add(x), dz.wrapping_add(z));
                out[at(dx, dz, w)] = if parent[at(dx, dz, w)] > 0 { random.next_int(2) + 2 } else { 0 };
            }
        }
        out
    }

    /// GenLayerRiver.func_35500_a: river (7) wherever the cell touches a different value or
    /// ocean, -1 elsewhere.
    fn river(&self, x: i32, z: i32, w: i32, h: i32) -> Vec<i32> {
        let pw = w + 2;
        let parent = self.parent(x.wrapping_sub(1), z.wrapping_sub(1), pw, h + 2);
        let mut out = vec![0; (w * h) as usize];
        for dz in 0..h {
            for dx in 0..w {
                let west = parent[at(dx, dz + 1, pw)];
                let east = parent[at(dx + 2, dz + 1, pw)];
                let north = parent[at(dx + 1, dz, pw)];
                let south = parent[at(dx + 1, dz + 2, pw)];
                let centre = parent[at(dx + 1, dz + 1, pw)];
                out[at(dx, dz, w)] = if centre != 0 && west != 0 && east != 0 && north != 0 && south != 0 {
                    if centre == west && centre == north && centre == east && centre == south {
                        -1
                    } else {
                        RIVER
                    }
                } else {
                    RIVER
                };
            }
        }
        out
    }

    /// GenLayerSmooth.func_35500_a: remove single-cell noise.
    fn smooth(&self, x: i32, z: i32, w: i32, h: i32) -> Vec<i32> {
        let pw = w + 2;
        let parent = self.parent(x.wrapping_sub(1), z.wrapping_sub(1), pw, h + 2);
        let mut out = vec![0; (w * h) as usize];
        for dz in 0..h {
            for dx in 0..w {
                let west = parent[at(dx, dz + 1, pw)];
                let east = parent[at(dx + 2, dz + 1, pw)];
                let north = parent[at(dx + 1, dz, pw)];
                let south = parent[at(dx + 1, dz + 2, pw)];
                let mut centre = parent[at(dx + 1, dz + 1, pw)];
                if west == east && north == south {
                    let mut random = self.random(dx.wrapping_add(x), dz.wrapping_add(z));
                    centre = if random.next_int(2) == 0 { west } else { north };
                } else {
                    if west == east {
                        centre = west;
                    }
                    if north == south {
                        centre = north;
                    }
                }
                out[at(dx, dz, w)] = centre;
            }
        }
        out
    }

    /// GenLayerVillageLandscape.func_35500_a: turn land (1) into one of six biomes; any other
    /// land value that is not mushroom island becomes ice plains.
    fn landscape(&self, x: i32, z: i32, w: i32, h: i32) -> Vec<i32> {
        let parent = self.parent(x, z, w, h);
        let mut out = vec![0; (w * h) as usize];
        for dz in 0..h {
            for dx in 0..w {
                let mut random = self.random(dx.wrapping_add(x), dz.wrapping_add(z));
                let value = parent[at(dx, dz, w)];
                out[at(dx, dz, w)] = if value == 0 {
                    0
                } else if value == MUSHROOM_ISLAND {
                    value
                } else if value == 1 {
                    LAND_BIOMES[random.next_int(LAND_BIOMES.len() as i32) as usize]
                } else {
                    ICE_PLAINS
                };
            }
        }
        out
    }

    /// GenLayerVillageLandscape.func_35500_a of Beta 1.8.1.
    fn old_landscape(&self, x: i32, z: i32, w: i32, h: i32) -> Vec<i32> {
        let mut out = self.parent(x, z, w, h);
        for dz in 0..h {
            for dx in 0..w {
                let mut random = self.random(dx.wrapping_add(x), dz.wrapping_add(z));
                let value = &mut out[at(dx, dz, w)];
                *value = if *value > 0 {
                    LAND_BIOMES[random.next_int(LAND_BIOMES.len() as i32) as usize]
                } else {
                    0
                };
            }
        }
        out
    }

    /// GenLayerTemperature.func_35500_a and GenLayerDownfall.func_35500_a: each biome's
    /// temperature or rainfall in 16.16 fixed point.
    fn climate(&self, x: i32, z: i32, w: i32, h: i32, temperature: bool) -> Vec<i32> {
        self.parent(x, z, w, h).into_iter().map(|id| biome_climate(id, temperature)).collect()
    }

    /// GenLayerSmoothZoom.func_35500_a: double the resolution with random linear blends.
    fn smooth_zoom(&self, x: i32, z: i32, w: i32, h: i32) -> Vec<i32> {
        let px = x >> 1;
        let pz = z >> 1;
        let pw = (w >> 1) + 3;
        let ph = (h >> 1) + 3;
        let parent = self.parent(px, pz, pw, ph);
        let zw = pw << 1;
        let mut zoomed = vec![0; (pw * 2 * ph * 2) as usize];
        for j in 0..ph - 1 {
            let mut index = ((j << 1) * zw) as usize;
            let mut a = parent[at(0, j, pw)];
            let mut c = parent[at(0, j + 1, pw)];
            for i in 0..pw - 1 {
                let mut random = self.random(i.wrapping_add(px) << 1, j.wrapping_add(pz) << 1);
                let b = parent[at(i + 1, j, pw)];
                let d = parent[at(i + 1, j + 1, pw)];
                zoomed[index] = a;
                zoomed[index + zw as usize] = blend(a, c, &mut random);
                index += 1;
                zoomed[index] = blend(a, b, &mut random);
                let top = blend(a, b, &mut random);
                let bottom = blend(c, d, &mut random);
                zoomed[index + zw as usize] = blend(top, bottom, &mut random);
                index += 1;
                a = b;
                c = d;
            }
        }
        crop(&zoomed, zw, x & 1, z & 1, w, h)
    }

    /// GenLayerTemperatureMix.func_35500_a and GenLayerDownfallMix.func_35500_a: pull the zoomed
    /// climate towards the biome's own value by `1 / divisor` (int division, rounding to zero).
    #[allow(clippy::too_many_arguments)]
    fn climate_mix(&self, other: &Layer, x: i32, z: i32, w: i32, h: i32, temperature: bool, divisor: i32) -> Vec<i32> {
        let biomes = self.parent(x, z, w, h);
        let values = other.get(x, z, w, h);
        let mut out = vec![0; (w * h) as usize];
        for i in 0..(w * h) as usize {
            out[i] = values[i].wrapping_add(biome_climate(biomes[i], temperature).wrapping_sub(values[i]) / divisor);
        }
        out
    }

    /// GenLayerShore.func_35500_a: mushroom island cells next to ocean become mushroom shore.
    fn shore(&self, x: i32, z: i32, w: i32, h: i32) -> Vec<i32> {
        let pw = w + 2;
        let parent = self.parent(x.wrapping_sub(1), z.wrapping_sub(1), pw, h + 2);
        let mut out = vec![0; (w * h) as usize];
        for dz in 0..h {
            for dx in 0..w {
                // Java seeds the cell here (func_35499_a) but never draws.
                let centre = parent[at(dx + 1, dz + 1, pw)];
                out[at(dx, dz, w)] = if centre == MUSHROOM_ISLAND {
                    let north = parent[at(dx + 1, dz, pw)];
                    let east = parent[at(dx + 2, dz + 1, pw)];
                    let west = parent[at(dx, dz + 1, pw)];
                    let south = parent[at(dx + 1, dz + 2, pw)];
                    if north != OCEAN && east != OCEAN && west != OCEAN && south != OCEAN {
                        centre
                    } else {
                        MUSHROOM_SHORE
                    }
                } else {
                    centre
                };
            }
        }
        out
    }

    /// GenLayerRiverMix.func_35500_a: lay rivers over the biomes. Ocean keeps no river, ice
    /// plains get frozen river, mushroom biomes get mushroom shore.
    fn river_mix(&self, rivers: &Layer, x: i32, z: i32, w: i32, h: i32) -> Vec<i32> {
        let biomes = self.parent(x, z, w, h);
        let rivers = rivers.get(x, z, w, h);
        let mut out = vec![0; (w * h) as usize];
        for i in 0..(w * h) as usize {
            out[i] = if biomes[i] == OCEAN {
                biomes[i]
            } else if rivers[i] >= 0 {
                if biomes[i] == ICE_PLAINS {
                    FROZEN_RIVER
                } else if biomes[i] != MUSHROOM_ISLAND && biomes[i] != MUSHROOM_SHORE {
                    rivers[i]
                } else {
                    MUSHROOM_SHORE
                }
            } else {
                biomes[i]
            };
        }
        out
    }

    /// GenLayerZoomVoronoi.func_35500_a: zoom by four, giving each block the parent cell whose
    /// jittered centre is nearest.
    fn voronoi(&self, x: i32, z: i32, w: i32, h: i32) -> Vec<i32> {
        let x = x.wrapping_sub(2);
        let z = z.wrapping_sub(2);
        let px = x >> 2;
        let pz = z >> 2;
        let pw = (w >> 2) + 3;
        let ph = (h >> 2) + 3;
        let parent = self.parent(px, pz, pw, ph);
        let zw = pw << 2;
        let zh = ph << 2;
        let mut zoomed = vec![0; (zw * zh) as usize];
        for j in 0..ph - 1 {
            let mut a = parent[at(0, j, pw)];
            let mut c = parent[at(0, j + 1, pw)];
            for i in 0..pw - 1 {
                let spread: f64 = f64::from(4) * 0.9;
                let cx = i.wrapping_add(px);
                let cz = j.wrapping_add(pz);
                let mut random = self.random(cx << 2, cz << 2);
                let ax = (f64::from(random.next_int(1024)) / 1024.0 - 0.5) * spread;
                let az = (f64::from(random.next_int(1024)) / 1024.0 - 0.5) * spread;
                let mut random = self.random(cx.wrapping_add(1) << 2, cz << 2);
                let bx = (f64::from(random.next_int(1024)) / 1024.0 - 0.5) * spread + 4.0;
                let bz = (f64::from(random.next_int(1024)) / 1024.0 - 0.5) * spread;
                let mut random = self.random(cx << 2, cz.wrapping_add(1) << 2);
                let cx_ = (f64::from(random.next_int(1024)) / 1024.0 - 0.5) * spread;
                let cz_ = (f64::from(random.next_int(1024)) / 1024.0 - 0.5) * spread + 4.0;
                let mut random = self.random(cx.wrapping_add(1) << 2, cz.wrapping_add(1) << 2);
                let dx_ = (f64::from(random.next_int(1024)) / 1024.0 - 0.5) * spread + 4.0;
                let dz_ = (f64::from(random.next_int(1024)) / 1024.0 - 0.5) * spread + 4.0;
                let b = parent[at(i + 1, j, pw)];
                let d = parent[at(i + 1, j + 1, pw)];
                for row in 0..4 {
                    let mut index = (((j << 2) + row) * zw + (i << 2)) as usize;
                    let r = f64::from(row);
                    for column in 0..4 {
                        let col = f64::from(column);
                        let da = (r - az) * (r - az) + (col - ax) * (col - ax);
                        let db = (r - bz) * (r - bz) + (col - bx) * (col - bx);
                        let dc = (r - cz_) * (r - cz_) + (col - cx_) * (col - cx_);
                        let dd = (r - dz_) * (r - dz_) + (col - dx_) * (col - dx_);
                        zoomed[index] = if da < db && da < dc && da < dd {
                            a
                        } else if db < da && db < dc && db < dd {
                            b
                        } else if dc < da && dc < db && dc < dd {
                            c
                        } else {
                            d
                        };
                        index += 1;
                    }
                }
                a = b;
                c = d;
            }
        }
        crop(&zoomed, zw, x & 3, z & 3, w, h)
    }
}

/// BiomeGenBase.biomeList[id].func_35474_f() or func_35476_e().
fn biome_climate(id: i32, temperature: bool) -> i32 {
    let biome = &BIOMES[id as usize];
    if temperature {
        biome.temperature_int()
    } else {
        biome.rainfall_int()
    }
}

/// GenLayerSmoothZoom: `from + (to - from) * nextInt(256) / 256` in int arithmetic.
fn blend(from: i32, to: i32, random: &mut CellRandom) -> i32 {
    from.wrapping_add(to.wrapping_sub(from).wrapping_mul(random.next_int(256)) / 256)
}

/// GenLayerZoomFuzzy.choose(int, int, int, int): any of the four, uniformly.
fn choose_fuzzy(random: &mut CellRandom, a: i32, b: i32, c: i32, d: i32) -> i32 {
    match random.next_int(4) {
        0 => a,
        1 => b,
        2 => c,
        _ => d,
    }
}

/// GenLayerZoom.func_35514_b: the most common of the four, else a random one. Kept branch for
/// branch, including the three late branches that return `c` where `d` is the matching value.
fn choose_mode(random: &mut CellRandom, a: i32, b: i32, c: i32, d: i32) -> i32 {
    if b == c && c == d {
        b
    } else if a == b && a == c {
        a
    } else if a == b && a == d {
        a
    } else if a == c && a == d {
        a
    } else if a == b && c != d {
        a
    } else if a == c && b != d {
        a
    } else if a == d && b != c {
        a
    } else if b == a && c != d {
        b
    } else if b == c && a != d {
        b
    } else if b == d && a != c {
        b
    } else if c == a && b != d {
        c
    } else if c == b && a != d {
        c
    } else if c == d && a != b {
        c
    } else if d == a && b != c {
        c
    } else if d == b && a != c {
        c
    } else if d == c && a != b {
        c
    } else {
        match random.next_int(4) {
            0 => a,
            1 => b,
            2 => c,
            _ => d,
        }
    }
}

/// The `System.arraycopy` loop that ends every zoom layer: cut the `w` x `h` rectangle starting
/// at (off_x, off_z) out of an array `stride` wide.
fn crop(zoomed: &[i32], stride: i32, off_x: i32, off_z: i32, w: i32, h: i32) -> Vec<i32> {
    let mut out = Vec::with_capacity((w * h) as usize);
    for row in 0..h {
        let start = ((row + off_z) * stride + off_x) as usize;
        out.extend_from_slice(&zoomed[start..start + w as usize]);
    }
    out
}

/// Compile-time proof that `Layers` can be shared between threads.
#[allow(dead_code)]
fn assert_thread_safe() {
    fn check<T: Send + Sync>() {}
    check::<Layers>();
}
