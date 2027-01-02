//! The chunk provider (ChunkProviderLoadOrGenerate): which chunks exist around the player, loading and
//! installing them, streaming them to the renderer, autosaving and unloading.

use super::*;
use crate::settings::{KEEP_EXTRA_CHUNKS, MAX_VIEW_CHUNKS};
use std::collections::HashMap;

/// Keep the traditional square nearby. At extended distances skip the corners
/// beyond radial fog. Count from the closest edges so walking across the
/// player's chunk never exposes a gap at the edge of the view.
fn within(key: ChunkKey, centre: ChunkKey, radius: i32, rounded: bool) -> bool {
    let x = (key.0 - centre.0).abs();
    let z = (key.1 - centre.1).abs();
    if x.max(z) > radius {
        return false;
    }
    !rounded || (x - 1).max(0).pow(2) + (z - 1).max(0).pow(2) <= radius * radius
}

/// The keys of everything filed by its block (`tile_key`) in a chunk's columns, among others of
/// the chunks to either side along Z, which are to be told apart.
fn columns((x, _): ChunkKey) -> std::ops::RangeInclusive<(i32, i32, i32)> {
    (x * 16, i32::MIN, i32::MIN)..=(x * 16 + 15, i32::MAX, i32::MAX)
}

/// What of `map` is in the chunk, in its order.
fn in_chunk<T>(
    map: &BTreeMap<(i32, i32, i32), T>,
    key: ChunkKey,
) -> impl Iterator<Item = (IVec3, &T)> {
    map.range(columns(key))
        .filter(move |((_, _, z), _)| z >> 4 == key.1)
        .map(|(&(x, y, z), value)| (IVec3::new(x, y, z), value))
}

/// Takes what is in the chunk out of `map`.
fn take_chunk<T>(map: &mut BTreeMap<(i32, i32, i32), T>, key: ChunkKey) -> Vec<(IVec3, T)> {
    let places: Vec<_> = in_chunk(map, key).map(|(p, _)| p).collect();
    (places.into_iter())
        .filter_map(|p| Some((p, map.remove(&tile_key(p))?)))
        .collect()
}

impl LocalWorld {
    pub(super) fn prefetch_build(
        &mut self,
        next: usize,
        key: impl Fn(usize) -> ChunkKey,
    ) -> Result<()> {
        self.generating.collect();
        for k in (next..(next + saving::PREFETCH).min(BUILT)).map(key) {
            if !self.terrain.chunks.contains_key(&k) {
                self.ask_for_chunk(k)?;
            }
        }
        Ok(())
    }

    pub(crate) fn set_view(&mut self, view: i32, retention: i32) {
        self.view = view.clamp(TICKED, MAX_VIEW_CHUNKS);
        let limit = retention.clamp(TICKED, MAX_VIEW_CHUNKS + KEEP_EXTRA_CHUNKS);
        if limit != self.chunk_limit {
            self.chunk_limit = limit;
            self.stream_origin = None;
        }
    }

    /// Every chunk within `radius` of spawn in a new world of this seed, decorated and lit,
    /// as a session has them once they have all streamed in.
    #[cfg(test)]
    pub(crate) fn surveyed(seed: &str, radius: i32) -> Result<(crate::terrain::Terrain, DVec3)> {
        Self::surveyed_after(seed, radius, |_| ())
    }

    /// `surveyed`, once `change` has been made to the world and it is lit again.
    #[cfg(test)]
    pub(crate) fn surveyed_after(
        seed: &str,
        radius: i32,
        change: impl FnOnce(&mut Self),
    ) -> Result<(crate::terrain::Terrain, DVec3)> {
        let dir = std::env::temp_dir().join(format!(
            "oxide-survey-{seed}-{radius}-{}",
            std::process::id()
        ));
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let mut world = Self::open_seeded(&dir, "Survey", seed, 0, &cancel, 173)?;
        world.set_view(radius, radius + KEEP_EXTRA_CHUNKS);
        while !world.streamed() {
            world.stream(Duration::from_millis(50))?;
            world.light(Duration::from_millis(50));
            std::thread::yield_now();
        }
        light_queue::drain(&mut world);
        change(&mut world);
        light_queue::drain(&mut world);
        let found = (
            std::mem::replace(&mut world.terrain, crate::terrain::Terrain::empty()),
            world.player.feet,
        );
        drop(world);
        std::fs::remove_dir_all(dir)?;
        Ok(found)
    }

    pub(super) fn in_window(&self, key: ChunkKey) -> bool {
        (key.0 - self.centre.0).abs() <= self.chunk_limit
            && (key.1 - self.centre.1).abs() <= self.chunk_limit
            || self.near_guest(key, true)
    }

    /// ChunkProviderLoadOrGenerate.provideChunk: read or generate the chunk, then populate the
    /// chunks that now have their +X and +Z neighbours.
    pub(super) fn load(&mut self, key: ChunkKey) -> Result<()> {
        if self.terrain.chunks.contains_key(&key) || !self.finding_spawn && !self.in_window(key) {
            return Ok(());
        }
        let saved = self.saving.read(key);
        self.collect_unloads()?;
        self.prefetch.remove(&key);
        self.install_chunk(key, saved);
        Ok(())
    }

    pub(super) fn install_chunk(&mut self, key: ChunkKey, saved: Result<Option<LoadedChunk>>) {
        match saved {
            Ok(Some(loaded)) => self.join_loaded(key, loaded),
            result => {
                // A chunk that can't be read is generated again (func_542_c prints and gives up).
                if let Err(error) = result {
                    eprintln!("Chunk {key:?} could not be read, generating it: {error:#}");
                }
                let chunk = self
                    .generating
                    .take(&self.generator, key)
                    .unwrap_or_else(|| {
                        let started = Instant::now();
                        let chunk = self.generator.chunk(key.0, key.1);
                        self.generated_here.0 += 1;
                        self.generated_here.1 += started.elapsed();
                        chunk
                    });
                self.generator.provided(key.0, key.1);
                self.terrain.chunks.insert(key, chunk);
                self.modified.insert(key);
            }
        }
        light_queue::added(self, key);
        self.changed.insert(key);
        let generator = self.generator.clone();
        decoration::decorate_around(self, &generator, key);
    }

    /// Whether this is a falling block that has not begun to fall: at rest in the middle of
    /// the block it is made from.
    fn never_fell(&self, entity: &Entity) -> bool {
        let Kind::Falling { block, .. } = entity.kind else {
            return false;
        };
        let cell = entity.position.floor();
        entity.motion.velocity == DVec3::ZERO
            && entity.position == cell + DVec3::splat(0.5)
            && block != block::AIR
            && self.terrain.block(cell.as_ivec3()) == block
    }

    /// Chunk.onChunkLoad for a chunk read from its save: it joins the world, with its
    /// entities, tile entities and signs.
    pub(super) fn join_loaded(&mut self, key: ChunkKey, mut loaded: LoadedChunk) {
        self.terrain.chunks.insert(key, loaded.chunk);
        // Chunk.onChunkLoad: its entities join the world; other kinds wait in the NBT.
        let entities = loaded.extra.list("Entities").to_vec();
        if !entities.is_empty() {
            let mut kept = Vec::new();
            for tag in entities {
                let seed = self.entity_seeds.long() as u64;
                // World.addLoadedEntities joins them wherever they are.
                match Entity::from_nbt(&tag, seed) {
                    // Made where no entity moved, as earlier versions did, and never moved: the
                    // block is still a block, and is to fall by itself (`spawn_falling`).
                    Some(entity) if self.never_fell(&entity) => {
                        let p = entity.position.floor().as_ivec3();
                        let id = self.terrain.block(p);
                        let when = self.time + block_update::tick_rate(id);
                        self.ticks.wait(p, id, when);
                    }
                    Some(entity) => self.join(entity),
                    None => kept.push(tag),
                }
            }
            loaded.extra.set("Entities", Tag::List(10, kept));
        }
        // Containers and note blocks are kept live; other tile entities wait in the NBT.
        let tiles = loaded.extra.list("TileEntities").to_vec();
        if !tiles.is_empty() {
            let mut kept = Vec::new();
            for tag in tiles {
                if tag.string("id") == crate::content::MOD_TILE_ID {
                    let p = IVec3::new(tag.int("x"), tag.int("y"), tag.int("z"));
                    match serde_json::from_str(tag.string("data")) {
                        Ok(data) if chunk_of(p) == key => {
                            let tile = crate::content::ModTile {
                                owner: tag.string("mod").to_owned(),
                                data: Arc::new(data),
                            };
                            self.mod_events
                                .push(crate::content::WorldEvent::TileLoaded {
                                    at: p.to_array(),
                                    owner: tile.owner.clone(),
                                    block: self.terrain.block_state(p),
                                    data: tile.data.clone(),
                                });
                            self.mod_tiles.insert(tile_key(p), tile);
                            let look = serde_json::from_str(tag.string("look"))
                                .ok()
                                .and_then(|look| crate::chunk::PlaceLook::from_json(&look));
                            if let Some(look) = look {
                                self.set_chunk_look(p, Some(Arc::new(look)));
                            }
                        }
                        _ => kept.push(tag),
                    }
                    continue;
                }
                match Tile::from_nbt(&tag) {
                    // Chunk.setChunkBlockTileEntity drops one off a container.
                    Some((p, _)) if !container(self.terrain.block(p)) => {}
                    Some((p, tile)) if chunk_of(p) == key => self.insert_tile(p, tile),
                    _ => kept.push(tag),
                }
            }
            loaded.extra.set("TileEntities", Tag::List(10, kept));
        }
        for (p, lines) in loaded.signs {
            if chunk_of(p) == key {
                self.terrain.update_sign(p, lines);
            }
        }
        self.extra.insert(key, loaded.extra);
        self.saved_at.insert(key, self.time);
    }

    pub(super) fn ask_for_chunk(&mut self, key: ChunkKey) -> Result<()> {
        if let std::collections::btree_map::Entry::Vacant(entry) = self.prefetch.entry(key)
            && let Some(reply) = self.saving.prefetch(key)?
        {
            entry.insert(saving::Prefetched::Reading(reply));
        }
        // Start every completed miss, including ones behind a pending install.
        if matches!(
            self.prefetch
                .get_mut(&key)
                .and_then(saving::Prefetched::poll),
            Some(Ok(None))
        ) {
            self.generating.ask(&self.generator, key);
        }
        Ok(())
    }

    /// True when the chunk is ready, already installed, or outside the load window.
    pub(super) fn install_prefetched(&mut self, key: ChunkKey) -> bool {
        if self.terrain.chunks.contains_key(&key) || !self.in_window(key) {
            self.prefetch.remove(&key);
            return true;
        }
        if !self.ready(key) {
            return false;
        }
        let Some(saving::Prefetched::Ready(saved)) = self.prefetch.remove(&key) else {
            unreachable!("prefetched result was available");
        };
        self.install_chunk(key, saved);
        true
    }

    /// Whether a chunk's save has been read and, if it has none, the chunk was made (or
    /// there is no worker to make it).
    pub(super) fn ready(&mut self, key: ChunkKey) -> bool {
        if self.unloading.contains_key(&key) {
            return false;
        }
        let Some(saved) = self.prefetch.get_mut(&key).and_then(|read| read.poll()) else {
            return false;
        };
        if matches!(saved, Ok(None))
            && !self.generating.made_by(&self.generator, key)
            && self.generating.ask(&self.generator, key)
        {
            return false;
        }
        true
    }

    fn signs_in(&self, key: ChunkKey) -> Vec<(IVec3, [String; 4])> {
        self.terrain
            .signs_in(key)
            .map(|((x, y, z), lines)| (IVec3::new(x, y, z), lines.clone()))
            .collect()
    }

    /// The chunk each entity stands in, and those in each, in their order.
    fn entities_by_chunk(&self) -> HashMap<ChunkKey, Vec<i32>> {
        let mut found: HashMap<_, Vec<_>> = HashMap::new();
        for (&id, entity) in &self.entities {
            let key = chunk_of(entity.position.floor().as_ivec3());
            found.entry(key).or_default().push(id);
        }
        found
    }

    fn chunk_snapshot(&self, key: ChunkKey) -> Option<saving::ChunkSnapshot> {
        let standing = (self.entities.iter())
            .filter(|(_, e)| chunk_of(e.position.floor().as_ivec3()) == key)
            .map(|(&id, _)| id);
        self.snapshot_with(key, standing)
    }

    /// The chunk as it is to be saved, with the entities `standing` in it.
    fn snapshot_with(
        &self,
        key: ChunkKey,
        standing: impl IntoIterator<Item = i32>,
    ) -> Option<saving::ChunkSnapshot> {
        let chunk = self.terrain.chunks.get(&key)?.clone();
        let mut extra = self
            .extra
            .get(&key)
            .cloned()
            .unwrap_or_else(|| Tag::Compound(Vec::new()));
        // Chunk.entities: those standing in this chunk, after the kinds Oxide keeps as NBT.
        let mut entities = extra.list("Entities").to_vec();
        entities.extend(
            (standing.into_iter())
                .filter_map(|id| self.entities.get(&id))
                .filter(|e| !e.dead && e.saved())
                .map(Entity::to_nbt),
        );
        extra.set("Entities", Tag::List(10, entities));
        let mut tiles = extra.list("TileEntities").to_vec();
        tiles.extend(in_chunk(&self.tiles, key).map(|(p, tile)| tile.to_nbt(p)));
        tiles.extend(in_chunk(&self.mod_tiles, key).map(|(p, tile)| {
            let IVec3 { x, y, z } = p;
            let mut tag = vec![
                ("id".into(), Tag::String(crate::content::MOD_TILE_ID.into())),
                ("x".into(), Tag::Int(x)),
                ("y".into(), Tag::Int(y)),
                ("z".into(), Tag::Int(z)),
                ("mod".into(), Tag::String(tile.owner.clone())),
                ("data".into(), Tag::String(tile.data.to_string())),
            ];
            if let Some(look) = self.terrain.look(p) {
                tag.push(("look".into(), Tag::String(look.to_json().to_string())));
            }
            Tag::Compound(tag)
        }));
        extra.set("TileEntities", Tag::List(10, tiles));
        Some(saving::ChunkSnapshot {
            key,
            chunk,
            extra,
            signs: self.signs_in(key),
            time: self.time,
        })
    }

    pub(super) fn collect_autosave(&mut self) {
        let Some(result) = self
            .autosave
            .as_ref()
            .and_then(|save| saving::poll_write(&save.reply))
        else {
            return;
        };
        let saved = self.autosave.take().unwrap();
        match result {
            Ok(()) => {
                for key in saved.keys {
                    if self.terrain.chunks.contains_key(&key) {
                        self.saved_at.insert(key, saved.time);
                    }
                }
            }
            Err(error) => {
                self.modified.extend(
                    saved
                        .keys
                        .into_iter()
                        .filter(|key| self.terrain.chunks.contains_key(key)),
                );
                eprintln!("Autosave failed: {error:#}");
            }
        }
    }

    /// Chunk.needsSaving: modified, or holding entities and not saved this tick (`all`) or
    /// for 600 ticks.
    pub(super) fn needs_saving(&self, key: ChunkKey, all: bool) -> bool {
        let saved = self.saved_at.get(&key).copied().unwrap_or(0);
        let due = if all {
            self.time != saved
        } else {
            self.time >= saved + 600
        };
        self.modified.contains(&key) || self.occupied.contains(&key) && due
    }

    /// World.saveWorld: the level with the player, then ChunkProviderLoadOrGenerate.saveChunks,
    /// which writes at most two chunks that need it unless saving everything.
    pub(crate) fn save(&mut self, all: bool) -> Result<()> {
        self.collect_autosave();
        if !all && self.autosave.is_some() {
            return Ok(());
        }
        (self.player.motion, self.player.on_ground) = (self.motion, self.on_ground);
        self.save.save_player(&self.player)?;
        self.save.set_weather(&self.weather);
        let level = self.save.level_snapshot(self.time);
        // Modified chunks first, so the entities' chunks can't keep them waiting.
        let entities = self.occupied.difference(&self.modified);
        let keys: Vec<_> = self
            .modified
            .iter()
            .chain(entities)
            .copied()
            .filter(|&key| self.needs_saving(key, all))
            .take(if all { usize::MAX } else { 2 })
            .collect();
        let chunks = keys.iter().filter_map(|&key| self.chunk_snapshot(key));
        if all {
            // Recover unacknowledged writes with the newest state available for
            // each key. A live chunk can have changed again since it was queued.
            let mut chunks: BTreeMap<_, _> =
                chunks.map(|chunk| (chunk.key, Arc::new(chunk))).collect();
            for (&key, pending) in &self.unloading {
                chunks.entry(key).or_insert_with(|| {
                    self.chunk_snapshot(key)
                        .map_or_else(|| pending.snapshot.clone(), Arc::new)
                });
            }
            if let Some(saved) = &self.autosave {
                for &key in &saved.keys {
                    if let std::collections::btree_map::Entry::Vacant(entry) = chunks.entry(key)
                        && let Some(chunk) = self.chunk_snapshot(key)
                    {
                        entry.insert(Arc::new(chunk));
                    }
                }
            }
            let saved_keys: Vec<_> = chunks.keys().copied().collect();
            self.saving
                .save_all(level, chunks.into_values().collect())?;
            self.autosave = None;
            self.unloading.clear();
            for key in saved_keys {
                if self.terrain.chunks.contains_key(&key) {
                    self.modified.remove(&key);
                    self.saved_at.insert(key, self.time);
                }
            }
        } else if let Some(reply) = self.saving.autosave(level, chunks.collect())? {
            // Hand off this dirty state at submission so any subsequent mutation
            // re-adds it. A successful reply never clears the newer dirty flag.
            for key in &keys {
                self.modified.remove(key);
            }
            self.autosave = Some(saving::Autosave {
                reply,
                time: self.time,
                keys,
            });
        }
        Ok(())
    }

    pub(super) fn collect_unloads(&mut self) -> Result<()> {
        let mut failure = None;
        self.unloading
            .retain(|&key, pending| match saving::poll_write(&pending.reply) {
                None => true,
                Some(Ok(())) => false,
                Some(Err(error)) => {
                    failure = Some(error.context(format!("Saving outgoing chunk {key:?}")));
                    true
                }
            });
        failure.map_or(Ok(()), Err)
    }

    /// Replan only after movement or a settings change. In particular, a full
    /// save queue must not cause another scan of thousands of chunks each frame.
    pub(super) fn plan_stream(&mut self) {
        let radius = self.view.min(self.chunk_limit);
        let window = (self.centre, radius);
        if self.stream_origin == Some(window) && self.stream_guests == self.guest_centres {
            return;
        }
        self.stream_origin = Some(window);
        self.stream_guests.clone_from(&self.guest_centres);
        let guests = &self.stream_guests;
        let guest = |key: ChunkKey, radius: i32| {
            (guests.iter()).any(|&centre| within(key, centre, radius, false))
        };
        let rounded = radius > 16;
        let centre @ (cx, cz) = self.centre;
        let limit = self.chunk_limit;
        self.stream_departures.clear();
        self.stream_departures.extend(
            self.terrain.chunks.keys().copied().filter(|&key| {
                !within(key, centre, limit, rounded) && !guest(key, seats::GUEST_KEEP)
            }),
        );
        self.stream_wanted.clear();
        // What is nearest anybody comes first, and a chunk near two of them once.
        let rank = |key: ChunkKey| {
            let far = |c: ChunkKey| (key.0 - c.0).pow(2) + (key.1 - c.1).pow(2);
            guests.iter().fold(far(centre), |best, &c| best.min(far(c)))
        };
        for x in -radius..=radius {
            for z in -radius..=radius {
                let key = (cx + x, cz + z);
                if within(key, centre, radius, rounded)
                    && !self.terrain.chunks.contains_key(&key)
                    && !self.settling.has(key)
                {
                    self.stream_wanted.insert((rank(key), key));
                }
            }
        }
        for &(gx, gz) in guests {
            for x in -GUEST_VIEW..=GUEST_VIEW {
                for z in -GUEST_VIEW..=GUEST_VIEW {
                    let key = (gx + x, gz + z);
                    if !self.terrain.chunks.contains_key(&key) && !self.settling.has(key) {
                        self.stream_wanted.insert((rank(key), key));
                    }
                }
            }
        }
        if self.building.is_empty() {
            self.prefetch
                .retain(|&key, _| within(key, centre, radius, rounded) || guest(key, GUEST_VIEW));
        }
    }

    /// Spread both save snapshots and renderer invalidations over frames.
    pub(super) fn unload_some(&mut self, started: Instant, budget: Duration) -> Result<()> {
        if self.stream_departures.is_empty() {
            return Ok(());
        }
        // Looked for once for all that leave now: nothing moves in between.
        let mut standing = self.entities_by_chunk();
        for _ in 0..saving::DEPARTURES {
            let Some(&key) = self.stream_departures.last() else {
                break;
            };
            if started.elapsed() >= budget {
                break;
            }
            let autosaving = self
                .autosave
                .as_ref()
                .is_some_and(|save| save.keys.contains(&key));
            let left = standing.remove(&key).unwrap_or_default();
            if (autosaving || self.needs_saving(key, true))
                && let Some(snapshot) =
                    (self.snapshot_with(key, left.iter().copied())).map(Arc::new)
            {
                let Some(reply) = self.saving.write_chunk(snapshot.clone())? else {
                    // The outgoing chunk is still live. Resume after the worker
                    // has freed queue space.
                    break;
                };
                self.unloading
                    .insert(key, saving::PendingUnload { snapshot, reply });
            }
            if let Some(save) = &mut self.autosave {
                save.keys.retain(|&pending| pending != key);
            }
            self.modified.remove(&key);
            self.occupied.remove(&key);
            self.saved_at.remove(&key);
            if let Some(chunk) = self.terrain.chunks.remove(&key) {
                self.settling.let_go(chunk);
            }
            self.loaded_areas.clear();
            // Chunk.onChunkUnload: its entities leave the world.
            for id in left {
                self.entities.remove(&id);
                self.gone.push((id, None));
            }
            take_chunk(&mut self.tiles, key);
            take_chunk(&mut self.serials, key);
            let powered: Vec<_> = (self.mod_power.range(columns(key)))
                .filter(|(_, _, z)| z >> 4 == key.1)
                .copied()
                .collect();
            for at in powered {
                self.mod_power.remove(&at);
            }
            for (at, tile) in take_chunk(&mut self.mod_tiles, key) {
                self.mod_events
                    .push(crate::content::WorldEvent::TileUnloaded {
                        at: at.to_array(),
                        owner: tile.owner,
                    });
            }
            take_chunk(&mut self.terrain.pistons, key);
            take_chunk(&mut self.terrain.spawners, key);
            self.terrain.unload_signs(key);
            self.extra.remove(&key);
            self.changed.insert(key);
            self.stream_departures.pop();
        }
        self.settling.tell();
        Ok(())
    }

    pub(crate) fn stream(&mut self, budget: Duration) -> Result<()> {
        let started = Instant::now();
        self.collect_autosave();
        self.collect_unloads()?;
        self.gather();
        self.plan_stream();
        self.generating.collect();
        self.take_settled(started, budget);
        // What has been settled, or came some other way, is wanted no more.
        while let Some(&entry) = self.stream_wanted.first()
            && self.terrain.chunks.contains_key(&entry.1)
        {
            self.stream_wanted.remove(&entry);
        }
        let wanted: Vec<_> = self
            .stream_wanted
            .iter()
            .take(saving::PREFETCH)
            .copied()
            .collect();
        for &(_, key) in &wanted {
            if !self.terrain.chunks.contains_key(&key) {
                self.ask_for_chunk(key)?;
            }
        }
        // Make progress on nearby arrivals even when outgoing saves are backed up.
        self.unload_some(started, budget / 2)?;
        let wanted: Vec<_> = (wanted.into_iter())
            .filter(|(_, key)| !self.terrain.chunks.contains_key(key))
            .collect();
        let next: Vec<_> = wanted.iter().map(|&(_, key)| key).collect();
        let lined = self.settle_next(&next);
        // What is in line is wanted no more: it comes, or is planned for again.
        for entry in &wanted[..lined.unwrap_or(0)] {
            self.stream_wanted.remove(entry);
        }
        for entry @ (_, key) in wanted {
            if lined.is_some() || started.elapsed() >= budget || self.lights.len() > LIGHT_STALL {
                break;
            }
            if self.install_prefetched(key) {
                self.stream_wanted.remove(&entry);
            } else {
                // Parallel generation must not randomize decoration order.
                break;
            }
        }
        // Keeps what's near the players and what a loading screen still has to build.
        let near =
            |k: ChunkKey, c: ChunkKey, r: i32| (k.0 - c.0).abs() <= r && (k.1 - c.1).abs() <= r;
        let centre = self.centre;
        let building = self.building.first().map(|b| current_chunk(b.centre));
        let limit = self.chunk_limit;
        let guests = &self.guest_centres;
        self.generating.retain(|k| {
            near(k, centre, limit)
                || building.is_some_and(|c| near(k, c, BUILT_RADIUS))
                || guests.iter().any(|&c| near(k, c, seats::GUEST_KEEP))
        });
        Ok(())
    }

    /// Whether a chunk at `key` belongs to the view, so that it is on its way if it is not
    /// there.
    pub(crate) fn awaits(&self, key: ChunkKey) -> bool {
        (self.stream_origin)
            .is_some_and(|(centre, radius)| within(key, centre, radius, radius > 16))
    }

    /// Whether every chunk of the view has joined the world.
    pub(crate) fn streamed(&self) -> bool {
        self.stream_origin.is_some() && self.stream_wanted.is_empty() && !self.settling.busy()
    }

    /// Cumulative chunk generation on the worker and on the game thread.
    pub(crate) fn generation_timing(&self) -> crate::frame_metrics::LocalTiming {
        let ms = |(n, t): (u64, Duration)| (n, t.as_secs_f64() * 1000.);
        crate::frame_metrics::LocalTiming {
            generated_worker: ms(self.generating.made_total),
            generated_main: ms(self.generated_here),
            ..Default::default()
        }
    }
}
