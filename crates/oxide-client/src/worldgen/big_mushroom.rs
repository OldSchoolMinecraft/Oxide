//! WorldGenBigMushroom of Release 1.0: the huge brown and red mushrooms, which the decorator
//! grows on mushroom islands and bone meal grows from a small one. The order of every draw is
//! Java's, and there are two: the kind and the height.
use crate::{
    biome::JavaRandom,
    block,
    block_update::{Blocks, Level, liquid, opaque},
    late,
};
use glam::IVec3;

/// World.field_35472_c: the world's height.
const HEIGHT: i32 = 128;

/// WorldGenBigMushroom.generate at `at`, the place of the stem's foot: whether it grew. `kind` is
/// 0 for the brown and 1 for the red, or `None` for the decorator's, which draws it; the draw is
/// made either way. Metadata 1 to 9 is the cap's piece by its place (5 the top's middle), 10 the
/// stem. The pieces inside the cap are never placed: Java's test for them, `y >= y + height - 1`,
/// is always false.
///
/// Whether the world has the blocks is the caller's to know.
pub fn grow(level: &mut impl Level, random: &mut JavaRandom, at: IVec3, kind: Option<u8>) -> bool {
    let drawn = random.int(2) as u8;
    let kind = kind.unwrap_or(drawn).min(1);
    let height = random.int(3) as i32 + 4;
    // Nothing below draws.
    let mut w = Blocks::new(level, JavaRandom::new(0), JavaRandom::new(0));
    let w = &mut w;
    let (x, y, z) = (at.x, at.y, at.z);
    let cap = late::BROWN_CAP + kind;
    if !(y >= 1 && y + height + 1 <= HEIGHT) {
        return false;
    }
    if !clear(w, x, y, z, height, |by| if by == y { 0 } else { 3 }) {
        return false;
    }
    let below = id(w, x, y - 1, z);
    if below != block::DIRT && below != block::GRASS && below != late::MYCELIUM {
        return false;
    }
    // Block.mushroomBrown.canPlaceBlockAt: BlockFlower's, air or ground cover here on an opaque
    // cube, which all three are.
    if !ground_cover(id(w, x, y, z)) {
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

fn id<L: Level>(w: &mut Blocks<L>, x: i32, y: i32, z: i32) -> u8 {
    w.id(IVec3::new(x, y, z))
}

fn set<L: Level>(w: &mut Blocks<L>, x: i32, y: i32, z: i32, id: u8, meta: u8) {
    w.set_with_meta(IVec3::new(x, y, z), id, meta);
}

/// Material.getIsGroundCover: air, liquids, fire, a layer of snow, vines.
fn ground_cover(id: u8) -> bool {
    matches!(id, block::AIR | block::FIRE | block::SNOW | late::VINE) || liquid(id)
}

/// The clearance loop of the huge mushroom: every block within `reach(y)` of the stem, from the
/// base to one above the top, must be air or leaves and inside the world.
fn clear<L: Level>(
    w: &mut Blocks<L>,
    x: i32,
    y: i32,
    z: i32,
    height: i32,
    reach: impl Fn(i32) -> i32,
) -> bool {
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

#[cfg(test)]
mod tests;
