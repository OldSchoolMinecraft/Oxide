//! The trees of Beta 1.9 pre6's decorator. WorldGenTrees, WorldGenForest, WorldGenTaiga1,
//! WorldGenTaiga2 and WorldGenBigTree are Beta 1.7.3's unchanged, and are `decoration`'s;
//! WorldGenSwamp and WorldGenBigMushroom are new, and are copies of the port that was checked
//! against the Java classes: the order of every draw and expression is the port's.
use super::{
    features::{HEIGHT, MUSHROOM_CAP_BROWN, MYCELIUM, VINE, id, int, placed, set},
    table::TreeKind,
};
use crate::{
    block,
    block_update::{Blocks, Level, liquid, opaque, water},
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
        TreeKind::Swamp => return swamp(w, x, y, z),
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
/// While Oxide has no vines none is hung, and each one's draw is made.
pub(super) fn swamp<L: Level>(w: &mut Blocks<L>, x: i32, y: i32, z: i32) -> bool {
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
                    if int(w, 4) == 0 && id(w, bx - 1, by, bz) == 0 {
                        vines(w, bx - 1, by, bz, 8);
                    }
                    if int(w, 4) == 0 && id(w, bx + 1, by, bz) == 0 {
                        vines(w, bx + 1, by, bz, 2);
                    }
                    if int(w, 4) == 0 && id(w, bx, by, bz - 1) == 0 {
                        vines(w, bx, by, bz - 1, 1);
                    }
                    if int(w, 4) == 0 && id(w, bx, by, bz + 1) == 0 {
                        vines(w, bx, by, bz + 1, 4);
                    }
                }
            }
        }
    }
    true
}

/// The clearance loop of the huge mushroom: every block within `reach(y)` of the stem, from the
/// base to one above the top, must be air or leaves and inside the world.
fn clear<L: Level>(w: &mut Blocks<L>, x: i32, y: i32, z: i32, height: i32, reach: impl Fn(i32) -> i32) -> bool {
    for by in y..=y + 1 + height {
        let r = reach(by);
        for bx in x - r..=x + r {
            for bz in z - r..=z + r {
                if !(0..HEIGHT).contains(&by) {
                    return false;
                }
                let b = id(w, bx, by, bz);
                if b != 0 && b != block::LEAVES {
                    return false;
                }
            }
        }
    }
    true
}

/// Material.getIsGroundCover (air, liquids, fire, snow layer, vine).
fn ground_cover(block_id: u8) -> bool {
    matches!(block_id, block::AIR | block::FIRE | block::SNOW | VINE) || liquid(block_id)
}

/// WorldGenBigMushroom.generate (new in 1.8), for `new WorldGenBigMushroom(kind)`; `kind` -1 is
/// the no-argument constructor (the decorator's), which draws the kind: 0 brown (block 99), 1 red
/// (block 100). The draw is made either way. Cap metadata 1 to 9 is the cap piece by position
/// (5 the top centre), 10 the stem. Pieces that would get metadata 0 (the inside) are never
/// placed: Java's test `y >= y + height - 1` is always false.
///
/// While Oxide has no huge mushroom blocks none is grown, and its soil is left as it was: the
/// two draws are all the generator makes, and they are made.
pub(super) fn big_mushroom<L: Level>(w: &mut Blocks<L>, x: i32, y: i32, z: i32, kind: i32) -> bool {
    let mut kind_drawn = int(w, 2);
    if kind >= 0 {
        kind_drawn = kind;
    }
    let kind = kind_drawn;
    let height = int(w, 3) + 4;
    let cap = MUSHROOM_CAP_BROWN + kind as u8;
    if placed(cap, 5).is_none() {
        return false;
    }
    if !(y >= 1 && y + height + 1 <= HEIGHT) {
        return false;
    }
    if !clear(w, x, y, z, height, |by| if by == y { 0 } else { 3 }) {
        return false;
    }
    let below = id(w, x, y - 1, z);
    if below != block::DIRT && below != block::GRASS && below != MYCELIUM {
        return false;
    }
    // Block.mushroomBrown.canPlaceBlockAt: BlockFlower's, air or ground cover here on an opaque cube.
    if !(ground_cover(id(w, x, y, z)) && opaque(below)) {
        return false;
    }
    set(w, x, y - 1, z, block::DIRT, 0);
    let top = y + height;
    let first = if kind == 1 { top - 3 } else { top };
    for by in first..=top {
        let mut r = 1;
        if by < top {
            r += 1;
        }
        if kind == 0 {
            r = 3;
        }
        for bx in x - r..=x + r {
            for bz in z - r..=z + r {
                let mut m = 5;
                if bx == x - r {
                    m -= 1;
                }
                if bx == x + r {
                    m += 1;
                }
                if bz == z - r {
                    m -= 3;
                }
                if bz == z + r {
                    m += 3;
                }
                if kind == 0 || by < top {
                    if (bx == x - r || bx == x + r) && (bz == z - r || bz == z + r) {
                        continue;
                    }
                    if bx == x - (r - 1) && bz == z - r {
                        m = 1;
                    }
                    if bx == x - r && bz == z - (r - 1) {
                        m = 1;
                    }
                    if bx == x + (r - 1) && bz == z - r {
                        m = 3;
                    }
                    if bx == x + r && bz == z - (r - 1) {
                        m = 3;
                    }
                    if bx == x - (r - 1) && bz == z + r {
                        m = 7;
                    }
                    if bx == x - r && bz == z + (r - 1) {
                        m = 7;
                    }
                    if bx == x + (r - 1) && bz == z + r {
                        m = 9;
                    }
                    if bx == x + r && bz == z + (r - 1) {
                        m = 9;
                    }
                }
                if m == 5 && by < top {
                    m = 0;
                }
                if m != 0 && !opaque(id(w, bx, by, bz)) {
                    set(w, bx, by, bz, cap, m as u8);
                }
            }
        }
    }
    for dy in 0..height {
        if !opaque(id(w, x, y + dy, z)) {
            set(w, x, y + dy, z, cap, 10);
        }
    }
    true
}
