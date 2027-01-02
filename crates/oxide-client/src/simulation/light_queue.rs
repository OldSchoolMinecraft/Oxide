//! Beta's server lighting (World.scheduleLightingUpdate, MetadataChunkBlock): a block change
//! relights its column at once and queues boxes of blocks whose light may now be wrong. Draining
//! the queue recomputes each block from its six neighbours, queuing neighbours that change in
//! turn, which spreads skylight sideways under overhangs and block light from sources.
use crate::{
    block_update::{ChunkKey, Level},
    chunk::{CHUNK_HEIGHT, Chunk},
    lighting,
};
use glam::IVec3;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Sky,
    Block,
}

/// MetadataChunkBlock: one queued box.
#[derive(Clone, Copy, Debug)]
struct Update {
    kind: Kind,
    min: IVec3,
    max: IVec3,
}

impl Update {
    /// MetadataChunkBlock.func_866_a: absorb a box that is inside this one, or grow by at most
    /// one block on each side when that adds no more than two blocks of volume.
    fn merge(&mut self, mut min: IVec3, mut max: IVec3) -> bool {
        if min.cmpge(self.min).all() && max.cmple(self.max).all() {
            return true;
        }
        if !(min.cmpge(self.min - 1).all() && max.cmple(self.max + 1).all()) {
            return false;
        }
        let volume = |size: IVec3| size.x * size.y * size.z;
        let old = volume(self.max - self.min);
        min = min.min(self.min);
        max = max.max(self.max);
        if volume(max - min) - old > 2 {
            return false;
        }
        self.min = min;
        self.max = max;
        true
    }
}

/// World.lightingToUpdate.
#[derive(Clone, Default)]
pub struct Queue(Vec<Update>);
impl Queue {
    /// How many boxes wait.
    pub(crate) fn len(&self) -> usize {
        self.0.len()
    }

    /// The chunks some box is in: their light may still change.
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    pub(crate) fn chunks(&self) -> std::collections::HashSet<ChunkKey> {
        let mut found = std::collections::HashSet::new();
        for update in &self.0 {
            let (min, max) = (key(update.min), key(update.max));
            for x in min.0..=max.0 {
                found.extend((min.1..=max.1).map(|z| (x, z)));
            }
        }
        found
    }

    /// Parts the boxes that lie near one another from the rest, for some other thread to work
    /// out: up to `most` queues, each of what is within `reach` chunks of its place, and
    /// the places `apart` or more from each other. Within each the boxes keep their order.
    pub(crate) fn split(&mut self, most: usize, reach: i32, apart: i32) -> Vec<(ChunkKey, Self)> {
        let far = |a: ChunkKey, b: ChunkKey| (a.0 - b.0).abs().max((a.1 - b.1).abs());
        let mut parts: Vec<(ChunkKey, Self)> = Vec::new();
        for update in self.0.iter().rev() {
            let at = key(update.min);
            if parts.len() == most {
                break;
            }
            if parts.iter().all(|(place, _)| far(at, *place) >= apart) {
                parts.push((at, Self::default()));
            }
        }
        self.0.retain(|update| {
            let (min, max) = (key(update.min), key(update.max));
            let near = |place| far(min, place) <= reach && far(max, place) <= reach;
            match parts.iter_mut().find(|(place, _)| near(*place)) {
                Some((_, part)) => {
                    part.0.push(*update);
                    false
                }
                None => true,
            }
        });
        parts.retain(|(_, part)| !part.0.is_empty());
        parts
    }

    /// Takes boxes back, to be worked out before the rest.
    pub(crate) fn put_back(&mut self, part: Self) {
        self.0.extend(part.0);
    }
}

fn key(p: IVec3) -> ChunkKey {
    (p.x >> 4, p.z >> 4)
}
/// Block.lightOpacity, as a table: column scans run for nearly every block the queue relights.
fn opacities() -> &'static [u8; 256] {
    static TABLE: crate::content::Table<[u8; 256]> = crate::content::Table::new();
    TABLE.get(|| std::array::from_fn(|id| lighting::properties(id as u8).opacity))
}
fn opacity(id: u8) -> i32 {
    i32::from(opacities()[usize::from(id)])
}
fn emission(id: u8) -> u8 {
    lighting::properties(id).emission
}
/// Chunk.heightMap: one above the highest block that stops light.
pub fn column_height(chunk: &Chunk, p: IVec3) -> i32 {
    // Chunk stores each column's 128 blocks together, bottom first.
    let start = ((p.x.rem_euclid(16) * 16 + p.z.rem_euclid(16)) * 128) as usize;
    let column = &chunk.block[start..start + 127];
    let opacities = opacities();
    column
        .iter()
        .rposition(|&id| opacities[usize::from(id)] != 0)
        .map_or(0, |y| y as i32 + 1)
}
/// World.blockExists.
fn exists(level: &impl Level, p: IVec3) -> bool {
    (0..128).contains(&p.y) && level.loaded(key(p))
}
/// World.getHeightValue: 0 where the chunk is not loaded.
fn height(level: &mut impl Level, x: i32, z: i32) -> i32 {
    let p = IVec3::new(x, 0, z);
    if !level.loaded(key(p)) {
        return 0;
    }
    column_height(level.chunk(key(p)), p)
}
/// World.canExistingBlockSeeTheSky.
fn sees_sky(level: &mut impl Level, p: IVec3) -> bool {
    if p.y < 0 || !level.loaded(key(p)) {
        return p.y >= 128;
    }
    p.y >= 128 || p.y >= column_height(level.chunk(key(p)), p)
}
/// World.getSavedLightValue: 0 where the chunk is not loaded.
fn saved(level: &mut impl Level, kind: Kind, p: IVec3) -> u8 {
    let p = IVec3::new(p.x, p.y.clamp(0, 127), p.z);
    if !level.loaded(key(p)) {
        return 0;
    }
    let chunk = level.chunk(key(p));
    match kind {
        Kind::Sky => chunk.get_sky_light(p),
        Kind::Block => chunk.get_block_light(p),
    }
}
/// World.setLightValue.
fn set_saved(level: &mut impl Level, kind: Kind, p: IVec3, light: u8) {
    if !exists(level, p) {
        return;
    }
    let chunk = level.chunk_mut_at(p);
    match kind {
        Kind::Sky => chunk.set_sky_light(p, light),
        Kind::Block => chunk.set_block_light(p, light),
    }
}

/// World.scheduleLightingUpdate: queue a box unless its centre column's chunk is not loaded, or
/// one of the last five boxes of the same kind can take it.
pub fn schedule(level: &mut impl Level, kind: Kind, min: IVec3, max: IVec3) {
    // World.scheduleLightingUpdate_do: no sky light in the Nether.
    if kind == Kind::Sky && level.hell() {
        return;
    }
    // Java's integer division truncates toward zero, as Rust's does.
    let centre = IVec3::new((max.x + min.x) / 2, 64, (max.z + min.z) / 2);
    if !level.loaded(key(centre)) {
        return;
    }
    let queue = &mut level.light_queue().0;
    let start = queue.len().saturating_sub(5);
    if queue[start..]
        .iter_mut()
        .rev()
        .any(|u| u.kind == kind && u.merge(min, max))
    {
        return;
    }
    queue.push(Update { kind, min, max });
    if queue.len() > 1_000_000 {
        eprintln!("More than 1000000 light updates, aborting lighting updates");
        queue.clear();
    }
}

/// `while (world.updatingLighting());`: recompute queued boxes, newest first, until none remain.
pub fn drain(level: &mut impl Level) {
    while let Some(update) = level.light_queue().0.pop() {
        recompute(level, update);
    }
}

/// World.updatingLighting: newest first, stopping before the `budget`th box. Returns whether
/// any remain.
pub fn step(level: &mut impl Level, budget: usize) -> bool {
    for _ in 1..budget {
        let Some(update) = level.light_queue().0.pop() else {
            return false;
        };
        recompute(level, update);
    }
    !level.light_queue().0.is_empty()
}

/// MetadataChunkBlock.func_4127_a.
fn recompute(level: &mut impl Level, mut u: Update) {
    let size = u.max - u.min + 1;
    if size.x * size.y * size.z > 32768 {
        eprintln!("Light too large, skipping!");
        return;
    }
    let mut own = [0; CHUNK_HEIGHT];
    let mut ids = [0; CHUNK_HEIGHT];
    let mut sides = [[0; CHUNK_HEIGHT]; 4];
    for x in u.min.x..=u.max.x {
        for z in u.min.z..=u.max.z {
            // World.doChunksNearChunkExist(x, 0, z, 1).
            let loaded = ((x - 1) >> 4..=(x + 1) >> 4)
                .all(|cx| ((z - 1) >> 4..=(z + 1) >> 4).all(|cz| level.loaded((cx, cz))));
            if !loaded {
                continue;
            }
            u.min.y = u.min.y.max(0);
            u.max.y = u.max.y.min(127);
            if u.min.y > u.max.y {
                continue;
            }
            // Only this column's light changes while it is recomputed, so it and its four side
            // columns are read once (World.getSavedLightValue clamps y into the column).
            let at = |y: i32| IVec3::new(x, y, z);
            let read = |chunk: &Chunk, p: IVec3| match u.kind {
                Kind::Sky => chunk.get_sky_light(p),
                Kind::Block => chunk.get_block_light(p),
            };
            let (low, high) = ((u.min.y - 1).max(0), (u.max.y + 1).min(127));
            let top = {
                let chunk = level.chunk(key(at(0)));
                for y in low..=high {
                    own[y as usize] = read(chunk, at(y));
                    ids[y as usize] = chunk.block_id(at(y));
                }
                if u.kind == Kind::Sky {
                    column_height(chunk, at(0))
                } else {
                    0
                }
            };
            for (side, d) in sides
                .iter_mut()
                .zip([IVec3::NEG_X, IVec3::X, IVec3::NEG_Z, IVec3::Z])
            {
                let chunk = level.chunk(key(at(0) + d));
                for y in u.min.y..=u.max.y {
                    side[y as usize] = read(chunk, at(y) + d);
                }
            }
            for y in u.min.y..=u.max.y {
                let p = at(y);
                let index = y as usize;
                let before = own[index];
                let id = ids[index];
                let stops = opacity(id).max(1);
                let emitted = match u.kind {
                    Kind::Sky if y >= top => 15,
                    Kind::Sky => 0,
                    Kind::Block => i32::from(emission(id)),
                };
                let light = if stops >= 15 && emitted == 0 {
                    0
                } else {
                    let brightest = [
                        sides[0][index],
                        sides[1][index],
                        own[index.saturating_sub(1)],
                        own[(index + 1).min(CHUNK_HEIGHT - 1)],
                        sides[2][index],
                        sides[3][index],
                    ]
                    .into_iter()
                    .max()
                    .unwrap_or(0);
                    (i32::from(brightest) - stops).max(0).max(emitted)
                };
                if i32::from(before) == light {
                    continue;
                }
                own[index] = light as u8;
                set_saved(level, u.kind, p, light as u8);
                let spread = (light - 1).max(0) as u8;
                neighbour(level, u.kind, p - IVec3::X, spread);
                neighbour(level, u.kind, p - IVec3::Y, spread);
                neighbour(level, u.kind, p - IVec3::Z, spread);
                if x + 1 >= u.max.x {
                    neighbour(level, u.kind, p + IVec3::X, spread);
                }
                if y + 1 >= u.max.y {
                    neighbour(level, u.kind, p + IVec3::Y, spread);
                }
                if z + 1 >= u.max.z {
                    neighbour(level, u.kind, p + IVec3::Z, spread);
                }
            }
        }
    }
}

/// World.neighborLightPropagationChanged: queue the block if it no longer holds the light its
/// neighbour now gives it (or the sky or its own glow).
fn neighbour(level: &mut impl Level, kind: Kind, p: IVec3, mut light: u8) {
    if !exists(level, p) {
        return;
    }
    match kind {
        Kind::Sky if sees_sky(level, p) => light = 15,
        Kind::Sky => {}
        Kind::Block => light = light.max(emission(level.chunk(key(p)).block_id(p))),
    }
    if saved(level, kind, p) != light {
        schedule(level, kind, p, p);
    }
}

/// Chunk.relightBlock: move the column's height and recompute its skylight below the top, then
/// queue the part whose light is now stale.
pub fn relight(level: &mut impl Level, p: IVec3, old: i32) {
    // Chunk.setBlockIDWithMetadata leaves the sky alone in the Nether.
    if level.hell() {
        return;
    }
    let column = |y| IVec3::new(p.x, y, p.z);
    let mut height = old.max(p.y);
    {
        let chunk = level.chunk(key(p));
        while height > 0 && opacity(chunk.block_id(column(height - 1))) == 0 {
            height -= 1;
        }
    }
    if height == old {
        return;
    }
    if height > old {
        schedule(level, Kind::Sky, column(old), column(height));
    }
    let fill = if height < old { 15 } else { 0 };
    for y in height.min(old)..height.max(old) {
        level.chunk_mut_at(column(y)).set_sky_light(column(y), fill);
    }
    let top = height;
    let mut light = 15;
    while height > 0 && light > 0 {
        height -= 1;
        let chunk = level.chunk_mut_at(column(height));
        light = (light - opacity(chunk.block_id(column(height))).max(1)).max(0);
        chunk.set_sky_light(column(height), light as u8);
    }
    while height > 0 && opacity(level.chunk(key(column(0))).block_id(column(height - 1))) == 0 {
        height -= 1;
    }
    if height != top {
        schedule(
            level,
            Kind::Sky,
            column(height) - IVec3::new(1, 0, 1),
            column(top) + IVec3::new(1, 0, 1),
        );
    }
}

/// Chunk.propagateSkylightOcclusion: queue each side column between its height and this one's.
fn occlusion(level: &mut impl Level, x: i32, z: i32, own: i32) {
    for (nx, nz) in [(x - 1, z), (x + 1, z), (x, z - 1), (x, z + 1)] {
        let other = height(level, nx, nz);
        if other != own {
            let column = |y| IVec3::new(nx, y, nz);
            schedule(
                level,
                Kind::Sky,
                column(own.min(other)),
                column(own.max(other)),
            );
        }
    }
}

/// The lighting half of Chunk.setBlockID, after the block at `p` changed to `id` in a column
/// whose height was `old` before the change.
pub fn block_changed(level: &mut impl Level, p: IVec3, id: u8, old: i32) {
    if opacity(id) != 0 {
        if p.y >= old {
            relight(level, p + IVec3::Y, old);
        }
    } else if p.y == old - 1 {
        relight(level, p, old);
    }
    schedule(level, Kind::Sky, p, p);
    schedule(level, Kind::Block, p, p);
    let own = height(level, p.x, p.z);
    occlusion(level, p.x, p.z, own);
}

/// Chunk.generateSkylightMap's neighbour check, run once the chunk is in the world.
///
/// Generation only lights each column from straight above, so anything lit from the side (a cave
/// mouth in a cliff, the space under an overhang) needs the queue. Beta runs this check before the
/// chunk is registered, so it reads the chunk's own heights as 0 and drops every box centred in
/// it, and such caves stay black until a block next to them changes. Here every column queues its
/// side columns where the heights differ, as Beta meant to.
///
/// Columns on a chunk's edge can only be relit once the chunks around them are loaded
/// (`recompute` skips them until then), so the strips along each loaded neighbour, on both sides
/// of the border, are queued again now. Otherwise light stops at the edge of whichever chunk
/// loaded first.
pub fn added(level: &mut impl Level, (cx, cz): ChunkKey) {
    // ChunkProviderHell never generates a sky light map.
    if level.hell() || !level.loaded((cx, cz)) {
        return;
    }
    let origin = IVec3::new(cx * 16, 0, cz * 16);
    let mut heights = [[0; 16]; 16];
    {
        let chunk = level.chunk((cx, cz));
        for (x, row) in heights.iter_mut().enumerate() {
            for (z, h) in row.iter_mut().enumerate() {
                *h = column_height(chunk, IVec3::new(x as i32, 0, z as i32));
            }
        }
    }
    for x in 0..16 {
        for z in 0..16 {
            let own = heights[x as usize][z as usize];
            for (nx, nz) in [(x - 1, z), (x + 1, z), (x, z - 1), (x, z + 1)] {
                if !(0..16).contains(&nx) || !(0..16).contains(&nz) {
                    continue;
                }
                let other = heights[nx as usize][nz as usize];
                if other != own {
                    let column = |y| origin + IVec3::new(nx, y, nz);
                    schedule(
                        level,
                        Kind::Sky,
                        column(own.min(other)),
                        column(own.max(other)),
                    );
                }
            }
        }
    }
    for dx in -1..=1 {
        for dz in -1..=1 {
            if (dx, dz) == (0, 0) || !level.loaded((cx + dx, cz + dz)) {
                continue;
            }
            // The columns of this chunk touching that neighbour, and the neighbour's touching
            // this chunk: a side strip for a side neighbour, a corner column for a diagonal one.
            let span = |d: i32| match d {
                -1 => (0, 0, -1),
                1 => (15, 15, 16),
                _ => (0, 15, 0),
            };
            let (x0, x1, ox) = span(dx);
            let (z0, z1, oz) = span(dz);
            let theirs = |v: i32, d: i32, o: i32| if d == 0 { v } else { o };
            let boxes = [
                (IVec3::new(x0, 0, z0), IVec3::new(x1, 0, z1)),
                (
                    IVec3::new(theirs(x0, dx, ox), 0, theirs(z0, dz, oz)),
                    IVec3::new(theirs(x1, dx, ox), 0, theirs(z1, dz, oz)),
                ),
            ];
            // Above both strips' heights everything already holds full skylight.
            let mut top = 0;
            for (min, max) in boxes {
                for x in min.x..=max.x {
                    for z in min.z..=max.z {
                        top = top.max(height(level, origin.x + x, origin.z + z));
                    }
                }
            }
            for (min, max) in boxes {
                schedule(
                    level,
                    Kind::Sky,
                    origin + min,
                    origin + max + IVec3::new(0, top.min(127), 0),
                );
            }
        }
    }
}

#[cfg(test)]
mod tests;
