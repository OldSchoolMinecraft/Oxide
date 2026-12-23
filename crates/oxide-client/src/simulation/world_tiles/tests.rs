use super::*;

#[test]
fn furnace_smelts_and_round_trips() {
    let stack = |id, count| {
        Some(ItemStack {
            id,
            count,
            damage: 0,
            enchants: Default::default(),
        })
    };
    let mut f = Furnace {
        items: [stack(4, 2), stack(280, 1), None],
        ..Default::default()
    };
    // A stick burns 100 ticks: lit at once, out before the first stone is done.
    assert!(f.tick());
    assert_eq!((f.burn, f.item_burn, f.items[1]), (100, 100, None));
    let mut swaps = 0;
    for _ in 0..300 {
        swaps += usize::from(f.tick());
    }
    assert_eq!((swaps, f.burn, f.cook, f.items[2]), (1, 0, 0, None));
    // Coal burns 1600 ticks, enough for both.
    f.items[1] = stack(263, 1);
    for _ in 0..401 {
        f.tick();
    }
    assert_eq!(f.items[2], stack(1, 2));
    assert_eq!(f.items[0], None);
    let tile = Tile::Furnace(f);
    let (p, back) = Tile::from_nbt(&tile.to_nbt(IVec3::new(1, 2, 3))).unwrap();
    assert_eq!(p, IVec3::new(1, 2, 3));
    assert_eq!(back.items(), tile.items());
}

#[test]
fn spawner_defaults_to_pig_and_round_trips() {
    // BlockMobSpawner.getBlockEntity: a placed spawner is a pig's, 20 ticks from its first.
    let Some(Tile::Spawner(placed)) = Tile::new(block::SPAWNER) else {
        panic!("a spawner block has a tile entity");
    };
    assert_eq!((placed.mob.as_str(), placed.delay), ("Pig", 20));
    let tile = Tile::Spawner(Spawner {
        mob: "Zombie".into(),
        delay: 345,
        yaw: 90.,
        last_yaw: 80.,
    });
    let tag = tile.to_nbt(IVec3::new(-7, 20, 9));
    assert_eq!(tag.string("id"), "MobSpawner");
    assert_eq!(tag.string("EntityId"), "Zombie");
    assert_eq!(tag.short("Delay"), 345);
    let (p, back) = Tile::from_nbt(&tag).unwrap();
    assert_eq!(p, IVec3::new(-7, 20, 9));
    // The turn of the mob in the cage isn't saved.
    let Tile::Spawner(back) = back else {
        panic!("a MobSpawner loads as a spawner");
    };
    assert_eq!(
        (back.mob.as_str(), back.delay, back.yaw),
        ("Zombie", 345, 0.)
    );
}
