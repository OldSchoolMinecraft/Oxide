//! SinglePlayerCommands on the world: what its settings change each tick
//! (PlayerHelper.afterUpdate and EntityPlayerSP's overrides), and its commands' work on
//! blocks, entities and the player.
use super::*;
use crate::world_mobs::Species;

/// SinglePlayerCommands' settings the world follows. The defaults are Beta's own.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Cheats {
    pub(crate) damage: bool,
    pub(crate) fall_damage: bool,
    pub(crate) water_damage: bool,
    pub(crate) fire_immune: bool,
    pub(crate) keep_items: bool,
    pub(crate) infinite_items: bool,
    pub(crate) instant_kill: bool,
    /// harvestitems: off, items that aren't the player's own vanish as they appear.
    pub(crate) drops: bool,
    pub(crate) mobs_frozen: bool,
    pub(crate) mob_damage: bool,
    pub(crate) water_movement: bool,
    /// Ticks the clock moves on each tick beyond its own.
    pub(crate) time_speed: i32,
}

impl Default for Cheats {
    fn default() -> Self {
        Self {
            damage: true,
            fall_damage: true,
            water_damage: true,
            fire_immune: false,
            keep_items: false,
            infinite_items: false,
            instant_kill: false,
            drops: true,
            mobs_frozen: false,
            mob_damage: true,
            water_movement: true,
            time_speed: 0,
        }
    }
}

/// An EntityList class, as killall and spawn name them; `instanceof` decides what's one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Class {
    Entity,
    Item,
    Arrow,
    Snowball,
    Painting,
    PrimedTnt,
    FallingSand,
    Minecart,
    Boat,
    /// EntityLiving ("Mob").
    Living,
    /// EntityMob ("Monster").
    Monster,
    Species(Species),
    /// EntityGiantZombie, which Oxide has no mob for.
    Giant,
}

/// EntityList's names and IDs.
const CLASSES: &[(&str, i32, Class)] = &[
    ("Item", 1, Class::Item),
    ("Painting", 9, Class::Painting),
    ("Arrow", 10, Class::Arrow),
    ("Snowball", 11, Class::Snowball),
    ("PrimedTnt", 20, Class::PrimedTnt),
    ("FallingSand", 21, Class::FallingSand),
    ("Minecart", 40, Class::Minecart),
    ("Boat", 41, Class::Boat),
    ("Mob", 48, Class::Living),
    ("Monster", 49, Class::Monster),
    ("Creeper", 50, Class::Species(Species::Creeper)),
    ("Skeleton", 51, Class::Species(Species::Skeleton)),
    ("Spider", 52, Class::Species(Species::Spider)),
    ("Giant", 53, Class::Giant),
    ("Zombie", 54, Class::Species(Species::Zombie)),
    ("Slime", 55, Class::Species(Species::Slime)),
    ("Ghast", 56, Class::Species(Species::Ghast)),
    ("PigZombie", 57, Class::Species(Species::PigZombie)),
    ("Pig", 90, Class::Species(Species::Pig)),
    ("Sheep", 91, Class::Species(Species::Sheep)),
    ("Cow", 92, Class::Species(Species::Cow)),
    ("Chicken", 93, Class::Species(Species::Chicken)),
    ("Squid", 94, Class::Species(Species::Squid)),
    ("Wolf", 95, Class::Species(Species::Wolf)),
    ("Enderman", 58, Class::Species(Species::Enderman)),
    ("CaveSpider", 59, Class::Species(Species::CaveSpider)),
    ("Silverfish", 60, Class::Species(Species::Silverfish)),
    ("MushroomCow", 96, Class::Species(Species::Mooshroom)),
    ("SnowMan", 97, Class::Species(Species::SnowGolem)),
    ("Villager", 120, Class::Species(Species::Villager)),
    ("Blaze", 61, Class::Species(Species::Blaze)),
    ("LavaSlime", 62, Class::Species(Species::MagmaCube)),
];

/// The classes there are: those of what came after Beta 1.7.3 (`Species::late`) only in a
/// world that knows it.
fn classes() -> impl Iterator<Item = &'static (&'static str, i32, Class)> {
    let known = crate::late::known();
    (CLASSES.iter()).filter(move |c| known || !matches!(c.2, Class::Species(s) if s.late()))
}

impl Class {
    /// PlayerHelper.getEntity, ignoring case.
    pub(crate) fn named(name: &str) -> Option<Self> {
        classes()
            .find(|c| c.0.eq_ignore_ascii_case(name))
            .map(|c| c.2)
    }
    /// EntityList's ID mapping.
    pub(crate) fn by_id(id: i32) -> Option<Self> {
        classes().find(|c| c.1 == id).map(|c| c.2)
    }
    /// The mobs spawn can make, with their names and IDs: Beta's in ID order, then, in a
    /// world that knows what came after, the later ones.
    pub(crate) fn spawnable() -> impl Iterator<Item = (&'static str, i32, Species)> {
        classes().filter_map(|&(name, id, class)| match class {
            Class::Species(s) => Some((name, id, s)),
            _ => None,
        })
    }
    /// `instanceof`: whether an entity of `kind` is one of this class.
    pub(super) fn holds(self, kind: &Kind) -> bool {
        let species = match kind {
            Kind::Mob(l) => Some(l.species),
            _ => None,
        };
        match self {
            Class::Entity => true,
            Class::Item => matches!(kind, Kind::Item { .. }),
            Class::Arrow => matches!(kind, Kind::Arrow(_)),
            Class::Snowball => matches!(kind, Kind::Thrown { egg: false, .. }),
            Class::Painting => matches!(kind, Kind::Painting { .. }),
            Class::PrimedTnt => matches!(kind, Kind::Tnt { .. }),
            Class::FallingSand => matches!(kind, Kind::Falling { .. }),
            Class::Minecart => matches!(kind, Kind::Minecart(_)),
            Class::Boat => matches!(kind, Kind::Boat(_)),
            Class::Living => species.is_some(),
            Class::Monster => species.is_some_and(Species::monster),
            // EntityPigZombie extends EntityZombie.
            Class::Species(Species::Zombie) => {
                matches!(species, Some(Species::Zombie | Species::PigZombie))
            }
            // EntityCaveSpider extends EntitySpider, and EntityMooshroom EntityCow.
            Class::Species(Species::Spider) => {
                matches!(species, Some(Species::Spider | Species::CaveSpider))
            }
            Class::Species(Species::Cow) => {
                matches!(species, Some(Species::Cow | Species::Mooshroom))
            }
            Class::Species(s) => species == Some(s),
            Class::Giant => false,
        }
    }
}

/// Which mobs killnpc takes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Npcs {
    Living,
    /// EntityAnimal.
    Animals,
    /// IMob.
    Monsters,
}

impl LocalWorld {
    /// PlayerHelper.afterUpdate and the overrides that act each tick.
    pub(super) fn cheat_tick(&mut self) {
        let c = self.cheats;
        // damage off: hurtTime and heartsLife are reset, so every hit is a fresh one.
        if !c.damage {
            self.life.hearts = 0;
        }
        if c.time_speed != 0 {
            self.time += i64::from(c.time_speed);
        }
        if !c.drops {
            let near = self.player_box().inflate(DVec3::splat(128.));
            for entity in self.entities.values_mut() {
                if let Kind::Item { age, .. } = entity.kind
                    && age >= 0
                    && entity.bounds().intersects(near)
                {
                    entity.dead = true;
                }
            }
        }
        if c.mobs_frozen || !c.mob_damage {
            for mob in self.entities.values_mut() {
                let (previous, position) = (mob.previous, mob.position);
                let Kind::Mob(l) = &mut mob.kind else {
                    continue;
                };
                // EntityCreature's attackTime holds off its hits and shots; a creeper's fuse
                // never starts.
                if !matches!(l.species, Species::Slime | Species::Ghast) {
                    l.attack_time = 20;
                }
                if l.species == Species::Creeper {
                    l.fuse = -1;
                }
                if c.mobs_frozen && previous != position {
                    mob.position = previous;
                }
                if c.mobs_frozen {
                    mob.motion.velocity = DVec3::ZERO;
                }
            }
        }
        if c.infinite_items {
            for stack in self.player.slots[9..45].iter_mut().flatten() {
                stack.count = crate::registry::max_stack(stack.id);
            }
        }
    }

    /// The player's posY, at the eyes.
    pub(crate) fn eye_position(&self) -> DVec3 {
        self.eyes()
    }
    /// WorldInfo.setSpawn, kept in level.dat.
    pub(crate) fn set_spawn_point(&mut self, spawn: IVec3) {
        self.spawn = spawn;
        self.save.set_spawn(spawn);
    }

    /// The player's eyes (posY) and where it looks.
    fn eyes_and_look(&self) -> (DVec3, DVec3) {
        let radians = std::f32::consts::PI / 180.;
        let (yaw, pitch) = (self.player.yaw, self.player.pitch);
        let (z, x) = (
            java_cos(-yaw * radians - std::f32::consts::PI),
            java_sin(-yaw * radians - std::f32::consts::PI),
        );
        let (horizontal, y) = (-java_cos(-pitch * radians), java_sin(-pitch * radians));
        let look = DVec3::new(
            f64::from(x * horizontal),
            f64::from(y),
            f64::from(z * horizontal),
        );
        (self.eyes(), look)
    }
    /// Entity.rayTrace(distance): the point where the look meets a block.
    pub(crate) fn look_point(&self, distance: f64) -> Option<DVec3> {
        let (eyes, look) = self.eyes_and_look();
        let hit = crate::targeting::trace(&self.terrain, eyes, eyes + look * distance, false)?;
        Some(eyes + look * hit.distance)
    }

    /// World.getCollidingBoundingBoxes is empty for the player with its eyes at `eyes`.
    pub(crate) fn player_fits(&self, eyes: DVec3) -> bool {
        let body = crate::player::body(eyes - DVec3::Y * crate::commands::eye_offset());
        crate::world_mobs::colliders(&self.terrain, body).is_empty()
    }

    /// Moves the player, its feet at `feet`, for the session's movement.
    pub(crate) fn put_player(&mut self, feet: DVec3) {
        self.player.feet = feet;
        self.moved = Some(feet);
    }

    /// SPC's home: EntityPlayer.setLocationAndAngles over the spawn, then
    /// preparePlayerToSpawn, which lifts it clear of blocks and heals it.
    pub(crate) fn go_home(&mut self) {
        let spawn = self.spawn.as_dvec3();
        let mut eyes = DVec3::new(spawn.x + 0.5, spawn.y + 1., spawn.z + 0.5)
            + DVec3::Y * crate::commands::eye_offset();
        while eyes.y > 0. && !self.player_fits(eyes) {
            eyes.y += 1.;
        }
        self.player.yaw = 0.;
        self.player.pitch = 0.;
        self.player.health = 20;
        self.life.death_time = 0;
        self.put_player(eyes - DVec3::Y * crate::commands::eye_offset());
        self.knocked = Some(DVec3::ZERO);
    }

    /// kill: attackEntityFrom(player, Integer.MAX_VALUE), by enough to take any health
    /// through any armour.
    pub(crate) fn kill_player(&mut self) {
        let armour = i32::from(crate::inventory::armor(&self.player.slots));
        let amount = (i32::from(self.player.health) + 1) * 25 / (25 - armour).max(1) + 25;
        let at = self.player.feet;
        self.attack_unstoppably(
            Some(Attacker {
                at,
                who: Some(Target::Player),
            }),
            amount,
        );
    }
    /// health: EntityLiving.health set outright.
    pub(crate) fn set_health(&mut self, health: i16) {
        self.player.health = health;
    }
    /// heal: EntityLiving.heal.
    pub(crate) fn heal_by(&mut self, amount: i32) {
        self.heal(amount.clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16);
    }

    /// killnpc: EntityLiving.damageEntity(Integer.MAX_VALUE) on the mobs near the eyes, which
    /// die where they are with no loot.
    pub(crate) fn kill_npcs(&mut self, range: f64, which: Npcs) {
        let near = BoundingBox {
            min: self.eyes() - DVec3::splat(range),
            max: self.eyes() + DVec3::splat(range),
        };
        for mob in self.entities.values_mut() {
            if !mob.bounds().intersects(near) {
                continue;
            }
            let Kind::Mob(l) = &mut mob.kind else {
                continue;
            };
            let take = match which {
                Npcs::Living => true,
                Npcs::Animals => matches!(
                    l.species,
                    Species::Pig
                        | Species::Sheep
                        | Species::Cow
                        | Species::Chicken
                        | Species::Wolf
                        | Species::Mooshroom
                ),
                Npcs::Monsters => l.species.hostile(),
            };
            if take {
                l.health = l.health.saturating_sub(i32::MAX);
            }
        }
    }
    /// killall: setEntityDead on every entity of the class but the player. How many.
    pub(crate) fn kill_all(&mut self, class: Class) -> usize {
        let mut killed = 0;
        for entity in self.entities.values_mut() {
            if !entity.dead && class.holds(&entity.kind) {
                entity.dead = true;
                killed += 1;
            }
        }
        killed
    }
    /// removedrops: the items near the eyes are gone.
    pub(crate) fn remove_drops(&mut self, range: f64) {
        let near = BoundingBox {
            min: self.eyes() - DVec3::splat(range),
            max: self.eyes() + DVec3::splat(range),
        };
        for entity in self.entities.values_mut() {
            if matches!(entity.kind, Kind::Item { .. }) && entity.bounds().intersects(near) {
                entity.dead = true;
            }
        }
    }
    /// defuse: primed TNT near the eyes turns back into a TNT item where it was (EntityItem's
    /// constructor: no pickup delay).
    pub(crate) fn defuse(&mut self, range: f64) {
        let near = BoundingBox {
            min: self.eyes() - DVec3::splat(range),
            max: self.eyes() + DVec3::splat(range),
        };
        let primed: Vec<i32> = self
            .entities
            .iter()
            .filter(|(_, e)| {
                !e.dead && matches!(e.kind, Kind::Tnt { .. }) && e.bounds().intersects(near)
            })
            .map(|(&id, _)| id)
            .collect();
        for id in primed {
            let at = self.entities[&id].position;
            self.entities.get_mut(&id).expect("listed").dead = true;
            let tnt = ItemStack {
                id: block::TNT.into(),
                count: 1,
                damage: 0,
                enchants: Default::default(),
            };
            self.new_item(at, tnt, None, 0);
        }
    }
    /// extinguish: fire in the cube around the feet's block, `size` out from it each way
    /// (one less on the low side, as SPC's loops mirror from zero).
    pub(crate) fn extinguish(&mut self, size: i32) {
        let centre = self.eyes().floor().as_ivec3();
        let mut fires = Vec::new();
        for dy in 0..size {
            if centre.y - dy < 0 || centre.y + dy > 128 {
                continue;
            }
            for dx in 0..size {
                for dz in 0..size {
                    for (sx, sy, sz) in [
                        (1, 1, 1),
                        (-1, 1, 1),
                        (-1, 1, -1),
                        (1, 1, -1),
                        (1, -1, 1),
                        (-1, -1, 1),
                        (-1, -1, -1),
                        (1, -1, -1),
                    ] {
                        let p = centre + IVec3::new(sx * dx, sy * dy, sz * dz);
                        if self.terrain.block(p) == block::FIRE {
                            fires.push(p);
                        }
                    }
                }
            }
        }
        fires.sort_unstable_by_key(|p| (p.x, p.y, p.z));
        fires.dedup();
        for p in fires {
            self.set_block(p, block::AIR, 0);
        }
        self.player.fire = 0;
    }
    /// biome: WorldChunkManager.getBiomeGenAt((int) posX, (int) posZ), which is Hell
    /// throughout the Nether (WorldProviderHell).
    pub(crate) fn biome_name(&self) -> &'static str {
        if self.in_nether() {
            return "Hell";
        }
        if self.in_end() {
            return "Sky";
        }
        let eyes = self.eyes();
        let climate = &self.terrain.lighting.climate;
        climate.described(eyes.x as i32, eyes.z as i32).0
    }
    /// platform: glass two blocks under the eyes' block.
    pub(crate) fn platform(&mut self) {
        let p = self.eyes().floor().as_ivec3() - IVec3::Y * 2;
        self.set_block(p, block::GLASS, 0);
    }
    /// explode: World.createExplosion(player, posX, posY, posZ, size).
    pub(crate) fn explode_at_player(&mut self, size: f32) {
        let eyes = self.eyes();
        self.explode(eyes, size, None, false);
    }
    /// spawn: the mob's constructor, at `feet` facing `yaw`, joining the world as it is
    /// (no SpawnerAnimals.creatureSpecificInit: white sheep, no jockeys).
    pub(crate) fn spawn_mob(&mut self, species: Species, feet: DVec3, yaw: f32) -> bool {
        let seed = self.seed_entity();
        let mut mob = crate::world_mobs::new_mob(species, feet, seed, self);
        (mob.yaw, mob.pitch) = (yaw, 0.);
        mob.previous = mob.position;
        self.add_entity(mob).is_some()
    }
}
