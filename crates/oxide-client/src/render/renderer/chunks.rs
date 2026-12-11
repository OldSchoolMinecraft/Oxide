//! Terrain sections on the GPU: installing and removing their meshes, the sorted water, and which sections are visible.

use super::*;

impl Renderer {
    /// Installs any mesh as the whole of a column, drawn without the section walk.
    #[cfg(test)]
    pub fn replace_chunk(&mut self, key: ChunkPos, mesh: &Mesh) {
        self.remove_chunk(key);
        self.replace_section((key, 0), PreparedChunk::new(mesh), false);
    }
    /// Installs rebuilt sections of a column; the others keep their meshes.
    pub fn replace_sections(&mut self, key: ChunkPos, sections: Vec<crate::mesh::MeshedSection>) {
        let graph = self
            .section_graphs
            .entry(key)
            .or_insert([Visibility::OPEN; crate::terrain::SECTIONS]);
        for section in &sections {
            graph[usize::from(section.section)] = section.visibility;
        }
        for section in sections {
            self.replace_section((key, section.section), section.prepared, true);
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
        self.visibility_current = false;
        if prepared.opaque.indices.is_empty() && prepared.water.mesh.indices.is_empty() {
            self.remove_section(key);
            return;
        }
        if !self.water.insert(Some(key), prepared.water) && !self.water_full_reported {
            self.water_full_reported = true;
            eprintln!(
                "Water vertex buffer is full ({} MB); some water is not drawn.",
                self.device.limits().max_buffer_size >> 20
            );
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
        let gpu = self.chunks.entry(key).or_default();
        gpu.walked = walked;
        gpu.storage = storage;
        gpu.count = packed.indices.len() as u32;
        gpu.cutout_start = packed.cutout_start;
        gpu.bounds = prepared.bounds;
        match (gpu.count > 0, prepared.bounds) {
            (true, Some(bounds)) => {
                self.octree.insert(key, bounds);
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
        if !(self.prism_chunk_meshes || self.prism_keep_chunk_meshes) {
            gpu.drop_full();
        } else {
            let opaque = &prepared.opaque;
            match prism_entities::chunk_sheets(&opaque.vertices, &opaque.indices) {
                Some((indices, atlas, sheets)) => {
                    upload_mesh_parts(
                        &self.device,
                        &self.queue,
                        &mut gpu.full,
                        &opaque.vertices,
                        &indices,
                    );
                    self.prism_block_sheets
                        .extend(sheets.iter().map(|(sheet, _)| *sheet));
                    gpu.full_atlas = atlas;
                    gpu.full_sheets = sheets;
                }
                None => {
                    upload_mesh(&self.device, &self.queue, &mut gpu.full, opaque);
                    gpu.full_atlas = gpu.full.count;
                    gpu.full_sheets.clear();
                }
            }
            gpu.full.bounds = prepared.bounds;
        }
        if prepared.sky_baked {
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
        self.section_graphs.remove(&key);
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
        self.visibility_current = false;
    }

    /// Pages holding the sections above and below `key`, then the same
    /// section of the four neighbouring columns.
    fn nearby_pages(&self, ((x, z), section): SectionPos) -> impl Iterator<Item = u32> + use<> {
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

    fn remove_section(&mut self, key: SectionPos) {
        if let Some(storage) = self.chunks.remove(&key).and_then(|gpu| gpu.storage) {
            self.chunk_pages.release(storage);
        }
        self.octree.remove(key);
        self.unbounded.remove(&key);
        self.sky_baked_chunks.remove(&key);
        self.visibility_current = false;
        self.water.remove(Some(key));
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
        if self.water.prepare(camera.position, &frustum) {
            let bytes = bytemuck::cast_slice(&self.water.indices);
            upload_dynamic(
                &self.device,
                &self.queue,
                &mut self.water_mesh.indices,
                bytes,
                wgpu::BufferUsages::INDEX,
            );
            self.water_mesh.count = self.water.indices.len() as u32;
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
        // Half as much again, so growth re-uploads the water rarely; never past the device's
        // largest buffer, which `WaterBatch::limit` keeps `required` within.
        let size = (required + required / 2)
            .next_multiple_of(1 << 20)
            .min(largest.max(required));
        if self
            .water_mesh
            .vertices
            .as_ref()
            .is_none_or(|b| b.size() < required)
        {
            self.water_mesh.vertices = Some(self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("Persistent water vertices"),
                size,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }));
            for entry in self.water.entries.values() {
                self.queue.write_buffer(
                    self.water_mesh.vertices.as_ref().unwrap(),
                    u64::from(entry.base) * std::mem::size_of::<Vertex>() as u64,
                    bytemuck::cast_slice(&entry.source.mesh.vertices),
                );
            }
        } else if let Some(entry) = self.water.entries.get(&key) {
            self.queue.write_buffer(
                self.water_mesh.vertices.as_ref().unwrap(),
                u64::from(entry.base) * std::mem::size_of::<Vertex>() as u64,
                bytemuck::cast_slice(&entry.source.mesh.vertices),
            );
        }
    }

    /// Walks the section graph from the camera; false when nothing is culled.
    fn walk_sections(&self) -> bool {
        if !self.frustum_culling {
            return false;
        }
        let origin = self.camera_position;
        let radius = (self.render_distance / 16.).ceil() as i32 + 1;
        self.section_walk.borrow_mut().run(
            origin,
            radius.min(64),
            &self.section_graphs,
            |((cx, cz), section)| {
                let min = glam::DVec3::new(
                    f64::from(cx) * 16.,
                    f64::from(section) * 16.,
                    f64::from(cz) * 16.,
                ) - origin;
                let bounds = Bounds {
                    min: min.as_vec3(),
                    max: (min + glam::DVec3::splat(16.)).as_vec3(),
                };
                self.frustum.as_ref().is_none_or(|f| f.contains(bounds))
            },
        )
    }

    /// Sections to draw, near to far, and their index count. The octree rejects
    /// whole branches out of range or view; the section walk then drops
    /// sections hidden behind closed ones.
    pub(super) fn collect_visible_chunks(
        &self,
        visible: &mut Vec<(u64, SectionPos)>,
    ) -> (CullStats, usize) {
        visible.clear();
        let walked = self.walk_sections();
        let walk = self.section_walk.borrow();
        let mut indices = 0;
        let mut keep = |key: SectionPos| {
            let gpu = &self.chunks[&key];
            if !walked || !gpu.walked || walk.reached(key) {
                let distance = gpu.bounds.map_or(0, |bounds| {
                    bounds
                        .center()
                        .as_dvec3()
                        .distance_squared(self.camera_position)
                        .to_bits()
                });
                visible.push((distance, key));
                indices += gpu.count as usize;
            }
        };
        let stats = self.octree.visit(&self.view(), &mut keep);
        for &key in &self.unbounded {
            keep(key);
        }
        // Fill the depth buffer near to far, including dense sign/block scenes.
        // Equal distances keep section order, so the draw order is stable.
        visible.sort_unstable();
        (stats, indices)
    }

    pub(super) fn visible_chunks_in_depth_order(
        &self,
    ) -> std::borrow::Cow<'_, [(u64, SectionPos)]> {
        if self.visibility_current {
            std::borrow::Cow::Borrowed(&self.visible_chunks)
        } else {
            let mut visible = Vec::new();
            self.collect_visible_chunks(&mut visible);
            std::borrow::Cow::Owned(visible)
        }
    }
}
