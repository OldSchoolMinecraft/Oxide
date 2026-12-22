//! A guest's inventory and the container they have open: their clicks are made again here, on
//! what is really in the slots, and what their screen shows is put right where it differs
//! (NetServerHandler.handleWindowClick and Container.updateCraftingResults).

use crate::{
    inventory::{Inventory, ItemStack},
    local_world::LocalWorld,
    protocol::server::{self as says, ClientPacket},
};

type Slots = Vec<Option<ItemStack>>;

/// What the guest's game holds, as far as it was told or worked out by itself.
pub struct Shown {
    player: [Option<ItemStack>; 45],
    window: Option<(u8, Slots, [i16; 3])>,
    cursor: Option<ItemStack>,
    /// It may hold something else: everything is sent again.
    doubtful: bool,
    /// The window of a refused click. Until their game says it knows, its clicks are made on
    /// what it no longer holds, and are refused as well (Container.setCanCraft).
    refused: Option<u8>,
}

/// A click as the guest's game tells of it.
pub struct Click {
    pub window: u8,
    pub slot: i16,
    pub button: u8,
    pub action: i16,
    pub shift: bool,
    /// What it took hold of, as their game has it.
    pub claimed: Option<ItemStack>,
}

impl Default for Shown {
    fn default() -> Self {
        Self {
            player: [None; 45],
            window: None,
            cursor: None,
            doubtful: true,
            refused: None,
        }
    }
}

/// The window number of the cursor's own slot.
const CURSOR: u8 = 255;

impl Shown {
    /// The held slot is told again, whatever it was thought to hold: the guest's game used
    /// it up as it saw fit.
    pub fn doubt_held(&mut self, inventory: &Inventory, send: &mut dyn FnMut(Vec<u8>)) {
        let slot = 36 + usize::from(inventory.selected.min(8));
        self.player[slot] = inventory.slots[slot];
        send(says::set_slot(0, slot as i16, inventory.slots[slot]));
    }

    /// Tells the guest what differs.
    pub fn update(&mut self, inventory: &Inventory, send: &mut dyn FnMut(Vec<u8>)) {
        // The player's own window is open for as long as nothing else is.
        let open = inventory.window.as_ref().filter(|w| w.id != 0);
        match (open, &mut self.window) {
            (Some(w), Some((id, slots, progress))) if *id == w.id => {
                if self.doubtful {
                    slots.clone_from(&w.slots);
                    send(says::window_items(w.id, &w.slots));
                } else {
                    for (slot, (old, new)) in slots.iter_mut().zip(&w.slots).enumerate() {
                        if old != new {
                            *old = *new;
                            send(says::set_slot(w.id, slot as i16, *new));
                        }
                    }
                }
                for (n, (old, new)) in progress.iter_mut().zip(w.progress).enumerate() {
                    if *old != new {
                        *old = new;
                        send(says::window_progress(w.id, n as i16, new));
                    }
                }
            }
            (Some(w), _) => {
                if let Ok(open) = says::open_window(w.id, w.kind, &w.title, w.top_slots as u8) {
                    send(open);
                }
                send(says::window_items(w.id, &w.slots));
                for (n, &value) in w.progress.iter().enumerate() {
                    if value != 0 {
                        send(says::window_progress(w.id, n as i16, value));
                    }
                }
                self.window = Some((w.id, w.slots.clone(), w.progress));
            }
            (None, Some((id, ..))) => {
                // Theirs is closed already if they asked for it.
                send(says::close_window(*id));
                self.window = None;
            }
            (None, None) => {}
        }
        // The window showed the main inventory's changes; the armour is only in window 0.
        let within = if open.is_some() { 9 } else { 45 };
        if self.doubtful && open.is_none() {
            send(says::window_items(0, &inventory.slots));
        } else {
            for slot in 0..within {
                if self.player[slot] != inventory.slots[slot] {
                    send(says::set_slot(0, slot as i16, inventory.slots[slot]));
                }
            }
        }
        self.player = inventory.slots;
        if self.cursor != inventory.cursor || self.doubtful {
            send(says::set_slot(CURSOR, -1, inventory.cursor));
            self.cursor = inventory.cursor;
        }
        self.doubtful = false;
    }

    /// The guest closed their window by themselves.
    pub fn closed(&mut self) {
        self.refused = None;
        self.window = None;
        self.cursor = None;
    }

    /// Their game knows of a refusal.
    pub fn answered(&mut self, window: u8) {
        self.refused.take_if(|refused| *refused == window);
    }

    /// Has their game take a click back.
    pub fn refuse(&mut self, click: &Click, send: &mut dyn FnMut(Vec<u8>)) {
        send(says::transaction(click.window, click.action, false));
        self.refused = Some(click.window);
        self.doubtful = true;
    }

    /// The guest's game works out what a click of theirs does as this one does, so what the
    /// slots hold after one it agrees on is what it shows.
    fn agreed(&mut self, inventory: &Inventory) {
        if let Some(w) = &inventory.window {
            if w.id == 0 {
                self.player = inventory.slots;
            } else if let Some((id, slots, _)) = &mut self.window
                && *id == w.id
            {
                slots.clone_from(&w.slots);
            }
        }
        self.cursor = inventory.cursor;
    }
}

/// A click of a guest's. The world's window is the one that holds the slots.
pub fn click(
    world: &mut LocalWorld,
    inventory: &mut Inventory,
    shown: &mut Shown,
    click: &Click,
    send: &mut dyn FnMut(Vec<u8>),
) {
    // A player's own window opens without a word.
    if click.window == 0 && inventory.window.is_none() {
        inventory.open_player();
    }
    let slot = click.slot;
    let there = inventory.window.as_ref().is_some_and(|w| {
        w.id == click.window
            && (slot == -999 || usize::try_from(slot).is_ok_and(|slot| slot < w.slots.len()))
    });
    if !there || shown.refused == Some(click.window) {
        shown.refuse(click, send);
        return;
    }
    let made = world.click_window(inventory, |inventory| {
        let packet = inventory.click(slot, click.button, click.shift)?;
        // Nobody answers this one: it is done.
        let Ok(ClientPacket::Click { action, stack, .. }) =
            says::read_client_packet(&mut packet.as_slice())
        else {
            return None;
        };
        inventory.transaction(click.window, action, true);
        Some(stack)
    });
    inventory.confirmed_crafts.clear();
    for stack in std::mem::take(&mut inventory.thrown) {
        world.throw(stack);
    }
    // A click that does nothing here is agreed on by a game that made nothing of it either.
    if made == Some(click.claimed) {
        send(says::transaction(click.window, click.action, true));
        shown.agreed(inventory);
    } else {
        shown.refuse(click, send);
    }
}

/// Container.onCraftGuiClosed: what the cursor and a crafting grid hold is thrown, and the
/// container is as the window left it.
pub fn close(world: &mut LocalWorld, inventory: &mut Inventory) {
    let mut thrown: Vec<ItemStack> = inventory.cursor.take().into_iter().collect();
    let own = inventory.window.as_ref().is_none_or(|w| w.id == 0);
    if let Some(w) = inventory
        .window
        .as_ref()
        .filter(|w| w.id != 0 && w.kind == 1)
    {
        thrown.extend(w.slots[1..10].iter().flatten());
    }
    if own {
        thrown.extend(inventory.slots[1..5].iter_mut().filter_map(Option::take));
        inventory.slots[0] = None;
    }
    if !own {
        world.close_window(inventory);
    }
    let _ = inventory.close();
    let feet = world.player.feet.floor().as_ivec3();
    let land = (world.terrain.chunks).contains_key(&(feet.x >> 4, feet.z >> 4));
    for mut stack in thrown {
        // With no land loaded there it would fall out of the world.
        if !land {
            crate::local_world::give(&mut inventory.slots, &mut stack);
        }
        if stack.count > 0 {
            world.throw(stack);
        }
    }
}
