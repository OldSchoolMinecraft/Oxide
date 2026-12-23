//! Beta redstone: which blocks give power and to which side, wire carrying it, torches
//! inverting it, repeaters delaying it, pressure plates, and the doors, trapdoors, TNT and note
//! blocks and dispensers that answer to it. Pistons are in `world_pistons`.
use crate::{
    block,
    block_update::{Blocks, Level, SIDES},
    geometry::BoundingBox,
};
use glam::{DVec3, IVec3};

/// World.isBlockGettingPowered's order: each neighbour with the side it is asked about.
const AROUND: [(IVec3, u8); 6] = [
    (IVec3::NEG_Y, 0),
    (IVec3::Y, 1),
    (IVec3::NEG_Z, 2),
    (IVec3::Z, 3),
    (IVec3::NEG_X, 4),
    (IVec3::X, 5),
];

/// BlockRedstoneRepeater: the delay setting, in redstone ticks.
const DELAYS: [i64; 4] = [1, 2, 3, 4];

/// A repeater's input, and the side it powers, by facing (metadata & 3).
fn repeater_back(meta: u8) -> (IVec3, u8) {
    [
        (IVec3::Z, 3),
        (IVec3::NEG_X, 4),
        (IVec3::NEG_Z, 2),
        (IVec3::X, 5),
    ][usize::from(meta & 3)]
}

/// BlockRedstoneTorch.isPoweringTo for a lit torch: every side but the block it hangs on.
fn torch_powering(meta: u8, side: u8) -> bool {
    !matches!((meta, side), (5, 1) | (3, 3) | (4, 2) | (1, 5) | (2, 4))
}

/// BlockLever and BlockButton.isIndirectlyPoweringTo: only into the block they are fixed to.
fn into_support(attached: u8, side: u8, lever: bool) -> bool {
    matches!((attached, side), (5, 1) | (4, 2) | (3, 3) | (2, 4) | (1, 5))
        || lever && attached == 6 && side == 1
}

impl<L: Level> Blocks<'_, L> {
    /// Block.canProvidePower. Wire stops while it measures its own input.
    pub(crate) fn can_provide_power(&self, id: u8) -> bool {
        match id {
            block::REDSTONE => !self.wires_off,
            block::REDSTONE_TORCH
            | block::REDSTONE_TORCH_LIT
            | block::LEVER
            | block::BUTTON
            | block::STONE_PRESSURE_PLATE
            | block::WOOD_PRESSURE_PLATE
            | block::DETECTOR_RAIL => true,
            _ => crate::content::kind(id).is_some_and(|kind| kind.redstone),
        }
    }

    /// Block.isPoweringTo: weak power, into the block on `side`.
    fn weak(&mut self, p: IVec3, side: u8) -> bool {
        let (id, meta) = (self.id(p), self.meta(p));
        match id {
            block::REDSTONE => self.wire_powering(p, side),
            block::REDSTONE_TORCH_LIT => torch_powering(meta, side),
            block::REPEATER_LIT => repeater_back(meta).1 == side,
            block::LEVER | block::BUTTON | block::DETECTOR_RAIL => meta & 8 != 0,
            block::STONE_PRESSURE_PLATE | block::WOOD_PRESSURE_PLATE => meta > 0,
            _ => self.level.mod_power(p),
        }
    }

    /// Block.isIndirectlyPoweringTo: strong power, which also goes through the block on `side`.
    fn strong(&mut self, p: IVec3, side: u8) -> bool {
        let (id, meta) = (self.id(p), self.meta(p));
        match id {
            block::REDSTONE => self.wire_powering(p, side),
            block::REDSTONE_TORCH_LIT => side == 0 && torch_powering(meta, side),
            block::REPEATER_LIT => repeater_back(meta).1 == side,
            block::LEVER => meta & 8 != 0 && into_support(meta & 7, side, true),
            block::BUTTON => meta & 8 != 0 && into_support(meta & 7, side, false),
            block::STONE_PRESSURE_PLATE | block::WOOD_PRESSURE_PLATE => meta != 0 && side == 1,
            block::DETECTOR_RAIL => meta & 8 != 0 && side == 1,
            _ => self.level.mod_power(p),
        }
    }

    /// World.isBlockGettingPowered: strong power from a neighbour.
    pub(crate) fn getting_powered(&mut self, p: IVec3) -> bool {
        AROUND.iter().any(|&(o, side)| self.strong(p + o, side))
    }

    /// World.isBlockIndirectlyProvidingPowerTo: a normal cube passes on strong power it gets,
    /// anything else gives its weak power.
    pub(crate) fn indirect_provides(&mut self, p: IVec3, side: u8) -> bool {
        if self.normal(p) {
            self.getting_powered(p)
        } else {
            self.weak(p, side)
        }
    }

    /// World.isBlockIndirectlyGettingPowered.
    pub(crate) fn indirectly_powered(&mut self, p: IVec3) -> bool {
        AROUND
            .iter()
            .any(|&(o, side)| self.indirect_provides(p + o, side))
    }

    /// World.notifyBlocksOfNeighborChange around each of six neighbours, in the order redstone
    /// torches use.
    pub(crate) fn notify_torch_around(&mut self, p: IVec3, id: u8) {
        for o in [
            IVec3::NEG_Y,
            IVec3::Y,
            IVec3::NEG_X,
            IVec3::X,
            IVec3::NEG_Z,
            IVec3::Z,
        ] {
            self.notify_neighbours(p + o, id);
        }
    }

    // Wire.

    fn wire_strength(&mut self, p: IVec3, strength: i32) -> i32 {
        if self.id(p) == block::REDSTONE {
            strength.max(i32::from(self.meta(p)))
        } else {
            strength
        }
    }

    /// BlockRedstoneWire.updateAndPropagateCurrentStrength: work out the strengths, then
    /// notify around the wire that turned on or off, in Java HashSet order.
    pub(crate) fn wire_update(&mut self, p: IVec3) {
        self.wire_spread(p, p);
        let cells = std::mem::take(&mut self.wire_set);
        for q in self.wire_order(cells) {
            self.notify_neighbours(q, block::REDSTONE);
        }
    }

    /// BlockRedstoneWire.field_21031_b: a static HashSet, so its table keeps the largest size
    /// it ever grew to. Buckets by the spread ChunkPosition hash, then the order added.
    fn wire_order(&mut self, cells: Vec<IVec3>) -> Vec<IVec3> {
        let mut unique: Vec<IVec3> = Vec::with_capacity(cells.len());
        for p in cells {
            if !unique.contains(&p) {
                unique.push(p);
            }
        }
        let ticks = self.level.ticks();
        let mut capacity = ticks.wire_capacity.max(16);
        while unique.len() as u32 > capacity / 4 * 3 {
            capacity *= 2;
        }
        ticks.wire_capacity = capacity;
        unique.sort_by_key(|p| {
            let h =
                p.x.wrapping_mul(8_976_890)
                    .wrapping_add(p.y.wrapping_mul(981_131))
                    .wrapping_add(p.z) as u32;
            (h ^ h >> 16) & (capacity - 1)
        });
        unique
    }

    /// BlockRedstoneWire.func_21030_a: 15 when powered from outside, else one less than the
    /// strongest wire beside, above over a cube or below past an edge; a change spreads on.
    fn wire_spread(&mut self, p: IVec3, from: IVec3) {
        let old = i32::from(self.meta(p));
        self.wires_off = true;
        let powered = self.indirectly_powered(p);
        self.wires_off = false;
        let mut strength = 0;
        if powered {
            strength = 15;
        } else {
            for side in SIDES {
                let q = p + side;
                if q != from {
                    strength = self.wire_strength(q, strength);
                }
                if self.normal(q) && !self.normal(p + IVec3::Y) {
                    if q + IVec3::Y != from {
                        strength = self.wire_strength(q + IVec3::Y, strength);
                    }
                } else if !self.normal(q) && q - IVec3::Y != from {
                    strength = self.wire_strength(q - IVec3::Y, strength);
                }
            }
            strength = (strength - 1).max(0);
        }
        if old == strength {
            return;
        }
        self.editing = true;
        self.set_meta_notify(p, strength as u8);
        self.editing = false;
        let mut last = strength;
        for side in SIDES {
            let q = p + side;
            let other = if self.normal(q) {
                q + IVec3::Y
            } else {
                q - IVec3::Y
            };
            for r in [q, other] {
                let there = self.wire_strength(r, -1);
                last = (i32::from(self.meta(p)) - 1).max(0);
                if there >= 0 && there != last {
                    self.wire_spread(r, p);
                }
            }
        }
        // Java compares the last neighbour's expected strength here, not the new one.
        if old == 0 || last == 0 {
            for o in [
                IVec3::ZERO,
                IVec3::NEG_X,
                IVec3::X,
                IVec3::NEG_Y,
                IVec3::Y,
                IVec3::NEG_Z,
                IVec3::Z,
            ] {
                self.wire_set.push(p + o);
            }
        }
    }

    /// BlockRedstoneWire.notifyWireNeighborsOfNeighborChange.
    fn notify_wire(&mut self, p: IVec3) {
        if self.id(p) == block::REDSTONE {
            self.notify_neighbours(p, block::REDSTONE);
            for o in [
                IVec3::NEG_X,
                IVec3::X,
                IVec3::NEG_Z,
                IVec3::Z,
                IVec3::NEG_Y,
                IVec3::Y,
            ] {
                self.notify_neighbours(p + o, block::REDSTONE);
            }
        }
    }

    /// The wire beside, then the wire a step up over a cube or down past an edge.
    fn notify_wires_around(&mut self, p: IVec3) {
        for side in SIDES {
            self.notify_wire(p + side);
        }
        for side in SIDES {
            let q = p + side;
            let step = if self.normal(q) {
                IVec3::Y
            } else {
                IVec3::NEG_Y
            };
            self.notify_wire(q + step);
        }
    }

    /// BlockRedstoneWire.onBlockAdded.
    pub(crate) fn wire_added(&mut self, p: IVec3) {
        self.wire_update(p);
        self.notify_neighbours(p + IVec3::Y, block::REDSTONE);
        self.notify_neighbours(p - IVec3::Y, block::REDSTONE);
        self.notify_wires_around(p);
    }

    /// BlockRedstoneWire.onBlockRemoval.
    pub(crate) fn wire_removed(&mut self, p: IVec3) {
        self.notify_neighbours(p + IVec3::Y, block::REDSTONE);
        self.notify_neighbours(p - IVec3::Y, block::REDSTONE);
        self.wire_update(p);
        self.notify_wires_around(p);
    }

    /// BlockRedstoneWire.isPoweringTo: up always, and sideways where it points: straight
    /// through a line, or every way from a dot.
    fn wire_powering(&mut self, p: IVec3, side: u8) -> bool {
        if self.wires_off || self.meta(p) == 0 {
            return false;
        }
        if side == 1 {
            return true;
        }
        let toward = |b: &mut Self, o: IVec3, dir: i32| {
            let q = p + o;
            b.connects(q, dir) || !b.normal(q) && b.connects(q - IVec3::Y, -1)
        };
        let mut west = toward(self, IVec3::NEG_X, 1);
        let mut east = toward(self, IVec3::X, 3);
        let mut north = toward(self, IVec3::NEG_Z, 2);
        let mut south = toward(self, IVec3::Z, 0);
        if !self.normal(p + IVec3::Y) {
            let up = |b: &mut Self, o: IVec3| {
                let q = p + o;
                b.normal(q) && b.connects(q + IVec3::Y, -1)
            };
            west |= up(self, IVec3::NEG_X);
            east |= up(self, IVec3::X);
            north |= up(self, IVec3::NEG_Z);
            south |= up(self, IVec3::Z);
        }
        match side {
            _ if !north && !east && !west && !south => (2..=5).contains(&side),
            2 => north && !west && !east,
            3 => south && !west && !east,
            4 => west && !north && !south,
            5 => east && !north && !south,
            _ => false,
        }
    }

    /// BlockRedstoneWire.isPowerProviderOrWire: wire, a power source, or a repeater facing
    /// along `dir`.
    fn connects(&mut self, p: IVec3, dir: i32) -> bool {
        match self.id(p) {
            block::REDSTONE => true,
            block::AIR => false,
            id if self.can_provide_power(id) => true,
            block::REPEATER | block::REPEATER_LIT => {
                dir == [2, 3, 0, 1][usize::from(self.meta(p) & 3)]
            }
            _ => false,
        }
    }

    // Torches.

    /// BlockRedstoneTorch.func_30002_h: the block it hangs on is powered.
    fn torch_input(&mut self, p: IVec3) -> bool {
        let (o, side) = match self.meta(p) {
            5 => (IVec3::NEG_Y, 0),
            3 => (IVec3::NEG_Z, 2),
            4 => (IVec3::Z, 3),
            1 => (IVec3::NEG_X, 4),
            2 => (IVec3::X, 5),
            _ => return false,
        };
        self.indirect_provides(p + o, side)
    }

    /// BlockRedstoneTorch.checkForBurnout: eight turn-offs within the last 100 ticks.
    fn burnt_out(&mut self, p: IVec3, add: bool) -> bool {
        let time = self.level.time();
        let updates = &mut self.level.ticks().torch_updates;
        if add {
            updates.push((p, time));
        }
        updates.iter().filter(|&&(q, _)| q == p).count() >= 8
    }

    /// BlockRedstoneTorch.updateTick: a powered torch goes out, fizzling when it burns out,
    /// and one unpowered and not burnt out relights.
    pub(crate) fn torch_tick(&mut self, p: IVec3, id: u8, world_random: bool) {
        let powered = self.torch_input(p);
        let time = self.level.time();
        let updates = &mut self.level.ticks().torch_updates;
        let old = updates.iter().take_while(|&&(_, t)| time - t > 100).count();
        updates.drain(..old);
        let meta = self.meta(p);
        if id == block::REDSTONE_TORCH_LIT {
            if powered {
                self.set_with_meta_notify(p, block::REDSTONE_TORCH, meta);
                if self.burnt_out(p, true) {
                    let r = &mut self.world_random;
                    let pitch = 2.6 + (r.float() - r.float()) * 0.8;
                    let at = p.as_vec3().as_dvec3() + DVec3::splat(0.5);
                    self.level.play_sound("random.fizz", 0.5, pitch, at);
                    // Smoke, five puffs.
                    for _ in 0..15 {
                        self.tick_random(world_random).double();
                    }
                }
            }
        } else if !powered && !self.burnt_out(p, false) {
            self.set_with_meta_notify(p, block::REDSTONE_TORCH_LIT, meta);
        }
    }

    // Repeaters.

    /// BlockRedstoneRepeater.func_22022_g: power from behind, or wire there carrying any.
    fn repeater_input(&mut self, p: IVec3, meta: u8) -> bool {
        let (o, side) = repeater_back(meta);
        let q = p + o;
        self.indirect_provides(q, side) || self.id(q) == block::REDSTONE && self.meta(q) > 0
    }

    fn repeater_delay(meta: u8) -> i64 {
        DELAYS[usize::from((meta & 12) >> 2)] * 2
    }

    /// BlockRedstoneRepeater.updateTick: on, then off once its input has gone; it stays on for
    /// at least its delay.
    pub(crate) fn repeater_tick(&mut self, p: IVec3, id: u8) {
        let meta = self.meta(p);
        let powered = self.repeater_input(p, meta);
        if id == block::REPEATER_LIT && !powered {
            self.set_with_meta_notify(p, block::REPEATER, meta);
        } else if id == block::REPEATER {
            self.set_with_meta_notify(p, block::REPEATER_LIT, meta);
            if !powered {
                self.schedule_in(p, block::REPEATER_LIT, Self::repeater_delay(meta));
            }
        }
    }

    /// BlockRedstoneRepeater.onNeighborBlockChange, once it can stay.
    pub(crate) fn repeater_changed(&mut self, p: IVec3, id: u8) {
        let meta = self.meta(p);
        let powered = self.repeater_input(p, meta);
        if (id == block::REPEATER_LIT) != powered {
            self.schedule_in(p, id, Self::repeater_delay(meta));
        }
    }

    /// BlockRedstoneRepeater.onBlockAdded.
    pub(crate) fn repeater_added(&mut self, p: IVec3, id: u8) {
        for o in [
            IVec3::X,
            IVec3::NEG_X,
            IVec3::Z,
            IVec3::NEG_Z,
            IVec3::NEG_Y,
            IVec3::Y,
        ] {
            self.notify_neighbours(p + o, id);
        }
    }

    /// Block.onBlockPlacedBy: a repeater placed with power behind it switches on next tick, and
    /// a piston, furnace or dispenser turns to `meta`.
    pub(crate) fn placed(&mut self, p: IVec3, id: u8, meta: u8) {
        if matches!(id, block::FURNACE | block::DISPENSER) {
            self.set_meta_notify(p, meta);
        }
        if matches!(id, block::PISTON | block::STICKY_PISTON) {
            self.piston_placed(p, meta);
        }
        if id == block::REPEATER {
            let meta = self.meta(p);
            if self.repeater_input(p, meta) {
                self.schedule_in(p, id, 1);
            }
        }
    }

    // Dispensers.

    /// BlockDispenser's power: at the dispenser or the block above.
    pub(crate) fn dispenser_powered(&mut self, p: IVec3) -> bool {
        self.indirectly_powered(p) || self.indirectly_powered(p + IVec3::Y)
    }

    /// BlockDispenser.dispenseItem: arrows, eggs and snowballs fly out of the front, anything
    /// else falls out, with World.rand's push.
    pub(crate) fn dispense(&mut self, p: IVec3) {
        let (dx, dz) = match self.meta(p) {
            3 => (0, 1),
            2 => (0, -1),
            5 => (1, 0),
            _ => (-1, 0),
        };
        let Some(stack) = self.level.take_dispensed(p) else {
            self.level.world_effect(1001, p, 0);
            return;
        };
        let (x, z) = (f64::from(dx), f64::from(dz));
        let at = p.as_dvec3() + DVec3::new(x * 0.6 + 0.5, 0.5, z * 0.6 + 0.5);
        if matches!(stack.id, 262 | 332 | 344) {
            let heading = DVec3::new(x, f64::from(0.1_f32), z);
            self.level.fire(at, heading, stack.id);
            self.level.world_effect(1002, p, 0);
        } else if stack.id == crate::late::POTION
            && crate::late::known()
            && crate::potions::splash(stack.damage)
        {
            let heading = DVec3::new(x, f64::from(0.1_f32), z);
            self.level.fire_potion(at, heading, stack.damage);
            self.level.world_effect(1002, p, 0);
        } else {
            let r = &mut self.world_random;
            let speed = r.double() * 0.1 + 0.2;
            let mut motion = DVec3::new(x * speed, f64::from(0.2_f32), z * speed);
            for i in 0..3 {
                motion[i] += r.gaussian() * f64::from(0.0075_f32) * 6.;
            }
            let at = at - DVec3::Y * 0.3;
            self.level.spawn_item(at, stack, Some(motion), 0);
            self.level.world_effect(1000, p, 0);
        }
        self.level.world_effect(2000, p, dx + 1 + (dz + 1) * 3);
    }

    // Pressure plates.

    /// BlockPressurePlate.setStateIfMobInteractsWithPlate: pressed while something is on it
    /// (anything on wood, living things on stone), checked again every 20 ticks.
    pub(crate) fn plate_check(&mut self, p: IVec3, id: u8) {
        let was = self.meta(p) == 1;
        let inset = f64::from(2_f32 / 16.);
        let at = p.as_dvec3();
        let bb = BoundingBox {
            min: at + DVec3::new(inset, 0., inset),
            max: at + DVec3::new(1. - inset, 0.25, 1. - inset),
        };
        let pressed = self.level.entity_in(bb, id == block::WOOD_PRESSURE_PLATE);
        let click = at + DVec3::new(0.5, 0.1, 0.5);
        if pressed != was {
            self.set_meta_notify(p, u8::from(pressed));
            self.notify_neighbours(p, id);
            self.notify_neighbours(p - IVec3::Y, id);
            let pitch = if pressed { 0.6 } else { 0.5 };
            self.level.play_sound("random.click", 0.3, pitch, click);
        }
        if pressed {
            self.schedule(p, id);
        }
    }

    // Blocks worked by power.

    /// BlockDoor.onNeighborBlockChange: a half without its other half goes, and a lower half
    /// without a floor takes the upper with it; otherwise power opens or shuts the pair. The
    /// upper half passes power changes down to whatever is below as if it were the door.
    pub(crate) fn door_changed(&mut self, p: IVec3, id: u8, from: u8) {
        let meta = self.meta(p);
        if meta & 8 != 0 {
            if self.id(p - IVec3::Y) != id {
                self.set_notify(p, block::AIR);
            }
            if self.can_provide_power(from) {
                self.door_changed(p - IVec3::Y, id, from);
            }
            return;
        }
        let mut dropped = false;
        if self.id(p + IVec3::Y) != id {
            self.set_notify(p, block::AIR);
            dropped = true;
        }
        if !self.normal(p - IVec3::Y) {
            self.set_notify(p, block::AIR);
            dropped = true;
            if self.id(p + IVec3::Y) == id {
                self.set_notify(p + IVec3::Y, block::AIR);
            }
        }
        if dropped {
            self.drop_as_item(p, id, meta);
        } else if self.can_provide_power(from) {
            let powered = self.indirectly_powered(p) || self.indirectly_powered(p + IVec3::Y);
            self.door_powered(p, id, powered);
        }
    }

    /// BlockDoor.onPoweredBlockChange.
    fn door_powered(&mut self, p: IVec3, id: u8, powered: bool) {
        let meta = self.meta(p);
        if meta & 8 != 0 {
            if self.id(p - IVec3::Y) == id {
                self.door_powered(p - IVec3::Y, id, powered);
            }
            return;
        }
        if (meta & 4 != 0) != powered {
            if self.id(p + IVec3::Y) == id {
                self.set_meta_notify(p + IVec3::Y, (meta ^ 4) + 8);
            }
            self.set_meta_notify(p, meta ^ 4);
            self.door_sound(p);
        }
    }

    /// World.func_28107_a's effect 1003: the door sound, its pitch from World.rand.
    pub(crate) fn door_sound(&mut self, p: IVec3) {
        self.world_random.float();
        self.level.world_effect(1003, p, 0);
    }

    /// BlockTrapDoor.onNeighborBlockChange: it drops without the block it hangs on, then
    /// follows power (even where it just dropped, as Java does).
    pub(crate) fn trapdoor_changed(&mut self, p: IVec3, id: u8, from: u8) {
        if !self.can_stay(p, id) {
            let meta = self.meta(p);
            self.set_notify(p, block::AIR);
            self.drop_as_item(p, id, meta);
        }
        if self.can_provide_power(from) {
            let powered = self.indirectly_powered(p);
            let meta = self.meta(p);
            if (meta & 4 != 0) != powered {
                self.set_meta_notify(p, meta ^ 4);
                self.door_sound(p);
            }
        }
    }

    /// BlockTNT: power lights it.
    pub(crate) fn tnt_powered(&mut self, p: IVec3) {
        if self.indirectly_powered(p) {
            self.level.prime_tnt(p);
            self.set_notify(p, block::AIR);
        }
    }
}

#[cfg(test)]
mod tests;
