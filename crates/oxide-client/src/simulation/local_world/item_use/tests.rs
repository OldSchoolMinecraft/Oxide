//! Items used through a session, as the game's window uses them: the buttons held and let go,
//! frame by frame, against the numbers of Release 1.0's own classes
//! (`data/late-item-use.json`).
use super::*;
use crate::{
    interactions::{Controller, InteractionInput},
    network::Session,
    rules::{Bow, Eating, Rules},
    targeting::{BlockHit, Target},
};

fn stack(id: u16, count: u8) -> Option<ItemStack> {
    Some(ItemStack {
        id,
        count,
        damage: 0,
        enchants: Default::default(),
    })
}

fn modern() -> Rules {
    let mut rules = Rules::default();
    rules.mechanics.sword_blocking = true;
    rules.mechanics.eating = Eating::Timed;
    rules.mechanics.bow = Bow::Charged;
    rules
}

/// The game's hands on a world of its own: `App::update_interactions` without its window.
struct Player {
    session: Session,
    controller: Controller,
    use_held: bool,
    attack_held: bool,
    /// A screen is up.
    screen: bool,
    target: Option<Target>,
    /// Dropped last, when the world has let go of its files.
    _folder: Folder,
}

struct Folder(std::path::PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

impl Player {
    fn new(name: &str, rules: Rules) -> Result<Self> {
        let dir = std::env::temp_dir().join(format!(
            "oxide-late-use-{name}-{}-{}",
            std::process::id(),
            clock()
        ));
        let mut world =
            LocalWorld::open_seeded(&dir, name, "173", 0, &rules, &AtomicBool::new(false), 173)?;
        world.player.health = 11;
        // What the making of the land gave off is nobody's eating.
        world.sounds.clear();
        world.particles.clear();
        let mut controller = Controller::default();
        controller.local = true;
        Ok(Self {
            session: Session::singleplayer(world),
            controller,
            use_held: false,
            attack_held: false,
            screen: false,
            target: None,
            _folder: Folder(dir),
        })
    }

    fn world<R>(&mut self, f: impl FnOnce(&mut Inventory, &mut LocalWorld) -> R) -> R {
        self.session
            .with_local(|world, inventory| f(inventory, world))
            .expect("a world of its own")
    }

    fn holds(&mut self, slot: usize, stack: Option<ItemStack>) {
        self.session.inventory.slots[36 + slot] = stack;
    }

    fn using(&self) -> Option<UseAction> {
        self.session.using_item().map(|using| using.action)
    }

    fn press_use(&mut self) {
        self.use_held = true;
        self.controller.press_use();
        self.frame(0.);
    }

    fn frame(&mut self, seconds: f64) {
        let on_block = matches!(self.target, Some(Target::Block(_)));
        let using = self.using().is_some();
        let buttons = crate::item_use::buttons(
            !self.screen,
            self.attack_held,
            self.use_held,
            using,
            on_block,
        );
        let input = InteractionInput {
            attack: buttons.attack,
            use_item: buttons.use_item,
            pat: false,
            target: self.target,
            held: self.session.inventory.held(),
            in_water: false,
            on_ground: true,
            digging: Default::default(),
        };
        let commands = self
            .controller
            .advance(seconds, input, &self.session.terrain);
        if buttons.stopped {
            self.session.stop_using_item();
        }
        for command in commands {
            self.session.interact(command).expect("a world of its own");
        }
    }

    /// A tick of the game: the buttons, then the world's player.
    fn tick(&mut self) {
        self.frame(0.05);
        self.world(|inventory, world| {
            world.player.slots = inventory.slots;
            world.selected = inventory.selected;
            world.tick_item_use();
            inventory.slots = world.player.slots;
        });
    }

    fn sounds(&mut self) -> Vec<String> {
        self.world(|_, world| {
            std::mem::take(&mut world.sounds)
                .into_iter()
                .map(|sound| sound.name.to_string())
                .collect()
        })
    }

    /// Something to click at, two blocks from the player's feet.
    fn faces(&mut self, id: u8, meta: u8) -> IVec3 {
        let pos = self.world(|_, world| {
            let pos = world.player.feet.floor().as_ivec3() + IVec3::new(2, 0, 0);
            world.set_block(pos - IVec3::Y, block::STONE, 0);
            world.set_block(pos + IVec3::Y, block::AIR, 0);
            world.set_block(pos, id, meta);
            if id == block::WOOD_DOOR {
                world.set_block(pos + IVec3::Y, id, meta | 8);
            }
            pos
        });
        let bounds = crate::shapes::selection(pos, id, meta).expect("something to click");
        self.target = Some(Target::Block(BlockHit {
            pos,
            face: 4,
            state: (id, meta),
            bounds,
            distance: 1.5,
        }));
        pos
    }
}

#[test]
fn late_sword_is_raised_while_use_is_held() -> Result<()> {
    let mut player = Player::new("sword", modern())?;
    player.holds(0, stack(267, 1));
    player.holds(1, stack(276, 1));
    // At the air, and at a block that is nothing to use.
    player.press_use();
    assert_eq!(player.using(), Some(UseAction::Block));
    for _ in 0..100 {
        player.tick();
    }
    assert_eq!(player.using(), Some(UseAction::Block));
    assert!(player.world(|_, world| world.blocking()));
    // Let go behind a screen it stays up; it comes down when the screen is gone.
    player.screen = true;
    player.use_held = false;
    player.tick();
    assert_eq!(player.using(), Some(UseAction::Block));
    player.screen = false;
    player.tick();
    assert_eq!(player.using(), None);
    player.faces(block::STONE, 0);
    player.press_use();
    player.tick();
    assert_eq!(player.using(), Some(UseAction::Block));
    // Another sword in the hand: the first is let go of, and the held button raises the next.
    player.session.inventory.selected = 1;
    player.tick();
    assert_eq!(player.using(), None);
    for _ in 0..6 {
        player.tick();
    }
    assert_eq!(player.session.using_item().map(|u| u.id), Some(276));
    // With an empty hand there is nothing to raise.
    player.session.inventory.selected = 5;
    for _ in 0..8 {
        player.tick();
    }
    assert_eq!(player.using(), None);
    Ok(())
}

#[test]
fn late_sword_blocks_only_by_its_rule() -> Result<()> {
    let mut player = Player::new("classic", Rules::default())?;
    player.holds(0, stack(267, 1));
    player.holds(1, stack(261, 1));
    player.holds(2, stack(297, 2));
    for slot in 0..3 {
        player.session.inventory.selected = slot;
        player.press_use();
        player.tick();
        assert_eq!(player.using(), None, "slot {slot}");
    }
    // Beta 1.7.3's bread is gone at the click, with no sound and no crumbs.
    assert_eq!(player.session.inventory.slots[38].map(|s| s.count), Some(1));
    assert_eq!(player.sounds(), Vec::<String>::new());
    assert!(player.world(|_, world| world.particles.is_empty()));
    Ok(())
}

#[test]
fn late_sword_still_opens_doors_and_chests() -> Result<()> {
    let mut player = Player::new("door", modern())?;
    player.holds(0, stack(267, 1));
    let door = player.faces(block::WOOD_DOOR, 0);
    player.press_use();
    assert_eq!(player.using(), None);
    assert_eq!(player.session.terrain.block_state(door).1 & 4, 4);
    player.use_held = false;
    player.tick();
    player.faces(block::CHEST, 0);
    player.press_use();
    assert_eq!(player.using(), None);
    assert!(player.world(|inventory, world| {
        world.show_window(inventory);
        inventory.window.is_some()
    }));
    Ok(())
}

#[test]
fn late_no_click_is_made_while_an_item_is_in_use() -> Result<()> {
    let mut player = Player::new("clicks", modern())?;
    player.holds(0, stack(267, 1));
    player.press_use();
    // At nothing, and at a mob: no blow is struck.
    player.attack_held = true;
    let gate = |using, block| crate::item_use::buttons(true, true, true, using, block);
    assert!(gate(false, false).attack && gate(false, false).use_item);
    assert!(!gate(true, false).attack && !gate(true, false).use_item);
    // sendClickBlockToController: the held button goes on breaking a block.
    assert!(gate(true, true).attack);
    let pos = player.faces(block::DIRT, 0);
    for _ in 0..40 {
        player.tick();
    }
    assert_eq!(player.session.terrain.block(pos), block::AIR);
    assert_eq!(player.using(), Some(UseAction::Block));
    Ok(())
}

#[test]
fn late_food_takes_its_time_with_crumbs_and_sounds() -> Result<()> {
    let mut player = Player::new("eating", modern())?;
    player.holds(0, stack(297, 2));
    player.press_use();
    assert_eq!(player.using(), Some(UseAction::Eat));
    player.sounds();
    player.world(|_, world| world.particles.clear());
    // itemInUseCount 24, 20, 16, 12, 8 and 4: six mouthfuls before the last.
    let mut heard = Vec::new();
    for tick in 1..32 {
        player.tick();
        for name in player.sounds() {
            heard.push((tick, name));
        }
        assert_eq!(player.using(), Some(UseAction::Eat), "tick {tick}");
    }
    let bites: Vec<_> = heard.iter().map(|(tick, _)| *tick).collect();
    assert_eq!(bites, [9, 13, 17, 21, 25, 29]);
    assert!(heard.iter().all(|(_, name)| name == "random.eat"));
    let crumbs = player.world(|_, world| std::mem::take(&mut world.particles));
    assert_eq!(crumbs.len(), 30);
    assert!(crumbs.iter().all(|c| c.0 == Spawned::ItemCrack(297)));
    assert_eq!(player.session.inventory.slots[36].map(|s| s.count), Some(2));
    player.tick();
    assert_eq!(player.sounds(), ["random.eat", "random.burp"]);
    assert_eq!(player.world(|_, world| world.particles.len()), 16);
    assert_eq!(player.session.inventory.slots[36].map(|s| s.count), Some(1));
    assert_eq!(player.world(|_, world| world.player.health), 16);
    assert_eq!(player.using(), None);
    // The button still held, the next loaf is begun at once.
    player.tick();
    assert_eq!(player.using(), Some(UseAction::Eat));
    // Let go half way, nothing is eaten.
    for _ in 0..10 {
        player.tick();
    }
    player.use_held = false;
    for _ in 0..40 {
        player.tick();
    }
    assert_eq!(player.using(), None);
    assert_eq!(player.session.inventory.slots[36].map(|s| s.count), Some(1));
    Ok(())
}

#[test]
fn late_milk_is_drunk() -> Result<()> {
    let mut player = Player::new("milk", modern())?;
    player.holds(0, stack(MILK, 1));
    player.press_use();
    player.sounds();
    assert_eq!(player.using(), Some(UseAction::Drink));
    for _ in 0..32 {
        player.tick();
    }
    // Six gulps and a last, and no burp.
    assert_eq!(player.sounds(), ["random.drink"; 7]);
    assert!(player.world(|_, world| world.particles.is_empty()));
    assert_eq!(player.session.inventory.slots[36].map(|s| s.id), Some(325));
    // Beta 1.7.3's is poured out at the click.
    let mut player = Player::new("milk-classic", Rules::default())?;
    player.holds(0, stack(MILK, 1));
    player.press_use();
    assert_eq!(player.using(), None);
    assert_eq!(player.session.inventory.slots[36].map(|s| s.id), Some(325));
    Ok(())
}

#[test]
fn late_bow_is_drawn_and_let_go() -> Result<()> {
    let mut player = Player::new("bow", modern())?;
    player.holds(0, stack(261, 1));
    player.press_use();
    assert_eq!(player.using(), None, "no arrow, no draw");
    player.use_held = false;
    player.tick();
    player.holds(1, stack(262, 3));
    let arrows = |player: &mut Player| {
        player.world(|_, world| {
            let flying = world.entities.values();
            flying.filter(|e| matches!(e.kind, Kind::Arrow(_))).count()
        })
    };
    player.press_use();
    for _ in 0..25 {
        player.tick();
    }
    assert_eq!(player.using(), Some(UseAction::Bow));
    assert_eq!(arrows(&mut player), 0);
    player.sounds();
    player.use_held = false;
    player.frame(0.);
    assert_eq!(arrows(&mut player), 1);
    assert_eq!(player.sounds(), ["random.bow"]);
    assert_eq!(player.session.inventory.slots[37].map(|s| s.count), Some(2));
    // Drawn, then another slot taken: the string is let down with no shot.
    player.press_use();
    for _ in 0..25 {
        player.tick();
    }
    player.session.inventory.selected = 4;
    player.tick();
    assert_eq!(player.using(), None);
    player.use_held = false;
    player.tick();
    assert_eq!(arrows(&mut player), 1);
    Ok(())
}

#[test]
fn late_crumbs_fly_as_release_1_0_throws_them() -> Result<()> {
    let oracle: serde_json::Value =
        serde_json::from_str(include_str!("../../../../../../data/late-item-use.json"))?;
    let mut player = Player::new("crumbs", modern())?;
    for case in oracle["eating"].as_array().expect("cases") {
        let events = case["events"].as_array().expect("events");
        let (thrown, sounds) = player.world(|_, world| {
            // posY is the eyes', 1.62 up.
            world.player.feet = DVec3::new(8.5, 66.62 - f64::from(1.62_f32), -3.25);
            world.player.yaw = case["yaw"].as_f64().expect("yaw") as f32;
            world.player.pitch = case["pitch"].as_f64().expect("pitch") as f32;
            world.y_size = 0.;
            world.player_random = JavaRandom::new(77);
            world.math = JavaRandom::new(99);
            world.particles.clear();
            world.sounds.clear();
            let using = ItemUse {
                action: UseAction::Eat,
                id: 297,
                slot: 0,
                ticks: 8,
            };
            world.chew(using, 5);
            (
                std::mem::take(&mut world.particles),
                std::mem::take(&mut world.sounds),
            )
        });
        assert_eq!(thrown.len(), 5);
        for ((kind, at, speed), event) in thrown.iter().zip(events) {
            assert_eq!(*kind, Spawned::ItemCrack(297));
            let numbers = [at.x, at.y, at.z, speed.x, speed.y, speed.z];
            for (i, number) in numbers.into_iter().enumerate() {
                let java = event[i + 1].as_f64().expect("a number");
                assert!((number - java).abs() < 1e-6, "{i}: {number} for {java}");
            }
        }
        let java = &events[5];
        assert_eq!(java[0], sounds[0].name.to_string());
        assert!((f64::from(sounds[0].volume) - java[1].as_f64().expect("volume")).abs() < 1e-6);
        assert!((f64::from(sounds[0].pitch) - java[2].as_f64().expect("pitch")).abs() < 1e-6);
    }
    Ok(())
}
