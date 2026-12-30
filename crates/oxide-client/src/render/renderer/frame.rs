//! Drawing a frame: camera uniforms, the world, hand and HUD passes, presentation and snapshots.

use super::*;

/// The halo the HUD's pass still has to lay over the frame (`HaloPass::compose`).
#[cfg(not(target_arch = "wasm32"))]
type Owed<'a> = Option<&'a glow::HaloPass>;
#[cfg(target_arch = "wasm32")]
type Owed<'a> = Option<&'a ()>;

/// The pipelines of what the light falls on.
struct Lit<'a> {
    terrain: &'a wgpu::RenderPipeline,
    chunk: &'a wgpu::RenderPipeline,
    chunk_opaque: &'a wgpu::RenderPipeline,
    chunk_holed: &'a wgpu::RenderPipeline,
    entity: &'a wgpu::RenderPipeline,
    particles: &'a wgpu::RenderPipeline,
    water: &'a wgpu::RenderPipeline,
    hand: &'a wgpu::RenderPipeline,
    breaking: &'a wgpu::RenderPipeline,
    /// What of them glows, drawn after them into the scene's alpha.
    terrain_glow: Option<&'a wgpu::RenderPipeline>,
    entity_glow: Option<&'a wgpu::RenderPipeline>,
    hand_glow: Option<&'a wgpu::RenderPipeline>,
    /// How much the sky's lights glow, drawn after each.
    #[cfg(not(target_arch = "wasm32"))]
    sky_glow: Option<&'a glow::SkyGlow>,
}

/// The place a view is seen from, as `matrix` has it: the one it puts at the middle of the
/// picture and at no distance, where all its lines of sight meet.
fn seen_from(matrix: glam::Mat4) -> Option<glam::DVec3> {
    let rows = matrix.as_dmat4().transpose();
    let [x, y, w] = [rows.x_axis, rows.y_axis, rows.w_axis];
    let turn = glam::DMat3::from_cols(x.truncate(), y.truncate(), w.truncate()).transpose();
    let from = turn.inverse() * -glam::DVec3::new(x.w, y.w, w.w);
    (turn.determinant().abs() > 1e-9 && from.is_finite()).then_some(from)
}

impl Renderer {
    /// Works out which chunks `camera` sees, ahead of `draw`: that finds it done, and does it
    /// again only if something it depends on has changed since.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn look_ahead(&mut self, camera: &Camera) {
        let relative = camera.relative_matrix(self.size.0 as f32 / self.size.1 as f32);
        self.looked_ms = self.find_visible(camera.precise_position(), relative);
    }

    /// The chunks seen from `position`, if they are not those of the last call; the time it
    /// took, in milliseconds.
    fn find_visible(&mut self, position: glam::DVec3, relative: glam::Mat4) -> f64 {
        let started = web_time::Instant::now();
        let frustum = Frustum::new(relative);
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
            self.seen_from = seen_from(relative).map(|from| position + from);
            let mut visible = std::mem::take(&mut self.visible_chunks);
            let (culling, indices, draws) = self.collect_visible_chunks(&mut visible);
            if self.batched {
                self.prepare_draws(&visible, relative);
            }
            self.visible_chunks = visible;
            self.visibility_settings = Some(settings);
            self.stats.culling = culling;
            self.stats.total_chunks = self.chunks.len();
            self.stats.visible_chunks = self.visible_chunks.len();
            self.stats.terrain_triangles = (indices + self.index_count as usize) / 3;
            self.stats.terrain_draws = draws + usize::from(self.index_count > 0);
        }
        started.elapsed().as_secs_f64() * 1000.
    }

    pub(super) fn update_camera(&mut self, camera: &Camera) {
        self.stats.scaled_scene_size = self.active_scaled_scene().map(|scene| scene.size);
        let atmosphere_started = web_time::Instant::now();
        let ticks = self.atmosphere.started.elapsed().as_secs_f64() * 20.;
        let view = self.land_reach();
        self.stats.cloud_mesh_upload_bytes =
            self.atmosphere
                .update(&self.device, &self.queue, camera, self.size, ticks, view);
        self.stats.atmosphere_ms = atmosphere_started.elapsed().as_secs_f64() * 1000.;
        let position = camera.precise_position();
        let relative = camera.relative_matrix(self.size.0 as f32 / self.size.1 as f32);
        self.stats.visibility_ms = std::mem::take(&mut self.looked_ms);
        self.stats.visibility_ms += self.find_visible(position, relative);
        self.stats.water_triangles = self.water_mesh.count as usize / 3;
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
        let land = self.land_reach();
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
        #[cfg(not(target_arch = "wasm32"))]
        self.prepare_glow();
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
    /// How far the land is seen, in blocks: the chunks, or the land beyond them.
    fn land_reach(&self) -> f32 {
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(reach) = self.lod_reach() {
            return reach;
        }
        self.render_distance
    }
    pub(super) fn view(&self) -> View<'_> {
        View {
            frustum: self.frustum.as_ref().filter(|_| self.frustum_culling),
            camera: self.camera_position,
            render_distance: self.chunk_distance(),
        }
    }

    /// Draws the scene; where something in it may glow, aside first and then with its halo.
    pub(super) fn encode_scene(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        view: &wgpu::TextureView,
        bindings: &wgpu::BindGroup,
        depth: &wgpu::TextureView,
    ) {
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(halo) = self.glow().and_then(|glow| glow.halo()) {
            self.encode_world(encoder, halo.scene(), bindings, depth);
            halo.encode(encoder, view);
            return;
        }
        self.encode_world(encoder, view, bindings, depth);
    }

    /// `encode_scene` for a frame's own target, whose last pass, the HUD's, lays the halo:
    /// the halo owed, if there is one.
    #[cfg(not(target_arch = "wasm32"))]
    fn encode_scene_owing(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        view: &wgpu::TextureView,
        depth: &wgpu::TextureView,
    ) -> Option<&glow::HaloPass> {
        let Some(halo) = self.glow().and_then(|glow| glow.halo()) else {
            self.encode_world(encoder, view, &self.bindings, depth);
            return None;
        };
        self.encode_world(encoder, halo.scene(), &self.bindings, depth);
        halo.gather(encoder);
        Some(halo)
    }

    /// A pass over the world: the `first` of them clears what was there, and the `last`
    /// leaves no depth.
    fn begin_world<'a>(
        &self,
        encoder: &'a mut wgpu::CommandEncoder,
        view: &wgpu::TextureView,
        bindings: &wgpu::BindGroup,
        depth: &wgpu::TextureView,
        (first, last): (bool, bool),
    ) -> wgpu::RenderPass<'a> {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Oxide frame"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view,
                resolve_target: None,
                depth_slice: None,
                ops: wgpu::Operations {
                    load: if first {
                        wgpu::LoadOp::Clear(wgpu::Color::BLACK)
                    } else {
                        wgpu::LoadOp::Load
                    },
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: depth,
                depth_ops: Some(wgpu::Operations {
                    load: if first {
                        wgpu::LoadOp::Clear(0.)
                    } else {
                        wgpu::LoadOp::Load
                    },
                    store: if last {
                        wgpu::StoreOp::Discard
                    } else {
                        wgpu::StoreOp::Store
                    },
                }),
                stencil_ops: None,
            }),
            ..Default::default()
        });
        pass.set_bind_group(0, bindings, &[]);
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(glow) = self.glow() {
            pass.set_bind_group(2, &glow.bindings, &[]);
        }
        pass
    }

    fn encode_world(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        view: &wgpu::TextureView,
        bindings: &wgpu::BindGroup,
        depth: &wgpu::TextureView,
    ) {
        let lit = self.lit_pipelines();
        // What is drawn and what is not yet: the land past the nearest waits for a pass of
        // its own, to be held against what hides it.
        #[cfg(not(target_arch = "wasm32"))]
        let waits = self.lod.waits();
        #[cfg(target_arch = "wasm32")]
        let waits = false;
        // Every opaque face before any alpha-tested one: a pipeline that can
        // discard turns off hidden-surface removal on Apple GPUs.
        let visible = self.visible_chunks_in_depth_order();
        let batched = self.batched && matches!(visible, std::borrow::Cow::Borrowed(_));
        // So too do the sections past the nearest.
        #[cfg(not(target_arch = "wasm32"))]
        let hidden = (self.hidden.as_ref()).filter(|hidden| batched && !hidden.idle());
        #[cfg(not(target_arch = "wasm32"))]
        let last = !waits && hidden.is_none();
        #[cfg(target_arch = "wasm32")]
        let last = !waits;
        let mut pass = self.begin_world(encoder, view, bindings, depth, (true, last));
        pass.set_pipeline(lit.terrain);
        if self.index_count > 0 {
            pass.set_vertex_buffer(0, self.vertices.slice(..));
            pass.set_index_buffer(self.indices.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..self.index_count, 0, 0..1);
        }
        // Buffers stay bound across both pipelines; a page's buffers are
        // bound again only when the next section lies in another page.
        let mut bound = None;
        // Each kind of face by what draws it, those with no alpha test first.
        let coats = [
            lit.chunk_opaque,
            lit.chunk_holed,
            lit.chunk,
            lit.chunk_opaque,
        ];
        if batched {
            let draw = |pass: &mut wgpu::RenderPass<'_>, bound: &mut _, far: bool| {
                for (coat, pipeline) in coats.into_iter().enumerate() {
                    #[cfg(test)]
                    let counting = (self.counting.as_ref()).filter(|_| hidden.is_none() && !far);
                    #[cfg(test)]
                    if let Some(set) = counting {
                        pass.begin_pipeline_statistics_query(set, coat as u32);
                    }
                    pass.set_pipeline(pipeline);
                    (self.chunk_pages).draw_batches(pass, bound, &self.batches, far, coat);
                    #[cfg(test)]
                    if counting.is_some() {
                        pass.end_pipeline_statistics_query();
                    }
                }
            };
            draw(&mut pass, &mut bound, false);
            #[cfg(not(target_arch = "wasm32"))]
            if let Some(hidden) = hidden {
                drop(pass);
                hidden.encode(&self.device, &self.queue, encoder, depth);
                pass = self.begin_world(encoder, view, bindings, depth, (false, !waits));
                bound = None;
            }
            draw(&mut pass, &mut bound, true);
        } else {
            for (coat, pipeline) in coats.into_iter().enumerate() {
                pass.set_pipeline(pipeline);
                for gpu in visible.iter() {
                    let (faces, ways) = self.faces(gpu);
                    if faces.coats(gpu.seen) & 1 << coat != 0 {
                        faces.runs(ways, coat, gpu.seen, self.draw_gap, |run| {
                            (self.chunk_pages).draw(&mut pass, &mut bound, &gpu.storage, run);
                        });
                    }
                }
            }
        }
        // The land beyond the chunks, where there is none of them.
        #[cfg(not(target_arch = "wasm32"))]
        self.lod.draw(&mut pass);
        #[cfg(not(target_arch = "wasm32"))]
        if waits {
            drop(pass);
            self.lod.cull(&self.device, encoder, depth);
            pass = self.begin_world(encoder, view, bindings, depth, (false, true));
            self.lod.draw_found(&mut pass);
        }
        // Sky draws just past all terrain depth, so opaque terrain rejects its fragments.
        pass.set_pipeline(&self.sky_pipeline);
        pass.draw(0..3, 0..1);
        // RenderGlobal.renderSky order: sunrise fan, sun and moon, then stars.
        if self.sky_drawn() {
            pass.set_bind_group(1, &self.atmosphere.bindings, &[]);
            // Each piece, and then what of it glows (`glow::SkyGlow`), where anything does.
            #[cfg(not(target_arch = "wasm32"))]
            let glows = lit.sky_glow;
            #[cfg(target_arch = "wasm32")]
            let glows: Option<&()> = None;
            let atmosphere = &self.atmosphere;
            pass.set_pipeline(&atmosphere.sunrise_pipeline);
            draw_dynamic(&mut pass, &atmosphere.sunrise);
            #[cfg(not(target_arch = "wasm32"))]
            if let Some(glow) = glows {
                pass.set_pipeline(&glow.sunrise);
                draw_dynamic(&mut pass, &atmosphere.sunrise);
            }
            if atmosphere.sun_and_moon.count > 0 {
                pass.set_pipeline(&atmosphere.celestial_pipeline);
                pass.draw(0..3, 0..1);
                #[cfg(not(target_arch = "wasm32"))]
                if let Some(glow) = glows {
                    pass.set_pipeline(&glow.celestial);
                    pass.draw(0..3, 0..1);
                }
            }
            if atmosphere.brightness > 0. && !atmosphere.mod_stars_replace {
                pass.set_pipeline(&atmosphere.star_pipeline);
                draw_dynamic(&mut pass, &atmosphere.stars);
                #[cfg(not(target_arch = "wasm32"))]
                if let Some(glow) = glows {
                    pass.set_pipeline(&glow.stars);
                    draw_dynamic(&mut pass, &atmosphere.stars);
                }
            }
            // A mod's sky: the stars and lines it fixed, then this frame's sprites.
            if atmosphere.mod_stars.count > 0 || atmosphere.mod_sprites.count > 0 {
                pass.set_pipeline(&atmosphere.mod_sky_pipeline);
                draw_dynamic(&mut pass, &atmosphere.mod_stars);
                draw_dynamic(&mut pass, &atmosphere.mod_sprites);
                #[cfg(not(target_arch = "wasm32"))]
                if let Some(glow) = glows {
                    pass.set_pipeline(&glow.mod_sky);
                    draw_dynamic(&mut pass, &atmosphere.mod_stars);
                    draw_dynamic(&mut pass, &atmosphere.mod_sprites);
                }
            }
            let _ = glows;
        }
        self.draw_entities(&mut pass, &lit);
        #[cfg(not(target_arch = "wasm32"))]
        self.draw_mod_world(&mut pass, crate::modding::mod_world::Pass::Solid);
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
        self.draw_labels(&mut pass);
        if self.particles.count > 0 {
            pass.set_pipeline(lit.particles);
            draw_dynamic(&mut pass, &self.particles);
            if let Some(glow) = lit.entity_glow {
                pass.set_pipeline(glow);
                draw_dynamic(&mut pass, &self.particles);
            }
        }
        if self.underwater {
            self.draw_effects(&mut pass, &lit);
        }
        if self.water_mesh.count > 0 {
            if self.atmosphere.fancy {
                pass.set_pipeline(&self.water_depth_pipeline);
                self.draw_water(&mut pass);
            }
            pass.set_pipeline(lit.water);
            self.draw_water(&mut pass);
            if let Some(glow) = lit.terrain_glow.filter(|_| !self.portals.is_empty()) {
                pass.set_pipeline(glow);
                self.draw_water(&mut pass);
            }
        }
        if !self.underwater {
            self.draw_effects(&mut pass, &lit);
        }
        if self.lightning_mesh.count > 0 {
            pass.set_pipeline(&self.lightning_pipeline);
            draw_dynamic(&mut pass, &self.lightning_mesh);
        }
        if self.atmosphere.enabled
            && self.atmosphere.clouds_shown()
            && self.atmosphere.volume.shows()
        {
            pass.set_bind_group(1, &self.atmosphere.bindings, &[]);
            // BetterWeather draws its chunks out to half as far again as the fog reaches.
            self.atmosphere
                .volume
                .draw(&mut pass, self.render_distance * 1.5, self.view().frustum);
        } else if self.atmosphere.enabled
            && self.atmosphere.clouds_shown()
            && !self.atmosphere.volume.active
        {
            pass.set_bind_group(1, &self.atmosphere.bindings, &[]);
            if self.atmosphere.fancy_clouds {
                pass.set_pipeline(&self.atmosphere.cloud_depth);
                draw_dynamic(&mut pass, &self.atmosphere.clouds);
            }
            pass.set_pipeline(&self.atmosphere.cloud_pipeline);
            draw_dynamic(&mut pass, &self.atmosphere.clouds);
        }
        // What mods draw seen-through writes no depth, so it comes after the clouds, which do:
        // drawn before, a cloud behind it painted over it, and a cloud before it still hides it.
        #[cfg(not(target_arch = "wasm32"))]
        self.draw_mod_world(&mut pass, crate::modding::mod_world::Pass::Clear);
        if self.rain_mesh.count > 0 {
            // Rain and snow test depth without writing it, so they follow the clouds: drawn
            // first, the nearer sheets were painted over by the clouds behind them.
            pass.set_pipeline(&self.rain_pipeline);
            draw_dynamic(&mut pass, &self.rain_mesh);
        }
        #[cfg(not(target_arch = "wasm32"))]
        self.draw_mod_world(&mut pass, crate::modding::mod_world::Pass::Through);
        drop(pass);
        self.encode_first_person_hand(encoder, view, bindings, depth, &lit);
        self.encode_view_overlays(encoder, view, bindings);
    }

    /// The inside-a-block, underwater and fire screen overlays, over the hand.
    fn encode_view_overlays(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        view: &wgpu::TextureView,
        bindings: &wgpu::BindGroup,
    ) {
        if self.view_overlays.count == 0 {
            return;
        }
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
    fn draw_entities(&self, pass: &mut wgpu::RenderPass<'_>, lit: &Lit<'_>) {
        if self.entities.count > 0 {
            let placed = self.entity_origin.is_some();
            pass.set_pipeline(if placed { lit.entity } else { lit.terrain });
            draw_dynamic(pass, &self.entities);
            if let Some(glow) = lit.entity_glow.filter(|_| placed) {
                pass.set_pipeline(glow);
                draw_dynamic(pass, &self.entities);
            }
        }
    }

    /// The game's own pipelines, or those that light the scene in colour.
    fn lit_pipelines(&self) -> Lit<'_> {
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(glow) = self.glow()
            && let Some(own) = glow.pipelines()
        {
            let halo = glow.halo().is_some();
            return Lit {
                terrain: &own.terrain,
                chunk: &own.chunk,
                chunk_opaque: &own.chunk_opaque,
                chunk_holed: &own.chunk,
                entity: &own.entity,
                particles: &own.particles,
                water: &own.water,
                hand: &own.hand,
                breaking: &own.breaking,
                terrain_glow: halo.then_some(&own.terrain_glow),
                entity_glow: halo.then_some(&own.entity_glow),
                hand_glow: halo.then_some(&own.hand_glow),
                sky_glow: glow.sky(),
            };
        }
        self.plain_pipelines()
    }
    fn plain_pipelines(&self) -> Lit<'_> {
        Lit {
            terrain: &self.terrain_pipeline,
            chunk: &self.chunk_pipeline,
            chunk_opaque: &self.chunk_opaque_pipeline,
            chunk_holed: &self.chunk_holed_pipeline,
            entity: &self.entity_pipeline,
            particles: &self.particles_pipeline,
            water: &self.water_pipeline,
            hand: &self.hand_pipeline,
            breaking: &self.breaking_pipeline,
            terrain_glow: None,
            entity_glow: None,
            hand_glow: None,
            #[cfg(not(target_arch = "wasm32"))]
            sky_glow: None,
        }
    }

    #[cfg(debug_assertions)]
    fn encode_prism_world_additions(
        &self,
        pipeline: &prism_terrain::Pipeline,
        encoder: &mut wgpu::CommandEncoder,
        view: &wgpu::TextureView,
    ) {
        // Entities the pack passes did not draw. With a pack entity program
        // and no compatible native writer, that is the unsorted remainder.
        let remainder = self
            .prism_entity_batches
            .as_ref()
            .filter(|_| pipeline.runs_entity_program())
            .map(|batches| batches.native.clone());
        let native_entities = !pipeline.composes_entities()
            && self.entities.count > 0
            && remainder.as_ref().is_none_or(|range| !range.is_empty());
        // The pack's `clouds` property can turn the vanilla layer off.
        let clouds = pipeline.pack.native_clouds
            && self.atmosphere.enabled
            && self.atmosphere.clouds_shown()
            && self.atmosphere.clouds.count > 0;
        // A pack's weather program already drew sorted rain and snow, and its
        // particle program the sorted part of the particle mesh.
        let native_rain = self.rain_mesh.count > 0
            && !(pipeline.runs_weather_program() && self.prism_weather.is_some());
        let particle_remainder = self
            .prism_particle_batches
            .as_ref()
            .filter(|_| pipeline.runs_particle_program())
            .map(|batches| batches.native.clone());
        let native_particles = self.particles.count > 0
            && particle_remainder
                .as_ref()
                .is_none_or(|range| !range.is_empty());
        // A pack's entity program drew the name tags it was given.
        let labels = (self.ghost_labels.count > 0 || self.labels.count > 0)
            && !(pipeline.runs_label_program() && self.prism_labels.is_some());
        // A pack's block-entity program drew the sign text.
        let signs = !self.visible_sign_text.is_empty() && !pipeline.runs_sign_program();
        // Beta draws cracks, the block outline and the fishing line before
        // water with the eye in water, and after it otherwise.
        let native_lines = !pipeline.runs_line_program();
        let effects = if native_lines {
            self.effects.count > 0
        } else {
            self.breaking_count > 0
        };
        let before_water =
            native_entities || signs || labels || native_particles || (effects && self.underwater);
        let after_water =
            (effects && !self.underwater) || native_rain || self.lightning_mesh.count > 0 || clouds;
        // What Beta draws before its translucent pass tests the pack's opaque
        // depth, and what it draws afterwards the depth with water in it.
        if before_water {
            pipeline.restore_world_depth(
                encoder,
                &self.depth_view,
                prism_terrain::WorldDepth::Opaque,
            );
            let mut pass = self.begin_prism_additions(encoder, view);
            if native_entities {
                match (
                    remainder,
                    &self.entities.vertices,
                    &self.prism_entity_indices,
                ) {
                    (Some(range), Some(vertices), Some(indices)) => {
                        pass.set_pipeline(if self.entity_origin.is_some() {
                            &self.entity_pipeline
                        } else {
                            &self.terrain_pipeline
                        });
                        pass.set_vertex_buffer(0, vertices.slice(..));
                        pass.set_index_buffer(indices.slice(..), wgpu::IndexFormat::Uint32);
                        pass.draw_indexed(range, 0, 0..1);
                    }
                    _ => self.draw_entities(&mut pass, &self.plain_pipelines()),
                }
            }
            if signs {
                pass.set_pipeline(&self.prism_sign_pipeline);
                let group = &self.sign_uniform.as_ref().unwrap().1;
                for (i, key) in self.visible_sign_text.iter().enumerate() {
                    pass.set_bind_group(1, group, &[i as u32 * self.sign_stride]);
                    draw_dynamic(&mut pass, &self.sign_text[key].mesh);
                }
            }
            if labels {
                self.draw_labels(&mut pass);
            }
            if native_particles {
                pass.set_pipeline(&self.particles_pipeline);
                match (
                    particle_remainder,
                    &self.particles.vertices,
                    &self.prism_particle_indices,
                ) {
                    (Some(range), Some(vertices), Some(indices)) => {
                        pass.set_vertex_buffer(0, vertices.slice(..));
                        pass.set_index_buffer(indices.slice(..), wgpu::IndexFormat::Uint32);
                        pass.draw_indexed(range, 0, 0..1);
                    }
                    _ => draw_dynamic(&mut pass, &self.particles),
                }
            }
            if self.underwater {
                self.draw_prism_effects(&mut pass, native_lines);
            }
        }
        if after_water {
            pipeline.restore_world_depth(
                encoder,
                &self.depth_view,
                prism_terrain::WorldDepth::Scene,
            );
            let mut pass = self.begin_prism_additions(encoder, view);
            if !self.underwater {
                self.draw_prism_effects(&mut pass, native_lines);
            }
            if native_rain {
                pass.set_pipeline(&self.rain_pipeline);
                draw_dynamic(&mut pass, &self.rain_mesh);
            }
            if self.lightning_mesh.count > 0 {
                pass.set_pipeline(&self.lightning_pipeline);
                draw_dynamic(&mut pass, &self.lightning_mesh);
            }
            if clouds {
                pass.set_bind_group(1, &self.atmosphere.bindings, &[]);
                if self.atmosphere.fancy_clouds {
                    pass.set_pipeline(&self.atmosphere.cloud_depth);
                    draw_dynamic(&mut pass, &self.atmosphere.clouds);
                }
                pass.set_pipeline(&self.atmosphere.cloud_pipeline);
                draw_dynamic(&mut pass, &self.atmosphere.clouds);
            }
        }
    }

    /// A pass over the pack's image that tests the depth restored from it.
    #[cfg(debug_assertions)]
    fn begin_prism_additions<'encoder>(
        &self,
        encoder: &'encoder mut wgpu::CommandEncoder,
        view: &wgpu::TextureView,
    ) -> wgpu::RenderPass<'encoder> {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Native draws over Prism"),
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
        pass
    }

    /// Cracks with the bias that restored pack depth needs, then the block
    /// outline and the fishing line unless the pack's line program drew them.
    #[cfg(debug_assertions)]
    fn draw_prism_effects(&self, pass: &mut wgpu::RenderPass<'_>, lines: bool) {
        if self.breaking_count > 0 {
            pass.set_pipeline(&self.prism_breaking_pipeline);
            draw_dynamic_range(pass, &self.effects, 0..self.breaking_count);
        }
        if lines && self.breaking_count < self.effects.count {
            pass.set_pipeline(&self.effects_pipeline);
            draw_dynamic_range(pass, &self.effects, self.breaking_count..self.effects.count);
        }
    }

    /// Names seen through walls, then sneaking backgrounds, then the glyphs.
    fn draw_labels(&self, pass: &mut wgpu::RenderPass<'_>) {
        if self.ghost_labels.count > 0 {
            pass.set_pipeline(&self.ghost_label_pipeline);
            draw_dynamic(pass, &self.ghost_labels);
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
    }

    /// EntityRenderer.renderWorld calls renderSky only at Far and Normal, and renderSky
    /// draws nothing in the Nether: no sky planes, sunrise, sun, moon or stars.
    pub(super) fn sky_drawn(&self) -> bool {
        self.atmosphere.enabled && self.storm.1 < 2
    }
    fn draw_effects(&self, pass: &mut wgpu::RenderPass<'_>, lit: &Lit<'_>) {
        if self.breaking_count > 0 {
            pass.set_pipeline(lit.breaking);
            draw_dynamic_range(pass, &self.effects, 0..self.breaking_count);
        }
        if self.breaking_count < self.effects.count {
            pass.set_pipeline(&self.effects_pipeline);
            draw_dynamic_range(pass, &self.effects, self.breaking_count..self.effects.count);
        }
    }

    /// The first-person triangles a pack's hand program did not draw, with
    /// Oxide's own hand shader over the pack's image.
    #[cfg(debug_assertions)]
    fn encode_prism_hand_remainder(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        view: &wgpu::TextureView,
        range: &std::ops::Range<u32>,
    ) {
        let (Some(vertices), Some(indices)) = (&self.hand.vertices, &self.prism_hand_indices)
        else {
            return;
        };
        if range.is_empty() || self.hand.count == 0 {
            return;
        }
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("First-person hand remainder"),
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
                    load: wgpu::LoadOp::Clear(0.),
                    store: wgpu::StoreOp::Discard,
                }),
                stencil_ops: None,
            }),
            ..Default::default()
        });
        pass.set_bind_group(0, &self.bindings, &[]);
        pass.set_pipeline(&self.hand_pipeline);
        pass.set_vertex_buffer(0, vertices.slice(..));
        pass.set_index_buffer(indices.slice(..), wgpu::IndexFormat::Uint32);
        pass.draw_indexed(range.clone(), 0, 0..1);
    }

    fn encode_first_person_hand(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        view: &wgpu::TextureView,
        bindings: &wgpu::BindGroup,
        depth: &wgpu::TextureView,
        lit: &Lit<'_>,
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
            #[cfg(not(target_arch = "wasm32"))]
            if let Some(glow) = self.glow() {
                pass.set_bind_group(2, &glow.bindings, &[]);
            }
            pass.set_pipeline(lit.hand);
            draw_dynamic(&mut pass, &self.hand);
            if let Some(glow) = lit.hand_glow {
                pass.set_pipeline(glow);
                draw_dynamic(&mut pass, &self.hand);
            }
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
        let owed = if let Some(pipeline) = terrain_pipeline {
            pipeline.encode(self, encoder, view);
            self.encode_prism_world_additions(pipeline, encoder, view);
            // A pack hand program drew the sorted part of the first-person
            // mesh into the G-buffers. Only the rest is drawn natively.
            match self
                .prism_hand_batches
                .as_ref()
                .filter(|_| pipeline.runs_hand_program())
            {
                Some(batches) => self.encode_prism_hand_remainder(encoder, view, &batches.native),
                None => self.encode_first_person_hand(
                    encoder,
                    view,
                    &self.bindings,
                    &self.depth_view,
                    &self.plain_pipelines(),
                ),
            }
            // No pack program covers these: Oxide's own, over the pack's
            // image and the hand, as in the native frame.
            self.encode_view_overlays(encoder, view, &self.bindings);
            None
        } else {
            self.encode_native_scene(encoder, view)
        };
        #[cfg(not(debug_assertions))]
        let owed = self.encode_native_scene(encoder, view);
        #[cfg(not(target_arch = "wasm32"))]
        let mods = self.mods_drawn();
        #[cfg(target_arch = "wasm32")]
        let mods = false;
        if self.hud.count > 0 || self.crosshair.count > 0 || mods || owed.is_some() {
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
            if let Some(halo) = owed {
                halo.compose(&mut pass);
            }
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

    /// The world, onto `view` or, where a halo is owed, aside for the HUD's pass to lay.
    fn encode_native_scene(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        view: &wgpu::TextureView,
    ) -> Owed<'_> {
        if let Some(scaled) = self.active_scaled_scene() {
            // The halo's last step brings the scene to the window's size as it is laid on it.
            #[cfg(not(target_arch = "wasm32"))]
            if self.glow().is_some_and(|glow| glow.halo().is_some()) {
                return self.encode_scene_owing(encoder, view, &scaled.depth);
            }
            self.encode_scene(encoder, &scaled.color, &self.bindings, &scaled.depth);
            scaled.upscale(encoder, view);
            return None;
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
        #[cfg_attr(target_arch = "wasm32", allow(unused_mut))]
        let mut owed = None;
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
            #[cfg(not(target_arch = "wasm32"))]
            {
                owed = self.encode_scene_owing(encoder, scene_view, &self.depth_view);
            }
            #[cfg(target_arch = "wasm32")]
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
        owed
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
