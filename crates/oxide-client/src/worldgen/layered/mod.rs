//! Beta 1.8's terrain as Beta 1.9 pre6 (Release 1.0) has it: biomes from the GenLayer stack,
//! land whose height follows its biome, and the caves and ravines of that version. It is the
//! `layered` choice of `terrain.generator`; the `climate` one (`generation`) reads nothing
//! here.
//!
//! The parts are copies of ports that were checked value for value against the Java classes:
//! `layers` and `table` (WorldChunkManager, GenLayer, BiomeGenBase), `noise` and `terrain`
//! (ChunkProviderGenerate), `carvers` (MapGenCaves, MapGenRavine). `Land` is what Oxide puts
//! round them: one world's layers and noise, the biomes of the chunks lately asked for, and
//! the answers the rest of the client asks of a biome.
pub mod carvers;
pub mod decorate;
pub mod features;
pub mod layers;
pub mod noise;
pub mod table;
pub mod terrain;
pub mod trees;

use crate::{
    generation::Biome,
    rules::{TerrainKind, WorldGen},
};
use layers::Layers;
use std::sync::{Arc, Mutex};
use terrain::Terrain;

#[cfg(test)]
pub(crate) mod tests;

/// WorldChunkManager.loadBlockGeneratorData, func_40539_b and getRainfall for one chunk: the
/// biome id, temperature and rainfall of each of its columns, indexed `x + z * 16` as Java
/// has them (not `Chunk`'s `x * 16 + z`).
pub struct Columns {
    pub biomes: [u8; 256],
    pub temperature: [f32; 256],
    pub rainfall: [f32; 256],
}

/// The chunks whose columns are kept: a square of 64 by 64, each chunk in the place its
/// coordinates give it, so a chunk far off puts out one that is not needed any more.
const KEPT: i32 = 64;
/// The quarter-scale biomes the far land asks for are kept in squares of 64 cells (256
/// blocks), each with the two cells round it that initializeNoiseField reads.
const REGION: i32 = 64;
const REGION_WIDTH: i32 = REGION + 5;
/// As many squares of them: 16 by 16.
const REGIONS: i32 = 16;

type Slot<T> = Mutex<Option<((i32, i32), Arc<T>)>>;

/// One world's layered terrain: WorldChunkManager's layers and ChunkProviderGenerate's noise,
/// built from the seed as Java builds them. Neither draws from the other's random numbers:
/// the layers have their own generator, and the noise starts a `Random(seed)` of its own.
///
/// Every query takes `&self`: the workers that make chunks, the mesher and the weather all
/// ask at once.
pub struct Land {
    seed: i64,
    pub layers: Layers,
    pub terrain: Terrain,
    columns: Vec<Slot<Columns>>,
    regions: Vec<Slot<Vec<u8>>>,
}

impl std::fmt::Debug for Land {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Land")
            .field("seed", &self.seed)
            .finish_non_exhaustive()
    }
}

impl Land {
    /// The land of the world with `seed`, whose sea stands at the rules' level (World
    /// field_35470_e: 63).
    pub fn new(seed: i64, rules: &WorldGen) -> Self {
        let mut terrain = Terrain::with(seed, 128, rules.sea_level);
        if rules.generator == TerrainKind::Adventure {
            terrain.ocean_height = 0.5;
        }
        Self {
            seed,
            layers: Layers::of(rules.generator, seed),
            terrain,
            columns: (0..KEPT * KEPT).map(|_| Mutex::new(None)).collect(),
            regions: (0..REGIONS * REGIONS).map(|_| Mutex::new(None)).collect(),
        }
    }

    /// The biomes, temperatures and rainfall of the columns of chunk `(cx, cz)`. Java's
    /// BiomeCache keeps them by chunk as well; what is kept here is of no other shape.
    pub fn columns(&self, cx: i32, cz: i32) -> Arc<Columns> {
        let slot = &self.columns[((cx & (KEPT - 1)) * KEPT + (cz & (KEPT - 1))) as usize];
        if let Some((key, columns)) = &*slot.lock().unwrap_or_else(|e| e.into_inner())
            && *key == (cx, cz)
        {
            return columns.clone();
        }
        // Worked out with the slot free: two threads may both do it, and get the same.
        let (x, z) = (cx.wrapping_mul(16), cz.wrapping_mul(16));
        let mut columns = Columns {
            biomes: [0; 256],
            temperature: [0.; 256],
            rainfall: [0.; 256],
        };
        columns
            .biomes
            .copy_from_slice(&self.layers.biomes(x, z, 16, 16));
        columns
            .temperature
            .copy_from_slice(&self.layers.temperatures(x, z, 16, 16));
        columns
            .rainfall
            .copy_from_slice(&self.layers.rainfall(x, z, 16, 16));
        let columns = Arc::new(columns);
        *slot.lock().unwrap_or_else(|e| e.into_inner()) = Some(((cx, cz), columns.clone()));
        columns
    }

    /// WorldChunkManager.getBiomeGenAt: the biome id (BiomeGenBase.biomeID, `table::BIOMES`)
    /// of the column at block `(x, z)`.
    pub fn biome_at(&self, x: i32, z: i32) -> u8 {
        self.columns(x >> 4, z >> 4).biomes[((x & 15) + (z & 15) * 16) as usize]
    }

    /// WorldChunkManager.func_35554_b: the temperature of a column, at most 1.
    pub fn temperature_at(&self, x: i32, z: i32) -> f32 {
        self.columns(x >> 4, z >> 4).temperature[((x & 15) + (z & 15) * 16) as usize]
    }

    /// The temperature and rainfall of a column as `Climate::at` gives them: what
    /// ColorizerGrass and ColorizerFoliage are asked with (BiomeGenBase.getGrassColorAtYValue
    /// keeps both between 0 and 1).
    pub fn climate_at(&self, x: i32, z: i32) -> (f64, f64) {
        let columns = self.columns(x >> 4, z >> 4);
        let i = ((x & 15) + (z & 15) * 16) as usize;
        (
            f64::from(columns.temperature[i].clamp(0., 1.)),
            f64::from(columns.rainfall[i].clamp(0., 1.)),
        )
    }

    /// Whether snow settles and water freezes in a column, and what falls there is snow:
    /// World.func_40476_b and func_40478_r's `temperature > 0.15F` is no. BiomeGenBase's
    /// enableSnow is false for every biome of this version: the temperature alone decides, so
    /// a taiga is snowy only where the blended temperature dips.
    pub fn snows(&self, x: i32, z: i32) -> bool {
        layers::is_cold(self.temperature_at(x, z))
    }

    /// Whether rain falls in a column when the weather is wet: BiomeGenBase.enableRain (the
    /// desert has none) where it is not cold enough for snow.
    pub fn rains(&self, x: i32, z: i32) -> bool {
        let columns = self.columns(x >> 4, z >> 4);
        let i = ((x & 15) + (z & 15) * 16) as usize;
        table::biome(columns.biomes[i]).enable_rain && !layers::is_cold(columns.temperature[i])
    }

    /// ChunkProviderGenerate.provideChunk's blocks for chunk `(cx, cz)`: the terrain, the
    /// biomes' surfaces, then MapGenCaves and MapGenRavine where the rules have them. The
    /// structures of provideChunk only note where they start; they are built by populate.
    ///
    /// Blocks the world lacks (mycelium) come out as what `substitute` gives for them, after the
    /// carvers have read the real ids.
    pub fn blocks(&self, rules: &WorldGen, cx: i32, cz: i32) -> Vec<u8> {
        let quarter = self.layers.biomes_quarter(
            cx.wrapping_mul(4).wrapping_sub(2),
            cz.wrapping_mul(4).wrapping_sub(2),
            10,
            10,
        );
        let columns = self.columns(cx, cz);
        let mut blocks = self.terrain.chunk(
            rules,
            cx,
            cz,
            &quarter,
            &columns.biomes,
            &columns.temperature,
        );
        // getBiomeGenAt(x, z).topBlock: a carver asks it of this chunk's own columns alone.
        let top =
            |x: i32, z: i32| table::biome(columns.biomes[((x & 15) + (z & 15) * 16) as usize]).top_block;
        // Carvers draw from random numbers of their own: one left out moves nothing else.
        if rules.caves && rules.cave_frequency > 0 {
            carvers::caves(
                self.seed,
                cx,
                cz,
                &mut blocks,
                rules.cave_frequency,
                carvers::CAVE_RARITY,
                &top,
            );
        }
        if rules.ravines {
            carvers::ravines(
                self.seed,
                cx,
                cz,
                &mut blocks,
                rules.ravine_rarity.max(1),
                &top,
            );
        }
        for id in &mut blocks {
            // Mycelium, in a world that has it not.
            if *id > 96 && !rules.mycelium() {
                *id = crate::worldgen::substitute::block(*id, 0).0;
            }
        }
        blocks
    }

    /// The quarter-scale biomes (WorldChunkManager.func_35557_b) of the square of `REGION`
    /// cells whose least are `(rx, rz)` times `REGION`, from two cells before it to two after,
    /// `REGION_WIDTH` to a row.
    fn region(&self, rx: i32, rz: i32) -> Arc<Vec<u8>> {
        let slot = &self.regions[((rx & (REGIONS - 1)) * REGIONS + (rz & (REGIONS - 1))) as usize];
        if let Some((key, region)) = &*slot.lock().unwrap_or_else(|e| e.into_inner())
            && *key == (rx, rz)
        {
            return region.clone();
        }
        let region = Arc::new(self.layers.biomes_quarter(
            rx.wrapping_mul(REGION).wrapping_sub(2),
            rz.wrapping_mul(REGION).wrapping_sub(2),
            REGION_WIDTH,
            REGION_WIDTH,
        ));
        *slot.lock().unwrap_or_else(|e| e.into_inner()) = Some(((rx, rz), region.clone()));
        region
    }

    /// The quarter-scale biome of the cell `(gx, gz)`, which is the density grid's point of
    /// that number: the biome generateTerrain shapes the land by there.
    pub fn quarter_at(&self, gx: i32, gz: i32) -> u8 {
        let region = self.region(gx.div_euclid(REGION), gz.div_euclid(REGION));
        region[(gx.rem_euclid(REGION) + 2 + (gz.rem_euclid(REGION) + 2) * REGION_WIDTH) as usize]
    }

    /// How high the land stands at one point of the density grid, which is every fourth
    /// block: `Generator::grid_height` for this terrain. It is initializeNoiseField's own
    /// column of 17 densities there, and the height at which they turn from stone to air;
    /// caves, the surface's blocks and everything populate adds are left out.
    pub fn grid_height(&self, gx: i32, gz: i32) -> f32 {
        // The five by five cells round the point, in the six by six initializeNoiseField asks
        // for (its last row and column are not read).
        let region = self.region(gx.div_euclid(REGION), gz.div_euclid(REGION));
        let (lx, lz) = (gx.rem_euclid(REGION), gz.rem_euclid(REGION));
        let mut quarter = [0u8; 36];
        for dz in 0..5 {
            for dx in 0..5 {
                quarter[(dx + dz * 6) as usize] =
                    region[(lx + dx + (lz + dz) * REGION_WIDTH) as usize];
            }
        }
        let density = self.terrain.noise_field(gx, 0, gz, 1, 17, 1, &quarter);
        // The highest place the density turns positive, between two of the grid's levels,
        // which are 8 blocks apart.
        let mut above = density[16];
        if above > 0. {
            return 128.;
        }
        for j in (0..16).rev() {
            let here = density[j];
            if here > 0. {
                return ((j as f64 + here / (here - above)) * 8.) as f32;
            }
            above = here;
        }
        0.
    }
}

/// BiomeGenBase.biomeName of a biome of this terrain.
pub fn name(id: u8) -> &'static str {
    table::BIOMES.get(usize::from(id)).map_or("", |biome| biome.name)
}

/// The Beta 1.7.3 biome that stands for one of this terrain's sixteen where the client asks
/// in Beta's terms: the biome lists of `rules::Mobs`, and the far land's tree cover. It is the
/// nearest in what grows and lives there, not in snow: whether a column is snowy is
/// `Land::snows`, by its temperature.
///
/// - Ocean, River and both Mushroom Islands are Plains: grass, no trees, and no wolves.
/// - Plains, Desert, Forest, Taiga and Swampland are their namesakes (wolves are Forest and
///   Taiga's in both versions).
/// - Extreme Hills is Shrubland: grassy, few trees, no wolves.
/// - FrozenOcean, FrozenRiver, Ice Plains and Ice Mountains are Tundra.
/// - Hell and Sky, which the Overworld's layers never give, are Plains.
pub fn beta(id: u8) -> Biome {
    match id {
        2 => Biome::Desert,
        3 => Biome::Shrubland,
        4 => Biome::Forest,
        5 => Biome::Taiga,
        6 => Biome::Swampland,
        10..=13 => Biome::Tundra,
        _ => Biome::Plains,
    }
}
