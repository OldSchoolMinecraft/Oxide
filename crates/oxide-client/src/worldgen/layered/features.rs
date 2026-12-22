//! The WorldGen* classes of Beta 1.9 pre6 that are not Beta 1.7.3's, and World's checks that
//! its populate asks: WorldGenSand, WorldGenClay (a disc now), WorldGenLakes (which freezes),
//! MapGenWaterlily, and the snow and ice of the precipitation height. They are copies of the
//! port that was checked against the Java classes, written onto `Blocks`; the order of every
//! draw and expression is the port's. What Beta 1.7.3 already has unchanged (flowers, tall
//! grass, dead bushes, reeds, cacti, pumpkins, springs, dungeons, ore veins) is `decoration`'s.
//!
//! A block Oxide lacks goes through `substitute`, and one it gives air for is not placed: its
//! draws are made all the same.
use super::Land;
use crate::{
    block,
    block_update::{Blocks, Level, in_height, key, lava, liquid, solid, water},
    worldgen::substitute,
};
use glam::IVec3;

/// Block.vine.
pub(super) const VINE: u8 = 106;
/// Block.field_40199_bz (BlockMycelium).
pub(super) const MYCELIUM: u8 = 110;
/// Block.field_40200_bA (BlockLilyPad).
pub(super) const LILY_PAD: u8 = 111;
/// Block.mushroomCapBrown; Block.mushroomCapRed is the next.
pub(super) const MUSHROOM_CAP_BROWN: u8 = 99;

/// World.field_35472_c: the world height.
pub(super) const HEIGHT: i32 = 128;

/// World.getBlockId: 0 outside the world.
pub(super) fn id<L: Level>(w: &mut Blocks<L>, x: i32, y: i32, z: i32) -> u8 {
    w.id(IVec3::new(x, y, z))
}
/// World.isAirBlock.
pub(super) fn air<L: Level>(w: &mut Blocks<L>, x: i32, y: i32, z: i32) -> bool {
    id(w, x, y, z) == 0
}
#[cfg(test)]
thread_local! {
    /// A test has Beta 1.9 pre6's own blocks written, to compare what is made with Java's.
    pub(super) static UNSWAPPED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// What Oxide places for a block of Beta 1.9 pre6, or None for one it leaves out.
pub(super) fn placed(block_id: u8, meta: u8) -> Option<(u8, u8)> {
    #[cfg(test)]
    if UNSWAPPED.get() {
        return Some((block_id, meta));
    }
    // Beta 1.7.3's blocks end at 96; the ids above are a mod's, or not Oxide's yet.
    if block_id <= 96 {
        return Some((block_id, meta));
    }
    let (block_id, meta) = substitute::block(block_id, meta);
    (block_id != block::AIR).then_some((block_id, meta))
}
/// World.setBlockAndMetadata (and setBlock, with metadata 0): nothing outside the world.
pub(super) fn set<L: Level>(w: &mut Blocks<L>, x: i32, y: i32, z: i32, block_id: u8, meta: u8) {
    if let Some((block_id, meta)) = placed(block_id, meta) {
        w.set_with_meta(IVec3::new(x, y, z), block_id, meta);
    }
}
/// Random.nextInt of populate's random.
pub(super) fn int<L: Level>(w: &mut Blocks<L>, bound: i32) -> i32 {
    w.int(bound as u32)
}

/// World.getTopSolidOrLiquidBlock: one above the highest block whose material blocks movement
/// and is not leaves, looking down to y 1; -1 when there is none. Despite the name, liquids do
/// not count.
pub(super) fn top_solid_block<L: Level>(w: &mut Blocks<L>, x: i32, z: i32) -> i32 {
    // The column's ids from one chunk lookup, not one a block.
    let column = w.level.chunk(key(IVec3::new(x, 0, z))).column(x, z);
    let mut y = HEIGHT - 1;
    while y > 0 {
        let b = column[y as usize];
        if b != 0 && solid(b) && b != block::LEAVES {
            return y + 1;
        }
        y -= 1;
    }
    -1
}

/// World.getSavedLightValue(EnumSkyBlock.Block) inside the world.
fn saved_block_light<L: Level>(w: &mut Blocks<L>, p: IVec3) -> u8 {
    if !w.level.loaded(key(p)) {
        return 0;
    }
    w.level.chunk(key(p)).get_block_light(p)
}

/// World.func_40471_p (func_40476_b with `false`): whether the water here freezes. Cold column
/// (temperature at most 0.15), block light below 10, a water block (8 or 9) with metadata 0.
pub(super) fn can_freeze<L: Level>(w: &mut Blocks<L>, land: &Land, x: i32, y: i32, z: i32) -> bool {
    if land.temperature_at(x, z) > 0.15f32 {
        return false;
    }
    let p = IVec3::new(x, y, z);
    if in_height(p) && saved_block_light(w, p) < 10 {
        let (b, m) = w.level.chunk(key(p)).get_block(p);
        if (b == block::WATER_STILL || b == block::WATER_MOVING) && m == 0 {
            return true;
        }
    }
    false
}
/// World.func_40478_r: whether a snow layer may form here. Cold column, block light below 10,
/// air here, BlockSnow.canPlaceBlockAt (the block below is an opaque cube and its material
/// blocks movement), and the block below is not ice. Leaves are opaque cubes here whatever
/// the graphics are set to (Java's Fast, and its server's): what is generated follows from
/// the seed and the rules alone.
pub(super) fn can_snow<L: Level>(w: &mut Blocks<L>, land: &Land, x: i32, y: i32, z: i32) -> bool {
    if land.temperature_at(x, z) > 0.15f32 {
        return false;
    }
    let p = IVec3::new(x, y, z);
    if in_height(p) && saved_block_light(w, p) < 10 {
        let below = id(w, x, y - 1, z);
        let here = id(w, x, y, z);
        let can_place = below != 0 && crate::block_update::opaque(below) && solid(below);
        if here == 0 && can_place && below != 0 && below != block::ICE && solid(below) {
            return true;
        }
    }
    false
}

/// The last loop of ChunkProviderGenerate.populate: over the 16x16 columns at `chunk * 16 + 8`,
/// freeze the top water block and lay snow at the precipitation height, in cold columns. Ice is
/// tested first, so no snow lands on the ice just made.
pub(super) fn snow_and_ice<L: Level>(w: &mut Blocks<L>, land: &Land, chunk_x: i32, chunk_z: i32) {
    let x0 = chunk_x * 16 + 8;
    let z0 = chunk_z * 16 + 8;
    for dx in 0..16 {
        for dz in 0..16 {
            let (x, z) = (x0 + dx, z0 + dz);
            // Both checks ask the temperature first, and nothing else here changes anything.
            if land.temperature_at(x, z) > 0.15f32 {
                continue;
            }
            // World.func_35461_e, the precipitation height: one above the highest block that
            // blocks movement or is liquid, which is Beta 1.7.3's findTopSolidBlock.
            let y = w.top_solid(x, z);
            if can_freeze(w, land, x, y - 1, z) {
                w.set_notify(IVec3::new(x, y - 1, z), block::ICE);
            }
            if can_snow(w, land, x, y, z) {
                w.set_notify(IVec3::new(x, y, z), block::SNOW);
            }
        }
    }
}

/// WorldGenSand.generate, for `new WorldGenSand(size, block_id)`: a disc of radius
/// `nextInt(size - 2) + 2`, five blocks tall around `y`, replacing dirt and grass. Nothing (and no
/// draw) unless the start is water. The decorator only ever uses `(7, sand)`; `(6, gravel)`
/// (gravelAsSandGen) is constructed but never called. With `write` off the disc looks for the
/// water and draws all the same, and places nothing.
pub(super) fn sand<L: Level>(w: &mut Blocks<L>, x: i32, y: i32, z: i32, size: i32, block_id: u8, write: bool) -> bool {
    disc(w, x, y, z, size, 2, block_id, block::GRASS, write)
}

/// WorldGenClay.generate, for `new WorldGenClay(size)`: as the sand disc, but three blocks tall
/// and replacing dirt and clay. Beta 1.7.3's clay was an ore-like vein replacing sand.
pub(super) fn clay<L: Level>(w: &mut Blocks<L>, x: i32, y: i32, z: i32, size: i32, write: bool) -> bool {
    disc(w, x, y, z, size, 1, block::CLAY, block::CLAY, write)
}

/// The shared body of WorldGenSand.generate and WorldGenClay.generate.
#[allow(clippy::too_many_arguments)]
fn disc<L: Level>(w: &mut Blocks<L>, x: i32, y: i32, z: i32, size: i32, half_height: i32, block_id: u8, also_replaces: u8, write: bool) -> bool {
    if !water(id(w, x, y, z)) {
        return false;
    }
    let r = int(w, size - 2) + 2;
    if !write {
        return true;
    }
    for bx in x - r..=x + r {
        for bz in z - r..=z + r {
            let (dx, dz) = (bx - x, bz - z);
            if dx * dx + dz * dz <= r * r {
                for by in y - half_height..=y + half_height {
                    let b = id(w, bx, by, bz);
                    if b == block::DIRT || b == also_replaces {
                        set(w, bx, by, bz, block_id, 0);
                    }
                }
            }
        }
    }
    true
}

/// `x + nextInt(n) - nextInt(n)`.
fn spread<L: Level>(w: &mut Blocks<L>, centre: i32, n: i32) -> i32 {
    let a = int(w, n);
    centre + a - int(w, n)
}
/// The `(8, 4, 8)` scatter most plant generators draw, in x, y, z order.
fn scatter<L: Level>(w: &mut Blocks<L>, x: i32, y: i32, z: i32) -> (i32, i32, i32) {
    let bx = spread(w, x, 8);
    let by = spread(w, y, 4);
    let bz = spread(w, z, 8);
    (bx, by, bz)
}

/// MapGenWaterlily.generate (the lily pad generator, despite the class name): 10 tries.
/// BlockLilyPad.canPlaceBlockAt: water (8 or 9, any metadata) below and the column's biome is
/// Swampland (id 6). While Oxide has no lily pad the tries are drawn and nothing is asked of
/// the world.
pub(super) fn waterlily<L: Level>(w: &mut Blocks<L>, land: &Land, x: i32, y: i32, z: i32) -> bool {
    let grows = placed(LILY_PAD, 0).is_some();
    for _ in 0..10 {
        let (bx, by, bz) = scatter(w, x, y, z);
        if grows && air(w, bx, by, bz) {
            let below = id(w, bx, by - 1, bz);
            if (below == block::WATER_MOVING || below == block::WATER_STILL) && land.biome_at(bx, bz) == 6 {
                set(w, bx, by, bz, LILY_PAD, 0);
            }
        }
    }
    true
}

/// WorldGenLakes.generate, for `new WorldGenLakes(liquid)` (9 or 11). Against Beta 1.7.3: dirt
/// that the lake uncovers turns to mycelium where the column's biome has a mycelium top block,
/// and a water lake freezes over (ice at the lake's surface layer) in cold columns, which
/// `freezes` (the rules' snow and ice) allows.
pub(super) fn lake<L: Level>(w: &mut Blocks<L>, land: &Land, x: i32, y: i32, z: i32, liquid_id: u8, freezes: bool) -> bool {
    let x = x - 8;
    let z = z - 8;
    let mut y = y;
    while y > 0 && air(w, x, y, z) {
        y -= 1;
    }
    y -= 4;
    let mut shape = [false; 2048];
    let blobs = int(w, 4) + 4;
    for _ in 0..blobs {
        let rand = &mut w.random;
        let sx = rand.double() * 6. + 3.;
        let sy = rand.double() * 4. + 2.;
        let sz = rand.double() * 6. + 3.;
        let cx = rand.double() * (16. - sx - 2.) + 1. + sx / 2.;
        let cy = rand.double() * (8. - sy - 4.) + 2. + sy / 2.;
        let cz = rand.double() * (16. - sz - 2.) + 1. + sz / 2.;
        for i in 1..15 {
            for k in 1..15 {
                for j in 1..7 {
                    let nx = (f64::from(i) - cx) / (sx / 2.);
                    let ny = (f64::from(j) - cy) / (sy / 2.);
                    let nz = (f64::from(k) - cz) / (sz / 2.);
                    if nx * nx + ny * ny + nz * nz < 1. {
                        shape[((i * 16 + k) * 8 + j) as usize] = true;
                    }
                }
            }
        }
    }
    let filled = |i: i32, k: i32, j: i32| shape[((i * 16 + k) * 8 + j) as usize];
    let edge = |i: i32, k: i32, j: i32| {
        !filled(i, k, j)
            && (i < 15 && filled(i + 1, k, j)
                || i > 0 && filled(i - 1, k, j)
                || k < 15 && filled(i, k + 1, j)
                || k > 0 && filled(i, k - 1, j)
                || j < 7 && filled(i, k, j + 1)
                || j > 0 && filled(i, k, j - 1))
    };
    for i in 0..16 {
        for k in 0..16 {
            for j in 0..8 {
                if edge(i, k, j) {
                    let b = id(w, x + i, y + j, z + k);
                    if j >= 4 && liquid(b) {
                        return false;
                    }
                    if j < 4 && !solid(b) && b != liquid_id {
                        return false;
                    }
                }
            }
        }
    }
    for i in 0..16 {
        for k in 0..16 {
            for j in 0..8 {
                if filled(i, k, j) {
                    set(w, x + i, y + j, z + k, if j >= 4 { 0 } else { liquid_id }, 0);
                }
            }
        }
    }
    for i in 0..16 {
        for k in 0..16 {
            for j in 4..8 {
                if filled(i, k, j)
                    && id(w, x + i, y + j - 1, z + k) == block::DIRT
                    && w.saved_sky(IVec3::new(x + i, y + j, z + k)) > 0
                {
                    let top = super::table::biome(land.biome_at(x + i, z + k)).top_block;
                    let soil = if top == MYCELIUM { MYCELIUM } else { block::GRASS };
                    set(w, x + i, y + j - 1, z + k, soil, 0);
                }
            }
        }
    }
    if lava(liquid_id) {
        for i in 0..16 {
            for k in 0..16 {
                for j in 0..8 {
                    if edge(i, k, j)
                        && (j < 4 || int(w, 2) != 0)
                        && solid(id(w, x + i, y + j, z + k))
                    {
                        set(w, x + i, y + j, z + k, block::STONE, 0);
                    }
                }
            }
        }
    }
    if water(liquid_id) && freezes {
        for i in 0..16 {
            for k in 0..16 {
                if can_freeze(w, land, x + i, y + 4, z + k) {
                    set(w, x + i, y + 4, z + k, block::ICE, 0);
                }
            }
        }
    }
    true
}
