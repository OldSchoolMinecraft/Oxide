use super::*;
use crate::{
    late::{self, Group},
    rules::{RuleSet, Rules},
    world_mobs::new_mob,
};
use serde_json::json;
use std::collections::BTreeMap;

/// A world of Beta 1.7.3's rules with `on` switched on, and the player on a wide stone floor
/// high over the land, with nothing else about.
struct Arena {
    world: LocalWorld,
    dir: std::path::PathBuf,
    /// The block over the floor under the player.
    base: IVec3,
}

impl Drop for Arena {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn arena(tag: &str, on: &[&str]) -> Result<Arena> {
    let mut set = RuleSet::of("b1.7.3");
    for key in on {
        set.overrides.insert((*key).into(), json!(true));
    }
    let rules = Rules::resolve(&set)?;
    let name = format!("oxide-late-{tag}-{}-{}", std::process::id(), clock());
    let dir = std::env::temp_dir().join(name);
    let cancel = AtomicBool::new(false);
    let mut world = LocalWorld::open_seeded(&dir, "Late", "173", 2, &rules, &cancel, 173)?;
    let at = world.player.feet.floor().as_ivec3();
    let base = IVec3::new(at.x, 101, at.z);
    for x in -14..=14 {
        for z in -14..=14 {
            world.set_block(base + IVec3::new(x, -1, z), block::STONE, 0);
        }
    }
    world.player.feet = base.as_dvec3() + DVec3::new(0.5, 0., 0.5);
    world.player.health = 20;
    // Midnight, so that nothing burns or loses interest, and nothing comes by itself.
    world.time = 18000;
    let mobs = &mut world.rules.mobs;
    for mob in [
        &mut mobs.zombie,
        &mut mobs.skeleton,
        &mut mobs.spider,
        &mut mobs.creeper,
        &mut mobs.slime,
        &mut mobs.pig,
        &mut mobs.sheep,
        &mut mobs.cow,
        &mut mobs.chicken,
        &mut mobs.wolf,
        &mut mobs.squid,
    ] {
        mob.enabled = false;
    }
    world.entities.clear();
    Ok(Arena { world, dir, base })
}

impl Arena {
    fn place(&mut self, species: Species, offset: DVec3) -> i32 {
        let seed = self.world.seed_entity();
        let feet = self.world.player.feet + offset;
        let mob = new_mob(species, feet, seed, &mut self.world);
        self.world.add_entity(mob).expect("loaded")
    }
    fn living(&mut self, id: i32) -> &mut crate::world_mobs::Living {
        self.world
            .entities
            .get_mut(&id)
            .expect("there")
            .living_mut()
    }
    fn health(&mut self, id: i32) -> i32 {
        self.living(id).health
    }
    /// A fresh hit by the player, or by nothing.
    fn strike(&mut self, id: i32, amount: i32, player: bool) {
        self.living(id).hearts_reset();
        let by = player.then(|| Attacker {
            at: self.world.eyes(),
            who: Some(Target::Player),
        });
        self.world.hit(Target::Entity(id), by, amount, false);
    }
    /// What is dropped by `count` of the kind killed at once, by item.
    fn loot(&mut self, species: Species, count: usize, player: bool) -> BTreeMap<u16, u32> {
        self.world.entities.clear();
        for _ in 0..count {
            let id = self.place(species, DVec3::new(6., 0., 0.));
            if species.slimy() {
                self.living(id).flags = 1;
            }
            self.strike(id, 1000, player);
            self.world.entities.remove(&id);
        }
        let mut loot = BTreeMap::new();
        for e in self.world.entities.values() {
            if let Kind::Item { stack, .. } = e.kind {
                *loot.entry(stack.id).or_default() += u32::from(stack.count);
            }
        }
        self.world.entities.clear();
        loot
    }
    fn balls(&self) -> Vec<i32> {
        (self.world.entities.iter())
            .filter(|(_, e)| matches!(e.kind, Kind::Fireball { small: true, .. }))
            .map(|(&id, _)| id)
            .collect()
    }
}

#[test]
fn late_blaze_lights_itself_and_throws_three_fireballs() -> Result<()> {
    let mut a = arena("blaze", &["mobs.blaze.enabled"])?;
    let blaze = a.place(Species::Blaze, DVec3::new(0., 0., 9.));
    let (mut seen, mut lit, mut volleys) = (std::collections::BTreeSet::new(), 0, Vec::new());
    for tick in 0..170 {
        a.world.player.health = 20;
        a.world.tick()?;
        let burning = a.world.entities[&blaze].burning();
        lit += u32::from(burning);
        for id in a.balls() {
            // Never thrown before it is lit, and never to be hit or saved.
            if seen.insert(id) {
                assert!(burning);
                volleys.push(tick);
                assert!(!entity_map::solid(&a.world.entities[&id].kind));
                assert!(!a.world.entities[&id].saved());
            }
        }
    }
    // Lit for three seconds, then three shots six ticks apart, and a rest of five.
    assert_eq!(volleys.len(), 3, "{volleys:?}");
    assert_eq!((volleys[1] - volleys[0], volleys[2] - volleys[1]), (6, 6));
    assert!((70..=80).contains(&lit), "{lit}");
    // Its own fire does nothing to it, nor a fall, and its fireballs go with it.
    let start = a.health(blaze);
    a.world.entities.get_mut(&blaze).unwrap().fire = 200;
    a.world.tick()?;
    assert_eq!(
        (a.health(blaze), a.world.entities[&blaze].fire.max(0)),
        (start, 0)
    );
    let tag = a.world.entities[&blaze].to_nbt();
    assert_eq!(tag.string("id"), "Blaze");
    let back = Entity::from_nbt(&tag, 1).expect("read");
    assert_eq!(back.living().unwrap().species, Species::Blaze);
    Ok(())
}

#[test]
fn late_small_fireball_hurts_and_lights() -> Result<()> {
    let mut a = arena("fireball", &["mobs.blaze.enabled"])?;
    let blaze = a.place(Species::Blaze, DVec3::new(10., 0., 10.));
    let throw = |a: &mut Arena, from: DVec3, to: DVec3| {
        let seed = a.world.seed_entity();
        let at = a.world.player.feet + from;
        let ball = Entity::small_fireball(at, 0., 0., Target::Entity(blaze), to, seed);
        a.world.add_entity(ball).expect("loaded")
    };
    // On the ground beside: a fire there.
    let ball = throw(&mut a, DVec3::new(8., 1.5, 0.), DVec3::new(0., -30., 0.));
    for _ in 0..30 {
        a.world.tick()?;
    }
    assert!(!a.world.entities.contains_key(&ball));
    let lit = (-3..=3)
        .flat_map(|x| (-3..=3).map(move |z| IVec3::new(8 + x, 0, z)))
        .any(|o| a.world.terrain.block(a.base + o) == block::FIRE);
    assert!(lit, "no fire where it struck");
    // On the player: 5 at Normal, and burning.
    a.world.life.hearts = 0;
    a.world.player.health = 20;
    a.world.player.fire = 0;
    throw(&mut a, DVec3::new(0., 1., 3.), DVec3::new(0., 0., -30.));
    while a.world.player.health == 20 && !a.balls().is_empty() {
        a.world.tick()?;
    }
    assert_eq!(a.world.player.health, 15);
    assert!(a.world.player.fire > 80);
    // Without its blaze it is gone.
    let ball = throw(&mut a, DVec3::new(0., 6., 3.), DVec3::new(0., 30., 0.));
    a.world.entities.remove(&blaze);
    a.world.tick()?;
    assert!(!a.world.entities.contains_key(&ball));
    Ok(())
}

#[test]
fn late_water_and_snowballs_hurt_a_blaze() -> Result<()> {
    let mut a = arena("wet-blaze", &["mobs.blaze.enabled"])?;
    let blaze = a.place(Species::Blaze, DVec3::new(6., 0., 0.));
    let zombie = a.place(Species::Zombie, DVec3::new(-6., 0., 0.));
    let ball = Entity::loose_thrown(DVec3::ZERO, false, 1);
    let egg = Entity::loose_thrown(DVec3::ZERO, true, 1);
    let at = |id| Target::Entity(id);
    assert_eq!(a.world.thrown_damage(&ball, at(blaze)), 3);
    assert_eq!(a.world.thrown_damage(&ball, at(zombie)), 0);
    assert_eq!(a.world.thrown_damage(&ball, Target::Player), 0);
    assert_eq!(a.world.thrown_damage(&egg, at(blaze)), 0);
    // A pool two deep: 1 at a time, twice a second.
    a.world.player.feet.x += 200.;
    a.world.entities.remove(&zombie);
    a.world.player.feet.x -= 200.;
    for x in 4..=8 {
        for z in -2..=2 {
            for y in 0..2 {
                let edge = x == 4 || x == 8 || z == -2 || z == 2;
                let id = if edge {
                    block::STONE
                } else {
                    block::WATER_STILL
                };
                a.world.set_block(a.base + IVec3::new(x, y, z), id, 0);
            }
        }
    }
    let start = a.health(blaze);
    for _ in 0..25 {
        a.world.entities.get_mut(&blaze).unwrap().position =
            a.base.as_dvec3() + DVec3::new(6.5, 0., 0.5);
        a.world.tick()?;
    }
    let lost = start - a.health(blaze);
    assert!((2..=3).contains(&lost), "{lost}");
    Ok(())
}

#[test]
fn late_magma_cube_armour_leaps_and_splits() -> Result<()> {
    let mut a = arena("magma", &["mobs.magma_cube.enabled"])?;
    let sized = |a: &mut Arena, size: u8, offset: DVec3| {
        let id = a.place(Species::MagmaCube, offset);
        let l = a.living(id);
        l.flags = size;
        l.health = i32::from(size) * i32::from(size);
        id
    };
    // 12 of 25 of a hit on the biggest is kept off; what is left over counts with the next.
    let big = sized(&mut a, 4, DVec3::new(6., 0., 0.));
    a.strike(big, 10, true);
    assert_eq!(a.health(big), 16 - 130 / 25);
    a.strike(big, 5, true);
    assert_eq!(a.health(big), 11 - (5 * 13 + 130 % 25) / 25);
    // The bigger, the higher it leaps.
    let mut heights = Vec::new();
    for size in [1, 2, 4] {
        a.world.entities.clear();
        let id = sized(&mut a, size, DVec3::new(5., 0., 0.));
        let mut top: f64 = 0.;
        for _ in 0..200 {
            a.world.player.health = 20;
            a.world.tick()?;
            let mob = &a.world.entities[&id];
            assert!(!mob.burning());
            top = top.max(mob.position.y - f64::from(a.base.y));
        }
        heights.push(top);
    }
    assert!(
        heights[0] > 1.2 && heights[0] < heights[1] && heights[1] < heights[2],
        "{heights:?}"
    );
    // Lava does nothing to it.
    a.world.entities.clear();
    let id = sized(&mut a, 2, DVec3::new(6., 0., 0.));
    a.world
        .set_block(a.base + IVec3::new(6, 0, 0), block::LAVA_STILL, 0);
    for _ in 0..30 {
        a.world.tick()?;
    }
    assert_eq!(a.health(id), 4);
    let tag = a.world.entities[&id].to_nbt();
    assert_eq!((tag.string("id"), tag.int("Size")), ("LavaSlime", 1));
    let back = Entity::from_nbt(&tag, 1).expect("read");
    assert_eq!(back.living().unwrap().species, Species::MagmaCube);
    assert_eq!(back.living().unwrap().flags, 2);
    // It splits into two to four of half its size, however hard the last hit was.
    a.world
        .set_block(a.base + IVec3::new(6, 0, 0), block::AIR, 0);
    let mut counts = std::collections::BTreeSet::new();
    for _ in 0..12 {
        a.world.entities.clear();
        let id = sized(&mut a, 4, DVec3::new(9., 0., 0.));
        a.strike(id, 500, true);
        while a.world.entities.contains_key(&id) {
            a.world.tick()?;
        }
        let young: Vec<u8> = (a.world.entities.values())
            .filter_map(|e| e.living())
            .map(|l| {
                assert_eq!(l.species, Species::MagmaCube);
                l.flags
            })
            .collect();
        assert!(young.iter().all(|&size| size == 2));
        counts.insert(young.len());
    }
    assert!(
        counts.iter().all(|n| (2..=4).contains(n)) && counts.len() > 1,
        "{counts:?}"
    );
    // Peaceful takes it.
    a.world.difficulty = 0;
    a.world.tick()?;
    assert!(a.world.entities.values().all(|e| e.living().is_none()));
    Ok(())
}

/// The smallest magma cube hurts whoever it touches by 3, which a slime of its size does not.
#[test]
fn late_smallest_magma_cube_hurts_by_touch() -> Result<()> {
    let mut a = arena("magma-touch", &["mobs.magma_cube.enabled"])?;
    for (species, health) in [(Species::Slime, 20), (Species::MagmaCube, 17)] {
        a.world.entities.clear();
        a.world.player.health = 20;
        a.world.life.hearts = 0;
        let id = a.place(species, DVec3::new(0.2, 1.4, 0.));
        a.living(id).flags = 1;
        let mut mob = a.world.entities.remove(&id).unwrap();
        mob.touch_player(&mut a.world);
        assert_eq!(a.world.player.health, health, "{species:?}");
    }
    Ok(())
}

#[test]
fn late_monster_items_change_what_is_left() -> Result<()> {
    let many = 400;
    // Beta's drops, with the rule off.
    let mut a = arena("loot-off", &["mobs.blaze.enabled"])?;
    for (species, item) in [
        (Species::Ghast, 289),
        (Species::PigZombie, 320),
        (Species::Spider, 287),
    ] {
        let loot = a.loot(species, many, true);
        assert_eq!(
            loot.keys().copied().collect::<Vec<_>>(),
            [item],
            "{species:?}"
        );
        assert!((300..500).contains(&loot[&item]), "{species:?}: {loot:?}");
    }
    assert!(a.loot(Species::Blaze, 50, true).is_empty());
    drop(a);
    // Release 1.0's.
    let on = ["content.monster_items", "mobs.blaze.enabled"];
    let mut a = arena("loot-on", &on)?;
    let near = |n: u32, wanted: u32| n.abs_diff(wanted) < 70;
    let rods = a.loot(Species::Blaze, many, true);
    assert!(
        near(rods[&late::BLAZE_ROD], 200) && rods.len() == 1,
        "{rods:?}"
    );
    assert!(
        a.loot(Species::Blaze, many, false).is_empty(),
        "nobody's kill"
    );
    let ghast = a.loot(Species::Ghast, many, false);
    assert!(
        near(ghast[&late::GHAST_TEAR], 200) && near(ghast[&289], 400),
        "{ghast:?}"
    );
    // No rotten flesh in this world, so the pork stays, by the odds of the flesh.
    let pigman = a.loot(Species::PigZombie, many, true);
    assert!(
        near(pigman[&late::GOLD_NUGGET], 200) && near(pigman[&320], 200),
        "{pigman:?}"
    );
    let spider = a.loot(Species::Spider, many, true);
    assert!(
        near(spider[&late::SPIDER_EYE], 133) && near(spider[&287], 400),
        "{spider:?}"
    );
    let spider = a.loot(Species::Spider, many, false);
    assert!(!spider.contains_key(&late::SPIDER_EYE));
    assert!(a.loot(Species::MagmaCube, 50, true).is_empty());
    drop(a);
    let on = ["content.monster_items", "content.meats"];
    let mut a = arena("loot-meats", &on)?;
    let pigman = a.loot(Species::PigZombie, many, true);
    assert!(
        near(pigman[&late::ROTTEN_FLESH], 200) && !pigman.contains_key(&320),
        "{pigman:?}"
    );
    assert!(a.world.rules.mechanics.late.has(Group::MonsterItems));
    Ok(())
}

#[test]
fn late_fortresses_have_their_own_monsters() -> Result<()> {
    // As the session does for a world with any of this.
    let _known = late::Opened::new(late::Groups::all());
    let mut a = arena("fortress-off", &["structures.nether_fortresses"])?;
    a.world.player.dimension = -1;
    assert!(!a.world.fortress_mobs());
    drop(a);
    let on = [
        "structures.nether_fortresses",
        "mobs.blaze.enabled",
        "mobs.magma_cube.enabled",
    ];
    let mut a = arena("fortress-on", &on)?;
    assert!(!a.world.fortress_mobs(), "not in the Overworld");
    let to = DVec3::new(0., 100., 0.);
    a.world.leave_to(-1, to)?;
    assert!(a.world.fortress_mobs());
    let starts =
        crate::worldgen::structures::starts_near(&a.world.generator, "fortress", (0, 0), 48);
    assert!(!starts.is_empty());
    // Outside, what was chosen stays; inside a piece, the fortress's list.
    let far = IVec3::new(starts[0].1[0] - 1, 60, starts[0].1[2] - 1);
    for _ in 0..50 {
        assert_eq!(a.world.fortress_mob(far, Species::Ghast), Species::Ghast);
    }
    let b = starts[0].1;
    let inside = (b[0]..=b[3])
        .step_by(3)
        .flat_map(|x| (b[2]..=b[5]).step_by(3).map(move |z| (x, z)))
        .flat_map(|(x, z)| (b[1]..=b[4]).step_by(2).map(move |y| IVec3::new(x, y, z)))
        .find(|&p| crate::worldgen::structures::in_fortress(&a.world.generator, p))
        .expect("a piece");
    let mut count = [0; 3];
    for _ in 0..2300 {
        match a.world.fortress_mob(inside, Species::Ghast) {
            Species::Blaze => count[0] += 1,
            Species::PigZombie => count[1] += 1,
            Species::MagmaCube => count[2] += 1,
            other => panic!("{other:?} in a fortress"),
        }
    }
    let near = |n: i32, wanted: i32| (n - wanted).abs() < 100;
    assert!(
        near(count[0], 1000) && near(count[1], 1000) && near(count[2], 300),
        "{count:?}"
    );
    // One is really there, with its blaze in the cage, and it makes blazes.
    let mut found = None;
    for (_, b) in starts.into_iter().take(6) {
        let middle = DVec3::new(
            f64::from(b[0] + b[3]) / 2.,
            100.,
            f64::from(b[2] + b[5]) / 2.,
        );
        a.world.player.feet = middle;
        a.world.centre = current_chunk(middle);
        a.world.build_terrain(middle, &AtomicBool::new(false))?;
        found = (a.world.tiles.iter()).find_map(|(&p, tile)| match tile {
            Tile::Spawner(s) => Some((p, s.mob.clone())),
            _ => None,
        });
        if found.is_some() {
            break;
        }
    }
    let (p, mob) = found.expect("a throne with its spawner");
    assert_eq!(mob, "Blaze");
    assert_eq!(a.world.terrain.spawners[&p].mob, Some(61));
    a.world.entities.clear();
    a.world.player.feet = IVec3::from(p).as_dvec3() + DVec3::new(3.5, 1., 0.5);
    let mut made = 0;
    for _ in 0..200 {
        a.world.player.health = 20;
        a.world.tick()?;
        made = (a.world.entities.values())
            .filter(|e| e.living().is_some_and(|l| l.species == Species::Blaze))
            .count();
        if made > 0 {
            break;
        }
    }
    assert!(made > 0, "the spawner made no blaze");
    Ok(())
}

#[test]
fn late_magma_cubes_are_in_the_nethers_list() -> Result<()> {
    for (on, wanted) in [(&["mobs.magma_cube.enabled"][..], true), (&[][..], false)] {
        let mut a = arena("nether-list", on)?;
        a.world.player.dimension = -1;
        // So that it is picked often enough to be seen.
        a.world.rules.mobs.magma_cube.weight = 20;
        let mut seen = std::collections::BTreeSet::new();
        for _ in 0..200 {
            a.world.entities.clear();
            a.world.spawn_mobs();
            for l in a.world.entities.values().filter_map(|e| e.living()) {
                seen.insert(l.species.name());
            }
        }
        assert_eq!(seen.contains("LavaSlime"), wanted, "{seen:?}");
        assert!(!seen.contains("Blaze"));
    }
    Ok(())
}

fn hold(a: &mut Arena, inventory: &mut Inventory, id: u16, count: u8) {
    let stack = ItemStack {
        id,
        count,
        damage: 0,
        enchants: Default::default(),
    };
    inventory.slots[36] = Some(stack);
    a.world.player.slots[36] = Some(stack);
}

#[test]
fn late_breeding_two_fed_animals_have_a_young_one() -> Result<()> {
    let mut a = arena("breeding", &["mobs.breeding"])?;
    let mut inventory = Inventory::default();
    hold(&mut a, &mut inventory, 296, 10);
    // Grown ones come to the wheat.
    let first = a.place(Species::Sheep, DVec3::new(-7., 0., -7.));
    let follows = |a: &mut Arena| a.living(first).target == Some(Target::Player);
    for _ in 0..200 {
        a.world.tick()?;
        if follows(&mut a) {
            break;
        }
    }
    assert!(follows(&mut a));
    a.world.player.slots[36] = None;
    for _ in 0..200 {
        a.world.tick()?;
    }
    assert!(!follows(&mut a), "it follows a hand with nothing in it");
    a.world.entities.clear();
    // Two in love, one each fleece.
    let pair = [2., 4.].map(|x| a.place(Species::Sheep, DVec3::new(x, 0., 2.)));
    a.living(pair[1]).flags = 14;
    for id in pair {
        a.world.use_on_entity(id, &mut inventory);
        assert_eq!(a.living(id).growth.love, 600);
    }
    assert_eq!(inventory.slots[36].map(|s| s.count), Some(8));
    let mut lamb = None;
    for _ in 0..600 {
        a.world.tick()?;
        lamb = (a.world.entities.iter())
            .find(|(_, e)| e.living().is_some_and(|l| l.young()))
            .map(|(&id, _)| id);
        if lamb.is_some() {
            break;
        }
    }
    let lamb = lamb.expect("no lamb");
    assert!(matches!(a.living(lamb).flags, 0 | 14));
    for id in pair {
        let growth = &a.living(id).growth;
        assert!(growth.age > 5900 && growth.love == 0);
        // Not to be fed again yet.
        a.world.use_on_entity(id, &mut inventory);
    }
    a.world.use_on_entity(lamb, &mut inventory);
    assert_eq!(inventory.slots[36].map(|s| s.count), Some(8));
    // A parent goes after its young.
    for _ in 0..200 {
        a.world.tick()?;
    }
    let after = pair
        .iter()
        .any(|&id| a.living(id).target == Some(Target::Entity(lamb)));
    let apart = a.world.entities[&lamb].position - a.world.entities[&pair[0]].position;
    assert!(after || apart.length() < 10., "{apart}");
    // It is saved as young, and its age runs up to nothing.
    let tag = a.world.entities[&lamb].to_nbt();
    assert!(
        (-24000..-23000).contains(&tag.int("Age")),
        "{}",
        tag.int("Age")
    );
    let back = Entity::from_nbt(&tag, 1).expect("read");
    assert!(back.living().unwrap().young());
    a.living(lamb).growth.age = -3;
    for _ in 0..5 {
        a.world.tick()?;
    }
    assert_eq!(a.living(lamb).growth.age, 0);
    // The young leave nothing.
    a.living(lamb).growth.age = -100;
    a.living(lamb).flags = 0;
    let items = |w: &LocalWorld| {
        let item = |e: &&Entity| matches!(e.kind, Kind::Item { .. });
        w.entities.values().filter(item).count()
    };
    let before = items(&a.world);
    a.strike(lamb, 100, true);
    assert_eq!(items(&a.world), before);
    Ok(())
}

#[test]
fn late_breeding_off_leaves_animals_as_they_were() -> Result<()> {
    let mut a = arena("breeding-off", &[])?;
    let mut inventory = Inventory::default();
    hold(&mut a, &mut inventory, 296, 10);
    let pair = [2., 4.].map(|x| a.place(Species::Cow, DVec3::new(x, 0., 2.)));
    for id in pair {
        a.world.use_on_entity(id, &mut inventory);
    }
    for _ in 0..200 {
        a.world.tick()?;
        for id in pair {
            let l = a.living(id);
            assert!(l.target.is_none() && l.growth.love == 0 && l.growth.age == 0);
        }
    }
    assert_eq!(inventory.slots[36].map(|s| s.count), Some(10));
    let tag = a.world.entities[&pair[0]].to_nbt();
    assert!(tag.get("Age").is_none() && tag.get("InLove").is_none());
    Ok(())
}

#[test]
fn late_hurt_animals_run() -> Result<()> {
    let mut gone = Vec::new();
    for on in [&["mobs.animals_flee"][..], &[][..]] {
        let mut a = arena("flee", on)?;
        let mut far = 0.;
        for _ in 0..8 {
            a.world.entities.clear();
            let id = a.place(Species::Pig, DVec3::new(4., 0., 0.));
            a.strike(id, 1, false);
            let mut last = a.world.entities[&id].position;
            for _ in 0..60 {
                a.world.tick()?;
                let at = a.world.entities[&id].position;
                far += (at - last).length();
                last = at;
            }
        }
        gone.push(far);
    }
    assert!(gone[0] > gone[1] * 3. && gone[0] > 20., "{gone:?}");
    Ok(())
}
