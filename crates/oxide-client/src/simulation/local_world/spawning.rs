//! SpawnerAnimals: where and when animals and monsters spawn.

use super::*;
use crate::{
    rules::{Biomes, Mob, Mobs},
    world_mobs::Species,
};

/// One SpawnListEntry as a pass draws from it: the mob, its weight, and the fewest and the
/// most hops of one of its packs.
type Listed = (Species, i32, i32, i32);

/// The rule of a mob that spawns by itself.
fn rule(mobs: &Mobs, species: Species) -> &Mob {
    match species {
        Species::Pig => &mobs.pig,
        Species::Sheep => &mobs.sheep,
        Species::Cow => &mobs.cow,
        Species::Chicken => &mobs.chicken,
        Species::Wolf => &mobs.wolf,
        Species::Squid => &mobs.squid,
        Species::Zombie => &mobs.zombie,
        Species::Skeleton => &mobs.skeleton,
        Species::Spider => &mobs.spider,
        Species::Creeper => &mobs.creeper,
        Species::Slime => &mobs.slime,
        Species::Ghast => &mobs.ghast,
        Species::PigZombie => &mobs.zombie_pigman,
        Species::Enderman => &mobs.enderman,
        Species::Mooshroom => &mobs.mooshroom,
        Species::MagmaCube => &mobs.magma_cube,
        // These are in no list of BiomeGenBase's: only a fortress has blazes (`nether_mobs`).
        Species::Silverfish
        | Species::CaveSpider
        | Species::SnowGolem
        | Species::Villager
        | Species::Blaze => &UNLISTED,
    }
}

/// The rule of a mob that never spawns by itself.
static UNLISTED: Mob = Mob {
    enabled: false,
    weight: 0,
    group_min: 4,
    group_max: 4,
    biomes: Biomes::Default,
};

/// The pack a mob's SpawnListEntry asks for. performSpawning never reads it and hops four
/// times whatever it says, so a rule that has this size is drawn as Java draws it.
fn own_pack(species: Species) -> (i32, i32) {
    match species {
        Species::Enderman => (1, 4),
        Species::Mooshroom => (4, 8),
        _ => (4, 4),
    }
}

impl LocalWorld {
    /// Whether the rules let this mob spawn by itself. Only that is theirs to say: a mob
    /// spawner, an egg thrown and the spawn command make a mob whatever its rule.
    pub(super) fn spawns_naturally(&self, species: Species) -> bool {
        rule(&self.rules.mobs, species).enabled
    }

    /// BiomeGenBase.getSpawnableList for a pass in the chunk, as the rules have it: the
    /// lists of Beta 1.7.3 in their order, without the mobs that are off or that the rules
    /// keep to other biomes. With the default rules these are Beta's lists themselves; a mob
    /// taken out of one changes what every draw from that list comes to. A mob's biomes say
    /// nothing in the Nether, which has none; but the Nether's own two, where the rules name
    /// biomes for them, come at the end of the monsters' list there.
    fn spawn_list(&self, pass: Pass, cx: i32, cz: i32) -> ([Listed; 9], usize) {
        let nether = self.in_nether();
        // BiomeGenMushroomIsland has mooshrooms and nothing else, where there are any.
        let mushrooms = self.rules.mobs.mooshroom.enabled
            && !nether
            && (self.generator.land.as_ref())
                .is_some_and(|land| matches!(land.biome_at(cx * 16, cz * 16), 14 | 15));
        let kinds: &[Species] = match pass {
            Pass::Creature if mushrooms => &[Species::Mooshroom],
            _ if mushrooms => &[],
            // BiomeGenEnd: endermen alone.
            Pass::Monster if self.player.dimension == 1 => &[Species::Enderman],
            _ if self.player.dimension == 1 => &[],
            // BiomeGenHell: ghasts and zombie pigmen, and nothing else; Release 1.0's has
            // magma cubes.
            Pass::Monster if nether => &[Species::Ghast, Species::PigZombie, Species::MagmaCube],
            _ if nether => &[],
            Pass::Monster => &[
                Species::Spider,
                Species::Zombie,
                Species::Skeleton,
                Species::Creeper,
                Species::Slime,
                Species::Enderman,
            ],
            Pass::Water => &[Species::Squid],
            // BiomeGenForest and BiomeGenTaiga add the wolf: the default rule of its biomes.
            Pass::Creature => &[
                Species::Sheep,
                Species::Pig,
                Species::Chicken,
                Species::Cow,
                Species::Wolf,
                Species::Mooshroom,
            ],
        };
        let mut list = [(Species::Pig, 0, 4, 4); 9];
        let mut listed = 0;
        let mut biome = None;
        let visitors: &[Species] = if !nether
            && !mushrooms
            && self.player.dimension != 1
            && pass == Pass::Monster
        {
            &[Species::Ghast, Species::PigZombie]
        } else {
            &[]
        };
        let visitors = (visitors.iter())
            .filter(|species| matches!(rule(&self.rules.mobs, **species).biomes, Biomes::Only(_)));
        for &species in kinds.iter().chain(visitors) {
            let mob = rule(&self.rules.mobs, species);
            if !mob.enabled {
                continue;
            }
            // A mooshroom's own biome is the mushroom island.
            if species == Species::Mooshroom && !mushrooms && mob.biomes == Biomes::Default {
                continue;
            }
            if !nether && let Biomes::Only(only) = &mob.biomes {
                let here = *biome
                    .get_or_insert_with(|| block_update::Level::biome(self, cx * 16, cz * 16));
                if !only.contains(&here) {
                    continue;
                }
            }
            list[listed] = (species, mob.weight, mob.group_min, mob.group_max);
            listed += 1;
        }
        (list, listed)
    }

    /// SpawnerAnimals.performSpawning, for monsters (not in Peaceful) and then animals. In the
    /// 17 by 17 chunks around the player, roughly in the order Java's HashSet gives them, while
    /// there are no more of the kind than 70 (monsters) or 15 per 256 of those chunks: a kind
    /// by the biome's weights, a random point in the chunk with air, then three groups of four
    /// hops of up to 5 blocks, each spawning where the mob could stand and its getCanSpawnHere
    /// allows, at least 24 blocks from the player and the spawn point, up to four a chunk.
    /// The caps, the lists and the packs are the rules'; those numbers are Beta 1.7.3's.
    pub(super) fn spawn_mobs(&mut self) {
        // A dimension a mod added has none of Beta's creatures.
        if crate::content::dimension(self.player.dimension).is_some() {
            return;
        }
        let eyes = self.eyes();
        let centre = IVec3::new(
            (eyes.x / 16.).floor() as i32,
            0,
            (eyes.z / 16.).floor() as i32,
        );
        let mut chunks = Vec::new();
        for dx in -8..=8 {
            for dz in -8..=8 {
                chunks.push((centre.x + dx, centre.z + dz));
            }
        }
        // ChunkCoordIntPair.hashCode, in a HashSet grown to 512 buckets (Java 8 turns buckets of
        // 9 or more into trees, whose order this doesn't follow; World.rand is unseeded anyway).
        let hash = |&(x, z): &(i32, i32)| {
            let h = (if x < 0 { i32::MIN } else { 0 })
                | (x & 32767) << 16
                | (if z < 0 { 32768 } else { 0 })
                | z & 32767;
            let h = h as u32;
            (h ^ h >> 16) & 511
        };
        chunks.sort_by_key(hash);
        // EnumCreatureType: monsters, creatures and water creatures, in that order.
        for pass in [Pass::Monster, Pass::Creature, Pass::Water] {
            if pass == Pass::Monster && self.difficulty == 0 {
                continue;
            }
            // World.tick of Beta 1.8: the peaceful kinds, animals and squid, are tried only
            // every 400th tick of the world's time. Beta 1.7.3 tries them every tick.
            let interval = i64::from(self.rules.mobs.animal_spawn_interval);
            if pass != Pass::Monster && interval > 1 && self.time % interval != 0 {
                continue;
            }
            let count = self
                .entities
                .values()
                .filter(|e| e.living().is_some_and(|l| Pass::of(l.species) == pass))
                // EnumCreatureType counts EntityAnimal: a golem and a villager are none.
                .filter(|e| {
                    !(e.living()).is_some_and(|l| {
                        matches!(l.species, Species::SnowGolem | Species::Villager)
                    })
                })
                .filter(|e| simulated(self.centre, chunk_of(e.position.floor().as_ivec3())))
                .count();
            // EnumCreatureType.maxNumberOfCreature.
            let cap = match pass {
                Pass::Monster => self.rules.mobs.cap_monster,
                Pass::Creature => self.rules.mobs.cap_creature,
                Pass::Water => self.rules.mobs.cap_water,
            };
            // Java's count is held up to the cap, which would let the first few come at none.
            if cap > 0 && count <= cap as usize * chunks.len() / 256 {
                self.spawn_kind(pass, &chunks);
            }
        }
    }

    /// One pass of SpawnerAnimals.performSpawning over `chunks`.
    fn spawn_kind(&mut self, pass: Pass, chunks: &[(i32, i32)]) {
        let eyes = self.eyes();
        'chunks: for &(cx, cz) in chunks {
            let (list, listed) = self.spawn_list(pass, cx, cz);
            let list = &list[..listed];
            let total = list.iter().map(|listed| listed.1).sum::<i32>();
            // Nothing of this kind spawns here: in the Nether, or by the rules.
            if total <= 0 {
                continue;
            }
            let mut pick = self.random.int(total as u32) as i32;
            let mut kind = list[0];
            for &listed in list {
                pick -= listed.1;
                if pick < 0 {
                    kind = listed;
                    break;
                }
            }
            let (chosen, _, least, most) = kind;
            let fortress = pass == Pass::Monster && self.fortress_mobs();
            let start = IVec3::new(
                cx * 16 + self.random.int(16) as i32,
                self.random.int(128) as i32,
                cz * 16 + self.random.int(16) as i32,
            );
            let wanted = if pass == Pass::Water {
                crate::movement_environment::water(self.terrain.block(start))
            } else {
                self.terrain.block(start) == block::AIR
            };
            if !wanted {
                continue;
            }
            let mut count = 0;
            for _ in 0..3 {
                let mut p = start;
                let mut picked = None;
                // Beta 1.7.3's four. A pack of the rules' own size is drawn as Beta 1.8's
                // SpawnerAnimals.func_35957_a draws one, from the fewest to the most.
                let usual = [(4, 4), own_pack(chosen)].contains(&(least, most));
                let hops = if usual {
                    4
                } else {
                    least + self.random.int((1 + most - least).max(1) as u32) as i32
                };
                for _ in 0..hops {
                    p.x += self.random.int(6) as i32 - self.random.int(6) as i32;
                    p.y += self.random.int(1) as i32 - self.random.int(1) as i32;
                    p.z += self.random.int(6) as i32 - self.random.int(6) as i32;
                    let room = if pass == Pass::Water {
                        // In any liquid, without a solid block above.
                        block_update::liquid(self.terrain.block(p))
                            && !block_update::normal(self.terrain.block(p + IVec3::Y))
                    } else {
                        self.can_stand(p)
                    };
                    if !room {
                        continue;
                    }
                    let at = DVec3::new(
                        f64::from(p.x as f32 + 0.5),
                        f64::from(p.y as f32),
                        f64::from(p.z as f32 + 0.5),
                    );
                    if (eyes - at).length_squared() < 576. {
                        continue;
                    }
                    let from_spawn = (at.as_vec3() - self.spawn.as_vec3()).length_squared();
                    if from_spawn < 576. {
                        continue;
                    }
                    let species = if fortress {
                        *picked.get_or_insert_with(|| self.fortress_mob(p, chosen))
                    } else {
                        chosen
                    };
                    let seed = self.seed_entity();
                    let mut mob = crate::world_mobs::new_mob(species, at, seed, self);
                    mob.yaw = self.random.float() * 360.;
                    if !self.can_spawn(&mut mob) {
                        continue;
                    }
                    count += 1;
                    let id = self.add_entity(mob);
                    self.creature_init(species, id);
                    // getMaxSpawnedInChunk: 8 wolves, 1 ghast, 4 of anything else; and
                    // room for the largest pack the rules ask for, where they ask.
                    let limit = match species {
                        Species::Wolf => 8,
                        Species::Ghast => 1,
                        _ => 4,
                    };
                    let limit = if usual {
                        limit
                    } else {
                        limit.max(most)
                    };
                    if count >= limit {
                        continue 'chunks;
                    }
                }
            }
        }
    }

    /// SpawnerAnimals.creatureSpecificInit for the mob just added: a sheep's fleece; one
    /// spider in a hundred carries a skeleton.
    pub(super) fn creature_init(&mut self, species: Species, id: Option<i32>) {
        match species {
            Species::Spider => {
                if self.random.int(100) == 0
                    && let Some(id) = id
                {
                    let (at, yaw) = (self.entities[&id].position, self.entities[&id].yaw);
                    let seed = self.seed_entity();
                    let mut skeleton =
                        crate::world_mobs::new_mob(Species::Skeleton, at, seed, self);
                    (skeleton.yaw, skeleton.pitch) = (yaw, 0.);
                    skeleton.riding = Some(id);
                    if let Some(rider) = self.add_entity(skeleton) {
                        self.entities.get_mut(&id).expect("added").rider =
                            Some(Target::Entity(rider));
                    }
                }
            }
            Species::Sheep => {
                let color = crate::world_mobs::fleece(&mut self.random);
                if let Some(mob) = id.and_then(|id| self.entities.get_mut(&id)) {
                    mob.living_mut().flags = color;
                }
            }
            _ => {}
        }
    }

    /// SpawnerAnimals.canCreatureTypeSpawnAtLocation on land: solid below, room for two.
    pub(super) fn can_stand(&self, p: IVec3) -> bool {
        let normal = |q: IVec3| block_update::normal(self.terrain.block(q));
        normal(p - IVec3::Y)
            && !normal(p)
            && !block_update::liquid(self.terrain.block(p))
            && !normal(p + IVec3::Y)
    }

    /// The mob's getCanSpawnHere. EntityAnimal: on grass in full light above 8. EntityMob: in
    /// sky light against a roll of 32 and light against a roll of 8 (a storm counts as night),
    /// and darker than half. Then EntityLiving's: nothing in its box, no blocks and no liquid.
    pub(super) fn can_spawn(&mut self, mob: &mut Entity) -> bool {
        let bb = mob.bounds();
        let p = IVec3::new(
            mob.position.x.floor() as i32,
            bb.min.y.floor() as i32,
            mob.position.z.floor() as i32,
        );
        let species = mob.living().expect("a mob").species;
        let crowded = |w: &Self| {
            w.entities.values().any(|e| {
                !e.dead
                    && matches!(
                        e.kind,
                        Kind::Mob(_)
                            | Kind::Tnt { .. }
                            | Kind::Falling { .. }
                            | Kind::Boat { .. }
                            | Kind::Minecart { .. }
                    )
                    && e.bounds().intersects(bb)
            }) || w.life.death_time <= 20 && w.player_box().intersects(bb)
        };
        match species {
            // EntitySlime: small ones even in Peaceful, one try in ten, in a slime chunk
            // below 16; nothing else is checked.
            crate::world_mobs::Species::Slime => {
                let size = mob.living().expect("a mob").flags;
                let chunk = (p.x >> 4, p.z >> 4);
                let seed = self.save.seed();
                return (size == 1 || self.difficulty > 0)
                    && mob.living_mut().rand.int(10) == 0
                    && crate::world_mobs::slime_chunk(seed, chunk.0, chunk.1)
                    && mob.position.y < 16.;
            }
            // EntityWaterMob: only nothing else in the way.
            crate::world_mobs::Species::Squid => return !crowded(self),
            _ => {}
        }
        let clear = |w: &Self| {
            !crowded(w)
                && !crate::movement_environment::blocks(bb.inflate(DVec3::ONE))
                    .flat_map(|q| w.terrain.collision(q))
                    .any(|b| b.intersects(bb))
                && !crate::movement_environment::any_liquid(&w.terrain, bb)
        };
        if matches!(species, Species::Blaze | Species::MagmaCube) {
            // EntityBlaze goes by the dark at its feet alone (EntityCreature.getCanSpawnHere);
            // EntityMagmaCube by nothing but Peaceful.
            let dark = species == Species::MagmaCube
                || crate::world_mobs::Surroundings::brightness(self, p) <= 0.5;
            return dark && clear(self) && self.difficulty > 0;
        }
        // EntityGhast: one try in twenty; EntityPigZombie: no light check. Neither in Peaceful.
        if matches!(
            species,
            crate::world_mobs::Species::Ghast | crate::world_mobs::Species::PigZombie
        ) {
            let roll =
                species != crate::world_mobs::Species::Ghast || mob.living_mut().rand.int(20) == 0;
            return roll && clear(self) && self.difficulty > 0;
        }
        if species == Species::Silverfish {
            return clear(self) && self.silverfish_may_spawn(mob.position, p);
        }
        if matches!(species, Species::SnowGolem | Species::Villager) {
            return clear(self);
        }
        let hostile = species.monster();
        if hostile {
            let sky = i32::from(self.blocks(|b| b.saved_sky(p)));
            if sky > mob.living_mut().rand.int(32) as i32 {
                return false;
            }
            let subtracted = self.sky_subtracted;
            if self.weather.stormy() {
                self.sky_subtracted = 10;
            }
            let light = self.blocks(|b| b.light(p));
            self.sky_subtracted = subtracted;
            if light > mob.living_mut().rand.int(8) as i32 {
                return false;
            }
        } else if self.terrain.block(p - IVec3::Y) != block::GRASS
            || self.blocks(|b| b.full_light(p)) <= 8
        {
            return false;
        }
        clear(self) && (!hostile || crate::world_mobs::Surroundings::brightness(self, p) <= 0.5)
    }
}
