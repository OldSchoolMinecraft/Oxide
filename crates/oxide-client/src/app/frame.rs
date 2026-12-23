//! The frame: what `RedrawRequested` advances, builds for the renderer and draws.

use super::*;

impl App {
    /// One frame: advance what animates, hand the renderer this frame's geometry, and draw.
    pub(super) fn redraw(&mut self, event_loop: &ActiveEventLoop) {
        let now = Instant::now();
        let interval = now.duration_since(self.last_frame);
        let dt = interval.as_secs_f32();
        self.frame_meter.observe(f64::from(dt));
        self.last_frame = now;
        if self.zoom_held() {
            self.camera.advance_zoom(true);
            if self.gui.options.smooth_zoom {
                let motion = self.zoom_mouse.step(interval);
                self.look(motion.x, motion.y);
            }
        } else {
            self.reset_zoom();
        }
        self.advance_entities(now);
        self.update_local_player(now, dt);
        self.update_pet(now);
        self.update_emote(now, dt);
        let mut view = self.frame_view(now);
        self.mod_camera(&mut view, dt);
        self.update_surroundings(&view);
        self.build_entities(&view, now);
        self.update_signs_and_instruments(&view, dt);
        self.effects.advance(dt.min(0.1));
        self.build_particles(&view, dt);
        self.build_effects(&view, now);
        self.gui.minimap_access = self.multiplayer_minimap_access();
        self.mods_frame(&view, f64::from(dt));
        self.update_far_land(&view);
        self.build_ui(&view, now);
        // The textures of the emote models this frame's meshes drew for the first time.
        if let Some(renderer) = &mut self.renderer {
            for (layer, pixels) in emote::model::layers::take_uploads() {
                renderer.upload_player_texture(layer, &pixels);
            }
        }
        if let Some(renderer) = &mut self.renderer
            && let Err(error) = renderer
                .draw(&view, self.frame_log.is_some())
                .context("Rendering failed")
        {
            self.error = Some(error);
            event_loop.exit();
        }
        if let (Some(b), Some(r)) = (&mut self.benchmark, &self.renderer) {
            b.frame(interval.as_secs_f64(), &r.stats, self.update_cpu_ms);
        }
        if let Some(log) = &mut self.frame_log {
            let stats = self
                .renderer
                .as_ref()
                .map_or_else(Default::default, |r| r.stats);
            if let Err(error) = log.record(
                f64::from(dt) * 1000.,
                now.elapsed().as_secs_f64() * 1000.,
                self.update_cpu_ms,
                stats,
                view.position,
            ) {
                eprintln!("Frame logging stopped: {error}");
                self.frame_log = None;
            }
        }
    }

    /// Interpolates the tracked entities and passes on the splashes and death bursts they made.
    fn advance_entities(&mut self, now: Instant) {
        if let Some(s) = &mut self.remote {
            s.entities.advance(now, &s.terrain);
            s.advance_lightning(now, self.gui.options.difficulty);
            s.advance_sleep(now);
            for entry in std::mem::take(&mut s.entities.water_entries) {
                self.effects
                    .water_entry(entry, self.camera.precise_position());
                if self.gui.options.particles != 2 {
                    self.ambient.water_entry(entry, s.dimension);
                }
            }
            for burst in std::mem::take(&mut s.entities.death_bursts) {
                if self.gui.options.particles != 2 {
                    self.ambient.death_burst(burst, s.dimension);
                }
            }
        }
        if let Some(e) = &mut self.preview_entities
            && let Some(t) = &self.offline
        {
            e.advance(now, t);
            for entry in std::mem::take(&mut e.water_entries) {
                self.effects
                    .water_entry(entry, self.camera.precise_position());
                if self.gui.options.particles != 2 {
                    self.ambient.water_entry(entry, t.lighting.dimension);
                }
            }
            for burst in std::mem::take(&mut e.death_bursts) {
                if self.gui.options.particles != 2 {
                    self.ambient.death_burst(burst, t.lighting.dimension);
                }
            }
        }
    }

    /// The local player as others would see it, with the HUD's and the hand's state for this frame.
    fn update_local_player(&mut self, now: Instant, dt: f32) {
        self.local_entities.update_local_disguise(
            &self.options.username,
            self.camera.network_pose(),
            self.sneaking(),
            self.remote.as_ref().and_then(|s| s.own_disguise.as_ref()),
            now,
        );
        // The classic walk and the pet are this client's settings; a Hydra server tells the
        // other players of each, while this one holds the permission for it.
        let classic_walk = self.gui.options.classic_walk;
        self.local_entities.set_local_classic_walk(classic_walk);
        let pet_pose = self.pet.pose();
        if let Some(session) = &mut self.remote {
            let options = &self.gui.options;
            session.share_status(
                classic_walk,
                (options.pet, options.pet_kitten),
                &options.pet_name,
            );
            // And where the pet is, after which pet it is.
            session.share_pet(
                (options.pet, options.pet_kitten),
                pet_pose,
                self.player.feet,
                now,
            );
        }
        self.hud.on_fire = self
            .remote
            .as_ref()
            .is_some_and(|s| s.entities.own_flags & 1 != 0);
        if let Some(local) = self.local_entities.tracked.get_mut(&0) {
            let flags = local.metadata.entry(0).or_default();
            *flags = (*flags & !1) | u8::from(self.hud.on_fire);
        }
        if let Some(s) = &mut self.remote
            && let Err(error) = s.send_inventory_clicks()
        {
            eprintln!("Container click failed: {error:#}");
        }
        let inventory = self
            .remote
            .as_ref()
            .map_or(&self.offline_inventory, |s| &s.inventory);
        // RenderPlayer: with its hook out, the player holds a stick.
        let cast = self.remote.as_ref().is_some_and(|s| s.hook.is_some());
        self.hand.cast = cast;
        let using = self.remote.as_ref().and_then(|s| s.shown_item_use(now));
        self.hand.using = using;
        if let Some(local) = self.local_entities.tracked.get_mut(&0) {
            local.item_use = item_use::Held {
                using,
                upright_bow: self.remote.as_ref().is_some_and(|s| {
                    s.is_local() && s.rules().mechanics.bow == crate::rules::Bow::Charged
                }),
            };
        }
        self.local_entities
            .set_local_held(inventory.held().map(|s| {
                if cast && s.id == 346 {
                    crate::inventory::ItemStack {
                        id: 280,
                        count: 1,
                        damage: 0,
                        enchants: Default::default(),
                    }
                } else {
                    s
                }
            }));
        self.hud.sleeping = self.remote.as_ref().is_some_and(|s| s.sleeping.is_some());
        self.hud.sleep_timer = self.remote.as_ref().map_or(0, |s| s.sleep_timer);
        if let Some(local) = self.local_entities.tracked.get_mut(&0) {
            local.riding = self.remote.as_ref().and_then(|s| s.vehicle);
            local.sleeping = self.remote.as_ref().and_then(|s| s.sleeping);
        }
        let health = self.remote.as_ref().map_or(20, |s| s.health);
        if let Some(session) = &self.remote {
            self.local_entities
                .set_local_damage(&session.damage_feedback, now);
        }
        self.hud.advance(dt.min(0.1), health);
        self.hud.cursor = self.cursor;
        self.hud.third_person = self.viewed() != camera::Perspective::FirstPerson;
        // An emote whose body is seen in first person has the player's own arms in it.
        self.hud.hand_hidden = self
            .local_entities
            .tracked
            .get(&0)
            .and_then(|local| local.emote.as_ref())
            .is_some_and(|playing| playing.clip.first_person == emote::FirstPerson::Body);
        self.hud.fancy = self.gui.options.fancy;
        self.hud.flight_speed = (self.flight.active && self.gui.screen == gui::Screen::Game)
            .then_some(self.gui.options.flight_speed);
        // GuiIngame: the server's players while List Players is held; a world of one's own has
        // nobody else to list.
        let listing = self.gui.screen == gui::Screen::Game
            && self
                .keys
                .contains(&self.gui.options.bindings[settings::LIST_BINDING]);
        self.hud.player_list = None;
        if let Some(session) = self.remote.as_ref().filter(|s| listing && !s.is_local()) {
            session.want_heads();
            let list = session.player_list(&self.options.username);
            let heads = list
                .players
                .iter()
                .map(|player| self.appearances.look(&player.name).map(|look| look.layer))
                .collect();
            self.hud.player_list = Some(hud::TabList { list, heads });
        }
        self.hud.creative = self.remote.as_ref().is_some_and(|s| s.creative());
        self.hud.show_debug = self.show_performance;
        self.hud.debug.hide_watermark = !self.gui.options.debug_watermark;
        self.hud.debug.performance = self.gui.options.debug_performance;
        self.hud.debug.version = self
            .remote
            .as_ref()
            .map(|s| s.version())
            .unwrap_or_default();
        // As the map's slime chunks: a server's seed is its own to tell.
        self.hud.debug.seed = self
            .remote
            .as_ref()
            .filter(|s| s.is_local() || self.local_server.is_some())
            .and_then(|s| s.seed);
        if self.show_performance {
            let stats = self
                .renderer
                .as_ref()
                .map_or_else(Default::default, |r| r.stats);
            let chunks = self.remote.as_ref().map_or_else(
                || self.offline.as_ref().map_or(0, |t| t.chunks.len()),
                |s| s.terrain.chunks.len(),
            );
            self.hud.debug.update(
                dt,
                self.update_cpu_ms,
                &mut self.frame_meter,
                stats,
                self.camera.network_pose(),
                [self.ambient.count(), chunks],
                (self.gui.options.vsync, self.gui.options.frame_limit),
            );
        }
        self.hud.air = self.player.submerged.then_some(self.player.air);
        self.player.respiration =
            crate::enchanting::worn(&inventory.slots, crate::enchanting::RESPIRATION);
        // With an item in use the arm swings only at a block being broken.
        let on_block = matches!(self.target, Some(targeting::Target::Block(_)));
        let attacking = item_use::buttons(
            self.captured,
            self.attacking,
            false,
            using.is_some(),
            on_block,
        )
        .attack;
        self.hand.set_attack_input(attacking, self.target.is_none());
        self.hand.select_slot(inventory.selected);
        let repeated_swings = self.hand.advance(
            dt,
            self.camera.position,
            self.player.on_ground,
            inventory.held(),
        );
        self.local_entities
            .set_local_swing(self.hand.swing_progress());
        if let Some(session) = &self.remote {
            for _ in 0..repeated_swings {
                if let Err(error) = session.swing_arm() {
                    eprintln!("Arm animation packet failed: {error:#}");
                }
            }
        }
    }

    /// This frame's camera, after bobbing, damage tilt, the portal's warp and a sleeper's bed view.
    fn frame_view(&mut self, now: Instant) -> Camera {
        let health = self.remote.as_ref().map_or(20, |s| s.health);
        let terrain = self
            .remote
            .as_ref()
            .map(|s| &s.terrain)
            .or(self.offline.as_ref());
        self.camera.set_player_effects(&self.player, true);
        if !self.gui.options.view_bobbing || health <= 0 {
            self.camera.disable_bobbing();
        }
        self.camera
            .set_damage_feedback(self.remote.as_ref().map(|s| &s.damage_feedback), now);
        let portal = self
            .remote
            .as_ref()
            .and_then(|s| s.local_portal_time())
            .unwrap_or(self.player.portal_time);
        self.hud.portal = self.player.portal(portal);
        // EntityRenderer.setupCameraTransform and GuiIngame of Release 1.0: nausea turns the
        // view at 7 degrees a tick in place of a portal's 20, and shows no portal over it.
        let nausea = self.hud.effects.has(crate::gameplay::effects::Effect::Nausea);
        let pace = if nausea { 7. / 20. } else { 1. };
        self.camera
            .set_portal(self.hud.portal, self.hud.ticks() * pace);
        if nausea {
            self.hud.portal = 0.;
        }
        self.camera.set_eye_dip(self.player.eye_dip());
        if let Some(view) = self.emote_editor_camera() {
            return view;
        }
        if let Some((terrain, bed)) = terrain.zip(self.remote.as_ref().and_then(|s| s.sleeping)) {
            // EntityLiving.onLivingUpdate still moves a sleeper: laid 0.7375 up, the
            // 0.2 block box drops onto the bed's top, 0.5625, within three ticks.
            let mut view = self.camera.sleeping_view(terrain, bed);
            let drop = f64::from(15. / 16. - 0.2_f32 - 9. / 16.);
            view.set_position(view.precise_position() - glam::DVec3::Y * drop);
            view
        } else {
            self.emote_view(terrain)
        }
    }

    /// Skins, sky and weather, the view overlays and the first-person hand.
    fn update_surroundings(&mut self, view: &Camera) {
        let inventory = self
            .remote
            .as_ref()
            .map_or(&self.offline_inventory, |s| &s.inventory);
        let terrain = self
            .remote
            .as_ref()
            .map(|s| &s.terrain)
            .or(self.offline.as_ref());
        if let Some(renderer) = &mut self.renderer {
            // MobDisguise's other player, whose skin this player's own body is drawn in.
            let disguise = self.remote.as_ref().and_then(|s| match &s.own_disguise {
                Some(entities::Kind::Player(name)) => Some(name.as_str()),
                _ => None,
            });
            let listed = self
                .remote
                .as_ref()
                .map(|s| s.listed_heads(&self.options.username))
                .unwrap_or_default();
            self.appearances.sync(
                self.remote
                    .as_ref()
                    .map_or(&self.local_entities, |s| &s.entities),
                std::iter::once(self.options.username.as_str()).chain(disguise),
                listed.iter().map(String::as_str),
                renderer,
            );
            self.hud.look = self.appearances.look(&self.options.username);
            renderer.set_local_look(self.hud.look);
        }
        let viewed = self.viewed();
        // A mod's weather stands in for the game's rain and storm.
        let mod_weather = self.mod_weather_on();
        if let Some(renderer) = &mut self.renderer {
            if let Some(terrain) = terrain {
                renderer.set_storm(
                    self.remote
                        .as_ref()
                        .filter(|_| !mod_weather)
                        .map_or(0., |s| s.visual_thunder_strength()),
                    // Beta's sky colour uses the old Far through Tiny scale.
                    match self.gui.options.view_chunks() {
                        2 => 3,
                        4 => 2,
                        8 => 1,
                        _ => 0,
                    },
                );
                renderer.set_environment(
                    terrain,
                    self.remote
                        .as_ref()
                        .map_or(self.options.time, |s| s.visual_time()),
                    self.remote
                        .as_ref()
                        .filter(|_| !mod_weather)
                        .map_or(0., |s| s.visual_rain_strength()),
                    view.position,
                );
            }
            renderer.set_sight(crate::renderer::Sight::of(&self.hud.effects));
            renderer.set_hand_view(view.hand_view_effect());
            let pose = self.camera.network_pose();
            let overlays = terrain.map_or_else(Default::default, |terrain| {
                view_overlays::Overlays::sample(
                    terrain,
                    self.camera.precise_position(),
                    pose.yaw,
                    pose.pitch,
                )
            });
            self.hud.darkness = if terrain.is_some() {
                1. - overlays.brightness
            } else {
                0.
            };
            renderer.update_view_overlays(
                overlays,
                viewed == camera::Perspective::FirstPerson
                    && !self.hud.sleeping
                    && self.gui.shows_world(),
            );
            #[cfg(debug_assertions)]
            renderer.set_prism_hud_hidden(!self.hud_visible);
            renderer.update_hand(
                &self.hud,
                inventory,
                &self.hand,
                self.hud_visible
                    && self.gui.shows_world()
                    && !self.options.entity_preview
                    && !view.zoomed(),
            );
        }
    }

    /// Entity meshes with their lightning, nameplates and shadows.
    fn build_entities(&mut self, view: &Camera, now: Instant) {
        let inventory = self
            .remote
            .as_ref()
            .map_or(&self.offline_inventory, |s| &s.inventory);
        let terrain = self
            .remote
            .as_ref()
            .map(|s| &s.terrain)
            .or(self.offline.as_ref());
        let entities = self
            .remote
            .as_ref()
            .map(|session| &session.entities)
            .or(self.preview_entities.as_ref());
        if let Some(renderer) = &mut self.renderer {
            let origin = view.precise_position();
            let entity_started = Instant::now();
            let size = self.window_size;
            let (mut entities_mesh, visible_entities) = entities.map_or_else(
                || (Mesh::default(), 0),
                |entities| {
                    entity_mesh::build_visible_world(
                        entities,
                        now,
                        self.animation_start.elapsed().as_secs_f32(),
                        terrain,
                        view,
                        size,
                        self.gui.options.entity_distance_times(),
                        Some(&self.appearances),
                    )
                },
            );
            let mut lightning_mesh = Mesh::default();
            if let Some(session) = &self.remote {
                for strike in &session.lightning {
                    strike.append(&mut lightning_mesh, origin);
                }
            }
            // A powered creeper's glow shares the lightning's additive blend.
            lightning_mesh.append(entities_mesh.take_mode(45.));
            // So does the light a dying dragon gives off.
            lightning_mesh.append(entities_mesh.take_mode(43.));
            renderer.replace_lightning(&lightning_mesh);
            // RenderGlobal.renderEntities passes a sleeper's own body, but its 0.2 block
            // box lies under the bed camera's view, so the frustum check drops it.
            if self.hud.third_person && !self.hud.sleeping && !self.options.entity_preview {
                // The emote editor shows the player in full light, wherever it stands.
                let terrain = terrain.filter(|_| self.emote_editor.is_none());
                entities_mesh.append(entity_mesh::build_world_appearance(
                    &self.local_entities,
                    now,
                    self.animation_start.elapsed().as_secs_f32(),
                    terrain,
                    origin,
                    view.forward(),
                    Some(&self.appearances),
                ));
                entities_mesh.append(entity_mesh::local_armor(
                    &self.local_entities,
                    inventory,
                    now,
                    terrain,
                    origin,
                ));
            }
            // In first person, what the player sees of an emote that is one to see so: the
            // hand that holds the cigarette, and the cigarette.
            if !self.hud.third_person
                && !self.hud.sleeping
                && !self.options.entity_preview
                && let Some(local) = self.local_entities.tracked.get(&0)
            {
                entities_mesh.append(entity_mesh::first_person_emote(
                    local,
                    terrain,
                    now,
                    origin,
                    view.forward(),
                    self.appearances.look(&self.options.username),
                ));
            }
            // The pets, which the emote editor's view of the player leaves out: the player's
            // own and then the other players'. A mini player is drawn in its owner's skin, so
            // each is told whose that is before it is built.
            if self.emote_editor.is_none() {
                let own = self.appearances.look(&self.options.username);
                let others = self.other_pets.drawn().map(|pet| (pet.entities, pet.look));
                let pets = std::iter::once((&self.pet.entities, own)).chain(others);
                for (pet, look) in pets {
                    pet::upright::set_owner_look(look);
                    entities_mesh.append(entity_mesh::build_world_appearance(
                        pet,
                        now,
                        self.animation_start.elapsed().as_secs_f32(),
                        terrain,
                        origin,
                        view.forward(),
                        None,
                    ));
                }
                pet::upright::set_owner_look(own);
            }
            // A shader pack's shadow pass draws the player in first person too.
            #[cfg(debug_assertions)]
            {
                let own_shadow = if renderer.prism_needs_own_shadow(self.hud.third_person)
                    && !self.hud.sleeping
                    && !self.options.entity_preview
                {
                    let mut body = entity_mesh::build_world_appearance(
                        &self.local_entities,
                        now,
                        self.animation_start.elapsed().as_secs_f32(),
                        terrain,
                        origin,
                        view.forward(),
                        Some(&self.appearances),
                    );
                    body.append(entity_mesh::local_armor(
                        &self.local_entities,
                        inventory,
                        now,
                        terrain,
                        origin,
                    ));
                    body
                } else {
                    Mesh::default()
                };
                renderer.replace_prism_shadow_only(&own_shadow);
            }
            let (ghost, labels) = if self.hud_visible {
                entities.map_or_else(
                    || (Mesh::default(), Mesh::default()),
                    |entities| {
                        nameplates::build(
                            entities,
                            now,
                            origin,
                            view.forward(),
                            &self.atlas.ui.glyph_widths,
                            self.show_performance,
                        )
                    },
                )
            } else {
                (Mesh::default(), Mesh::default())
            };
            let (mut ghost, mut labels) = (ghost, labels);
            if self.hud_visible && self.emote_editor.is_none() {
                let options = &self.gui.options;
                let (faint, plain) = nameplates::pet(
                    &self.pet.entities,
                    &pet::name_text(&options.pet_name),
                    options.pet.name_height(options.pet_kitten),
                    now,
                    origin,
                    view.forward(),
                    &self.atlas.ui.glyph_widths,
                );
                ghost.append(faint);
                labels.append(plain);
                // The other players' pets' names, as their owners have them.
                for pet in self.other_pets.drawn() {
                    let (faint, plain) = nameplates::pet(
                        pet.entities,
                        pet.name,
                        pet.lift,
                        now,
                        origin,
                        view.forward(),
                        &self.atlas.ui.glyph_widths,
                    );
                    ghost.append(faint);
                    labels.append(plain);
                }
            }
            renderer.replace_labels(&ghost, &labels);
            renderer.replace_relative_entities(&entities_mesh, origin);
            let mut shadows = match (self.gui.options.entity_shadows, entities, terrain) {
                (true, Some(entities), Some(terrain)) => entity_shadows::build(
                    entities,
                    terrain,
                    now,
                    origin,
                    self.camera.precise_position(),
                ),
                _ => Mesh::default(),
            };
            if self.gui.options.entity_shadows
                && self.hud.third_person
                && !self.options.entity_preview
                && let Some(terrain) = terrain
            {
                shadows.append(entity_shadows::build(
                    &self.local_entities,
                    terrain,
                    now,
                    origin,
                    self.camera.precise_position(),
                ));
            }
            if self.gui.options.entity_shadows
                && self.emote_editor.is_none()
                && let Some(terrain) = terrain
            {
                let pets = std::iter::once(&self.pet.entities)
                    .chain(self.other_pets.drawn().map(|pet| pet.entities));
                for pet in pets {
                    shadows.append(entity_shadows::build(
                        pet,
                        terrain,
                        now,
                        origin,
                        self.camera.precise_position(),
                    ));
                }
            }
            renderer.replace_shadows(&shadows);
            renderer.stats.entities = entities.map_or(0, |e| e.tracked.len());
            renderer.stats.visible_entities = visible_entities;
            renderer.stats.entity_mesh_bytes = entities_mesh.vertices.len()
                * std::mem::size_of::<mesh::Vertex>()
                + entities_mesh.indices.len() * std::mem::size_of::<u32>();
            renderer.stats.entity_mesh_ms = entity_started.elapsed().as_secs_f64() * 1000.;
            // The next frame's entities are built in this one's buffers.
            entity_mesh::recycle(entities_mesh);
        }
    }

    fn update_signs_and_instruments(&mut self, view: &Camera, dt: f32) {
        let terrain = self
            .remote
            .as_ref()
            .map(|s| &s.terrain)
            .or(self.offline.as_ref());
        if let (Some(terrain), Some(renderer)) = (terrain, &mut self.renderer) {
            renderer.update_sign_text(terrain, view, &self.atlas.ui.glyph_widths);
            if let Some(session) = &self.remote {
                renderer.update_instruments(
                    f64::from(dt),
                    self.player.feet,
                    self.camera.network_pose().yaw,
                    session.spawn_point,
                    session.visual_time(),
                    session.dimension,
                );
            }
        }
    }

    /// Ambient particles and rain, at the rate the particles option allows.
    fn build_particles(&mut self, view: &Camera, dt: f32) {
        let terrain = self
            .remote
            .as_ref()
            .map(|s| &s.terrain)
            .or(self.offline.as_ref());
        let particles_started = Instant::now();
        // Under a mod's weather rain splashes only where that weather has it fall, which is
        // not everywhere at once: under some clouds and not others.
        let mod_rain = self.mod_rain();
        if let (Some(terrain), Some(renderer)) = (terrain, &mut self.renderer) {
            let origin = view.precise_position();
            // Reduced spawns half as many particles and ticks them at full speed.
            self.ambient.reduced = self.gui.options.particles == 1;
            if self.gui.options.particles != 2 {
                self.ambient.advance(f64::from(dt), terrain, origin);
                if let Some(session) = &self.remote {
                    self.ambient.tnt_smoke(f64::from(dt), &session.entities);
                }
                match &mod_rain {
                    Some(wet) => self.ambient.advance_rain_where(
                        f64::from(dt),
                        terrain,
                        origin,
                        1.,
                        self.gui.options.fancy,
                        wet,
                    ),
                    None => self.ambient.advance_rain(
                        f64::from(dt),
                        terrain,
                        origin,
                        self.remote
                            .as_ref()
                            .map_or(0., |s| s.visual_rain_strength()),
                        self.gui.options.fancy,
                    ),
                }
            } else {
                self.ambient.clear();
            }
            renderer.replace_relative_particles(
                &self.ambient.build(terrain, origin, view.forward()),
                origin,
            );
        }
        if let Some(renderer) = &mut self.renderer {
            renderer.stats.particles_ms = particles_started.elapsed().as_secs_f64() * 1000.;
        }
    }

    /// The block outline, cracks and debris, and the fishing line.
    fn build_effects(&mut self, view: &Camera, now: Instant) {
        let terrain = self
            .remote
            .as_ref()
            .map(|s| &s.terrain)
            .or(self.offline.as_ref());
        if let Some(renderer) = &mut self.renderer {
            // The emote editor's view is of the player, not of what the player looks at.
            let target = if self.hud_visible && !view.zoomed() && self.emote_editor.is_none() {
                self.target.and_then(|t| {
                    if let targeting::Target::Block(h) = t {
                        Some(h)
                    } else {
                        None
                    }
                })
            } else {
                None
            };
            let mut effects = terrain.map_or_else(Mesh::default, |terrain| {
                self.effects.build(
                    terrain,
                    target,
                    if view.zoomed() {
                        None
                    } else {
                        self.interaction.cracks()
                    },
                    view.forward(),
                )
            });
            let hook = self.remote.as_ref().and_then(|s| {
                s.hook
                    .and_then(|h| s.entities.tracked.get(&h))
                    .map(|e| e.transform(now).0)
            });
            if let Some(hook) = hook {
                let pose = self.camera.network_pose();
                let body_yaw = self
                    .local_entities
                    .tracked
                    .get(&0)
                    .map_or(0., |e| e.model_angles(now).body_yaw);
                effects::fishing_line(
                    &mut effects,
                    self.camera.precise_position(),
                    pose.yaw,
                    pose.pitch,
                    body_yaw,
                    self.hand.swing_progress(),
                    self.hud.third_person,
                    hook,
                );
            }
            renderer.replace_effects(&effects);
        }
    }

    /// The menu or HUD, the minimap, chat and the container cursor.
    fn build_ui(&mut self, view: &Camera, now: Instant) {
        #[cfg(target_arch = "wasm32")]
        let touch_ui = self
            .window
            .is_some()
            .then(|| self.touch_mesh(self.window_size()));
        let wheel_ui = self
            .window
            .is_some()
            .then(|| self.emote_wheel_mesh(self.window_size()))
            .flatten();
        let editor_ui = self
            .window
            .is_some()
            .then(|| self.emote_editor_mesh(view, self.window_size()))
            .flatten();
        let inventory = self
            .remote
            .as_ref()
            .map_or(&self.offline_inventory, |s| &s.inventory);
        let terrain = self
            .remote
            .as_ref()
            .map(|s| &s.terrain)
            .or(self.offline.as_ref());
        let mods_minimap = !self.native_minimap();
        let mut mods_split = u32::MAX;
        let shift = self.shift_held();
        if let Some(renderer) = &mut self.renderer {
            let ui_started = Instant::now();
            let size = self.window_size;
            self.gui.sample_sensitivity_drag(self.cursor, size);
            if self.gui.screen == gui::Screen::Multiplayer {
                self.gui.clamp_server_scroll(size);
                renderer.sync_server_icons(
                    &self.gui.servers,
                    self.gui.server_scroll,
                    self.gui.server_visible_rows(size),
                );
            }
            let chat = self.remote.as_ref().map(|s| &s.chat);
            let (chat_ui, extra) = self.gui.build_layers(
                size,
                self.cursor,
                &self.atlas.ui.glyph_widths,
                chat,
                self.hud.look,
            );
            let world_ui = self.gui.shows_world();
            // The emote editor has the screen to itself: no hotbar or chat under its panels.
            let editing = self.emote_editor.is_some();
            let (mut ui, crosshair, window_ui) = if world_ui
                && (self.hud_visible || inventory.window.is_some())
                && !self.options.entity_preview
                && !editing
            {
                self.hud.build_layers(
                    inventory,
                    size,
                    &self.atlas.ui.glyph_widths,
                    self.local_entities.tracked.get(&0),
                )
            } else {
                (Mesh::default(), Mesh::default(), Mesh::default())
            };
            let minimap_started = Instant::now();
            let native_minimap = !mods_minimap;
            if self.gui.options.minimap
                && native_minimap
                && self.hud_visible
                && !self.show_performance
                && self.gui.screen == gui::Screen::Game
                && inventory.window.is_none()
                && self.items.viewer.is_none()
                && !self.options.entity_preview
                && let Some(terrain) = terrain
                && !terrain.chunks.is_empty()
            {
                self.minimap.configure(&self.gui.options);
                let world =
                    self.remote
                        .as_ref()
                        .map_or_else(minimap::WorldOverlay::default, |session| {
                            let local = session.is_local() || self.local_server.is_some();
                            minimap::WorldOverlay {
                                access: if local {
                                    minimap::Access::LOCAL
                                } else {
                                    session.effective_minimap_access(
                                        self.gui.options.map_radar_unannounced,
                                        now,
                                    )
                                },
                                entities: Some(&session.entities),
                                appearances: Some(&self.appearances),
                                seed: session.seed.filter(|_| local),
                            }
                        });
                self.minimap.append_world_markers(
                    &mut ui,
                    view,
                    terrain.lighting.dimension,
                    size,
                    &self.atlas.ui.glyph_widths,
                );
                let frame = minimap::Frame {
                    size,
                    glyphs: &self.atlas.ui.glyph_widths,
                    now,
                    world,
                    palette: Some(&self.minimap_palette),
                    local_look: self.hud.look,
                };
                self.minimap
                    .append_world(&mut ui, terrain, self.camera.network_pose(), frame);
                if let Some(upload) = self.minimap.take_upload() {
                    renderer.upload_minimap(&upload);
                }
            } else {
                self.minimap.invalidate();
            }
            let minimap_ms = minimap_started.elapsed().as_secs_f64() * 1000.;
            if world_ui
                && !editing
                && (self.hud_visible
                    || self.gui.screen != gui::Screen::Game
                    || inventory.window.is_some())
            {
                ui.append(chat_ui);
            }
            // The mods' HUD layers are drawn over the game's HUD and chat and under its menus.
            mods_split = ui.indices.len() as u32;
            ui.append(extra);
            // HowManyItems' screens and its recipe viewer stand in for the container.
            let items_screen = matches!(
                self.gui.screen,
                gui::Screen::ItemsOptions | gui::Screen::ItemsControls | gui::Screen::ItemsTabs
            );
            // The Creative inventory stands in for the player's own, and for HowManyItems
            // beside it.
            let creative = self.creative.open
                && self.gui.screen == gui::Screen::Game
                && inventory.window.is_some();
            if !items_screen && self.items.viewer.is_none() && !creative {
                ui.append(window_ui);
            }
            let browser = self.gui.screen == gui::Screen::Game
                && !creative
                && (inventory.window.is_some() || self.items.viewer.is_some());
            let glyph_widths = &self.atlas.ui.glyph_widths;
            let mut tooltip = None;
            let mut creative_tooltip = None;
            if creative
                && let Some((mesh, named)) = super::creative::build_screen(
                    &self.creative,
                    self.remote.as_ref(),
                    shift,
                    self.cursor,
                    size,
                    glyph_widths,
                )
            {
                ui.append(mesh);
                creative_tooltip = named;
                // Its inventory tab stands the player beside the armour.
                let (scale, (w, h)) = hud::gui_size(size);
                if let Some((feet, eyes, doll)) = self.creative.doll([w as i32, h as i32]) {
                    ui.append(self.hud.doll(
                        inventory,
                        self.local_entities.tracked.get(&0),
                        feet,
                        eyes,
                        doll,
                        scale,
                    ));
                }
            }
            if browser
                && let Some(ctx) = super::items::context(
                    self.remote.as_ref(),
                    &self.options.username,
                    shift,
                    self.cursor,
                    size,
                )
            {
                let mut b = hud::Builder {
                    mesh: Mesh::default(),
                    scale: hud::gui_size(size).0,
                    glyph_widths,
                };
                tooltip = self.items.build(&mut self.gui.items, &ctx, &mut b);
                ui.append(b.mesh);
            }
            if inventory.window.is_some() && !items_screen || browser {
                ui.append(hud::cursor_mesh(inventory, self.cursor, size, glyph_widths));
            }
            // Utils.drawStoredToolTip: over the held item.
            if let Some((text, at)) = tooltip {
                let (scale, (w, h)) = hud::gui_size(size);
                let mut b = hud::Builder {
                    mesh: Mesh::default(),
                    scale,
                    glyph_widths,
                };
                item_browser::draw_tooltip(&mut b, &text, at, [w as i32, h as i32]);
                ui.append(b.mesh);
            }
            // The Creative inventory's, in the style every tooltip is drawn in.
            if let Some(tooltip) = creative_tooltip {
                let (scale, (w, h)) = hud::gui_size(size);
                let mut b = hud::Builder {
                    mesh: Mesh::default(),
                    scale,
                    glyph_widths,
                };
                crate::tooltip::draw(&mut b, &tooltip.lines, tooltip.mouse, [w as i32, h as i32]);
                ui.append(b.mesh);
            }
            if let Some(wheel) = wheel_ui {
                ui.append(wheel);
            }
            if let Some(editor) = editor_ui {
                ui.append(editor);
            }
            // The end of the game has the screen to itself.
            if let Some(win) = &self.win {
                ui = win.build(size, glyph_widths);
                mods_split = u32::MAX;
            }
            let show_crosshair = self.hud_visible
                && self.win.is_none()
                && self.gui.screen == gui::Screen::Game
                && inventory.window.is_none()
                && self.items.viewer.is_none()
                && !self.emote_wheel.open;
            #[cfg(target_arch = "wasm32")]
            ui.append(touch_ui.unwrap_or_default());
            renderer.replace_ui(&ui, !show_crosshair);
            let mut ui_bytes = ui.upload_bytes();
            if show_crosshair {
                renderer.replace_crosshair(&crosshair);
                ui_bytes += crosshair.upload_bytes();
            }
            renderer.stats.ui_ms = ui_started.elapsed().as_secs_f64() * 1000. - minimap_ms;
            renderer.stats.ui_upload_bytes = ui_bytes;
            renderer.stats.minimap_ms = minimap_ms;
        }
        self.draw_mods(mods_split);
    }
}
