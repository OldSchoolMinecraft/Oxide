//! The loaded chunks by their place. Every block read goes through here, so finding one is a
//! look into a table and not a walk down a tree; the tree beside it keeps the order they are
//! gone through in, which is the order of their places, as it was before there was a table.
use crate::{chunk::Chunk, terrain::ChunkPos};
use std::{
    collections::{BTreeMap, btree_map},
    ops::{Index, RangeInclusive},
    sync::Arc,
};

/// The table is this many chunks wide each way: more than the furthest view keeps, so that
/// no two chunks about one player share a place in it.
const WIDTH: usize = 128;
/// Up to this many are found by looking at each: a mesh's nine need no table.
const FEW: usize = 16;
const NONE: u16 = u16::MAX;

#[derive(Clone, Default)]
pub struct ChunkMap {
    chunks: Vec<(ChunkPos, Arc<Chunk>)>,
    order: BTreeMap<ChunkPos, usize>,
    /// Where in `chunks` each is; empty while there are few.
    table: Vec<u16>,
    /// Two chunks have wanted one place in the table, or there were too many for it, so one
    /// that is not there may still be in `order`.
    crowded: bool,
}

fn place((x, z): ChunkPos) -> usize {
    (x as usize % WIDTH) * WIDTH + z as usize % WIDTH
}

impl ChunkMap {
    pub fn new() -> Self {
        Self::default()
    }

    fn find(&self, key: ChunkPos) -> Option<usize> {
        if self.table.is_empty() {
            return self.chunks.iter().position(|(at, _)| *at == key);
        }
        let at = self.table[place(key)];
        if at != NONE && self.chunks[usize::from(at)].0 == key {
            return Some(at.into());
        }
        if self.crowded {
            self.order.get(&key).copied()
        } else {
            None
        }
    }

    /// Notes in the table that `key` is at `at`.
    fn note(&mut self, key: ChunkPos, at: usize) {
        if self.table.is_empty() {
            return;
        }
        let old = self.table[place(key)];
        let taken = self.chunks.get(usize::from(old));
        if taken.is_some_and(|(other, _)| *other != key) || at >= usize::from(NONE) {
            self.crowded = true;
        }
        self.table[place(key)] = u16::try_from(at).unwrap_or(NONE);
    }

    pub fn get(&self, key: &ChunkPos) -> Option<&Arc<Chunk>> {
        self.find(*key).map(|at| &self.chunks[at].1)
    }

    pub fn get_mut(&mut self, key: &ChunkPos) -> Option<&mut Arc<Chunk>> {
        self.find(*key).map(|at| &mut self.chunks[at].1)
    }

    pub fn contains_key(&self, key: &ChunkPos) -> bool {
        self.find(*key).is_some()
    }

    pub fn insert(&mut self, key: ChunkPos, chunk: Arc<Chunk>) -> Option<Arc<Chunk>> {
        if let Some(old) = self.get_mut(&key) {
            return Some(std::mem::replace(old, chunk));
        }
        let at = self.chunks.len();
        self.chunks.push((key, chunk));
        self.order.insert(key, at);
        if self.table.is_empty() && self.chunks.len() > FEW {
            self.table = vec![NONE; WIDTH * WIDTH];
            for at in 0..self.chunks.len() {
                self.note(self.chunks[at].0, at);
            }
        } else {
            self.note(key, at);
        }
        None
    }

    pub fn remove(&mut self, key: &ChunkPos) -> Option<Arc<Chunk>> {
        let at = self.find(*key)?;
        self.order.remove(key);
        if !self.table.is_empty() && usize::from(self.table[place(*key)]) == at {
            self.table[place(*key)] = NONE;
        }
        // The last one takes its place.
        let last = self.chunks.len() - 1;
        if at != last {
            let moved = self.chunks[last].0;
            self.order.insert(moved, at);
            if !self.table.is_empty() && usize::from(self.table[place(moved)]) == last {
                self.table[place(moved)] = u16::try_from(at).unwrap_or(NONE);
            }
        }
        Some(self.chunks.swap_remove(at).1)
    }

    /// The chunk at `key`, one made by `make` if there was none.
    pub fn get_or_insert_with(
        &mut self,
        key: ChunkPos,
        make: impl FnOnce() -> Arc<Chunk>,
    ) -> &mut Arc<Chunk> {
        let at = self.find(key).unwrap_or_else(|| {
            self.insert(key, make());
            self.chunks.len() - 1
        });
        &mut self.chunks[at].1
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub fn len(&self) -> usize {
        self.chunks.len()
    }

    pub fn is_empty(&self) -> bool {
        self.chunks.is_empty()
    }

    pub fn iter(&self) -> Iter<'_> {
        Iter {
            chunks: &self.chunks,
            order: self.order.iter(),
        }
    }

    pub fn keys(&self) -> btree_map::Keys<'_, ChunkPos, usize> {
        self.order.keys()
    }

    pub fn values(&self) -> impl Iterator<Item = &Arc<Chunk>> {
        self.iter().map(|(_, chunk)| chunk)
    }

    pub fn range(
        &self,
        keys: RangeInclusive<ChunkPos>,
    ) -> impl Iterator<Item = (&ChunkPos, &Arc<Chunk>)> {
        (self.order.range(keys)).map(|(key, &at)| (key, &self.chunks[at].1))
    }
}

/// The chunks in the order of their places.
pub struct Iter<'a> {
    chunks: &'a [(ChunkPos, Arc<Chunk>)],
    order: btree_map::Iter<'a, ChunkPos, usize>,
}

impl<'a> Iterator for Iter<'a> {
    type Item = (&'a ChunkPos, &'a Arc<Chunk>);
    fn next(&mut self) -> Option<Self::Item> {
        (self.order.next()).map(|(key, &at)| (key, &self.chunks[at].1))
    }
    fn size_hint(&self) -> (usize, Option<usize>) {
        self.order.size_hint()
    }
}

impl<'a> IntoIterator for &'a ChunkMap {
    type Item = (&'a ChunkPos, &'a Arc<Chunk>);
    type IntoIter = Iter<'a>;
    fn into_iter(self) -> Iter<'a> {
        self.iter()
    }
}

impl IntoIterator for ChunkMap {
    type Item = (ChunkPos, Arc<Chunk>);
    type IntoIter = std::vec::IntoIter<(ChunkPos, Arc<Chunk>)>;
    fn into_iter(mut self) -> Self::IntoIter {
        self.chunks.sort_unstable_by_key(|&(key, _)| key);
        self.chunks.into_iter()
    }
}

impl Index<&ChunkPos> for ChunkMap {
    type Output = Arc<Chunk>;
    fn index(&self, key: &ChunkPos) -> &Arc<Chunk> {
        self.get(key).expect("the chunk is loaded")
    }
}

impl FromIterator<(ChunkPos, Arc<Chunk>)> for ChunkMap {
    fn from_iter<T: IntoIterator<Item = (ChunkPos, Arc<Chunk>)>>(chunks: T) -> Self {
        let mut map = Self::new();
        for (key, chunk) in chunks {
            map.insert(key, chunk);
        }
        map
    }
}

impl<const N: usize> From<[(ChunkPos, Arc<Chunk>); N]> for ChunkMap {
    fn from(chunks: [(ChunkPos, Arc<Chunk>); N]) -> Self {
        chunks.into_iter().collect()
    }
}

#[cfg(test)]
mod tests;
