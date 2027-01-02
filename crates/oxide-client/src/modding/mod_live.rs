//! The singleplayer world itself, for the mods to read and change while the game's turn runs
//! them: the events, the ticks and the timers of `ModHost::update`. What the functions that
//! use it do is done at once, so a mod moving items into a chest knows at once whether they
//! went in. Outside that turn (while a frame is drawn, on a server, in no world) there is no
//! world here, and those functions do nothing.
//!
//! The mods run on the game's thread alone, so the world is lent through a thread-local for
//! the length of the turn (`lend`), and taken back however the turn ends.

use std::{cell::Cell, ptr::NonNull};

use glam::{DVec3, IVec3};

use crate::{content::WorldOrder, inventory::ItemStack};

/// A container of the game's own in the world: its kind and its slots.
#[derive(Clone, Debug, PartialEq)]
pub struct Container {
    /// `chest`, `furnace` or `dispenser`.
    pub kind: &'static str,
    pub slots: Vec<Option<ItemStack>>,
}

/// An item lying in the world, or an arrow stuck in it that a player may pick up.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LooseItem {
    pub id: i32,
    pub position: [f64; 3],
    pub motion: [f64; 3],
    pub stack: ItemStack,
    /// Ticks until a player can pick it up (EntityItem.delayBeforeCanPickup); 0 for arrows.
    pub delay: i32,
    /// Ticks it has lain (EntityItem.age).
    pub age: i32,
    pub arrow: bool,
}

/// A guest in the player's world, for the mods to read in the player's place while they are
/// told of something the guest did. One who has left since carries nothing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Actor {
    pub position: [f64; 3],
    pub yaw: f32,
    pub pitch: f32,
    pub health: i16,
    pub dimension: i8,
    pub on_ground: bool,
    pub sneaking: bool,
    /// As `InventoryView` has them.
    pub slots: [Option<ItemStack>; 45],
    pub selected: u8,
}

impl Default for Actor {
    fn default() -> Self {
        Self {
            position: [0.; 3],
            yaw: 0.,
            pitch: 0.,
            health: 0,
            dimension: 0,
            on_ground: false,
            sneaking: false,
            slots: [None; 45],
            selected: 0,
        }
    }
}

/// A creature in the world as a mod reads it: one of a mod's own, or one of Beta's.
#[derive(Clone, Debug, PartialEq)]
pub struct Creature {
    pub id: i32,
    /// A mod's creature's name (`aether:moa`), or Beta's (`Pig`).
    pub name: String,
    /// Whether a mod added its kind.
    pub modded: bool,
    pub position: [f64; 3],
    pub motion: [f64; 3],
    pub yaw: f32,
    pub pitch: f32,
    pub size: (f32, f32),
    pub health: i32,
    /// EntityLiving.hurtTime and deathTime.
    pub hurt: i32,
    pub dying: i32,
    pub on_ground: bool,
    pub in_water: bool,
    /// It walked into something on its last move.
    pub collided: bool,
    pub fire: i32,
    /// Entity.ticksExisted.
    pub ticks: i32,
    pub fall: f32,
    /// What it is after: the player (0) or an entity.
    pub target: Option<i32>,
    /// Who rides it, the player (0) or an entity, and what it rides.
    pub rider: Option<i32>,
    pub riding: Option<i32>,
    pub flags: u8,
    pub data: Option<std::sync::Arc<serde_json::Value>>,
    pub shown: [f32; 8],
    pub has_path: bool,
    pub steering: (f32, f32, bool),
}

/// What a mod changes of a creature: only what is given.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CreatureChange {
    pub position: Option<[f64; 3]>,
    pub motion: Option<[f64; 3]>,
    pub yaw: Option<f32>,
    pub pitch: Option<f32>,
    pub health: Option<i32>,
    pub strafe: Option<f32>,
    pub forward: Option<f32>,
    pub jump: Option<bool>,
    /// The player (0), an entity, or nobody (`Some(None)`).
    pub target: Option<Option<i32>>,
    pub data: Option<Option<serde_json::Value>>,
    pub shown: Vec<(usize, f32)>,
    pub fire: Option<i32>,
    pub fall: Option<f32>,
    pub size: Option<(f32, f32)>,
    pub persistent: Option<bool>,
    pub flags: Option<u8>,
    /// A place to walk to by the game's own path finding, or nowhere.
    pub path: Option<Option<[f64; 3]>>,
    /// Whether the game thinks for it as its kind's mind says, or leaves it to its mod.
    pub think: Option<bool>,
}

/// What a mod may do with the singleplayer world at once.
pub trait LiveWorld {
    /// Adds a creature to the world: one of a mod's kinds, or one of Beta's by its name.
    fn spawn_creature(
        &mut self,
        name: &str,
        at: DVec3,
        yaw: f32,
        data: Option<serde_json::Value>,
    ) -> Option<i32> {
        let _ = (name, at, yaw, data);
        None
    }
    /// The creatures of one mod's kinds (`owner`), or every creature, alive and within a box
    /// if one is given.
    fn creatures(&mut self, owner: Option<&str>, within: Option<(DVec3, DVec3)>) -> Vec<Creature> {
        let _ = (owner, within);
        Vec::new()
    }
    fn creature(&mut self, id: i32) -> Option<Creature> {
        let _ = id;
        None
    }
    fn change_creature(&mut self, id: i32, change: CreatureChange) -> bool {
        let _ = (id, change);
        false
    }
    /// Takes a creature out of the world, leaving nothing.
    fn remove_creature(&mut self, id: i32) -> bool {
        let _ = id;
        false
    }
    /// Hurts a creature as a hit from a place does, by the player or by nothing.
    fn hurt_creature(&mut self, id: i32, amount: i32, from: Option<DVec3>, player: bool) -> bool {
        let _ = (id, amount, from, player);
        false
    }
    /// Hurts the player as a hit from a place does, by an entity or by nothing; `armor`
    /// says whether their armour takes its share.
    fn hurt_player(&mut self, amount: i32, from: Option<DVec3>, by: Option<i32>) -> bool {
        let _ = (amount, from, by);
        false
    }
    fn heal_player(&mut self, amount: i32) -> bool {
        let _ = amount;
        false
    }
    /// The most health the player may have, in half hearts.
    fn set_max_health(&mut self, health: i32) -> bool {
        let _ = health;
        false
    }
    /// Sets the player on a creature's back, or down from what they ride (`None`).
    fn mount(&mut self, id: Option<i32>) -> bool {
        let _ = id;
        false
    }
    /// What the player rides.
    fn mounted(&self) -> Option<i32> {
        None
    }
    /// World.createExplosion.
    fn explode(&mut self, at: DVec3, size: f32, flaming: bool) -> bool {
        let _ = (at, size, flaming);
        false
    }
    /// A lightning bolt at a place.
    fn strike(&mut self, at: IVec3) -> bool {
        let _ = at;
        false
    }
    /// The block at a place and its metadata; `None` where no chunk is loaded.
    fn block(&self, at: IVec3) -> Option<(u8, u8)>;
    /// A chest, furnace or dispenser at a place, with what it holds.
    fn container(&mut self, at: IVec3) -> Option<Container>;
    /// Puts a stack in one of a container's slots, or empties it. False where there is no
    /// such container or slot.
    fn set_slot(&mut self, at: IVec3, slot: usize, stack: Option<ItemStack>) -> bool;
    /// World.isBlockIndirectlyGettingPowered and World.isBlockGettingPowered at a place.
    fn powered(&mut self, at: IVec3) -> Option<(bool, bool)>;
    /// Has a mod's block that gives power (`redstone`) give it to every side, or not.
    fn set_power(&mut self, at: IVec3, on: bool) -> bool;
    /// Breaks a block as if dug by hand, with or without its sound and pieces, and returns
    /// what it would have dropped. `None` where nothing was broken.
    fn harvest(&mut self, at: IVec3, effects: bool) -> Option<Vec<ItemStack>>;
    /// The loose items whose middle is within a box.
    fn loose_items(&mut self, min: DVec3, max: DVec3) -> Vec<LooseItem>;
    /// Takes a loose item out of the world, returning what it was.
    fn take(&mut self, entity: i32) -> Option<ItemStack>;
    /// Does what a mod asks of the world (`WorldOrder`) now.
    fn order(&mut self, order: WorldOrder);
    /// Has the orders that follow be about this guest, or the player again (`None`).
    fn act_as(&mut self, guest: Option<i32>) -> Option<Actor>;
    /// Puts a line in the chat of the guest it is about.
    fn tell(&mut self, line: String);
}

thread_local! {
    static LENT: Cell<Option<NonNull<dyn LiveWorld>>> = const { Cell::new(None) };
}

/// Takes the world back when the turn ends, however it ends.
pub struct Lent<'a>(
    Option<NonNull<dyn LiveWorld>>,
    std::marker::PhantomData<&'a mut ()>,
);

impl Drop for Lent<'_> {
    fn drop(&mut self) {
        LENT.with(|lent| lent.set(self.0));
    }
}

/// Lends the world to the mods until what is returned is dropped.
pub fn lend<'a>(world: &'a mut (dyn LiveWorld + 'a)) -> Lent<'a> {
    let pointer = NonNull::from(world);
    // SAFETY: the pointer is only used while `Lent` lives, and `Lent` cannot outlive the
    // borrow it was made from in any caller that keeps it in a scope, which all do; it is
    // erased to 'static only to be kept in the thread-local.
    let pointer: NonNull<dyn LiveWorld> = unsafe { std::mem::transmute(pointer) };
    Lent(
        LENT.with(|lent| lent.replace(Some(pointer))),
        std::marker::PhantomData,
    )
}

/// Runs `f` with the world, if it is lent: `None` otherwise. While `f` runs the world is not
/// lent again, so a call from within finds none.
pub fn with<R>(f: impl FnOnce(&mut dyn LiveWorld) -> R) -> Option<R> {
    let pointer = LENT.with(|lent| lent.take())?;
    struct Back(NonNull<dyn LiveWorld>);
    impl Drop for Back {
        fn drop(&mut self) {
            LENT.with(|lent| lent.set(Some(self.0)));
        }
    }
    let back = Back(pointer);
    // SAFETY: lent by `lend`, whose borrow outlives this call; taken out of the
    // thread-local for the call, so no other reference to it is made meanwhile.
    let world = unsafe { &mut *back.0.as_ptr() };
    Some(f(world))
}

/// Whether the world is lent now.
pub fn lent() -> bool {
    LENT.with(|lent| {
        let pointer = lent.get();
        pointer.is_some()
    })
}
