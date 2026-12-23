//! Small runs of a singleplayer world for `rules::evidence`: each does the one thing an
//! option is about, under the rules it is given, and says what came of it. They are here
//! because they reach into the world; which option each speaks for is `evidence`'s to say.
use super::*;
use crate::{
    late,
    rules::Mob,
    world_mobs::{Species, new_mob},
};

/// A world of its own with a floor of stone in its sky, all probes' in turn.
pub(crate) struct Stage {
    pub world: LocalWorld,
    dir: std::path::PathBuf,
    /// The middle block of the floor.
    base: IVec3,
}

impl Drop for Stage {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn stack(id: u16, count: u8) -> Option<ItemStack> {
    Some(ItemStack {
        id,
        count,
        damage: 0,
        enchants: Default::default(),
    })
}

impl Stage {
    pub fn new(tag: &str) -> Result<Self> {
        let dir = std::env::temp_dir().join(format!("oxide-probes-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let cancel = AtomicBool::new(false);
        let rules = Rules::default();
        let mut world = LocalWorld::open_seeded(&dir, "Probes", "173", 2, &rules, &cancel, 173)?;
        let at = world.player.feet.floor().as_ivec3();
        let base = IVec3::new(at.x, 100, at.z);
        for x in -12..=12 {
            for z in -12..=12 {
                world.set_block(base + IVec3::new(x, 0, z), block::STONE, 0);
            }
        }
        light_queue::drain(&mut world);
        Ok(Self { world, dir, base })
    }

    /// The world as every probe finds it, but for the rules.
    pub fn set(&mut self, rules: &Rules) -> &mut LocalWorld {
        let w = &mut self.world;
        w.rules = rules.clone();
        w.entities.clear();
        w.player = Save::new_player(self.base.as_dvec3() + DVec3::new(0.5, 1., 0.5));
        w.player.health = 20;
        w.life = Life::default();
        w.weather = Weather::default();
        (w.time, w.sky_subtracted, w.difficulty) = (6000, 0, 2);
        (w.on_ground, w.falling, w.motion) = (true, false, DVec3::ZERO);
        w.creative = false;
        w.centre = current_chunk(w.player.feet);
        w.random = JavaRandom::new(1);
        w.item_random = JavaRandom::new(2);
        w.player_random = JavaRandom::new(3);
        w.entity_seeds = JavaRandom::new(4);
        w.math = JavaRandom::new(5);
        w
    }

    /// A zombie three blocks off, with `held` in the player's hand to hit it with.
    fn foe(&mut self, rules: &Rules, held: u16) -> (i32, Inventory) {
        let at = self.base.as_dvec3() + DVec3::new(0.5, 1., 3.5);
        let w = self.set(rules);
        let seed = w.seed_entity();
        let zombie = new_mob(Species::Zombie, at, seed, w);
        let id = w.add_entity(zombie).expect("a zombie");
        let mut inventory = Inventory::default();
        inventory.slots[36] = stack(held, 1);
        (id, inventory)
    }

    /// What one blow takes of a zombie's health.
    fn blow(&mut self, rules: &Rules, held: u16, falling: bool, seed: i64) -> i32 {
        let (id, mut inventory) = self.foe(rules, held);
        let w = &mut self.world;
        (w.falling, w.on_ground) = (falling, !falling);
        w.player_random = JavaRandom::new(seed);
        w.attack_entity(id, &mut inventory);
        let left = w.entities.get(&id).and_then(|e| e.living()).expect("it");
        20 - left.health
    }

    pub fn sword_damage(&mut self, rules: &Rules) -> String {
        [268, 283, 272, 267, 276]
            .map(|sword| self.blow(rules, sword, false, 3))
            .map(|damage| damage.to_string())
            .join(" ")
    }

    pub fn critical_hits(&mut self, rules: &Rules) -> String {
        (0..6)
            .map(|seed| self.blow(rules, 267, true, seed).to_string())
            .collect::<Vec<_>>()
            .join(" ")
    }

    /// How fast a hit made at a run sends its mark off, and whether the run goes on.
    pub fn sprint_knockback(&mut self, rules: &Rules) -> String {
        let (id, mut inventory) = self.foe(rules, 267);
        let w = &mut self.world;
        w.player.sprinting = true;
        w.attack_entity(id, &mut inventory);
        let speed = w.entities[&id].motion.velocity.with_y(0.).length();
        format!("{speed:.3} {}", w.player.sprinting)
    }

    pub fn easy_damage(&mut self, rules: &Rules) -> String {
        let w = self.set(rules);
        w.difficulty = 1;
        w.attack_by(None, 10, true);
        w.player.health.to_string()
    }

    /// What a blow of 10 leaves behind a sword the use button is held on.
    pub fn sword_blocking(&mut self, rules: &Rules) -> String {
        let w = self.set(rules);
        let mut inventory = Inventory::default();
        inventory.slots[36] = stack(267, 1);
        w.use_item(&mut inventory);
        w.attack_by(None, 10, false);
        w.player.health.to_string()
    }

    /// A tired player with an apple: the food spent, what running costs, and what eating does.
    pub fn hunger(&mut self, rules: &Rules) -> String {
        let w = self.set(rules);
        w.player.health = 10;
        w.exhaust(9.);
        for _ in 0..3 {
            w.update_player();
        }
        let spent = w.player.food;
        w.player.food.level = 10;
        let mut apple = stack(260, 1);
        w.eat(&mut apple);
        let p = &w.player;
        format!("{spent:?} {} {} {}", p.food.level, p.health, apple.is_none())
    }

    /// Health at the click on bread, and after the ticks a meal takes.
    pub fn eating(&mut self, rules: &Rules) -> String {
        let w = self.set(rules);
        w.player.health = 10;
        w.player.food.level = 10;
        let mut inventory = Inventory::default();
        inventory.slots[36] = stack(297, 1);
        w.use_item(&mut inventory);
        let at_once = (w.player.health, inventory.slots[36].is_some());
        w.player.slots = inventory.slots;
        let used = w.player.using.is_some();
        for _ in 0..40 {
            w.update_player();
        }
        assert!(w.player.slots[36].is_none(), "the bread is eaten either way");
        format!("{at_once:?} {used}")
    }

    /// The arrows in the air after a click, and after the button is let go a second later.
    pub fn bow(&mut self, rules: &Rules) -> String {
        let w = self.set(rules);
        let mut inventory = Inventory::default();
        inventory.slots[36] = stack(261, 1);
        inventory.slots[9] = stack(262, 5);
        let fastest = |w: &LocalWorld| {
            let arrows = w.entities.values().filter(|e| matches!(e.kind, Kind::Arrow(_)));
            arrows.map(|e| e.motion.velocity.length()).fold(0., f64::max)
        };
        w.use_item(&mut inventory);
        let clicked = fastest(w);
        w.player.slots = inventory.slots;
        for _ in 0..20 {
            w.update_player();
        }
        w.stop_using(&mut inventory);
        let released = fastest(w);
        assert!(clicked.max(released) > 0., "an arrow is shot either way");
        format!("{clicked:.1} {released:.1}")
    }

    /// What is healed in 100 ticks of Peaceful, and in 200 of Normal by one well fed.
    pub fn regeneration(&mut self, rules: &Rules) -> String {
        let mut rules = rules.clone();
        rules.mechanics.hunger = true;
        let mut healed = |difficulty, ticks| {
            let w = self.set(&rules);
            (w.difficulty, w.player.health) = (difficulty, 5);
            for _ in 0..ticks {
                w.update_player();
            }
            w.player.health - 5
        };
        // On Peaceful the fed heal as well, a little: the hungry show Peaceful's own.
        format!("{} {}", healed(0, 100), healed(2, 200))
    }

    /// What a zombie the player kills leaves to be picked up as experience.
    pub fn experience(&mut self, rules: &Rules) -> String {
        let (id, _) = self.foe(rules, 276);
        let w = &mut self.world;
        let by = Attacker {
            at: w.eyes(),
            who: Some(Target::Player),
        };
        let mut zombie = w.entities.remove(&id).expect("it");
        zombie.attack_mob(Some(by), 100, w);
        w.entities.insert(id, zombie);
        for _ in 0..21 {
            w.update_entities();
        }
        let orbs = w.entities.values().map(|e| match e.kind {
            Kind::Orb { value, .. } => value,
            _ => 0,
        });
        (orbs.sum::<i32>() + w.player.experience.total).to_string()
    }

    /// The window a click on the enchantment table opens.
    pub fn enchanting(&mut self, rules: &Rules) -> String {
        let table = self.base + IVec3::new(1, 1, 0);
        let w = self.set(rules);
        w.set_block(table, late::ENCHANTMENT_TABLE, 0);
        let mut inventory = Inventory::default();
        w.activate(table, &mut inventory);
        w.set_block(table, block::AIR, 0);
        w.open = None;
        format!("{:?}", inventory.window.map(|window| window.kind))
    }

    /// What a golden apple does for one nearly dead.
    pub fn golden_apple(&mut self, rules: &Rules) -> String {
        use crate::gameplay::effects::Effect;
        let w = self.set(rules);
        w.player.health = 1;
        let mut apple = stack(322, 1);
        w.eat(&mut apple);
        let left = w.player.effects.left(Effect::Regeneration);
        format!("{} {left:?}", w.player.health)
    }

    /// What a blow of 12 takes off a player in iron, and off the iron.
    pub fn wear(&mut self, rules: &Rules) -> String {
        let w = self.set(rules);
        for (slot, id) in (5..9).zip(306..) {
            w.player.slots[slot] = stack(id, 1);
        }
        w.attack_by(None, 12, false);
        let worn = w.player.slots[5].map(|own| own.damage);
        format!("{} {worn:?}", w.player.health)
    }

    /// One of a mob, `x` blocks from the middle.
    fn one(&mut self, species: Species, x: f64) -> i32 {
        let at = self.base.as_dvec3() + DVec3::new(x + 0.5, 1., 0.5);
        let w = &mut self.world;
        let seed = w.seed_entity();
        let mob = new_mob(species, at, seed, w);
        w.add_entity(mob).expect("loaded")
    }

    fn count(&self, species: Species) -> usize {
        let of = |e: &&Entity| e.living().is_some_and(|l| l.species == species);
        self.world.entities.values().filter(of).count()
    }

    /// How long a sheep given wheat is in love.
    pub fn breeding(&mut self, rules: &Rules) -> String {
        self.set(rules);
        let sheep = self.one(Species::Sheep, 2.);
        let mut inventory = Inventory::default();
        inventory.slots[36] = stack(296, 2);
        self.world.use_on_entity(sheep, &mut inventory);
        let sheep = self.world.entities[&sheep].living().expect("a sheep");
        sheep.growth.love.to_string()
    }

    /// Whether pigs that are hurt run off.
    pub fn flight(&mut self, rules: &Rules) -> String {
        let mut far = 0.;
        for _ in 0..8 {
            self.set(rules);
            let id = self.one(Species::Pig, 4.);
            let w = &mut self.world;
            let mut pig = w.entities.remove(&id).expect("it");
            pig.attack_mob(None, 1, w);
            w.entities.insert(id, pig);
            let mut last = w.entities[&id].position;
            for _ in 0..60 {
                w.update_entities();
                let at = w.entities[&id].position;
                far += (at - last).with_y(0.).length();
                last = at;
            }
        }
        (far > 20.).to_string()
    }

    /// The silverfish that come out of a stone of theirs.
    pub fn silverfish(&mut self, rules: &Rules) -> String {
        let at = self.base + IVec3::new(2, 1, 0);
        self.set(rules).release_silverfish(at);
        let caged = self.caged(rules, "Silverfish");
        format!("{} {caged}", self.count(Species::Silverfish))
    }

    /// The mob in a cage that says `name`.
    pub fn caged(&mut self, rules: &Rules, name: &str) -> String {
        let at = self.base + IVec3::new(2, 1, 0);
        let w = &mut self.world;
        w.rules = rules.clone();
        w.set_block(at, block::SPAWNER, 0);
        let spawner = crate::world_tiles::Spawner {
            mob: name.into(),
            ..Default::default()
        };
        w.insert_tile(at, Tile::Spawner(spawner));
        let shown = w.terrain.spawners[&tile_key(at)].mob;
        w.set_block(at, block::AIR, 0);
        format!("{shown:?}")
    }

    /// Whether bone meal makes a huge mushroom of a small one.
    pub fn bone_meal(&mut self, rules: &Rules) -> String {
        late::open(rules.late());
        let (floor, at) = (self.base, self.base + IVec3::Y);
        let w = self.set(rules);
        w.player.feet.y += 20.;
        w.set_block(floor, block::DIRT, 0);
        w.set_block(at, block::RED_MUSHROOM, 0);
        let mut inventory = Inventory::default();
        // Release 1.0's grows one time in two and a half or so.
        for _ in 0..40 {
            inventory.slots[36] = stack(351, 1).map(|dye| ItemStack { damage: 15, ..dye });
            let hit = BlockHit {
                pos: at,
                face: 1,
                state: w.terrain.block_state(at),
                bounds: Default::default(),
                distance: 0.,
            };
            if hit.state.0 == block::RED_MUSHROOM {
                w.place(hit, &mut inventory);
            }
        }
        let grown = w.terrain.block(at) == late::RED_CAP;
        for x in -4..=4 {
            for z in -4..=4 {
                for y in 1..10 {
                    w.set_block(floor + IVec3::new(x, y, z), block::AIR, 0);
                }
            }
        }
        w.set_block(floor, block::STONE, 0);
        late::open(Some(late::Groups::all()));
        grown.to_string()
    }

    /// The golems a pumpkin on two blocks of snow makes.
    pub fn golem(&mut self, rules: &Rules) -> String {
        let at = self.base + IVec3::new(2, 1, 2);
        let w = self.set(rules);
        for (y, id) in [block::SNOW_BLOCK, block::SNOW_BLOCK, block::PUMPKIN].into_iter().enumerate() {
            w.set_block(at + IVec3::Y * y as i32, id, 0);
        }
        for y in 0..3 {
            w.set_block(at + IVec3::Y * y, block::AIR, 0);
        }
        self.count(Species::SnowGolem).to_string()
    }

    /// The dragons there are where the End is being made.
    pub fn dragon(&mut self, rules: &Rules) -> String {
        let at = self.base.as_dvec3();
        let w = self.set(rules);
        w.made_in_the_end(crate::end::Made::Dragon, at, 0.);
        w.entities.values().filter(|e| e.as_dragon().is_some()).count().to_string()
    }

    pub fn beds(&mut self, rules: &Rules) -> String {
        let bed = self.base + IVec3::new(1, 1, 0);
        let w = self.set(rules);
        w.set_block(bed, block::BED, 0);
        w.set_block(bed + IVec3::Z, block::BED, 8);
        (w.time, w.sky_subtracted) = (18000, 11);
        w.activate(bed, &mut Inventory::default());
        let sleeps = w.player.sleeping;
        w.set_block(bed, block::AIR, 0);
        w.set_block(bed + IVec3::Z, block::AIR, 0);
        let bed_items: Vec<i32> = (w.entities.iter()).map(|(id, _)| *id).collect();
        for id in bed_items {
            w.entities.remove(&id);
        }
        (w.bed, w.all_sleeping) = (None, false);
        sleeps.to_string()
    }

    /// Whether a rain that is due comes, and one that falls goes on.
    pub fn weather(&mut self, rules: &Rules) -> Result<String> {
        let w = self.set(rules);
        w.difficulty = 0;
        (w.weather.rain_time, w.weather.raining) = (3, false);
        for _ in 0..60 {
            w.tick()?;
        }
        let said = format!("{} {}", w.weather.raining, w.weather.rain > 0.);
        w.weather = Weather::default();
        Ok(said)
    }

    /// Whether a sheep a hundred and twenty blocks up, out of the player's reach, is there
    /// after a tick.
    pub fn animals_persist(&mut self, rules: &Rules) -> String {
        let at = self.base.as_dvec3() + DVec3::new(20.5, 140., 0.5);
        let w = self.set(rules);
        let seed = w.seed_entity();
        let sheep = new_mob(Species::Sheep, at, seed, w);
        let id = w.add_entity(sheep).expect("a sheep");
        w.update_entities();
        w.entities.get(&id).is_some_and(|e| !e.dead).to_string()
    }

    /// The mobs `passes` runs of SpawnerAnimals make at `time`, by day or by night, the
    /// world's own caps kept.
    fn spawned(&mut self, rules: &Rules, time: i64, passes: usize) -> BTreeMap<String, usize> {
        let w = self.set(rules);
        w.time = time;
        w.sky_subtracted = if time % 24000 > 13000 { 11 } else { 0 };
        for _ in 0..passes {
            w.spawn_mobs();
        }
        let mut count = BTreeMap::new();
        for living in w.entities.values().filter_map(|e| e.living()) {
            *count.entry(format!("{:?}", living.species)).or_insert(0) += 1;
        }
        count
    }

    /// How many of a kind of mob there are after a while of trying.
    pub fn cap(&mut self, rules: &Rules, kinds: &[&str]) -> usize {
        // With no more than one kind tried, neither crowds the other out.
        let night = kinds.contains(&"Zombie");
        let time = if night { 18000 } else { 6000 };
        let count = self.spawned(rules, time, 60);
        kinds.iter().filter_map(|kind| count.get(*kind)).sum()
    }

    /// The animals made by thirty tries at a tick that is no 400th.
    pub fn animal_interval(&mut self, rules: &Rules) -> usize {
        let count = self.spawned(rules, 6001, 30);
        let animals = ["Sheep", "Pig", "Cow", "Chicken", "Squid"];
        animals.iter().filter_map(|kind| count.get(*kind)).sum()
    }

    /// How many of `species` are made where its kind lives, no other let spawn and the caps
    /// out of the way, under what the rules say of it.
    pub fn mob(&mut self, rules: &Rules, species: Species, passes: usize) -> usize {
        let mut rules = rules.clone();
        let m = &mut rules.mobs;
        (m.cap_monster, m.cap_creature, m.cap_water) = (1000, 1000, 1000);
        // Weighed against one other, so that a share is a share.
        let rival = match species {
            Species::Pig | Species::Sheep | Species::Chicken | Species::Wolf => Species::Cow,
            Species::Cow => Species::Pig,
            Species::Zombie => Species::Creeper,
            Species::Squid => Species::Squid,
            Species::Ghast => Species::PigZombie,
            Species::PigZombie => Species::Ghast,
            Species::Mooshroom => Species::Cow,
            Species::MagmaCube => Species::PigZombie,
            _ => Species::Zombie,
        };
        for other in ALL {
            let mob = rule_mut(&mut rules.mobs, other);
            mob.enabled &= other == species || other == rival;
        }
        let nether = matches!(
            species,
            Species::Ghast | Species::PigZombie | Species::MagmaCube
        );
        let slime = species == Species::Slime;
        if slime {
            self.slime_cellar();
        }
        let w = self.set(&rules);
        let day = matches!(
            species,
            Species::Pig | Species::Sheep | Species::Cow | Species::Chicken | Species::Wolf | Species::Squid | Species::Mooshroom
        );
        (w.time, w.sky_subtracted) = if day { (6000, 0) } else { (18000, 11) };
        // The Nether's lists are asked for by the player's dimension; the land is as good.
        w.player.dimension = if nether { -1 } else { 0 };
        for _ in 0..passes {
            w.spawn_mobs();
        }
        w.player.dimension = 0;
        (w.entities.values().filter_map(|e| e.living()))
            .filter(|living| living.species == species)
            .count()
    }

    /// Ghasts or pigmen in the Overworld, whose lists have none of their own.
    pub fn visitor(&mut self, rules: &Rules, species: Species) -> usize {
        let mut rules = rules.clone();
        rules.mobs.cap_monster = 1000;
        for other in ALL {
            rule_mut(&mut rules.mobs, other).enabled = other == species;
        }
        let w = self.set(&rules);
        for _ in 0..60 {
            w.spawn_mobs();
        }
        w.entities.len()
    }

    /// Rooms below 16 in the slime chunks about the player: the land has few of its own.
    fn slime_cellar(&mut self) {
        let w = &mut self.world;
        let seed = w.save.seed();
        let (cx, cz) = current_chunk(w.player.feet);
        for x in cx - 7..=cx + 7 {
            for z in cz - 7..=cz + 7 {
                let corner = IVec3::new(x * 16, 8, z * 16);
                if !crate::world_mobs::slime_chunk(seed, x, z)
                    || !w.terrain.chunks.contains_key(&(x, z))
                    || w.terrain.block(corner + IVec3::new(8, 1, 8)) == block::AIR
                {
                    continue;
                }
                for (i, k) in (0..16).flat_map(|i| (0..16).map(move |k| (i, k))) {
                    w.set_block(corner + IVec3::new(i, 0, k), block::STONE, 0);
                    for j in 1..5 {
                        w.set_block(corner + IVec3::new(i, j, k), block::AIR, 0);
                    }
                }
            }
        }
        light_queue::drain(w);
    }
}

pub(crate) const ALL: [Species; 16] = [
    Species::Pig,
    Species::Sheep,
    Species::Cow,
    Species::Chicken,
    Species::Wolf,
    Species::Squid,
    Species::Zombie,
    Species::Skeleton,
    Species::Spider,
    Species::Creeper,
    Species::Slime,
    Species::Ghast,
    Species::PigZombie,
    Species::Enderman,
    Species::Mooshroom,
    Species::MagmaCube,
];

/// A mob's rule, by the mob.
pub(crate) fn rule_mut(mobs: &mut crate::rules::Mobs, species: Species) -> &mut Mob {
    match species {
        Species::Pig => &mut mobs.pig,
        Species::Sheep => &mut mobs.sheep,
        Species::Cow => &mut mobs.cow,
        Species::Chicken => &mut mobs.chicken,
        Species::Wolf => &mut mobs.wolf,
        Species::Squid => &mut mobs.squid,
        Species::Zombie => &mut mobs.zombie,
        Species::Skeleton => &mut mobs.skeleton,
        Species::Spider => &mut mobs.spider,
        Species::Creeper => &mut mobs.creeper,
        Species::Slime => &mut mobs.slime,
        Species::Ghast => &mut mobs.ghast,
        Species::PigZombie => &mut mobs.zombie_pigman,
        Species::Enderman => &mut mobs.enderman,
        Species::Mooshroom => &mut mobs.mooshroom,
        Species::MagmaCube => &mut mobs.magma_cube,
        #[allow(unreachable_patterns)]
        other => unreachable!("{other:?} has no weight of the rules'"),
    }
}
