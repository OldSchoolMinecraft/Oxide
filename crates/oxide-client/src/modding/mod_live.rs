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

/// What a mod may do with the singleplayer world at once.
pub trait LiveWorld {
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
