use super::*;
use crate::{
    late::{Groups, Opened},
    rules::{RuleSet, Rules},
    world_mobs::Surroundings,
};
use serde_json::{Value, json};

/// A flat stone floor at y 99 in a world of these rules, at night, with nothing else on it;
/// and the layer of late blocks for as long as it is kept.
struct Bench {
    world: LocalWorld,
    dir: std::path::PathBuf,
    base: IVec3,
    _known: Opened,
}

impl Drop for Bench {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn rules(base: &str, on: &[(&str, Value)]) -> Rules {
    let mut set = RuleSet::of(base);
    for (key, value) in on {
        set.overrides.insert((*key).into(), value.clone());
    }
    Rules::resolve(&set).expect("rules")
}

fn bench(name: &str, on: &[(&str, Value)]) -> Bench {
    let known = Opened::new(Groups::all());
    let dir = std::env::temp_dir().join(format!(
        "oxide-late-{name}-{}-{}",
        std::process::id(),
        clock()
    ));
    let rules = rules("b1.7.3", on);
    let cancel = AtomicBool::new(false);
    let mut world =
        LocalWorld::open_seeded(&dir, name, "173", 2, &rules, &cancel, 173).expect("a world");
    world.ticks = Ticks::default();
    let at = world.player.feet.floor().as_ivec3();
    let base = IVec3::new(at.x, 100, at.z);
    for x in -14..=14 {
        for z in -14..=14 {
            world.set_block(base + IVec3::new(x, -1, z), block::STONE, 0);
            for y in 0..5 {
                world.set_block(base + IVec3::new(x, y, z), block::AIR, 0);
            }
        }
    }
    world.entities.clear();
    world.player.feet = base.as_dvec3() + DVec3::new(0.5, 0., 0.5);
    world.weather = Weather::default();
    world.time = 18_000;
    world.sky_subtracted = 11;
    Bench {
        world,
        dir,
        base,
        _known: known,
    }
}

impl Bench {
    fn place(&mut self, species: Species, x: f64, z: f64) -> i32 {
        let at = self.base.as_dvec3() + DVec3::new(x + 0.5, 0., z + 0.5);
        let mob = self.world.at_rest(species, at);
        self.world.add_entity(mob).expect("loaded")
    }
    fn count(&self, species: Species) -> usize {
        let of = |e: &&Entity| !e.dead && e.living().is_some_and(|l| l.species == species);
        self.world.entities.values().filter(of).count()
    }
    /// The player looks right at the middle of a mob.
    fn stare(&mut self, id: i32) {
        let bb = self.world.entities[&id].bounds();
        let eyes = self.world.eyes() + DVec3::Y * f64::from(0.12_f32);
        let d = (bb.min + bb.max) / 2. - eyes;
        self.world.player.yaw = (d.z.atan2(d.x).to_degrees() - 90.) as f32;
        self.world.player.pitch = -(d.y.atan2(d.x.hypot(d.z)).to_degrees()) as f32;
    }
    fn target(&self, id: i32) -> Option<Target> {
        self.world.entities[&id].living().expect("a mob").target
    }
    fn items(&self) -> std::collections::BTreeMap<u16, usize> {
        let mut found = std::collections::BTreeMap::new();
        for e in self.world.entities.values() {
            if let Kind::Item { stack, .. } = e.kind {
                *found.entry(stack.id).or_default() += usize::from(stack.count);
            }
        }
        found
    }
}

#[test]
fn late_enderman_comes_for_whoever_stares() {
    let mut b = bench("stare", &[]);
    let id = b.place(Species::Enderman, 0., 10.);
    let mob = &b.world.entities[&id];
    assert_eq!(mob.living().unwrap().health, 40);
    assert_eq!(Species::Enderman.size(), (0.6, 2.9));
    // Six looks in a row, by EntityEnderman.findPlayerToAttack's counter.
    let look = |b: &mut Bench, times: usize| {
        let mut mob = b.world.entities.remove(&id).unwrap();
        let seen = (0..times).map(|_| mob.late_target(&mut b.world)).collect::<Vec<_>>();
        b.world.entities.insert(id, mob);
        seen
    };
    b.stare(id);
    let seen = look(&mut b, 6);
    assert_eq!(seen[..5], [None; 5]);
    assert_eq!(seen[5], Some(Target::Player));
    // Looked away from in between, it starts over.
    look(&mut b, 5);
    b.world.player.yaw += 30.;
    assert_eq!(look(&mut b, 1), [None]);
    b.stare(id);
    assert_eq!(look(&mut b, 5), [None; 5]);
    // A pumpkin on the head hides the eyes; another helmet does not.
    let hat = |id| {
        Some(ItemStack {
            id,
            count: 1,
            damage: 0,
            enchants: Default::default(),
        })
    };
    b.world.player.slots[5] = hat(block::PUMPKIN.into());
    assert_eq!(look(&mut b, 12), [None; 12]);
    b.world.player.slots[5] = hat(306);
    assert!(look(&mut b, 6).contains(&Some(Target::Player)));
    // Nor through a wall.
    for x in -14..=14 {
        for y in 0..5 {
            b.world.set_block(b.base + IVec3::new(x, y, 5), block::STONE, 0);
        }
    }
    assert_eq!(look(&mut b, 12), [None; 12]);
}

#[test]
fn late_enderman_attacks_and_opens_its_jaw() -> Result<()> {
    let mut b = bench("anger", &[]);
    let id = b.place(Species::Enderman, 0., 8.);
    let mut angry = false;
    for _ in 0..200 {
        if !angry {
            b.stare(id);
        } else {
            // It stands still while it is stared at, and comes once it is not.
            b.world.player.yaw = 180.;
        }
        b.world.tick()?;
        let l = b.world.entities[&id].living().expect("an enderman");
        angry |= l.target == Some(Target::Player);
        if b.world.player.health < 20 {
            assert!(l.late.attacking);
            assert_eq!(l.late_bytes()[2], (19, 1));
            // attackStrength 7.
            assert_eq!(b.world.player.health, 13);
            return Ok(());
        }
    }
    panic!("it never came: angry {angry}");
}

#[test]
fn late_enderman_teleports_from_water_rain_and_arrows() -> Result<()> {
    let mut b = bench("teleport", &[]);
    // What is shot at it goes by: it is elsewhere, unhurt.
    let id = b.place(Species::Enderman, 3., 3.);
    let from = b.world.entities[&id].position;
    let by = Attacker {
        at: b.world.eyes(),
        who: Some(Target::Player),
    };
    assert!(b.world.hit_from_afar(Target::Entity(id), Some(by), 4, false));
    let mob = &b.world.entities[&id];
    assert_ne!(mob.position, from);
    assert_eq!(mob.living().unwrap().health, 40);
    // On solid ground, in nothing, and heard at both ends.
    let feet = mob.position.floor().as_ivec3();
    assert!(block_update::solid(b.world.terrain.block(feet - IVec3::Y)));
    assert!(crate::world_mobs::colliders(&b.world.terrain, mob.bounds()).is_empty());
    let heard = |b: &Bench| {
        (b.world.sounds.iter())
            .filter(|s| s.name == "mob.endermen.portal")
            .count()
    };
    assert_eq!(heard(&b), 2);
    // Another mob is hit as ever.
    let zombie = b.place(Species::Zombie, 3., 3.);
    assert!(b.world.hit_from_afar(Target::Entity(zombie), Some(by), 4, false));
    assert_eq!(b.world.entities[&zombie].living().unwrap().health, 16);
    // A hand's blow hurts it.
    b.world.entities.clear();
    let id = b.place(Species::Enderman, 1., 1.);
    assert!(Surroundings::hit(&mut b.world, Target::Entity(id), Some(by), 4, false));
    assert_eq!(b.world.entities[&id].living().unwrap().health, 36);
    // Water burns it and sends it off.
    b.world.entities.clear();
    b.world.sounds.clear();
    let id = b.place(Species::Enderman, -5., -5.);
    b.world.set_block(b.base + IVec3::new(-5, 0, -5), block::WATER_STILL, 0);
    let start = b.world.entities[&id].position;
    for _ in 0..40 {
        b.world.tick()?;
    }
    let mob = &b.world.entities[&id];
    assert!(mob.living().unwrap().health < 40);
    assert!((mob.position - start).length() > 2. && heard(&b) >= 2);
    Ok(())
}

#[test]
fn late_enderman_carries_blocks_and_saves_them() {
    let mut b = bench("carry", &[]);
    let id = b.place(Species::Enderman, 0., 0.);
    for x in -2..=2 {
        for z in -2..=2 {
            b.world.set_block(b.base + IVec3::new(x, 1, z), block::SAND, 0);
        }
    }
    let mut mob = b.world.entities.remove(&id).unwrap();
    for _ in 0..2000 {
        mob.enderman_living(&mut b.world);
        if mob.living().unwrap().late.carried.0 != 0 {
            break;
        }
    }
    assert_eq!(mob.living().unwrap().late.carried, (block::SAND, 0));
    assert_eq!(mob.living().unwrap().late_bytes()[0], (16, block::SAND));
    let tag = mob.to_nbt();
    assert_eq!((tag.string("id"), tag.short("carried")), ("Enderman", 12));
    let back = Entity::from_nbt(&tag, 1).expect("read back");
    assert_eq!(back.living().unwrap().late.carried, (block::SAND, 0));
    assert_eq!(back.living().unwrap().health, 40);
    // Stone is not a block it takes; what it holds it puts down in time.
    let held = |mob: &Entity| mob.living().unwrap().late.carried.0;
    let at = mob.position;
    for _ in 0..200_000 {
        mob.position = at;
        mob.enderman_living(&mut b.world);
        if held(&mob) == 0 {
            return;
        }
    }
    panic!("it never put the sand down");
}

#[test]
fn late_silverfish_hide_and_call_each_other() -> Result<()> {
    let on = [("mobs.silverfish.enabled", json!(true))];
    let mut b = bench("fish", &on);
    let stone = |b: &Bench| {
        let mut found = 0;
        for x in -14..=14 {
            for z in -14..=14 {
                for y in -2..=3 {
                    let id = b.world.terrain.block(b.base + IVec3::new(x, y, z));
                    found += usize::from(late::is(id, late::SILVERFISH_STONE));
                }
            }
        }
        found
    };
    // With nobody near it goes into the stone: one time in six before each of its walks, so
    // that one after another is tried, each before it can walk off the floor.
    b.world.player.feet.y += 30.;
    let mut hid = false;
    for _ in 0..60 {
        let id = b.place(Species::Silverfish, 6., 6.);
        assert_eq!(b.world.entities[&id].living().unwrap().health, 8);
        for _ in 0..20 {
            b.world.tick()?;
        }
        hid = b.count(Species::Silverfish) == 0;
        if hid {
            break;
        }
        b.world.entities.clear();
    }
    assert!(hid, "none hid");
    assert_eq!(stone(&b), 1);
    // Hurt, one calls the rest out a second later. The stone is put where it is sure to hear.
    b.world.player.feet.y -= 30.;
    b.world.entities.clear();
    for x in -14..=14 {
        for z in -14..=14 {
            for y in -2..=3 {
                let p = b.base + IVec3::new(x, y, z);
                if b.world.terrain.block(p) == late::SILVERFISH_STONE {
                    b.world.set_block(p, block::STONE, 0);
                }
            }
        }
    }
    b.world.set_block(b.base + IVec3::new(6, 0, 4), late::SILVERFISH_STONE, 0);
    assert_eq!(stone(&b), 1);
    let id = b.place(Species::Silverfish, 4., 4.);
    let by = Attacker {
        at: b.world.eyes(),
        who: Some(Target::Player),
    };
    Surroundings::hit(&mut b.world, Target::Entity(id), Some(by), 1, false);
    let mut out = Vec::new();
    for _ in 0..25 {
        b.world.tick()?;
        out.push((b.count(Species::Silverfish), stone(&b)));
    }
    assert_eq!(out[..18], [(1, 1); 18], "not before its second is up");
    assert!(out.contains(&(2, 0)), "{out:?}");
    drop(b);
    // A world without them has none in its stone.
    let mut b = bench("no-fish", &[("mobs.cave_spider.enabled", json!(true))]);
    b.world.release_silverfish(b.base);
    assert_eq!(b.count(Species::Silverfish), 0);
    b.world.rules.mobs.late.silverfish = true;
    b.world.release_silverfish(b.base);
    assert_eq!(b.count(Species::Silverfish), 1);
    Ok(())
}

#[test]
fn late_cave_spider_poisons_by_the_difficulty() {
    use crate::gameplay::effects::Effect;
    let mut b = bench("poison", &[]);
    assert_eq!(Species::CaveSpider.size(), (0.7, 0.5));
    for (difficulty, ticks) in [(1, None), (2, Some(140)), (3, Some(300))] {
        b.world.player.effects.clear();
        b.world.difficulty = difficulty;
        b.world.player.health = 20;
        b.world.life.hearts = 0;
        let id = b.place(Species::CaveSpider, 1., 0.);
        let mut spider = b.world.entities.remove(&id).unwrap();
        assert_eq!(spider.living().unwrap().health, 12);
        let body = Surroundings::body(&b.world, Target::Player).unwrap();
        spider.late_attack(Target::Player, &body, 1., &mut b.world);
        assert!(b.world.player.health < 20);
        let told: Vec<_> = (b.world.player.effects.iter())
            .map(|on| (on.effect, on.left, on.amplifier))
            .collect();
        let wanted: Vec<_> = ticks.map(|t| (Effect::Poison, t, 0)).into_iter().collect();
        assert_eq!(told, wanted, "difficulty {difficulty}");
    }
}

#[test]
fn late_mooshroom_gives_stew_and_is_shorn_into_a_cow() {
    let mut b = bench("mooshroom", &[]);
    let id = b.place(Species::Mooshroom, 2., 0.);
    b.world.entities.get_mut(&id).unwrap().living_mut().health = 7;
    let mut inventory = Inventory::default();
    let hold = |id| {
        Some(ItemStack {
            id,
            count: 1,
            damage: 0,
            enchants: Default::default(),
        })
    };
    for (held, given) in [(281, 282), (325, 335)] {
        inventory.slots[36] = hold(held);
        b.world.use_on_entity(id, &mut inventory);
        assert_eq!(inventory.slots[36], hold(given));
    }
    inventory.slots[36] = hold(359);
    b.world.use_on_entity(id, &mut inventory);
    assert_eq!((b.count(Species::Mooshroom), b.count(Species::Cow)), (0, 1));
    assert_eq!(b.items(), [(block::RED_MUSHROOM.into(), 5)].into());
    let cow = |e: &&Entity| e.living().is_some_and(|l| l.species == Species::Cow);
    let cow = b.world.entities.values().find(cow).unwrap();
    assert_eq!(cow.living().unwrap().health, 7);
}

#[test]
fn late_snow_golem_is_built_and_throws_snow() -> Result<()> {
    let build = |b: &mut Bench, x: i32, pumpkin: u8| {
        let at = b.base + IVec3::new(x, 0, 4);
        b.world.set_block(at, block::SNOW_BLOCK, 0);
        b.world.set_block(at + IVec3::Y, block::SNOW_BLOCK, 0);
        b.world.set_block(at + IVec3::Y * 2, pumpkin, 0);
        (0..3).map(|y| b.world.terrain.block(at + IVec3::Y * y)).collect::<Vec<_>>()
    };
    // Off, as in Beta: three blocks.
    let mut b = bench("no-golem", &[]);
    let still = vec![block::SNOW_BLOCK, block::SNOW_BLOCK, block::PUMPKIN];
    assert_eq!(build(&mut b, 0, block::PUMPKIN), still);
    assert_eq!(b.count(Species::SnowGolem), 0);
    drop(b);
    let mut b = bench("golem", &[("mobs.snow_golem.enabled", json!(true))]);
    for (x, pumpkin) in [(-3, block::PUMPKIN), (3, block::PUMPKIN_LIT)] {
        assert_eq!(build(&mut b, x, pumpkin), [block::AIR; 3]);
    }
    assert_eq!(b.count(Species::SnowGolem), 2);
    let golem = |e: &Entity| e.living().is_some_and(|l| l.species == Species::SnowGolem);
    assert!((b.world.entities.values()).all(|e| !golem(e) || e.living().unwrap().health == 4));
    // It finds a monster and throws at it, and the monster comes for the golem.
    let zombie = b.place(Species::Zombie, 0., 11.);
    b.world.creative = true;
    let mut thrown = false;
    for _ in 0..600 {
        b.world.tick()?;
        thrown |= (b.world.entities.values()).any(|e| matches!(e.kind, Kind::Thrown { .. }));
        if thrown && matches!(b.target(zombie), Some(Target::Entity(_))) {
            break;
        }
        if !b.world.entities.contains_key(&zombie) {
            break;
        }
    }
    assert!(thrown, "no snowball was thrown");
    // Snow where it treads if the land is cool, none if not; and it melts where it is hot.
    b.world.entities.clear();
    let spots: Vec<_> = (-12..=12)
        .step_by(4)
        .map(|x| (x, b.world.warmth(b.base.x + x, b.base.z - 8)))
        .collect();
    println!("warmth {spots:?}");
    let (x, (own, blended)) = *(spots.iter())
        .find(|(_, (_, blended))| *blended < 0.8)
        .expect("cool land in this world");
    let id = b.place(Species::SnowGolem, x.into(), -8.);
    let mut mob = b.world.entities.remove(&id).unwrap();
    mob.golem_living(&mut b.world);
    let under = b.world.terrain.block(b.base + IVec3::new(x, 0, -8));
    assert_eq!(under, block::SNOW, "{blended}");
    assert_eq!(mob.living().unwrap().health < 4, own > 1., "{own}");
    // The Nether is hot.
    b.world.player.dimension = -1;
    mob.living_mut().hearts_reset();
    mob.living_mut().health = 4;
    mob.golem_living(&mut b.world);
    assert_eq!(mob.living().unwrap().health, 3);
    Ok(())
}

#[test]
fn late_meats_are_what_the_rule_says() {
    let mut left = Vec::new();
    for on in [false, true] {
        let mut b = bench("meats", &[("content.meats", json!(on))]);
        let mut found = Vec::new();
        for (species, fire) in [
            (Species::Cow, 0),
            (Species::Cow, 100),
            (Species::Chicken, 0),
            (Species::Chicken, 100),
            (Species::Zombie, 0),
            (Species::PigZombie, 0),
        ] {
            b.world.entities.clear();
            for _ in 0..40 {
                let id = b.place(species, 3., 3.);
                let mut mob = b.world.entities.remove(&id).unwrap();
                mob.fire = fire;
                mob.attack_mob(None, 100, &mut b.world);
            }
            let items = b.items();
            if on && species == Species::Chicken {
                // One a chicken, always.
                let meat = if fire > 0 { late::COOKED_CHICKEN } else { late::RAW_CHICKEN };
                assert_eq!(items[&meat], 40);
            }
            if on && species == Species::Cow {
                let meat = if fire > 0 { late::STEAK } else { late::RAW_BEEF };
                assert!((41..=120).contains(&items[&meat]), "{items:?}");
            }
            found.push(items.into_keys().collect::<Vec<u16>>());
        }
        left.push(found);
    }
    let beta: [&[u16]; 6] = [&[334], &[334], &[288], &[288], &[288], &[320]];
    assert_eq!(left[0], beta);
    let release: [&[u16]; 6] = [&[334, 363], &[334, 364], &[288, 365], &[288, 366], &[367], &[367]];
    assert_eq!(left[1], release);
}

#[test]
fn late_mobs_are_saved_by_java_s_names() {
    let mut b = bench("saved", &[]);
    for (species, name) in [
        (Species::Enderman, "Enderman"),
        (Species::Silverfish, "Silverfish"),
        (Species::CaveSpider, "CaveSpider"),
        (Species::Mooshroom, "MushroomCow"),
        (Species::SnowGolem, "SnowMan"),
        (Species::Villager, "Villager"),
    ] {
        let id = b.place(species, 0., 0.);
        b.world.entities.get_mut(&id).unwrap().living_mut().late.profession = 3;
        let tag = b.world.entities[&id].to_nbt();
        assert_eq!(tag.string("id"), name);
        let back = Entity::from_nbt(&tag, 1).expect(name);
        let l = back.living().unwrap();
        assert_eq!(l.species, species);
        assert_eq!(l.health, b.world.entities[&id].living().unwrap().health);
        if species == Species::Villager {
            assert_eq!((tag.int("Profession"), l.late.profession), (3, 3));
            assert_eq!(l.late_bytes()[0], (16, 3));
        }
        assert_eq!(Class::named(name), Some(Class::Species(species)));
        assert_eq!(
            Class::by_id(species.protocol().into()),
            Some(Class::Species(species))
        );
    }
    drop(b);
    // A world of Beta 1.7.3 has no such names.
    let _held = crate::content::Installing::new(crate::content::Content::default());
    assert!(!late::known());
    assert_eq!(Class::named("Enderman"), None);
    assert_eq!(Class::spawnable().count(), 13);
    assert_eq!(Species::from_name("Villager"), None);
}

#[test]
fn late_spawners_make_cave_spiders_and_silverfish() -> Result<()> {
    use crate::worldgen::substitute::spawner_mob_among;
    let on = [
        ("mobs.cave_spider.enabled", json!(true)),
        ("mobs.silverfish.enabled", json!(true)),
    ];
    let (some, none) = (rules("b1.7.3", &on), Rules::default());
    let among = |rules: &Rules, name| spawner_mob_among(name, &rules.mobs.late);
    assert_eq!(among(&some, "CaveSpider"), "CaveSpider");
    assert_eq!(among(&some, "Silverfish"), "Silverfish");
    assert_eq!(among(&none, "CaveSpider"), "Spider");
    assert_eq!(among(&none, "Silverfish"), "Zombie");
    let mut b = bench("cage", &on);
    // Dark, and the player close but not within a silverfish's 5 blocks.
    for x in -14..=14 {
        for z in -14..=14 {
            b.world.set_block(b.base + IVec3::new(x, 4, z), block::STONE, 0);
        }
    }
    light_queue::drain(&mut b.world);
    b.world.creative = true;
    for (name, species) in [
        ("CaveSpider", Species::CaveSpider),
        ("Silverfish", Species::Silverfish),
    ] {
        b.world.entities.clear();
        let at = b.base + IVec3::new(9, 0, 9);
        b.world.set_block(at, block::SPAWNER, 0);
        let spawner = crate::world_tiles::Spawner {
            mob: name.into(),
            delay: 1,
            ..Default::default()
        };
        b.world.insert_tile(at, Tile::Spawner(spawner));
        // The mob the cage shows is the one it makes.
        let shown = b.world.terrain.spawners[&tile_key(at)].mob;
        assert_eq!(shown, Some(species.protocol()));
        for _ in 0..400 {
            b.world.tick()?;
            if b.count(species) > 0 {
                break;
            }
        }
        assert!(b.count(species) > 0, "no {name} came");
    }
    Ok(())
}

#[test]
fn late_enderman_spawns_by_its_rule() {
    let run = |on: bool| {
        let weights = [
            ("mobs.enderman.enabled", json!(on)),
            ("mobs.enderman.weight", json!(1000)),
            ("mobs.zombie.weight", json!(1)),
        ];
        let mut b = bench("natural", &weights);
        for _ in 0..60 {
            b.world.spawn_mobs();
        }
        let monsters = b.world.monsters_in(BoundingBox {
            min: DVec3::splat(-1e6),
            max: DVec3::splat(1e6),
        });
        assert!(!monsters.is_empty());
        (b.count(Species::Enderman), monsters.len())
    };
    let (none, _) = run(false);
    let (some, all) = run(true);
    assert_eq!(none, 0);
    assert!(some * 2 > all, "{some} endermen of {all} monsters");
}

/// A village of Release 1.0's rules has its villagers, of more than one kind and in the houses;
/// one of the same world without them stands empty.
#[test]
fn late_villagers_live_in_villages() -> Result<()> {
    let _known = Opened::new(Groups::all());
    let mut land = Vec::new();
    for on in [true, false] {
        let rules = rules("1.0", &[("mobs.villager.enabled", json!(on))]);
        let dir = std::env::temp_dir().join(format!(
            "oxide-late-village-{on}-{}-{}",
            std::process::id(),
            clock()
        ));
        let cancel = AtomicBool::new(false);
        let mut world = LocalWorld::open_seeded(&dir, "Village", "173", 2, &rules, &cancel, 173)?;
        let from = chunk_of(world.spawn);
        let starts =
            crate::worldgen::structures::starts_near(&world.generator, "village", from, 64);
        let (_, b) = (starts.into_iter())
            .min_by_key(|((x, z), _)| (x - from.0).pow(2) + (z - from.1).pow(2))
            .expect("a village");
        let middle = DVec3::new(
            f64::from(b[0] + b[3]) / 2.,
            100.,
            f64::from(b[2] + b[5]) / 2.,
        );
        world.player.feet = middle;
        world.centre = current_chunk(middle);
        world.build_terrain(middle, &cancel)?;
        let villagers: Vec<i32> = (world.entities.values())
            .filter_map(|e| e.living())
            .filter(|l| l.species == Species::Villager)
            .map(|l| l.late.profession)
            .collect();
        println!("villagers {on}: {villagers:?}");
        assert_eq!(villagers.is_empty(), !on);
        if on {
            assert!(villagers.iter().all(|kind| (0..5).contains(kind)));
            assert!(villagers.iter().any(|kind| *kind != villagers[0]));
            // They stay when the player is far off, and no pass counts them.
            assert!(world.entities.values().all(|e| !e.dead));
        }
        // The rule moves no block of the land.
        let blocks: Vec<_> = (world.terrain.chunks.iter())
            .map(|(key, chunk)| (*key, chunk.block.clone()))
            .collect();
        land.push(blocks);
        drop(world);
        let _ = std::fs::remove_dir_all(&dir);
    }
    assert!(land[0] == land[1]);
    Ok(())
}
