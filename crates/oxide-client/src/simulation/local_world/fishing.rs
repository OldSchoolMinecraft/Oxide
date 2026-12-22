//! EntityFish in the singleplayer world: the hook a fishing rod casts, which floats, bites,
//! catches on entities and blocks, and is reeled in for a fish, a pull or nothing.
use super::*;
use crate::movement_environment;

impl LocalWorld {
    /// ItemFishingRod.onItemRightClick: reel the hook in, wearing the rod by what it caught,
    /// or cast a new one.
    pub(super) fn use_rod(&mut self, inventory: &mut Inventory) {
        let slot = &mut inventory.slots[36 + usize::from(inventory.selected)];
        if let Some(id) = self.hook {
            let worn = self.reel_in(id);
            damage_item(slot, worn);
            return;
        }
        let pitch = 0.4 / (self.item_random.float() * 0.4 + 0.8);
        let feet = self.player.feet;
        self.sound(crate::sound_rules::Sound::new(
            "random.bow",
            0.5,
            pitch,
            feet,
        ));
        // posY + 1.62 - yOffset: the eyes, near enough.
        let eyes = feet + DVec3::Y * (f64::from(1.62_f32) + 1.62 - f64::from(1.62_f32));
        let (yaw, pitch) = (self.player.yaw, self.player.pitch);
        let seed = self.seed_entity();
        let angler = self.me();
        self.hook = self.add_entity(Entity::hook(eyes, yaw, pitch, angler, seed));
    }

    /// EntityFish.catchFish: an entity it caught is pulled toward the player (3 wear), a
    /// biting fish flies out of the water at the player (1), one stuck in the ground costs
    /// 2; then the hook is gone.
    fn reel_in(&mut self, id: i32) -> u16 {
        self.hook = None;
        // One that went by itself (a minute in the ground) is still the player's to reel in.
        let left = self.hook_left.take();
        let (mut hook, live) = match self.entities.remove(&id) {
            Some(hook) => (hook, true),
            None => match left {
                Some(hook) => (hook, false),
                None => return 0,
            },
        };
        let eyes = self.eyes();
        let toward = eyes - hook.position;
        let pull = |toward: DVec3| {
            let distance = f64::from(toward.length().sqrt() as f32);
            toward * 0.1 + DVec3::Y * distance * 0.08
        };
        let Kind::Fish {
            ref flight,
            catchable,
            bobber,
        } = hook.kind
        else {
            return 0;
        };
        let in_ground = flight.in_ground;
        let mut worn = 0;
        if let Some(bobber) = bobber {
            match bobber {
                Target::Player(p) => {
                    self.as_player(p, |w| w.push += pull(toward));
                }
                Target::Entity(b) => {
                    if let Some(e) = self.entities.get_mut(&b) {
                        e.motion.velocity += pull(toward);
                    }
                }
            }
            worn = 3;
        } else if catchable > 0 {
            let fish = ItemStack {
                id: 349,
                count: 1,
                damage: 0,
            };
            self.new_item(hook.position, fish, Some(pull(toward)), 0);
            self.fish_caught += 1;
            worn = 1;
        }
        if in_ground {
            worn = 2;
        }
        if live {
            hook.dead = true;
            self.entities.insert(id, hook);
        }
        worn
    }

    /// EntityFish.onUpdate.
    pub(super) fn tick_hook(&mut self, id: i32) {
        let mut hook = self.entities.remove(&id).expect("ticked by ID");
        // Its angler's to follow, and gone with them.
        let angler = match hook.flight_mut().and_then(|flight| flight.owner) {
            Some(Target::Player(angler)) => angler,
            _ => HOST,
        };
        if (self.as_player(angler, |w| w.hook_update(id, &mut hook))).is_none() {
            hook.dead = true;
        }
        self.entities.insert(id, hook);
    }

    fn hook_update(&mut self, id: i32, hook: &mut Entity) {
        self.flight_start(hook);
        // Gone without its angler holding the rod within 32 blocks.
        let eyes = self.eyes();
        let rod = self.myself().held().is_some_and(|s| s.id == 346);
        if self.hook != Some(id)
            || self.player.health <= 0
            || !rod
            || hook.position.distance_squared(eyes) > 1024.
        {
            hook.dead = true;
            if self.hook == Some(id) {
                self.hook = None;
            }
            return;
        }
        // Caught on an entity, it rides along with it.
        let Kind::Fish { bobber, .. } = &mut hook.kind else {
            return;
        };
        if let Some(target) = *bobber {
            let held = match target {
                Target::Player(p) => self.someone_present(p).map(|p| p.bounds()),
                Target::Entity(b) => self
                    .entities
                    .get(&b)
                    .filter(|e| !e.dead)
                    .map(Entity::bounds),
            };
            if let Some(bb) = held {
                let height = bb.max.y - bb.min.y;
                let centre = (bb.min + bb.max) / 2.;
                hook.position = DVec3::new(centre.x, bb.min.y + height * 0.8, centre.z);
                return;
            }
            *bobber = None;
        }
        let a = hook.flight_mut().expect("a hook");
        if a.shake > 0 {
            a.shake -= 1;
        }
        // Stuck: EntityFish never sets its tile, so it checks y -1 and stays a minute.
        if a.in_ground {
            if self.terrain.block(a.tile) == a.in_tile {
                a.ground_ticks += 1;
                if a.ground_ticks == 1200 {
                    hook.dead = true;
                }
                return;
            }
            a.in_ground = false;
            let scale = [(); 3].map(|_| f64::from(a.rand.float() * 0.2));
            a.ground_ticks = 0;
            a.air_ticks = 0;
            hook.motion.velocity *= DVec3::from_array(scale);
        } else {
            a.air_ticks += 1;
        }
        let from = hook.position;
        let mut to = from + hook.motion.velocity;
        let block_hit = crate::targeting::trace_solid(&self.terrain, from, to);
        if let Some(hit) = &block_hit {
            to = from + (to - from).normalize() * hit.distance;
        }
        if let Some(target) = self.projectile_target(hook, from, to) {
            let by = Attacker {
                at: eyes,
                who: Some(self.me()),
            };
            if crate::world_mobs::Surroundings::hit(self, target, Some(by), 0, false)
                && let Kind::Fish { bobber, .. } = &mut hook.kind
            {
                *bobber = Some(target);
            }
        } else if block_hit.is_some() {
            hook.flight_mut().expect("a hook").in_ground = true;
        }
        if hook.flight_mut().expect("a hook").in_ground {
            return;
        }
        let sideways = self.move_hook(hook);
        Self::face_motion(hook);
        let mut drag = 0.92_f32;
        if hook.motion.grounded || sideways {
            drag = 0.5;
        }
        // How much of it is in water, in fifths.
        let bb = hook.bounds();
        let level = |i: i32| bb.min.y + (bb.max.y - bb.min.y) * f64::from(i) / 5. - 0.125 + 0.125;
        let mut afloat = 0.;
        for i in 0..5 {
            let slice = BoundingBox {
                min: DVec3::new(bb.min.x, level(i), bb.min.z),
                max: DVec3::new(bb.max.x, level(i + 1), bb.max.z),
            };
            if vehicles::water_in(&self.terrain, slice) {
                afloat += 1. / 5.;
            }
        }
        let at = hook.position.floor().as_ivec3();
        let rained = afloat > 0. && crate::world_mobs::Surroundings::rained_on(self, at + IVec3::Y);
        let position = hook.position;
        // EntityFish's setSize(0.25, 0.25).
        let (bottom, width) = (hook.bounds().min.y.floor() as f32 + 1., 0.25_f32);
        let Kind::Fish {
            flight: a,
            catchable,
            ..
        } = &mut hook.kind
        else {
            return;
        };
        let v = &mut hook.motion.velocity;
        let mut splash = None;
        let mut bite = Vec::new();
        if afloat > 0. {
            if *catchable > 0 {
                *catchable -= 1;
            } else if a.rand.int(if rained { 300 } else { 500 }) == 0 {
                // A bite: it dips, splashing.
                *catchable = a.rand.int(30) as i32 + 10;
                v.y -= f64::from(0.2_f32);
                splash = Some(1. + (a.rand.float() - a.rand.float()) * 0.4);
                // Bubbles, then splashes, about where it bobs.
                use crate::ambient_particles::Spawned;
                for kind in [Spawned::Bubble, Spawned::Splash] {
                    let mut i = 0;
                    while (i as f32) < 1. + width * 20. {
                        let dx = (a.rand.float() * 2. - 1.) * width;
                        let dz = (a.rand.float() * 2. - 1.) * width;
                        let at = DVec3::new(
                            position.x + f64::from(dx),
                            f64::from(bottom),
                            position.z + f64::from(dz),
                        );
                        let mut given = *v;
                        if kind == Spawned::Bubble {
                            given.y -= f64::from(a.rand.float() * 0.2);
                        }
                        bite.push((kind, at, given));
                        i += 1;
                    }
                }
            }
        }
        if *catchable > 0 {
            v.y -= f64::from(a.rand.float() * a.rand.float() * a.rand.float()) * 0.2;
        }
        v.y += f64::from(0.04_f32) * (afloat * 2. - 1.);
        if afloat > 0. {
            drag = (f64::from(drag) * 0.9) as f32;
            v.y *= 0.8;
        }
        *v *= f64::from(drag);
        for (kind, at, given) in bite {
            self.particle(kind, at, given);
        }
        if let Some(pitch) = splash {
            let sound = crate::sound_rules::Sound::new("random.splash", 0.25, pitch, position);
            self.sound(sound);
        }
    }

    /// Entity.moveEntity for the hook, which never steps up: blocks and boats stop it, webs
    /// and soul sand slow it. Returns whether it ran into something sideways.
    fn move_hook(&self, hook: &mut Entity) -> bool {
        let mut delta = hook.motion.velocity;
        if hook.motion.in_web {
            hook.motion.in_web = false;
            delta *= DVec3::new(0.25, f64::from(0.05_f32), 0.25);
            hook.motion.velocity = DVec3::ZERO;
        }
        let start = hook.bounds();
        let area = start.expand(delta);
        let mut boxes = crate::world_mobs::colliders(&self.terrain, area);
        boxes.extend(crate::world_mobs::Surroundings::vehicles(self, area));
        let (bb, moved) = crate::player::clip(start, delta, &boxes);
        hook.position = DVec3::new(
            (bb.min.x + bb.max.x) / 2.,
            bb.min.y,
            (bb.min.z + bb.max.z) / 2.,
        );
        hook.motion.grounded = delta.y != moved.y && delta.y < 0.;
        let v = &mut hook.motion.velocity;
        for axis in 0..3 {
            if delta[axis] != moved[axis] {
                v[axis] = 0.;
            }
        }
        for p in movement_environment::blocks(hook.bounds().inflate(DVec3::splat(-0.001))) {
            match self.terrain.block(p) {
                block::COBWEB => hook.motion.in_web = true,
                block::SOULSAND => {
                    hook.motion.velocity.x *= 0.4;
                    hook.motion.velocity.z *= 0.4;
                }
                _ => {}
            }
        }
        delta.x != moved.x || delta.z != moved.z
    }
}
