//! The chunk provider (ChunkProviderLoadOrGenerate): which chunks exist around the player, loading and
//! installing them, streaming them to the renderer, autosaving and unloading.

use super::*;

impl LocalWorld {
    pub(crate) fn set_view(&mut self, view: i32, retention: i32) {
        self.view = view;
        let limit = retention.clamp(TICKED, WINDOW);
        if limit != self.chunk_limit {
            self.chunk_limit = limit;
            self.stream_origin = None;
        }
    }

    fn in_window(&self, key: ChunkKey) -> bool {
        (key.0 - self.centre.0).abs() <= self.chunk_limit
            && (key.1 - self.centre.1).abs() <= self.chunk_limit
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

    fn install_chunk(&mut self, key: ChunkKey, saved: Result<Option<LoadedChunk>>) {
        match saved {
            Ok(Some(mut loaded)) => {
                self.terrain.chunks.insert(key, loaded.chunk);
                // Chunk.onChunkLoad: its entities join the world; other kinds wait in the NBT.
                let entities = loaded.extra.list("Entities").to_vec();
                if !entities.is_empty() {
                    let mut kept = Vec::new();
                    for tag in entities {
                        let seed = self.entity_seeds.long() as u64;
                        // World.addLoadedEntities joins them wherever they are.
                        match Entity::from_nbt(&tag, seed) {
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

    pub(super) fn ask_for_chunk(&mut self, key: ChunkKey) -> Result<()> {
        if let std::collections::btree_map::Entry::Vacant(entry) = self.prefetch.entry(key)
            && let Some(reply) = self.saving.prefetch(key)?
        {
            entry.insert(saving::Prefetched::Reading(reply));
        }
        Ok(())
    }

    /// True when the chunk is ready, already installed, or outside the load window.
    pub(super) fn install_prefetched(&mut self, key: ChunkKey) -> bool {
        if self.terrain.chunks.contains_key(&key) || !self.in_window(key) {
            self.prefetch.remove(&key);
            return true;
        }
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
        let Some(saving::Prefetched::Ready(saved)) = self.prefetch.remove(&key) else {
            unreachable!("prefetched result was available");
        };
        self.install_chunk(key, saved);
        true
    }

    fn signs_in(&self, key: ChunkKey) -> Vec<(IVec3, [String; 4])> {
        self.terrain
            .signs_in(key)
            .map(|((x, y, z), lines)| (IVec3::new(x, y, z), lines.clone()))
            .collect()
    }

    fn chunk_snapshot(&self, key: ChunkKey) -> Option<saving::ChunkSnapshot> {
        let chunk = self.terrain.chunks.get(&key)?.clone();
        let mut extra = self
            .extra
            .get(&key)
            .cloned()
            .unwrap_or_else(|| Tag::Compound(Vec::new()));
        // Chunk.entities: those standing in this chunk, after the kinds Oxide keeps as NBT.
        let mut entities = extra.list("Entities").to_vec();
        entities.extend(
            self.entities
                .values()
                .filter(|e| !e.dead && e.saved() && chunk_of(e.position.floor().as_ivec3()) == key)
                .map(Entity::to_nbt),
        );
        extra.set("Entities", Tag::List(10, entities));
        let mut tiles = extra.list("TileEntities").to_vec();
        tiles.extend(
            self.tiles
                .iter()
                .map(|(&(x, y, z), tile)| (IVec3::new(x, y, z), tile))
                .filter(|(p, _)| chunk_of(*p) == key)
                .map(|(p, tile)| tile.to_nbt(p)),
        );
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

    fn collect_unloads(&mut self) -> Result<()> {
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

    /// The chunks the renderer and the random ticks ask for: unload what left the window,
    /// saving it, then load the nearest missing chunks within the view until `budget` is spent.
    pub(crate) fn stream(&mut self, budget: Duration) -> Result<()> {
        self.collect_autosave();
        self.collect_unloads()?;
        let started = Instant::now();
        self.centre = current_chunk(self.player.feet);
        let radius = self.view.clamp(TICKED, self.chunk_limit);
        let window = (self.centre, radius);
        let mut gone = Vec::new();
        if self.stream_origin != Some(window) {
            gone.extend(
                self.terrain
                    .chunks
                    .keys()
                    .copied()
                    .filter(|&key| !self.in_window(key)),
            );
            let (cx, cz) = self.centre;
            self.stream_wanted.clear();
            for x in -radius..=radius {
                for z in -radius..=radius {
                    let key = (cx + x, cz + z);
                    if !self.terrain.chunks.contains_key(&key) {
                        self.stream_wanted.insert((x * x + z * z, key));
                    }
                }
            }
            let inside = |&(x, z): &ChunkKey| (x - cx).abs() <= radius && (z - cz).abs() <= radius;
            // Pending arrivals may use a different part of the render window.
            if self.building.is_empty() {
                self.prefetch.retain(|key, _| inside(key));
            }
        }
        for key in gone {
            if started.elapsed() >= budget {
                return Ok(());
            }
            let autosaving = self
                .autosave
                .as_ref()
                .is_some_and(|save| save.keys.contains(&key));
            if (autosaving || self.needs_saving(key, true))
                && let Some(snapshot) = self.chunk_snapshot(key).map(Arc::new)
            {
                let Some(reply) = self.saving.write_chunk(snapshot.clone())? else {
                    // The outgoing chunk is still live. Resume after the worker
                    // has freed queue space.
                    return Ok(());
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
            self.terrain.chunks.remove(&key);
            self.loaded_areas.clear();
            // Chunk.onChunkUnload: its entities leave the world.
            let left: Vec<i32> = self
                .entities
                .iter()
                .filter(|(_, e)| chunk_of(e.position.floor().as_ivec3()) == key)
                .map(|(&id, _)| id)
                .collect();
            for id in left {
                self.entities.remove(&id);
                self.gone.push((id, false));
            }
            self.tiles
                .retain(|&(x, _, z), _| chunk_of(IVec3::new(x, 0, z)) != key);
            self.serials
                .retain(|&(x, _, z), _| chunk_of(IVec3::new(x, 0, z)) != key);
            self.terrain
                .pistons
                .retain(|&(x, _, z), _| chunk_of(IVec3::new(x, 0, z)) != key);
            self.terrain
                .spawners
                .retain(|&(x, _, z), _| chunk_of(IVec3::new(x, 0, z)) != key);
            self.terrain.unload_signs(key);
            self.extra.remove(&key);
            self.changed.insert(key);
        }
        self.stream_origin = Some(window);
        self.generating.collect();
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
        for entry @ (_, key) in wanted {
            if started.elapsed() >= budget || self.lights.len() > LIGHT_STALL {
                break;
            }
            if self.install_prefetched(key) {
                self.stream_wanted.remove(&entry);
            }
        }
        // Keeps what's near the player and what a loading screen still has to build.
        let near =
            |k: ChunkKey, c: ChunkKey, r: i32| (k.0 - c.0).abs() <= r && (k.1 - c.1).abs() <= r;
        let centre = self.centre;
        let building = self.building.first().map(|b| current_chunk(b.centre));
        let limit = self.chunk_limit;
        self.generating.retain(|k| {
            near(k, centre, limit) || building.is_some_and(|c| near(k, c, BUILT_RADIUS))
        });
        Ok(())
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
