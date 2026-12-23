//! Experience of Release 1.0 (`mechanics.experience`): the orbs, the player's levels, and what
//! a death leaves of them. Beta 1.8.1 had levels too, by a curve of its own that nothing spent
//! them on; every world with the rule has Release 1.0's.

use super::*;
use crate::world_save::Experience;

/// What of experience the world keeps between ticks, and nothing saves.
#[derive(Default)]
pub(super) struct State {
    /// EntityPlayer.xpCooldown: ticks to the next orb the player can take.
    cooldown: i32,
    /// The mob now ticking, while it is a tame wolf: what it bites is the player's kill.
    pub(super) wolf: Option<i32>,
}

/// EntityXPOrb.getXPSplit's sizes, the greatest first.
const SIZES: [i32; 10] = [2477, 1237, 617, 307, 149, 73, 37, 17, 7, 3];

/// EntityXPOrb.getXPSplit: the greatest orb there is in `amount`.
fn split(amount: i32) -> i32 {
    SIZES.into_iter().find(|&size| amount >= size).unwrap_or(1)
}

/// EntityXPOrb.getTextureByXP: which of `item/xporb.png`'s pictures an orb has.
pub(crate) fn picture(value: i32) -> i32 {
    SIZES
        .iter()
        .position(|&size| value >= size)
        .map_or(0, |at| 10 - at as i32)
}

impl Experience {
    /// EntityPlayer.xpBarCap: the experience from this level to the next.
    fn cap(self) -> i32 {
        7 + (self.level * 7 >> 1)
    }

    /// EntityPlayer.increaseXP.
    pub(crate) fn add(&mut self, amount: i32) {
        self.progress += amount as f32 / self.cap() as f32;
        self.total = self.total.saturating_add(amount);
        while self.progress >= 1. {
            self.progress -= 1.;
            self.level += 1;
        }
    }
}

impl LocalWorld {
    /// Orbs worth `amount` together, at `at`, as EntityLiving leaves them. Nothing in a world
    /// without experience, which draws no random number for it either.
    pub(crate) fn drop_experience(&mut self, at: DVec3, mut amount: i32) {
        if !self.rules.mechanics.experience {
            return;
        }
        while amount > 0 {
            let value = split(amount);
            amount -= value;
            // The EntityXPOrb constructor: Math.random picks the yaw, then the motion.
            let yaw = (self.math.double() * 360.) as f32;
            let across = |math: &mut JavaRandom| {
                let part = math.double() * f64::from(0.2_f32) - f64::from(0.1_f32);
                f64::from(part as f32 * 2.)
            };
            let x = across(&mut self.math);
            let y = f64::from((self.math.double() * 0.2) as f32 * 2.);
            let z = across(&mut self.math);
            let seed = self.seed_entity();
            let orb = Entity::orb(at, value, DVec3::new(x, y, z), yaw, seed);
            self.add_entity(orb);
        }
    }

    /// EntityLiving.func_40120_m_ for the player: seven a level, a hundred at most, once it
    /// has been dead for 20 ticks. The levels are gone with it, but where items are kept.
    pub(super) fn leave_own_experience(&mut self) {
        if !self.rules.mechanics.experience || self.cheats.keep_items {
            return;
        }
        let had = std::mem::take(&mut self.player.experience);
        // posY of a dead player: 0.1 up.
        let at = self.player.feet + DVec3::Y * f64::from(0.1_f32);
        self.drop_experience(at, had.level.saturating_mul(7).min(100));
    }

    /// EntityXPOrb.onCollideWithPlayer for the orbs in `reach`: one, and none for two ticks
    /// after it.
    pub(super) fn take_orbs(&mut self, reach: BoundingBox) {
        self.experience.cooldown = (self.experience.cooldown - 1).max(0);
        if self.experience.cooldown > 0 {
            return;
        }
        let Some((id, value)) = self.entities.iter().find_map(|(&id, e)| match e.kind {
            Kind::Orb { value, .. } if !e.dead && e.bounds().intersects(reach) => Some((id, value)),
            _ => None,
        }) else {
            return;
        };
        self.experience.cooldown = 2;
        if let Some(mut orb) = self.entities.remove(&id) {
            let r = &mut orb.motion;
            let pitch = 0.5 * ((r.random() - r.random()) * 0.7 + 1.8);
            let sound = crate::sound_rules::Sound::new("random.orb", 0.1, pitch, orb.position);
            self.sound(sound);
        }
        self.gone.push((id, true));
        self.player.experience.add(value);
    }

    /// EntityXPOrb.onUpdate: Entity.onEntityUpdate, then it falls, is thrown up by lava and
    /// out of blocks, flies to a player within 8 blocks, moves and bounces, and is gone after
    /// five minutes.
    pub(super) fn tick_orb(&mut self, id: i32) {
        let Some(mut orb) = self.entities.remove(&id) else {
            return;
        };
        // The rule went off with orbs lying about.
        orb.dead |= !self.rules.mechanics.experience;
        let bb = orb.bounds();
        let (in_water, current) = crate::movement_environment::water_current_box(&self.terrain, bb);
        if in_water {
            orb.motion.velocity += current;
            orb.fall_distance = 0.;
            orb.fire = 0;
        }
        if orb.fire > 0 {
            if orb.fire % 20 == 0 {
                orb.hurt(1);
            }
            orb.fire -= 1;
        }
        // Entity.handleLavaMovement: the box less 0.1 across and 0.4 up and down.
        let inset = DVec3::new(0.1_f32.into(), 0.4_f32.into(), 0.1_f32.into());
        let inner = BoundingBox {
            min: bb.min + inset,
            max: bb.max - inset,
        };
        let lava = |terrain: &Terrain, p| crate::movement_environment::lava(terrain.block(p));
        if crate::movement_environment::blocks(inner).any(|p| lava(&self.terrain, p)) {
            orb.hurt(4);
            orb.fire = 600;
        }
        if orb.position.y < -64. {
            orb.dead = true;
        }
        orb.motion.velocity.y -= f64::from(0.03_f32);
        if lava(&self.terrain, orb.position.floor().as_ivec3()) {
            let r = &mut orb.motion;
            let x = f64::from((r.random() - r.random()) * 0.2);
            let z = f64::from((r.random() - r.random()) * 0.2);
            r.velocity = DVec3::new(x, f64::from(0.2_f32), z);
            let pitch = 2. + r.random() * 0.4;
            let sound = crate::sound_rules::Sound::new("random.fizz", 0.4, pitch, orb.position);
            self.sound(sound);
        }
        self.push_out_of_blocks(&mut orb);
        // World.getClosestPlayerToEntity within 8, and getEyeHeight's 0.12 over posY.
        let eyes = self.eyes();
        if self.life.death_time <= 20 && eyes.distance_squared(orb.position) < 64. {
            let to = (eyes + DVec3::Y * f64::from(0.12_f32) - orb.position) / 8.;
            let far = to.length();
            let pull = 1. - far;
            if pull > 0. && far > 0. {
                orb.motion.velocity += to / far * (pull * pull) * 0.1;
            }
        }
        self.move_orb(&mut orb);
        let at = orb.position.floor().as_ivec3();
        let wet = in_water || self.blocks(|b| b.rained_on(at));
        // The end of Entity.moveEntity: fire or lava burns it, and water puts it out.
        let inside = orb.bounds().inflate(DVec3::splat(-0.001));
        let burning = crate::movement_environment::blocks(inside).any(|p| {
            self.terrain.block(p) == block::FIRE
                || crate::movement_environment::lava(self.terrain.block(p))
        });
        if burning {
            orb.hurt(1);
            if !wet {
                orb.fire += 1;
                if orb.fire == 0 {
                    orb.fire = 300;
                }
            }
        } else if orb.fire <= 0 {
            orb.fire = -1;
        }
        if wet && orb.fire > 0 {
            let r = &mut orb.motion;
            let pitch = 1.6 + (r.random() - r.random()) * 0.4;
            let sound = crate::sound_rules::Sound::new("random.fizz", 0.7, pitch, orb.position);
            self.sound(sound);
            orb.fire = -1;
        }
        if let Kind::Orb { age, color, .. } = &mut orb.kind {
            *color = color.wrapping_add(1);
            *age += 1;
            if *age >= 6000 {
                orb.dead = true;
            }
        }
        self.entities.insert(id, orb);
    }

    /// Entity.pushOutOfBlocks: out of a full cube by its nearest open side.
    fn push_out_of_blocks(&self, orb: &mut Entity) {
        let cell = orb.position.floor().as_ivec3();
        let solid = |p| block_update::normal(self.terrain.block(p));
        if !solid(cell) {
            return;
        }
        let part = orb.position - cell.as_dvec3();
        let mut nearest = None;
        let mut least = 9999.;
        for (side, distance) in [
            (IVec3::NEG_X, part.x),
            (IVec3::X, 1. - part.x),
            (IVec3::NEG_Y, part.y),
            (IVec3::Y, 1. - part.y),
            (IVec3::NEG_Z, part.z),
            (IVec3::Z, 1. - part.z),
        ] {
            if !solid(cell + side) && distance < least {
                (nearest, least) = (Some(side), distance);
            }
        }
        let speed = f64::from(orb.motion.random() * 0.2 + 0.1);
        if let Some(side) = nearest {
            for axis in 0..3 {
                if side[axis] != 0 {
                    orb.motion.velocity[axis] = speed * f64::from(side[axis]);
                }
            }
        }
    }

    /// Entity.moveEntity for an orb, and the drag and the bounce EntityXPOrb.onUpdate ends in.
    fn move_orb(&mut self, orb: &mut Entity) {
        let mut wanted = orb.motion.velocity;
        if std::mem::take(&mut orb.motion.in_web) {
            wanted *= DVec3::new(0.25, f64::from(0.05_f32), 0.25);
            orb.motion.velocity = DVec3::ZERO;
        }
        let bb = orb.bounds();
        let mut boxes = crate::world_mobs::colliders(&self.terrain, bb.expand(wanted));
        boxes.extend(crate::world_mobs::Surroundings::vehicles(
            self,
            bb.expand(wanted),
        ));
        let (_, moved) = crate::player::clip(bb, wanted, &boxes);
        orb.position += moved;
        orb.motion.grounded = moved.y != wanted.y && wanted.y < 0.;
        for axis in 0..3 {
            if moved[axis] != wanted[axis] {
                orb.motion.velocity[axis] = 0.;
            }
        }
        // Block.onEntityCollidedWithBlock: webs, soul sand and cactus.
        let inside = orb.bounds().inflate(DVec3::splat(-0.001));
        for p in crate::movement_environment::blocks(inside) {
            match self.terrain.block(p) {
                block::COBWEB => orb.motion.in_web = true,
                block::SOULSAND => {
                    orb.motion.velocity.x *= 0.4;
                    orb.motion.velocity.z *= 0.4;
                }
                block::CACTUS => orb.hurt(1),
                _ => {}
            }
        }
        let drag = if orb.motion.grounded {
            let below = DVec3::new(orb.position.x, orb.bounds().min.y, orb.position.z);
            let under = self.terrain.block(below.floor().as_ivec3() - IVec3::Y);
            block::material::get_slipperiness(under) * 0.98_f32
        } else {
            0.98_f32
        };
        orb.motion.velocity *= DVec3::new(drag.into(), f64::from(0.98_f32), drag.into());
        if orb.motion.grounded {
            orb.motion.velocity.y *= -f64::from(0.9_f32);
        }
    }

    /// The `xp` command.
    pub(crate) fn give_experience(&mut self, amount: i32) -> bool {
        if !self.rules.mechanics.experience {
            return false;
        }
        self.player.experience.add(amount.clamp(0, 100_000));
        true
    }
}

#[cfg(test)]
pub(super) mod tests;
