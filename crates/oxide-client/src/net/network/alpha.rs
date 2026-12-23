//! Alpha 1.2.6 servers leave the player's inventory to the client, which sends all of it every
//! 21 ticks. Crafting is the client's own, and chests and furnaces open from the tile entities
//! the server streams, written back whenever the player changes them. The server still decides
//! the world: it breaks blocks by counting dig packets and places what Packet15 names.

use super::*;
use crate::{
    block, entities::Kind, interactions::Command, inventory::ItemStack, nbt::Tag,
    targeting::BlockHit,
};

/// InventoryPlayer.mainInventory: the hotbar, the storage, and a 37th slot no screen shows.
const MAIN: usize = 37;

pub(super) struct Alpha {
    hidden: Option<ItemStack>,
    /// What the last Packet5s said (EntityClientPlayerMP's inventory copy).
    sent: Option<[Vec<Option<ItemStack>>; 3]>,
    ticks: u8,
    /// The item ID PlayerControllerMP last sent in Packet16.
    held: u16,
    tiles: BTreeMap<(i32, i32, i32), Tag>,
    /// The chests or furnace behind the open window.
    open: Vec<IVec3>,
    /// Packet59s this client sent that the server has yet to echo back.
    echoes: BTreeMap<(i32, i32, i32), u32>,
    /// Pigs this client saddled; Alpha sends no saddle.
    saddled: BTreeSet<i32>,
    thrown: i32,
    random: crate::biome::JavaRandom,
}

impl Alpha {
    pub(super) fn new() -> Box<Self> {
        Box::new(Self {
            hidden: None,
            sent: None,
            ticks: 0,
            held: 0,
            tiles: BTreeMap::new(),
            open: Vec::new(),
            echoes: BTreeMap::new(),
            saddled: BTreeSet::new(),
            thrown: 0,
            random: crate::biome::JavaRandom::new(126),
        })
    }
}

/// The window-0 slot showing mainInventory[index], or none for the 37th.
fn slot(index: usize) -> Option<usize> {
    match index {
        0..9 => Some(36 + index),
        9..36 => Some(index),
        _ => None,
    }
}

fn key(pos: IVec3) -> (i32, i32, i32) {
    (pos.x, pos.y, pos.z)
}

pub(super) fn less(stack: ItemStack) -> Option<ItemStack> {
    (stack.count > 1).then_some(ItemStack {
        count: stack.count - 1,
        ..stack
    })
}

/// TileEntityFurnace.getItemBurnTime, which the furnace screen's flame is scaled by.
fn burn_time(stack: Option<ItemStack>) -> i16 {
    match stack.map(|s| s.id) {
        // Items of Block.blockMaterial == Material.wood.
        Some(5 | 17 | 47 | 53 | 54 | 58 | 72 | 84 | 85) => 300,
        Some(280) => 100,
        Some(263) => 1600,
        Some(327) => 20000,
        _ => 0,
    }
}

/// A sign's text sent as its tile entity.
pub(super) fn sign(pos: IVec3, data: &Tag) -> Option<[String; 4]> {
    ((data.int("x"), data.int("y"), data.int("z")) == key(pos) && data.string("id") == "Sign")
        .then(|| std::array::from_fn(|i| data.string(&format!("Text{}", i + 1)).into()))
}

impl Session {
    /// The server turned the version tried away: join again as the next older one.
    pub(super) fn rejoin(&mut self, version: protocol::Version) -> Result<()> {
        use protocol::Version::{Alpha126, Beta11, Beta173};
        let Some(old) = self.connection.take() else {
            return Ok(());
        };
        ensure!(
            matches!(
                (old.version, version),
                (Beta173, Alpha126) | (Alpha126, Beta11)
            ),
            "Unexpected protocol retry"
        );
        let (address, username) = (old.address.clone(), old.username.clone());
        drop(old);
        println!("Joining {address} as {} instead...", version.name());
        self.connection = Some(Connection::connect(&address, &username, version)?);
        self.speak(version);
        Ok(())
    }

    /// Only Alpha 1.2.6 leaves the inventory to the client.
    pub(super) fn speak(&mut self, version: protocol::Version) {
        self.version = version;
        self.rules = crate::rules::Rules::for_server(version);
        self.alpha = (version == protocol::Version::Alpha126).then(Alpha::new);
        self.inventory.version = version;
    }

    /// NetClientHandler.handlePlayerInventory: the server's copy, sent as the player joins.
    pub(super) fn alpha_inventory(&mut self, kind: i32, stacks: &[Option<ItemStack>]) {
        let Some(alpha) = &mut self.alpha else {
            return;
        };
        let mut slots = self.inventory.slots;
        let stacks = stacks.iter().map(|s| s.filter(|s| s.count > 0));
        match kind {
            -1 => {
                for (i, stack) in stacks.enumerate().take(MAIN) {
                    match slot(i) {
                        Some(n) => slots[n] = stack,
                        None => alpha.hidden = stack,
                    }
                }
            }
            -2 => stacks
                .take(4)
                .enumerate()
                .for_each(|(i, s)| slots[1 + i] = s),
            // armorInventory runs from the boots up.
            -3 => stacks
                .take(4)
                .enumerate()
                .for_each(|(i, s)| slots[8 - i] = s),
            _ => return,
        }
        self.inventory.set_player_slots(slots);
    }

    fn alpha_snapshot(&self, hidden: Option<ItemStack>) -> [Vec<Option<ItemStack>>; 3] {
        let s = &self.inventory.slots;
        [
            (0..MAIN)
                .map(|i| slot(i).map_or(hidden, |n| s[n]))
                .collect(),
            s[1..5].to_vec(),
            (0..4).map(|i| s[8 - i]).collect(),
        ]
    }

    /// EntityClientPlayerMP.sendInventoryChanged: all three parts when anything changed.
    pub(super) fn alpha_sync(&mut self) -> Result<()> {
        let Some(alpha) = &self.alpha else {
            return Ok(());
        };
        let now = self.alpha_snapshot(alpha.hidden);
        if alpha.sent.as_ref() == Some(&now) {
            return Ok(());
        }
        for (kind, stacks) in [-1, -2, -3].into_iter().zip(&now) {
            self.send(protocol::alpha::inventory(kind, stacks))?;
        }
        if let Some(alpha) = &mut self.alpha {
            alpha.sent = Some(now);
        }
        Ok(())
    }

    /// PlayerControllerMP.func_730_e: Packet16 when the held item's ID changed.
    fn alpha_held(&mut self) -> Result<()> {
        let id = self.inventory.held().map_or(0, |s| s.id);
        let Some(alpha) = self.alpha.as_mut().filter(|a| a.held != id) else {
            return Ok(());
        };
        alpha.held = id;
        self.send(protocol::alpha::held_item(id))
    }

    /// One tick: the held item, the inventory every 21st, and the furnaces, which in
    /// multiplayer only count their fuel down (the server says when anything smelts).
    pub(super) fn alpha_tick(&mut self) -> Result<()> {
        self.alpha_held()?;
        let Some(alpha) = &mut self.alpha else {
            return Ok(());
        };
        alpha.ticks += 1;
        let sync = alpha.ticks == 21;
        if sync {
            alpha.ticks = 0;
        }
        for tag in alpha.tiles.values_mut() {
            let burn = tag.short("BurnTime");
            if burn > 0 {
                tag.set("BurnTime", Tag::Short(burn - 1));
            }
        }
        if let Some(w) = &mut self.inventory.window
            && w.kind == 2
            && let Some(tag) = alpha.open.first().and_then(|&p| alpha.tiles.get(&key(p)))
        {
            w.progress[..2].copy_from_slice(&[tag.short("CookTime"), tag.short("BurnTime")]);
        }
        if sync {
            self.alpha_sync()?;
        }
        Ok(())
    }

    /// NetClientHandler.handleAddToInventory: InventoryPlayer.addItemStackToInventory. An
    /// undamaged stack first tops up one stack of its item (or starts one), the 37th slot
    /// included; what is left takes the first empty slot.
    pub(super) fn alpha_pickup(&mut self, mut stack: ItemStack) {
        let Some(alpha) = &mut self.alpha else {
            return;
        };
        let mut main: Vec<_> = (0..MAIN)
            .map(|i| slot(i).map_or(alpha.hidden, |n| self.inventory.slots[n]))
            .collect();
        let max = |id| crate::registry::max_stack(id).min(64);
        let mut changed = Vec::new();
        if stack.damage == 0 {
            let target = main
                .iter()
                .position(|s| s.is_some_and(|s| s.id == stack.id && s.count < max(s.id)))
                .or_else(|| main.iter().position(Option::is_none));
            if let Some(i) = target {
                let mut have = main[i].unwrap_or(ItemStack { count: 0, ..stack });
                let n = stack.count.min(max(have.id).saturating_sub(have.count));
                have.count += n;
                stack.count -= n;
                main[i] = Some(have);
                changed.push(i);
            }
        }
        if stack.count > 0
            && let Some(i) = main.iter().position(Option::is_none)
        {
            main[i] = Some(stack);
            changed.push(i);
        }
        for i in changed {
            match slot(i) {
                Some(n) => self.inventory.set_slot(0, n as i16, main[i]),
                None => alpha.hidden = main[i],
            }
        }
    }

    /// NetClientHandler.handleComplexEntity: a chest's or furnace's contents.
    pub(super) fn alpha_tile(&mut self, pos: IVec3, data: Tag) {
        if (data.int("x"), data.int("y"), data.int("z")) != key(pos) {
            return;
        }
        let Some(alpha) = &mut self.alpha else {
            return;
        };
        alpha.tiles.insert(key(pos), data);
        // The window keeps the client's own changes until the server has echoed them.
        let echo = alpha.echoes.get_mut(&key(pos)).filter(|n| **n > 0);
        if let Some(n) = echo {
            *n -= 1;
        } else if alpha.open.contains(&pos) {
            self.alpha_show();
        }
    }

    pub(super) fn alpha_unload(&mut self, cx: i32, cz: i32) {
        if let Some(alpha) = &mut self.alpha {
            let inside = |&(x, _, z): &(i32, i32, i32)| x >> 4 == cx && z >> 4 == cz;
            alpha.tiles.retain(|p, _| !inside(p));
            alpha.echoes.retain(|p, _| !inside(p));
        }
    }

    /// What the tile entities behind the open window hold, sized to its top slots.
    fn alpha_contents(&self) -> Option<Vec<Option<ItemStack>>> {
        let (Some(alpha), Some(w)) = (&self.alpha, &self.inventory.window) else {
            return None;
        };
        let size = if w.kind == 2 { 3 } else { 27 };
        let empty = Tag::Compound(Vec::new());
        let mut stacks: Vec<_> = alpha
            .open
            .iter()
            .flat_map(|p| {
                crate::world_tiles::read_items(alpha.tiles.get(&key(*p)).unwrap_or(&empty), size)
            })
            .collect();
        stacks.resize(w.top_slots, None);
        Some(stacks)
    }

    /// Fills the open window from the tile entities behind it.
    fn alpha_show(&mut self) {
        let id = self.inventory.window.as_ref().map(|w| w.id);
        let (Some(mut stacks), Some(id)) = (self.alpha_contents(), id) else {
            return;
        };
        stacks.extend_from_slice(&self.inventory.slots[9..45]);
        self.inventory.set_items(id, &stacks);
    }

    /// TileEntity.onInventoryChanged on the client: Packet59 with each open tile's contents.
    fn alpha_store(&mut self) -> Result<()> {
        let (Some(alpha), Some(w)) = (&mut self.alpha, &self.inventory.window) else {
            return Ok(());
        };
        let (size, name) = if w.kind == 2 {
            (3, "Furnace")
        } else {
            (27, "Chest")
        };
        let mut packets = Vec::new();
        for (n, &pos) in alpha.open.iter().enumerate() {
            let tag = alpha.tiles.entry(key(pos)).or_insert_with(|| {
                Tag::Compound(vec![
                    ("id".into(), Tag::String(name.into())),
                    ("x".into(), Tag::Int(pos.x)),
                    ("y".into(), Tag::Int(pos.y)),
                    ("z".into(), Tag::Int(pos.z)),
                ])
            });
            let items = crate::world_tiles::write_items(&w.slots[n * size..(n + 1) * size]);
            tag.set("Items", items);
            packets.push(protocol::alpha::tile_entity(pos, tag)?);
            *alpha.echoes.entry(key(pos)).or_default() += 1;
        }
        for packet in packets {
            self.send(packet)?;
        }
        Ok(())
    }

    /// The screens Alpha's client opens itself (blockActivated): BlockWorkbench's, BlockFurnace's,
    /// and BlockChest's, where a chest beside makes a large chest and an opaque block on
    /// either keeps it shut.
    fn alpha_open(&mut self, hit: BlockHit) {
        let pos = hit.pos;
        let terrain = &self.terrain;
        let chest = |p: IVec3| terrain.block(p) == block::CHEST;
        let covered = |p: IVec3| block::material::is_opaque_cube(terrain.block(p + IVec3::Y));
        let (kind, title, open) = match hit.state.0 {
            block::CRAFTING_TABLE => (1, "Crafting", Vec::new()),
            block::FURNACE | block::FURNACE_LIT => (2, "Furnace", vec![pos]),
            block::CHEST => {
                let sides = [IVec3::NEG_X, IVec3::X, IVec3::NEG_Z, IVec3::Z];
                if covered(pos) || sides.iter().any(|&d| chest(pos + d) && covered(pos + d)) {
                    return;
                }
                let mut open = vec![pos];
                for (i, d) in sides.into_iter().enumerate() {
                    if chest(pos + d) {
                        if i % 2 == 0 {
                            open.insert(0, pos + d);
                        } else {
                            open.push(pos + d);
                        }
                    }
                }
                let title = if open.len() > 1 {
                    "Large chest"
                } else {
                    "Chest"
                };
                (0, title, open)
            }
            _ => return,
        };
        let size = match kind {
            0 => 27 * open.len(),
            1 => 10,
            _ => 3,
        };
        self.inventory.open(1, kind, title.into(), size as u8);
        let Some(alpha) = &mut self.alpha else {
            return;
        };
        alpha.open = open;
        if kind == 2
            && let Some(w) = &mut self.inventory.window
        {
            let tag = alpha.tiles.get(&key(pos));
            let fuel = tag.and_then(|t| crate::world_tiles::read_items(t, 3)[1]);
            w.progress = [
                tag.map_or(0, |t| t.short("CookTime")),
                tag.map_or(0, |t| t.short("BurnTime")),
                burn_time(fuel),
            ];
        }
        self.alpha_show();
    }

    /// Clicks act at once; changing a chest or furnace writes it back. What a click outside
    /// the window throws, the client drops itself.
    pub(super) fn alpha_clicks(&mut self) -> Result<()> {
        while let Some(packet) = self.inventory.next_click() {
            self.inventory
                .transaction(packet[1], i16::from_be_bytes([packet[5], packet[6]]), true);
        }
        for stack in std::mem::take(&mut self.inventory.thrown) {
            self.alpha_throw(stack)?;
        }
        let changed = self.inventory.window.as_ref().is_some_and(|w| {
            self.alpha.as_ref().is_some_and(|a| !a.open.is_empty())
                && self
                    .alpha_contents()
                    .is_some_and(|c| c[..] != w.slots[..w.top_slots])
        });
        if changed {
            self.alpha_store()?;
        }
        Ok(())
    }

    /// GuiContainer.onGuiClosed throws the cursor, and GuiCrafting the workbench's grid. The
    /// inventory's own 2x2 grid keeps its items.
    pub(super) fn alpha_close(&mut self) -> Result<()> {
        let mut thrown: Vec<_> = self.inventory.cursor.take().into_iter().collect();
        if let Some(w) = self.inventory.window.take() {
            if w.kind == 1 {
                thrown.extend(w.slots[1..10].iter().flatten());
            }
            self.closed_window = true;
        }
        if let Some(alpha) = &mut self.alpha {
            alpha.open.clear();
        }
        for stack in thrown {
            self.alpha_throw(stack)?;
        }
        Ok(())
    }

    /// EntityPlayer.dropPlayerItem: Packet21 with where and how fast the item leaves, which
    /// the server spawns as said, without its damage.
    pub(super) fn alpha_throw(&mut self, stack: ItemStack) -> Result<()> {
        use crate::lighting::{java_cos, java_sin};
        use std::f32::consts::PI;
        let Some(alpha) = &mut self.alpha else {
            return Ok(());
        };
        let (yaw, pitch) = (self.look.0 / 180. * PI, self.look.1 / 180. * PI);
        let feet = self.entities.own_feet;
        let y = feet.y + f64::from(1.62_f32) - f64::from(0.3_f32) + f64::from(0.12_f32);
        let mut motion = DVec3::new(
            f64::from(-java_sin(yaw) * java_cos(pitch) * 0.3),
            f64::from(-java_sin(pitch) * 0.3 + 0.1),
            f64::from(java_cos(yaw) * java_cos(pitch) * 0.3),
        );
        let angle = f64::from(alpha.random.float() * PI * 2.);
        let spread = f64::from(0.02 * alpha.random.float());
        motion.x += angle.cos() * spread;
        motion.y += f64::from((alpha.random.float() - alpha.random.float()) * 0.1);
        motion.z += angle.sin() * spread;
        alpha.thrown += 1;
        let packet =
            protocol::alpha::drop(alpha.thrown, stack, DVec3::new(feet.x, y, feet.z), motion);
        self.send(packet)
    }

    /// The server dropped everything when the player died (EntityPlayerMP.onDeath). The
    /// client's own EntityPlayer.onDeath would throw it all again, so it is only emptied.
    pub(super) fn alpha_died(&mut self) {
        if let Some(alpha) = &mut self.alpha {
            alpha.hidden = None;
            self.inventory.set_player_slots([None; 45]);
        }
    }

    pub(super) fn alpha_interact(&mut self, command: Command) -> Result<()> {
        match command {
            Command::Dig { status: 0, hit } => {
                self.send(protocol::alpha::digging(0, hit.pos, hit.face)?)?;
                let held = self.inventory.held().map_or(0, |s| s.id);
                if crate::interactions::strength(true, held, hit.state.0, false, true, 0.) >= 1. {
                    self.alpha_broke(hit)?;
                }
                Ok(())
            }
            Command::Dig { status: 2, hit } => self.alpha_broke(hit),
            Command::Mining(hit) => {
                self.alpha_held()?;
                self.send(protocol::alpha::digging(1, hit.pos, hit.face)?)
            }
            Command::Release => self.send(protocol::alpha::release()),
            Command::Use(Some(hit)) => self.alpha_use_block(hit),
            Command::Use(None) => self.alpha_use_item(),
            Command::Entity { id, attack } => self.alpha_entity(id, attack),
            Command::Dig { .. } | Command::Hit(_) | Command::Pat => Ok(()),
        }
    }

    /// PlayerControllerMP.sendBlockRemoved: the client says it broke the block, and the tool
    /// wears (ItemTool by 1, ItemSword by 2).
    fn alpha_broke(&mut self, hit: BlockHit) -> Result<()> {
        self.send(protocol::alpha::digging(3, hit.pos, hit.face)?)?;
        match self.inventory.held().map(|s| s.id) {
            Some(267 | 268 | 272 | 276 | 283) => self.alpha_wear(2),
            Some(256..=258 | 269..=271 | 273..=275 | 277..=279 | 284..=286) => self.alpha_wear(1),
            _ => {}
        }
        Ok(())
    }

    /// ItemStack.damageItem on the held stack, which breaks past its last use.
    fn alpha_wear(&mut self, amount: u16) {
        let index = 36 + usize::from(self.inventory.selected);
        if let Some(mut stack) = self.inventory.slots[index] {
            stack.damage += amount;
            let worn = stack.damage > self.inventory.max_damage(stack.id);
            self.inventory
                .set_slot(0, index as i16, (!worn).then_some(stack));
        }
    }

    fn alpha_set_held(&mut self, stack: Option<ItemStack>) {
        let index = 36 + self.inventory.selected;
        self.inventory.set_slot(0, i16::from(index), stack);
    }

    /// Minecraft.clickMouse(1) on a block: Packet15, then the block's own use, or else the
    /// held item's on it; when neither did anything, the item's use in the air too.
    fn alpha_use_block(&mut self, hit: BlockHit) -> Result<()> {
        self.alpha_held()?;
        let held = self.inventory.held();
        self.send(protocol::alpha::place(held, Some(hit)))?;
        if crate::placement::activates(hit.state) {
            self.alpha_open(hit);
            return Ok(());
        }
        match held {
            Some(stack) if !self.alpha_use_on(stack, hit) => self.alpha_use_item(),
            _ => Ok(()),
        }
    }

    /// Item.onItemUse on the client's own stack: whether the item did something.
    fn alpha_use_on(&mut self, stack: ItemStack, hit: BlockHit) -> bool {
        let planned = |s: &Self| {
            crate::placement::plan(&s.terrain, hit, stack, s.entities.own_feet, s.look.0)
                .is_some_and(|p| crate::placement::entities_clear(&p, &s.entities, Instant::now()))
        };
        let (id, meta) = hit.state;
        let (used, spent) = match stack.id {
            // ItemBlock, ItemReed and ItemRedstone say they were used even when nothing fit.
            1..=255 | 331 | 338 => (true, planned(self)),
            295 | 323 | 324 | 330 => {
                let placed = planned(self);
                (placed, placed)
            }
            259 => {
                self.alpha_wear(1);
                (true, false)
            }
            // ItemHoe in multiplayer: the server tills, and the hoe does not wear.
            290..=294 => {
                let above = self.terrain.block(hit.pos + IVec3::Y);
                let tills =
                    id == block::DIRT || id == block::GRASS && !crate::block_update::solid(above);
                (tills, false)
            }
            // ItemPainting hangs one where the smallest fits: on a solid wall, in a clear cell.
            321 => {
                let wall = crate::block_update::solid(id)
                    && self
                        .terrain
                        .collision(hit.pos + crate::targeting::delta(hit.face))
                        .next()
                        .is_none();
                (hit.face >= 2, hit.face >= 2 && wall)
            }
            328 | 342 | 343 => (id == block::RAIL, id == block::RAIL),
            2256 | 2257 => {
                let fits = id == block::JUKEBOX && meta == 0;
                (fits, fits)
            }
            _ => (false, false),
        };
        if spent {
            self.alpha_set_held(less(stack));
        }
        used
    }

    /// PlayerControllerMP.sendUseItem: Packet15 at the air, then onItemRightClick on the
    /// client's own stack.
    fn alpha_use_item(&mut self) -> Result<()> {
        self.alpha_held()?;
        let Some(stack) = self.inventory.held() else {
            return Ok(());
        };
        self.send(protocol::alpha::place(Some(stack), None))?;
        let ray = |s: &Self, liquids| {
            crate::targeting::item_ray(&s.terrain, s.entities.own_feet, s.look.0, s.look.1, liquids)
        };
        let after = match stack.id {
            // ItemFood, ItemSoup (which leaves its bowl) and ItemSnowball.
            260 | 297 | 319 | 320 | 322 | 332 | 349 | 350 => less(stack),
            282 => Some(ItemStack {
                id: 281,
                count: 1,
                damage: 0,
                enchants: Default::default(),
            }),
            // ItemBoat: only on a block within 5.
            333 if ray(self, true).is_some() => less(stack),
            // ItemBow: an arrow from the first stack of them.
            261 => {
                self.alpha_consume(262);
                Some(stack)
            }
            // ItemBucket: empty, it fills from a still source; full, it empties beside the
            // face it hit if that is not solid; milk empties on any block.
            325..=327 | 335 => {
                let id = ray(self, stack.id == 325).and_then(|hit| {
                    let (id, meta) = self.terrain.block_state(hit.pos);
                    match stack.id {
                        325 if meta == 0 && crate::block_update::water(id) => Some(326),
                        325 if meta == 0 && crate::block_update::liquid(id) => Some(327),
                        325 => None,
                        335 => Some(325),
                        _ => {
                            let beside = hit.pos + crate::targeting::delta(hit.face);
                            (!crate::block_update::solid(self.terrain.block(beside))).then_some(325)
                        }
                    }
                });
                Some(id.map_or(stack, |id| ItemStack {
                    id,
                    count: 1,
                    damage: 0,
                    enchants: Default::default(),
                }))
            }
            _ => Some(stack),
        };
        if after != Some(stack) {
            self.alpha_set_held(after);
        }
        Ok(())
    }

    /// InventoryPlayer.consumeInventoryItem: one from the first stack of the item.
    fn alpha_consume(&mut self, id: u16) {
        let Some(alpha) = &mut self.alpha else {
            return;
        };
        let found = (0..MAIN).find(|&i| {
            slot(i)
                .map_or(alpha.hidden, |n| self.inventory.slots[n])
                .is_some_and(|s| s.id == id)
        });
        match found.map(slot) {
            Some(Some(n)) => {
                let stack = self.inventory.slots[n].and_then(less);
                self.inventory.set_slot(0, n as i16, stack);
            }
            Some(None) => alpha.hidden = alpha.hidden.and_then(less),
            None => {}
        }
    }

    /// PlayerControllerMP's use of an entity: Packet7, then on the client an attack wears the
    /// weapon on anything living, and a use is the entity's interact (a cow fills an empty
    /// bucket) or else the item's (a saddle on a pig), and then the item's use in the air.
    fn alpha_entity(&mut self, id: i32, attack: bool) -> Result<()> {
        self.alpha_held()?;
        if let Some(own) = self.entities.own_id {
            self.send(protocol::use_entity(own, id, attack))?;
        }
        let kind = self.entities.tracked.get(&id).map(|e| e.kind.clone());
        let living = matches!(kind, Some(Kind::Mob(_) | Kind::Player(_)));
        let pig = matches!(kind, Some(Kind::Mob(90)));
        let held = self.inventory.held().map(|s| s.id);
        if attack {
            match held {
                Some(267 | 268 | 272 | 276 | 283) if living => self.alpha_wear(1),
                Some(256..=258 | 269..=271 | 273..=275 | 277..=279 | 284..=286) if living => {
                    self.alpha_wear(2)
                }
                Some(329) if pig => self.alpha_saddle(id),
                _ => {}
            }
            return Ok(());
        }
        let saddled = self.alpha.as_ref().is_some_and(|a| a.saddled.contains(&id));
        match held {
            Some(325) if matches!(kind, Some(Kind::Mob(92))) => {
                self.alpha_set_held(Some(ItemStack {
                    id: 335,
                    count: 1,
                    damage: 0,
                    enchants: Default::default(),
                }))
            }
            Some(329) if pig && !saddled => self.alpha_saddle(id),
            _ => {}
        }
        self.alpha_use_item()
    }

    /// ItemSaddle: a pig this client has not saddled takes one.
    fn alpha_saddle(&mut self, pig: i32) {
        if let Some(alpha) = &mut self.alpha
            && alpha.saddled.insert(pig)
            && let Some(stack) = self.inventory.held()
        {
            self.alpha_set_held(less(stack));
        }
    }

    /// TileEntitySign.onInventoryChanged: Packet59 with the sign's text.
    pub(super) fn alpha_sign(&mut self, pos: IVec3, lines: &[String; 4]) -> Result<()> {
        let mut tag = vec![
            ("id".into(), Tag::String("Sign".into())),
            ("x".into(), Tag::Int(pos.x)),
            ("y".into(), Tag::Int(pos.y)),
            ("z".into(), Tag::Int(pos.z)),
        ];
        for (i, line) in lines.iter().enumerate() {
            tag.push((format!("Text{}", i + 1), Tag::String(line.clone())));
        }
        self.send(protocol::alpha::tile_entity(pos, &Tag::Compound(tag))?)
    }
}
