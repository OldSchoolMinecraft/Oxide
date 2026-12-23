use super::*;
use crate::late::{Group, Groups, Opened};

/// A world of Beta's land, to try the blocks in high over it.
struct Trial {
    world: LocalWorld,
    dir: std::path::PathBuf,
    inventory: Inventory,
    /// A place at y 100 with nothing around it.
    at: IVec3,
}

impl Trial {
    fn new(name: &str) -> Result<Self> {
        let dir = std::env::temp_dir().join(format!("oxide-late-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let rules = Rules::default();
        let mut world = LocalWorld::open(&dir, "Test", "173", 2, &rules, &AtomicBool::new(false))?;
        let feet = world.player.feet.floor().as_ivec3();
        let at = IVec3::new(feet.x, 100, feet.z);
        // Out of the way of what is placed.
        world.player.feet = at.as_dvec3() + DVec3::new(0.5, 10., 0.5);
        let inventory = Inventory::default();
        Ok(Self {
            world,
            dir,
            inventory,
            at,
        })
    }

    fn hold(&mut self, id: u16, count: u8, damage: u16) {
        self.inventory.slots[36] = Some(ItemStack {
            id,
            count,
            damage,
            enchants: Default::default(),
        });
    }

    fn held(&self) -> Option<(u16, u8)> {
        self.inventory.slots[36].map(|s| (s.id, s.count))
    }

    fn hit(&self, pos: IVec3, face: u8) -> BlockHit {
        BlockHit {
            pos,
            face,
            state: self.world.terrain.block_state(pos),
            bounds: Default::default(),
            distance: 0.,
        }
    }

    fn click(&mut self, pos: IVec3, face: u8) {
        let hit = self.hit(pos, face);
        self.world.place(hit, &mut self.inventory);
    }

    fn state(&self, p: IVec3) -> (u8, u8) {
        self.world.terrain.block_state(p)
    }

    /// How many of an item lie about.
    fn lying(&self, id: u16) -> usize {
        (self.world.entities.values())
            .map(|e| match e.kind {
                Kind::Item { stack, .. } if stack.id == id => usize::from(stack.count),
                _ => 0,
            })
            .sum()
    }

    fn done(self) -> Result<()> {
        drop(self.world);
        std::fs::remove_dir_all(self.dir)?;
        Ok(())
    }
}

#[test]
fn late_gates_open_away_from_the_player() -> Result<()> {
    let _opened = Opened::new(Groups::all());
    let mut t = Trial::new("gate")?;
    let p = t.at;
    t.world.set_block(p - IVec3::Y, block::STONE, 0);
    // Facing south (0), and a player who looks each of the four ways.
    for (yaw, open) in [(0., 4), (90., 4), (180., 6), (270., 4), (-180., 6)] {
        t.world.set_block(p, late::FENCE_GATE, 0);
        t.world.player.yaw = yaw;
        t.world.effects.clear();
        t.click(p, 2);
        assert_eq!(t.state(p), (late::FENCE_GATE, open), "looking {yaw}");
        assert_eq!(t.world.effects, [(1003, p, 0)], "the door's sound");
        t.click(p, 2);
        assert_eq!(t.state(p), (late::FENCE_GATE, open & 3), "shut again");
    }
    // BlockFenceGate of 1.0 has no onNeighborBlockChange: power does nothing.
    let shut = t.state(p);
    t.world.set_block(p + IVec3::X, block::STONE, 0);
    t.world
        .set_block(p + IVec3::X + IVec3::Y, block::LEVER, 5 | 8);
    t.world
        .set_block(p + IVec3::NEG_X, block::REDSTONE_TORCH_LIT, 5);
    assert_eq!(t.state(p), shut);
    t.done()
}

#[test]
fn late_bone_meal_grows_huge_mushrooms_and_stems() -> Result<()> {
    let _opened = Opened::new(Groups::all());
    let mut t = Trial::new("bone-meal")?;
    let p = t.at;
    let caps = |t: &Trial, id: u8| {
        let mut count = 0;
        for x in -3..=3 {
            for y in 0..8 {
                for z in -3..=3 {
                    count += usize::from(t.state(p + IVec3::new(x, y, z)).0 == id);
                }
            }
        }
        count
    };
    let mushroom = |t: &mut Trial, id: u8, roof: bool| {
        for x in -4..=4 {
            for y in -1..12 {
                for z in -4..=4 {
                    t.world.set_block(p + IVec3::new(x, y, z), block::AIR, 0);
                }
            }
        }
        t.world.set_block(p - IVec3::Y, block::DIRT, 0);
        if roof {
            t.world.set_block(p + IVec3::Y * 2, block::STONE, 0);
        }
        // As a mushroom is put in the dark: nothing asks if it can stay.
        t.world.blocks(|b| b.set(p, id));
        t.hold(351, 5, 15);
        t.click(p, 1);
    };
    mushroom(&mut t, block::RED_MUSHROOM, false);
    assert!(caps(&t, late::RED_CAP) > 40);
    assert_eq!(t.state(p), (late::RED_CAP, 10), "the stem");
    assert_eq!(t.held(), Some((351, 4)));
    mushroom(&mut t, block::BROWN_MUSHROOM, false);
    assert!(caps(&t, late::BROWN_CAP) > 40);
    // No room: the small one stays, and so does the bone meal.
    mushroom(&mut t, block::BROWN_MUSHROOM, true);
    assert_eq!(
        (t.state(p).0, t.held()),
        (block::BROWN_MUSHROOM, Some((351, 5)))
    );
    // Without the rule it is as in Beta 1.7.3.
    late::open(Some(Groups::default().with(Group::Melons)));
    mushroom(&mut t, block::BROWN_MUSHROOM, false);
    assert_eq!(
        (t.state(p).0, t.held()),
        (block::BROWN_MUSHROOM, Some((351, 5)))
    );

    t.world.set_block(p, block::AIR, 0);
    t.world.set_block(p - IVec3::Y, block::FARMLAND, 7);
    t.world.set_block(p, late::MELON_STEM, 2);
    t.click(p, 1);
    assert_eq!(
        (t.state(p), t.held()),
        ((late::MELON_STEM, 7), Some((351, 4)))
    );
    t.done()
}

#[test]
fn late_seeds_go_in_their_own_soil() -> Result<()> {
    let opened = Opened::new(Groups::all());
    let mut t = Trial::new("seeds")?;
    let (soil, wall) = (t.at, t.at + IVec3::X * 3);
    let cases = [
        (late::PUMPKIN_SEEDS, block::FARMLAND, late::PUMPKIN_STEM),
        (late::MELON_SEEDS, block::FARMLAND, late::MELON_STEM),
        (late::NETHER_WART_ITEM, block::SOULSAND, late::NETHER_WART),
    ];
    for (seeds, right, plant) in cases {
        for under in [block::FARMLAND, block::SOULSAND, block::DIRT] {
            t.world.set_block(soil + IVec3::Y, block::AIR, 0);
            t.world.set_block(soil, under, 0);
            t.hold(seeds, 3, 0);
            t.click(soil, 1);
            let grown = (t.state(soil + IVec3::Y), t.held()) == ((plant, 0), Some((seeds, 2)));
            assert_eq!(grown, under == right, "{seeds} on {under}");
        }
        // Not against a wall that stands beside its soil.
        t.world.set_block(wall, right, 0);
        t.world.set_block(wall + IVec3::Y, block::AIR, 0);
        t.world
            .set_block(wall + IVec3::new(1, 1, 0), block::STONE, 0);
        t.hold(seeds, 3, 0);
        t.click(wall + IVec3::new(1, 1, 0), 4);
        assert_eq!(
            (t.state(wall + IVec3::Y).0, t.held()),
            (block::AIR, Some((seeds, 3)))
        );
    }
    // In a world without them the numbers are nothing.
    drop(opened);
    let _held = crate::content::Installing::new(crate::content::Content::default());
    t.world.set_block(soil + IVec3::Y, block::AIR, 0);
    t.world.set_block(soil, block::FARMLAND, 0);
    t.hold(late::MELON_SEEDS, 3, 0);
    t.click(soil, 1);
    assert_eq!(
        (t.state(soil + IVec3::Y).0, t.held()),
        (block::AIR, Some((362, 3)))
    );
    t.done()
}

#[test]
fn late_lily_pads_go_on_still_water() -> Result<()> {
    let _opened = Opened::new(Groups::all());
    let mut t = Trial::new("lily")?;
    let water = t.at;
    t.world.set_block(water - IVec3::Y, block::STONE, 0);
    t.world.blocks(|b| b.set(water, block::WATER_STILL));
    t.world.player.feet = water.as_dvec3() + DVec3::new(0.5, 1.5, 0.5);
    t.world.player.pitch = 90.;
    t.hold(late::LILY_PAD.into(), 2, 0);
    // The click lands on the stone under the water, and the water is found all the same.
    t.click(water - IVec3::Y, 1);
    assert_eq!(t.state(water + IVec3::Y).0, late::LILY_PAD);
    assert_eq!(t.held(), Some((late::LILY_PAD.into(), 1)));
    // Not on land, and it goes with its water.
    t.world.player.pitch = -90.;
    let land = water + IVec3::X * 4;
    t.world.set_block(land, block::GRASS, 0);
    t.click(land, 1);
    assert_eq!(t.state(land + IVec3::Y).0, block::AIR);
    t.world.set_block(water, block::STONE, 0);
    assert_eq!(t.state(water + IVec3::Y).0, block::AIR);
    assert_eq!(t.lying(late::LILY_PAD.into()), 1);
    t.done()
}

#[test]
fn late_dragon_egg_moves_when_touched() -> Result<()> {
    let _opened = Opened::new(Groups::all());
    let mut t = Trial::new("egg")?;
    let p = t.at;
    let find = |t: &Trial| {
        let mut found = Vec::new();
        for x in -40..=40 {
            for y in -30..=27 {
                for z in -40..=40 {
                    let q = p + IVec3::new(x, y, z);
                    if t.state(q).0 == late::DRAGON_EGG {
                        found.push(q);
                    }
                }
            }
        }
        found
    };
    t.world.set_block(p - IVec3::Y, block::STONE, 0);
    t.world.set_block(p, late::DRAGON_EGG, 0);
    t.world.particles.clear();
    t.click(p, 1);
    let found = find(&t);
    assert_eq!(found.len(), 1, "{found:?}");
    let to = found[0];
    let off = (to - p).abs();
    assert!(to != p && off.x < 16 && off.y < 8 && off.z < 16, "{to}");
    // A trail of 128, less what is over 16 blocks from the player's eyes.
    assert!((1..=128).contains(&t.world.particles.len()));
    // The first click of digging moves it too, and digs nothing.
    let hit = t.hit(to, 1);
    assert_eq!(t.world.dig(0, hit, &mut t.inventory), None);
    let again = find(&t);
    assert!(again.len() == 1 && again[0] != to, "{again:?}");
    t.done()
}

#[test]
fn late_vines_come_by_shears_alone() -> Result<()> {
    let _opened = Opened::new(Groups::all());
    let mut t = Trial::new("vines")?;
    let p = t.at;
    let cut = |t: &mut Trial, tool: u16| {
        t.world.set_block(p + IVec3::X, block::STONE, 0);
        t.world.set_block(p, late::VINE, 8);
        t.hold(tool, 1, 0);
        let hit = t.hit(p, 4);
        t.world.dig(2, hit, &mut t.inventory);
        assert_eq!(t.state(p).0, block::AIR);
        let wear = t.inventory.slots[36].unwrap().damage;
        (t.lying(late::VINE.into()), wear)
    };
    assert_eq!(cut(&mut t, 267), (0, 2), "a sword");
    assert_eq!(cut(&mut t, 359), (1, 1), "shears");
    late::open(Some(Groups::default()));
    assert_eq!(cut(&mut t, 359), (1, 1), "no more without the rule");
    // Placed on a wall's side and not on the floor; a block goes in a vine's place.
    late::open(Some(Groups::all()));
    t.hold(late::VINE.into(), 5, 0);
    t.click(p + IVec3::X, 4);
    assert_eq!((t.state(p).0, t.held()), (late::VINE, Some((106, 4))));
    t.click(p + IVec3::X, 1);
    assert_eq!(t.state(p + IVec3::X + IVec3::Y).0, block::AIR);
    t.hold(4, 5, 0);
    t.click(p, 4);
    assert_eq!((t.state(p).0, t.held()), (block::COBBLESTONE, Some((4, 4))));
    t.done()
}

#[test]
fn late_records_play_in_a_jukebox() -> Result<()> {
    let opened = Opened::new(Groups::all());
    let mut t = Trial::new("records")?;
    let p = t.at;
    t.world.set_block(p, block::JUKEBOX, 0);
    let names: Vec<_> = (2258..=2266)
        .map(|id| crate::audio_assets::record_name(id).expect("a name"))
        .collect();
    assert_eq!(names, RECORDS);
    for id in 2258..=2266 {
        t.hold(id, 1, 0);
        t.click(p, 1);
        assert_eq!(t.held(), None, "{id} goes in");
        assert_eq!(t.state(p), (block::JUKEBOX, 1));
        assert_eq!(t.world.effects.last(), Some(&(1005, p, id.into())));
        t.click(p, 1);
        assert_eq!(t.world.effects.last(), Some(&(1005, p, 0)));
        assert_eq!((t.state(p).1, t.lying(id)), (0, 1), "{id} comes out");
    }
    drop(opened);
    let _held = crate::content::Installing::new(crate::content::Content::default());
    assert_eq!(crate::audio_assets::record_name(2258), None);
    assert_eq!(crate::audio_assets::record_name(2257), Some("cat"));
    t.hold(2258, 1, 0);
    t.click(p, 1);
    assert_eq!((t.state(p).1, t.held()), (0, Some((2258, 1))));
    t.done()
}

#[test]
fn late_foods_are_eaten() -> Result<()> {
    let _opened = Opened::new(Groups::all());
    let mut t = Trial::new("foods")?;
    t.world.player.health = 5;
    t.hold(late::MELON, 2, 0);
    t.world.use_item(&mut t.inventory);
    assert_eq!(
        (t.world.player.health, t.held()),
        (7, Some((late::MELON, 1)))
    );
    // With hunger it feeds, by its own saturation: 2 points, and 2 * 0.3 * 2.
    t.world.rules.mechanics.hunger = true;
    (t.world.player.food.level, t.world.player.food.saturation) = (10, 0.);
    t.world.use_item(&mut t.inventory);
    let food = t.world.player.food;
    assert!(
        food.level == 12 && (food.saturation - 1.2).abs() < 1e-4,
        "{food:?}"
    );
    t.done()
}

#[test]
fn late_blocks_break_before_pistons_and_blasts() -> Result<()> {
    let _opened = Opened::new(Groups::all());
    let mut t = Trial::new("pistons")?;
    let p = t.at;
    // A piston facing up, lit from beside: it breaks a melon, and moves stone brick.
    for (block, broken) in [(late::MELON_BLOCK, true), (late::STONE_BRICK, false)] {
        for y in -1..5 {
            t.world.set_block(p + IVec3::Y * y, block::AIR, 0);
        }
        t.world.set_block(p + IVec3::X, block::AIR, 0);
        t.world.set_block(p, block::PISTON, 1);
        t.world.blocks(|b| b.set_meta(p, 1));
        t.world.set_block(p + IVec3::Y, block, 0);
        t.world.set_block(p + IVec3::X - IVec3::Y, block::STONE, 0);
        t.world
            .set_block(p + IVec3::X, block::REDSTONE_TORCH_LIT, 5);
        assert_eq!(t.state(p), (block::PISTON, 9), "{block}: it is out");
        let next = t.state(p + IVec3::Y * 2).0;
        assert_eq!(next == block::PISTON_MOVING, !broken, "{block}: {next}");
    }
    assert!((3..=7).contains(&t.lying(late::MELON)));
    let far = p + IVec3::X * 6;
    for x in 0..3 {
        t.world.set_block(far + IVec3::X * x, late::MELON_BLOCK, 0);
    }
    let centre = far.as_dvec3() + DVec3::new(1.5, 1.5, 0.5);
    t.world.explode(centre, 4., None, false);
    assert_eq!(t.state(far + IVec3::X).0, block::AIR);
    t.done()
}

#[test]
fn late_slabs_keep_their_kind() -> Result<()> {
    let opened = Opened::new(Groups::all());
    let mut t = Trial::new("slabs")?;
    let p = t.at;
    t.world.set_block(p, block::STONE, 0);
    for kind in [4, 5] {
        t.world.set_block(p + IVec3::Y, block::AIR, 0);
        t.hold(44, 3, kind);
        t.click(p, 1);
        assert_eq!(t.state(p + IVec3::Y), (block::SLAB, kind as u8));
        t.click(p + IVec3::Y, 1);
        assert_eq!(t.state(p + IVec3::Y), (block::DOUBLE_SLAB, kind as u8));
    }
    drop(opened);
    t.done()
}

/// Each group's recipes, furnace and place in the list: there with its rule, and not without.
#[test]
fn late_groups_switch_what_can_be_made_and_had() {
    use late::*;
    let grid = |cells: &[u16]| -> Vec<Option<ItemStack>> {
        (cells.iter())
            .map(|&id| {
                (id != 0).then_some(ItemStack {
                    id,
                    count: 1,
                    damage: 0,
                    enchants: Default::default(),
                })
            })
            .collect()
    };
    let (b, s, n) = (45, u16::from(STONE_BRICK), u16::from(NETHER_BRICK));
    type Made = (u16, u8, u16);
    let recipes: [(Group, [u16; 9], Made); 17] = [
        (Group::StoneBricks, [1, 1, 0, 1, 1, 0, 0, 0, 0], (98, 4, 0)),
        (Group::StoneBricks, [s, 0, 0, s, s, 0, s, s, s], (109, 4, 0)),
        (Group::StoneBricks, [s, s, s, 0, 0, 0, 0, 0, 0], (44, 3, 5)),
        (Group::BrickStairs, [b, 0, 0, b, b, 0, b, b, b], (108, 4, 0)),
        (Group::BrickStairs, [0, 0, 0, 0, 0, 0, b, b, b], (44, 3, 4)),
        (
            Group::Panes,
            [20, 20, 20, 20, 20, 20, 0, 0, 0],
            (102, 16, 0),
        ),
        (
            Group::Panes,
            [265, 265, 265, 265, 265, 265, 0, 0, 0],
            (101, 16, 0),
        ),
        (
            Group::FenceGates,
            [280, 5, 280, 280, 5, 280, 0, 0, 0],
            (107, 1, 0),
        ),
        (Group::Melons, [360; 9], (103, 1, 0)),
        (Group::Melons, [0, 0, 0, 0, 360, 0, 0, 0, 0], (362, 1, 0)),
        (Group::Melons, [0, 0, 0, 0, 86, 0, 0, 0, 0], (361, 4, 0)),
        (Group::NetherBrick, [n, n, n, n, n, n, 0, 0, 0], (113, 6, 0)),
        (Group::NetherBrick, [n, 0, 0, n, n, 0, n, n, n], (114, 4, 0)),
        (
            Group::StewAnyOrder,
            [39, 40, 281, 0, 0, 0, 0, 0, 0],
            (282, 1, 0),
        ),
        (
            Group::StewAnyOrder,
            [281, 0, 0, 0, 40, 0, 0, 0, 39],
            (282, 1, 0),
        ),
        (
            Group::StewAnyOrder,
            [40, 0, 281, 39, 0, 0, 0, 0, 0],
            (282, 1, 0),
        ),
        (Group::MonsterItems, [371; 9], (266, 1, 0)),
    ];
    let make = |cells: &[u16; 9]| {
        crate::crafting::result(&grid(cells), 3).map(|made| (made.id, made.count, made.damage))
    };
    let _opened = Opened::new(Groups::all());
    let without = |group: Group| {
        (Group::ALL.iter().filter(|&&g| g != group)).fold(Groups::default(), |all, &g| all.with(g))
    };
    for (group, cells, made) in recipes {
        late::open(Some(Groups::default().with(group)));
        assert_eq!(make(&cells), Some(made), "{group:?} on");
        late::open(Some(without(group)));
        assert_eq!(make(&cells), None, "{group:?} off");
    }
    for (ore, made) in [(16, (263, 0)), (73, (331, 0)), (21, (351, 4))] {
        let smelt = || crate::registry::smelted(ore).map(|made| (made.id, made.damage));
        late::open(Some(Groups::default().with(Group::OreSmelting)));
        assert_eq!(smelt(), Some(made));
        late::open(Some(without(Group::OreSmelting)));
        assert_eq!(smelt(), None);
    }
    let listed: [(Group, &[u16]); 12] = [
        (Group::StoneBricks, &[98, 109]),
        (Group::BrickStairs, &[108]),
        (Group::Panes, &[101, 102]),
        (Group::FenceGates, &[107]),
        (Group::Melons, &[103, 360, 361, 362]),
        (Group::Vines, &[106]),
        (Group::LilyPads, &[111]),
        (Group::Mycelium, &[110]),
        (Group::NetherBrick, &[112, 113, 114]),
        (Group::NetherWart, &[372]),
        (Group::EndBlocks, &[121]),
        (
            Group::Records,
            &[2258, 2259, 2260, 2261, 2262, 2263, 2264, 2265, 2266],
        ),
    ];
    use crate::creative_inventory::{Tab, classic, items};
    for (group, ids) in listed {
        for on in [true, false] {
            late::open(Some(if on {
                Groups::default().with(group)
            } else {
                without(group)
            }));
            for list in [classic::items(), items(Tab::Search)] {
                for &id in ids {
                    let there = list.iter().filter(|s| s.id == id && s.damage == 0).count();
                    assert_eq!(there, usize::from(on), "{group:?}: {id}");
                }
            }
        }
    }
    // Release 1.0's order: its stone bricks before the clay, its slabs with the slabs.
    late::open(Some(Groups::all()));
    let list = classic::items();
    let place = |id: u16, damage: u16| {
        (list.iter())
            .position(|s| (s.id, s.damage) == (id, damage))
            .expect("listed")
    };
    assert_eq!(place(98, 2) + 1, place(82, 0));
    assert_eq!(place(44, 5), place(44, 3) + 2);
    assert_eq!(place(372, 0), place(371, 0) + 1);
    assert!(place(2266, 0) > place(2257, 0) && place(2257, 0) > place(382, 0));
}

#[test]
fn late_tools_dig_as_release_ones() {
    use crate::registry::{harvest, strength};
    let _opened = Opened::new(Groups::all());
    // Stone brick wants a pickaxe, and an iron one digs it six times a hand's speed.
    assert!(!harvest(0, late::STONE_BRICK) && harvest(270, late::STONE_BRICK));
    assert_eq!(
        strength(257, late::STONE_BRICK, false, true),
        6. / 1.5 / 30.
    );
    // Shears are no faster on a vine than a hand is (ItemShears.getStrVsBlock).
    assert!(harvest(0, late::VINE));
    let hand = strength(0, late::VINE, false, true);
    assert_eq!(strength(359, late::VINE, false, true), hand);
}
