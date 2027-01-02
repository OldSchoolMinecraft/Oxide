//! What one guest asks for, checked and done (NetServerHandler), and what their own game is
//! told of themselves.

use super::*;

/// A block's size, for the hit a packet stands for.
fn cell(at: IVec3) -> BoundingBox {
    BoundingBox {
        min: at.as_dvec3(),
        max: at.as_dvec3() + DVec3::ONE,
    }
}

fn hit(world: &LocalWorld, pos: IVec3, face: u8) -> BlockHit {
    BlockHit {
        pos,
        face,
        state: world.terrain.block_state(pos),
        bounds: cell(pos),
        distance: 0.,
    }
}

/// The blocks' collision boxes that are in `space`.
fn boxes(world: &LocalWorld, space: BoundingBox) -> impl Iterator<Item = BoundingBox> {
    let (min, max) = (space.min.floor().as_ivec3(), space.max.floor().as_ivec3());
    // A block lower too, for fences.
    (min.x..=max.x)
        .flat_map(move |x| (min.y - 1..=max.y).map(move |y| (x, y)))
        .flat_map(move |(x, y)| (min.z..=max.z).map(move |z| IVec3::new(x, y, z)))
        .flat_map(|at| world.terrain.collision(at))
        .filter(move |found| found.intersects(space))
}

/// A player's body, less what a client's own rounding and a step up may put in a wall.
fn body(feet: DVec3) -> BoundingBox {
    crate::player::body(feet).inflate(DVec3::splat(-0.0625))
}

/// Whether walking or falling from one place to the other goes through a wall.
pub(super) fn through_walls(world: &LocalWorld, from: DVec3, to: DVec3) -> bool {
    // Somebody already in a wall (a piston, a door shut on them) may get out of it, but not
    // into another.
    let around: Vec<BoundingBox> = boxes(world, body(from)).collect();
    let blocked = |space| boxes(world, space).any(|found| !around.contains(&found));
    if blocked(body(to)) {
        return true;
    }
    // The middle of the body, over the steps it may climb, on the way there: nothing as thin
    // as a door fits between two of these.
    let steps = (from.distance(to) / 0.25).ceil() as i32;
    (1..steps).any(|step| {
        let at = from.lerp(to, f64::from(step) / f64::from(steps));
        let core = BoundingBox {
            min: at + DVec3::new(-0.1, 0.7, -0.1),
            max: at + DVec3::new(0.1, 1.6, 0.1),
        };
        blocked(core)
    })
}

impl Guest {
    fn packet(&self, bytes: Vec<u8>) {
        self.link.send(Parcel::Packet(bytes));
    }

    /// Tells the guest what a block really is, over whatever their game made of it.
    fn show_block(&self, world: &LocalWorld, at: IVec3) {
        if !(0..128).contains(&at.y) || self.land.block(at).is_none() {
            return;
        }
        let (id, meta) = world.terrain.block_state(at);
        if id != block::PISTON_MOVING {
            self.packet(says::block(at, id, meta));
        }
    }

    /// Puts the guest where the world has them. Until they say they are there, their
    /// packets are of a place they no longer are at.
    fn put(&mut self, world: &LocalWorld) {
        let Some(player) = world.someone(self.id) else {
            return;
        };
        let pose = Pose {
            feet: player.data.feet,
            yaw: player.data.yaw,
            pitch: player.data.pitch,
        };
        self.awaiting = Some((pose.feet, Instant::now()));
        self.packet(says::position(pose, false));
    }

    /// Whether the guest is up and about; one who is not can do nothing with their hands.
    fn able(&self, world: &LocalWorld) -> bool {
        world
            .someone(self.id)
            .is_some_and(|p| !p.waiting && p.data.health > 0 && !p.data.sleeping)
    }

    fn reaches(&self, world: &LocalWorld, at: DVec3, reach: f64) -> bool {
        world
            .someone(self.id)
            .is_some_and(|p| p.eyes().distance_squared(at) <= reach * reach)
    }

    /// Does what a packet asks for; true when it was a swing of the arm.
    pub(super) fn does(
        &mut self,
        world: &mut LocalWorld,
        packet: ClientPacket,
        tick: u32,
        broken: &mut Vec<(IVec3, (u8, u8), i32)>,
    ) -> bool {
        match packet {
            ClientPacket::Move {
                feet,
                look,
                on_ground,
            } => self.moves(world, feet, look, on_ground),
            ClientPacket::Riding { motion, look, .. } => {
                if self.steps.take(1.) {
                    world.guest_steered(self.id, motion);
                    self.moves(world, None, look, false);
                }
            }
            ClientPacket::Swing => return self.clicks.take(1.),
            ClientPacket::Sneak(sneaking) => {
                world.as_player(self.id, |w| w.sneaking = sneaking);
            }
            ClientPacket::HeldSlot(slot) if slot < 9 => {
                self.inventory.select(slot);
                act(world, self.id, &mut self.inventory, |_, _| ());
            }
            ClientPacket::WakeUp => {
                world.as_player(self.id, |w| {
                    if w.player.sleeping {
                        w.wake(true, false);
                    }
                });
            }
            ClientPacket::Respawn => self.respawn(world),
            ClientPacket::CloseWindow(id) => {
                let open = self.inventory.window.as_ref().map_or(0, |w| w.id);
                if id == open {
                    act(world, self.id, &mut self.inventory, windows::close);
                    self.shown.closed();
                }
            }
            ClientPacket::Transaction { window, .. } => self.shown.answered(window),
            ClientPacket::Sign { pos, lines } => {
                if self.signing.take_if(|at| *at == pos).is_some() {
                    world.sign(pos, lines.map(|line| super::super::plain(&line, 15)));
                }
            }
            ClientPacket::Dig { .. }
            | ClientPacket::Place { .. }
            | ClientPacket::UseEntity { .. }
            | ClientPacket::DropItem
            | ClientPacket::Click { .. } => self.uses_hands(world, packet, tick, broken),
            // Beta's client sends the rest before it plays, or never.
            _ => {}
        }
        false
    }

    fn uses_hands(
        &mut self,
        world: &mut LocalWorld,
        packet: ClientPacket,
        tick: u32,
        broken: &mut Vec<(IVec3, (u8, u8), i32)>,
    ) {
        let able = self.able(world) && self.clicks.take(1.);
        match packet {
            ClientPacket::Dig {
                status: status @ (0 | 2),
                pos,
                face,
            } => {
                let middle = pos.as_dvec3() + DVec3::splat(0.5);
                if !able || !self.reaches(world, middle, DIG_REACH) {
                    self.show_block(world, pos);
                } else if status == 0 {
                    self.start_digging(world, pos, face, tick, broken);
                } else if self.digging.as_ref().is_some_and(|dig| dig.at == pos) {
                    // Beta's server lets the last of it be made up for by the way here.
                    self.finish_digging(world, tick, 0.7, broken);
                } else {
                    self.show_block(world, pos);
                }
            }
            ClientPacket::Dig { status: 1, .. } => self.digging = None,
            ClientPacket::Dig { pos, .. } => self.show_block(world, pos),
            ClientPacket::Place { hit: None, .. } => {
                if able {
                    self.with_held(world, |w, inventory| w.use_item(inventory));
                }
                self.doubt_held();
            }
            ClientPacket::Place {
                hit: Some((pos, face)),
                ..
            } => self.places(world, able, pos, face),
            ClientPacket::UseEntity { target, attack } => {
                let at = world
                    .someone(target)
                    .filter(|p| !p.waiting)
                    .map(|p| p.data.feet + DVec3::Y * 0.9)
                    .or_else(|| world.entities.get(&target).map(|e| e.position));
                if able
                    && target != self.id
                    && at.is_some_and(|at| self.reaches(world, at, DIG_REACH))
                {
                    self.with_held(world, |w, inventory| {
                        if attack {
                            w.attack_entity(target, inventory);
                        } else {
                            w.use_on_entity(target, inventory);
                        }
                    });
                }
                self.doubt_held();
            }
            ClientPacket::DropItem => {
                if able {
                    act(world, self.id, &mut self.inventory, |w, inventory| {
                        let slot = &mut inventory.slots[36 + usize::from(inventory.selected)];
                        if let Some(stack) = *slot {
                            *slot = (stack.count > 1).then_some(ItemStack {
                                count: stack.count - 1,
                                ..stack
                            });
                            w.throw(ItemStack { count: 1, ..stack });
                        }
                    });
                }
                self.doubt_held();
            }
            ClientPacket::Click {
                window,
                slot,
                button,
                action,
                shift,
                stack,
            } => {
                let link = &self.link;
                let mut send = |bytes| link.send(Parcel::Packet(bytes));
                let click = windows::Click {
                    window,
                    slot,
                    button,
                    action,
                    shift,
                    claimed: stack,
                };
                let shown = &mut self.shown;
                if able {
                    act(world, self.id, &mut self.inventory, |w, inventory| {
                        windows::click(w, inventory, shown, &click, &mut send);
                    });
                } else {
                    shown.refuse(&click, &mut send);
                }
            }
            _ => {}
        }
    }

    fn doubt_held(&mut self) {
        let link = &self.link;
        self.shown.doubt_held(&self.inventory, &mut |bytes| {
            link.send(Parcel::Packet(bytes));
        });
    }

    /// Something done with what is in the hand, which Creative does not use up.
    fn with_held(
        &mut self,
        world: &mut LocalWorld,
        f: impl FnOnce(&mut LocalWorld, &mut Inventory),
    ) {
        let doors = &mut self.doors;
        act(world, self.id, &mut self.inventory, |w, inventory| {
            let slot = 36 + usize::from(inventory.selected);
            let held = inventory.slots[slot].filter(|_| w.creative);
            let before = w.effects.len();
            f(w, inventory);
            let new = w.effects.get(before..).unwrap_or_default();
            doors.extend(new.iter().filter(|e| e.0 == DOOR).map(|e| e.1));
            if held.is_some() {
                inventory.slots[slot] = held;
            }
        });
    }

    fn moves(
        &mut self,
        world: &mut LocalWorld,
        feet: Option<DVec3>,
        look: Option<(f32, f32)>,
        on_ground: bool,
    ) {
        // Put somewhere this very moment, which they have yet to be told.
        let put = |w: &mut LocalWorld| w.moved.is_some() || w.shove != DVec3::ZERO;
        if world.as_player(self.id, put) != Some(false) {
            return;
        }
        let Some(player) = world.someone(self.id) else {
            return;
        };
        let was = player.data.feet;
        let (yaw, pitch) = look.unwrap_or((player.data.yaw, player.data.pitch));
        // Held where they are: what they say of the place they left does not count.
        if let Some((at, _)) = self.awaiting {
            match feet {
                Some(feet) if feet.distance_squared(at) < 0.01 => self.awaiting = None,
                _ => return,
            }
        }
        let mut to = feet.unwrap_or(was);
        let free = !player.waiting
            && player.data.health > 0
            && !player.data.sleeping
            && player.vehicle.is_none();
        if free && to != was {
            if !to.is_finite() {
                return;
            }
            let by = to - was;
            // Falling is as fast as it gets; everything else is paid for.
            let way = by.with_y(by.y.max(0.)).length();
            if !self.steps.take(1.) {
                return;
            }
            if by.length() > STEP || !self.distance.take(way) || through_walls(world, was, to) {
                to = was;
                world.guest_moved(self.id, to, yaw, pitch, false);
                self.put(world);
                return;
            }
        }
        world.guest_moved(self.id, to, yaw, pitch, on_ground);
    }

    fn respawn(&mut self, world: &mut LocalWorld) {
        if world.someone(self.id).is_none_or(|p| p.data.health > 0) {
            return;
        }
        let done = act(world, self.id, &mut self.inventory, |w, inventory| {
            windows::close(w, inventory);
            let result = w.respawn();
            inventory.set_player_slots(w.player.slots);
            result
        });
        if let Some(Err(error)) = done {
            eprintln!("Bringing {} back failed: {error:#}", self.name);
        }
        self.begin_again(world);
        self.again = true;
    }

    /// The host went to another dimension, and the guest with them.
    pub(super) fn arrive_elsewhere(&mut self, world: &mut LocalWorld) {
        self.land.clear();
        self.begin_again(world);
    }

    /// The guest's game starts over with an empty inventory, its first slot in hand and full
    /// health, and waits to be told where it is.
    fn begin_again(&mut self, world: &mut LocalWorld) {
        self.packet(says::respawn(world.player.dimension));
        self.inventory.select(0);
        world.as_player(self.id, |w| (w.selected, w.sneaking) = (0, false));
        self.shown = Shown::default();
        self.health = None;
        self.digging = None;
        self.signing = None;
        self.awaiting = None;
    }

    fn start_digging(
        &mut self,
        world: &mut LocalWorld,
        pos: IVec3,
        face: u8,
        tick: u32,
        broken: &mut Vec<(IVec3, (u8, u8), i32)>,
    ) {
        if let Some(before) = self.digging.take()
            && before.done
        {
            self.show_block(world, before.at);
        }
        let at = hit(world, pos, face.min(5));
        let mut gone = None;
        self.with_held(world, |w, inventory| gone = w.dig(0, at, inventory));
        if let Some(state) = gone {
            broken.push((pos, state, self.id));
        } else {
            self.digging = Some(Digging {
                at: pos,
                since: tick,
                done: false,
            });
        }
    }

    /// The guest's game is through with a block: so is this one once `needed` of its
    /// strength is gone by the count here.
    pub(super) fn finish_digging(
        &mut self,
        world: &mut LocalWorld,
        tick: u32,
        needed: f32,
        broken: &mut Vec<(IVec3, (u8, u8), i32)>,
    ) {
        let Some(mut digging) = self.digging.take() else {
            return;
        };
        let at = digging.at;
        let middle = at.as_dvec3() + DVec3::splat(0.5);
        let state = world.terrain.block_state(at);
        if state.0 == block::AIR || !self.able(world) || !self.reaches(world, middle, DIG_REACH) {
            self.show_block(world, at);
            return;
        }
        let tool = self.inventory.held().map_or(0, |stack| stack.id);
        let strength = act(world, self.id, &mut self.inventory, |w, _| {
            let eyes = w.player.feet + DVec3::Y * crate::player::MATERIAL_EYE_HEIGHT;
            let wet = crate::interactions::eyes_in_water(&w.terrain, eyes);
            crate::registry::strength(tool, state.0, wet, w.on_ground)
        })
        .unwrap_or(0.);
        let spent = tick.wrapping_sub(digging.since) + 1;
        if strength * spent as f32 >= needed {
            let hit = hit(world, at, 1);
            let mut gone = None;
            self.with_held(world, |w, inventory| gone = w.dig(2, hit, inventory));
            if let Some(state) = gone {
                broken.push((at, state, self.id));
            }
            self.doubt_held();
        } else if strength > 0. {
            digging.done = true;
            self.digging = Some(digging);
        } else {
            self.show_block(world, at);
        }
    }

    fn places(&mut self, world: &mut LocalWorld, able: bool, pos: IVec3, face: u8) {
        let beside = pos + crate::targeting::delta(face.min(5));
        let middle = pos.as_dvec3() + DVec3::splat(0.5);
        if able && face < 6 && self.reaches(world, middle, USE_REACH) {
            let hit = hit(world, pos, face);
            // The bow has a packet of its own for the air behind the block.
            let bow = self.inventory.held().is_some_and(|stack| stack.id == 261);
            let before = [pos, beside].map(|at| world.terrain.block(at));
            if !bow || crate::placement::activates(hit.state) {
                self.with_held(world, |w, inventory| w.place(hit, inventory));
            }
            for (at, before) in [pos, beside].into_iter().zip(before) {
                let sign = |id| matches!(id, block::SIGN | block::WALL_SIGN);
                if sign(world.terrain.block(at)) && !sign(before) {
                    self.signing = Some(at);
                }
            }
        }
        // As Beta's server does: their game has shown what it thought would come of it.
        self.show_block(world, pos);
        self.show_block(world, beside);
        self.doubt_held();
    }

    /// The end of a frame: their game is told of their health, inventory and place.
    pub(super) fn settle(&mut self, world: &mut LocalWorld) {
        let id = self.id;
        let waiting = world.someone(id).is_none_or(|p| p.waiting);
        let link = &self.link;
        let mut send = |bytes| link.send(Parcel::Packet(bytes));
        let shown = &mut self.shown;
        let mut moved = false;
        let health = act(world, id, &mut self.inventory, |w, inventory| {
            let dead = w.player.health <= 0;
            let open = inventory.window.is_some() || inventory.cursor.is_some();
            if (std::mem::take(&mut w.must_close) || dead) && open {
                windows::close(w, inventory);
            }
            w.show_window(inventory);
            for message in std::mem::take(&mut w.messages) {
                send(says::chat(message));
            }
            // The world has moved them by it already.
            moved |= std::mem::take(&mut w.shove) != DVec3::ZERO;
            moved |= w.moved.take().is_some();
            let push = std::mem::take(&mut w.push);
            let knocked = w.knocked.take();
            // Where they are put, they stand still.
            if !moved && !waiting && (knocked.is_some() || push != DVec3::ZERO) {
                send(says::velocity(id, knocked.unwrap_or(w.motion) + push));
            }
            shown.update(inventory, &mut send);
            w.player.health
        });
        if waiting {
            return;
        }
        if health.is_some() && self.health != health {
            self.health = health;
            self.packet(says::health(health.unwrap_or(0).max(0)));
        }
        let forgotten = self
            .awaiting
            .is_some_and(|(_, told)| told.elapsed() > TOLD_AGAIN);
        if moved || forgotten {
            self.put(world);
        }
    }

    /// Whether they were hit since this was last asked.
    pub(super) fn hurt(&self, world: &mut LocalWorld) -> bool {
        world
            .as_player(self.id, |w| std::mem::take(&mut w.player_events))
            .is_some_and(|events| events.contains(&PlayerEvent::Hurt))
    }
}
