//! What mods add to the game's own lists: blocks, items, recipes and dimensions that Beta
//! does not have. The game's tables are Beta's and never change; this is read beside them,
//! wherever one of them is asked about an id it does not know.
//!
//! The mods' content is installed whole, in one piece, whenever a mod that adds any starts
//! or stops. The meshing and generating workers read it as the game's thread does, so the
//! piece installed is never changed afterwards: a new one takes its place, and the old one
//! is left where it is for whoever still reads it. Installs are rare (a mod starting), and
//! a piece is a few kilobytes.

use std::{
    collections::BTreeMap,
    sync::atomic::{AtomicPtr, AtomicU64, Ordering},
};

use crate::{geometry::BoundingBox, inventory::ItemStack, registry};

/// The first block id a mod may take: Beta's own end at 96.
pub const FIRST_BLOCK: u8 = 97;

/// How a block is drawn and what it is to what touches it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Shape {
    /// A whole cube that hides what is behind it.
    #[default]
    Cube,
    /// A whole cube with holes in its picture, as leaves are: every face is drawn.
    Cutout,
    /// A whole cube seen through, as ice is: no face is drawn between two of a kind.
    Clear,
    /// Two crossed planes, as a flower is. Nothing bumps into it.
    Cross,
    /// Beta's torch, standing on a block or leaning from a wall, drawn from the mod's tile.
    Torch,
    /// A thin upright sheet seen through, as the Nether's portal is: it joins its own kind
    /// to the east and west, or else to the north and south. Nothing bumps into it.
    Pane,
    /// One of the two blocks of a liquid of a mod's own (`Content::liquids`): drawn, spread
    /// and swum in as Beta's water or lava is.
    Liquid,
}

/// A liquid of a mod's own: two blocks, flowing at its id and still at the next, as Beta's
/// water (8, 9) and lava (10, 11) are. It is water or lava to everything that asks what a
/// block is made of (swimming, currents, putting out fire, a bucket), as BuildCraft's oil is
/// `Material.water`; it spreads only into its own kind, at its own pace.
#[derive(Clone, Debug, PartialEq)]
pub struct LiquidKind {
    /// Lava's material rather than water's.
    pub lava: bool,
    /// The tile of its still surface and bottom, and of its sides and running surface.
    pub still: u16,
    pub flowing: u16,
    /// Ticks between its spreading steps: water's 5, lava's 30.
    pub rate: u8,
    /// Levels it loses each block it runs: 1 as water, 2 as lava out of the Nether; its
    /// reach is 7 divided by this.
    pub step: u8,
    /// The full bucket of it: an empty bucket takes a source into it, and it pours one.
    pub bucket: Option<u16>,
    /// Two sources beside a cell over solid ground or its own kind make it a source, as
    /// Beta's water does.
    pub infinite: bool,
}

/// The tools that dig a block faster, by Beta's own kinds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Tool {
    Pickaxe,
    Shovel,
    Axe,
    Sword,
    Hoe,
}

impl Tool {
    pub fn named(name: &str) -> Option<Self> {
        Some(match name {
            "pickaxe" => Self::Pickaxe,
            "shovel" => Self::Shovel,
            "axe" => Self::Axe,
            "sword" => Self::Sword,
            "hoe" => Self::Hoe,
            _ => return None,
        })
    }

    /// Beta's own tools of this kind: each its id, how fast it digs what it is made for
    /// (EnumToolMaterial.efficiencyOnProperMaterial) and its harvest level.
    fn betas(self) -> [(u16, f32, u8); 5] {
        // Wood, stone, iron, diamond, gold.
        let ids = match self {
            Self::Pickaxe => [270, 274, 257, 278, 285],
            Self::Shovel => [269, 273, 256, 277, 284],
            Self::Axe => [271, 275, 258, 279, 286],
            Self::Sword => [268, 272, 267, 276, 283],
            Self::Hoe => [290, 291, 292, 293, 294],
        };
        let made = [(2., 0), (4., 1), (6., 2), (8., 3), (12., 0)];
        std::array::from_fn(|at| (ids[at], made[at].0, made[at].1))
    }
}

/// What a block leaves when it is dug.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Drop {
    /// Only for this metadata of the block; for all of them if left out.
    pub metadata: Option<u8>,
    /// The item or block left; 0 for nothing.
    pub item: u16,
    /// How many, from the least to the most.
    pub count: (u8, u8),
    /// The damage the item has; the block's metadata if left out.
    pub damage: Option<u16>,
}

/// A block of a mod's own.
#[derive(Clone, Debug, PartialEq)]
pub struct BlockKind {
    pub name: String,
    /// Its names by the damage of its item, where its metadata makes it another thing.
    pub names: Vec<(u8, String)>,
    /// The item keeps the block's metadata as its damage, and places it again.
    pub subtypes: bool,
    pub shape: Shape,
    /// It stops what walks into it.
    pub solid: bool,
    pub hardness: f32,
    pub resistance: f32,
    /// Beta's name for the sound of stepping on it, such as `step.stone`.
    pub sound: String,
    /// Its tiles by metadata and then by face, in Beta's order: bottom, top, north, south,
    /// west, east.
    pub tiles: [[u16; 6]; 16],
    /// The colour its picture is drawn in, by metadata: white for the picture as it is.
    pub colors: [[f32; 3]; 16],
    /// How much light it stops, from 0 to 255, and how much it gives, from 0 to 15.
    pub opacity: u8,
    pub emission: u8,
    /// What it leaves, the first that fits its metadata; itself where none does.
    pub drops: Vec<Drop>,
    /// The kind of tool that digs it faster and the least level of one that harvests it
    /// (0 wood and gold, 1 stone, 2 iron, 3 diamond).
    pub tool: Option<(Tool, u8)>,
    /// Without such a tool it leaves nothing.
    pub needs_tool: bool,
    /// Block.slipperiness: 0.6 for all of Beta's but ice.
    pub slipperiness: f32,
    /// The blocks it must stand on, as a flower on grass; it comes away when it does not.
    /// Empty for a block that needs nothing under it.
    pub stands_on: Vec<u8>,
    /// Bits set in the metadata of one a player puts down, which tell it from those the
    /// world was made with.
    pub placed: u8,
    /// How many ticks its item burns in a furnace; 0 for what does not burn.
    pub fuel: u16,
    /// The game tells the mods of the random ticks it is given.
    pub ticks: bool,
    /// The metadata (a bit each) at which the game tells the mods when the player uses it,
    /// and the click does nothing else.
    pub usable: u16,
    /// A held item that puts a block down is placed against it rather than using it
    /// (BlockGenericPipe: a pipe gives the click back to what places blocks).
    pub lets_place: bool,
    /// It can give redstone power (Block.canProvidePower), as the mod says
    /// (`oxide.world.set_power`): wire joins it.
    pub redstone: bool,
    /// The boxes its item is drawn as, in the hand, in a slot, dropped and worn, where it
    /// stands as a model of its own (`oxide.tiles.look`); a cube of its tiles where empty.
    pub item_shape: crate::mesh::BlockShape,
}

impl Default for BlockKind {
    fn default() -> Self {
        Self {
            name: String::new(),
            names: Vec::new(),
            subtypes: false,
            shape: Shape::Cube,
            solid: true,
            hardness: 1.,
            resistance: 5.,
            sound: "step.stone".into(),
            tiles: [[1; 6]; 16],
            colors: [[1.; 3]; 16],
            opacity: 255,
            emission: 0,
            drops: Vec::new(),
            tool: None,
            needs_tool: false,
            slipperiness: 0.6,
            stands_on: Vec::new(),
            placed: 0,
            fuel: 0,
            ticks: false,
            usable: 0,
            lets_place: false,
            redstone: false,
            item_shape: crate::mesh::BlockShape::default(),
        }
    }
}

impl BlockKind {
    /// The block as the game's own table of blocks has Beta's.
    fn registered(&self) -> registry::Block {
        let whole = !matches!(
            self.shape,
            Shape::Cross | Shape::Torch | Shape::Pane | Shape::Liquid
        );
        let bounds = if whole {
            BoundingBox::CUBE
        } else {
            // BlockFlower's box.
            BoundingBox::new(0.3, 0., 0.3, 0.7, 0.6, 0.7)
        };
        registry::Block {
            hardness: self.hardness,
            resistance: self.resistance,
            harvest_by_hand: !self.needs_tool,
            opaque: self.shape == Shape::Cube,
            solid: self.solid && whole,
            bounds: [if matches!(self.shape, Shape::Pane | Shape::Liquid) {
                BoundingBox::CUBE
            } else {
                bounds
            }; 16],
            // A liquid is passed through, as Beta's are, but by an empty bucket.
            pickable: [self.shape != Shape::Liquid; 16],
            textures: self.tiles.map(|faces| faces.map(|tile| tile as i16)),
            sound: self.sound.clone(),
            volume: 1.,
            pitch: 1.,
        }
    }

    /// What one of these leaves when dug, with `roll` giving a number below its argument:
    /// the item, how many and its damage. `None` for nothing.
    pub fn dropped(
        &self,
        id: u8,
        metadata: u8,
        mut roll: impl FnMut(u32) -> u32,
    ) -> Option<ItemStack> {
        let Some(drop) =
            (self.drops.iter()).find(|drop| drop.metadata.is_none_or(|m| m == metadata))
        else {
            return Some(ItemStack {
                id: id.into(),
                count: 1,
                damage: if self.subtypes { metadata.into() } else { 0 },
            });
        };
        let (least, most) = drop.count;
        let count = least + roll(u32::from(most.saturating_sub(least)) + 1) as u8;
        (drop.item != 0 && count != 0).then_some(ItemStack {
            id: drop.item,
            count,
            damage: drop.damage.unwrap_or(metadata.into()),
        })
    }

    pub fn name(&self, damage: u16) -> &str {
        (self.names.iter())
            .find(|(of, _)| u16::from(*of) == damage)
            .map_or(&self.name, |(_, name)| name)
    }
}

/// What a tool of a mod's own digs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ToolKind {
    pub tool: Tool,
    /// How fast it digs what it is made for: Beta's wood is 2, its diamond 8.
    pub speed: f32,
    /// Its harvest level: 0 wood, 1 stone, 2 iron, 3 diamond.
    pub level: u8,
}

/// Armour of a mod's own: a piece worn in one of the four armour slots.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ArmorKind {
    /// 0 the head, 1 the chest, 2 the legs, 3 the feet.
    pub slot: u8,
    /// ItemArmor.damageReduceAmount: a helmet's and boots' 3, a chestplate's 8, leggings' 6.
    pub points: u8,
    /// Which of Beta's armours it is drawn as when worn: 0 leather, 1 chain, 2 iron,
    /// 3 diamond, 4 gold.
    pub like: u8,
    /// A tint over that picture.
    pub color: Option<[f32; 3]>,
}

/// An item of a mod's own.
#[derive(Clone, Debug, PartialEq)]
pub struct ItemKind {
    pub name: String,
    pub names: Vec<(u16, String)>,
    pub subtypes: bool,
    /// Its picture on the sheet of items: a tile of the mods' own page of it.
    pub icon: u16,
    pub icons: Vec<(u16, u16)>,
    /// Its icons are tiles of the terrain atlas, as a plant's item is drawn, not of the
    /// sheet of items.
    pub atlas: bool,
    pub max_stack: u8,
    /// How much use it takes; 0 for what does not wear.
    pub max_damage: u16,
    pub tool: Option<ToolKind>,
    /// What a hit with it takes from a creature, in half hearts; a bare hand's 1 if left out.
    pub attack: Option<i16>,
    /// What eating it heals, in half hearts.
    pub food: Option<i16>,
    /// The block it places, and with what metadata.
    pub places: Option<(u8, u8)>,
    /// How many ticks it burns in a furnace.
    pub fuel: Option<u16>,
    /// The game tells the mods when the player uses it.
    pub usable: bool,
    /// Held as a tool is, by its handle.
    pub handheld: bool,
    /// The boxes it is drawn as, in a slot, in the hand, dropped and worn, as a block's are;
    /// by damage where `states` has it. Flat as its icon where empty.
    pub shape: crate::mesh::BlockShape,
    /// It is worn as armour.
    pub armor: Option<ArmorKind>,
}

impl Default for ItemKind {
    fn default() -> Self {
        Self {
            name: String::new(),
            names: Vec::new(),
            subtypes: false,
            icon: 0,
            icons: Vec::new(),
            atlas: false,
            max_stack: 64,
            max_damage: 0,
            tool: None,
            attack: None,
            food: None,
            places: None,
            fuel: None,
            usable: false,
            handheld: false,
            shape: crate::mesh::BlockShape::default(),
            armor: None,
        }
    }
}

impl ItemKind {
    pub fn name(&self, damage: u16) -> &str {
        (self.names.iter())
            .find(|(of, _)| *of == damage)
            .map_or(&self.name, |(_, name)| name)
    }

    pub fn icon(&self, damage: u16) -> u16 {
        (self.icons.iter())
            .find(|(of, _)| *of == damage)
            .map_or(self.icon, |(_, icon)| *icon)
    }
}

/// What the game does each tick for a creature of a mod's own, before the mod has its say.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MobMind {
    /// Nothing: the mod steers it.
    #[default]
    None,
    /// EntityCreature as an animal has it: it strolls and looks about.
    Animal,
    /// EntityMob: it also hunts the player it sees and hits them when near.
    Monster,
}

/// How a creature of a mod's own moves.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MobGait {
    /// EntityLiving.moveEntityWithHeading: it walks, swims, falls and takes harm from falls.
    #[default]
    Walk,
    /// EntityFlying's: no weight, and the air slows it.
    Fly,
    /// It goes where its speed takes it, stopped by blocks, with no weight and no drag.
    Drift,
    /// It goes where its speed takes it, through anything.
    Ghost,
}

/// A creature of a mod's own (`oxide.entities.add`): what the game needs to know of it to
/// move it, hurt it, save it and let the player point at it. The mod draws it.
#[derive(Clone, Debug, PartialEq)]
pub struct MobKind {
    /// Its name with its mod's id before it: `aether:moa`. A world saves it by this.
    pub name: String,
    pub owner: String,
    /// setSize: width and height.
    pub size: (f32, f32),
    pub health: i32,
    /// EntityLiving.moveSpeed.
    pub speed: f32,
    /// EntityMob.attackStrength.
    pub strength: i32,
    pub mind: MobMind,
    pub gait: MobGait,
    /// IMob: gone in Peaceful, counted with the monsters, and its hits grow with the
    /// difficulty.
    pub monster: bool,
    pub fireproof: bool,
    /// It does not drown.
    pub breathes_water: bool,
    /// The player can point at it and it is in the way of arrows: off for a thing that only
    /// flies about.
    pub body: bool,
    /// Nothing hurts it but the mod (`entities.hurt`): a hit is only told (`entity_attacked`).
    pub invulnerable: bool,
    /// A hit throws it back.
    pub knockback: bool,
    /// Far from the player it is gone, as Beta's creatures are.
    pub despawns: bool,
    /// Falls hurt it.
    pub fall_damage: bool,
    /// Entity.stepHeight: how high a step it walks up without jumping.
    pub step: f32,
    /// What it leaves when it dies, each rolled by itself.
    pub drops: Vec<Drop>,
    /// What it says now and then, when hurt and when it dies, by Beta's names.
    pub sounds: [Option<String>; 3],
    pub volume: f32,
}

impl Default for MobKind {
    fn default() -> Self {
        Self {
            name: String::new(),
            owner: String::new(),
            size: (0.6, 1.8),
            health: 10,
            speed: 0.7,
            strength: 2,
            mind: MobMind::None,
            gait: MobGait::Walk,
            monster: false,
            fireproof: false,
            breathes_water: false,
            body: true,
            invulnerable: false,
            knockback: true,
            despawns: true,
            fall_damage: true,
            step: 0.5,
            drops: Vec::new(),
            sounds: [None, None, None],
            volume: 1.,
        }
    }
}

/// The most kinds of creature all the mods together may add.
pub const MAX_MOBS: usize = 255;

/// The numbers the mods' kinds of creature have had since the game started, by name: a
/// creature keeps its number while its mod is reloaded, and one whose mod is gone keeps a
/// number nothing answers to.
static MOB_NAMES: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

/// The number a kind of creature goes by, given the first time it is asked for; `None` once
/// `MAX_MOBS` names have one.
pub fn mob_number(name: &str) -> Option<u8> {
    let mut names = MOB_NAMES
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some(at) = names.iter().position(|known| known == name) {
        return Some(at as u8);
    }
    if names.len() >= MAX_MOBS {
        return None;
    }
    names.push(name.to_owned());
    Some((names.len() - 1) as u8)
}

/// The number of a kind of creature that is here now; a name nothing here has gets none.
pub fn mob_called(name: &str) -> Option<u8> {
    let names = MOB_NAMES
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let at = names.iter().position(|known| known == name)? as u8;
    drop(names);
    mob(at).map(|_| at)
}

/// The name a number was given for.
pub fn mob_name(number: u8) -> Option<String> {
    let names = MOB_NAMES
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    names.get(usize::from(number)).cloned()
}

/// A recipe of a mod's own, as CraftingManager holds Beta's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Recipe {
    /// The grid's width for a shaped recipe; 0 for a shapeless one.
    pub width: usize,
    pub height: usize,
    /// Each cell's item and damage, -1 for any damage; `None` for an empty cell.
    pub ingredients: Vec<Option<(u16, i32)>>,
    pub output: ItemStack,
}

impl Recipe {
    fn accepts(ingredient: Option<(u16, i32)>, stack: Option<ItemStack>) -> bool {
        match (ingredient, stack) {
            (None, None) => true,
            (Some((id, damage)), Some(stack)) => {
                id == stack.id && (damage < 0 || damage == i32::from(stack.damage))
            }
            _ => false,
        }
    }

    /// Whether a crafting grid `size` cells a side holds just this recipe.
    pub fn matches(&self, grid: &[Option<ItemStack>], size: usize) -> bool {
        if self.width == 0 {
            let mut used = vec![false; self.ingredients.len()];
            return grid.iter().flatten().all(|stack| {
                let found = (self.ingredients.iter().enumerate()).position(|(at, ingredient)| {
                    !used[at] && Self::accepts(*ingredient, Some(*stack))
                });
                found.map(|at| used[at] = true).is_some()
            }) && used.iter().all(|used| *used);
        }
        let (w, h) = (self.width, self.height);
        w <= size
            && h <= size
            && (0..=size - w).any(|ox| {
                (0..=size - h).any(|oy| {
                    [false, true].into_iter().any(|mirror| {
                        (0..size * size).all(|cell| {
                            let (x, y) = (cell % size, cell / size);
                            let inside = x >= ox && x < ox + w && y >= oy && y < oy + h;
                            let ingredient = inside
                                .then(|| {
                                    let column = if mirror { w - 1 - (x - ox) } else { x - ox };
                                    self.ingredients[column + (y - oy) * w]
                                })
                                .flatten();
                            Self::accepts(ingredient, grid[cell])
                        })
                    })
                })
            })
    }
}

/// Something that happened in a singleplayer world to a block or an item of a mod's own,
/// for the mods to be told of.
#[derive(Clone, Debug, PartialEq)]
pub enum WorldEvent {
    /// A block that asked to hear of its random ticks was given one.
    Ticked { at: [i32; 3], block: (u8, u8) },
    /// The player dug a mod's block out, with this item in hand (0 for none).
    Broken {
        at: [i32; 3],
        block: (u8, u8),
        tool: u16,
    },
    /// The player used a block that asked to hear of it, on this face of it.
    Used {
        at: [i32; 3],
        face: u8,
        block: (u8, u8),
        item: Option<ItemStack>,
    },
    /// The player put a mod's block down, with this item, against this face of the block
    /// clicked, looking this way (BlockPistonBase.determineOrientation reads the same).
    Placed {
        at: [i32; 3],
        block: (u8, u8),
        face: u8,
        item: ItemStack,
        yaw: f32,
        pitch: f32,
    },
    /// The player used an item: on the face of a block, or on nothing.
    ItemUsed {
        item: ItemStack,
        on: Option<([i32; 3], u8)>,
    },
    /// The player arrived in a dimension, at these feet.
    Arrived { dimension: i8, at: [f64; 3] },
    /// The world ticked: its time after the tick.
    WorldTick { time: i64 },
    /// A chunk new to the world was generated and decorated (populated), its +X, +Z and +XZ
    /// neighbours loaded: a seed of its own for what a mod puts there.
    ChunkGenerated {
        chunk: (i32, i32),
        dimension: i8,
        seed: u32,
    },
    /// A mod's data kept with a block came into the world with its chunk, or is told again to
    /// a mod that started while the world was open.
    TileLoaded {
        at: [i32; 3],
        owner: String,
        block: (u8, u8),
        data: std::sync::Arc<serde_json::Value>,
    },
    /// Its chunk left the world, saved with it.
    TileUnloaded { at: [i32; 3], owner: String },
    /// The block it was kept with is gone (`block` was there), and the data with it.
    TileRemoved {
        at: [i32; 3],
        owner: String,
        block: (u8, u8),
        data: std::sync::Arc<serde_json::Value>,
    },
    /// The same, done by a guest in the player's world, whom it says by their entity: what
    /// the mods answer with is done to them.
    ByGuest { guest: i32, event: Box<WorldEvent> },
    /// A creature of a mod's own was hurt and lives: by the player, by another entity, or
    /// by nothing that has a name (a fall, fire).
    EntityHurt {
        id: i32,
        owner: String,
        name: String,
        amount: i32,
        by: Option<crate::world_mobs::Target>,
        health: i32,
    },
    /// A creature that only its mod hurts (`invulnerable`) was hit: from `from`, if the hit
    /// came from somewhere.
    EntityAttacked {
        id: i32,
        owner: String,
        name: String,
        amount: i32,
        by: Option<crate::world_mobs::Target>,
        from: Option<[f64; 3]>,
    },
    /// A creature of a mod's own died of a hit, here, with what the mod kept with it.
    EntityDied {
        id: i32,
        owner: String,
        name: String,
        at: [f64; 3],
        by: Option<crate::world_mobs::Target>,
        data: Option<std::sync::Arc<serde_json::Value>>,
        shown: [f32; 8],
    },
    /// The player used a creature of a mod's own, with this in hand.
    EntityUsed {
        id: i32,
        owner: String,
        name: String,
        item: Option<ItemStack>,
    },
    /// The player hit a creature, Beta's or a mod's, with this in hand; it has this health
    /// left.
    PlayerAttack {
        id: i32,
        name: String,
        item: Option<ItemStack>,
        health: i32,
    },
    /// The player was hurt, by so much after armour, and has this health left: by an entity
    /// (`by`), or by nothing that has a name.
    PlayerHurt {
        amount: i32,
        by: Option<i32>,
        health: i32,
    },
}

impl WorldEvent {
    /// The name mods listen for it by.
    pub fn name(&self) -> &'static str {
        match self {
            Self::Ticked { .. } => "block_ticked",
            Self::Broken { .. } => "block_broken",
            Self::Used { .. } => "block_used",
            Self::Placed { .. } => "block_placed",
            Self::ItemUsed { .. } => "item_used",
            Self::Arrived { .. } => "arrived",
            Self::WorldTick { .. } => "world_tick",
            Self::ChunkGenerated { .. } => "chunk_generated",
            Self::TileLoaded { .. } => "tile_loaded",
            Self::TileUnloaded { .. } => "tile_unloaded",
            Self::TileRemoved { .. } => "tile_removed",
            Self::EntityHurt { .. } => "entity_hurt",
            Self::EntityAttacked { .. } => "entity_attacked",
            Self::EntityDied { .. } => "entity_died",
            Self::EntityUsed { .. } => "entity_used",
            Self::PlayerHurt { .. } => "player_hurt",
            Self::PlayerAttack { .. } => "attack",
            Self::ByGuest { event, .. } => event.name(),
        }
    }

    /// The mod the event is for alone, where it is one mod's own data.
    pub fn owner(&self) -> Option<&str> {
        match self {
            Self::TileLoaded { owner, .. }
            | Self::TileUnloaded { owner, .. }
            | Self::TileRemoved { owner, .. }
            | Self::EntityHurt { owner, .. }
            | Self::EntityAttacked { owner, .. }
            | Self::EntityDied { owner, .. }
            | Self::EntityUsed { owner, .. } => Some(owner),
            Self::ByGuest { event, .. } => event.owner(),
            _ => None,
        }
    }
}

/// A mod's data kept with a block in a singleplayer world (`oxide.tiles`), saved in the
/// chunk as a tile entity.
#[derive(Clone, Debug, PartialEq)]
pub struct ModTile {
    /// The id of the mod whose data it is.
    pub owner: String,
    pub data: std::sync::Arc<serde_json::Value>,
}

/// The id a mod's tile entity is saved under.
pub const MOD_TILE_ID: &str = "OxideMod";

/// Something a mod asks of a singleplayer world. A server's world is the server's own: these
/// do nothing there.
#[derive(Clone, Debug, PartialEq)]
pub enum WorldOrder {
    /// A block is to be another, the blocks beside it told as when a player places one.
    SetBlock { at: [i32; 3], block: (u8, u8) },
    /// The blocks of a box are to be one block, from its least corner to its greatest.
    Fill {
        from: [i32; 3],
        to: [i32; 3],
        block: (u8, u8),
    },
    /// The player is to go to another dimension: to these coordinates, their own where one
    /// is left out, and the top of the land where no height is given.
    Travel {
        to: i8,
        x: Option<f64>,
        y: Option<f64>,
        z: Option<f64>,
    },
    /// An item is to be dropped in the world: thrown at `motion` blocks a tick, or with
    /// Beta's small random toss (`None`), and picked up after `delay` ticks.
    Drop {
        at: [f64; 3],
        stack: ItemStack,
        motion: Option<[f64; 3]>,
        delay: i32,
    },
    /// The player is to be given an item; what does not fit is dropped at their feet.
    Give(ItemStack),
    /// One of the player's slots, by Beta's numbers from 9 to 44, is to hold this.
    SetSlot { slot: u8, stack: Option<ItemStack> },
    /// A tree is to grow at a place, on the soil given, if there is room for it.
    Grow {
        at: [i32; 3],
        tree: crate::dimension::Tree,
        soil: crate::dimension::Land,
    },
    /// The player is to move at this speed, in blocks a tick, and the fall so far is
    /// forgotten: a block that throws them up, or lets them down gently.
    Launch([f64; 3]),
    /// A mod's data is to be kept with the block at a place, or none (`None`). `owner` is
    /// filled in by the host with the id of the mod that asked.
    SetTile {
        at: [i32; 3],
        owner: String,
        data: Option<serde_json::Value>,
    },
    /// Every tile of the mod's loaded now is to be told to it again (`TileLoaded`): it
    /// started while the world was open.
    ReplayTiles { owner: String },
    /// A mod's block at a place is to be drawn as boxes of its own there, or as its kind is
    /// (`None`). It is kept with the mod's tile there, made with no data if there is none.
    SetLook {
        at: [i32; 3],
        owner: String,
        look: Option<std::sync::Arc<crate::chunk::PlaceLook>>,
    },
}

impl WorldOrder {
    /// The mod an order of a mod's own things names, which the host fills in.
    pub fn owner_mut(&mut self) -> Option<&mut String> {
        match self {
            Self::SetTile { owner, .. } | Self::SetLook { owner, .. } => Some(owner),
            _ => None,
        }
    }
}

/// The most blocks one `Fill` changes.
pub const MAX_FILL: i64 = 32768;

/// Everything the mods add, as one piece.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Content {
    pub blocks: BTreeMap<u8, BlockKind>,
    pub items: BTreeMap<u16, ItemKind>,
    pub recipes: Vec<Recipe>,
    /// What an item smelts to, by its id.
    pub smelting: BTreeMap<u16, ItemStack>,
    pub dimensions: BTreeMap<i8, crate::dimension::Dimension>,
    /// The uses of items the mods take for their own: an item, and the block it is used on
    /// or any use of it at all.
    pub claims: Vec<(u16, Option<u8>)>,
    /// The id of the mod that added each block and item, by its item id: what mods read of
    /// each other's (`oxide.items.info`).
    pub owners: BTreeMap<u16, String>,
    /// The mods' liquids by the id of their flowing block; the still one is the next.
    pub liquids: BTreeMap<u8, LiquidKind>,
    /// The mods' kinds of creature, by name (`aether:moa`).
    pub mobs: BTreeMap<String, MobKind>,
}

impl Content {
    pub fn is_empty(&self) -> bool {
        self.blocks.is_empty()
            && self.items.is_empty()
            && self.recipes.is_empty()
            && self.smelting.is_empty()
            && self.dimensions.is_empty()
            && self.claims.is_empty()
            && self.liquids.is_empty()
            && self.mobs.is_empty()
    }
}

/// The piece installed, with what is worked out of it once.
pub struct Installed {
    pub content: Content,
    blocks: Vec<Option<registry::Block>>,
    kinds: Vec<Option<BlockKind>>,
    /// How fast a tool digs a block and whether it harvests it, where a mod's block or a
    /// mod's tool is one of the two.
    tools: BTreeMap<(u16, u8), (f32, bool)>,
    /// The kinds of creature by their numbers (`mob_number`).
    mobs: Vec<Option<MobKind>>,
}

impl Installed {
    fn new(content: Content) -> Self {
        let mut blocks: Vec<Option<registry::Block>> = (0..256).map(|_| None).collect();
        let mut kinds: Vec<Option<BlockKind>> = (0..256).map(|_| None).collect();
        for (&id, kind) in &content.blocks {
            blocks[usize::from(id)] = Some(kind.registered());
            kinds[usize::from(id)] = Some(kind.clone());
        }
        let mut tools = BTreeMap::new();
        // Beta's tools on the mods' blocks, and the mods' tools on them.
        for (&id, kind) in &content.blocks {
            let Some((tool, level)) = kind.tool else {
                continue;
            };
            for (beta, speed, made) in tool.betas() {
                tools.insert((beta, id), (speed, made >= level));
            }
            for (&item, of) in &content.items {
                if let Some(own) = of.tool.filter(|own| own.tool == tool) {
                    tools.insert((item, id), (own.speed, own.level >= level));
                }
            }
        }
        // The mods' tools on Beta's blocks: what Beta's tool of the same kind and level
        // digs, at the mod's tool's own speed.
        for (&item, of) in &content.items {
            let Some(own) = of.tool else {
                continue;
            };
            let betas = own.tool.betas();
            let like = betas[..4]
                .iter()
                .find(|(_, _, level)| *level == own.level.min(3))
                .map_or(betas[0].0, |(id, ..)| *id);
            for block in 1..FIRST_BLOCK {
                if let Some((speed, harvests)) = registry::beta_tool(like, block) {
                    let speed = if speed > 1. { own.speed } else { speed };
                    tools.insert((item, block), (speed, harvests));
                }
            }
        }
        let mut mobs: Vec<Option<MobKind>> = Vec::new();
        for (name, kind) in &content.mobs {
            if let Some(number) = mob_number(name) {
                let number = usize::from(number);
                if mobs.len() <= number {
                    mobs.resize(number + 1, None);
                }
                mobs[number] = Some(kind.clone());
            }
        }
        Self {
            content,
            blocks,
            kinds,
            tools,
            mobs,
        }
    }
}

static CURRENT: AtomicPtr<Installed> = AtomicPtr::new(std::ptr::null_mut());
/// Counts the installs, so that what is worked out from the content can tell it is stale.
static EPOCH: AtomicU64 = AtomicU64::new(0);

/// The mods' content as it stands; `None` while no mod adds any.
pub fn installed() -> Option<&'static Installed> {
    let current = CURRENT.load(Ordering::Acquire);
    // Never freed: see the module's note.
    (!current.is_null()).then(|| unsafe { &*current })
}

/// The block ids mods have said they add, before the game has installed them: what a mod
/// says of its own new block in the same breath (its light's colour, say) is not refused.
static CLAIMED: [std::sync::atomic::AtomicBool; 256] =
    [const { std::sync::atomic::AtomicBool::new(false) }; 256];

pub fn claim(id: u8) {
    CLAIMED[usize::from(id)].store(true, Ordering::Relaxed);
}

/// Whether a block is one of the game's, a mod's, or about to be one of a mod's.
pub fn known_block(id: u8) -> bool {
    registry::block(id).is_some() || CLAIMED[usize::from(id)].load(Ordering::Relaxed)
}

/// Puts the mods' content in place of what was installed before.
pub fn install(content: Content) {
    for (id, claimed) in CLAIMED.iter().enumerate() {
        claimed.store(content.blocks.contains_key(&(id as u8)), Ordering::Relaxed);
    }
    let next = if content.is_empty() {
        std::ptr::null_mut()
    } else {
        Box::into_raw(Box::new(Installed::new(content)))
    };
    CURRENT.store(next, Ordering::Release);
    EPOCH.fetch_add(1, Ordering::Release);
}

pub fn current() -> Option<&'static Content> {
    installed().map(|installed| &installed.content)
}

pub fn epoch() -> u64 {
    EPOCH.load(Ordering::Acquire)
}

/// A mod's block as the game's table of blocks has Beta's.
pub fn block(id: u8) -> Option<&'static registry::Block> {
    installed()?.blocks[usize::from(id)].as_ref()
}

pub fn kind(id: u8) -> Option<&'static BlockKind> {
    installed()?.kinds[usize::from(id)].as_ref()
}

pub fn item(id: u16) -> Option<&'static ItemKind> {
    installed()?.content.items.get(&id)
}

/// A mod's armour, by its item.
pub fn armor(id: u16) -> Option<(&'static ItemKind, ArmorKind)> {
    let item = item(id)?;
    Some((item, item.armor?))
}

/// How fast a tool digs a block and whether it harvests it, where a mod made either.
pub fn tool(tool: u16, block: u8) -> Option<(f32, bool)> {
    installed()?.tools.get(&(tool, block)).copied()
}

/// How many ticks an item of a mod's burns in a furnace, its blocks' items among them.
pub fn fuel(id: u16) -> i32 {
    let block = u8::try_from(id).ok().and_then(kind).map(|kind| kind.fuel);
    let item = item(id).and_then(|item| item.fuel);
    block.or(item).map_or(0, i32::from)
}

/// Whether a block is a torch of a mod's own, which stands and leans as Beta's does.
pub fn torch(id: u8) -> bool {
    shape(id) == Some(Shape::Torch)
}

pub fn shape(id: u8) -> Option<Shape> {
    kind(id).map(|kind| kind.shape)
}

/// What the mods' recipes make of a crafting grid.
pub fn crafted(grid: &[Option<ItemStack>], size: usize) -> Option<ItemStack> {
    (current()?.recipes.iter())
        .find(|recipe| recipe.matches(grid, size))
        .map(|recipe| recipe.output)
}

pub fn smelted(input: u16) -> Option<ItemStack> {
    current()?.smelting.get(&input).copied()
}

/// Whether the use of an item, on a block or on nothing, is a mod's: the game then does
/// nothing with the click but tell the mods.
pub fn claimed_use(item: u16, on: Option<u8>) -> bool {
    let Some(content) = current() else {
        return false;
    };
    content.items.get(&item).is_some_and(|item| item.usable)
        || (content.claims.iter())
            .any(|&(claimed, block)| claimed == item && (block.is_none() || block == on))
}

/// A mod's liquid, by the id of either of its blocks: its flowing block's id and the kind.
pub fn liquid(id: u8) -> Option<(u8, &'static LiquidKind)> {
    let liquids = &current()?.liquids;
    if liquids.is_empty() {
        return None;
    }
    (liquids.get(&id).map(|kind| (id, kind))).or_else(|| {
        id.checked_sub(1)
            .and_then(|f| liquids.get(&f).map(|kind| (f, kind)))
    })
}

/// The liquid a mod's full bucket pours: its flowing block's id.
pub fn bucket_liquid(item: u16) -> Option<u8> {
    (current()?.liquids.iter())
        .find(|(_, kind)| kind.bucket == Some(item))
        .map(|(&id, _)| id)
}

/// The id of the mod that added a block or an item; `None` for Beta's.
pub fn owner(id: u16) -> Option<&'static str> {
    current()?.owners.get(&id).map(String::as_str)
}

pub fn dimension(id: i8) -> Option<&'static crate::dimension::Dimension> {
    current()?.dimensions.get(&id)
}

/// A kind of creature a mod added, by its number; `None` while no mod adds it.
pub fn mob(number: u8) -> Option<&'static MobKind> {
    installed()?.mobs.get(usize::from(number))?.as_ref()
}

/// A table worked out from the game's blocks, the mods' among them, and worked out again
/// when the mods' content is another. Reading it costs two loads, as a `OnceLock` does.
pub struct Table<T: 'static>(AtomicPtr<(u64, T)>);

impl<T: 'static> Table<T> {
    pub const fn new() -> Self {
        Self(AtomicPtr::new(std::ptr::null_mut()))
    }

    pub fn get(&self, make: impl FnOnce() -> T) -> &'static T {
        let held = self.0.load(Ordering::Acquire);
        let now = epoch();
        // Never freed, as the content is not.
        if let Some((epoch, table)) = (!held.is_null()).then(|| unsafe { &*held })
            && *epoch == now
        {
            return table;
        }
        let made: &'static (u64, T) = Box::leak(Box::new((now, make())));
        self.0
            .store(std::ptr::from_ref(made).cast_mut(), Ordering::Release);
        &made.1
    }
}

impl<T: 'static> Default for Table<T> {
    fn default() -> Self {
        Self::new()
    }
}

/// Holds the mods' content still for a test that installs some, and takes it away after.
#[cfg(test)]
pub struct Installing(#[allow(dead_code)] std::sync::MutexGuard<'static, ()>);

#[cfg(test)]
impl Installing {
    pub fn new(content: Content) -> Self {
        static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let guard = ONE.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        install(content);
        Self(guard)
    }
}

#[cfg(test)]
impl std::ops::Drop for Installing {
    fn drop(&mut self) {
        install(Content::default());
    }
}

#[cfg(test)]
mod tests;
