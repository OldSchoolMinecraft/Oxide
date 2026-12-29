//! The scene of `--benchmark-engines`: BuildCraft's redstone engines in rows on a stone
//! floor about the spawn, all near enough to be drawn moving. Each engine at work has a
//! redstone torch beside it and a wooden pipe to give its power to; an idle one has
//! neither. The floor is laid whatever their number, so that runs of 0 and 300 differ by
//! the engines alone.
use crate::block;
use glam::IVec3;

/// How far from the middle the floor reaches along X and Z.
pub const REACH: i32 = 19;
/// The most engines the floor has room for.
pub const MOST: usize = 324;

pub const ENGINE: u8 = 231;
const PIPE: u8 = 230;

/// The scene's blocks in the order they are placed, and whether the mod is told of each as
/// of a block a player put down. `feet` is the block the player's feet are in.
pub fn scene(feet: IVec3, engines: usize, idle: bool) -> Vec<(IVec3, u8, u8, bool)> {
    let mut blocks = Vec::new();
    for x in -REACH..=REACH {
        for z in -REACH..=REACH {
            blocks.push((feet + IVec3::new(x, -1, z), block::STONE, 0, false));
            for y in 0..5 {
                blocks.push((feet + IVec3::new(x, y, z), block::AIR, 0, false));
            }
        }
    }
    // Nearest the middle first, so that a few stand together where the camera sees them.
    let mut lots: Vec<(i32, i32)> = (-9..9)
        .flat_map(|x| (-9..9).map(move |z| (x * 2, z * 2)))
        .collect();
    lots.sort_by_key(|&(x, z)| ((2 * x + 1).pow(2) + (2 * z + 1).pow(2), x, z));
    for &(x, z) in lots.iter().take(engines) {
        let at = feet + IVec3::new(x, 0, z);
        if !idle {
            blocks.push((at + IVec3::X, block::REDSTONE_TORCH_LIT, 5, false));
        }
        blocks.push((at, ENGINE, 0, true));
        if !idle {
            blocks.push((at + IVec3::Z, PIPE, 0, true));
        }
    }
    blocks
}
