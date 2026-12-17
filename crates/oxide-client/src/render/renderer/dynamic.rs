//! Geometry and textures the game replaces as it runs: entities, labels, effects, sign text, the hand and the HUD instruments.

use super::*;

impl Renderer {
    pub fn replace_entities(&mut self, mesh: &Mesh) {
        self.entity_origin = None;
        upload_dynamic(
            &self.device,
            &self.queue,
            &mut self.entities.vertices,
            bytemuck::cast_slice(&mesh.vertices),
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
        self.replace_entities(mesh);
        self.entity_origin = Some(origin);
    }
    pub fn replace_lightning(&mut self, mesh: &Mesh) {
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
    pub fn replace_effects(&mut self, mesh: &Mesh) {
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
        upload_mesh(&self.device, &self.queue, &mut self.particles, mesh);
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
