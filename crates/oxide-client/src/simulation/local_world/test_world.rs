//! A singleplayer world for trying things by hand: a flat, walled area at spawn with labelled
//! stations and chests of what each needs. Build it with
//! `cargo test --release -p oxide-client build_test_world -- --ignored --nocapture`; it goes
//! in the saves folder as the world "Oxide Test World" (or at `OXIDE_TEST_WORLD`), and won't
//! replace one that's already there.
use super::*;
use crate::world_mobs::{Species, new_mob};

/// The floor's height: grass here, dirt below, air above.
const FLOOR: i32 = 64;
const G: i32 = FLOOR + 1;

fn stack(id: u16, count: u8, damage: u16) -> Option<ItemStack> {
    Some(ItemStack { id, count, damage, enchants: Default::default() })
}

struct Builder {
    world: LocalWorld,
    origin: IVec3,
}

impl Builder {
    fn at(&self, x: i32, y: i32, z: i32) -> IVec3 {
        IVec3::new(self.origin.x + x, y, self.origin.z + z)
    }

    fn put(&mut self, x: i32, y: i32, z: i32, id: u8, meta: u8) {
        let p = self.at(x, y, z);
        self.world.set_block(p, id, meta);
        // Furnaces and dispensers pick their own facing when added, as if placed.
        if matches!(id, block::FURNACE | block::DISPENSER) {
            self.world.blocks(|b| b.set_meta_notify(p, meta));
        }
    }

    fn fill(&mut self, from: (i32, i32, i32), to: (i32, i32, i32), id: u8, meta: u8) {
        for x in from.0..=to.0 {
            for z in from.2..=to.2 {
                for y in from.1..=to.1 {
                    self.put(x, y, z, id, meta);
                }
            }
        }
    }

    /// A box's walls (and floor and roof when asked) of `id`.
    fn shell(&mut self, from: (i32, i32, i32), to: (i32, i32, i32), id: u8, ends: bool) {
        for x in from.0..=to.0 {
            for z in from.2..=to.2 {
                for y in from.1..=to.1 {
                    let side = x == from.0 || x == to.0 || z == from.2 || z == to.2;
                    let end = y == from.1 || y == to.1;
                    if side || ends && end {
                        self.put(x, y, z, id, 0);
                    }
                }
            }
        }
    }

    /// A standing sign facing south, toward the spawn.
    fn sign(&mut self, x: i32, y: i32, z: i32, lines: [&str; 4]) {
        self.put(x, y, z, block::SIGN, 0);
        let p = self.at(x, y, z);
        self.world.sign(p, lines.map(String::from));
    }

    fn chest(&mut self, x: i32, z: i32, title: [&str; 4], items: &[Option<ItemStack>]) {
        self.put(x, G, z, block::CHEST, 0);
        let p = self.at(x, G, z);
        if let Some(Tile::Chest(slots)) = self.world.tile(p) {
            for (slot, item) in slots.iter_mut().zip(items) {
                *slot = *item;
            }
        }
        self.sign(x, G + 1, z, title);
    }

    fn mob(&mut self, species: Species, x: f64, y: i32, z: f64) -> i32 {
        let feet = self.at(0, y, 0).as_dvec3() + DVec3::new(x, 0., z);
        let seed = self.world.seed_entity();
        let mob = new_mob(species, feet, seed, &mut self.world);
        self.world.add_entity(mob).expect("loaded")
    }

    fn door(&mut self, x: i32, z: i32) {
        self.put(x, G, z, block::WOOD_DOOR, 0);
        self.put(x, G + 1, z, block::WOOD_DOOR, 8);
    }
}

#[test]
#[ignore = "writes a world to the saves folder; run on purpose"]
fn build_test_world() -> Result<()> {
    let folder = std::env::var_os("OXIDE_TEST_WORLD").map_or_else(
        || crate::singleplayer::worlds_root().join("Oxide Test World"),
        std::path::PathBuf::from,
    );
    anyhow::ensure!(
        !crate::fs::exists(&folder),
        "{} already exists; delete it to build it again",
        folder.display()
    );
    // An Oxide world folder: its name and seed, and the Beta level inside.
    crate::fs::create_dir_all(&folder)?;
    let meta = serde_json::json!({"name": "Oxide Test World", "seed": "oxide"});
    crate::fs::write(
        folder.join("oxide-world.json"),
        serde_json::to_vec_pretty(&meta)?,
    )?;
    let dir = crate::singleplayer::level_dir(&crate::singleplayer::World {
        path: folder.clone(),
        name: String::new(),
        seed: String::new(),
    });
    let world = LocalWorld::open(
        &dir,
        "Oxide Test World",
        "oxide",
        2,
        &crate::rules::Rules::default(),
        &AtomicBool::new(false),
    )?;
    let spawn = world.spawn;
    let mut b = Builder {
        world,
        origin: IVec3::new(spawn.x, 0, spawn.z),
    };

    // The ground: grass over dirt, cleared above, walled round.
    b.fill((-44, FLOOR - 3, -44), (44, FLOOR - 1, 24), block::DIRT, 0);
    b.fill((-44, FLOOR, -44), (44, FLOOR, 24), block::GRASS, 0);
    b.fill((-44, G, -44), (44, 100, 24), block::AIR, 0);
    b.shell((-45, G, -45), (45, G + 2, 25), block::COBBLESTONE, false);

    // Kits, facing the spawn.
    let kits: [([&str; 4], Vec<Option<ItemStack>>); 9] = [
        (
            ["Tools", "and weapons", "", ""],
            vec![
                stack(276, 1, 0),
                stack(278, 1, 0),
                stack(279, 1, 0),
                stack(277, 1, 0),
                stack(293, 1, 0),
                stack(261, 1, 0),
                stack(262, 64, 0),
                stack(262, 64, 0),
                stack(259, 1, 0),
                stack(359, 1, 0),
                stack(267, 1, 0),
                stack(257, 1, 0),
                stack(325, 1, 0),
                stack(326, 1, 0),
                stack(327, 1, 0),
                stack(345, 1, 0),
                stack(347, 1, 0),
            ],
        ),
        (
            ["Armour", "", "", ""],
            vec![
                stack(310, 1, 0),
                stack(311, 1, 0),
                stack(312, 1, 0),
                stack(313, 1, 0),
                stack(306, 1, 0),
                stack(307, 1, 0),
                stack(308, 1, 0),
                stack(309, 1, 0),
                stack(298, 1, 0),
                stack(299, 1, 0),
                stack(300, 1, 0),
                stack(301, 1, 0),
            ],
        ),
        (
            ["Food", "", "", ""],
            vec![
                stack(320, 64, 0),
                stack(319, 64, 0),
                stack(297, 64, 0),
                stack(260, 64, 0),
                stack(322, 8, 0),
                stack(357, 64, 0),
                stack(282, 1, 0),
                stack(354, 1, 0),
                stack(349, 64, 0),
                stack(350, 64, 0),
                stack(335, 1, 0),
            ],
        ),
        (
            ["Mobs", "saddles, bones", "eggs, snowballs", ""],
            vec![
                stack(329, 1, 0),
                stack(329, 1, 0),
                stack(329, 1, 0),
                stack(352, 64, 0),
                stack(344, 16, 0),
                stack(332, 16, 0),
                stack(332, 16, 0),
                stack(296, 64, 0),
                stack(351, 64, 15),
            ],
        ),
        (
            ["Redstone", "", "", ""],
            vec![
                stack(331, 64, 0),
                stack(76, 64, 0),
                stack(69, 64, 0),
                stack(77, 64, 0),
                stack(70, 64, 0),
                stack(72, 64, 0),
                stack(356, 64, 0),
                stack(33, 64, 0),
                stack(29, 64, 0),
                stack(23, 64, 0),
                stack(25, 64, 0),
                stack(46, 64, 0),
                stack(330, 1, 0),
                stack(324, 1, 0),
                stack(96, 64, 0),
                stack(84, 1, 0),
                stack(2256, 1, 0),
                stack(2257, 1, 0),
            ],
        ),
        (
            ["Nether", "obsidian, beds", "", ""],
            vec![
                stack(49, 64, 0),
                stack(259, 1, 0),
                stack(355, 1, 0),
                stack(355, 1, 0),
                stack(87, 64, 0),
                stack(88, 64, 0),
                stack(89, 64, 0),
                stack(348, 64, 0),
            ],
        ),
        (
            ["Building", "", "", ""],
            vec![
                stack(1, 64, 0),
                stack(4, 64, 0),
                stack(5, 64, 0),
                stack(20, 64, 0),
                stack(35, 64, 14),
                stack(35, 64, 11),
                stack(50, 64, 0),
                stack(65, 64, 0),
                stack(323, 16, 0),
                stack(12, 64, 0),
                stack(13, 64, 0),
                stack(79, 64, 0),
                stack(80, 64, 0),
                stack(44, 64, 0),
                stack(53, 64, 0),
                stack(85, 64, 0),
                stack(54, 4, 0),
                stack(61, 4, 0),
                stack(58, 1, 0),
                stack(263, 64, 0),
                stack(15, 64, 0),
                stack(14, 64, 0),
            ],
        ),
        (
            ["Farming", "", "", ""],
            vec![
                stack(295, 64, 0),
                stack(6, 16, 0),
                stack(6, 16, 1),
                stack(6, 16, 2),
                stack(351, 64, 15),
                stack(338, 64, 0),
                stack(81, 64, 0),
                stack(86, 64, 0),
                stack(91, 16, 0),
                stack(293, 1, 0),
                stack(326, 1, 0),
                stack(37, 64, 0),
                stack(38, 64, 0),
                stack(39, 64, 0),
                stack(40, 64, 0),
            ],
        ),
        (
            [
                "Vehicles etc.",
                "boats, carts,",
                "rails, painting",
                "rods all work",
            ],
            vec![
                stack(333, 1, 0),
                stack(333, 1, 0),
                stack(333, 1, 0),
                stack(328, 1, 0),
                stack(342, 1, 0),
                stack(343, 1, 0),
                stack(66, 64, 0),
                stack(27, 64, 0),
                stack(28, 64, 0),
                stack(321, 16, 0),
                stack(263, 64, 0),
                stack(76, 64, 0),
                stack(346, 1, 0),
                stack(358, 1, 0),
            ],
        ),
    ];
    for (i, (title, items)) in kits.iter().enumerate() {
        b.chest(-16 + 4 * i as i32, -4, *title, items);
    }

    // Row one.
    // Portals: one lit, one to light.
    b.sign(
        -36,
        G,
        -9,
        ["Nether portals", "left: lit", "right: light it", ""],
    );
    for x0 in [-40, -34] {
        for x in 0..4 {
            for y in 0..5 {
                if x == 0 || x == 3 || y == 0 || y == 4 {
                    b.put(x0 + x, G + y, -13, block::OBSIDIAN, 0);
                }
            }
        }
    }
    b.put(-39, G + 1, -13, block::FIRE, 0);

    // Bed and blocks to use.
    b.sign(
        -26,
        G,
        -9,
        [
            "Bed, furnace,",
            "workbench,",
            "jukebox, note",
            "block, cake",
        ],
    );
    b.put(-29, G, -13, block::BED, 0);
    b.put(-29, G, -12, block::BED, 8);
    b.put(-27, G, -12, block::FURNACE, 3);
    b.put(-26, G, -12, block::CRAFTING_TABLE, 0);
    b.put(-25, G, -12, block::JUKEBOX, 0);
    b.put(-24, G, -12, block::NOTE_BLOCK, 0);
    b.put(-23, G, -12, block::CAKE, 0);

    // Redstone: levers to pistons, a dispenser, a door and a note block.
    b.sign(
        -16,
        G,
        -9,
        ["Redstone:", "pistons, door,", "dispenser,", "note block"],
    );
    for (z, piston) in [(-11, block::PISTON), (-13, block::STICKY_PISTON)] {
        b.put(-20, G, z, block::LEVER, 5);
        for x in -19..=-16 {
            b.put(x, G, z, block::REDSTONE, 0);
        }
        b.put(-15, G, z, piston, 1);
        b.put(-15, G + 1, z, block::COBBLESTONE, 0);
    }
    b.put(-13, G, -16, block::DISPENSER, 2);
    if let Some(Tile::Dispenser(slots)) = b.world.tile(b.at(-13, G, -16)) {
        slots[0] = stack(262, 64, 0);
        slots[1] = stack(332, 16, 0);
        slots[2] = stack(344, 16, 0);
    }
    b.put(-13, G + 1, -16, block::LEVER, 5);
    b.fill((-14, G, -22), (-12, G + 2, -22), block::COBBLESTONE, 0);
    b.door(-19, -17);
    b.put(-19, G, -16, block::STONE_PRESSURE_PLATE, 0);
    b.put(-16, G, -17, block::NOTE_BLOCK, 0);
    // On its side: BlockNote plays only with air above.
    b.put(-15, G, -17, block::LEVER, 1);

    // TNT.
    b.sign(-6, G, -9, ["TNT:", "flip a lever", "", ""]);
    b.shell((-9, G, -16), (-3, G + 1, -11), block::COBBLESTONE, false);
    for x in [-7, -5] {
        b.put(x, G, -14, block::TNT, 0);
        b.put(x, G + 1, -14, block::LEVER, 5);
    }

    // Falling blocks: knock out the fence under them.
    b.sign(
        6,
        G,
        -9,
        ["Sand and gravel", "on fences;", "ice and snow", ""],
    );
    for (x, id) in [(3, block::SAND), (5, block::GRAVEL)] {
        b.put(x, G, -13, block::FENCE, 0);
        for y in 1..4 {
            b.put(x, G + y, -13, id, 0);
        }
    }
    // Snow can't lie on ice, so beside it.
    b.fill((7, FLOOR, -13), (9, FLOOR, -12), block::ICE, 0);
    b.fill((7, G, -16), (9, G, -15), block::SNOW, 0);

    // Farm.
    b.sign(
        16,
        G,
        -9,
        ["Farm: wheat,", "saplings, cane,", "cactus, pumpkin", ""],
    );
    for x in 12..=18 {
        for z in -17..=-11 {
            b.put(x, FLOOR, z, block::FARMLAND, 7);
        }
    }
    b.put(15, FLOOR, -14, block::WATER_STILL, 0);
    for (i, x) in (12..=18).enumerate() {
        for z in -17..=-11 {
            if (x, z) != (15, -14) {
                b.put(x, G, z, block::WHEAT, i as u8 + 1);
            }
        }
    }
    b.fill((12, FLOOR, -20), (19, FLOOR, -20), block::WATER_STILL, 0);
    for x in [12, 14] {
        b.put(x, G, -19, block::SUGAR_CANES, 0);
        b.put(x, G + 1, -19, block::SUGAR_CANES, 0);
    }
    b.put(17, FLOOR, -22, block::SAND, 0);
    b.put(17, G, -22, block::CACTUS, 0);
    b.put(17, G + 1, -22, block::CACTUS, 0);
    for (kind, z) in [(0, -11), (1, -14), (2, -17)] {
        b.put(20, G, z, block::SAPLING, kind);
    }
    b.put(16, G, -19, block::PUMPKIN, 0);
    b.put(19, G, -19, block::DANDELION, 0);

    // Squid pool and lava.
    b.sign(26, G, -9, ["Pool (squid)", "and lava pit", "", ""]);
    b.fill(
        (22, FLOOR - 4, -17),
        (29, FLOOR, -10),
        block::COBBLESTONE,
        0,
    );
    b.fill(
        (23, FLOOR - 3, -16),
        (28, FLOOR, -11),
        block::WATER_STILL,
        0,
    );
    b.fill(
        (33, FLOOR - 1, -16),
        (37, FLOOR, -12),
        block::COBBLESTONE,
        0,
    );
    b.shell((33, G, -16), (37, G, -12), block::COBBLESTONE, false);
    b.fill((34, FLOOR, -15), (36, FLOOR, -13), block::LAVA_STILL, 0);

    // Row two.
    // Animal pen.
    b.sign(
        -31,
        G,
        -23,
        ["Animals:", "saddled pig,", "wolves (bones)", ""],
    );
    for x in -40..=-22 {
        b.put(x, G, -25, block::FENCE, 0);
        b.put(x, G, -39, block::FENCE, 0);
    }
    for z in -39..=-25 {
        b.put(-40, G, z, block::FENCE, 0);
        b.put(-22, G, z, block::FENCE, 0);
    }
    b.door(-31, -25);
    let pen = [
        (Species::Pig, 3),
        (Species::Sheep, 3),
        (Species::Cow, 2),
        (Species::Chicken, 3),
        (Species::Wolf, 3),
    ];
    let mut n = 0;
    for (species, count) in pen {
        for _ in 0..count {
            let (x, z) = (
                -38.5 + f64::from(n % 5) * 3.5,
                -27.5 - f64::from(n / 5) * 4.,
            );
            let id = b.mob(species, x, G, z);
            if species == Species::Sheep {
                b.world.creature_init(species, Some(id));
            }
            if species == Species::Pig && n == 0 {
                b.world.entities.get_mut(&id).unwrap().living_mut().flags |= 1;
            }
            n += 1;
        }
    }

    // Monster cells, just behind the spawn: EntityLiving.despawnEntity takes monsters more
    // than 32 blocks from the player now and then. Glass walls, a stone roof so they don't
    // burn.
    b.put(0, G, 4, block::SIGN, 8);
    let sign = b.at(0, G, 4);
    let lines = [
        "Monsters, ghast",
        "not in Peaceful",
        "despawn over 32",
        "blocks away",
    ];
    b.world.sign(sign, lines.map(String::from));
    let cells = [
        Species::Zombie,
        Species::Skeleton,
        Species::Spider,
        Species::Creeper,
        Species::Slime,
        Species::PigZombie,
    ];
    for (i, species) in cells.into_iter().enumerate() {
        let x0 = -15 + 5 * i as i32;
        b.shell((x0, G, 6), (x0 + 4, G + 3, 11), block::GLASS, false);
        b.fill((x0, G + 4, 6), (x0 + 4, G + 4, 11), block::STONE, 0);
        let id = b.mob(species, f64::from(x0) + 2.5, G, 9.);
        if species == Species::Slime {
            let l = b.world.entities.get_mut(&id).unwrap().living_mut();
            l.flags = 4;
            l.health = 16;
        }
    }

    // Ghast.
    b.shell((-4, G, 14), (3, G + 7, 21), block::GLASS, false);
    b.fill((-4, G + 8, 14), (3, G + 8, 21), block::STONE, 0);
    b.mob(Species::Ghast, 0., G + 1, 18.);
    let squid = [(24.5, -12.5), (27.5, -15.5)];
    for (x, z) in squid {
        b.mob(Species::Squid, x, FLOOR - 2, z);
    }

    // The player, in the morning, with a few things to hand.
    let mut world = b.world;
    let floor = IVec3::new(spawn.x, FLOOR, spawn.z);
    world.save.set_spawn(floor);
    world.spawn = floor;
    world.player.feet = floor.as_dvec3() + DVec3::new(0.5, 1., 0.5);
    world.player.yaw = -180.;
    world.player.health = 20;
    world.time = 1000;
    world.weather = Weather::default();
    let hotbar = [
        stack(276, 1, 0),
        stack(261, 1, 0),
        stack(262, 64, 0),
        stack(259, 1, 0),
        stack(329, 1, 0),
        stack(352, 64, 0),
        stack(355, 1, 0),
        stack(320, 64, 0),
        stack(50, 64, 0),
    ];
    world.player.slots[36..45].copy_from_slice(&hotbar);
    light_queue::drain(&mut world);
    world.save(true)?;
    let mobs = world
        .entities
        .values()
        .filter(|e| e.living().is_some())
        .count();
    let portal = IVec3::new(spawn.x - 38, G + 1, spawn.z - 13);
    drop(world);
    // Opened again, it has what was built.
    let mut again = LocalWorld::open(
        &dir,
        "",
        "",
        2,
        &crate::rules::Rules::default(),
        &AtomicBool::new(false),
    )?;
    assert_eq!(again.terrain.block(portal), block::PORTAL);
    let chest = IVec3::new(spawn.x - 16, G, spawn.z - 4);
    assert!(matches!(again.tile(chest), Some(Tile::Chest(s)) if s[0].is_some()));
    assert!(
        again
            .entities
            .values()
            .filter(|e| e.living().is_some())
            .count()
            >= mobs
    );
    assert_eq!(again.player.slots[36], stack(276, 1, 0));
    again.save(true)?;
    println!("Built {} with {mobs} mobs", folder.display());
    Ok(())
}
