//! Release 1.0's End in play: the frames of a stronghold's portal and the eyes put in them or
//! thrown, the way in, the dragon and its crystals, and the way home.

use super::*;
use crate::{
    ambient_particles::Spawned,
    end::{self, Made},
    late,
    world_end::{BODY, DYING, Dragon, HEAD, HEALTH, PARTS, TAIL, Thing, WINGS},
};

/// Half the height of the world (World.field_35472_c / 2): where the way out opens.
const MIDDLE: i32 = 64;
/// Direction.field_35871_a and field_35870_b: a step the way each number faces, and
/// field_35867_f: the way to its side.
const FACING: [IVec3; 4] = [IVec3::Z, IVec3::NEG_X, IVec3::NEG_Z, IVec3::X];
const ASIDE: [usize; 4] = [1, 2, 3, 0];
/// BlockEndPortalFrame.func_40212_d: there is an eye in it.
const EYE: u8 = 4;

/// What of the End a world keeps between its ticks.
#[derive(Default)]
pub(crate) struct State {
    /// The player's body met a block of an End portal this tick.
    touched: bool,
    /// The player has gone out by the dragon's portal: the session shows the end of the game,
    /// if it has it to show, and then has them go home (`LocalWorld::leave_the_end`).
    pub(crate) won: bool,
    /// They are on their way home, and keep what they have.
    homeward: bool,
    /// When the player was last told that a mod has the End's place.
    told: Option<i64>,
}

fn wrap(mut degrees: f64) -> f64 {
    while degrees < -180. {
        degrees += 360.;
    }
    while degrees >= 180. {
        degrees -= 360.;
    }
    degrees
}

/// Vec3D.normalize.
fn normalize(v: DVec3) -> DVec3 {
    let length = f64::from(v.length() as f32);
    if length < 1e-4 { DVec3::ZERO } else { v / length }
}

/// What the dragon leaves of experience in the tick `dying` of its death: twenty thousand in
/// all (EntityDragon.func_40120_m_).
fn left_behind(dying: i32) -> i32 {
    let bit = if dying > 150 && dying % 5 == 0 { 1000 } else { 0 };
    bit + if dying == DYING { 10_000 } else { 0 }
}

impl LocalWorld {
    pub(crate) fn in_end(&self) -> bool {
        end::is(self.player.dimension)
    }

    /// World.entityJoinedWorld as the End is made. A world whose rules have no dragon has none
    /// here, and its towers their crystals all the same.
    pub(super) fn made_in_the_end(&mut self, what: Made, at: DVec3, yaw: f32) {
        let seed = self.seed_entity();
        let entity = match what {
            Made::Crystal => Entity::crystal(at, yaw, seed),
            Made::Dragon if self.rules.mobs.late.ender_dragon => Entity::dragon(at, yaw, seed),
            Made::Dragon => return,
        };
        self.add_entity(entity);
    }

    /// The dragon and the part of it that has the ID `id`: Entity.nextEntityID numbers the
    /// parts after the dragon itself.
    fn part_of_dragon(&self, id: i32) -> Option<(i32, usize)> {
        let (&dragon, entity) = self.entities.range(..id).next_back()?;
        let part = usize::try_from(id - dragon - 1).ok()?;
        (part < PARTS && entity.as_dragon().is_some()).then_some((dragon, part))
    }

    pub(super) fn tick_end_thing(&mut self, id: i32) {
        match &self.entities[&id].kind {
            Kind::End(Thing::Dragon(_)) => self.tick_dragon(id),
            Kind::End(Thing::Crystal(_)) => self.tick_crystal(id),
            Kind::End(Thing::Eye(_)) => self.tick_eye(id),
            Kind::End(Thing::Pearl(_)) => self.tick_pearl(id),
            _ => {}
        }
    }

    /// World.spawnParticle "largeexplode", seen from any distance; `small` is how much smaller
    /// it is.
    fn burst(&mut self, at: DVec3, small: f64) {
        if self.particles.len() < 4000 {
            self.particles.push((Spawned::Burst, at, DVec3::X * small));
        }
    }

    /// EntityDragon.onUpdate: Entity's and EntityLiving's counters, its death, and its living
    /// update.
    fn tick_dragon(&mut self, id: i32) {
        let mut entity = self.entities.remove(&id).expect("ticked by ID");
        let position = entity.position;
        let dragon = entity.as_dragon_mut().expect("a dragon");
        dragon.count_down();
        dragon.previous_beat = dragon.beat;
        if dragon.health <= 0 {
            self.dragon_dies(&mut entity);
            let dragon = entity.as_dragon_mut().expect("a dragon");
            let mut part = |size: f32| f64::from((dragon.rand.float() - 0.5) * size);
            let away = DVec3::new(part(8.), part(4.) + 2., part(8.));
            self.burst(position + away, 0.);
        } else {
            self.dragon_heals(&mut entity);
            self.dragon_flies(id, &mut entity);
        }
        self.entities.insert(id, entity);
    }

    /// EntityDragon.func_41011_ay: a crystal within 32 blocks gives it a half heart every
    /// tenth tick; one that goes up takes ten from its head.
    fn dragon_heals(&mut self, entity: &mut Entity) {
        let dragon = entity.as_dragon_mut().expect("a dragon");
        if std::mem::take(&mut dragon.burst) {
            dragon.crystal = None;
            self.dragon_struck(entity, HEAD, 10, None, true);
        }
        let dragon = entity.as_dragon_mut().expect("a dragon");
        if (dragon.crystal).is_some_and(|crystal| !self.entities.contains_key(&crystal)) {
            // Its chunk was left behind.
            dragon.crystal = None;
        }
        if dragon.crystal.is_some() && dragon.ticks % 10 == 0 && dragon.health < HEALTH {
            dragon.health += 1;
        }
        if dragon.rand.int(10) == 0 {
            let position = entity.position;
            let reach = crate::world_mobs::bounds(position, (16., 8.), 0.).inflate(DVec3::splat(32.));
            let nearest = (self.entities.iter())
                .filter(|(_, e)| {
                    matches!(e.kind, Kind::End(Thing::Crystal(_)))
                        && !e.dead
                        && e.bounds().intersects(reach)
                })
                .map(|(&crystal, e)| (e.position.distance_squared(position), crystal))
                .min_by(|a, b| a.0.total_cmp(&b.0));
            let dragon = entity.as_dragon_mut().expect("a dragon");
            dragon.crystal = nearest.map(|(_, crystal)| crystal);
        }
    }

    /// EntityDragon.onLivingUpdate for one that lives: it turns and flies to its goal, its
    /// parts follow, its wings throw what they meet and its head bites, and head and body
    /// break the blocks they are in.
    fn dragon_flies(&mut self, id: i32, entity: &mut Entity) {
        use std::f32::consts::PI;
        let v = entity.motion.velocity;
        let across = |v: DVec3| (v.x * v.x + v.z * v.z).sqrt();
        entity.yaw = wrap(f64::from(entity.yaw)) as f32;
        let (yaw, position) = (entity.yaw, entity.position);
        let dragon = entity.as_dragon_mut().expect("a dragon");
        let mut beat = 0.2 / (across(v) as f32 * 10. + 1.);
        beat *= 2_f64.powf(v.y) as f32;
        dragon.beat += if dragon.slowed { beat * 0.5 } else { beat };
        dragon.remember(yaw, position.y);

        // Where it was going is what it steers by; then the goal moves.
        let away = dragon.goal - position;
        let far = away.length_squared();
        if dragon.hunting {
            let feet = self.player.feet;
            (dragon.goal.x, dragon.goal.z) = (feet.x, feet.z);
            let (dx, dz) = (feet.x - position.x, feet.z - position.z);
            let above = f64::from(0.4_f32) + (dx * dx + dz * dz).sqrt() / 80. - 1.;
            dragon.goal.y = feet.y + above.min(10.);
        } else {
            dragon.goal.x += dragon.rand.gaussian() * 2.;
            dragon.goal.z += dragon.rand.gaussian() * 2.;
        }
        if dragon.lost || !(100. ..=22500.).contains(&far) {
            let player = self.life.death_time <= 20;
            Self::dragon_chooses(dragon, position, player);
        }
        let climb = (away.y / f64::from(across(away) as f32))
            .clamp(-f64::from(0.6_f32), f64::from(0.6_f32));
        // The division is by nothing only right over the goal.
        let climb = if climb.is_nan() { 0. } else { climb };
        let mut v = v;
        v.y += climb * f64::from(0.1_f32);
        let heading = 180. - away.x.atan2(away.z) * 180. / f64::from(PI);
        let turn = wrap(heading - f64::from(yaw)).clamp(-50., 50.);
        let radians = yaw * PI / 180.;
        let ahead = normalize(dragon.goal - position);
        let facing = normalize(DVec3::new(
            f64::from(java_sin(radians)),
            v.y,
            f64::from(-java_cos(radians)),
        ));
        let toward = ((facing.dot(ahead) + 0.5) as f32 / 1.5).max(0.);
        dragon.turning *= 0.8;
        let slow = across(v) as f32 + 1.;
        let speed = (across(v) + 1.).min(40.);
        dragon.turning = (f64::from(dragon.turning)
            + turn * (f64::from(0.7_f32) / speed / f64::from(slow))) as f32;
        let (turning, slowed) = (dragon.turning, dragon.slowed);
        entity.yaw = yaw + turning * 0.1;
        entity.motion.velocity = v;
        let ease = (2. / (speed + 1.)) as f32;
        entity.push_flying(0., -1., 0.06 * (toward * ease + (1. - ease)));
        let v = entity.motion.velocity;
        entity.position += if slowed { v * f64::from(0.8_f32) } else { v };
        let glide = 0.8 + 0.15 * ((normalize(v).dot(facing) + 1.) as f32 / 2.);
        entity.motion.velocity =
            DVec3::new(v.x * f64::from(glide), v.y * f64::from(0.91_f32), v.z * f64::from(glide));

        // The parts. The head is where it was till the wings and the head have struck.
        let (yaw, position) = (entity.yaw, entity.position);
        let dragon = entity.as_dragon_mut().expect("a dragon");
        let (five, ten, now) = (dragon.was(5), dragon.was(10), dragon.was(0));
        let tilt = (five.1 - ten.1) as f32 * 10. / 180. * PI;
        let (level, dip) = (java_cos(tilt), -java_sin(tilt));
        let radians = yaw * PI / 180.;
        let (sin, cos) = (java_sin(radians), java_cos(radians));
        let at = |x: f32, y: f64, z: f32| {
            DVec3::new(
                position.x + f64::from(x),
                position.y + y,
                position.z + f64::from(z),
            )
        };
        dragon.parts[BODY] = at(sin * 0.5, 0., -cos * 0.5);
        dragon.parts[WINGS] = at(cos * 4.5, 2., sin * 4.5);
        dragon.parts[WINGS + 1] = at(-cos * 4.5, 2., -sin * 4.5);
        // maxHurtTime, which Release 1.0 looks at here, is never 0 again once a dragon has been
        // hurt: from then on it does no harm till it is read from the world anew.
        if !dragon.stung {
            let wing = |part| {
                let bb = dragon.part_box(part).inflate(DVec3::new(4., 2., 4.));
                bb.offset(DVec3::Y * -2.)
            };
            let (left, right) = (wing(WINGS), wing(WINGS + 1));
            let bite = dragon.part_box(HEAD).inflate(DVec3::ONE);
            let body = dragon.part_box(BODY);
            let middle = (body.min + body.max) / 2.;
            self.dragon_flings(left, middle);
            self.dragon_flings(right, middle);
            self.dragon_bites(id, position, bite);
        }
        let dragon = entity.as_dragon_mut().expect("a dragon");
        let sway = radians - dragon.turning * 0.01;
        dragon.parts[HEAD] = at(
            java_sin(sway) * 5.5 * level,
            (now.1 - five.1) + f64::from(dip * 5.5),
            -java_cos(sway) * 5.5 * level,
        );
        for i in 0..3 {
            let then = dragon.was(12 + i * 2);
            let bend = radians + wrap(then.0 - five.0) as f32 * PI / 180.;
            let (near, out) = (1.5_f32, (i + 1) as f32 * 2.);
            dragon.parts[TAIL + i as usize] = at(
                -(sin * near + java_sin(bend) * out) * level,
                (then.1 - five.1) - f64::from((out + near) * dip) + 1.5,
                (cos * near + java_cos(bend) * out) * level,
            );
        }
        let (head, body) = (dragon.part_box(HEAD), dragon.part_box(BODY));
        let caught = self.dragon_breaks(entity, head) | self.dragon_breaks(entity, body);
        entity.as_dragon_mut().expect("a dragon").slowed = caught;
    }

    /// EntityDragon.func_41006_aA: after the player, or off to a place over the island.
    fn dragon_chooses(dragon: &mut Dragon, position: DVec3, player: bool) {
        dragon.lost = false;
        if dragon.rand.int(2) == 0 && player {
            dragon.rand.int(1);
            dragon.hunting = true;
            return;
        }
        loop {
            let y = 70. + dragon.rand.float() * 50.;
            let x = dragon.rand.float() * 120. - 60.;
            let z = dragon.rand.float() * 120. - 60.;
            dragon.goal = DVec3::new(x.into(), y.into(), z.into());
            if dragon.goal.distance_squared(position) > 100. {
                break;
            }
        }
        dragon.hunting = false;
    }

    /// EntityDragon.func_41008_a: a wing throws what lives away from the body, and up.
    fn dragon_flings(&mut self, reach: BoundingBox, middle: DVec3) {
        let thrown = |at: DVec3| {
            let (dx, dz) = (at.x - middle.x, at.z - middle.z);
            let near = dx * dx + dz * dz;
            let push = DVec3::new(dx / near * 4., f64::from(0.2_f32), dz / near * 4.);
            push.is_finite().then_some(push).unwrap_or_default()
        };
        let mut near = Vec::new();
        self.entities.solid_near(reach, &mut near);
        for id in near {
            let living = |e: &Entity| e.living().is_some() && e.bounds().intersects(reach);
            if let Some(mob) = self.entities.get_mut_if(id, living) {
                mob.motion.velocity += thrown(mob.position);
            }
        }
        if self.life.death_time <= 20 && self.player_box().intersects(reach) {
            self.push += thrown(self.player.feet);
        }
    }

    /// EntityDragon.func_41009_b: its head takes five hearts from what lives.
    fn dragon_bites(&mut self, id: i32, position: DVec3, reach: BoundingBox) {
        let by = Attacker {
            at: position,
            who: Some(Target::Entity(id)),
        };
        let mut near = Vec::new();
        self.entities.solid_near(reach, &mut near);
        near.retain(|id| {
            (self.entities.get(id))
                .is_some_and(|e| e.living().is_some() && e.bounds().intersects(reach))
        });
        for mob in near {
            let target = Target::Entity(mob);
            crate::world_mobs::Surroundings::hit(self, target, Some(by), 10, false);
        }
        if self.life.death_time <= 20 && self.player_box().intersects(reach) {
            // The difficulty makes nothing of it: EntityDragon is no EntityMob.
            self.attack_by(Some(by), 10, false);
        }
    }

    /// EntityDragon.func_40158_a: the blocks in the box go, but obsidian, end stone and
    /// bedrock, which hold it up. Whether there were any of those.
    fn dragon_breaks(&mut self, entity: &mut Entity, bb: BoundingBox) -> bool {
        let (min, max) = (bb.min.floor().as_ivec3(), bb.max.floor().as_ivec3());
        let (mut held, mut broke) = (false, false);
        for x in min.x..=max.x {
            for y in min.y.max(0)..=max.y.min(127) {
                for z in min.z..=max.z {
                    let p = IVec3::new(x, y, z);
                    match self.terrain.block(p) {
                        block::AIR => {}
                        block::OBSIDIAN | block::BEDROCK | late::END_STONE => held = true,
                        _ => {
                            broke = true;
                            self.set_block(p, block::AIR, 0);
                        }
                    }
                }
            }
        }
        if broke {
            let rand = &mut entity.as_dragon_mut().expect("a dragon").rand;
            let at = [(); 3].map(|_| f64::from(rand.float()));
            let at = bb.min + (bb.max - bb.min) * DVec3::from_array(at);
            self.burst(at, 0.);
        }
        held
    }

    /// EntityDragon.func_40156_a, by way of DragonPart.attackEntityFrom: a hit on any part but
    /// the head does a quarter and one, it turns aside, and only the player and explosions
    /// hurt it.
    fn dragon_struck(
        &mut self,
        entity: &mut Entity,
        part: usize,
        amount: i32,
        by: Option<Attacker>,
        blast: bool,
    ) {
        let amount = if part == HEAD { amount } else { amount / 4 + 1 };
        let radians = entity.yaw * std::f32::consts::PI / 180.;
        let position = entity.position;
        let dragon = entity.as_dragon_mut().expect("a dragon");
        let mut near = || f64::from((dragon.rand.float() - 0.5) * 2.);
        let x = near();
        let y = f64::from(dragon.rand.float() * 3.) + 1.;
        let z = f64::from((dragon.rand.float() - 0.5) * 2.);
        dragon.goal = position
            + DVec3::new(
                f64::from(java_sin(radians) * 5.) + x,
                y,
                f64::from(-java_cos(radians) * 5.) + z,
            );
        dragon.hunting = false;
        let player = by.is_some_and(|by| by.who == Some(Target::Player));
        if !player && !blast {
            return;
        }
        let (hurt, fresh) = dragon.hurt(amount);
        if !hurt || !fresh {
            return;
        }
        // The default voice of everything that lives: Release 1.0's dragon has none of its own.
        let pitch = (dragon.rand.float() - dragon.rand.float()) * 0.2 + 1.;
        let sound = crate::sound_rules::Sound::new("damage.hurtflesh", 1., pitch, position);
        self.sound(sound);
        // EntityLiving.knockBack.
        if let Some(by) = by.filter(|_| !blast) {
            let (dx, dz) = (by.at.x - position.x, by.at.z - position.z);
            let length = f64::from((dx * dx + dz * dz).sqrt() as f32);
            if length > 0.01 {
                let push = f64::from(0.4_f32);
                let v = &mut entity.motion.velocity;
                *v /= 2.;
                v.x -= dx / length * push;
                v.y = (v.y + push).min(push);
                v.z -= dz / length * push;
            }
        }
    }

    /// EntityDragon.func_40120_m_: ten seconds of rising and turning, shedding experience, and
    /// then the way out, where it is, with its egg on it.
    fn dragon_dies(&mut self, entity: &mut Entity) {
        let at = entity.position;
        let dragon = entity.as_dragon_mut().expect("a dragon");
        dragon.dying += 1;
        let dying = dragon.dying;
        if (180..=DYING).contains(&dying) {
            let mut part = |size: f32| f64::from((dragon.rand.float() - 0.5) * size);
            let away = DVec3::new(part(8.), part(4.) + 2., part(8.));
            // "hugeexplosion" (EntityHugeExplodeFX): eight ticks of six bursts, ever smaller.
            // They are all of this tick here.
            for i in 0..12 {
                let mut near = || (self.math.double() - self.math.double()) * 4.;
                let about = DVec3::new(near(), near(), near());
                self.burst(at + away + about, f64::from(i % 8) / 8.);
            }
        }
        let left = left_behind(dying);
        if left > 0 {
            self.drop_experience(at, left);
        }
        entity.position.y += f64::from(0.1_f32);
        entity.yaw += 20.;
        entity.motion.velocity = DVec3::ZERO;
        if dying >= DYING {
            let middle = entity.position.floor().as_ivec3();
            self.open_the_way_out(middle.x, middle.z, true);
            entity.dead = true;
        }
    }

    /// EntityDragon.func_41012_a: a basin of bedrock halfway up the world, full of portal, the
    /// air over it cleared, and in the middle a pillar with torches, and the egg on its top.
    pub(super) fn open_the_way_out(&mut self, x: i32, z: i32, egg: bool) {
        for y in MIDDLE - 1..=MIDDLE + 32 {
            for dx in -4..=4 {
                for dz in -4..=4 {
                    let far = f64::from(((dx * dx + dz * dz) as f32).sqrt());
                    if far > 3.5 {
                        continue;
                    }
                    let inside = far <= 2.5;
                    let id = match y.cmp(&MIDDLE) {
                        std::cmp::Ordering::Less if !inside => continue,
                        std::cmp::Ordering::Less => block::BEDROCK,
                        std::cmp::Ordering::Greater => block::AIR,
                        std::cmp::Ordering::Equal if inside => late::END_PORTAL,
                        std::cmp::Ordering::Equal => block::BEDROCK,
                    };
                    self.set_block(IVec3::new(x + dx, y, z + dz), id, 0);
                }
            }
        }
        let at = |dx: i32, dy: i32, dz: i32| IVec3::new(x + dx, MIDDLE + dy, z + dz);
        for dy in 0..3 {
            self.set_block(at(0, dy, 0), block::BEDROCK, 0);
        }
        // Each holds on to the pillar beside it (BlockTorch.onBlockAdded).
        for (dx, dz, side) in [(-1, 0, 2), (1, 0, 1), (0, -1, 4), (0, 1, 3)] {
            self.set_block(at(dx, 2, dz), block::TORCH, side);
        }
        self.set_block(at(0, 3, 0), block::BEDROCK, 0);
        if egg {
            self.set_block(at(0, 4, 0), late::DRAGON_EGG, 0);
        }
    }

    /// EntityEnderCrystal.onUpdate: it turns, and burns the block it is in.
    fn tick_crystal(&mut self, id: i32) {
        let entity = self.entities.get_mut(&id).expect("ticked by ID");
        if let Kind::End(Thing::Crystal(spin)) = &mut entity.kind {
            *spin = spin.wrapping_add(1);
        }
        let p = entity.position.floor().as_ivec3();
        if self.terrain.block(p) != block::FIRE {
            self.set_block(p, block::FIRE, 0);
        }
    }

    /// EntityEnderCrystal.attackEntityFrom: any hit at all, and it goes up.
    fn burst_crystal(&mut self, id: i32) {
        let crystal = |e: &Entity| matches!(e.kind, Kind::End(Thing::Crystal(_)));
        if !self.entities.get(&id).is_some_and(crystal) {
            return;
        }
        let entity = self.entities.remove(&id).expect("checked");
        self.gone.push((id, false));
        // The chunk it stood in is saved without it.
        self.modified
            .insert(chunk_of(entity.position.floor().as_ivec3()));
        let fed: Vec<i32> = (self.entities.iter())
            .filter(|(_, e)| e.as_dragon().is_some_and(|d| d.crystal == Some(id)))
            .map(|(&dragon, _)| dragon)
            .collect();
        for dragon in fed {
            if let Some(dragon) = (self.entities.get_mut(&dragon)).and_then(Entity::as_dragon_mut) {
                dragon.burst = true;
            }
        }
        self.explode(entity.position, 6., None, false);
    }

    /// attackEntityFrom for a dragon's part or a crystal: whether it was hit, or `None` for
    /// an ID that is neither.
    pub(super) fn hit_the_end(
        &mut self,
        id: i32,
        by: Option<Attacker>,
        amount: i32,
    ) -> Option<bool> {
        if let Some((dragon, part)) = self.part_of_dragon(id) {
            let mut entity = self.entities.remove(&dragon)?;
            self.dragon_struck(&mut entity, part, amount, by, false);
            self.entities.insert(dragon, entity);
            return Some(true);
        }
        match self.entities.get(&id)?.kind {
            Kind::End(Thing::Crystal(_)) => {
                self.burst_crystal(id);
                Some(true)
            }
            // EntityDragonBase.attackEntityFrom and Entity's are false.
            Kind::End(_) => Some(false),
            _ => None,
        }
    }

    /// EntityPlayer.attackTargetEntityWithCurrentItem on a dragon's part or a crystal. Neither
    /// is an EntityLiving, so the item in the hand does not wear. Whether `id` was one.
    pub(super) fn strike_the_end(&mut self, id: i32, inventory: &Inventory) -> bool {
        let part = self.part_of_dragon(id).is_some();
        if !part && !self.entities.get(&id).is_some_and(|e| matches!(e.kind, Kind::End(_))) {
            return false;
        }
        if self.player.health > 0 {
            let mut damage = self.strike(inventory.slots[36 + usize::from(inventory.selected)]);
            if self.cheats.instant_kill {
                damage = i32::MAX;
            }
            let by = Attacker {
                at: self.eyes(),
                who: Some(Target::Player),
            };
            self.hit_the_end(id, Some(by), damage);
            self.exhaust(0.3);
        }
        true
    }

    /// An explosion on what is the End's: `blast` is how much it does to a box about a place,
    /// and the push. Each part of the dragon is hit by itself.
    pub(super) fn blast_the_end(
        &mut self,
        id: i32,
        blast: &dyn Fn(&Terrain, DVec3, BoundingBox) -> Option<(i32, DVec3)>,
    ) {
        let Some(entity) = self.entities.get(&id) else {
            return;
        };
        if matches!(entity.kind, Kind::End(Thing::Crystal(_))) {
            if blast(&self.terrain, entity.position, entity.bounds()).is_some() {
                self.burst_crystal(id);
            }
            return;
        }
        let mut entity = self.entities.remove(&id).expect("checked");
        let parts = entity.as_dragon().map(|dragon| {
            std::array::from_fn::<_, PARTS, _>(|part| (dragon.parts[part], dragon.part_box(part)))
        });
        for (part, (at, bb)) in parts.into_iter().flatten().enumerate() {
            if let Some((damage, _)) = blast(&self.terrain, at, bb) {
                self.dragon_struck(&mut entity, part, damage, None, true);
            }
        }
        if let Kind::End(thing) = &entity.kind
            && let Some((_, push)) = blast(&self.terrain, entity.position, thing.bounds(entity.position))
        {
            entity.motion.velocity += push;
        }
        self.entities.insert(id, entity);
    }

    /// EntityEnderEye.onUpdate: it bends its way to where it is going, and after eighty ticks
    /// falls as an item, or one time in five is gone.
    fn tick_eye(&mut self, id: i32) {
        let entity = self.entities.get_mut(&id).expect("ticked by ID");
        entity.position += entity.motion.velocity;
        let (at, mut v) = (entity.position, entity.motion.velocity);
        let across = (v.x * v.x + v.z * v.z).sqrt() as f32;
        let bounds = entity.bounds();
        let Kind::End(Thing::Eye(eye)) = &mut entity.kind else {
            return;
        };
        let (dx, dz) = (eye.goal.x - at.x, eye.goal.z - at.z);
        let far = (dx * dx + dz * dz).sqrt() as f32;
        let way = f64::from(dz.atan2(dx) as f32);
        let mut speed = f64::from(across) + f64::from(far - across) * 0.0025;
        if far < 1. {
            speed *= 0.8;
            v.y *= 0.8;
        }
        (v.x, v.z) = (way.cos() * speed, way.sin() * speed);
        let up = if at.y < eye.goal.y { 1. } else { -1. };
        v.y += (up - v.y) * f64::from(0.015_f32);
        eye.ticks += 1;
        let (gone, drops) = (eye.ticks > 80, eye.drops);
        let mut near = || eye.rand.double() * 0.6 - 0.3;
        let drift = DVec3::new(near(), -0.5, near());
        entity.motion.velocity = v;
        entity.dead = gone;
        let behind = at - v * 0.25;
        if crate::movement_environment::water_current_box(&self.terrain, bounds).0 {
            for _ in 0..4 {
                self.particle(Spawned::Bubble, behind, v);
            }
        } else {
            self.particle(Spawned::Portal, behind + drift, v);
        }
        if gone && drops {
            let eye = ItemStack {
                id: late::EYE_OF_ENDER,
                count: 1,
                damage: 0,
                enchants: Default::default(),
            };
            self.new_item(at, eye, None, 0);
        } else if gone {
            // RenderGlobal.playAuxSFX 2003: two rings of the portal's motes drawn in to it.
            let p = (at + 0.5).floor();
            let middle = p + DVec3::new(0.5, 0., 0.5);
            for i in 0..40 {
                let (sin, cos) = (f64::from(i) * std::f64::consts::PI / 20.).sin_cos();
                let from = middle + DVec3::new(cos * 5., -0.4, sin * 5.);
                for speed in [-5., -7.] {
                    let v = DVec3::new(cos * speed, 0., sin * speed);
                    self.particle(Spawned::Portal, from, v);
                }
            }
        }
    }

    /// EntityEnderPearl: a snowball's flight. Where it hits, whoever threw it is set down,
    /// and is hurt by the fall.
    fn tick_pearl(&mut self, id: i32) {
        // It flies as a snowball (EntityThrowable), and for its tick is one.
        let entity = self.entities.get_mut(&id).expect("ticked by ID");
        let kind = std::mem::replace(&mut entity.kind, Kind::Tnt { fuse: 0 });
        let Kind::End(Thing::Pearl(flight)) = kind else {
            entity.kind = kind;
            return;
        };
        let thrower = flight.owner;
        entity.kind = Kind::Thrown { egg: false, flight };
        let from = entity.position;
        self.tick_thrown(id);
        let Some(entity) = self.entities.get_mut(&id) else {
            return;
        };
        let kind = std::mem::replace(&mut entity.kind, Kind::Tnt { fuse: 0 });
        if let Kind::Thrown { flight, .. } = kind {
            entity.kind = Kind::End(Thing::Pearl(flight));
        }
        if !entity.dead || from.y < -64. {
            return;
        }
        for _ in 0..32 {
            let up = DVec3::Y * (self.math.double() * 2.);
            let v = DVec3::new(self.math.gaussian(), 0., self.math.gaussian());
            self.particle(Spawned::Portal, from + up, v);
        }
        if thrower == Some(Target::Player) && self.player.health > 0 {
            // Off whatever they ride: it goes on without them.
            if let Some(mount) = self.vehicle.take().and_then(|v| self.entities.get_mut(&v)) {
                mount.rider = None;
            }
            self.player.feet = from;
            self.moved = Some(from);
            self.softened = true;
            self.attack_from(None, 5, false, life::Source::Within);
        }
    }

    /// ItemEnderPearl and ItemEnderEye.onItemRightClick. Whether the item was one of them.
    pub(super) fn use_ender_item(&mut self, slot: &mut Option<ItemStack>) -> bool {
        let Some(stack) = slot.filter(|_| late::known()) else {
            return false;
        };
        let feet = self.player.feet;
        let eyes = feet + DVec3::Y * f64::from(1.62_f32);
        let bow = |world: &mut Self| {
            let pitch = 0.4 / (world.item_random.float() * 0.4 + 0.8);
            let sound = crate::sound_rules::Sound::new("random.bow", 0.5, pitch, feet);
            world.sound(sound);
        };
        match stack.id {
            // Creative mode throws none.
            late::ENDER_PEARL if !self.creative => {
                take_one(slot);
                bow(self);
                let seed = self.seed_entity();
                let eyes = eyes + DVec3::Y * f64::from(0.12_f32);
                let pearl = Entity::pearl(eyes, self.player.yaw, self.player.pitch, seed);
                self.add_entity(pearl);
            }
            late::ENDER_PEARL => {}
            late::EYE_OF_ENDER => {
                let frame = self.look_ray(false).is_some_and(|hit| {
                    late::is(self.terrain.block(hit.pos), late::END_PORTAL_FRAME)
                });
                if frame {
                    return true;
                }
                // World.func_40477_b: only the Overworld has strongholds to fly to.
                let at = eyes.as_ivec3();
                let Some(there) =
                    crate::worldgen::structures::nearest_stronghold(&self.generator, at)
                else {
                    return true;
                };
                let seed = self.seed_entity();
                self.add_entity(Entity::eye(eyes, there.as_dvec3(), seed));
                bow(self);
                self.effects.push((1002, at, 0));
                take_one(slot);
            }
            _ => return false,
        }
        true
    }

    /// ItemEnderEye.onItemUse: an eye goes into an empty frame of an End portal, and the last
    /// of the twelve opens it. Whether it went in.
    pub(super) fn fill_frame(&mut self, p: IVec3, slot: &mut Option<ItemStack>) -> bool {
        let (id, meta) = self.terrain.block_state(p);
        if !late::is(id, late::END_PORTAL_FRAME) || meta & EYE != 0 {
            return false;
        }
        self.blocks(|b| b.set_meta_notify(p, meta + EYE));
        take_one(slot);
        for _ in 0..16 {
            let mut inside = || f64::from((5. + self.item_random.float() * 6.) / 16.);
            let at = p.as_dvec3() + DVec3::new(inside(), 0.8125, inside());
            self.particle(Spawned::Smoke, at, DVec3::ZERO);
        }
        let (across, along) = {
            let facing = usize::from(meta & 3);
            (FACING[facing], FACING[ASIDE[facing]])
        };
        // Whether there is a frame at a place, and an eye in it.
        let filled = |world: &Self, q: IVec3| {
            let (id, meta) = world.terrain.block_state(q);
            (id == late::END_PORTAL_FRAME).then_some(meta & EYE != 0)
        };
        // The side it is in: from the first frame of its row to the last, all with eyes.
        let row: Vec<(i32, bool)> = (-2..=2)
            .filter_map(|i| Some((i, filled(self, p + along * i)?)))
            .collect();
        let (Some(&(first, _)), Some(&(last, _))) = (row.first(), row.last()) else {
            return true;
        };
        if row.iter().any(|&(_, eye)| !eye) || last != first + 2 {
            return true;
        }
        let opposite = (first..=last).map(|i| along * i + across * 4);
        let sides = [first - 1, last + 1]
            .into_iter()
            .flat_map(|i| (1..=3).map(move |j| along * i + across * j));
        let whole = (opposite.chain(sides)).all(|q| filled(self, p + q) == Some(true));
        // BlockEndPortal.onBlockAdded: it holds nowhere but in the Overworld.
        if whole && self.player.dimension == 0 {
            for i in first..=last {
                for j in 1..=3 {
                    let q = p + along * i + across * j;
                    self.set_block(q, late::END_PORTAL, 0);
                }
            }
        }
        true
    }

    /// BlockEndPortal.onEntityCollidedWithBlock for the player, on foot.
    pub(super) fn touch_end_portal(&mut self, blocks: &[IVec3]) {
        if self.vehicle.is_none()
            && self.player.health > 0
            && (blocks.iter()).any(|&p| late::is(self.terrain.block(p), late::END_PORTAL))
        {
            self.the_end.touched = true;
        }
    }

    /// The end of a tick, for the End: whoever stands in a portal goes through it, and a world
    /// whose rules have no dragon to open the way out has it open.
    pub(super) fn tick_the_end(&mut self) -> Result<()> {
        if self.in_end() && !self.rules.mobs.late.ender_dragon {
            let known = |x: i32, z: i32| self.terrain.chunks.contains_key(&(x, z));
            let ready = known(0, 0) && known(-1, 0) && known(0, -1) && known(-1, -1);
            let pillar = IVec3::new(0, MIDDLE + 3, 0);
            let dragon = self.entities.values().any(|e| e.as_dragon().is_some());
            if ready && !dragon && self.terrain.block(pillar) != block::BEDROCK {
                self.open_the_way_out(0, 0, false);
            }
        }
        if !std::mem::take(&mut self.the_end.touched) {
            return Ok(());
        }
        if self.in_end() {
            self.must_close = true;
            self.the_end.won = true;
            return Ok(());
        }
        if crate::content::dimension(end::DIMENSION).is_some() || !self.rules.worldgen.end {
            // Once in a while, not at every tick of standing in it.
            if (self.the_end.told).is_none_or(|told| (self.time - told).abs() >= 200) {
                self.the_end.told = Some(self.time);
                self.messages.push(if self.rules.worldgen.end {
                    "A mod has dimension 1 for its own, so this portal leads nowhere. Turn the \
                     mod off to go to the End."
                } else {
                    "This world was made without the End, so this portal leads nowhere."
                });
            }
            return Ok(());
        }
        self.enter_the_end()
    }

    /// EntityPlayerSP.func_40182_b and Minecraft.usePortal(1), "Entering the End".
    pub(crate) fn enter_the_end(&mut self) -> Result<()> {
        self.must_close = true;
        let feet = self.player.feet;
        let pitch = self.player_random.float() * 0.4 + 0.8;
        let sound = crate::sound_rules::Sound::new("portal.travel", 1., pitch, feet);
        self.sound(sound);
        self.leave_to(end::DIMENSION, end::ENTRANCE.as_dvec3())?;
        (self.player.yaw, self.player.pitch) = (90., 0.);
        self.building.push(Building {
            next: 0,
            title: "Entering the End",
            centre: self.player.feet,
            arrive: Arrival::End,
        });
        Ok(())
    }

    /// Teleporter.placeInPortal in the End: five by five of obsidian with room over it, made
    /// anew for every arrival. Minecraft.usePortal has raised posY by yOffset twice by then,
    /// so it is two blocks over the entrance.
    pub(super) fn arrive_in_the_end(&mut self) {
        let raised = f64::from(end::ENTRANCE.y) + f64::from(1.62_f32) * 2.;
        let at = end::ENTRANCE.with_y(raised.floor() as i32 - 1);
        for x in -2..=2 {
            for z in -2..=2 {
                for y in -1..3 {
                    let id = if y < 0 { block::OBSIDIAN } else { block::AIR };
                    self.set_block(at + IVec3::new(x, y, z), id, 0);
                }
            }
        }
        self.player.feet = at.as_dvec3();
        self.player.pitch = 0.;
        self.knocked = Some(DVec3::ZERO);
        self.moved = Some(self.player.feet);
        self.softened = true;
    }

    /// GuiWinGame.func_41041_e: out of the End as from a death, to the bed or the spawn
    /// (Minecraft.respawn), but the player keeps what they have.
    pub(crate) fn leave_the_end(&mut self) -> Result<()> {
        self.the_end.won = false;
        self.the_end.homeward = true;
        let gone = self.respawn();
        self.the_end.homeward = false;
        gone?;
        (self.motion, self.knocked) = (DVec3::ZERO, Some(DVec3::ZERO));
        self.moved = Some(self.player.feet);
        self.softened = true;
        Ok(())
    }

    /// EntityPlayer.func_41014_d: whoever comes home from the End is who they were `before`,
    /// but for where they stand and how they got there.
    pub(super) fn keep_from_the_end(&mut self, before: PlayerData) {
        if !self.the_end.homeward {
            return;
        }
        let new = std::mem::replace(&mut self.player, before);
        let player = &mut self.player;
        (player.feet, player.yaw, player.pitch) = (new.feet, new.yaw, new.pitch);
        (player.dimension, player.spawn_bed) = (new.dimension, new.spawn_bed);
        (player.fire, player.air, player.fall_distance) = (new.fire, new.air, new.fall_distance);
        (player.motion, player.on_ground) = (new.motion, new.on_ground);
        player.using = None;
    }
}

#[cfg(test)]
pub(crate) mod tests;
