//! EntityBoat and EntityMinecart in the singleplayer world: boats launched from the item,
//! floating, steered by their rider and smashed by running into things fast; minecarts set on
//! rails, rolling along them, pushed, braked and boosted by powered rails, carrying a rider,
//! a chest or a furnace. Both rock and break when hit.
use super::*;
use crate::movement_environment;

/// World.isAABBInMaterial for water: a water block whose surface reaches the box's bottom.
pub(super) fn water_in(terrain: &Terrain, bb: BoundingBox) -> bool {
    movement_environment::blocks(bb).any(|p| {
        let (id, meta) = terrain.block_state(p);
        let mut surface = f64::from(p.y + 1);
        if meta < 8 {
            surface -= f64::from(meta) / 8.;
        }
        movement_environment::water(id) && surface >= bb.min.y
    })
}

impl LocalWorld {
    /// ItemBoat.onItemRightClick: on top of the block the player looks at within 5 blocks,
    /// still water included (under a snow layer, on the block below it).
    pub(super) fn launch_boat(&mut self, inventory: &mut Inventory) {
        let Some(hit) = self.look_ray(true) else {
            return;
        };
        let mut p = hit.pos;
        if self.terrain.block(p) == block::SNOW {
            p.y -= 1;
        }
        let at = DVec3::new(
            f64::from(p.x as f32 + 0.5),
            f64::from(p.y as f32 + 1.),
            f64::from(p.z as f32 + 0.5),
        );
        let seed = self.seed_entity();
        self.add_entity(Entity::boat(at, seed));
        take_one(&mut inventory.slots[36 + usize::from(inventory.selected)]);
    }

    /// EntityBoat.onUpdate.
    pub(super) fn tick_boat(&mut self, id: i32) {
        let mut boat = self.entities.remove(&id).expect("ticked by ID");
        self.boat_entity_update(id, &mut boat);
        self.boat_update(id, &mut boat);
        self.entities.insert(id, boat);
    }

    /// Entity.onEntityUpdate for a boat: the water's current and the splash going in, fire,
    /// lava and the void.
    fn boat_entity_update(&mut self, id: i32, boat: &mut Entity) {
        let (wet, current) = movement_environment::water_current(&self.terrain, boat.bounds());
        boat.motion.velocity += current;
        let v = boat.motion.velocity;
        let Kind::Boat(b) = &mut boat.kind else {
            return;
        };
        if wet {
            if !b.in_water && !b.fresh {
                let speed =
                    (v.x * v.x * f64::from(0.2_f32) + v.y * v.y + v.z * v.z * f64::from(0.2_f32))
                        .sqrt() as f32;
                let volume = (speed * 0.2).min(1.);
                let pitch = 1. + (b.rand.float() - b.rand.float()) * 0.4;
                // The bubbles' and splashes' places and speeds.
                for _ in 0..31 * 3 + 31 * 2 {
                    b.rand.float();
                }
                let splash =
                    crate::sound_rules::Sound::new("random.splash", volume, pitch, boat.position);
                self.sound(splash);
            }
            boat.fall_distance = 0.;
            b.in_water = true;
            boat.fire = 0;
        } else {
            b.in_water = false;
        }
        b.fresh = false;
        if boat.fire > 0 {
            if boat.fire % 20 == 0 {
                self.hurt_boat(id, boat, 1);
            }
            boat.fire -= 1;
        }
        if movement_environment::in_lava(&self.terrain, boat.bounds()) {
            self.hurt_boat(id, boat, 4);
            boat.fire = 600;
        }
        if boat.position.y < -64. {
            boat.dead = true;
        }
    }

    /// EntityBoat.attackEntityFrom: it rocks, and past 40 damage breaks, its rider getting off
    /// first.
    pub(super) fn hurt_boat(&mut self, id: i32, boat: &mut Entity, amount: i32) {
        if boat.dead {
            return;
        }
        let Kind::Boat(b) = &mut boat.kind else {
            return;
        };
        b.rock = -b.rock;
        b.since_hit = 10;
        b.damage += amount * 10;
        if b.damage > 40 {
            let rider = self.players().find(|p| p.vehicle == Some(id)).map(|p| p.id);
            if let Some(rider) = rider {
                self.as_player(rider, |w| w.mount(id, boat));
            }
            self.break_boat(boat);
        }
    }

    /// Three planks and two sticks (dropItemWithOffset), and it's gone.
    fn break_boat(&mut self, boat: &mut Entity) {
        boat.dead = true;
        for (id, count) in [(u16::from(block::WOOD), 3), (280, 2)] {
            for _ in 0..count {
                let stack = ItemStack {
                    id,
                    count: 1,
                    damage: 0,
                };
                self.new_item(boat.position, stack, None, 10);
            }
        }
    }

    /// The player's motion as its own update while riding leaves it
    /// (EntityLiving.moveEntityWithHeading): its input at 0.02, slowed as in water or air.
    fn rider_motion(&self) -> DVec3 {
        // A guest's client has slowed it already.
        if self.acting != HOST {
            return self.riding_input;
        }
        let body = self.player_box();
        let wet = movement_environment::water_current(&self.terrain, body).0;
        let drag = if wet { 0.8_f32 } else { 0.91 };
        self.riding_input * f64::from(drag)
    }

    /// EntityBoat.onUpdate past Entity.onUpdate.
    fn boat_update(&mut self, id: i32, boat: &mut Entity) {
        if let Kind::Boat(b) = &mut boat.kind {
            if b.since_hit > 0 {
                b.since_hit -= 1;
            }
            if b.damage > 0 {
                b.damage -= 1;
            }
        }
        let start = boat.position;
        // How much of it is in water, in fifths, an eighth lower than its box.
        let bb = boat.bounds();
        let level = |i: i32| bb.min.y + (bb.max.y - bb.min.y) * f64::from(i) / 5. - 0.125;
        let mut afloat = 0.;
        for i in 0..5 {
            let slice = BoundingBox {
                min: DVec3::new(bb.min.x, level(i), bb.min.z),
                max: DVec3::new(bb.max.x, level(i + 1), bb.max.z),
            };
            if water_in(&self.terrain, slice) {
                afloat += 1. / 5.;
            }
        }
        let rider = match boat.rider {
            Some(Target::Player(p)) => self.as_player(p, |w| w.rider_motion()),
            _ => None,
        };
        let v = &mut boat.motion.velocity;
        if afloat < 1. {
            v.y += f64::from(0.04_f32) * (afloat * 2. - 1.);
        } else {
            if v.y < 0. {
                v.y /= 2.;
            }
            v.y += f64::from(0.007_f32);
        }
        if let Some(rider) = rider {
            v.x += rider.x * 0.2;
            v.z += rider.z * 0.2;
        }
        v.x = v.x.clamp(-0.4, 0.4);
        v.z = v.z.clamp(-0.4, 0.4);
        if boat.motion.grounded {
            *v *= 0.5;
        }
        let delta = *v;
        let crashed = self.move_vehicle(id, boat, delta);
        let v = boat.motion.velocity;
        let speed = (v.x * v.x + v.z * v.z).sqrt();
        if let Kind::Boat(b) = &mut boat.kind
            && speed > 0.15
        {
            // The wake's splashes off its sides and bow.
            let yaw = f64::from(boat.yaw).to_radians();
            let (cos, sin) = (yaw.cos(), yaw.sin());
            let p = boat.position;
            let mut i = 0;
            while f64::from(i) < 1. + speed * 60. {
                let along = f64::from(b.rand.float() * 2. - 1.);
                let side = f64::from(b.rand.int(2) as i32 * 2 - 1) * 0.7;
                let (x, z) = if b.rand.boolean() {
                    (
                        p.x - cos * along * 0.8 + sin * side,
                        p.z - sin * along * 0.8 - cos * side,
                    )
                } else {
                    (p.x + cos + sin * along * 0.7, p.z + sin - cos * along * 0.7)
                };
                let at = DVec3::new(x, p.y - 0.125, z);
                self.particle(crate::ambient_particles::Spawned::Splash, at, v);
                i += 1;
            }
        }
        if crashed && speed > 0.15 {
            self.break_boat(boat);
        } else {
            boat.motion.velocity *= DVec3::new(
                f64::from(0.99_f32),
                f64::from(0.95_f32),
                f64::from(0.99_f32),
            );
        }
        // It turns toward where it went, up to 20 degrees a tick.
        boat.pitch = 0.;
        let mut heading = f64::from(boat.yaw);
        let (dx, dz) = (start.x - boat.position.x, start.z - boat.position.z);
        if dx * dx + dz * dz > 0.001 {
            heading = f64::from((dz.atan2(dx) * 180. / std::f64::consts::PI) as f32);
        }
        let mut turn = heading - f64::from(boat.yaw);
        while turn >= 180. {
            turn -= 360.;
        }
        while turn < -180. {
            turn += 360.;
        }
        boat.yaw = ((f64::from(boat.yaw) + turn.clamp(-20., 20.)) as f32) % 360.;
        // Boats it touches are pushed apart from it.
        let reach = boat
            .bounds()
            .inflate(DVec3::new(f64::from(0.2_f32), 0., f64::from(0.2_f32)));
        let mut total = DVec3::ZERO;
        let mut touching = std::mem::take(&mut self.touching);
        self.entities.solid_near(reach, &mut touching);
        for &other in &touching {
            let touched = |other: &Entity| {
                matches!(other.kind, Kind::Boat(_)) && other.bounds().intersects(reach)
            };
            if let Some(other) = self.entities.get_mut_if(other, touched) {
                let push = collision_push(boat.position, other.position);
                other.motion.velocity -= push;
                total += push;
            }
        }
        self.touching = touching;
        boat.motion.velocity += total;
        // Snow layers under its corners are knocked away.
        for i in 0..4 {
            let p = IVec3::new(
                (boat.position.x + (f64::from(i % 2) - 0.5) * 0.8).floor() as i32,
                boat.position.y.floor() as i32,
                (boat.position.z + (f64::from(i / 2) - 0.5) * 0.8).floor() as i32,
            );
            if self.terrain.block(p) == block::SNOW {
                self.set_block(p, block::AIR, 0);
            }
        }
    }

    /// Entity.moveEntity for a boat or minecart, which never step up: blocks and every
    /// entity's box stop them (World.getCollidingBoundingBoxes with their getCollisionBox).
    /// Returns whether it ran into something sideways.
    pub(super) fn move_vehicle(&mut self, id: i32, boat: &mut Entity, mut delta: DVec3) -> bool {
        if boat.motion.in_web {
            boat.motion.in_web = false;
            delta *= DVec3::new(0.25, f64::from(0.05_f32), 0.25);
            boat.motion.velocity = DVec3::ZERO;
        }
        let start = boat.bounds();
        let area = start.expand(delta);
        let mut boxes = crate::world_mobs::colliders(&self.terrain, area);
        boxes.extend(
            self.entities
                .values()
                .map(Entity::bounds)
                .filter(|b| b.intersects(area)),
        );
        boxes.extend(
            self.present()
                .filter(|p| !p.gone())
                .map(|p| p.bounds())
                .filter(|b| b.intersects(area)),
        );
        let (bb, moved) = crate::player::clip(start, delta, &boxes);
        boat.position = DVec3::new(
            (bb.min.x + bb.max.x) / 2.,
            bb.min.y + boat.y_offset(),
            (bb.min.z + bb.max.z) / 2.,
        );
        let sideways = delta.x != moved.x || delta.z != moved.z;
        boat.motion.grounded = delta.y != moved.y && delta.y < 0.;
        // Entity.updateFallState: a boat's fall is its rider's (Entity.fall).
        if boat.motion.grounded {
            if boat.fall_distance > 0. {
                if let Some(rider) = boat.rider {
                    crate::world_mobs::Surroundings::rider_fall(self, rider, boat.fall_distance);
                }
                boat.fall_distance = 0.;
            }
        } else if moved.y < 0. {
            boat.fall_distance = (f64::from(boat.fall_distance) - moved.y) as f32;
        }
        let v = &mut boat.motion.velocity;
        if delta.x != moved.x {
            v.x = 0.;
        }
        if delta.y != moved.y {
            v.y = 0.;
        }
        if delta.z != moved.z {
            v.z = 0.;
        }
        // Block.onEntityCollidedWithBlock.
        let touching = boat.bounds().inflate(DVec3::splat(-0.001));
        let cells: Vec<IVec3> = movement_environment::blocks(touching).collect();
        for &p in &cells {
            match self.terrain.block(p) {
                block::COBWEB => boat.motion.in_web = true,
                block::SOULSAND => {
                    boat.motion.velocity.x *= 0.4;
                    boat.motion.velocity.z *= 0.4;
                }
                block::CACTUS => self.hurt_vehicle(id, boat, 1),
                _ => {}
            }
        }
        // Burning, and water or rain putting it out.
        let at = boat.position.floor().as_ivec3();
        let in_water = matches!(&boat.kind, Kind::Boat(b) if b.in_water);
        let wet = in_water || crate::world_mobs::Surroundings::rained_on(self, at);
        let burning = cells.iter().any(|&p| {
            let id = self.terrain.block(p);
            id == block::FIRE || block_update::lava(id)
        });
        if burning {
            self.hurt_vehicle(id, boat, 1);
            if !wet {
                boat.fire += 1;
                if boat.fire == 0 {
                    boat.fire = 300;
                }
            }
        } else if boat.fire <= 0 {
            boat.fire = -1;
        }
        // Entity.moveEntity: a minecart is put out as a boat is.
        let rand = match &mut boat.kind {
            Kind::Boat(b) => Some(&mut b.rand),
            Kind::Minecart(m) => Some(&mut m.rand),
            _ => None,
        };
        if wet
            && boat.fire > 0
            && let Some(rand) = rand
        {
            let pitch = 1.6 + (rand.float() - rand.float()) * 0.4;
            let fizz = crate::sound_rules::Sound::new("random.fizz", 0.7, pitch, boat.position);
            self.sound(fizz);
            boat.fire = -1;
        }
        sideways
    }
}
