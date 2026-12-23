use super::*;

fn stack(id: u16) -> ItemStack {
    ItemStack {
        id,
        count: 1,
        damage: 0,
        enchants: Enchants::NONE,
    }
}

fn add(hash: &mut i64, value: i64) {
    *hash = hash.wrapping_mul(31).wrapping_add(value);
}

/// The offers and what they put on, for 7600 tables, held to what Release 1.0's own classes
/// answer from the same random numbers: a rolling hash of all of it, taken from its jar.
#[test]
fn late_offers_and_choices_are_release_ones() {
    let mut hash = 17;
    for item in [
        256, 267, 268, 272, 276, 278, 283, 285, 298, 301, 304, 306, 309, 310, 313, 314, 317, 293,
        261,
    ] {
        for seed in 0..400_i64 {
            let mut random = JavaRandom::new(seed * 7919 + i64::from(item));
            let shelves = (seed % 36) as i32;
            let offers = [0, 1, 2].map(|row| offer(&mut random, row, shelves, stack(item)));
            offers
                .iter()
                .for_each(|&level| add(&mut hash, level.into()));
            for level in offers {
                let chosen = choose(&mut random, stack(item), level);
                if chosen.is_empty() {
                    add(&mut hash, -1);
                    continue;
                }
                for (id, level) in chosen.iter() {
                    add(&mut hash, i64::from(id) * 10 + i64::from(level));
                }
                add(&mut hash, chosen.iter().count() as i64);
            }
        }
    }
    assert_eq!(hash, -634_963_048_688_292_784);
    let best = offer(&mut JavaRandom::new(5), 2, 30, stack(276));
    assert_eq!(best, 45);
}

#[test]
fn late_offers_are_written_in_release_ones_words() {
    let mut hash = 17;
    for seed in 0..200 {
        for name in names(seed * 104_729) {
            let java = (name.encode_utf16())
                .fold(0_i32, |h, c| h.wrapping_mul(31).wrapping_add(i32::from(c)));
            add(&mut hash, java.into());
        }
    }
    assert_eq!(hash, 1_903_947_402_417_548_156);
}

#[test]
fn late_enchantments_are_named_and_saved() {
    let mut sword = stack(276);
    assert!(enchantable(sword) && tooltip(sword, "Diamond Sword").is_none());
    let mut fields = Vec::new();
    write(sword, &mut fields);
    assert!(fields.is_empty(), "a plain stack is saved as Beta saves it");
    sword.enchants = Enchants::of([(16, 5), (19, 2), (21, 3)]);
    assert!(!enchantable(sword));
    assert_eq!(
        tooltip(sword, "Diamond Sword").expect("lines"),
        [
            "§bDiamond Sword",
            "§7Sharpness V",
            "§7Knockback II",
            "§7Looting III"
        ]
    );
    write(sword, &mut fields);
    assert_eq!(read(&Tag::Compound(fields)), sword.enchants);
    assert!(read(&Tag::Compound(Vec::new())).is_empty());
    assert_eq!(efficiency(Some(sword)), 0.);
    sword.enchants = Enchants::of([(32, 4)]);
    assert_eq!(efficiency(Some(sword)), 17.);
}
