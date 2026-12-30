//! Geometry and textures the game replaces as it runs: entities, labels, effects, sign text, the hand and the HUD instruments.

use super::*;

/// A mesh a shader pack program can draw once it is sorted by texture.
#[cfg(debug_assertions)]
#[derive(Clone, Copy)]
enum PackMesh {
    /// `relative`: its vertices are measured from the eye.
    Entities {
        relative: bool,
    },
    Hand,
    Particles,
}

impl Renderer {
    /// Whether a loaded pack's program draws this mesh, so its vertices are worth copying
    /// for `sort_for_pack`. Without a pack, nothing is copied or sorted.
    #[cfg(debug_assertions)]
    fn pack_draws(&self, mesh: PackMesh, indices: &[u32]) -> bool {
        !indices.is_empty()
            && self
                .prism_terrain
                .as_ref()
                .is_some_and(|pipeline| match mesh {
                    PackMesh::Entities { .. } => pipeline.sorts_entities(),
                    PackMesh::Hand => pipeline.runs_hand_program(),
                    PackMesh::Particles => pipeline.runs_particle_program(),
                })
    }

    /// Sorts a mesh by texture for a shader pack program and fills in the
    /// pack's vertex inputs. Returns the sorted indices and where each
    /// texture's triangles lie in them, or `None` to draw the mesh natively.
    #[cfg(debug_assertions)]
    fn sort_for_pack(
        &mut self,
        vertices: &mut Vec<Vertex>,
        indices: &[u32],
        mesh: PackMesh,
    ) -> Option<(Vec<u32>, prism_entities::Batches)> {
        let mut pipeline = self.prism_terrain.take()?;
        let wanted = match mesh {
            PackMesh::Entities { .. } => pipeline.sorts_entities(),
            PackMesh::Hand => pipeline.runs_hand_program(),
            PackMesh::Particles => pipeline.runs_particle_program(),
        };
        // Entity vertices are relative to the eye they were built around, so
        // the pack's entity shadow distance can be measured from the origin.
        let caster_range = matches!(mesh, PackMesh::Entities { relative: true })
            .then(|| pipeline.entity_caster_range())
            .flatten();
        // Only the entity hook's program takes hurt and flash overlays.
        let overlays = match mesh {
            PackMesh::Entities { .. } => pipeline.entity_overlays(),
            _ => prism_entities::Overlays::Native,
        };
        let sorted = (wanted && !indices.is_empty())
            .then(|| {
                prism_entities::prepare(
                    vertices,
                    indices,
                    self.skin_texture.width(),
                    caster_range,
                    overlays,
                    crate::mesh::item_grass_tint(),
                    matches!(mesh, PackMesh::Entities { .. }) && pipeline.runs_eyes_program(),
                )
            })
            .and_then(|prepared| {
                prism_entities::report_native(
                    match mesh {
                        PackMesh::Entities { .. } => "entity",
                        _ => "hand or particle",
                    },
                    &prepared.reasons,
                );
                let bound = pipeline
                    .bind_entity_sheets(
                        self,
                        prepared
                            .draws
                            .iter()
                            .map(|(sheet, ..)| *sheet)
                            .chain(prepared.eyes.iter().map(|(sheet, _)| *sheet)),
                    )
                    .and_then(|()| match mesh {
                        PackMesh::Entities { .. } => {
                            pipeline.bind_entity_overlays(self, &prepared.draws)
                        }
                        _ => Ok(()),
                    });
                match bound {
                    Ok(()) => Some((
                        prepared.indices,
                        prism_entities::Batches {
                            draws: prepared.draws,
                            native: prepared.native,
                            casters: prepared.casters,
                            native_casters: prepared.native_casters,
                            eyes: prepared.eyes,
                        },
                    )),
                    Err(error) => {
                        // The native path draws the whole mesh instead.
                        eprintln!("Pack program skipped this frame: {error:#}");
                        None
                    }
                }
            });
        self.prism_terrain = Some(pipeline);
        sorted
    }

    /// Sorts the entity mesh by texture when a shader pack's entity program
    /// is linked. Returns the vertices with the pack's inputs filled in.
    #[cfg(debug_assertions)]
    fn prepare_prism_entities(&mut self, mesh: &Mesh, relative: bool) -> Option<Vec<Vertex>> {
        self.prism_entity_batches = None;
        if !self.pack_draws(PackMesh::Entities { relative }, &mesh.indices) {
            return None;
        }
        let mut vertices = mesh.vertices.clone();
        let (indices, batches) = self.sort_for_pack(
            &mut vertices,
            &mesh.indices,
            PackMesh::Entities { relative },
        )?;
        upload_dynamic(
            &self.device,
            &self.queue,
            &mut self.prism_entity_indices,
            bytemuck::cast_slice(&indices),
            wgpu::BufferUsages::INDEX,
        );
        self.prism_entity_batches = Some(batches);
        Some(vertices)
    }

    /// Name tags for a shader pack's entity program: both label meshes in
    /// one, with the pack's inputs filled in and the triangles sorted by the
    /// pass and texture that draw them.
    #[cfg(debug_assertions)]
    fn prepare_prism_labels(&mut self, ghost: &Mesh, visible: &Mesh) {
        self.prism_labels = None;
        if !self
            .prism_terrain
            .as_ref()
            .is_some_and(|pipeline| pipeline.runs_label_program())
            || (ghost.indices.is_empty() && visible.indices.is_empty())
        {
            return;
        }
        // renderLivingLabel sets no light of its own. The light at the eye
        // stands in for the entity's, which the label meshes do not carry.
        let [block, sky] = self
            .prism_environment
            .eye_light
            .unwrap_or([0, if self.debug_dimension == -1 { 0 } else { 15 }])
            .map(|level| 8 + 16 * level);
        let mut vertices = Vec::with_capacity(ghost.vertices.len() + visible.vertices.len());
        for vertex in ghost.vertices.iter().chain(&visible.vertices) {
            let mut vertex = *vertex;
            let byte = |value: f32| (value.clamp(0., 1.) * 255.).round() as u8;
            vertex.prism.atlas_uv = vertex.uv;
            // glNormal3f(0, 1, 0) in the label's frame.
            vertex.prism.normal = [0, 127, 0, 0];
            vertex.prism.color = [
                byte(vertex.tint[0]),
                byte(vertex.tint[1]),
                byte(vertex.tint[2]),
                byte(vertex.shade).max(1),
            ];
            vertex.prism.light = [block, sky];
            vertices.push(vertex);
        }
        let offset = ghost.vertices.len() as u32;
        let mut indices = Vec::with_capacity(ghost.indices.len() + visible.indices.len());
        let mut ranges = [0..0, 0..0, 0..0, 0..0];
        // Mode 13 is a glyph; anything else is an untextured background.
        for (range, (mesh, offset, glyphs)) in ranges.iter_mut().zip([
            (ghost, 0, false),
            (ghost, 0, true),
            (visible, offset, false),
            (visible, offset, true),
        ]) {
            let start = indices.len() as u32;
            for triangle in mesh.indices.as_chunks::<3>().0 {
                if (mesh.vertices[triangle[0] as usize].mode == 13.) == glyphs {
                    indices.extend(triangle.map(|index| index + offset));
                }
            }
            *range = start..indices.len() as u32;
        }
        upload_mesh_parts(
            &self.device,
            &self.queue,
            &mut self.prism_label_mesh,
            &vertices,
            &indices,
        );
        self.prism_labels = Some(ranges);
    }

    #[cfg(test)]
    pub fn replace_entities(&mut self, mesh: &Mesh) {
        self.upload_entities(mesh, None);
    }

    fn upload_entities(&mut self, mesh: &Mesh, origin: Option<glam::DVec3>) {
        self.entity_origin = origin;
        #[cfg(debug_assertions)]
        let prepared = self.prepare_prism_entities(mesh, origin.is_some());
        #[cfg(debug_assertions)]
        let vertices = prepared.as_ref().unwrap_or(&mesh.vertices);
        #[cfg(not(debug_assertions))]
        let vertices = &mesh.vertices;
        upload_dynamic(
            &self.device,
            &self.queue,
            &mut self.entities.vertices,
            bytemuck::cast_slice(vertices),
            wgpu::BufferUsages::VERTEX,
        );
        upload_dynamic(
            &self.device,
            &self.queue,
            &mut self.entities.indices,
            bytemuck::cast_slice(&mesh.indices),
            wgpu::BufferUsages::INDEX,
        );
        self.entities.count = mesh.indices.len() as u32;
    }

    pub fn replace_relative_entities(&mut self, mesh: &Mesh, origin: glam::DVec3) {
        self.upload_entities(mesh, Some(origin));
    }
    pub fn replace_lightning(&mut self, mesh: &Mesh) {
        // For a pack's `lightningBoltPosition`: the lowest point of a bolt.
        #[cfg(debug_assertions)]
        {
            self.prism_environment.lightning = mesh
                .vertices
                .iter()
                .filter(|vertex| vertex.mode == 43.)
                .map(|vertex| {
                    glam::Vec3::from_array(vertex.position).as_dvec3()
                        + glam::Vec3::from_array(vertex.position_low).as_dvec3()
                })
                .min_by(|a, b| a.y.total_cmp(&b.y));
        }
        // A shader pack's lightning program draws the bolts (mode 43). A
        // charged creeper's glow (mode 45) stays with the native pipeline.
        #[cfg(debug_assertions)]
        if self
            .prism_terrain
            .as_ref()
            .is_some_and(|pipeline| pipeline.runs_lightning_program())
        {
            let bolt = |triangle: &[u32; 3]| mesh.vertices[triangle[0] as usize].mode == 43.;
            let (bolts, rest): (Vec<_>, Vec<_>) = mesh
                .indices
                .as_chunks::<3>()
                .0
                .iter()
                .partition(|t| bolt(t));
            let byte = |value: f32| (value.clamp(0., 1.) * 255.).round() as u8;
            let vertices: Vec<_> = mesh
                .vertices
                .iter()
                .map(|vertex| {
                    let mut vertex = *vertex;
                    // RenderLightningBolt: no texture and no lighting, so
                    // the colour alone at full light.
                    vertex.prism.atlas_uv = [0.; 2];
                    vertex.prism.normal = [0, 127, 0, 0];
                    vertex.prism.color = [
                        byte(vertex.tint[0]),
                        byte(vertex.tint[1]),
                        byte(vertex.tint[2]),
                        byte(vertex.shade),
                    ];
                    vertex.prism.light = [248, 248];
                    vertex
                })
                .collect();
            upload_mesh_parts(
                &self.device,
                &self.queue,
                &mut self.prism_lightning_mesh,
                &vertices,
                bolts.as_flattened(),
            );
            upload_mesh_parts(
                &self.device,
                &self.queue,
                &mut self.lightning_mesh,
                &mesh.vertices,
                rest.as_flattened(),
            );
            return;
        }
        upload_mesh(&self.device, &self.queue, &mut self.lightning_mesh, mesh);
    }
    pub fn sync_server_icons(
        &mut self,
        browser: &crate::servers::Browser,
        first: usize,
        visible: usize,
    ) {
        for slot in 0..visible.min(crate::servers::SERVER_ICON_SLOTS) {
            let icon = match browser.statuses.get(first + slot) {
                Some(crate::servers::Status::Profile(profile)) => profile.icon.clone(),
                _ => None,
            };
            if let Some(icon) = &icon
                && !self.server_icons[slot]
                    .as_ref()
                    .is_some_and(|previous| Arc::ptr_eq(previous, icon))
            {
                self.upload_player_texture(
                    (crate::player_appearance::MAX_PLAYERS * 2 + slot) as u32,
                    icon,
                );
            }
            self.server_icons[slot] = icon;
        }
    }
    pub fn upload_player_texture(&mut self, layer: u32, pixels: &image::RgbaImage) {
        debug_assert_eq!(pixels.dimensions(), (64, 64));
        self.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &self.player_textures,
                mip_level: 0,
                origin: wgpu::Origin3d {
                    x: 0,
                    y: 0,
                    z: layer,
                },
                aspect: wgpu::TextureAspect::All,
            },
            pixels.as_raw(),
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(256),
                rows_per_image: Some(64),
            },
            wgpu::Extent3d {
                width: 64,
                height: 64,
                depth_or_array_layers: 1,
            },
        );
    }
    pub fn set_local_look(&mut self, look: Option<crate::player_appearance::Look>) {
        self.local_look = look;
    }
    pub fn replace_labels(&mut self, ghost: &Mesh, visible: &Mesh) {
        #[cfg(debug_assertions)]
        self.prepare_prism_labels(ghost, visible);
        upload_mesh(&self.device, &self.queue, &mut self.ghost_labels, ghost);
        self.label_indices.clear();
        for glyphs in [false, true] {
            for triangle in visible.indices.as_chunks::<3>().0 {
                // Letters, and the Oxide mark that stands with them.
                let vertex = &visible.vertices[triangle[0] as usize];
                let glyph = vertex.mode == 13. || vertex.tile == crate::nameplates::MARK_TILE;
                if glyph == glyphs {
                    self.label_indices.extend_from_slice(triangle);
                }
            }
            if !glyphs {
                self.label_background_count = self.label_indices.len() as u32;
            }
        }
        upload_mesh_parts(
            &self.device,
            &self.queue,
            &mut self.labels,
            &visible.vertices,
            &self.label_indices,
        );
    }

    #[cfg(test)]
    pub fn append_cursor(
        &mut self,
        inventory: &crate::inventory::Inventory,
        cursor: [f32; 2],
        glyph_widths: &[u8; 256],
    ) {
        let (mut mesh, _) =
            crate::hud::Hud::new(20).build(inventory, self.size, glyph_widths, None);
        let cursor = crate::hud::cursor_mesh(inventory, cursor, self.size, glyph_widths);
        let offset = mesh.vertices.len() as u32;
        mesh.vertices.extend(cursor.vertices);
        mesh.indices
            .extend(cursor.indices.into_iter().map(|i| i + offset));
        upload_mesh(&self.device, &self.queue, &mut self.hud, &mesh);
        self.crosshair.count = 0;
    }

    pub fn replace_shadows(&mut self, mesh: &Mesh) {
        upload_mesh(&self.device, &self.queue, &mut self.shadows, mesh);
    }
    /// Casters for the pack's shadow maps that stay out of the camera view.
    /// Vertices use the entity mesh's origin.
    #[cfg(debug_assertions)]
    pub fn replace_prism_shadow_only(&mut self, mesh: &Mesh) {
        upload_mesh(&self.device, &self.queue, &mut self.prism_shadow_only, mesh);
    }
    pub fn replace_effects(&mut self, mesh: &Mesh) {
        // Each GL line is four vertices here: both ends twice, with the way
        // to the other end in `tint` and half its width in `uv.x`.
        #[cfg(debug_assertions)]
        {
            self.prism_lines.clear();
            let mut vertices = mesh.vertices.iter().filter(|vertex| vertex.mode == 10.);
            while let Some(start) = vertices.next() {
                self.prism_lines.push(prism_terrain::Line {
                    start: glam::Vec3::from_array(start.position).as_dvec3()
                        + glam::Vec3::from_array(start.position_low).as_dvec3(),
                    span: glam::Vec3::from_array(start.tint),
                    width: start.uv[0].abs() * 2.,
                    // `surface_color`: the outline's 40% black, the line's black.
                    color: [0., 0., 0., if start.uv[1] > 0.5 { 1. } else { 0.4 }],
                });
                vertices.nth(2);
            }
            if let Some(mut pipeline) = self.prism_terrain.take() {
                pipeline.write_lines(self);
                self.prism_terrain = Some(pipeline);
            }
        }
        self.effect_indices.clear();
        for cracks in [true, false] {
            for triangle in mesh.indices.as_chunks::<3>().0 {
                if (mesh.vertices[triangle[0] as usize].mode == 9.) == cracks {
                    self.effect_indices.extend_from_slice(triangle);
                }
            }
            if cracks {
                self.breaking_count = self.effect_indices.len() as u32;
            }
        }
        upload_mesh_parts(
            &self.device,
            &self.queue,
            &mut self.effects,
            &mesh.vertices,
            &self.effect_indices,
        );
    }
    pub fn replace_relative_particles(&mut self, mesh: &Mesh, origin: glam::DVec3) {
        self.entity_origin = Some(origin);
        #[cfg(debug_assertions)]
        {
            self.prism_particle_batches = None;
            let mut vertices = Vec::new();
            if self.pack_draws(PackMesh::Particles, &mesh.indices)
                && let Some((sorted, batches)) = {
                    vertices.clone_from(&mesh.vertices);
                    self.sort_for_pack(&mut vertices, &mesh.indices, PackMesh::Particles)
                }
            {
                upload_dynamic(
                    &self.device,
                    &self.queue,
                    &mut self.prism_particle_indices,
                    bytemuck::cast_slice(&sorted),
                    wgpu::BufferUsages::INDEX,
                );
                self.prism_particle_batches = Some(batches);
                upload_mesh_parts(
                    &self.device,
                    &self.queue,
                    &mut self.particles,
                    &vertices,
                    &mesh.indices,
                );
                return;
            }
        }
        upload_mesh(&self.device, &self.queue, &mut self.particles, mesh);
    }

    /// Rain and snow columns, relative to the viewer they were built around. Taken by
    /// reference: a mod's rain is uploaded each frame as it is, and is copied only for a
    /// shader pack's weather program, which writes its own inputs into the vertices.
    pub(super) fn replace_precipitation(&mut self, mesh: &Mesh) {
        #[cfg(debug_assertions)]
        {
            self.prism_weather = None;
            if self
                .prism_terrain
                .as_ref()
                .is_some_and(|pipeline| pipeline.runs_weather_program())
                && !mesh.indices.is_empty()
            {
                // The light at the eye, for packs that light their weather.
                let [block, sky] = self
                    .prism_environment
                    .eye_light
                    .unwrap_or([0, if self.debug_dimension == -1 { 0 } else { 15 }]);
                let mut mesh = mesh.clone();
                let (sorted, ranges) = prism_entities::prepare_weather(
                    &mut mesh.vertices,
                    &mesh.indices,
                    [block, sky].map(|level| 8 + 16 * level),
                );
                upload_dynamic(
                    &self.device,
                    &self.queue,
                    &mut self.prism_weather_indices,
                    bytemuck::cast_slice(&sorted),
                    wgpu::BufferUsages::INDEX,
                );
                self.prism_weather = Some(ranges);
                upload_mesh(&self.device, &self.queue, &mut self.rain_mesh, &mesh);
                return;
            }
        }
        upload_mesh(&self.device, &self.queue, &mut self.rain_mesh, mesh);
    }
    /// Glyph meshes stay in chunk-local GPU buffers. Camera changes upload only
    /// one small origin uniform per visible batch, never glyph vertices/indices.
    pub fn update_sign_text(
        &mut self,
        terrain: &crate::terrain::Terrain,
        camera: &Camera,
        widths: &[u8; 256],
    ) {
        use glam::{DVec3, Vec3};
        let started = web_time::Instant::now();
        self.stats.sign_text_upload_bytes = 0;
        let camera_pos = camera.precise_position();
        if self.sign_font != *widths {
            self.sign_text.clear();
            self.sign_font = *widths;
        }
        let near = |key: ChunkPos| {
            let lo = DVec3::new(f64::from(key.0) * 16., 0., f64::from(key.1) * 16.);
            let hi = lo + DVec3::new(16., 128., 16.);
            camera_pos.distance_squared(camera_pos.clamp(lo, hi)) <= 64. * 64.
        };
        self.sign_text
            .retain(|key, _| terrain.sign_revisions.contains_key(key) && near(*key));
        let mut dirty: Vec<_> = terrain
            .sign_revisions
            .iter()
            .filter(|&(key, rev)| {
                near(*key)
                    && self
                        .sign_text
                        .get(key)
                        .is_none_or(|cached| cached.revision != *rev)
            })
            .map(|(&key, &rev)| (key, rev))
            .collect();
        dirty.sort_unstable_by(|(a, _), (b, _)| {
            let distance = |k: ChunkPos| {
                Vec3::new(
                    k.0 as f32 * 16. + 8.,
                    camera.position.y,
                    k.1 as f32 * 16. + 8.,
                )
                .distance_squared(camera.position)
            };
            distance(*a).total_cmp(&distance(*b))
        });
        // Remove obsolete text immediately, then fill at most two dirty chunks
        // per frame. A large update burst cannot upload every sign at once.
        for (key, _) in &dirty {
            self.sign_text.remove(key);
        }
        for (key, revision) in dirty.into_iter().take(2) {
            let origin = DVec3::new(f64::from(key.0) * 16., 64., f64::from(key.1) * 16.);
            let mesh = crate::object_mesh::sign_text_chunk(terrain, key, origin, widths);
            let mut gpu = DynamicMesh {
                bounds: Bounds::of(&mesh),
                ..Default::default()
            };
            upload_mesh(&self.device, &self.queue, &mut gpu, &mesh);
            self.stats.sign_text_upload_bytes +=
                mesh.vertices.len() * size_of::<Vertex>() + mesh.indices.len() * 4;
            self.sign_text.insert(
                key,
                SignTextGpu {
                    mesh: gpu,
                    origin,
                    revision,
                },
            );
        }
        let frustum = Frustum::new(camera.relative_matrix(self.size.0 as f32 / self.size.1 as f32));
        self.visible_sign_text.clear();
        for (&key, batch) in &self.sign_text {
            let offset = (batch.origin - camera_pos).as_vec3();
            if batch.mesh.bounds.is_some_and(|b| {
                frustum.contains(Bounds {
                    min: b.min + offset,
                    max: b.max + offset,
                })
            }) {
                self.visible_sign_text.push(key);
            }
        }
        self.stats.sign_text_batches = self.visible_sign_text.len();
        let bytes = self.visible_sign_text.len() * self.sign_stride as usize;
        if bytes > 0 {
            if self
                .sign_uniform
                .as_ref()
                .is_none_or(|(buffer, _)| buffer.size() < bytes as u64)
            {
                let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("Sign origin uniforms"),
                    size: (bytes as u64).next_power_of_two(),
                    usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                });
                let group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("Sign origins"),
                    layout: &self.sign_layout,
                    entries: &[wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                            buffer: &buffer,
                            offset: 0,
                            size: std::num::NonZeroU64::new(16),
                        }),
                    }],
                });
                self.sign_uniform = Some((buffer, group));
            }
            self.sign_uniform_data.resize(bytes, 0);
            for (i, key) in self.visible_sign_text.iter().enumerate() {
                let p = (self.sign_text[key].origin - camera_pos).as_vec3();
                let value = [p.x, p.y, p.z, 0.];
                let begin = i * self.sign_stride as usize;
                self.sign_uniform_data[begin..begin + 16]
                    .copy_from_slice(bytemuck::bytes_of(&value));
            }
            self.queue.write_buffer(
                &self.sign_uniform.as_ref().unwrap().0,
                0,
                &self.sign_uniform_data,
            );
        }
        #[cfg(debug_assertions)]
        if let Some(mut pipeline) = self.prism_terrain.take() {
            pipeline.refresh_sign_text(self);
            self.prism_terrain = Some(pipeline);
        }
        self.stats.sign_text_ms = started.elapsed().as_secs_f64() * 1000.;
    }

    pub fn set_hand_view(&mut self, matrix: glam::Mat4) {
        self.hand_view = matrix;
    }
    pub fn update_view_overlays(&mut self, state: crate::view_overlays::Overlays, enabled: bool) {
        self.underwater = state.underwater;
        #[cfg(debug_assertions)]
        {
            self.prism_environment.eye_fluid = if state.lava {
                2
            } else {
                u8::from(state.underwater)
            };
        }
        // EntityRenderer.updateFogColor and setupFog: exponential fog inside a liquid.
        if state.underwater {
            self.fog_color = [0.02, 0.02, 0.2, 0.1];
        }
        if state.lava {
            self.fog_color = [0.6, 0.1, 0., 2.];
        }
        // EntityRenderer.updateRenderer: a tenth of the way each tick toward the light at
        // the eye, which counts for less the farther the fog reaches.
        let far = f32::from(3 - self.storm.1) / 3.;
        let target = state.eye_light * (1. - far) + far;
        let ticks = self.fog_light.1.elapsed().as_secs_f32() * 20.;
        self.fog_light = (
            target + (self.fog_light.0 - target) * 0.9_f32.powf(ticks),
            web_time::Instant::now(),
        );
        let mesh = if enabled {
            state.build()
        } else {
            Mesh::default()
        };
        upload_mesh(&self.device, &self.queue, &mut self.view_overlays, &mesh);
    }
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    pub fn update_overlay(
        &mut self,
        hud: &crate::hud::Hud,
        inventory: &crate::inventory::Inventory,
        hand: &crate::first_person::FirstPerson,
        glyph_widths: &[u8; 256],
        player: Option<&crate::entities::Entity>,
        visible: bool,
    ) {
        self.update_hand(hud, inventory, hand, visible);
        if !visible {
            self.hud.count = 0;
            self.crosshair.count = 0;
            return;
        }
        let (mut elements, crosshair) = hud.build(inventory, self.size, glyph_widths, player);
        crate::player_appearance::remap_local(&mut elements, self.local_look);
        self.replace_ui(&elements, false);
        self.replace_crosshair(&crosshair);
    }

    pub fn replace_crosshair(&mut self, mesh: &Mesh) {
        upload_mesh(&self.device, &self.queue, &mut self.crosshair, mesh);
    }

    /// F1 for a shader pack's `hideGUI`.
    #[cfg(debug_assertions)]
    pub fn set_prism_hud_hidden(&mut self, hidden: bool) {
        self.prism_environment.hud_hidden = hidden;
    }

    pub fn update_hand(
        &mut self,
        hud: &crate::hud::Hud,
        _inventory: &crate::inventory::Inventory,
        hand: &crate::first_person::FirstPerson,
        visible: bool,
    ) {
        #[cfg(debug_assertions)]
        {
            self.prism_environment.held_light = _inventory
                .held()
                .and_then(|stack| u8::try_from(stack.id).ok())
                .map_or(0, |id| crate::lighting::properties(id).emission);
            self.prism_environment.held_item = _inventory
                .held()
                .and_then(|stack| u16::try_from(stack.id).ok())
                .unwrap_or_default();
        }
        #[cfg(debug_assertions)]
        {
            self.prism_hand_batches = None;
        }
        if !visible {
            self.hand.count = 0;
            return;
        }
        let mut mesh = if hud.third_person || hud.sleeping || hud.hand_hidden {
            Mesh::default()
        } else {
            hand.build_with_model(
                self.local_look.is_some_and(|look| look.slim),
                self.local_look.is_some_and(|look| look.modern),
                self.hand_sprite_sizes,
            )
        };
        crate::player_appearance::remap_local(&mut mesh, self.local_look);
        // A lamp whose light a mod has coloured is lit in the hand by its own light, as placed.
        #[cfg_attr(target_arch = "wasm32", allow(unused_mut))]
        let mut brightness = self.hand_brightness;
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(held) = _inventory.held()
            && let Ok(block) = u8::try_from(held.id)
            && self.glow.as_ref().is_some_and(|glow| glow.lights(block))
        {
            let own = crate::lighting::properties(block).emission;
            brightness = brightness.max(crate::lighting::display_brightness(own, 0));
        }
        // A pack's hand program lights the hand itself: give it the model's
        // own colour and the light levels at the eye, before brightness is
        // baked in for the native shader.
        #[cfg(debug_assertions)]
        {
            let [block, sky] = self
                .prism_environment
                .eye_light
                .unwrap_or([0, if self.debug_dimension == -1 { 0 } else { 15 }]);
            for vertex in &mut mesh.vertices {
                let [r, g, b] = vertex
                    .tint
                    .map(|c| ((c * vertex.shade).clamp(0., 1.) * 255.).round() as u8);
                vertex.prism.color = [r, g, b, 255];
                vertex.prism.light = [block, sky].map(|level| 8 + 16 * level);
            }
        }
        for vertex in &mut mesh.vertices {
            vertex.shade *= brightness;
            vertex.position = self
                .hand_view
                .transform_point3(glam::Vec3::from_array(vertex.position))
                .to_array();
        }
        if hud.on_fire && !hud.third_person && !hud.sleeping {
            crate::visual_effects::first_person_fire(&mut mesh);
        }
        #[cfg(debug_assertions)]
        {
            let indices = std::mem::take(&mut mesh.indices);
            if let Some((sorted, batches)) =
                self.sort_for_pack(&mut mesh.vertices, &indices, PackMesh::Hand)
            {
                upload_dynamic(
                    &self.device,
                    &self.queue,
                    &mut self.prism_hand_indices,
                    bytemuck::cast_slice(&sorted),
                    wgpu::BufferUsages::INDEX,
                );
                self.prism_hand_batches = Some(batches);
            }
            mesh.indices = indices;
        }
        upload_mesh(&self.device, &self.queue, &mut self.hand, &mesh);
    }

    pub fn update_instruments(
        &mut self,
        dt: f64,
        feet: glam::DVec3,
        yaw: f32,
        spawn: glam::IVec3,
        time: i64,
        dimension: i8,
    ) {
        if let Some(frames) = self
            .instruments
            .advance(dt, feet, yaw, spawn, time, dimension)
        {
            let tile_size = self.ui_texture.width() / 16;
            let frame_size = self.instruments.tile_size();
            for (tile, bytes) in frames {
                if self
                    .pack_animations
                    .iter()
                    .any(|a| a.items && a.tiles.contains(&tile))
                {
                    continue;
                }
                let pixels = image::RgbaImage::from_raw(frame_size, frame_size, bytes)
                    .expect("instrument frame");
                let pixels = if frame_size == tile_size {
                    pixels
                } else {
                    image::imageops::resize(
                        &pixels,
                        tile_size,
                        tile_size,
                        image::imageops::FilterType::Nearest,
                    )
                };
                self.queue.write_texture(
                    wgpu::TexelCopyTextureInfo {
                        texture: &self.ui_texture,
                        mip_level: 0,
                        origin: wgpu::Origin3d {
                            x: tile % 16 * tile_size,
                            y: tile / 16 * tile_size,
                            z: 2,
                        },
                        aspect: wgpu::TextureAspect::All,
                    },
                    pixels.as_raw(),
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
        }
    }
}
