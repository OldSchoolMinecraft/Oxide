//! The potions against what Release 1.0's own classes make of every damage value
//! (`tests/fixtures/potions-1.0`).
use super::*;
use crate::late::{Group, Groups, Opened};
use serde_json::Value;

struct Hash(u64);

impl Hash {
    fn new() -> Self {
        Self(0xcbf2_9ce4_8422_2325)
    }
    fn bytes(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            self.0 = (self.0 ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3);
        }
    }
    fn number(&mut self, value: i32) {
        self.bytes(&value.to_le_bytes());
    }
    fn text(&mut self, text: &str) {
        self.bytes(text.as_bytes());
        self.bytes(b"\n");
    }
    fn is(&self, java: &Value, what: &str) {
        assert_eq!(format!("{:016x}", self.0), java.as_str().unwrap(), "{what}");
    }
}

fn java() -> Value {
    serde_json::from_str(include_str!(
        "../../../tests/fixtures/potions-1.0/hashes.json"
    ))
    .unwrap()
}

fn stack(id: u16, count: u8, damage: u16) -> Option<ItemStack> {
    Some(ItemStack {
        id,
        count,
        damage,
        enchants: Default::default(),
    })
}

#[test]
fn late_potions_are_javas_for_every_damage_value() {
    let _late = Opened::new(Groups::all());
    let java = java();
    let [mut effects, mut colours, mut prefixes, mut names] = [(); 4].map(|()| Hash::new());
    for damage in 0..32768_u16 {
        match effect(damage) {
            None => effects.number(-1),
            Some(on) => {
                for number in [1, on.effect as i32, on.left, i32::from(on.amplifier)] {
                    effects.number(number);
                }
            }
        }
        colours.number(color(damage) as i32);
        prefixes.number(i32::from(damage >> 1 & 31));
        prefixes.number(if splash(damage) { 154 } else { 140 });
        prefixes.number(i32::from(
            effect(damage).is_some_and(|on| at_once(on.effect)),
        ));
        names.text(name(damage));
        let notes = notes(stack(late::POTION, 1, damage).unwrap());
        names.number(notes.len() as i32);
        notes.iter().for_each(|note| names.text(note));
    }
    effects.is(&java["effects"], "effects");
    colours.is(&java["colours"], "colours");
    prefixes.is(&java["prefixes"], "prefixes");
    names.is(&java["names"], "names");
}

#[test]
fn late_brewing_is_javas_for_every_ingredient() {
    let java = java();
    let known = java["brewing"].as_object().unwrap();
    for id in 0..=2266 {
        assert_eq!(ingredient(id), known.contains_key(&id.to_string()), "{id}");
    }
    for (id, wanted) in known {
        let id: u16 = id.parse().unwrap();
        let mut hash = Hash::new();
        for damage in 0..32768_u16 {
            hash.number(brew(damage, id).unwrap().into());
            let mut stand = Stand {
                items: [stack(late::POTION, 1, damage), None, None, stack(id, 2, 0)],
                ..Stand::default()
            };
            hash.number(stand.can_brew().into());
            stand.finish();
            hash.number(stand.items[0].unwrap().damage.into());
            hash.number(stand.items[3].unwrap().count.into());
        }
        hash.is(wanted, &format!("ingredient {id}"));
    }
}

#[test]
fn late_stand_takes_as_long_as_javas_and_stops_without_its_ingredient() {
    let java = java();
    let mut stand = Stand {
        items: [
            stack(late::POTION, 1, 0),
            None,
            stack(late::GLASS_BOTTLE, 1, 0),
            stack(late::NETHER_WART_ITEM, 1, 0),
        ],
        ..Stand::default()
    };
    // The block shows both bottles, once.
    assert_eq!(stand.tick(), (true, Some(0b101)));
    assert_eq!(i64::from(stand.left), java["brew_time"].as_i64().unwrap());
    let mut ticks = 1;
    while stand.items[0] == stack(late::POTION, 1, 0) {
        assert_eq!(stand.tick(), (true, None));
        ticks += 1;
    }
    assert_eq!(ticks, java["ticks_to_brew"].as_i64().unwrap());
    // Awkward; the glass bottle is left as it is, and the wart is used up.
    assert_eq!(stand.items[0], stack(late::POTION, 1, 16));
    assert_eq!(stand.items[2], stack(late::GLASS_BOTTLE, 1, 0));
    assert_eq!((stand.items[3], stand.left), (None, 0));
    assert_eq!(stand.tick(), (false, None));

    // Another ingredient put in halfway starts the brew again; none stops it.
    stand.items[3] = stack(353, 1, 0);
    for _ in 0..100 {
        stand.tick();
    }
    assert_eq!(stand.left, BREWING_TICKS - 99);
    stand.items[3] = stack(late::GHAST_TEAR, 1, 0);
    stand.tick();
    assert_eq!(stand.left, 0);
    stand.tick();
    assert_eq!(stand.left, BREWING_TICKS);
    stand.items[3] = None;
    stand.tick();
    assert_eq!(stand.left, 0);
}

#[test]
fn late_potions_each_have_a_picture_and_nothing_else_has_notes() {
    let places: Vec<u16> = pictures().map(|(place, ..)| place).collect();
    for damage in 0..32768 {
        let place = icon(damage) - crate::assets::late_textures::ITEM_PAGE;
        let at = places.iter().position(|own| *own == place).unwrap();
        let (_, bottle, liquid) = pictures().nth(at).unwrap();
        assert_eq!(liquid, color(damage));
        assert_eq!(bottle == SPLASH_TILE, splash(damage));
    }
    // With no late world open, the number is a mod's.
    {
        let _none = crate::content::Installing::new(Default::default());
        assert!(notes(stack(late::POTION, 1, 8193).unwrap()).is_empty());
    }
    let _late = Opened::new(Groups::default().with(Group::Brewing));
    assert!(notes(stack(late::GLASS_BOTTLE, 1, 5).unwrap()).is_empty());
    assert_eq!(
        notes(stack(late::POTION, 1, 8193 | 32).unwrap()),
        ["§7Regeneration II (0:22)"]
    );
}

#[test]
fn late_brewing_recipes_need_the_rule() {
    let cell = |id| stack(id, 1, 0);
    let wart = [None; 9];
    let grid = |cells: &[(usize, u16)]| {
        let mut grid = wart;
        for &(at, id) in cells {
            grid[at] = cell(id);
        }
        grid
    };
    let recipes = [
        // Three of glass: bottles.
        (grid(&[(0, 20), (2, 20), (4, 20)]), late::GLASS_BOTTLE, 3),
        (
            grid(&[(1, late::BLAZE_ROD), (3, 4), (4, 4), (5, 4)]),
            late::BREWING_STAND_ITEM,
            1,
        ),
        (
            grid(&[
                (0, 265),
                (2, 265),
                (3, 265),
                (5, 265),
                (6, 265),
                (7, 265),
                (8, 265),
            ]),
            late::CAULDRON_ITEM,
            1,
        ),
        (grid(&[(4, late::BLAZE_ROD)]), late::BLAZE_POWDER, 2),
        (
            grid(&[(0, late::BLAZE_POWDER), (1, 341)]),
            late::MAGMA_CREAM,
            1,
        ),
        (
            grid(&[(0, late::SPIDER_EYE), (1, 39), (2, 353)]),
            late::FERMENTED_SPIDER_EYE,
            1,
        ),
        (
            grid(&[(0, late::MELON), (1, late::GOLD_NUGGET)]),
            late::GLISTERING_MELON,
            1,
        ),
    ];
    let without = (Group::ALL.iter())
        .filter(|group| **group != Group::Brewing)
        .fold(Groups::default(), |all, group| all.with(*group));
    // Eyes of ender are made of blaze powder too: it and magma cream come with the rods.
    let powder = [late::BLAZE_POWDER, late::MAGMA_CREAM];
    for (on, groups) in [(true, Groups::all()), (false, without)] {
        let _late = Opened::new(groups);
        for (grid, id, count) in &recipes {
            let made = crate::crafting::result(grid, 3);
            let on = on || powder.contains(id);
            assert_eq!(made, on.then(|| stack(*id, *count, 0)).flatten(), "{id}");
        }
    }
}
