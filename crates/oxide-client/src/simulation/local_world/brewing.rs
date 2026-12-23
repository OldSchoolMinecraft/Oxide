//! Release 1.0's brewing in the world (`mechanics.brewing`): the stand's ticks, the cauldron,
//! filling glass bottles, and what drinking a potion or throwing one does. What a potion is by
//! its damage value, and the brewing itself, are in `potions`.
use super::*;
use crate::{gameplay::effects::Effect, late, potions};

/// One of an item, with no damage value.
fn one(id: u16) -> ItemStack {
    ItemStack {
        id,
        count: 1,
        damage: 0,
        enchants: Default::default(),
    }
}

impl LocalWorld {
    /// TileEntityBrewingStand.updateEntity: the brew goes on, and the block shows the bottles
    /// that are in it by its metadata, a bit for each.
    pub(super) fn tick_stand(&mut self, p: IVec3) {
        let Some(Tile::Brewing(stand)) = self.tiles.get_mut(&tile_key(p)) else {
            return;
        };
        let (changed, show) = stand.tick();
        if changed {
            self.modified.insert(chunk_of(p));
        }
        if let Some(bottles) = show {
            self.blocks(|b| b.set_meta_notify(p, bottles));
        }
    }

    /// BlockCauldron.blockActivated: a bucket of water fills it, and each glass bottle filled
    /// from it takes a third.
    pub(super) fn use_cauldron(&mut self, p: IVec3, inventory: &mut Inventory) {
        let index = 36 + usize::from(inventory.selected);
        let level = self.terrain.block_state(p).1;
        match inventory.slots[index] {
            Some(held) if held.id == 326 && level < 3 => {
                inventory.slots[index] = Some(one(325));
                self.blocks(|b| b.set_meta_notify(p, 3));
            }
            Some(held) if held.id == late::GLASS_BOTTLE && level > 0 => {
                let mut water = one(late::POTION);
                if !give(&mut inventory.slots, &mut water) {
                    let at = p.as_dvec3() + DVec3::new(0.5, 1.5, 0.5);
                    self.new_item(at, water, None, 0);
                }
                take_one(&mut inventory.slots[index]);
                self.blocks(|b| b.set_meta_notify(p, level - 1));
            }
            _ => {}
        }
    }

    /// ItemGlassBottle.onItemRightClick: a bottle of the water looked at, which stays.
    pub(super) fn fill_bottle(&mut self, inventory: &mut Inventory) {
        let water = self.look_ray(true).is_some_and(|hit| {
            let id = self.terrain.block(hit.pos);
            matches!(id, block::WATER_MOVING | block::WATER_STILL)
        });
        if !water {
            return;
        }
        let index = 36 + usize::from(inventory.selected);
        take_one(&mut inventory.slots[index]);
        let mut filled = one(late::POTION);
        if inventory.slots[index].is_none() {
            inventory.slots[index] = Some(filled);
        } else if !give(&mut inventory.slots, &mut filled) {
            self.throw(filled);
        }
    }

    /// ItemPotion.onFoodEaten: what is in the bottle at `index` works, and the bottle is left.
    /// Returns whether there was a potion to drink.
    pub(super) fn drink_potion(&mut self, slots: &mut [Option<ItemStack>; 45], index: usize) -> bool {
        let Some(stack) = slots[index].filter(|stack| stack.id == late::POTION) else {
            return false;
        };
        if let Some(on) = potions::effect(stack.damage) {
            self.affect(Target::Player, on.effect, on.left, on.amplifier);
        }
        take_one(&mut slots[index]);
        let mut bottle = one(late::GLASS_BOTTLE);
        if slots[index].is_none() {
            slots[index] = Some(bottle);
        } else if !give(slots, &mut bottle) {
            self.throw(bottle);
        }
        true
    }

    /// ItemPotion.onItemRightClick with a splash potion: thrown where the player looks.
    pub(super) fn throw_potion(&mut self, inventory: &mut Inventory) {
        let index = 36 + usize::from(inventory.selected);
        let Some(stack) = inventory.slots[index] else {
            return;
        };
        take_one(&mut inventory.slots[index]);
        let pitch = 0.4 / (self.item_random.float() * 0.4 + 0.8);
        let feet = self.player.feet;
        self.sound(crate::sound_rules::Sound::new(
            "random.bow",
            0.5,
            pitch,
            feet,
        ));
        let eyes = feet + DVec3::Y * f64::from(1.62_f32) + DVec3::Y * f64::from(0.12_f32);
        let (yaw, look) = (self.player.yaw, self.player.pitch);
        let seed = self.seed_entity();
        let thrower = Some(Target::Player);
        let thrown = Entity::potion(eyes, yaw, look, thrower, stack.damage, seed);
        self.add_entity(thrown);
    }

    /// EntityThrowable.onUpdate for an EntityPotion: it flies as a snowball does, falling
    /// faster, and breaks on the first block or entity in its way.
    pub(super) fn tick_potion(&mut self, id: i32) {
        let mut entity = self.entities.remove(&id).expect("ticked by ID");
        self.flight_start(&mut entity);
        let a = entity.flight_mut().expect("thrown");
        a.shake = (a.shake - 1).max(0);
        a.air_ticks += 1;
        let from = entity.position;
        let mut to = from + entity.motion.velocity;
        let block_hit = crate::targeting::trace_solid(&self.terrain, from, to);
        if let Some(hit) = &block_hit {
            to = from + (to - from).normalize() * hit.distance;
        }
        let target = self.projectile_target(&entity, from, to);
        if target.is_some() || block_hit.is_some() {
            self.splash(&entity, target);
            entity.dead = true;
        }
        Self::flight_turn(&mut entity);
        self.flight_bubbles(&mut entity);
        let a = entity.flight_mut().expect("thrown");
        let drag = if a.in_water { 0.8_f32 } else { 0.99 };
        entity.motion.velocity *= f64::from(drag);
        entity.motion.velocity.y -= f64::from(0.05_f32);
        self.entities.insert(id, entity);
    }

    /// EntityPotion.func_40078_a: everyone living within 4 blocks has the effect, the less of
    /// it the further off they are, and who was hit has all of it. Then the bottle breaks.
    fn splash(&mut self, potion: &Entity, hit: Option<Target>) {
        let Kind::Potion { damage, flight } = &potion.kind else {
            return;
        };
        let at = potion.position;
        if let Some(on) = potions::effect(*damage) {
            let area = potion.bounds().inflate(DVec3::new(4., 2., 4.));
            let mut near: Vec<(Target, DVec3)> = (self.entities.iter())
                .filter(|(_, e)| e.living().is_some() && !e.dead && e.bounds().intersects(area))
                .map(|(&id, e)| (Target::Entity(id), e.position))
                .collect();
            if self.life.death_time <= 20 && self.player_box().intersects(area) {
                near.push((Target::Player, self.eyes()));
            }
            let by = flight.owner.map(|who| Attacker {
                at: crate::world_mobs::Surroundings::body(self, who)
                    .map_or(flight.owner_at, |body| body.position),
                who: Some(who),
            });
            for (who, stands) in near {
                let away = at.distance_squared(stands);
                if away >= 16. {
                    continue;
                }
                let share = if hit == Some(who) {
                    1.
                } else {
                    1. - away.sqrt() / 4.
                };
                if potions::at_once(on.effect) {
                    self.affect_at_once(who, on.effect, on.amplifier, share, by);
                } else {
                    let ticks = (share * f64::from(on.left) + 0.5) as i32;
                    if ticks > 20 {
                        self.affect(who, on.effect, ticks, on.amplifier);
                    }
                }
            }
        }
        let place = (at + DVec3::splat(0.5)).floor().as_ivec3();
        self.effects.push((2002, place, i32::from(*damage)));
    }

    /// EntityLiving.addPotionEffect.
    fn affect(&mut self, who: Target, effect: Effect, ticks: i32, amplifier: u8) {
        #[cfg(test)]
        tests::GIVEN.with_borrow_mut(|given| given.push((who, effect, ticks, amplifier)));
        match who {
            Target::Player => self.affect_player(effect, ticks, amplifier),
            Target::Entity(id) => self.affect_mob(id, effect, ticks, amplifier),
        }
    }
}

#[cfg(test)]
mod tests;
