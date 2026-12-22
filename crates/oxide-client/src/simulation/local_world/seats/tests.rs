use super::super::tests::sky_floor;
use super::*;
use crate::world_mobs::{Species, Surroundings, new_mob};

const STONE: ItemStack = ItemStack {
    id: 1,
    count: 1,
    damage: 0,
};

fn stack(id: u16, count: u8) -> ItemStack {
    ItemStack {
        id,
        count,
        damage: 0,
    }
}

struct Party {
    world: LocalWorld,
    /// The floor's middle block, which the host stands on.
    base: IVec3,
    dir: std::path::PathBuf,
}

impl Drop for Party {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl Party {
    fn new(tag: &str) -> Result<Self> {
        let (mut world, base, dir) = sky_floor(&format!("seats-{tag}"), 12, 173)?;
        world.username = "Host".into();
        world.time = 6000;
        // Nothing comes by itself: only the test's own mobs are about.
        world.set_spawn_point(base + IVec3::Y);
        Ok(Self { world, base, dir })
    }

    /// On the floor `x` and `z` from its middle.
    fn at(&self, x: f64, z: f64) -> DVec3 {
        self.base.as_dvec3() + DVec3::new(0.5 + x, 1., 0.5 + z)
    }

    /// A guest already in the world, on the floor.
    fn guest(&mut self, name: &str, x: f64, z: f64) -> i32 {
        let id = self.world.add_player(name, None);
        let feet = self.at(x, z);
        self.world.as_player(id, |w| {
            w.landing = None;
            w.player.feet = feet;
            w.on_ground = true;
        });
        self.world.gather();
        id
    }

    /// Sets a block, telling nobody.
    fn put(&mut self, p: IVec3, id: u8, meta: u8) {
        self.world.blocks(|b| b.set_with_meta(p, id, meta));
    }

    fn mob(&mut self, species: Species, x: f64, z: f64) -> i32 {
        let feet = self.at(x, z);
        let seed = self.world.seed_entity();
        let mob = new_mob(species, feet, seed, &mut self.world);
        self.world.add_entity(mob).expect("loaded")
    }

    fn health(&self, id: i32) -> i16 {
        self.world.someone(id).expect("here").data.health
    }

    fn feet(&self, id: i32) -> DVec3 {
        self.world.someone(id).expect("here").data.feet
    }

    /// Streams until the land round everybody is there.
    fn stream(&mut self) -> Result<()> {
        let deadline = Instant::now() + Duration::from_secs(40);
        loop {
            self.world.stream(Duration::from_millis(20))?;
            self.world.light(Duration::from_millis(20));
            if self.world.stream_wanted.is_empty() {
                return Ok(());
            }
            assert!(Instant::now() < deadline, "never streamed in");
            std::thread::yield_now();
        }
    }
}

#[test]
fn turns_are_borrowed_and_given_back() -> Result<()> {
    let mut p = Party::new("turns")?;
    let (ann, bob) = (p.guest("Ann", 3., 0.), p.guest("Bob", -3., 0.));
    assert!(ann > HOST && bob > ann);
    p.world.cheats.damage = false;
    p.world.cheats.drops = false;
    let w = &mut p.world;
    assert_eq!(w.player_ids().collect::<Vec<_>>(), [HOST, ann, bob]);
    let seen = w.as_player(ann, |w| {
        assert_eq!((w.acting, &*w.username), (ann, "Ann"));
        // The settings of the one at this computer are not the guests', but for the drops.
        assert!(w.cheats.damage && !w.cheats.drops);
        assert_eq!(w.player_ids().collect::<Vec<_>>(), [HOST, ann, bob]);
        w.player.health = 7;
        // As oneself, as somebody else, and as the host, inside one another.
        w.as_player(ann, |w| w.selected = 3);
        w.as_player(bob, |w| {
            w.player.health = 5;
            w.as_player(HOST, |w| {
                assert_eq!((w.acting, &*w.username), (HOST, "Host"));
                assert!(!w.cheats.damage);
                w.player.health = 9;
                w.as_player(ann, |w| {
                    assert_eq!(w.player.health, 7);
                    w.messages.push("four deep");
                });
                // Nobody leaves while a turn is borrowed.
                assert!(w.remove_player(bob).is_none());
            });
            assert_eq!((w.acting, w.player.health), (bob, 5));
        });
        w.messages.clone()
    });
    assert_eq!(seen, Some(vec!["four deep"]));
    assert_eq!((w.acting, &*w.username, w.player.health), (HOST, "Host", 9));
    assert!(!w.cheats.damage);
    assert!(w.as_player(999, |_| ()).is_none() && w.someone(999).is_none());
    assert!(w.remove_player(HOST).is_none());
    assert_eq!((p.health(ann), p.health(bob)), (7, 5));
    let left = p.world.remove_player(ann).expect("a guest");
    assert_eq!(left.health, 7);
    assert_eq!(p.world.player_ids().collect::<Vec<_>>(), [HOST, bob]);
    assert!(p.world.remove_player(ann).is_none());
    Ok(())
}

#[test]
fn what_others_see_of_a_player() -> Result<()> {
    let mut p = Party::new("view")?;
    let ann = p.guest("Ann", 3., 0.);
    p.world.as_player(ann, |w| {
        w.sneaking = true;
        w.player.fire = 20;
        w.selected = 2;
        w.player.slots[38] = Some(stack(267, 1));
    });
    let check = |w: &LocalWorld| {
        let a = w.someone(ann).expect("here");
        assert_eq!((a.name, a.flags(), a.selected), ("Ann", 3, 2));
        assert_eq!(a.held(), Some(stack(267, 1)));
        assert!(!a.waiting && a.vehicle.is_none());
    };
    check(&p.world);
    p.world.as_player(ann, |w| check(w));
    Ok(())
}

#[test]
fn a_newcomer_waits_for_the_land_and_is_set_down() -> Result<()> {
    let mut p = Party::new("join")?;
    // The spawn is out of the loaded land.
    let far = p.base + IVec3::new(400, 1, 0);
    p.world.set_spawn_point(far);
    let ann = p.world.add_player("Ann", None);
    let zombie = p.mob(Species::Zombie, 6., 0.);
    for _ in 0..5 {
        p.world.tick()?;
    }
    let waiting = p.world.someone(ann).expect("here");
    assert!(waiting.waiting && waiting.data.health == 20 && waiting.data.air == 300);
    assert_eq!(waiting.data.feet.x, f64::from(far.x) + 0.5);
    // Neither hurt, moved, hit nor seen meanwhile.
    p.world.guest_moved(ann, DVec3::ZERO, 0., 0., false);
    assert!(!p.world.hit(Target::Player(ann), None, 5, false));
    assert!(p.world.body(Target::Player(ann)).is_none());
    assert_eq!(
        p.world.nearest_player(waiting_at(&p, ann)).map(|n| n.0),
        Some(HOST)
    );
    p.world.entities.remove(&zombie);
    p.stream()?;
    p.world.tick()?;
    let (landed, moved) = p
        .world
        .as_player(ann, |w| (w.landing.is_none(), w.moved.take()))
        .expect("here");
    assert!(landed && !p.world.someone(ann).unwrap().waiting);
    assert_eq!(moved, Some(p.feet(ann)));
    // Clear of the ground, and near the spawn.
    assert!(!p.world.colliding(p.feet(ann)));
    assert!((p.feet(ann) - far.as_dvec3()).length() < 80.);
    // The world's own spawn stays where it is.
    assert_eq!(p.world.spawn, far);
    Ok(())
}

fn waiting_at(p: &Party, id: i32) -> DVec3 {
    p.world.someone(id).expect("here").data.feet
}

#[test]
fn a_returning_guest_is_where_they_left() -> Result<()> {
    let mut p = Party::new("return")?;
    let ann = p.guest("Ann", 3., 2.);
    p.world.as_player(ann, |w| {
        w.player.health = 11;
        w.player.slots[36] = Some(stack(264, 5));
    });
    let kept = p.world.remove_player(ann).expect("a guest");
    p.world.save_guest("0123abCD", &kept)?;
    assert!(p.dir.join("players/0123abCD.dat").is_file());
    let kept = p.world.load_guest("0123abCD")?.expect("saved");
    assert!(p.world.load_guest("ff")?.is_none());
    for bad in ["", "../level", "a/b", "nothex", &"a".repeat(200)] {
        assert!(p.world.load_guest(bad).is_err());
        assert!(p.world.save_guest(bad, &kept).is_err());
    }
    let again = p.world.add_player("Ann", Some(kept));
    assert_ne!(again, ann);
    p.world.tick()?;
    let seen = p.world.someone(again).expect("here");
    assert!(!seen.waiting && seen.data.health == 11);
    assert_eq!(seen.data.slots[36], Some(stack(264, 5)));
    assert!((seen.data.feet - p.at(3., 2.)).length() < 1e-6);
    // One saved in another dimension comes in at the spawn of this one.
    let mut astray = p.world.remove_player(again).expect("a guest");
    astray.dimension = -1;
    astray.feet = DVec3::new(5000., 40., 5000.);
    let again = p.world.add_player("Ann", Some(astray));
    p.world.tick()?;
    let seen = p.world.someone(again).expect("here");
    assert!(!seen.waiting && seen.data.dimension == 0);
    assert!((seen.data.feet - p.at(0., 0.)).length() < 4.);
    assert!(p.world.autosave_guest(again, "77")?);
    assert_eq!(p.world.load_guest("77")?.expect("written").health, 11);
    assert!(!p.world.autosave_guest(HOST, "78")?);
    Ok(())
}

#[test]
fn mobs_go_for_whoever_is_nearest() -> Result<()> {
    let mut p = Party::new("hunt")?;
    p.world.time = 18000;
    let (ann, bob) = (p.guest("Ann", 8., 0.), p.guest("Bob", -9., 0.));
    let zombie = p.mob(Species::Zombie, 5., 0.);
    let target = |p: &Party| p.world.entities[&zombie].living().unwrap().target;
    for _ in 0..200 {
        if p.health(ann) < 20 {
            break;
        }
        p.world.update_entities();
    }
    assert_eq!(target(&p), Some(Target::Player(ann)));
    assert_eq!((p.health(HOST), p.health(bob)), (20, 20));
    let events = p
        .world
        .as_player(ann, |w| std::mem::take(&mut w.player_events));
    assert_eq!(events, Some(vec![PlayerEvent::Hurt]));
    assert!(p.world.as_player(ann, |w| w.knocked.is_some()).unwrap());
    // One who leaves is forgotten, and the next nearest is found.
    p.world.remove_player(ann);
    for _ in 0..100 {
        p.world.update_entities();
        if target(&p) == Some(Target::Player(HOST)) {
            break;
        }
    }
    assert_eq!(target(&p), Some(Target::Player(HOST)));
    // In Creative, nobody is.
    p.world.set_creative(true);
    assert!(p.world.prey(p.at(0., 0.)).is_none());
    // The living before the nearer dead.
    p.world.set_creative(false);
    p.world.player.health = 0;
    assert_eq!(p.world.prey(p.at(0., 0.)).map(|n| n.0), Some(bob));
    assert_eq!(
        p.world.nearest_player(p.at(0., 0.)).map(|n| n.0),
        Some(HOST)
    );
    Ok(())
}

#[test]
fn a_struck_pigman_minds_who_struck_it() -> Result<()> {
    let mut p = Party::new("pigman")?;
    let ann = p.guest("Ann", 5., 0.);
    let struck = p.mob(Species::PigZombie, 6., 1.);
    let other = p.mob(Species::PigZombie, -6., 1.);
    let mut hands = Inventory::default();
    p.world
        .as_player(ann, |w| w.attack_entity(struck, &mut hands));
    for id in [struck, other] {
        let l = p.world.entities[&id].living().unwrap();
        assert_eq!(l.target, Some(Target::Player(ann)));
        assert!(l.anger > 0);
    }
    Ok(())
}

#[test]
fn a_mob_stays_while_anybody_is_near() -> Result<()> {
    let mut p = Party::new("despawn")?;
    let ann = p.guest("Ann", 8., 0.);
    let pig = p.mob(Species::Pig, 6., 0.);
    p.world.player.feet.x -= 400.;
    p.world.gather();
    for _ in 0..5 {
        p.world.update_entities();
    }
    assert!(p.world.entities.contains_key(&pig));
    p.world.as_player(ann, |w| w.player.feet.x += 400.);
    // The loaded land is what it was, so only the distance speaks.
    p.world.guest_centres = vec![chunk_of(p.base)];
    for _ in 0..20 {
        p.world.update_entities();
    }
    assert!(!p.world.entities.contains_key(&pig));
    Ok(())
}

#[test]
fn slimes_hurt_the_one_they_touch() -> Result<()> {
    let mut p = Party::new("slime")?;
    let ann = p.guest("Ann", 8., 0.);
    let slime = p.mob(Species::Slime, 8.3, 0.);
    p.world.entities.get_mut(&slime).unwrap().living_mut().flags = 4;
    p.world.as_player(ann, LocalWorld::update_player);
    assert!(p.health(ann) < 20);
    assert_eq!(p.health(HOST), 20);
    Ok(())
}

#[test]
fn wolves_know_their_own_among_several() -> Result<()> {
    let mut p = Party::new("wolf")?;
    let (ann, bob) = (p.guest("Ann", 9., 0.), p.guest("Bob", -9., 0.));
    let wolf = p.mob(Species::Wolf, 1., 0.);
    let tame = |p: &mut Party, owner: &str| {
        let l = p.world.entities.get_mut(&wolf).unwrap().living_mut();
        l.flags = 4;
        l.owner = owner.into();
        l.health = 20;
        l.target = None;
    };
    tame(&mut p, "Ann");
    // It heads for Ann, past the host it stands beside.
    for _ in 0..60 {
        p.world.update_entities();
    }
    assert!(p.world.entities[&wolf].position.distance(p.at(9., 0.)) < 6.5);
    // Whoever strikes Ann has her wolf after them, a player as well as a mob.
    tame(&mut p, "Ann");
    let mut hands = Inventory::default();
    p.world.as_player(bob, |w| w.attack_entity(ann, &mut hands));
    let target = |p: &Party| p.world.entities[&wolf].living().unwrap().target;
    assert_eq!(target(&p), Some(Target::Player(bob)));
    // And whoever Ann strikes, but not Ann herself when she strikes the wolf.
    tame(&mut p, "Ann");
    p.world
        .as_player(ann, |w| w.attack_entity(HOST, &mut hands));
    assert_eq!(target(&p), Some(Target::Player(HOST)));
    tame(&mut p, "Ann");
    p.world
        .as_player(ann, |w| w.attack_entity(wolf, &mut hands));
    assert_eq!(target(&p), None);
    // Its owner gone, it sits.
    tame(&mut p, "Ann");
    p.world.remove_player(ann);
    for _ in 0..5 {
        p.world.update_entities();
    }
    assert_eq!(p.world.entities[&wolf].living().unwrap().flags & 1, 1);
    Ok(())
}

#[test]
fn players_strike_each_other() -> Result<()> {
    let mut p = Party::new("pvp")?;
    let (ann, bob) = (p.guest("Ann", 2., 0.), p.guest("Bob", 4., 0.));
    // Peaceful holds back monsters, not players.
    p.world.difficulty = 0;
    let mut hands = Inventory::default();
    hands.slots[36] = Some(stack(267, 1));
    p.world.as_player(ann, |w| w.attack_entity(bob, &mut hands));
    assert_eq!((p.health(bob), p.health(ann)), (12, 20));
    assert_eq!(hands.slots[36].map(|s| s.damage), Some(1));
    let knocked = p.world.as_player(bob, |w| w.knocked).unwrap();
    assert!(knocked.is_some_and(|v| v.x > 0.3 && v.y > 0.3));
    // Within the invulnerability the same hit does nothing more.
    p.world.as_player(ann, |w| w.attack_entity(bob, &mut hands));
    assert_eq!(p.health(bob), 12);
    // Armour takes its share and wears.
    let mut bare = Inventory::default();
    bare.slots[36] = Some(stack(267, 1));
    for (slot, id) in [(5, 310), (6, 311), (7, 312), (8, 313)] {
        p.world.player.slots[slot] = Some(stack(id, 1));
    }
    p.world.as_player(bob, |w| w.attack_entity(HOST, &mut bare));
    let host = p.world.someone(HOST).unwrap().data;
    assert!(host.health > 15 && host.health < 20);
    assert_eq!(host.slots[6].map(|s| s.damage), Some(8));
    // The dead strike nobody, and nobody strikes himself.
    p.world.as_player(ann, |w| w.player.health = 0);
    p.world.as_player(bob, |w| w.life.hearts = 0);
    p.world.as_player(ann, |w| w.attack_entity(bob, &mut hands));
    p.world.as_player(bob, |w| w.attack_entity(bob, &mut hands));
    assert_eq!(p.health(bob), 12);
    // The killed drop what they carry, once.
    p.world.as_player(bob, |w| {
        w.player.health = 1;
        w.player.slots[40] = Some(stack(264, 3));
    });
    p.world.attack_entity(bob, &mut bare);
    assert!(p.health(bob) <= 0);
    let events = p.world.as_player(bob, |w| w.player_events.clone()).unwrap();
    assert_eq!(events.last(), Some(&PlayerEvent::Died));
    let dropped =
        p.world.entities.values().filter(
            |e| matches!(e.kind, Kind::Item { stack: s, .. } if s.id == 264 && s.count == 3),
        );
    assert_eq!(dropped.count(), 1);
    // Creative guards everybody.
    p.world.set_creative(true);
    p.world.life.hearts = 0;
    let before = p.health(HOST);
    assert!(!p.world.attack(5));
    assert_eq!(p.health(HOST), before);
    Ok(())
}

#[test]
fn an_arrow_spares_only_who_shot_it() -> Result<()> {
    let mut p = Party::new("arrow")?;
    p.world.difficulty = 1;
    let (ann, bob) = (p.guest("Ann", 2., 0.), p.guest("Bob", 6., 0.));
    p.world.as_player(ann, |w| {
        // Towards Bob, at positive x.
        w.player.yaw = -90.;
        let mut hands = Inventory::default();
        hands.slots[36] = Some(stack(261, 1));
        hands.slots[37] = Some(stack(262, 1));
        w.use_item(&mut hands);
        assert!(hands.slots[37].is_none());
    });
    let arrow = *p.world.entities.keys().last().unwrap();
    for _ in 0..12 {
        p.world.update_entities();
    }
    assert!(!p.world.entities.contains_key(&arrow));
    assert_eq!((p.health(ann), p.health(HOST)), (20, 20));
    // Four, whatever the difficulty makes of a skeleton's.
    assert_eq!(p.health(bob), 16);
    Ok(())
}

#[test]
fn blasts_and_bolts_reach_everybody() -> Result<()> {
    let mut p = Party::new("blast")?;
    let (ann, bob) = (p.guest("Ann", 3., 0.), p.guest("Bob", 11., 11.));
    let at = p.at(1.5, 0.) + DVec3::Y;
    p.world.explode(at, 3., None, false);
    assert!(p.health(HOST) < 20 && p.health(ann) < 20);
    assert_eq!(p.health(bob), 20);
    assert!(p.world.push.x < 0.);
    let push = p.world.as_player(ann, |w| w.push).unwrap();
    assert!(push.x > 0.);
    p.world.strike_entities(p.at(11., 11.));
    assert_eq!(p.health(bob), 15);
    assert!(p.world.someone(bob).unwrap().data.fire > 0);
    assert!(p.world.someone(ann).unwrap().data.fire <= 0);
    Ok(())
}

#[test]
fn whoever_touches_an_item_has_it() -> Result<()> {
    let mut p = Party::new("pickup")?;
    let (ann, _) = (p.guest("Ann", 4., 0.), p.guest("Bob", -8., 0.));
    let at = p.at(4., 0.) + DVec3::Y * 0.2;
    let item = p.world.new_item(at, STONE, Some(DVec3::ZERO), 0).unwrap();
    p.world.update_entities();
    assert!(p.world.gone.contains(&(item, Some(ann))));
    let ann = p.world.someone(ann).unwrap().data;
    assert_eq!(ann.slots[36], Some(STONE));
    assert!(p.world.player.slots.iter().all(Option::is_none));
    let held: usize = (p.world.players())
        .map(|p| p.data.slots.iter().flatten().count())
        .sum();
    assert_eq!(held, 1);
    Ok(())
}

fn bed(p: &mut Party, x: i32, z: i32) -> IVec3 {
    let foot = p.base + IVec3::new(x, 1, z);
    p.put(foot + bed_step(0), block::BED, 8);
    p.put(foot, block::BED, 0);
    foot + bed_step(0)
}

#[test]
fn a_bed_holds_one_and_the_night_waits_for_all() -> Result<()> {
    let mut p = Party::new("beds")?;
    p.world.difficulty = 0;
    let (ann, bob) = (p.guest("Ann", 1., 1.), p.guest("Bob", 1., 3.));
    let (first, second, third) = (bed(&mut p, 0, 1), bed(&mut p, 2, 1), bed(&mut p, 0, 3));
    p.world.time = 18000;
    p.world.sky_subtracted = 11;
    p.world.as_player(ann, |w| w.use_bed(first));
    let seen = p.world.someone(ann).unwrap();
    assert!(seen.data.sleeping && seen.bed == Some(first));
    // Bob may neither share it nor have her out of it.
    p.world.as_player(bob, |w| w.use_bed(first));
    let said = p.world.as_player(bob, |w| std::mem::take(&mut w.messages));
    assert_eq!(said, Some(vec!["This bed is occupied"]));
    assert!(p.world.someone(ann).unwrap().data.sleeping);
    assert!(!p.world.someone(bob).unwrap().data.sleeping);
    assert_eq!(p.world.terrain.block_state(first).1 & 4, 4);
    p.world.as_player(bob, |w| w.use_bed(second));
    // With the host up, the night goes on.
    for _ in 0..120 {
        p.world.tick()?;
    }
    assert!(p.world.time < 24000);
    assert!(p.world.someone(ann).unwrap().data.sleeping);
    p.world.player.feet = p.at(1., 3.);
    p.world.use_bed(third);
    assert!(p.world.player.sleeping);
    for _ in 0..90 {
        p.world.tick()?;
    }
    assert!(
        p.world.time < 24000,
        "the last to bed sleeps as long as any"
    );
    for _ in 0..15 {
        p.world.tick()?;
    }
    assert!((24000..24100).contains(&p.world.time));
    for (id, bed) in [(HOST, third), (ann, first), (bob, second)] {
        let who = p.world.someone(id).unwrap().data;
        assert!(!who.sleeping);
        assert_eq!(who.spawn_bed, Some(bed));
        assert_eq!(p.world.terrain.block_state(bed).1 & 4, 0);
    }
    // The dead are not waited for, and with nobody asleep no night passes.
    assert!(!p.world.everybody_asleep());
    p.world.as_player(ann, |w| {
        (w.player.sleeping, w.player.sleep_timer) = (true, 100);
    });
    assert!(!p.world.everybody_asleep());
    p.world.player.health = 0;
    p.world.as_player(bob, |w| w.player.health = 0);
    assert!(p.world.everybody_asleep());
    // One who leaves asleep leaves the bed free.
    p.world.player.health = 20;
    p.put(first, block::BED, 8 | 4);
    let left = p.world.remove_player(ann).expect("a guest");
    assert!(!left.sleeping);
    assert_eq!(p.world.terrain.block_state(first).1 & 4, 0);
    Ok(())
}

#[test]
fn a_chest_two_look_into_loses_nothing() -> Result<()> {
    let mut p = Party::new("chest")?;
    let ann = p.guest("Ann", 2., 0.);
    let chest = p.base + IVec3::new(1, 1, 1);
    p.put(chest, block::CHEST, 0);
    if let Some(tile) = p.world.tile(chest) {
        tile.items_mut()[0] = Some(stack(264, 10));
    }
    let (mut mine, mut hers) = (Inventory::default(), Inventory::default());
    p.world.open_chest(chest, &mut mine);
    p.world.as_player(ann, |w| w.open_chest(chest, &mut hers));
    let take = |inventory: &mut Inventory| {
        inventory.click(0, 0, false);
        while let Some(action) = inventory.window.as_ref().and_then(|w| w.pending) {
            let id = inventory.window.as_ref().unwrap().id;
            inventory.transaction(id, action, true);
        }
    };
    // Both see ten diamonds, and both go for them.
    assert_eq!(hers.window.as_ref().unwrap().slots[0], Some(stack(264, 10)));
    p.world.as_player(ann, |w| w.click_window(&mut hers, take));
    p.world.click_window(&mut mine, take);
    assert_eq!(hers.cursor, Some(stack(264, 10)));
    assert_eq!(mine.cursor, None);
    // Hers put back in another slot, both see them there.
    p.world.as_player(ann, |w| {
        w.click_window(&mut hers, |inventory| {
            inventory.click(4, 0, false);
            let w = inventory.window.as_ref().unwrap();
            let (id, action) = (w.id, w.pending.unwrap());
            inventory.transaction(id, action, true);
        });
    });
    p.world.show_window(&mut mine);
    assert_eq!(mine.window.as_ref().unwrap().slots[4], Some(stack(264, 10)));
    let held = p
        .world
        .tile(chest)
        .unwrap()
        .items()
        .iter()
        .flatten()
        .count();
    assert_eq!(held, 1);
    // Broken by one, it closes for the other.
    p.world.set_block(chest, block::AIR, 0);
    p.world.update_entities();
    assert!(p.world.must_close);
    assert!(p.world.as_player(ann, |w| w.must_close).unwrap());
    Ok(())
}

#[test]
fn a_boat_carries_the_guest_who_steers_it() -> Result<()> {
    let mut p = Party::new("boat")?;
    let (ann, bob) = (p.guest("Ann", 2., 0.), p.guest("Bob", 5., 5.));
    let seed = p.world.seed_entity();
    let boat = p
        .world
        .add_entity(Entity::boat(p.at(3., 0.), seed))
        .unwrap();
    let mut hands = Inventory::default();
    p.world
        .as_player(ann, |w| w.use_on_entity(boat, &mut hands));
    assert_eq!(p.world.someone(ann).unwrap().vehicle, Some(boat));
    assert_eq!(p.world.someone(ann).unwrap().flags(), 4);
    // Taken: neither Bob nor the host gets on.
    p.world
        .as_player(bob, |w| w.use_on_entity(boat, &mut hands));
    p.world.use_on_entity(boat, &mut hands);
    assert!(p.world.vehicle.is_none());
    assert!(p.world.someone(bob).unwrap().vehicle.is_none());
    assert_eq!(p.world.entities[&boat].rider, Some(Target::Player(ann)));
    let start = p.world.entities[&boat].position;
    // However hard a client pulls, it steers no faster than one can.
    p.world.guest_steered(ann, DVec3::new(0., 50., 1e9));
    assert!(p.world.as_player(ann, |w| w.riding_input.length()).unwrap() <= STEERING);
    p.world
        .guest_steered(ann, DVec3::new(f64::NAN, 0., f64::INFINITY));
    assert_eq!(
        p.world.as_player(ann, |w| w.riding_input),
        Some(DVec3::ZERO)
    );
    p.world.guest_steered(ann, DVec3::new(0., 0., 0.2));
    for _ in 0..20 {
        // Positions sent while riding are nothing to the world.
        p.world.guest_moved(ann, DVec3::ZERO, 10., 0., false);
        p.world.update_entities();
    }
    let boat_at = p.world.entities[&boat].position;
    assert!(boat_at.z > start.z + 0.2);
    assert!((p.feet(ann) - boat_at).length() < 1.5);
    assert_eq!(p.world.someone(ann).unwrap().data.yaw, 10.);
    // Leaving, she gets off, and the boat is free.
    p.world.remove_player(ann);
    assert!(p.world.entities[&boat].rider.is_none());
    p.world.use_on_entity(boat, &mut hands);
    assert_eq!(p.world.vehicle, Some(boat));
    // A minecart is as faithful.
    let rail = p.base + IVec3::new(5, 1, 6);
    p.put(rail, block::RAIL, 0);
    assert!(p.world.place_minecart(rail, 328));
    let cart = *p.world.entities.keys().last().unwrap();
    p.world
        .as_player(bob, |w| w.use_on_entity(cart, &mut hands));
    p.world.use_on_entity(cart, &mut hands);
    assert_eq!(p.world.vehicle, Some(boat));
    assert_eq!(p.world.someone(bob).unwrap().vehicle, Some(cart));
    // Broken under him, it lets him go.
    let mut broken = p.world.entities.remove(&cart).unwrap();
    p.world.hurt_vehicle(cart, &mut broken, 10);
    p.world.entities.insert(cart, broken);
    assert!(p.world.someone(bob).unwrap().vehicle.is_none());
    Ok(())
}

#[test]
fn each_angler_has_a_hook() -> Result<()> {
    let mut p = Party::new("hooks")?;
    let ann = p.guest("Ann", 4., 0.);
    let mut rod = Inventory::default();
    rod.slots[36] = Some(stack(346, 1));
    p.world.player.slots = rod.slots;
    p.world.use_rod(&mut rod);
    p.world.as_player(ann, |w| {
        w.player.slots = rod.slots;
        w.use_rod(&mut rod);
    });
    let mine = p.world.hook.expect("cast");
    let hers = p.world.someone(ann).unwrap().hook.expect("cast");
    assert_ne!(mine, hers);
    for _ in 0..5 {
        p.world.update_entities();
    }
    assert!(p.world.entities.contains_key(&mine) && p.world.entities.contains_key(&hers));
    // Hers goes with her rod and leaves the host's.
    p.world.as_player(ann, |w| w.player.slots[36] = None);
    p.world.update_entities();
    assert!(p.world.entities.contains_key(&mine) && !p.world.entities.contains_key(&hers));
    assert!(p.world.someone(ann).unwrap().hook.is_none());
    p.world.as_player(ann, |w| {
        w.player.slots = rod.slots;
        w.use_rod(&mut rod);
    });
    let hers = p.world.someone(ann).unwrap().hook.expect("cast");
    p.world.remove_player(ann);
    p.world.update_entities();
    assert!(!p.world.entities.contains_key(&hers));
    assert_eq!(p.world.hook, Some(mine));
    Ok(())
}

#[test]
fn blocks_mind_every_player() -> Result<()> {
    let mut p = Party::new("blocks")?;
    let ann = p.guest("Ann", 6., 0.);
    // A plate under Ann alone.
    let plate = p.base + IVec3::new(6, 1, 0);
    p.put(plate, block::STONE_PRESSURE_PLATE, 0);
    p.world.update_entities();
    assert_eq!(p.world.terrain.block_state(plate).1, 1);
    p.world.set_block(plate, block::AIR, 0);
    // No block goes where she stands, though the host places it, and one goes beside her.
    let mut hands = Inventory::default();
    hands.slots[36] = Some(stack(4, 5));
    let on = |x: i32| BlockHit {
        pos: IVec3::new(p.base.x + x, p.base.y, p.base.z),
        face: 1,
        ..crate::targeting::trace(
            &p.world.terrain,
            p.at(f64::from(x), 0.) + DVec3::Y,
            p.at(f64::from(x), 0.) - DVec3::Y,
            false,
        )
        .expect("the floor")
    };
    let (under, beside) = (on(6), on(8));
    p.world.place(under, &mut hands);
    assert_eq!(hands.slots[36], Some(stack(4, 5)));
    p.world.place(beside, &mut hands);
    assert_eq!(hands.slots[36], Some(stack(4, 4)));
    // A piston pushes her along, and tells her how far.
    let before = p.feet(ann);
    let piston = Piston {
        block: block::STONE,
        meta: 0,
        facing: 5,
        extending: true,
        source: false,
        progress: 0.,
        last: 0.,
    };
    p.world.push_entities_with_piston(plate, &piston, 0.5, 0.5);
    let shove = p.world.as_player(ann, |w| w.shove).unwrap();
    assert!(shove.x > 0.1);
    assert_eq!(p.feet(ann), before + shove);
    assert_eq!(p.world.shove, DVec3::ZERO);
    // Smoke shows near anybody.
    p.world.particles.clear();
    p.world.as_player(ann, |w| w.player.feet.x += 100.);
    let smoke = crate::ambient_particles::Spawned::Smoke;
    let (near, far) = (p.feet(ann), p.at(50., 0.));
    LocalWorld::particle(&mut p.world, smoke, near, DVec3::ZERO);
    LocalWorld::particle(&mut p.world, smoke, far, DVec3::ZERO);
    assert_eq!(p.world.particles.len(), 1);
    Ok(())
}

#[test]
fn a_spawner_works_for_a_guest() -> Result<()> {
    let mut p = Party::new("spawner")?;
    let ann = p.guest("Ann", 10., 0.);
    let cage = p.base + IVec3::new(10, 1, 4);
    p.world.set_block(cage, block::SPAWNER, 0);
    let turned = |p: &Party| match p.world.tiles.get(&tile_key(cage)) {
        Some(Tile::Spawner(s)) => s.yaw,
        _ => 0.,
    };
    p.world.player.feet.x -= 60.;
    p.world.tick_tiles();
    assert!(turned(&p) > 0.);
    p.world.remove_player(ann);
    let before = turned(&p);
    p.world.tick_tiles();
    assert_eq!(turned(&p), before);
    Ok(())
}

#[test]
fn monsters_keep_from_every_player() -> Result<()> {
    let mut p = Party::new("spawning")?;
    let ann = p.guest("Ann", 0., 0.);
    p.world.as_player(ann, |w| w.player.feet.x += 90.);
    p.world.time = 18000;
    p.world.sky_subtracted = 11;
    p.world.gather();
    for _ in 0..300 {
        p.world.spawn_mobs();
        // None within 24 blocks of either.
        for e in p.world.entities.values() {
            for player in p.world.players() {
                assert!(player.eyes().distance(e.position) >= 23.9);
            }
        }
        if p.world.entities.len() > 40 {
            break;
        }
    }
    assert!(!p.world.entities.is_empty());
    Ok(())
}

#[test]
fn falls_and_breath_are_worked_out_for_a_guest() -> Result<()> {
    let mut p = Party::new("falls")?;
    p.world.difficulty = 2;
    let ann = p.guest("Ann", 4., 0.);
    let floor = p.at(4., 0.);
    let fall = |p: &mut Party, from: f64| {
        p.world.as_player(ann, |w| {
            w.player.health = 20;
            w.life.hearts = 0;
            w.player.feet = floor + DVec3::Y * from;
            w.player.fall_distance = 0.;
        });
        let mut y = from;
        while y > 0. {
            y = (y - 0.7).max(0.);
            p.world
                .guest_moved(ann, floor + DVec3::Y * y, 0., 0., y == 0.);
        }
        p.world.update_entities();
        20 - p.health(ann)
    };
    assert_eq!(fall(&mut p, 3.), 0);
    // The step that ends on the ground is not counted, nor is it by Beta.
    assert_eq!(fall(&mut p, 4.), 1);
    assert_eq!(fall(&mut p, 10.), 7);
    assert_eq!(p.health(HOST), 20);
    // Saying nothing of the ground until later is no way out of it.
    p.world.as_player(ann, |w| {
        (w.player.health, w.life.hearts) = (20, 0);
        w.player.feet = floor + DVec3::Y * 8.;
    });
    p.world.guest_moved(ann, floor, 0., 0., false);
    p.world.guest_moved(ann, floor, 0., 0., true);
    p.world.update_entities();
    assert_eq!(p.health(ann), 15);
    // Into water, or down a ladder, nothing is hurt.
    let pool = p.base + IVec3::new(4, 1, 0);
    for y in 0..3 {
        p.put(pool + IVec3::Y * y, block::WATER_STILL, 0);
    }
    assert_eq!(fall(&mut p, 12.), 0);
    // Under it, the breath lasts 300 ticks and then hurts by 2 each second, however often
    // the client says it is there.
    p.world.as_player(ann, |w| {
        (w.player.health, w.life.hearts, w.player.air) = (20, 0, 300);
        w.player.feet = floor;
    });
    for tick in 0..340 {
        for _ in 0..3 {
            p.world.guest_moved(ann, floor, 0., 0., true);
        }
        p.world.update_entities();
        let lost = 20 - p.health(ann);
        assert_eq!(
            lost,
            if tick < 319 {
                0
            } else if tick < 339 {
                2
            } else {
                4
            }
        );
    }
    for y in 0..3 {
        p.put(pool + IVec3::Y * y, 0, 0);
    }
    p.world.update_entities();
    assert_eq!(p.world.someone(ann).unwrap().data.air, 300);
    for y in 0..8 {
        p.put(pool + IVec3::Y * y, block::LADDER, 5);
    }
    assert_eq!(fall(&mut p, 7.), 0);
    // Nonsense moves nobody.
    let before = p.feet(ann);
    for bad in [
        DVec3::splat(f64::NAN),
        DVec3::new(f64::INFINITY, 0., 0.),
        DVec3::new(1e30, 0., 0.),
    ] {
        p.world.guest_moved(ann, bad, f32::NAN, 0., false);
    }
    assert_eq!(p.feet(ann), before);
    assert!(p.world.someone(ann).unwrap().data.yaw.is_finite());
    // The host's own movement code finds the host's.
    p.world.guest_moved(HOST, DVec3::ZERO, 0., 0., true);
    assert_ne!(p.feet(HOST), DVec3::ZERO);
    Ok(())
}

#[test]
fn a_guest_respawns_and_the_world_goes_on() -> Result<()> {
    let mut p = Party::new("respawn")?;
    p.world.difficulty = 0;
    let ann = p.guest("Ann", 8., 0.);
    let bed = bed(&mut p, -6, -6);
    p.world.as_player(ann, |w| {
        w.player.spawn_bed = Some(bed);
        w.player.slots[36] = Some(STONE);
        // The living have no need of it.
        w.respawn().unwrap();
        assert!(w.landing.is_none());
        w.attack_unstoppably(None, 100);
        assert!(w.player.health <= 0);
        w.respawn().unwrap();
        assert!(w.landing.is_some() && w.player.slots[36].is_none());
    });
    assert!(p.world.building().is_none());
    p.world.tick()?;
    let seen = p.world.someone(ann).unwrap();
    assert!(!seen.waiting && seen.data.health == 20 && seen.data.spawn_bed == Some(bed));
    assert!((seen.data.feet - bed.as_dvec3()).length() < 3.);
    assert!(p.world.as_player(ann, |w| w.moved.is_some()).unwrap());
    // Without the bed, at the spawn, and told so.
    p.world.set_block(bed, block::AIR, 0);
    p.world.as_player(ann, |w| {
        w.attack_unstoppably(None, 100);
        w.respawn().unwrap();
        w.messages.clear();
    });
    p.world.tick()?;
    let said = p.world.as_player(ann, |w| std::mem::take(&mut w.messages));
    assert_eq!(said, Some(vec!["Your home bed was missing or obstructed"]));
    assert!((p.feet(ann) - p.at(0., 0.)).length() < 4.);
    assert!(p.world.someone(ann).unwrap().data.spawn_bed.is_none());
    Ok(())
}

#[test]
fn everybody_travels_with_the_host_alone() -> Result<()> {
    let mut p = Party::new("travel")?;
    p.world.difficulty = 0;
    let (ann, bob) = (p.guest("Ann", 6., 0.), p.guest("Bob", -6., 0.));
    // Ann's portal takes nobody anywhere, and says so once.
    let portal = p.base + IVec3::new(6, 1, 0);
    for y in 0..2 {
        p.put(portal + IVec3::Y * y, block::PORTAL, 0);
    }
    for _ in 0..120 {
        p.world.update_entities();
    }
    assert!(!p.world.travelling && p.world.travels == 0);
    let said = p.world.as_player(ann, |w| std::mem::take(&mut w.messages));
    assert_eq!(
        said,
        Some(vec!["Only the host's portal trips take everyone along"])
    );
    // The host's takes everybody, off what they ride.
    let seed = p.world.seed_entity();
    let boat = p
        .world
        .add_entity(Entity::boat(p.at(-6., 2.), seed))
        .unwrap();
    let mut hands = Inventory::default();
    p.world
        .as_player(bob, |w| w.use_on_entity(boat, &mut hands));
    p.world.travelling = true;
    p.world.tick()?;
    assert_eq!((p.world.travels, p.world.player.dimension), (1, -1));
    for id in [ann, bob] {
        let seen = p.world.someone(id).unwrap();
        assert!(seen.waiting && seen.vehicle.is_none() && seen.data.dimension == -1);
    }
    let deadline = Instant::now() + Duration::from_secs(40);
    while p.world.building().is_some() {
        assert!(Instant::now() < deadline, "the Nether was never built");
        p.world.build_some(Duration::from_millis(50))?;
    }
    p.world.tick()?;
    for id in [ann, bob] {
        let seen = p.world.someone(id).unwrap();
        assert!(!seen.waiting && seen.data.health == 20);
        assert!((seen.data.feet - p.world.player.feet).length() < 2.5);
        assert!(p.world.as_player(id, |w| w.moved.take().is_some()).unwrap());
    }
    // Who dies in the Nether comes back beside the host.
    p.world.as_player(ann, |w| {
        w.attack_unstoppably(None, 100);
        w.respawn().unwrap();
    });
    assert!(p.world.building().is_none());
    p.world.tick()?;
    let seen = p.world.someone(ann).unwrap();
    assert!(!seen.waiting && seen.data.dimension == -1 && seen.data.health == 20);
    assert!((seen.data.feet - p.world.player.feet).length() < 2.5);
    // The file keeps where they were.
    let left = p.world.remove_player(ann).unwrap();
    assert_eq!(left.dimension, -1);
    Ok(())
}

#[test]
fn land_is_kept_round_everybody() -> Result<()> {
    let mut p = Party::new("stream")?;
    p.world.set_view(TICKED, TICKED + 2);
    p.stream()?;
    let alone: Vec<ChunkKey> = p.world.terrain.chunks.keys().copied().collect();
    let ann = p.guest("Ann", 0., 0.);
    p.world.as_player(ann, |w| w.player.feet.x += 40. * 16.);
    p.stream()?;
    let centre = current_chunk(p.feet(ann));
    for dx in -GUEST_VIEW..=GUEST_VIEW {
        for dz in -GUEST_VIEW..=GUEST_VIEW {
            let key = (centre.0 + dx, centre.1 + dz);
            assert!(p.world.terrain.chunks.contains_key(&key));
        }
    }
    assert!(alone.iter().all(|k| p.world.terrain.chunks.contains_key(k)));
    // Entities there live, as those round the host do.
    let pig = new_mob(Species::Pig, p.feet(ann) + DVec3::Y * 20., 1, &mut p.world);
    let pig = p.world.add_entity(pig).expect("loaded");
    let before = p.world.entities[&pig].position;
    for _ in 0..5 {
        p.world.update_entities();
    }
    assert!(p.world.entities[&pig].position.y < before.y);
    // She leaves, and the land goes.
    p.world.remove_player(ann);
    let deadline = Instant::now() + Duration::from_secs(40);
    while p.world.terrain.chunks.contains_key(&centre) {
        assert!(Instant::now() < deadline, "the land stayed");
        p.world.stream(Duration::from_millis(20))?;
        std::thread::yield_now();
    }
    assert!(!p.world.entities.contains_key(&pig));
    Ok(())
}

/// Clicks a slot of the open window as its player's client does, and has it accepted.
fn press(inventory: &mut Inventory, slot: i16) {
    inventory.click(slot, 0, false);
    let id = inventory.window.as_ref().unwrap().id;
    while let Some(action) = inventory.window.as_ref().and_then(|w| w.pending) {
        inventory.transaction(id, action, true);
    }
}

#[test]
fn closing_an_old_view_of_a_chest_puts_nothing_back() -> Result<()> {
    let mut p = Party::new("close")?;
    let ann = p.guest("Ann", 2., 0.);
    let chest = p.base + IVec3::new(1, 1, 1);
    p.put(chest, block::CHEST, 0);
    p.world.tile(chest).unwrap().items_mut()[0] = Some(stack(264, 10));
    let (mut mine, mut hers) = (Inventory::default(), Inventory::default());
    p.world.open_chest(chest, &mut mine);
    p.world.as_player(ann, |w| w.open_chest(chest, &mut hers));
    p.world.click_window(&mut mine, |i| press(i, 0));
    assert_eq!(mine.cursor, Some(stack(264, 10)));
    // She was not shown it go, and closes the chest.
    p.world.as_player(ann, |w| w.close_window(&hers));
    assert_eq!(p.world.tile(chest).unwrap().items()[0], None);
    Ok(())
}

#[test]
fn nothing_is_taken_from_a_container_that_is_gone() -> Result<()> {
    let mut p = Party::new("gone")?;
    let ann = p.guest("Ann", 2., 0.);
    let chest = p.base + IVec3::new(1, 1, 1);
    let beside = chest + IVec3::X;
    for (at, id) in [(chest, 264), (beside, 266)] {
        p.put(at, block::CHEST, 0);
        p.world.tile(at).unwrap().items_mut()[0] = Some(stack(id, 10));
    }
    let mut hers = Inventory::default();
    p.world.as_player(ann, |w| w.open_chest(chest, &mut hers));
    // Half the chest is broken before she is told: the diamonds lie on the floor, and the
    // gold is still in the other half, once.
    p.world.set_block(chest, block::AIR, 0);
    p.world
        .as_player(ann, |w| w.click_window(&mut hers, |i| press(i, 0)));
    assert_eq!(hers.cursor, None);
    let left = p.world.tile(beside).unwrap().items().to_vec();
    assert_eq!(left[0], Some(stack(266, 10)));
    assert_eq!(left.iter().flatten().count(), 1);
    p.world
        .as_player(ann, |w| w.click_window(&mut hers, |i| press(i, 27)));
    assert_eq!(hers.cursor, Some(stack(266, 10)));
    let mut left = p.world.tile(beside).unwrap().items().iter().flatten();
    assert!(left.next().is_none());
    // So it is with a chest cart broken under her hands.
    let seed = p.world.seed_entity();
    let rail = p.base + IVec3::new(2, 1, 2);
    let cart = p.world.add_entity(Entity::minecart(rail, 1, seed)).unwrap();
    if let Kind::Minecart(m) = &mut p.world.entities.get_mut(&cart).unwrap().kind {
        m.cargo[0] = Some(stack(264, 10));
    }
    let mut hers = Inventory::default();
    p.world.as_player(ann, |w| w.use_on_entity(cart, &mut hers));
    let mut fists = Inventory::default();
    for _ in 0..5 {
        p.world.attack_entity(cart, &mut fists);
    }
    assert!(p.world.entities[&cart].dead);
    p.world
        .as_player(ann, |w| w.click_window(&mut hers, |i| press(i, 0)));
    assert_eq!(hers.cursor, None);
    Ok(())
}

#[test]
fn an_angry_wolf_passes_over_the_dead() -> Result<()> {
    let mut p = Party::new("corpse")?;
    p.world.difficulty = 2;
    let ann = p.guest("Ann", 2., 0.);
    let wolf = p.mob(Species::Wolf, 4., 0.);
    p.world.entities.get_mut(&wolf).unwrap().living_mut().flags |= 2;
    p.world.as_player(ann, |w| w.attack_unstoppably(None, 100));
    for _ in 0..200 {
        p.world.update_entities();
    }
    assert!(p.health(HOST) < 20);
    Ok(())
}

#[test]
fn a_guest_moving_absurdly_far_is_only_killed() -> Result<()> {
    let mut p = Party::new("far")?;
    p.world.difficulty = 2;
    let ann = p.guest("Ann", 2., 0.);
    let floor = p.feet(ann);
    let before = p.feet(ann);
    p.world
        .guest_moved(ann, floor + DVec3::Y * 1e300, 0., 0., false);
    assert_eq!(p.feet(ann), before);
    for _ in 0..200 {
        p.world
            .guest_moved(ann, floor + DVec3::Y * 3e7, 0., 0., false);
        p.world.guest_moved(ann, floor, 0., 0., false);
    }
    p.world.guest_moved(ann, floor, 0., 0., true);
    p.world.update_entities();
    assert!(p.health(ann) <= 0);
    Ok(())
}

#[test]
fn a_guest_nobody_listens_to_hoards_no_news() -> Result<()> {
    let mut p = Party::new("news")?;
    let ann = p.guest("Ann", 2., 0.);
    let bed = bed(&mut p, -6, -6);
    for _ in 0..1000 {
        p.world.as_player(ann, |w| {
            w.use_bed(bed);
            w.player_events.push(PlayerEvent::Hurt);
        });
        p.world.gather();
    }
    let seen = p
        .world
        .as_player(ann, |w| (w.messages.len(), w.player_events.len()))
        .unwrap();
    assert!(seen.0 <= 128 && seen.1 <= 128, "{seen:?}");
    Ok(())
}

#[test]
fn a_saddled_pig_is_left_with_its_rider() -> Result<()> {
    let mut p = Party::new("pig")?;
    let (ann, bob) = (p.guest("Ann", 2., 0.), p.guest("Bob", 4., 0.));
    let pig = p.mob(Species::Pig, 3., 0.);
    p.world.entities.get_mut(&pig).unwrap().living_mut().flags |= 1;
    let mut hands = Inventory::default();
    p.world.as_player(ann, |w| w.use_on_entity(pig, &mut hands));
    // Nobody else takes it from her, nor gets her off it.
    p.world.as_player(bob, |w| w.use_on_entity(pig, &mut hands));
    p.world.use_on_entity(pig, &mut hands);
    p.world.update_entities();
    let vehicles = |p: &Party| p.world.players().map(|p| p.vehicle).collect::<Vec<_>>();
    assert_eq!(vehicles(&p), [None, Some(pig), None]);
    // Killed under her, it takes nobody with it.
    p.world.cheats.instant_kill = true;
    p.world.attack_entity(pig, &mut hands);
    for _ in 0..30 {
        p.world.update_entities();
    }
    assert!(!p.world.entities.contains_key(&pig));
    assert_eq!(vehicles(&p), [None, None, None]);
    Ok(())
}

#[test]
fn a_guest_leaves_nothing_of_themselves_behind() -> Result<()> {
    let mut p = Party::new("leaving")?;
    p.world.difficulty = 2;
    // From bed.
    let bed = bed(&mut p, -4, -4);
    p.world.sky_subtracted = 11;
    let ann = p.guest("Ann", -3., -3.);
    p.world.as_player(ann, |w| w.use_bed(bed));
    assert!(p.world.someone(ann).unwrap().data.sleeping);
    assert!(!p.world.remove_player(ann).unwrap().sleeping);
    assert_eq!(p.world.terrain.block_state(bed).1 & 4, 0);
    // From a boat, a line out and a zombie after them.
    let bob = p.guest("Bob", 2., 0.);
    let seed = p.world.seed_entity();
    let boat = Entity::boat(p.at(2., 1.), seed);
    let boat = p.world.add_entity(boat).unwrap();
    let mut rod = Inventory::default();
    rod.slots[36] = Some(stack(346, 1));
    let hook = p.world.as_player(bob, |w| {
        w.player.slots = rod.slots;
        w.use_on_entity(boat, &mut rod);
        w.use_rod(&mut rod);
        w.hook.unwrap()
    });
    let zombie = p.mob(Species::Zombie, 4., 0.);
    p.world
        .entities
        .get_mut(&zombie)
        .unwrap()
        .living_mut()
        .target = Some(Target::Player(bob));
    p.world.update_entities();
    assert_eq!(p.world.entities[&boat].rider, Some(Target::Player(bob)));
    let left = p.world.remove_player(bob).unwrap();
    assert_eq!(left.slots[36], Some(stack(346, 1)));
    for _ in 0..3 {
        p.world.update_entities();
    }
    assert_eq!(p.world.entities[&boat].rider, None);
    assert!(!p.world.entities.contains_key(&hook.unwrap()));
    let after = p.world.entities[&zombie].living().unwrap().target;
    assert_ne!(after, Some(Target::Player(bob)));
    Ok(())
}

/// A mod told of the last thing a guest did before they left may still change the world, but
/// its gifts go to nobody, least of all the host.
#[test]
fn a_mods_gift_to_somebody_who_left_goes_nowhere() -> Result<()> {
    use crate::{content::WorldOrder, modding::mod_live::LiveWorld as _};
    let mut p = Party::new("left")?;
    let ann = p.guest("Ann", 2., 0.);
    p.world.remove_player(ann);
    let at = p.base + IVec3::new(3, 1, 0);
    let mut inventory = Inventory::default();
    let mut live = crate::local_world::live::Live::new(&mut p.world, &mut inventory);
    let actor = live.act_as(Some(ann)).unwrap();
    assert_eq!(actor.health, 0);
    live.order(WorldOrder::Give(stack(264, 1)));
    live.order(WorldOrder::SetBlock {
        at: at.to_array(),
        block: (block::GLASS, 0),
    });
    assert_eq!(live.act_as(None), None);
    assert!(inventory.slots.iter().all(Option::is_none));
    assert!(p.world.player.slots.iter().all(Option::is_none));
    assert_eq!(p.world.terrain.block(at), block::GLASS);
    Ok(())
}
