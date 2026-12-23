//! In a world: applying what the session received, moving the player, and mining, placing and
//! clicking.

use super::*;

impl App {
    pub(super) fn poll_remote(&mut self) -> Result<()> {
        let native_minimap = self.native_minimap();
        let mod_sky_darkness = self.mod_sky_darkness();
        let Some(session) = &mut self.remote else {
            return Ok(());
        };
        let was_disconnected = session.disconnected.is_some();
        let old_health = session.health;
        session.poll()?;
        if old_health > 0
            && session.health <= 0
            && self.gui.options.map_death_point
            && native_minimap
        {
            let position = self.player.feet.floor().as_ivec3().to_array();
            let dimension = session.dimension;
            if !self.minimap.waypoints.iter().any(|point| {
                point.name == "Death Point"
                    && point.position == position
                    && point.dimension == dimension
            }) && let Err(error) = self.minimap.add_waypoint(
                minimap::Waypoint {
                    name: "Death Point".into(),
                    position,
                    dimension,
                },
                &waypoint_path(),
            ) {
                eprintln!("Saving death waypoint: {error:#}");
            }
        }
        if session.disconnected.is_some() {
            self.auto_login.disconnect();
        }
        // A saved login must not wait for movement-triggered server prompts.
        // Remote sessions are handed to the app only after join/terrain readiness.
        if !session.is_local() && session.disconnected.is_none() {
            match self.auto_login.on_join() {
                Ok(Some(command)) => session.say(&command)?,
                Ok(None) => {}
                Err(_) => session.chat.push_back((
                    "Auto login unavailable; please log in manually.".into(),
                    Instant::now(),
                )),
            }
        }
        for (id, n) in std::mem::take(&mut session.statistics) {
            self.statistics.add(id, n);
        }
        for (item, furnace) in std::mem::take(&mut session.inventory.confirmed_crafts) {
            self.statistics.crafted(item.id, item.count, furnace);
        }
        if std::mem::take(&mut session.collected_leather) {
            self.statistics.unlock(14);
        }
        if std::mem::take(&mut session.flew_pig) {
            self.statistics.unlock(15);
        }
        if session.health < old_health {
            self.statistics
                .add(2021, (old_health - session.health).max(0) as u64);
            if old_health > 0 && session.health <= 0 {
                self.statistics.add(2022, 1);
            }
        }
        for (id, kind) in std::mem::take(&mut session.killed) {
            if self
                .last_entity_attack
                .is_some_and(|(hit, time)| hit == id && time.elapsed() < Duration::from_secs(10))
            {
                self.statistics.add(
                    if matches!(kind, entities::Kind::Player(_)) {
                        2024
                    } else {
                        2023
                    },
                    1,
                );
                if matches!(kind, entities::Kind::Mob(50..=62)) {
                    self.statistics.unlock(13);
                }
            }
        }
        if std::mem::take(&mut session.respawned) {
            self.local_entities = entities::Entities::default();
            // The pet stays in the world left behind; another appears beside the player.
            self.pet.clear();
            self.other_pets.clear();
            self.ambient.clear();
            self.player = player::Player::new(self.player.feet);
            self.flight.active = false;
            self.interaction.reset();
            self.feedback.clear();
            self.target = None;
        }
        if let Some(feet) = session.dismount_position.take() {
            self.player.teleport(feet);
            self.camera.set_position(self.player.eye());
        }
        if let Some(pose) = session.correction.take() {
            self.interaction.reset();
            self.feedback.clear();
            self.camera.set_remote(pose);
            self.player.teleport(pose.feet);
        }
        if let Some(velocity) = session.velocity.take() {
            self.player.velocity = velocity;
        }
        if std::mem::take(&mut session.fall_forgotten) {
            self.player.fall_distance = 0.;
        }
        self.player.velocity += std::mem::take(&mut session.push);
        self.player.shove(std::mem::take(&mut session.shove));
        let listener = self.camera.precise_position();
        for (position, strength, blocks) in std::mem::take(&mut session.explosions) {
            if self.gui.options.particles != 2 {
                self.ambient
                    .explosion(position, strength, &blocks, session.dimension);
            }
        }
        for (kind, position, velocity) in std::mem::take(&mut session.particles) {
            if self.gui.options.particles != 2 {
                self.ambient
                    .spawned(kind, position, velocity, session.dimension);
            }
        }
        for sound in std::mem::take(&mut session.sounds) {
            self.effects.event(sound, listener);
        }
        for (feet, hearts) in std::mem::take(&mut session.tames) {
            if self.gui.options.particles != 2 {
                self.ambient.tame(feet, hearts);
            }
        }
        for (pos, before, after) in std::mem::take(&mut session.changes) {
            if let Some(index) = self
                .feedback
                .iter()
                .position(|(h, id, _)| h.pos == pos && (*id == after.0 || before == after))
            {
                let (h, id, _) = self.feedback.swap_remove(index);
                if before != after && id == 0 {
                    self.statistics.mined(h.state.0);
                }
            }
        }
        for (id, pos, data) in std::mem::take(&mut session.effects) {
            if id == 1005 {
                self.effects.record(data, pos.as_dvec3(), listener);
                // RenderGlobal.playRecord names what it starts.
                if let Some(name) = crate::audio_assets::record_name(data) {
                    self.hud.now_playing(name);
                }
            }
            if id == 2002 && crate::late::known() && self.gui.options.particles != 2 {
                self.ambient
                    .potion_broken(pos, data as u16, session.dimension);
            }
            if id == 2001 {
                let block = (data & 255) as u8;
                let metadata = ((data >> 8) & 15) as u8;
                if let Some(bounds) = shapes::selection(pos, block, metadata) {
                    let h = targeting::BlockHit {
                        pos,
                        face: 1,
                        state: (block, metadata),
                        bounds,
                        distance: 0.,
                    };
                    if self.gui.options.particles != 2 {
                        self.ambient.block_debris(h, true, &session.terrain);
                    }
                }
            }
        }
        self.feedback
            .retain(|(_, _, time)| time.elapsed() < Duration::from_secs(3));
        let opened = session.inventory.window.is_some();
        let darkness = lighting::sky_subtracted(
            session.visual_time(),
            session.dimension,
            session.visual_rain_strength(),
            session.visual_thunder_strength(),
        );
        // A mod's sky may darken the land as night does: an eclipse.
        let darkness = if session.dimension == -1 {
            darkness
        } else {
            darkness.max(mod_sky_darkness)
        };
        if darkness != session.terrain.lighting.sky_subtracted {
            session.terrain.lighting.sky_subtracted = darkness;
            // The terrain shader applies darkening. Only meshes with CPU-baked
            // sign light, and jobs already meshing the old value, are rebuilt.
            if let Some(renderer) = &self.renderer {
                session.dirty.extend(renderer.sky_baked_chunks());
            }
            if let Some(stream) = &self.chunk_stream {
                session.dirty.extend(stream.running());
            }
        }
        let closed = std::mem::take(&mut session.closed_window);
        self.minimap.note_changed(&session.dirty);
        #[cfg(not(target_arch = "wasm32"))]
        self.far_land.note_changed(&session.dirty);
        let changed = !session.dirty.is_empty();
        if let Some(renderer) = &mut self.renderer {
            renderer.stats.local = session.local_timing;
        }
        if let (Some(stream), Some(renderer)) = (&mut self.chunk_stream, &mut self.renderer) {
            let chunk_started = Instant::now();
            for (key, sections) in std::mem::take(&mut session.dirty) {
                stream.invalidate_sections(&session.terrain, key, sections);
                #[cfg(not(target_arch = "wasm32"))]
                self.mod_draw.glow_chunk(&session.terrain, key);
                if !session.terrain.chunks.contains_key(&key) {
                    renderer.remove_chunk(key);
                }
            }
            // Budgets are soft: an individual chunk upload is atomic. Never
            // wait for meshing, and leave excess completed jobs for next frame.
            renderer.stats.chunk_uploads = stream.upload_ready_with_budget(
                usize::from(self.gui.options.chunk_uploads),
                |key, sections| renderer.replace_sections(key, sections),
            )?;
            let position = self.camera.position.floor().as_ivec3();
            stream.dispatch(
                &session.terrain,
                (position.x.div_euclid(16), position.z.div_euclid(16)),
            )?;
            renderer.stats.stream = stream.stats();
            renderer.stats.chunk_payload_bytes = session.terrain.chunks.len() * (32768 + 3 * 16384);
            renderer.stats.chunk_ms = chunk_started.elapsed().as_secs_f64() * 1000.;
        }
        if changed {
            self.title = format!(
                "Oxide | Beta server {} | {} chunks",
                self.options.server.as_deref().unwrap_or_default(),
                session.terrain.chunks.len()
            );
        }
        let update_title = changed || was_disconnected != session.disconnected.is_some();
        // Minecraft.runTick shows GuiGameOver only once no screen is open; in singleplayer an
        // open container stays usable after death until it's closed.
        let dead =
            session.health <= 0 && !(session.is_local() && session.inventory.window.is_some());
        let sleeping = session.sleeping.is_some() && !session.is_local();
        let spawned = session.spawn.is_some();
        let travelling = session.travelling();
        let edit_sign = session.pending_sign.and_then(|(pos, time)| {
            if time.elapsed() > Duration::from_secs(3) {
                None
            } else if matches!(session.terrain.block(pos), block::SIGN | block::WALL_SIGN) {
                Some(pos)
            } else {
                None
            }
        });
        if session
            .pending_sign
            .is_some_and(|(_, time)| time.elapsed() > Duration::from_secs(3))
        {
            session.pending_sign = None;
        }
        if let Some(pos) = edit_sign {
            session.pending_sign = None;
            self.gui.sign = Some(gui::SignEdit {
                pos,
                lines: std::array::from_fn(|_| String::new()),
                line: 0,
            });
            self.gui.screen = gui::Screen::Sign;
            self.gui.reset_sign_blink();
            self.capture(false);
        }
        if update_title {
            self.update_title();
        }
        if let Some(travel) = travelling {
            self.gui.travel = travel;
            if self.gui.screen != gui::Screen::Travelling {
                self.gui.screen = gui::Screen::Travelling;
                self.capture(false);
            }
        } else if self.gui.screen == gui::Screen::Travelling {
            self.gui.screen = gui::Screen::Game;
            self.capture(true);
        } else if dead {
            if !matches!(
                self.gui.screen,
                gui::Screen::Death | gui::Screen::Respawning
            ) {
                self.gui.screen = gui::Screen::Death;
                self.capture(false);
            }
        } else if sleeping {
            // GuiSleepMP: singleplayer shows no screen in bed.
            if self.gui.screen != gui::Screen::Sleep {
                self.gui.open_sleep_chat();
                self.capture(false);
            }
        } else if self.gui.screen == gui::Screen::Sleep
            || matches!(
                self.gui.screen,
                gui::Screen::Death | gui::Screen::Respawning
            ) && spawned
        {
            self.gui.screen = gui::Screen::Game;
            self.capture(true);
        } else if opened && self.captured {
            self.capture(false);
        } else if closed && self.gui.screen == gui::Screen::Game {
            self.capture(true);
        }
        Ok(())
    }

    pub(super) fn update_player(&mut self) {
        let now = Instant::now();
        let dt = now.duration_since(self.last_physics).as_secs_f64();
        self.last_physics = now;
        // The server decides who may fly, and can take it back while the player is in the air.
        self.flight.permit(
            self.remote
                .as_ref()
                .is_some_and(|s| s.permitted(flight::PERMISSION)),
        );
        if self.remote.is_none()
            || self
                .remote
                .as_ref()
                .is_some_and(|s| s.health <= 0 || s.sleeping.is_some() || s.vehicle.is_some())
        {
            self.flight.active = false;
        }
        self.player.flight_speed = self.flight.active.then_some(self.gui.options.flight_speed);
        // Creative mode lets the player fly, off a mount.
        // A mod may let them fly in any mode, or not at all.
        self.player.movement = self.mod_movement();
        self.player.sprint = self.mod_sprint();
        // The world's rules: Beta 1.8's sprinting, which needs food where there is hunger and
        // stops while an item is in use. A server's world has none of it.
        let mechanics = self.remote.as_ref().map(|s| &s.rules().mechanics);
        self.player.sprint_rule = mechanics.is_some_and(|m| m.sprinting);
        // Left Ctrl held runs too, while no control is bound to it: it is Zoom's key until
        // Zoom is given another.
        let bound = (self.gui.options.bindings).contains(&KeyCode::ControlLeft);
        self.player.sprint_key =
            self.captured && !bound && self.keys.contains(&KeyCode::ControlLeft);
        self.player.can_sprint = self
            .remote
            .as_ref()
            .is_none_or(|s| s.creative() || s.food().is_none_or(|(level, _)| level > 6));
        self.player.using_item = (self.remote.as_ref()).is_some_and(|s| s.using_item().is_some());
        let effects = self.remote.as_ref().and_then(|s| s.effects());
        self.player.status = effects.map_or_else(Default::default, player::Status::of);
        self.hand.set_drag(effects.map_or(0, |own| own.swing()));
        // Beta 1.7.3's view never widens: only a sprint and a bow of the world's rules do it.
        let drawn = (self.remote.as_ref())
            .and_then(|s| s.using_item())
            .filter(|using| using.action == world_save::UseAction::Bow)
            .map(|using| using.ticks);
        let sprinting = self.player.sprint_rule
            && self.player.sprinting
            && self.remote.as_ref().is_some_and(|s| s.vehicle.is_none());
        let width = item_use::view_width(sprinting, drawn);
        self.player.view_width.advance(dt, width);
        // EntityPlayer.attackTargetEntityWithCurrentItem of Beta 1.8, after a sprinter's hit:
        // motionX and motionZ times 0.6, and setSprinting(false).
        if self.remote.as_mut().is_some_and(|s| s.take_sprint_ended()) {
            self.player.velocity.x *= 0.6;
            self.player.velocity.z *= 0.6;
            self.player.stop_sprinting();
        }
        self.player.can_fly = self.remote.as_ref().is_some_and(|s| {
            s.vehicle.is_none() && self.player.movement.fly.unwrap_or_else(|| s.creative())
        });
        if let Some(flying) = self.take_mod_flight()
            && self.player.can_fly
            && self.player.flying != flying
        {
            self.player.flying = flying;
            // At rest, so that flight started on the ground is not over at once.
            self.player.velocity.y = 0.;
        }
        // `Rules::for_server` keeps a server's movement by its version.
        self.player.alpha = self
            .remote
            .as_ref()
            .is_some_and(|s| s.rules().mechanics.movement == crate::rules::Style::Alpha);
        if self.options.entity_preview || self.win.is_some() {
            return;
        }
        if self.remote.as_ref().is_some_and(|s| {
            s.sleeping.is_some()
                || s.health <= 0 && !s.is_local()
                || s.spawn.is_none()
                || s.travelling().is_some()
        }) {
            return;
        }
        let movement_keys = self.gui.options.movement_keys(&self.keys);
        let axis = |positive, negative| {
            f32::from(movement_keys.contains(&positive) as u8)
                - f32::from(movement_keys.contains(&negative) as u8)
        };
        let input = if self.captured {
            player::Input {
                forward: (axis(KeyCode::KeyW, KeyCode::KeyS) + self.pad.forward).clamp(-1., 1.),
                strafe: (axis(KeyCode::KeyA, KeyCode::KeyD) + self.pad.strafe).clamp(-1., 1.),
                jump: self.pad.jump || movement_keys.contains(&KeyCode::Space),
                sneak: self.sneaking(),
            }
        } else {
            player::Input::default()
        };
        // EntityLiving.isMovementBlocked: a dead singleplayer body takes no input, but still
        // falls and slides.
        self.player.dead = self.remote.as_ref().is_some_and(|s| s.health <= 0);
        let input = if self.player.dead {
            player::Input::default()
        } else {
            input
        };
        if let Some(session) = &mut self.remote
            && let Some(entity) = session
                .vehicle
                .and_then(|id| session.entities.tracked.get(&id))
        {
            let feet = entity_pose::rider_feet(entity, now);
            let (yaw, pitch) = (
                entity.transform(now).1.to_degrees(),
                entity.pitch.to_degrees(),
            );
            let id = session.vehicle.expect("riding");
            let (turn, tilt) = self.rider_turn.advance(id, yaw, pitch, dt);
            self.camera.turn(turn, tilt);
            // Mounted players send horizontal motion through protocol 14's
            // -999 sentinel; ordinary position packets pin the server vehicle.
            let yaw = self.camera.network_pose().yaw.to_radians();
            let forward = input.forward * 0.98;
            let strafe = input.strafe * 0.98;
            let norm = (forward * forward + strafe * strafe).sqrt().max(1.);
            session.riding_motion = glam::DVec3::new(
                f64::from(strafe * yaw.cos() - forward * yaw.sin()),
                0.,
                f64::from(forward * yaw.cos() + strafe * yaw.sin()),
            ) * (0.02 / f64::from(norm));
            self.player.teleport(feet);
            self.player.on_ground = false;
            self.camera.set_position(self.player.eye());
            return;
        }
        self.rider_turn.clear();
        let Some(terrain) = self
            .remote
            .as_ref()
            .map(|session| &session.terrain)
            .or(self.offline.as_ref())
        else {
            return;
        };
        if let Some(session) = &self.remote {
            self.player.vehicles = session.entities.vehicle_boxes();
        }
        let waiting = self.player.waiting_for_chunks;
        let previous = self.player.feet;
        let grounded = self.player.on_ground;
        self.player
            .advance(dt, terrain, input, self.camera.network_pose().yaw);
        for sound in std::mem::take(&mut self.player.sounds) {
            self.effects.event(
                sound,
                self.player.feet + glam::DVec3::Y * player::EYE_HEIGHT,
            );
        }
        // The singleplayer world sounds its own portal.
        if let Some(sound) = self.player.portal_trigger.take()
            && self.remote.as_ref().is_some_and(|s| !s.is_local())
        {
            self.effects.event(
                sound,
                self.player.feet + glam::DVec3::Y * player::EYE_HEIGHT,
            );
        }
        for entry in std::mem::take(&mut self.player.water_entries) {
            if self.gui.options.particles != 2 {
                self.ambient.water_entry(entry, terrain.lighting.dimension);
            }
        }
        // EntityPlayerSP.onLivingUpdate: a portal closes the open container in multiplayer
        // too (the singleplayer world closes its own).
        if std::mem::take(&mut self.player.portal_closes)
            && let Some(s) = self.remote.as_mut().filter(|s| !s.is_local())
            && s.inventory.window.is_some()
        {
            let _ = s.close_window();
        }
        if self.remote.is_some() && self.captured {
            self.statistics.travel(
                previous,
                self.player.feet,
                if self.player.submerged { 2005 } else { 2000 },
            );
            if grounded && !self.player.on_ground && self.player.velocity.y > 0. && input.jump {
                self.statistics.add(2010, 1);
            }
        }
        self.camera.set_position(self.player.eye());
        if waiting != self.player.waiting_for_chunks {
            self.update_title();
        }
        let harm = std::mem::take(&mut self.player.harm);
        if !harm.is_empty()
            && let Some(s) = &mut self.remote
        {
            s.hurt_local(&harm);
        }
        let exertion = std::mem::take(&mut self.player.exertion);
        if let Some(s) = &mut self.remote {
            s.exert_local(exertion, self.player.sprinting);
        }
    }

    pub(super) fn update_interactions(&mut self) -> Result<()> {
        let now = Instant::now();
        let dt = now.duration_since(self.last_interaction).as_secs_f64();
        self.last_interaction = now;
        let Some(terrain) = self
            .remote
            .as_ref()
            .map(|s| &s.terrain)
            .or(self.offline.as_ref())
        else {
            return Ok(());
        };
        let creative = self.remote.as_ref().is_some_and(|s| s.creative());
        let reach = if creative {
            targeting::Reach::CREATIVE
        } else {
            targeting::Reach::SURVIVAL
        };
        self.target = targeting::pick_within(
            terrain,
            self.remote.as_ref().map(|s| &s.entities),
            self.camera.eye(),
            self.camera.forward().as_dvec3(),
            now,
            reach,
        );
        let inventory = self
            .remote
            .as_ref()
            .map_or(&self.offline_inventory, |s| &s.inventory);
        let allowed = self.captured
            && self.remote.as_ref().is_some_and(|s| {
                s.disconnected.is_none()
                    && s.sleeping.is_none()
                    && s.inventory.window.is_none()
                    && s.health > 0
                    && s.spawn.is_some()
            });
        // A sneaking player's right click of an empty hand on a pet pats it. The pets are no
        // server's entities, so `target` knows nothing of them.
        let pat = (allowed && self.using_item && self.sneaking() && inventory.held().is_none())
            .then(|| self.pet_under_hand(terrain, reach.entity, now))
            .flatten();
        let mut patted = false;
        let using = self
            .remote
            .as_ref()
            .is_some_and(|s| s.using_item().is_some());
        let on_block = matches!(self.target, Some(crate::targeting::Target::Block(_)));
        let item_use::Buttons {
            attack,
            use_item,
            stopped,
        } = item_use::buttons(allowed, self.attacking, self.using_item, using, on_block);
        let input = interactions::InteractionInput {
            attack: attack && self.hand.can_mine(),
            use_item,
            pat: pat.is_some(),
            target: self.target,
            held: inventory.held(),
            // Aqua affinity: water is no hindrance to digging.
            in_water: crate::enchanting::worn(
                &inventory.slots,
                crate::enchanting::AQUA_AFFINITY,
            ) == 0
                && interactions::eyes_in_water(
                    terrain,
                    self.player.feet + glam::DVec3::Y * player::MATERIAL_EYE_HEIGHT,
                ),
            on_ground: self.player.on_ground,
            digging: (self.remote.as_ref())
                .and_then(|s| s.effects())
                .map_or_else(Default::default, |own| own.digging()),
        };
        self.interaction.local = self.remote.as_ref().is_some_and(|s| s.is_local());
        self.interaction.creative = creative;
        // `Rules::for_server` keeps a server's mining by its version. Creative mode's own
        // way of breaking blocks comes first.
        self.interaction.alpha = self.remote.as_ref().is_some_and(|s| {
            s.rules().mechanics.mining == crate::rules::Style::Alpha && !(s.is_local() && creative)
        });
        let commands = self.interaction.advance(dt, input, terrain);
        let mut used_item = false;
        let mut consumed_placement = false;
        // Commands go to the session after the loop, which reads its terrain.
        let mut queued = Vec::new();
        let mut pending_sign = None;
        let mut completed_breaks = Vec::new();
        let mut placements = Vec::new();
        for command in commands {
            use interactions::Command;
            if matches!(command, Command::Use(_)) {
                self.hand.note_use();
            }
            if let Command::Use(hit) = command
                && hit.is_none_or(|h| !placement::activates(h.state))
                && let Some(stack) = input.held
            {
                // Bow requires ammunition; snowballs/eggs play on local use. Native singleplayer
                // plays its own.
                let has_arrow = inventory.slots[9..]
                    .iter()
                    .flatten()
                    .any(|s| s.id == 262 && s.count > 0);
                if !self.interaction.local {
                    self.effects.projectile(
                        stack.id,
                        has_arrow,
                        self.player.feet,
                        self.camera.precise_position(),
                    );
                }
            }
            match command {
                Command::Hit(h) => {
                    if self.gui.options.particles != 2 {
                        self.ambient.block_debris(h, false, terrain);
                    }
                    self.effects.block_sound(
                        h.state.0,
                        true,
                        false,
                        h.pos.as_dvec3(),
                        self.camera.precise_position(),
                    );
                }
                Command::Use(Some(h)) => {
                    used_item |= placement::activates(h.state)
                        || placement::item_use_swings(terrain, h, input.held);
                    // Native singleplayer sounds its own doors, levers and buttons.
                    if !self.interaction.local {
                        let listener = self.camera.precise_position();
                        self.effects.activate(terrain, h.pos, listener);
                        if !placement::activates(h.state)
                            && input.held.is_some_and(|s| s.id == 259 && s.count > 0)
                        {
                            self.effects.fire_ignite(
                                terrain,
                                h.pos + targeting::delta(h.face),
                                listener,
                            );
                        }
                    }
                    if !self.interaction.local
                        && matches!(h.state.0, block::BUTTON | block::LEVER)
                        && (h.state.0 == block::LEVER || h.state.1 & 8 == 0)
                    {
                        self.effects.sound(
                            "random.click",
                            0.3,
                            if h.state.1 & 8 == 0 { 0.6 } else { 0.5 },
                            h.pos.as_dvec3() + glam::DVec3::splat(0.5),
                            self.camera.precise_position(),
                        );
                    }
                    if !placement::activates(h.state)
                        && let Some(stack) = input.held
                        && placement::block_item(stack.id).is_some()
                    {
                        // The server checks the feet we send, not the interpolated camera.
                        let feet = self.player.feet;
                        let Some(plan) = placement::plan(
                            terrain,
                            h,
                            stack,
                            feet,
                            self.camera.network_pose().yaw,
                        )
                        .filter(|p| {
                            self.remote
                                .as_ref()
                                .is_none_or(|s| placement::entities_clear(p, &s.entities, now))
                        }) else {
                            // Local prediction must not veto a valid server placement, so
                            // the server still hears of the click. But the arm stays still:
                            // Minecraft.clickMouse(1) swings only when ItemBlock.onItemUse
                            // placed the block on the client.
                            if self.remote.is_some() {
                                queued.push(command);
                            }
                            continue;
                        };
                        if let Some(&(pos, id, _)) = plan.blocks.first()
                            && let Some(sound) =
                                sound_rules::placement(stack.id, id, pos.as_dvec3())
                        {
                            self.effects.event(sound, self.camera.precise_position());
                        }
                        if stack.id == 323 {
                            pending_sign = plan.blocks.first().map(|&(p, _, _)| p);
                        }
                        for &(pos, id, meta) in &plan.blocks {
                            if let Some(bounds) = shapes::selection(pos, id, meta) {
                                self.feedback.push((
                                    targeting::BlockHit {
                                        pos,
                                        state: (id, meta),
                                        bounds,
                                        ..h
                                    },
                                    id,
                                    now,
                                ));
                            }
                        }
                        placements.push(plan);
                        used_item = true;
                        // Minecraft.clickMouse(1): the held item dips when its stack
                        // shrinks, and in release 1.6.4's Creative mode on every placement.
                        consumed_placement |= stack.count > 1 || self.interaction.creative;
                    }
                    if self.remote.is_some() {
                        queued.push(command);
                    }
                }
                Command::Dig { status, hit } => {
                    if status == 0 && !self.interaction.local {
                        self.effects
                            .activate(terrain, hit.pos, self.camera.precise_position());
                    }
                    let held = input.held.map_or(0, |s| s.id);
                    let strength = interactions::strength(
                        self.interaction.alpha,
                        held,
                        hit.state.0,
                        input.in_water,
                        input.on_ground,
                        crate::enchanting::efficiency(input.held),
                    ) * input.digging.on(held, hit.state.0);
                    let fire = hit.pos + targeting::delta(hit.face.min(5));
                    if interactions::breaks_now(
                        self.interaction.creative,
                        status,
                        held,
                        strength,
                        terrain.block(fire) == block::FIRE,
                    ) {
                        self.effects.block_sound(
                            hit.state.0,
                            false,
                            false,
                            hit.pos.as_dvec3(),
                            self.camera.precise_position(),
                        );
                        self.feedback.push((hit, 0, now));
                        completed_breaks.push(hit);
                        if self.gui.options.particles != 2 {
                            self.ambient.block_debris(hit, true, terrain);
                        }
                    }
                    if self.remote.is_some() {
                        queued.push(command);
                    }
                }
                // The game's own: the session is told nothing of it.
                Command::Pat => patted = true,
                _ => {
                    if let interactions::Command::Entity { id, attack: true } = command {
                        self.last_entity_attack = Some((id, now));
                    }
                    if self.remote.is_some() {
                        queued.push(command);
                    }
                }
            }
        }
        if let Some(session) = &mut self.remote {
            if stopped {
                session.stop_using_item();
            }
            for command in queued {
                session.interact(command)?;
            }
        }
        if let Some(pos) = pending_sign
            && let Some(session) = &mut self.remote
        {
            session.pending_sign = Some((pos, now));
        }
        if (!completed_breaks.is_empty() || !placements.is_empty())
            && let Some(session) = &mut self.remote
        {
            let mut edited = Vec::new();
            for plan in placements {
                if session.predict_placement(&plan, now) {
                    edited.extend(plan.blocks.into_iter().map(|(pos, _, _)| pos));
                }
            }
            for hit in completed_breaks {
                if session.predict_break(hit, now) {
                    self.interaction.break_predicted(hit);
                    edited.push(hit.pos);
                }
            }
            if let Some(stream) = &mut self.chunk_stream {
                // Leave unloads to poll_remote, which also removes their GPU buffers.
                self.minimap.note_changed(&session.dirty);
                #[cfg(not(target_arch = "wasm32"))]
                self.far_land.note_changed(&session.dirty);
                session.dirty.retain(|&key, sections| {
                    if !session.terrain.chunks.contains_key(&key) {
                        return true;
                    }
                    stream.invalidate_sections(&session.terrain, key, sections);
                    #[cfg(not(target_arch = "wasm32"))]
                    self.mod_draw.glow_chunk(&session.terrain, key);
                    false
                });
                for pos in edited {
                    stream.prioritize_edit(pos);
                }
                let pos = self.camera.precise_position().floor().as_ivec3();
                stream.dispatch(
                    &session.terrain,
                    (pos.x.div_euclid(16), pos.z.div_euclid(16)),
                )?;
            }
        }
        if consumed_placement {
            self.hand.placement_consumed();
        }
        if used_item {
            self.swing_arm();
        }
        if let Some(whose) = pat.filter(|_| patted) {
            self.pat(whose, now);
        }
        Ok(())
    }
    pub(super) fn window_click(&mut self, button: u8) {
        let shift = self.shift_held();
        if let Some(s) = &mut self.remote
            && let Some(w) = &s.inventory.window
        {
            let size = self.window_size;
            if let Some(offer) = crate::enchanting_screen::offer_at(w, self.cursor, size) {
                s.enchant(offer);
                return;
            }
            let slot = hud::window_slot(w, self.cursor, size);
            s.inventory.pointer_down(slot, button, shift && slot >= 0);
            if let Err(e) = s.send_inventory_clicks() {
                eprintln!("Container click failed: {e:#}");
            }
        }
    }

    /// A controller's shift-click on the slot under the pointer.
    pub(super) fn shift_click(&mut self) {
        let size = self.window_size();
        if let Some(s) = &mut self.remote
            && let Some(w) = &s.inventory.window
        {
            let slot = hud::window_slot(w, self.cursor, size);
            if slot < 0 {
                return;
            }
            s.inventory.pointer_down(slot, 0, true);
            s.inventory.pointer_up(0);
            if let Err(e) = s.send_inventory_clicks() {
                eprintln!("Container click failed: {e:#}");
            }
        }
    }

    pub(super) fn select_slot(&mut self, slot: u8) {
        if let Some(session) = &mut self.remote {
            if let Err(error) = session.select_slot(slot) {
                eprintln!("Hotbar selection failed: {error:#}");
            }
        } else {
            self.offline_inventory.select(slot);
        }
    }

    pub(super) fn swing_arm(&mut self) {
        if self.hand.attack() {
            let now = Instant::now();
            self.local_entities.update_local_disguise(
                &self.options.username,
                self.camera.network_pose(),
                self.sneaking(),
                self.remote.as_ref().and_then(|s| s.own_disguise.as_ref()),
                now,
            );
            let _ = self.local_entities.apply(entities::Update::Swing(0), now);
            if let Some(session) = &self.remote
                && let Err(error) = session.swing_arm()
            {
                eprintln!("Arm animation packet failed: {error:#}");
            }
        }
    }
}
