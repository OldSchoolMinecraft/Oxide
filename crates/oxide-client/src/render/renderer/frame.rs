//! Drawing a frame: camera uniforms, the world, hand and HUD passes, presentation and snapshots.

use super::*;

impl Renderer {
    pub(super) fn update_camera(&mut self, camera: &Camera) {
        self.stats.scaled_scene_size = self.active_scaled_scene().map(|scene| scene.size);
        let atmosphere_started = web_time::Instant::now();
        let ticks = self.atmosphere.started.elapsed().as_secs_f64() * 20.;
        self.stats.cloud_mesh_upload_bytes =
            self.atmosphere
                .update(&self.device, &self.queue, camera, self.size, ticks);
        self.stats.atmosphere_ms = atmosphere_started.elapsed().as_secs_f64() * 1000.;
        let position = camera.precise_position();
        let relative = camera.relative_matrix(self.size.0 as f32 / self.size.1 as f32);
        let frustum = Frustum::new(relative);
        let visibility_started = web_time::Instant::now();
        #[cfg(not(target_arch = "wasm32"))]
        self.update_near(position);
        let settings = self.visibility_options();
        // Exact comparisons include zoom, bobbing, portal warp and aspect changes.
        // Keep updating uniforms, animated meshes and water even on a cache hit.
        if self.visibility_settings != Some(settings)
            || self.camera_position != position
            || self.frustum.as_ref() != Some(&frustum)
        {
            self.camera_position = position;
            self.frustum = Some(frustum);
            let mut visible = std::mem::take(&mut self.visible_chunks);
            let (culling, indices, draws) = self.collect_visible_chunks(&mut visible);
            self.visible_chunks = visible;
            self.visibility_settings = Some(settings);
            self.stats.culling = culling;
            self.stats.total_chunks = self.chunks.len();
            self.stats.visible_chunks = self.visible_chunks.len();
            self.stats.terrain_triangles = (indices + self.index_count as usize) / 3;
            self.stats.terrain_draws = draws + usize::from(self.index_count > 0);
        }
        self.stats.water_triangles = self.water_mesh.count as usize / 3;
        self.stats.visibility_ms = visibility_started.elapsed().as_secs_f64() * 1000.;
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.prepare_lod(camera);
            (self.stats.far_land_triangles, self.stats.far_land_draws) = self.lod.drawn();
        }
        #[cfg(debug_assertions)]
        if let Some(mut pipeline) = self.prism_terrain.take() {
            if pipeline.dimension == self.debug_dimension && !self.anaglyph {
                pipeline.update(self, camera);
            } else {
                pipeline.reset_history();
            }
            self.prism_terrain = Some(pipeline);
        }
        let offset = self
            .entity_origin
            .map_or(-camera.precise_position(), |origin| {
                origin - camera.precise_position()
            })
            .as_vec3();
        // EntityRenderer.setupFog: linear from a quarter of the far plane to all of it, from
        // the eye in the Nether; for the sky, from the eye to four fifths (0 for no sky).
        // A mod may move the land's fog (NoFog: from the eye to a thousand far planes);
        // the sky's stays, as it does in NoFog's setupFog.
        // The land beyond the chunks takes the fog out with it; the sky's stays.
        #[cfg(not(target_arch = "wasm32"))]
        let land = self.lod_reach().unwrap_or(self.render_distance);
        #[cfg(target_arch = "wasm32")]
        let land = self.render_distance;
        let reach = self.render_distance * self.weather_fog;
        let (near, far) = self.mod_fog.unwrap_or((0.25, 1.));
        let fog_end = land * self.weather_fog * far;
        let fog_start = if self.nether {
            0.
        } else {
            land * self.weather_fog * near
        };
        let sky_fog_end = if self.sky_drawn() { reach * 0.8 } else { 0. };
        let value = CameraUniform {
            inverse_matrix: camera
                .sky_matrix(self.size.0 as f32 / self.size.1 as f32)
                .inverse()
                .to_cols_array_2d(),
            relative_matrix: relative.to_cols_array_2d(),
            matrix: camera
                .matrix(self.size.0 as f32 / self.size.1 as f32)
                .to_cols_array_2d(),
            position: [camera.position.x, camera.position.y, camera.position.z, 1.],
            position_low: camera.position_low().extend(sky_fog_end).to_array(),
            viewport: [self.size.0 as f32, self.size.1 as f32, fog_start, fog_end],
            sky: [
                self.sky_color[0],
                self.sky_color[1],
                self.sky_color[2],
                camera.hand_fov_degrees(),
            ],
            fog: [
                self.fog_color[0] * self.fog_light.0,
                self.fog_color[1] * self.fog_light.0,
                self.fog_color[2] * self.fog_light.0,
                self.fog_color[3],
            ],
            entity_offset: [offset.x, offset.y, offset.z, f32::from(self.sky_subtracted)],
        };
        self.queue
            .write_buffer(&self.uniform, 0, bytemuck::bytes_of(&value));
        if self.anaglyph {
            self.stereo
                .get_or_insert_with(|| StereoComposite::new(&self.device, self.format))
                .prepare(&self.device, self.size, self.format);
            for (i, offset) in [-0.032, 0.032].into_iter().enumerate() {
                let eye = camera.stereo_eye(offset);
                let mut stereo = value;
                stereo.relative_matrix = (relative
                    * glam::Mat4::from_translation(
                        (camera.precise_position() - eye.precise_position()).as_vec3(),
                    ))
                .to_cols_array_2d();
                self.queue
                    .write_buffer(&self.stereo_uniforms[i], 0, bytemuck::bytes_of(&stereo));
            }
        }
        if !self.anaglyph
            && let Some(stereo) = &mut self.stereo
        {
            stereo.targets = None;
        }
    }
    pub(super) fn view(&self) -> View<'_> {
        View {
            frustum: self.frustum.as_ref().filter(|_| self.frustum_culling),
            camera: self.camera_position,
            render_distance: self.chunk_distance(),
        }
    }

    pub(super) fn encode_scene(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        view: &wgpu::TextureView,
        bindings: &wgpu::BindGroup,
        depth: &wgpu::TextureView,
    ) {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Oxide frame"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view,
                resolve_target: None,
                depth_slice: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: depth,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(0.),
                    store: wgpu::StoreOp::Discard,
                }),
                stencil_ops: None,
            }),
            ..Default::default()
        });
        pass.set_bind_group(0, bindings, &[]);
        pass.set_pipeline(&self.terrain_pipeline);
        if self.index_count > 0 {
            pass.set_vertex_buffer(0, self.vertices.slice(..));
            pass.set_index_buffer(self.indices.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..self.index_count, 0, 0..1);
        }
        // Every opaque face before any alpha-tested one: a pipeline that can
        // discard turns off hidden-surface removal on Apple GPUs.
        let visible = self.visible_chunks_in_depth_order();
        // Buffers stay bound across both pipelines; a page's buffers are
        // bound again only when the next section lies in another page.
        let mut bound = None;
        for (pipeline, alpha_tested) in [
            (&self.chunk_opaque_pipeline, false),
            (&self.chunk_pipeline, true),
        ] {
            pass.set_pipeline(pipeline);
            for gpu in visible.iter() {
                let range = if alpha_tested {
                    gpu.cutout_start..gpu.count
                } else {
                    0..gpu.cutout_start
                };
                if range.is_empty() {
                    continue;
                }
                self.chunk_pages
                    .draw(&mut pass, &mut bound, &gpu.storage, range);
            }
        }
        // The land beyond the chunks, where there is none of them.
        #[cfg(not(target_arch = "wasm32"))]
        self.lod.draw(&mut pass);
        // Sky draws just past all terrain depth, so opaque terrain rejects its fragments.
        pass.set_pipeline(&self.sky_pipeline);
        pass.draw(0..3, 0..1);
        // RenderGlobal.renderSky order: sunrise fan, sun and moon, then stars.
        if self.sky_drawn() {
            pass.set_bind_group(1, &self.atmosphere.bindings, &[]);
            pass.set_pipeline(&self.atmosphere.sunrise_pipeline);
            draw_dynamic(&mut pass, &self.atmosphere.sunrise);
            pass.set_pipeline(&self.atmosphere.celestial_pipeline);
            if self.atmosphere.sun_and_moon.count > 0 {
                pass.draw(0..3, 0..1);
            }
            if self.atmosphere.brightness > 0. && !self.atmosphere.mod_stars_replace {
                pass.set_pipeline(&self.atmosphere.star_pipeline);
                draw_dynamic(&mut pass, &self.atmosphere.stars);
            }
            // A mod's sky: the stars and lines it fixed, then this frame's sprites.
            if self.atmosphere.mod_stars.count > 0 || self.atmosphere.mod_sprites.count > 0 {
                pass.set_pipeline(&self.atmosphere.mod_sky_pipeline);
                draw_dynamic(&mut pass, &self.atmosphere.mod_stars);
                draw_dynamic(&mut pass, &self.atmosphere.mod_sprites);
            }
        }
        self.draw_entities(&mut pass);
        #[cfg(not(target_arch = "wasm32"))]
        (self.mod_draw).draw_world(&mut pass, crate::modding::mod_world::Pass::Solid);
        if self.shadows.count > 0 {
            pass.set_pipeline(&self.shadow_pipeline);
            draw_dynamic(&mut pass, &self.shadows);
        }
        if !self.visible_sign_text.is_empty() {
            pass.set_pipeline(&self.sign_pipeline);
            let group = &self.sign_uniform.as_ref().unwrap().1;
            for (i, key) in self.visible_sign_text.iter().enumerate() {
                pass.set_bind_group(1, group, &[i as u32 * self.sign_stride]);
                draw_dynamic(&mut pass, &self.sign_text[key].mesh);
            }
        }
        // Particles and entity labels precede the translucent world pass in Java.
        if self.ghost_labels.count > 0 {
            pass.set_pipeline(&self.ghost_label_pipeline);
            draw_dynamic(&mut pass, &self.ghost_labels);
        }
        if self.labels.count > 0 {
            pass.set_vertex_buffer(0, self.labels.vertices.as_ref().unwrap().slice(..));
            pass.set_index_buffer(
                self.labels.indices.as_ref().unwrap().slice(..),
                wgpu::IndexFormat::Uint32,
            );
            // RenderPlayer.renderName: only the glyphs write depth, not the sneaking background.
            pass.set_pipeline(&self.shadow_pipeline);
            pass.draw_indexed(0..self.label_background_count, 0, 0..1);
            pass.set_pipeline(&self.label_pipeline);
            pass.draw_indexed(self.label_background_count..self.labels.count, 0, 0..1);
        }
        if self.particles.count > 0 {
            pass.set_pipeline(&self.particles_pipeline);
            draw_dynamic(&mut pass, &self.particles);
        }
        if self.underwater {
            self.draw_effects(&mut pass);
        }
        if self.water_mesh.count > 0 {
            if self.atmosphere.fancy {
                pass.set_pipeline(&self.water_depth_pipeline);
                draw_dynamic(&mut pass, &self.water_mesh);
            }
            pass.set_pipeline(&self.water_pipeline);
            draw_dynamic(&mut pass, &self.water_mesh);
        }
        if !self.underwater {
            self.draw_effects(&mut pass);
        }
        if self.lightning_mesh.count > 0 {
            pass.set_pipeline(&self.lightning_pipeline);
            draw_dynamic(&mut pass, &self.lightning_mesh);
        }
        #[cfg(not(target_arch = "wasm32"))]
        (self.mod_draw).draw_world(&mut pass, crate::modding::mod_world::Pass::Clear);
        if self.atmosphere.enabled && self.atmosphere.show_clouds && self.atmosphere.volume.shows()
        {
            pass.set_bind_group(1, &self.atmosphere.bindings, &[]);
            // BetterWeather draws its chunks out to half as far again as the fog reaches.
            self.atmosphere
                .volume
                .draw(&mut pass, self.render_distance * 1.5, self.view().frustum);
        } else if self.atmosphere.enabled
            && self.atmosphere.show_clouds
            && !self.atmosphere.volume.active
        {
            pass.set_bind_group(1, &self.atmosphere.bindings, &[]);
            if self.atmosphere.fancy {
                pass.set_pipeline(&self.atmosphere.cloud_depth);
                draw_dynamic(&mut pass, &self.atmosphere.clouds);
            }
            pass.set_pipeline(&self.atmosphere.cloud_pipeline);
            draw_dynamic(&mut pass, &self.atmosphere.clouds);
        }
        if self.rain_mesh.count > 0 {
            // Rain and snow test depth without writing it, so they follow the clouds: drawn
            // first, the nearer sheets were painted over by the clouds behind them.
            pass.set_pipeline(&self.rain_pipeline);
            draw_dynamic(&mut pass, &self.rain_mesh);
        }
        #[cfg(not(target_arch = "wasm32"))]
        (self.mod_draw).draw_world(&mut pass, crate::modding::mod_world::Pass::Through);
        drop(pass);
        self.encode_first_person_hand(encoder, view, bindings, depth);
        if self.view_overlays.count > 0 {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("First-person environmental overlays"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    resolve_target: None,
                    depth_slice: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            pass.set_bind_group(0, bindings, &[]);
            pass.set_pipeline(&self.view_overlay_pipeline);
            draw_dynamic(&mut pass, &self.view_overlays);
        }
    }
    fn draw_entities(&self, pass: &mut wgpu::RenderPass<'_>) {
        if self.entities.count > 0 {
            pass.set_pipeline(if self.entity_origin.is_some() {
                &self.entity_pipeline
            } else {
                &self.terrain_pipeline
            });
            draw_dynamic(pass, &self.entities);
        }
    }

    #[cfg(debug_assertions)]
    fn encode_prism_world_additions(
        &self,
        pipeline: &prism_terrain::Pipeline,
        encoder: &mut wgpu::CommandEncoder,
        view: &wgpu::TextureView,
    ) {
        let native_entities = !pipeline.composes_entities() && self.entities.count > 0;
        if !native_entities && self.breaking_count == 0 {
            return;
        }
        pipeline.restore_world_depth(encoder, &self.depth_view);
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Native entities and cracks over Prism"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view,
                resolve_target: None,
                depth_slice: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &self.depth_view,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Discard,
                }),
                stencil_ops: None,
            }),
            ..Default::default()
        });
        pass.set_bind_group(0, &self.bindings, &[]);
        if native_entities {
            self.draw_entities(&mut pass);
        }
        if self.breaking_count > 0 {
            pass.set_pipeline(&self.prism_breaking_pipeline);
            draw_dynamic_range(&mut pass, &self.effects, 0..self.breaking_count);
        }
    }

    /// EntityRenderer.renderWorld calls renderSky only at Far and Normal, and renderSky
    /// draws nothing in the Nether: no sky planes, sunrise, sun, moon or stars.
    pub(super) fn sky_drawn(&self) -> bool {
        self.atmosphere.enabled && self.storm.1 < 2
    }
    fn draw_effects(&self, pass: &mut wgpu::RenderPass<'_>) {
        if self.breaking_count > 0 {
            pass.set_pipeline(&self.breaking_pipeline);
            draw_dynamic_range(pass, &self.effects, 0..self.breaking_count);
        }
        if self.breaking_count < self.effects.count {
            pass.set_pipeline(&self.effects_pipeline);
            draw_dynamic_range(pass, &self.effects, self.breaking_count..self.effects.count);
        }
    }

    fn encode_first_person_hand(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        view: &wgpu::TextureView,
        bindings: &wgpu::BindGroup,
        depth: &wgpu::TextureView,
    ) {
        if self.hand.count > 0 {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("First-person hand"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    resolve_target: None,
                    depth_slice: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: depth,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(0.),
                        store: wgpu::StoreOp::Discard,
                    }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });
            pass.set_bind_group(0, bindings, &[]);
            pass.set_pipeline(&self.hand_pipeline);
            draw_dynamic(&mut pass, &self.hand);
        }
    }

    pub(super) fn encode(&self, encoder: &mut wgpu::CommandEncoder, view: &wgpu::TextureView) {
        #[cfg(debug_assertions)]
        let terrain_pipeline = self.prism_terrain.as_ref().filter(|pipeline| {
            pipeline.dimension == self.debug_dimension
                && !self.anaglyph
                && (self.index_count > 0 || !self.chunks.is_empty())
        });
        #[cfg(debug_assertions)]
        if let Some(pipeline) = terrain_pipeline {
            pipeline.encode(self, encoder, view);
            self.encode_prism_world_additions(pipeline, encoder, view);
            self.encode_first_person_hand(encoder, view, &self.bindings, &self.depth_view);
        } else {
            self.encode_native_scene(encoder, view);
        }
        #[cfg(not(debug_assertions))]
        self.encode_native_scene(encoder, view);
        #[cfg(not(target_arch = "wasm32"))]
        let mods = self.mods_drawn();
        #[cfg(target_arch = "wasm32")]
        let mods = false;
        if self.hud.count > 0 || self.crosshair.count > 0 || mods {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("HUD"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    resolve_target: None,
                    depth_slice: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            #[cfg(not(target_arch = "wasm32"))]
            self.draw_ui_with_mods(&mut pass);
            #[cfg(target_arch = "wasm32")]
            {
                pass.set_bind_group(0, &self.bindings, &[]);
                pass.set_pipeline(&self.hud_pipeline);
                draw_dynamic(&mut pass, &self.hud);
                pass.set_pipeline(&self.crosshair_pipeline);
                draw_dynamic(&mut pass, &self.crosshair);
            }
        }
    }

    fn encode_native_scene(&self, encoder: &mut wgpu::CommandEncoder, view: &wgpu::TextureView) {
        if let Some(scaled) = self.active_scaled_scene() {
            self.encode_scene(encoder, &scaled.color, &self.bindings, &scaled.depth);
            scaled.upscale(encoder, view);
            return;
        }
        #[cfg(debug_assertions)]
        let scene_view = self.prism_final.as_ref().map_or(view, |p| &p.scene);
        #[cfg(debug_assertions)]
        let debug_pipeline = self.debug_pipeline.as_ref().filter(|pipeline| {
            pipeline
                .dimension
                .is_none_or(|dimension| dimension == self.debug_dimension)
        });
        #[cfg(debug_assertions)]
        let scene_view = debug_pipeline.map_or(scene_view, |pipeline| &pipeline.scene);
        #[cfg(not(debug_assertions))]
        let scene_view = view;
        if self.anaglyph
            && let Some((stereo, targets)) = self
                .stereo
                .as_ref()
                .and_then(|stereo| stereo.targets.as_ref().map(|targets| (stereo, targets)))
        {
            for i in 0..2 {
                self.encode_scene(
                    encoder,
                    &targets.views[i],
                    &self.stereo_bindings[i],
                    &self.depth_view,
                );
            }
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Red/cyan stereo composite"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: scene_view,
                    resolve_target: None,
                    depth_slice: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            pass.set_pipeline(&stereo.pipeline);
            pass.set_bind_group(0, &targets.bindings, &[]);
            pass.draw(0..3, 0..1);
        } else {
            self.encode_scene(encoder, scene_view, &self.bindings, &self.depth_view);
        }
        #[cfg(debug_assertions)]
        if let Some(final_pass) = &self.prism_final {
            final_pass.encode(encoder, view);
        }
        #[cfg(debug_assertions)]
        if let Some(pipeline) = debug_pipeline {
            pipeline.encode(encoder, view);
        }
    }

    pub fn draw(&mut self, camera: &Camera, log_timings: bool) -> Result<()> {
        self.stats.scene_encode_ms = 0.;
        self.stats.queue_submit_ms = 0.;
        self.stats.encode_ms = 0.;
        self.stats.present_ms = 0.;
        self.update_water(camera);
        self.update_camera(camera);
        let Some(surface) = &self.surface else {
            return Ok(());
        };
        let acquire_started = web_time::Instant::now();
        let acquired = surface.get_current_texture();
        self.stats.surface_acquire_ms = acquire_started.elapsed().as_secs_f64() * 1000.;
        let (frame, suboptimal) = match acquired {
            wgpu::CurrentSurfaceTexture::Success(frame) => (frame, false),
            wgpu::CurrentSurfaceTexture::Suboptimal(frame) => (frame, true),
            wgpu::CurrentSurfaceTexture::Timeout | wgpu::CurrentSurfaceTexture::Occluded => {
                return Ok(());
            }
            wgpu::CurrentSurfaceTexture::Outdated => {
                surface.configure(&self.device, self.config.as_ref().unwrap());
                return Ok(());
            }
            wgpu::CurrentSurfaceTexture::Lost => {
                self.surface = Some(
                    self.instance
                        .create_surface(self.window.as_ref().unwrap().clone())?,
                );
                self.surface
                    .as_ref()
                    .unwrap()
                    .configure(&self.device, self.config.as_ref().unwrap());
                return Ok(());
            }
            wgpu::CurrentSurfaceTexture::Validation => bail!("GPU surface validation failed"),
        };
        let encode_started = web_time::Instant::now();
        let view = frame.texture.create_view(&wgpu::TextureViewDescriptor {
            format: Some(self.format),
            ..Default::default()
        });
        let mut encoder = self.device.create_command_encoder(&Default::default());
        self.encode(&mut encoder, &view);
        let commands = encoder.finish();
        if log_timings {
            self.stats.scene_encode_ms = encode_started.elapsed().as_secs_f64() * 1000.;
        }
        if let Some(window) = &self.window {
            window.pre_present_notify();
        }
        let submit_started = log_timings.then(web_time::Instant::now);
        self.queue.submit([commands]);
        let present_started = web_time::Instant::now();
        self.stats.encode_ms = (present_started - encode_started).as_secs_f64() * 1000.;
        if let Some(started) = submit_started {
            self.stats.queue_submit_ms = (present_started - started).as_secs_f64() * 1000.;
        }
        self.queue.present(frame);
        self.stats.present_ms = present_started.elapsed().as_secs_f64() * 1000.;
        if suboptimal {
            surface.configure(&self.device, self.config.as_ref().unwrap());
        }
        if self
            .startup
            .as_mut()
            .is_some_and(|state| state.presented(web_time::Instant::now()))
        {
            self.startup = None;
        }
        Ok(())
    }

    pub fn cancel_startup(&mut self) {
        if let Some(mut state) = self.startup.take() {
            state.cancel();
        }
    }

    /// Uses the same shader and mesh as the interactive window. The picture is of the screen,
    /// which is opaque: whatever the passes left in the target's alpha (the sunrise's glow
    /// blends into it) is not kept, as ScreenShotHelper keeps none.
    pub fn snapshot(&mut self, camera: &Camera, path: &Path) -> Result<()> {
        self.update_water(camera);
        self.update_camera(camera);
        let mut image = self.capture_image()?;
        for pixel in image.pixels_mut() {
            pixel[3] = 255;
        }
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent)?;
        }
        image.save(path)?;
        println!("Snapshot saved: {}", path.display());
        Ok(())
    }

    pub(super) fn capture_image(&self) -> Result<image::RgbaImage> {
        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Snapshot"),
            size: wgpu::Extent3d {
                width: self.size.0,
                height: self.size.1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: self.format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let padded_row = (self.size.0 * 4).div_ceil(256) * 256;
        let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Snapshot readback"),
            size: u64::from(padded_row) * u64::from(self.size.1),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = self.device.create_command_encoder(&Default::default());
        self.encode(&mut encoder, &texture.create_view(&Default::default()));
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded_row),
                    rows_per_image: Some(self.size.1),
                },
            },
            texture.size(),
        );
        let submission = self.queue.submit([encoder.finish()]);
        let (sender, receiver) = mpsc::sync_channel(1);
        buffer
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |result| {
                let _ = sender.send(result);
            });
        self.device.poll(wgpu::PollType::Wait {
            submission_index: Some(submission),
            timeout: Some(Duration::from_secs(20)),
        })?;
        receiver.recv_timeout(Duration::from_secs(20))??;
        let mapped = buffer.slice(..).get_mapped_range()?;
        let mut pixels = Vec::with_capacity((self.size.0 * self.size.1 * 4) as usize);
        for row in mapped.chunks_exact(padded_row as usize) {
            pixels.extend_from_slice(&row[..self.size.0 as usize * 4]);
        }
        if matches!(
            self.format,
            wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Bgra8UnormSrgb
        ) {
            for pixel in pixels.as_chunks_mut::<4>().0 {
                pixel.swap(0, 2);
            }
        }
        drop(mapped);
        buffer.unmap();
        image::RgbaImage::from_raw(self.size.0, self.size.1, pixels)
            .context("Invalid snapshot dimensions")
    }
}
