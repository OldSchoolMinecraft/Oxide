//! Protocol 14 chunks, owned by Oxide. Copy-on-write snapshots are shared with mesh workers.
use glam::IVec3;
use std::sync::Arc;
pub const CHUNK_HEIGHT: usize = 128;
#[derive(Clone)]
pub struct Nibbles {
    pub inner: Vec<u8>,
}
#[cfg(test)]
mod tests;
impl Nibbles {
    fn new(value: u8) -> Self {
        Self {
            inner: vec![value | value << 4; 16384],
        }
    }
    pub(crate) fn get(&self, index: usize) -> u8 {
        (self.inner[index / 2] >> ((index % 2) * 4)) & 15
    }
    fn set(&mut self, index: usize, value: u8) {
        let shift = (index % 2) * 4;
        self.inner[index / 2] = (self.inner[index / 2] & !(15 << shift)) | ((value & 15) << shift);
    }
}
#[derive(Clone)]
pub struct Chunk {
    pub block: Vec<u8>,
    pub spawners: Vec<IVec3>,
    pub portals: Vec<IVec3>,
    pub metadata: Nibbles,
    pub block_light: Nibbles,
    pub sky_light: Nibbles,
}
fn index(p: IVec3) -> usize {
    assert!((0..128).contains(&p.y));
    ((p.x.rem_euclid(16) * 16 + p.z.rem_euclid(16)) * 128 + p.y) as usize
}
impl Chunk {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            block: vec![0; 32768],
            spawners: Vec::new(),
            portals: Vec::new(),
            metadata: Nibbles::new(0),
            block_light: Nibbles::new(0),
            sky_light: Nibbles::new(15),
        })
    }
    pub fn get_block(&self, p: IVec3) -> (u8, u8) {
        let i = index(p);
        (self.block[i], self.metadata.get(i))
    }
    /// The block's id alone. `get_block(p).0` also loads its metadata, from another array:
    /// a second cache miss for each of the world tick's scattered reads.
    pub fn block_id(&self, p: IVec3) -> u8 {
        self.block[index(p)]
    }
    /// The ids of a column's blocks, from the bottom up.
    pub fn column(&self, x: i32, z: i32) -> &[u8] {
        &self.block[index(IVec3::new(x, 0, z))..][..CHUNK_HEIGHT]
    }
    pub fn set_block(&mut self, p: IVec3, id: u8, meta: u8) {
        let i = index(p);
        let before = self.block[i];
        let indexed = |block| matches!(block, crate::block::SPAWNER | crate::block::PORTAL);
        if before != id && (indexed(before) || indexed(id)) {
            let local = IVec3::new(p.x.rem_euclid(16), p.y, p.z.rem_euclid(16));
            for (special, positions) in [
                (crate::block::SPAWNER, &mut self.spawners),
                (crate::block::PORTAL, &mut self.portals),
            ] {
                if id == special {
                    positions.push(local);
                } else if before == special {
                    positions.retain(|&pos| pos != local);
                }
            }
        }
        self.block[i] = id;
        self.metadata.set(i, meta);
    }
    pub fn rebuild_special_blocks(&mut self) {
        self.spawners.clear();
        self.portals.clear();
        for (index, &id) in self.block.iter().enumerate() {
            let positions = match id {
                crate::block::SPAWNER => &mut self.spawners,
                crate::block::PORTAL => &mut self.portals,
                _ => continue,
            };
            positions.push(IVec3::new(
                (index >> 11) as i32,
                (index & 127) as i32,
                ((index >> 7) & 15) as i32,
            ));
        }
    }

    pub fn get_block_light(&self, p: IVec3) -> u8 {
        self.block_light.get(index(p))
    }
    pub fn set_block_light(&mut self, p: IVec3, v: u8) {
        self.block_light.set(index(p), v);
    }
    pub fn get_sky_light(&self, p: IVec3) -> u8 {
        self.sky_light.get(index(p))
    }
    pub fn set_sky_light(&mut self, p: IVec3, v: u8) {
        self.sky_light.set(index(p), v);
    }
}
