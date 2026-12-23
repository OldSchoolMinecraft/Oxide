use super::*;
use crate::{
    late::{Group, Groups, Opened},
    rules::Rules,
    world_mobs::{Species, new_mob},
};
use std::cell::RefCell;

thread_local! {
    /// Every effect that was given: to whom, which, its ticks and its amplifier.
    pub(super) static GIVEN: RefCell<Vec<(Target, Effect, i32, u8)>> =
        const { RefCell::new(Vec::new()) };
}

/// What was given since this was last asked.
fn given() -> Vec<(Target, Effect, i32, u8)> {
    GIVEN.take()
}

fn stack(id: u16, count: u8, damage: u16) -> Option<ItemStack> {
    Some(ItemStack {
        id,
        count,
        damage,
        enchants: Default::default(),
    })
}

fn open(dir: &Path) -> LocalWorld {
    let mut rules = Rules::default();
    rules.mechanics.late = rules.mechanics.late.with(Group::Brewing);
    let cancel = AtomicBool::new(false);
    LocalWorld::open(dir, "Test", "173", 2, &rules, &cancel).unwrap()
}

/// A world with brewing, the player on a stone floor in the sky with nothing about.
struct Place {
    world: LocalWorld,
    inventory: Inventory,
    /// The middle of the floor.
    base: IVec3,
    dir: std::path::PathBuf,
    _late: Opened,
}

impl Place {
    fn new(name: &str) -> Self {
        let late = Opened::new(Groups::all());
        let dir = std::env::temp_dir().join(format!("oxide-late-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut world = open(&dir);
        let at = world.player.feet.floor().as_ivec3();
        let base = IVec3::new(at.x, 100, at.z);
        for (x, z) in (-6..=6).flat_map(|x| (-6..=6).map(move |z| (x, z))) {
            world.set_block(base + IVec3::new(x, 0, z), block::STONE, 0);
        }
        world.entities.clear();
        world.player.feet = base.as_dvec3() + DVec3::new(0.5, 1., 0.5);
        (world.player.yaw, world.player.pitch) = (0., 0.);
        given();
        Self {
            world,
            inventory: Inventory::default(),
            base,
            dir,
            _late: late,
        }
    }

    fn hold(&mut self, held: Option<ItemStack>) {
        self.inventory.slots[36] = held;
    }

    fn held(&self) -> Option<ItemStack> {
        self.inventory.slots[36]
    }

    fn count(&self, id: u16) -> usize {
        let slots = self.inventory.slots.iter().flatten();
        (slots.filter(|s| s.id == id))
            .map(|s| usize::from(s.count))
            .sum()
    }

    /// The use button on the block at `p`.
    fn use_on(&mut self, p: IVec3) {
        let hit = BlockHit {
            pos: p,
            face: 1,
            state: self.world.terrain.block_state(p),
            bounds: BoundingBox::CUBE.offset(p.as_dvec3()),
            distance: 1.,
        };
        self.world.place(hit, &mut self.inventory);
    }

    fn click(&mut self, slot: i16, button: u8, shift: bool) {
        assert!(self.inventory.click_now(slot, button, shift));
        self.settle();
    }

    /// `Session::send_inventory_clicks`, in singleplayer.
    fn settle(&mut self) {
        while let Some(packet) = self.inventory.next_click() {
            let action = i16::from_be_bytes([packet[5], packet[6]]);
            self.inventory.transaction(packet[1], action, true);
        }
        self.world.store_window(&self.inventory);
    }

    /// Ticks with the player's things, as `Session::run_local` does.
    fn tick(&mut self, ticks: usize) {
        for _ in 0..ticks {
            self.world.player.slots = self.inventory.slots;
            self.world.tick().unwrap();
            self.inventory.slots = self.world.player.slots;
            self.world.show_window(&mut self.inventory);
        }
    }

    fn mob(&mut self, species: Species, x: f64, z: f64) -> i32 {
        let seed = self.world.seed_entity();
        let feet = self.base.as_dvec3() + DVec3::new(0.5 + x, 1., 0.5 + z);
        let mob = new_mob(species, feet, seed, &mut self.world);
        self.world.add_entity(mob).expect("loaded")
    }

    fn health(&self, id: i32) -> i32 {
        self.world.entities[&id].living().expect("a mob").health
    }

    fn end(self) {
        let dir = self.dir.clone();
        drop(self);
        std::fs::remove_dir_all(dir).unwrap();
    }
}

#[test]
fn late_brewing_stand_brews_shows_its_bottles_and_is_saved() {
    let mut place = Place::new("stand");
    let p = place.base + IVec3::new(2, 1, 0);
    place.hold(stack(late::BREWING_STAND_ITEM, 1, 0));
    place.use_on(p - IVec3::Y);
    assert_eq!(place.world.terrain.block_state(p), (late::BREWING_STAND, 0));
    assert_eq!(place.held(), None);

    place.inventory.slots[36..41].copy_from_slice(&[
        stack(late::NETHER_WART_ITEM, 5, 0),
        stack(late::POTION, 1, 0),
        stack(late::GLASS_BOTTLE, 9, 0),
        stack(3, 1, 0),
        stack(late::POTION, 1, 0),
    ]);
    place.use_on(p);
    let window = place.inventory.window.as_ref().expect("its window");
    assert_eq!(window.kind, crate::inventory::BREWING);
    assert_eq!((window.top_slots, window.slots.len()), (4, 40));
    // Shift-clicks put each where it goes: the hotbar is the window's slots from 31.
    for slot in 31..36 {
        place.inventory.pointer_down(slot, 0, true);
        place.settle();
    }
    let window = place.inventory.window.as_ref().unwrap();
    assert_eq!(
        window.slots[..4],
        [
            stack(late::POTION, 1, 0),
            stack(late::GLASS_BOTTLE, 1, 0),
            stack(late::POTION, 1, 0),
            stack(late::NETHER_WART_ITEM, 5, 0),
        ]
    );
    // Dirt goes to the storage, as in Release 1.0, and no slot of the stand takes it.
    assert_eq!(place.held(), None);
    let dirt = (4..40).find(|&slot| window.slots[slot].is_some_and(|s| s.id == 3));
    let dirt = dirt.expect("the dirt") as i16;
    assert!(dirt < 31);
    place.click(dirt, 0, false);
    for slot in 0..4 {
        place.inventory.click_now(slot, 0, false);
        place.settle();
        assert_eq!(place.inventory.cursor, stack(3, 1, 0), "slot {slot}");
    }
    place.click(dirt, 0, false);

    place.tick(1);
    assert_eq!(place.world.terrain.block_state(p).1, 0b111);
    assert_eq!(place.inventory.window.as_ref().unwrap().progress[0], 600);
    place.tick(300);
    // The bottles pop out half brewed if the stand is broken; saved, it goes on where it was.
    place.world.close_window(&place.inventory);
    place.inventory.close();
    place.world.player.slots = place.inventory.slots;
    place.world.save(true).unwrap();
    let Place {
        world,
        dir,
        base,
        _late,
        ..
    } = place;
    drop(world);
    let mut place = Place {
        world: open(&dir),
        inventory: Inventory::default(),
        base,
        dir,
        _late,
    };
    let brewing = |place: &mut Place| {
        let Some(Tile::Brewing(stand)) = place.world.tile(p) else {
            panic!("no stand");
        };
        (stand.left, stand.items)
    };
    assert_eq!(brewing(&mut place).0, 300);
    // What it was begun with is not saved, so the brew begins again (as Release 1.0's does).
    place.tick(1);
    assert_eq!(brewing(&mut place).0, 0);
    place.tick(601);
    let awkward = stack(late::POTION, 1, 16);
    let (left, items) = brewing(&mut place);
    assert_eq!(left, 0);
    assert_eq!(
        items,
        [
            awkward,
            stack(late::GLASS_BOTTLE, 1, 0),
            awkward,
            stack(late::NETHER_WART_ITEM, 4, 0)
        ]
    );
    // Taken, a bottle is gone from the block, and broken the rest falls out.
    place.use_on(p);
    place.inventory.pointer_down(0, 0, true);
    place.settle();
    assert_eq!(place.count(late::POTION), 1);
    place.tick(1);
    assert_eq!(place.world.terrain.block_state(p).1, 0b110);
    place.world.entities.clear();
    place.world.set_block(p, block::AIR, 0);
    let dropped: usize = (place.world.entities.values())
        .filter_map(|e| match e.kind {
            Kind::Item { stack, .. } => Some(usize::from(stack.count)),
            _ => None,
        })
        .sum();
    assert_eq!(dropped, 6);
    place.end();
}

#[test]
fn late_stand_is_nothing_where_its_number_is_a_mods() {
    let mut place = Place::new("no-stand");
    let p = place.base + IVec3::new(2, 1, 0);
    place.world.set_block(p, late::BREWING_STAND, 0);
    assert!(place.world.tile(p).is_some());
    crate::late::open(None);
    assert!(!placement::activates((late::BREWING_STAND, 0)));
    assert!(!placement::activates((late::CAULDRON, 0)));
    assert!(Tile::new(late::BREWING_STAND).is_none());
    let tag = Tag::Compound(vec![("id".into(), Tag::String("Cauldron".into()))]);
    assert!(Tile::from_nbt(&tag).is_none());
    place.hold(stack(late::GLASS_BOTTLE, 1, 0));
    place.world.use_item(&mut place.inventory);
    place.hold(stack(late::POTION, 1, 16389));
    place.world.use_item(&mut place.inventory);
    assert!(place.world.entities.is_empty() && place.held().is_some());
    crate::late::open(Some(Groups::all()));
    place.end();
}

#[test]
fn late_cauldron_is_filled_by_a_bucket_and_fills_three_bottles() {
    let mut place = Place::new("cauldron");
    let p = place.base + IVec3::new(2, 1, 0);
    place.world.set_block(p, late::CAULDRON, 0);
    let level = |place: &Place| place.world.terrain.block_state(p).1;
    // Empty, it fills nothing.
    place.hold(stack(late::GLASS_BOTTLE, 4, 0));
    place.use_on(p);
    assert_eq!((level(&place), place.count(late::POTION)), (0, 0));
    place.hold(stack(326, 1, 0));
    place.use_on(p);
    assert_eq!((level(&place), place.held()), (3, stack(325, 1, 0)));
    // A full one takes no more.
    place.hold(stack(326, 1, 0));
    place.use_on(p);
    assert_eq!(place.held(), stack(326, 1, 0));
    place.hold(stack(late::GLASS_BOTTLE, 4, 0));
    for left in [2, 1, 0, 0] {
        place.use_on(p);
        assert_eq!(level(&place), left);
    }
    assert_eq!(place.held(), stack(late::GLASS_BOTTLE, 1, 0));
    assert_eq!(place.count(late::POTION), 3);
    // With no room for the bottle it lands on top.
    place.hold(stack(326, 1, 0));
    place.use_on(p);
    place.inventory.slots[9..45].fill(stack(3, 64, 0));
    place.hold(stack(late::GLASS_BOTTLE, 2, 0));
    place.use_on(p);
    assert!(
        (place.world.entities.values())
            .any(|e| matches!(e.kind, Kind::Item { stack, .. } if stack.id == late::POTION))
    );
    place.end();
}

#[test]
fn late_glass_bottles_are_filled_from_water() {
    let mut place = Place::new("bottle");
    place.world.player.pitch = 90.;
    place.hold(stack(late::GLASS_BOTTLE, 2, 0));
    place.world.use_item(&mut place.inventory);
    assert_eq!(place.count(late::POTION), 0, "stone fills nothing");
    let feet = place.base + IVec3::Y;
    place.world.set_block(feet, block::WATER_STILL, 0);
    place.world.use_item(&mut place.inventory);
    assert_eq!(place.held(), stack(late::GLASS_BOTTLE, 1, 0));
    place.world.use_item(&mut place.inventory);
    assert_eq!(place.held(), stack(late::POTION, 1, 0));
    assert_eq!(place.count(late::POTION), 2);
    let below = place.world.terrain.block(feet);
    assert!(matches!(below, block::WATER_STILL | block::WATER_MOVING));
    place.end();
}

#[test]
fn late_potions_are_drunk_in_32_ticks_and_leave_the_bottle() {
    let mut place = Place::new("drink");
    place.world.player.health = 5;
    // Healing, stronger: 12 of health.
    place.hold(stack(late::POTION, 1, 8197 | 32));
    place.world.use_item(&mut place.inventory);
    place.tick(31);
    assert_eq!(place.held(), stack(late::POTION, 1, 8197 | 32));
    assert!(given().is_empty());
    assert!((place.world.sounds.iter()).any(|sound| sound.name == "random.drink"));
    place.tick(1);
    assert_eq!(place.held(), stack(late::GLASS_BOTTLE, 1, 0));
    assert_eq!(given(), [(Target::Player, Effect::Heal, 1, 1)]);
    place.tick(1);
    assert_eq!(place.world.player.health, 17);
    // Swiftness, for longer; and one let go of too soon does nothing.
    for (drunk, damage) in [(32, 8194 | 64), (20, 8193)] {
        place.hold(stack(late::POTION, 1, damage));
        place.world.use_item(&mut place.inventory);
        place.tick(drunk);
        place.world.stop_using(&mut place.inventory);
        place.tick(20);
    }
    assert_eq!(given(), [(Target::Player, Effect::Speed, 9600, 0)]);
    // Water is drunk too, for nothing.
    place.hold(stack(late::POTION, 1, 0));
    place.world.use_item(&mut place.inventory);
    place.tick(32);
    assert_eq!(place.held(), stack(late::GLASS_BOTTLE, 1, 0));
    assert!(given().is_empty());
    place.end();
}

#[test]
fn late_splash_potions_work_by_distance() {
    let mut place = Place::new("splash");
    let near = place.mob(Species::Pig, 0., 3.);
    let far = place.mob(Species::Cow, 0., 6.);
    place.world.player.feet = place.base.as_dvec3() + DVec3::new(0.5, 1., -5.5);
    // Down at the floor a little before the pig.
    place.world.player.pitch = 20.;
    place.hold(stack(late::POTION, 1, 16388));
    place.world.use_item(&mut place.inventory);
    assert_eq!(place.held(), None);
    let flying = |w: &LocalWorld| {
        w.entities
            .iter()
            .find(|(_, e)| matches!(e.kind, Kind::Potion { .. }))
            .map(|(&id, _)| id)
    };
    let thrown = flying(&place.world).expect("thrown");
    let entity = &place.world.entities[&thrown];
    assert!(!entity.saved());
    assert_eq!(entity.shown(), crate::entities::Kind::Potion(16388));
    // Half a block a tick, and up from where the player looks: level, here.
    let speed = entity.motion.velocity;
    assert!((speed.length() - 0.5).abs() < 0.03, "{speed}");
    assert!(speed.y.abs() < 0.03 && speed.z > 0.45, "{speed}");
    let mut broke = None;
    for _ in 0..60 {
        let at = flying(&place.world).map(|id| place.world.entities[&id].position);
        place.world.effects.clear();
        place.tick(1);
        if flying(&place.world).is_none() {
            broke = at;
            break;
        }
    }
    let broke = broke.expect("it breaks");
    let cell = (broke + DVec3::splat(0.5)).floor().as_ivec3();
    assert_eq!(place.world.effects, [(2002, cell, 16388)]);
    let whole = potions::effect(16388).unwrap();
    assert_eq!((whole.effect, whole.left), (Effect::Poison, 676));
    for (who, effect, ticks, amplifier) in given() {
        let Target::Entity(id) = who else {
            panic!("the thrower is too far off");
        };
        assert_eq!((effect, amplifier), (Effect::Poison, 0));
        let away = place.world.entities[&id].position.distance(broke);
        assert!(id == near || away < 4.5 && id == far);
        assert!(ticks > 20 && ticks <= whole.left);
    }
    place.end();
}

/// A potion broken in the air at a place, by nobody.
fn break_at(place: &mut Place, damage: u16, at: DVec3) {
    let seed = place.world.seed_entity();
    let potion = Entity::loose_potion(at, damage, seed);
    place.world.splash(&potion, None);
}

#[test]
fn late_splash_shares_are_javas() {
    let mut place = Place::new("shares");
    let middle = place.base.as_dvec3() + DVec3::new(0.5, 1., 3.5);
    place.world.player.feet = middle + DVec3::new(0., 0., 1.);
    let pig = place.mob(Species::Pig, 0., 3.);
    let sheep = place.mob(Species::Sheep, 3., 3.);
    place.mob(Species::Cow, 5.5, 3.);
    // Slowness for 1:07 in all: whole on the pig it breaks on, a quarter 3 blocks away, and
    // by the eyes of the player, 1.62 up.
    break_at(&mut place, 16394, middle);
    let whole = potions::effect(16394).unwrap().left;
    assert_eq!(whole, 1351);
    let away = (1. + f64::from(1.62_f32).powi(2)).sqrt();
    let player = ((1. - away / 4.) * f64::from(whole) + 0.5) as i32;
    assert_eq!(
        given(),
        [
            (Target::Entity(pig), Effect::Slowness, whole, 0),
            (Target::Entity(sheep), Effect::Slowness, 338, 0),
            (Target::Player, Effect::Slowness, player, 0),
        ]
    );
    // Harm hurts the living and heals the undead, a quarter of 6 three blocks away.
    let zombie = place.mob(Species::Zombie, -3., 3.);
    let hurt = |place: &mut Place, id: i32, health: i32| {
        let mob = place.world.entities.get_mut(&id).unwrap();
        mob.living_mut().health = health;
    };
    hurt(&mut place, zombie, 10);
    place.world.player.health = 20;
    break_at(&mut place, 16396, middle);
    assert_eq!(place.health(pig), 4);
    assert_eq!(place.health(sheep), 8);
    assert_eq!(place.health(zombie), 12);
    let player = ((1. - away / 4.) * 6. + 0.5) as i16;
    assert_eq!(place.world.player.health, 20 - player);
    // And healing the other way about.
    break_at(&mut place, 16389, middle);
    assert_eq!(place.health(pig), 10);
    assert_eq!(place.health(zombie), 10);
    assert_eq!(place.world.player.health, 20);
    // Nothing in it: it only breaks.
    place.world.effects.clear();
    break_at(&mut place, 16384, middle);
    assert!(given().is_empty() && place.world.effects.len() == 1);
    place.end();
}

#[test]
fn late_dispensers_throw_splash_potions_and_drop_the_rest() {
    let mut place = Place::new("dispenser");
    let p = place.base + IVec3::new(0, 1, 2);
    for (damage, thrown) in [(16389, true), (8197, false)] {
        place.world.entities.clear();
        place.world.set_block(p, block::DISPENSER, 3);
        place.world.blocks(|b| b.set_meta_notify(p, 3));
        if let Some(Tile::Dispenser(slots)) = place.world.tile(p) {
            slots[0] = stack(late::POTION, 1, damage);
        }
        place.world.blocks(|b| b.dispense(p));
        let out = place.world.entities.values().next().expect("something");
        match &out.kind {
            Kind::Potion { damage: own, .. } => assert!(thrown && *own == damage),
            Kind::Item { stack, .. } => assert!(!thrown && stack.damage == damage),
            _ => panic!("neither"),
        }
        place.world.set_block(p, block::AIR, 0);
    }
    place.end();
}
