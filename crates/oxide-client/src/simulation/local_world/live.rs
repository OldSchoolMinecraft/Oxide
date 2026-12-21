//! The singleplayer world lent to the mods for the game's turn (`crate::modding::mod_live`).

use super::*;
use crate::modding::mod_live::{Container, LiveWorld, LooseItem};

/// The world and the player's inventory, as the mods' turn borrows them.
pub(crate) struct Live<'a> {
    pub(crate) world: &'a mut LocalWorld,
    pub(crate) inventory: &'a mut Inventory,
}

/// A creature as the mods read it.
fn creature_of(id: i32, e: &Entity) -> Option<crate::modding::mod_live::Creature> {
    let l = e.living()?;
    let who = |target: Target| match target {
        Target::Player => 0,
        Target::Entity(id) => id,
    };
    let (width, height) = {
        let bounds = e.mob_bounds();
        let size = bounds.max - bounds.min;
        (size.x as f32, size.y as f32)
    };
    Some(crate::modding::mod_live::Creature {
        id,
        name: l.species.saved_name(),
        modded: matches!(l.species, crate::world_mobs::Species::Mod(_)),
        position: e.position.to_array(),
        motion: e.motion.velocity.to_array(),
        yaw: e.yaw,
        pitch: e.pitch,
        size: (width, height),
        health: l.health,
        hurt: l.hurt_time,
        dying: l.death_time,
        on_ground: e.motion.grounded,
        in_water: l.in_water(),
        collided: l.collided(),
        fire: e.fire,
        ticks: l.ticks,
        fall: e.fall_distance,
        target: l.target.map(who),
        rider: e.rider.map(who),
        riding: e.riding,
        flags: l.flags,
        data: l.data.clone(),
        shown: l.shown,
        has_path: l.has_path(),
        steering: l.steering(),
    })
}

impl LiveWorld for Live<'_> {
    fn spawn_creature(
        &mut self,
        name: &str,
        at: DVec3,
        yaw: f32,
        data: Option<serde_json::Value>,
    ) -> Option<i32> {
        use crate::world_mobs::Species;
        let species = Species::from_name(name)?;
        // A kind no running mod adds has nothing to be.
        if matches!(species, Species::Mod(_)) && species.modded().is_none() {
            return None;
        }
        let seed = self.world.seed_entity();
        let mut mob = crate::world_mobs::new_mob(species, at, seed, self.world);
        mob.yaw = yaw;
        mob.living_mut().data = data.map(std::sync::Arc::new);
        self.world.add_entity(mob)
    }

    fn creatures(
        &mut self,
        owner: Option<&str>,
        within: Option<(DVec3, DVec3)>,
    ) -> Vec<crate::modding::mod_live::Creature> {
        let inside =
            |p: DVec3| within.is_none_or(|(min, max)| p.cmpge(min).all() && p.cmple(max).all());
        self.world
            .entities
            .iter()
            .filter(|(_, e)| !e.dead && inside(e.position))
            .filter(|(_, e)| {
                owner.is_none_or(|owner| {
                    e.living()
                        .and_then(|l| l.species.modded())
                        .is_some_and(|kind| kind.owner == owner)
                })
            })
            .filter_map(|(&id, e)| creature_of(id, e))
            .collect()
    }

    fn creature(&mut self, id: i32) -> Option<crate::modding::mod_live::Creature> {
        creature_of(id, self.world.entities.get(&id).filter(|e| !e.dead)?)
    }

    fn change_creature(
        &mut self,
        id: i32,
        change: crate::modding::mod_live::CreatureChange,
    ) -> bool {
        let who = |target: i32| {
            if target == 0 {
                Target::Player
            } else {
                Target::Entity(target)
            }
        };
        // A path is found before the creature is borrowed: it reads the land.
        let path = change.path.map(|to| {
            let e = self
                .world
                .entities
                .get(&id)
                .filter(|e| e.living().is_some())?;
            let bounds = e.mob_bounds();
            let size = bounds.max - bounds.min;
            crate::pathfinding::find(
                &self.world.terrain,
                e.position,
                bounds.min,
                (size.x as f32, size.y as f32),
                DVec3::from_array(to?),
                32.,
                32.,
            )
        });
        let Some(e) = self
            .world
            .entities
            .get_mut(&id)
            .filter(|e| !e.dead && e.living().is_some())
        else {
            return false;
        };
        if let Some(at) = change.position {
            e.position = DVec3::from_array(at);
        }
        if let Some(motion) = change.motion {
            e.motion.velocity = DVec3::from_array(motion);
        }
        if let Some(yaw) = change.yaw {
            e.yaw = yaw;
        }
        if let Some(pitch) = change.pitch {
            e.pitch = pitch;
        }
        if let Some(fire) = change.fire {
            e.fire = fire;
        }
        if let Some(fall) = change.fall {
            e.fall_distance = fall;
        }
        let l = e.living_mut();
        if let Some(health) = change.health {
            l.health = health;
        }
        l.steer(change.strafe, change.forward, change.jump);
        if let Some(target) = change.target {
            l.target = target.map(who);
        }
        if let Some(data) = change.data {
            l.data = data.map(std::sync::Arc::new);
        }
        for (at, value) in change.shown {
            if let Some(shown) = l.shown.get_mut(at) {
                *shown = value;
            }
        }
        if let Some(size) = change.size {
            l.scale = Some(size);
        }
        if let Some(persistent) = change.persistent {
            l.persistent = persistent;
        }
        if let Some(flags) = change.flags {
            l.flags = flags;
        }
        if let Some(think) = change.think {
            l.steered = !think;
        }
        if let Some(path) = path {
            l.set_path(path);
        }
        true
    }

    fn remove_creature(&mut self, id: i32) -> bool {
        let Some(e) = self
            .world
            .entities
            .get_mut(&id)
            .filter(|e| e.living().is_some())
        else {
            return false;
        };
        e.dead = true;
        if self.world.vehicle == Some(id) {
            self.world.vehicle = None;
        }
        true
    }

    fn hurt_creature(&mut self, id: i32, amount: i32, from: Option<DVec3>, player: bool) -> bool {
        let Some(mut mob) = self
            .world
            .entities
            .remove(&id)
            .filter(|e| e.living().is_some())
        else {
            return false;
        };
        let by = (from.is_some() || player).then(|| Attacker {
            at: from.unwrap_or_else(|| self.world.eyes()),
            who: player.then_some(Target::Player),
        });
        mob.living_mut().mod_hit = true;
        let hit = mob.attack_mob(by, amount, self.world);
        mob.living_mut().mod_hit = false;
        self.world.entities.insert(id, mob);
        hit
    }

    fn hurt_player(&mut self, amount: i32, from: Option<DVec3>, by: Option<i32>) -> bool {
        let attacker = (from.is_some() || by.is_some()).then(|| Attacker {
            at: from.unwrap_or(self.world.player.feet),
            who: by.map(Target::Entity),
        });
        self.world.attack_by(attacker, amount, false)
    }

    fn heal_player(&mut self, amount: i32) -> bool {
        if self.world.player.health <= 0 {
            return false;
        }
        self.world.heal(amount.clamp(0, 1000) as i16);
        true
    }

    fn set_max_health(&mut self, health: i32) -> bool {
        self.world.max_health = health.clamp(1, 200) as i16;
        self.world.player.health = self.world.player.health.min(self.world.max_health);
        true
    }

    fn mount(&mut self, id: Option<i32>) -> bool {
        match (id, self.world.vehicle) {
            (None, None) => false,
            // Down from what they ride: Entity.mountEntity on the same mount.
            (None, Some(vehicle)) | (Some(vehicle), Some(_))
                if id.is_none_or(|id| id == vehicle) =>
            {
                let Some(mut mob) = self.world.entities.remove(&vehicle) else {
                    self.world.vehicle = None;
                    return true;
                };
                self.world.mount(vehicle, &mut mob);
                self.world.entities.insert(vehicle, mob);
                true
            }
            (Some(id), _) => {
                let Some(mut mob) = self.world.entities.remove(&id) else {
                    return false;
                };
                let living = mob.living().is_some();
                if living {
                    self.world.mount(id, &mut mob);
                }
                self.world.entities.insert(id, mob);
                living
            }
            (None, Some(_)) => false,
        }
    }

    fn mounted(&self) -> Option<i32> {
        self.world.vehicle
    }

    fn explode(&mut self, at: DVec3, size: f32, flaming: bool) -> bool {
        if !self
            .world
            .terrain
            .chunks
            .contains_key(&chunk_of(at.floor().as_ivec3()))
        {
            return false;
        }
        self.world.explode(at, size.clamp(0., 16.), None, flaming);
        true
    }

    fn strike(&mut self, at: IVec3) -> bool {
        if !self.world.terrain.chunks.contains_key(&chunk_of(at)) {
            return false;
        }
        let seed = self.world.entity_seeds.long();
        let mut rand = JavaRandom::new(seed);
        rand.long();
        let left = rand.int(3) as i32 + 1;
        self.world.strikes.push((at, seed));
        self.world.bolts.push(world_tick::Bolt {
            at,
            seed,
            rand,
            flash: 2,
            left,
        });
        true
    }

    fn block(&self, at: IVec3) -> Option<(u8, u8)> {
        let loaded =
            (0..128).contains(&at.y) && self.world.terrain.chunks.contains_key(&chunk_of(at));
        loaded.then(|| self.world.terrain.block_state(at))
    }

    fn container(&mut self, at: IVec3) -> Option<Container> {
        let kind = match self.block(at)?.0 {
            block::CHEST => "chest",
            block::FURNACE | block::FURNACE_LIT => "furnace",
            block::DISPENSER => "dispenser",
            _ => return None,
        };
        let slots = self.world.tile(at)?.items().to_vec();
        Some(Container { kind, slots })
    }

    fn set_slot(&mut self, at: IVec3, slot: usize, stack: Option<ItemStack>) -> bool {
        self.container(at)
            .is_some_and(|container| slot < container.slots.len())
            && self.world.tile(at).is_some_and(|tile| {
                tile.items_mut()[slot] = stack.filter(|stack| stack.count > 0);
                true
            })
            && self.world.modified.insert(chunk_of(at)) | true
    }

    fn powered(&mut self, at: IVec3) -> Option<(bool, bool)> {
        self.block(at)?;
        Some(
            self.world
                .blocks(|b| (b.indirectly_powered(at), b.getting_powered(at))),
        )
    }

    fn set_power(&mut self, at: IVec3, on: bool) -> bool {
        let Some((id, _)) = self.block(at) else {
            return false;
        };
        if !crate::content::kind(id).is_some_and(|kind| kind.redstone) {
            return false;
        }
        let key = tile_key(at);
        let changed = if on {
            self.world.mod_power.insert(key)
        } else {
            self.world.mod_power.remove(&key)
        };
        if changed {
            // Wire beside it, and what its strong power reaches through the blocks about it.
            self.world.blocks(|b| {
                b.notify_neighbours(at, id);
                for side in [
                    IVec3::NEG_Y,
                    IVec3::Y,
                    IVec3::NEG_Z,
                    IVec3::Z,
                    IVec3::NEG_X,
                    IVec3::X,
                ] {
                    b.notify_neighbours(at + side, id);
                }
            });
        }
        true
    }

    fn harvest(&mut self, at: IVec3, effects: bool) -> Option<Vec<ItemStack>> {
        let (id, meta) = self.block(at)?;
        // BlockUtil.canChangeBlock: not air, a liquid, or what cannot be broken (bedrock).
        let unbreakable = crate::registry::block(id).is_none_or(|b| b.hardness < 0.);
        if id == block::AIR
            || (block::WATER_MOVING..=block::LAVA_STILL).contains(&id)
            || unbreakable
        {
            return None;
        }
        self.world.captured = Some(Vec::new());
        self.world.blocks(|b| b.drop_as_item(at, id, meta));
        let items = self.world.captured.take().unwrap_or_default();
        if effects {
            use block_update::Level;
            self.world.world_effect(2001, at, i32::from(id));
        }
        self.world.set_block(at, block::AIR, 0);
        Some(items)
    }

    fn loose_items(&mut self, min: DVec3, max: DVec3) -> Vec<LooseItem> {
        let inside = |p: DVec3| p.cmpge(min).all() && p.cmple(max).all();
        self.world
            .entities
            .iter()
            .filter(|(_, e)| !e.dead && inside(e.position))
            .filter_map(|(&id, e)| {
                let (stack, delay, age, arrow) = match &e.kind {
                    Kind::Item {
                        stack, delay, age, ..
                    } => (*stack, *delay, *age, false),
                    Kind::Arrow(a) if a.in_ground && a.player => {
                        let stack = ItemStack {
                            id: 262,
                            count: 1,
                            damage: 0,
                        };
                        (stack, 0, 0, true)
                    }
                    _ => return None,
                };
                Some(LooseItem {
                    id,
                    position: e.position.to_array(),
                    motion: e.motion.velocity.to_array(),
                    stack,
                    delay,
                    age,
                    arrow,
                })
            })
            .collect()
    }

    fn take(&mut self, entity: i32) -> Option<ItemStack> {
        let stack = match &self.world.entities.get(&entity)?.kind {
            Kind::Item { stack, .. } => *stack,
            Kind::Arrow(a) if a.in_ground && a.player => ItemStack {
                id: 262,
                count: 1,
                damage: 0,
            },
            _ => return None,
        };
        self.world.entities.remove(&entity);
        self.world.gone.push((entity, false));
        Some(stack)
    }

    fn order(&mut self, order: crate::content::WorldOrder) {
        self.world.order(order, self.inventory);
    }
}
