//! Release 1.0's potion effects on a mob: which it takes, and what they do to it each tick.

use super::*;
use crate::gameplay::effects::Effect;

/// Potion.performEffect's 6 << amplifier of Instant Health and Damage, or func_40613_a's
/// `share` of it.
pub(crate) fn at_once(amplifier: u8, share: f64) -> i32 {
    (share * f64::from(6 << amplifier.min(24)) + 0.5) as i32
}

impl Species {
    /// EntityLiving.func_40122_aP: healing hurts it and harm heals it.
    pub(crate) fn undead(self) -> bool {
        matches!(self, Self::Zombie | Self::Skeleton | Self::PigZombie)
    }

    /// EntityLiving.func_40126_a: whether an effect takes at all.
    fn takes(self, effect: Effect) -> bool {
        match effect {
            Effect::Regeneration => !self.undead(),
            // EntitySpider's own.
            Effect::Poison => !self.undead() && self != Self::Spider,
            _ => true,
        }
    }
}

impl Living {
    /// EntityLiving.getMaxHealth: what a new one has, or 20 for a tame wolf.
    fn most_health(&self) -> i32 {
        match self.species {
            Species::Slime => i32::from(self.flags) * i32::from(self.flags),
            Species::Wolf if self.flags & 4 != 0 => 20,
            species => (mob(species, DVec3::ZERO, 0., 0).living()).map_or(20, |own| own.health),
        }
    }

    /// EntityLiving.heal.
    fn heal(&mut self, amount: i32) {
        if self.health > 0 {
            let most = self.most_health().max(self.health);
            self.health = self.health.saturating_add(amount).min(most);
            self.hearts = 10;
        }
    }

    /// EntityLiving.func_40128_b.
    pub(super) fn resisted(&mut self, amount: i32) -> i32 {
        self.effects.resist(amount, &mut self.remainder)
    }
}

impl Entity {
    /// EntityLiving.addPotionEffect.
    pub(crate) fn affect(&mut self, effect: Effect, ticks: i32, amplifier: u8) {
        let l = self.living_mut();
        if l.health > 0 && ticks > 0 && l.species.takes(effect) {
            l.effects.add(effect, ticks, amplifier);
        }
    }

    /// Instant Health and Damage of `amount`, each the other for the undead.
    pub(crate) fn affect_at_once(
        &mut self,
        effect: Effect,
        amount: i32,
        by: Option<Attacker>,
        world: &mut impl Surroundings,
    ) {
        let l = self.living_mut();
        let heals = match effect {
            Effect::Heal => !l.species.undead(),
            Effect::Harm => l.species.undead(),
            _ => return,
        };
        if heals {
            l.heal(amount);
        } else {
            self.attack_mob(by, amount, world);
        }
    }

    /// attackEntityFrom by a DamageSource of fire (func_40543_k), which one that resists
    /// fire does not feel.
    pub(crate) fn burn(&mut self, amount: i32, world: &mut impl Surroundings) {
        let l = self.living_mut();
        if !l.effects.has(Effect::FireResistance) {
            self.attack_mob(None, amount, world);
        }
    }

    /// EntityLiving.updatePotionEffects. Nothing is drawn for a mob with no effect.
    pub(super) fn tick_effects(&mut self, world: &mut impl Surroundings) {
        let l = self.living_mut();
        if l.effects.is_empty() {
            return;
        }
        for (effect, amplifier) in l.effects.tick() {
            let l = self.living_mut();
            match effect {
                Effect::Regeneration if l.health < l.most_health() => l.heal(1),
                Effect::Poison if l.health > 1 => {
                    self.attack_mob(None, 1, world);
                }
                Effect::Heal | Effect::Harm => {
                    self.affect_at_once(effect, at_once(amplifier, 1.), None, world);
                }
                _ => {}
            }
        }
        let (width, height) = self.size();
        let position = self.position;
        let l = self.living_mut();
        if let Some(color) = l.effects.mixed()
            && l.rand.int(2) == 1
        {
            let at = DVec3::new(
                (l.rand.double() - 0.5) * f64::from(width),
                l.rand.double() * f64::from(height),
                (l.rand.double() - 0.5) * f64::from(width),
            );
            let color = DVec3::from_array(color.map(f64::from));
            world.particle(
                crate::ambient_particles::Spawned::MobSpell,
                position + at,
                color,
            );
        }
    }
}
