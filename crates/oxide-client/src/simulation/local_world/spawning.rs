//! SpawnerAnimals: where and when animals and monsters spawn.

use super::*;

impl LocalWorld {
    /// SpawnerAnimals.performSpawning, for monsters (not in Peaceful) and then animals. In the
    /// 17 by 17 chunks around each player, roughly in the order Java's HashSet gives them, while
    /// there are no more of the kind than 70 (monsters) or 15 per 256 of those chunks: a kind
    /// by the biome's weights, a random point in the chunk with air, then three groups of four
    /// hops of up to 5 blocks, each spawning where the mob could stand and its getCanSpawnHere
    /// allows, at least 24 blocks from any player and the spawn point, up to four a chunk.
    pub(super) fn spawn_mobs(&mut self) {
        // A dimension a mod added has none of Beta's creatures.
        if crate::content::dimension(self.player.dimension).is_some() {
            return;
        }
        let centre = |p: Someone| {
            let eyes = p.eyes();
            ((eyes.x / 16.).floor() as i32, (eyes.z / 16.).floor() as i32)
        };
        let mut chunks = Vec::new();
        for p in self.present() {
            let (cx, cz) = centre(p);
            for dx in -8..=8 {
                for dz in -8..=8 {
                    let key = (cx + dx, cz + dz);
                    // Not a second time for the next player along.
                    let had = self.present().take_while(|q| q.id < p.id).any(|q| {
                        let (x, z) = centre(q);
                        (x - key.0).abs().max((z - key.1).abs()) <= 8
                    });
                    if !had {
                        chunks.push(key);
                    }
                }
            }
        }
        // ChunkCoordIntPair.hashCode, in a HashSet grown to 512 buckets or more (Java 8 turns buckets of
        // 9 or more into trees, whose order this doesn't follow; World.rand is unseeded anyway).
        let mut buckets = 512;
        while chunks.len() > buckets / 4 * 3 {
            buckets *= 2;
        }
        let hash = |&(x, z): &(i32, i32)| {
            let h = (if x < 0 { i32::MIN } else { 0 })
                | (x & 32767) << 16
                | (if z < 0 { 32768 } else { 0 })
                | z & 32767;
            let h = h as u32;
            (h ^ h >> 16) & (buckets as u32 - 1)
        };
        chunks.sort_by_key(hash);
        // EnumCreatureType: monsters, creatures and water creatures, in that order.
        for pass in [Pass::Monster, Pass::Creature, Pass::Water] {
            if pass == Pass::Monster && self.difficulty == 0 {
                continue;
            }
            let count = self
                .entities
                .values()
                .filter(|e| e.living().is_some_and(|l| Pass::of(l.species) == pass))
                .filter(|e| self.simulated(chunk_of(e.position.floor().as_ivec3())))
                .count();
            let cap = match pass {
                Pass::Monster => 70,
                Pass::Creature => 15,
                Pass::Water => 5,
            };
            if count <= cap * chunks.len() / 256 {
                self.spawn_kind(pass, &chunks);
            }
        }
    }

    /// One pass of SpawnerAnimals.performSpawning over `chunks`.
    fn spawn_kind(&mut self, pass: Pass, chunks: &[(i32, i32)]) {
        use crate::world_mobs::Species;
        'chunks: for &(cx, cz) in chunks {
            // BiomeGenBase's lists.
            let list: &[(Option<Species>, i32)] = if self.in_nether() {
                // BiomeGenHell: ghasts and zombie pigmen, and nothing else.
                if pass != Pass::Monster {
                    continue;
                }
                &[(Some(Species::Ghast), 10), (Some(Species::PigZombie), 10)]
            } else if pass == Pass::Monster {
                &[
                    (Some(Species::Spider), 10),
                    (Some(Species::Zombie), 10),
                    (Some(Species::Skeleton), 10),
                    (Some(Species::Creeper), 10),
                    (Some(Species::Slime), 10),
                ]
            } else if pass == Pass::Water {
                &[(Some(Species::Squid), 10)]
            } else if matches!(
                block_update::Level::biome(self, cx * 16, cz * 16),
                Biome::Forest | Biome::Taiga
            ) {
                &[
                    (Some(Species::Sheep), 12),
                    (Some(Species::Pig), 10),
                    (Some(Species::Chicken), 10),
                    (Some(Species::Cow), 8),
                    (Some(Species::Wolf), 2),
                ]
            } else {
                &[
                    (Some(Species::Sheep), 12),
                    (Some(Species::Pig), 10),
                    (Some(Species::Chicken), 10),
                    (Some(Species::Cow), 8),
                ]
            };
            let total = list.iter().map(|(_, w)| w).sum::<i32>();
            let mut pick = self.random.int(total as u32) as i32;
            let mut kind = list[0].0;
            for &(species, weight) in list {
                pick -= weight;
                if pick < 0 {
                    kind = species;
                    break;
                }
            }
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
                for _ in 0..4 {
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
                    if self.anybody_within(at, 24.) {
                        continue;
                    }
                    let from_spawn = (at.as_vec3() - self.spawn.as_vec3()).length_squared();
                    if from_spawn < 576. {
                        continue;
                    }
                    let Some(species) = kind else {
                        // Its constructor's Math.random draws and the yaw, then nothing.
                        for _ in 0..4 {
                            self.math.double();
                        }
                        self.random.float();
                        continue;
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
                    // getMaxSpawnedInChunk: 8 wolves, 1 ghast, 4 of anything else.
                    let most = match species {
                        Species::Wolf => 8,
                        Species::Ghast => 1,
                        _ => 4,
                    };
                    if count >= most {
                        continue 'chunks;
                    }
                }
            }
        }
    }

    /// SpawnerAnimals.creatureSpecificInit for the mob just added: a sheep's fleece; one
    /// spider in a hundred carries a skeleton.
    pub(super) fn creature_init(&mut self, species: crate::world_mobs::Species, id: Option<i32>) {
        use crate::world_mobs::Species;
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
            }) || (w.present()).any(|p| !p.gone() && p.bounds().intersects(bb))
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
        // EntityGhast: one try in twenty; EntityPigZombie: no light check. Neither in Peaceful.
        if matches!(
            species,
            crate::world_mobs::Species::Ghast | crate::world_mobs::Species::PigZombie
        ) {
            let roll =
                species != crate::world_mobs::Species::Ghast || mob.living_mut().rand.int(20) == 0;
            return roll && clear(self) && self.difficulty > 0;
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
