//! The mobs of Beta 1.8 and Release 1.0 that live on the land: EntityEnderman, EntitySilverfish,
//! EntityCaveSpider, EntityMooshroom, EntitySnowman and EntityVillager, as Release 1.0 has them,
//! and what its cows, chickens and zombies leave (`Group::Meats`).

use super::*;
use crate::{
    gameplay::effects::Effect,
    late::{self, Group},
};

/// What these mobs keep beside what every mob does.
#[derive(Clone, Debug, Default)]
pub(crate) struct Late {
    /// EntityEnderman.getCarried and getCarryingData: a block and its metadata, 0 for none.
    pub(crate) carried: (u8, u8),
    /// EntityEnderman.isAttacking, which opens its jaw.
    pub(crate) attacking: bool,
    /// EntityEnderman.field_35185_e: the ticks in a row it has been stared at.
    stared: i32,
    teleport_delay: i32,
    /// EntityEnderman's own moveSpeed, which changes as it goes.
    speed: f32,
    /// EntitySilverfish.field_35189_a: ticks until it calls the others out of the stone.
    call: i32,
    /// EntityVillager's profession: a farmer (0), librarian, priest, smith or butcher.
    pub(crate) profession: i32,
}

/// What these mobs need from the world beyond `Surroundings`.
pub(crate) trait LateWorld {
    /// EntityPlayer.getLook(1.0F), and the item id on the player's head.
    fn gaze(&self) -> DVec3;
    fn helmet(&self) -> Option<u16>;
    /// World.setBlockAndMetadataWithNotify, and World.blockExists.
    fn put_block(&mut self, p: IVec3, id: u8, meta: u8);
    fn block_exists(&self, p: IVec3) -> bool;
    /// World.playAuxSFX.
    fn aux_effect(&mut self, id: i32, p: IVec3, data: i32);
    /// BlockSilverfish.onBlockDestroyedByPlayer.
    fn free_silverfish(&mut self, p: IVec3);
    /// EntityPlayer.addPotionEffect.
    fn poison_player(&mut self, effect: Effect, ticks: i32, amplifier: u8);
    /// The biome's own temperature at a column (BiomeGenBase.temperature), and the blended one
    /// WorldChunkManager.func_35554_b gives.
    fn warmth(&self, x: i32, z: i32) -> (f32, f32);
    /// World.getEntitiesWithinAABB(EntityMob.class).
    fn monsters_in(&self, bb: BoundingBox) -> Vec<i32>;
}

/// EntityEnderman.canCarryBlocks.
fn carries(id: u8) -> bool {
    matches!(
        id,
        block::GRASS
            | block::DIRT
            | block::SAND
            | block::GRAVEL
            | block::DANDELION
            | block::POPPY
            | block::BROWN_MUSHROOM
            | block::RED_MUSHROOM
            | block::TNT
            | block::CACTUS
            | block::CLAY
            | block::PUMPKIN
    ) || late::is(id, late::MELON_BLOCK)
        || late::is(id, late::MYCELIUM)
}

/// Block.renderAsNormalBlock: a whole cube to look at, or soul sand, and no piston.
fn whole(terrain: &Terrain, p: IVec3) -> bool {
    let id = terrain.block(p);
    let full = |b: BoundingBox| b.min == p.as_dvec3() && b.max == p.as_dvec3() + DVec3::ONE;
    id == block::SOULSAND
        || !matches!(id, block::PISTON | block::STICKY_PISTON | block::PISTON_EXT)
            && terrain.collision(p).any(full)
}

/// BlockSilverfish.getPosingIdByMetadata and func_35304_f: the metadata of the silverfish's
/// stone that looks like this block, if there is one.
fn hides_in(id: u8) -> Option<u8> {
    match id {
        block::STONE => Some(0),
        block::COBBLESTONE => Some(1),
        _ => late::is(id, late::STONE_BRICK).then_some(2),
    }
}

/// EntityLiving.canDespawn is false for a snow golem and a villager.
pub(super) fn stays(species: Species) -> bool {
    matches!(species, Species::SnowGolem | Species::Villager)
}

fn item(id: u16) -> ItemStack {
    ItemStack {
        id,
        count: 1,
        damage: 0,
        enchants: Default::default(),
    }
}

/// Vec3D.normalize, whose length goes through a float.
fn unit(v: DVec3) -> DVec3 {
    let length = f64::from(v.length() as f32);
    if length < 1e-4 {
        DVec3::ZERO
    } else {
        v / length
    }
}

impl Species {
    /// One of the mobs of this file, which wander and age as Release 1.0's do.
    pub(crate) fn late(self) -> bool {
        matches!(
            self,
            Self::Enderman
                | Self::Silverfish
                | Self::CaveSpider
                | Self::Mooshroom
                | Self::SnowGolem
                | Self::Villager
                | Self::Blaze
                | Self::MagmaCube
        )
    }
    /// EntityLiving.getMaxHealth of these.
    pub(super) fn late_health(self) -> Option<i32> {
        Some(match self {
            Self::Enderman => 40,
            Self::Silverfish => 8,
            Self::CaveSpider => 12,
            Self::Mooshroom => 10,
            Self::SnowGolem => 4,
            Self::Villager => 20,
            _ => return None,
        })
    }
}

impl Living {
    /// EntityLiving.moveSpeed, which an enderman changes as it goes.
    pub(super) fn walk_speed(&self) -> f32 {
        match self.species {
            Species::Enderman => self.late.speed,
            species => species.speed(),
        }
    }

    /// The DataWatcher bytes the renderer draws these by: an enderman's block (16), its
    /// metadata (17) and whether it attacks (19), and a villager's profession (16).
    pub(crate) fn late_bytes(&self) -> [(u8, u8); 3] {
        let late = &self.late;
        match self.species {
            Species::Villager => [(16, late.profession.clamp(-1, 5) as u8), (17, 0), (19, 0)],
            _ => [
                (16, late.carried.0),
                (17, late.carried.1),
                (19, late.attacking.into()),
            ],
        }
    }

    /// The kind's writeEntityToNBT.
    pub(super) fn late_nbt(&self, fields: &mut Vec<(&str, Tag)>) {
        match self.species {
            Species::Enderman => fields.extend([
                ("carried", Tag::Short(self.late.carried.0.into())),
                ("carriedData", Tag::Short(self.late.carried.1.into())),
            ]),
            Species::Villager => fields.push(("Profession", Tag::Int(self.late.profession))),
            _ => {}
        }
    }

    /// The kind's readEntityFromNBT. A block that is none is not carried.
    pub(super) fn read_late(&mut self, tag: &Tag) {
        match self.species {
            Species::Enderman => {
                let id = (tag.short("carried") & 255) as u8;
                if crate::registry::block(id).is_some() {
                    self.late.carried = (id, (tag.short("carriedData") & 15) as u8);
                }
            }
            Species::Villager => self.late.profession = tag.int("Profession"),
            _ => {}
        }
    }
}

impl Entity {
    /// The start of the kind's onUpdate and EntityLiving.onEntityUpdate's own countdown.
    pub(super) fn late_start(&mut self) {
        let yaw = self.yaw;
        let l = self.living_mut();
        // EntitySilverfish.onUpdate.
        if l.species == Species::Silverfish {
            l.body_yaw = yaw;
        }
    }

    /// Entity.isWet: in water, or out in the rain.
    fn wet(&self, world: &mut impl Surroundings) -> bool {
        self.living().expect("a mob").in_water
            || world.rained_on(self.position.floor().as_ivec3())
    }

    /// EntityEnderman.onLivingUpdate, up to EntityMob's: water burns it and sends it off, it
    /// takes a block up or puts one down, daylight distracts it, and it stands still for a
    /// player who stares at it or follows one who runs.
    pub(crate) fn enderman_living(&mut self, world: &mut impl Surroundings) {
        if self.wet(world) {
            self.attack_mob(None, 1, world);
        }
        let l = self.living_mut();
        l.late.attacking = l.target.is_some();
        l.late.speed = if l.target.is_some() { 6.5 } else { 0.3 };
        self.carry(world);
        let (width, height) = self.size();
        let position = self.position;
        for _ in 0..2 {
            let r = &mut self.living_mut().rand;
            let at = position
                + DVec3::new(
                    (r.double() - 0.5) * f64::from(width),
                    r.double() * f64::from(height) - 0.25,
                    (r.double() - 0.5) * f64::from(width),
                );
            let from = DVec3::new((r.double() - 0.5) * 2., -r.double(), (r.double() - 0.5) * 2.);
            world.particle(crate::ambient_particles::Spawned::Portal, at, from);
        }
        if world.daytime() {
            let light = self.brightness(world);
            if light > 0.5
                && world.sees_sky(position.floor().as_ivec3())
                && self.living_mut().rand.float() * 30. < (light - 0.4) * 2.
            {
                self.living_mut().target = None;
                self.teleport_randomly(world);
            }
        }
        if self.wet(world) {
            self.living_mut().target = None;
            self.teleport_randomly(world);
        }
        self.living_mut().jumping = false;
        let target = self.living().expect("a mob").target;
        let body = target.and_then(|t| world.body(t));
        if let Some(body) = &body {
            self.face(body, 100., 100.);
        }
        if !self.alive() {
            return;
        }
        let Some(body) = body else {
            self.living_mut().late.teleport_delay = 0;
            return;
        };
        let away = (body.position - self.position).length_squared();
        if target == Some(Target::Player) && self.stared_at(&body, world) {
            let l = self.living_mut();
            l.strafe = 0.;
            l.forward = 0.;
            l.late.speed = 0.;
            if away < 16. {
                self.teleport_randomly(world);
            }
            self.living_mut().late.teleport_delay = 0;
        } else if away > 256. {
            let l = self.living_mut();
            let delay = l.late.teleport_delay;
            l.late.teleport_delay += 1;
            if delay >= 30 && self.teleport_toward(&body, world) {
                self.living_mut().late.teleport_delay = 0;
            }
        }
    }

    /// The part of EntityEnderman.onLivingUpdate with the block in its hands.
    fn carry(&mut self, world: &mut impl Surroundings) {
        let position = self.position;
        let l = self.living_mut();
        if l.late.carried.0 == 0 {
            if l.rand.int(20) != 0 {
                return;
            }
            let p = DVec3::new(
                position.x - 2. + l.rand.double() * 4.,
                position.y + l.rand.double() * 3.,
                position.z - 2. + l.rand.double() * 4.,
            );
            let p = p.floor().as_ivec3();
            let (id, meta) = world.terrain().block_state(p);
            if carries(id) {
                self.living_mut().late.carried = (id, meta);
                world.put_block(p, block::AIR, 0);
            }
        } else if l.rand.int(2000) == 0 {
            let p = DVec3::new(
                position.x - 1. + l.rand.double() * 2.,
                position.y + l.rand.double() * 2.,
                position.z - 1. + l.rand.double() * 2.,
            );
            let p = p.floor().as_ivec3();
            let (id, meta) = l.late.carried;
            let terrain = world.terrain();
            if world.block_exists(p)
                && terrain.block(p) == block::AIR
                && whole(terrain, p - IVec3::Y)
            {
                world.put_block(p, id, meta);
                self.living_mut().late.carried = (0, 0);
            }
        }
    }

    /// EntityEnderman.shouldAttackPlayer: the player, with no pumpkin on, looks right at its
    /// middle and sees it.
    fn stared_at(&self, player: &Body, world: &impl Surroundings) -> bool {
        if world.helmet() == Some(block::PUMPKIN.into()) {
            return false;
        }
        let eyes = player.position + DVec3::Y * f64::from(player.eyes);
        let middle = self.mob_bounds().min.y + f64::from(self.size().1 / 2.);
        let to = DVec3::new(
            self.position.x - eyes.x,
            middle - eyes.y,
            self.position.z - eyes.z,
        );
        let distance = f64::from(to.length() as f32);
        unit(world.gaze()).dot(unit(to)) > 1. - 0.025 / distance && self.sees(player, world)
    }

    /// EntityEnderman.findPlayerToAttack: a player within 64 blocks who has stared for six
    /// ticks. EntitySilverfish's: one within 8, seen or not.
    pub(crate) fn late_target(&mut self, world: &mut impl Surroundings) -> Option<Target> {
        let species = self.living().expect("a mob").species;
        let player = world.prey()?;
        let away = (player - self.position).length_squared();
        if species == Species::Silverfish {
            return (away < 64.).then_some(Target::Player);
        }
        if away >= 4096. {
            return None;
        }
        let stared = (world.body(Target::Player)).is_some_and(|b| self.stared_at(&b, world));
        let late = &mut self.living_mut().late;
        if !stared {
            late.stared = 0;
            return None;
        }
        late.stared += 1;
        if late.stared <= 5 {
            return None;
        }
        late.stared = 0;
        Some(Target::Player)
    }

    /// EntityEnderman.teleportRandomly: up to 32 blocks off each way.
    fn teleport_randomly(&mut self, world: &mut impl Surroundings) -> bool {
        let at = self.position;
        let r = &mut self.living_mut().rand;
        let to = DVec3::new(
            at.x + (r.double() - 0.5) * 64.,
            at.y + f64::from(r.int(64) as i32 - 32),
            at.z + (r.double() - 0.5) * 64.,
        );
        self.teleport_to(to, world)
    }

    /// EntityEnderman.teleportToEntity: sixteen blocks toward it, and up to four to a side.
    fn teleport_toward(&mut self, body: &Body, world: &mut impl Surroundings) -> bool {
        let at = self.position;
        let middle = self.mob_bounds().min.y + f64::from(self.size().1 / 2.);
        let away = unit(DVec3::new(
            at.x - body.position.x,
            middle - body.position.y + f64::from(body.eyes),
            at.z - body.position.z,
        ));
        let r = &mut self.living_mut().rand;
        let to = DVec3::new(
            at.x + (r.double() - 0.5) * 8. - away.x * 16.,
            at.y + f64::from(r.int(16) as i32 - 8) - away.y * 16.,
            at.z + (r.double() - 0.5) * 8. - away.z * 16.,
        );
        self.teleport_to(to, world)
    }

    /// EntityEnderman.teleportTo: down from there to the first solid block, if it has room to
    /// stand there out of any liquid; with a trail of particles and a sound at both ends.
    fn teleport_to(&mut self, to: DVec3, world: &mut impl Surroundings) -> bool {
        let from = self.position;
        let (mut at, mut cell) = (to, to.floor().as_ivec3());
        if !world.block_exists(cell) {
            return false;
        }
        let solid = |id: u8| id != block::AIR && block_update::solid(id);
        while cell.y > 0 && !solid(world.terrain().block(cell - IVec3::Y)) {
            at.y -= 1.;
            cell.y -= 1;
        }
        if cell.y <= 0 {
            return false;
        }
        let (width, height) = self.size();
        let bb = bounds(at, (width, height), self.living().expect("a mob").y_size);
        if !colliders(world.terrain(), bb).is_empty()
            || !world.vehicles(bb).is_empty()
            || environment::any_liquid(world.terrain(), bb)
        {
            return false;
        }
        self.position = at;
        for i in 0..128 {
            let along = f64::from(i) / 127.;
            let r = &mut self.living_mut().rand;
            let mut drift = || f64::from((r.float() - 0.5) * 0.2);
            let speed = DVec3::new(drift(), drift(), drift());
            let p = from
                + (at - from) * along
                + DVec3::new(
                    (r.double() - 0.5) * f64::from(width) * 2.,
                    r.double() * f64::from(height),
                    (r.double() - 0.5) * f64::from(width) * 2.,
                );
            world.particle(crate::ambient_particles::Spawned::Portal, p, speed);
        }
        say(world, "mob.endermen.portal", 1., 1., from);
        say(world, "mob.endermen.portal", 1., 1., at);
        true
    }

    /// EntityEnderman.attackEntityFrom of what is shot or thrown: it is somewhere else, at the
    /// first of 64 tries that finds a place. Whether one did, or `None` for any other mob.
    pub(crate) fn dodge(&mut self, world: &mut impl Surroundings) -> Option<bool> {
        (self.living()?.species == Species::Enderman)
            .then(|| (0..64).any(|_| self.teleport_randomly(world)))
    }

    /// Before EntityLiving.attackEntityFrom: a silverfish hit by something calls the others a
    /// second later (EntitySilverfish.attackEntityFrom).
    pub(super) fn late_hit(&mut self, by: Option<Attacker>) {
        let l = self.living_mut();
        if by.is_some() && l.species == Species::Silverfish && l.late.call <= 0 {
            l.late.call = 20;
        }
    }

    /// The rest of EntitySilverfish.updateEntityActionState: it breaks the others out of the
    /// stone within ten blocks (five up and down), and with nobody to chase and nowhere to go
    /// it hides in stone beside it.
    pub(super) fn silverfish_think(&mut self, world: &mut impl Surroundings) {
        let l = self.living_mut();
        if l.late.call > 0 {
            l.late.call -= 1;
            if l.late.call == 0 {
                self.call_others(world);
            }
        }
        let l = self.living_mut();
        if l.path.is_some() {
            return;
        }
        if l.target.is_some() {
            l.target = None;
            return;
        }
        // Facing's offsets for the sides.
        let side = [
            IVec3::NEG_Y,
            IVec3::Y,
            IVec3::NEG_Z,
            IVec3::Z,
            IVec3::NEG_X,
            IVec3::X,
        ][l.rand.int(6) as usize];
        let p = (self.position + DVec3::Y * 0.5).floor().as_ivec3() + side;
        let Some(meta) = hides_in(world.terrain().block(p)) else {
            return self.wander(world);
        };
        world.put_block(p, late::SILVERFISH_STONE, meta);
        self.puffs(world);
        self.dead = true;
    }

    fn call_others(&mut self, world: &mut impl Surroundings) {
        let centre = self.position.floor().as_ivec3();
        // 0, 1, -1, 2, -2 and so on, out to `most`.
        let out = |most: i32| (0..=most * 2).map(|i| if i % 2 == 1 { (i + 1) / 2 } else { -i / 2 });
        for y in out(5) {
            for x in out(10) {
                for z in out(10) {
                    let p = centre + IVec3::new(x, y, z);
                    let (id, meta) = world.terrain().block_state(p);
                    if !late::is(id, late::SILVERFISH_STONE) {
                        continue;
                    }
                    world.aux_effect(2001, p, i32::from(id) + i32::from(meta) * 256);
                    world.put_block(p, block::AIR, 0);
                    world.free_silverfish(p);
                    // Random.nextBoolean, the first bit of a next(1).
                    if self.living_mut().rand.int(2) != 0 {
                        return;
                    }
                }
            }
        }
    }

    /// EntityLiving.spawnExplosionParticle.
    pub(crate) fn puffs(&mut self, world: &mut impl Surroundings) {
        let (width, height) = self.size();
        let at = self.position;
        for _ in 0..20 {
            let r = &mut self.living_mut().rand;
            let speed = DVec3::new(r.gaussian(), r.gaussian(), r.gaussian()) * 0.02;
            let from = at
                + DVec3::new(
                    f64::from(r.float() * width * 2. - width),
                    f64::from(r.float() * height),
                    f64::from(r.float() * width * 2. - width),
                )
                - speed * 10.;
            world.particle(crate::ambient_particles::Spawned::Explode, from, speed);
        }
    }

    /// EntitySilverfish.attackEntity: a bite from 1.2 blocks. EntityCaveSpider.
    /// attackEntityAsMob: a hit on the player poisons, for 7 seconds on Normal and 15 on Hard.
    /// EntitySnowman.attackEntity: a snowball every half second within 10 blocks.
    pub(crate) fn late_attack(
        &mut self,
        target: Target,
        body: &Body,
        distance: f32,
        world: &mut impl Surroundings,
    ) {
        match self.living().expect("a mob").species {
            Species::Silverfish if distance < 1.2 => {
                self.melee(target, body, distance, world);
            }
            Species::CaveSpider => {
                if !self.melee(target, body, distance, world) || target != Target::Player {
                    return;
                }
                let seconds = match world.difficulty() {
                    2 => 7,
                    3 => 15,
                    _ => return,
                };
                world.poison_player(Effect::Poison, seconds * 20, 0);
            }
            Species::SnowGolem if distance < 10. => {
                let dx = body.position.x - self.position.x;
                let dz = body.position.z - self.position.z;
                if self.living().expect("a mob").attack_time == 0 {
                    self.throw_snowball(body, dx, dz, world);
                }
                self.yaw = heading(dz, dx);
                self.living_mut().has_attacked = true;
            }
            _ => {}
        }
    }

    fn throw_snowball(&mut self, body: &Body, dx: f64, dz: f64, world: &mut impl Surroundings) {
        let eyes = self.position + DVec3::Y * f64::from(self.eye_height());
        let who = Some(Target::Entity(self.living().expect("a mob").id));
        let mut ball = Entity::thrown(eyes, self.yaw, self.pitch, who, false, world.seed());
        let dy = body.position.y + f64::from(body.eyes) - f64::from(1.1_f32) - ball.position.y;
        let lift = (dx * dx + dz * dz).sqrt() as f32 * 0.2;
        let l = self.living_mut();
        let pitch = 1. / (l.rand.float() * 0.4 + 0.8);
        l.attack_time = 10;
        say(world, "random.bow", 1., pitch, self.position);
        ball.aim(DVec3::new(dx, dy + f64::from(lift), dz), 1.6, 12.);
        world.spawn(ball);
    }

    /// The rest of EntitySnowman.onLivingUpdate: now and then a monster within 16 blocks to
    /// throw at, melting where it is hot, and snow laid where it treads.
    ///
    /// Release 1.0 melts one where func_35554_b is over 1, which it never is: getTemperatures
    /// holds it to 1. The biome's own temperature, which was plainly meant, is asked here: a
    /// golem melts in a desert and in the Nether.
    pub(crate) fn golem_living(&mut self, world: &mut impl Surroundings) {
        let l = self.living().expect("a mob");
        if l.target.is_none() && l.path.is_none() && world.world_rand(100) == 0 {
            let p = self.position;
            let bb = BoundingBox {
                min: p - DVec3::new(16., 4., 16.),
                max: p + DVec3::new(17., 5., 17.),
            };
            let near = world.monsters_in(bb);
            if !near.is_empty() {
                let pick = world.world_rand(near.len() as u32) as usize;
                self.living_mut().target = Some(Target::Entity(near[pick]));
            }
        }
        let cell = self.position.floor().as_ivec3();
        if world.warmth(cell.x, cell.z).0 > 1. {
            self.attack_mob(None, 1, world);
        }
        for i in 0..4 {
            let side = |n: i32| f64::from((n % 2 * 2 - 1) as f32 * 0.25);
            let p = IVec3::new(
                (self.position.x + side(i)).floor() as i32,
                self.position.y.floor() as i32,
                (self.position.z + side(i / 2)).floor() as i32,
            );
            let below = world.terrain().block(p - IVec3::Y);
            if world.terrain().block(p) == block::AIR
                && world.block_exists(p)
                && world.warmth(p.x, p.z).1 < 0.8
                && block_update::opaque(below)
                && block_update::solid(below)
            {
                world.put_block(p, block::SNOW, 0);
            }
        }
    }

    /// The kind's dropFewItems, for the mobs of this file and, where the world has the meats,
    /// EntityCow, EntityChicken, EntityZombie and EntityPigZombie. Whether it was one of them.
    pub(super) fn late_loot(&mut self, looting: u32, world: &mut impl Surroundings) -> bool {
        let groups = world.rules().mechanics.late;
        let meats = groups.has(Group::Meats);
        let (at, burning) = (self.position, self.fire > 0);
        let l = self.living_mut();
        let recent = l.hit_by_player > 0;
        let mut few = |bound: u32| l.rand.int(bound) as u32;
        // Nothing is drawn for the enchantment without it, so that a kill without one is as ever.
        let more = |few: &mut dyn FnMut(u32) -> u32| match looting {
            0 => 0,
            _ => few(looting + 1),
        };
        // What it leaves, and how many of each.
        let mut left: Vec<(u16, u32)> = Vec::new();
        match l.species {
            Species::Enderman => {
                let pearls = few(2 + looting);
                if groups.has(Group::EnderItems) {
                    left.push((late::ENDER_PEARL, pearls));
                }
            }
            Species::Silverfish | Species::Villager => {}
            // EntitySpider's: string, and an eye one time in three if a player killed it.
            Species::CaveSpider => {
                left.push((287, few(3) + more(&mut few)));
                let eye = recent && (few(3) == 0 || more(&mut few) > 0);
                if eye && groups.has(Group::MonsterItems) {
                    left.push((late::SPIDER_EYE, 1));
                }
            }
            Species::SnowGolem => left.push((332, few(16))),
            Species::Cow | Species::Mooshroom if meats => {
                left.push((334, few(3) + more(&mut few)));
                let beef = if burning { late::STEAK } else { late::RAW_BEEF };
                left.push((beef, few(3) + 1 + more(&mut few)));
            }
            // A cow's leather, as Beta 1.7.3 leaves it.
            Species::Mooshroom => left.push((334, few(3) + more(&mut few))),
            Species::Chicken if meats => {
                left.push((288, few(3) + more(&mut few)));
                let meat = if burning {
                    late::COOKED_CHICKEN
                } else {
                    late::RAW_CHICKEN
                };
                left.push((meat, 1));
            }
            Species::Zombie if meats => {
                left.push((late::ROTTEN_FLESH, few(3) + more(&mut few)));
            },
            Species::PigZombie if meats => left.push((late::ROTTEN_FLESH, few(2 + looting))),
            _ => return false,
        }
        for (id, count) in left {
            for _ in 0..count {
                world.drop_item(at, item(id));
            }
        }
        true
    }
}
