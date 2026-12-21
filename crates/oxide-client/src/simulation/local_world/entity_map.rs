//! World.loadedEntityList, kept with an index of where its solid entities and its dropped items
//! are. A mob, a vehicle or an arrow in flight asks the entities whose boxes may touch its own
//! instead of every entity in the world, most of which, around skeletons, are arrows stuck in
//! the ground; a dropped item asks the items beside it.

use super::*;
use std::{
    cell::RefCell,
    collections::{HashMap, btree_map},
    ops::Deref,
};

/// The index's cells are 1 << CELL_SHIFT blocks across, and as tall as the world.
const CELL_SHIFT: u32 = 2;
/// A box over more cells than this is not filed or searched cell by cell: an entity that wide
/// is always a candidate, and a search that wide takes every indexed entity.
const WIDE: i64 = 256;
/// With more entities than this waiting to be filed again, the index is built anew instead.
const STALE: usize = 4096;

/// What the collision scans look for: mobs, vehicles, falling blocks, lit TNT, fireballs and
/// paintings. Arrows, snowballs, eggs, hooks and dropped items are never among them, so they
/// are not indexed.
pub(super) fn solid(kind: &Kind) -> bool {
    // A mod's creature without a body is in nobody's way.
    if let Kind::Mob(living) = kind
        && living.species.modded().is_some_and(|kind| !kind.body)
    {
        return false;
    }
    matches!(
        kind,
        Kind::Mob(_)
            | Kind::Boat(_)
            | Kind::Minecart(_)
            | Kind::Falling { .. }
            | Kind::Tnt { .. }
            | Kind::Fireball { .. }
            | Kind::Painting { .. }
    )
}

/// The cells a box covers across the ground, both ends included.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Cells {
    x: (i32, i32),
    z: (i32, i32),
}

impl Cells {
    /// Two boxes that `BoundingBox::intersects` share a point, and so the cell under it. A
    /// position that isn't a number lands in cell 0 and touches nothing; one past an i32 stops
    /// at its end, in order still.
    fn of(bb: BoundingBox) -> Self {
        let cell = |v: f64| (v.floor() as i32) >> CELL_SHIFT;
        let span = |a: f64, b: f64| {
            let (a, b) = (cell(a), cell(b));
            (a.min(b), a.max(b))
        };
        Self {
            x: span(bb.min.x, bb.max.x),
            z: span(bb.min.z, bb.max.z),
        }
    }

    fn wide(self) -> bool {
        let across = |(a, b): (i32, i32)| i64::from(b) - i64::from(a) + 1;
        across(self.x) * across(self.z) > WIDE
    }

    fn each(self) -> impl Iterator<Item = (i32, i32)> {
        (self.x.0..=self.x.1).flat_map(move |x| (self.z.0..=self.z.1).map(move |z| (x, z)))
    }
}

/// EntityItem, which only other dropped items look for.
fn dropped(kind: &Kind) -> bool {
    matches!(kind, Kind::Item { .. })
}

/// Where the entities of one sort (`holds`) were when each was last filed. `dirty` holds those
/// that may have moved since; they are filed again before the next search.
struct Index {
    holds: fn(&Kind) -> bool,
    cells: HashMap<(i32, i32), Vec<i32>>,
    /// Every indexed entity with the cells it is filed under, or None among the `wide`.
    filed: HashMap<i32, Option<Cells>>,
    wide: Vec<i32>,
    dirty: Vec<i32>,
    /// Nothing above can be trusted: every entity may have changed.
    stale: bool,
    /// Every search takes every indexed entity, as the scans the index replaced did.
    #[cfg(test)]
    everything: bool,
}

impl Index {
    fn new(holds: fn(&Kind) -> bool) -> Self {
        Self {
            holds,
            cells: HashMap::new(),
            filed: HashMap::new(),
            wide: Vec::new(),
            dirty: Vec::new(),
            stale: false,
            #[cfg(test)]
            everything: false,
        }
    }

    /// `id` may have moved, joined or left.
    fn touch(&mut self, id: i32) {
        if self.stale || self.dirty.last() == Some(&id) {
            return;
        }
        if self.dirty.len() >= STALE {
            self.spoil();
        } else {
            self.dirty.push(id);
        }
    }

    fn spoil(&mut self) {
        self.stale = true;
        self.dirty.clear();
    }

    /// Files `id` where `entity` is now, or takes it out when it is gone or not of this sort.
    fn file(&mut self, id: i32, entity: Option<&Entity>) {
        let want = entity.filter(|e| (self.holds)(&e.kind)).map(|e| {
            let cells = Cells::of(e.bounds());
            (!cells.wide()).then_some(cells)
        });
        let have = self.filed.get(&id).copied();
        if want == have {
            return;
        }
        match have {
            Some(Some(cells)) => {
                for cell in cells.each() {
                    if let Some(list) = self.cells.get_mut(&cell) {
                        list.retain(|&other| other != id);
                        if list.is_empty() {
                            self.cells.remove(&cell);
                        }
                    }
                }
            }
            Some(None) => self.wide.retain(|&other| other != id),
            None => {}
        }
        match want {
            Some(Some(cells)) => {
                for cell in cells.each() {
                    self.cells.entry(cell).or_default().push(id);
                }
            }
            Some(None) => self.wide.push(id),
            None => {}
        }
        match want {
            Some(want) => self.filed.insert(id, want),
            None => self.filed.remove(&id),
        };
    }

    /// Brings the index up to the entities as they are.
    fn settle(&mut self, map: &BTreeMap<i32, Entity>) {
        if self.stale {
            self.cells.clear();
            self.filed.clear();
            self.wide.clear();
            self.stale = false;
            for (&id, entity) in map {
                self.file(id, Some(entity));
            }
            return;
        }
        let mut dirty = std::mem::take(&mut self.dirty);
        for id in dirty.drain(..) {
            self.file(id, map.get(&id));
        }
        self.dirty = dirty;
    }

    /// The entities of this sort whose boxes may touch `area`, into `found` in ID order:
    /// every one whose box intersects it, and others nearby.
    fn near(&mut self, map: &BTreeMap<i32, Entity>, area: BoundingBox, found: &mut Vec<i32>) {
        self.settle(map);
        found.clear();
        let cells = Cells::of(area);
        let all = cells.wide();
        #[cfg(test)]
        let all = all || self.everything;
        if all {
            found.extend(self.filed.keys());
        } else {
            for cell in cells.each() {
                if let Some(list) = self.cells.get(&cell) {
                    found.extend_from_slice(list);
                }
            }
            found.extend_from_slice(&self.wide);
        }
        found.sort_unstable();
        found.dedup();
        // In the tests every search is checked against the scan of every entity it replaces.
        #[cfg(all(test, debug_assertions))]
        for (id, entity) in map {
            assert!(
                !((self.holds)(&entity.kind) && entity.bounds().intersects(area))
                    || found.binary_search(id).is_ok(),
                "the index lost entity {id}"
            );
        }
    }
}

/// The two indexes: the solid entities, and the dropped items.
struct Indexes {
    solid: Index,
    dropped: Index,
}

impl Default for Indexes {
    fn default() -> Self {
        Self {
            solid: Index::new(solid),
            dropped: Index::new(dropped),
        }
    }
}

impl Indexes {
    /// An entity of this kind may have moved, joined or left.
    fn touch(&mut self, id: i32, kind: &Kind) {
        if solid(kind) {
            self.solid.touch(id);
        } else if dropped(kind) {
            self.dropped.touch(id);
        }
    }

    fn spoil(&mut self) {
        self.solid.spoil();
        self.dropped.spoil();
    }
}

/// The entities by ID, in the order they joined. It reads as the BTreeMap it holds; every way
/// to change an entity goes through the methods here, which is what keeps the indexes true: an
/// entity handed out to be changed is filed again before an index is next asked. An entity
/// never turns from one sort into another where it is; a new one joins in its place.
#[derive(Default)]
pub(crate) struct EntityMap {
    map: BTreeMap<i32, Entity>,
    indexes: RefCell<Indexes>,
    revision: u64,
}

impl Deref for EntityMap {
    type Target = BTreeMap<i32, Entity>;
    fn deref(&self) -> &Self::Target {
        &self.map
    }
}

impl<'a> IntoIterator for &'a EntityMap {
    type Item = (&'a i32, &'a Entity);
    type IntoIter = btree_map::Iter<'a, i32, Entity>;
    fn into_iter(self) -> Self::IntoIter {
        self.map.iter()
    }
}

impl<'a> IntoIterator for &'a mut EntityMap {
    type Item = (&'a i32, &'a mut Entity);
    type IntoIter = btree_map::IterMut<'a, i32, Entity>;
    fn into_iter(self) -> Self::IntoIter {
        self.iter_mut()
    }
}

impl EntityMap {
    /// A number that changes whenever an entity may have: while it stays the same, so has
    /// every entity, and what was drawn from them still holds.
    pub(crate) fn revision(&self) -> u64 {
        self.revision
    }

    pub(crate) fn insert(&mut self, id: i32, entity: Entity) -> Option<Entity> {
        self.revision += 1;
        let indexes = self.indexes.get_mut();
        indexes.touch(id, &entity.kind);
        let before = self.map.insert(id, entity);
        if let Some(before) = &before {
            indexes.touch(id, &before.kind);
        }
        before
    }

    pub(crate) fn remove(&mut self, id: &i32) -> Option<Entity> {
        let entity = self.map.remove(id)?;
        self.revision += 1;
        self.indexes.get_mut().touch(*id, &entity.kind);
        Some(entity)
    }

    pub(crate) fn get_mut(&mut self, id: &i32) -> Option<&mut Entity> {
        let entity = self.map.get_mut(id)?;
        self.revision += 1;
        self.indexes.get_mut().touch(*id, &entity.kind);
        Some(entity)
    }

    /// `get_mut` for the entity only if it is `wanted`; one that isn't is left as it was.
    pub(crate) fn get_mut_if(
        &mut self,
        id: i32,
        wanted: impl FnOnce(&Entity) -> bool,
    ) -> Option<&mut Entity> {
        let entity = self.map.get_mut(&id)?;
        if !wanted(entity) {
            return None;
        }
        self.revision += 1;
        self.indexes.get_mut().touch(id, &entity.kind);
        Some(entity)
    }

    pub(crate) fn values_mut(&mut self) -> btree_map::ValuesMut<'_, i32, Entity> {
        self.revision += 1;
        self.indexes.get_mut().spoil();
        self.map.values_mut()
    }

    pub(crate) fn iter_mut(&mut self) -> btree_map::IterMut<'_, i32, Entity> {
        self.revision += 1;
        self.indexes.get_mut().spoil();
        self.map.iter_mut()
    }

    #[cfg(test)]
    pub(crate) fn retain(&mut self, keep: impl FnMut(&i32, &mut Entity) -> bool) {
        self.revision += 1;
        self.indexes.get_mut().spoil();
        self.map.retain(keep);
    }

    pub(crate) fn clear(&mut self) {
        self.revision += 1;
        *self.indexes.get_mut() = Indexes::default();
        self.map.clear();
    }

    /// The solid entities (`solid`) whose boxes may touch `area`, into `found` in ID order:
    /// every one whose box intersects it, and others nearby. The caller looks each up and
    /// asks what it asked of every entity before.
    pub(crate) fn solid_near(&self, area: BoundingBox, found: &mut Vec<i32>) {
        self.indexes.borrow_mut().solid.near(&self.map, area, found);
    }

    /// Has every search take every indexed entity from now on, leaving the caller's own
    /// checks to pick among them as when it scanned the whole list: what the tests compare
    /// the index against.
    #[cfg(test)]
    pub(crate) fn search_everything(&mut self) {
        let indexes = self.indexes.get_mut();
        indexes.solid.everything = true;
        indexes.dropped.everything = true;
    }

    /// `solid_near` for the dropped items.
    pub(crate) fn dropped_near(&self, area: BoundingBox, found: &mut Vec<i32>) {
        self.indexes
            .borrow_mut()
            .dropped
            .near(&self.map, area, found);
    }
}

#[cfg(test)]
mod tests;
