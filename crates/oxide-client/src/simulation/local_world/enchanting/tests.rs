use super::{
    experience::tests::{Flat, rules as with},
    *,
};
use crate::enchants::Enchants;

fn stack(id: u16, enchants: &[(u8, u8)]) -> ItemStack {
    ItemStack {
        id,
        count: 1,
        damage: 0,
        enchants: Enchants::of(enchants.iter().copied()),
    }
}

/// The dropped stacks' numbers and how many of each, and they are gone.
fn dropped(flat: &mut Flat) -> std::collections::BTreeMap<u16, u32> {
    let mut found = std::collections::BTreeMap::new();
    for entity in flat.world.entities.values() {
        if let Kind::Item { stack, .. } = entity.kind {
            *found.entry(stack.id).or_default() += u32::from(stack.count);
        }
    }
    flat.world.entities.clear();
    found
}

/// Digs `count` of a block with `tool`, and what they left.
fn dig(
    flat: &mut Flat,
    (id, meta): (u8, u8),
    tool: ItemStack,
    count: usize,
) -> std::collections::BTreeMap<u16, u32> {
    let p = flat.feet.floor().as_ivec3() + IVec3::X * 2;
    let mut inventory = Inventory::default();
    for _ in 0..count {
        inventory.slots[36] = Some(tool);
        flat.world.set_block(p, id, meta);
        flat.world.remove(p, &mut inventory);
        flat.world.set_block(p, block::AIR, 0);
    }
    dropped(flat)
}

#[test]
fn late_table_offers_and_enchants() -> Result<()> {
    let _late = late::Opened::new(late::Groups::all());
    for experience in [true, false] {
        let mut flat = Flat::new("late-table", &with(experience, true))?;
        let table = flat.feet.floor().as_ivec3() + IVec3::X * 3;
        flat.world.set_block(table, late::ENCHANTMENT_TABLE, 0);
        for (x, z) in (-2..=2_i32).flat_map(|x| (-2..=2_i32).map(move |z| (x, z))) {
            if x.abs() == 2 || z.abs() == 2 {
                for y in 0..=1 {
                    let p = table + IVec3::new(x, y, z);
                    flat.world.set_block(p, block::BOOKSHELF, 0);
                }
            }
        }
        // Every one of the ring's 16 places, two high.
        assert_eq!(flat.world.shelves(table), 32);
        let mut inventory = Inventory::default();
        inventory.slots[36] = Some(stack(276, &[]));
        inventory.slots[37] = Some(stack(264, &[]));
        flat.world.activate(table, &mut inventory);
        assert_eq!(inventory.window.as_ref().expect("open").kind, WINDOW);
        // The sword goes in by ordinary clicks: the hotbar's first is slot 28.
        inventory.click(28, 0, false);
        inventory.click(0, 0, false);
        inventory.transaction(inventory.window.as_ref().unwrap().id, 1, true);
        inventory.transaction(inventory.window.as_ref().unwrap().id, 2, true);
        flat.world.store_window(&inventory);
        flat.world.show_window(&mut inventory);
        let offers = inventory.window.as_ref().unwrap().progress;
        assert!(offers.iter().all(|&level| level > 0), "{offers:?}");
        let cost = i32::from(offers[2]);
        flat.world.player.experience.level = cost - 1;
        // Too dear with experience, and free without it.
        assert_eq!(flat.world.enchant(2, &mut inventory), !experience);
        if experience {
            flat.world.player.experience.level = cost + 3;
            assert!(flat.world.enchant(2, &mut inventory));
            assert_eq!(flat.world.player.experience.level, 3);
        } else {
            assert_eq!(flat.world.player.experience.level, cost - 1);
        }
        let window = inventory.window.as_ref().unwrap();
        let sword = window.slots[0].expect("the sword");
        assert!(sword.id == 276 && !sword.enchants.is_empty());
        assert_eq!(window.progress, [0; 3], "nothing more to put on it");
        assert!(!flat.world.enchant(2, &mut inventory));
        // Back out by a shift-click, whole.
        inventory.click(0, 0, true);
        assert_eq!(inventory.slots[44], Some(sword));
        // The table gone, the window is not usable.
        flat.world.set_block(table, block::AIR, 0);
        assert!(!flat.world.window_usable());
    }
    // And with the rule off it opens nothing.
    let mut flat = Flat::new("late-table-off", &with(true, false))?;
    let table = flat.feet.floor().as_ivec3() + IVec3::X * 3;
    flat.world.set_block(table, late::ENCHANTMENT_TABLE, 0);
    let mut inventory = Inventory::default();
    flat.world.activate(table, &mut inventory);
    assert!(inventory.window.is_none());
    Ok(())
}

#[test]
fn late_books_open_to_a_player() -> Result<()> {
    let _late = late::Opened::new(late::Groups::all());
    let mut flat = Flat::new("late-book", &with(true, true))?;
    let near = flat.feet.floor().as_ivec3() + IVec3::X * 2;
    let far = near - IVec3::X * 7;
    for p in [near, far] {
        flat.world.set_block(p, late::ENCHANTMENT_TABLE, 0);
    }
    for _ in 0..20 {
        flat.world.tick_books();
    }
    let open = |p: IVec3| flat.world.terrain.books[&tile_key(p)].opened();
    assert_eq!((open(near), open(far)), (1., 0.));
    flat.world.set_block(near, block::AIR, 0);
    flat.world.tick_books();
    assert_eq!(flat.world.terrain.books.len(), 1);
    Ok(())
}

#[test]
fn late_enchanted_stacks_are_whole_through_clicks_drops_and_saves() -> Result<()> {
    let mut flat = Flat::new("late-stacks", &with(true, true))?;
    let sword = stack(276, &[(16, 4), (20, 2)]);
    let other = stack(276, &[(17, 4)]);
    assert!(!crate::item_names::same_kind(sword, other));
    // Two swords are two swords: one is put on the other and they change places.
    let mut inventory = Inventory::default();
    inventory.open_player();
    let mut slots = [None; 45];
    (slots[36], slots[37]) = (Some(sword), Some(other));
    inventory.set_player_slots(slots);
    inventory.click(36, 0, false);
    inventory.click(37, 0, false);
    assert_eq!(
        (inventory.slots[37], inventory.cursor),
        (Some(sword), Some(other))
    );
    inventory.click(36, 0, false);
    inventory.click(37, 0, true);
    assert!(inventory.slots[9..36].contains(&Some(sword)));
    // Thrown, saved with its chunk, and picked up.
    flat.world.player.slots = [None; 45];
    flat.world.throw(sword);
    let (&id, item) = flat.world.entities.iter().next().expect("a drop");
    let mut back = Entity::from_nbt(&item.to_nbt(), 3).expect("a drop");
    assert!(matches!(back.kind, Kind::Item { stack, .. } if stack == sword));
    back.position = flat.feet + DVec3::Y * 0.2;
    flat.world.entities.insert(id, back);
    flat.tick(3);
    assert!(flat.world.player.slots.contains(&Some(sword)));
    // In a chest.
    let items = [Some(sword), None, Some(stack(1, &[]))];
    let tag = crate::nbt::Tag::Compound(vec![(
        "Items".into(),
        crate::world_tiles::write_items(&items),
    )]);
    assert_eq!(crate::world_tiles::read_items(&tag, 3), items);
    Ok(())
}

#[test]
fn late_silk_touch_and_fortune_change_what_blocks_leave() -> Result<()> {
    let mut flat = Flat::new("late-dig", &with(true, true))?;
    let pick = |enchants: &[(u8, u8)]| stack(278, enchants);
    let silk = [(rules::SILK_TOUCH, 1)];
    for (block, left) in [
        ((block::STONE, 0), 1),
        ((block::DIAMOND_ORE, 0), 56),
        ((block::REDSTONE_ORE_LIT, 0), 73),
        ((block::GLASS, 0), 20),
        ((block::GRASS, 0), 2),
    ] {
        let found = dig(&mut flat, block, pick(&silk), 3);
        assert_eq!(found.into_iter().collect::<Vec<_>>(), [(left, 3)]);
    }
    // Ice it leaves as it is, and a chest is not taken whole for it.
    assert!(dig(&mut flat, (block::ICE, 0), pick(&silk), 3).is_empty());
    let plain = dig(&mut flat, (block::DIAMOND_ORE, 0), pick(&[]), 300);
    assert_eq!(plain[&264], 300);
    // BlockOre.func_40198_a: one to four with fortune III, 2.2 of each on average.
    let fortune = [(rules::FORTUNE, 3)];
    let more = dig(&mut flat, (block::DIAMOND_ORE, 0), pick(&fortune), 300);
    assert!((560..760).contains(&more[&264]), "{more:?}");
    // Never more of what leaves itself, and always flint of gravel.
    let iron = dig(&mut flat, (block::IRON_ORE, 0), pick(&fortune), 50);
    assert_eq!(iron[&15], 50);
    let spade = stack(277, &fortune);
    assert_eq!(dig(&mut flat, (block::GRAVEL, 0), spade, 40)[&318], 40);
    Ok(())
}

#[test]
fn late_tools_dig_faster_and_last_longer() -> Result<()> {
    let speed = |held: ItemStack| {
        let more = rules::efficiency(Some(held));
        crate::registry::strength_with(held.id, block::STONE, false, true, more)
    };
    // A diamond pickaxe's 8, and 26 more at efficiency V.
    let ratio = speed(stack(278, &[(rules::EFFICIENCY, 5)])) / speed(stack(278, &[]));
    assert!((ratio - 34. / 8.).abs() < 1e-4);
    let mut random = JavaRandom::new(1);
    let held = Some(stack(278, &[(rules::UNBREAKING, 3)]));
    let spares = (0..4000).filter(|_| spared(held, &mut random)).count();
    assert!((2900..3100).contains(&spares), "three in four: {spares}");
    let mut random = JavaRandom::new(1);
    let mut untouched = JavaRandom::new(1);
    assert!(!spared(Some(stack(278, &[])), &mut random));
    assert_eq!(
        random.long(),
        untouched.long(),
        "no number is drawn for a plain tool"
    );
    Ok(())
}

#[test]
fn late_armour_wards_off_what_it_is_for() -> Result<()> {
    let mut flat = Flat::new("late-wards", &with(true, true))?;
    let mut taken = |enchants: &[(u8, u8)], source: Source| {
        for (slot, id) in (5..9).zip([310, 311, 312, 313]) {
            flat.world.player.slots[slot] = Some(stack(id, enchants));
        }
        flat.world.life.remainder = 0;
        (0..100).map(|_| flat.world.warded(20, source)).sum::<i32>()
    };
    let all = 2000;
    assert_eq!(taken(&[], Source::Blow), all);
    // Four pieces of the best: 44 points, held to 25, so 13 to 20 of 25 are warded off.
    let best = taken(&[(0, 4)], Source::Blow);
    assert!((all / 5..all * 13 / 25).contains(&best), "{best}");
    assert_eq!(taken(&[(0, 4)], Source::Void), all);
    for (id, own) in [
        (1, Source::Burn),
        (2, Source::Fall),
        (3, Source::Blast),
        (4, Source::Shot),
    ] {
        assert!(taken(&[(id, 3)], own) < all, "{own:?}");
        assert_eq!(taken(&[(id, 3)], Source::Blow), all);
        assert_eq!(taken(&[(id, 3)], Source::Within), all);
    }
    Ok(())
}

#[test]
fn late_weapons_hit_harder_throw_burn_and_loot() -> Result<()> {
    let mut flat = Flat::new("late-weapons", &with(true, true))?;
    let mut most = |enchants: &[(u8, u8)], species: Species| {
        let held = Some(stack(276, enchants));
        (0..400)
            .map(|_| flat.world.sharpened(held, species))
            .max()
            .unwrap()
    };
    assert_eq!(most(&[(rules::SHARPNESS, 5)], Species::Pig), 15);
    assert_eq!(most(&[(rules::SMITE, 5)], Species::Zombie), 20);
    assert_eq!(most(&[(rules::SMITE, 5)], Species::Spider), 0);
    assert_eq!(most(&[(rules::BANE_OF_ARTHROPODS, 3)], Species::Spider), 12);
    assert_eq!(most(&[], Species::Zombie), 0);
    let mut struck = |enchants: &[(u8, u8)]| {
        let mut inventory = Inventory::default();
        inventory.slots[36] = Some(stack(276, enchants));
        // The player looks along +Z.
        flat.world.player.yaw = 0.;
        let pig = flat.mob(Species::Pig, 0.);
        let mob = flat.world.entities.get_mut(&pig).expect("a pig");
        mob.position.z += 2.;
        mob.living_mut().health = 200;
        flat.world.attack_entity(pig, &mut inventory);
        let mob = &flat.world.entities[&pig];
        let found = (mob.motion.velocity.z, mob.fire);
        flat.world.entities.clear();
        found
    };
    let (plain, thrown) = (struck(&[]), struck(&[(rules::KNOCKBACK, 2)]));
    assert!(
        (thrown.0 - plain.0 - 1.).abs() < 1e-3,
        "{plain:?} {thrown:?}"
    );
    assert_eq!((plain.1, struck(&[(rules::FIRE_ASPECT, 2)]).1), (0, 160));
    let mut leather = |enchants: &[(u8, u8)]| {
        flat.world.player.slots[36] = Some(stack(276, enchants));
        for _ in 0..200 {
            let cow = flat.mob(Species::Cow, 3.);
            let mut mob = flat.world.entities.remove(&cow).expect("a cow");
            let by = Attacker {
                at: flat.feet,
                who: Some(Target::Player),
            };
            mob.attack_mob(Some(by), 1000, &mut flat.world);
        }
        dropped(&mut flat).get(&334).copied().unwrap_or(0)
    };
    // One a cow on average, and one and a half more at looting III.
    let (plain, more) = (leather(&[]), leather(&[(rules::LOOTING, 3)]));
    assert!(
        (150..250).contains(&plain) && (420..580).contains(&more),
        "{plain} {more}"
    );
    Ok(())
}
