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
        // A mod's creature that only its mod hurts: the hit is told and nothing more.
        if let Some(kind) = self.living().expect("a mob").species.modded() {
            let l = self.living().expect("a mob");
            if kind.invulnerable && !l.mod_hit {
                if l.health > 0 {
                    world.mod_event(crate::content::WorldEvent::EntityAttacked {
                        id: l.id,
                        owner: kind.owner.clone(),
                        name: kind.name.clone(),
                        amount,
                        by: by.and_then(|b| b.who),
                        from: by.map(|b| b.at.to_array()),
                    });
                }
                return false;
            }
        }
        // EntityPigZombie.attackEntityFrom: a player angers it and every zombie pigman
        // within 32 blocks.
        if self.living().expect("a mob").species == Species::PigZombie
            && let Some(Target::Player(player)) = by.and_then(|b| b.who)
        {
            let near = self.mob_bounds().inflate(DVec3::splat(32.));
            for other in world.mobs_in(near, Species::PigZombie) {
                if let Some(pigman) = world.mob_mut(other) {
                    pigman.living_mut().anger_at_player(player);
                }
            }
            self.living_mut().anger_at_player(player);
        }
        let hit = self.hurt_mob(by, amount, world);
        if hit && let Some(kind) = self.living().expect("a mob").species.modded() {
            let (l, at) = (self.living().expect("a mob"), self.position.to_array());
            let who = by.and_then(|b| b.who);
            let (id, owner, name) = (l.id, kind.owner.clone(), kind.name.clone());
            world.mod_event(if l.health > 0 {
                crate::content::WorldEvent::EntityHurt {
                    id,
                    owner,
                    name,
                    amount,
                    by: who,
                    health: l.health,
                }
            } else {
                crate::content::WorldEvent::EntityDied {
                    id,
                    owner,
                    name,
                    at,
                    by: who,
                    data: l.data.clone(),
                    shown: l.shown,
                }
            });
        }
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
    /// a player turns angry, and it and the wild wolves within 16 without a target go after
    /// whoever hit it; a tame one turns on its attacker unless that's its owner.
    fn wolf_hurt(
        &mut self,
        by: Option<Attacker>,
        mut amount: i32,
        world: &mut impl Surroundings,
    ) -> bool {
        self.living_mut().flags &= !1;
        let who = by.and_then(|b| b.who);
        let player = matches!(who, Some(Target::Player(_)));
        if by.is_some() && !player {
            amount = (amount + 1) / 2;
        }
        if !self.hurt_mob(by, amount, world) {
            return false;
        }
        let l = self.living_mut();
        let id = l.id;
        if l.flags & 6 == 0 {
            if player {
                l.flags |= 2;
                l.target = who;
            }
            if let Some(who) = who.filter(|&w| {
                world
                    .body(w)
                    .is_some_and(|b| b.species.is_some() || matches!(w, Target::Player(_)))
            }) {
                let p = self.position;
                let bb = BoundingBox {
                    min: p - DVec3::new(16., 4., 16.),
                    max: p + DVec3::new(17., 5., 17.),
                };
                let angry = player;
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
                && matches!(who, Target::Player(id)
                    if l.owner.eq_ignore_ascii_case(world.name_of(id)));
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
        let fresh = if l.hearts as f32 > 10. {
            if amount <= l.last_damage {
                return false;
            }
            l.health -= amount - l.last_damage;
            l.last_damage = amount;
            false
        } else {
            l.last_damage = amount;
            l.hearts = 20;
            l.health -= amount;
            l.hurt_time = 10;
            true
        };
        let thrown = l.species.modded().is_none_or(|kind| kind.knockback);
        if fresh {
            if let Some(attacker) = from.filter(|_| thrown) {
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
                let pitch = (l.rand.float() - l.rand.float()) * 0.2 + 1.;
                if let Some(sound) = species.death_sound() {
                    say(world, sound, species.volume(), pitch, position);
                }
            }
            self.drop_loot(world);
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
                };
                world.drop_item(position, record);
            }
        } else if fresh {
            let l = self.living_mut();
            let pitch = (l.rand.float() - l.rand.float()) * 0.2 + 1.;
            if let Some(sound) = species.hurt_sound() {
                say(world, sound, species.volume(), pitch, position);
            }
        }
        true
    }

    /// EntityLiving.dropFewItems: up to two of its drop, or the sheep's wool if it has any.
    fn drop_loot(&mut self, world: &mut impl Surroundings) {
        let fire = self.fire;
        let position = self.position;
        let l = self.living_mut();
        let item = match l.species {
            // A mod's creature: each of the drops its kind names, rolled by itself.
            Species::Mod(_) => {
                let drops = l.species.modded().map_or(&[][..], |kind| &kind.drops);
                for drop in drops {
                    let (least, most) = drop.count;
                    let span = u32::from(most.saturating_sub(least)) + 1;
                    let count = u32::from(least) + l.rand.int(span) as u32;
                    for _ in 0..count {
                        let stack = ItemStack {
                            id: drop.item,
                            count: 1,
                            damage: drop.damage.unwrap_or(0),
                        };
                        world.drop_item(position, stack);
                    }
                }
                return;
            }
            Species::Sheep => {
                if l.flags & 16 == 0 {
                    let wool = ItemStack {
                        id: block::WOOL.into(),
                        count: 1,
                        damage: (l.flags & 15).into(),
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
                for _ in 0..l.rand.int(3) + 1 {
                    let ink = ItemStack {
                        id: 351,
                        count: 1,
                        damage: 0,
                    };
                    world.drop_item(position, ink);
                }
                return;
            }
            Species::Spider => 287,
            Species::Creeper | Species::Ghast => 289,
            Species::PigZombie => 320,
            // EntitySkeleton.dropFewItems: up to two arrows, then up to two bones.
            Species::Skeleton => {
                for item in [262, 352] {
                    for _ in 0..l.rand.int(3) {
                        let stack = ItemStack {
                            id: item,
                            count: 1,
                            damage: 0,
                        };
                        world.drop_item(position, stack);
                    }
                }
                return;
            }
        };
        for _ in 0..l.rand.int(3) {
            let stack = ItemStack {
                id: item,
                count: 1,
                damage: 0,
            };
            world.drop_item(position, stack);
        }
    }
}
