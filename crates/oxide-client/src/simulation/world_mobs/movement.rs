//! How mobs move (EntityLiving.moveEntityWithHeading, Entity.moveEntity): headings, collisions,
//! ladders, steps and falls.

use super::*;

impl Entity {
    /// EntityLiving.landMovementFactor: twice Beta's for a magma cube, and for an animal
    /// that flees (EntityCreature.func_35166_t_).
    fn land_factor(&self) -> f32 {
        let l = self.living().expect("a mob");
        if l.species == Species::MagmaCube || l.growth.flee > 0 {
            0.2
        } else {
            0.1
        }
    }

    /// Entity.moveFlying.
    pub(super) fn move_flying(&mut self, strafe: f32, forward: f32, speed: f32) {
        let length = (strafe * strafe + forward * forward).sqrt();
        if length < 0.01 {
            return;
        }
        let scale = speed / length.max(1.);
        let (strafe, forward) = (strafe * scale, forward * scale);
        let radians = self.yaw * std::f32::consts::PI / 180.;
        let (sin, cos) = (java_sin(radians), java_cos(radians));
        self.motion.velocity.x += f64::from(strafe * cos - forward * sin);
        self.motion.velocity.z += f64::from(forward * cos + strafe * sin);
    }

    /// EntityLiving.moveEntityWithHeading: swimming, wading through lava, or walking with the
    /// ground's grip, ladders and drag; then the legs' swing.
    pub(super) fn move_with_heading(
        &mut self,
        strafe: f32,
        forward: f32,
        in_water: bool,
        in_lava: bool,
        world: &mut impl Surroundings,
    ) -> Walked {
        let walked;
        if in_water || in_lava {
            let y = self.position.y;
            self.move_flying(strafe, forward, 0.02);
            let v = self.motion.velocity;
            walked = self.move_entity(v, world);
            if in_water {
                self.motion.velocity *= f64::from(0.8_f32);
            } else {
                self.motion.velocity *= 0.5;
            }
            self.motion.velocity.y -= 0.02;
            let v = self.motion.velocity;
            let offset = DVec3::new(v.x, v.y + f64::from(0.6_f32) - self.position.y + y, v.z);
            if self.living().expect("a mob").collided_horizontally
                && self.offset_free(offset, world.terrain())
            {
                self.motion.velocity.y = f64::from(0.3_f32);
            }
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
                // EntityLiving.onLivingUpdate: landMovementFactor by speed and slowness.
                let walking = self.living().expect("a mob").effects.walking();
                self.land_factor() * walking * (0.162_771_36 / (friction * friction * friction))
            } else {
                0.02
            };
            self.move_flying(strafe, forward, speed);
            let friction = grip(self, world.terrain());
            let ladder = self.on_ladder(world.terrain());
            if ladder {
                let limit = f64::from(0.15_f32);
                let v = &mut self.motion.velocity;
                v.x = v.x.clamp(-limit, limit);
                v.z = v.z.clamp(-limit, limit);
                self.fall_distance = 0.;
                v.y = v.y.max(-0.15);
            }
            let v = self.motion.velocity;
            walked = self.move_entity(v, world);
            if self.living().expect("a mob").collided_horizontally
                && self.on_ladder(world.terrain())
            {
                self.motion.velocity.y = 0.2;
            }
            let v = &mut self.motion.velocity;
            v.y -= 0.08;
            v.y *= f64::from(0.98_f32);
            v.x *= f64::from(friction);
            v.z *= f64::from(friction);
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

    fn on_ladder(&self, terrain: &Terrain) -> bool {
        // EntitySpider.isOnLadder: any wall it walks into.
        let l = self.living().expect("a mob");
        if matches!(l.species, Species::Spider | Species::CaveSpider) {
            return l.collided_horizontally;
        }
        let bb = self.mob_bounds();
        let p = IVec3::new(
            self.position.x.floor() as i32,
            bb.min.y.floor() as i32,
            self.position.z.floor() as i32,
        );
        terrain.block(p) == block::LADDER
    }

    /// Entity.isOffsetPositionInLiquid, which is true when the moved box is free of blocks
    /// and liquid alike.
    fn offset_free(&self, offset: DVec3, terrain: &Terrain) -> bool {
        let bb = self.mob_bounds().offset(offset);
        colliders(terrain, bb).is_empty() && !environment::any_liquid(terrain, bb)
    }

    /// Entity.moveEntity with a step of half a block: webs, sliding along the boxes in its
    /// way (Y, X then Z), stepping up, the fall, footsteps, and the blocks it touches.
    pub(crate) fn move_entity(
        &mut self,
        mut delta: DVec3,
        world: &mut impl Surroundings,
    ) -> Walked {
        // The box stays where the last move left it; ySize eases the position up to it.
        let original = self.mob_bounds();
        let mut y_size = self.living().expect("a mob").y_size * 0.4;
        let start = self.position;
        if self.motion.in_web {
            self.motion.in_web = false;
            delta *= DVec3::new(0.25, f64::from(0.05_f32), 0.25);
            self.motion.velocity = DVec3::ZERO;
        }
        let wanted = delta;
        let terrain = world.terrain();
        let mut boxes = colliders(terrain, original.expand(delta));
        boxes.extend(world.vehicles(original.expand(delta)));
        let (mut bb, mut moved) = crate::player::clip(original, delta, &boxes);
        let stepping = self.motion.grounded || wanted.y != moved.y && wanted.y < 0.;
        if stepping && y_size < 0.05 && (wanted.x != moved.x || wanted.z != moved.z) {
            // Entity.stepHeight: an enderman's is a whole block.
            let enderman = self.living().expect("a mob").species == Species::Enderman;
            let step_height = if enderman { 1. } else { 0.5 };
            let up = DVec3::new(wanted.x, step_height, wanted.z);
            let mut boxes = colliders(terrain, original.expand(up));
            boxes.extend(world.vehicles(original.expand(up)));
            let (raised, step) = crate::player::clip(original, up, &boxes);
            let mut down = -step_height;
            for b in &boxes {
                down = b.calc_y_delta(raised, down);
            }
            let lowered = raised.offset(DVec3::Y * down);
            if moved.x * moved.x + moved.z * moved.z < step.x * step.x + step.z * step.z {
                moved = DVec3::new(step.x, down, step.z);
                bb = lowered;
                let fraction = bb.min.y - f64::from(bb.min.y as i32);
                if fraction > 0. {
                    y_size = (f64::from(y_size) + fraction + 0.01) as f32;
                }
            }
        }
        self.position = DVec3::new(
            (bb.min.x + bb.max.x) / 2.,
            bb.min.y - f64::from(y_size),
            (bb.min.z + bb.max.z) / 2.,
        );
        let horizontal = wanted.x != moved.x || wanted.z != moved.z;
        self.motion.grounded = wanted.y != moved.y && wanted.y < 0.;
        let grounded = self.motion.grounded;
        let l = self.living_mut();
        l.y_size = y_size;
        l.collided_horizontally = horizontal;
        // Entity.updateFallState.
        if grounded {
            if self.fall_distance > 0. {
                let distance = self.fall_distance;
                self.fall(distance, world);
                self.fall_distance = 0.;
            }
        } else if moved.y < 0. {
            self.fall_distance = (f64::from(self.fall_distance) - moved.y) as f32;
        }
        if wanted.x != moved.x {
            self.motion.velocity.x = 0.;
        }
        if wanted.y != moved.y {
            self.motion.velocity.y = 0.;
        }
        if wanted.z != moved.z {
            self.motion.velocity.z = 0.;
        }
        // Footsteps, and the block stepped on (a fence under it sounds instead); none while
        // riding.
        let (dx, dz) = (self.position.x - start.x, self.position.z - start.z);
        let riding = self.riding.is_some();
        let l = self.living_mut();
        let quiet = matches!(
            l.species,
            Species::Spider | Species::Wolf | Species::CaveSpider | Species::Silverfish
        );
        if !quiet && !riding {
            l.walked =
                (f64::from(l.walked) + f64::from((dx * dx + dz * dz).sqrt() as f32) * 0.6) as f32;
        }
        let mut walked = Walked(None);
        let feet = IVec3::new(
            self.position.x.floor() as i32,
            (self.position.y - f64::from(0.2_f32)).floor() as i32,
            self.position.z.floor() as i32,
        );
        let terrain = world.terrain();
        let mut id = terrain.block(feet);
        if terrain.block(feet - IVec3::Y) == block::FENCE {
            id = block::FENCE;
        }
        let snow = terrain.block(feet + IVec3::Y) == block::SNOW;
        let l = self.living_mut();
        // EntitySpider.canTriggerWalking is false: no steps, and nothing trampled.
        let steps = !quiet && !riding;
        if steps && l.walked > l.next_step as f32 && id > 0 {
            l.next_step += 1;
            let shown = if snow { block::SNOW } else { id };
            if (snow || !block_update::liquid(id))
                && let Some(sound) = crate::sound_rules::block(
                    shown,
                    crate::sound_rules::BlockEvent::Step,
                    self.position,
                )
            {
                world.sound(sound);
            }
            walked = Walked(Some((id, feet)));
        }
        // Block.onEntityCollidedWithBlock.
        let touching = self.mob_bounds().inflate(DVec3::splat(-0.001));
        let cells: Vec<IVec3> = environment::blocks(touching).collect();
        for &p in &cells {
            match world.terrain().block(p) {
                // EntitySpider.setInWeb of Release 1.0: webs do not hold a cave spider.
                block::COBWEB
                    if self.living().is_some_and(|l| l.species == Species::CaveSpider) => {}
                block::COBWEB => self.motion.in_web = true,
                block::SOULSAND => {
                    self.motion.velocity.x *= 0.4;
                    self.motion.velocity.z *= 0.4;
                }
                block::CACTUS => {
                    self.attack_mob(None, 1, world);
                }
                _ => {}
            }
        }
        // Burning, and water or rain putting it out.
        let at = self.position.floor().as_ivec3();
        let wet = self.living().expect("a mob").in_water || world.rained_on(at);
        let burning = cells.iter().any(|&p| {
            let id = world.terrain().block(p);
            id == block::FIRE || block_update::lava(id)
        });
        if burning {
            // Entity.dealFireDamage.
            if !self.living().expect("a mob").species.fireproof() {
                self.burn(1, world);
            }
            if !wet {
                self.fire += 1;
                if self.fire == 0 {
                    self.fire = 300;
                }
            }
        } else if self.fire <= 0 {
            self.fire = -1;
        }
        if wet && self.fire > 0 {
            let l = self.living_mut();
            let pitch = 1.6 + (l.rand.float() - l.rand.float()) * 0.4;
            say(world, "random.fizz", 0.7, pitch, self.position);
            self.fire = -1;
        }
        walked
    }

    /// EntityLiving.fall: the rider falls as far (Entity.fall), then past three blocks it
    /// hurts, with the landing sound. Chickens flutter, rider and all.
    pub(crate) fn fall(&mut self, distance: f32, world: &mut impl Surroundings) {
        // EntityChicken and EntityFlying.fall.
        if matches!(
            self.living().expect("a mob").species,
            Species::Chicken | Species::Ghast | Species::SnowGolem | Species::Blaze | Species::MagmaCube
        ) {
            return;
        }
        if let Some(rider) = self.rider {
            world.rider_fall(rider, distance);
        }
        let damage = (distance - 3.).ceil() as i32;
        if damage > 0 {
            self.attack_mob(None, damage, world);
            let below = IVec3::new(
                self.position.x.floor() as i32,
                (self.position.y - f64::from(0.2_f32)).floor() as i32,
                self.position.z.floor() as i32,
            );
            let id = world.terrain().block(below);
            if let Some(sound) =
                crate::sound_rules::block(id, crate::sound_rules::BlockEvent::Land, self.position)
            {
                world.sound(sound);
            }
        }
    }
}
