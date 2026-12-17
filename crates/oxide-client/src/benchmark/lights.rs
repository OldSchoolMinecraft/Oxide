//! The light-heavy scene of `--benchmark-lights`: what the standard world has next to none
//! of. A field of lamps, houses lit from inside, lava pools and a roofed hall hung with
//! torches, built on the land about the spawn at night. The same world gives the same scene.
use crate::block;
use glam::IVec3;

/// How far from the middle the scene reaches along X and Z.
pub const REACH: i32 = 60;
/// The clock when the scene is built: dark for the whole run.
pub const TIME: i64 = 15_000;

/// The scene's blocks, in the order they are placed: what holds a lamp comes before it.
/// `ground` is the highest block of a column.
pub fn scene(centre: IVec3, ground: impl Fn(i32, i32) -> i32) -> Vec<(IVec3, u8, u8)> {
    let mut blocks = Vec::new();
    let hall = |x: i32, z: i32| (14..=40).contains(&x) && (-12..=12).contains(&z);
    let mut lot = 0;
    for dx in (-REACH..=REACH).step_by(6) {
        for dz in (-REACH..=REACH).step_by(6) {
            // Nothing where the player stands, and nothing in the hall's way.
            if dx.abs() < 6 && dz.abs() < 6 || hall(dx, dz) || hall(dx + 4, dz + 4) {
                continue;
            }
            lot += 1;
            let at = |x: i32, y: i32, z: i32| {
                let (x, z) = (centre.x + dx + x, centre.z + dz + z);
                IVec3::new(x, ground(x, z).clamp(1, 110) + y, z)
            };
            match lot % 8 {
                0 => pool(&mut blocks, at(0, 0, 0)),
                4 => house(&mut blocks, at(0, 0, 0)),
                kind => {
                    let lamp = match kind {
                        1 | 5 => (block::TORCH, 5),
                        2 => (block::GLOWSTONE, 0),
                        3 => (block::REDSTONE_TORCH_LIT, 5),
                        6 => (block::PUMPKIN_LIT, 1),
                        _ => (block::TORCH, 5),
                    };
                    blocks.push((at(0, 0, 0), block::COBBLESTONE, 0));
                    blocks.push((at(0, 1, 0), lamp.0, lamp.1));
                }
            }
        }
    }
    // The hall: a stone room without its near wall, torches along the others.
    let floor = ground(centre.x + 27, centre.z).clamp(1, 110);
    let at = |x: i32, y: i32, z: i32| IVec3::new(centre.x + x, floor + y, centre.z + z);
    for x in 14..=36 {
        for z in -10_i32..=10 {
            for y in 0..=7 {
                let wall = x == 36 || z.abs() == 10 || y == 0 || y == 7;
                let id = if wall { block::STONE } else { block::AIR };
                blocks.push((at(x, y, z), id, 0));
            }
        }
    }
    for x in (16..=34).step_by(4) {
        // A torch leans from the wall its metadata names: 3 the one at -Z, 4 at +Z, 2 at +X.
        blocks.push((at(x, 3, -9), block::TORCH, 3));
        blocks.push((at(x, 3, 9), block::TORCH, 4));
        blocks.push((at(x, 1, 0), block::GLOWSTONE, 0));
    }
    for z in (-6..=6).step_by(4) {
        blocks.push((at(35, 3, z), block::REDSTONE_TORCH_LIT, 2));
    }
    blocks
}

/// Lava in a rim of cobblestone.
fn pool(blocks: &mut Vec<(IVec3, u8, u8)>, low: IVec3) {
    for x in 0..5 {
        for z in 0..5 {
            let rim = x % 4 == 0 || z % 4 == 0;
            blocks.push((low + IVec3::new(x, 0, z), block::COBBLESTONE, 0));
            if rim {
                blocks.push((low + IVec3::new(x, 1, z), block::COBBLESTONE, 0));
            }
        }
    }
    for x in 1..4 {
        for z in 1..4 {
            blocks.push((low + IVec3::new(x, 1, z), block::LAVA_STILL, 0));
        }
    }
}

/// Four brick walls with a doorway, a roof and a torch within.
fn house(blocks: &mut Vec<(IVec3, u8, u8)>, low: IVec3) {
    for x in 0..5 {
        for z in 0..5 {
            for y in 0..5 {
                let wall = x % 4 == 0 || z % 4 == 0 || y % 4 == 0;
                let door = x == 0 && z == 2 && (1..=2).contains(&y);
                let window = x == 2 && z % 4 == 0 && y == 2;
                let id = match (wall, door, window) {
                    (_, true, _) | (false, ..) => block::AIR,
                    (_, _, true) => block::GLASS,
                    _ => block::BRICK,
                };
                blocks.push((low + IVec3::new(x, y, z), id, 0));
            }
        }
    }
    blocks.push((low + IVec3::new(2, 1, 2), block::TORCH, 5));
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    #[test]
    fn the_scene_is_the_same_each_time_and_full_of_lamps() {
        let ground = |x: i32, z: i32| 64 + (x + z).rem_euclid(3);
        let first = scene(IVec3::new(5, 64, -9), ground);
        assert_eq!(first, scene(IVec3::new(5, 64, -9), ground));
        let world: BTreeMap<_, _> = first
            .iter()
            .map(|(at, id, _)| (at.to_array(), *id))
            .collect();
        let lamps = world
            .values()
            .filter(|id| crate::lighting::properties(**id).emission > 0)
            .count();
        assert!(lamps > 500, "{lamps} lamps");
        for id in [
            block::TORCH,
            block::GLOWSTONE,
            block::LAVA_STILL,
            block::PUMPKIN_LIT,
            block::REDSTONE_TORCH_LIT,
        ] {
            assert!(world.values().any(|have| *have == id), "no {id}");
        }
    }
}
