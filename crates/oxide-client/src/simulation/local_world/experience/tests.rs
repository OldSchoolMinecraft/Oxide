use super::*;
use crate::world_mobs::{Species, new_mob};

/// A world of Beta's land with an empty stone floor under the player at y 100, experience and
/// enchanting on or off. Its folder goes when the test is done with it.
pub(in crate::simulation::local_world) struct Flat {
    pub world: LocalWorld,
    pub feet: DVec3,
    dir: std::path::PathBuf,
}

pub(in crate::simulation::local_world) fn rules(experience: bool, enchanting: bool) -> Rules {
    let mut rules = Rules::default();
    rules.mechanics.experience = experience;
    if enchanting {
        let late = rules.mechanics.late;
        rules.mechanics.late = late.with(crate::late::Group::Enchanting);
    }
    rules
}

impl Flat {
    pub fn new(tag: &str, rules: &Rules) -> Result<Self> {
        let dir =
            std::env::temp_dir().join(format!("oxide-{tag}-{}-{}", std::process::id(), clock()));
        let cancel = AtomicBool::new(false);
        let mut world = LocalWorld::open_seeded(&dir, "Flat", "173", 2, rules, &cancel, 173)?;
        let column = world.player.feet.floor().as_ivec3();
        for (x, z) in (-6..=6).flat_map(|x| (-6..=6).map(move |z| (x, z))) {
            for y in 100..=108 {
                let id = if y == 100 { block::STONE } else { block::AIR };
                world.set_block(IVec3::new(column.x + x, y, column.z + z), id, 0);
            }
        }
        let feet = DVec3::new(f64::from(column.x) + 0.5, 101., f64::from(column.z) + 0.5);
        world.player.feet = feet;
        world.entities.clear();
        world.difficulty = 1;
        Ok(Self { world, feet, dir })
    }

    /// Only the entities' part of a tick, so that nothing else joins them.
    pub fn tick(&mut self, ticks: usize) {
        for _ in 0..ticks {
            self.world.player.feet = self.feet;
            self.world.centre = current_chunk(self.feet);
            self.world.update_entities();
        }
    }

    pub fn mob(&mut self, species: Species, away: f64) -> i32 {
        let seed = self.world.seed_entity();
        let at = self.feet + DVec3::X * away;
        let mob = new_mob(species, at, seed, &mut self.world);
        self.world.add_entity(mob).expect("a loaded chunk")
    }

    pub fn orbs(&self) -> Vec<i32> {
        (self.world.entities.values())
            .filter_map(|e| match e.kind {
                Kind::Orb { value, .. } => Some(value),
                _ => None,
            })
            .collect()
    }
}

impl Drop for Flat {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[test]
fn late_levels_are_release_ones() {
    let mut own = Experience::default();
    // xpBarCap: 7, 10, 14, 17, 21, 24.
    for (level, cap) in [7, 10, 14, 17, 21, 24].into_iter().enumerate() {
        assert_eq!((own.level, own.cap()), (level as i32, cap));
        own.add(cap);
    }
    assert_eq!((own.level, own.total), (6, 93));
    let mut own = Experience::default();
    // Several levels at once go by the first one's length, as in Java.
    own.add(24);
    assert_eq!(own.level, 3);
    assert!((own.progress - 3. / 7.).abs() < 1e-5);
    let parts = |mut amount: i32| {
        let mut parts = Vec::new();
        while amount > 0 {
            parts.push(split(amount));
            amount -= parts[parts.len() - 1];
        }
        parts
    };
    assert_eq!(parts(100), [73, 17, 7, 3]);
    assert_eq!(parts(5), [3, 1, 1]);
    assert_eq!([1, 3, 7, 2477].map(picture), [0, 1, 2, 10]);
}

#[test]
fn late_mobs_the_player_kills_leave_experience() -> Result<()> {
    for on in [true, false] {
        let mut flat = Flat::new("late-xp-mob", &rules(on, false))?;
        let mut inventory = Inventory::default();
        inventory.slots[36] = Some(ItemStack {
            id: 276,
            count: 1,
            damage: 0,
            enchants: Default::default(),
        });
        // Out of an orb's reach of the player, but for the blow.
        let zombie = flat.mob(Species::Zombie, 3.);
        for _ in 0..4 {
            flat.world.attack_entity(zombie, &mut inventory);
            if let Some(mob) = flat.world.entities.get_mut(&zombie) {
                mob.living_mut().hearts_reset();
                // Kept on the floor: the blows would throw it off.
                mob.motion.velocity = DVec3::ZERO;
            }
        }
        assert!(!flat.world.entities[&zombie].alive());
        flat.tick(20);
        let orbs = flat.orbs();
        assert_eq!(orbs.iter().sum::<i32>(), if on { 5 } else { 0 }, "{orbs:?}");
        // They come to the player and are taken, two ticks apart.
        flat.tick(200);
        assert!(flat.orbs().is_empty());
        let own = flat.world.player.experience;
        assert_eq!((own.total, own.level), (if on { 5 } else { 0 }, 0));
        // One that dies of a fall leaves none.
        let pig = flat.mob(Species::Pig, 3.);
        let mut mob = flat.world.entities.remove(&pig).expect("a pig");
        mob.attack_mob(None, 100, &mut flat.world);
        flat.world.entities.insert(pig, mob);
        flat.tick(22);
        assert!(flat.orbs().is_empty());
    }
    Ok(())
}

#[test]
fn late_death_spills_the_levels() -> Result<()> {
    for on in [true, false] {
        let mut flat = Flat::new("late-xp-death", &rules(on, false))?;
        flat.world.player.experience.level = 5;
        flat.world.kill_player();
        flat.tick(19);
        assert!(flat.orbs().is_empty());
        flat.tick(1);
        assert_eq!(flat.orbs().iter().sum::<i32>(), if on { 35 } else { 0 });
        flat.world.respawn()?;
        // Without the rule what was once earned is left alone.
        assert_eq!(flat.world.player.experience.level, if on { 0 } else { 5 });
    }
    Ok(())
}

#[test]
fn late_experience_and_orbs_are_saved() -> Result<()> {
    let mut flat = Flat::new("late-xp-save", &rules(true, false))?;
    flat.world.player.experience.add(24);
    let own = flat.world.player.experience;
    flat.world.drop_experience(flat.feet, 17);
    let (_, orb) = flat.world.entities.iter().next().expect("an orb");
    let back = Entity::from_nbt(&orb.to_nbt(), 1).expect("an orb");
    assert!(matches!(
        back.kind,
        Kind::Orb {
            value: 17,
            health: 5,
            ..
        }
    ));
    flat.world.entities.clear();
    flat.world.save(true)?;
    let read = Save::open(&flat.dir)?.load_player()?.expect("a player");
    assert_eq!(read.experience, own);
    Ok(())
}
