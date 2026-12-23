//! Release 1.0's enchantments: what each is called, what it may go on and at which strength
//! (Enchantment and its kinds), what the table offers and puts on (EnchantmentHelper,
//! ContainerEnchantment), and how a stack carries them in a save. What they do is where it is
//! done: `simulation/local_world/enchanting.rs` for the world.
use crate::{
    biome::JavaRandom,
    enchants::Enchants,
    inventory::{ItemStack, Window},
    nbt::Tag,
};

/// `Window::kind` of the enchantment table's: Release 1.0's own number for it is the player's
/// window here, so it has the block's.
pub const WINDOW: u8 = 116;

pub const FEATHER_FALLING: u8 = 2;
pub const RESPIRATION: u8 = 5;
pub const AQUA_AFFINITY: u8 = 6;
pub const SHARPNESS: u8 = 16;
pub const SMITE: u8 = 17;
pub const BANE_OF_ARTHROPODS: u8 = 18;
pub const KNOCKBACK: u8 = 19;
pub const FIRE_ASPECT: u8 = 20;
pub const LOOTING: u8 = 21;
pub const EFFICIENCY: u8 = 32;
pub const SILK_TOUCH: u8 = 33;
pub const UNBREAKING: u8 = 34;
pub const FORTUNE: u8 = 35;

/// EnumEnchantmentType, as far as Release 1.0 uses it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum On {
    Armor,
    Head,
    Feet,
    Weapon,
    Digger,
}

/// An Enchantment: its number, name, weight and greatest level, what it goes on, and the
/// enchantabilities it is had at: from `base + (level - 1) * step`, over `spread` more or,
/// with none given, to Enchantment.getMinEnchantability's `1 + level * 10` and 50.
struct Kind {
    id: u8,
    name: &'static str,
    weight: u32,
    most: u8,
    on: On,
    base: i32,
    step: i32,
    spread: Option<i32>,
}

macro_rules! kinds {
    ($($id:literal $name:literal $weight:literal $most:literal $on:ident
        $base:literal $step:literal $spread:expr;)+) => {
        &[$(Kind {
            id: $id, name: $name, weight: $weight, most: $most, on: On::$on,
            base: $base, step: $step, spread: $spread,
        }),+]
    };
}

/// Enchantment.enchantmentsList, in order.
const KINDS: &[Kind] = kinds! {
    0 "Protection" 10 4 Armor 1 16 Some(20);
    1 "Fire Protection" 5 4 Armor 10 8 Some(12);
    2 "Feather Falling" 5 4 Feet 5 6 Some(10);
    3 "Blast Protection" 2 4 Armor 5 8 Some(12);
    4 "Projectile Protection" 5 4 Armor 3 6 Some(15);
    5 "Respiration" 2 3 Head 10 10 Some(30);
    6 "Aqua Affinity" 2 1 Head 1 0 Some(40);
    16 "Sharpness" 10 5 Weapon 1 16 Some(20);
    17 "Smite" 5 5 Weapon 5 8 Some(20);
    18 "Bane of Arthropods" 5 5 Weapon 5 8 Some(20);
    19 "Knockback" 5 2 Weapon 5 20 None;
    20 "Fire Aspect" 2 2 Weapon 10 20 None;
    21 "Looting" 2 3 Weapon 20 12 None;
    32 "Efficiency" 10 5 Digger 1 15 None;
    33 "Silk Touch" 1 1 Digger 25 0 None;
    34 "Unbreaking" 5 3 Digger 5 10 None;
    35 "Fortune" 2 3 Digger 20 12 None;
};

impl Kind {
    /// getMinEnchantability to getMaxEnchantability.
    fn holds(&self, level: u8, enchantability: i32) -> bool {
        let level = i32::from(level);
        let least = self.base + (level - 1) * self.step;
        let greatest = self
            .spread
            .map_or(1 + level * 10 + 50, |spread| least + spread);
        (least..=greatest).contains(&enchantability)
    }
    /// EnumEnchantmentType.canEnchantItem.
    fn goes_on(&self, id: u16) -> bool {
        match self.on {
            On::Armor => armor(id),
            On::Head => armor(id) && (id - 298) % 4 == 0,
            On::Feet => armor(id) && (id - 298) % 4 == 3,
            On::Weapon => sword(id),
            On::Digger => digger(id),
        }
    }
}

fn armor(id: u16) -> bool {
    (298..=317).contains(&id)
}
fn sword(id: u16) -> bool {
    matches!(id, 267 | 268 | 272 | 276 | 283)
}
/// ItemTool: spades, pickaxes and axes, and no hoe.
fn digger(id: u16) -> bool {
    matches!(id, 256..=258 | 269..=271 | 273..=275 | 277..=279 | 284..=286)
}

/// Item.getItemEnchantability: the tool's material or the armour's; 0 for all else.
fn enchantability(id: u16) -> i32 {
    match id {
        268..=271 => 15,
        272..=275 => 5,
        256..=258 | 267 => 14,
        276..=279 => 10,
        283..=286 => 22,
        298..=317 => [15, 12, 9, 10, 25][usize::from((id - 298) / 4)],
        _ => 0,
    }
}

/// ItemStack.func_40708_t: one that wears and does not stack, with nothing on it yet.
pub fn enchantable(stack: ItemStack) -> bool {
    crate::registry::max_stack(stack.id) == 1
        && crate::registry::max_damage(stack.id) > 0
        && stack.enchants.is_empty()
}

/// Enchantment.canApplyTogether of `a` with `b`.
fn together(a: u8, b: u8) -> bool {
    match a {
        // EnchantmentProtection: one kind of protection, and feather falling beside it.
        0..=4 if b <= 4 => a != b && (a == FEATHER_FALLING || b == FEATHER_FALLING),
        SHARPNESS..=BANE_OF_ARTHROPODS => !(SHARPNESS..=BANE_OF_ARTHROPODS).contains(&b),
        SILK_TOUCH => b != SILK_TOUCH && b != FORTUNE,
        // EnchantmentLootBonus: looting too, though nothing takes both.
        LOOTING | FORTUNE => a != b && b != SILK_TOUCH,
        _ => a != b,
    }
}

/// EnchantmentHelper.calcItemStackEnchantability: the level the table asks for its `row`th
/// offer with `shelves` bookshelves about it.
pub fn offer(random: &mut JavaRandom, row: u8, shelves: i32, stack: ItemStack) -> i32 {
    if enchantability(stack.id) <= 0 {
        return 0;
    }
    let shelves = shelves.clamp(0, 30) as u32;
    let roll = 1 + random.int((shelves >> 1) + 1) as i32 + random.int(shelves + 1) as i32;
    let level = random.int(5) as i32 + roll;
    match row {
        0 => (level >> 1) + 1,
        1 => level * 2 / 3 + 1,
        _ => level,
    }
}

/// WeightedRandom.func_35733_a.
fn pick(random: &mut JavaRandom, from: &[(&Kind, u8)]) -> (u8, u8) {
    let total: u32 = from.iter().map(|(kind, _)| kind.weight).sum();
    let mut left = random.int(total.max(1)) as i32;
    for (kind, level) in from {
        left -= kind.weight as i32;
        if left < 0 {
            return (kind.id, *level);
        }
    }
    (0, 0)
}

/// EnchantmentHelper.buildEnchantmentList: what `level` levels put on `stack`. The map it goes
/// through is Java's HashMap of small numbers of one kind of item, which is their order.
pub fn choose(random: &mut JavaRandom, stack: ItemStack, level: i32) -> Enchants {
    let own = enchantability(stack.id);
    if own <= 0 {
        return Enchants::NONE;
    }
    let half = (own >> 1) as u32 + 1;
    let strength = 1 + random.int(half) as i32 + random.int(half) as i32 + level;
    let spread = (random.float() + random.float() - 1.) * 0.25;
    let strength = (strength as f32 * (1. + spread) + 0.5) as i32;
    // EnchantmentHelper.mapEnchantmentData: of each, the greatest level that may be had.
    let mut may: Vec<(&Kind, u8)> = (KINDS.iter())
        .filter(|kind| kind.goes_on(stack.id))
        .filter_map(|kind| {
            let level = (1..=kind.most)
                .rev()
                .find(|&level| kind.holds(level, strength))?;
            Some((kind, level))
        })
        .collect();
    if may.is_empty() {
        return Enchants::NONE;
    }
    let mut chosen = vec![pick(random, &may)];
    let mut more = strength >> 1;
    while random.int(50) as i32 <= more {
        may.retain(|(kind, _)| chosen.iter().all(|&(id, _)| together(id, kind.id)));
        if !may.is_empty() {
            chosen.push(pick(random, &may));
        }
        more >>= 1;
    }
    Enchants::of(chosen)
}

/// Enchantment.getTranslatedName: its name and its level in Roman numerals.
fn named(id: u8, level: u8) -> Option<String> {
    let kind = KINDS.iter().find(|kind| kind.id == id)?;
    let roman = ["I", "II", "III", "IV", "V", "VI", "VII"];
    let level = roman.get(usize::from(level).checked_sub(1)?)?;
    // The game's own word for it, where the language has one.
    Some(format!("{} {level}", crate::lang::shown(kind.name)))
}

/// ItemStack.func_40712_q as GuiContainer draws it: the name, coloured as EnumRarity.rare,
/// and a grey line for each enchantment. Only for a stack that has any.
pub fn tooltip(stack: ItemStack, name: &str) -> Option<Vec<String>> {
    if stack.enchants.is_empty() {
        return None;
    }
    let mut lines = vec![format!("§b{}", crate::lang::shown(name))];
    lines.extend(
        (stack.enchants.iter())
            .filter_map(|(id, level)| named(id, level))
            .map(|line| format!("§7{line}")),
    );
    Some(lines)
}

/// Reads `tag.ench` of a stack's compound (ItemStack.readFromNBT). A number or a level no
/// enchantment of Release 1.0 has is left out.
pub fn read(item: &Tag) -> Enchants {
    let Some(tag) = item.compound("tag") else {
        return Enchants::NONE;
    };
    Enchants::of(tag.list("ench").iter().filter_map(|one| {
        let id = u8::try_from(one.short("id")).ok()?;
        let level = u8::try_from(one.short("lvl")).ok()?;
        Some((id, level))
    }))
}

/// Puts the stack's `tag.ench` with the other fields of its compound (ItemStack.writeToNBT);
/// one with no enchantments is saved as Beta saves it.
pub fn write(stack: ItemStack, fields: &mut Vec<(String, Tag)>) {
    if stack.enchants.is_empty() {
        return;
    }
    let list = (stack.enchants.iter())
        .map(|(id, level)| {
            Tag::Compound(vec![
                ("id".into(), Tag::Short(id.into())),
                ("lvl".into(), Tag::Short(level.into())),
            ])
        })
        .collect();
    let tag = Tag::Compound(vec![("ench".into(), Tag::List(10, list))]);
    fields.push(("tag".into(), tag));
}

/// EnchantmentHelper.getMaxEnchantmentLevel over the armour worn (window 0's slots 5 to 8).
pub fn worn(slots: &[Option<ItemStack>; 45], id: u8) -> u8 {
    (slots[5..9].iter().flatten())
        .map(|stack| stack.enchants.level(id))
        .max()
        .unwrap_or(0)
}

/// EntityPlayer.getCurrentPlayerStrVsBlock: what efficiency adds to a tool that can harvest.
pub fn efficiency(held: Option<ItemStack>) -> f32 {
    let level = held.map_or(0, |stack| stack.enchants.level(EFFICIENCY));
    if level == 0 {
        0.
    } else {
        f32::from(level) * f32::from(level) + 1.
    }
}

/// EnchantmentNameParts: the words the offers are written in, from the table's own seed. They
/// say nothing of what the offer is.
pub fn names(seed: i64) -> [String; 3] {
    const WORDS: &str = "the elder scrolls klaatu berata niktu xyzzy bless curse light darkness \
        fire air earth water hot dry cold wet ignite snuff embiggen twist shorten stretch fiddle \
        destroy imbue galvanize enchant free limited range of towards inside sphere cube self \
        other ball mental physical grow shrink demon elemental spirit animal creature beast \
        humanoid undead fresh stale";
    let words: Vec<&str> = WORDS.split_whitespace().collect();
    let mut random = JavaRandom::new(seed);
    [(); 3].map(|()| {
        let count = random.int(2) + 3;
        (0..count)
            .map(|_| words[random.int(words.len() as u32)])
            .collect::<Vec<_>>()
            .join(" ")
    })
}

/// Whether a window's `row`th offer can be taken with what is in the table: ContainerEnchantment.
/// func_40233_a's first test, the levels aside.
pub fn offered(window: &Window, row: usize) -> bool {
    window.kind == WINDOW
        && window.progress.get(row).is_some_and(|&level| level > 0)
        && window.slots.first().is_some_and(Option::is_some)
}

#[cfg(test)]
mod tests;
