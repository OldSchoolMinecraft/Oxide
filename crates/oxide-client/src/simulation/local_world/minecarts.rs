//! EntityMinecart in the singleplayer world: set on rails, rolling along them, sped downhill,
//! braked and boosted by powered rails, carrying a rider, a chest or a furnace, bumping other
//! carts, and rocked and broken by hits.
use super::*;
use crate::object_mesh::{RAILS, rail_point};

/// EntityMinecart.applyEntityCollision's push from a cart at `cart` toward something at
/// `other`, closer meaning harder, already halved.
pub(super) fn cart_apart(cart: DVec3, other: DVec3) -> Option<DVec3> {
    let (mut dx, mut dz) = (other.x - cart.x, other.z - cart.z);
    let distance = dx * dx + dz * dz;
    if distance < f64::from(1.0e-4_f32) {
        return None;
    }
    let distance = f64::from(distance.sqrt() as f32);
    dx /= distance;
    dz /= distance;
    let near = (1. / distance).min(1.);
    dx *= near * f64::from(0.1_f32);
    dz *= near * f64::from(0.1_f32);
    Some(DVec3::new(dx * 0.5, 0., dz * 0.5))
}

/// minecartType: 0 to ride, 1 a chest, 2 a furnace.
pub(super) fn cart_type(e: &Entity) -> u8 {
    match &e.kind {
        Kind::Minecart(m) => m.cart,
        _ => 0,
    }
}

/// EntityMinecart.applyEntityCollision between two carts: `this` is run into by `other`. A
/// furnace cart shoves a plain one; otherwise they share their speed. Carts not lined up along
/// x mostly pass, as Beta's check mixes in `other`'s prevPosX.
fn carts_bump(this: &mut Entity, other: &mut Entity) {
    let Some(d) = cart_apart(this.position, other.position) else {
        return;
    };
    let (dx, dz) = (
        other.position.x - this.position.x,
        other.position.z - this.position.z,
    );
    let odd = dx * other.motion.velocity.z + dz * other.previous.x;
    if odd * odd > 5. {
        return;
    }
    let (kinds, a, b) = (
        (cart_type(this), cart_type(other)),
        &mut this.motion.velocity,
        &mut other.motion.velocity,
    );
    let slow = |v: &mut DVec3, by: f32| {
        v.x *= f64::from(by);
        v.z *= f64::from(by);
    };
    match kinds {
        (t, 2) if t != 2 => {
            slow(a, 0.2);
            *a += DVec3::new(b.x - d.x, 0., b.z - d.z);
            slow(b, 0.7);
        }
        (2, o) if o != 2 => {
            slow(b, 0.2);
            *b += DVec3::new(a.x + d.x, 0., a.z + d.z);
            slow(a, 0.7);
        }
        _ => {
            let half = DVec3::new(a.x + b.x, 0., a.z + b.z) / 2.;
            slow(a, 0.2);
            *a += half - d;
            slow(b, 0.2);
            *b += half + d;
        }
    }
}

/// The length of a vector's x and z.
fn flat(v: DVec3) -> f64 {
    (v.x * v.x + v.z * v.z).sqrt()
}

impl LocalWorld {
    /// ItemMinecart.onItemUse: a cart of the item's kind in the middle of the rail.
    pub(super) fn place_minecart(&mut self, rail: IVec3, item: u16) -> bool {
        if !crate::rails::rail(self.terrain.block(rail)) {
            return false;
        }
        let cart = match item {
            342 => 1,
            343 => 2,
            _ => 0,
        };
        let seed = self.seed_entity();
        self.add_entity(Entity::minecart(rail, cart, seed));
        true
    }

    /// Hurting a boat or a minecart (their attackEntityFrom).
    pub(super) fn hurt_vehicle(&mut self, id: i32, vehicle: &mut Entity, amount: i32) {
        if matches!(vehicle.kind, Kind::Minecart(_)) {
            self.hurt_minecart(id, vehicle, amount);
        } else {
            self.hurt_boat(id, vehicle, amount);
        }
    }

    /// EntityMinecart.attackEntityFrom: it rocks, and past 40 damage breaks, its rider getting
    /// off first, into a minecart and its chest or furnace, the chest's contents spilling.
    fn hurt_minecart(&mut self, id: i32, cart: &mut Entity, amount: i32) {
        if cart.dead {
            return;
        }
        let Kind::Minecart(m) = &mut cart.kind else {
            return;
        };
        m.rock = -m.rock;
        m.since_hit = 10;
        m.damage += amount * 10;
        if m.damage <= 40 {
            return;
        }
        match cart.rider {
            Some(Target::Player(p)) => {
                self.as_player(p, |w| w.mount(id, cart));
            }
            Some(rider) => {
                cart.rider = None;
                self.unseat(rider);
                // Entity.mountEntity: set down on top of the cart.
                if let Target::Entity(r) = rider
                    && let Some(e) = self.entities.get_mut(&r)
                {
                    let top = cart.bounds().max.y;
                    e.position = DVec3::new(cart.position.x, top, cart.position.z);
                    e.previous = e.position;
                }
            }
            None => {}
        }
        // setEntityDead spills the chest; the chest cart then draws again for each emptied slot.
        self.spill_cargo(cart, true);
        cart.dead = true;
        let drop = |id: u16| ItemStack {
            id,
            count: 1,
            damage: 0,
        };
        self.new_item(cart.position, drop(328), None, 10);
        match cart_type(cart) {
            1 => {
                self.spill_cargo(cart, false);
                self.new_item(cart.position, drop(block::CHEST.into()), None, 10);
            }
            2 => {
                self.new_item(cart.position, drop(block::FURNACE.into()), None, 10);
            }
            _ => {}
        }
    }

    /// EntityMinecart.setEntityDead's loop: each stack in piles of 10 to 30. Beta leaves the
    /// emptied stacks in their slots, so a second pass only draws the places.
    fn spill_cargo(&mut self, cart: &mut Entity, first: bool) {
        let at = cart.position;
        let Kind::Minecart(m) = &mut cart.kind else {
            return;
        };
        let mut piles = Vec::new();
        for slot in &mut m.cargo {
            let Some(stack) = slot else {
                continue;
            };
            let r = &mut m.rand;
            let mut offset = || f64::from(r.float() * 0.8 + 0.1);
            let place = at + DVec3::new(offset(), offset(), offset());
            if !first {
                continue;
            }
            while stack.count > 0 {
                let n = (m.rand.int(21) as u8 + 10).min(stack.count);
                stack.count -= n;
                let r = &mut m.rand;
                let motion = DVec3::new(
                    f64::from(r.gaussian() as f32 * 0.05),
                    f64::from(r.gaussian() as f32 * 0.05 + 0.2),
                    f64::from(r.gaussian() as f32 * 0.05),
                );
                piles.push((place, ItemStack { count: n, ..*stack }, motion));
            }
        }
        for (place, pile, motion) in piles {
            self.new_item(place, pile, Some(motion), 0);
        }
    }

    /// EntityMinecart.interact: a plain cart takes the player on (or off), a chest cart opens,
    /// and a furnace cart takes coal for fuel and is pushed away from the player.
    pub(super) fn use_minecart(&mut self, id: i32, cart: &mut Entity, inventory: &mut Inventory) {
        let feet = self.player.feet;
        match cart_type(cart) {
            // Another player rides it already.
            0 if matches!(cart.rider, Some(Target::Player(p)) if p != self.acting) => {}
            0 => self.mount(id, cart),
            1 => self.open_cart(id, cart, inventory),
            _ => {
                let Kind::Minecart(m) = &mut cart.kind else {
                    return;
                };
                let slot = &mut inventory.slots[36 + usize::from(inventory.selected)];
                if slot.is_some_and(|s| s.id == 263) {
                    take_one(slot);
                    m.fuel += 1200;
                }
                m.push = [cart.position.x - feet.x, cart.position.z - feet.z];
            }
        }
    }

    /// EntityMinecart.onUpdate.
    pub(super) fn tick_minecart(&mut self, id: i32) {
        let mut cart = self.entities.remove(&id).expect("ticked by ID");
        self.minecart_update(id, &mut cart);
        self.entities.insert(id, cart);
    }

    fn minecart_update(&mut self, id: i32, cart: &mut Entity) {
        if let Kind::Minecart(m) = &mut cart.kind {
            if m.since_hit > 0 {
                m.since_hit -= 1;
            }
            if m.damage > 0 {
                m.damage -= 1;
            }
        }
        let (start, start_yaw) = (cart.position, cart.yaw);
        cart.motion.velocity.y -= f64::from(0.04_f32);
        let mut cell = cart.position.floor().as_ivec3();
        if crate::rails::rail(self.terrain.block(cell - IVec3::Y)) {
            cell.y -= 1;
        }
        let (rail, meta) = self.terrain.block_state(cell);
        let shape = if rail == block::RAIL { meta } else { meta & 7 };
        let mut smoking = false;
        // Beta throws on a plain rail's metadata past 9; here the cart leaves such a rail be.
        if crate::rails::rail(rail) && shape < 10 {
            smoking = self.roll_on_rail(id, cart, cell, rail, meta);
        } else {
            let v = &mut cart.motion.velocity;
            v.x = v.x.clamp(-0.4, 0.4);
            v.z = v.z.clamp(-0.4, 0.4);
            if cart.motion.grounded {
                *v *= 0.5;
            }
            let delta = *v;
            self.move_vehicle(id, cart, delta);
            if !cart.motion.grounded {
                cart.motion.velocity *= f64::from(0.95_f32);
            }
        }
        // It faces the way it went, turning round rather than swinging past 170 degrees.
        cart.pitch = 0.;
        let Kind::Minecart(m) = &mut cart.kind else {
            return;
        };
        let (dx, dz) = (start.x - cart.position.x, start.z - cart.position.z);
        let mut yaw = cart.yaw;
        if dx * dx + dz * dz > 0.001 {
            yaw = (dz.atan2(dx) * 180. / std::f64::consts::PI) as f32;
            if m.flipped {
                yaw += 180.;
            }
        }
        let mut turn = f64::from(yaw - start_yaw);
        while turn >= 180. {
            turn -= 360.;
        }
        while turn < -180. {
            turn += 360.;
        }
        if !(-170. ..170.).contains(&turn) {
            yaw += 180.;
            m.flipped = !m.flipped;
        }
        cart.yaw = yaw % 360.;
        // Other carts it touches are bumped by it.
        let reach = cart
            .bounds()
            .inflate(DVec3::new(f64::from(0.2_f32), 0., f64::from(0.2_f32)));
        let mut touching = std::mem::take(&mut self.touching);
        self.entities.solid_near(reach, &mut touching);
        for &other in &touching {
            let touched = |other: &Entity| {
                matches!(other.kind, Kind::Minecart(_)) && other.bounds().intersects(reach)
            };
            if let Some(other) = self.entities.get_mut_if(other, touched) {
                carts_bump(other, cart);
            }
        }
        self.touching = touching;
        // A furnace cart burns a unit of fuel one tick in four while it drives.
        let Kind::Minecart(m) = &mut cart.kind else {
            return;
        };
        if smoking && m.rand.int(4) == 0 {
            m.fuel -= 1;
            if m.fuel < 0 {
                m.push = [0.; 2];
            }
            let smoke = cart.position + DVec3::Y * 0.8;
            self.particle(
                crate::ambient_particles::Spawned::LargeSmoke,
                smoke,
                DVec3::ZERO,
            );
        }
    }

    /// EntityMinecart.onUpdate on a rail: held to the rail's line, sped downhill, braked by an
    /// unpowered powered rail and boosted by a powered one, then moved. Returns whether a
    /// furnace cart's push drove it.
    fn roll_on_rail(
        &mut self,
        id: i32,
        cart: &mut Entity,
        cell: IVec3,
        rail: u8,
        meta: u8,
    ) -> bool {
        let before = rail_point(&self.terrain, cart.position);
        let on = rail == block::POWERED_RAIL && meta & 8 != 0;
        let brake = rail == block::POWERED_RAIL && !on;
        let shape = if rail == block::RAIL { meta } else { meta & 7 };
        let mut y = f64::from(cell.y);
        if (2..=5).contains(&shape) {
            y = f64::from(cell.y + 1);
        }
        let v = &mut cart.motion.velocity;
        let downhill = 1. / 128.;
        match shape {
            2 => v.x -= downhill,
            3 => v.x += downhill,
            4 => v.z += downhill,
            5 => v.z -= downhill,
            _ => {}
        }
        let [a, b] = RAILS[usize::from(shape)].map(IVec3::from_array);
        let (mut dx, mut dz) = (f64::from(b.x - a.x), f64::from(b.z - a.z));
        let length = (dx * dx + dz * dz).sqrt();
        if v.x * dx + v.z * dz < 0. {
            dx = -dx;
            dz = -dz;
        }
        let speed = flat(*v);
        v.x = speed * dx / length;
        v.z = speed * dz / length;
        if brake {
            if flat(*v) < 0.03 {
                *v *= 0.;
            } else {
                v.x *= 0.5;
                v.y *= 0.;
                v.z *= 0.5;
            }
        }
        // Onto the line between the rail's two ends.
        let end = |e: IVec3| {
            (
                f64::from(cell.x) + 0.5 + f64::from(e.x) * 0.5,
                f64::from(cell.z) + 0.5 + f64::from(e.z) * 0.5,
            )
        };
        let ((ax, az), (bx, bz)) = (end(a), end(b));
        let (ex, ez) = (bx - ax, bz - az);
        let mut pos = cart.position;
        let t = if ex == 0. {
            pos.x = f64::from(cell.x) + 0.5;
            pos.z - f64::from(cell.z)
        } else if ez == 0. {
            pos.z = f64::from(cell.z) + 0.5;
            pos.x - f64::from(cell.x)
        } else {
            ((pos.x - ax) * ex + (pos.z - az) * ez) * 2.
        };
        cart.position = DVec3::new(ax + ex * t, y + cart.y_offset(), az + ez * t);
        let ridden = cart.rider.is_some();
        let v = cart.motion.velocity;
        let mut step = DVec3::new(v.x, 0., v.z);
        if ridden {
            step *= 0.75;
        }
        step.x = step.x.clamp(-0.4, 0.4);
        step.z = step.z.clamp(-0.4, 0.4);
        self.move_vehicle(id, cart, step);
        // Onto a slope's upper end.
        let off = cart.position.floor().as_ivec3() - cell;
        if a.y != 0 && off.x == a.x && off.z == a.z {
            cart.position.y += f64::from(a.y);
        } else if b.y != 0 && off.x == b.x && off.z == b.z {
            cart.position.y += f64::from(b.y);
        }
        let after = rail_point(&self.terrain, cart.position);
        let normal = |p: IVec3| block_update::normal(self.terrain.block(p));
        let (west, east) = (normal(cell - IVec3::X), normal(cell + IVec3::X));
        let (north, south) = (normal(cell - IVec3::Z), normal(cell + IVec3::Z));
        let Kind::Minecart(m) = &mut cart.kind else {
            return false;
        };
        let v = &mut cart.motion.velocity;
        let mut smoking = false;
        if ridden {
            v.x *= f64::from(0.997_f32);
            v.y *= 0.;
            v.z *= f64::from(0.997_f32);
        } else {
            if m.cart == 2 {
                let push = f64::from((m.push[0] * m.push[0] + m.push[1] * m.push[1]).sqrt() as f32);
                if push > 0.01 {
                    smoking = true;
                    m.push = m.push.map(|p| p / push);
                    v.x *= f64::from(0.8_f32);
                    v.y *= 0.;
                    v.z *= f64::from(0.8_f32);
                    v.x += m.push[0] * 0.04;
                    v.z += m.push[1] * 0.04;
                } else {
                    v.x *= f64::from(0.9_f32);
                    v.y *= 0.;
                    v.z *= f64::from(0.9_f32);
                }
            }
            v.x *= f64::from(0.96_f32);
            v.y *= 0.;
            v.z *= f64::from(0.96_f32);
        }
        // Speed gained or lost with height.
        if let (Some(before), Some(after)) = (before, after) {
            let gain = (before.y - after.y) * 0.05;
            let speed = flat(*v);
            if speed > 0. {
                v.x = v.x / speed * (speed + gain);
                v.z = v.z / speed * (speed + gain);
            }
            cart.position.y = after.y;
        }
        // Into the next block along, all of its speed goes that way.
        let now = cart.position.floor().as_ivec3();
        if now.x != cell.x || now.z != cell.z {
            let speed = flat(*v);
            v.x = speed * f64::from(now.x - cell.x);
            v.z = speed * f64::from(now.z - cell.z);
        }
        if m.cart == 2 {
            let push = f64::from((m.push[0] * m.push[0] + m.push[1] * m.push[1]).sqrt() as f32);
            if push > 0.01 && v.x * v.x + v.z * v.z > 0.001 {
                m.push = m.push.map(|p| p / push);
                m.push = if m.push[0] * v.x + m.push[1] * v.z < 0. {
                    [0.; 2]
                } else {
                    [v.x, v.z]
                };
            }
        }
        if on {
            let speed = flat(*v);
            if speed > 0.01 {
                v.x += v.x / speed * 0.06;
                v.z += v.z / speed * 0.06;
            } else if shape == 1 {
                if west {
                    v.x = 0.02;
                } else if east {
                    v.x = -0.02;
                }
            } else if shape == 0 {
                if north {
                    v.z = 0.02;
                } else if south {
                    v.z = -0.02;
                }
            }
        }
        smoking
    }
}
