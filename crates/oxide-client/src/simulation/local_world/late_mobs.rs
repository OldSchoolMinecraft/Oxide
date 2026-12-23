//! What the world does for the mobs of Beta 1.8 and Release 1.0 (`world_mobs::late`): a snow
//! golem raised, silverfish let out of their stone, a mooshroom shorn, and what is shot at an
//! enderman.

use super::*;
use crate::{
    gameplay::effects::Effect,
    generation::Biome,
    late,
    world_mobs::{Species, late::LateWorld, new_mob},
};

impl LateWorld for LocalWorld {
    fn gaze(&self) -> DVec3 {
        crate::world_mobs::look(self.player.yaw, self.player.pitch)
    }
    fn helmet(&self) -> Option<u16> {
        self.player.slots[5].map(|stack| stack.id)
    }
    fn put_block(&mut self, p: IVec3, id: u8, meta: u8) {
        self.set_block(p, id, meta);
    }
    fn block_exists(&self, p: IVec3) -> bool {
        (0..128).contains(&p.y) && self.terrain.chunks.contains_key(&chunk_of(p))
    }
    fn aux_effect(&mut self, id: i32, p: IVec3, data: i32) {
        self.effects.push((id, p, data));
    }
    fn free_silverfish(&mut self, p: IVec3) {
        self.release_silverfish(p);
    }
    fn poison_player(&mut self, effect: Effect, ticks: i32, amplifier: u8) {
        self.affect_player(effect, ticks, amplifier);
    }
    fn warmth(&self, x: i32, z: i32) -> (f32, f32) {
        let own = |id| crate::worldgen::layered::table::biome(id).temperature;
        if self.in_nether() {
            // BiomeGenBase.hell, and WorldProviderHell's manager.
            return (own(8), 1.);
        }
        if let Some(land) = &self.generator.land {
            return (own(land.biome_at(x, z)), land.temperature_at(x, z));
        }
        // Climate terrain: the biome of Release 1.0's that Beta's stands for.
        let warmth = own(match Biome::of(&self.generator.climate, x, z) {
            Biome::Plains | Biome::Savanna | Biome::Shrubland => 1,
            Biome::Desert => 2,
            Biome::Forest | Biome::SeasonalForest | Biome::Rainforest => 4,
            Biome::Taiga => 5,
            Biome::Swampland => 6,
            Biome::Tundra => 12,
        });
        (warmth, warmth.min(1.))
    }
    fn monsters_in(&self, bb: BoundingBox) -> Vec<i32> {
        (self.entities.iter())
            .filter(|(_, e)| {
                e.living().is_some_and(|l| l.species.monster()) && e.bounds().intersects(bb)
            })
            .map(|(&id, _)| id)
            .collect()
    }
}

impl LocalWorld {
    /// BlockSilverfish.onBlockDestroyedByPlayer: the silverfish that was in the stone at `at`
    /// comes out, if the world has them.
    pub(crate) fn release_silverfish(&mut self, at: IVec3) {
        if !self.rules.mobs.late.silverfish || !late::known() {
            return;
        }
        let feet = at.as_dvec3() + DVec3::new(0.5, 0., 0.5);
        let mut fish = self.at_rest(Species::Silverfish, feet);
        fish.puffs(self);
        self.add_entity(fish);
    }

    /// BlockPumpkin.onBlockAdded, the blocks taken away: the snow golem where they stood, `p`
    /// being where the pumpkin was, in a cloud of snow.
    pub(super) fn raise_snow_golem(&mut self, p: IVec3) {
        let feet = p.as_dvec3() + DVec3::new(0.5, -1.95, 0.5);
        let golem = self.at_rest(Species::SnowGolem, feet);
        self.add_entity(golem);
        for _ in 0..120 {
            let at = DVec3::new(
                f64::from(p.x) + self.random.double(),
                f64::from(p.y - 2) + self.random.double() * 2.5,
                f64::from(p.z) + self.random.double(),
            );
            let fleck = crate::ambient_particles::Spawned::SnowballPoof;
            self.particle(fleck, at, DVec3::ZERO);
        }
    }

    /// A new mob set down facing south (setLocationAndAngles with no turn).
    fn at_rest(&mut self, species: Species, feet: DVec3) -> Entity {
        let seed = self.seed_entity();
        let mut mob = new_mob(species, feet, seed, self);
        mob.yaw = 0.;
        mob.living_mut().previous_yaw = 0.;
        mob
    }

    /// EntityMooshroom.interact with the shears: a cow in its place, as hurt as it was, and
    /// five red mushrooms.
    pub(super) fn shear_mooshroom(&mut self, mob: &mut Entity) {
        mob.dead = true;
        let mut cow = self.at_rest(Species::Cow, mob.position);
        (cow.yaw, cow.pitch, cow.previous) = (mob.yaw, mob.pitch, mob.position);
        let old = mob.living().expect("a mooshroom");
        let l = cow.living_mut();
        (l.health, l.body_yaw) = (old.health, old.body_yaw);
        (l.previous_body_yaw, l.previous_yaw) = (old.body_yaw, mob.yaw);
        self.add_entity(cow);
        let height = f64::from(Species::Mooshroom.size().1);
        // "largeexplode", which Oxide draws as the puff it has.
        let puff = crate::ambient_particles::Spawned::Explode;
        self.particle(puff, mob.position + DVec3::Y * height / 2., DVec3::ZERO);
        for _ in 0..5 {
            let mushroom = ItemStack {
                id: block::RED_MUSHROOM.into(),
                count: 1,
                damage: 0,
                enchants: Default::default(),
            };
            self.new_item(mob.position + DVec3::Y * height, mushroom, None, 0);
        }
    }

    /// `Surroundings::hit` of what was shot or thrown (EntityDamageSourceIndirect), which an
    /// enderman is not there for.
    pub(super) fn hit_from_afar(
        &mut self,
        target: Target,
        by: Option<Attacker>,
        amount: i32,
        monster: bool,
    ) -> bool {
        if let Target::Entity(id) = target
            && let Some(mut mob) = self.entities.remove(&id)
        {
            let gone = mob.dodge(self);
            self.entities.insert(id, mob);
            if let Some(gone) = gone {
                return gone;
            }
        }
        crate::world_mobs::Surroundings::hit(self, target, by, amount, monster)
    }

    /// EntitySilverfish.getCanSpawnHere once its place is clear: on stone or in the dark, and
    /// nobody within 5 blocks.
    pub(super) fn silverfish_may_spawn(&mut self, at: DVec3, p: IVec3) -> bool {
        let quiet = self.terrain.block(p - IVec3::Y) == block::STONE
            || crate::world_mobs::Surroundings::brightness(self, p) <= 0.5;
        quiet && self.difficulty > 0 && self.eyes().distance_squared(at) >= 25.
    }
}

#[cfg(test)]
mod tests;
