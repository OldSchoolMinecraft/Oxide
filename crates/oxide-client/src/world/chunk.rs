//! Protocol 14 chunks, owned by Oxide. Copy-on-write snapshots are shared with mesh workers.
use glam::IVec3;
use std::{collections::BTreeMap, sync::Arc};
pub const CHUNK_HEIGHT: usize = 128;

/// How one of a mod's blocks is drawn where it stands (`oxide.tiles.look`): boxes as a
/// block's shape has them, which with `solid` are also what bumps into it and what a player
/// points at, as a pipe's centre and arms are. It goes when the block does.
#[derive(Clone, Debug, PartialEq)]
pub struct PlaceLook {
    pub boxes: Vec<crate::mesh::ShapeBox>,
    pub solid: bool,
}

impl PlaceLook {
    /// As a tile's NBT keeps it: `{ solid, boxes = { { x0, y0, z0, x1, y1, z1, t0..t5 } } }`,
    /// a face's tile -1 for the block's own and -2 for none.
    pub fn to_json(&self) -> serde_json::Value {
        let boxes: Vec<_> = (self.boxes.iter())
            .map(|part| {
                let mut numbers: Vec<serde_json::Value> = (part.low.iter().chain(&part.high))
                    .map(|&n| n.into())
                    .collect();
                numbers.extend(part.tiles.iter().map(|tile| match tile {
                    None => (-1).into(),
                    Some(crate::mesh::NO_FACE) => (-2).into(),
                    Some(tile) => (*tile).into(),
                }));
                serde_json::Value::Array(numbers)
            })
            .collect();
        serde_json::json!({ "solid": self.solid, "boxes": boxes })
    }

    pub fn from_json(value: &serde_json::Value) -> Option<Self> {
        let boxes = (value.get("boxes")?.as_array()?.iter())
            .map(|part| {
                let numbers = part.as_array()?;
                let number = |at: usize| numbers.get(at)?.as_f64();
                let corner = |from: usize| -> Option<[f32; 3]> {
                    Some([
                        number(from)? as f32,
                        number(from + 1)? as f32,
                        number(from + 2)? as f32,
                    ])
                };
                let mut tiles = [None; 6];
                for (face, tile) in tiles.iter_mut().enumerate() {
                    *tile = match number(6 + face)? {
                        -1. => None,
                        -2. => Some(crate::mesh::NO_FACE),
                        tile if (0. ..f64::from(crate::assets::ATLAS_TILES)).contains(&tile) => {
                            Some(tile as u16)
                        }
                        _ => return None,
                    };
                }
                Some(crate::mesh::ShapeBox {
                    low: corner(0)?,
                    high: corner(3)?,
                    tiles,
                })
            })
            .collect::<Option<Vec<_>>>()?;
        Some(Self {
            boxes,
            solid: value.get("solid")?.as_bool()?,
        })
    }
}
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
    /// Release 1.0's enchantment tables, or what a mod has for the same number.
    pub tables: Vec<IVec3>,
    pub metadata: Nibbles,
    pub block_light: Nibbles,
    pub sky_light: Nibbles,
    /// Mods' blocks drawn their own way where they stand, by their place in the chunk.
    pub looks: BTreeMap<u16, Arc<PlaceLook>>,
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
            tables: Vec::new(),
            metadata: Nibbles::new(0),
            block_light: Nibbles::new(0),
            sky_light: Nibbles::new(15),
            looks: BTreeMap::new(),
        })
    }
    /// How a mod's block is drawn where it stands, if it was given a look.
    pub fn look(&self, p: IVec3) -> Option<&Arc<PlaceLook>> {
        if self.looks.is_empty() || !(0..CHUNK_HEIGHT as i32).contains(&p.y) {
            return None;
        }
        self.looks.get(&(index(p) as u16))
    }
    /// Gives the block at a place a look, or takes it away. Whether anything changed.
    pub fn set_look(&mut self, p: IVec3, look: Option<Arc<PlaceLook>>) -> bool {
        let at = index(p) as u16;
        match look {
            Some(look) => self
                .looks
                .insert(at, look.clone())
                .is_none_or(|old| old != look),
            None => self.looks.remove(&at).is_some(),
        }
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
        let indexed = |block| {
            matches!(
                block,
                crate::block::SPAWNER | crate::block::PORTAL | crate::late::ENCHANTMENT_TABLE
            )
        };
        if before != id && (indexed(before) || indexed(id)) {
            let local = IVec3::new(p.x.rem_euclid(16), p.y, p.z.rem_euclid(16));
            for (special, positions) in [
                (crate::block::SPAWNER, &mut self.spawners),
                (crate::block::PORTAL, &mut self.portals),
                (crate::late::ENCHANTMENT_TABLE, &mut self.tables),
            ] {
                if id == special {
                    positions.push(local);
                } else if before == special {
                    positions.retain(|&pos| pos != local);
                }
            }
        }
        // A look is the block's that was given it.
        if before != id && !self.looks.is_empty() {
            self.looks.remove(&(i as u16));
        }
        self.block[i] = id;
        self.metadata.set(i, meta);
    }
    pub fn rebuild_special_blocks(&mut self) {
        self.spawners.clear();
        self.portals.clear();
        self.tables.clear();
        for (index, &id) in self.block.iter().enumerate() {
            let positions = match id {
                crate::block::SPAWNER => &mut self.spawners,
                crate::block::PORTAL => &mut self.portals,
                crate::late::ENCHANTMENT_TABLE => &mut self.tables,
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
