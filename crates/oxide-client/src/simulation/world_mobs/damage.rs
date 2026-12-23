//! Mobs being hurt: attacks on them, the wolf's anger, death and the loot they drop.

use super::*;

impl Entity {
    /// EntityLiving.attackEntityFrom, from an attacker (its posX and posZ) or from nothing.
    /// Within half the invulnerability after a fresh hit only what a hit adds counts, with no
    /// knockback or sound. Monsters then go after the attacker; a hit from nothing leaves their
    /// target be (EntityMob.attackEntityFrom). Returns whether it hit.
    pub(crate) fn attack_mob(
        &mut self,
        by: Option<Attacker>,
        amount: i32,
        world: &mut impl Surroundings,
    ) -> bool {
        if self.living().expect("a mob").species == Species::Wolf {
            return self.wolf_hurt(by, amount, world);
        }
        self.late_hit(by);
        // EntityPigZombie.attackEntityFrom: the player angers it and every zombie pigman
        // within 32 blocks.
        if self.living().expect("a mob").species == Species::PigZombie
            && by.and_then(|b| b.who) == Some(Target::Player)
        {
            let near = self.mob_bounds().inflate(DVec3::splat(32.));
            for other in world.mobs_in(near, Species::PigZombie) {
                if let Some(pigman) = world.mob_mut(other) {
                    pigman.living_mut().anger_at_player();
                }
            }
            self.living_mut().anger_at_player();
        }
        self.startle(world);
        let hit = self.hurt_mob(by, amount, world);
        // EntityMob.attackEntityFrom: never its own rider or mount.
        let (rider, mount) = (self.rider, self.riding.map(Target::Entity));
        let l = self.living_mut();
        let who = by.and_then(|b| b.who);
        if hit
            && l.species.monster()
            && let Some(who) = who
            && who != Target::Entity(l.id)
            && Some(who) != rider
            && Some(who) != mount
        {
            l.target = Some(who);
        }
        hit
    }

    /// EntityWolf.attackEntityFrom: it stands; a mob's bite counts half. A wild wolf hit by
    /// the player turns angry, and it and the wild wolves within 16 without a target go after
    /// whoever hit it; a tame one turns on its attacker unless that's its owner.
    fn wolf_hurt(
        &mut self,
        by: Option<Attacker>,
        mut amount: i32,
        world: &mut impl Surroundings,
    ) -> bool {
        self.living_mut().flags &= !1;
        self.startle(world);
        let who = by.and_then(|b| b.who);
        if by.is_some() && who != Some(Target::Player) {
            amount = (amount + 1) / 2;
        }
        if !self.hurt_mob(by, amount, world) {
            return false;
        }
        let l = self.living_mut();
        let id = l.id;
        if l.flags & 6 == 0 {
            if who == Some(Target::Player) {
                l.flags |= 2;
                l.target = who;
            }
            if let Some(who) = who.filter(|&w| {
                world
                    .body(w)
                    .is_some_and(|b| b.species.is_some() || w == Target::Player)
            }) {
                let p = self.position;
                let bb = BoundingBox {
                    min: p - DVec3::new(16., 4., 16.),
                    max: p + DVec3::new(17., 5., 17.),
                };
                let angry = who == Target::Player;
                let mut pack = world.mobs_in(bb, Species::Wolf);
                pack.retain(|&w| w != id);
                for wolf in pack {
                    if let Some(l) = world.mob_mut(wolf).map(|e| e.living_mut())
                        && l.flags & 4 == 0
                        && l.target.is_none()
                    {
                        l.target = Some(who);
                        if angry {
                            l.flags |= 2;
                        }
                    }
                }
                // It's among the wolves around itself.
                let l = self.living_mut();
                if l.flags & 4 == 0 && l.target.is_none() {
                    l.target = Some(who);
                    if angry {
                        l.flags |= 2;
                    }
                }
            }
        } else if let Some(who) = who
            && who != Target::Entity(id)
        {
            let owner = l.flags & 4 != 0
                && who == Target::Player
                && l.owner.eq_ignore_ascii_case(world.username());
            if !owner {
                self.living_mut().target = Some(who);
            }
        }
        true
    }

    fn hurt_mob(
        &mut self,
        by: Option<Attacker>,
        amount: i32,
        world: &mut impl Surroundings,
    ) -> bool {
        let from = by.map(|b| b.at);
        let position = self.position;
        let l = self.living_mut();
        l.age = 0;
        if l.health <= 0 {
            return false;
        }
        l.limb_amount = 1.5;
        // EntityLiving.attackEntityFrom of Beta 1.8: the player's hit, or a tame wolf's.
        let players = (by.and_then(|b| b.who)).is_some_and(|who| world.by_the_player(who));
        let fresh = if l.hearts as f32 > 10. {
            if amount <= l.last_damage {
                return false;
            }
            let through = l.blocked(amount - l.last_damage);
            l.health -= l.resisted(through);
            l.last_damage = amount;
            false
        } else {
            l.last_damage = amount;
            l.hearts = 20;
            let through = l.blocked(amount);
            l.health -= l.resisted(through);
            l.hurt_time = 10;
            true
        };
        if players {
            l.hit_by_player = 60;
        }
        if fresh {
            if let Some(attacker) = from {
                let (mut dx, mut dz) = (attacker.x - position.x, attacker.z - position.z);
                while dx * dx + dz * dz < 1e-4 {
                    dx = (world.math_random() - world.math_random()) * 0.01;
                    dz = (world.math_random() - world.math_random()) * 0.01;
                }
                // EntityLiving.knockBack.
                let length = f64::from((dx * dx + dz * dz).sqrt() as f32);
                let push = f64::from(0.4_f32);
                let v = &mut self.motion.velocity;
                *v /= 2.;
                v.x -= dx / length * push;
                v.y += f64::from(0.4_f32);
                v.z -= dz / length * push;
                v.y = v.y.min(f64::from(0.4_f32));
            } else {
                // attackedAtYaw, for the hurt tilt.
                world.math_random();
            }
        }
        let l = self.living_mut();
        let species = l.species;
        if l.health <= 0 {
            // The pitch is drawn even for a mob with no sound.
            if fresh {
                let pitch = (l.rand.float() - l.rand.float()) * 0.2 + l.voice();
                if let Some(sound) = species.death_sound() {
                    say(world, sound, l.volume(), pitch, position);
                }
            }
            let looting = if by.and_then(|b| b.who) == Some(Target::Player) {
                world.looting()
            } else {
                0
            };
            self.drop_loot(world, looting);
            // EntityCreeper.onDeath: shot by a skeleton, it leaves a record.
            let killer = by
                .and_then(|b| b.who)
                .and_then(|w| world.body(w))
                .and_then(|b| b.species);
            let l = self.living_mut();
            if species == Species::Creeper && killer == Some(Species::Skeleton) {
                let record = ItemStack {
                    id: 2256 + l.rand.int(2) as u16,
                    count: 1,
                    damage: 0,
                    enchants: Default::default(),
                };
                world.drop_item(position, record);
            }
        } else if fresh {
            let l = self.living_mut();
            let pitch = (l.rand.float() - l.rand.float()) * 0.2 + l.voice();
            if let Some(sound) = species.hurt_sound() {
                say(world, sound, l.volume(), pitch, position);
            }
        }
        true
    }

    /// EntityLiving.func_36001_a of Release 1.0 and its kinds': what a mob is worth.
    pub(super) fn leave_experience(&mut self, world: &mut impl Surroundings) {
        // Nor are the young worth any (EntityLiving.onDeathUpdate).
        if !world.rules().mechanics.experience || self.living().expect("a mob").young() {
            return;
        }
        let position = self.position;
        let l = self.living_mut();
        // By EntityList's names, so that a kind that comes later is told from the rest.
        let amount = match l.species.name() {
            // EntitySlime.setSlimeSize: as much as it is big.
            "Slime" | "LavaSlime" => i32::from(l.flags),
            "Blaze" => 10,
            "Ghast" => 5,
            // EntityDragon leaves its own, and these are no EntityAnimal.
            "EnderDragon" | "SnowMan" | "Villager" => 0,
            _ if l.species.hostile() => 5,
            // EntityAnimal and EntityWaterMob: 1 to 3.
            _ => 1 + world.world_rand(3) as i32,
        };
        world.drop_experience(position, amount);
    }

    /// EntityLiving.dropFewItems: up to two of its drop, or the sheep's wool if it has any.
    /// `looting` is the level of that enchantment on the killer's sword: up to one more of
    /// each a level, as Release 1.0's have it. The young leave nothing.
    fn drop_loot(&mut self, world: &mut impl Surroundings, looting: u8) {
        let looting = u32::from(looting);
        if self.living().expect("a mob").young()
            || self.monster_loot(looting, world)
            || self.late_loot(looting, world)
        {
            return;
        }
        let fire = self.fire;
        let position = self.position;
        let l = self.living_mut();
        let item = match l.species {
            Species::Sheep => {
                if l.flags & 16 == 0 {
                    let wool = ItemStack {
                        id: block::WOOL.into(),
                        count: 1,
                        damage: (l.flags & 15).into(),
                        enchants: Default::default(),
                    };
                    world.drop_item(position, wool);
                }
                return;
            }
            Species::Pig if fire > 0 => 320,
            Species::Pig => 319,
            Species::Cow => 334,
            Species::Chicken | Species::Zombie => 288,
            // EntitySlime.getDropItemId: slimeballs from the smallest only.
            Species::Slime if l.flags == 1 => 341,
            Species::Slime => return,
            // EntitySquid.dropFewItems: one to three ink sacs.
            // EntityWolf.getDropItemId is -1: nothing, and no roll.
            Species::Wolf => return,
            Species::Squid => {
                for _ in 0..l.rand.int(3 + looting) + 1 {
                    let ink = ItemStack {
                        id: 351,
                        count: 1,
                        damage: 0,
                        enchants: Default::default(),
                    };
                    world.drop_item(position, ink);
                }
                return;
            }
            Species::Spider => 287,
            Species::Creeper | Species::Ghast => 289,
            Species::PigZombie => 320,
            // `late_loot` has seen to these.
            Species::Enderman | Species::Silverfish | Species::CaveSpider => return,
            Species::Mooshroom | Species::SnowGolem | Species::Villager => return,
            Species::Blaze | Species::MagmaCube => return,
            // EntitySkeleton.dropFewItems: up to two arrows, then up to two bones.
            Species::Skeleton => {
                for item in [262, 352] {
                    for _ in 0..l.rand.int(3 + looting) {
                        let stack = ItemStack {
                            id: item,
                            count: 1,
                            damage: 0,
                            enchants: Default::default(),
                        };
                        world.drop_item(position, stack);
                    }
                }
                return;
            }
        };
        let mut count = l.rand.int(3);
        if looting > 0 {
            count += l.rand.int(looting + 1);
        }
        for _ in 0..count {
            let stack = ItemStack {
                id: item,
                count: 1,
                damage: 0,
                enchants: Default::default(),
            };
            world.drop_item(position, stack);
        }
    }
}
