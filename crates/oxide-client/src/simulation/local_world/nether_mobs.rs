//! What the world does for the Nether's mobs of Release 1.0: the monsters of a fortress, and
//! a blaze's small fireballs.

use super::*;
use crate::{
    world_mobs::{Species, Surroundings},
};

impl LocalWorld {
    /// Whether the Nether's fortresses have monsters of their own here: they are built, and
    /// the rules have one of the two that Release 1.0 put there. Without either, a fortress
    /// has the Nether's own mobs, as before there were any.
    pub(super) fn fortress_mobs(&self) -> bool {
        let late = &self.rules.mobs.late;
        self.in_nether() && (late.blaze || late.magma_cube) && self.rules.worldgen.nether_fortresses
    }

    /// ChunkProviderHell.func_40377_a and World.func_40474_a: the mob of a pack whose first
    /// would stand at `p`. Inside a fortress it is picked by MapGenNetherBridge's own list,
    /// without what the rules have not; elsewhere it is the `chosen` one of the Nether's.
    pub(super) fn fortress_mob(&mut self, p: IVec3, chosen: Species) -> Species {
        if !crate::worldgen::structures::in_fortress(&self.generator, p) {
            return chosen;
        }
        let mobs = &self.rules.mobs;
        let list = [
            (Species::Blaze, 10, mobs.late.blaze),
            (Species::PigZombie, 10, mobs.zombie_pigman.enabled),
            (Species::MagmaCube, 3, mobs.late.magma_cube),
        ];
        let listed = || list.iter().filter(|(.., on)| *on);
        let total: i32 = listed().map(|(_, weight, _)| weight).sum();
        let mut pick = self.random.int(total.max(1) as u32) as i32;
        for (species, weight, _) in listed() {
            pick -= weight;
            if pick < 0 {
                return *species;
            }
        }
        chosen
    }

    /// EntitySnowball.func_40078_a: a snowball hurts a blaze by 3, and nothing else by
    /// anything; EntityEgg's never does.
    pub(super) fn thrown_damage(&self, thrown: &Entity, target: Target) -> i32 {
        let blaze = || self.body(target).and_then(|b| b.species) == Some(Species::Blaze);
        match thrown.kind {
            Kind::Thrown { egg: false, .. } if blaze() => 3,
            _ => 0,
        }
    }

    /// EntityFireball.onUpdate of Release 1.0 with EntitySmallFireball.func_40071_a: it is
    /// gone with its blaze; what it meets it hurts by 5 and sets burning for five seconds,
    /// or, a block, it lights the side it came to.
    pub(super) fn tick_small_fireball(&mut self, id: i32) {
        let mut entity = self.entities.remove(&id).expect("ticked by ID");
        self.flight_start(&mut entity);
        entity.fire = entity.fire.max(20);
        let a = entity.flight_mut().expect("a fireball");
        a.air_ticks += 1;
        let owner = a.owner;
        entity.dead |= match owner {
            Some(Target::Entity(owner)) => self.entities.get(&owner).is_none_or(|e| e.dead),
            Some(Target::Player) => false,
            None => true,
        };
        let from = entity.position;
        let mut to = from + entity.motion.velocity;
        let block_hit = crate::targeting::trace_solid(&self.terrain, from, to);
        if let Some(hit) = &block_hit {
            to = from + (to - from).normalize() * hit.distance;
        }
        if let Some(target) = self.projectile_target(&entity, from, to) {
            self.scorch(&mut entity, target);
            entity.dead = true;
        } else if let Some(hit) = block_hit {
            let beside = hit.pos + delta(hit.face.min(5));
            if self.terrain.block(beside) == block::AIR {
                self.set_block(beside, block::FIRE, 0);
            }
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

    /// A small fireball on `target`: nothing to what fire can't hurt.
    fn scorch(&mut self, ball: &mut Entity, target: Target) {
        let fireproof = self
            .body(target)
            .and_then(|b| b.species)
            .is_some_and(Species::fireproof);
        if fireproof {
            return;
        }
        let shooter = ball.flight_mut().and_then(|a| a.owner);
        let at = shooter.and_then(|o| self.body(o)).map(|b| b.position);
        let a = ball.flight_mut().expect("a fireball");
        a.owner_at = at.unwrap_or(a.owner_at);
        let by = shooter.map(|who| Attacker {
            at: a.owner_at,
            who: Some(who),
        });
        let monster = a.owner_monster;
        if !self.hit(target, by, 5, monster) {
            return;
        }
        match target {
            Target::Player => self.player.fire = self.player.fire.max(100),
            Target::Entity(id) => {
                if let Some(e) = self.entities.get_mut(&id) {
                    e.fire = e.fire.max(100);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
