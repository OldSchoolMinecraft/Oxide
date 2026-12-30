//! The `pack` style of map: each block in the average colour of its tile in the texture pack
//! in use, water darker as it deepens, slopes shaded and the world's own light. It is the
//! picture of the minimap that used to be built into the game.

use std::collections::HashMap;

use glam::{IVec2, IVec3};

use super::*;
use crate::{block, chunk::CHUNK_HEIGHT};

const SHALLOW_WATER: [f32; 3] = [0.08, 0.37, 0.69];
const DEEP_WATER: [f32; 3] = [0.025, 0.11, 0.36];
const ICE_COLOR: [f32; 3] = [0.57, 0.76, 0.91];
const WATER_SHADE_DEPTH: usize = 12;

/// The average colour of each of the terrain atlas's tiles; `None` for a clear one.
pub struct TileColors(Vec<Option<[f32; 3]>>);

impl TileColors {
    pub fn from_atlas(atlas: &image::RgbaImage) -> Self {
        // Square tiles, a 16th of the width (`assets::ATLAS_ROWS`): Beta's 256 are the first,
        // and the mods' blocks have theirs among them and in the rows below.
        let side = atlas.width() / 16;
        let tiles = (16 * atlas.height().checked_div(side).unwrap_or(0)).max(256);
        let samples = side.min(16);
        Self(Vec::from_iter((0..tiles).map(|tile| {
            if (tile / 16 + 1) * side > atlas.height() {
                return None;
            }
            let mut sum = [0.; 3];
            let mut weight = 0.;
            let (left, top) = (tile % 16 * side, tile / 16 * side);
            let at = |sample: u32| (sample * side + side / 2) / samples;
            for y in 0..samples {
                for x in 0..samples {
                    let pixel = atlas.get_pixel(left + at(x), top + at(y));
                    let alpha = f32::from(pixel[3]) / 255.;
                    for (out, channel) in sum.iter_mut().zip(pixel.0) {
                        *out += f32::from(channel) / 255. * alpha;
                    }
                    weight += alpha;
                }
            }
            (weight > 0.).then(|| sum.map(|value| value / weight))
        })))
    }
}

fn column(terrain: &Terrain, pos: IVec2) -> Option<(&Chunk, &[u8])> {
    let chunk = terrain.chunks.get(&(pos.x >> 4, pos.y >> 4))?;
    let start = index(pos.x & 15, 0, pos.y & 15);
    Some((chunk, &chunk.block[start..start + CHUNK_HEIGHT]))
}

/// The highest of `blocks` that is ground to look at: not a flower, a torch, a rail or a sign.
fn top(blocks: &[u8], snow: bool) -> Option<usize> {
    use block::*;
    blocks.iter().rposition(|&id| {
        (snow || id != SNOW)
            && !matches!(
                id,
                AIR | SAPLING
                    | TALL_GRASS
                    | DEAD_BUSH
                    | DANDELION
                    | POPPY
                    | BROWN_MUSHROOM
                    | RED_MUSHROOM
                    | TORCH
                    | REDSTONE_TORCH
                    | REDSTONE_TORCH_LIT
                    | FIRE
                    | RAIL
                    | POWERED_RAIL
                    | DETECTOR_RAIL
                    | REDSTONE
                    | LEVER
                    | WHEAT
                    | SIGN
                    | WALL_SIGN
            )
    })
}

struct Look<'a> {
    terrain: &'a Terrain,
    request: &'a MapRequest,
    tiles: Option<&'a TileColors>,
}

impl Look<'_> {
    /// `height_at` gives the top of any column from `pos - Z` to `pos + X`.
    fn surface(&self, pos: IVec2, height_at: impl Fn(IVec2) -> Option<usize>) -> Option<[f32; 3]> {
        use block::*;
        let request = self.request;
        let (chunk, blocks) = column(self.terrain, pos)?;
        let height = height_at(pos)?;
        let place = IVec3::new(pos.x, height as i32, pos.y);
        let (id, metadata) = chunk.get_block(place);
        let mut color = self.block(place, id, metadata);
        if request.transparency && matches!(id, WATER_MOVING | WATER_STILL) {
            // The top water block already has the shallow colour: shade by the water below it.
            let below = blocks[..height]
                .iter()
                .rev()
                .take(WATER_SHADE_DEPTH - 1)
                .take_while(|&&id| matches!(id, WATER_MOVING | WATER_STILL))
                .count();
            let depth = below as f32 / (WATER_SHADE_DEPTH - 1) as f32;
            for (channel, deep) in color.iter_mut().zip(DEEP_WATER) {
                *channel += (deep - *channel) * depth;
            }
        } else if request.transparency && id == GLASS {
            let opaque = blocks[..height]
                .iter()
                .rposition(|&id| !matches!(id, AIR | WATER_MOVING | WATER_STILL | ICE | GLASS));
            if let Some(bottom) = opaque {
                let below = place.with_y(bottom as i32);
                let (id, metadata) = chunk.get_block(below);
                let under = self.block(below, id, metadata);
                let opacity = 0.25 + (height - bottom).min(12) as f32 * 0.06;
                for (value, under) in color.iter_mut().zip(under) {
                    *value = *value * opacity + under * (1. - opacity);
                }
            }
        }
        let relief = if request.undulate {
            let neighbor = |delta| height_at(pos + delta).unwrap_or(height) as f32;
            let slope = neighbor(IVec2::X) - neighbor(IVec2::NEG_Y);
            0.9 + slope.clamp(-4., 4.) * 0.075
        } else {
            1.
        };
        let light = if request.lighting == 3 {
            1.
        } else {
            self.terrain
                .stored_brightness(place + IVec3::Y, id)
                .max(0.22)
        };
        Some(color.map(|channel| (channel * relief * light).min(1.)))
    }

    fn block(&self, pos: IVec3, id: u8, metadata: u8) -> [f32; 3] {
        use block::*;
        let (terrain, biome) = (self.terrain, self.request.environment);
        if id == ICE {
            return ICE_COLOR;
        }
        if !matches!(id, WATER_MOVING | WATER_STILL | LAVA_MOVING | LAVA_STILL) {
            let (tile, usual, _) = crate::mesh::material(id, metadata, &crate::mesh::FACES[2]);
            let known = |tiles: &TileColors| tiles.0.get(usize::from(tile)).copied().flatten();
            if let Some(raw) = self.tiles.and_then(known) {
                let tint = if biome && matches!(id, GRASS | LEAVES) {
                    terrain.vegetation(pos, id == LEAVES, metadata)
                } else {
                    usual
                };
                return std::array::from_fn(|i| raw[i] * tint[i]);
            }
        }
        match id {
            GRASS | LEAVES if biome => terrain
                .vegetation(pos, id == LEAVES, metadata)
                .map(|channel| channel * 0.75 + 0.09),
            GRASS | CACTUS | SUGAR_CANES => [0.43, 0.62, 0.25],
            LEAVES => [0.23, 0.42, 0.14],
            WATER_MOVING | WATER_STILL => SHALLOW_WATER,
            LAVA_MOVING | LAVA_STILL => [0.93, 0.36, 0.10],
            SNOW | SNOW_BLOCK => [0.94, 0.96, 0.98],
            GLASS => [0.55, 0.74, 0.91],
            SAND | SANDSTONE => [0.83, 0.77, 0.53],
            DIRT | FARMLAND => [0.51, 0.36, 0.24],
            LOG | WOOD | WOOD_STAIR | FENCE => [0.63, 0.48, 0.28],
            NETHERRACK | BRICK => [0.57, 0.25, 0.21],
            OBSIDIAN => [0.22, 0.17, 0.28],
            GLOWSTONE => [0.91, 0.76, 0.38],
            SOULSAND => [0.41, 0.32, 0.27],
            _ => [0.57, 0.56, 0.55],
        }
    }
}

/// `draw` for a request in this style that is not of a cave.
pub(super) fn draw(
    terrain: &Terrain,
    seed: Option<i64>,
    request: &MapRequest,
    tiles: Option<&TileColors>,
    cancelled: &AtomicBool,
) -> Option<Vec<u8>> {
    let side = request.side as i32;
    let center = IVec2::new(request.center[0], request.center[2]);
    let origin = center - side / 2;
    let radius = request.radius.min(16) as i32;
    let look = Look {
        terrain,
        request,
        tiles,
    };
    let mut rgba = vec![0; (side * side * 4) as usize];
    // The texels of the chunks asked for, along x and along z.
    let span = |center: i32, origin: i32| {
        let first = (((center >> 4) - radius) * 16 - origin).clamp(0, side);
        let past = (((center >> 4) + radius + 1) * 16 - origin).clamp(0, side);
        first..past
    };
    let (across, down) = (span(center.x, origin.x), span(center.y, origin.y));
    // The Nether is read from the player's level down, below its ceiling.
    let limit = if terrain.lighting.dimension == -1 {
        request.center[1].clamp(1, CHUNK_HEIGHT as i32) as usize
    } else {
        CHUNK_HEIGHT
    };
    // The slopes look at the columns to the east and the north, so each column's height is
    // found once.
    let width = across.len() + 1;
    let mut heights = Vec::with_capacity(width * (down.len() + 1));
    for z in down.start - 1..down.end {
        for x in across.start..=across.end {
            heights.push(
                column(terrain, origin + IVec2::new(x, z))
                    .and_then(|(_, blocks)| top(&blocks[..limit], !request.hide_snow)),
            );
        }
    }
    let height_at = |pos: IVec2| {
        let local = pos - origin;
        heights[(local.y - down.start + 1) as usize * width + (local.x - across.start) as usize]
    };
    let mut slimes = HashMap::new();
    let seed = seed.filter(|_| request.slime && terrain.lighting.dimension == 0);
    for z in down.clone() {
        if cancelled.load(Ordering::Relaxed) {
            return None;
        }
        for x in across.clone() {
            let pos = origin + IVec2::new(x, z);
            let Some(mut color) = look.surface(pos, height_at) else {
                continue;
            };
            if let Some(seed) = seed
                && *slimes
                    .entry((pos.x >> 4, pos.y >> 4))
                    .or_insert_with_key(|&(x, z)| crate::world_mobs::slime_chunk(seed, x, z))
            {
                color[1] = (color[1] * 0.65 + 0.35).min(1.);
            }
            let [r, g, b] = color.map(|v| (v.clamp(0., 1.) * 255.).round() as u8);
            rgba[((z * side + x) * 4) as usize..][..4].copy_from_slice(&[r, g, b, 255]);
        }
    }
    Some(rgba)
}

#[cfg(test)]
mod tests;
