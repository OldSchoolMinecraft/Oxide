//! Applying what the server sent: each received packet updates the session's world, entities,
//! inventory and player.

use super::*;

impl Session {
    pub fn poll(&mut self) -> Result<()> {
        if self.local.is_some() {
            return self.run_local();
        }
        #[cfg(target_arch = "wasm32")]
        if let Some(connection) = &mut self.connection {
            connection.pump();
        }
        self.expire_block_predictions(Instant::now());
        // A burst must not consume the whole frame. One packet is atomic; the
        // common full-chunk packet uses bulk copies in Terrain::apply_region.
        let started = Instant::now();
        for _ in 0..256 {
            if started.elapsed() >= Duration::from_millis(2) {
                break;
            }
            let packet = match self.connection.as_ref().map(|c| c.events.try_recv()) {
                Some(Ok(packet)) => packet,
                Some(Err(mpsc::TryRecvError::Disconnected)) => {
                    // A saturated queue can prevent a writer's best-effort
                    // Disconnect event. Draining it must still expose shutdown.
                    self.disconnected
                        .get_or_insert_with(|| "Network workers stopped".into());
                    self.connection = None;
                    break;
                }
                _ => break,
            };
            self.apply(packet)?;
        }
        crate::pistons::advance(&mut self.terrain, Instant::now(), &mut self.dirty);
        if self.close_requested
            && self
                .inventory
                .window
                .as_ref()
                .is_none_or(|w| w.pending.is_none())
        {
            self.close_window()?;
        }
        Ok(())
    }

    /// Applies one packet from the server.
    fn apply(&mut self, packet: Packet) -> Result<()> {
        match packet {
            Packet::SpawnPoint(pos) => self.spawn_point = pos,
            Packet::Explosion {
                position,
                strength,
                blocks,
            } => {
                let pitch =
                    (1. + (self.sound_random.float() - self.sound_random.float()) * 0.2) * 0.7;
                self.queue_sound(crate::sound_rules::Sound::new(
                    "random.explode",
                    4.,
                    pitch,
                    position,
                ));
                for &pos in &blocks {
                    self.block_predictions.remove(&(pos.x, pos.y, pos.z));
                    let before = self.terrain.block_state(pos);
                    self.terrain.set_remote_block(pos, 0, 0);
                    self.changes.push((pos, before, (0, 0)));
                    dirty_block(&mut self.dirty, pos);
                }
                self.terrain.relight_changed(&blocks, &mut self.dirty);
                if self.explosions.len() < 64 {
                    self.explosions.push((position, strength, blocks));
                }
            }
            Packet::Statistic { id, amount } => {
                if self.statistics.len() < 4096 {
                    self.statistics.push((id, u64::from(amount)));
                }
            }
            Packet::Attach { entity, vehicle } => {
                if let Some(rider) = self.entities.tracked.get_mut(&entity) {
                    rider.riding = (vehicle >= 0).then_some(vehicle);
                }
                if self.entities.own_id == Some(entity) {
                    if vehicle < 0 {
                        self.dismount();
                    }
                    self.vehicle = (vehicle >= 0).then_some(vehicle);
                }
            }
            Packet::Collect { item, collector } => {
                if let Some(entity) = self.entities.tracked.get(&item) {
                    let pitch =
                        ((self.sound_random.float() - self.sound_random.float()) * 0.7 + 1.) * 2.;
                    self.queue_sound(crate::sound_rules::Sound::new(
                        "random.pop",
                        0.2,
                        pitch,
                        entity.current_position(),
                    ));
                }
                if self.entities.own_id == Some(collector)
                    && self.entities.tracked.get(&item).is_some_and(|e| {
                        matches!(e.kind, crate::entities::Kind::Item { id: 334, .. })
                    })
                {
                    self.collected_leather = true;
                }
                self.entities.collect(item, collector, Instant::now());
            }
            Packet::Time(time) => {
                self.world_time = time;
                self.time_received = Instant::now();
            }
            Packet::Lightning { id, kind, position } => {
                if kind == 1 {
                    self.strike(id, position, None);
                }
            }
            Packet::Weather(reason) => {
                if matches!(reason, 1 | 2) {
                    self.raining = reason == 1;
                    // WorldClient.func_27158_h: a server's rain starts and stops at once.
                    self.storm = [f32::from(self.raining), 0.];
                }
                // Packet70Bed's reason 0 is tile.bed.notValid, said in chat.
                if reason == 0 {
                    self.chat.push_back((
                        "Your home bed was missing or obstructed".into(),
                        Instant::now(),
                    ));
                }
            }
            Packet::Animation { entity, kind } => {
                if kind == 1 {
                    self.entities
                        .apply(crate::entities::Update::Swing(entity), Instant::now())?;
                    self.remote_swing(entity);
                } else if kind == 2 {
                    self.entities.apply(
                        crate::entities::Update::Status {
                            id: entity,
                            status: 2,
                        },
                        Instant::now(),
                    )?;
                }
                if self.entities.own_id == Some(entity) && kind == 3 {
                    // wakeUpPlayer(false, ..): the screen lightens from full.
                    if self.sleeping.take().is_some() {
                        self.sleep_timer = 100;
                    }
                }
                if kind == 3
                    && let Some(player) = self.entities.tracked.get_mut(&entity)
                {
                    player.sleeping = None;
                }
            }
            Packet::OpenWindow {
                id,
                kind,
                title,
                slots,
            } => self.inventory.open(id, kind, title, slots),
            Packet::WindowProgress {
                window,
                property,
                value,
            } => {
                if let Some(w) = &mut self.inventory.window
                    && w.id == window
                    && let Ok(i) = usize::try_from(property)
                    && let Some(p) = w.progress.get_mut(i)
                {
                    *p = value;
                }
            }
            Packet::CloseWindow(id) => {
                if self.inventory.window.as_ref().is_some_and(|w| w.id == id) {
                    self.inventory.cancel_pointer();
                    self.inventory.window = None;
                    self.inventory.cursor = None;
                    self.closed_window = true;
                }
            }
            Packet::Transaction {
                window,
                action,
                accepted,
            } => {
                self.inventory.transaction(window, action, accepted);
                if !accepted
                    && (window == 0
                        || self
                            .inventory
                            .window
                            .as_ref()
                            .is_some_and(|w| w.id == window))
                {
                    self.send(protocol::transaction(window, action))?;
                }
            }
            Packet::Effect { id, pos, data } => self.effect(id, pos, data),
            Packet::Sleep { entity, pos } => {
                self.entities
                    .sleep(entity, pos, &self.terrain, Instant::now());
                if self.entities.own_id == Some(entity) {
                    self.sleeping = Some(pos);
                    self.sleep_timer = 0;
                }
            }
            Packet::Health(health) => {
                self.damage_feedback
                    .health(self.health, health, Instant::now());
                self.health = health;
                if health <= 0 {
                    self.alpha_died();
                    self.sleeping = None;
                    self.inventory.cancel_pointer();
                    self.inventory.window = None;
                    self.inventory.cursor = None;
                    self.close_requested = false;
                }
            }
            Packet::Velocity { entity, velocity } => {
                if self.entities.own_id == Some(entity) {
                    self.velocity = Some(velocity);
                } else {
                    self.entities.apply_world(
                        crate::entities::Update::Velocity {
                            id: entity,
                            velocity,
                        },
                        Instant::now(),
                        &self.terrain,
                    )?;
                }
            }
            Packet::HeldSlot(slot) => {
                self.inventory.select(slot);
            }
            Packet::SetSlot {
                window,
                slot,
                stack,
            } => self.inventory.set_slot(window, slot, stack),
            Packet::WindowItems { window, stacks } => self.inventory.set_items(window, &stacks),
            Packet::Login {
                entity,
                seed,
                dimension,
            } => {
                self.minimap_access = Default::default();
                self.minimap_welcome_until = Some(Instant::now() + Duration::from_secs(10));
                println!(
                    "{} login accepted: entity {entity}, seed {seed}, dimension {dimension}",
                    self.version().name()
                );
                self.seed = Some(seed);
                self.dimension = dimension;
                self.terrain.lighting.dimension = dimension;
                self.terrain.lighting.alpha = self.version.alpha_rules();
                self.terrain.lighting.climate =
                    std::sync::Arc::new(crate::biome::Climate::new(seed));
                self.entities.own_id = Some(entity);
            }
            Packet::Flying { feet, look } => {
                let (yaw, pitch) = look.unwrap_or(self.look);
                let feet = feet.unwrap_or(self.entities.own_feet);
                self.apply_server_pose(Pose { feet, yaw, pitch })?;
            }
            Packet::Position(pose) => self.apply_server_pose(pose)?,
            Packet::Chunk(region) => {
                self.terrain.pistons.retain(|&(x, y, z), _| {
                    let p = glam::IVec3::new(x, y, z);
                    !(p.cmpge(region.origin) & p.cmplt(region.origin + region.size)).all()
                });
                self.terrain.apply_region(&region)?;
                self.block_predictions.retain(|&(x, y, z), _| {
                    let pos = IVec3::new(x, y, z);
                    !(pos.cmpge(region.origin) & pos.cmplt(region.origin + region.size)).all()
                });
                let max = region.origin + region.size - glam::IVec3::ONE;
                for cx in region.origin.x.div_euclid(16)..=max.x.div_euclid(16) {
                    for cz in region.origin.z.div_euclid(16)..=max.z.div_euclid(16) {
                        dirty_chunk(&mut self.dirty, (cx, cz));
                    }
                }
                self.last_region = Instant::now();
            }
            Packet::ChunkState {
                cx,
                cz,
                loaded: false,
            } => {
                self.terrain.unload_signs((cx, cz));
                self.alpha_unload(cx, cz);
                self.block_predictions
                    .retain(|&(x, _, z), _| x.div_euclid(16) != cx || z.div_euclid(16) != cz);
                self.terrain
                    .pistons
                    .retain(|&(x, _, z), _| x.div_euclid(16) != cx || z.div_euclid(16) != cz);
                if self.terrain.chunks.remove(&(cx, cz)).is_some() {
                    dirty_chunk(&mut self.dirty, (cx, cz));
                }
            }
            Packet::Blocks(blocks) => self.apply_blocks(blocks),
            Packet::Entity(update) => self.apply_entity(update)?,
            Packet::BlockAction {
                pos,
                action,
                parameter,
            } => {
                let center = pos.as_dvec3() + glam::DVec3::splat(0.5);
                let block = self.terrain.block(pos);
                if block == 25 {
                    if let Some(sound) = crate::sound_rules::note(action, parameter, center) {
                        self.queue_sound(sound);
                    }
                    note_particle(&mut self.particles, pos, parameter);
                } else if matches!(block, 29 | 33) && action <= 1 {
                    let pitch =
                        self.sound_random.float() * if action == 0 { 0.25 } else { 0.15 } + 0.6;
                    self.queue_sound(crate::sound_rules::Sound::new(
                        if action == 0 {
                            "tile.piston.out"
                        } else {
                            "tile.piston.in"
                        },
                        0.5,
                        pitch,
                        center,
                    ));
                }
                crate::pistons::event(
                    &mut self.terrain,
                    pos,
                    action,
                    parameter,
                    Instant::now(),
                    &mut self.dirty,
                );
            }
            Packet::Sign { pos, lines } => {
                if let Some(prediction) = self.block_predictions.get_mut(&(pos.x, pos.y, pos.z))
                    && matches!(prediction.state.0, 63 | 68)
                {
                    prediction.sign = Some(lines.clone());
                }
                self.terrain.update_sign(pos, lines);
            }
            Packet::Respawn(dimension) => self.apply_respawn(dimension.unwrap_or(self.dimension)),
            Packet::Retry(version) => self.rejoin(version)?,
            Packet::PlayerInventory { kind, stacks } => self.alpha_inventory(kind, &stacks),
            Packet::Pickup(stack) => self.alpha_pickup(stack),
            Packet::TileEntity { pos, data } => match super::alpha::sign(pos, &data) {
                Some(lines) => self.apply(Packet::Sign { pos, lines })?,
                None => self.alpha_tile(pos, data),
            },
            // NetClientHandler.handleArmAnimation 100 to 105: Alpha's riding, burning and
            // sneaking looks, kept as Beta's entity flags.
            Packet::EntityFlag { entity, mask, on } => {
                let flags = if self.entities.own_id == Some(entity) {
                    self.entities.own_flags
                } else {
                    self.entities.tracked.get(&entity).map_or(0, |e| e.byte(0))
                };
                let flags = if on { flags | mask } else { flags & !mask };
                self.entities.apply(
                    crate::entities::Update::Metadata {
                        id: entity,
                        values: [(0, flags)].into(),
                    },
                    Instant::now(),
                )?;
            }
            Packet::Chat(message) => {
                if self
                    .minimap_welcome_until
                    .is_some_and(|deadline| Instant::now() < deadline)
                    && let Some(access) = crate::minimap::Access::from_welcome(&message)
                {
                    self.minimap_access = Some(access);
                    self.minimap_welcome_until = None;
                }
                // The line by itself, and then the message it may be the end of:
                // MobDisguise's word that a player disguise is off is too long for one line.
                let whole = self.whole_chat(&message, Instant::now());
                for text in [message.as_str(), whole.as_str()] {
                    if let Some(disguise) = self_disguise_message(text) {
                        self.own_disguise = disguise;
                    }
                }
                let redacted = crate::auto_login::redact(&message);
                println!("Server: {redacted}");
                // The `chat` event; lines nobody collects do not pile up.
                if self.mod_chat.len() < 64 {
                    self.mod_chat.push(redacted);
                }
                // An Oxide player's line has the mark before their name. A line that carries
                // on the one before has no sender of its own, whatever it says.
                let shown = if whole == crate::chat_links::plain(&message) {
                    crate::chat_sender::mark_oxide_sender(
                        &message,
                        &self.player_list(self.own_name()).players,
                    )
                } else {
                    message.replace(crate::hud::OXIDE_MARK, "")
                };
                self.chat.push_back((shown, Instant::now()));
                while self.chat.len() > 100 {
                    self.chat.pop_front();
                }
            }
            Packet::Disconnect(reason) => {
                self.own_disguise = None;
                eprintln!("Disconnected: {reason}");
                self.disconnected = Some(reason);
                self.connection.take();
            }
            _ => {}
        }
        Ok(())
    }

    /// Another player swung: perhaps placing a block (`remote_placement`).
    fn remote_swing(&mut self, entity: i32) {
        if self.entities.own_id == Some(entity) {
            return;
        }
        let Some(player) = self
            .entities
            .tracked
            .get(&entity)
            .filter(|e| matches!(e.kind, crate::entities::Kind::Player(_)))
        else {
            return;
        };
        let held = player.equipment[0].as_ref().map(|s| s.id);
        let at = player.current_position();
        if let Some((pos, id, item)) = self.remote_placements.swing(at, held, Instant::now())
            && let Some(sound) = crate::sound_rules::placement(item, id, pos.as_dvec3())
        {
            self.queue_sound(sound);
        }
    }

    fn apply_blocks(&mut self, blocks: Vec<(IVec3, u8, u8)>) {
        let mut relight = Vec::new();
        for (pos, id, state) in blocks {
            let before = self.terrain.block_state(pos);
            let mut prediction = self.block_predictions.remove(&(pos.x, pos.y, pos.z));
            // Not this player's own: another's placement, heard as they heard it.
            if prediction.is_none()
                && let Some(item) =
                    self.remote_placements
                        .block(pos, before, (id, state), Instant::now())
                && let Some(sound) = crate::sound_rules::placement(item, id, pos.as_dvec3())
            {
                self.queue_sound(sound);
            }
            let confirmed_before = prediction.as_ref().map_or(before, |p| p.state);
            if self.changes.len() < 4096 {
                self.changes.push((pos, confirmed_before, (id, state)));
            }
            // An echo for an earlier edit must not undo a newer local
            // edit at the same cell (place, then mine before the echo).
            if let Some(p) = &mut prediction
                && let Some(index) = p.pending.iter().position(|s| s.0 == (id, state))
            {
                p.pending.drain(..=index);
                if !p.pending.is_empty() {
                    p.state = (id, state);
                    p.expires = Instant::now() + Duration::from_secs(4);
                    self.block_predictions
                        .insert((pos.x, pos.y, pos.z), prediction.take().unwrap());
                    continue;
                }
            } else if let Some(p) = &prediction {
                let cancelled = p.pending.iter().map(|p| p.1).collect();
                self.cancel_prediction_operations(&cancelled);
            }
            if self.terrain.set_remote_block(pos, id, state) {
                if before.0 != id {
                    relight.push(pos);
                }
                // A server sends a liquid's flowing block for its still one, and back, as
                // it settles: nothing is meshed again for what is drawn the same.
                if !crate::mesh::same_look(&self.terrain, before, (id, state)) {
                    dirty_block(&mut self.dirty, pos);
                }
            }
            if let Some(prediction) = prediction
                && (id, state) == prediction.state
                && let Some(lines) = prediction.sign
            {
                self.terrain.update_sign(pos, lines);
            }
        }
        self.terrain.relight_changed(&relight, &mut self.dirty);
    }

    fn apply_entity(&mut self, update: crate::entities::Update) -> Result<()> {
        if let crate::entities::Update::Remove(id) = &update
            && self.vehicle == Some(*id)
        {
            self.dismount();
        }

        let now = Instant::now();
        if let crate::entities::Update::Status { id, status: 2 } = &update
            && self.entities.own_id == Some(*id)
        {
            self.damage_feedback.hurt(now);
        }
        if let crate::entities::Update::Status { id, status } = &update
            && self.entities.own_id == Some(*id)
            && let Some(sound) = crate::sound_rules::entity(
                &crate::entities::Kind::Player(String::new()),
                *status,
                self.entities.own_feet,
                &mut self.sound_random,
            )
        {
            self.queue_sound(sound);
        }
        if let crate::entities::Update::Status { id, status } = &update
            && let Some(entity) = self.entities.tracked.get(id)
            && let Some(sound) = crate::sound_rules::entity(
                &entity.kind,
                *status,
                entity.current_position(),
                &mut self.sound_random,
            )
        {
            self.queue_sound(sound);
        }
        // EntityWolf.handleHealthUpdate: 7 hearts, 6 smoke.
        if let crate::entities::Update::Status {
            id,
            status: status @ (6 | 7),
        } = &update
            && let Some(entity) = self.entities.tracked.get(id)
            && matches!(entity.kind, crate::entities::Kind::Mob(95))
            && self.tames.len() < 64
        {
            self.tames.push((entity.current_position(), *status == 7));
        }
        let spawn = match &update {
            crate::entities::Update::MovingSpawn { spawn, .. } => spawn.as_ref(),
            other => other,
        };
        if let crate::entities::Update::Metadata { id, values } = &update
            && let Some(entity) = self.entities.tracked.get(id)
            && matches!(entity.kind, crate::entities::Kind::Mob(50))
            && values.get(&16).is_some_and(|value| *value == 1)
            && entity.metadata.get(&16) != Some(&1)
        {
            self.queue_sound(crate::sound_rules::creeper_fuse(entity.current_position()));
        }
        if let crate::entities::Update::Spawn {
            kind:
                crate::entities::Kind::Object {
                    kind: kind @ (70 | 71),
                },
            position,
            ..
        } = spawn
        {
            let cell = position.floor().as_ivec3();
            if self.terrain.block(cell) == if *kind == 70 { 12 } else { 13 } {
                self.terrain.set_remote_block(cell, 0, 0);
                dirty_block(&mut self.dirty, cell);
                self.terrain.relight_changed(&[cell], &mut self.dirty);
            }
        }
        if let crate::entities::Update::Status { id, status: 3 } = &update
            && let Some(entity) = self.entities.tracked.get(id)
            && !entity.dying()
            && self.killed.len() < 256
        {
            self.killed.push((*id, entity.kind.clone()));
        }
        self.entities.apply_world(update, now, &self.terrain)?;
        Ok(())
    }

    /// `message` with the chat lines before it that it carries on, as the one message the
    /// server wrapped; by itself when it starts a message of its own. Without colour codes.
    fn whole_chat(&mut self, message: &str, now: Instant) -> String {
        use crate::chat_links::{Line, plain, wrapped_on};
        let last = plain(message);
        let chars = message.chars().count();
        let line = Line {
            plain: &last,
            chars,
            at: now,
        };
        let whole = match self.wrapped_chat.take() {
            Some(before)
                if wrapped_on(
                    &Line {
                        plain: &before.last,
                        chars: before.chars,
                        at: before.at,
                    },
                    &line,
                ) =>
            {
                before.whole + &last
            }
            _ => last.clone(),
        };
        self.wrapped_chat = Some(super::WrappedChat {
            whole: whole.clone(),
            last,
            chars,
            at: now,
        });
        whole
    }

    fn apply_respawn(&mut self, dimension: i8) {
        self.own_disguise = None;
        // Vanilla retains the world on a same-dimension respawn.
        // Otherwise the server need not resend stationary chunks.
        if dimension != self.dimension {
            self.dirty.extend(self.terrain.chunks.keys().copied());
            self.terrain.chunks.clear();
            self.terrain.clear_signs();
            self.terrain.pistons.clear();
            self.entities.clear();
            self.lightning.clear();
        }
        self.dimension = dimension;
        self.terrain.lighting.dimension = dimension;
        self.sleeping = None;
        self.effects.clear();
        self.sounds.clear();
        self.changes.clear();
        self.block_predictions.clear();
        self.correction = None;
        self.velocity = None;
        self.respawned = true;
        self.entities.own_flags = 0;
        self.entities.pickups.clear();
        self.entities.water_entries.clear();
        self.vehicle = None;
        self.respawn_requested = false;
        self.sneaking = false;
        self.close_requested = false;
        self.closed_window = false;
        self.health = 20;
        self.damage_feedback = Default::default();
        self.inventory = Inventory::default();
        self.inventory.version = self.version;
        self.spawn = None;
    }
}
