use std::{collections::BTreeMap, sync::Arc};

use crate::{
    block,
    chunk::{CHUNK_HEIGHT, Chunk},
};
use glam::{IVec3, Vec3};

use crate::protocol::Region;
use anyhow::{Result, ensure};

pub type ChunkPos = (i32, i32);

/// Number of 16-block-tall sections in a column.
pub const SECTIONS: usize = CHUNK_HEIGHT / 16;
/// Every section of a column.
pub const ALL_SECTIONS: u8 = u8::MAX;

/// Columns whose meshes must be rebuilt, each with a mask of its dirty
/// 16-block sections (bit `y / 16`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Dirty(BTreeMap<ChunkPos, u8>);
impl Dirty {
    /// Marks every section of `key`.
    pub fn insert(&mut self, key: ChunkPos) -> bool {
        self.mark(key, ALL_SECTIONS)
    }
    /// Adds `sections` to `key`, returning whether anything new was marked.
    pub fn mark(&mut self, key: ChunkPos, sections: u8) -> bool {
        if sections == 0 {
            return false;
        }
        let mask = self.0.entry(key).or_default();
        let before = *mask;
        *mask |= sections;
        *mask != before
    }
    pub fn contains(&self, key: &ChunkPos) -> bool {
        self.0.contains_key(key)
    }
    pub fn sections(&self, key: &ChunkPos) -> u8 {
        self.0.get(key).copied().unwrap_or(0)
    }
    pub fn remove(&mut self, key: &ChunkPos) -> bool {
        self.0.remove(key).is_some()
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    pub fn len(&self) -> usize {
        self.0.len()
    }
    pub fn clear(&mut self) {
        self.0.clear();
    }
    pub fn keys(&self) -> impl Iterator<Item = &ChunkPos> + '_ {
        self.0.keys()
    }
    pub fn iter(&self) -> impl Iterator<Item = (ChunkPos, u8)> + '_ {
        self.0.iter().map(|(&key, &mask)| (key, mask))
    }
    pub fn retain(&mut self, mut keep: impl FnMut(&ChunkPos, u8) -> bool) {
        self.0.retain(|key, mask| keep(key, *mask));
    }
    pub fn merge(&mut self, other: Dirty) {
        for (key, mask) in other {
            self.mark(key, mask);
        }
    }
}
impl Extend<ChunkPos> for Dirty {
    fn extend<T: IntoIterator<Item = ChunkPos>>(&mut self, keys: T) {
        for key in keys {
            self.insert(key);
        }
    }
}
impl Extend<(ChunkPos, u8)> for Dirty {
    fn extend<T: IntoIterator<Item = (ChunkPos, u8)>>(&mut self, marks: T) {
        for (key, mask) in marks {
            self.mark(key, mask);
        }
    }
}
impl IntoIterator for Dirty {
    type Item = (ChunkPos, u8);
    type IntoIter = std::collections::btree_map::IntoIter<ChunkPos, u8>;
    fn into_iter(self) -> Self::IntoIter {
        self.0.into_iter()
    }
}
impl<'a> IntoIterator for &'a Dirty {
    type Item = &'a ChunkPos;
    type IntoIter = std::collections::btree_map::Keys<'a, ChunkPos, u8>;
    fn into_iter(self) -> Self::IntoIter {
        self.0.keys()
    }
}

/// Sections whose geometry can read `y`: faces, smooth light and neighbour
/// shapes reach one block, so a section edge also dirties the next section.
pub fn sections_near(y: i32) -> u8 {
    let low = (y - 1).clamp(0, CHUNK_HEIGHT as i32 - 1) / 16;
    let high = (y + 1).clamp(0, CHUNK_HEIGHT as i32 - 1) / 16;
    (low..=high).fold(0, |mask, section| mask | 1 << section)
}

/// A changed block can affect face culling across a chunk edge.
pub fn dirty_block(changed: &mut Dirty, pos: IVec3) {
    let (cx, cz) = (pos.x.div_euclid(16), pos.z.div_euclid(16));
    let sections = sections_near(pos.y);
    let (x, z) = (pos.x.rem_euclid(16), pos.z.rem_euclid(16));
    for dx in -1..=1 {
        for dz in -1..=1 {
            let crosses_x = match dx {
                -1 => x == 0,
                1 => x == 15,
                _ => true,
            };
            let crosses_z = match dz {
                -1 => z == 0,
                1 => z == 15,
                _ => true,
            };
            if crosses_x && crosses_z {
                changed.mark((cx + dx, cz + dz), sections);
            }
        }
    }
}

pub fn dirty_chunk(changed: &mut Dirty, (cx, cz): ChunkPos) {
    changed.extend([
        (cx, cz),
        (cx - 1, cz),
        (cx + 1, cz),
        (cx, cz - 1),
        (cx, cz + 1),
        (cx - 1, cz - 1),
        (cx - 1, cz + 1),
        (cx + 1, cz - 1),
        (cx + 1, cz + 1),
    ]);
}

type SignPos = (i32, i32, i32);

fn sign_chunk((x, _, z): SignPos) -> ChunkPos {
    (x.div_euclid(16), z.div_euclid(16))
}

/// Shared chunk data for networking, collision, and immutable meshing snapshots.
pub struct Terrain {
    pub pistons: BTreeMap<(i32, i32, i32), crate::pistons::Moving>,
    /// Singleplayer's spawners, as their tile entities have them. A spawner block with none
    /// here (every one in multiplayer) is drawn as Beta's client assumes: a pig.
    pub spawners: BTreeMap<(i32, i32, i32), crate::spawners::Caged>,
    /// The books over the enchantment tables about a singleplayer world's player.
    pub books: BTreeMap<(i32, i32, i32), crate::enchanting_table::Book>,
    signs: BTreeMap<ChunkPos, BTreeMap<SignPos, [String; 4]>>,
    pub sign_revisions: BTreeMap<ChunkPos, u64>,
    pub(crate) sign_revision: u64,
    pub lighting: crate::lighting::Lighting,
    pub chunks: BTreeMap<(i32, i32), Arc<Chunk>>,
    pub target: Vec3,
    pub width: f32,
}

impl Terrain {
    pub fn empty() -> Self {
        Self {
            pistons: BTreeMap::new(),
            spawners: BTreeMap::new(),
            books: BTreeMap::new(),
            signs: BTreeMap::new(),
            sign_revisions: BTreeMap::new(),
            sign_revision: 0,
            lighting: crate::lighting::Lighting::default(),
            chunks: BTreeMap::new(),
            target: Vec3::ZERO,
            width: 16.,
        }
    }

    pub fn generate(seed: i64, center: (i32, i32), radius: i32) -> Self {
        let mut chunks = BTreeMap::new();
        for cz in center.1 - radius..=center.1 + radius {
            for cx in center.0 - radius..=center.0 + radius {
                let mut chunk = Chunk::new();
                // Diagnostic preview only; multiplayer terrain always comes from the server.
                for x in 0..16 {
                    for z in 0..16 {
                        let height = 60
                            + ((cx * 16 + x + cz * 16 + z + seed.rem_euclid(7) as i32)
                                .rem_euclid(11))
                                / 4;
                        for y in 0..=height {
                            Arc::make_mut(&mut chunk).set_sky_light(IVec3::new(x, y, z), 0);
                            Arc::make_mut(&mut chunk).set_block(
                                IVec3::new(x, y, z),
                                if y == height {
                                    block::GRASS
                                } else if y > height - 4 {
                                    block::DIRT
                                } else {
                                    block::STONE
                                },
                                0,
                            );
                        }
                    }
                }
                chunks.insert((cx, cz), chunk);
            }
        }
        let center_chunk = &chunks[&center];
        let top = (0..CHUNK_HEIGHT as i32)
            .rev()
            .find(|&y| center_chunk.block_id(IVec3::new(8, y, 8)) != block::AIR)
            .unwrap_or(64);
        Self {
            pistons: BTreeMap::new(),
            spawners: BTreeMap::new(),
            books: BTreeMap::new(),
            signs: BTreeMap::new(),
            sign_revisions: BTreeMap::new(),
            sign_revision: 0,
            lighting: crate::lighting::Lighting {
                climate: Arc::new(crate::biome::Climate::new(seed)),
                ..Default::default()
            },
            chunks,
            target: Vec3::new(
                (center.0 * 16 + 8) as f32,
                (top + 1) as f32,
                (center.1 * 16 + 8) as f32,
            ),
            width: ((radius * 2 + 1) * 16) as f32,
        }
    }

    pub fn block(&self, pos: IVec3) -> u8 {
        self.block_state(pos).0
    }

    /// The look a mod gave its block at a place (`oxide.tiles.look`).
    pub fn look(&self, pos: IVec3) -> Option<&Arc<crate::chunk::PlaceLook>> {
        self.chunks
            .get(&(pos.x.div_euclid(16), pos.z.div_euclid(16)))?
            .look(pos)
    }

    /// The boxes of a mod's block's look where it stands, in the world: what a player points
    /// at, and when the look is solid what bumps into it. `None` where it has no look.
    pub fn look_boxes(&self, pos: IVec3) -> Option<Vec<crate::geometry::BoundingBox>> {
        let look = self.look(pos)?;
        Some(
            (look.boxes.iter())
                .map(|part| {
                    let [x0, y0, z0] = part.low.map(f64::from);
                    let [x1, y1, z1] = part.high.map(f64::from);
                    crate::geometry::BoundingBox::new(x0, y0, z0, x1, y1, z1).offset(pos.as_dvec3())
                })
                .collect(),
        )
    }

    /// What a player points at of the block at a place: `shapes::selection`, and of a block
    /// that joins what is beside it all it reaches.
    pub fn selection(&self, pos: IVec3) -> Option<crate::geometry::BoundingBox> {
        let (id, meta) = self.block_state(pos);
        if crate::late_shapes::joining(id) {
            let joins = crate::late_shapes::joins(self, pos, id);
            let bounds = crate::late_shapes::bounds(id, meta, joins);
            return Some(bounds.offset(pos.as_dvec3()));
        }
        crate::shapes::selection(pos, id, meta)
    }

    pub fn collision(&self, pos: IVec3) -> impl Iterator<Item = crate::geometry::BoundingBox> {
        let looked = self.look(pos).map(|look| {
            if look.solid {
                self.look_boxes(pos)
            } else {
                None
            }
            .unwrap_or_default()
        });
        let (mut id, mut meta) = self.block_state(pos);
        let mut offset = glam::DVec3::ZERO;
        if id == block::PISTON_MOVING
            && let Some(m) = self.pistons.get(&(pos.x, pos.y, pos.z))
        {
            let ticks = web_time::Instant::now()
                .saturating_duration_since(m.started)
                .as_millis()
                / 50;
            // BlockPistonMoving.getCollisionBoundingBoxFromPool: lastProgress along.
            let previous = m
                .last
                .map_or((ticks.saturating_sub(1) as f64 * 0.5).min(1.), f64::from);
            let amount = if m.extending { 1. - previous } else { previous };
            offset = -crate::targeting::delta(m.facing).as_dvec3() * amount;
            (id, meta) = (m.block, m.metadata);
        }
        let shaped = looked.is_none().then(|| {
            let joins = crate::late_shapes::joins(self, pos, id);
            crate::shapes::joined_collision(pos, id, meta, joins)
                .map(move |bounds| bounds.offset(offset))
        });
        looked
            .into_iter()
            .flatten()
            .chain(shaped.into_iter().flatten())
    }

    /// AO samples diagonally, so workers retain the full 3 by 3 neighborhood.
    /// Incoming updates use Arc::make_mut, so a running job sees a consistent world.
    pub fn meshing_snapshot(&self, (cx, cz): ChunkPos) -> Self {
        let mut result = Self::empty();
        result.lighting = self.lighting.clone();
        for key in [
            (cx, cz),
            (cx - 1, cz),
            (cx + 1, cz),
            (cx, cz - 1),
            (cx, cz + 1),
            (cx - 1, cz - 1),
            (cx - 1, cz + 1),
            (cx + 1, cz - 1),
            (cx + 1, cz + 1),
        ] {
            if let Some(chunk) = self.chunks.get(&key) {
                result.chunks.insert(key, Arc::clone(chunk));
            }
        }
        result
    }

    pub fn block_state(&self, pos: IVec3) -> (u8, u8) {
        if !(0..CHUNK_HEIGHT as i32).contains(&pos.y) {
            return (block::AIR, 0);
        }
        self.chunks
            .get(&(pos.x.div_euclid(16), pos.z.div_euclid(16)))
            .map_or((block::AIR, 0), |chunk| chunk.get_block(pos))
    }

    pub fn area_loaded(&self, min: glam::DVec3, max: glam::DVec3) -> bool {
        let min = min.floor().as_ivec3();
        let max = max.floor().as_ivec3();
        (min.x.div_euclid(16)..=max.x.div_euclid(16)).all(|cx| {
            (min.z.div_euclid(16)..=max.z.div_euclid(16))
                .all(|cz| self.chunks.contains_key(&(cx, cz)))
        })
    }

    pub fn set_remote_block(&mut self, pos: IVec3, id: u8, state: u8) -> bool {
        if !(0..128).contains(&pos.y) {
            return false;
        }
        let sign = (pos.x, pos.y, pos.z);
        let key = sign_chunk(sign);
        let Some(chunk) = self.chunks.get_mut(&key) else {
            return false;
        };
        let before = chunk.get_block(pos);
        if before == (id, state) {
            return false;
        }
        self.pistons.remove(&sign);
        self.spawners.remove(&sign);
        Arc::make_mut(chunk).set_block(pos, id, state);
        let was_sign = matches!(before.0, block::SIGN | block::WALL_SIGN);
        if was_sign && before.0 != id {
            self.remove_sign_text(key, sign);
        }
        if was_sign || matches!(id, block::SIGN | block::WALL_SIGN) {
            self.touch_sign_chunk(key);
        }
        true
    }

    pub fn sign(&self, pos: SignPos) -> Option<&[String; 4]> {
        self.signs.get(&sign_chunk(pos))?.get(&pos)
    }

    pub fn signs_in(&self, key: ChunkPos) -> impl Iterator<Item = (SignPos, &[String; 4])> {
        self.signs
            .get(&key)
            .into_iter()
            .flatten()
            .map(|(&pos, lines)| (pos, lines))
    }

    #[cfg(test)]
    pub fn all_signs(&self) -> impl Iterator<Item = (SignPos, &[String; 4])> {
        self.signs
            .values()
            .flatten()
            .map(|(&pos, lines)| (pos, lines))
    }

    pub fn update_sign(&mut self, pos: IVec3, lines: [String; 4]) {
        let sign = (pos.x, pos.y, pos.z);
        if matches!(self.block(pos), block::SIGN | block::WALL_SIGN)
            && self.sign(sign) != Some(&lines)
        {
            let key = sign_chunk(sign);
            self.signs.entry(key).or_default().insert(sign, lines);
            self.touch_sign_chunk(key);
        }
    }

    fn remove_sign_text(&mut self, key: ChunkPos, pos: SignPos) -> bool {
        let Some(signs) = self.signs.get_mut(&key) else {
            return false;
        };
        let removed = signs.remove(&pos).is_some();
        if signs.is_empty() {
            self.signs.remove(&key);
        }
        removed
    }

    /// Drops a sign's text, redrawing its chunk's signs.
    pub fn remove_sign(&mut self, pos: IVec3) {
        let sign = (pos.x, pos.y, pos.z);
        let key = sign_chunk(sign);
        if self.remove_sign_text(key, sign) {
            self.touch_sign_chunk(key);
        }
    }
    fn touch_sign_chunk(&mut self, key: ChunkPos) {
        self.sign_revision = self.sign_revision.wrapping_add(1);
        self.sign_revisions.insert(key, self.sign_revision);
    }
    pub fn clear_signs(&mut self) {
        self.signs.clear();
        self.sign_revisions.clear();
    }
    pub fn unload_signs(&mut self, key: ChunkPos) {
        self.signs.remove(&key);
        self.sign_revisions.remove(&key);
    }

    fn changed_sign_region(&mut self, region: &Region) {
        let end = region.origin + region.size - IVec3::ONE;
        for x in region.origin.x.div_euclid(16)..=end.x.div_euclid(16) {
            for z in region.origin.z.div_euclid(16)..=end.z.div_euclid(16) {
                let key = (x, z);
                if self.sign_revisions.contains_key(&key) {
                    self.touch_sign_chunk(key);
                }
                if let Some(signs) = self.signs.get_mut(&key) {
                    let chunk = self.chunks.get(&key);
                    signs.retain(|&(x, y, z), _| {
                        chunk.is_some_and(|chunk| {
                            matches!(
                                chunk.block_id(IVec3::new(x, y, z)),
                                block::SIGN | block::WALL_SIGN
                            )
                        })
                    });
                    if signs.is_empty() {
                        self.signs.remove(&key);
                    }
                }
            }
        }
    }

    pub fn apply_region(&mut self, region: &Region) -> Result<()> {
        let first_y = (-region.origin.y).max(0);
        let end_y = region.size.y.min(CHUNK_HEIGHT as i32 - region.origin.y);
        if first_y >= end_y {
            return Ok(());
        }
        if first_y != 0 || end_y != region.size.y {
            // Beta World.getChunkData allocates using the requested height, but
            // Chunk.getChunkData packs only the clipped rows, chunk by chunk.
            // The unused allocation is trailing padding, not extra column rows.
            let start = region.origin.y.max(0);
            let height = end_y - first_y;
            let mut offset = 0_usize;
            let last = region.origin + region.size - IVec3::ONE;
            for cx in region.origin.x.div_euclid(16)..=last.x.div_euclid(16) {
                let x0 = region.origin.x.max(cx * 16);
                let x1 = (last.x + 1).min(cx * 16 + 16);
                for cz in region.origin.z.div_euclid(16)..=last.z.div_euclid(16) {
                    let z0 = region.origin.z.max(cz * 16);
                    let z1 = (last.z + 1).min(cz * 16 + 16);
                    let columns = ((x1 - x0) * (z1 - z0)) as usize;
                    let blocks = columns * height as usize;
                    let column_nibbles = height as usize / 2;
                    let plane = columns * column_nibbles;
                    ensure!(
                        self.chunks.len() < 2048 || self.chunks.contains_key(&(cx, cz)),
                        "Server exceeds the viewer's 2048 loaded-chunk limit"
                    );
                    let chunk =
                        Arc::make_mut(self.chunks.entry((cx, cz)).or_insert_with(Chunk::new));
                    for x in x0..x1 {
                        for z in z0..z1 {
                            let column = ((x - x0) * (z1 - z0) + z - z0) as usize;
                            for row in 0..height {
                                let pos = IVec3::new(x, start + row, z);
                                let id =
                                    region.data[offset + column * height as usize + row as usize];
                                chunk.set_block(pos, id, chunk.get_block(pos).1);
                            }
                            // Java copies whole nibble bytes starting at floor(Y/2).
                            // An odd clipped height leaves the last byte untouched.
                            let dst = (((x.rem_euclid(16) * 16 + z.rem_euclid(16)) * 128 + start)
                                / 2) as usize;
                            for (array, target) in [
                                &mut chunk.metadata.inner,
                                &mut chunk.block_light.inner,
                                &mut chunk.sky_light.inner,
                            ]
                            .into_iter()
                            .enumerate()
                            {
                                let src = offset + blocks + array * plane + column * column_nibbles;
                                target[dst..dst + column_nibbles]
                                    .copy_from_slice(&region.data[src..src + column_nibbles]);
                            }
                        }
                    }
                    offset += blocks + 3 * plane;
                }
            }
            self.changed_sign_region(region);
            return Ok(());
        }
        let volume = (region.size.x * region.size.y * region.size.z) as usize;
        let nibble_size = volume.div_ceil(2);
        // Protocol 14 full chunks use X/Z/Y order and packed low-first nibbles.
        if region.size == IVec3::new(16, 128, 16)
            && region.origin.y == 0
            && region.origin.x.rem_euclid(16) == 0
            && region.origin.z.rem_euclid(16) == 0
        {
            let key = (
                region.origin.x.div_euclid(16),
                region.origin.z.div_euclid(16),
            );
            ensure!(
                self.chunks.len() < 2048 || self.chunks.contains_key(&key),
                "Server exceeds the viewer's 2048 loaded-chunk limit"
            );
            let chunk = Arc::make_mut(self.chunks.entry(key).or_insert_with(Chunk::new));
            chunk.block.copy_from_slice(&region.data[..volume]);
            chunk.rebuild_special_blocks();
            chunk
                .metadata
                .inner
                .copy_from_slice(&region.data[volume..volume + nibble_size]);
            chunk
                .block_light
                .inner
                .copy_from_slice(&region.data[volume + nibble_size..volume + 2 * nibble_size]);
            chunk
                .sky_light
                .inner
                .copy_from_slice(&region.data[volume + 2 * nibble_size..]);
            self.changed_sign_region(region);
            return Ok(());
        }
        for x in 0..region.size.x {
            for z in 0..region.size.z {
                let column = region.origin + IVec3::new(x, 0, z);
                let key = (column.x.div_euclid(16), column.z.div_euclid(16));
                ensure!(
                    self.chunks.len() < 2048 || self.chunks.contains_key(&key),
                    "Server exceeds the viewer's 2048 loaded-chunk limit"
                );
                let chunk = Arc::make_mut(self.chunks.entry(key).or_insert_with(Chunk::new));
                for y in 0..region.size.y {
                    let index = ((x * region.size.z + z) * region.size.y + y) as usize;
                    let pos = column + IVec3::new(0, y, 0);
                    let nibble = |array| {
                        (region.data[volume + array * nibble_size + index / 2] >> ((index % 2) * 4))
                            & 15
                    };
                    chunk.set_block(pos, region.data[index], nibble(0));
                    chunk.set_block_light(pos, nibble(1));
                    chunk.set_sky_light(pos, nibble(2));
                }
            }
        }
        self.changed_sign_region(region);
        Ok(())
    }
}

#[cfg(test)]
mod tests;
