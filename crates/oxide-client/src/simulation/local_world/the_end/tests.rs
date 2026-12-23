use super::*;

pub(crate) mod stage;
use crate::rules::Rules;
use late::{Groups, Opened};

/// Beta 1.7.3's land with Release 1.0's way to the End, and what is in it.
fn rules(dragon: bool) -> Rules {
    let mut rules = Rules::default();
    let mut land = (*rules.worldgen).clone();
    (land.strongholds, land.end) = (true, true);
    rules.worldgen = Arc::new(land);
    rules.mobs.late.ender_dragon = dragon;
    rules.mechanics.late = Groups::all();
    rules
}

fn folder(name: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!("oxide-end-{name}-{}-{}", std::process::id(), clock()))
}

fn open(dir: &Path, rules: &Rules) -> Result<LocalWorld> {
    // Peaceful: what is tried here is the dragon, which does not care.
    LocalWorld::open_seeded(dir, "End", "173", 0, rules, &AtomicBool::new(false), 173)
}

/// The loading screens to their end, and the chunks as far as the player sees.
fn settle(world: &mut LocalWorld) -> Result<()> {
    world.set_view(12, 12);
    let started = Instant::now();
    while world.building().is_some() {
        world.build_some(Duration::from_millis(50))?;
        anyhow::ensure!(started.elapsed() < Duration::from_secs(120), "still building");
    }
    loop {
        // Chunks wait for the light of the ones before them.
        world.light(Duration::from_millis(20));
        world.stream(Duration::from_millis(20))?;
        if world.stream_origin.is_some() && world.stream_wanted.is_empty() {
            break;
        }
        std::thread::yield_now();
        anyhow::ensure!(started.elapsed() < Duration::from_secs(240), "still streaming");
    }
    light_queue::drain(world);
    Ok(())
}

fn held(id: u16, count: u8) -> Inventory {
    let mut inventory = Inventory::default();
    inventory.slots[36] = Some(ItemStack {
        id,
        count,
        damage: 0,
        enchants: Default::default(),
    });
    inventory.selected = 0;
    inventory
}

fn click(world: &LocalWorld, p: IVec3) -> BlockHit {
    BlockHit {
        pos: p,
        state: world.terrain.block_state(p),
        bounds: BoundingBox::new(0., 0., 0., 1., 1., 1.).offset(p.as_dvec3()),
        face: 1,
        distance: 1.,
    }
}

fn blocks_of(world: &LocalWorld, id: u8) -> Vec<IVec3> {
    let mut found = Vec::new();
    for (&(cx, cz), chunk) in &world.terrain.chunks {
        for (i, _) in chunk.block.iter().enumerate().filter(|(_, b)| **b == id) {
            let i = i as i32;
            found.push(IVec3::new(cx * 16 + (i >> 11), i & 127, cz * 16 + (i >> 7 & 15)));
        }
    }
    found.sort_by_key(|p| (p.x, p.y, p.z));
    found
}

fn crystals(world: &LocalWorld) -> Vec<i32> {
    (world.entities.iter())
        .filter(|(_, e)| matches!(e.kind, Kind::End(Thing::Crystal(_))))
        .map(|(&id, _)| id)
        .collect()
}

fn dragon(world: &LocalWorld) -> Option<(i32, i32)> {
    (world.entities.iter()).find_map(|(&id, e)| Some((id, e.as_dragon()?.health)))
}

/// A flat floor of end stone under an empty sky, in chunks of nothing else, in the End.
fn plain(world: &mut LocalWorld) -> Result<()> {
    world.enter_the_end()?;
    settle(world)?;
    let ids: Vec<i32> = world.entities.keys().copied().collect();
    for id in ids {
        world.entities.remove(&id);
    }
    Ok(())
}

/// The whole way: the frames of a stronghold filled, the End with its towers and its dragon,
/// the crystals and the dragon fought, saved and read again on the way, and home by the way
/// out it leaves.
#[test]
fn late_end_from_the_frames_to_home_again() -> Result<()> {
    let _open = Opened::new(Groups::all());
    let dir = folder("journey");
    let rules = rules(true);
    let mut world = open(&dir, &rules)?;
    let home = world.spawn;

    // Strongholds are laid out by chance, and not all have the room.
    let near = crate::worldgen::structures::nearest_stronghold(&world.generator, home)
        .expect("a stronghold");
    assert!(near.as_vec3().distance(home.as_vec3()) > 300.);
    world.player.feet = near.as_dvec3();
    settle(&mut world)?;
    let frames = blocks_of(&world, late::END_PORTAL_FRAME);
    assert_eq!(frames.len(), 12, "at {near}");
    // The rest of the stronghold is of Beta's blocks, as `own_blocks` is off.
    assert!(blocks_of(&world, late::STONE_BRICK).is_empty());

    let mut inventory = held(late::EYE_OF_ENDER, 20);
    let mut put = 0;
    for &p in &frames {
        if world.terrain.block_state(p).1 & EYE == 0 {
            assert!(blocks_of(&world, late::END_PORTAL).is_empty());
            let hit = click(&world, p);
            world.place(hit, &mut inventory);
            put += 1;
            assert_eq!(world.terrain.block_state(p).1 & EYE, EYE);
        }
    }
    assert_eq!(inventory.slots[36].map(|s| s.count), Some(20 - put));
    let portal = blocks_of(&world, late::END_PORTAL);
    assert_eq!(portal.len(), 9);
    // One that has its eye takes no other.
    let hit = click(&world, frames[0]);
    assert!(!world.use_on(hit, &mut inventory.slots[36]));

    // In.
    world.player.slots[36] = inventory.slots[36];
    world.player.feet = portal[4].as_dvec3() + DVec3::new(0.5, 0.1, 0.5);
    world.tick()?;
    assert_eq!(world.building().map(|b| b.0), Some("Entering the End"));
    settle(&mut world)?;
    assert_eq!(world.player.dimension, end::DIMENSION);
    assert!(world.in_end() && !world.has_weather() && world.sky_time() == 6000);
    assert_eq!(world.player.feet, DVec3::new(100., 52., 0.));
    for (x, z) in (98..=102).flat_map(|x| (-2..=2).map(move |z| (x, z))) {
        assert_eq!(world.terrain.block(IVec3::new(x, 51, z)), block::OBSIDIAN);
        assert_eq!(world.terrain.block(IVec3::new(x, 53, z)), block::AIR);
    }
    assert!(crystals(&world).len() >= 3, "{}", crystals(&world).len());
    let (beast, health) = dragon(&world).expect("a dragon");
    assert_eq!(health, HEALTH);

    // Nobody hurts the one who tries this.
    world.creative = true;
    for _ in 0..200 {
        world.tick()?;
    }
    let flown = world.entities[&beast].position;
    assert!(flown.distance(DVec3::new(0., 128., 0.)) > 5., "{flown}");
    for crystal in crystals(&world) {
        let p = world.entities[&crystal].position.floor().as_ivec3();
        assert_eq!(world.terrain.block(p), block::FIRE);
        assert_eq!(world.terrain.block(p - IVec3::Y), block::BEDROCK);
    }

    // A crystal goes up at a touch.
    let mut inventory = held(276, 1);
    let first = crystals(&world)[0];
    let count = crystals(&world).len();
    world.attack_entity(first, &mut inventory);
    assert!(!world.entities.contains_key(&first));
    assert!(crystals(&world).len() < count);
    assert_eq!(world.explosions.last().map(|e| e.1), Some(6.));
    let left = crystals(&world).len();

    // Hurt, saved and read again, the dragon is as hurt as it was.
    world.attack_entity(beast + 1 + HEAD as i32, &mut inventory);
    let hurt = dragon(&world).unwrap().1;
    assert!(hurt < HEALTH);
    world.save(true)?;
    drop(world);
    let mut world = open(&dir, &rules)?;
    settle(&mut world)?;
    assert!(world.in_end() && dir.join("DIM1/region").is_dir());
    let (beast, health) = dragon(&world).expect("the dragon is saved");
    assert_eq!((health, crystals(&world).len()), (hurt, left));

    for crystal in crystals(&world) {
        world.attack_entity(crystal, &mut inventory);
    }
    assert!(crystals(&world).is_empty());
    let mut hits = 0;
    while dragon(&world).is_some_and(|d| d.1 > 0) {
        world.attack_entity(beast + 1 + HEAD as i32, &mut inventory);
        for _ in 0..11 {
            world.tick()?;
        }
        hits += 1;
        assert!(hits < 100, "{:?}", dragon(&world));
    }
    assert!(hits >= 10, "{hits}");
    assert!(blocks_of(&world, late::END_PORTAL).is_empty());
    for _ in 0..DYING + 1 {
        world.tick()?;
    }
    assert!(dragon(&world).is_none());
    let egg = blocks_of(&world, late::DRAGON_EGG);
    assert_eq!(egg.len(), 1);
    let egg = egg[0];
    assert_eq!(egg.y, 68);
    // Twenty one within two and a half blocks, less the pillar's foot.
    let portal = blocks_of(&world, late::END_PORTAL);
    assert_eq!(portal.len(), 20);
    for (dx, dz) in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
        let torch = egg + IVec3::new(dx, -2, dz);
        assert_eq!(world.terrain.block(torch), block::TORCH);
    }
    assert_eq!(world.terrain.block(egg - IVec3::Y), block::BEDROCK);

    // It is dead for good.
    world.save(true)?;
    drop(world);
    let mut world = open(&dir, &rules)?;
    settle(&mut world)?;
    assert!(dragon(&world).is_none());
    assert_eq!(blocks_of(&world, late::DRAGON_EGG), [egg]);

    // Home, with what they had.
    world.player.slots[36] = inventory.slots[36];
    world.player.health = 13;
    world.player.feet = portal[0].as_dvec3() + DVec3::new(0.5, 0.1, 0.5);
    world.tick()?;
    assert!(world.the_end.won && world.building().is_none());
    world.leave_the_end()?;
    assert_eq!(world.building().map(|b| b.0), Some("Leaving the End"));
    settle(&mut world)?;
    assert_eq!(world.player.dimension, 0);
    assert!(!world.the_end.won);
    assert_eq!(world.player.health, 13);
    assert_eq!(world.player.slots[36].map(|s| s.id), Some(276));
    let spawn = world.spawn.as_dvec3();
    let away = world.player.feet - spawn;
    assert!(away.x.abs() < 1. && away.z.abs() < 1., "{away}");
    // And in again: the End is as they left it.
    world.enter_the_end()?;
    settle(&mut world)?;
    assert!(dragon(&world).is_none());
    drop(world);
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

/// `mobs.ender_dragon.enabled` off: towers and crystals, no dragon, and the way out open.
#[test]
fn late_end_without_its_dragon_has_the_way_out_open() -> Result<()> {
    let _open = Opened::new(Groups::all());
    let dir = folder("no-dragon");
    let mut world = open(&dir, &rules(false))?;
    world.enter_the_end()?;
    settle(&mut world)?;
    assert!(dragon(&world).is_none() && !crystals(&world).is_empty());
    world.tick()?;
    let portal = blocks_of(&world, late::END_PORTAL);
    assert_eq!(portal.len(), 20);
    assert!(portal.iter().all(|p| p.y == 64 && p.x.abs() <= 2 && p.z.abs() <= 2));
    assert!(blocks_of(&world, late::DRAGON_EGG).is_empty());
    drop(world);
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

/// Where there is no End, by the rules or because a mod has its number, a portal says so and
/// leads nowhere, and the frames of a stronghold are what they were.
#[test]
fn late_end_portal_leads_nowhere_without_an_end() -> Result<()> {
    let held = Opened::new(Groups::all());
    let dir = folder("nowhere");
    let mut without = rules(true);
    let mut land = (*without.worldgen).clone();
    land.end = false;
    without.worldgen = Arc::new(land);
    let mut world = open(&dir, &without)?;
    let stand = |world: &mut LocalWorld| {
        let p = world.player.feet.floor().as_ivec3();
        world.set_block(p, late::END_PORTAL, 0);
        assert_eq!(world.terrain.block(p), late::END_PORTAL);
    };
    stand(&mut world);
    for _ in 0..50 {
        world.tick()?;
    }
    assert_eq!((world.player.dimension, world.building()), (0, None));
    assert_eq!(world.messages.len(), 1);
    assert!(world.messages[0].contains("without the End"));
    drop(world);
    drop(held);
    std::fs::remove_dir_all(&dir)?;

    // A mod's dimension 1 is the mod's.
    let mut content = crate::content::Content::default();
    content
        .dimensions
        .insert(end::DIMENSION, crate::dimension::Dimension::default());
    let held = crate::content::Installing::new(content);
    late::open(Some(Groups::all()));
    let mut world = open(&dir, &rules(true))?;
    stand(&mut world);
    world.tick()?;
    assert_eq!((world.player.dimension, world.building()), (0, None));
    assert!(world.messages[0].contains("A mod has dimension 1"));
    drop(world);
    drop(held);
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

/// ItemEnderEye thrown: it goes the stronghold's way, no further than it can in four seconds,
/// and falls as an item four times in five.
#[test]
fn late_end_eyes_fly_to_the_stronghold() -> Result<()> {
    let _open = Opened::new(Groups::all());
    let dir = folder("eyes");
    let mut world = open(&dir, &rules(true))?;
    let from = world.player.feet;
    // From where the player looks: Java's measure of the nearest goes by the height as well.
    let eyes = (from + DVec3::Y * f64::from(1.62_f32)).as_ivec3();
    let there = crate::worldgen::structures::nearest_stronghold(&world.generator, eyes)
        .expect("a stronghold")
        .as_dvec3();
    let (mut fell, mut broke) = (0, 0);
    world.player.pitch = -90.;
    for _ in 0..40 {
        let mut inventory = held(late::EYE_OF_ENDER, 1);
        world.use_item(&mut inventory);
        assert_eq!(inventory.slots[36], None);
        let eye = (world.entities.iter())
            .find(|(_, e)| matches!(e.kind, Kind::End(Thing::Eye(_))))
            .map(|(&id, _)| id)
            .expect("an eye");
        let items = |world: &LocalWorld| {
            (world.entities.values())
                .filter(|e| matches!(e.kind, Kind::Item { stack, .. } if stack.id == late::EYE_OF_ENDER))
                .count()
        };
        let mut last = DVec3::ZERO;
        for tick in 0..81 {
            assert!(world.entities.contains_key(&eye), "gone at {tick}");
            world.tick_eye(eye);
            last = world.entities[&eye].position;
        }
        assert!(world.entities[&eye].dead);
        world.entities.remove(&eye);
        let way = (there - from).with_y(0.).normalize();
        let gone = (last - from).with_y(0.);
        assert!(gone.normalize().dot(way) > 0.99, "{gone} for {way}");
        assert!((4. ..16.).contains(&gone.length()), "{gone}");
        assert!(last.y > from.y + 2.);
        if items(&world) > 0 {
            fell += 1;
        } else {
            broke += 1;
        }
        let ids: Vec<i32> = world.entities.keys().copied().collect();
        for id in ids {
            world.entities.remove(&id);
        }
    }
    assert!(fell > broke * 2 && broke > 0, "{fell} fell and {broke} broke");
    // Without strongholds there is nothing to look for, and the eye stays in the hand.
    let mut land = (*world.rules.worldgen).clone();
    land.strongholds = false;
    world.generator = Arc::new(Generator::ruled(world.save.seed(), Arc::new(land)));
    let mut inventory = held(late::EYE_OF_ENDER, 1);
    world.use_item(&mut inventory);
    assert!(inventory.slots[36].is_some() && world.entities.is_empty());
    drop(world);
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

/// ItemEnderPearl: whoever throws it is where it lands, and the worse by two hearts and a half.
#[test]
fn late_end_pearls_take_the_thrower() -> Result<()> {
    let _open = Opened::new(Groups::all());
    let dir = folder("pearls");
    let mut world = open(&dir, &rules(true))?;
    let from = world.player.feet;
    (world.player.yaw, world.player.pitch) = (0., 10.);
    let floor = from.floor().as_ivec3() - IVec3::Y;
    for z in -1..60 {
        for x in -2..=2 {
            for y in 0..8 {
                let id = if y == 0 { block::STONE } else { block::AIR };
                world.set_block(floor + IVec3::new(x, y, z), id, 0);
            }
        }
    }
    let mut inventory = held(late::ENDER_PEARL, 2);
    world.use_item(&mut inventory);
    assert_eq!(inventory.slots[36].map(|s| s.count), Some(1));
    for _ in 0..200 {
        world.tick()?;
        if world.moved.is_some() {
            break;
        }
    }
    let to = world.player.feet;
    assert_eq!(world.moved, Some(to));
    // EntityThrowable's flight by hand, without its scatter: thrown ten degrees down at 1.5
    // from 1.64 up, it hits in the sixth tick, and after five it is 7.24 on and 0.07 up.
    let gone = to - from;
    assert!((gone.z - 7.24).abs() < 0.2 && gone.x.abs() < 0.4, "{from} to {to}");
    assert!((gone.y - 0.07).abs() < 0.2, "{from} to {to}");
    assert_eq!(world.player.health, 15);
    assert!(world.softened);
    // Creative mode throws none.
    world.creative = true;
    world.use_item(&mut inventory);
    assert_eq!(inventory.slots[36].map(|s| s.count), Some(1));
    drop(world);
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

/// EntityDragon.func_40156_a and func_41011_ay: the head takes it all and the rest a quarter
/// and one, arrows count and mobs do not, a crystal heals, and one that goes up hurts.
#[test]
fn late_end_dragon_is_hurt_and_healed_as_java_has_it() -> Result<()> {
    let _open = Opened::new(Groups::all());
    let dir = folder("dragon");
    let mut world = open(&dir, &rules(true))?;
    plain(&mut world)?;
    world.creative = true;
    let seed = world.seed_entity();
    let id = world
        .add_entity(Entity::dragon(DVec3::new(60., 90., 0.), 0., seed))
        .expect("loaded");
    let after = world.next_entity;
    assert_eq!(after, id + 8);
    world.tick()?;
    let player = Attacker {
        at: DVec3::new(60., 90., 30.),
        who: Some(Target::Player),
    };
    let rest = |world: &mut LocalWorld| {
        let dragon = world.entities.get_mut(&id).unwrap().as_dragon_mut().unwrap();
        for _ in 0..20 {
            dragon.count_down();
        }
        dragon.health = 100;
    };
    let health = |world: &LocalWorld| world.entities[&id].as_dragon().unwrap().health;
    let part = |part: usize| id + 1 + part as i32;
    for (at, by, amount, left) in [
        (HEAD, Some(player), 20, 80),
        (BODY, Some(player), 20, 94),
        (WINGS, Some(player), 3, 99),
        (TAIL + 2, None, 40, 100),
        (
            HEAD,
            Some(Attacker {
                who: Some(Target::Entity(3)),
                ..player
            }),
            40,
            100,
        ),
    ] {
        rest(&mut world);
        assert_eq!(world.hit_the_end(part(at), by, amount), Some(true));
        assert_eq!(health(&world), left, "part {at}");
    }
    // The dragon itself is no part of itself.
    assert_eq!(world.hit_the_end(id, Some(player), 40), Some(false));
    // A second hit at once only does what it does more.
    rest(&mut world);
    world.hit_the_end(part(HEAD), Some(player), 10);
    world.hit_the_end(part(HEAD), Some(player), 6);
    assert_eq!(health(&world), 90);

    // A crystal near it: a half heart in ten ticks, and ten from it when it goes up.
    let seed = world.seed_entity();
    let position = world.entities[&id].position;
    let crystal = world
        .add_entity(Entity::crystal(position - DVec3::Y * 20., 0., seed))
        .expect("loaded");
    rest(&mut world);
    let mut healed = 0;
    for _ in 0..400 {
        world.tick()?;
        healed = health(&world) - 100;
        if healed >= 5 {
            break;
        }
    }
    assert!(healed >= 5, "{healed}");
    let dragon = world.entities.get_mut(&id).unwrap().as_dragon_mut().unwrap();
    for _ in 0..20 {
        dragon.count_down();
    }
    // Out of the reach of the explosion itself.
    dragon.crystal = Some(crystal);
    let before = health(&world);
    world.entities.get_mut(&id).unwrap().position.y += 60.;
    world.tick()?;
    let dragon = world.entities.get_mut(&id).unwrap().as_dragon_mut().unwrap();
    dragon.crystal = Some(crystal);
    world.hit_the_end(crystal, None, 1);
    world.tick()?;
    assert!(health(&world) <= before - 9, "{} of {before}", health(&world));
    assert_eq!((0..=DYING).map(left_behind).sum::<i32>(), 20_000);
    drop(world);
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

/// The dragon breaks what it flies through, but not what the End is made of, and an arrow
/// finds its parts.
#[test]
fn late_end_dragon_breaks_blocks_and_stops_arrows() -> Result<()> {
    let _open = Opened::new(Groups::all());
    let dir = folder("breaks");
    let mut world = open(&dir, &rules(true))?;
    plain(&mut world)?;
    let seed = world.seed_entity();
    let at = DVec3::new(60., 90., 0.);
    let id = world.add_entity(Entity::dragon(at, 0., seed)).expect("loaded");
    let p = at.floor().as_ivec3() + IVec3::Y;
    for (x, block) in [
        (-2, block::COBBLESTONE),
        (-1, block::OBSIDIAN),
        (0, late::END_STONE),
        (1, block::BEDROCK),
        (2, block::GLASS),
    ] {
        world.set_block(p + IVec3::X * x, block, 0);
    }
    world.creative = true;
    world.tick()?;
    let here = |world: &LocalWorld, x: i32| world.terrain.block(p + IVec3::X * x);
    assert_eq!((here(&world, -2), here(&world, 2)), (0, 0));
    assert_eq!(
        (here(&world, -1), here(&world, 0), here(&world, 1)),
        (block::OBSIDIAN, late::END_STONE, block::BEDROCK)
    );
    let dragon = world.entities[&id].as_dragon().unwrap();
    assert!(dragon.slowed);
    let body = dragon.part_box(BODY);
    let middle = (body.min + body.max) / 2.;
    // From above, where no other part is in the way: its tail hangs along Z, its wings along X.
    let arrow = Entity::arrow(
        middle + DVec3::Y * 8.,
        180.,
        90.,
        Some(Target::Player),
        true,
        9,
    );
    let from = arrow.position;
    let target = world.projectile_target(&arrow, from, from - DVec3::Y * 9.);
    // Nothing is as near as the sweep of its motion allows until it is.
    let near = Entity::arrow(
        middle + DVec3::Y * 3.,
        180.,
        90.,
        Some(Target::Player),
        true,
        9,
    );
    let from = near.position;
    let hit = world.projectile_target(&near, from, from - DVec3::Y * 3.);
    assert_eq!(target, None);
    let Some(Target::Entity(part)) = hit else {
        panic!("{hit:?}");
    };
    assert!((id + 1..id + 8).contains(&part), "{part} of {id}");
    drop(world);
    std::fs::remove_dir_all(dir)?;
    Ok(())
}
