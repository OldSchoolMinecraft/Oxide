//! World.updateEntities: adding entities and ticking them, riders and seats, falling blocks, mobs,
//! lightning bolts, TNT and explosions.

use super::*;

impl LocalWorld {
    /// World.entityJoinedWorld: an entity joins only in a loaded chunk.
    pub(crate) fn add_entity(&mut self, entity: Entity) -> Option<i32> {
        let loaded = self
            .terrain
            .chunks
            .contains_key(&chunk_of(entity.position.floor().as_ivec3()));
        loaded.then(|| {
            self.join(entity);
            self.next_entity - 1
        })
    }

    /// The end of World.loadedEntityList.
    pub(super) fn join(&mut self, entity: Entity) {
        if matches!(entity.kind, Kind::Boat(_)) {
            self.boat_ids = None;
        }
        self.entities.insert(self.next_entity, entity);
        self.next_entity += 1;
    }

    pub(super) fn seed_entity(&mut self) -> u64 {
        self.entity_seeds.long() as u64
    }

    /// The EntityItem constructor with this world's Math.random and a new Entity.rand.
    pub(super) fn new_item(
        &mut self,
        at: DVec3,
        stack: ItemStack,
        motion: Option<DVec3>,
        delay: i32,
    ) -> Option<i32> {
        let seed = self.seed_entity();
        let item = Entity::item(at, stack, motion, delay, &mut self.math, seed);
        self.add_entity(item)
    }

    /// World.updateEntities: every entity in the order it joined, those joining meanwhile
    /// included, each with the chunks 32 blocks around it loaded; the player in its place.
    #[cfg(test)]
    pub(super) fn update_entities(&mut self) {
        let from = self.begin_entities();
        self.update_some_entities(from, None);
    }

    /// What comes before any entity's update, and where those begin.
    pub(super) fn begin_entities(&mut self) -> EntityCursor {
        self.update_bolts();
        self.loaded_areas.clear();
        self.boat_ids = Some(
            self.entities
                .iter()
                .filter(|(_, e)| matches!(e.kind, Kind::Boat(_)))
                .map(|(&id, _)| id)
                .collect(),
        );
        EntityCursor {
            next: i32::MIN,
            updated: (i32::MIN, i32::MIN),
        }
    }

    /// Updates the entities from `from` on in their order until it is `until`, and tells where
    /// to go on, if any are left.
    pub(super) fn update_some_entities(
        &mut self,
        from: EntityCursor,
        until: Option<Instant>,
    ) -> Option<EntityCursor> {
        /// The clock is looked at after this many.
        const LOOK: usize = 8;
        let EntityCursor {
            next: mut cursor,
            mut updated,
        } = from;
        for count in 1.. {
            if count % LOOK == 0 && until.is_some_and(|until| Instant::now() >= until) {
                return Some(EntityCursor {
                    next: cursor,
                    updated,
                });
            }
            let next = self.entities.range(cursor..).next().map(|(&id, _)| id);
            let player = self
                .players()
                .map(|p| (p.order, p.id))
                .filter(|&turn| turn > updated)
                .min();
            if let Some(turn) = player
                && next.is_none_or(|id| id >= turn.0)
            {
                // Its pickups may take the entity that was next.
                updated = turn;
                self.as_player(turn.1, |w| {
                    if !w.rides(w.me()) {
                        w.update_player();
                    }
                });
                continue;
            }
            let Some(id) = next else {
                break;
            };
            cursor = id + 1;
            if !self.rides(Target::Entity(id)) {
                self.update_entity(id);
            }
        }
        self.boat_ids = None;
        None
    }

    /// World.updateEntities: a rider waits for its mount's update, unless the mount is dead
    /// or carries something else, which leaves both on their own.
    fn rides(&mut self, who: Target) -> bool {
        let riding = match who {
            Target::Player(id) => self.someone(id).and_then(|p| p.vehicle),
            Target::Entity(id) => self.entities[&id].riding,
        };
        let Some(v) = riding else {
            return false;
        };
        if let Some(vehicle) = self.entities.get_mut(&v) {
            if !vehicle.dead && vehicle.rider == Some(who) {
                return true;
            }
            vehicle.rider = None;
        }
        self.unseat(who);
        false
    }

    /// The rider's Entity.ridingEntity cleared.
    pub(super) fn unseat(&mut self, who: Target) {
        match who {
            Target::Player(id) => {
                self.as_player(id, |w| w.vehicle = None);
            }
            Target::Entity(id) => {
                if let Some(e) = self.entities.get_mut(&id) {
                    e.riding = None;
                }
            }
        }
    }

    /// Entity.updateRiderPosition and the rider's getYOffset: on the mount's back.
    pub(super) fn position_rider(&mut self, v: i32, who: Target) {
        let Some(vehicle) = self.entities.get(&v) else {
            return;
        };
        let mut at = vehicle.position + DVec3::Y * vehicle.mounted_offset();
        // EntityBoat.updateRiderPosition: 0.4 forward.
        if matches!(vehicle.kind, Kind::Boat(_)) {
            let yaw = f64::from(vehicle.yaw) * std::f64::consts::PI / 180.;
            at += DVec3::new(yaw.cos() * 0.4, 0., yaw.sin() * 0.4);
        }
        match who {
            Target::Player(id) => {
                let y_offset = f64::from(1.62_f32);
                let feet = at + DVec3::Y * (f64::from(1.62_f32 - 0.5) - y_offset);
                self.as_player(id, |w| w.player.feet = feet);
            }
            Target::Entity(id) => {
                if let Some(e) = self.entities.get_mut(&id) {
                    e.position = at;
                }
            }
        }
    }

    /// World.updateEntityWithOptionalForce, after the mount's own update: its rider's.
    fn update_rider(&mut self, id: i32) {
        let Some(rider) = self.entities[&id].rider else {
            return;
        };
        let on = match rider {
            Target::Player(p) => self
                .someone_present(p)
                .is_some_and(|p| p.vehicle == Some(id) && !p.gone()),
            Target::Entity(r) => self
                .entities
                .get(&r)
                .is_some_and(|e| !e.dead && e.riding == Some(id)),
        };
        if !on {
            self.entities.get_mut(&id).expect("updated").rider = None;
            self.unseat(rider);
            return;
        }
        match rider {
            Target::Player(p) => {
                self.as_player(p, Self::update_player);
            }
            Target::Entity(r) => self.update_entity(r),
        }
    }

    /// World.updateEntityWithOptionalForce's check: the chunks 32 blocks around `p` are all
    /// loaded. An area found loaded stays so for the rest of the pass.
    fn loaded_around(&mut self, p: IVec3) -> bool {
        let around = IVec3::new(32, 0, 32);
        let area = (chunk_of(p - around), chunk_of(p + around));
        if !self.simulated(area.0) || !self.simulated(area.1) {
            return false;
        }
        if self.loaded_areas.contains(&area) {
            return true;
        }
        let (low, high) = area;
        let loaded = (low.0..=high.0)
            .all(|x| (low.1..=high.1).all(|z| self.terrain.chunks.contains_key(&(x, z))));
        if loaded && self.loaded_areas.len() < 64 {
            self.loaded_areas.push(area);
        }
        loaded
    }

    fn update_entity(&mut self, id: i32) {
        let entity = self.entities.get_mut(&id).expect("listed");
        let p = entity.position.floor().as_ivec3();
        entity.previous = entity.position;
        let (mount, dead) = (entity.riding, entity.dead);
        let tick: fn(&mut Self, i32) = match entity.kind {
            Kind::Item { .. } => Self::tick_item,
            Kind::Falling { .. } => Self::tick_falling,
            Kind::Tnt { .. } => Self::tick_tnt,
            Kind::Mob(_) => Self::tick_mob,
            Kind::Arrow(_) => Self::tick_arrow,
            Kind::Thrown { .. } => Self::tick_thrown,
            Kind::Fireball { .. } => Self::tick_fireball,
            Kind::Painting { .. } => Self::tick_painting,
            Kind::Boat(_) => Self::tick_boat,
            Kind::Minecart(_) => Self::tick_minecart,
            Kind::Fish { .. } => Self::tick_hook,
        };
        // Arrows, snowballs, eggs and fireballs move without Entity.moveEntity, and
        // paintings don't move, so they press nothing.
        let flies = matches!(
            entity.kind,
            Kind::Arrow(_) | Kind::Thrown { .. } | Kind::Fireball { .. } | Kind::Painting { .. }
        );
        let loaded = self.loaded_around(p);
        let gone = mount.is_some_and(|v| self.entities.get(&v).is_none_or(|v| v.dead));
        if !dead && loaded && gone {
            // Entity.updateRidden: off a dead mount, without an update this tick.
            self.unseat(Target::Entity(id));
        } else if !dead && loaded {
            if mount.is_some() {
                let entity = self.entities.get_mut(&id).expect("listed");
                entity.motion.velocity = DVec3::ZERO;
            }
            tick(self, id);
            if let Some(v) = self.entities[&id].riding {
                self.position_rider(v, Target::Entity(id));
            }
            let entity = &self.entities[&id];
            let mut at = entity.position;
            if !entity.dead && !flies {
                let inside = entity.bounds().inflate(DVec3::splat(-0.001));
                self.press_plates(inside);
                at = self.entities[&id].position;
            }
            // Chunk.hasEntities: chunks with entities save as time passes; the chunk it left
            // too, so it doesn't keep a copy on disk.
            let (from, to) = (chunk_of(p), chunk_of(at.floor().as_ivec3()));
            self.occupied.insert(from);
            if to != from {
                self.occupied.insert(to);
            }
        }
        let entity = &self.entities[&id];
        let mut dead = entity.dead;
        if loaded && entity.rider.is_some() {
            self.update_rider(id);
            dead = self.entities[&id].dead;
        }
        if dead {
            let gone = self.entities.remove(&id);
            self.gone.push((id, None));
            // EntityPlayer.fishEntity keeps a hook that went by itself.
            let angler = self.players().find(|p| p.hook == Some(id)).map(|p| p.id);
            if let Some(angler) = angler {
                self.as_player(angler, |w| w.hook_left = gone);
            }
        }
    }

    /// Entity.doBlockCollisions: BlockPressurePlate.onEntityCollidedWithBlock checks a plate
    /// that isn't down already.
    pub(super) fn press_plates(&mut self, inside: BoundingBox) {
        let cells: Vec<IVec3> = crate::movement_environment::blocks(inside).collect();
        for p in cells {
            let (id, meta) = self.terrain.block_state(p);
            if matches!(id, block::STONE_PRESSURE_PLATE | block::WOOD_PRESSURE_PLATE) && meta != 1 {
                self.blocks(|b| b.plate_check(p, id));
            }
            // BlockDetectorRail.onEntityCollidedWithBlock.
            if id == block::DETECTOR_RAIL && meta & 8 == 0 {
                self.blocks(|b| b.detector_check(p));
            }
        }
    }

    /// The boats around a falling or dropped entity's next move, solid to it.
    fn boats_near(&self, entity: &Entity) -> Vec<BoundingBox> {
        let area = entity
            .bounds()
            .expand(entity.motion.velocity)
            .inflate(DVec3::ONE);
        crate::world_mobs::Surroundings::vehicles(self, area)
    }

    /// EntityItem.onUpdate, with Entity.isWet's rain known between the move and the burning.
    fn tick_item(&mut self, id: i32) {
        let mut item = self.entities.remove(&id).expect("ticked by ID");
        let boats = self.boats_near(&item);
        let (in_water, fizz) = item.tick_item(&self.terrain, &boats);
        if let Some(pitch) = fizz {
            let sound = crate::sound_rules::Sound::new("random.fizz", 0.4, pitch, item.position);
            self.sound(sound);
        }
        let at = item.position.floor().as_ivec3();
        let wet = in_water || self.blocks(|b| b.rained_on(at));
        if let Some(pitch) = item.finish_item(&self.terrain, wet) {
            let sound = crate::sound_rules::Sound::new("random.fizz", 0.7, pitch, item.position);
            self.sound(sound);
        }
        let moved = item.previous.floor() != item.position.floor();
        let check = matches!(item.kind, Kind::Item { age, .. } if age % 25 == 0);
        self.entities.insert(id, item);
        if moved || check {
            self.merge_items(id);
        }
    }

    /// Oxide merges dropped items, which Beta doesn't, as later releases' EntityItem does:
    /// every 25 ticks and on entering another block, an item joins the items of its kind that
    /// touch its box widened by half a block, while together they fit in one stack.
    fn merge_items(&mut self, id: i32) {
        let item = &self.entities[&id];
        let Kind::Item { stack, .. } = item.kind else {
            return;
        };
        if item.dead || crate::registry::max_stack(stack.id) <= 1 {
            return;
        }
        let area = item.bounds().inflate(DVec3::new(0.5, 0., 0.5));
        // Only the dropped items beside it are asked, in ID order.
        let mut near = Vec::new();
        self.entities.dropped_near(area, &mut near);
        near.retain(|&other| {
            self.entities.get(&other).is_some_and(|e| {
                other != id
                    && !e.dead
                    && matches!(e.kind, Kind::Item { stack: s, .. }
                        if s.id == stack.id && s.damage == stack.damage)
                    && e.bounds().intersects(area)
            })
        });
        for other in near {
            if self.combine_items(id, other) == Some(id) {
                break;
            }
        }
    }

    /// The smaller item goes into the larger, or the ticked one into the other when they are
    /// equal, keeping the longer pickup delay and the younger age. Returns the one that went:
    /// the ticked item dies for its update to remove it, and the other is removed now.
    fn combine_items(&mut self, id: i32, other: i32) -> Option<i32> {
        let parts = |e: &Entity| match e.kind {
            Kind::Item {
                stack, age, delay, ..
            } => Some((stack, age, delay)),
            _ => None,
        };
        let (mine, theirs) = (parts(&self.entities[&id])?, parts(&self.entities[&other])?);
        let (into, from, (gone, age, delay)) = if theirs.0.count < mine.0.count {
            (id, other, theirs)
        } else {
            (other, id, mine)
        };
        let Kind::Item {
            stack: kept,
            age: kept_age,
            delay: kept_delay,
            ..
        } = &mut self.entities.get_mut(&into)?.kind
        else {
            return None;
        };
        if u16::from(kept.count) + u16::from(gone.count)
            > u16::from(crate::registry::max_stack(kept.id))
        {
            return None;
        }
        kept.count += gone.count;
        *kept_age = (*kept_age).min(age);
        *kept_delay = (*kept_delay).max(delay);
        if from == id {
            self.entities.get_mut(&id)?.dead = true;
        } else {
            self.entities.remove(&from);
            self.gone.push((from, None));
        }
        Some(from)
    }

    /// World.spawnParticle: RenderGlobal shows it within 16 blocks of a player's eyes.
    pub(super) fn particle(
        &mut self,
        kind: crate::ambient_particles::Spawned,
        at: DVec3,
        velocity: DVec3,
    ) {
        let near = |p: Someone| at.distance_squared(p.eyes()) <= 16. * 16.;
        if self.particles.len() < 4000 && self.present().any(near) {
            self.particles.push((kind, at, velocity));
        }
    }

    pub(super) fn sound(&mut self, sound: crate::sound_rules::Sound) {
        if self.sounds.len() < 256 {
            self.sounds.push(sound);
        }
    }

    /// EntityFallingSand.onUpdate: fall, clear the block it came from, and on landing become
    /// the block again where that is allowed, or drop as an item. After 100 ticks in the air
    /// it drops too.
    fn tick_falling(&mut self, id: i32) {
        let entity = self.entities.get_mut(&id).expect("ticked by ID");
        entity.previous = entity.position;
        let Kind::Falling { block, time } = &mut entity.kind else {
            return;
        };
        let block = *block;
        if block == block::AIR {
            entity.dead = true;
            return;
        }
        *time += 1;
        let time = *time;
        let boats = self.boats_near(&self.entities[&id]);
        let entity = self.entities.get_mut(&id).expect("ticked by ID");
        entity
            .motion
            .tick_among(&mut entity.position, &self.terrain, true, &boats);
        let (at, landed) = (entity.position, entity.motion.grounded);
        let cell = at.floor().as_ivec3();
        if self.terrain.block(cell) == block {
            self.blocks(|b| b.set_notify(cell, block::AIR));
        }
        let drop = if landed {
            // World.canBlockBePlacedAt: only into air, fluid, fire or a snow layer.
            let free = matches!(
                self.terrain.block(cell),
                block::AIR | block::WATER_MOVING..=block::LAVA_STILL | block::FIRE | block::SNOW
            );
            let below = self.terrain.block(cell - IVec3::Y);
            !(free
                && !block_update::can_fall_below(below)
                && self.blocks(|b| {
                    let placed = b.set(cell, block);
                    if placed {
                        b.notify_neighbours(cell, block);
                    }
                    placed
                }))
        } else {
            time > 100
        };
        if landed || drop {
            self.entities.get_mut(&id).expect("ticked by ID").dead = true;
        }
        if drop {
            // Entity.dropItem: one of the block, where the entity is.
            let stack = ItemStack {
                id: block.into(),
                count: 1,
                damage: 0,
            };
            self.new_item(at, stack, None, 10);
        }
    }

    /// EntityLiving.onUpdate for a mob, then what it stepped on (Block.onEntityWalking) and
    /// the pushing at the end of its onLivingUpdate.
    fn tick_mob(&mut self, id: i32) {
        let mut mob = self.entities.remove(&id).expect("ticked by ID");
        self.ticking = mob.living().map(|l| (id, l.species));
        let walked = mob.tick_mob(id, self);
        self.ticking = None;
        let (bounds, position, riding) = (mob.bounds(), mob.position, mob.riding);
        let bodiless = mob
            .living()
            .and_then(|l| l.species.modded())
            .is_some_and(|kind| !kind.body);
        self.entities.insert(id, mob);
        // A mod's creature without a body pushes nothing and is pushed by nothing.
        if bodiless {
            return;
        }
        if let Some((id, p)) = walked.0 {
            match id {
                // BlockFarmland.onEntityWalking: trampled one time in four.
                block::FARMLAND if self.random.int(4) == 0 => {
                    self.set_block(p, block::DIRT, 0);
                }
                block::REDSTONE_ORE | block::REDSTONE_ORE_LIT => self.light_redstone_ore(p),
                _ => {}
            }
        }
        let reach = bounds.inflate(DVec3::new(f64::from(0.2_f32), 0., f64::from(0.2_f32)));
        let mut total = DVec3::ZERO;
        let mut riding = riding;
        let mut boarded = None;
        // The carts, mobs and boats it touches, in ID order: only the solid entities near it
        // are asked, not every arrow and dropped item in the world.
        let mut touching = std::mem::take(&mut self.touching);
        self.entities.solid_near(reach, &mut touching);
        for &other in &touching {
            let touched = |entity: &Entity| {
                other != id
                    && !entity.dead
                    && entity.rider != Some(Target::Entity(id))
                    && match entity.kind {
                        Kind::Minecart(_) => true,
                        Kind::Mob(_) | Kind::Boat(_) => riding != Some(other),
                        _ => false,
                    }
                    && entity.bounds().intersects(reach)
            };
            let Some(entity) = self.entities.get_mut_if(other, touched) else {
                continue;
            };
            if matches!(entity.kind, Kind::Minecart(_)) {
                let v = entity.motion.velocity;
                if minecarts::cart_type(entity) == 0
                    && v.x * v.x + v.z * v.z > 0.01
                    && entity.rider.is_none()
                    && riding.is_none()
                {
                    entity.rider = Some(Target::Entity(id));
                    riding = Some(other);
                    boarded = Some(other);
                }
                if let Some(push) = minecarts::cart_apart(entity.position, position) {
                    entity.motion.velocity -= push;
                    total += push / 4.;
                }
                continue;
            }
            let push = collision_push(position, entity.position);
            entity.motion.velocity -= push;
            total += push;
        }
        self.touching = touching;
        let mut last = i32::MIN;
        while let Some(player) = self.next_present(last, |p| {
            !p.gone() && p.vehicle != Some(id) && p.bounds().intersects(reach)
        }) {
            last = player;
            self.as_player(player, |w| {
                let push = collision_push(position, w.player.feet);
                // A guest's own client finds this push itself.
                if player == HOST {
                    w.push -= push;
                }
                total += push;
            });
        }
        if let Some(mob) = self.entities.get_mut(&id) {
            mob.motion.velocity += total;
            if boarded.is_some() {
                mob.riding = boarded;
            }
        }
    }

    /// EntityLightningBolt.onUpdate for each bolt, first in World.updateEntities: it flashes
    /// again up to `left` times, a random 0 to 9 ticks apart, each time setting fire where it
    /// struck; while lit it strikes everything 3 blocks around it and up to 9 above. The
    /// thunder and the bolt's look are the session's.
    fn update_bolts(&mut self) {
        for mut bolt in std::mem::take(&mut self.bolts) {
            bolt.flash -= 1;
            if bolt.flash < 0 {
                if bolt.left == 0 {
                    continue;
                }
                if bolt.flash < -(bolt.rand.int(10) as i32) {
                    bolt.left -= 1;
                    bolt.flash = 1;
                    bolt.rand.long();
                    let at = bolt.at;
                    self.blocks(|b| b.reflash(at));
                }
            }
            if bolt.flash >= 0 {
                self.strike_entities(bolt.at.as_dvec3());
            }
            self.bolts.push(bolt);
        }
    }

    /// Entity.onStruckByLightning for everything in a bolt's box: hurt by 5 as fire (not what
    /// fire can't hurt) and set burning, unless it was already. EntityPig: a zombie pigman in
    /// its place instead; EntityCreeper: powered as well.
    pub(super) fn strike_entities(&mut self, at: DVec3) {
        use crate::world_mobs::{Species, new_mob};
        let bb = BoundingBox {
            min: at - DVec3::splat(3.),
            max: at + DVec3::new(3., 9., 3.),
        };
        let struck: Vec<i32> = self
            .entities
            .iter()
            .filter(|(_, e)| !e.dead && e.bounds().intersects(bb))
            .map(|(&id, _)| id)
            .collect();
        for id in struck {
            let Some(mut entity) = self.entities.remove(&id) else {
                continue;
            };
            match entity.living().map(|l| l.species) {
                Some(Species::Pig) => {
                    let seed = self.seed_entity();
                    let mut pigman = new_mob(Species::PigZombie, entity.position, seed, self);
                    (pigman.yaw, pigman.pitch) = (entity.yaw, entity.pitch);
                    entity.dead = true;
                    self.entities.insert(id, entity);
                    self.add_entity(pigman);
                    continue;
                }
                Some(species) => {
                    if !species.fireproof() {
                        entity.attack_mob(None, 5, self);
                    }
                    if species == Species::Creeper {
                        entity.living_mut().powered = true;
                    }
                }
                None if matches!(entity.kind, Kind::Painting { .. }) => {
                    self.drop_painting(&mut entity);
                }
                None if matches!(entity.kind, Kind::Boat(_) | Kind::Minecart(_)) => {
                    self.hurt_vehicle(id, &mut entity, 5);
                }
                None => entity.hurt(5),
            }
            entity.fire += 1;
            if entity.fire == 0 {
                entity.fire = 300;
            }
            self.entities.insert(id, entity);
        }
        let mut last = i32::MIN;
        while let Some(player) = self.next_present(last, |p| p.bounds().intersects(bb)) {
            last = player;
            self.as_player(player, |w| {
                w.attack_by(None, 5, false);
                w.player.fire += 1;
                if w.player.fire == 0 {
                    w.player.fire = 300;
                }
            });
        }
    }

    /// Entity.getLookVec of the player or an entity.
    pub(super) fn look_of(&self, who: Target) -> Option<DVec3> {
        let (yaw, pitch) = match who {
            Target::Player(id) => self.someone(id).map(|p| (p.data.yaw, p.data.pitch))?,
            Target::Entity(id) => self.entities.get(&id).map(|e| (e.yaw, e.pitch))?,
        };
        Some(crate::world_mobs::look(yaw, pitch))
    }

    /// EntityTNTPrimed.onUpdate: once the fuse runs out it is gone and explodes with size 4
    /// (World.createExplosion).
    fn tick_tnt(&mut self, id: i32) {
        let boats = self.boats_near(&self.entities[&id]);
        let entity = self.entities.get_mut(&id).expect("ticked by ID");
        if entity.tick_tnt(&self.terrain, &boats) {
            let at = entity.position;
            self.explode(at, 4., None, false);
        }
    }

    /// An EntityTNTPrimed in the middle of the block.
    pub(super) fn primed(&mut self, p: IVec3) -> Entity {
        let at = DVec3::new(
            f64::from(p.x as f32 + 0.5),
            f64::from(p.y as f32 + 0.5),
            f64::from(p.z as f32 + 0.5),
        );
        let seed = self.seed_entity();
        Entity::tnt(at, &mut self.math, seed)
    }

    /// Explosion.doExplosionA and doExplosionB, not flaming. Rays from 16 by 16 by 16 points on
    /// a cube's surface each carry `size` times 0.7 to 1.3 out in steps of 0.3, worn by each
    /// block's resistance, and take the cells they reach with strength left. Entities within
    /// twice the size are hurt and pushed by how close and how exposed they are. Then each cell
    /// taken drops what it holds three times in ten and becomes air; TNT is lit with a short
    /// fuse.
    pub(crate) fn explode(&mut self, at: DVec3, size: f32, by: Option<Attacker>, flaming: bool) {
        let mut taken = Vec::new();
        let mut seen = std::collections::HashSet::new();
        let edge = |i: i32| f64::from(i as f32 / 15. * 2. - 1.);
        for i in 0..16 {
            for j in 0..16 {
                for k in 0..16 {
                    if ![i, j, k].iter().any(|&v| v == 0 || v == 15) {
                        continue;
                    }
                    let mut d = DVec3::new(edge(i), edge(j), edge(k));
                    d /= (d.x * d.x + d.y * d.y + d.z * d.z).sqrt();
                    let mut power = size * (0.7 + self.random.float() * 0.6);
                    let mut p = at;
                    let step = 0.3_f32;
                    while power > 0. {
                        let cell = p.floor().as_ivec3();
                        let id = self.terrain.block(cell);
                        if id > 0 {
                            power -= (crate::registry::explosion_resistance(id) + 0.3) * step;
                        }
                        if power > 0. && seen.insert(cell) {
                            taken.push(cell);
                        }
                        p += d * f64::from(step);
                        power -= step * 0.75;
                    }
                }
            }
        }
        let reach = f64::from(size * 2.);
        let area = BoundingBox {
            min: (at - DVec3::splat(reach + 1.)).floor(),
            max: (at + DVec3::splat(reach + 1.)).floor(),
        };
        let touches =
            |bb: BoundingBox| (0..3).all(|a| bb.max[a] > area.min[a] && bb.min[a] < area.max[a]);
        // Entity.getDistance and the push's direction go through MathHelper.sqrt_double.
        let blast = |terrain: &Terrain, centre: DVec3, bb: BoundingBox| {
            let offset = centre - at;
            let distance = f64::from(offset.length() as f32);
            let near = distance / reach;
            if near > 1. {
                return None;
            }
            let impact = (1. - near) * f64::from(exposure(terrain, at, bb));
            let damage = ((impact * impact + impact) / 2. * 8. * reach + 1.) as i32;
            Some((damage, offset / distance * impact))
        };
        let ids: Vec<i32> = self.entities.keys().copied().collect();
        for id in ids {
            let entity = &self.entities[&id];
            if !touches(entity.bounds()) {
                continue;
            }
            if let Some((damage, push)) = blast(&self.terrain, entity.position, entity.bounds()) {
                let mut entity = self.entities.remove(&id).expect("listed");
                if matches!(entity.kind, Kind::Mob(_)) {
                    entity.attack_mob(by, damage, self);
                } else if matches!(entity.kind, Kind::Painting { .. }) {
                    self.drop_painting(&mut entity);
                } else if matches!(entity.kind, Kind::Boat(_) | Kind::Minecart(_)) {
                    self.hurt_vehicle(id, &mut entity, damage);
                } else {
                    entity.hurt(damage);
                }
                entity.motion.velocity += push;
                self.entities.insert(id, entity);
            }
        }
        let mut last = i32::MIN;
        while let Some(player) = self.next_present(last, |p| !p.gone() && touches(p.bounds())) {
            last = player;
            self.as_player(player, |w| {
                if let Some((damage, push)) = blast(&w.terrain, w.eyes(), w.player_box()) {
                    // Only a creeper passes itself as the exploder: an EntityMob.
                    w.attack_by(by, damage, by.is_some());
                    w.push += push;
                }
            });
        }
        let pitch = (1. + (self.random.float() - self.random.float()) * 0.2) * 0.7;
        self.sound(crate::sound_rules::Sound::new(
            "random.explode",
            4.,
            pitch,
            at,
        ));
        let taken = hash_set_order(taken);
        for &p in taken.iter().rev() {
            // The explode and smoke particles' places and speeds.
            for _ in 0..5 {
                self.random.float();
            }
            let (id, meta) = self.terrain.block_state(p);
            if id == block::AIR {
                continue;
            }
            self.blocks(|b| b.drop_with_chance(p, id, meta, 0.3));
            self.set_block(p, block::AIR, 0);
            // BlockTNT.onBlockDestroyedByExplosion.
            if id == block::TNT {
                let mut tnt = self.primed(p);
                tnt.kind = Kind::Tnt {
                    fuse: self.random.int(20) as i32 + 10,
                };
                self.add_entity(tnt);
            }
        }
        // Explosion.isFlaming: fire on a third of the cleared places over solid ground, with
        // its own Random.
        if flaming {
            let mut random = JavaRandom::new(clock());
            for &p in taken.iter().rev() {
                if self.terrain.block(p) == block::AIR
                    && block_update::opaque(self.terrain.block(p - IVec3::Y))
                    && random.int(3) == 0
                {
                    self.set_block(p, block::FIRE, 0);
                }
            }
        }
        if self.explosions.len() < 64 {
            self.explosions.push((at, size, taken));
        }
    }
}
