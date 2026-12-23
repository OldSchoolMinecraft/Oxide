//! Beta block updates: setting blocks with their callbacks, neighbour notifications, scheduled
//! ticks, fluid flow and falling blocks. Decoration runs them during population and the local
//! server during play.
use crate::{
    biome::JavaRandom,
    block,
    chunk::Chunk,
    generation::Biome,
    geometry::BoundingBox,
    inventory::ItemStack,
    late_growth,
    light_queue::{self, column_height},
    nbt::Tag,
    registry,
    world_tick::Weather,
};
use glam::{DVec3, IVec3};
use std::collections::{BTreeMap, HashMap, HashSet};

pub type ChunkKey = (i32, i32);

/// The loaded chunks that block code reads and writes.
pub trait Level {
    /// ChunkProvider.chunkExists: the chunk is loaded.
    fn loaded(&self, key: ChunkKey) -> bool;
    /// WorldProvider.isHellWorld and hasNoSky: the Nether.
    fn hell(&self) -> bool {
        false
    }
    /// WorldProvider.hasNoSky: no light comes from above. The Nether, and the End.
    fn no_sky(&self) -> bool {
        self.hell()
    }
    /// World.entityJoinedWorld for what the End is made with (`worldgen::end`). Only native
    /// singleplayer has entities.
    fn spawn_end(&mut self, _what: crate::end::Made, _at: DVec3, _yaw: f32) {}
    /// ChunkProvider.provideChunk. A chunk that isn't loaded is generated while the spawn area
    /// is prepared (initWorld, and the decoration tests), and reads as empty during play.
    fn chunk(&mut self, key: ChunkKey) -> &Chunk;
    /// As `chunk`, and marks it modified.
    fn chunk_mut(&mut self, key: ChunkKey) -> &mut Chunk;
    /// As `chunk_mut`, for a write at `p` only, so a renderer can remesh just
    /// the sections around it.
    fn chunk_mut_at(&mut self, p: IVec3) -> &mut Chunk {
        self.chunk_mut(key(p))
    }
    /// As `chunk_mut_at`, for a write that turns the block at `p` from `before` into
    /// `after` (each an id and its metadata), so a renderer can leave its meshes alone
    /// when the two are drawn the same.
    fn chunk_mut_changing(&mut self, p: IVec3, _before: (u8, u8), _after: (u8, u8)) -> &mut Chunk {
        self.chunk_mut_at(p)
    }
    /// Chunk.isTerrainPopulated.
    fn populated(&self, key: ChunkKey) -> bool;
    fn set_populated(&mut self, key: ChunkKey);
    /// Stores a tile entity's NBT with its chunk (dungeon chests and spawners).
    fn add_tile_entity(&mut self, key: ChunkKey, tag: Tag);
    /// World.removeBlockTileEntity.
    fn remove_tile_entity(&mut self, p: IVec3);
    /// A mod's data kept with a block (`oxide.tiles`) goes with the block, which was `old`.
    fn remove_mod_tile(&mut self, _p: IVec3, _old: (u8, u8)) {}
    /// Whether a mod's block that gives power gives it now (`oxide.world.set_power`).
    fn mod_power(&self, _p: IVec3) -> bool {
        false
    }
    /// World.lightingToUpdate.
    fn light_queue(&mut self) -> &mut light_queue::Queue;
    /// World.scheduledTickTreeSet.
    fn ticks(&mut self) -> &mut Ticks;
    /// WorldInfo.getWorldTime.
    fn time(&self) -> i64;
    /// The weather and World.rainingStrength.
    fn weather(&self) -> Weather;
    /// World.skylightSubtracted.
    fn sky_subtracted(&self) -> i32;
    /// WorldChunkManager.getBiomeGenAt.
    fn biome(&self, x: i32, z: i32) -> Biome;
    /// Whether a column is snowy: BiomeGenBase.enableSnow, which is the taiga and the tundra.
    /// A world of layered terrain answers by the column's temperature instead.
    fn snows(&self, x: i32, z: i32) -> bool {
        matches!(self.biome(x, z), Biome::Taiga | Biome::Tundra)
    }
    /// World.entityJoinedWorld for an EntityItem. `motion` None keeps EntityItem's random
    /// start. Only native singleplayer has entities.
    fn spawn_item(&mut self, _at: DVec3, _stack: ItemStack, _motion: Option<DVec3>, _delay: i32) {}
    /// Takes the record out of a jukebox's TileEntityRecordPlayer, stopping its music: 0 for
    /// none, or where jukeboxes hold nothing.
    fn take_record(&mut self, _p: IVec3) -> i32 {
        0
    }
    /// BlockTNT.onBlockDestroyedByPlayer for lit TNT: an EntityTNTPrimed in the block's place,
    /// with the fuse's hiss.
    fn prime_tnt(&mut self, _p: IVec3) {}
    /// World.entityJoinedWorld for an EntityFallingSand of `id` at the block `p`. Returns
    /// false where there are no entities, and the block lands at once.
    fn spawn_falling(&mut self, _p: IVec3, _id: u8) -> bool {
        false
    }
    /// World.entityJoinedWorld for an animal made with its chunk (SpawnerAnimals.func_35957_a
    /// of Beta 1.8): `seed` starts its own random, and `fleece` is a sheep's colour. Only
    /// native singleplayer has entities.
    fn spawn_animal(
        &mut self,
        _species: crate::world_mobs::Species,
        _at: DVec3,
        _yaw: f32,
        _seed: u64,
        _fleece: u8,
    ) {
    }
    /// World.entityJoinedWorld for the snow golem of a pumpkin that was at `p`, and its snow.
    fn raise_golem(&mut self, _p: IVec3) {}
    /// BlockContainer.onBlockAdded: a new, empty container tile entity. Dungeon chests
    /// replace theirs through `add_tile_entity`.
    fn new_tile_entity(&mut self, _p: IVec3, _id: u8) {}
    /// World.playSoundEffect.
    fn play_sound(&mut self, _name: &'static str, _volume: f32, _pitch: f32, _at: DVec3) {}
    /// World.func_28107_a: an effect for the client to play.
    fn world_effect(&mut self, _id: i32, _p: IVec3, _data: i32) {}
    /// BlockFluid.triggerLavaMixEffects' eight "largesmoke" over the block `p`, placed by
    /// Math.random.
    fn lava_smoke(&mut self, _p: IVec3) {}
    /// BlockLeaves.graphicsLevel: under Fancy graphics the client's leaves are no opaque cube.
    fn fancy_leaves(&self) -> bool {
        false
    }
    /// What the world plays by: Beta 1.7.3's rules, unless it has its own.
    fn rules(&self) -> &crate::rules::Rules {
        crate::rules::Rules::shared()
    }
    /// Whether an entity (`everything`) or a living one, the player included, is in `bb`.
    fn entity_in(&self, _bb: BoundingBox, _everything: bool) -> bool {
        false
    }
    /// BlockNote.onNeighborBlockChange: TileEntityNote.previousRedstoneState follows the
    /// power, and the note plays as it comes on.
    fn note_powered(&mut self, _p: IVec3, _powered: bool) {}
    /// A block of a mod's own that asked to hear of its random ticks was given one.
    fn mod_ticked(&mut self, _p: IVec3, _id: u8, _meta: u8) {}
    /// TileEntityDispenser.getRandomStackFromInventory: one item from a random stack.
    fn take_dispensed(&mut self, _p: IVec3) -> Option<ItemStack> {
        None
    }
    /// A dispenser's EntityArrow (which the player can pick up), EntityEgg or EntitySnowball
    /// for `item`, at `at`.
    fn fire(&mut self, _at: DVec3, _heading: DVec3, _item: u16) {}
    /// A dispenser's EntityPotion, of Release 1.0.
    fn fire_potion(&mut self, _at: DVec3, _heading: DVec3, _damage: u16) {}
    /// World.getBlockTileEntity for a TileEntityPiston.
    fn piston(&mut self, _p: IVec3) -> Option<crate::world_tiles::Piston> {
        None
    }
    /// World.setBlockTileEntity with a new TileEntityPiston.
    fn set_piston(&mut self, _p: IVec3, _piston: crate::world_tiles::Piston) {}
    /// Whether a minecart's box meets `bb`, for detector rails.
    fn minecart_in(&self, _bb: BoundingBox) -> bool {
        false
    }
}

/// BlockSand.canFallBelow.
pub(crate) fn can_fall_below(id: u8) -> bool {
    id == block::AIR || id == block::FIRE || liquid(id)
}

/// Block.quantityDropped.
fn quantity_dropped(id: u8, random: &mut JavaRandom) -> i32 {
    match id {
        block::WATER_MOVING..=block::LAVA_STILL
        | block::GLASS
        | block::PISTON_EXT
        | block::TNT
        | block::BOOKSHELF
        | block::FIRE
        | block::SPAWNER
        | block::SNOW
        | block::ICE
        | block::PORTAL
        | block::CAKE => 0,
        block::LEAVES => i32::from(random.int(20) == 0),
        block::LAPIS_ORE => 4 + random.int(5) as i32,
        block::REDSTONE_ORE | block::REDSTONE_ORE_LIT => 4 + random.int(2) as i32,
        block::GLOWSTONE => 2 + random.int(3) as i32,
        block::CLAY | block::SNOW_BLOCK => 4,
        block::DOUBLE_SLAB => 2,
        _ => 1,
    }
}
/// Block.idDropped: an item or block ID, or 0 or less for nothing.
fn id_dropped(id: u8, meta: u8, random: &mut JavaRandom) -> i32 {
    let half = |item| if meta & 8 != 0 { 0 } else { item };
    match id {
        block::STONE | block::COBBLESTONE_STAIR => block::COBBLESTONE.into(),
        block::GRASS | block::FARMLAND => block::DIRT.into(),
        block::WATER_MOVING..=block::LAVA_STILL
        | block::PISTON_MOVING
        | block::SPAWNER
        | block::CAKE => 0,
        block::GRAVEL if random.int(10) == 0 => 318,
        block::COAL_ORE => 263,
        block::DIAMOND_ORE => 264,
        block::LAPIS_ORE => 351,
        block::LEAVES => block::SAPLING.into(),
        block::BED => half(355),
        block::COBWEB => 287,
        block::TALL_GRASS if random.int(8) == 0 => 295,
        block::TALL_GRASS | block::DEAD_BUSH => -1,
        block::DOUBLE_SLAB => block::SLAB.into(),
        block::WOOD_STAIR => block::WOOD.into(),
        block::REDSTONE | block::REDSTONE_ORE | block::REDSTONE_ORE_LIT => 331,
        block::WHEAT => {
            if meta == 7 {
                296
            } else {
                -1
            }
        }
        block::FURNACE_LIT => block::FURNACE.into(),
        block::SIGN | block::WALL_SIGN => 323,
        block::WOOD_DOOR => half(324),
        block::IRON_DOOR => half(330),
        block::REDSTONE_TORCH => block::REDSTONE_TORCH_LIT.into(),
        block::SNOW | block::SNOW_BLOCK => 332,
        block::CLAY => 337,
        block::SUGAR_CANES => 338,
        block::GLOWSTONE => 348,
        block::REPEATER | block::REPEATER_LIT => 356,
        _ => id.into(),
    }
}
/// Block.damageDropped.
fn damage_dropped(id: u8, meta: u8) -> u16 {
    match id {
        block::LOG | block::WOOL | block::DOUBLE_SLAB | block::SLAB => meta.into(),
        block::SAPLING | block::LEAVES => (meta & 3).into(),
        block::LAPIS_ORE => 4,
        _ => 0,
    }
}

/// World.scheduledTickTreeSet and scheduledTickSet: due ticks in order of time, then of
/// scheduling, with one entry per block at a place.
#[derive(Default)]
pub struct Ticks {
    due: BTreeMap<(i64, u64), (IVec3, u8)>,
    /// A vein can schedule hundreds of gravel ticks. Keep duplicate checks
    /// local so growing one chunk's set never rehashes the entire load area.
    pending: HashMap<ChunkKey, HashSet<(IVec3, u8)>>,
    serial: u64,
    /// The table size BlockRedstoneWire's static HashSet has grown to (0 for Java's 16).
    pub(crate) wire_capacity: u32,
    /// BlockRedstoneTorch.torchUpdates: where and when torches went out.
    pub(crate) torch_updates: Vec<(IVec3, i64)>,
}

#[cfg(test)]
impl Ticks {
    /// Every scheduled tick in order: when it is due, its serial, where and which block.
    #[cfg(test)]
    pub(crate) fn scheduled(&self) -> Vec<((i64, u64), (IVec3, u8))> {
        self.due.iter().map(|(&when, &what)| (when, what)).collect()
    }
    /// How many scheduled ticks are waiting, due or not.
    pub(crate) fn waiting(&self) -> usize {
        self.due.len()
    }
}

/// Block.tickRate for the blocks that schedule ticks.
fn tick_rate(id: u8) -> i64 {
    match id {
        block::WATER_MOVING | block::WATER_STILL => 5,
        block::LAVA_MOVING | block::LAVA_STILL => 30,
        block::SAND | block::GRAVEL => 3,
        block::FIRE => 40,
        block::BUTTON | block::STONE_PRESSURE_PLATE | block::WOOD_PRESSURE_PLATE => 20,
        block::REDSTONE_TORCH | block::REDSTONE_TORCH_LIT => 2,
        block::DISPENSER => 4,
        _ => crate::content::liquid(id).map_or(10, |(_, kind)| i64::from(kind.rate)),
    }
}

/// World.isBlockNormalCube: a solid material that is not translucent (so not leaves, glass,
/// TNT, ice or cactus) on a block that is a full cube (Block.isACube). Listed from Block.java.
pub(crate) fn normal(id: u8) -> bool {
    matches!(
        id,
        1..=5
            | 7
            | 12..=17
            | 19
            | 21..=25
            | 35
            | 41..=43
            | 45
            | 47..=49
            | 52
            | 54
            | 56..=58
            | 61
            | 62
            | 73
            | 74
            | 80
            | 82
            | 84
            | 86..=89
            | 91
            | 95
    ) || crate::content::shape(id) == Some(crate::content::Shape::Cube)
        // A mod's block that gives redstone power is not one, as World.isBlockNormalCube has
        // it from 1.5 on (`!canProvidePower()`), or no wire beside it could take its power.
        && !crate::content::kind(id).is_some_and(|kind| kind.redstone)
}

/// The fences a torch stands on: Beta's, and Release 1.0's of nether brick.
pub(crate) fn fence(id: u8) -> bool {
    id == block::FENCE || crate::late::is(id, crate::late::NETHER_FENCE)
}

pub(crate) fn key(p: IVec3) -> ChunkKey {
    (p.x >> 4, p.z >> 4)
}
pub(crate) fn in_height(p: IVec3) -> bool {
    (0..128).contains(&p.y)
}
/// Material.water: Beta's water, and the mods' liquids made of it.
pub(crate) fn water(id: u8) -> bool {
    matches!(id, block::WATER_MOVING | block::WATER_STILL)
        || id > block::LAVA_STILL && crate::content::liquid(id).is_some_and(|(_, kind)| !kind.lava)
}
/// Material.lava: Beta's lava, and the mods' liquids made of it.
pub(crate) fn lava(id: u8) -> bool {
    matches!(id, block::LAVA_MOVING | block::LAVA_STILL)
        || id > block::LAVA_STILL && crate::content::liquid(id).is_some_and(|(_, kind)| kind.lava)
}
pub(crate) fn liquid(id: u8) -> bool {
    matches!(id, block::WATER_MOVING..=block::LAVA_STILL)
        || id > block::LAVA_STILL && crate::content::liquid(id).is_some()
}
/// Which liquid a block is, by its flowing block's id: 8 for water, 10 for lava, or a mod's.
/// A liquid spreads into its own kind alone.
pub(crate) fn family(id: u8) -> Option<u8> {
    match id {
        block::WATER_MOVING | block::WATER_STILL => Some(block::WATER_MOVING),
        block::LAVA_MOVING | block::LAVA_STILL => Some(block::LAVA_MOVING),
        _ => crate::content::liquid(id).map(|(flowing, _)| flowing),
    }
}
/// The flowing block of a mod's liquid.
fn own_flowing(id: u8) -> bool {
    id > block::LAVA_STILL && crate::content::liquid(id).is_some_and(|(flowing, _)| flowing == id)
}
/// The still block of a mod's liquid.
fn own_still(id: u8) -> bool {
    id > block::LAVA_STILL && crate::content::liquid(id).is_some_and(|(flowing, _)| flowing != id)
}
/// The liquid a block is, by name: `water`, `lava`, or a mod's liquid's.
pub(crate) fn liquid_of(id: u8) -> Option<&'static str> {
    match id {
        block::WATER_MOVING | block::WATER_STILL => Some("water"),
        block::LAVA_MOVING | block::LAVA_STILL => Some("lava"),
        _ => {
            let (flowing, _) = crate::content::liquid(id)?;
            crate::content::kind(flowing).map(|kind| kind.name.as_str())
        }
    }
}
/// Material.isSolid.
pub(crate) fn solid(id: u8) -> bool {
    registry::block(id).is_some_and(|b| b.solid)
}
/// Block.opaqueCubeLookup (leaves included, as at Java's block construction).
pub(crate) fn opaque(id: u8) -> bool {
    registry::block(id).is_some_and(|b| b.opaque)
}

/// The four horizontal neighbours in BlockFlowing's order: -X, +X, -Z, +Z.
pub(crate) const SIDES: [IVec3; 4] = [IVec3::NEG_X, IVec3::X, IVec3::NEG_Z, IVec3::Z];

/// The world as block code sees it: World and Chunk, as during ChunkProviderGenerate.populate
/// when `immediate` is set, or as World.tick otherwise.
pub(crate) struct Blocks<'a, L> {
    pub(crate) level: &'a mut L,
    /// The populate Random.
    pub(crate) random: JavaRandom,
    /// World.rand, for ticks. Java's is unseeded; decoration seeds this one per chunk.
    pub(crate) world_random: JavaRandom,
    /// World.scheduledUpdatesAreImmediate.
    pub(crate) immediate: bool,
    /// BlockSand.fallInstantly, set while a chunk is populated.
    pub(crate) fall_instantly: bool,
    /// World.editingBlocks: neighbour notifications are suppressed.
    pub(crate) editing: bool,
    /// BlockFlowing.isOptimalFlowDirection and numAdjacentSources, one per fluid block object.
    /// Shared across nested ticks, as the Java fields are.
    pub(crate) directions: [[bool; 4]; 2],
    pub(crate) sources: [i32; 2],
    /// BlockRedstoneWire.wiresProvidePower, off while wire measures its input.
    pub(crate) wires_off: bool,
    /// BlockRedstoneWire.field_21031_b: where to notify once the strengths are worked out.
    pub(crate) wire_set: Vec<IVec3>,
    /// BlockPistonBase.field_31048_b for the piston and the sticky piston: it is moving
    /// blocks, and doesn't listen to its neighbours.
    pub(crate) piston_busy: [bool; 2],
}

impl<'a, L: Level> Blocks<'a, L> {
    pub(crate) fn new(level: &'a mut L, random: JavaRandom, world_random: JavaRandom) -> Self {
        Self {
            level,
            random,
            world_random,
            immediate: false,
            fall_instantly: false,
            editing: false,
            directions: [[false; 4]; 2],
            sources: [0; 2],
            wires_off: false,
            wire_set: Vec::new(),
            piston_busy: [false; 2],
        }
    }
}

impl<L: Level> Blocks<'_, L> {
    pub(crate) fn id(&mut self, p: IVec3) -> u8 {
        if !in_height(p) {
            return 0;
        }
        self.level.chunk(key(p)).block_id(p)
    }
    pub(crate) fn meta(&mut self, p: IVec3) -> u8 {
        if !in_height(p) {
            return 0;
        }
        self.level.chunk(key(p)).get_block(p).1
    }
    pub(crate) fn air(&mut self, p: IVec3) -> bool {
        self.id(p) == block::AIR
    }
    /// World.checkChunksExist.
    pub(crate) fn chunks_exist(&self, min: IVec3, max: IVec3) -> bool {
        max.y >= 0
            && min.y < 128
            && (min.x >> 4..=max.x >> 4)
                .all(|x| (min.z >> 4..=max.z >> 4).all(|z| self.level.loaded((x, z))))
    }
    /// World.getHeightValue: 0 for chunks that are not loaded.
    pub(crate) fn height(&mut self, x: i32, z: i32) -> i32 {
        let p = IVec3::new(x, 0, z);
        // ChunkProviderHell builds no height map, so the Nether's is all zero.
        if !self.level.loaded(key(p)) || self.level.hell() {
            return 0;
        }
        column_height(self.level.chunk(key(p)), p)
    }
    /// World.canBlockSeeTheSky.
    pub(crate) fn sees_sky(&mut self, p: IVec3) -> bool {
        // EmptyChunk.canBlockSeeTheSky is false.
        self.level.loaded(key(p)) && p.y >= self.height(p.x, p.z)
    }
    /// World.getFullBlockLightValue: the larger of sky and block light, with no time of day.
    pub(crate) fn full_light(&mut self, p: IVec3) -> u8 {
        // EmptyChunk.getBlockLightValue is 0.
        if p.y < 0 || !self.level.loaded(key(p)) {
            return 0;
        }
        let p = IVec3::new(p.x, p.y.min(127), p.z);
        let chunk = self.level.chunk(key(p));
        chunk.get_sky_light(p).max(chunk.get_block_light(p))
    }
    /// World.getSavedLightValue(Sky).
    pub(crate) fn saved_sky(&mut self, p: IVec3) -> u8 {
        let p = IVec3::new(p.x, p.y.clamp(0, 127), p.z);
        if !self.level.loaded(key(p)) {
            return 0;
        }
        self.level.chunk(key(p)).get_sky_light(p)
    }

    /// World.setBlock / setBlockAndMetadata through Chunk.setBlockID(WithMetadata).
    pub(crate) fn put(&mut self, p: IVec3, id: u8, meta: Option<u8>) -> bool {
        if !in_height(p) {
            return false;
        }
        // Chunk.setBlockIDWithMetadata leaves the chunk unmodified when nothing changes.
        let (old, old_meta) = self.level.chunk(key(p)).get_block(p);
        if old == id && meta.is_none_or(|m| m == old_meta) {
            return false;
        }
        // Both writes are of the one change, from what was there to what is put.
        let (before, after) = ((old, old_meta), (id, meta.unwrap_or(0)));
        let chunk = self.level.chunk_mut_changing(p, before, after);
        let height = column_height(chunk, p);
        chunk.set_block(p, id, old_meta);
        if old != block::AIR {
            // A mod's block keeps its data while only its metadata changes.
            if old != id && crate::content::kind(old).is_some() {
                self.level.remove_mod_tile(p, (old, old_meta));
            }
            self.removed(p, old);
        }
        self.level
            .chunk_mut_changing(p, before, after)
            .set_block(p, id, after.1);
        light_queue::block_changed(self.level, p, id, height);
        if id != block::AIR {
            self.added(p, id);
        }
        true
    }
    pub(crate) fn set(&mut self, p: IVec3, id: u8) -> bool {
        self.put(p, id, None)
    }
    pub(crate) fn set_with_meta(&mut self, p: IVec3, id: u8, meta: u8) -> bool {
        self.put(p, id, Some(meta))
    }
    /// World.setBlockWithNotify.
    pub(crate) fn set_notify(&mut self, p: IVec3, id: u8) {
        if self.set(p, id) {
            self.notify_neighbours(p, id);
        }
    }
    /// World.setBlockAndMetadataWithNotify.
    pub(crate) fn set_with_meta_notify(&mut self, p: IVec3, id: u8, meta: u8) {
        if self.set_with_meta(p, id, meta) {
            self.notify_neighbours(p, id);
        }
    }
    /// World.setBlockMetadata: no block callbacks and no relighting.
    pub(crate) fn set_meta(&mut self, p: IVec3, meta: u8) -> bool {
        if !in_height(p) {
            return false;
        }
        let (id, before) = self.level.chunk(key(p)).get_block(p);
        self.level
            .chunk_mut_changing(p, (id, before), (id, meta))
            .set_block(p, id, meta);
        true
    }
    /// World.setBlockMetadataWithNotify.
    pub(crate) fn set_meta_notify(&mut self, p: IVec3, meta: u8) {
        if self.set_meta(p, meta) {
            let id = self.id(p);
            self.notify_neighbours(p, id);
        }
    }
    /// World.notifyBlocksOfNeighborChange.
    pub(crate) fn notify_neighbours(&mut self, p: IVec3, id: u8) {
        for offset in [
            IVec3::NEG_X,
            IVec3::X,
            IVec3::NEG_Y,
            IVec3::Y,
            IVec3::NEG_Z,
            IVec3::Z,
        ] {
            if !self.editing {
                self.neighbour_changed(p + offset, id);
            }
        }
    }
    /// World.scheduleBlockUpdate with the block's tickRate. Only when the area 8 blocks around is
    /// loaded: run now when immediate, otherwise queue it unless it is already queued.
    pub(crate) fn schedule(&mut self, p: IVec3, id: u8) {
        self.schedule_in(p, id, tick_rate(id));
    }
    /// World.scheduleBlockUpdate with its own delay.
    pub(crate) fn schedule_in(&mut self, p: IVec3, id: u8, delay: i64) {
        if !self.chunks_exist(p - IVec3::splat(8), p + IVec3::splat(8)) {
            return;
        }
        if self.immediate {
            if id != block::AIR && self.id(p) == id {
                self.tick(p, id, true);
            }
            return;
        }
        let time = self.level.time() + delay;
        let ticks = self.level.ticks();
        if ticks.pending.entry(key(p)).or_default().insert((p, id)) {
            ticks.serial += 1;
            ticks.due.insert((time, ticks.serial), (p, id));
        }
    }
    /// World.TickUpdates: up to 1000 due ticks, each run if its area is loaded and the block is
    /// still there.
    ///
    /// Not Beta's: a tick of sand or gravel that has something under it does nothing, and is
    /// not counted among the 1000. Every block of gravel that terrain generation places
    /// queues one (Chunk.setBlockID calls onBlockAdded), some four hundred a chunk, so a new
    /// world starts with hundreds of thousands of them, and counted, they held back all else
    /// for the first seconds: sand placed in the air hung there, water stood still, buttons
    /// stayed in. The ticks still run, in Beta's order; only the count leaves them out, up to
    /// `IDLE_TICKS` a tick so the first tick stays short.
    pub(crate) fn run_ticks(&mut self) {
        /// How many ticks that do nothing are passed over in one world tick.
        const IDLE_TICKS: usize = 100_000;
        let mut count = self.level.ticks().due.len().min(1000);
        let mut idle = 0;
        while count > 0 && idle < IDLE_TICKS {
            let time = self.level.time();
            let ticks = self.level.ticks();
            let Some(entry) = ticks.due.first_entry() else {
                break;
            };
            if entry.key().0 > time {
                break;
            }
            let (p, id) = entry.remove();
            let pending = ticks.pending.get_mut(&key(p)).expect("scheduled tick");
            pending.remove(&(p, id));
            if pending.is_empty() {
                ticks.pending.remove(&key(p));
            }
            let loaded = self.chunks_exist(p - IVec3::splat(8), p + IVec3::splat(8));
            // BlockSand.tryToFall has nowhere to fall to.
            let resting = loaded
                && matches!(id, block::SAND | block::GRAVEL)
                && !(p.y >= 0 && can_fall_below(self.id(p - IVec3::Y)));
            if resting {
                idle += 1;
                continue;
            }
            count -= 1;
            if loaded && id != block::AIR && self.id(p) == id {
                self.tick(p, id, true);
            }
        }
    }
    pub(crate) fn tick_random(&mut self, world: bool) -> &mut JavaRandom {
        if world {
            &mut self.world_random
        } else {
            &mut self.random
        }
    }
    /// Block.updateTick for scheduled ticks.
    pub(crate) fn tick(&mut self, p: IVec3, id: u8, world_random: bool) {
        match id {
            block::WATER_MOVING | block::LAVA_MOVING => self.flow(p, id, world_random),
            id if own_flowing(id) => self.flow(p, id, world_random),
            block::SAND | block::GRAVEL => self.fall(p, id),
            block::FIRE => self.fire(p),
            // BlockButton.updateTick: the button pops back out.
            block::BUTTON => {
                let meta = self.meta(p);
                if meta & 8 != 0 {
                    self.set_meta_notify(p, meta & 7);
                    self.notify_attached(p, id, meta);
                    self.click(p, 0.5);
                }
            }
            block::REDSTONE_TORCH | block::REDSTONE_TORCH_LIT => {
                self.torch_tick(p, id, world_random);
            }
            block::REPEATER | block::REPEATER_LIT => self.repeater_tick(p, id),
            block::DISPENSER if self.dispenser_powered(p) => self.dispense(p),
            block::STONE_PRESSURE_PLATE | block::WOOD_PRESSURE_PLATE if self.meta(p) != 0 => {
                self.plate_check(p, id);
            }
            block::DETECTOR_RAIL if self.meta(p) & 8 != 0 => self.detector_check(p),
            // BlockDragonEgg.updateTick falls as sand does.
            id if crate::late::is(id, crate::late::DRAGON_EGG) => self.fall(p, id),
            _ => {}
        }
    }
    /// BlockLever and BlockButton's "random.click".
    fn click(&mut self, p: IVec3, pitch: f32) {
        let at = p.as_dvec3() + DVec3::splat(0.5);
        self.level.play_sound("random.click", 0.3, pitch, at);
    }
    /// BlockLever and BlockButton: notify around the block, then around the block it is
    /// fixed to.
    fn notify_attached(&mut self, p: IVec3, id: u8, meta: u8) {
        self.notify_neighbours(p, id);
        let side = match meta & 7 {
            1 => IVec3::NEG_X,
            2 => IVec3::X,
            3 => IVec3::NEG_Z,
            4 => IVec3::Z,
            _ => IVec3::NEG_Y,
        };
        self.notify_neighbours(p + side, id);
    }
    /// Block.blockActivated for the blocks that only change their metadata: wooden doors and
    /// trapdoors swing, levers flip, buttons press in for 20 ticks, repeaters take the next
    /// delay. Iron doors don't open by hand.
    pub(crate) fn use_block(&mut self, p: IVec3) {
        let (id, meta) = (self.id(p), self.meta(p));
        match id {
            // BlockDoor: the upper half works the lower.
            block::WOOD_DOOR if meta & 8 != 0 => {
                if self.id(p - IVec3::Y) == id {
                    self.use_block(p - IVec3::Y);
                }
            }
            block::WOOD_DOOR => {
                if self.id(p + IVec3::Y) == id {
                    self.set_meta_notify(p + IVec3::Y, (meta ^ 4) + 8);
                }
                self.set_meta_notify(p, meta ^ 4);
                self.door_sound(p);
            }
            block::TRAPDOOR => {
                self.set_meta_notify(p, meta ^ 4);
                self.door_sound(p);
            }
            block::LEVER => {
                self.set_meta_notify(p, (meta & 7) + (8 - (meta & 8)));
                self.click(p, if meta & 8 == 0 { 0.6 } else { 0.5 });
                self.notify_attached(p, id, meta);
            }
            block::BUTTON if meta & 8 == 0 => {
                self.set_meta_notify(p, meta | 8);
                self.click(p, 0.6);
                self.notify_attached(p, id, meta);
                self.schedule(p, id);
            }
            block::REPEATER | block::REPEATER_LIT => {
                let delay = ((((meta & 12) >> 2) + 1) << 2) & 12;
                self.set_meta_notify(p, delay | meta & 3);
            }
            _ => {}
        }
    }
    /// Block.onBlockAdded.
    pub(crate) fn added(&mut self, p: IVec3, id: u8) {
        match id {
            block::WATER_MOVING | block::LAVA_MOVING => {
                self.harden(p, id);
                if self.id(p) == id {
                    self.schedule(p, id);
                }
            }
            block::WATER_STILL | block::LAVA_STILL => self.harden(p, id),
            id if own_flowing(id) => self.schedule(p, id),
            block::SAND | block::GRAVEL => self.schedule(p, id),
            block::REDSTONE => self.wire_added(p),
            block::REDSTONE_TORCH_LIT => self.notify_torch_around(p, id),
            block::REPEATER | block::REPEATER_LIT => self.repeater_added(p, id),
            block::TNT => self.tnt_powered(p),
            // BlockRail.onBlockAdded.
            block::RAIL | block::POWERED_RAIL | block::DETECTOR_RAIL => self.shape_rail(p, true),
            block::PISTON | block::STICKY_PISTON if self.level.piston(p).is_none() => {
                self.update_piston(p);
            }
            block::CHEST | block::NOTE_BLOCK => self.level.new_tile_entity(p, id),
            // BlockFurnace and BlockDispenser: the tile entity, then setDefaultDirection
            // faces away from a lone opaque neighbour, west and east winning over north and
            // south.
            block::FURNACE | block::FURNACE_LIT | block::DISPENSER => {
                self.level.new_tile_entity(p, id);
                let side = |b: &mut Self, o: IVec3| opaque(b.id(p + o));
                let (north, south) = (side(self, IVec3::NEG_Z), side(self, IVec3::Z));
                let (west, east) = (side(self, IVec3::NEG_X), side(self, IVec3::X));
                let mut facing = 3;
                if south && !north {
                    facing = 2;
                }
                if west && !east {
                    facing = 5;
                }
                if east && !west {
                    facing = 4;
                }
                self.set_meta_notify(p, facing);
            }
            // BlockFire.onBlockAdded: on obsidian it may light a portal.
            block::FIRE if self.id(p - IVec3::Y) == block::OBSIDIAN && self.try_portal(p) => {}
            block::FIRE if !self.fire_can_stay(p) => self.set_notify(p, block::AIR),
            block::FIRE => self.schedule(p, id),
            // BlockStep: a slab on a slab of the same kind joins it into a double slab.
            block::SLAB | block::DOUBLE_SLAB => {
                let below = p - IVec3::Y;
                let meta = self.meta(p);
                if meta == self.meta(below) && self.id(below) == block::SLAB {
                    self.set_notify(p, block::AIR);
                    self.set_with_meta_notify(below, block::DOUBLE_SLAB, meta);
                }
            }
            id if crate::late::is(id, crate::late::DRAGON_EGG) => self.schedule_egg(p),
            // BlockPumpkin.onBlockAdded, the lit one too: on two blocks of snow, a snow golem.
            block::PUMPKIN | block::PUMPKIN_LIT
                if self.level.rules().mobs.late.snow_golem
                    && self.id(p - IVec3::Y) == block::SNOW_BLOCK
                    && self.id(p - IVec3::Y * 2) == block::SNOW_BLOCK =>
            {
                for down in 0..3 {
                    self.set_notify(p - IVec3::Y * down, block::AIR);
                }
                self.level.raise_golem(p);
            }
            _ => {}
        }
    }
    /// Block.onBlockRemoval: BlockContainer drops its tile entity, and BlockLeaves and BlockLog
    /// flag nearby leaves for a decay check.
    pub(crate) fn removed(&mut self, p: IVec3, id: u8) {
        let reach = match id {
            block::REDSTONE => return self.wire_removed(p),
            block::REDSTONE_TORCH_LIT => return self.notify_torch_around(p, id),
            block::PISTON_EXT => return self.head_removed(p),
            block::LEVER | block::BUTTON => {
                let meta = self.meta(p);
                if meta & 8 != 0 {
                    self.notify_attached(p, id, meta);
                }
                return;
            }
            block::STONE_PRESSURE_PLATE | block::WOOD_PRESSURE_PLATE => {
                if self.meta(p) > 0 {
                    self.notify_neighbours(p, id);
                    self.notify_neighbours(p - IVec3::Y, id);
                }
                return;
            }
            block::LEAVES => 1,
            block::LOG => 4,
            block::SIGN
            | block::WALL_SIGN
            | block::CHEST
            | block::FURNACE
            | block::FURNACE_LIT
            | block::DISPENSER
            | block::SPAWNER
            | block::NOTE_BLOCK
            | block::JUKEBOX
            | block::PISTON_MOVING => {
                // BlockJukeBox.onBlockRemoval throws its record out first.
                if id == block::JUKEBOX {
                    self.throw_record(p);
                }
                self.level.remove_tile_entity(p);
                return;
            }
            // BlockBrewingStand.onBlockRemoval.
            _ if crate::late::is(id, crate::late::BREWING_STAND) => {
                self.level.remove_tile_entity(p);
                return;
            }
            _ => return,
        };
        if !self.chunks_exist(p - IVec3::splat(reach + 1), p + IVec3::splat(reach + 1)) {
            return;
        }
        for dx in -reach..=reach {
            for dy in -reach..=reach {
                for dz in -reach..=reach {
                    let q = p + IVec3::new(dx, dy, dz);
                    if self.id(q) == block::LEAVES {
                        let meta = self.meta(q);
                        if id == block::LEAVES || meta & 8 == 0 {
                            self.set_meta(q, meta | 8);
                        }
                    }
                }
            }
        }
    }
    /// Block.onNeighborBlockChange.
    pub(crate) fn neighbour_changed(&mut self, p: IVec3, from: u8) {
        let id = self.id(p);
        match id {
            block::WATER_MOVING | block::LAVA_MOVING => self.harden(p, id),
            block::WATER_STILL | block::LAVA_STILL => {
                self.harden(p, id);
                self.unsettle(p, id);
            }
            // A mod's liquid stirs as Beta's does, and hardens nothing.
            id if own_still(id) => self.unsettle(p, id),
            block::SAND | block::GRAVEL => self.schedule(p, id),
            block::PORTAL => self.portal_changed(p),
            block::WOOD_DOOR | block::IRON_DOOR => self.door_changed(p, id, from),
            block::TRAPDOOR => self.trapdoor_changed(p, id, from),
            block::REDSTONE if !self.can_stay(p, id) => self.break_off(p),
            block::REDSTONE => self.wire_update(p),
            // BlockTorch's check, then BlockRedstoneTorch looks again in two ticks.
            block::REDSTONE_TORCH | block::REDSTONE_TORCH_LIT => {
                if !self.can_stay(p, id) {
                    self.break_off(p);
                }
                self.schedule(p, id);
            }
            block::REPEATER | block::REPEATER_LIT if !self.can_stay(p, id) => self.break_off(p),
            block::REPEATER | block::REPEATER_LIT => self.repeater_changed(p, id),
            block::TNT if self.can_provide_power(from) => self.tnt_powered(p),
            block::DISPENSER if self.can_provide_power(from) && self.dispenser_powered(p) => {
                self.schedule(p, id);
            }
            block::PISTON | block::STICKY_PISTON => self.piston_changed(p, id),
            block::PISTON_EXT => self.head_changed(p),
            block::NOTE_BLOCK if self.can_provide_power(from) => {
                let powered = self.getting_powered(p);
                self.level.note_powered(p, powered);
            }
            block::FIRE if !self.fire_can_stay(p) => self.set_notify(p, block::AIR),
            // BlockBed: a half whose other half is gone goes too.
            block::BED => {
                let meta = self.meta(p);
                let toward_head = [IVec3::Z, IVec3::NEG_X, IVec3::NEG_Z, IVec3::X];
                let side = toward_head[usize::from(meta & 3)];
                let other = if meta & 8 != 0 { p - side } else { p + side };
                if self.id(other) != id {
                    self.set_notify(p, block::AIR);
                    if meta & 8 == 0 {
                        self.drop_as_item(p, id, meta);
                    }
                }
            }
            // BlockFarmland: a solid block on top turns it to dirt.
            block::FARMLAND if solid(self.id(p + IVec3::Y)) => {
                self.set_notify(p, block::DIRT);
            }
            block::SAPLING
            | block::TALL_GRASS
            | block::DEAD_BUSH
            | block::DANDELION
            | block::POPPY
            | block::BROWN_MUSHROOM
            | block::RED_MUSHROOM
            | block::WHEAT
            | block::SUGAR_CANES
            | block::CACTUS
            | block::TORCH
            | block::BUTTON
            | block::LEVER
            | block::LADDER
            | block::SIGN
            | block::WALL_SIGN
            | block::SNOW
            | block::CAKE
            | block::STONE_PRESSURE_PLATE
            | block::WOOD_PRESSURE_PLATE
            | block::RAIL
            | block::POWERED_RAIL
            | block::DETECTOR_RAIL
                if !self.can_stay(p, id) =>
            {
                self.break_off(p);
            }
            block::RAIL | block::POWERED_RAIL => self.rail_changed(p, id, from),
            id if late_growth::ours(id) => self.late_changed(p, id),
            // A mod's block that has lost what it stood on.
            _ if crate::content::kind(id).is_some() && !self.can_stay(p, id) => {
                self.break_off(p);
            }
            _ => {}
        }
    }
    /// Block.dropBlockAsItem: World.rand picks how many, which and where.
    pub(crate) fn drop_as_item(&mut self, p: IVec3, id: u8, meta: u8) {
        self.drop_with_chance(p, id, meta, 1.);
    }
    /// Block.dropBlockAsItemWithChance: each item dropped survives with `chance`.
    pub(crate) fn drop_with_chance(&mut self, p: IVec3, id: u8, meta: u8, chance: f32) {
        // BlockPistonMoving: the block it carries drops, whatever the chance.
        if id == block::PISTON_MOVING {
            if let Some(moving) = self.level.piston(p) {
                self.drop_as_item(p, moving.block, moving.meta);
            }
            return;
        }
        // BlockBed: the head drops nothing and draws nothing.
        if id == block::BED && meta & 8 != 0 {
            return;
        }
        if late_growth::ours(id) {
            self.late_drops(p, id, meta, chance, 0);
            return;
        }
        // A mod's block leaves what the mod said it does.
        if let Some(kind) = crate::content::kind(id) {
            let random = &mut self.world_random;
            let left = kind.dropped(id, meta, |bound| random.int(bound) as u32);
            if let Some(stack) = left
                && self.world_random.float() <= chance
            {
                self.drop_stack(p, stack);
            }
            return;
        }
        for _ in 0..quantity_dropped(id, &mut self.world_random) {
            if self.world_random.float() <= chance {
                let item = id_dropped(id, meta, &mut self.world_random);
                if item > 0 {
                    let stack = ItemStack {
                        id: item as u16,
                        count: 1,
                        damage: damage_dropped(id, meta),
                        enchants: Default::default(),
                    };
                    self.drop_stack(p, stack);
                }
            }
        }
        // BlockCrops: up to three seeds, likelier the older the crop.
        if id == block::WHEAT {
            self.drop_seeds(p, meta, 3);
        }
    }
    /// BlockCrops.dropBlockAsItemWithChance's `tries` at a seed.
    fn drop_seeds(&mut self, p: IVec3, meta: u8, tries: u32) {
        for _ in 0..tries {
            if self.world_random.int(15) <= usize::from(meta) {
                let r = &mut self.world_random;
                let mut at = || r.float() * 0.7 + (1. - 0.7_f32) * 0.5;
                let (x, y, z) = (at(), at(), at());
                let at = DVec3::new(
                    f64::from(p.x as f32 + x),
                    f64::from(p.y as f32 + y),
                    f64::from(p.z as f32 + z),
                );
                let seeds = ItemStack {
                    id: 295,
                    count: 1,
                    damage: 0,
                    enchants: Default::default(),
                };
                self.level.spawn_item(at, seeds, None, 10);
            }
        }
    }
    /// Block.dropBlockAsItem of Release 1.0 with `fortune` levels of it on the tool (each
    /// block's func_40198_a). Returns false for a block that leaves what it ever does.
    pub(crate) fn drop_with_fortune(&mut self, p: IVec3, id: u8, meta: u8, fortune: u32) -> bool {
        use crate::late;
        let r = &mut self.world_random;
        let count = match id {
            // BlockOre: as many times over, where it leaves other than itself.
            block::COAL_ORE | block::DIAMOND_ORE | block::LAPIS_ORE => {
                let times = r.int(fortune + 2).max(1) as i32;
                quantity_dropped(id, r) * times
            }
            block::REDSTONE_ORE | block::REDSTONE_ORE_LIT => {
                quantity_dropped(id, r) + r.int(fortune + 1) as i32
            }
            block::GLOWSTONE => {
                (quantity_dropped(id, r) + r.int(fortune + 1) as i32).clamp(1, 4)
            }
            block::TALL_GRASS => 1 + r.int(fortune * 2 + 1) as i32,
            // BlockGravel.idDropped: flint one time in 10, 7, 4 and then always.
            block::GRAVEL => {
                r.float();
                let flint = r.int(10_u32.saturating_sub(fortune * 3).max(1)) == 0;
                self.drop_one(p, if flint { 318 } else { block::GRAVEL.into() }, 0);
                return true;
            }
            block::WHEAT => {
                r.float();
                if meta == 7 {
                    self.drop_one(p, 296, 0);
                }
                self.drop_seeds(p, meta, 3 + fortune);
                return true;
            }
            _ if late::is(id, late::MELON_BLOCK) => {
                let count = (3 + r.int(5) + r.int(fortune + 1)).min(9);
                for _ in 0..count {
                    self.world_random.float();
                    self.drop_one(p, late::MELON, 0);
                }
                return true;
            }
            _ if late::is(id, late::NETHER_WART) && meta >= 3 => {
                let count = 2 + r.int(3) + r.int(fortune + 1);
                for _ in 0..count {
                    self.drop_one(p, late::NETHER_WART_ITEM, 0);
                }
                return true;
            }
            _ => return false,
        };
        for _ in 0..count {
            self.world_random.float();
            let item = id_dropped(id, meta, &mut self.world_random);
            if item > 0 {
                self.drop_one(p, item as u16, damage_dropped(id, meta));
            }
        }
        true
    }
    fn drop_one(&mut self, p: IVec3, id: u16, damage: u16) {
        let stack = ItemStack {
            id,
            count: 1,
            damage,
            enchants: Default::default(),
        };
        self.drop_stack(p, stack);
    }
    /// Block.dropBlockAsItem_do: somewhere in the middle 70% of the block, picked up after
    /// 10 ticks.
    pub(crate) fn drop_stack(&mut self, p: IVec3, stack: ItemStack) {
        let r = &mut self.world_random;
        let mut at = || f64::from(r.float() * 0.7) + f64::from(1. - 0.7_f32) * 0.5;
        let offset = DVec3::new(at(), at(), at());
        self.level
            .spawn_item(p.as_dvec3() + offset, stack, None, 10);
    }
    /// BlockJukeBox.func_28038_b_: the music stops, the jukebox empties and the record jumps
    /// out the top, picked up after 10 ticks.
    pub(crate) fn throw_record(&mut self, p: IVec3) {
        let record = self.level.take_record(p);
        if record == 0 {
            return;
        }
        self.set_meta_notify(p, 0);
        let r = &mut self.world_random;
        let edge = f64::from(1. - 0.7_f32);
        let x = f64::from(r.float() * 0.7) + edge * 0.5;
        let y = f64::from(r.float() * 0.7) + edge * 0.2 + 0.6;
        let z = f64::from(r.float() * 0.7) + edge * 0.5;
        let stack = ItemStack {
            id: record as u16,
            count: 1,
            damage: 0,
            enchants: Default::default(),
        };
        self.level
            .spawn_item(p.as_dvec3() + DVec3::new(x, y, z), stack, None, 10);
    }
    /// Drops the block as items, then sets air, as blocks that lose their support do.
    pub(crate) fn break_off(&mut self, p: IVec3) {
        let (id, meta) = (self.id(p), self.meta(p));
        self.drop_as_item(p, id, meta);
        self.set_notify(p, block::AIR);
    }
    /// World.isBlockNormalCube.
    pub(crate) fn normal(&mut self, p: IVec3) -> bool {
        normal(self.id(p))
    }
    /// Whether a block still has what holds it up, as each block's onNeighborBlockChange checks
    /// it (canBlockStay, or canPlaceBlockAt and the side its metadata faces).
    pub(crate) fn can_stay(&mut self, p: IVec3, id: u8) -> bool {
        if late_growth::ours(id) {
            return self.late_can_stay(p, id);
        }
        let below = self.id(p - IVec3::Y);
        if let Some(kind) = crate::content::kind(id) {
            // A mod's torch holds on as BlockTorch does.
            if kind.shape == crate::content::Shape::Torch {
                let floor = normal(below) || fence(below);
                let walls = SIDES.map(|s| self.normal(p + s));
                return (walls.contains(&true) || floor)
                    && match self.meta(p) {
                        m @ 1..=4 => walls[usize::from(m) - 1],
                        5 => floor,
                        _ => true,
                    };
            }
            return kind.stands_on.is_empty() || kind.stands_on.contains(&below);
        }
        match id {
            block::TORCH | block::REDSTONE_TORCH | block::REDSTONE_TORCH_LIT => {
                let floor = normal(below) || fence(below);
                let walls = SIDES.map(|s| self.normal(p + s));
                (walls.contains(&true) || floor)
                    && match self.meta(p) {
                        m @ 1..=4 => walls[usize::from(m) - 1],
                        5 => floor,
                        _ => true,
                    }
            }
            block::BUTTON | block::LEVER => {
                let floor = id == block::LEVER && normal(below);
                let walls = SIDES.map(|s| self.normal(p + s));
                (walls.contains(&true) || floor)
                    && match self.meta(p) & 7 {
                        m @ 1..=4 => walls[usize::from(m) - 1],
                        5 | 6 if id == block::LEVER => floor,
                        _ => true,
                    }
            }
            block::LADDER | block::WALL_SIGN => {
                let side = match self.meta(p) {
                    2 => IVec3::Z,
                    3 => IVec3::NEG_Z,
                    4 => IVec3::X,
                    5 => IVec3::NEG_X,
                    _ => return false,
                };
                let held = self.id(p + side);
                if id == block::LADDER {
                    normal(held)
                } else {
                    solid(held)
                }
            }
            block::SIGN | block::CAKE => solid(below),
            // BlockSnow.canPlaceBlockAt asks the block itself, so Fancy leaves hold none.
            block::SNOW => {
                below != block::AIR
                    && opaque(below)
                    && solid(below)
                    && !(below == block::LEAVES && self.level.fancy_leaves())
            }
            block::STONE_PRESSURE_PLATE
            | block::WOOD_PRESSURE_PLATE
            | block::REDSTONE
            | block::REPEATER
            | block::REPEATER_LIT => normal(below),
            block::RAIL | block::POWERED_RAIL | block::DETECTOR_RAIL => {
                let meta = self.meta(p);
                let shape = if id == block::RAIL { meta } else { meta & 7 };
                let slope = match shape {
                    2 => Some(IVec3::X),
                    3 => Some(IVec3::NEG_X),
                    4 => Some(IVec3::NEG_Z),
                    5 => Some(IVec3::Z),
                    _ => None,
                };
                normal(below) && slope.is_none_or(|s| self.normal(p + s))
            }
            block::TRAPDOOR => {
                let hinge = [IVec3::Z, IVec3::NEG_Z, IVec3::X, IVec3::NEG_X];
                let side = hinge[usize::from(self.meta(p) & 3)];
                self.normal(p + side)
            }
            block::BROWN_MUSHROOM | block::RED_MUSHROOM => {
                in_height(p)
                    && (crate::late::is(below, crate::late::MYCELIUM)
                        || self.full_light(p) < 13 && opaque(below))
            }
            block::SUGAR_CANES => {
                below == id
                    // On sand from Beta 1.8 on, where the land grows them.
                    || (matches!(below, block::GRASS | block::DIRT)
                        || below == block::SAND && crate::late::known())
                        && SIDES.iter().any(|&s| water(self.id(p - IVec3::Y + s)))
            }
            block::CACTUS => {
                SIDES.iter().all(|&s| !solid(self.id(p + s)))
                    && matches!(below, block::CACTUS | block::SAND)
            }
            _ => {
                let soil = match id {
                    block::DEAD_BUSH => below == block::SAND,
                    block::WHEAT => below == block::FARMLAND,
                    _ => matches!(below, block::GRASS | block::DIRT | block::FARMLAND),
                };
                (self.full_light(p) >= 8 || self.sees_sky(p)) && soil
            }
        }
    }
    /// BlockFluid.checkForHarden: lava touching water becomes obsidian or cobblestone.
    pub(crate) fn harden(&mut self, p: IVec3, id: u8) {
        if !matches!(id, block::LAVA_MOVING | block::LAVA_STILL) || self.id(p) != id {
            return;
        }
        let touches = [IVec3::NEG_Z, IVec3::Z, IVec3::NEG_X, IVec3::X, IVec3::Y]
            .into_iter()
            .any(|s| water(self.id(p + s)));
        if touches {
            match self.meta(p) {
                0 => self.set_notify(p, block::OBSIDIAN),
                1..=4 => self.set_notify(p, block::COBBLESTONE),
                _ => {}
            }
            self.lava_mix(p);
        }
    }
    /// BlockFluid.triggerLavaMixEffects: the fizz, and smoke over the block.
    fn lava_mix(&mut self, p: IVec3) {
        let r = &mut self.world_random;
        let pitch = 2.6 + (r.float() - r.float()) * 0.8;
        let centre = |v: i32| f64::from(v as f32 + 0.5);
        let at = DVec3::new(centre(p.x), centre(p.y), centre(p.z));
        self.level.play_sound("random.fizz", 0.5, pitch, at);
        self.level.lava_smoke(p);
    }
    /// BlockSand.tryToFall: an EntityFallingSand where 32 blocks around are loaded, otherwise
    /// (and while populating) landing at once.
    pub(crate) fn fall(&mut self, p: IVec3, id: u8) {
        let falls = can_fall_below;
        if p.y >= 0 && falls(self.id(p - IVec3::Y)) {
            if !self.fall_instantly
                && self.chunks_exist(p - IVec3::splat(32), p + IVec3::splat(32))
                && self.level.spawn_falling(p, id)
            {
                return;
            }
            self.set_notify(p, block::AIR);
            let mut q = p;
            while falls(self.id(q - IVec3::Y)) && q.y > 0 {
                q.y -= 1;
            }
            if q.y > 0 {
                self.set_notify(q, id);
            }
        }
    }

    /// BlockFlowing.getFlowDecay: the level of the liquid whose flowing block is `fluid`,
    /// or -1 for anything else.
    pub(crate) fn decay(&mut self, p: IVec3, fluid: u8) -> i32 {
        let id = self.id(p);
        if family(id) == Some(fluid) {
            i32::from(self.meta(p))
        } else {
            -1
        }
    }
    /// BlockStationary.onNeighborBlockChange: turn back into flowing fluid and tick it.
    fn unsettle(&mut self, p: IVec3, id: u8) {
        if self.id(p) == id {
            let meta = self.meta(p);
            self.editing = true;
            self.set_with_meta(p, id - 1, meta);
            self.schedule(p, id - 1);
            self.editing = false;
        }
    }
    /// BlockFlowing.blockBlocksFlow.
    pub(crate) fn blocks_flow(&mut self, p: IVec3) -> bool {
        let id = self.id(p);
        matches!(
            id,
            block::WOOD_DOOR | block::IRON_DOOR | block::SIGN | block::LADDER | block::SUGAR_CANES
        ) || solid(id)
    }
    /// BlockFlowing.liquidCanDisplaceBlock: not its own material, nor lava. Material is
    /// what counts: a mod's watery liquid and water keep out of each other's way.
    pub(crate) fn displaceable(&mut self, p: IVec3, fluid: u8) -> bool {
        let id = self.id(p);
        let lava_fluid = lava(fluid);
        !(liquid(id) && lava(id) == lava_fluid) && !lava(id) && !self.blocks_flow(p)
    }
    /// BlockFlowing.updateTick.
    pub(crate) fn flow(&mut self, p: IVec3, id: u8, world_random: bool) {
        let is_lava = lava(id);
        let f = usize::from(is_lava);
        let own = (id > block::LAVA_STILL)
            .then(|| crate::content::liquid(id))
            .flatten();
        // Lava runs as far as water in the Nether; a mod's liquid as far as it says.
        let step = match own {
            Some((_, kind)) => i32::from(kind.step.max(1)),
            None if is_lava && !self.level.hell() => 2,
            None => 1,
        };
        let fluid = id;
        let mut decay = self.decay(p, fluid);
        let mut still = true;
        if decay > 0 {
            self.sources[f] = 0;
            let mut smallest = -100;
            for side in SIDES {
                let d = self.decay(p + side, fluid);
                if d < 0 {
                    continue;
                }
                if d == 0 {
                    self.sources[f] += 1;
                }
                let d = if d >= 8 { 0 } else { d };
                if smallest < 0 || d < smallest {
                    smallest = d;
                }
            }
            let mut next = smallest + step;
            if next >= 8 || smallest < 0 {
                next = -1;
            }
            let above = self.decay(p + IVec3::Y, fluid);
            if above >= 0 {
                next = if above >= 8 { above } else { above + 8 };
            }
            let infinite = own.map_or(!is_lava, |(_, kind)| kind.infinite);
            if self.sources[f] >= 2 && infinite {
                let below = self.id(p - IVec3::Y);
                if solid(below) || family(below) == Some(fluid) && self.meta(p) == 0 {
                    next = 0;
                }
            }
            // Lava's hesitation is Beta's lava's alone.
            if id == block::LAVA_MOVING
                && decay < 8
                && next < 8
                && next > decay
                && self.tick_random(world_random).int(4) != 0
            {
                next = decay;
                still = false;
            }
            if next != decay {
                decay = next;
                if next < 0 {
                    self.set_notify(p, block::AIR);
                } else {
                    self.set_meta_notify(p, next as u8);
                    self.schedule(p, id);
                    self.notify_neighbours(p, id);
                }
            } else if still {
                self.make_still(p, id);
            }
        } else {
            self.make_still(p, id);
        }
        let below = p - IVec3::Y;
        if self.displaceable(below, fluid) {
            let level = if decay >= 8 { decay } else { decay + 8 };
            self.set_with_meta_notify(below, id, level as u8);
        } else if decay >= 0 && (decay == 0 || self.blocks_flow(below)) {
            self.optimal_directions(p, fluid);
            let next = if decay >= 8 { 1 } else { decay + step };
            if next >= 8 {
                return;
            }
            for (side, offset) in SIDES.into_iter().enumerate() {
                // Read each time: a nested tick may have overwritten the shared array.
                if self.directions[f][side] {
                    self.flow_into(p + offset, id, next as u8);
                }
            }
        }
    }
    /// BlockFlowing.flowIntoBlock: water washes away what was there as items; lava only
    /// fizzes.
    fn flow_into(&mut self, q: IVec3, id: u8, level: u8) {
        if self.displaceable(q, id) {
            let (old, meta) = (self.id(q), self.meta(q));
            if old != block::AIR && !lava(id) {
                self.drop_as_item(q, old, meta);
            } else if old != block::AIR {
                self.lava_mix(q);
            }
            self.set_with_meta_notify(q, id, level);
        }
    }
    /// BlockFlowing.func_30003_j: becomes the still block with the same level, without notifying.
    pub(crate) fn make_still(&mut self, p: IVec3, id: u8) {
        let meta = self.meta(p);
        self.set_with_meta(p, id + 1, meta);
    }
    /// The side can take fluid and is not a source of the same fluid.
    pub(crate) fn open(&mut self, p: IVec3, fluid: u8) -> bool {
        !self.blocks_flow(p) && !(self.decay(p, fluid) == 0)
    }
    /// BlockFlowing.calculateFlowCost.
    pub(crate) fn flow_cost(&mut self, p: IVec3, depth: i32, from: usize, fluid: u8) -> i32 {
        let mut best = 1000;
        for (side, offset) in SIDES.into_iter().enumerate() {
            if side ^ 1 == from {
                continue;
            }
            let q = p + offset;
            if self.open(q, fluid) {
                if !self.blocks_flow(q - IVec3::Y) {
                    return depth;
                }
                if depth < 4 {
                    best = best.min(self.flow_cost(q, depth + 1, side, fluid));
                }
            }
        }
        best
    }
    /// BlockFlowing.getOptimalFlowDirections.
    pub(crate) fn optimal_directions(&mut self, p: IVec3, fluid: u8) {
        let mut cost = [1000; 4];
        for (side, offset) in SIDES.into_iter().enumerate() {
            let q = p + offset;
            if self.open(q, fluid) {
                cost[side] = if self.blocks_flow(q - IVec3::Y) {
                    self.flow_cost(q, 1, side, fluid)
                } else {
                    0
                };
            }
        }
        let best = cost.into_iter().min().unwrap_or(1000);
        self.directions[usize::from(lava(fluid))] = cost.map(|c| c == best);
    }
}

#[cfg(test)]
pub(crate) mod tests;
