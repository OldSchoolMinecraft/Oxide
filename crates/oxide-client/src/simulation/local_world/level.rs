//! What the block rules (`block_update::Level`) and the mobs (`world_mobs::Surroundings`) ask of
//! the world.

use super::*;

impl block_update::Level for LocalWorld {
    fn loaded(&self, key: ChunkKey) -> bool {
        self.terrain.chunks.contains_key(&key)
    }
    /// A chunk that isn't loaded reads as blankChunk: all air and dark.
    fn chunk(&mut self, key: ChunkKey) -> &Chunk {
        self.terrain.chunks.get(&key).unwrap_or(&self.empty)
    }
    /// Writes to a chunk that isn't loaded are lost, as blankChunk ignores them.
    fn chunk_mut(&mut self, key: ChunkKey) -> &mut Chunk {
        let Some(chunk) = self.terrain.chunks.get_mut(&key) else {
            self.scratch = Arc::unwrap_or_clone(Chunk::new());
            return &mut self.scratch;
        };
        self.modified.insert(key);
        self.changed.insert(key);
        Arc::make_mut(chunk)
    }
    fn chunk_mut_at(&mut self, p: IVec3) -> &mut Chunk {
        let key = chunk_of(p);
        if !self.terrain.chunks.contains_key(&key) {
            return self.chunk_mut(key);
        }
        self.modified.insert(key);
        crate::terrain::dirty_block(&mut self.edited, p);
        Arc::make_mut(self.terrain.chunks.get_mut(&key).unwrap())
    }
    /// A change the meshes do not show (a liquid's flowing block for its still one, a
    /// leaf's decay flag) is saved like any other, and nothing is meshed again for it.
    fn chunk_mut_changing(&mut self, p: IVec3, before: (u8, u8), after: (u8, u8)) -> &mut Chunk {
        let key = chunk_of(p);
        if !self.terrain.chunks.contains_key(&key) {
            return self.chunk_mut(key);
        }
        self.modified.insert(key);
        if !crate::mesh::same_look(&self.terrain, before, after) {
            crate::terrain::dirty_block(&mut self.edited, p);
        }
        Arc::make_mut(self.terrain.chunks.get_mut(&key).unwrap())
    }
    fn populated(&self, key: ChunkKey) -> bool {
        self.extra
            .get(&key)
            .is_some_and(|extra| extra.byte("TerrainPopulated") != 0)
    }
    fn set_populated(&mut self, key: ChunkKey) {
        let extra = self
            .extra
            .entry(key)
            .or_insert_with(|| Tag::Compound(Vec::new()));
        extra.set("TerrainPopulated", Tag::Byte(1));
        self.modified.insert(key);
        // Told after Beta's decorations, which are done in the same breath.
        self.mod_events
            .push(crate::content::WorldEvent::ChunkGenerated {
                chunk: key,
                dimension: self.player.dimension,
                seed: chunk_seed(self.seed(), key),
            });
    }
    fn add_tile_entity(&mut self, key: ChunkKey, tag: Tag) {
        if let Some((p, tile)) = Tile::from_nbt(&tag) {
            if container(self.terrain.block(p)) {
                self.insert_tile(p, tile);
            }
            return;
        }
        let extra = self
            .extra
            .entry(key)
            .or_insert_with(|| Tag::Compound(Vec::new()));
        let mut tiles = extra.list("TileEntities").to_vec();
        tiles.push(tag);
        extra.set("TileEntities", Tag::List(10, tiles));
    }
    fn remove_mod_tile(&mut self, p: IVec3, old: (u8, u8)) {
        self.mod_power.remove(&tile_key(p));
        self.drop_mod_tile(p, old);
    }
    fn mod_power(&self, p: IVec3) -> bool {
        self.mod_power.contains(&tile_key(p))
    }
    fn remove_tile_entity(&mut self, p: IVec3) {
        self.serials.remove(&tile_key(p));
        self.terrain.pistons.remove(&tile_key(p));
        self.terrain.spawners.remove(&tile_key(p));
        if let Some(tile) = self.tiles.remove(&tile_key(p)) {
            self.scatter_contents(p, tile.items());
        }
        self.terrain.remove_sign(p);
        if let Some(extra) = self.extra.get_mut(&chunk_of(p)) {
            let at = |t: &Tag| IVec3::new(t.int("x"), t.int("y"), t.int("z")) == p;
            if extra.list("TileEntities").iter().any(at) {
                let kept = extra
                    .list("TileEntities")
                    .iter()
                    .filter(|t| !at(t))
                    .cloned();
                extra.set("TileEntities", Tag::List(10, kept.collect()));
            }
        }
    }
    fn light_queue(&mut self) -> &mut light_queue::Queue {
        &mut self.lights
    }
    fn ticks(&mut self) -> &mut Ticks {
        &mut self.ticks
    }
    fn time(&self) -> i64 {
        self.time
    }
    fn fancy_leaves(&self) -> bool {
        self.fancy
    }
    fn rules(&self) -> &crate::rules::Rules {
        &self.rules
    }
    fn hell(&self) -> bool {
        self.in_nether()
    }
    fn no_sky(&self) -> bool {
        self.in_nether() || self.in_end()
    }
    fn spawn_end(&mut self, what: crate::end::Made, at: DVec3, yaw: f32) {
        self.made_in_the_end(what, at, yaw);
    }
    fn weather(&self) -> Weather {
        if self.has_weather() {
            self.weather
        } else {
            Weather::default()
        }
    }
    fn sky_subtracted(&self) -> i32 {
        self.sky_subtracted
    }
    fn mod_ticked(&mut self, p: IVec3, id: u8, meta: u8) {
        self.mod_events.push(crate::content::WorldEvent::Ticked {
            at: p.to_array(),
            block: (id, meta),
        });
    }
    fn biome(&self, x: i32, z: i32) -> Biome {
        Biome::of(&self.generator.climate, x, z)
    }
    fn snows(&self, x: i32, z: i32) -> bool {
        self.generator.snows(x, z)
    }
    fn spawn_item(&mut self, at: DVec3, stack: ItemStack, motion: Option<DVec3>, delay: i32) {
        if let Some(captured) = &mut self.captured {
            captured.push(stack);
            return;
        }
        self.new_item(at, stack, motion, delay);
    }
    fn take_record(&mut self, p: IVec3) -> i32 {
        let Some(Tile::Record(record)) = self.tile(p) else {
            return 0;
        };
        let record = std::mem::take(record);
        if record != 0 {
            self.modified.insert(chunk_of(p));
            self.effects.push((1005, p, 0));
        }
        record
    }
    fn play_sound(&mut self, name: &'static str, volume: f32, pitch: f32, at: DVec3) {
        self.sound(crate::sound_rules::Sound::new(name, volume, pitch, at));
    }
    fn world_effect(&mut self, id: i32, p: IVec3, data: i32) {
        self.effects.push((id, p, data));
    }
    fn lava_smoke(&mut self, p: IVec3) {
        for _ in 0..8 {
            let x = f64::from(p.x) + self.math.double();
            let z = f64::from(p.z) + self.math.double();
            let at = DVec3::new(x, f64::from(p.y) + 1.2, z);
            self.particle(
                crate::ambient_particles::Spawned::LargeSmoke,
                at,
                DVec3::ZERO,
            );
        }
    }
    fn minecart_in(&self, bb: BoundingBox) -> bool {
        self.entities
            .values()
            .any(|e| matches!(e.kind, Kind::Minecart(_)) && e.bounds().intersects(bb))
    }
    fn entity_in(&self, bb: BoundingBox, everything: bool) -> bool {
        self.player_box().intersects(bb)
            || self
                .entities
                .values()
                .any(|e| (everything || e.living().is_some()) && e.bounds().intersects(bb))
    }
    fn note_powered(&mut self, p: IVec3, powered: bool) {
        let Some(Tile::Note(_, before)) = self.tile(p) else {
            return;
        };
        if *before != powered {
            *before = powered;
            if powered {
                self.play_note(p);
            }
        }
    }
    fn take_dispensed(&mut self, p: IVec3) -> Option<ItemStack> {
        self.tile(p)?;
        let Some(Tile::Dispenser(items)) = self.tiles.get_mut(&tile_key(p)) else {
            return None;
        };
        let (mut chosen, mut bound) = (None, 1);
        for (slot, stack) in items.iter().enumerate() {
            if stack.is_some() {
                if self.dispenser_random.int(bound) == 0 {
                    chosen = Some(slot);
                }
                bound += 1;
            }
        }
        let slot = &mut items[chosen?];
        let stack = (*slot)?;
        *slot = (stack.count > 1).then_some(ItemStack {
            count: stack.count - 1,
            ..stack
        });
        self.modified.insert(chunk_of(p));
        Some(ItemStack { count: 1, ..stack })
    }
    fn fire(&mut self, at: DVec3, heading: DVec3, item: u16) {
        let seed = self.seed_entity();
        let mut shot = match item {
            262 => Entity::loose_arrow(at, seed),
            _ => Entity::loose_thrown(at, item == 344, seed),
        };
        shot.aim(heading, 1.1, 6.);
        self.add_entity(shot);
    }
    fn fire_potion(&mut self, at: DVec3, heading: DVec3, damage: u16) {
        let seed = self.seed_entity();
        let mut shot = Entity::loose_potion(at, damage, seed);
        shot.aim(heading, 1.375, 3.);
        self.add_entity(shot);
    }
    fn piston(&mut self, p: IVec3) -> Option<Piston> {
        match self.tiles.get(&tile_key(p)) {
            Some(Tile::Piston(m)) => Some(*m),
            _ => None,
        }
    }
    fn set_piston(&mut self, p: IVec3, piston: Piston) {
        self.modified.insert(chunk_of(p));
        self.insert_tile(p, Tile::Piston(piston));
    }
    fn prime_tnt(&mut self, p: IVec3) {
        let tnt = self.primed(p);
        // World.playSoundAtEntity: at the bottom of its box.
        let at = tnt.position - DVec3::Y * f64::from(0.98_f32 / 2.);
        self.sound(crate::sound_rules::Sound::new("random.fuse", 1., 1., at));
        self.add_entity(tnt);
    }
    fn new_tile_entity(&mut self, p: IVec3, id: u8) {
        if let Some(tile) = Tile::new(id) {
            self.insert_tile(p, tile);
        }
    }
    fn spawn_falling(&mut self, p: IVec3, id: u8) -> bool {
        let at = p.as_dvec3() + DVec3::splat(0.5);
        let seed = self.seed_entity();
        self.add_entity(Entity::falling(at, id, seed));
        true
    }
    /// Nothing of the world's own random numbers goes into it: the animal is its chunk's.
    fn spawn_animal(
        &mut self,
        species: crate::world_mobs::Species,
        at: DVec3,
        yaw: f32,
        seed: u64,
        fleece: u8,
    ) {
        let mut animal = crate::world_mobs::mob(species, at, yaw, seed);
        if species == crate::world_mobs::Species::Sheep {
            animal.living_mut().flags = fleece;
        }
        // A village's own: what would be a fleece is its profession.
        if species == crate::world_mobs::Species::Villager {
            animal.living_mut().late.profession = fleece.into();
        }
        self.add_entity(animal);
    }
    fn raise_golem(&mut self, p: IVec3) {
        self.raise_snow_golem(p);
    }
}

impl crate::world_mobs::Surroundings for LocalWorld {
    fn terrain(&self) -> &Terrain {
        &self.terrain
    }
    fn brightness(&mut self, p: IVec3) -> f32 {
        let level = self.blocks(|b| b.light(p));
        crate::lighting::brightness(level.clamp(0, 15) as u8, 0)
    }
    fn rained_on(&mut self, p: IVec3) -> bool {
        self.blocks(|b| b.rained_on(p))
    }
    /// The dead player stays in World.playerEntities until the respawn.
    fn player(&self) -> Option<DVec3> {
        Some(self.eyes())
    }
    fn prey(&self) -> Option<DVec3> {
        (!self.creative).then(|| self.eyes())
    }
    fn sound(&mut self, sound: crate::sound_rules::Sound) {
        LocalWorld::sound(self, sound);
    }
    fn particle(&mut self, kind: crate::ambient_particles::Spawned, at: DVec3, velocity: DVec3) {
        LocalWorld::particle(self, kind, at, velocity);
    }
    fn drop_item(&mut self, at: DVec3, stack: ItemStack) {
        self.new_item(at, stack, None, 10);
    }
    fn math_random(&mut self) -> f64 {
        self.math.double()
    }
    fn body(&self, target: Target) -> Option<crate::world_mobs::Body> {
        use crate::world_mobs::Body;
        match target {
            Target::Player => Some(Body {
                position: self.eyes(),
                eyes: 0.12,
                bounds: self.player_box(),
                alive: self.player.health > 0,
                species: None,
            }),
            Target::Entity(id) => self.entities.get(&id).map(|e| Body {
                position: e.position,
                eyes: if e.living().is_some() {
                    e.eye_height()
                } else {
                    0.
                },
                bounds: e.bounds(),
                alive: if e.living().is_some() {
                    e.alive()
                } else {
                    !e.dead
                },
                species: e.living().map(|l| l.species),
            }),
        }
    }
    fn hit(&mut self, target: Target, by: Option<Attacker>, amount: i32, monster: bool) -> bool {
        match target {
            Target::Player => self.attack_by(by, amount, monster),
            Target::Entity(id) => {
                if let Some(hit) = self.hit_the_end(id, by, amount) {
                    return hit;
                }
                let Some(mut entity) = self.entities.remove(&id) else {
                    return false;
                };
                let hit = if matches!(entity.kind, Kind::Mob(_)) {
                    entity.attack_mob(by, amount, self)
                } else if matches!(entity.kind, Kind::Painting { .. }) {
                    self.drop_painting(&mut entity);
                    true
                } else if matches!(entity.kind, Kind::Boat(_) | Kind::Minecart(_)) {
                    self.hurt_vehicle(id, &mut entity, amount);
                    true
                } else if matches!(entity.kind, Kind::Fireball { .. }) {
                    // EntityFireball.attackEntityFrom: off along its attacker's look.
                    let look = by.and_then(|b| b.who).and_then(|w| self.look_of(w));
                    if let Some(look) = look {
                        entity.deflect(look);
                    }
                    look.is_some()
                } else {
                    entity.hurt(amount);
                    false
                };
                self.entities.insert(id, entity);
                hit
            }
        }
    }
    fn explode(&mut self, at: DVec3, size: f32, by: Attacker) {
        LocalWorld::explode(self, at, size, Some(by), false);
    }
    fn seed(&mut self) -> u64 {
        self.seed_entity()
    }
    fn spawn(&mut self, entity: Entity) {
        self.add_entity(entity);
    }
    fn daytime(&self) -> bool {
        self.sky_subtracted < 4
    }
    fn sees_sky(&mut self, p: IVec3) -> bool {
        self.blocks(|b| b.sees_sky(p))
    }
    fn difficulty(&self) -> u8 {
        self.difficulty
    }
    fn rules(&self) -> &crate::rules::Rules {
        &self.rules
    }
    fn looting(&self) -> u8 {
        let held = crate::world_mobs::Surroundings::held(self);
        held.map_or(0, |s| s.enchants.level(crate::enchanting::LOOTING))
    }
    fn by_the_player(&self, by: Target) -> bool {
        match by {
            Target::Player => true,
            Target::Entity(id) => self.experience.wolf == Some(id),
        }
    }
    fn drop_experience(&mut self, at: DVec3, amount: i32) {
        LocalWorld::drop_experience(self, at, amount);
    }
    fn rider_fall(&mut self, rider: Target, distance: f32) {
        match rider {
            // EntityLiving.fall for the player, with the landing sound; off a pig past five
            // blocks, "When Pigs Fly" (EntityPig.fall).
            Target::Player => {
                let damage = (distance - 3.).ceil() as i32;
                if damage > 0 {
                    self.queue_movement_damage(damage, true);
                    let feet = self.player.feet;
                    let below = (feet - DVec3::Y * f64::from(0.2_f32)).floor().as_ivec3();
                    let id = self.terrain.block(below);
                    let land = crate::sound_rules::BlockEvent::Land;
                    if let Some(sound) = crate::sound_rules::block(id, land, feet) {
                        self.sound(sound);
                    }
                }
                let pig = self
                    .ticking
                    .is_some_and(|(_, s)| s == crate::world_mobs::Species::Pig);
                if distance > 5. && pig {
                    self.flew_pig = true;
                }
            }
            Target::Entity(id) => {
                if let Some(mut mob) = self.entities.remove(&id) {
                    if mob.living().is_some() {
                        mob.fall(distance, self);
                    }
                    self.entities.insert(id, mob);
                }
            }
        }
    }
    fn username(&self) -> &str {
        &self.username
    }
    fn held(&self) -> Option<ItemStack> {
        self.player.slots[36 + usize::from(self.selected).min(8)]
    }
    fn world_rand(&mut self, bound: u32) -> u32 {
        self.random.int(bound) as u32
    }
    fn mobs_in(&self, bb: BoundingBox, species: crate::world_mobs::Species) -> Vec<i32> {
        self.entities
            .iter()
            .filter(|(_, e)| {
                e.living().is_some_and(|l| l.species == species) && e.bounds().intersects(bb)
            })
            .map(|(&id, _)| id)
            .collect()
    }
    fn vehicles(&self, bb: BoundingBox) -> Vec<BoundingBox> {
        // In ID order either way; a boat out of the map for its own update is in neither.
        let listed = self
            .boat_ids
            .iter()
            .flatten()
            .filter_map(|id| self.entities.get(id));
        let all = self.boat_ids.is_none().then(|| self.entities.values());
        listed
            .chain(all.into_iter().flatten())
            .filter(|e| matches!(e.kind, Kind::Boat(_)))
            .map(Entity::bounds)
            .filter(|b| b.intersects(bb))
            .collect()
    }
    fn mob_mut(&mut self, id: i32) -> Option<&mut Entity> {
        self.entities
            .get_mut(&id)
            .filter(|e| matches!(e.kind, Kind::Mob(_)))
    }
}

/// A seed for a mod's decoration of a chunk, from the world's and the chunk's place, as
/// ChunkProviderGenerate.populate seeds its Random: the same chunk of the same world always
/// gets the same.
pub(crate) fn chunk_seed(world: i64, (x, z): ChunkKey) -> u32 {
    let mut random = crate::biome::JavaRandom::new(world);
    let a = random.long() / 2 * 2 + 1;
    let b = random.long() / 2 * 2 + 1;
    let mixed = (i64::from(x).wrapping_mul(a)).wrapping_add(i64::from(z).wrapping_mul(b)) ^ world;
    let mut random = crate::biome::JavaRandom::new(mixed);
    random.int(i32::MAX as u32) as u32
}
