//! What mobs decide each tick (EntityCreature.updatePlayerActionState and its overrides): targets,
//! paths, attacks, wandering and idling, with the wolf's and the ghast's own ways.

use super::*;

/// ItemFood.getIsWolfsFavoriteMeat: what a tame wolf eats, and what that heals. Beta heals
/// raw pork's 3 for either pork; Release 1.0's meats heal their own.
fn wolf_meat(id: u16) -> Option<i32> {
    if matches!(id, 319 | 320) {
        return Some(3);
    }
    (crate::late::known().then(|| crate::late::food(id)).flatten())
        .filter(|food| food.meat)
        .map(|food| food.heal)
}

impl Entity {
    /// The rest of EntityWolf.updatePlayerActionState: a tame wolf heads for its owner more
    /// than 5 blocks away (or appears beside one beyond 12 it can't reach), or sits when its
    /// owner isn't here; a wild one now and then picks a sheep within 16 to hunt. Water makes it
    /// stand.
    fn wolf_think(&mut self, world: &mut impl Surroundings) {
        let l = self.living().expect("a mob");
        let tame = l.flags & 4 != 0;
        if !l.has_attacked && l.path.is_none() && tame {
            let owner = (l.owner == world.username())
                .then(|| world.body(Target::Player))
                .flatten();
            if let Some(body) = owner {
                let distance = self.distance_to(&body);
                if distance > 5. {
                    self.follow(&body, distance, world);
                }
            } else if !l.in_water {
                self.living_mut().flags |= 1;
            }
        } else if l.target.is_none() && l.path.is_none() && !tame && world.world_rand(100) == 0 {
            let p = self.position;
            let bb = BoundingBox {
                min: p - DVec3::new(16., 4., 16.),
                max: p + DVec3::new(17., 5., 17.),
            };
            let sheep = world.mobs_in(bb, Species::Sheep);
            if !sheep.is_empty() {
                let pick = world.world_rand(sheep.len() as u32) as usize;
                self.living_mut().target = Some(Target::Entity(sheep[pick]));
            }
        }
        let l = self.living_mut();
        if l.in_water {
            l.flags &= !1;
        }
    }

    /// EntityWolf.getPathOrWalkableBlock.
    fn follow(&mut self, body: &Body, distance: f32, world: &mut impl Surroundings) {
        let path = self.path_to(body, world);
        if path.is_some() || distance <= 12. {
            self.living_mut().path = path;
            return;
        }
        let x = body.position.x.floor() as i32 - 2;
        let z = body.position.z.floor() as i32 - 2;
        let y = body.bounds.min.y.floor() as i32;
        let normal = |w: &dyn Fn(IVec3) -> u8, p: IVec3| block_update::normal(w(p));
        for i in 0..=4 {
            for j in 0..=4 {
                let edge = i < 1 || j < 1 || i > 3 || j > 3;
                let block = |p: IVec3| world.terrain().block(p);
                let p = IVec3::new(x + i, y, z + j);
                if edge
                    && normal(&block, p - IVec3::Y)
                    && !normal(&block, p)
                    && !normal(&block, p + IVec3::Y)
                {
                    let at = DVec3::new(
                        f64::from(p.x as f32 + 0.5),
                        f64::from(y),
                        f64::from(p.z as f32 + 0.5),
                    );
                    (self.position, self.previous) = (at, at);
                    self.living_mut().y_size = 0.;
                    return;
                }
            }
        }
    }

    /// The rest of EntityWolf.onLivingUpdate: it looks with interest at a bone (wild) or pork
    /// (tame) held by the player it watches, and starts shaking once out of the water.
    pub(super) fn wolf_living(&mut self, world: &impl Surroundings) {
        let grounded = self.motion.grounded;
        let held = world.held().map(|s| s.id);
        let l = self.living_mut();
        l.interested = false;
        if l.watching && l.path.is_none() && l.flags & 2 == 0 {
            l.interested = if l.flags & 4 == 0 {
                held == Some(352)
            } else {
                held.is_some_and(|id| wolf_meat(id).is_some())
            };
        }
        if l.wet && !l.shaking && l.path.is_none() && grounded {
            l.shaking = true;
            l.shake_time = 0.;
            l.previous_shake = 0.;
        }
    }

    /// The rest of EntityWolf.onUpdate: keep watching what interests it; wet, it gets ready to
    /// shake, and the shake takes two seconds with its sound and splashes.
    pub(super) fn wolf_update(&mut self, world: &mut impl Surroundings) {
        let at = self.position.floor().as_ivec3();
        let wet = self.living().expect("a mob").in_water || world.rained_on(at);
        let position = self.position;
        let l = self.living_mut();
        if l.interested {
            l.chase = 10;
        }
        if wet {
            l.wet = true;
            l.shaking = false;
            l.shake_time = 0.;
            l.previous_shake = 0.;
        } else if l.shaking {
            if l.shake_time == 0. {
                let pitch = (l.rand.float() - l.rand.float()) * 0.2 + 1.;
                say(world, "mob.wolf.shake", 0.4, pitch, position);
            }
            let l = self.living_mut();
            l.previous_shake = l.shake_time;
            l.shake_time += 0.05;
            if l.previous_shake >= 2. {
                l.wet = false;
                l.shaking = false;
                l.shake_time = 0.;
                l.previous_shake = 0.;
            }
            if l.shake_time > 0.4 {
                let splashes = (java_sin((l.shake_time - 0.4) * std::f32::consts::PI) * 7.) as i32;
                let bottom = f64::from(self.bounds().min.y as f32 + 0.8);
                let (width, v) = (self.size().0, self.motion.velocity);
                let l = self.living_mut();
                for _ in 0..splashes {
                    let dx = (l.rand.float() * 2. - 1.) * width * 0.5;
                    let dz = (l.rand.float() * 2. - 1.) * width * 0.5;
                    let at = DVec3::new(
                        position.x + f64::from(dx),
                        bottom,
                        position.z + f64::from(dz),
                    );
                    world.particle(crate::ambient_particles::Spawned::Splash, at, v);
                }
            }
        }
    }

    /// EntityWolf.interact: a bone tames a wild wolf one time in three (it sits, heals to 20
    /// and takes the player as its owner); a tame one eats pork when hurt, or sits or stands
    /// for its owner. Returns whether it took the click, and what's left of the held stack.
    pub(crate) fn wolf_interact(
        &mut self,
        held: Option<ItemStack>,
        username: &str,
    ) -> (bool, Option<ItemStack>) {
        let l = self.living_mut();
        let less = |s: ItemStack| {
            (s.count > 1).then_some(ItemStack {
                count: s.count - 1,
                ..s
            })
        };
        if l.flags & 4 == 0 {
            let Some(stack) = held.filter(|s| s.id == 352 && l.flags & 2 == 0) else {
                return (false, held);
            };
            if l.rand.int(3) == 0 {
                l.flags |= 4 | 1;
                l.path = None;
                l.health = 20;
                l.owner = username.to_owned();
            }
            // The hearts or smoke.
            for _ in 0..7 {
                l.rand.gaussian();
                l.rand.gaussian();
                l.rand.gaussian();
                l.rand.float();
                l.rand.float();
                l.rand.float();
            }
            return (true, less(stack));
        }
        if let Some(stack) = held
            && let Some(heal) = wolf_meat(stack.id)
            && l.health < 20
        {
            // EntityLiving.heal.
            if l.health > 0 {
                l.health = (l.health + heal).min(20);
                l.hearts = 10;
            }
            return (true, less(stack));
        }
        if l.owner.eq_ignore_ascii_case(username) {
            l.flags ^= 1;
            l.jumping = false;
            l.path = None;
            return (true, held);
        }
        (false, held)
    }

    /// EntityLiving.playLivingSound.
    pub(crate) fn talk(&mut self, world: &mut impl Surroundings) {
        let position = self.position;
        let l = self.living_mut();
        let species = l.species;
        // EntityWolf.getLivingSound: a growl when angry, else a bark, or one time in three
        // panting (a whine when tame and hurt).
        let sound = if species != Species::Wolf {
            species.living_sound()
        } else if l.flags & 2 != 0 {
            Some("mob.wolf.growl")
        } else if l.rand.int(3) == 0 {
            Some(if l.flags & 4 != 0 && l.health < 10 {
                "mob.wolf.whine"
            } else {
                "mob.wolf.panting"
            })
        } else {
            Some("mob.wolf.bark")
        };
        if let Some(sound) = sound {
            let pitch = (l.rand.float() - l.rand.float()) * 0.2 + l.voice();
            say(world, sound, species.volume(), pitch, position);
        }
    }

    /// Entity.getEntityBrightness: the light two thirds of the way up the mob.
    pub(super) fn brightness(&self, world: &mut impl Surroundings) -> f32 {
        if self.living().expect("a mob").species.glows() {
            return 1.;
        }
        let y = self.position.y + f64::from(self.size().1) * 0.66;
        let p = IVec3::new(
            self.position.x.floor() as i32,
            y.floor() as i32,
            self.position.z.floor() as i32,
        );
        world.brightness(p)
    }

    /// EntityLiving.canEntityBeSeen: no block between the eyes.
    pub(super) fn sees(&self, body: &Body, world: &impl Surroundings) -> bool {
        let from = self.position + DVec3::Y * f64::from(self.eye_height());
        let to = body.position + DVec3::Y * f64::from(body.eyes);
        crate::targeting::trace(world.terrain(), from, to, false).is_none()
    }

    /// Entity.getDistanceToEntity, in floats.
    pub(super) fn distance_to(&self, body: &Body) -> f32 {
        let d = (self.position - body.position).as_vec3();
        (d.x * d.x + d.y * d.y + d.z * d.z).sqrt()
    }

    /// EntityLiving.faceEntity: turn the head toward the target's eyes, by at most `turn` and
    /// `tilt` degrees.
    pub(super) fn face(&mut self, body: &Body, turn: f32, tilt: f32) {
        let (dx, dz) = (
            body.position.x - self.position.x,
            body.position.z - self.position.z,
        );
        let dy = self.position.y + f64::from(self.eye_height())
            - (body.position.y + f64::from(body.eyes));
        let across = f64::from((dx * dx + dz * dz).sqrt() as f32);
        let yaw = heading(dz, dx);
        let pitch = (-(dy.atan2(across) * 180. / f64::from(std::f32::consts::PI))) as f32;
        self.pitch = -(self.pitch + wrap(pitch - self.pitch).clamp(-tilt, tilt));
        self.yaw += wrap(yaw - self.yaw).clamp(-turn, turn);
    }

    /// EntityMob.findPlayerToAttack: the player within 16 blocks in sight; EntitySpider's in the
    /// dark, seen or not. Animals look for nobody.
    fn find_target(&mut self, world: &mut impl Surroundings) -> Option<Target> {
        let species = self.living().expect("a mob").species;
        if matches!(species, Species::Enderman | Species::Silverfish) {
            return self.late_target(world);
        }
        let spider = matches!(species, Species::Spider | Species::CaveSpider);
        // EntityWolf.findPlayerToAttack: an angry wolf, the player within 16, seen or not.
        if species == Species::Wolf {
            let l = self.living().expect("a mob");
            let player = world.player()?;
            let near = (player - self.position).length_squared() < 256.;
            return (l.flags & 2 != 0 && near).then_some(Target::Player);
        }
        if !species.monster() {
            return self.find_company(world);
        }
        // EntityPigZombie.findPlayerToAttack: only once angered.
        if species == Species::PigZombie && self.living().expect("a mob").anger == 0 {
            return None;
        }
        if spider && self.brightness(world) >= 0.5 {
            return None;
        }
        let player = world.prey()?;
        if (player - self.position).length_squared() >= 256. {
            return None;
        }
        if spider {
            return Some(Target::Player);
        }
        let body = world.body(Target::Player)?;
        self.sees(&body, world).then_some(Target::Player)
    }

    /// World.getPathToEntity: toward the target's feet, up to 16 blocks.
    fn path_to(&self, body: &Body, world: &impl Surroundings) -> Option<Path> {
        let to = DVec3::new(body.position.x, body.bounds.min.y, body.position.z);
        pathfinding::find(
            world.terrain(),
            self.position,
            self.mob_bounds().min,
            self.size(),
            to,
            16.,
            16.,
        )
    }

    /// The kind's attackEntity, on a target in sight `distance` away.
    fn attack(
        &mut self,
        target: Target,
        body: &Body,
        distance: f32,
        world: &mut impl Surroundings,
    ) {
        let species = self.living().expect("a mob").species;
        match species {
            // EntitySpider: in the light it may lose interest; it leaps from 2 to 6 blocks.
            Species::Spider | Species::CaveSpider => {
                if self.brightness(world) > 0.5 && self.living_mut().rand.int(100) == 0 {
                    self.living_mut().target = None;
                } else if distance > 2. && distance < 6. && self.living_mut().rand.int(10) == 0 {
                    if self.motion.grounded {
                        self.leap(body);
                    }
                } else if species == Species::CaveSpider {
                    self.late_attack(target, body, distance, world);
                } else {
                    self.melee(target, body, distance, world);
                }
            }
            Species::Silverfish | Species::SnowGolem => {
                self.late_attack(target, body, distance, world);
            }
            // EntitySkeleton: an arrow every 30 ticks within 10 blocks, facing the target.
            Species::Skeleton => {
                if distance < 10. {
                    let dx = body.position.x - self.position.x;
                    let dz = body.position.z - self.position.z;
                    if self.living().expect("a mob").attack_time == 0 {
                        self.shoot(body, dx, dz, world);
                    }
                    self.yaw = heading(dz, dx);
                    self.living_mut().has_attacked = true;
                }
            }
            // EntityCreeper: it swells within 3 blocks, keeps swelling within 7, and blows up
            // after 30 ticks.
            Species::Creeper => {
                let l = self.living_mut();
                let state = l.flags as i8;
                if state <= 0 && distance < 3. || state > 0 && distance < 7. {
                    if l.fuse == 0 {
                        world.sound(crate::sound_rules::creeper_fuse(self.position));
                    }
                    let l = self.living_mut();
                    l.flags = 1;
                    l.fuse += 1;
                    if l.fuse >= 30 {
                        let size = if l.powered { 6. } else { 3. };
                        let who = Some(Target::Entity(l.id));
                        let at = self.position;
                        world.explode(at, size, Attacker { at, who });
                        self.dead = true;
                    }
                    self.living_mut().has_attacked = true;
                } else {
                    l.flags = 255;
                    l.fuse = (l.fuse - 1).max(0);
                }
            }
            // EntityWolf: it leaps like a spider, and bites from 1.5 blocks, harder when tame.
            Species::Wolf => {
                if distance > 2. && distance < 6. && self.living_mut().rand.int(10) == 0 {
                    if self.motion.grounded {
                        self.leap(body);
                    }
                } else if f64::from(distance) < 1.5 {
                    let bb = self.mob_bounds();
                    if body.bounds.max.y > bb.min.y && body.bounds.min.y < bb.max.y {
                        let position = self.position;
                        let l = self.living_mut();
                        l.attack_time = 20;
                        let by = Attacker {
                            at: position,
                            who: Some(Target::Entity(l.id)),
                        };
                        let bite = if l.flags & 4 != 0 { 4 } else { 2 };
                        // What a tame wolf kills counts as its owner's (Release 1.0).
                        if bite == 4
                            && let Target::Entity(bitten) = target
                            && let Some(bitten) = world.mob_mut(bitten)
                        {
                            bitten.living_mut().hit_by_player = 60;
                        }
                        world.hit(target, Some(by), bite, false);
                    }
                }
            }
            Species::Blaze => self.blaze_attack(target, body, distance, world),
            _ if species.breeds() => self.keep_company(target, body, distance, world),
            _ if species.monster() => {
                self.melee(target, body, distance, world);
            }
            _ => {}
        }
    }

    /// EntitySpider's and EntityWolf's leap at the target.
    fn leap(&mut self, body: &Body) {
        let dx = body.position.x - self.position.x;
        let dz = body.position.z - self.position.z;
        let across = f64::from((dx * dx + dz * dz).sqrt() as f32);
        let v = &mut self.motion.velocity;
        let jump = 0.5 * f64::from(0.8_f32);
        v.x = dx / across * jump + v.x * f64::from(0.2_f32);
        v.z = dz / across * jump + v.z * f64::from(0.2_f32);
        v.y = f64::from(0.4_f32);
    }

    /// EntityMob.attackEntity: a hit every 20 ticks when within 2 blocks and level with it.
    /// Whether it hurt.
    pub(super) fn melee(
        &mut self,
        target: Target,
        body: &Body,
        distance: f32,
        world: &mut impl Surroundings,
    ) -> bool {
        let (bb, position) = (self.mob_bounds(), self.position);
        let l = self.living_mut();
        if l.attack_time <= 0
            && distance < 2.
            && body.bounds.max.y > bb.min.y
            && body.bounds.min.y < bb.max.y
        {
            l.attack_time = 20;
            let by = Attacker {
                at: position,
                who: Some(Target::Entity(l.id)),
            };
            let strength = (l.species.strength() + l.effects.striking()).max(0);
            return world.hit(target, Some(by), strength, true);
        }
        false
    }

    /// EntitySkeleton.attackEntity's arrow: from above its head, aimed at the eyes with a lift
    /// for the distance.
    fn shoot(&mut self, body: &Body, dx: f64, dz: f64, world: &mut impl Surroundings) {
        let eyes = self.position + DVec3::Y * f64::from(self.eye_height());
        let id = self.living().expect("a mob").id;
        let owner = Some(Target::Entity(id));
        let mut arrow = Entity::arrow(eyes, self.yaw, self.pitch, owner, false, world.seed());
        arrow.position.y += f64::from(1.4_f32);
        let dy = body.position.y + f64::from(body.eyes) - f64::from(0.2_f32) - arrow.position.y;
        let lift = (dx * dx + dz * dz).sqrt() as f32 * 0.2;
        let l = self.living_mut();
        let pitch = 1. / (l.rand.float() * 0.4 + 0.8);
        say(world, "random.bow", 1., pitch, self.position);
        // Beta 1.8's skeleton shoots at 1.6, where an arrow hurts by its speed (which comes
        // to the same 4): EntitySkeleton.attackEntity of each.
        let speed = match world.rules().mechanics.bow {
            crate::rules::Bow::Instant => 0.6,
            crate::rules::Bow::Charged => 1.6,
        };
        arrow.aim(DVec3::new(dx, dy + f64::from(lift), dz), speed, 12.);
        if let Some(a) = arrow.arrow_mut() {
            a.owner_monster = true;
        }
        world.spawn(arrow);
        self.living_mut().attack_time = 30;
    }

    /// Entity.isEntityInsideOpaqueBlock: any of eight points around the eyes in a full cube.
    pub(super) fn inside_opaque(&self, terrain: &Terrain) -> bool {
        let (width, _) = self.size();
        let eyes = self.position.y + f64::from(self.eye_height());
        (0..8).any(|i| {
            let x = ((i & 1) as f32 - 0.5) * width * 0.9;
            let y = ((i >> 1 & 1) as f32 - 0.5) * 0.1;
            let z = ((i >> 2 & 1) as f32 - 0.5) * width * 0.9;
            let p = DVec3::new(
                self.position.x + f64::from(x),
                eyes + f64::from(y),
                self.position.z + f64::from(z),
            );
            block_update::normal(terrain.block(p.floor().as_ivec3()))
        })
    }

    /// EntityCreature.updatePlayerActionState: a monster looks for the player (or keeps after
    /// whoever hit it), attacks it in sight and paths toward it; otherwise, now and then, a
    /// stroll to the best of ten nearby spots. The path is followed, else EntityLiving's idle
    /// looking about.
    pub(super) fn think(&mut self, world: &mut impl Surroundings) {
        match self.living().expect("a mob").species {
            Species::Slime | Species::MagmaCube => return self.hop(world),
            Species::Squid => return self.steer(world),
            Species::Ghast => return self.ghast_think(world),
            _ => {}
        }
        self.creature_think(world);
        if self.living().expect("a mob").species == Species::Wolf {
            self.wolf_think(world);
        }
        if self.living().expect("a mob").species == Species::Silverfish {
            self.silverfish_think(world);
        }
    }

    /// EntityGhast.updatePlayerActionState: drift toward a waypoint up to 16 blocks off while
    /// the way is clear, face the player within 64 blocks and, in sight, charge for a second
    /// and spit a fireball, then wait two more.
    fn ghast_think(&mut self, world: &mut impl Surroundings) {
        if world.difficulty() == 0 {
            self.dead = true;
        }
        self.despawn(world);
        let player = world.prey();
        let position = self.position;
        let l = self.living_mut();
        let d = l.waypoint - position;
        let distance = f64::from(d.length() as f32);
        if !(1. ..=60.).contains(&distance) {
            let mut offset = || f64::from((l.rand.float() * 2. - 1.) * 16.);
            let (x, y, z) = (offset(), offset(), offset());
            l.waypoint = position + DVec3::new(x, y, z);
        }
        let cooldown = l.course_cooldown;
        l.course_cooldown -= 1;
        if cooldown <= 0 {
            l.course_cooldown += l.rand.int(5) as i32 + 2;
            // Java divides by a distance of 0 here when the ghast hasn't moved; Oxide doesn't.
            if distance > 0. && self.course_clear(distance, world) {
                self.motion.velocity += d / distance * 0.1;
            } else {
                self.living_mut().waypoint = position;
            }
        }
        let l = self.living_mut();
        if l.target
            .is_some_and(|t| world.body(t).is_none_or(|b| !b.alive))
        {
            l.target = None;
        }
        let refresh = l.target.is_none() || {
            let c = l.aggro_cooldown;
            l.aggro_cooldown -= 1;
            c <= 0
        };
        if refresh {
            // World.getClosestPlayerToEntity within 100.
            l.target = player
                .filter(|p| (*p - position).length_squared() < 10_000.)
                .map(|_| Target::Player);
            if l.target.is_some() {
                l.aggro_cooldown = 20;
            }
        }
        let body = l
            .target
            .and_then(|t| world.body(t))
            .filter(|b| (b.position - position).length_squared() < 64. * 64.);
        if let Some(body) = body {
            let dx = body.position.x - position.x;
            let height = (body.bounds.max.y - body.bounds.min.y) as f32;
            let dy = body.bounds.min.y + f64::from(height / 2.) - (position.y + 2.);
            let dz = body.position.z - position.z;
            // -(float)atan2 * 180 / (float)PI, in that order.
            self.yaw = -(dx.atan2(dz) as f32) * 180. / std::f32::consts::PI;
            self.living_mut().body_yaw = self.yaw;
            if self.sees(&body, world) {
                let l = self.living_mut();
                if l.attack_counter == 10 {
                    let pitch = (l.rand.float() - l.rand.float()) * 0.2 + 1.;
                    say(world, "mob.ghast.charge", 10., pitch, position);
                }
                let l = self.living_mut();
                l.attack_counter += 1;
                if l.attack_counter == 20 {
                    let pitch = (l.rand.float() - l.rand.float()) * 0.2 + 1.;
                    say(world, "mob.ghast.fireball", 10., pitch, position);
                    let id = self.living().expect("a mob").id;
                    let mut fireball = Entity::fireball(
                        position,
                        self.yaw,
                        self.pitch,
                        Target::Entity(id),
                        DVec3::new(dx, dy, dz),
                        world.seed(),
                    );
                    let look = look(self.yaw, self.pitch);
                    fireball.position = DVec3::new(
                        position.x + look.x * 4.,
                        position.y + 2.5,
                        position.z + look.z * 4.,
                    );
                    fireball.previous = fireball.position;
                    world.spawn(fireball);
                    self.living_mut().attack_counter = -40;
                }
            } else {
                let l = self.living_mut();
                if l.attack_counter > 0 {
                    l.attack_counter -= 1;
                }
            }
        } else {
            let v = self.motion.velocity;
            let yaw = -(v.x.atan2(v.z) as f32) * 180. / std::f32::consts::PI;
            self.yaw = yaw;
            let l = self.living_mut();
            l.body_yaw = yaw;
            if l.attack_counter > 0 {
                l.attack_counter -= 1;
            }
        }
        let l = self.living_mut();
        l.flags = u8::from(l.attack_counter > 10);
    }

    /// EntityGhast.isCourseTraversable: the box stepped along toward the waypoint, a block of
    /// the old distance at a time, meets nothing.
    fn course_clear(&self, distance: f64, world: &impl Surroundings) -> bool {
        let step = (self.living().expect("a mob").waypoint - self.position) / distance;
        let mut bb = self.mob_bounds();
        let mut i = 1;
        while f64::from(i) < distance {
            bb = bb.offset(step);
            if !colliders(world.terrain(), bb).is_empty() {
                return false;
            }
            i += 1;
        }
        true
    }

    /// EntityFlying.moveEntityWithHeading: no gravity, the ground's grip or the air's drag
    /// on all three axes, slower in water and lava.
    pub(super) fn fly(
        &mut self,
        strafe: f32,
        forward: f32,
        in_water: bool,
        in_lava: bool,
        world: &mut impl Surroundings,
    ) -> Walked {
        let walked;
        if in_water || in_lava {
            self.move_flying(strafe, forward, 0.02);
            let v = self.motion.velocity;
            walked = self.move_entity(v, world);
            self.motion.velocity *= if in_water { f64::from(0.8_f32) } else { 0.5 };
        } else {
            let grip = |e: &Self, terrain: &Terrain| {
                if !e.motion.grounded {
                    return 0.91_f32;
                }
                let bb = e.mob_bounds();
                let below = IVec3::new(
                    e.position.x.floor() as i32,
                    bb.min.y.floor() as i32 - 1,
                    e.position.z.floor() as i32,
                );
                match terrain.block(below) {
                    0 => 546. * 0.1 * 0.1 * 0.1,
                    id => block::material::get_slipperiness(id) * 0.91,
                }
            };
            let friction = grip(self, world.terrain());
            let speed = if self.motion.grounded {
                0.1 * (0.162_771_36 / (friction * friction * friction))
            } else {
                0.02
            };
            self.move_flying(strafe, forward, speed);
            let friction = grip(self, world.terrain());
            let v = self.motion.velocity;
            walked = self.move_entity(v, world);
            self.motion.velocity *= f64::from(friction);
        }
        let dx = self.position.x - self.previous.x;
        let dz = self.position.z - self.previous.z;
        let amount = ((dx * dx + dz * dz).sqrt() as f32 * 4.).min(1.);
        let l = self.living_mut();
        l.previous_limb_amount = l.limb_amount;
        l.previous_limb_phase = l.limb_phase;
        l.limb_amount += (amount - l.limb_amount) * 0.4;
        l.limb_phase += l.limb_amount;
        walked
    }

    /// EntityCreature.updatePlayerActionState itself.
    fn creature_think(&mut self, world: &mut impl Surroundings) {
        let (width, _) = self.size();
        // isMovementCeased: a wolf sitting or shaking.
        let l = self.living_mut();
        l.growth.flee = (l.growth.flee - 1).max(0);
        l.has_attacked = l.species == Species::Wolf && (l.flags & 1 != 0 || l.shaking);
        match self.living().expect("a mob").target {
            None => {
                let target = self.find_target(world);
                self.living_mut().target = target;
                if let Some(body) = target.and_then(|t| world.body(t)) {
                    let path = self.path_to(&body, world);
                    self.living_mut().path = path;
                }
            }
            Some(target) => match world.body(target).filter(|b| b.alive) {
                None => self.living_mut().target = None,
                Some(body) => {
                    let distance = self.distance_to(&body);
                    if self.sees(&body, world) {
                        self.attack(target, &body, distance, world);
                    } else if self.living().expect("a mob").species == Species::Creeper {
                        // EntityCreeper.attackBlockedEntity: out of sight the fuse winds back.
                        let l = self.living_mut();
                        if l.fuse > 0 {
                            l.flags = 255;
                            l.fuse = (l.fuse - 1).max(0);
                        }
                    }
                }
            },
        }
        let l = self.living_mut();
        let keep = l.has_attacked || l.target.is_none() || l.path.is_some() && l.rand.int(20) != 0;
        if keep {
            // Release 1.0's strolls are rarer, and an old mob takes none. A hurt animal that
            // runs (`mobs.animals_flee`) strolls at once.
            let late = l.species.late();
            let (still, going) = if late { (180, 120) } else { (80, 80) };
            let wander = !l.has_attacked
                && (l.path.is_none() && l.rand.int(still) == 0
                    || l.growth.flee > 0
                    || l.rand.int(going) == 0)
                && (!late || l.age < 100);
            if wander {
                self.wander(world);
            }
        } else if let Some(body) = l.target.and_then(|t| world.body(t)) {
            let path = self.path_to(&body, world);
            self.living_mut().path = path;
        }
        let floor = (self.mob_bounds().min.y + 0.5).floor() as i32;
        let in_water = self.living().expect("a mob").in_water;
        let in_lava = environment::in_lava(world.terrain(), self.mob_bounds());
        self.pitch = 0.;
        let (x, z) = (self.position.x, self.position.z);
        let l = self.living_mut();
        if l.path.is_some() && l.rand.int(100) != 0 {
            let reach = f64::from(width * 2.);
            let mut next = l.path.as_ref().map(|p| p.position(width));
            while let Some(at) = next {
                let (dx, dz) = (at.x - x, at.z - z);
                if dx * dx + dz * dz >= reach * reach {
                    break;
                }
                let path = l.path.as_mut().expect("following");
                path.advance();
                next = if path.finished() {
                    l.path = None;
                    None
                } else {
                    Some(path.position(width))
                };
            }
            l.jumping = false;
            let target = l.target.and_then(|t| world.body(t));
            if let Some(at) = next {
                let towards = heading(at.z - z, at.x - x);
                let l = self.living_mut();
                l.forward = if l.species == Species::PigZombie && l.fast {
                    0.95
                } else {
                    l.walk_speed()
                };
                let turn = wrap(towards - self.yaw).clamp(-30., 30.);
                self.yaw += turn;
                // While fighting it sidesteps along the path, facing the target.
                if let Some(body) = &target
                    && self.living().expect("a mob").has_attacked
                {
                    let (dx, dz) = (body.position.x - x, body.position.z - z);
                    let old = self.yaw;
                    self.yaw = heading(dz, dx);
                    let angle = (old - self.yaw + 90.) * std::f32::consts::PI / 180.;
                    let l = self.living_mut();
                    l.strafe = -java_sin(angle) * l.forward;
                    l.forward *= java_cos(angle);
                }
                if at.y - f64::from(floor) > 0. {
                    self.living_mut().jumping = true;
                }
            }
            if let Some(body) = &target {
                self.face(body, 30., 30.);
            }
            let l = self.living_mut();
            if l.collided_horizontally && l.path.is_none() {
                l.jumping = true;
            }
            if l.rand.float() < 0.8 && (in_water || in_lava) {
                l.jumping = true;
            }
        } else {
            self.idle(world, in_water || in_lava);
            self.living_mut().path = None;
        }
    }

    /// EntityCreature.func_31026_E: the best of ten spots within 6 across and 3 up or down,
    /// by EntityAnimal.getBlockPathWeight, and a path there.
    pub(super) fn wander(&mut self, world: &mut impl Surroundings) {
        let species = self.living().expect("a mob").species;
        let mut best = None;
        let mut weight = -99999_f32;
        for _ in 0..10 {
            let at = self.position;
            let l = self.living_mut();
            let x = (at.x + l.rand.int(13) as f64 - 6.).floor() as i32;
            let y = (at.y + l.rand.int(7) as f64 - 3.).floor() as i32;
            let z = (at.z + l.rand.int(13) as f64 - 6.).floor() as i32;
            let p = IVec3::new(x, y, z);
            let w = path_weight(world, species, p);
            if w > weight {
                weight = w;
                best = Some(p);
            }
        }
        if let Some(p) = best {
            let to = DVec3::new(
                f64::from(p.x as f32 + 0.5),
                f64::from(p.y as f32 + 0.5),
                f64::from(p.z as f32 + 0.5),
            );
            let path = pathfinding::find(
                world.terrain(),
                self.position,
                self.mob_bounds().min,
                self.size(),
                to,
                10.,
                8.,
            );
            self.living_mut().path = path;
        }
    }

    /// EntityLiving.updatePlayerActionState: ageing and despawning, now and then turning to
    /// watch the player within 8 blocks for a while, otherwise turning idly.
    fn idle(&mut self, world: &mut impl Surroundings, in_liquid: bool) {
        let player = world.player();
        let eyes = self.position.y + f64::from(self.eye_height());
        self.living_mut().age += 1;
        self.despawn(world);
        let position = self.position;
        let l = self.living_mut();
        l.strafe = 0.;
        l.forward = 0.;
        if l.rand.float() < 0.02 {
            let near = player.filter(|p| (*p - position).length_squared() < 64.);
            if near.is_some() {
                l.watching = true;
                l.chase = 10 + l.rand.int(20) as i32;
            } else {
                l.turning = (l.rand.float() - 0.5) * 20.;
            }
        }
        if self.living().expect("a mob").watching {
            if let Some(p) = player {
                // faceEntity, toward the player's eyes (getEyeHeight 0.12 above posY).
                let (dx, dz) = (p.x - self.position.x, p.z - self.position.z);
                let dy = eyes - (p.y + f64::from(0.12_f32));
                let across = f64::from((dx * dx + dz * dz).sqrt() as f32);
                let yaw = heading(dz, dx);
                let pitch = (-(dy.atan2(across) * 180. / f64::from(std::f32::consts::PI))) as f32;
                // func_25026_x: 40, or 20 for a sitting wolf.
                let l = self.living().expect("a mob");
                let tilt = if l.species == Species::Wolf && l.flags & 1 != 0 {
                    20.
                } else {
                    40.
                };
                self.pitch = -(self.pitch + wrap(pitch - self.pitch).clamp(-tilt, tilt));
                self.yaw += wrap(yaw - self.yaw).clamp(-10., 10.);
            }
            let l = self.living_mut();
            let chase = l.chase;
            l.chase -= 1;
            let far = player.is_none_or(|p| (p - self.position).length_squared() > 64.);
            if chase <= 0 || far {
                self.living_mut().watching = false;
            }
        } else {
            let l = self.living_mut();
            if l.rand.float() < 0.05 {
                l.turning = (l.rand.float() - 0.5) * 20.;
            }
            self.yaw += self.living().expect("a mob").turning;
            self.pitch = 0.;
        }
        if in_liquid {
            let l = self.living_mut();
            l.jumping = l.rand.float() < 0.8;
        }
    }
}
