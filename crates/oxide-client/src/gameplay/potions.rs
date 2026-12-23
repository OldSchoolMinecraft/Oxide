//! Release 1.0's potions and what brews them (PotionHelper, ItemPotion, TileEntityBrewingStand):
//! everything a bottle is follows from its damage value. What drinking or throwing one does to
//! the world is in `local_world::brewing`.
//!
//! The damage value's bits: 0 to 3 say which effect, 4 that nether wart is in it (an awkward
//! potion, ready to become something), 5 is glowstone's (stronger), 6 redstone's (longer), 13
//! says it was brewed at all, and 14 that it is thrown.
use crate::{
    gameplay::effects::{Active, Effect},
    inventory::ItemStack,
    late,
};
use std::sync::OnceLock;

const AWKWARD: u16 = 1 << 4;
const STRONGER: u16 = 1 << 5;
const LONGER: u16 = 1 << 6;
/// What redstone and glowstone both take away, and nothing sets.
const UNUSED: u16 = 1 << 7;
const BREWED: u16 = 1 << 13;
const SPLASH: u16 = 1 << 14;

/// How long a brew takes in ticks: Release 1.0's half a minute.
pub const BREWING_TICKS: i32 = 600;

/// The effects a potion can have.
const EFFECTS: [Effect; 9] = [
    Effect::Speed,
    Effect::Slowness,
    Effect::Strength,
    Effect::Heal,
    Effect::Harm,
    Effect::Regeneration,
    Effect::FireResistance,
    Effect::Weakness,
    Effect::Poison,
];

/// ItemPotion.func_40433_c: thrown, not drunk.
pub fn splash(damage: u16) -> bool {
    damage & SPLASH != 0
}

/// Whether an effect is over as it begins (Potion.isInstant).
pub fn at_once(effect: Effect) -> bool {
    matches!(effect, Effect::Heal | Effect::Harm)
}

/// PotionHelper.func_40360_b: what a potion does. Release 1.0's conditions on the bits allow
/// each at most one effect.
pub fn effect(damage: u16) -> Option<Active> {
    let effect = match damage & 15 {
        1 => Effect::Regeneration,
        2 => Effect::Speed,
        3 => Effect::FireResistance,
        4 => Effect::Poison,
        5 => Effect::Heal,
        8 => Effect::Weakness,
        9 => Effect::Strength,
        10 => Effect::Slowness,
        12 => Effect::Harm,
        _ => return None,
    };
    let strengthens = !matches!(
        effect,
        Effect::FireResistance | Effect::Weakness | Effect::Slowness
    );
    let amplifier = u8::from(strengthens && damage & STRONGER != 0);
    let left = if at_once(effect) {
        1
    } else {
        let length = 1 + i32::from(damage & LONGER != 0);
        let ticks = (1200 * (length * 3 + (length - 1) * 2)) >> amplifier;
        // Potion.func_40610_g: what harms is half as long, what works tick by tick a quarter.
        let part = match effect {
            Effect::Regeneration | Effect::Poison => 0.25,
            Effect::Weakness | Effect::Slowness => 0.5,
            _ => 1.,
        };
        let ticks = java_round(f64::from(ticks) * part);
        if splash(damage) {
            java_round(f64::from(ticks) * 0.75 + 0.5)
        } else {
            ticks
        }
    };
    Some(Active {
        effect,
        left,
        amplifier,
    })
}

/// Math.round.
fn java_round(value: f64) -> i32 {
    (value + 0.5).floor() as i32
}

/// The liquid's colour, 0xRRGGBB (PotionHelper.func_40358_a): water's blue where it has no
/// effect.
pub fn color(damage: u16) -> u32 {
    liquid_color(liquid(damage))
}

/// Which of the liquids a potion's is: 0 water, then one for each of the effects.
fn liquid(damage: u16) -> usize {
    effect(damage)
        .and_then(|on| EFFECTS.iter().position(|own| *own == on.effect))
        .map_or(0, |at| at + 1)
}

fn liquid_color(liquid: usize) -> u32 {
    [
        3694022, 8171462, 5926017, 9643043, 16262179, 4393481, 13458603, 14981690, 4738376, 5149489,
    ][liquid]
}

/// The tiles of Release 1.0's `gui/items.png` a potion is made of: the liquid, which its
/// colour is laid on, and over it the bottle to drink from or the one to throw.
pub const LIQUID_TILE: u16 = 141;
pub const BOTTLE_TILE: u16 = 140;
pub const SPLASH_TILE: u16 = 154;
/// The first of the tiles the filled bottles are painted on, in a part of that sheet nothing
/// is in: the ones to drink by their liquid, and then the ones to throw.
const FILLED_TILE: u16 = 192;

/// Each filled bottle there is, for the atlas to paint: its place on the page of items, its
/// bottle's tile, and the colour of its liquid.
pub fn pictures() -> impl Iterator<Item = (u16, u16, u32)> {
    let liquids = EFFECTS.len() + 1;
    (0..liquids * 2).map(move |at| {
        let bottle = if at < liquids {
            BOTTLE_TILE
        } else {
            SPLASH_TILE
        };
        (FILLED_TILE + at as u16, bottle, liquid_color(at % liquids))
    })
}

/// The tile of the terrain atlas a potion is drawn with, in a slot, in the hand, dropped and
/// thrown. Release 1.0 draws the liquid and the bottle one over the other each time; here the
/// two are painted together once (`late_textures`), so whatever draws an item draws this.
pub fn icon(damage: u16) -> u16 {
    let thrown = if splash(damage) { EFFECTS.len() + 1 } else { 0 };
    crate::assets::late_textures::ITEM_PAGE + FILLED_TILE + (thrown + liquid(damage)) as u16
}

/// PotionHelper's names for what has no effect, by bits 1 to 5.
const PREFIXES: [&str; 32] = [
    "Mundane",
    "Uninteresting",
    "Bland",
    "Clear",
    "Milky",
    "Diffuse",
    "Artless",
    "Thin",
    "Awkward",
    "Flat",
    "Bulky",
    "Bungling",
    "Buttered",
    "Smooth",
    "Suave",
    "Debonair",
    "Thick",
    "Elegant",
    "Fancy",
    "Charming",
    "Dashing",
    "Refined",
    "Cordial",
    "Sparkling",
    "Potent",
    "Foul",
    "Odorless",
    "Rank",
    "Harsh",
    "Acrid",
    "Gross",
    "Stinky",
];

/// An effect's name, as a potion's note has it (en_US.lang of Release 1.0).
pub fn effect_name(effect: Effect) -> &'static str {
    match effect {
        Effect::Speed => "Speed",
        Effect::Slowness => "Slowness",
        Effect::Haste => "Haste",
        Effect::MiningFatigue => "Mining Fatigue",
        Effect::Strength => "Strength",
        Effect::Heal => "Instant Health",
        Effect::Harm => "Instant Damage",
        Effect::Jump => "Jump Boost",
        Effect::Nausea => "Nausea",
        Effect::Regeneration => "Regeneration",
        Effect::Resistance => "Resistance",
        Effect::FireResistance => "Fire Resistance",
        Effect::WaterBreathing => "Water Breathing",
        Effect::Invisibility => "Invisibility",
        Effect::Blindness => "Blindness",
        Effect::NightVision => "Night Vision",
        Effect::Hunger => "Hunger",
        Effect::Weakness => "Weakness",
        Effect::Poison => "Poison",
    }
}

/// What a potion of an effect is called: "Potion of Swiftness".
fn postfix(effect: Effect) -> &'static str {
    match effect {
        Effect::Speed => "Swiftness",
        Effect::Heal => "Healing",
        Effect::Harm => "Harming",
        other => effect_name(other),
    }
}

/// ItemPotion.func_40397_d: a potion's name.
pub fn name(damage: u16) -> &'static str {
    if damage == 0 {
        return "Water Bottle";
    }
    // Those to drink and those to throw, each by its prefix and then by its effect.
    static NAMES: OnceLock<Vec<String>> = OnceLock::new();
    let names = NAMES.get_or_init(|| {
        ["Potion", "Splash Potion"]
            .into_iter()
            .flat_map(|potion| {
                (PREFIXES.iter())
                    .map(move |prefix| format!("{prefix} {potion}"))
                    .chain(
                        EFFECTS
                            .iter()
                            .map(move |on| format!("{potion} of {}", postfix(*on))),
                    )
            })
            .collect()
    });
    let kind = match liquid(damage) {
        0 => usize::from(damage >> 1 & 31),
        effect => PREFIXES.len() + effect - 1,
    };
    let thrown = if splash(damage) { names.len() / 2 } else { 0 };
    &names[thrown + kind]
}

/// ItemPotion.func_40404_a: what a potion's note says under its name, red for what harms.
/// Nothing for any other item, or where there are no potions.
pub fn notes(stack: ItemStack) -> Vec<String> {
    if stack.id != late::POTION || stack.damage == 0 || !late::known() {
        return Vec::new();
    }
    let Some(on) = effect(stack.damage) else {
        return vec!["§7No Effects".into()];
    };
    let harms = matches!(
        on.effect,
        Effect::Harm | Effect::Poison | Effect::Weakness | Effect::Slowness
    );
    let mut note = format!(
        "{}{}",
        if harms { "§c" } else { "§7" },
        effect_name(on.effect)
    );
    if on.amplifier > 0 {
        note += " II";
    }
    if on.left > 20 {
        note += &format!(" ({})", time(on.left));
    }
    vec![note]
}

/// Potion.func_40620_a: ticks as minutes and seconds.
pub fn time(ticks: i32) -> String {
    let seconds = ticks / 20;
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

/// Item.func_40406_n: whether an item goes into a brewing stand with the bottles.
pub fn ingredient(id: u16) -> bool {
    brew(0, id).is_some()
}

/// PotionHelper.func_40356_a with an ingredient's own expression (Item.func_40405_m): the
/// damage value it makes of another. `None` for what is no ingredient.
fn brew(damage: u16, id: u16) -> Option<u16> {
    // What gives a potion its effect works on an awkward one; of any other it leaves nothing
    // but a mundane potion.
    let becomes = |effect: u16| {
        if damage & AWKWARD == 0 {
            BREWED
        } else {
            damage & !(15 | AWKWARD) | effect | BREWED
        }
    };
    let made = match id {
        // Sugar, ghast tear, spider eye, blaze powder, magma cream, glistering melon.
        353 => becomes(2),
        late::GHAST_TEAR => becomes(1),
        late::SPIDER_EYE => becomes(4),
        late::BLAZE_POWDER => becomes(9),
        late::MAGMA_CREAM => becomes(3),
        late::GLISTERING_MELON => becomes(5),
        late::FERMENTED_SPIDER_EYE => damage & !(1 | AWKWARD) | 8 | BREWED,
        late::NETHER_WART_ITEM => damage | AWKWARD,
        // Redstone, glowstone dust, gunpowder.
        331 => damage & !(STRONGER | UNUSED) | LONGER,
        348 => damage & !(LONGER | UNUSED) | STRONGER,
        289 if damage & BREWED == 0 => 0,
        289 => damage & !BREWED | SPLASH,
        _ => return None,
    };
    Some(made & 32767)
}

/// What a bottle of `damage` becomes with an ingredient, where a stand would brew the two
/// (TileEntityBrewingStand.func_40050_o): it has to become a thrown potion, or one that does
/// something else.
fn brewed(damage: u16, id: u16) -> Option<u16> {
    let made = brew(damage, id)?;
    let (before, after) = (effect(damage), effect(made));
    // A potion with nothing in it, brewed on, may still have nothing in it; that is a waste,
    // unless it is plain water.
    let differs = if damage > 0 && before.is_none() && after.is_none() {
        false
    } else {
        before.is_none() || after.is_some() && before != after
    };
    (!splash(damage) && splash(made) || differs && made != damage).then_some(made)
}

/// TileEntityBrewingStand: three bottles and what is brewed into them.
#[derive(Clone, Debug, Default)]
pub(crate) struct Stand {
    pub(crate) items: [Option<ItemStack>; 4],
    /// brewTime: ticks left of the brew under way.
    pub(crate) left: i32,
    /// ingredientID: what the brew was begun with.
    ingredient: u16,
    /// filledSlots: the bottles the block was last told to show.
    shown: u8,
}

/// The slot of the ingredient, after the three bottles.
pub const INGREDIENT_SLOT: usize = 3;

impl Stand {
    /// readFromNBT: its items and the ticks left. What the brew was begun with is not saved,
    /// so one under way begins again.
    pub(crate) fn saved(items: [Option<ItemStack>; 4], left: i32) -> Self {
        Self {
            items,
            left,
            ..Self::default()
        }
    }

    /// func_40050_o: a bottle there is something to brew into.
    fn can_brew(&self) -> bool {
        self.items[INGREDIENT_SLOT].is_some_and(|with| {
            (self.items[..INGREDIENT_SLOT].iter().flatten())
                .any(|bottle| bottle.id == late::POTION && brewed(bottle.damage, with.id).is_some())
        })
    }

    /// func_40052_p: the brew is done.
    fn finish(&mut self) {
        let Some(with) = self.items[INGREDIENT_SLOT].filter(|_| self.can_brew()) else {
            return;
        };
        for bottle in self.items[..INGREDIENT_SLOT].iter_mut().flatten() {
            if bottle.id == late::POTION
                && let Some(made) = brewed(bottle.damage, with.id)
            {
                bottle.damage = made;
            }
        }
        // None of the ingredients leaves a container behind.
        self.items[INGREDIENT_SLOT] = (with.count > 1).then_some(ItemStack {
            count: with.count - 1,
            ..with
        });
    }

    /// updateEntity. Whether anything changed that a save should have, and the bottles the
    /// block is to show from now on (its metadata) where those did.
    pub(crate) fn tick(&mut self) -> (bool, Option<u8>) {
        let with = self.items[INGREDIENT_SLOT].map_or(0, |with| with.id);
        let busy = self.left > 0;
        if busy {
            self.left -= 1;
            if self.left == 0 {
                self.finish();
            } else if !self.can_brew() || self.ingredient != with {
                self.left = 0;
            }
        } else if self.can_brew() {
            self.left = BREWING_TICKS;
            self.ingredient = with;
        }
        let bottles = (0..INGREDIENT_SLOT)
            .filter(|&slot| self.items[slot].is_some())
            .fold(0, |all, slot| all | 1 << slot);
        let show = (bottles != self.shown).then_some(bottles);
        self.shown = bottles;
        (busy || self.left > 0, show)
    }
}

/// Whether a slot of the brewing stand's window takes an item: bottles, full or empty, below
/// and an ingredient above (SlotBrewingStandPotion, SlotBrewingStandIngredient).
pub fn slot_takes(slot: usize, id: u16) -> bool {
    match slot {
        INGREDIENT_SLOT => ingredient(id),
        _ => matches!(id, late::POTION | late::GLASS_BOTTLE),
    }
}

#[cfg(test)]
mod tests;
