use super::*;
use crate::{
    late::{Group, Groups, Opened},
    rules::Eating,
    world_mobs::{Species, new_mob},
};

/// A world of `rules` with the player on a stone floor in the sky and nothing else about.
fn floor(tag: &str, rules: &Rules) -> Result<(LocalWorld, std::path::PathBuf)> {
    let dir = std::env::temp_dir().join(format!("oxide-late-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let cancel = AtomicBool::new(false);
    let mut world = LocalWorld::open_seeded(&dir, "Test", "173", 2, rules, &cancel, 173)?;
    let at = world.player.feet.floor().as_ivec3();
    let base = IVec3::new(at.x, 100, at.z);
    for (x, z) in (-6..=6).flat_map(|x| (-6..=6).map(move |z| (x, z))) {
        world.set_block(base + IVec3::new(x, 0, z), block::STONE, 0);
    }
    light_queue::drain(&mut world);
    world.player.feet = base.as_dvec3() + DVec3::new(0.5, 1., 0.5);
    (world.player.health, world.on_ground) = (20, true);
    world.weather = Weather::default();
    world.time = 1000;
    world.entities.clear();
    Ok((world, dir))
}

fn close(world: LocalWorld, dir: &Path) -> Result<()> {
    drop(world);
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

fn stack(id: u16) -> ItemStack {
    ItemStack {
        id,
        count: 1,
        damage: 0,
        enchants: Default::default(),
    }
}

/// Only the player's part of so many ticks: no mob comes by.
fn wait(world: &mut LocalWorld, ticks: i32) {
    for _ in 0..ticks {
        world.update_player();
    }
}

/// Eats one of `id`, at the click.
fn eaten(world: &mut LocalWorld, id: u16) -> Inventory {
    let mut inventory = Inventory::default();
    inventory.slots[36] = Some(stack(id));
    world.use_item(&mut inventory);
    inventory
}

fn placed(world: &mut LocalWorld, species: Species) -> i32 {
    let feet = world.player.feet + DVec3::new(0., 0., 3.);
    let seed = world.seed_entity();
    let mob = new_mob(species, feet, seed, world);
    world.add_entity(mob).expect("loaded")
}

#[test]
fn late_effects_act_on_the_player_and_run_out() -> Result<()> {
    let mut rules = Rules::default();
    (rules.mechanics.hunger, rules.mechanics.regeneration) =
        (true, crate::rules::Regeneration::None);
    let (mut world, dir) = floor("player-effects", &rules)?;
    // A half heart every 25 ticks, or 12 for the stronger.
    world.player.health = 10;
    world.affect_player(Effect::Regeneration, 100, 0);
    wait(&mut world, 100);
    assert_eq!(
        (world.player.health, world.player.effects.is_empty()),
        (14, true)
    );
    world.affect_player(Effect::Regeneration, 96, 1);
    wait(&mut world, 96);
    assert_eq!(world.player.health, 20);
    // Poison never kills.
    world.player.health = 4;
    world.affect_player(Effect::Poison, 500, 0);
    wait(&mut world, 500);
    assert_eq!(world.player.health, 1);
    // At once, and gone with it.
    world.affect_player(Effect::Heal, 1, 1);
    wait(&mut world, 1);
    assert_eq!(
        (world.player.health, world.player.effects.is_empty()),
        (13, true)
    );
    world.life.hearts = 0;
    world.affect_player(Effect::Harm, 1, 0);
    wait(&mut world, 1);
    assert_eq!(world.player.health, 7);
    // A splash that reaches half as far does half of it, rounded.
    world.affect_at_once(Target::Player, Effect::Heal, 0, 0.4, None);
    assert_eq!(world.player.health, 9);
    // Hunger tires: 0.025 a tick, 4 of which are one of saturation.
    world.player.food = Default::default();
    world.affect_player(Effect::Hunger, 170, 0);
    wait(&mut world, 170);
    assert_eq!(world.player.food.saturation, 4.);
    // Resistance takes a fifth, kept over from hit to hit; fire does nothing to the fireproof.
    world.player.health = 20;
    world.life = Life::default();
    world.affect_player(Effect::Resistance, 50, 1);
    world.attack(10);
    assert_eq!(world.player.health, 14);
    world.affect_player(Effect::FireResistance, 400, 0);
    world.player.fire = 200;
    wait(&mut world, 200);
    assert_eq!(world.player.health, 14);
    world.player.effects.clear();
    world.player.fire = 40;
    wait(&mut world, 40);
    assert_eq!(world.player.health, 12);
    // Nausea sways the view until its last three seconds.
    world.affect_player(Effect::Nausea, 100, 0);
    wait(&mut world, 40);
    let most = world.portal_time.1;
    assert!((most - 40. / 150.).abs() < 0.01, "{most}");
    wait(&mut world, 30);
    assert_eq!(world.portal_time.1, 0.);
    // Specks of its colour were seen, and death is the end of it all.
    let specks = (world.particles.iter()).filter(|p| p.0 == Spawned::MobSpell);
    assert!(specks.count() > 100);
    world.affect_player(Effect::Speed, 900, 0);
    world.attack_unstoppably(None, 100);
    assert!(world.player.health <= 0 && world.player.effects.is_empty());
    world.affect_player(Effect::Speed, 900, 0);
    assert!(world.player.effects.is_empty());
    close(world, &dir)
}

#[test]
fn late_effects_change_blows_and_digging() -> Result<()> {
    let (mut world, dir) = floor("blows", &Rules::default())?;
    let id = placed(&mut world, Species::Zombie);
    let mut inventory = Inventory::default();
    let mut blow = |world: &mut LocalWorld| {
        let mob = world.entities.get_mut(&id).expect("there").living_mut();
        mob.health = 20;
        mob.hearts_reset();
        world.falling = false;
        world.attack_entity(id, &mut inventory);
        20 - world.entities[&id].living().expect("a mob").health
    };
    assert_eq!(blow(&mut world), 1);
    world.affect_player(Effect::Strength, 100, 0);
    assert_eq!(blow(&mut world), 4);
    world.player.effects.clear();
    // Too weak for a bare hand to do anything at all.
    world.affect_player(Effect::Weakness, 100, 0);
    assert_eq!(blow(&mut world), 0);
    assert_eq!(world.entities[&id].living().expect("a mob").hurt_time, 10);
    close(world, &dir)
}

#[test]
fn late_effects_act_on_mobs_and_are_saved() -> Result<()> {
    let (mut world, dir) = floor("mob-effects", &Rules::default())?;
    let cow = placed(&mut world, Species::Cow);
    let zombie = placed(&mut world, Species::Zombie);
    let spider = placed(&mut world, Species::Spider);
    for id in [cow, zombie, spider] {
        world.affect_mob(id, Effect::Poison, 500, 0);
    }
    let on =
        |world: &LocalWorld, id: i32| world.entities[&id].living().expect("a mob").effects.clone();
    assert!(on(&world, cow).has(Effect::Poison));
    assert!(on(&world, zombie).is_empty() && on(&world, spider).is_empty());
    // It goes to the save with its mob, and comes back.
    let tag = world.entities[&cow].to_nbt();
    assert_eq!(tag.list("ActiveEffects").len(), 1);
    let read = Entity::from_nbt(&tag, 1).expect("a cow");
    assert_eq!(read.living().expect("a mob").effects, on(&world, cow));
    assert!(
        world.entities[&zombie]
            .to_nbt()
            .get("ActiveEffects")
            .is_none()
    );
    // The cow alone, kept where it stands: no fall and no fight.
    for id in [zombie, spider] {
        world.entities.remove(&id);
    }
    let stand = world.entities[&cow].position;
    for _ in 0..500 {
        world.update_entities();
        let cow = world.entities.get_mut(&cow).expect("there");
        (cow.position, cow.motion.velocity) = (stand, DVec3::ZERO);
    }
    let zombie = placed(&mut world, Species::Zombie);
    assert_eq!(world.entities[&cow].living().expect("a mob").health, 1);
    // What heals the living harms the undead, and the other way.
    let health = |world: &LocalWorld, id: i32| world.entities[&id].living().expect("a mob").health;
    world.affect_at_once(Target::Entity(cow), Effect::Heal, 1, 1., None);
    assert_eq!(health(&world, cow), 10);
    world
        .entities
        .get_mut(&zombie)
        .expect("there")
        .living_mut()
        .health = 10;
    world
        .entities
        .get_mut(&zombie)
        .expect("there")
        .living_mut()
        .hearts_reset();
    world.affect_at_once(Target::Entity(zombie), Effect::Heal, 0, 1., None);
    assert_eq!(health(&world, zombie), 4);
    world.affect_at_once(Target::Entity(zombie), Effect::Harm, 0, 0.5, None);
    assert_eq!(health(&world, zombie), 7);
    close(world, &dir)
}

#[test]
fn late_player_effects_are_saved() -> Result<()> {
    let (mut world, dir) = floor("saved-effects", &Rules::default())?;
    world.affect_player(Effect::Speed, 1200, 1);
    world.affect_player(Effect::Poison, 90, 0);
    let before = world.player.effects.clone();
    world.save(true)?;
    drop(world);
    let open = || {
        let none = AtomicBool::new(false);
        LocalWorld::open(&dir, "Test", "173", 2, &Rules::default(), &none)
    };
    let mut world = open()?;
    assert_eq!(world.player.effects, before);
    world.player.effects.clear();
    world.save(true)?;
    drop(world);
    let world = open()?;
    assert!(world.player.effects.is_empty());
    close(world, &dir)
}

#[test]
fn late_foods_feed_heal_and_sicken() -> Result<()> {
    let _late = Opened::new(Groups::all());
    let mut rules = Rules::default();
    rules.mechanics.late = Groups::all();
    let (mut world, dir) = floor("foods", &rules)?;
    // Without hunger a food heals its worth, as Beta's do.
    world.player.health = 5;
    assert_eq!(eaten(&mut world, late::STEAK).slots[36], None);
    assert_eq!(
        (world.player.health, world.player.food),
        (13, Default::default())
    );
    // With hunger it feeds, by ItemFood's numbers of Release 1.0.
    world.rules.mechanics.hunger = true;
    let mut fed = |id: u16| {
        world.player.effects.clear();
        (world.player.food.level, world.player.food.saturation) = (6, 0.);
        eaten(&mut world, id);
        (world.player.food.level, world.player.food.saturation)
    };
    assert_eq!(fed(late::MELON), (8, 2. * 0.3 * 2.));
    assert_eq!(fed(late::RAW_BEEF), (9, 3. * 0.3 * 2.));
    assert_eq!(fed(late::STEAK), (14, 8. * 0.8 * 2.));
    assert_eq!(fed(late::COOKED_CHICKEN), (12, 6. * 0.6 * 2.));
    assert_eq!(fed(late::ROTTEN_FLESH), (10, 4. * 0.1 * 2.));
    // The effects come as often as they are to.
    let mut sick = |id: u16, effect: Effect| {
        (0..400)
            .filter(|_| {
                world.player.effects.clear();
                world.player.food.level = 6;
                eaten(&mut world, id);
                world.player.effects.has(effect)
            })
            .count()
    };
    let (chicken, flesh) = (
        sick(late::RAW_CHICKEN, Effect::Hunger),
        sick(late::ROTTEN_FLESH, Effect::Hunger),
    );
    assert!((90..150).contains(&chicken), "{chicken}");
    assert!((290..350).contains(&flesh), "{flesh}");
    assert_eq!(sick(late::SPIDER_EYE, Effect::Poison), 400);
    assert_eq!(sick(late::STEAK, Effect::Hunger), 0);
    assert_eq!(world.player.effects.left(Effect::Poison), None);
    // Cake is a food too: 2 of it, for the hungry and not for the hurt.
    let cake = world.player.feet.floor().as_ivec3() + IVec3::X * 2;
    world.set_block(cake, block::CAKE, 0);
    (world.player.health, world.player.food.level) = (5, 20);
    world.eat_cake(cake);
    assert_eq!(world.terrain.block_state(cake), (block::CAKE, 0));
    world.player.food.level = 10;
    world.eat_cake(cake);
    assert_eq!((world.player.health, world.player.food.level), (5, 12));
    assert_eq!(world.terrain.block_state(cake), (block::CAKE, 1));
    close(world, &dir)
}

#[test]
fn late_meats_feed_wolves() -> Result<()> {
    let _late = Opened::new(Groups::default().with(Group::Meats));
    let (mut world, dir) = floor("wolf-meat", &Rules::default())?;
    let id = placed(&mut world, Species::Wolf);
    let give = |world: &mut LocalWorld, item: u16| {
        let wolf = world.entities.get_mut(&id).expect("there").living_mut();
        (wolf.flags, wolf.owner, wolf.health) = (4, "Steve".into(), 5);
        let mut inventory = Inventory::default();
        inventory.slots[36] = Some(stack(item));
        world.use_on_entity(id, &mut inventory);
        let health = world.entities[&id].living().expect("a wolf").health;
        (health, inventory.slots[36].is_none())
    };
    assert_eq!(give(&mut world, late::STEAK), (13, true));
    assert_eq!(give(&mut world, late::ROTTEN_FLESH), (9, true));
    // Pork as in Beta, and no melon.
    assert_eq!(give(&mut world, 320), (8, true));
    assert_eq!(give(&mut world, late::MELON), (5, false));
    close(world, &dir)
}

#[test]
fn late_milk_is_drunk_where_there_are_effects() -> Result<()> {
    let (mut world, dir) = floor("milk", &Rules::default())?;
    // Looking at the sky, Beta's milk stays in its bucket.
    world.player.pitch = -90.;
    assert_eq!(eaten(&mut world, MILK).slots[36].map(|s| s.id), Some(MILK));
    world.rules.mechanics.late = Groups::default().with(Group::Brewing);
    world.affect_player(Effect::Poison, 500, 0);
    assert_eq!(eaten(&mut world, MILK).slots[36].map(|s| s.id), Some(325));
    assert!(world.player.effects.is_empty());
    // By `mechanics.eating`'s 32 ticks.
    world.rules.mechanics.eating = Eating::Timed;
    world.affect_player(Effect::Speed, 500, 0);
    let inventory = eaten(&mut world, MILK);
    world.player.slots = inventory.slots;
    wait(&mut world, 31);
    assert!(world.player.effects.has(Effect::Speed));
    wait(&mut world, 1);
    assert!(world.player.effects.is_empty());
    assert_eq!(world.player.slots[36].map(|s| s.id), Some(325));
    close(world, &dir)
}

#[test]
fn late_golden_apple_is_by_its_rule() -> Result<()> {
    let (mut world, dir) = floor("golden-apple", &Rules::default())?;
    let mut ate = |golden: Age, hunger: bool| {
        world.rules.mechanics.golden_apple = golden;
        world.rules.mechanics.hunger = hunger;
        world.player.health = 1;
        world.player.food = Default::default();
        world.player.food.level = 5;
        world.player.effects.clear();
        eaten(&mut world, 322);
        let left = world.player.effects.left(Effect::Regeneration);
        (world.player.health, world.player.food.level, left)
    };
    assert_eq!(ate(Age::Classic, false), (20, 5, None));
    assert_eq!(ate(Age::Classic, true), (20, 15, None));
    assert_eq!(ate(Age::Modern, true), (1, 15, Some(600)));
    assert_eq!(ate(Age::Modern, false), (11, 5, Some(600)));
    close(world, &dir)
}

#[test]
fn late_wear_is_release_ones_armour_and_bow() -> Result<()> {
    let (mut world, dir) = floor("wear", &Rules::default())?;
    let armour = |world: &mut LocalWorld, first: u16| {
        for piece in 0..4 {
            world.player.slots[5 + piece] = Some(stack(first + piece as u16));
        }
        world.player.health = 20;
        world.life = Life::default();
    };
    let worn = |world: &LocalWorld| world.player.slots[5].map(|s| s.damage);
    let mut shots = Inventory::default();
    shots.slots[36] = Some(stack(261));
    shots.slots[9] = Some(ItemStack {
        count: 3,
        ..stack(262)
    });
    // Beta 1.7.3's: leather takes as much as diamond, wears by the whole hit, and helps
    // against a fall; its bow lasts for ever.
    crate::registry::set_late_wear(false);
    armour(&mut world, 298);
    assert_eq!(crate::inventory::armor(&world.player.slots), 20);
    world.attack(8);
    assert_eq!((world.player.health, worn(&world)), (19, Some(8)));
    armour(&mut world, 298);
    world.attack_from(None, 10, false, life::Source::Within);
    assert_eq!(world.player.health, 18);
    world.use_item(&mut shots);
    assert_eq!(shots.slots[36].map(|s| s.damage), Some(0));
    assert_eq!(
        [298, 311, 261].map(crate::registry::max_damage),
        [33, 384, 0]
    );
    // Release 1.0's: by its material, a quarter of the hit, and no help within.
    crate::registry::set_late_wear(true);
    world.rules.mechanics.durability = Age::Modern;
    armour(&mut world, 298);
    assert_eq!(crate::inventory::armor(&world.player.slots), 7);
    world.attack(8);
    // 8 * 18 / 25 is 5 and 19 over.
    assert_eq!((world.player.health, worn(&world)), (15, Some(2)));
    armour(&mut world, 310);
    assert_eq!(crate::inventory::armor(&world.player.slots), 20);
    world.attack_from(None, 10, false, life::Source::Within);
    assert_eq!((world.player.health, worn(&world)), (10, Some(0)));
    world.use_item(&mut shots);
    assert_eq!(shots.slots[36].map(|s| s.damage), Some(1));
    // Its last use breaks it.
    shots.slots[36] = Some(ItemStack {
        damage: 384,
        ..stack(261)
    });
    world.use_item(&mut shots);
    assert_eq!(shots.slots[36], None);
    assert_eq!(
        [298, 311, 261].map(crate::registry::max_damage),
        [55, 528, 384]
    );
    crate::registry::set_late_wear(false);
    close(world, &dir)
}

#[test]
fn late_effects_change_how_the_player_moves() -> Result<()> {
    use crate::{
        gameplay::effects::Effects,
        player::{Input, Player, Status, TICK},
    };
    let (mut world, dir) = floor("moving", &Rules::default())?;
    let with = |effect: Option<Effect>| {
        let mut effects = Effects::default();
        if let Some(effect) = effect {
            effects.add(effect, 100, 1);
        }
        Status::of(&effects)
    };
    let start = world.player.feet - DVec3::Z * 5.;
    let run = |status: Status, input: Input, terrain: &Terrain| {
        let mut player = Player::new(start);
        player.status = status;
        let mut top = 0_f64;
        for _ in 0..12 {
            player.advance(TICK, terrain, input, 0.);
            top = top.max(player.feet.y - start.y);
        }
        (player.feet.z - start.z, top, player.air)
    };
    let walk = Input {
        forward: 1.,
        ..Default::default()
    };
    let jump = Input {
        jump: true,
        ..Default::default()
    };
    let far = |effect| run(with(effect), walk, &world.terrain).0;
    let plain = far(None);
    assert_eq!(plain, run(Status::default(), walk, &world.terrain).0);
    // The first tick is in the air: a little less than 1.4 and 0.7 of it.
    let (quick, slow) = (far(Some(Effect::Speed)), far(Some(Effect::Slowness)));
    assert!(
        (1.35..=1.41).contains(&(quick / plain)),
        "{}",
        quick / plain
    );
    assert!((0.69..0.75).contains(&(slow / plain)), "{}", slow / plain);
    let high = |effect| run(with(effect), jump, &world.terrain).1;
    assert!(high(None) < 1.3 && high(Some(Effect::Jump)) > 1.9);
    // Under water nothing is breathed out by who breathes water.
    for (x, y, z) in
        (-1..=1).flat_map(|x| (0..4).flat_map(move |y| (-1..=1).map(move |z| (x, y, z))))
    {
        let at = start.floor().as_ivec3() + IVec3::new(x, y, z);
        world.set_block(at, block::WATER_STILL, 0);
    }
    let still = Input::default();
    assert_eq!(run(with(None), still, &world.terrain).2, 288);
    let breathing = with(Some(Effect::WaterBreathing));
    assert_eq!(run(breathing, still, &world.terrain).2, 300);
    close(world, &dir)
}
