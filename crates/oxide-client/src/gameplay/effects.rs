//! Release 1.0's potion effects (Potion, PotionEffect): what is on a living thing, for how
//! long and how strongly. Plain data and its timing; what an effect does is the simulation's.
// The parts that give and read effects each use some of this.
#![allow(dead_code)]
use crate::nbt::Tag;

/// Potion.potionTypes, by Release 1.0's own numbers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[repr(u8)]
pub enum Effect {
    Speed = 1,
    Slowness,
    Haste,
    MiningFatigue,
    Strength,
    Heal,
    Harm,
    Jump,
    Nausea,
    Regeneration,
    Resistance,
    FireResistance,
    WaterBreathing,
    Invisibility,
    Blindness,
    NightVision,
    Hunger,
    Weakness,
    Poison,
}

impl Effect {
    pub const ALL: [Self; 19] = [
        Self::Speed,
        Self::Slowness,
        Self::Haste,
        Self::MiningFatigue,
        Self::Strength,
        Self::Heal,
        Self::Harm,
        Self::Jump,
        Self::Nausea,
        Self::Regeneration,
        Self::Resistance,
        Self::FireResistance,
        Self::WaterBreathing,
        Self::Invisibility,
        Self::Blindness,
        Self::NightVision,
        Self::Hunger,
        Self::Weakness,
        Self::Poison,
    ];

    pub fn of(id: u8) -> Option<Self> {
        Self::ALL.into_iter().find(|effect| *effect as u8 == id)
    }

    /// Potion.isReady: whether it does something on this tick of its time left.
    pub fn acts(self, left: i32, amplifier: u8) -> bool {
        match self {
            Self::Regeneration | Self::Poison => {
                let every = 25 >> amplifier.min(31);
                every == 0 || left % every == 0
            }
            // PotionHealth.isReady: those done at once are done on every tick they are on,
            // and are given one.
            Self::Heal | Self::Harm => left >= 1,
            Self::Hunger => true,
            _ => false,
        }
    }

    /// Its name, as Release 1.0's en_US.lang has it.
    pub fn name(self) -> &'static str {
        match self {
            Self::Speed => "Speed",
            Self::Slowness => "Slowness",
            Self::Haste => "Haste",
            Self::MiningFatigue => "Mining Fatigue",
            Self::Strength => "Strength",
            Self::Heal => "Instant Health",
            Self::Harm => "Instant Damage",
            Self::Jump => "Jump Boost",
            Self::Nausea => "Nausea",
            Self::Regeneration => "Regeneration",
            Self::Resistance => "Resistance",
            Self::FireResistance => "Fire Resistance",
            Self::WaterBreathing => "Water Breathing",
            Self::Invisibility => "Invisibility",
            Self::Blindness => "Blindness",
            Self::NightVision => "Night Vision",
            Self::Hunger => "Hunger",
            Self::Weakness => "Weakness",
            Self::Poison => "Poison",
        }
    }

    /// Potion's liquid colour (func_40621_j), as 0xRRGGBB.
    pub fn color(self) -> u32 {
        match self {
            Self::Speed => 8171462,
            Self::Slowness => 5926017,
            Self::Haste => 14270531,
            Self::MiningFatigue => 4866583,
            Self::Strength => 9643043,
            Self::Heal => 16262179,
            Self::Harm => 4393481,
            Self::Jump => 7889559,
            Self::Nausea => 5578058,
            Self::Regeneration => 13458603,
            Self::Resistance => 10044730,
            Self::FireResistance => 14981690,
            Self::WaterBreathing => 3035801,
            Self::Invisibility => 8356754,
            Self::Blindness => 2039587,
            Self::NightVision => 2039713,
            Self::Hunger => 5797459,
            Self::Weakness => 4738376,
            Self::Poison => 5149489,
        }
    }

    /// Potion.func_40611_e: its picture, eight to a row, under the window of
    /// `gui/inventory.png`. Those done at once have none.
    pub fn icon(self) -> Option<u8> {
        Some(match self {
            Self::Speed => 0,
            Self::Slowness => 1,
            Self::Haste => 2,
            Self::MiningFatigue => 3,
            Self::Strength => 4,
            Self::Weakness => 5,
            Self::Poison => 6,
            Self::Regeneration => 7,
            Self::Invisibility => 8,
            Self::Hunger => 9,
            Self::Jump => 10,
            Self::Nausea => 11,
            Self::NightVision => 12,
            Self::Blindness => 13,
            Self::Resistance => 14,
            Self::FireResistance => 15,
            Self::WaterBreathing => 16,
            Self::Heal | Self::Harm => return None,
        })
    }
}

/// EntityPlayer.getCurrentPlayerStrVsBlock's share of haste and mining fatigue, on a block the
/// tool harvests; on any other they do nothing (Block.blockStrength).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Digging(f32);

impl Default for Digging {
    fn default() -> Self {
        Self(1.)
    }
}

impl Digging {
    pub fn on(self, tool: u16, block: u8) -> f32 {
        if self.0 != 1. && crate::registry::harvest(tool, block) {
            self.0
        } else {
            1.
        }
    }
}

/// PotionEffect.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Active {
    pub effect: Effect,
    /// Ticks left.
    pub left: i32,
    pub amplifier: u8,
}

impl Active {
    /// How GuiInventory words it: the name, and II to IV of a stronger one.
    pub fn title(&self) -> String {
        let name = self.effect.name();
        match self.amplifier {
            0 => name.to_owned(),
            1 => format!("{name} II"),
            2 => format!("{name} III"),
            3 => format!("{name} IV"),
            more => format!("{name} {}", u32::from(more) + 1),
        }
    }

    /// Potion.func_40620_a: the time left, as minutes and seconds.
    pub fn time(&self) -> String {
        let seconds = self.left.max(0) / 20;
        format!("{}:{:02}", seconds / 60, seconds % 60)
    }
}

/// EntityLiving.activePotionsMap, in the order of the effects' numbers.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Effects(Vec<Active>);

impl Effects {
    pub fn iter(&self) -> impl Iterator<Item = &Active> {
        self.0.iter()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// EntityLiving.getActivePotionEffect: its amplifier, from 0.
    pub fn get(&self, effect: Effect) -> Option<u8> {
        (self.0.iter())
            .find(|on| on.effect == effect)
            .map(|on| on.amplifier)
    }

    pub fn has(&self, effect: Effect) -> bool {
        self.get(effect).is_some()
    }

    /// The ticks it has left.
    pub fn left(&self, effect: Effect) -> Option<i32> {
        (self.0.iter())
            .find(|on| on.effect == effect)
            .map(|on| on.left)
    }

    /// How strong one is, from 1; 0 where it is not on.
    fn level(&self, effect: Effect) -> f32 {
        self.get(effect).map_or(0., |own| f32::from(own) + 1.)
    }

    /// EntityLiving.func_35166_t_: how much faster it walks, on the ground.
    pub fn walking(&self) -> f32 {
        (1. + 0.2 * self.level(Effect::Speed)) * (1. - 0.15 * self.level(Effect::Slowness))
    }

    /// EntityLiving.jump: what is added to the speed a jump begins with.
    pub fn leap(&self) -> f32 {
        self.level(Effect::Jump) * 0.1
    }

    /// EntityPlayer.getCurrentPlayerStrVsBlock's haste and mining fatigue.
    pub fn digging(&self) -> Digging {
        let haste = 1. + self.level(Effect::Haste) * 0.2;
        Digging((haste * (1. - self.level(Effect::MiningFatigue) * 0.2)).max(0.))
    }

    /// EntityPlayer.func_35202_aE: the ticks haste takes off a swing of the arm, or mining
    /// fatigue adds to it.
    pub fn swing(&self) -> i16 {
        match (self.get(Effect::Haste), self.get(Effect::MiningFatigue)) {
            (Some(own), _) => -(1 + i16::from(own)),
            (None, Some(own)) => (1 + i16::from(own)) * 2,
            _ => 0,
        }
    }

    /// EntityPlayer.attackTargetEntityWithCurrentItem and EntityMob.attackEntityAsMob: what
    /// strength adds to a blow, less what weakness takes.
    pub fn striking(&self) -> i32 {
        let shift = |base: i32, own: Option<u8>| own.map_or(0, |own| base << own.min(24));
        shift(3, self.get(Effect::Strength)) - shift(2, self.get(Effect::Weakness))
    }

    /// EntityLiving.func_40128_b: what resistance leaves of a hurt, the twenty-fifths over
    /// kept in `remainder` for the next.
    pub fn resist(&self, amount: i32, remainder: &mut i32) -> i32 {
        let Some(own) = self.get(Effect::Resistance) else {
            return amount;
        };
        let left = (25 - (i32::from(own) + 1) * 5).max(0);
        let total = amount.saturating_mul(left).saturating_add(*remainder);
        *remainder = total % 25;
        total / 25
    }

    /// PotionHelper.func_40354_a: the colours of all of them mixed, each as often as it is
    /// strong. What the specks about a living thing are coloured, from 0 to 1.
    pub fn mixed(&self) -> Option<[f32; 3]> {
        let mut sum = [0_f32; 3];
        let mut count = 0.;
        for on in &self.0 {
            let own = crate::biome::rgb(on.effect.color());
            for _ in 0..=on.amplifier {
                for (sum, own) in sum.iter_mut().zip(own) {
                    *sum += own;
                }
                count += 1.;
            }
        }
        (count > 0.).then(|| sum.map(|all| (all / count * 255.).floor() / 255.))
    }

    /// EntityLiving.readEntityFromNBT's `ActiveEffects`. What is none of the effects, or has
    /// no time left, is left out.
    pub fn read(tag: &Tag) -> Self {
        let mut effects = Self::default();
        for own in tag.list("ActiveEffects") {
            let (id, left) = (own.byte("Id") as u8, own.int("Duration"));
            if let Some(effect) = Effect::of(id).filter(|_| left > 0) {
                effects.add(effect, left, own.byte("Amplifier") as u8);
            }
        }
        effects
    }

    /// EntityLiving.writeEntityToNBT's `ActiveEffects`; `None` for none, which it leaves out.
    pub fn tag(&self) -> Option<Tag> {
        let one = |on: &Active| {
            Tag::Compound(vec![
                ("Id".into(), Tag::Byte(on.effect as u8 as i8)),
                ("Amplifier".into(), Tag::Byte(on.amplifier as i8)),
                ("Duration".into(), Tag::Int(on.left)),
            ])
        };
        (!self.0.is_empty()).then(|| Tag::List(10, self.0.iter().map(one).collect()))
    }

    /// PotionEffect.combine with one that is on already: the stronger, or as strong and longer.
    pub fn add(&mut self, effect: Effect, ticks: i32, amplifier: u8) {
        let new = Active {
            effect,
            left: ticks,
            amplifier,
        };
        match self.0.binary_search_by_key(&effect, |on| on.effect) {
            Ok(at) => {
                let on = &mut self.0[at];
                if amplifier > on.amplifier || amplifier == on.amplifier && ticks > on.left {
                    *on = new;
                }
            }
            Err(at) => self.0.insert(at, new),
        }
    }

    pub fn remove(&mut self, effect: Effect) {
        self.0.retain(|on| on.effect != effect);
    }

    /// EntityPlayer.clearActivePotions: a bucket of milk, or a death.
    pub fn clear(&mut self) {
        self.0.clear();
    }

    /// PotionEffect.onUpdate of each: a tick goes by. Those that do something on it, for the
    /// caller to do, with their amplifiers; what has run out is gone after.
    pub fn tick(&mut self) -> Vec<(Effect, u8)> {
        let mut acting = Vec::new();
        for on in &mut self.0 {
            if on.left > 0 && on.effect.acts(on.left, on.amplifier) {
                acting.push((on.effect, on.amplifier));
            }
            on.left -= 1;
        }
        self.0.retain(|on| on.left > 0);
        acting
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_effect_runs_out_and_acts_at_its_own_pace() {
        let mut effects = Effects::default();
        effects.add(Effect::Poison, 100, 0);
        let hurts: usize = (0..100).map(|_| effects.tick().len()).sum();
        assert_eq!((hurts, effects.is_empty()), (4, true));
        effects.add(Effect::Regeneration, 50, 1);
        assert_eq!((0..50).map(|_| effects.tick().len()).sum::<usize>(), 4);
    }

    #[test]
    fn late_effects_have_release_ones_numbers() {
        let of = |all: &[(Effect, u8)]| {
            let mut effects = Effects::default();
            for &(effect, amplifier) in all {
                effects.add(effect, 100, amplifier);
            }
            effects
        };
        let none = Effects::default();
        assert_eq!((none.walking(), none.leap(), none.striking()), (1., 0., 0));
        assert_eq!((none.digging(), none.swing()), (Digging::default(), 0));
        assert_eq!((none.mixed(), none.tag()), (None, None));
        assert_eq!(of(&[(Effect::Speed, 1)]).walking(), 1.4);
        assert_eq!(of(&[(Effect::Slowness, 0)]).walking(), 0.85);
        assert_eq!(of(&[(Effect::Jump, 1)]).leap(), 0.2);
        assert_eq!(of(&[(Effect::Strength, 1)]).striking(), 6);
        assert_eq!(of(&[(Effect::Weakness, 0)]).striking(), -2);
        assert_eq!(of(&[(Effect::Haste, 1)]).swing(), -2);
        assert_eq!(of(&[(Effect::MiningFatigue, 1)]).swing(), 4);
        // Stone by a wooden pickaxe is harvested, by a bare hand not.
        let quick = of(&[(Effect::Haste, 4)]).digging();
        assert_eq!((quick.on(270, 1), quick.on(0, 1)), (2., 1.));
        // Four fifths, with what is over kept.
        let (sturdy, mut over) = (of(&[(Effect::Resistance, 0)]), 0);
        let dealt: Vec<i32> = (0..5).map(|_| sturdy.resist(1, &mut over)).collect();
        assert_eq!(dealt, [0, 1, 1, 1, 1]);
        // Two of speed's to one of poison's, each channel cut to a whole number.
        let mixed = of(&[(Effect::Speed, 1), (Effect::Poison, 0)]).mixed();
        let bytes = mixed.expect("two are on").map(|c| (c * 255.).round() as u8);
        assert_eq!(bytes, [108, 165, 148]);
    }

    #[test]
    fn late_effects_are_saved_as_release_one_does() {
        let mut effects = Effects::default();
        effects.add(Effect::Poison, 130, 2);
        effects.add(Effect::Speed, 1200, 0);
        let mut tag = Tag::Compound(Vec::new());
        tag.set("ActiveEffects", effects.tag().expect("two are on"));
        let first = &tag.list("ActiveEffects")[1];
        assert_eq!(first.byte("Id"), 19);
        assert_eq!((first.byte("Amplifier"), first.int("Duration")), (2, 130));
        assert_eq!(Effects::read(&tag), effects);
        let on = effects.iter().last().expect("poison");
        assert_eq!((on.title().as_str(), on.time().as_str()), ("Poison III", "0:06"));
        // Nonsense in a save is passed over.
        let bad = |id, left| {
            let fields = vec![("Id".into(), Tag::Byte(id)), ("Duration".into(), Tag::Int(left))];
            Tag::Compound(fields)
        };
        tag.set("ActiveEffects", Tag::List(10, vec![bad(99, 5), bad(1, -4), bad(-3, 9)]));
        assert!(Effects::read(&tag).is_empty());
        assert!(Effects::read(&Tag::Int(3)).is_empty());
    }

    #[test]
    fn the_stronger_or_the_longer_of_two_stays() {
        let mut effects = Effects::default();
        effects.add(Effect::Speed, 100, 1);
        effects.add(Effect::Speed, 900, 0);
        assert_eq!(effects.iter().next().map(|on| on.left), Some(100));
        effects.add(Effect::Speed, 900, 1);
        assert_eq!(effects.iter().next().map(|on| on.left), Some(900));
        assert_eq!(
            (effects.get(Effect::Speed), effects.has(Effect::Harm)),
            (Some(1), false)
        );
        assert_eq!(Effect::of(19), Some(Effect::Poison));
    }
}
