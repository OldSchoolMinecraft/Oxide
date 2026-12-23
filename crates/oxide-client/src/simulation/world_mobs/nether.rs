//! The mobs Release 1.0 put in the Nether, the blaze and the magma cube, and what its monsters
//! leave for brewing (`late::Group::MonsterItems`).

use super::*;
use crate::late::{self, Group};

/// What a blaze and a magma cube keep beside the rest of `Living`, and what the drops of
/// Release 1.0 ask of every mob.
pub(crate) struct State {
    /// EntityBlaze.field_40152_d: how far through its three shots it is.
    shots: i32,
    /// field_40153_b and field_40154_a: how high over its target it hovers, and the ticks to
    /// its next pick of that.
    hover_ticks: i32,
    hover: f32,
    /// EntityMagmaCube.field_40139_a: how squashed it is on its way to be.
    pub(super) squish_to: f32,
    /// EntityLiving.field_40129_bA: the part of a hit its armour left over.
    carry: i64,
    /// DamageSource.unblockable of the hit being taken.
    piercing: bool,
}

impl Default for State {
    fn default() -> Self {
        Self {
            shots: 0,
            hover_ticks: 0,
            hover: 0.5,
            squish_to: 0.,
            carry: 0,
            piercing: false,
        }
    }
}

impl Species {
    /// EntitySlime and what extends it.
    pub(crate) fn slimy(self) -> bool {
        matches!(self, Self::Slime | Self::MagmaCube)
    }
    /// getEntityBrightness of the blaze and the magma cube: they are their own light.
    pub(super) fn glows(self) -> bool {
        matches!(self, Self::Blaze | Self::MagmaCube)
    }
}

impl Living {
    /// EntityLiving.getSoundVolume, which for a magma cube follows its size.
    pub(super) fn volume(&self) -> f32 {
        if self.species == Species::MagmaCube {
            0.4 * f32::from(self.flags)
        } else {
            self.species.volume()
        }
    }
    /// EntityLiving.damageEntity: a magma cube's armour is three for its size, of 25; what a
    /// hit leaves over counts with the next.
    pub(super) fn blocked(&mut self, amount: i32) -> i32 {
        if self.species != Species::MagmaCube || self.nether.piercing {
            return amount;
        }
        let armour = i64::from(self.flags) * 3;
        let left = i64::from(amount) * (25 - armour).max(0) + self.nether.carry;
        self.nether.carry = left % 25;
        (left / 25) as i32
    }
}

impl Entity {
    /// attackEntityFrom by a DamageSource that is unblockable: drowning, a wall, the void.
    pub(super) fn attack_piercing(&mut self, amount: i32, world: &mut impl Surroundings) {
        self.living_mut().nether.piercing = true;
        self.attack_mob(None, amount, world);
        self.living_mut().nether.piercing = false;
    }

    /// Entity.isBurning, as it is drawn: a blaze burns while it is about to shoot, and a
    /// magma cube never does.
    pub(crate) fn burning(&self) -> bool {
        match self.living() {
            Some(l) if l.species == Species::Blaze => l.flags & 1 != 0,
            Some(l) if l.species == Species::MagmaCube => false,
            _ => self.fire > 0,
        }
    }

    /// EntityBlaze.onLivingUpdate before EntityMob's: water and rain hurt it, it rises to
    /// stay over what it is after, it crackles, falls slowly and smokes.
    pub(super) fn blaze_living(&mut self, world: &mut impl Surroundings) {
        let at = self.position.floor().as_ivec3();
        if self.living().expect("a mob").in_water || world.rained_on(at) {
            self.attack_piercing(1, world);
        }
        let l = self.living_mut();
        l.nether.hover_ticks -= 1;
        if l.nether.hover_ticks <= 0 {
            l.nether.hover_ticks = 100;
            l.nether.hover = 0.5 + l.rand.gaussian() as f32 * 3.;
        }
        let hover = f64::from(l.nether.hover);
        if let Some(body) = l.target.and_then(|t| world.body(t))
            && body.position.y + f64::from(body.eyes)
                > self.position.y + f64::from(self.eye_height()) + hover
        {
            let y = &mut self.motion.velocity.y;
            *y += (f64::from(0.3_f32) - *y) * f64::from(0.3_f32);
        }
        let ((width, height), position) = (self.size(), self.position);
        let l = self.living_mut();
        if l.rand.int(24) == 0 {
            let volume = 1. + l.rand.float();
            let pitch = l.rand.float() * 0.7 + 0.3;
            say(
                world,
                "fire.fire",
                volume,
                pitch,
                position + DVec3::splat(0.5),
            );
        }
        if !self.motion.grounded && self.motion.velocity.y < 0. {
            self.motion.velocity.y *= 0.6;
        }
        let l = self.living_mut();
        for _ in 0..2 {
            let x = (l.rand.double() - 0.5) * f64::from(width);
            let y = l.rand.double() * f64::from(height);
            let z = (l.rand.double() - 0.5) * f64::from(width);
            let smoke = crate::ambient_particles::Spawned::LargeSmoke;
            world.particle(smoke, position + DVec3::new(x, y, z), DVec3::ZERO);
        }
    }

    /// EntityBlaze.attackEntity: it strikes what is within 2 blocks; within 30 it lights
    /// itself, and three seconds later throws three small fireballs, six ticks apart, then
    /// rests for five seconds.
    pub(super) fn blaze_attack(
        &mut self,
        target: Target,
        body: &Body,
        distance: f32,
        world: &mut impl Surroundings,
    ) {
        let (bb, position) = (self.mob_bounds(), self.position);
        let (yaw, pitch) = (self.yaw, self.pitch);
        let height = f64::from(self.size().1);
        let l = self.living_mut();
        if l.attack_time <= 0
            && distance < 2.
            && body.bounds.max.y > bb.min.y
            && body.bounds.min.y < bb.max.y
        {
            self.melee(target, body, distance, world);
            return;
        }
        if distance >= 30. {
            return;
        }
        let dx = body.position.x - position.x;
        let tall = (body.bounds.max.y - body.bounds.min.y) as f32;
        let dy = body.bounds.min.y + f64::from(tall / 2.) - (position.y + height / 2.);
        let dz = body.position.z - position.z;
        if l.attack_time == 0 {
            l.nether.shots += 1;
            match l.nether.shots {
                1 => {
                    l.attack_time = 60;
                    l.flags |= 1;
                }
                2..=4 => l.attack_time = 6,
                _ => {
                    l.attack_time = 100;
                    l.nether.shots = 0;
                    l.flags &= !1;
                }
            }
            if l.nether.shots > 1 {
                let spread = f64::from(distance.sqrt() * 0.5);
                let x = dx + l.rand.gaussian() * spread;
                let z = dz + l.rand.gaussian() * spread;
                let id = l.id;
                // World.playAuxSFXAtEntity 1009, whose pitch is World.rand's.
                let mut roll = || (world.math_random() - world.math_random()) as f32;
                let sound = roll() * 0.2 + 1.;
                let cell = position.trunc() + DVec3::splat(0.5);
                say(world, "mob.ghast.fireball", 1., sound, cell);
                let mut ball = Entity::small_fireball(
                    position,
                    yaw,
                    pitch,
                    Target::Entity(id),
                    DVec3::new(x, dy, z),
                    world.seed(),
                );
                ball.position.y += height / 2. + 0.5;
                ball.previous = ball.position;
                world.spawn(ball);
            }
        }
        self.yaw = heading(dz, dx);
        self.living_mut().has_attacked = true;
    }

    /// The start of EntitySlime.onUpdate for a magma cube: its look goes half the way to
    /// where it is going.
    pub(super) fn magma_squish(&mut self) {
        let l = self.living_mut();
        l.squish += (l.nether.squish_to - l.squish) * 0.5;
    }

    /// The rest of EntitySlime.onUpdate for a magma cube: landing throws up flames and
    /// sounds whatever its size, and Peaceful takes it.
    pub(super) fn magma_update(&mut self, landed: bool, world: &mut impl Surroundings) {
        let (position, floor) = (self.position, self.mob_bounds().min.y);
        let l = self.living_mut();
        if landed {
            let size = f32::from(l.flags);
            for _ in 0..u32::from(l.flags) * 8 {
                let angle = l.rand.float() * std::f32::consts::PI * 2.;
                let out = l.rand.float() * 0.5 + 0.5;
                let at = DVec3::new(
                    position.x + f64::from(java_sin(angle) * size * 0.5 * out),
                    floor,
                    position.z + f64::from(java_cos(angle) * size * 0.5 * out),
                );
                world.particle(crate::ambient_particles::Spawned::Flame, at, DVec3::ZERO);
            }
            let pitch = ((l.rand.float() - l.rand.float()) * 0.2 + 1.) / 0.8;
            say(world, l.magma_sound(), l.volume(), pitch, position);
            l.nether.squish_to = -0.5;
        }
        // EntityMagmaCube.func_40136_ag.
        l.nether.squish_to *= 0.9;
        if world.difficulty() == 0 {
            self.dead = true;
        }
    }

    /// EntitySlime.setEntityDead of Release 1.0 for a magma cube that died: two to four half
    /// its size.
    pub(super) fn magma_split(&mut self, world: &mut impl Surroundings) {
        let l = self.living_mut();
        let size = l.flags;
        if size <= 1 || l.health > 0 {
            return;
        }
        for i in 0..2 + l.rand.int(3) {
            let dx = ((i % 2) as f32 - 0.5) * f32::from(size) / 4.;
            let dz = ((i / 2) as f32 - 0.5) * f32::from(size) / 4.;
            let at = self.position + DVec3::new(f64::from(dx), 0.5, f64::from(dz));
            let seed = world.seed();
            let mut child = new_mob(Species::MagmaCube, at, seed, world);
            child.living_mut().set_slime_size(size / 2);
            child.yaw = self.living_mut().rand.float() * 360.;
            child.living_mut().previous_yaw = child.yaw;
            world.spawn(child);
        }
    }

    /// Release 1.0's dropFewItems of the monsters whose drops differ from Beta 1.7.3's, where
    /// the rules have them, for a death with `looting` on the killer's sword. Returns whether
    /// it has answered for the mob; otherwise Beta's drops are to be drawn.
    pub(super) fn monster_loot(&mut self, looting: u32, world: &mut impl Surroundings) -> bool {
        let groups = world.rules().mechanics.late;
        let (on, meats) = (groups.has(Group::MonsterItems), groups.has(Group::Meats));
        let position = self.position;
        let l = self.living_mut();
        let by_player = l.hit_by_player > 0;
        let mut drop = |item: u16, count: usize| {
            for _ in 0..count {
                let stack = ItemStack {
                    id: item,
                    count: 1,
                    damage: 0,
                    enchants: Default::default(),
                };
                world.drop_item(position, stack);
            }
        };
        match l.species {
            // Only a player's kill, and nothing where there are no rods.
            Species::Blaze => {
                if on && by_player {
                    drop(late::BLAZE_ROD, l.rand.int(2 + looting));
                }
                true
            }
            // EntityMagmaCube.getDropItemId is 0 in Release 1.0: magma cream is only crafted.
            Species::MagmaCube => true,
            Species::Ghast if on => {
                let tears = l.rand.int(2) + l.rand.int(1 + looting);
                drop(late::GHAST_TEAR, tears);
                let powder = l.rand.int(3) + l.rand.int(1 + looting);
                drop(289, powder);
                true
            }
            // Rotten flesh and nuggets in place of cooked pork, which stays where the world
            // has no rotten flesh.
            Species::PigZombie if on => {
                let flesh = if meats { late::ROTTEN_FLESH } else { 320 };
                let count = l.rand.int(2 + looting);
                drop(flesh, count);
                let nuggets = l.rand.int(2 + looting);
                drop(late::GOLD_NUGGET, nuggets);
                true
            }
            // String as ever, then an eye from a player's kill, one time in three.
            Species::Spider if on => {
                let mut string = l.rand.int(3);
                if looting > 0 {
                    string += l.rand.int(looting + 1);
                }
                drop(287, string);
                if by_player && (l.rand.int(3) == 0 || l.rand.int(1 + looting) > 0) {
                    drop(late::SPIDER_EYE, 1);
                }
                true
            }
            _ => false,
        }
    }
}

impl Living {
    /// EntityMagmaCube.func_40138_aj.
    pub(super) fn magma_sound(&self) -> &'static str {
        if self.flags > 1 {
            "mob.magmacube.big"
        } else {
            "mob.magmacube.small"
        }
    }
}
