//! Terrain sections on the GPU: installing and removing their meshes, the sorted water, and which sections are visible.

use super::{arrivals::SectionFacts, *};

/// The bytes of indices kept for each vertex of water: three of them.
pub(super) const WATER_INDEX_BYTES: u64 = 3 * 4;

/// The size of the water's vertex buffer when `required` bytes of it are wanted: half as much
/// again, so it grows rarely; never past the device's largest buffer, which
/// `WaterBatch::limit` keeps `required` within.
pub(super) fn water_size(required: u64, largest: u64) -> u64 {
    (required + required / 2)
        .next_multiple_of(1 << 20)
        .min(largest.max(required))
}

impl Renderer {
    /// Installs any mesh as the whole of a column, drawn without the section walk.
    #[cfg(test)]
    pub fn replace_chunk(&mut self, key: ChunkPos, mesh: &Mesh) {
        self.remove_chunk(key);
        self.replace_section((key, 0), PreparedChunk::new(mesh), false);
    }
    /// Whether a column's meshes are installed, though all of them be empty.
    pub fn has_column(&self, key: ChunkPos) -> bool {
        self.section_graphs.contains_key(&key)
    }
    /// Installs rebuilt sections of a column; the others keep their meshes.
    pub fn replace_sections(&mut self, key: ChunkPos, sections: Vec<crate::mesh::MeshedSection>) {
        self.finish_arrivals();
        self.note_graphs(key, &sections);
        for section in sections {
            self.replace_section((key, section.section), section.prepared, true);
        }
    }
    /// Takes in which faces of rebuilt sections see one another.
    pub(super) fn note_graphs(&mut self, key: ChunkPos, sections: &[crate::mesh::MeshedSection]) {
        if !self.section_graphs.contains_key(&key) {
            self.columns_changed += 1;
            self.graphs_changed += 1;
        }
        let graph = self
            .section_graphs
            .entry(key)
            .or_insert([Visibility::OPEN; crate::terrain::SECTIONS]);
        for section in sections {
            let held = &mut graph[usize::from(section.section)];
            if *held != section.visibility {
                *held = section.visibility;
                self.graphs_changed += 1;
            }
        }
    }
    /// Meshes and installs every section of a column on this thread.
    pub fn rebuild_column(&mut self, terrain: &crate::terrain::Terrain, key: ChunkPos) {
        let sections =
            crate::mesh::mesh_sections(terrain, key, crate::terrain::ALL_SECTIONS, || false);
        match sections {
            Some(sections) => self.replace_sections(key, sections),
            None => self.remove_chunk(key),
        }
    }
    fn replace_section(&mut self, key: SectionPos, prepared: PreparedChunk, walked: bool) {
        self.visibility_settings = None;
        if prepared.packed.indices.len() == 0 && prepared.water.mesh.indices.is_empty() {
            self.remove_section(key);
            return;
        }
        if !self.water.insert(Some(key), prepared.water) && !self.water_full_reported {
            self.report_water_full();
        }
        self.upload_water_source(Some(key));
        let packed = &prepared.packed;
        let previous = self.chunks.get(&key).and_then(|gpu| gpu.storage);
        let storage = self.chunk_pages.upload(
            &self.device,
            &self.queue,
            previous,
            self.nearby_pages(key),
            packed,
        );
        self.install_section(
            key,
            SectionFacts {
                faces: packed.faces,
                ways: packed.ways,
                bounds: prepared.bounds,
                sky_baked: prepared.sky_baked,
                portal: prepared.portal,
                walked,
            },
            storage,
            #[cfg(debug_assertions)]
            &prepared.opaque,
        );
    }

    pub(super) fn report_water_full(&mut self) {
        self.water_full_reported = true;
        eprintln!(
            "Water vertex buffer is full ({} MB); some water is not drawn.",
            self.device.limits().max_buffer_size >> 20
        );
    }

    /// Notes a section whose geometry is in its place, for it to be drawn. The place it had
    /// before is the caller's to release.
    pub(super) fn install_section(
        &mut self,
        key: SectionPos,
        facts: SectionFacts,
        storage: Option<chunk_pages::Allocation>,
        #[cfg(debug_assertions)] opaque: &Mesh,
    ) {
        self.visibility_settings = None;
        if facts.portal {
            self.portals.insert(key);
        } else {
            self.portals.remove(&key);
        }
        let gpu = self.chunks.entry(key).or_default();
        gpu.walked = facts.walked;
        gpu.storage = storage;
        gpu.faces = facts.faces;
        gpu.ways = facts.ways;
        gpu.bounds = facts.bounds;
        match (gpu.faces.count() > 0, facts.bounds) {
            (true, Some(bounds)) => {
                let leaf = self.octree.insert(key, bounds) as usize;
                if leaf >= self.drawn.len() {
                    self.drawn.resize(leaf + 1, Drawn::default());
                    self.ways.resize(leaf + 1, Default::default());
                }
                self.drawn[leaf] = gpu.drawn();
                self.ways[leaf] = gpu.ways;
                self.unbounded.remove(&key);
            }
            (drawn, _) => {
                self.octree.remove(key);
                if drawn {
                    self.unbounded.insert(key);
                } else {
                    self.unbounded.remove(&key);
                }
            }
        }
        #[cfg(debug_assertions)]
        {
            let previous = gpu.take_full();
            if !(self.prism_chunk_meshes || self.prism_keep_chunk_meshes) {
                if let Some(previous) = previous {
                    self.prism_pages.release(previous);
                }
            } else {
                let sorted = prism_entities::chunk_sheets(&opaque.vertices, &opaque.indices);
                let indices = sorted
                    .as_ref()
                    .map_or(&opaque.indices, |(indices, ..)| indices);
                gpu.full = self.prism_pages.upload(
                    &self.device,
                    &self.queue,
                    previous,
                    &opaque.vertices,
                    indices,
                );
                match sorted {
                    Some((_, atlas, sheets)) => {
                        self.prism_block_sheets
                            .extend(sheets.iter().map(|(sheet, _)| *sheet));
                        gpu.full_atlas = atlas;
                        gpu.full_sheets = sheets;
                    }
                    None => gpu.full_atlas = gpu.full.map_or(0, |full| full.indices()),
                }
            }
        }
        if facts.sky_baked {
            self.sky_baked_chunks.insert(key);
        } else {
            self.sky_baked_chunks.remove(&key);
        }
    }

    /// Sections to remesh when sky darkening changes, as column masks. All
    /// other terrain light is resolved by the shader.
    pub fn sky_baked_chunks(&self) -> impl Iterator<Item = (ChunkPos, u8)> + '_ {
        self.sky_baked_chunks
            .iter()
            .map(|&(key, section)| (key, 1_u8.checked_shl(section.into()).unwrap_or(0)))
    }

    pub fn remove_chunk(&mut self, key: ChunkPos) {
        #[cfg(not(target_arch = "wasm32"))]
        self.forget_glow(key);
        self.arrivals.forget(key);
        if self.section_graphs.remove(&key).is_some() {
            self.columns_changed += 1;
            self.graphs_changed += 1;
        }
        let sections: Vec<_> = self
            .chunks
            .range((key, 0)..=(key, u8::MAX))
            .map(|(&section, _)| section)
            .chain(
                self.water
                    .entries
                    .range(Some((key, 0))..=Some((key, u8::MAX)))
                    .filter_map(|(&section, _)| section),
            )
            .collect();
        for section in sections {
            self.remove_section(section);
        }
        self.visibility_settings = None;
    }

    /// Pages holding the sections above and below `key`, then the same
    /// section of the four neighbouring columns.
    pub(super) fn nearby_pages(
        &self,
        ((x, z), section): SectionPos,
    ) -> impl Iterator<Item = u32> + use<> {
        [
            ((x, z), section.wrapping_sub(1)),
            ((x, z), section.wrapping_add(1)),
            ((x - 1, z), section),
            ((x + 1, z), section),
            ((x, z - 1), section),
            ((x, z + 1), section),
        ]
        .map(|key| {
            self.chunks
                .get(&key)
                .and_then(|gpu| gpu.storage)
                .map(|s| s.page())
        })
        .into_iter()
        .flatten()
    }

    pub(super) fn remove_section(&mut self, key: SectionPos) {
        if let Some(gpu) = self.chunks.remove(&key) {
            if let Some(storage) = gpu.storage {
                self.chunk_pages.release(storage);
            }
            #[cfg(debug_assertions)]
            if let Some(full) = gpu.full {
                self.prism_pages.release(full);
            }
        }
        self.octree.remove(key);
        self.unbounded.remove(&key);
        self.sky_baked_chunks.remove(&key);
        self.visibility_settings = None;
        self.water.remove(Some(key));
        self.portals.remove(&key);
        #[cfg(debug_assertions)]
        if let Some(pipeline) = &mut self.prism_terrain {
            pipeline.update_shadow_water(&self.device, Some(key), None);
        }
    }

    pub(super) fn update_water(&mut self, camera: &Camera) {
        let animation_started = web_time::Instant::now();
        self.stats.water_index_bytes = 0;
        if !self.animations {
            self.water_last_tick = web_time::Instant::now();
        }
        let elapsed = self.water_last_tick.elapsed().as_millis() / 50;
        if (self.animations && elapsed > 0) || !self.water_texture_initialized {
            self.water_texture_initialized = true;
            for _ in 0..elapsed.min(10) {
                self.water_animation.advance();
                self.lava_animation.advance();
                self.special_animation.advance();
            }
            self.water_last_tick += Duration::from_millis((elapsed * 50) as u64);
            self.pack_animation_tick = self
                .pack_animation_tick
                .wrapping_add(elapsed.min(10) as u64);
            let tile_size = self.atlas_texture.width() / 16;
            let mut water = [None, None];
            let mut lava = [None, None];
            for (tile, flow) in [
                (205, false),
                (206, true),
                (207, true),
                (222, true),
                (223, true),
                (237, false),
                (238, true),
                (239, true),
                (254, true),
                (255, true),
                (31, false),
                (47, false),
                (14, false),
            ] {
                if self
                    .pack_animations
                    .iter()
                    .any(|a| !a.items && a.tiles.contains(&tile))
                {
                    continue;
                }
                let special;
                let bytes = if matches!(tile, 14 | 31 | 47) {
                    special = self.special_animation.pixels(tile, tile_size);
                    &special
                } else if matches!(tile, 237 | 238 | 239 | 254 | 255) {
                    lava[usize::from(flow)]
                        .get_or_insert_with(|| self.lava_animation.pixels(flow, tile_size))
                } else {
                    water[usize::from(flow)]
                        .get_or_insert_with(|| self.water_animation.pixels(flow, tile_size))
                };
                self.queue.write_texture(
                    wgpu::TexelCopyTextureInfo {
                        texture: &self.atlas_texture,
                        mip_level: 0,
                        origin: wgpu::Origin3d {
                            x: (tile % 16) * tile_size,
                            y: (tile / 16) * tile_size,
                            z: 0,
                        },
                        aspect: wgpu::TextureAspect::All,
                    },
                    bytes,
                    wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(tile_size * 4),
                        rows_per_image: Some(tile_size),
                    },
                    wgpu::Extent3d {
                        width: tile_size,
                        height: tile_size,
                        depth_or_array_layers: 1,
                    },
                );
            }
            for animation in &self.pack_animations {
                let size = animation.size();
                for &tile in &animation.tiles {
                    self.queue.write_texture(
                        wgpu::TexelCopyTextureInfo {
                            texture: if animation.items {
                                &self.ui_texture
                            } else {
                                &self.atlas_texture
                            },
                            mip_level: 0,
                            origin: wgpu::Origin3d {
                                x: tile % 16 * size,
                                y: tile / 16 * size,
                                z: if animation.items { 2 } else { 0 },
                            },
                            aspect: wgpu::TextureAspect::All,
                        },
                        animation.frame(self.pack_animation_tick),
                        wgpu::TexelCopyBufferLayout {
                            offset: 0,
                            bytes_per_row: Some(size * 4),
                            rows_per_image: Some(size),
                        },
                        wgpu::Extent3d {
                            width: size,
                            height: size,
                            depth_or_array_layers: 1,
                        },
                    );
                }
            }
        }
        self.stats.texture_animation_ms = animation_started.elapsed().as_secs_f64() * 1000.;
        let started = web_time::Instant::now();
        let frustum = Frustum::new(camera.matrix(self.size.0 as f32 / self.size.1 as f32));
        // A shader pack's terrain draws the water once, with no depth prepass.
        #[cfg(debug_assertions)]
        let prepass = self.atmosphere.fancy && self.prism_terrain.is_none();
        #[cfg(not(debug_assertions))]
        let prepass = self.atmosphere.fancy;
        self.water.set_nearest_only(prepass);
        self.water.set_stored(self.batched);
        #[cfg(not(target_arch = "wasm32"))]
        self.update_near(camera.precise_position());
        let distance = self.chunk_distance();
        #[cfg(not(target_arch = "wasm32"))]
        let near = self.lod.near.as_ref();
        let drawn = |_key: ChunkPos| {
            #[cfg(not(target_arch = "wasm32"))]
            if let Some(near) = near {
                return near.holds(_key);
            }
            true
        };
        if self
            .water
            .prepare_where(camera.position, &frustum, distance, drawn)
        {
            let (buffer, bytes, usage): (_, &[u8], _) = if self.water.stored() {
                (
                    &mut self.water_draws,
                    bytemuck::cast_slice(&self.water.draws),
                    wgpu::BufferUsages::INDIRECT,
                )
            } else {
                (
                    &mut self.water_mesh.indices,
                    bytemuck::cast_slice(&self.water.indices),
                    wgpu::BufferUsages::INDEX,
                )
            };
            upload_dynamic(&self.device, &self.queue, buffer, bytes, usage);
            self.water_mesh.count = self.water.count;
            self.stats.water_index_bytes = bytes.len();
        }
        self.stats.water_prepare_ms = started.elapsed().as_secs_f64() * 1000.;
    }
    pub(super) fn upload_water_source(&mut self, key: Option<SectionPos>) {
        #[cfg(debug_assertions)]
        if let Some(pipeline) = &mut self.prism_terrain {
            pipeline.update_shadow_water(
                &self.device,
                key,
                self.water
                    .entries
                    .get(&key)
                    .map(|entry| entry.source.mesh.indices.as_slice()),
            );
        }
        let stride = std::mem::size_of::<Vertex>() as u64;
        let largest = self.device.limits().max_buffer_size;
        self.water.limit = Some((largest / stride).min(u64::from(u32::MAX)) as u32);
        let required = u64::from(self.water.end) * stride;
        if required == 0 {
            return;
        }
        let size = water_size(required, largest);
        if self
            .water_mesh
            .vertices
            .as_ref()
            .is_none_or(|b| b.size() < required)
        {
            let indices = (self.batched).then_some(size / stride * WATER_INDEX_BYTES);
            let (vertices, indices) = arrivals::water_buffers(&self.device, size, indices);
            let old = self.water_mesh.vertices.replace(vertices);
            let old_indices = std::mem::replace(&mut self.water_indices, indices);
            // All but this section's is in the last buffers, and the card moves it in a moment:
            // sent again it held a frame up for 30 ms with 32 chunks of sea about.
            if let Some(old) = old
                && old_indices.is_some() == self.water_indices.is_some()
            {
                let mut encoder = self.device.create_command_encoder(&Default::default());
                let olds = [Some(old), old_indices];
                let news = [&self.water_mesh.vertices, &self.water_indices];
                for (old, new) in olds.iter().zip(news) {
                    if let (Some(old), Some(new)) = (old, new) {
                        encoder.copy_buffer_to_buffer(old, 0, new, 0, old.size());
                    }
                }
                // What was written to the last buffers goes before this, and what is written to
                // the new ones after.
                self.queue.submit([encoder.finish()]);
                if let Some(entry) = self.water.entries.get(&key) {
                    self.write_water(entry);
                }
            } else {
                for entry in self.water.entries.values() {
                    self.write_water(entry);
                }
            }
        } else if let Some(entry) = self.water.entries.get(&key) {
            self.write_water(entry);
        }
    }

    /// A section's water to its place among the rest.
    fn write_water(&self, entry: &crate::render_scene::WaterEntry) {
        let base = u64::from(entry.base);
        let mesh = &entry.source.mesh;
        self.queue.write_buffer(
            self.water_mesh.vertices.as_ref().expect("just made"),
            base * std::mem::size_of::<Vertex>() as u64,
            bytemuck::cast_slice(&mesh.vertices),
        );
        if let Some(indices) = &self.water_indices {
            let bytes = bytemuck::cast_slice(&mesh.indices);
            self.queue
                .write_buffer(indices, base * WATER_INDEX_BYTES, bytes);
        }
    }

    /// Draws the water in view with the pipeline that is set.
    pub(super) fn draw_water(&self, pass: &mut wgpu::RenderPass<'_>) {
        if !self.water.stored() {
            draw_dynamic(pass, &self.water_mesh);
            return;
        }
        if let (Some(vertices), Some(indices), Some(draws)) = (
            &self.water_mesh.vertices,
            &self.water_indices,
            &self.water_draws,
        ) {
            pass.set_vertex_buffer(0, vertices.slice(..));
            pass.set_index_buffer(indices.slice(..), wgpu::IndexFormat::Uint32);
            pass.multi_draw_indexed_indirect(draws, 0, self.water.draws.len() as u32);
        }
    }

    /// Walks the section graph from the camera; false when nothing is culled.
    fn walk_sections(&self) -> bool {
        // From inside Fast's leaves is seen what they otherwise shut off.
        if !self.frustum_culling || self.in_leaves && !self.atmosphere.fancy {
            return false;
        }
        let origin = self.camera_position;
        let radius = (self.chunk_distance() / 16.).ceil() as i32 + 1;
        let cubes = self.frustum.as_ref().map(|frustum| frustum.cubes(16.));
        self.section_walk.borrow_mut().run(
            origin,
            radius.min(64),
            &self.section_graphs,
            self.graphs_changed,
            |((cx, cz), section)| {
                let least = glam::DVec3::new(
                    f64::from(cx) * 16.,
                    f64::from(section) * 16.,
                    f64::from(cz) * 16.,
                ) - origin;
                cubes
                    .as_ref()
                    .is_none_or(|cubes| cubes.contain(least.as_vec3()))
            },
        )
    }

    pub(super) fn visibility_options(&self) -> VisibilityOptions {
        let fog = self.frustum_culling && self.fog_color[3] == 1. && self.mod_fog.is_none();
        #[cfg(not(target_arch = "wasm32"))]
        let fog = fog && self.lod_reach().is_none();
        #[cfg(debug_assertions)]
        let fog = fog && !self.debug_shaders_active();
        VisibilityOptions {
            distance: self.chunk_distance(),
            frustum_culling: self.frustum_culling,
            linear_fog: fog,
            sky_drawn: self.sky_drawn(),
            anaglyph: self.anaglyph,
            in_leaves: self.in_leaves,
        }
    }

    /// Sections to draw, culling statistics, index count and draw count. The octree rejects
    /// whole branches out of range or view; the section walk then drops
    /// sections hidden behind closed ones.
    pub(super) fn collect_visible_chunks(
        &self,
        visible: &mut Vec<VisibleChunk>,
    ) -> (CullStats, usize, usize) {
        visible.clear();
        if self.chunks.is_empty() {
            return (CullStats::default(), 0, 0);
        }
        let walked = self.walk_sections();
        let walk = self.section_walk.borrow();
        let mut indices = 0;
        let mut draws = 0;
        let settings = self.visibility_options();
        let eye = self.camera_position;
        let far = f64::from(self.render_distance) + 1.;
        let from = self.seen_from;
        #[cfg(not(target_arch = "wasm32"))]
        let near = self.near();
        // Depth is filled near to far in two-column bands. Within a band, sections on the same
        // GPU page are drawn together to avoid rebinding three buffers for each section. Both
        // terrain passes write depth.
        let group_pages = self.chunk_pages.shared();
        #[cfg(debug_assertions)]
        let group_pages = group_pages && self.prism_terrain.is_none();
        let mut keep = |key: SectionPos, gpu: &Drawn, place: Option<(u32, Bounds)>| {
            let bounds = place.map(|(_, bounds)| bounds);
            // Where a column is not drawn in full, the land beyond the chunks has it.
            #[cfg(not(target_arch = "wasm32"))]
            if near.is_some_and(|near| !near.holds(key.0)) {
                return;
            }
            if !walked || !gpu.walked || walk.reached(key) {
                // The lower sky plane is 16 blocks down and fully fogged at
                // 0.8 times the terrain distance. Beyond that distance, rays
                // dropping less than 16 / 0.8 blocks see the same fog colour.
                if settings.linear_fog
                    && let Some(bounds) = bounds
                {
                    let hi = bounds.max.as_dvec3();
                    if hi.y < eye.y - 1.
                        && (!settings.sky_drawn || f64::from(bounds.min.y) >= eye.y - 19.)
                        && eye.distance_squared(eye.clamp(bounds.min.as_dvec3(), hi)) > far * far
                    {
                        return;
                    }
                }
                let squared = bounds.map_or(0., |bounds| {
                    bounds.center().as_dvec3().distance_squared(eye)
                });
                let storage = gpu.storage.expect("drawable section has an allocation");
                let mut order = u128::from(squared.to_bits());
                if group_pages {
                    let band = (squared.sqrt() / 32.) as u32;
                    order |= u128::from(band) << 96 | u128::from(storage.page()) << 64;
                }
                let seen = crate::mesh::Faces::seen(
                    from.filter(|_| bounds.is_some()),
                    bounds.map_or(eye, |bounds| bounds.min.as_dvec3()),
                    bounds.map_or(eye, |bounds| bounds.max.as_dvec3()),
                    settings.in_leaves,
                );
                let ways = match place {
                    Some((leaf, _)) => &self.ways[leaf as usize],
                    None => &self.chunks[&key].ways,
                };
                let mut count = 0;
                let mut coats = gpu.faces.coats(seen);
                while coats != 0 {
                    let coat = coats.trailing_zeros() as usize;
                    coats &= coats - 1;
                    gpu.faces.runs(ways, coat, seen, self.draw_gap, |run| {
                        count += run.end - run.start;
                        draws += 1;
                    });
                }
                if count == 0 {
                    return;
                }
                visible.push(VisibleChunk {
                    order,
                    key,
                    leaf: place.map(|(leaf, _)| leaf),
                    storage,
                    seen,
                    count,
                });
                indices += count as usize;
            }
        };
        let stats = self.octree.visit(&self.view(), |key, leaf, bounds| {
            keep(key, &self.drawn[leaf as usize], Some((leaf, bounds)));
        });
        for &key in &self.unbounded {
            keep(key, &self.chunks[&key].drawn(), None);
        }
        visible.sort_unstable_by(|a, b| a.order.cmp(&b.order).then_with(|| a.key.cmp(&b.key)));
        (stats, indices, draws)
    }

    /// The faces of a section in view.
    pub(super) fn faces(
        &self,
        section: &VisibleChunk,
    ) -> (&crate::mesh::Faces, &crate::mesh::Ways) {
        match section.leaf.map(|leaf| leaf as usize) {
            Some(leaf) => (&self.drawn[leaf].faces, &self.ways[leaf]),
            None => {
                let chunk = &self.chunks[&section.key];
                (&chunk.faces, &chunk.ways)
            }
        }
    }

    /// Hands the card the draws of the sections in view, and those it is to look for behind the
    /// rest.
    pub(super) fn prepare_draws(&mut self, visible: &[VisibleChunk], matrix: glam::Mat4) {
        let (drawn, ways, chunks) = (&self.drawn, &self.ways, &self.chunks);
        let faces = |section: &VisibleChunk| match section.leaf.map(|leaf| leaf as usize) {
            Some(leaf) => (&drawn[leaf].faces, &ways[leaf]),
            None => {
                let chunk = &chunks[&section.key];
                (&chunk.faces, &chunk.ways)
            }
        };
        let sections = visible.iter();
        let sections = sections.map(|gpu| (gpu.storage, faces(gpu), gpu.seen));
        #[cfg(not(target_arch = "wasm32"))]
        let near = match &self.hidden {
            Some(hidden) if !self.anaglyph => {
                let near = visible.partition_point(|gpu| gpu.order >> 96 < hidden.bands.into());
                let far = visible[near..].iter().map(|gpu| gpu.count / 3).sum::<u32>();
                if far < hidden.worth {
                    visible.len()
                } else {
                    near
                }
            }
            _ => visible.len(),
        };
        #[cfg(target_arch = "wasm32")]
        let near = visible.len();
        self.batches
            .prepare(&self.device, &self.queue, sections, near, self.draw_gap);
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(hidden) = &mut self.hidden {
            let octree = &self.octree;
            let sections = visible[near..].iter().zip(self.batches.places());
            hidden.prepare(
                &self.device,
                &self.queue,
                (matrix, self.camera_position),
                sections.filter_map(|(gpu, &places)| Some((octree.bounds(gpu.leaf?), places))),
                self.batches.buffer(),
            );
        }
        #[cfg(target_arch = "wasm32")]
        let _ = matrix;
    }

    pub(super) fn visible_chunks_in_depth_order(&self) -> std::borrow::Cow<'_, [VisibleChunk]> {
        if self.visibility_settings == Some(self.visibility_options()) {
            std::borrow::Cow::Borrowed(&self.visible_chunks)
        } else {
            let mut visible = Vec::new();
            self.collect_visible_chunks(&mut visible);
            std::borrow::Cow::Owned(visible)
        }
    }
}
