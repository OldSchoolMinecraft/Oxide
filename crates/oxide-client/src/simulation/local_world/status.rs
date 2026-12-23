//! What Release 1.0's potion effects do to the player and the mobs of a singleplayer world
//! (Potion.performEffect, EntityLiving.updatePotionEffects), and the foods that give them.
//! Which there are, how long they last and how much they change is `effects`.

use super::*;
use crate::{
    ambient_particles::Spawned,
    gameplay::effects::Effect,
    late,
    rules::Age,
    world_mobs::{Attacker, Target},
};

/// ItemBucketMilk's item.
pub(super) const MILK: u16 = 335;

/// ItemFood.setPotionEffect of Item's foods: the effect, its seconds, and how often it comes.
/// The golden apple's is for whoever plays by `mechanics.golden_apple`'s modern way.
fn food_effect(id: u16, golden: Age) -> Option<(Effect, i32, f32)> {
    if id == 322 {
        return (golden == Age::Modern).then_some((Effect::Regeneration, 30, 1.));
    }
    if !late::known() {
        return None;
    }
    match id {
        late::RAW_CHICKEN => Some((Effect::Hunger, 30, 0.3)),
        late::ROTTEN_FLESH => Some((Effect::Hunger, 30, 0.8)),
        late::SPIDER_EYE => Some((Effect::Poison, 5, 1.)),
        _ => None,
    }
}

impl LocalWorld {
    /// EntityLiving.addPotionEffect on the player: `ticks` of it, `amplifier` from 0. One done
    /// at once (Instant Health and Damage) is given a tick. Nothing on the dead.
    pub(crate) fn affect_player(&mut self, effect: Effect, ticks: i32, amplifier: u8) {
        if self.player.health > 0 && ticks > 0 {
            self.player.effects.add(effect, ticks, amplifier);
        }
    }

    /// EntityLiving.addPotionEffect on a mob, which may be proof against it.
    pub(crate) fn affect_mob(&mut self, id: i32, effect: Effect, ticks: i32, amplifier: u8) {
        if let Some(mob) = (self.entities.get_mut(&id)).filter(|e| e.living().is_some()) {
            mob.affect(effect, ticks, amplifier);
        }
    }

    /// Potion.func_40613_a: the whole of Instant Health or Instant Damage at once, or the
    /// `share` of it that reaches as far as `target` is from a splash, thrown by `by`.
    pub(crate) fn affect_at_once(
        &mut self,
        target: Target,
        effect: Effect,
        amplifier: u8,
        share: f64,
        by: Option<Attacker>,
    ) {
        let amount = crate::world_mobs::at_once(amplifier, share);
        match (target, effect) {
            (Target::Player, Effect::Heal) => {
                self.heal(i16::try_from(amount).unwrap_or(i16::MAX));
            }
            (Target::Player, Effect::Harm) => {
                self.attack_from(by, amount, false, life::Source::Magic);
            }
            (Target::Entity(id), _) => {
                if let Some(mut mob) = self.entities.remove(&id) {
                    if mob.living().is_some() {
                        mob.affect_at_once(effect, amount, by, self);
                    }
                    self.entities.insert(id, mob);
                }
            }
            _ => {}
        }
    }

    /// EntityLiving.updatePotionEffects for the player: what is on it acts and runs down, and
    /// a speck of the effects' colour rises from it every other tick. The random draws of it
    /// are only made while there is an effect, so that a world without them has its own.
    pub(super) fn tick_player_effects(&mut self) {
        if self.player.effects.is_empty() {
            return;
        }
        for (effect, amplifier) in self.player.effects.tick() {
            match effect {
                Effect::Regeneration if self.player.health < 20 => self.heal(1),
                Effect::Poison if self.player.health > 1 => {
                    self.attack_from(None, 1, false, life::Source::Magic);
                }
                Effect::Hunger => self.exhaust(0.025 * (f32::from(amplifier) + 1.)),
                Effect::Heal | Effect::Harm => {
                    self.affect_at_once(Target::Player, effect, amplifier, 1., None);
                }
                _ => {}
            }
        }
        if let Some(color) = self.player.effects.mixed()
            && self.player_random.int(2) == 1
        {
            let r = &mut self.player_random;
            let at = DVec3::new(
                (r.double() - 0.5) * f64::from(0.6_f32),
                r.double() * f64::from(1.8_f32),
                (r.double() - 0.5) * f64::from(0.6_f32),
            );
            let color = DVec3::from_array(color.map(f64::from));
            self.particle(Spawned::MobSpell, self.player.feet + at, color);
        }
    }

    /// DamageSource.func_40543_k's hurts, of fire and lava, do nothing to who resists fire.
    pub(super) fn resists_fire(&self) -> bool {
        self.player.effects.has(Effect::FireResistance)
    }

    /// Whether anything in this world gives an effect, and so milk is for drinking
    /// (ItemBucketMilk) and not for pouring out.
    pub(super) fn milk_is_drunk(&self) -> bool {
        use late::Group;
        let mechanics = &self.rules.mechanics;
        mechanics.golden_apple == Age::Modern
            || self.rules.mobs.late.cave_spider
            || [Group::Brewing, Group::Meats, Group::MonsterItems]
                .into_iter()
                .any(|group| mechanics.late.has(group))
            || !self.player.effects.is_empty()
    }

    /// ItemBucketMilk.onFoodEaten: every effect gone, and the bucket empty.
    pub(super) fn drink_milk(&mut self, slot: &mut Option<ItemStack>) {
        self.player.effects.clear();
        *slot = Some(ItemStack {
            id: 325,
            count: 1,
            damage: 0,
            enchants: Default::default(),
        });
    }

    /// The end of ItemFood.onFoodEaten: the effect the food has, if its chance comes.
    pub(super) fn food_affects(&mut self, id: u16) {
        if let Some((effect, seconds, chance)) = food_effect(id, self.rules.mechanics.golden_apple)
            && self.random.float() < chance
        {
            self.affect_player(effect, seconds * 20, 0);
        }
    }
}

#[cfg(test)]
mod tests;
