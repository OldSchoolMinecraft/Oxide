//! The scene of `--benchmark-forest`: a forest with a closed canopy over the land about the
//! spawn, of Beta's own small oaks and birches. Felled (`--benchmark-forest-bare`), the same
//! trunks stand without a leaf in the world: what leaves cost a frame is the difference.
use crate::block;
use glam::IVec3;

/// How far from the middle the trees reach along X and Z.
pub const REACH: i32 = 144;
/// Blocks between trees: crowns are five wide, so they meet.
const SPACING: usize = 4;

/// The forest's blocks, every trunk before the leaves. `ground` is the highest block of a
/// column that is no part of a tree, or `None` where no tree stands.
pub fn scene(
    centre: IVec3,
    leaves: bool,
    ground: impl Fn(i32, i32) -> Option<i32>,
) -> Vec<(IVec3, u8, u8)> {
    let mut trunks = Vec::new();
    let mut crowns = Vec::new();
    for dx in (-REACH..=REACH).step_by(SPACING) {
        for dz in (-REACH..=REACH).step_by(SPACING) {
            // Where the player stands.
            if dx.abs() < SPACING as i32 && dz.abs() < SPACING as i32 {
                continue;
            }
            let mut roll = dice(dx, dz);
            let (x, z) = (
                centre.x + dx + (roll(3) as i32 - 1),
                centre.z + dz + (roll(3) as i32 - 1),
            );
            let Some(low) = ground(x, z).filter(|low| (1..110).contains(low)) else {
                continue;
            };
            // WorldGenTrees and WorldGenForest: 4 to 6 high, or 5 to 7 for a birch.
            let birch = roll(5) == 0;
            let kind = if birch { 2 } else { 0 };
            let height = 4 + i32::from(birch) + roll(3) as i32;
            let foot = IVec3::new(x, low + 1, z);
            for y in 0..height {
                trunks.push((foot + IVec3::Y * y, block::LOG, kind));
            }
            for y in height - 3..=height {
                let below = y - height;
                let r = 1 - below / 2;
                for lx in -r..=r {
                    for lz in -r..=r {
                        let corner = lx.abs() == r && lz.abs() == r;
                        let trunk = lx == 0 && lz == 0 && y < height;
                        if !trunk && (!corner || roll(2) != 0 && below != 0) {
                            crowns.push((foot + IVec3::new(lx, y, lz), block::LEAVES, kind));
                        }
                    }
                }
            }
        }
    }
    if leaves {
        trunks.append(&mut crowns);
    }
    trunks
}

/// Numbers below what is asked, the same for the same place.
fn dice(x: i32, z: i32) -> impl FnMut(u32) -> u32 {
    let mut state = (x as u64) << 32 ^ u64::from(z as u32) ^ 0x9E37_79B9_7F4A_7C15;
    move |n| {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (state >> 33) as u32 % n
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_forest_is_the_same_each_time_and_closed() {
        let centre = IVec3::new(5, 64, -9);
        let ground = |x: i32, z: i32| Some(64 + (x + z).rem_euclid(3));
        let grown = scene(centre, true, ground);
        assert_eq!(grown, scene(centre, true, ground));
        let bare = scene(centre, false, ground);
        // The same trunks, and nothing else.
        assert_eq!(bare, grown[..bare.len()]);
        assert!(bare.iter().all(|(_, id, _)| *id == block::LOG));
        let under: std::collections::HashSet<_> = grown[bare.len()..]
            .iter()
            .map(|(at, id, _)| {
                assert_eq!(*id, block::LEAVES);
                (at.x, at.z)
            })
            .collect();
        let side = (2 * REACH + 1) as usize;
        assert!(under.len() * 10 > side * side * 9, "{} covered", under.len());
    }
}
