//! Native singleplayer, as Beta runs it: the world lives in the game and ticks on the game
//! thread (Minecraft.runTick), with no server and no packets. While it runs, the session's
//! terrain and inventory are the world's own. This module keeps the rest of World, its chunk
//! provider (ChunkProviderLoadOrGenerate) and what PlayerControllerSP does to blocks.
use crate::{
    biome::JavaRandom,
    block,
    block_update::{self, Blocks, ChunkKey, Ticks},
    chunk::Chunk,
    decoration,
    generation::{Biome, Generator},
    geometry::BoundingBox,
    inventory::{Inventory, ItemStack},
    light_queue,
    lighting::{java_cos, java_sin},
    nbt::Tag,
    placement,
    targeting::{BlockHit, delta},
    terrain::Terrain,
    world_entities::{Entity, Kind},
    world_mobs::{Attacker, Target},
    world_save::{self, LoadedChunk, PlayerData, Save},
    world_tick::{self, Weather},
    world_tiles::{Piston, Tile},
};
use anyhow::Result;
use glam::{DVec3, IVec3};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};
use web_time::{Duration, Instant};

/// Keep Beta's active area for entities and tile entities, even at long view distances.
const WINDOW: i32 = 15;
/// Minecraft.func_6255_d's chunks: 17 by 17 around the player.
const BUILT: usize = 17 * 17;
/// How far from its centre, in chunks, a loading screen builds.
const BUILT_RADIUS: i32 = 9;
/// World.updateBlocksAndPlayCaveSounds ticks, and so loads, the chunks within 9.
const TICKED: i32 = 9;
/// More queued light boxes than this is a backlog: `light` works longer each frame.
const LIGHT_BACKLOG: usize = 20_000;
/// Frames closer together than this are many: work can be left to the next.
const MANY_FRAMES: Duration = Duration::from_millis(8);
/// Frames further apart than this are few: each has whole ticks, for were one always under way
/// the world would never load.
const FEW_FRAMES: Duration = Duration::from_millis(25);
/// With this many queued, `stream` installs no more chunks until the light catches up. Beta
/// throws the whole queue away at a million, leaving the terrain unlit, and the Far Lands'
/// overhangs queue several times what other terrain does, more still as the light spreads.
const LIGHT_STALL: usize = 300_000;

/// Where the player is and how they move, which the client says each frame.
#[derive(Clone, Copy, PartialEq)]
struct Pose {
    feet: DVec3,
    look: (f32, f32),
    fall: (f32, i16),
    on_ground: bool,
    falling: bool,
    y_size: f32,
    motion: DVec3,
}

/// Where among the entities a tick is to go on, and the player last updated, by their place
/// in the order and their ID.
#[derive(Clone, Copy)]
struct EntityCursor {
    next: i32,
    updated: (i32, i32),
}

/// The next step of a tick under way.
#[derive(Clone, Copy)]
enum Step {
    Entities(EntityCursor),
    /// The weather, mobs' spawning, the sky, autosave and time.
    World,
    Scheduled(block_update::DueTicks),
    /// From which of the chunks on.
    Random(usize),
}

pub struct LocalWorld {
    /// The session's terrain, held here while the world runs.
    pub(crate) terrain: Terrain,
    save: Save<()>,
    saving: saving::Saving,
    autosave: Option<saving::Autosave>,
    unloading: BTreeMap<ChunkKey, saving::PendingUnload>,
    prefetch: BTreeMap<ChunkKey, saving::Prefetched>,
    stream_origin: Option<(ChunkKey, i32)>,
    stream_wanted: BTreeSet<(i32, ChunkKey)>,
    stream_departures: Vec<ChunkKey>,
    /// Everybody else in this world, and the ID of the player the fields here are now
    /// (`seats`), with how many turns are borrowed at the moment.
    seats: BTreeMap<i32, seats::Seat>,
    acting: i32,
    swapped: u32,
    /// Where the player acting is still to be set down.
    landing: Option<seats::Landing>,
    /// How often the host has gone to another dimension, taking everybody along.
    pub(crate) travels: u64,
    /// Everybody's ears for a tick's cave sounds, kept so each needn't allocate its own list.
    listeners: Vec<DVec3>,
    last_frame: Option<Instant>,
    /// A tick some of which is still to run: from where on, where the player was as it began,
    /// and how long it has taken so far.
    ticking_on: Option<(Step, Pose, Duration)>,
    /// How long the last whole tick took, and the time between the last two frames.
    last_tick: Duration,
    frame_gap: Duration,
    /// Preserved `Level` NBT (TerrainPopulated, entities, tile entities); new chunks start without.
    extra: BTreeMap<ChunkKey, Tag>,
    generator: Arc<Generator>,
    /// Workers generating terrain ahead of installation.
    generating: generating::Generating,
    /// The worker that lights and decorates new chunks.
    settling: settling::Settling,
    /// Chunks generated on the game thread, and the time they took.
    generated_here: (u64, Duration),
    /// Chunk.isModified.
    modified: BTreeSet<ChunkKey>,
    /// Chunk.hasEntities and lastSaveTime: chunks entities stand in or left, which save again
    /// 600 ticks after their last save rather than as modified.
    occupied: BTreeSet<ChunkKey>,
    saved_at: BTreeMap<ChunkKey, i64>,
    /// Chunks whose blocks or light changed, or that loaded or unloaded, for remeshing.
    pub(crate) changed: BTreeSet<ChunkKey>,
    /// Sections around individual block and light writes, already widened to
    /// the neighbours whose meshes read them.
    pub(crate) edited: crate::terrain::Dirty,
    /// World.lightingToUpdate.
    lights: light_queue::Queue,
    /// World.scheduledTickTreeSet.
    ticks: Ticks,
    /// ChunkProviderLoadOrGenerate.blankChunk, read outside the loaded chunks.
    empty: Arc<Chunk>,
    /// Where writes to chunks that aren't loaded go.
    scratch: Chunk,
    /// World.rand.
    random: JavaRandom,
    /// World.updateLCG.
    lcg: i32,
    /// World.soundCounter: ticks until the next cave sound may play.
    cave: i32,
    pub(crate) weather: Weather,
    /// World.skylightSubtracted.
    sky_subtracted: i32,
    pub(crate) time: i64,
    pub(crate) difficulty: u8,
    /// GameSettings.fancyGraphics, which Beta's snow rule reads through the leaves.
    pub(crate) fancy: bool,
    pub(crate) player: PlayerData,
    pub(crate) spawn: IVec3,
    /// ChunkProviderLoadOrGenerate.curChunkX/Y, set from the player each tick.
    centre: ChunkKey,
    /// The chunks the guests are in, and those the last streaming plan was made for.
    guest_centres: Vec<ChunkKey>,
    stream_guests: Vec<ChunkKey>,
    /// How far around the player the renderer asks for chunks.
    view: i32,
    chunk_limit: i32,
    /// World.findingSpawnPoint: chunks outside the window may load.
    finding_spawn: bool,
    /// Where lightning struck since the session last looked, with the seed of each bolt's
    /// random.
    pub(crate) strikes: Vec<(IVec3, i64)>,
    /// Minecraft.func_6255_d after a portal or a respawn, one loading screen after another.
    /// The world waits until they're all built.
    building: Vec<Building>,
    /// The lightning bolts still flashing (World.weatherEffects).
    bolts: Vec<world_tick::Bolt>,
    /// World.loadedEntityList, by ID in the order they joined.
    pub(crate) entities: EntityMap,
    /// The entities a mob or the player may be touching, kept between their searches so each
    /// needn't allocate its own list.
    touching: Vec<i32>,
    /// The chunk areas found wholly loaded while World.updateEntities runs, each from its
    /// lowest chunk to its highest, so the entities of a crowd don't each ask for the same
    /// chunks. Emptied when the pass starts and whenever a chunk leaves.
    loaded_areas: Vec<(ChunkKey, ChunkKey)>,
    /// The boats' IDs while World.updateEntities runs, so each falling block, item and mob
    /// asks only them what is solid rather than every entity. None outside the pass, and
    /// from when a boat joins during it.
    boat_ids: Option<Vec<i32>>,
    /// Entity.nextEntityID. The host is 1, and guests take theirs from here.
    next_entity: i32,
    /// Entities that left the world since the session last looked, and the player who picked
    /// them up, if one did.
    pub(crate) gone: Vec<(i32, Option<i32>)>,
    /// World.setEntityState since the session last looked: an entity and its status.
    pub(crate) statuses: Vec<(i32, u8)>,
    /// Math.random, which entity constructors use.
    math: JavaRandom,
    /// The player's Entity.rand.
    player_random: JavaRandom,
    life: Life,
    pub(crate) player_events: Vec<PlayerEvent>,
    /// World.loadedTileEntityList for the kinds Oxide runs; the rest stay in the chunk NBT.
    tiles: BTreeMap<(i32, i32, i32), Tile>,
    /// Mods' data kept with blocks (`oxide.tiles`), saved as tile entities of their own.
    pub(crate) mod_tiles: BTreeMap<(i32, i32, i32), crate::content::ModTile>,
    /// Whether a mod hears of the world's ticks: only then is each one told.
    pub(crate) mod_ticks: bool,
    /// The mods' blocks that give power just now (`oxide.world.set_power`).
    pub(crate) mod_power: std::collections::BTreeSet<(i32, i32, i32)>,
    /// While a mod harvests a block, what it drops is kept here rather than thrown.
    pub(crate) captured: Option<Vec<ItemStack>>,
    open: Option<Open>,
    window_id: u8,
    /// The Random of BlockChest, BlockFurnace and BlockDispenser, scattering contents.
    block_random: JavaRandom,
    /// Notes played since the session last looked: where, the instrument and the pitch.
    pub(crate) notes: Vec<(IVec3, u8, u8)>,
    /// Pistons that moved while guests were here: where, pushing (0) or pulling (1), and the
    /// way each faces.
    pub(crate) piston_moves: Vec<(IVec3, u8, u8)>,
    /// Seeds each entity's own Entity.rand, a new Random().
    entity_seeds: JavaRandom,
    /// Where the player stands in World.loadedEntityList: entities with lower IDs update
    /// before it.
    player_order: i32,
    /// Which tile entity is at each place, so a window can tell a replaced one from its own
    /// (TileEntityChest.isUsableByPlayer compares the object).
    serials: BTreeMap<(i32, i32, i32), u64>,
    next_serial: u64,
    /// Entity.onGround for the player, from the movement code.
    pub(crate) on_ground: bool,
    /// Container.isUsableByPlayer failed: EntityPlayerSP.closeScreen.
    pub(crate) must_close: bool,
    /// Sounds the world played since the session last looked.
    pub(crate) sounds: Vec<crate::sound_rules::Sound>,
    /// World.playAuxSFX since the session last looked: the effect, where, and its data.
    pub(crate) effects: Vec<(i32, IVec3, i32)>,
    /// Item.itemRand.
    item_random: JavaRandom,
    /// Explosions since the session last looked, for their particles: where, how big, and
    /// the blocks they took.
    pub(crate) explosions: Vec<(DVec3, f32, Vec<IVec3>)>,
    /// World.spawnParticle since the session last looked: which, where, and its speed.
    pub(crate) particles: Vec<(crate::ambient_particles::Spawned, DVec3, DVec3)>,
    /// Motion explosions and mobs gave the player since the session last looked.
    pub(crate) push: DVec3,
    /// The player's motionY is below zero, as it is standing too: hits do one more.
    pub(crate) falling: bool,
    /// The player's Entity.ySize, from the movement code each frame.
    pub(crate) y_size: f32,
    /// The player's motion, from the movement code each frame, and what a knockback made it.
    pub(crate) motion: DVec3,
    pub(crate) knocked: Option<DVec3>,
    /// The player's name (a tame wolf's owner) and the hotbar slot in hand.
    pub(crate) username: String,
    pub(crate) selected: u8,
    /// Entity.isSneaking, for the others to see; the session sets it for a guest.
    pub(crate) sneaking: bool,
    /// The mob taken out of `entities` while it ticks.
    ticking: Option<(i32, crate::world_mobs::Species)>,
    /// EntityPlayer.bedChunkCoordinates: the bed slept in.
    pub(crate) bed: Option<IVec3>,
    /// Where the world moved the player (waking up), for the session's movement.
    pub(crate) moved: Option<DVec3>,
    /// Chat lines for the player (EntityPlayerSP.addChatMessage).
    pub(crate) messages: Vec<&'static str>,
    /// Lines the mods have for the guests' chats, each with whom it is for.
    pub(crate) mod_lines: Vec<(i32, String)>,
    /// TileEntityDispenser.dispenserRandom: each dispenser's own in Beta, seeded by the clock.
    dispenser_random: JavaRandom,
    /// How far moving blocks pushed the player since the session last looked.
    pub(crate) shove: DVec3,
    /// The player's Entity.ridingEntity, by ID.
    pub(crate) vehicle: Option<i32>,
    /// A pig the player rode fell more than five blocks ("When Pigs Fly").
    pub(crate) flew_pig: bool,
    /// The player's steering while riding, as the session works it out: its input at 0.02 in
    /// the direction it looks (moveFlying).
    pub(crate) riding_input: DVec3,
    /// EntityPlayer.fishEntity: the player's hook, and the hook itself once it went by itself.
    pub(crate) hook: Option<i32>,
    hook_left: Option<Entity>,
    /// StatList.fishCaughtStat since the session last looked.
    pub(crate) fish_caught: u64,
    /// EntityPlayer.inPortal, timeInPortal (the last tick's, then this one's) and
    /// timeUntilPortal.
    in_portal: bool,
    pub(crate) portal_time: (f32, f32),
    portal_cooldown: i32,
    /// Minecraft.usePortal is due at the end of the tick.
    travelling: bool,
    /// A mod threw the player or let them down gently: the fall so far is forgotten.
    pub(crate) softened: bool,
    /// A journey to another dimension a mod asked for, which the end of the tick begins.
    journey: Option<Journey>,
    /// What the mods are to be told of this world since the session last looked.
    pub(crate) mod_events: Vec<crate::content::WorldEvent>,
    /// The level folder (SaveHandler.getSaveDirectory), where SinglePlayerCommands keeps its
    /// settings and waypoints.
    pub(crate) dir: std::path::PathBuf,
    /// SinglePlayerCommands' settings the world follows.
    pub(crate) cheats: commands::Cheats,
    /// PlayerHelper.INV_BEFORE_DEATH: the armour and main inventory keepitems saved from a
    /// death, back on respawning.
    kept: Option<[Option<ItemStack>; 40]>,
    /// Creative mode, as release 1.6.4 has it: the level's `GameType` is 1. Nothing hurts or
    /// hunts the player, blocks break at once and drop nothing, and what is used is not used
    /// up.
    pub(crate) creative: bool,
    /// The hit being dealt is one Creative mode does not stop (DamageSource.
    /// canHarmInCreative).
    harms_creative: bool,
    /// The most health the player may have: Beta's 20, or what a mod set.
    pub(crate) max_health: i16,
}

/// What happened to the player since the session last looked.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum PlayerEvent {
    /// A fresh hit: hurtTime and the hurt sound.
    Hurt,
    /// The hit that killed: the death sound, then EntityPlayer.onDeath.
    Died,
    /// Water put the player out: random.fizz.
    Fizz,
}

/// EntityPlayerSP's EntityLiving state that Oxide's movement code doesn't keep.
#[derive(Default)]
struct Life {
    /// Entity.ticksExisted.
    ticks: i32,
    /// heartsLife: the last fresh hit's invulnerability, counting down from 20.
    hearts: i32,
    /// field_9346_af: the last hit, which a stronger one tops up while invulnerable.
    last_hit: i32,
    /// damageRemainder: the twenty-fifths armour left over.
    remainder: i32,
    /// EntityLiving.deathTime: past 20 the dead player leaves the world.
    death_time: i32,
    /// Drowning hits and falls the movement code found, applied where EntityLiving.
    /// onEntityUpdate and Entity.moveEntity would.
    drowned: Vec<i32>,
    falls: Vec<i32>,
}

/// ItemStack.damageItem on a slot: past its last use the item breaks.
fn damage_item(slot: &mut Option<ItemStack>, amount: u16) {
    let Some(mut stack) = *slot else {
        return;
    };
    if amount == 0 || crate::registry::max_damage(stack.id) == 0 {
        return;
    }
    stack.damage += amount;
    if stack.damage > crate::registry::max_damage(stack.id) {
        stack.count = stack.count.saturating_sub(1);
        stack.damage = 0;
    }
    *slot = (stack.count > 0).then_some(stack);
}

/// EnumCreatureType: which spawning pass a mob belongs to.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Pass {
    Monster,
    Creature,
    Water,
}

impl Pass {
    fn of(species: crate::world_mobs::Species) -> Self {
        if species.hostile() {
            Self::Monster
        } else if species == crate::world_mobs::Species::Squid {
            Self::Water
        } else {
            Self::Creature
        }
    }
}

/// BlockBed.headBlockToFootBlockMap: from the half without bit 8 to the other.
fn bed_step(meta: u8) -> IVec3 {
    [
        IVec3::new(0, 0, 1),
        IVec3::new(-1, 0, 0),
        IVec3::new(0, 0, -1),
        IVec3::new(1, 0, 0),
    ][usize::from(meta & 3)]
}

/// A loading screen's build (Minecraft.func_6255_d): how many of the chunks around `centre`
/// are built, the screen's title, and whether the Teleporter places the player after.
#[derive(Clone, Copy)]
struct Building {
    next: usize,
    title: &'static str,
    centre: DVec3,
    arrive: Arrival,
}

/// What places the player once a loading screen's terrain is built.
#[derive(Clone, Copy, PartialEq)]
enum Arrival {
    /// Nothing: the player is where they are to be.
    Stay,
    /// The Teleporter: the nearest Nether portal, or a new one.
    Portal,
    /// The top of the land at the player's column, or of the nearest land there is.
    Land,
}

/// A journey to another dimension that a mod asked for, or that falling out of the bottom
/// of a dimension begins (`oxide.player.travel`, `Dimension::below`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Journey {
    pub to: i8,
    /// Where the player arrives; their own x and z if left out, and the top of the land
    /// there if no height is given.
    pub x: Option<f64>,
    pub y: Option<f64>,
    pub z: Option<f64>,
}

/// A loading screen's title that is not one of Beta's own, kept for as long as the game runs.
fn title(text: String) -> &'static str {
    static TITLES: std::sync::Mutex<Vec<&'static str>> = std::sync::Mutex::new(Vec::new());
    let mut titles = TITLES
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some(known) = titles.iter().find(|known| **known == text) {
        return known;
    }
    let kept: &'static str = Box::leak(text.into_boxed_str());
    titles.push(kept);
    kept
}

/// The generator of a dimension, or why a world cannot be opened in it.
fn generator(seed: i64, dimension: i8) -> Result<Generator> {
    Generator::of(seed, dimension).ok_or_else(|| {
        anyhow::anyhow!(
            "This world is in dimension {dimension}, which a mod added and no running mod adds now"
        )
    })
}

fn build_key(at: DVec3) -> impl Fn(usize) -> ChunkKey {
    let (cx, cz) = current_chunk(at);
    move |n| (cx - 8 + (n / 17) as i32, cz - 8 + (n % 17) as i32)
}

/// Entity.applyEntityCollision between a mob at `a` and something at `b`: the push `a` gets
/// (and `b` the opposite), stronger the closer they are.
fn collision_push(a: DVec3, b: DVec3) -> DVec3 {
    let (mut dx, mut dz) = (a.x - b.x, a.z - b.z);
    let mut far = dx.abs().max(dz.abs());
    if far < f64::from(0.01_f32) {
        return DVec3::ZERO;
    }
    far = f64::from(far.sqrt() as f32);
    dx /= far;
    dz /= far;
    let near = (1. / far).min(1.);
    dx *= near * f64::from(0.05_f32);
    dz *= near * f64::from(0.05_f32);
    DVec3::new(dx, 0., dz)
}

/// ItemSword and ItemTool's damage against entities; anything else does 1.
fn weapon_damage(id: u16) -> i32 {
    match id {
        268 | 283 => 4,
        272 => 6,
        267 => 8,
        276 => 10,
        269 | 284 => 1,
        273 => 2,
        256 => 3,
        277 => 4,
        270 | 285 => 2,
        274 => 3,
        257 => 4,
        278 => 5,
        271 | 286 => 3,
        275 => 4,
        258 => 5,
        279 => 6,
        // What a mod said its item takes; a bare hand's 1 if it said nothing.
        _ => crate::content::item(id)
            .and_then(|item| item.attack)
            .map_or(1, i32::from),
    }
}

fn take_one(slot: &mut Option<ItemStack>) {
    if let Some(stack) = slot {
        stack.count -= 1;
        if stack.count == 0 {
            *slot = None;
        }
    }
}

/// ItemSaddle.saddleEntity: an unsaddled pig takes it.
fn saddle(mob: &mut Entity, slot: &mut Option<ItemStack>) {
    let l = mob.living_mut();
    if l.species == crate::world_mobs::Species::Pig && l.flags & 1 == 0 {
        l.flags |= 1;
        take_one(slot);
    }
}

/// World.func_675_a: the share of points across the box, in steps of a little under half its
/// size, that see `at` with no block in the way.
fn exposure(terrain: &Terrain, at: DVec3, bb: BoundingBox) -> f32 {
    let size = bb.max - bb.min;
    let step = DVec3::ONE / (size * 2. + 1.);
    let (mut clear, mut total) = (0, 0);
    let mut x = 0_f32;
    while x <= 1. {
        let mut y = 0_f32;
        while y <= 1. {
            let mut z = 0_f32;
            while z <= 1. {
                let fraction = DVec3::new(x.into(), y.into(), z.into());
                let point = bb.min + size * fraction;
                if crate::targeting::trace(terrain, point, at, false).is_none() {
                    clear += 1;
                }
                total += 1;
                z = (f64::from(z) + step.z) as f32;
            }
            y = (f64::from(y) + step.y) as f32;
        }
        x = (f64::from(x) + step.x) as f32;
    }
    clear as f32 / total as f32
}

/// The order a Java HashSet of ChunkPosition gives back what was added in `cells`'s order, as
/// HashMap does from Java 8: by bucket of the spread hash, then by when each was added (bins
/// grown into trees are not modelled).
fn hash_set_order(cells: Vec<IVec3>) -> Vec<IVec3> {
    let mut capacity = 16_u32;
    while cells.len() as u32 > capacity / 4 * 3 {
        capacity *= 2;
    }
    let bucket = |p: &IVec3| {
        let h =
            p.x.wrapping_mul(8_976_890)
                .wrapping_add(p.y.wrapping_mul(981_131))
                .wrapping_add(p.z) as u32;
        (h ^ h >> 16) & (capacity - 1)
    };
    let mut cells = cells;
    cells.sort_by_key(bucket);
    cells
}

/// The container window open on tile entities (or the workbench), whose slots fill the top in
/// order.
struct Open {
    kind: u8,
    at: Vec<IVec3>,
    /// The tile entities it opened on.
    serials: Vec<u64>,
    /// The chest minecart it opened on instead.
    cart: Option<i32>,
}

/// BlockContainer: the blocks that may hold a tile entity (Chunk.setChunkBlockTileEntity).
fn container(id: u8) -> bool {
    matches!(
        id,
        block::DISPENSER
            | block::NOTE_BLOCK
            | block::PISTON_MOVING
            | block::SPAWNER
            | block::CHEST
            | block::FURNACE
            | block::FURNACE_LIT
            | block::SIGN
            | block::WALL_SIGN
            | block::JUKEBOX
    )
}

fn tile_key(p: IVec3) -> (i32, i32, i32) {
    (p.x, p.y, p.z)
}

fn chunk_of(p: IVec3) -> ChunkKey {
    (p.x.div_euclid(16), p.z.div_euclid(16))
}

fn simulated(centre: ChunkKey, key: ChunkKey) -> bool {
    (centre.0 - key.0).abs().max((centre.1 - key.1).abs()) <= WINDOW
}

/// `MathHelper.floor_float((int)posX) >> 4`: Minecraft truncates the player's position toward
/// zero before choosing the current chunk.
fn current_chunk(feet: DVec3) -> ChunkKey {
    ((feet.x as i32) >> 4, (feet.z as i32) >> 4)
}

fn clock() -> i64 {
    web_time::SystemTime::now()
        .duration_since(web_time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos() as i64)
}

impl LocalWorld {
    /// Minecraft.startWorld and changeWorld: open or create the level, find a new world's spawn,
    /// build the terrain around the player ("Building terrain", `progress` 0 to 100), and place
    /// a new player at the spawn.
    pub fn open(
        dir: &Path,
        name: &str,
        seed: &str,
        difficulty: u8,
        cancel: &AtomicBool,
    ) -> Result<Self> {
        Self::open_seeded(dir, name, seed, difficulty, cancel, clock())
    }

    /// `open` with the clock value that seeds World.rand and the other `new Random()`s, so
    /// a new world's spawn search, mobs and weather repeat exactly (the benchmark's world).
    pub fn open_seeded(
        dir: &Path,
        name: &str,
        seed: &str,
        difficulty: u8,
        cancel: &AtomicBool,
        clock: i64,
    ) -> Result<Self> {
        // SaveHandler.loadWorldInfo falls back to level.dat_old, so that isn't a new world.
        let new = !crate::fs::is_file(&dir.join("level.dat"))
            && !crate::fs::is_file(&dir.join("level.dat_old"));
        if new {
            world_save::create(dir, name, world_save::java_seed(seed))?;
        }
        let (save, files) = Save::open(dir)?.into_parts();
        let player = save.load_player()?;
        let dimension = player.as_ref().map_or(0, |p| p.dimension);
        let mut world = Self {
            time: save.time(),
            terrain: Terrain::empty(),
            extra: BTreeMap::new(),
            generator: Arc::new(generator(save.seed(), dimension)?),
            generating: generating::Generating::new(),
            settling: settling::Settling::new(),
            generated_here: (0, Duration::ZERO),
            saving: saving::Saving::new(files)?,
            autosave: None,
            unloading: BTreeMap::new(),
            prefetch: BTreeMap::new(),
            stream_origin: None,
            stream_wanted: BTreeSet::new(),
            stream_departures: Vec::new(),
            guest_centres: Vec::new(),
            stream_guests: Vec::new(),
            seats: BTreeMap::new(),
            acting: seats::HOST,
            swapped: 0,
            landing: None,
            travels: 0,
            listeners: Vec::new(),
            last_frame: None,
            ticking_on: None,
            last_tick: Duration::ZERO,
            frame_gap: Duration::from_millis(1),
            modified: BTreeSet::new(),
            occupied: BTreeSet::new(),
            saved_at: BTreeMap::new(),
            changed: BTreeSet::new(),
            edited: Default::default(),
            lights: light_queue::Queue::default(),
            ticks: Ticks::default(),
            empty: Chunk::new(),
            scratch: Arc::unwrap_or_clone(Chunk::new()),
            // World.rand is a new Random(), seeded from the clock, and so is updateLCG's start.
            random: JavaRandom::new(clock),
            lcg: JavaRandom::new(clock ^ 0x5DEE_CE66).long() as i32,
            cave: 0,
            weather: save.weather(),
            sky_subtracted: world_tick::sky_subtracted(save.time(), &save.weather()),
            difficulty,
            fancy: false,
            player: Save::new_player(DVec3::ZERO),
            spawn: IVec3::ZERO,
            centre: (0, 0),
            view: WINDOW,
            chunk_limit: WINDOW,
            finding_spawn: false,
            strikes: Vec::new(),
            bolts: Vec::new(),
            building: Vec::new(),
            entities: EntityMap::default(),
            touching: Vec::new(),
            loaded_areas: Vec::new(),
            boat_ids: None,
            next_entity: 2,
            gone: Vec::new(),
            statuses: Vec::new(),
            math: JavaRandom::new(clock ^ 0x2545_F491),
            player_random: JavaRandom::new(clock ^ 0x9E37_79B9),
            life: Life::default(),
            player_events: Vec::new(),
            tiles: BTreeMap::new(),
            mod_tiles: BTreeMap::new(),
            mod_ticks: false,
            mod_power: std::collections::BTreeSet::new(),
            captured: None,
            open: None,
            window_id: 0,
            block_random: JavaRandom::new(clock ^ 0x7F4A_7C15),
            notes: Vec::new(),
            piston_moves: Vec::new(),
            entity_seeds: JavaRandom::new(clock ^ 0x3C6E_F372),
            player_order: 0,
            serials: BTreeMap::new(),
            next_serial: 0,
            on_ground: true,
            must_close: false,
            sounds: Vec::new(),
            effects: Vec::new(),
            item_random: JavaRandom::new(clock ^ 0x1656_67B1),
            explosions: Vec::new(),
            particles: Vec::new(),
            push: DVec3::ZERO,
            falling: false,
            y_size: 0.,
            motion: DVec3::ZERO,
            knocked: None,
            username: String::new(),
            selected: 0,
            sneaking: false,
            ticking: None,
            bed: None,
            moved: None,
            messages: Vec::new(),
            mod_lines: Vec::new(),
            dispenser_random: JavaRandom::new(clock ^ 0x5BE0_CD19),
            shove: DVec3::ZERO,
            vehicle: None,
            flew_pig: false,
            riding_input: DVec3::ZERO,
            hook: None,
            hook_left: None,
            fish_caught: 0,
            in_portal: false,
            portal_time: (0., 0.),
            portal_cooldown: 0,
            travelling: false,
            softened: false,
            journey: None,
            mod_events: Vec::new(),
            dir: dir.to_owned(),
            cheats: commands::Cheats::default(),
            kept: None,
            creative: save.creative(),
            harms_creative: false,
            max_health: 20,
            save,
        };
        // World's constructor: the saved player's dimension picks the world that opens.
        world.player.dimension = dimension;
        world.terrain.lighting.dimension = dimension;
        if dimension != 0 {
            world.saving.set_dimension(dimension)?;
        }
        world.terrain.lighting.climate = Arc::new(crate::biome::Climate::new(world.save.seed()));
        if new {
            world.finding_spawn = true;
            let spawn = world.find_spawn()?;
            world.finding_spawn = false;
            world.save.set_spawn(spawn);
        }
        // The World constructor's first soundCounter.
        world.cave = world.random.int(12000) as i32;
        world.spawn = world.save.spawn();
        // A returning player may be thousands of chunks away from spawn.
        // Build where they'll actually arrive, before joining them to the world.
        let spawn = world.spawn;
        let arrival = player.as_ref().map_or(spawn.as_dvec3(), |p| p.feet);
        world.centre = current_chunk(arrival);
        world.build_terrain(arrival, cancel)?;
        // The EntityPlayer constructor: feet one block above the spawn point.
        let feet = spawn.as_dvec3() + DVec3::new(0.5, 1., 0.5);
        world.player = match player {
            Some(player) => player,
            None => world.new_player(feet),
        };
        (world.motion, world.on_ground) = (world.player.motion, world.player.on_ground);
        world.centre = current_chunk(world.player.feet);
        // EntityPlayer.readEntityFromNBT: a player saved asleep gets up beside the bed at posY.
        if world.player.sleeping {
            let bed = world.eyes().floor().as_ivec3();
            let (x, z) = chunk_of(bed);
            for (dx, dz) in (-1..=1).flat_map(|dx| (-1..=1).map(move |dz| (dx, dz))) {
                world.load((x + dx, z + dz))?;
            }
            world.bed = Some(bed);
            world.wake(true, false);
            world.centre = current_chunk(world.player.feet);
        }
        world.player_order = world.next_entity;
        // World.isNewWorld: saveWorldIndirectly.
        if new {
            world.save(true)?;
        }
        Ok(world)
    }

    /// Minecraft.func_6255_d, "Building terrain": the chunk under every 16th block within 128
    /// of `at`, draining the light after each.
    fn build_terrain(&mut self, at: DVec3, cancel: &AtomicBool) -> Result<()> {
        // Pipeline region reads and generation ahead of ordered decoration.
        // Keep both queues bounded even for a completely unexplored world.
        let key = build_key(at);
        for next in 0..BUILT {
            anyhow::ensure!(!cancel.load(Ordering::Relaxed), "World loading cancelled");
            let k = key(next);
            if !self.terrain.chunks.contains_key(&k) {
                self.prefetch_build(next, &key)?;
                if let Some(read) = self.prefetch.remove(&k) {
                    let saved = read.wait();
                    if matches!(saved, Ok(None)) {
                        self.generating.ask(&self.generator, k);
                        self.generating.wait_for(k);
                    }
                    self.install_chunk(k, saved);
                } else {
                    self.load(k)?;
                }
            }
            light_queue::drain(self);
        }
        Ok(())
    }

    /// A new EntityPlayerSP at `feet`: EntityPlayer.preparePlayerToSpawn raises it until
    /// clear, and PlayerControllerSP.flipPlayer turns it to face north.
    fn new_player(&self, feet: DVec3) -> PlayerData {
        let mut player = Save::new_player(feet);
        // Entity.preparePlayerToSpawn rises while posY, at the eyes, is above 0.
        while player.feet.y + f64::from(1.62_f32) > 0. && self.colliding(player.feet) {
            player.feet.y += 1.;
        }
        player.yaw = -180.;
        player
    }

    /// World.getFirstUncoveredBlock.
    fn first_uncovered(&mut self, x: i32, z: i32) -> Result<u8> {
        self.load(chunk_of(IVec3::new(x, 0, z)))?;
        let mut y = 63;
        while self.terrain.block(IVec3::new(x, y + 1, z)) != block::AIR {
            y += 1;
        }
        Ok(self.terrain.block(IVec3::new(x, y, z)))
    }

    /// World.getInitialSpawnLocation: a random walk from (0, 0) to the first column topped by
    /// sand. World.rand is unseeded here, so the spawn differs between new worlds of one seed.
    fn find_spawn(&mut self) -> Result<IVec3> {
        let step = |random: &mut JavaRandom| random.int(64) as i32 - random.int(64) as i32;
        let (mut x, mut z) = (0, 0);
        while self.first_uncovered(x, z)? != block::SAND {
            x += step(&mut self.random);
            z += step(&mut self.random);
        }
        Ok(IVec3::new(x, 64, z))
    }

    #[cfg(test)]
    fn first_uncovered_loaded(&self, x: i32, z: i32) -> u8 {
        let mut y = 63;
        while self.terrain.block(IVec3::new(x, y + 1, z)) != block::AIR {
            y += 1;
        }
        self.terrain.block(IVec3::new(x, y, z))
    }

    fn colliding(&self, feet: DVec3) -> bool {
        let body = crate::player::body(feet);
        let (min, max) = (body.min.floor().as_ivec3(), body.max.floor().as_ivec3());
        // World.getCollidingBoundingBoxes looks a block lower too, for fences.
        (min.x..=max.x).any(|x| {
            (min.y - 1..=max.y).any(|y| {
                (min.z..=max.z).any(|z| {
                    self.terrain
                        .collision(IVec3::new(x, y, z))
                        .any(|b| b.intersects(body))
                })
            })
        })
    }

    /// Runs block code on the world with World.rand.
    pub(crate) fn blocks<R>(&mut self, f: impl FnOnce(&mut Blocks<'_, Self>) -> R) -> R {
        let random = std::mem::replace(&mut self.random, JavaRandom::new(0));
        let mut blocks = Blocks::new(self, JavaRandom::new(0), random);
        let result = f(&mut blocks);
        self.random = blocks.world_random;
        result
    }

    /// World.setBlockAndMetadataWithNotify.
    fn set_block(&mut self, p: IVec3, id: u8, meta: u8) -> bool {
        if !(0..128).contains(&p.y) || !self.terrain.chunks.contains_key(&chunk_of(p)) {
            return false;
        }
        let before = self.terrain.block_state(p);
        self.blocks(|b| b.set_with_meta_notify(p, id, meta));
        self.terrain.block_state(p) != before
    }

    /// Builds the scene of lamps of `--benchmark-lights` about the player, at night.
    pub(crate) fn build_benchmark_lights(&mut self) -> usize {
        self.time = crate::benchmark::lights::TIME;
        let centre = self.player.feet.floor().as_ivec3();
        let scene = {
            let terrain = &self.terrain;
            crate::benchmark::lights::scene(centre, |x, z| {
                (1..127)
                    .rev()
                    .find(|&y| {
                        let id = terrain.block(IVec3::new(x, y, z));
                        id != block::AIR && !matches!(id, block::LEAVES | block::LOG)
                    })
                    .unwrap_or(63)
            })
        };
        let mut placed = 0;
        for (at, id, meta) in scene {
            placed += usize::from(self.set_block(at, id, meta) && self.terrain.block(at) == id);
        }
        placed
    }

    /// The chunks whose light is still being worked out.
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    pub(crate) fn unlit(&self) -> std::collections::HashSet<ChunkKey> {
        let mut unlit = self.lights.chunks();
        self.settling.unlit(&mut unlit);
        unlit
    }

    /// Grows the forest of `--benchmark-forest` about the player. Without `leaves` it is bare
    /// trunks, and the leaves the world came with are taken away too. Gives the blocks of the
    /// forest that stand.
    pub(crate) fn build_benchmark_forest(&mut self, leaves: bool) -> usize {
        let centre = self.player.feet.floor().as_ivec3();
        let scene = {
            let terrain = &self.terrain;
            crate::benchmark::forest::scene(centre, leaves, |x, z| {
                let block = |y| terrain.block(IVec3::new(x, y, z));
                let y = (1..127).rev().find(|&y| {
                    block::material::is_opaque_cube(block(y)) && block(y) != block::LOG
                        || matches!(block(y), 8..=11)
                })?;
                (!matches!(block(y), 8..=11)).then_some(y)
            })
        };
        if !leaves {
            let mut found = Vec::new();
            for (&(cx, cz), chunk) in &self.terrain.chunks {
                for (index, _) in
                    (chunk.block.iter().enumerate()).filter(|(_, id)| **id == block::LEAVES)
                {
                    let (x, z, y) = (index / 2048, index / 128 % 16, index % 128);
                    found.push(IVec3::new(cx * 16 + x as i32, y as i32, cz * 16 + z as i32));
                }
            }
            for at in found {
                self.set_block(at, block::AIR, 0);
            }
        }
        let mut placed = 0;
        for (at, id, meta) in scene {
            // Crowns grow round what stands already, as Beta's do.
            if id == block::LEAVES && block::material::is_opaque_cube(self.terrain.block(at)) {
                continue;
            }
            placed += usize::from(self.set_block(at, id, meta) && self.terrain.block(at) == id);
        }
        placed
    }

    /// Builds the rows of engines of `--benchmark-engines` about the player, telling the
    /// mods of what is theirs as of blocks a player put down. Gives the engines standing.
    pub(crate) fn build_benchmark_engines(&mut self, count: usize, idle: bool) -> usize {
        let feet = self.player.feet.floor().as_ivec3();
        let mut placed = 0;
        for (at, id, meta, told) in crate::benchmark::engines::scene(feet, count, idle) {
            self.set_block(at, id, meta);
            if !told || self.terrain.block(at) != id {
                continue;
            }
            placed += usize::from(id == crate::benchmark::engines::ENGINE);
            self.mod_events.push(crate::content::WorldEvent::Placed {
                at: at.to_array(),
                block: (id, meta),
                face: 1,
                item: crate::inventory::ItemStack {
                    id: u16::from(id),
                    count: 1,
                    damage: u16::from(meta),
                },
                yaw: 0.,
                pitch: 0.,
            });
        }
        placed
    }

    /// Whether the frames are coming fast enough for one to leave work to the next. Asked
    /// once a frame: it is told by how long ago it was last asked.
    pub(crate) fn frames_are_many(&mut self, now: Instant) -> bool {
        let last = self.last_frame.replace(now);
        let Some(last) = last else {
            return false;
        };
        let gap = now.saturating_duration_since(last);
        self.frame_gap = gap.max(Duration::from_micros(1));
        gap < MANY_FRAMES
    }

    /// Work in small batches so a run of expensive border strips also observes
    /// the time budget. Allow more than Beta's 499 boxes only during a backlog.
    /// At least one batch is done whatever the budget, so light never stands still.
    pub(crate) fn light(&mut self, budget: Duration) {
        let started = Instant::now();
        let mut remaining = 499usize;
        loop {
            let batch = if remaining > 0 { remaining.min(32) } else { 32 };
            if !light_queue::step(self, batch + 1) || started.elapsed() >= budget {
                break;
            }
            remaining = remaining.saturating_sub(batch);
            if remaining == 0 && self.lights.len() <= LIGHT_BACKLOG {
                break;
            }
        }
    }

    /// Minecraft.runTick: World.updateEntities, then World.tick for the weather, sky, time and
    /// autosave, and scheduled and random ticks.
    #[cfg(test)]
    pub(crate) fn tick(&mut self) -> Result<()> {
        self.tick_until(None).map(|_| ())
    }

    /// Goes on with the tick under way, or begins one, until it is `until`: a little later, for
    /// no step is cut short. True if some of it is left. A tick's own order is kept, cut
    /// where time runs out, for as many frames to share: nothing else may be done to the
    /// world until the last, or `finish_tick`.
    pub(crate) fn tick_until(&mut self, until: Option<Instant>) -> Result<bool> {
        let started = Instant::now();
        let now = self.pose();
        let (mut step, began, spent) = match self.ticking_on.take() {
            Some(under_way) => under_way,
            None => {
                self.gather();
                self.land_guests();
                let from = self.begin_entities();
                (Step::Entities(from), now, Duration::ZERO)
            }
        };
        // The player moves on with every frame; the rest of the tick finds them where its
        // beginning did.
        self.set_pose(began);
        let result = loop {
            match self.tick_step(step, until) {
                Ok(Some(next)) => step = next,
                Ok(None) => break Ok(None),
                Err(error) => break Err(error),
            }
            if until.is_some_and(|until| Instant::now() >= until) {
                break Ok(Some(step));
            }
        };
        // Unless it was the tick that moved them.
        let left = self.pose();
        if left == began {
            self.set_pose(now);
        }
        let spent = spent + started.elapsed();
        match result? {
            Some(step) => {
                self.ticking_on = Some((step, left, spent));
                Ok(true)
            }
            None => {
                self.last_tick = spent;
                Ok(false)
            }
        }
    }

    /// One step of a tick, or as much of it as there is time for, and the one after it.
    fn tick_step(&mut self, step: Step, until: Option<Instant>) -> Result<Option<Step>> {
        Ok(Some(match step {
            Step::Entities(from) => match self.update_some_entities(from, until) {
                Some(from) => Step::Entities(from),
                None => {
                    self.cheat_tick();
                    self.tick_tiles();
                    Step::World
                }
            },
            Step::World => {
                self.tick_world();
                Step::Scheduled(self.blocks(|b| b.due_ticks()))
            }
            Step::Scheduled(due) => match self.blocks(|b| b.run_some_ticks(due, until)) {
                Some(due) => Step::Scheduled(due),
                None => Step::Random(0),
            },
            Step::Random(from) => match self.tick_random(from, until) {
                Some(next) => Step::Random(next),
                None => {
                    self.tick_journeys()?;
                    return Ok(None);
                }
            },
        }))
    }

    /// Runs what is left of a tick under way.
    pub(crate) fn finish_tick(&mut self) -> Result<()> {
        if self.ticking_on.is_some() {
            self.tick_until(None)?;
        }
        Ok(())
    }

    /// Whether some of the entities have had this tick and others not.
    pub(crate) fn mid_entities(&self) -> bool {
        matches!(self.ticking_on, Some((Step::Entities(_), ..)))
    }

    /// Whether the frames are so far apart that each is to have its ticks whole.
    pub(crate) fn frames_are_few(&self) -> bool {
        self.frame_gap > FEW_FRAMES
    }

    /// The time between the last two frames.
    pub(crate) fn frame_gap(&self) -> Duration {
        self.frame_gap
    }

    /// How long a frame may give a tick, for one like the last to be done well before the
    /// next is due.
    pub(crate) fn tick_share(&self, many: bool) -> Duration {
        let within = |ms| {
            let frames = Duration::from_millis(ms).as_secs_f64() / self.frame_gap.as_secs_f64();
            self.last_tick.div_f64(frames.max(1.))
        };
        if many {
            within(25).max(Duration::from_micros(700))
        } else {
            within(40).max(Duration::from_millis(4))
        }
    }

    /// Whether a tick is under way.
    pub(crate) fn mid_tick(&self) -> bool {
        self.ticking_on.is_some()
    }

    /// What the client tells the world of the player each frame.
    fn pose(&self) -> Pose {
        let player = &self.player;
        Pose {
            feet: player.feet,
            look: (player.yaw, player.pitch),
            fall: (player.fall_distance, player.air),
            on_ground: self.on_ground,
            falling: self.falling,
            y_size: self.y_size,
            motion: self.motion,
        }
    }

    fn set_pose(&mut self, pose: Pose) {
        let player = &mut self.player;
        player.feet = pose.feet;
        (player.yaw, player.pitch) = pose.look;
        (player.fall_distance, player.air) = pose.fall;
        self.on_ground = pose.on_ground;
        self.falling = pose.falling;
        self.y_size = pose.y_size;
        self.motion = pose.motion;
    }

    /// World.tick as far as TickUpdates.
    fn tick_world(&mut self) {
        // World.updateWeather: the Nether has none.
        if self.has_weather() {
            self.weather.update(&mut self.random);
        }
        // World.isAllPlayersFullyAsleep: unless a monster comes for the sleeper, morning,
        // everyone up, and the rain stops.
        if self.everybody_asleep() && !(self.difficulty >= 1 && self.sleep_spawns()) {
            let time = self.time + 24000;
            self.time = time - time % 24000;
            let mut last = 0;
            while let Some(id) = self.next_present(last, |p| p.data.sleeping) {
                last = id;
                self.as_player(id, |w| w.wake(false, true));
            }
            self.weather.rain_time = 0;
            self.weather.raining = false;
            self.weather.thunder_time = 0;
            self.weather.thundering = false;
        }
        self.spawn_mobs();
        // WorldProviderHell.calculateCelestialAngle is always midnight.
        self.sky_subtracted = if self.in_nether() {
            11
        } else if self.has_weather() {
            world_tick::sky_subtracted(self.sky_time(), &self.weather)
        } else {
            world_tick::sky_subtracted(self.sky_time(), &Weather::default())
        };
        let time = self.time + 1;
        // SaveHandler and McRegionChunkLoader print a failed save and carry on.
        if time % 40 == 0
            && let Err(error) = self.save(false)
        {
            eprintln!("Autosave failed: {error:#}");
        }
        self.time = time;
        if self.mod_ticks {
            self.mod_events
                .push(crate::content::WorldEvent::WorldTick { time });
        }
    }

    /// World.updateBlocksAndPlayCaveSounds from the `from`th chunk on, until it is `until`,
    /// and the chunk to go on with, if any are left.
    fn tick_random(&mut self, from: usize, until: Option<Instant>) -> Option<usize> {
        let (centre, mut lcg) = (self.centre, self.lcg);
        // EntityLightningBolt sets fire only at difficulty Normal or Hard.
        let ignite = self.difficulty >= 2;
        let mut seeds = std::mem::replace(&mut self.entity_seeds, JavaRandom::new(0));
        let mut cave = self.cave;
        let guests = std::mem::take(&mut self.guest_centres);
        let mut listeners = std::mem::take(&mut self.listeners);
        listeners.clear();
        listeners.extend(self.present().map(|p| p.eyes()));
        let (bolts, next) = self.blocks(|b| {
            b.random_ticks(
                (centre, &guests),
                &mut lcg,
                ignite,
                &mut seeds,
                &mut cave,
                &listeners,
                from,
                until,
            )
        });
        self.guest_centres = guests;
        self.listeners = listeners;
        self.cave = cave;
        self.entity_seeds = seeds;
        self.lcg = lcg;
        self.strikes.extend(bolts.iter().map(|b| (b.at, b.seed)));
        self.bolts.extend(bolts);
        next
    }

    /// The journeys to other dimensions a tick ends with.
    fn tick_journeys(&mut self) -> Result<()> {
        if std::mem::take(&mut self.travelling) {
            self.leave()?;
            let title = if self.in_nether() {
                "Entering the Nether"
            } else {
                "Leaving the Nether"
            };
            let centre = self.player.feet;
            self.building.push(Building {
                next: 0,
                title,
                centre,
                arrive: Arrival::Portal,
            });
        }
        // Out of the bottom of a dimension that has another under it.
        if self.journey.is_none()
            && self.player.health > 0
            && self.player.feet.y < -2.
            && let Some(dimension) = crate::content::dimension(self.player.dimension)
            && let Some((to, height)) = dimension.below
        {
            self.journey = Some(Journey {
                to,
                x: None,
                y: Some(height),
                z: None,
            });
        }
        if let Some(journey) = self.journey.take() {
            self.go(journey)?;
        }
        Ok(())
    }

    /// Sets the player on their way to another dimension, as a mod asked: the old world is
    /// saved and left, and the new one built about where they arrive, behind a loading
    /// screen. Nothing happens for a dimension there is not, or the one they are in.
    fn go(&mut self, journey: Journey) -> Result<()> {
        let from = self.player.dimension;
        // Within the dimension they are in, the player is only set down somewhere else.
        if journey.to == from {
            if journey.x.is_some() || journey.y.is_some() || journey.z.is_some() {
                let feet = &mut self.player.feet;
                feet.x = journey.x.unwrap_or(feet.x);
                feet.y = journey.y.unwrap_or(feet.y);
                feet.z = journey.z.unwrap_or(feet.z);
                self.knocked = Some(DVec3::ZERO);
                self.moved = Some(self.player.feet);
                self.softened = true;
            }
            return Ok(());
        }
        if Generator::of(self.save.seed(), journey.to).is_none() {
            return Ok(());
        }
        let name = |dimension: i8| match dimension {
            0 => None,
            -1 => Some("the Nether".to_owned()),
            other => crate::content::dimension(other)
                .map(|dimension| dimension.name.clone())
                .filter(|name| !name.is_empty())
                .or_else(|| Some(format!("dimension {other}"))),
        };
        let shown = match (name(journey.to), name(from)) {
            (Some(to), _) => title(format!("Entering {to}")),
            (None, Some(from)) => title(format!("Leaving {from}")),
            (None, None) => "Loading level",
        };
        let mut feet = self.player.feet;
        feet.x = journey.x.unwrap_or(feet.x);
        feet.z = journey.z.unwrap_or(feet.z);
        feet.y = journey.y.unwrap_or(127.);
        self.leave_to(journey.to, feet)?;
        self.building.push(Building {
            next: 0,
            title: shown,
            centre: feet,
            arrive: if journey.y.is_some() {
                Arrival::Stay
            } else {
                Arrival::Land
            },
        });
        Ok(())
    }

    /// Has the mods hear of something the player whose turn it is did.
    pub(super) fn tell_mods(&mut self, event: crate::content::WorldEvent) {
        self.mod_events.push(if self.acting == seats::HOST {
            event
        } else {
            crate::content::WorldEvent::ByGuest {
                guest: self.acting,
                event: Box::new(event),
            }
        });
    }

    /// Does what a mod asked of the world (`crate::content::WorldOrder`).
    pub(crate) fn order(&mut self, order: crate::content::WorldOrder, inventory: &mut Inventory) {
        use crate::content::WorldOrder;
        match order {
            WorldOrder::SetBlock { at, block } => {
                self.set_block(IVec3::from_array(at), block.0, block.1);
            }
            WorldOrder::Fill { from, to, block } => {
                for x in from[0]..=to[0] {
                    for y in from[1].max(0)..=to[1].min(127) {
                        for z in from[2]..=to[2] {
                            self.set_block(IVec3::new(x, y, z), block.0, block.1);
                        }
                    }
                }
            }
            // Only the host's journeys take everybody along.
            WorldOrder::Travel { .. } if self.acting != seats::HOST => {}
            WorldOrder::Travel { to, x, y, z } => {
                self.journey = Some(Journey { to, x, y, z });
            }
            WorldOrder::Drop {
                at,
                stack,
                motion,
                delay,
            } => {
                use block_update::Level;
                self.spawn_item(
                    DVec3::from_array(at),
                    stack,
                    motion.map(DVec3::from_array),
                    delay,
                );
            }
            WorldOrder::Give(mut stack) => {
                let mut slots = inventory.slots;
                if !give(&mut slots, &mut stack) && stack.count > 0 {
                    use block_update::Level;
                    self.spawn_item(self.player.feet + DVec3::Y, stack, None, 10);
                }
                inventory.set_player_slots(slots);
            }
            WorldOrder::Grow { at, tree, soil } => {
                let at = IVec3::from_array(at);
                // A sapling gives way to its tree, and stays if the tree has no room.
                if (1..127).contains(&at.y) && self.terrain.chunks.contains_key(&chunk_of(at)) {
                    let before = self.terrain.block_state(at);
                    self.blocks(|b| {
                        b.set(at, block::AIR);
                        if !b.grow(tree, at, soil) {
                            b.set_with_meta(at, before.0, before.1);
                        }
                    });
                }
            }
            WorldOrder::Launch(velocity) => {
                self.knocked = Some(DVec3::from_array(velocity));
                self.softened = true;
            }
            WorldOrder::SetSlot { slot, stack } => {
                if (5..45).contains(&slot) {
                    let mut slots = inventory.slots;
                    slots[usize::from(slot)] = stack;
                    inventory.set_player_slots(slots);
                }
            }
            WorldOrder::SetTile { at, owner, data } => self.set_mod_tile(at, owner, data),
            WorldOrder::SetLook { at, owner, look } => self.set_mod_look(at, owner, look),
            WorldOrder::ReplayTiles { owner } => {
                let told = (self.mod_tiles.iter())
                    .filter(|(_, tile)| tile.owner == owner)
                    .map(
                        |(&(x, y, z), tile)| crate::content::WorldEvent::TileLoaded {
                            at: [x, y, z],
                            owner: tile.owner.clone(),
                            block: self.terrain.block_state(IVec3::new(x, y, z)),
                            data: tile.data.clone(),
                        },
                    )
                    .collect::<Vec<_>>();
                self.mod_events.extend(told);
            }
        }
    }

    /// WorldProvider.isHellWorld.
    pub(crate) fn in_nether(&self) -> bool {
        self.player.dimension == -1
    }

    /// Whether it rains and storms here: not in the Nether, nor where a mod's dimension
    /// has no weather.
    pub(crate) fn has_weather(&self) -> bool {
        match self.player.dimension {
            -1 => false,
            0 => true,
            other => crate::content::dimension(other).is_none_or(|dimension| dimension.weather),
        }
    }

    /// The time the sky shows: the world's, or the hour a mod's dimension always has.
    pub(crate) fn sky_time(&self) -> i64 {
        crate::content::dimension(self.player.dimension)
            .and_then(|dimension| dimension.time)
            .unwrap_or(self.time)
    }

    /// Release 1.6.4's game mode, Survival or Creative, kept in level.dat as `GameType`.
    pub(crate) fn set_creative(&mut self, creative: bool) {
        self.creative = creative;
        self.save.set_creative(creative);
    }

    /// Minecraft.func_6255_d a step at a time: builds the chunks around the player for up to
    /// `budget`, in the same order, then the Teleporter places the player.
    pub(crate) fn build_some(&mut self, budget: Duration) -> Result<()> {
        let Some(&Building {
            mut next,
            centre,
            arrive,
            ..
        }) = self.building.first()
        else {
            return Ok(());
        };
        let start = Instant::now();
        let key = build_key(centre);
        self.prefetch_build(next, &key)?;
        while next < BUILT && start.elapsed() < budget {
            let k = key(next);
            if !self.install_prefetched(k) {
                break;
            }
            light_queue::drain(self);
            next += 1;
        }
        if next < BUILT {
            self.building[0].next = next;
        } else {
            self.building.remove(0);
            match arrive {
                Arrival::Stay => {
                    self.knocked = Some(DVec3::ZERO);
                    self.moved = Some(self.player.feet);
                    self.arrive(false);
                }
                Arrival::Portal => self.arrive(true),
                Arrival::Land => {
                    self.land();
                    self.arrive(false);
                }
            }
            if self.building.is_empty() {
                self.mod_events.push(crate::content::WorldEvent::Arrived {
                    dimension: self.player.dimension,
                    at: self.player.feet.to_array(),
                });
            }
        }
        Ok(())
    }

    /// The loading screen while the terrain is built: its title and LoadingScreenRenderer's
    /// percentage.
    pub(crate) fn building(&self) -> Option<(&'static str, u8)> {
        self.building
            .first()
            .map(|b| (b.title, (b.next * 100 / BUILT) as u8))
    }

    /// Minecraft.usePortal and changeWorld up to the new world: off any mount, an eighth or
    /// eight times as far out, the old world saved and dropped, and the new one's generator.
    fn leave(&mut self) -> Result<()> {
        let to = if self.in_nether() { 0 } else { -1 };
        let scale = if to == -1 { 1. / 8. } else { 8. };
        let mut feet = self.player.feet;
        feet.x *= scale;
        feet.z *= scale;
        self.leave_to(to, feet)
    }

    /// Minecraft.changeWorld for any dimension: the player is put at `feet` in it, the old
    /// world saved and dropped, and the new one's generator made.
    fn leave_to(&mut self, to: i8, feet: DVec3) -> Result<()> {
        let made = generator(self.save.seed(), to)?;
        // World.setEntityDead: off its mount.
        if let Some(v) = self.vehicle.take()
            && let Some(mount) = self.entities.get_mut(&v)
        {
            mount.rider = None;
        }
        self.guests_leave(to);
        self.player.feet = feet;
        self.player.dimension = to;
        // Minecraft.changeWorld: the old world is saved and left.
        self.save(true)?;
        let keys: Vec<ChunkKey> = self.terrain.chunks.keys().copied().collect();
        for key in keys {
            self.terrain.unload_signs(key);
            self.changed.insert(key);
        }
        self.terrain.chunks.clear();
        self.loaded_areas.clear();
        self.terrain.pistons.clear();
        self.terrain.spawners.clear();
        self.gone.extend(self.entities.keys().map(|&id| (id, None)));
        self.entities.clear();
        self.bolts.clear();
        self.tiles.clear();
        self.mod_power.clear();
        for (at, tile) in std::mem::take(&mut self.mod_tiles) {
            self.mod_events
                .push(crate::content::WorldEvent::TileUnloaded {
                    at: [at.0, at.1, at.2],
                    owner: tile.owner,
                });
        }
        self.serials.clear();
        self.extra.clear();
        self.modified.clear();
        self.occupied.clear();
        self.saved_at.clear();
        self.lights = light_queue::Queue::default();
        self.ticks = Ticks::default();
        self.saving.set_dimension(to)?;
        self.prefetch.clear();
        self.settling.clear();
        self.stream_origin = None;
        self.generator = Arc::new(made);
        self.terrain.lighting.dimension = to;
        self.gather();
        Ok(())
    }

    /// The end of Minecraft.usePortal, the terrain built: the Teleporter puts a living player
    /// in the nearest portal, or a new one.
    /// Stands the player on the top of the land at their column, or on the nearest land
    /// there is in the terrain just built where there is none under them: islands leave
    /// wide gaps.
    fn land(&mut self) {
        /// The terrain is built 8 chunks out from the player's.
        const REACH: i32 = 120;
        let from = self.player.feet.floor().as_ivec3();
        let solid: [bool; 256] = std::array::from_fn(|id| {
            crate::registry::block(id as u8).is_some_and(|block| block.solid)
        });
        let mut best: Option<(i32, IVec3)> = None;
        for dx in -REACH..=REACH {
            for dz in -REACH..=REACH {
                let far = dx * dx + dz * dz;
                if best.is_some_and(|(nearest, _)| nearest <= far) {
                    continue;
                }
                let (x, z) = (from.x + dx, from.z + dz);
                let Some(chunk) = self.terrain.chunks.get(&(x >> 4, z >> 4)) else {
                    continue;
                };
                // The highest block to stand on with room for the player over it.
                let column = chunk.column(x, z);
                let top = (1..126).rev().find(|&y| {
                    solid[usize::from(column[y])] && column[y + 1] == 0 && column[y + 2] == 0
                });
                if let Some(y) = top {
                    best = Some((far, IVec3::new(x, y as i32 + 1, z)));
                }
            }
        }
        if let Some((_, at)) = best {
            self.player.feet = at.as_dvec3() + DVec3::new(0.5, 0., 0.5);
        }
        self.knocked = Some(DVec3::ZERO);
        self.moved = Some(self.player.feet);
    }

    fn arrive(&mut self, alive: bool) {
        if alive {
            // Minecraft.usePortal calls setLocationAndAngles twice, and each adds yOffset to
            // posY, so the Teleporter measures from 3.24 above the eyes.
            let eyes = self.eyes() + DVec3::Y * (f64::from(1.62_f32) * 2.);
            let mut random = JavaRandom::new(clock());
            let mut spot = self.blocks(|b| b.find_portal(eyes));
            if spot.is_none() {
                self.blocks(|b| b.make_portal(eyes, &mut random));
                spot = self.blocks(|b| b.find_portal(eyes));
            }
            if let Some(feet) = spot {
                self.player.feet = feet;
                self.player.pitch = 0.;
            }
            self.knocked = Some(DVec3::ZERO);
            self.moved = Some(self.player.feet);
        }
        self.centre = current_chunk(self.player.feet);
        self.player_order = self.next_entity;
    }

    pub(crate) fn seed(&self) -> i64 {
        self.save.seed()
    }

    /// TileEntitySign text from the sign editor.
    pub(crate) fn sign(&mut self, pos: IVec3, lines: [String; 4]) {
        if matches!(self.terrain.block(pos), block::SIGN | block::WALL_SIGN) {
            self.terrain.update_sign(pos, lines);
            self.modified.insert(chunk_of(pos));
        }
    }
}

/// InventoryPlayer.addItemStackToInventory over window-0 slots: a damaged item takes the first
/// empty slot; anything else tops up matching stacks, then fills empty slots, hotbar first.
/// Returns whether all of it went in, as Java's last pass reports.
pub(crate) fn give(slots: &mut [Option<ItemStack>; 45], stack: &mut ItemStack) -> bool {
    if stack.count == 0 {
        return false;
    }
    let slot = |i: usize| if i < 9 { 36 + i } else { i };
    let empty = |slots: &[Option<ItemStack>; 45]| (0..36).find(|&i| slots[slot(i)].is_none());
    if crate::registry::max_damage(stack.id) > 0 && stack.damage > 0 {
        if let Some(i) = empty(slots) {
            slots[slot(i)] = Some(*stack);
            stack.count = 0;
        }
        return stack.count == 0;
    }
    loop {
        let before = stack.count;
        let max = crate::registry::max_stack(stack.id).min(64);
        let joins = (0..36).find(|&i| {
            slots[slot(i)].is_some_and(|s| {
                crate::item_names::same_kind(s, *stack)
                    && max > 1
                    && !(crate::registry::max_damage(s.id) > 0 && s.damage > 0)
                    && s.count < max
            })
        });
        if let Some(i) = joins.or_else(|| empty(slots)) {
            let s = slots[slot(i)].get_or_insert(ItemStack { count: 0, ..*stack });
            let n = stack.count.min(max.saturating_sub(s.count));
            s.count += n;
            stack.count -= n;
        }
        if stack.count == 0 || stack.count == before {
            break;
        }
    }
    stack.count == 0
}

mod chunks;
mod clicks;
mod commands;
pub(crate) use commands::{Cheats, Class, Npcs};
mod entity_map;
pub(crate) use entity_map::EntityMap;
#[cfg(not(target_arch = "wasm32"))]
pub(crate) use live::Live;
mod entity_ticks;
mod fishing;
mod generating;
mod level;
mod life;
mod live;
mod minecarts;
mod projectiles;
mod saving;
mod seats;
#[cfg_attr(
    any(not(test), target_arch = "wasm32"),
    allow(unused_imports, reason = "the host server's, and the browser has none")
)]
pub(crate) use seats::{GUEST_VIEW, HOST, Someone};
mod settling;
mod spawning;
#[cfg(test)]
mod test_world;
mod tiles;
mod vehicles;

#[cfg(test)]
pub(crate) mod tests;
