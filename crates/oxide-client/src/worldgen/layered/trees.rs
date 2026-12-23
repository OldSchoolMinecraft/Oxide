//! The trees of Beta 1.9 pre6's decorator. WorldGenTrees, WorldGenForest, WorldGenTaiga1,
//! WorldGenTaiga2 and WorldGenBigTree are Beta 1.7.3's unchanged, and are `decoration`'s;
//! WorldGenSwamp is new, and is a copy of the port that was checked against the Java classes:
//! the order of every draw and expression is the port's. WorldGenBigMushroom is
//! `worldgen::big_mushroom`.
use super::{
    features::{HEIGHT, VINE, id, int, set},
    table::TreeKind,
};
use crate::{
    block,
    block_update::{Blocks, Level, opaque, water},
    decoration::Tree,
    rules::WorldGen,
};
use glam::IVec3;

/// One tree of the kind the biome picked, as BiomeDecorator.decorate_do calls it:
/// func_517_a(1, 1, 1) first (it only matters to the big tree), then generate. A kind the
/// world's rules leave out grows as the small oak, asked after the picking as `Tree::allowed`
/// has it.
///
/// Java's biome keeps ONE WorldGenBigTree whose heightLimit is drawn by its first tree after
/// the game starts and kept (and lowered for good by a tree cut short), so there the same
/// seed grows different big trees by what was generated earlier in the session. Here each
/// big tree draws its own, as Beta 1.7.3's does: what is generated follows from the seed and
/// the rules alone.
pub(super) fn decorator_tree<L: Level>(w: &mut Blocks<L>, rules: &WorldGen, x: i32, y: i32, z: i32, kind: TreeKind) -> bool {
    let tree = match kind {
        TreeKind::Trees => Tree::Oak,
        TreeKind::Forest => Tree::Birch,
        TreeKind::Taiga1 => Tree::Pine,
        TreeKind::Taiga2 => Tree::Spruce,
        // WorldGenBigTree.leafDistanceLimit after func_517_a(1, 1, 1).
        TreeKind::BigTree => Tree::Big(5),
        TreeKind::Swamp => return swamp_tree(w, x, y, z, rules.vines),
    };
    w.tree(tree.allowed(rules), IVec3::new(x, y, z))
}

/// The soil test the small trees share: grass or dirt below and room under the height limit.
fn soil<L: Level>(w: &mut Blocks<L>, x: i32, y: i32, z: i32, height: i32) -> bool {
    let below = id(w, x, y - 1, z);
    (below == block::GRASS || below == block::DIRT) && y < HEIGHT - height - 1
}
fn leaf<L: Level>(w: &mut Blocks<L>, x: i32, y: i32, z: i32, meta: u8) {
    if !opaque(id(w, x, y, z)) {
        set(w, x, y, z, block::LEAVES, meta);
    }
}

/// WorldGenSwamp.func_35265_a: a vine with the given metadata and up to four more below it
/// through air.
fn vines<L: Level>(w: &mut Blocks<L>, x: i32, mut y: i32, z: i32, meta: u8) {
    set(w, x, y, z, VINE, meta);
    let mut left = 4;
    loop {
        y -= 1;
        if id(w, x, y, z) != 0 || left <= 0 {
            return;
        }
        set(w, x, y, z, VINE, meta);
        left -= 1;
    }
}

/// WorldGenSwamp.generate (new in 1.8): an oak 5 to 8 tall with a wide crown, which sinks through
/// water to the bed first and hangs vines (metadata 8, 2, 1, 4 for -x, +x, -z, +z of a leaf).
/// In a world without vines (`vines` off) none is hung, and each one's draw is made.
pub(crate) fn swamp_tree<L: Level>(w: &mut Blocks<L>, x: i32, y: i32, z: i32, vines_grow: bool) -> bool {
    let height = int(w, 4) + 5;
    let mut y = y;
    while water(id(w, x, y - 1, z)) {
        y -= 1;
    }
    if !(y >= 1 && y + height + 1 <= HEIGHT) {
        return false;
    }
    for by in y..=y + 1 + height {
        let mut r = 1;
        if by == y {
            r = 0;
        }
        if by >= y + 1 + height - 2 {
            r = 3;
        }
        for bx in x - r..=x + r {
            for bz in z - r..=z + r {
                if !(0..HEIGHT).contains(&by) {
                    return false;
                }
                let b = id(w, bx, by, bz);
                if b != 0 && b != block::LEAVES {
                    if b != block::WATER_STILL && b != block::WATER_MOVING {
                        return false;
                    } else if by > y {
                        return false;
                    }
                }
            }
        }
    }
    if !soil(w, x, y, z, height) {
        return false;
    }
    set(w, x, y - 1, z, block::DIRT, 0);
    for by in y - 3 + height..=y + height {
        let dy = by - (y + height);
        let r = 2 - dy / 2;
        for bx in x - r..=x + r {
            let dx = bx - x;
            for bz in z - r..=z + r {
                let dz = bz - z;
                if dx.abs() != r || dz.abs() != r || int(w, 2) != 0 && dy != 0 {
                    leaf(w, bx, by, bz, 0);
                }
            }
        }
    }
    for dy in 0..height {
        let b = id(w, x, y + dy, z);
        if b == 0 || b == block::LEAVES || b == block::WATER_MOVING || b == block::WATER_STILL {
            set(w, x, y + dy, z, block::LOG, 0);
        }
    }
    for by in y - 3 + height..=y + height {
        let dy = by - (y + height);
        let r = 2 - dy / 2;
        for bx in x - r..=x + r {
            for bz in z - r..=z + r {
                if id(w, bx, by, bz) == block::LEAVES {
                    if int(w, 4) == 0 && vines_grow && id(w, bx - 1, by, bz) == 0 {
                        vines(w, bx - 1, by, bz, 8);
                    }
                    if int(w, 4) == 0 && vines_grow && id(w, bx + 1, by, bz) == 0 {
                        vines(w, bx + 1, by, bz, 2);
                    }
                    if int(w, 4) == 0 && vines_grow && id(w, bx, by, bz - 1) == 0 {
                        vines(w, bx, by, bz - 1, 1);
                    }
                    if int(w, 4) == 0 && vines_grow && id(w, bx, by, bz + 1) == 0 {
                        vines(w, bx, by, bz + 1, 4);
                    }
                }
            }
        }
    }
    true
}

/// `swamp_tree` with its vines, as the test of it against Java calls it.
#[cfg(test)]
pub(super) fn swamp<L: Level>(w: &mut Blocks<L>, x: i32, y: i32, z: i32) -> bool {
    swamp_tree(w, x, y, z, true)
}
