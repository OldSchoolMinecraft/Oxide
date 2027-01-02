//! The land a guest is sent: chunks as they come near and what changes in them. Every guest's
//! copy is remembered as the world's own shared chunk, so finding what changed costs a glance
//! at each and a comparison of the few that were written to.

use std::{
    collections::{BTreeMap, HashSet},
    sync::Arc,
    time::{Duration, Instant},
};

use glam::{DVec3, IVec3};

use crate::{
    block, chunk::Chunk, local_world::GUEST_VIEW, protocol::server as says, terrain::Terrain,
};

type Key = (i32, i32);

/// More changes than this in a chunk, and it is sent whole (Beta's server does so at ten,
/// with only the box around them).
const MOST_CHANGES: usize = 64;

/// A chunk's light is waited for this long: what is sent of it stays as it was then.
const LIT_WITHIN: Duration = Duration::from_secs(3);

/// What goes out to a guest.
pub enum Parcel {
    Packet(Vec<u8>),
    /// A chunk, which is packed on the guest's own thread.
    Chunk(Key, Arc<Chunk>),
}

#[derive(Default)]
pub struct Land {
    chunks: BTreeMap<Key, Arc<Chunk>>,
    signs: BTreeMap<Key, u64>,
    /// Chunks held back for their light, and since when.
    dim: BTreeMap<Key, Instant>,
    /// Chunks sent before their light was done, as they were sent.
    dull: BTreeMap<Key, Arc<Chunk>>,
}

fn key(at: DVec3) -> Key {
    ((at.x / 16.).floor() as i32, (at.z / 16.).floor() as i32)
}

/// The place in the chunk of a block's index (`chunk::index`).
fn place((cx, cz): Key, index: usize) -> IVec3 {
    let (x, z, y) = (index >> 11, (index >> 7) & 15, index & 127);
    IVec3::new(cx * 16 + x as i32, y as i32, cz * 16 + z as i32)
}

impl Land {
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// The guest's game has the chunk a block is in, and holds this for the block.
    pub fn block(&self, p: IVec3) -> Option<(u8, u8)> {
        let chunk = self.chunks.get(&(p.x >> 4, p.z >> 4))?;
        (0..128).contains(&p.y).then(|| chunk.get_block(p))
    }

    /// Sends what is new round `at`; at most `room` whole chunks. `unlit` are those whose
    /// light is still being worked out.
    pub fn update(
        &mut self,
        terrain: &Terrain,
        unlit: &HashSet<Key>,
        at: DVec3,
        mut room: usize,
        send: &mut impl FnMut(Parcel),
    ) {
        let centre = key(at);
        let far = |k: &Key| (k.0 - centre.0).abs().max((k.1 - centre.1).abs());
        let left: Vec<Key> = self
            .chunks
            .keys()
            .copied()
            .filter(|k| far(k) > GUEST_VIEW + 1 || !terrain.chunks.contains_key(k))
            .collect();
        self.dim.retain(|k, _| far(k) <= GUEST_VIEW);
        for k in left {
            self.chunks.remove(&k);
            self.signs.remove(&k);
            self.dull.remove(&k);
            send(Parcel::Packet(says::chunk_state(k.0, k.1, false)));
        }
        let among = |k: &Key| {
            (-1..=1).all(|x| (-1..=1).all(|z| terrain.chunks.contains_key(&(k.0 + x, k.1 + z))))
        };
        let lit = |k: &Key| !unlit.contains(k) && among(k);
        for (k, held) in &mut self.chunks {
            let Some(now) = terrain.chunks.get(k) else {
                continue;
            };
            if Arc::ptr_eq(held, now) {
                continue;
            }
            let changes = changes(*k, held, now);
            *held = now.clone();
            match changes.as_deref() {
                None => {
                    self.signs.remove(k);
                    if lit(k) {
                        self.dull.remove(k);
                    } else {
                        self.dull.insert(*k, now.clone());
                    }
                    send(Parcel::Chunk(*k, now.clone()));
                }
                Some([]) => {}
                Some(&[(p, id, meta)]) => send(Parcel::Packet(says::block(p, id, meta))),
                Some(several) => send(Parcel::Packet(says::blocks(k.0, k.1, several))),
            }
        }
        // Light is told with whole chunks alone: those that went out without all of theirs go
        // again, if it made a difference.
        self.dull.retain(|k, sent| {
            if room == 0 || !lit(k) {
                return true;
            }
            if let Some(now) = self.chunks.get(k)
                && !same_light(sent, now)
            {
                room -= 1;
                self.signs.remove(k);
                send(Parcel::Chunk(*k, now.clone()));
            }
            false
        });
        // The nearest first, in rings.
        'rings: for ring in 0..=GUEST_VIEW {
            for dx in -ring..=ring {
                for dz in -ring..=ring {
                    let k = (centre.0 + dx, centre.1 + dz);
                    if dx.abs().max(dz.abs()) != ring || self.chunks.contains_key(&k) {
                        continue;
                    }
                    if room == 0 {
                        break 'rings;
                    }
                    let Some(chunk) = terrain.chunks.get(&k) else {
                        continue;
                    };
                    // One still without its neighbours has yet to get its trees and ores.
                    if ring != GUEST_VIEW && !among(&k) {
                        continue;
                    }
                    if unlit.contains(&k)
                        && self.dim.entry(k).or_insert_with(Instant::now).elapsed() < LIT_WITHIN
                    {
                        continue;
                    }
                    self.dim.remove(&k);
                    if !lit(&k) {
                        self.dull.insert(k, chunk.clone());
                    }
                    room -= 1;
                    send(Parcel::Packet(says::chunk_state(k.0, k.1, true)));
                    send(Parcel::Chunk(k, chunk.clone()));
                    self.chunks.insert(k, chunk.clone());
                }
            }
        }
        for k in self.chunks.keys() {
            let now = terrain.sign_revisions.get(k).copied();
            if now == self.signs.get(k).copied() {
                continue;
            }
            for ((x, y, z), lines) in terrain.signs_in(*k) {
                send(Parcel::Packet(says::sign(IVec3::new(x, y, z), lines)));
            }
            match now {
                Some(now) => self.signs.insert(*k, now),
                None => self.signs.remove(k),
            };
        }
    }
}

fn same_light(old: &Chunk, new: &Chunk) -> bool {
    old.block_light.same(&new.block_light, 0..32768) && old.sky_light.same(&new.sky_light, 0..32768)
}

/// The blocks that differ, or None for too many to name. A block on its way with a piston is
/// left out: the guest's own game moves it, told by the piston.
fn changes(k: Key, old: &Chunk, new: &Chunk) -> Option<Vec<(IVec3, u8, u8)>> {
    let mut found = Vec::new();
    // By columns of a chunk's 128 blocks: most are the same, and are passed over at once.
    let meta = |chunk: &Chunk, index| chunk.metadata.get(index);
    for column in 0..256 {
        let at = column * 128;
        let blocks = at..at + 128;
        let same_ids = old.block[blocks.clone()] == new.block[blocks.clone()];
        if same_ids && old.metadata.same(&new.metadata, blocks.clone()) {
            continue;
        }
        for index in blocks {
            let now = (new.block[index], meta(new, index));
            if now == (old.block[index], meta(old, index)) || now.0 == block::PISTON_MOVING {
                continue;
            }
            if found.len() == MOST_CHANGES {
                return None;
            }
            found.push((place(k, index), now.0, now.1));
        }
    }
    Some(found)
}
