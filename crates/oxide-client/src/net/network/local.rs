//! The session over a native singleplayer world: ticking it, mirroring its entities, and passing
//! the player's state and clicks to it with no packets.

use super::*;

impl Session {
    /// Native singleplayer: a session playing `world` itself.
    pub fn singleplayer(mut world: LocalWorld) -> Self {
        let mut session = Self::blank(None);
        let player = &world.player;
        session.spawn = Some(Pose {
            feet: player.feet,
            yaw: player.yaw,
            pitch: player.pitch,
        });
        session.health = player.health;
        session.inventory.slots = player.slots;
        session.seed = Some(world.seed());
        // The session's own copy: the world is out of `local` while it ticks.
        session.rules = world.rules.clone();
        session.spawn_point = world.spawn;
        session.world_time = world.sky_time();
        session.raining = world.weather.wet() && world.has_weather();
        session.dimension = world.player.dimension;
        session.entities.own_id = Some(1);
        session.entities.own_feet = player.feet;
        session.terrain = std::mem::replace(&mut world.terrain, Terrain::empty());
        session.terrain.width = ((session.terrain.chunks.len() as f32).sqrt() * 16.).max(16.);
        world.changed.clear();
        world.edited.clear();
        session.local = Some(Box::new(world));
        session.apply_mechanics();
        session
    }

    /// What of a singleplayer world's mechanics is kept outside the world: whose screens its
    /// containers are, and whether food stacks.
    fn apply_mechanics(&mut self) {
        let mechanics = &self.rules.mechanics;
        self.inventory.alpha_crafting = Some(mechanics.crafting == crate::rules::Style::Alpha);
        crate::registry::set_food_stacking(mechanics.food_stacking);
        crate::registry::set_late_wear(mechanics.durability == crate::rules::Age::Modern);
        // A test holds what it needs of these itself: worlds of others are open beside it.
        #[cfg(not(test))]
        crate::late::open(self.rules.late());
    }
    /// The singleplayer world's loading screen after a portal: its title and percentage.
    pub fn travelling(&self) -> Option<(&'static str, u8)> {
        self.local.as_ref().and_then(|world| world.building())
    }

    /// The singleplayer world's portal timer, which decides travel.
    pub fn local_portal_time(&self) -> Option<(f32, f32)> {
        self.local.as_ref().map(|world| world.portal_time)
    }

    pub fn is_local(&self) -> bool {
        self.local.is_some()
    }

    /// The singleplayer world is in Creative mode.
    pub fn creative(&self) -> bool {
        self.local.as_ref().is_some_and(|world| world.creative)
    }

    /// World.difficultySetting follows the options every tick in singleplayer.
    pub fn set_difficulty(&mut self, difficulty: u8) {
        if let Some(world) = &mut self.local {
            world.difficulty = difficulty;
        }
    }
    /// RenderGlobal.loadRenderers hands the graphics setting to the leaves block.
    pub fn set_fancy(&mut self, fancy: bool) {
        if let Some(world) = &mut self.local {
            world.fancy = fancy;
        }
    }
    /// RenderGlobal's renderer grid, in chunks either side, asks the local world for chunks.
    pub fn set_view(&mut self, chunks: i32, retention: i32) {
        if let Some(world) = &mut self.local {
            world.set_view(chunks, retention);
        }
    }
    /// Runs `f` on the local world with the session's terrain in it, then shows what changed.
    pub(super) fn with_world<R>(
        &mut self,
        f: impl FnOnce(&mut Self, &mut LocalWorld) -> R,
    ) -> Option<R> {
        let mut world = self.local.take()?;
        std::mem::swap(&mut self.terrain, &mut world.terrain);
        let result = f(self, &mut world);
        std::mem::swap(&mut self.terrain, &mut world.terrain);
        for key in std::mem::take(&mut world.changed) {
            dirty_chunk(&mut self.dirty, key);
        }
        self.dirty.merge(std::mem::take(&mut world.edited));
        for (p, seed) in std::mem::take(&mut world.strikes) {
            self.strikes += 1;
            self.strike(self.strikes, p.as_dvec3(), Some(seed));
        }
        // A mod's dimension may always have one hour: the sky stands still at it.
        let shown = world.sky_time();
        if shown != self.world_time || self.paused || shown != world.time {
            self.world_time = shown;
            self.time_received = Instant::now();
        }
        self.raining = world.weather.wet() && world.has_weather();
        self.storm = if !world.has_weather() {
            [0.; 2]
        } else {
            [
                world.weather.rain,
                world.weather.thunder * world.weather.rain,
            ]
        };
        self.dimension = world.player.dimension;
        self.local = Some(world);
        Some(result)
    }
    /// Minecraft.runGameLoop: load nearby chunks, run due ticks unless paused, then update lighting.
    pub(super) fn run_local(&mut self) -> Result<()> {
        let result = self
            .with_world(|session, world| {
                world.player.slots = session.inventory.slots;
                world.selected = session.inventory.selected;
                world.riding_input = session.riding_motion;
                let stream_started = Instant::now();
                // While frames are many, loading, the tick and the backlog of light take
                // turns at them: all three in one is a stutter. While they are few each has
                // its share of every one, and the world loads as fast as ever.
                let many = world.frames_are_many(stream_started);
                let due = !session.paused && stream_started >= session.next_tick;
                if !(many && due) {
                    // Keep room in the frame for lighting, meshing and uploads.
                    world.stream(Duration::from_millis(2))?;
                }
                let now = Instant::now();
                let mut timing = crate::frame_metrics::LocalTiming {
                    stream_ms: (now - stream_started).as_secs_f64() * 1000.,
                    ..world.generation_timing()
                };
                // After a portal the world waits while its terrain is built, as Beta's loading
                // screen did.
                if world.building().is_some() {
                    world.build_some(Duration::from_millis(30))?;
                    session.next_tick = Instant::now();
                    timing.stream_ms += now.elapsed().as_secs_f64() * 1000.;
                } else if session.paused {
                    session.next_tick = now;
                } else {
                    timing.ticks =
                        run_local_tick_batch(&mut session.next_tick, now, || world.tick())?;
                    timing.tick_ms = now.elapsed().as_secs_f64() * 1000.;
                }
                let light_started = Instant::now();
                let spent = light_started - stream_started;
                world.light(if many {
                    Duration::from_millis(3).saturating_sub(spent)
                } else {
                    Duration::from_millis(3)
                });
                timing.light_ms = light_started.elapsed().as_secs_f64() * 1000.;
                session.local_timing = timing;
                // Pickups land in the inventory, as InventoryPlayer is the world's own.
                if session.inventory.slots != world.player.slots {
                    session.inventory.set_player_slots(world.player.slots);
                }
                world.show_window(&mut session.inventory);
                Ok(())
            })
            .unwrap_or(Ok(()));
        self.show_entities();
        result
    }
    /// The local world's items and falling blocks into the entity store, drawn between the
    /// last two ticks; picked-up items fly to the player (EntityPickupFX) with a pop.
    pub(super) fn show_entities(&mut self) {
        let Some(world) = &mut self.local else {
            return;
        };
        let ticked = self.next_tick - Duration::from_millis(50);
        for (id, picked) in std::mem::take(&mut world.gone) {
            if !picked {
                let _ = self
                    .entities
                    .apply(crate::entities::Update::Remove(id), ticked);
                continue;
            }
            // An orb is taken with its own sound, by the world.
            let orb = crate::entities::Kind::Object { kind: 2 };
            if let Some(entity) = (self.entities.tracked.get(&id)).filter(|e| e.kind != orb) {
                let pitch =
                    ((self.sound_random.float() - self.sound_random.float()) * 0.7 + 1.) * 2.;
                let at = entity.current_position();
                if self.sounds.len() < 512 {
                    self.sounds
                        .push(crate::sound_rules::Sound::new("random.pop", 0.2, pitch, at));
                }
                // EntityItem.onCollideWithPlayer: picking up leather is "Cow Tipper".
                if matches!(entity.kind, crate::entities::Kind::Item { id: 334, .. }) {
                    self.collected_leather = true;
                }
            }
            self.entities.collect(id, 1, Instant::now());
        }
        // The world's entities change when it ticks or is acted on, not every frame: between
        // those the store already shows them as they are.
        let shown = (
            world.entities.revision(),
            ticked,
            self.entities.tracked.len(),
        );
        if self.shown != Some(shown) {
            mirror_entities(&mut self.entities, world, ticked);
            // What the store holds now, should mirroring have added to it.
            self.shown = Some((shown.0, shown.1, self.entities.tracked.len()));
        }
        self.vehicle = world
            .vehicle
            .filter(|v| self.entities.tracked.contains_key(v));
        self.hook = world.hook.filter(|h| self.entities.tracked.contains_key(h));
        let caught = std::mem::take(&mut world.fish_caught);
        if caught > 0 && self.statistics.len() < 4096 {
            self.statistics.push((2025, caught));
        }
        self.flew_pig |= std::mem::take(&mut world.flew_pig);
        for (id, status) in std::mem::take(&mut world.statuses) {
            if let Some(entity) = world.entities.get(&id)
                && matches!(status, 6 | 7)
                && self.tames.len() < 64
            {
                self.tames.push((entity.position, status == 7));
            }
        }
        for (p, instrument, pitch) in std::mem::take(&mut world.notes) {
            let center = p.as_dvec3() + glam::DVec3::splat(0.5);
            if let Some(sound) = crate::sound_rules::note(instrument, pitch, center)
                && self.sounds.len() < 512
            {
                self.sounds.push(sound);
            }
            note_particle(&mut self.particles, p, pitch);
        }
        for sound in std::mem::take(&mut world.sounds) {
            if self.sounds.len() < 512 {
                self.sounds.push(sound);
            }
        }
        let effects = std::mem::take(&mut world.effects);
        self.push += std::mem::take(&mut world.push);
        self.shove += std::mem::take(&mut world.shove);
        if let Some(velocity) = world.knocked.take() {
            self.velocity = Some(velocity);
        }
        self.fall_forgotten |= std::mem::take(&mut world.softened);
        for explosion in std::mem::take(&mut world.explosions) {
            if self.explosions.len() < 64 {
                self.explosions.push(explosion);
            }
        }
        for particle in std::mem::take(&mut world.particles) {
            if self.particles.len() < 4000 {
                self.particles.push(particle);
            }
        }
        let must_close = std::mem::take(&mut world.must_close);
        // Beds: the sleeping view, standing up beside the bed, and their chat lines.
        self.sleeping = world.player.sleeping.then_some(world.bed).flatten();
        self.sleep_timer = i32::from(world.player.sleep_timer);
        if let Some(feet) = world.moved.take() {
            let pose = Pose {
                feet,
                yaw: world.player.yaw,
                pitch: world.player.pitch,
            };
            self.entities.own_feet = feet;
            self.correction = Some(pose);
        }
        let messages = std::mem::take(&mut world.messages);
        for message in messages {
            self.chat.push_back((message.to_owned(), Instant::now()));
            while self.chat.len() > 100 {
                self.chat.pop_front();
            }
        }
        // The player: health for the HUD, hurt and death, and the burning flag.
        let now = Instant::now();
        let health = world.player.health;
        let events = std::mem::take(&mut world.player_events);
        let burning = world.player.fire > 0;
        if health != self.health {
            self.damage_feedback.health(self.health, health, now);
            self.health = health;
        }
        self.entities.own_flags = (self.entities.own_flags & !1) | u8::from(burning);
        let feet = self.entities.own_feet;
        for event in events {
            use crate::local_world::PlayerEvent;
            let status = match event {
                PlayerEvent::Hurt => 2,
                PlayerEvent::Died => 3,
                PlayerEvent::Fizz => {
                    let pitch = 1.6 + (self.sound_random.float() - self.sound_random.float()) * 0.4;
                    self.queue_sound(crate::sound_rules::Sound::new(
                        "random.fizz",
                        0.7,
                        pitch,
                        feet,
                    ));
                    continue;
                }
            };
            self.damage_feedback.hurt(now);
            let player = crate::entities::Kind::Player(String::new());
            if let Some(sound) =
                crate::sound_rules::entity(&player, status, feet, &mut self.sound_random)
            {
                self.queue_sound(sound);
            }
        }
        if must_close && self.inventory.window.is_some() {
            // The container is gone or too far: EntityPlayer.onUpdate closes the screen.
            let _ = self.close_window_as(true);
        }
        for (id, p, data) in effects {
            self.effect(id, p, data);
        }
    }

    /// Native singleplayer: the player's motion, for knockback, and whether motionY is below
    /// zero, as it is falling or standing, for the extra point of damage it hits with.
    pub fn set_motion(&mut self, velocity: DVec3) {
        if let Some(world) = &mut self.local {
            world.falling = velocity.y < 0.;
            world.motion = velocity;
        }
    }
    /// Gives the singleplayer world new rules to play by, from the World Rules screen: its
    /// mechanics and mobs. How its land is made was fixed when the world was created, and
    /// stays the world's own. Nothing on a server, whose rules are never ours.
    pub fn set_rules(&mut self, mut rules: crate::rules::Rules) {
        let Some(world) = &mut self.local else {
            return;
        };
        rules.worldgen = world.rules.worldgen.clone();
        rules.keep_late(&world.rules);
        world.rules = rules.clone();
        self.rules = rules;
        self.apply_mechanics();
    }
    /// The singleplayer world's level folder.
    pub fn local_dir(&self) -> Option<std::path::PathBuf> {
        self.local.as_ref().map(|world| world.dir.clone())
    }
    /// SinglePlayerCommands' settings for the world's next ticks.
    pub fn set_cheats(&mut self, cheats: crate::local_world::Cheats) {
        if let Some(world) = &mut self.local {
            world.cheats = cheats;
        }
    }
    /// WorldInfo.getWorldTime and setWorldTime in singleplayer.
    pub fn local_time(&self) -> Option<i64> {
        self.local.as_ref().map(|world| world.time)
    }
    pub fn set_local_clock(&mut self, time: i64) {
        self.with_world(|_, world| world.time = time);
    }
    /// Does in the singleplayer world what the mods asked of it; nothing on a server.
    pub fn order_local(&mut self, orders: Vec<crate::content::WorldOrder>) {
        if orders.is_empty() {
            return;
        }
        self.with_world(|session, world| {
            for order in orders {
                world.order(order, &mut session.inventory);
            }
        });
    }
    /// Runs `f` on the singleplayer world, with the player's inventory; `None` on a server.
    pub fn with_local<R>(
        &mut self,
        f: impl FnOnce(&mut LocalWorld, &mut crate::inventory::Inventory) -> R,
    ) -> Option<R> {
        self.with_world(|session, world| f(world, &mut session.inventory))
    }
    /// Whether the singleplayer world tells the mods of each of its ticks.
    pub fn set_local_mod_ticks(&mut self, wanted: bool) {
        if let Some(world) = &mut self.local {
            world.mod_ticks = wanted;
        }
    }
    /// What happened to the mods' blocks and items in the singleplayer world since this
    /// was last asked.
    pub fn take_local_mod_events(&mut self) -> Vec<crate::content::WorldEvent> {
        (self.local.as_mut()).map_or_else(Vec::new, |world| std::mem::take(&mut world.mod_events))
    }
    /// HowManyItems in singleplayer: InventoryPlayer.addItemStackToInventory, losing what
    /// doesn't fit.
    pub fn give_local(&mut self, mut stack: crate::inventory::ItemStack) {
        let mut slots = self.inventory.slots;
        crate::local_world::give(&mut slots, &mut stack);
        self.inventory.set_player_slots(slots);
    }
    /// HowManyItems' day and night buttons: the next morning, or the next nightfall.
    pub fn set_local_time(&mut self, night: bool) {
        self.with_world(|_, world| {
            let next = world.time + 24000;
            world.time = next - next % 24000 + if night { 13000 } else { 0 };
        });
    }
    /// HowManyItems' rain button: WorldInfo's rain and thunder both turned over.
    pub fn toggle_local_rain(&mut self) {
        self.with_world(|_, world| {
            world.weather.thundering = !world.weather.thundering;
            world.weather.raining = !world.weather.raining;
        });
    }
    /// HowManyItems' heal button; the client player's air is the caller's.
    pub fn heal_local(&mut self) {
        self.with_world(|_, world| world.cheat_heal());
    }
    /// Singleplayer's own edit of the open window's slots, kept in what it shows.
    pub fn edit_local_window(
        &mut self,
        edit: impl FnMut(&mut Option<crate::inventory::ItemStack>),
    ) {
        self.inventory.edit_window(edit);
        self.with_world(|session, world| world.store_window(&session.inventory));
    }
    /// Native singleplayer: the player's fallDistance and air, which the save keeps.
    pub fn set_falling(&mut self, fall_distance: f32, air: i16) {
        if let Some(world) = &mut self.local {
            (world.player.fall_distance, world.player.air) = (fall_distance, air);
        }
    }
    /// Native singleplayer: the fallDistance, air and motion the save had.
    pub fn saved_movement(&self) -> Option<(f32, i16, DVec3)> {
        let player = &self.local.as_ref()?.player;
        Some((player.fall_distance, player.air, player.motion))
    }
    /// Native singleplayer: the player's ySize, how far its posY dips.
    pub fn set_eye_dip(&mut self, y_size: f32) {
        if let Some(world) = &mut self.local {
            world.y_size = y_size;
        }
    }
    /// Damage the movement code found in native singleplayer: drowning (false) and falls
    /// (true), applied in the world's next tick.
    pub fn hurt_local(&mut self, harm: &[(i32, bool)]) {
        if let Some(world) = &mut self.local {
            for &(amount, fall) in harm {
                world.queue_movement_damage(amount, fall);
            }
        }
    }

    /// Native singleplayer: what the movement code found the player's moving and jumping to
    /// cost (EntityPlayer.addExhaustion of Beta 1.8), and whether it has them sprinting.
    pub fn exert_local(&mut self, exhaustion: f32, sprinting: bool) {
        if let Some(world) = &mut self.local {
            world.player.sprinting = sprinting;
            if exhaustion > 0. {
                world.exhaust(exhaustion);
            }
        }
    }

    /// Native singleplayer, in a world with hunger: FoodStats' level and saturation.
    pub fn food(&self) -> Option<(i32, f32)> {
        let world = self.local.as_ref()?;
        let food = world.player.food;
        world
            .rules
            .mechanics
            .hunger
            .then_some((food.level, food.saturation))
    }

    /// Native singleplayer: the potion effects on the player. A server's world has none.
    pub fn effects(&self) -> Option<&crate::gameplay::effects::Effects> {
        self.local.as_ref().map(|world| &world.player.effects)
    }

    /// Native singleplayer, in a world with experience: the player's level, and how far to the
    /// next.
    pub fn experience(&self) -> Option<(i32, f32)> {
        let world = self.local.as_ref()?;
        let own = world.player.experience;
        (world.rules.mechanics.experience).then_some((own.level, own.progress))
    }

    /// Native singleplayer: the click on the enchantment table's `row`th offer.
    pub fn enchant(&mut self, row: usize) {
        self.with_world(|session, world| world.enchant(row, &mut session.inventory));
    }

    /// Native singleplayer: the item the use button is held on (EntityPlayer.isUsingItem of
    /// Beta 1.8), and for how many ticks.
    pub fn using_item(&self) -> Option<crate::world_save::ItemUse> {
        self.local.as_ref()?.player.using
    }

    /// `using_item` as it is drawn at `now`, between the world's ticks.
    pub fn shown_item_use(&self, now: Instant) -> Option<crate::item_use::Shown> {
        let to_come = self.next_tick.saturating_duration_since(now).as_secs_f32();
        self.using_item().map(|item| crate::item_use::Shown {
            item,
            partial: (1. - to_come / 0.05).clamp(0., 1.),
        })
    }

    /// Native singleplayer: the use button was let go with an item in use
    /// (PlayerController.onStoppedUsingItem of Beta 1.8).
    pub fn stop_using_item(&mut self) {
        if self.using_item().is_none() {
            return;
        }
        self.with_world(|session, world| world.stop_using(&mut session.inventory));
    }

    /// Native singleplayer: whether a hit has ended the player's sprint since this was last
    /// asked.
    pub fn take_sprint_ended(&mut self) -> bool {
        (self.local.as_mut()).is_some_and(|world| std::mem::take(&mut world.player.sprint_ended))
    }

    /// PlayerControllerSP: digging and using blocks act on the world at once.
    pub(super) fn interact_local(&mut self, command: crate::interactions::Command) {
        use crate::interactions::Command;
        self.with_world(|session, world| {
            // Release 1.6.4's PlayerControllerMP in Creative: the stack in the hand is put
            // back as it was after it is used, so nothing is used up or worn.
            let index = 36 + usize::from(session.inventory.selected);
            let held = session.inventory.slots[index].filter(|_| world.creative);
            match command {
                Command::Dig { status, hit } => {
                    if let Some(broken) = world.dig(status, hit, &mut session.inventory)
                        && session.changes.len() < 4096
                    {
                        session.changes.push((hit.pos, broken, (0, 0)));
                    }
                }
                Command::Use(Some(hit)) => world.place(hit, &mut session.inventory),
                // Minecraft.clickMouse(1) at air: sendUseItem.
                Command::Use(None) => world.use_item(&mut session.inventory),
                // At an entity: PlayerController.interactWithEntity, then sendUseItem too.
                Command::Entity { id, attack: false } => {
                    world.use_on_entity(id, &mut session.inventory);
                    world.use_item(&mut session.inventory);
                }
                Command::Entity { id, attack: true } => {
                    world.attack_entity(id, &mut session.inventory)
                }
                Command::Hit(_) | Command::Mining(_) | Command::Release | Command::Pat => {}
            }
            if held.is_some() {
                session.inventory.slots[index] = held;
            }
        });
    }

    /// Release 1.6.4's game mode in native singleplayer: Creative or Survival.
    pub fn set_creative(&mut self, creative: bool) {
        if let Some(world) = &mut self.local {
            world.set_creative(creative);
        }
    }

    /// The benchmark's scene of lamps about the player, in the world as it is: the session
    /// holds its terrain between ticks.
    pub fn build_benchmark_lights(&mut self) {
        let placed = self.with_world(|_, world| world.build_benchmark_lights());
        println!(
            "Benchmark: {} blocks of the scene of lamps placed.",
            placed.unwrap_or(0)
        );
    }

    /// World.saveWorld(true) when leaving a singleplayer world.
    pub fn save_local(&mut self) -> Result<()> {
        let slots = self.inventory.slots;
        self.with_world(|_, world| {
            world.player.slots = slots;
            world.save(true)
        })
        .unwrap_or(Ok(()))
    }
}

/// What the End's own show besides where they are: a dragon's trail, its parts, its death and
/// what heals it, and how far a crystal has turned.
fn mirror_end(
    store: &mut crate::entities::Entities,
    world: &LocalWorld,
    id: i32,
    entity: &crate::world_entities::Entity,
) {
    use crate::{world_end::Thing, world_entities::Kind};
    let Some(e) = store.tracked.get_mut(&id) else {
        return;
    };
    match &entity.kind {
        Kind::End(Thing::Dragon(dragon)) => {
            let crystal = (dragon.crystal).and_then(|crystal| world.entities.get(&crystal));
            let look = crate::mob_animation::DragonLook {
                parts: std::array::from_fn(|part| dragon.part_box(part)),
                health: dragon.health.max(0),
                ticks: dragon.ticks,
                dying: dragon.dying,
                crystal: crystal.and_then(|crystal| match crystal.kind {
                    Kind::End(Thing::Crystal(spin)) => Some((crystal.position, spin)),
                    _ => None,
                }),
            };
            e.mob_animation.mirror_dragon(
                &dragon.remembered(),
                (dragon.previous_beat, dragon.beat),
                look,
            );
            e.set_hurt(dragon.hurt_time.clamp(0, 255) as u8);
        }
        Kind::End(Thing::Crystal(spin)) => e.spin = *spin,
        _ => {}
    }
}

/// The local world's entities into the entity store as its last tick left them, each drawn
/// between its last two ticks: burning, where it is and how it is posed, and what it rides.
pub(crate) fn mirror_entities(store: &mut crate::entities::Entities, world: &LocalWorld, ticked: Instant) {
    for (&id, entity) in &world.entities {
        let at = (entity.previous, entity.position);
        if let crate::world_entities::Kind::Arrow(a) = &entity.kind {
            let yaw = (a.previous_yaw.to_radians(), entity.yaw.to_radians());
            let pitch = (a.previous_pitch.to_radians(), entity.pitch.to_radians());
            store.mirror(id, entity.shown(), at, yaw.1, ticked);
            store.aim(id, yaw, pitch);
            continue;
        }
        if let crate::world_entities::Kind::End(_) = &entity.kind {
            store.mirror(id, entity.shown(), at, entity.yaw.to_radians(), ticked);
            mirror_end(store, world, id, entity);
            continue;
        }
        let Some(l) = entity.living() else {
            // A painting faces its wall, as the multiplayer spawn turns it.
            let turned = matches!(
                entity.kind,
                crate::world_entities::Kind::Painting { .. }
                    | crate::world_entities::Kind::Boat(_)
                    | crate::world_entities::Kind::Minecart(_)
            );
            let yaw = if turned {
                entity.yaw.to_radians()
            } else {
                entity.yaw
            };
            store.mirror(id, entity.shown(), at, yaw, ticked);
            let rock = match &entity.kind {
                crate::world_entities::Kind::Boat(b) => (b.since_hit, b.damage, b.rock),
                crate::world_entities::Kind::Minecart(m) => (m.since_hit, m.damage, m.rock),
                // An orb's picture and the turn of its colours (`experience_orb`).
                crate::world_entities::Kind::Orb { value, color, .. } => {
                    (crate::local_world::experience::picture(*value), *color, 1)
                }
                _ => (0, 0, 1),
            };
            if let Some(e) = store.tracked.get_mut(&id) {
                e.rock = rock;
                // A dropped item's stack, where it has more to show than its kind says.
                if let crate::world_entities::Kind::Item { stack, .. } = entity.kind {
                    e.equipment[0] = Some(stack).filter(|s| !s.enchants.is_empty());
                }
            }
            continue;
        };
        store.mirror(id, entity.shown(), at, entity.yaw.to_radians(), ticked);
        let pair = |a: f32, b: f32| (a.to_radians(), b.to_radians());
        store.pose(
            id,
            crate::entities::LivingPose {
                yaw: pair(l.previous_yaw, entity.yaw),
                pitch: pair(l.previous_pitch, entity.pitch),
                body_yaw: pair(l.previous_body_yaw, l.body_yaw),
                limb_phase: (l.previous_limb_phase, l.limb_phase),
                limb_amount: (l.previous_limb_amount, l.limb_amount),
                hurt: l.hurt_time.clamp(0, 255) as u8,
                death: (l.health <= 0).then_some(l.death_time.clamp(0, 255) as u8),
                flags: l.flags,
                health: l.health.clamp(0, 255) as u8,
                squish: (l.previous_squish, l.squish),
                squid: [l.squid.tentacle, l.squid.pitch, l.squid.roll],
                fuse: l.fuse,
                wolf: l.wolf_pose(),
                powered: l.powered,
            },
        );
        if l.species.late()
            && let Some(e) = store.tracked.get_mut(&id)
        {
            e.metadata.extend(l.late_bytes());
        }
    }
    // Entity.isBurning, which DataWatcher 0's first bit carries in multiplayer: set once the
    // entity is in the store, so a new one burns from the first frame it is drawn.
    for (&id, entity) in &world.entities {
        if let Some(e) = store.tracked.get_mut(&id) {
            let flags = e.metadata.entry(0).or_default();
            *flags = (*flags & !1) | u8::from(entity.burning());
            // An animal not yet grown is drawn as one; 2 has its legs go as Release 1.0's.
            if entity.living().is_some_and(|l| l.young()) {
                e.metadata.insert(12, 2);
            } else if entity.living().is_some() {
                e.metadata.remove(&12);
            }
        }
    }
    // Riders sit on their mounts, the player too.
    for (&id, entity) in &world.entities {
        if let Some(e) = store.tracked.get_mut(&id) {
            e.riding = entity.riding;
        }
    }
}
