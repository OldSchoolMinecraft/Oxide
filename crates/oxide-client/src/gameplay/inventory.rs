//! Player window 0: crafting 0..4, armor 5..8, storage 9..35, hotbar 36..44.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ItemStack {
    pub id: u16,
    pub count: u8,
    pub damage: u16,
    /// What Release 1.0's enchantment table put on it; nothing on any of Beta's.
    pub enchants: crate::enchants::Enchants,
}

/// The brewing stand's kind of window: Release 1.0's number for it.
pub const BREWING: u8 = 5;

#[derive(Debug)]
pub struct Window {
    pub id: u8,
    pub kind: u8,
    pub title: String,
    pub top_slots: usize,
    pub slots: Vec<Option<ItemStack>>,
    pub pending: Option<i16>,
    pub progress: [i16; 3],
    /// ContainerEnchantment.nameSeed: what the enchantment table's offers are written in.
    /// Their levels are its `progress`.
    pub names: i64,
    // A server result (including an empty result) wins until this grid changes.
    server_crafting_grid: Option<Vec<Option<ItemStack>>>,
    alpha: bool,
    /// A singleplayer world's grid, where a mod's recipes are found beside Alpha's.
    mods: bool,
}
struct PendingClick {
    window: u8,
    action: i16,
    before: Vec<Option<ItemStack>>,
    after: Vec<Option<ItemStack>>,
    cursor_before: Option<ItemStack>,
    cursor_after: Option<ItemStack>,
    crafted: Option<(ItemStack, bool)>,
    slot_revisions: Vec<u64>,
    cursor_revision: u64,
    server_crafting_grid: Option<Vec<Option<ItemStack>>>,
}
#[derive(Default)]
struct Drag {
    button: u8,
    slots: Vec<i16>,
}
pub struct Inventory {
    player_server_crafting_grid: Option<Vec<Option<ItemStack>>>,
    last_pickup_click: Option<(i16, web_time::Instant, ItemStack)>,
    slot_revisions: Vec<u64>,
    cursor_revision: u64,
    retry_packets: std::collections::VecDeque<Vec<u8>>,
    hotbar_pickups: [Option<web_time::Instant>; 9],
    queued_clicks: std::collections::VecDeque<(i16, u8, bool)>,
    drag: Option<Drag>,
    pub confirmed_crafts: Vec<(ItemStack, bool)>,
    /// What clicks outside the window threw, for singleplayer to drop (Container.slotClick).
    pub thrown: Vec<ItemStack>,
    pending_clicks: std::collections::VecDeque<PendingClick>,
    /// The id and top slot count of the container last closed, whose replies may still come:
    /// the server answers what was sent before the close it has not read yet.
    closed: Option<(u8, usize)>,
    pub window: Option<Window>,
    pub cursor: Option<ItemStack>,
    action: i16,
    pub slots: [Option<ItemStack>; 45],
    pub selected: u8,
    /// The server's version. Alpha 1.2.6 and Beta 1.1_02 screens have Alpha's recipes, no
    /// shift-click, and stacks told apart by ID alone.
    pub version: crate::protocol::Version,
    /// A singleplayer world's `mechanics.crafting`: whether its screens are Alpha's. `None`
    /// on a server, where `version` says.
    pub alpha_crafting: Option<bool>,
}

impl Default for Inventory {
    fn default() -> Self {
        Self {
            player_server_crafting_grid: None,
            last_pickup_click: None,
            slot_revisions: Vec::new(),
            cursor_revision: 0,
            retry_packets: Default::default(),
            hotbar_pickups: [None; 9],
            queued_clicks: Default::default(),
            drag: None,
            confirmed_crafts: Vec::new(),
            thrown: Vec::new(),
            pending_clicks: Default::default(),
            closed: None,
            window: None,
            cursor: None,
            action: 0,
            slots: [None; 45],
            selected: 0,
            version: Default::default(),
            alpha_crafting: None,
        }
    }
}

impl Inventory {
    /// Alpha's screens: its recipes, no shift-click, and stacks told apart by ID alone.
    fn alpha(&self) -> bool {
        self.alpha_crafting
            .unwrap_or_else(|| self.version.alpha_rules())
    }

    pub fn open_player(&mut self) {
        self.cancel_pointer();
        self.pending_clicks.clear();
        self.retry_packets.clear();
        // A chest closed a moment ago may still be answered; the player's own window is not
        // something the server opens, so only its replies end here.
        self.closed = self.closed.filter(|&(id, _)| id != 0);
        self.slot_revisions = vec![0; 45];
        self.window = Some(Window {
            id: 0,
            kind: 4,
            title: "Crafting".into(),
            top_slots: 9,
            slots: self.slots.to_vec(),
            pending: None,
            progress: [0; 3],
            names: 0,
            server_crafting_grid: self.player_server_crafting_grid.clone(),
            alpha: self.alpha(),
            mods: self.alpha_crafting.is_some(),
        });
        refresh_crafting(self.window.as_mut().unwrap());
    }

    pub fn open(&mut self, id: u8, kind: u8, title: String, slots: u8) {
        self.cancel_pointer();
        self.pending_clicks.clear();
        self.retry_packets.clear();
        // The server opened another window, so it has nothing more to say about the last one.
        self.closed = None;
        let slots = match kind {
            // ContainerChest has size / 9 whole rows: Essentials' disposal and free signs
            // send a 40-slot InventoryPlayer, so four rows and the player's slots after them.
            0 => slots / 9 * 9,
            1 => 10,
            2 => 3,
            3 => 9,
            BREWING => 4,
            _ => slots,
        };
        self.cursor = None;
        self.slot_revisions = vec![0; usize::from(slots) + 36];
        self.window = Some(Window {
            id,
            kind,
            title,
            top_slots: usize::from(slots),
            slots: vec![None; usize::from(slots) + 36],
            pending: None,
            progress: [0; 3],
            names: 0,
            server_crafting_grid: None,
            alpha: self.alpha(),
            mods: self.alpha_crafting.is_some(),
        });
    }
    /// EntityClientPlayerMP.closeScreen closes at once, whatever the server has yet to answer.
    /// The window's clicks already predicted are given back, to be sent before the close;
    /// those sent and unanswered stay, so a late answer still settles them.
    pub fn close(&mut self) -> Option<(Window, std::collections::VecDeque<Vec<u8>>)> {
        self.cancel_pointer();
        let w = self.window.take()?;
        self.closed = Some((w.id, w.top_slots));
        self.pending_clicks.retain(|p| p.window == w.id);
        Some((w, std::mem::take(&mut self.retry_packets)))
    }
    /// A container's slots below its top are the player's storage 9..44.
    fn closed_player_slot(&self, window: u8, slot: usize) -> Option<usize> {
        let (_, top) = self.closed.filter(|&(id, _)| id == window && id != 0)?;
        (top..top + 36).contains(&slot).then(|| slot - top + 9)
    }
    /// What the server says of one of the player's own slots 9..44, shown in any window open.
    fn set_player_slot(&mut self, index: usize, stack: Option<ItemStack>) {
        self.slots[index] = stack.filter(|s| s.count > 0 && s.id != 0);
        if let Some(w) = &mut self.window {
            let target = if w.id == 0 {
                index
            } else {
                w.top_slots + index - 9
            };
            if target < w.slots.len() {
                w.slots[target] = self.slots[index];
                self.slot_revisions[target] = self.slot_revisions[target].wrapping_add(1);
            }
        }
    }
    pub fn cancel_pointer(&mut self) {
        self.last_pickup_click = None;
        self.drag = None;
        self.queued_clicks.clear();
    }
    pub fn pointer_down(&mut self, slot: i16, button: u8, shift: bool) {
        self.pointer_down_at(slot, button, shift, web_time::Instant::now());
    }
    fn pointer_down_at(&mut self, slot: i16, button: u8, shift: bool, now: web_time::Instant) {
        if button > 1 || slot == -1 {
            return;
        }
        let previous = self.last_pickup_click.take();
        if button == 0 && !shift && slot >= 0 {
            if let Some((previous_slot, time, item)) = previous
                && previous_slot == slot
                && now.saturating_duration_since(time).as_millis() < 250
                && self
                    .cursor
                    .is_some_and(|held| crate::item_names::same_kind(held, item))
                && self
                    .window
                    .as_ref()
                    .is_some_and(|w| slot_accepts(w.kind, slot as usize, Some(item)))
                && crate::registry::max_stack(item.id) > 1
            {
                self.gather_stack();
                self.drag = None;
                return;
            }
            if self.cursor.is_none()
                && let Some(item) = self
                    .window
                    .as_ref()
                    .and_then(|w| w.slots.get(slot as usize))
                    .copied()
                    .flatten()
            {
                self.last_pickup_click = Some((slot, now, item));
            }
        }
        // Beta ordinary clicks occur on mouse-down. Right-drag painting is a
        // Oxide extension, encoded as ordinary right clicks on first entry.
        self.drag = (button == 1 && self.cursor.is_some() && slot >= 0 && !shift).then(|| Drag {
            button,
            slots: vec![slot],
        });
        if self.queued_clicks.len() < 256 {
            self.queued_clicks.push_back((slot, button, shift));
        }
    }
    fn gather_stack(&mut self) {
        let Some(held) = self.cursor else {
            return;
        };
        let limit = crate::registry::max_stack(held.id);
        if held.count >= limit {
            return;
        }
        let Some(w) = &self.window else {
            return;
        };
        let mut sources: Vec<_> = w
            .slots
            .iter()
            .enumerate()
            .filter_map(|(i, s)| {
                s.filter(|s| {
                    crate::item_names::same_kind(*s, held)
                        && slot_accepts(w.kind, i, Some(held))
                        && slot_limit(w.kind, i) >= limit
                })
                .map(|s| (i, s.count))
            })
            .collect();
        sources.sort_by_key(|&(i, count)| (count >= limit, i));
        for (source, _) in sources {
            let Some(carried) = self.cursor else {
                break;
            };
            if carried.count >= limit || self.pending_clicks.len() >= 128 {
                break;
            }
            let w = self.window.as_ref().unwrap();
            let Some(stack) = w.slots[source] else {
                continue;
            };
            if !crate::item_names::same_kind(carried, stack) {
                continue;
            }
            let sequence = if u16::from(carried.count) + u16::from(stack.count) <= u16::from(limit)
            {
                vec![source, source]
            } else {
                // Ordinary Beta clicks cannot pull a partial stack into an
                // occupied cursor. Temporarily park/swap it, merge, put the
                // remainder back and restore the temporary slot exactly.
                let temporary = w
                    .slots
                    .iter()
                    .enumerate()
                    .filter(|(i, s)| {
                        *i != source
                            && slot_accepts(w.kind, *i, Some(carried))
                            && slot_limit(w.kind, *i) >= carried.count
                            && s.is_none_or(|s| !crate::item_names::same_kind(s, carried))
                    })
                    .min_by_key(|(i, s)| (s.is_some(), *i))
                    .map(|(i, _)| i);
                let Some(temporary) = temporary else {
                    continue;
                };
                vec![temporary, source, temporary, source, temporary]
            };
            if self.pending_clicks.len() + sequence.len() > 128 {
                break;
            }
            for slot in sequence {
                if let Some(packet) = self.click(slot as i16, 0, false) {
                    self.retry_packets.push_back(packet);
                }
            }
        }
    }
    pub fn pointer_move(&mut self, slot: i16) {
        let Some(drag) = &mut self.drag else {
            return;
        };
        if slot < 0 || drag.slots.contains(&slot) {
            return;
        }
        drag.slots.push(slot);
        let (Some(held), Some(w)) = (self.cursor, &self.window) else {
            return;
        };
        let index = slot as usize;
        if w.slots.get(index).is_some_and(|s| {
            s.is_none_or(|s| {
                crate::item_names::same_kind(s, held)
                    && s.count < slot_limit(w.kind, index).min(crate::registry::max_stack(held.id))
            })
        }) && slot_accepts(w.kind, index, Some(held))
            && self.queued_clicks.len() < 256
        {
            self.queued_clicks.push_back((slot, 1, false));
        }
    }
    pub fn pointer_up(&mut self, button: u8) {
        if self.drag.as_ref().is_some_and(|d| d.button == button) {
            self.drag = None;
        }
    }
    pub fn retry_click(&mut self, packet: Vec<u8>) {
        self.retry_packets.push_front(packet);
    }
    pub fn next_click(&mut self) -> Option<Vec<u8>> {
        self.window.as_ref()?;
        if let Some(packet) = self.retry_packets.pop_front() {
            return Some(packet);
        }
        if self.pending_clicks.len() >= 128 {
            return None;
        }
        while let Some((slot, button, shift)) = self.queued_clicks.pop_front() {
            let packet = if shift {
                self.shift_click(slot, button)
            } else {
                self.click(slot, button, false)
            };
            if packet.is_some() {
                return packet;
            }
        }
        None
    }
    /// The player's shift-click. Beta's own moves a stack between the window's halves and
    /// takes one crafting result; three things later versions do are made here out of clicks
    /// a Beta server already knows, so they work on any server: on a crafting result,
    /// crafting until the ingredients run out, in a furnace, sending what can be smelted or
    /// burnt to its slot, and in the player's own window, putting armour on. The first
    /// click's packet is returned and the others follow it.
    fn shift_click(&mut self, slot: i16, button: u8) -> Option<Vec<u8>> {
        let kind = self.window.as_ref()?.kind;
        if self.alpha() {
            return self.click(slot, button, true);
        }
        if slot == 0 && matches!(kind, 1 | 4) {
            return self.craft_all(button);
        }
        let target = match kind {
            2 if slot >= 3 => self.furnace_target(slot as usize),
            4 if slot >= 9 => self.armor_target(slot as usize),
            BREWING if slot >= 4 => self.stand_target(slot as usize),
            _ => None,
        };
        if let Some(target) = target {
            return self.move_stack(slot as usize, target);
        }
        self.click(slot, button, true)
    }
    /// AbstractContainerMenu.doClick's QUICK_MOVE on a result slot: one shift-click after
    /// another while the result stays the same stack. Unlike it, a result that would not go
    /// whole into the player's slots is left uncrafted, because a Beta server throws the
    /// part that did not fit away (ContainerWorkbench.getStackInSlot). Beta's own single
    /// shift-click is still made first, whatever it does.
    fn craft_all(&mut self, button: u8) -> Option<Vec<u8>> {
        let result = self.window.as_ref()?.slots.first().copied().flatten();
        let packet = self.click(0, button, true)?;
        while let Some(result) = result
            && let Some(w) = &self.window
            && w.slots[0] == Some(result)
        {
            let mut slots = w.slots.clone();
            let mut moving = result;
            let indices = (w.top_slots..slots.len()).rev().collect();
            merge_into(&mut slots, &mut moving, indices);
            if moving.count > 0 {
                break;
            }
            match self.click(0, button, true) {
                Some(packet) => self.retry_packets.push_back(packet),
                None => break,
            }
        }
        Some(packet)
    }
    /// AbstractFurnaceMenu.quickMoveStack for one of the player's slots: what smelts goes
    /// to the input and other fuel to the fuel slot; anything else, as in Beta, between the
    /// storage and the hotbar. None is Beta's own shift-click.
    fn furnace_target(&self, slot: usize) -> Option<usize> {
        let stack = self.window.as_ref()?.slots.get(slot).copied().flatten()?;
        // The stack is carried over on the cursor, which has to be free and able to put
        // all of it down again.
        if self.cursor.is_some() || stack.count > 64 {
            return None;
        }
        if crate::registry::smelted(stack.id).is_some() {
            Some(0)
        } else if crate::world_tiles::burn_time(Some(stack)) > 0 {
            Some(1)
        } else {
            None
        }
    }
    /// Release 1.6.4's ContainerBrewingStand.transferStackInSlot for one of the player's slots:
    /// an ingredient goes in at the top, and a bottle to the first place that has none. Release
    /// 1.0's own shift-click, which None is, only moves between the storage and the hotbar.
    fn stand_target(&self, slot: usize) -> Option<usize> {
        let slots = &self.window.as_ref()?.slots;
        let stack = slots.get(slot).copied().flatten()?;
        // As in a furnace, it is carried over on the cursor.
        if self.cursor.is_some() || stack.count > 64 {
            return None;
        }
        (0..4).find(|&target| {
            crate::potions::slot_takes(target, stack.id)
                && slots[target].is_none_or(|there| {
                    target == crate::potions::INGREDIENT_SLOT
                        && crate::item_names::same_kind(there, stack)
                        && there.count < crate::registry::max_stack(stack.id)
                })
        })
    }
    /// Release 1.6.4's ContainerPlayer.transferStackInSlot for one of the player's slots: a
    /// piece of armour goes on where nothing is worn yet. Anything else, a pumpkin too, moves
    /// between the storage and the hotbar. None is Beta's own shift-click.
    fn armor_target(&self, slot: usize) -> Option<usize> {
        let slots = &self.window.as_ref()?.slots;
        let stack = slots.get(slot).copied().flatten()?;
        // As in a furnace, the piece is carried over on the cursor.
        if self.cursor.is_some() || stack.count > 64 || !ARMOR.contains(&stack.id) {
            return None;
        }
        armor_slot(stack.id).filter(|&target| slots[target].is_none())
    }
    /// Moves what `target` has room for from `source` with ordinary clicks: the stack is
    /// picked up, put on the target, and what is left put back. Nothing is done when the
    /// target can take none of it, as quickMoveStack does nothing.
    fn move_stack(&mut self, source: usize, target: usize) -> Option<Vec<u8>> {
        let w = self.window.as_ref()?;
        let stack = w.slots.get(source).copied().flatten()?;
        let room = match w.slots.get(target).copied()? {
            None => true,
            Some(there) => {
                crate::item_names::same_kind(there, stack)
                    && there.count < crate::registry::max_stack(stack.id)
            }
        };
        if !room || self.pending_clicks.len() + 3 > 128 {
            return None;
        }
        let packet = self.click(source as i16, 0, false)?;
        for slot in [target, source] {
            if self.cursor.is_none() {
                break;
            }
            if let Some(packet) = self.click(slot as i16, 0, false) {
                self.retry_packets.push_back(packet);
            }
        }
        Some(packet)
    }
    pub fn click(&mut self, slot: i16, button: u8, shift: bool) -> Option<Vec<u8>> {
        // GuiContainer.mouseClicked in Alpha: no shift transfer, and same ID is same item.
        let alpha = self.alpha();
        let mods = self.alpha_crafting.is_some();
        let shift = shift && !alpha;
        let same = |a: ItemStack, b: ItemStack| {
            if alpha {
                a.id == b.id
            } else {
                crate::item_names::same_kind(a, b)
            }
        };
        let w = self.window.as_mut()?;
        if self.pending_clicks.len() >= 128 || button > 1 {
            return None;
        }
        refresh_crafting(w);
        let mut after = w.slots.clone();
        let mut cursor = self.cursor;
        let expected = if slot == -999 {
            if let Some(c) = &mut cursor {
                let count = if button == 0 { c.count } else { 1 };
                if self.thrown.len() < 64 {
                    self.thrown.push(ItemStack { count, ..*c });
                }
                if button == 0 || c.count <= 1 {
                    cursor = None;
                } else {
                    c.count -= 1;
                }
            }
            None
        } else {
            let index = usize::try_from(slot).ok()?;
            let original = *after.get(index)?;
            if index == 0 && matches!(w.kind, 1 | 4) {
                let output = original?;
                if shift {
                    // Container.slotClick makes the transfer again while the result left in
                    // the slot is a smaller stack than the one it took.
                    let mut result = output;
                    loop {
                        let mut moving = result;
                        let indices = (w.top_slots..after.len()).rev().collect();
                        merge_into(&mut after, &mut moving, indices);
                        if moving.count == result.count {
                            break;
                        }
                        consume_recipe(&mut after, w.kind, alpha, mods);
                        match after[0] {
                            Some(next) if next.count < result.count => result = next,
                            _ => break,
                        }
                    }
                } else if cursor.is_none_or(|c| {
                    same(c, output)
                        && u16::from(c.count) + u16::from(output.count)
                            <= u16::from(crate::registry::max_stack(c.id))
                }) {
                    cursor = Some(ItemStack {
                        count: cursor.map_or(0, |c| c.count) + output.count,
                        ..output
                    });
                    consume_recipe(&mut after, w.kind, alpha, mods);
                }
                if shift && after == w.slots {
                    None
                } else {
                    original
                }
            } else if shift && (w.kind == 3 || w.kind == crate::enchanting::WINDOW && index > 0) {
                // ContainerDispenser inherits Beta's no-op shift transfer, and
                // ContainerEnchantment's moves only what is in the table.
                original
            } else if shift {
                let mut moving = original?;
                let range = if matches!(w.kind, 1 | 2 | 4 | BREWING) && index >= w.top_slots {
                    if index < w.top_slots + 27 {
                        w.top_slots + 27..w.top_slots + 36
                    } else {
                        w.top_slots..w.top_slots + 27
                    }
                } else if index < w.top_slots {
                    w.top_slots..after.len()
                } else {
                    0..w.top_slots
                };
                let mut indices: Vec<_> = range
                    .filter(|&i| i != index && slot_accepts(w.kind, i, Some(moving)))
                    .collect();
                // Container.func_28125_a: only a chest and the furnace result fill from the
                // end; the crafting grid and the armour fill from the first slot.
                if index < w.top_slots && !matches!(w.kind, 1 | 4) && (w.kind != 2 || index == 2) {
                    indices.reverse();
                }
                merge_into(&mut after, &mut moving, indices);
                if moving.count == original.unwrap().count {
                    if matches!(w.kind, 1 | 2 | 4 | BREWING) {
                        None
                    } else {
                        original
                    }
                } else {
                    after[index] = (moving.count > 0).then_some(moving);
                    original
                }
            } else {
                match (cursor, original) {
                    (None, Some(mut item)) => {
                        let n = if button == 0 {
                            item.count
                        } else {
                            item.count.div_ceil(2)
                        };
                        cursor = Some(ItemStack { count: n, ..item });
                        item.count -= n;
                        after[index] = (item.count > 0).then_some(item);
                    }
                    (Some(mut held), None) => {
                        if slot_accepts(w.kind, index, Some(held)) {
                            let n = if button == 0 { held.count } else { 1 }
                                .min(slot_limit(w.kind, index));
                            after[index] = Some(ItemStack { count: n, ..held });
                            held.count -= n;
                            cursor = (held.count > 0).then_some(held);
                        }
                    }
                    (Some(mut held), Some(mut item)) => {
                        if same(held, item) {
                            if slot_accepts(w.kind, index, Some(held)) {
                                // Container.slotClick caps the amount by the room under the
                                // slot's limit and under the item's own, and does not stop
                                // at zero: on a stack larger than the item allows the room
                                // is negative, and the excess comes off it onto the cursor.
                                let there = i32::from(item.count);
                                let n = i32::from(if button == 0 { held.count } else { 1 })
                                    .min(i32::from(slot_limit(w.kind, index)) - there)
                                    .min(i32::from(crate::registry::max_stack(held.id)) - there)
                                    .max(i32::from(held.count) - i32::from(u8::MAX));
                                item.count = (there + n) as u8;
                                held.count = (i32::from(held.count) - n) as u8;
                                after[index] = Some(item);
                                cursor = (held.count > 0).then_some(held);
                            } else if u16::from(held.count) + u16::from(item.count)
                                <= u16::from(crate::registry::max_stack(held.id))
                            {
                                held.count += item.count;
                                after[index] = None;
                                cursor = Some(held);
                            }
                        } else if slot_accepts(w.kind, index, Some(held))
                            && held.count <= slot_limit(w.kind, index)
                        {
                            after[index] = Some(held);
                            cursor = Some(item);
                        }
                    }
                    _ => {}
                }
                original
            }
        };
        // Ordinary inventory clicks do not change the crafting matrix in Java.
        // Recompute only when ingredients changed; otherwise retain slot 0.
        if crafting_grid(&after, w.kind) != crafting_grid(&w.slots, w.kind) {
            refresh_slots(&mut after, w.kind, alpha, mods);
        }
        self.action = self.action.wrapping_add(1);
        if w.pending.is_none() {
            w.pending = Some(self.action);
        }
        let crafted = if ((slot == 0 && matches!(w.kind, 1 | 4)) || (slot == 2 && w.kind == 2))
            && (after != w.slots || cursor != self.cursor)
        {
            expected.map(|item| (item, w.kind == 2))
        } else {
            None
        };
        self.pending_clicks.push_back(PendingClick {
            window: w.id,
            action: self.action,
            before: w.slots.clone(),
            after: after.clone(),
            cursor_before: self.cursor,
            cursor_after: cursor,
            crafted,
            slot_revisions: self.slot_revisions.clone(),
            cursor_revision: self.cursor_revision,
            server_crafting_grid: w.server_crafting_grid.clone(),
        });
        w.slots = after;
        refresh_crafting(w);
        self.cursor = cursor;
        player_slots_from(&mut self.slots, w);
        Some(match self.version {
            crate::protocol::Version::Beta11 => {
                crate::protocol::beta11::window_click(w.id, slot, button, self.action, expected)
            }
            _ => crate::protocol::window_click(w.id, slot, button, self.action, shift, expected),
        })
    }
    pub fn transaction(&mut self, id: u8, action: i16, accepted: bool) {
        if self.window.as_ref().is_none_or(|w| w.id != id) {
            // A closed window's answer. A refusal is followed by the window's slots, which
            // put the player's own right (`set_items`); nothing else of it is shown.
            if self.closed.is_some_and(|(closed, _)| closed == id)
                && let Some(index) = self
                    .pending_clicks
                    .iter()
                    .position(|p| p.window == id && p.action == action)
            {
                if accepted {
                    if let Some(p) = self.pending_clicks.remove(index)
                        && let Some(crafted) = p.crafted
                    {
                        self.confirmed_crafts.push(crafted);
                    }
                } else {
                    self.pending_clicks.drain(index..);
                }
            }
            return;
        }
        let Some(w) = &mut self.window else {
            return;
        };
        let Some(index) = self
            .pending_clicks
            .iter()
            .position(|p| p.window == id && p.action == action)
        else {
            return;
        };
        if accepted {
            if let Some(p) = self.pending_clicks.remove(index)
                && let Some(crafted) = p.crafted
            {
                self.confirmed_crafts.push(crafted);
            }
        } else {
            // Undo this action and dependent predictions in reverse order. A
            // server correction has its own revision and must never be undone.
            let preserve_result = w.server_crafting_grid.is_some()
                && self.slot_revisions.first() != self.pending_clicks[index].slot_revisions.first();
            for p in self.pending_clicks.drain(index..).rev() {
                for (i, slot) in w.slots.iter_mut().enumerate() {
                    if self.slot_revisions[i] == p.slot_revisions[i] && *slot == p.after[i] {
                        *slot = p.before[i];
                    }
                }
                if self.cursor_revision == p.cursor_revision && self.cursor == p.cursor_after {
                    self.cursor = p.cursor_before;
                }
                if self.slot_revisions.first() == p.slot_revisions.first() {
                    w.server_crafting_grid = p.server_crafting_grid;
                }
            }
            self.queued_clicks.clear();
            self.retry_packets.clear();
            self.drag = None;
            if preserve_result {
                w.server_crafting_grid = crafting_grid(&w.slots, w.kind).map(<[_]>::to_vec);
            }
            refresh_crafting(w);
        }
        w.pending = self.pending_clicks.front().map(|p| p.action);
        player_slots_from(&mut self.slots, w);
    }
    /// A click made now and sent with the next ones, as TabCrafting.setupRecipe makes its
    /// clicks one after another. False when it could not be made.
    pub fn click_now(&mut self, slot: i16, button: u8, shift: bool) -> bool {
        match self.click(slot, button, shift) {
            Some(packet) => {
                self.retry_packets.push_back(packet);
                true
            }
            None => false,
        }
    }
    /// Singleplayer's own change to the player's slots, which the open window shows too.
    pub fn set_player_slots(&mut self, slots: [Option<ItemStack>; 45]) {
        self.slots = slots;
        if let Some(w) = &mut self.window {
            if w.id == 0 {
                w.slots[..45].copy_from_slice(&slots);
            } else {
                let top = w.top_slots;
                w.slots[top..top + 36].copy_from_slice(&slots[9..45]);
            }
        }
    }
    /// Singleplayer's own change to the open window's slots (Slot.putStack), which the
    /// player's slots keep too.
    pub fn edit_window(&mut self, edit: impl FnMut(&mut Option<ItemStack>)) {
        let Some(w) = &mut self.window else {
            return;
        };
        w.slots.iter_mut().for_each(edit);
        refresh_crafting(w);
        player_slots_from(&mut self.slots, w);
    }
    pub fn hotbar(&self) -> &[Option<ItemStack>] {
        &self.slots[36..45]
    }
    pub fn held(&self) -> Option<ItemStack> {
        self.slots[36 + usize::from(self.selected)]
    }

    pub fn set_slot(&mut self, window: u8, slot: i16, stack: Option<ItemStack>) {
        self.set_slot_at(window, slot, stack, web_time::Instant::now());
    }

    fn set_slot_at(
        &mut self,
        window: u8,
        slot: i16,
        stack: Option<ItemStack>,
        now: web_time::Instant,
    ) {
        if window == 0 && (36..45).contains(&slot) {
            let index = slot as usize;
            self.hotbar_pickups[index - 36] = stack
                .filter(|new| {
                    new.count > 0 && self.slots[index].is_none_or(|old| old.count < new.count)
                })
                .map(|_| now);
        }
        // NetClientHandler checks the signed window sentinel, not the slot.
        if window == 255 {
            // There is no cursor outside a window. One sent for clicks answered after a close
            // is what the server throws when it reads the close (Container.onCraftGuiClosed).
            if self.window.is_none() {
                return;
            }
            self.cursor_revision = self.cursor_revision.wrapping_add(1);
            self.cursor = stack;
            return;
        }
        if let Some(w) = &mut self.window
            && w.id == window
            && let Ok(index) = usize::try_from(slot)
            && index < w.slots.len()
        {
            self.slot_revisions[index] = self.slot_revisions[index].wrapping_add(1);
            if crafting_grid(&w.slots, w.kind).is_some_and(|g| index > 0 && index <= g.len()) {
                self.slot_revisions[0] = self.slot_revisions[0].wrapping_add(1);
            }
            w.slots[index] = stack;
            if index == 0 {
                w.server_crafting_grid = crafting_grid(&w.slots, w.kind).map(<[_]>::to_vec);
                if window == 0 {
                    self.player_server_crafting_grid = w.server_crafting_grid.clone();
                }
            }
            if window == 0 {
                self.slots[index] = stack;
            }
            refresh_crafting(w);
            if window == 0 {
                self.slots.copy_from_slice(&w.slots[..45]);
            }
            if index >= w.top_slots && index < w.top_slots + 36 {
                let n = index - w.top_slots;
                self.slots[n + 9] = stack;
            }
            return;
        }
        if let Some(index) = usize::try_from(slot)
            .ok()
            .and_then(|slot| self.closed_player_slot(window, slot))
        {
            self.set_player_slot(index, stack);
            return;
        }
        if window == 0
            && let Ok(index) = usize::try_from(slot)
            && let Some(entry) = self.slots.get_mut(index)
        {
            *entry = stack.filter(|s| s.count > 0 && s.id != 0);
            if index >= 9
                && let Some(w) = &mut self.window
                && w.id != 0
            {
                let target = w.top_slots + index - 9;
                if target < w.slots.len() {
                    w.slots[target] = *entry;
                    self.slot_revisions[target] = self.slot_revisions[target].wrapping_add(1);
                }
            }
            if index == 0 {
                self.player_server_crafting_grid = Some(self.slots[1..5].to_vec());
            }
        }
    }

    pub fn set_items(&mut self, window: u8, stacks: &[Option<ItemStack>]) {
        if window == 0 {
            self.hotbar_pickups.fill(None);
        }
        if let Some(w) = &mut self.window
            && w.id == window
        {
            for revision in &mut self.slot_revisions {
                *revision = revision.wrapping_add(1);
            }
            for (i, s) in w.slots.iter_mut().enumerate() {
                *s = stacks.get(i).copied().flatten();
            }
            w.server_crafting_grid = crafting_grid(&w.slots, w.kind).map(<[_]>::to_vec);
            if window == 0 {
                self.slots.copy_from_slice(&w.slots[..45]);
                self.player_server_crafting_grid = w.server_crafting_grid.clone();
            } else {
                for n in 0..36 {
                    self.slots[n + 9] = stacks.get(w.top_slots + n).copied().flatten();
                }
            }
            return;
        }
        if window != 0 {
            if let Some((_, top)) = self.closed.filter(|&(id, _)| id == window) {
                for n in 0..36 {
                    self.set_player_slot(n + 9, stacks.get(top + n).copied().flatten());
                }
            }
            return;
        }
        self.slots.fill(None);
        for (slot, &stack) in stacks.iter().take(45).enumerate() {
            self.slots[slot] = stack.filter(|s| s.count > 0 && s.id != 0);
        }
        self.player_server_crafting_grid = Some(self.slots[1..5].to_vec());
        // Window 0 and the open container share the same InventoryPlayer.
        if let Some(w) = &mut self.window {
            for n in 0..36 {
                w.slots[w.top_slots + n] = self.slots[n + 9];
                self.slot_revisions[w.top_slots + n] =
                    self.slot_revisions[w.top_slots + n].wrapping_add(1);
            }
        }
    }

    pub fn pickup_remaining(&self, hotbar_slot: usize, now: web_time::Instant) -> f32 {
        self.hotbar_pickups
            .get(hotbar_slot)
            .copied()
            .flatten()
            .map_or(0., |started| {
                (5. - now.saturating_duration_since(started).as_secs_f32() * 20.).max(0.)
            })
    }

    pub fn select(&mut self, slot: u8) -> bool {
        if slot >= 9 || slot == self.selected {
            return false;
        }
        self.selected = slot;
        true
    }

    pub fn scrolled_slot(&self, steps: i32) -> u8 {
        (i32::from(self.selected) - steps.rem_euclid(9)).rem_euclid(9) as u8
    }

    pub fn armor(&self) -> u8 {
        armor(&self.slots)
    }

    /// Item.maxDamage. Alpha 1.2.6's tools, swords and hoes last 32 << tier uses, diamond
    /// tools and swords four times that, and its gold hoe ranks as stone.
    pub fn max_damage(&self, id: u16) -> u16 {
        let alpha = self.version.alpha_rules();
        match id {
            268..=271 | 283..=286 | 290 if alpha => 32,
            272..=275 | 291 | 294 if alpha => 64,
            256..=258 | 267 | 292 if alpha => 128,
            293 if alpha => 256,
            276..=279 if alpha => 1024,
            _ => crate::registry::max_damage(id),
        }
    }
}

/// InventoryPlayer.getTotalArmorValue over window-0 slots: the armour's points, scaled by
/// how much of its durability is left.
/// The player's slots as the open window shows them: all of window 0, or a container's last 36.
fn player_slots_from(slots: &mut [Option<ItemStack>; 45], w: &Window) {
    if w.id == 0 {
        slots.copy_from_slice(&w.slots[..45]);
    } else {
        for n in 0..36 {
            slots[n + 9] = w.slots[w.top_slots + n];
        }
    }
}
///
/// Release 1.0's (`mechanics.durability`) is each piece's own, by its material, worn or not
/// (EnumArmorMaterial.func_40574_b).
pub fn armor(slots: &[Option<ItemStack>; 45]) -> u8 {
    if crate::registry::late_wear() {
        const POINTS: [[u8; 4]; 5] = [
            [1, 3, 2, 1],
            [2, 5, 4, 1],
            [2, 6, 5, 2],
            [3, 8, 6, 3],
            [2, 5, 3, 1],
        ];
        return (slots[5..9].iter().flatten())
            .filter(|stack| ARMOR.contains(&stack.id))
            .map(|stack| usize::from(stack.id - ARMOR.start()))
            .map(|index| POINTS[index / 4][index % 4])
            .sum();
    }
    let (mut points, mut remaining, mut maximum) = (0_u32, 0_u32, 0_u32);
    for stack in slots[5..9].iter().flatten() {
        if !ARMOR.contains(&stack.id) {
            continue;
        }
        let index = usize::from(stack.id - 298);
        // ItemArmor: every material protects alike; only durability differs.
        let durability = [33, 48, 45, 39][index % 4] * [1, 2, 4, 8, 2][index / 4];
        points += [3, 8, 6, 3][index % 4];
        maximum += durability;
        remaining += durability.saturating_sub(u32::from(stack.damage));
    }
    (points.saturating_sub(1) * remaining)
        .checked_div(maximum)
        .map_or(0, |points| (points + 1).min(20) as u8)
}

/// ItemArmor: four pieces, helmet first, of five materials.
const ARMOR: std::ops::RangeInclusive<u16> = 298..=317;
fn armor_slot(id: u16) -> Option<usize> {
    if id == 86 {
        return Some(5);
    }
    ARMOR.contains(&id).then(|| 5 + usize::from(id - 298) % 4)
}
/// Slot.getSlotStackLimit: the inventory's limit, whatever the item's own is. A stack a
/// server made larger than its item allows goes whole into an empty slot.
fn slot_limit(kind: u8, slot: usize) -> u8 {
    // SlotEnchantmentTable and a stand's bottles too: one thing at a time.
    if kind == 4 && (5..9).contains(&slot)
        || kind == crate::enchanting::WINDOW && slot == 0
        || kind == BREWING && slot < crate::potions::INGREDIENT_SLOT
    {
        1
    } else {
        64
    }
}
fn refresh_crafting(w: &mut Window) {
    if let Some(grid) = crafting_grid(&w.slots, w.kind) {
        if w.server_crafting_grid.as_deref() == Some(grid) {
            return;
        }
        w.server_crafting_grid = None;
    }
    refresh_slots(&mut w.slots, w.kind, w.alpha, w.mods);
}
fn crafting_grid(slots: &[Option<ItemStack>], kind: u8) -> Option<&[Option<ItemStack>]> {
    match kind {
        1 => Some(&slots[1..10]),
        4 => Some(&slots[1..5]),
        _ => None,
    }
}
fn refresh_slots(slots: &mut [Option<ItemStack>], kind: u8, alpha: bool, mods: bool) {
    let size = match kind {
        1 => 3,
        4 => 2,
        _ => return,
    };
    let grid = &slots[1..=size * size];
    slots[0] = if alpha {
        crate::crafting::alpha_result(grid, size)
            .or_else(|| mods.then(|| crate::content::crafted(grid, size)).flatten())
    } else {
        crate::crafting::result(grid, size)
    };
}
fn consume_recipe(slots: &mut [Option<ItemStack>], kind: u8, alpha: bool, mods: bool) {
    let count = if kind == 4 { 4 } else { 9 };
    for slot in &mut slots[1..=count] {
        if let Some(s) = slot {
            if s.id == 335 {
                *slot = Some(ItemStack {
                    id: 325,
                    count: 1,
                    damage: 0,
                    enchants: Default::default(),
                });
            } else {
                s.count -= 1;
                if s.count == 0 {
                    *slot = None;
                }
            }
        }
    }
    refresh_slots(slots, kind, alpha, mods);
}
/// Container.func_28125_a, a shift-click's transfer: `moving` tops up the stacks of its
/// kind in `indices`' order, each to the item's own limit.
fn merge_into(slots: &mut [Option<ItemStack>], moving: &mut ItemStack, indices: Vec<usize>) {
    for &i in &indices {
        if let Some(s) = &mut slots[i]
            && crate::item_names::same_kind(*s, *moving)
        {
            let n = moving
                .count
                .min(crate::registry::max_stack(s.id).saturating_sub(s.count));
            s.count += n;
            moving.count -= n;
        }
    }
    // What is left goes whole into the first empty slot, even when it is more than the item
    // stacks to: a server's 64 cookies stay one stack.
    if moving.count > 0
        && let Some(i) = indices.into_iter().find(|&i| slots[i].is_none())
    {
        slots[i] = Some(*moving);
        moving.count = 0;
    }
}
fn slot_accepts(kind: u8, slot: usize, stack: Option<ItemStack>) -> bool {
    if kind == 4 && (5..9).contains(&slot) {
        return stack.is_none_or(|s| armor_slot(s.id) == Some(slot));
    }
    if matches!(kind, 1 | 4) && slot == 0 || kind == 2 && slot == 2 {
        return false;
    }
    if kind == BREWING && slot <= crate::potions::INGREDIENT_SLOT {
        return stack.is_none_or(|s| crate::potions::slot_takes(slot, s.id));
    }
    // Beta uses an unrestricted Slot for furnace input and fuel; only the
    // output SlotFurnace rejects placement. The server decides what can burn.
    true
}

#[cfg(test)]
mod tests;
