//! Arrows, snowballs, eggs and fireballs in flight: what they hit and what happens then.

use super::{life::Source, *};

impl LocalWorld {
    /// Entity.onEntityUpdate for an arrow, snowball or egg: the water's current and splash,
    /// and the void.
    pub(super) fn flight_start(&mut self, entity: &mut Entity) {
        if let Some(splash) = Self::flight_enter(&self.terrain, entity) {
            self.sound(splash);
        }
    }

    /// `flight_start` on the terrain alone, for an entity still in the world's list. Returns
    /// the splash it makes going into water.
    fn flight_enter(terrain: &Terrain, entity: &mut Entity) -> Option<crate::sound_rules::Sound> {
        let (in_water, current) =
            crate::movement_environment::water_current(terrain, entity.bounds());
        entity.motion.velocity += current;
        // 1 + width * 20 bubbles and splashes, five floats each.
        let draws = match entity.kind {
            Kind::Arrow(_) => 11 * 5,
            Kind::Fireball { .. } => 21 * 5,
            _ => 6 * 5,
        };
        let (yaw, pitch, v) = (entity.yaw, entity.pitch, entity.motion.velocity);
        let a = entity.flight_mut().expect("in flight");
        (a.previous_yaw, a.previous_pitch) = (yaw, pitch);
        let mut splash = None;
        if in_water && !a.in_water && !a.first_update {
            let volume =
                ((v.x * v.x * f64::from(0.2_f32) + v.y * v.y + v.z * v.z * f64::from(0.2_f32))
                    .sqrt() as f32
                    * 0.2)
                    .min(1.);
            splash = Some((volume, 1. + (a.rand.float() - a.rand.float()) * 0.4));
            for _ in 0..draws {
                a.rand.float();
            }
        }
        a.in_water = in_water;
        a.first_update = false;
        if in_water {
            entity.fall_distance = 0.;
            entity.fire = 0;
        }
        if entity.position.y < -64. {
            entity.dead = true;
        }
        splash.map(|(volume, pitch)| {
            crate::sound_rules::Sound::new("random.splash", volume, pitch, entity.position)
        })
    }

    /// The nearest entity that canBeCollidedWith (mobs, falling blocks, TNT, fireballs and the
    /// player) a projectile flying from `from` to `to` would hit, its box grown by 0.3; not its
    /// owner in its first 5 ticks (25 for a fireball).
    pub(super) fn projectile_target(
        &self,
        entity: &Entity,
        from: DVec3,
        to: DVec3,
    ) -> Option<Target> {
        let (Kind::Arrow(a)
        | Kind::Thrown { flight: a, .. }
        | Kind::Potion { flight: a, .. }
        | Kind::Fireball { flight: a, .. }
        | Kind::Fish { flight: a, .. }) = &entity.kind
        else {
            return None;
        };
        let (owner, air_ticks) = (a.owner, a.air_ticks);
        let grace = if matches!(entity.kind, Kind::Fireball { .. }) {
            25
        } else {
            5
        };
        let (direction, length) = ((to - from).normalize_or_zero(), (to - from).length());
        let sweep = entity
            .bounds()
            .expand(entity.motion.velocity)
            .inflate(DVec3::ONE);
        let reach = |bb: BoundingBox| {
            crate::targeting::ray_box(from, direction, bb.inflate(DVec3::splat(0.3)), length)
                .map(|(d, _)| d)
        };
        let mut nearest: Option<(Target, f64)> = None;
        let mut consider = |target: Target, d: Option<f64>| {
            if let Some(d) = d
                && nearest.is_none_or(|(_, best)| d < best || best == 0.)
            {
                nearest = Some((target, d));
            }
        };
        // Only the solid entities near its path are asked, in ID order: they are the ones
        // that canBeCollidedWith.
        let mut near = Vec::new();
        self.entities.solid_near(sweep, &mut near);
        for other in near {
            let Some(e) = self.entities.get(&other) else {
                continue;
            };
            let collides = entity_map::solid(&e.kind);
            // A dragon is hit on one of its parts, which have the IDs after its own.
            if let Some(dragon) = e.as_dragon() {
                for part in 0..crate::world_end::PARTS {
                    let bb = dragon.part_box(part);
                    if bb.intersects(sweep) {
                        consider(Target::Entity(other + 1 + part as i32), reach(bb));
                    }
                }
                continue;
            }
            let shooter = owner == Some(Target::Entity(other)) && air_ticks < grace;
            if collides && !e.dead && !shooter && e.bounds().intersects(sweep) {
                consider(Target::Entity(other), reach(e.bounds()));
            }
        }
        let body = self.player_box();
        let shooter = owner == Some(Target::Player) && air_ticks < grace;
        if self.life.death_time <= 20 && !shooter && body.intersects(sweep) {
            consider(Target::Player, reach(body));
        }
        nearest.map(|(target, _)| target)
    }

    /// The end of a projectile's onUpdate: it moves, turns a fifth of the way to where it is
    /// going, slows (more in water) and falls.
    fn flight_end(&mut self, entity: &mut Entity) {
        Self::flight_turn(entity);
        self.flight_bubbles(entity);
        let a = entity.flight_mut().expect("in flight");
        let drag = if a.in_water { 0.8_f32 } else { 0.99 };
        entity.motion.velocity *= f64::from(drag);
        entity.motion.velocity.y -= f64::from(0.03_f32);
    }

    /// A projectile in water leaves four bubbles a quarter of its move behind it.
    pub(super) fn flight_bubbles(&mut self, entity: &mut Entity) {
        let v = entity.motion.velocity;
        if entity.flight_mut().is_some_and(|a| a.in_water) {
            for _ in 0..4 {
                let at = entity.position - v * f64::from(0.25_f32);
                self.particle(crate::ambient_particles::Spawned::Bubble, at, v);
            }
        }
    }

    /// A projectile moves and turns a fifth of the way to where it is going.
    pub(super) fn flight_turn(entity: &mut Entity) {
        entity.position += entity.motion.velocity;
        Self::face_motion(entity);
    }

    /// A projectile turns a fifth of the way to where it is going.
    pub(super) fn face_motion(entity: &mut Entity) {
        let degrees = 180. / f64::from(std::f32::consts::PI);
        let v = entity.motion.velocity;
        let across = f64::from((v.x * v.x + v.z * v.z).sqrt() as f32);
        let mut yaw = (v.x.atan2(v.z) * degrees) as f32;
        let mut pitch = (v.y.atan2(across) * degrees) as f32;
        let a = entity.flight_mut().expect("in flight");
        while pitch - a.previous_pitch < -180. {
            a.previous_pitch -= 360.;
        }
        while pitch - a.previous_pitch >= 180. {
            a.previous_pitch += 360.;
        }
        while yaw - a.previous_yaw < -180. {
            a.previous_yaw -= 360.;
        }
        while yaw - a.previous_yaw >= 180. {
            a.previous_yaw += 360.;
        }
        pitch = a.previous_pitch + (pitch - a.previous_pitch) * 0.2;
        yaw = a.previous_yaw + (yaw - a.previous_yaw) * 0.2;
        (entity.yaw, entity.pitch) = (yaw, pitch);
    }

    /// EntityArrow.onUpdate. Stuck, it waits until its block changes (or 1200 ticks); flying,
    /// it stops at the first block with a collision box or the nearest entity in its way (its
    /// shooter only after 5 ticks), hurting it by 4 or bouncing off; then drag and gravity.
    pub(super) fn tick_arrow(&mut self, id: i32) {
        // Stuck in a block, its whole update happens where it is in the world's list: most
        // of the arrows around skeletons are waiting like this.
        let entity = self.entities.get_mut(&id).expect("ticked by ID");
        let (splash, stuck) = Self::arrow_start(&self.terrain, entity);
        if let Some(splash) = splash {
            self.sound(splash);
        }
        if stuck {
            return;
        }
        let mut entity = self.entities.remove(&id).expect("ticked by ID");
        let v = entity.motion.velocity;
        let a = entity.arrow_mut().expect("an arrow");
        a.air_ticks += 1;
        let owner = a.owner;
        let from = entity.position;
        let mut to = from + v;
        let block_hit = crate::targeting::trace_solid(&self.terrain, from, to);
        if let Some(hit) = &block_hit {
            to = from + (to - from).normalize() * hit.distance;
        }
        let drr = |a: &mut crate::world_entities::Arrow| 1.2 / (a.rand.float() * 0.2 + 0.9);
        if let Some(target) = self.projectile_target(&entity, from, to) {
            // attackEntityFrom(owner, 4): blamed on the shooter, knocked back from it.
            let shooter = owner.and_then(|o| crate::world_mobs::Surroundings::body(self, o));
            let a = entity.arrow_mut().expect("an arrow");
            if let Some(body) = shooter {
                a.owner_at = body.position;
            }
            let by = owner.map(|o| Attacker {
                at: a.owner_at,
                who: Some(o),
            });
            let monster = a.owner_monster;
            // EntityArrow.onUpdate of Beta 1.8, where bows are drawn: twice its speed,
            // rounded up, and a critical arrow's nextInt(damage / 2 + 2) more, or Beta 1.8.1's
            // half as much again and one.
            let damage = match self.rules.mechanics.bow {
                crate::rules::Bow::Instant => 4,
                crate::rules::Bow::Charged => {
                    let mut damage = (f64::from(v.length() as f32) * 2.).ceil() as i32;
                    let strong = crate::rules::CriticalHits::Strong;
                    if a.critical && self.rules.mechanics.critical_hits == strong {
                        damage = damage * 3 / 2 + 1;
                    } else if a.critical {
                        damage += a.rand.int((damage / 2 + 2) as u32) as i32;
                    }
                    damage
                }
            };
            // DamageSource.causeArrowDamage: a projectile, to the player's armour.
            let hit = match target {
                Target::Player => self.attack_from(by, damage, monster, Source::Shot),
                _ => self.hit_from_afar(target, by, damage, monster),
            };
            if hit {
                let a = entity.arrow_mut().expect("an arrow");
                let pitch = drr(a);
                self.sound(crate::sound_rules::Sound::new(
                    "random.drr",
                    1.,
                    pitch,
                    from,
                ));
                entity.dead = true;
            } else {
                entity.motion.velocity *= -f64::from(0.1_f32);
                entity.yaw += 180.;
                let a = entity.arrow_mut().expect("an arrow");
                a.previous_yaw += 180.;
                a.air_ticks = 0;
            }
        } else if let Some(hit) = block_hit {
            let a = entity.arrow_mut().expect("an arrow");
            a.tile = hit.pos;
            (a.in_tile, a.in_data) = hit.state;
            let stuck = (to - from).as_vec3().as_dvec3();
            let length = f64::from(stuck.length() as f32);
            entity.motion.velocity = stuck;
            entity.position -= stuck / length * f64::from(0.05_f32);
            let a = entity.arrow_mut().expect("an arrow");
            let pitch = drr(a);
            a.in_ground = true;
            a.shake = 7;
            // EntityArrow.onUpdate of Beta 1.8: an arrow in a block is critical no more.
            a.critical = false;
            self.sound(crate::sound_rules::Sound::new(
                "random.drr",
                1.,
                pitch,
                from,
            ));
        }
        self.flight_end(&mut entity);
        self.entities.insert(id, entity);
    }

    /// The start of EntityArrow.onUpdate, up to where a stuck arrow's ends: the water and the
    /// void, the angles it starts with, and the block it is stuck in, where it waits until
    /// that changes (or 1200 ticks). Returns its splash, and whether it was stuck, its update
    /// over.
    fn arrow_start(
        terrain: &Terrain,
        entity: &mut Entity,
    ) -> (Option<crate::sound_rules::Sound>, bool) {
        let splash = Self::flight_enter(terrain, entity);
        let v = entity.motion.velocity;
        let degrees = 180. / f64::from(std::f32::consts::PI);
        let a = entity.arrow_mut().expect("an arrow");
        if a.previous_pitch == 0. && a.previous_yaw == 0. {
            let across = f64::from((v.x * v.x + v.z * v.z).sqrt() as f32);
            a.previous_yaw = (v.x.atan2(v.z) * degrees) as f32;
            a.previous_pitch = (v.y.atan2(across) * degrees) as f32;
            (entity.yaw, entity.pitch) = (a.previous_yaw, a.previous_pitch);
        }
        let position = entity.position;
        let a = entity.arrow_mut().expect("an arrow");
        let (id_at, meta_at) = terrain.block_state(a.tile);
        // An arrow already in the ground needn't be found in its block again.
        if !a.in_ground
            && id_at > 0
            && terrain
                .collision(a.tile)
                .any(|b| (0..3).all(|i| position[i] > b.min[i] && position[i] < b.max[i]))
        {
            a.in_ground = true;
        }
        if a.shake > 0 {
            a.shake -= 1;
        }
        if !a.in_ground {
            return (splash, false);
        }
        if (id_at, meta_at) == (a.in_tile, a.in_data) {
            a.ground_ticks += 1;
            if a.ground_ticks == 1200 {
                entity.dead = true;
            }
        } else {
            a.in_ground = false;
            let scale = [(); 3].map(|_| f64::from(a.rand.float() * 0.2));
            a.ground_ticks = 0;
            a.air_ticks = 0;
            entity.motion.velocity *= DVec3::from_array(scale);
        }
        (splash, true)
    }

    /// EntitySnowball.onUpdate and EntityEgg.onUpdate: the first block or entity in its way
    /// ends it, an entity taking a hit of 0 from the thrower; an egg hatches a chicken one
    /// time in 8, four one time in 256.
    pub(super) fn tick_thrown(&mut self, id: i32) {
        let mut entity = self.entities.remove(&id).expect("ticked by ID");
        self.flight_start(&mut entity);
        let a = entity.flight_mut().expect("thrown");
        if a.shake > 0 {
            a.shake -= 1;
        }
        a.air_ticks += 1;
        let owner = a.owner;
        let from = entity.position;
        let mut to = from + entity.motion.velocity;
        let block_hit = crate::targeting::trace_solid(&self.terrain, from, to);
        if let Some(hit) = &block_hit {
            to = from + (to - from).normalize() * hit.distance;
        }
        let target = self.projectile_target(&entity, from, to);
        if target.is_some() || block_hit.is_some() {
            if let Some(target) = target {
                let shooter = owner.and_then(|o| crate::world_mobs::Surroundings::body(self, o));
                let a = entity.flight_mut().expect("thrown");
                if let Some(body) = shooter {
                    a.owner_at = body.position;
                }
                let by = owner.map(|o| Attacker {
                    at: a.owner_at,
                    who: Some(o),
                });
                let damage = self.thrown_damage(&entity, target);
                crate::world_mobs::Surroundings::hit(self, target, by, damage, false);
            }
            if let Kind::Thrown {
                egg: true,
                flight: a,
            } = &mut entity.kind
                && a.rand.int(8) == 0
            {
                let count = if a.rand.int(32) == 0 { 4 } else { 1 };
                for _ in 0..count {
                    let seed = self.seed_entity();
                    let species = crate::world_mobs::Species::Chicken;
                    let mut chicken =
                        crate::world_mobs::new_mob(species, entity.position, seed, self);
                    chicken.yaw = entity.yaw;
                    self.add_entity(chicken);
                }
            }
            for _ in 0..8 {
                let poof = crate::ambient_particles::Spawned::SnowballPoof;
                self.particle(poof, entity.position, DVec3::ZERO);
            }
            entity.dead = true;
        }
        self.flight_end(&mut entity);
        self.entities.insert(id, entity);
    }

    /// EntityFireball.onUpdate: always burning; at the first block or the nearest entity in its
    /// way (its shooter only after 25 ticks) it hurts that by nothing and bursts in a flaming
    /// explosion of 1; then it turns, slows (more in water) and is pushed on.
    pub(super) fn tick_fireball(&mut self, id: i32) {
        let mut entity = self.entities.remove(&id).expect("ticked by ID");
        self.flight_start(&mut entity);
        entity.fire = 10;
        let a = entity.flight_mut().expect("a fireball");
        if a.shake > 0 {
            a.shake -= 1;
        }
        a.air_ticks += 1;
        let owner = a.owner;
        let from = entity.position;
        let mut to = from + entity.motion.velocity;
        let block_hit = crate::targeting::trace_solid(&self.terrain, from, to);
        if let Some(hit) = &block_hit {
            to = from + (to - from).normalize() * hit.distance;
        }
        let target = self.projectile_target(&entity, from, to);
        if target.is_some() || block_hit.is_some() {
            if let Some(target) = target {
                let shooter = owner.and_then(|o| crate::world_mobs::Surroundings::body(self, o));
                let a = entity.flight_mut().expect("a fireball");
                if let Some(body) = shooter {
                    a.owner_at = body.position;
                }
                let by = owner.map(|o| Attacker {
                    at: a.owner_at,
                    who: Some(o),
                });
                self.hit_from_afar(target, by, 0, false);
            }
            self.explode(entity.position, 1., None, true);
            entity.dead = true;
        }
        Self::flight_turn(&mut entity);
        self.flight_bubbles(&mut entity);
        let a = entity.flight_mut().expect("a fireball");
        let drag = f64::from(if a.in_water { 0.8_f32 } else { 0.95 });
        if let Kind::Fireball { accel, .. } = entity.kind {
            entity.motion.velocity = (entity.motion.velocity + accel) * drag;
        }
        let smoke = entity.position + DVec3::Y * 0.5;
        self.particle(crate::ambient_particles::Spawned::Smoke, smoke, DVec3::ZERO);
        self.entities.insert(id, entity);
    }
}
