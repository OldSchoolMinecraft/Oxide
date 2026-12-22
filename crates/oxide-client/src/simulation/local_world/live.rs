//! The singleplayer world lent to the mods for the game's turn (`crate::modding::mod_live`).

use super::*;
use crate::modding::mod_live::{Actor, Container, LiveWorld, LooseItem};

/// The world and the player's inventory, as the mods' turn borrows them.
pub(crate) struct Live<'a> {
    pub(crate) world: &'a mut LocalWorld,
    pub(crate) inventory: &'a mut Inventory,
    /// The guest whose doing the mods are told of, if it is one's.
    guest: Option<i32>,
}

impl<'a> Live<'a> {
    pub(crate) fn new(world: &'a mut LocalWorld, inventory: &'a mut Inventory) -> Self {
        Self {
            world,
            inventory,
            guest: None,
        }
    }
}

impl LiveWorld for Live<'_> {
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
        self.world.gone.push((entity, None));
        Some(stack)
    }

    fn order(&mut self, order: crate::content::WorldOrder) {
        use crate::content::WorldOrder as Order;
        let Some(guest) = self.guest else {
            return self.world.order(order, self.inventory);
        };
        if self.world.someone(guest).is_none() {
            // They left: what is about the world is done, and what is about them is not.
            let theirs = matches!(
                order,
                Order::Give(_) | Order::SetSlot { .. } | Order::Launch(_) | Order::Travel { .. }
            );
            if !theirs {
                self.world.order(order, self.inventory);
            }
            return;
        }
        self.world.as_player(guest, |w| {
            let mut inventory = Inventory::default();
            inventory.slots = w.player.slots;
            w.order(order, &mut inventory);
            w.player.slots = inventory.slots;
        });
    }

    fn act_as(&mut self, guest: Option<i32>) -> Option<Actor> {
        self.guest = guest;
        let Some(player) = self.world.someone(guest?) else {
            return Some(Actor::default());
        };
        Some(Actor {
            position: player.data.feet.to_array(),
            yaw: player.data.yaw,
            pitch: player.data.pitch,
            health: player.data.health,
            dimension: player.data.dimension,
            on_ground: player.data.on_ground,
            sneaking: player.sneaking,
            slots: player.data.slots,
            selected: player.selected,
        })
    }

    fn tell(&mut self, line: String) {
        if let Some(guest) = self.guest
            && self.world.mod_lines.len() < 256
        {
            self.world.mod_lines.push((guest, line));
        }
    }
}
