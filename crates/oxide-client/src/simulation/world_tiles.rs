//! Tile entities in native singleplayer: what TileEntityChest, TileEntityFurnace,
//! TileEntityDispenser, TileEntityNote, TileEntityPiston and TileEntityMobSpawner hold, the
//! furnace's ticks, and their NBT.
use crate::{block, inventory::ItemStack, nbt::Tag, registry};
use glam::IVec3;

pub(crate) enum Tile {
    Chest(Vec<Option<ItemStack>>),
    Furnace(Furnace),
    /// TileEntityDispenser, saved as "Trap".
    Dispenser(Vec<Option<ItemStack>>),
    /// TileEntityNote's pitch, 0 to 24, saved as "Music", and previousRedstoneState, which
    /// isn't saved.
    Note(u8, bool),
    /// TileEntityRecordPlayer's record item, 0 for none, saved as "RecordPlayer".
    Record(i32),
    /// TileEntityPiston, saved as "Piston".
    Piston(Piston),
    /// TileEntityMobSpawner, saved as "MobSpawner".
    Spawner(Spawner),
    /// TileEntityBrewingStand, which Release 1.0 saves as "Cauldron".
    Brewing(Box<crate::potions::Stand>),
}

/// TileEntityMobSpawner: the mob it makes, by its EntityList name, and the ticks until the next.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Spawner {
    /// mobID: "Pig" for one a player places; a dungeon's is a zombie, skeleton or spider.
    pub(crate) mob: String,
    /// delay: 20 at first, then 200 to 799 after each spawning.
    pub(crate) delay: i32,
    /// yaw and yaw2: how far the mob in the cage has turned, now and a tick ago. Not saved.
    pub(crate) yaw: f64,
    pub(crate) last_yaw: f64,
}

impl Default for Spawner {
    /// The TileEntityMobSpawner constructor.
    fn default() -> Self {
        Self {
            mob: "Pig".into(),
            delay: 20,
            yaw: 0.,
            last_yaw: 0.,
        }
    }
}

/// TileEntityPiston: the block a moving block will be, and how far along it is.
#[derive(Clone, Copy)]
pub(crate) struct Piston {
    pub(crate) block: u8,
    pub(crate) meta: u8,
    pub(crate) facing: u8,
    pub(crate) extending: bool,
    /// The base pulling back, drawn with its head.
    pub(crate) source: bool,
    /// field_31022_k, which goes up by half a tick.
    pub(crate) progress: f32,
    /// field_31020_l: the progress at the last tick.
    pub(crate) last: f32,
}

impl Piston {
    pub(crate) fn new(block: u8, meta: u8, facing: u8, extending: bool, source: bool) -> Self {
        Self {
            block,
            meta,
            facing,
            extending,
            source,
            progress: 0.,
            last: 0.,
        }
    }
}

/// TileEntityFurnace: input, fuel and output, and its timers.
#[derive(Default)]
pub(crate) struct Furnace {
    pub(crate) items: [Option<ItemStack>; 3],
    /// furnaceBurnTime: ticks left on the fuel burning now.
    pub(crate) burn: i32,
    /// furnaceCookTime: ticks into the item being smelted, of 200.
    pub(crate) cook: i32,
    /// currentItemBurnTime: how long that fuel burns in all.
    pub(crate) item_burn: i32,
}

/// TileEntityFurnace.getItemBurnTime.
pub(crate) fn burn_time(stack: Option<ItemStack>) -> i32 {
    match stack.map(|s| s.id) {
        // Blocks of Material.wood.
        Some(5 | 17 | 25 | 47 | 53 | 54 | 58 | 63 | 64 | 68 | 72 | 84 | 85 | 95 | 96) => 300,
        Some(280) => 100,
        Some(263) => 1600,
        Some(327) => 20000,
        Some(id) if id == u16::from(block::SAPLING) => 100,
        // What a mod said burns.
        Some(id) => crate::content::fuel(id),
        _ => 0,
    }
}

impl Furnace {
    /// TileEntityFurnace.canSmelt: there is a result, and room for it in the output.
    fn can_smelt(&self) -> bool {
        let Some(result) = self.items[0].and_then(|s| registry::smelted(s.id)) else {
            return false;
        };
        match self.items[2] {
            None => true,
            Some(out) if out.id != result.id || out.damage != result.damage => false,
            Some(out) if out.count < 64 && out.count < registry::max_stack(out.id) => true,
            Some(out) => out.count < registry::max_stack(result.id),
        }
    }
    /// TileEntityFurnace.updateEntity. Returns whether it started or stopped burning, which
    /// swaps the block (BlockFurnace.updateFurnaceBlockState).
    pub(crate) fn tick(&mut self) -> bool {
        let was_burning = self.burn > 0;
        if self.burn > 0 {
            self.burn -= 1;
        }
        if self.burn == 0 && self.can_smelt() {
            self.burn = burn_time(self.items[1]);
            self.item_burn = self.burn;
            if self.burn > 0
                && let Some(fuel) = &mut self.items[1]
            {
                // A lava bucket burns away whole; Beta gives no bucket back.
                fuel.count -= 1;
                if fuel.count == 0 {
                    self.items[1] = None;
                }
            }
        }
        if self.burn > 0 && self.can_smelt() {
            self.cook += 1;
            if self.cook == 200 {
                self.cook = 0;
                self.smelt();
            }
        } else {
            self.cook = 0;
        }
        was_burning != (self.burn > 0)
    }
    /// TileEntityFurnace.smeltItem.
    fn smelt(&mut self) {
        if !self.can_smelt() {
            return;
        }
        let Some(result) = self.items[0].and_then(|s| registry::smelted(s.id)) else {
            return;
        };
        match &mut self.items[2] {
            None => self.items[2] = Some(result),
            Some(out) if out.id == result.id => out.count += 1,
            Some(_) => {}
        }
        if let Some(input) = &mut self.items[0] {
            input.count -= 1;
            if input.count == 0 {
                self.items[0] = None;
            }
        }
    }
}

pub(crate) fn read_items(tag: &Tag, size: usize) -> Vec<Option<ItemStack>> {
    let mut items = vec![None; size];
    for item in tag.list("Items") {
        let (slot, count) = (item.byte("Slot"), item.byte("Count"));
        // An empty stack from a damaged save would count down past zero.
        if slot >= 0 && (slot as usize) < size && count > 0 {
            items[slot as usize] = Some(ItemStack {
                id: item.short("id") as u16,
                count: count as u8,
                damage: item.short("Damage") as u16,
                enchants: crate::enchanting::read(item),
            });
        }
    }
    items
}

pub(crate) fn write_items(items: &[Option<ItemStack>]) -> Tag {
    let entries = items
        .iter()
        .enumerate()
        .filter_map(|(slot, stack)| {
            stack.map(|s| {
                let mut fields = vec![
                    ("Slot".into(), Tag::Byte(slot as i8)),
                    ("id".into(), Tag::Short(s.id as i16)),
                    ("Count".into(), Tag::Byte(s.count as i8)),
                    ("Damage".into(), Tag::Short(s.damage as i16)),
                ];
                crate::enchanting::write(s, &mut fields);
                Tag::Compound(fields)
            })
        })
        .collect();
    Tag::List(10, entries)
}

impl Tile {
    /// BlockContainer.getBlockEntity for a container block.
    pub(crate) fn new(id: u8) -> Option<Self> {
        match id {
            block::CHEST => Some(Self::Chest(vec![None; 27])),
            block::FURNACE | block::FURNACE_LIT => Some(Self::Furnace(Furnace::default())),
            block::DISPENSER => Some(Self::Dispenser(vec![None; 9])),
            block::NOTE_BLOCK => Some(Self::Note(0, false)),
            block::JUKEBOX => Some(Self::Record(0)),
            block::SPAWNER => Some(Self::Spawner(Spawner::default())),
            id if crate::late::is(id, crate::late::BREWING_STAND) => {
                Some(Self::Brewing(Box::default()))
            }
            _ => None,
        }
    }
    /// TileEntity.createAndLoadEntity for the three container kinds.
    pub(crate) fn from_nbt(tag: &Tag) -> Option<(IVec3, Self)> {
        let p = IVec3::new(tag.int("x"), tag.int("y"), tag.int("z"));
        let tile = match tag.string("id") {
            "Chest" => Self::Chest(read_items(tag, 27)),
            "Trap" => Self::Dispenser(read_items(tag, 9)),
            // In a world without brewing it waits in the save, as any unknown one does.
            "Cauldron" if crate::late::known() => {
                let items = read_items(tag, 4);
                let items = [items[0], items[1], items[2], items[3]];
                let left = tag.short("BrewTime").into();
                Self::Brewing(Box::new(crate::potions::Stand::saved(items, left)))
            }
            "Music" => Self::Note(tag.byte("note").clamp(0, 24) as u8, false),
            "RecordPlayer" => Self::Record(tag.int("Record")),
            "MobSpawner" => Self::Spawner(Spawner {
                mob: tag.string("EntityId").to_owned(),
                delay: tag.short("Delay").into(),
                ..Spawner::default()
            }),
            "Piston" => {
                let progress = tag.float("progress");
                Self::Piston(Piston {
                    block: tag.int("blockId") as u8,
                    meta: tag.int("blockData") as u8,
                    facing: tag.int("facing") as u8,
                    extending: tag.byte("extending") != 0,
                    source: false,
                    progress,
                    last: progress,
                })
            }
            "Furnace" => {
                let items = read_items(tag, 3);
                let items = [items[0], items[1], items[2]];
                // Beta reloads the fuel's full burn time from the fuel slot, not the save.
                Self::Furnace(Furnace {
                    items,
                    burn: tag.short("BurnTime").into(),
                    cook: tag.short("CookTime").into(),
                    item_burn: burn_time(items[1]),
                })
            }
            _ => return None,
        };
        Some((p, tile))
    }
    /// TileEntity.writeToNBT: id and place, then the kind's fields.
    pub(crate) fn to_nbt(&self, p: IVec3) -> Tag {
        let name = match self {
            Self::Chest(_) => "Chest",
            Self::Furnace(_) => "Furnace",
            Self::Dispenser(_) => "Trap",
            Self::Note(..) => "Music",
            Self::Record(_) => "RecordPlayer",
            Self::Piston(_) => "Piston",
            Self::Spawner(_) => "MobSpawner",
            Self::Brewing(_) => "Cauldron",
        };
        let mut fields = vec![
            ("id".into(), Tag::String(name.into())),
            ("x".into(), Tag::Int(p.x)),
            ("y".into(), Tag::Int(p.y)),
            ("z".into(), Tag::Int(p.z)),
        ];
        match self {
            Self::Furnace(f) => {
                fields.push(("BurnTime".into(), Tag::Short(f.burn as i16)));
                fields.push(("CookTime".into(), Tag::Short(f.cook as i16)));
            }
            Self::Brewing(stand) => {
                fields.push(("BrewTime".into(), Tag::Short(stand.left as i16)));
            }
            Self::Note(note, _) => {
                fields.push(("note".into(), Tag::Byte(*note as i8)));
                return Tag::Compound(fields);
            }
            Self::Record(record) => {
                if *record > 0 {
                    fields.push(("Record".into(), Tag::Int(*record)));
                }
                return Tag::Compound(fields);
            }
            Self::Piston(m) => {
                fields.push(("blockId".into(), Tag::Int(m.block.into())));
                fields.push(("blockData".into(), Tag::Int(m.meta.into())));
                fields.push(("facing".into(), Tag::Int(m.facing.into())));
                fields.push(("progress".into(), Tag::Float(m.last)));
                fields.push(("extending".into(), Tag::Byte(m.extending.into())));
                return Tag::Compound(fields);
            }
            Self::Spawner(s) => {
                fields.push(("EntityId".into(), Tag::String(s.mob.clone())));
                fields.push(("Delay".into(), Tag::Short(s.delay as i16)));
                return Tag::Compound(fields);
            }
            _ => {}
        }
        fields.push(("Items".into(), write_items(self.items())));
        Tag::Compound(fields)
    }
    pub(crate) fn items(&self) -> &[Option<ItemStack>] {
        match self {
            Self::Chest(items) | Self::Dispenser(items) => items,
            Self::Furnace(f) => &f.items,
            Self::Brewing(stand) => &stand.items,
            Self::Note(..) | Self::Record(_) | Self::Piston(_) | Self::Spawner(_) => &[],
        }
    }
    pub(crate) fn items_mut(&mut self) -> &mut [Option<ItemStack>] {
        match self {
            Self::Chest(items) | Self::Dispenser(items) => items,
            Self::Furnace(f) => &mut f.items,
            Self::Brewing(stand) => &mut stand.items,
            Self::Note(..) | Self::Record(_) | Self::Piston(_) | Self::Spawner(_) => &mut [],
        }
    }
}

#[cfg(test)]
mod tests;
