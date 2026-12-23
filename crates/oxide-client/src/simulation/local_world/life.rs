//! The player in the world: its tick, health, harm and death, respawning, beds and sleep, and the
//! items it picks up and throws.

use super::*;
use crate::rules::Regeneration;

/// ItemFood.getMaxItemUseDuration of Beta 1.8.
pub(super) const EATING_TICKS: i32 = 32;

/// DamageSource of Beta 1.8, as far as its rules tell one hurt from another. Armour takes its
/// share of all of them but starving, as it does in Beta 1.7.3.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Source {
    /// A blow, a blast, a burn: what a raised sword halves, and what tires (hungerDamage 0.3).
    Blow,
    /// setDamageBypassesArmor: fire on the body, a wall, drowning, a fall, the void. A sword
    /// is no help against it and it costs no food.
    Within,
    /// DamageSource.starve: Within, and past the armour too.
    Starve,
    /// DamageSource.magic and indirectMagic of Release 1.0: past the armour as well.
    Magic,
    /// Blows that Release 1.0's protections tell apart: inFire and lava, an explosion, an
    /// arrow.
    Fire,
    Blast,
    Shot,
    /// Within, likewise: the body on fire, a fall, and the void, which nothing wards off.
    Burn,
    Fall,
    Void,
}

impl Source {
    /// DamageSource.unblockable.
    fn within(self) -> bool {
        matches!(
            self,
            Self::Within | Self::Starve | Self::Magic | Self::Burn | Self::Fall | Self::Void
        )
    }
}

impl LocalWorld {
    /// EntityPlayerSP's turn in World.updateEntities: its living update, closing a container
    /// it can't use any more (EntityPlayer.onUpdate), and picking items up. Once dead for 20
    /// ticks it has left the world.
    pub(super) fn update_player(&mut self) {
        if self.life.death_time > 20 {
            return;
        }
        // Entity.updateRidden: off a dead mount, without an update this tick.
        if let Some(v) = self.vehicle
            && self.entities.get(&v).is_none_or(|v| v.dead)
        {
            self.vehicle = None;
            return;
        }
        self.tick_item_use();
        // EntityPlayer.onUpdate: asleep until the bed is gone or it's day; then the fade.
        if self.player.sleeping {
            self.player.sleep_timer = (self.player.sleep_timer + 1).min(100);
            let in_bed = self
                .bed
                .is_some_and(|b| self.terrain.block(b) == block::BED);
            if !in_bed {
                self.wake(true, true, false);
            } else if self.sky_subtracted < 4 {
                self.wake(false, true, true);
            }
        } else if self.player.sleep_timer > 0 {
            self.player.sleep_timer += 1;
            if self.player.sleep_timer >= 110 {
                self.player.sleep_timer = 0;
            }
        }
        if !self.must_close && !self.window_usable() {
            self.must_close = true;
        }
        // EntityPlayerSP.onLivingUpdate: four seconds in a portal take the player through it.
        self.portal_time.0 = self.portal_time.1;
        if std::mem::take(&mut self.in_portal) {
            self.must_close = true;
            if let Some(v) = self.vehicle
                && let Some(mut mount) = self.entities.remove(&v)
            {
                self.mount(v, &mut mount);
                self.entities.insert(v, mount);
            }
            let feet = self.player.feet;
            if self.portal_time.1 == 0. {
                let pitch = self.player_random.float() * 0.4 + 0.8;
                let trigger = crate::sound_rules::Sound::new("portal.trigger", 1., pitch, feet);
                self.sound(trigger);
            }
            self.portal_time.1 += 0.0125;
            if self.portal_time.1 >= 1. {
                self.portal_time.1 = 1.;
                self.portal_cooldown = 10;
                let pitch = self.player_random.float() * 0.4 + 0.8;
                let travel = crate::sound_rules::Sound::new("portal.travel", 1., pitch, feet);
                self.sound(travel);
                self.travelling = true;
            }
        } else if (self.player.effects.left(crate::gameplay::effects::Effect::Nausea))
            .is_some_and(|left| left > 60)
        {
            // EntityPlayerSP.onLivingUpdate of Release 1.0: nausea sways the view as a portal
            // does, and lets go in its last three seconds.
            self.portal_time.1 = (self.portal_time.1 + 0.006_666_667).min(1.);
        } else {
            if self.portal_time.1 > 0. {
                self.portal_time.1 -= 0.05;
            }
            if self.portal_time.1 < 0. {
                self.portal_time.1 = 0.;
            }
        }
        if self.portal_cooldown > 0 {
            self.portal_cooldown -= 1;
        }
        self.tick_player_health();
        self.tick_food();
        // EntityLiving.onLivingUpdate: mobs touching the player's box widened by 0.2 across
        // are pushed apart from it.
        let reach =
            self.player_box()
                .inflate(DVec3::new(f64::from(0.2_f32), 0., f64::from(0.2_f32)));
        let feet = self.player.feet;
        let mut touching = std::mem::take(&mut self.touching);
        self.entities.solid_near(reach, &mut touching);
        for &other in &touching {
            // Entity.applyEntityCollision leaves a rider and its mount be.
            let touched = |mob: &Entity| {
                matches!(mob.kind, Kind::Mob(_) | Kind::Boat(_) | Kind::Minecart(_))
                    && !mob.dead
                    && mob.rider != Some(Target::Player)
                    && mob.bounds().intersects(reach)
            };
            let Some(mob) = self.entities.get_mut_if(other, touched) else {
                continue;
            };
            if !matches!(mob.kind, Kind::Minecart(_)) {
                let push = collision_push(mob.position, feet);
                mob.motion.velocity += push;
                self.push -= push;
            } else if let Some(push) = minecarts::cart_apart(mob.position, feet) {
                // EntityMinecart.applyEntityCollision: the cart takes most of it.
                mob.motion.velocity -= push;
                self.push += push / 4.;
            }
        }
        self.touching = touching;
        self.pick_up();
        if let Some(v) = self.vehicle {
            self.position_rider(v, Target::Player);
        }
    }

    /// Where EntityPlayer.sleepInBedAt lays the player in `bed`: posX, posY and posZ.
    fn lying(&self, bed: IVec3) -> DVec3 {
        let (across, along) = match self.terrain.block_state(bed).1 & 3 {
            0 => (0.5, 0.9),
            1 => (0.1, 0.5),
            2 => (0.5, 0.1),
            _ => (0.9, 0.5),
        };
        DVec3::new(
            f64::from(bed.x as f32 + across),
            f64::from(bed.y as f32 + 15. / 16.),
            f64::from(bed.z as f32 + along),
        )
    }

    /// The player's boundingBox: 0.6 by 1.8, or 0.2 by 0.2 lying in bed or dead
    /// (EntityPlayer.sleepInBedAt's and onDeath's setSize).
    pub(super) fn player_box(&self) -> BoundingBox {
        if self.player.sleeping || self.player.health <= 0 {
            let half = DVec3::new(f64::from(0.1_f32), 0., f64::from(0.1_f32));
            let feet = self.player.feet;
            BoundingBox {
                min: feet - half,
                max: feet + half + DVec3::Y * f64::from(0.2_f32),
            }
        } else {
            crate::player::body(self.player.feet)
        }
    }

    /// The player's posY: its eyes, 1.62 up, or 0.2 lying in bed, or 0.1 dead (yOffset).
    pub(super) fn eyes(&self) -> DVec3 {
        let height = if self.player.sleeping {
            0.2_f32
        } else if self.player.health <= 0 {
            0.1
        } else {
            1.62 - self.y_size
        };
        self.player.feet + DVec3::Y * f64::from(height)
    }

    /// SpawnerAnimals.performSleepSpawning: up to 20 tries at a spider, zombie or skeleton
    /// within 32 blocks that could walk to the sleeper; one that can appears beside the bed and
    /// wakes the player.
    pub(super) fn sleep_spawn(&mut self) -> bool {
        use crate::world_mobs::Species;
        let Some(bed) = self.bed else {
            return false;
        };
        let lying = self.lying(bed);
        let floor = lying.floor().as_ivec3();
        for _ in 0..20 {
            let mut roll = |n: u32| self.random.int(n) as i32;
            let x = floor.x + roll(32) - roll(32);
            let z = floor.z + roll(32) - roll(32);
            let y = (floor.y + roll(16) - roll(16)).clamp(1, 128);
            let species = [Species::Spider, Species::Zombie, Species::Skeleton][roll(3) as usize];
            // A monster the rules keep from spawning by itself does not come for a sleeper.
            if !self.spawns_naturally(species) {
                continue;
            }
            let mut top = y;
            while top > 2 && !block_update::normal(self.terrain.block(IVec3::new(x, top - 1, z))) {
                top -= 1;
            }
            while !self.can_stand(IVec3::new(x, top, z)) && top < y + 16 && top < 128 {
                top += 1;
            }
            if top >= y + 16 || top >= 128 {
                continue;
            }
            let at = DVec3::new(
                f64::from(x as f32 + 0.5),
                f64::from(top as f32),
                f64::from(z as f32 + 0.5),
            );
            let seed = self.seed_entity();
            let mut mob = crate::world_mobs::new_mob(species, at, seed, self);
            mob.yaw = self.random.float() * 360.;
            if !self.can_spawn(&mut mob) {
                continue;
            }
            // Pathfinder.createEntityPathTo the sleeper's feet (yOffset 0.2), within 32.
            let to = lying - DVec3::Y * f64::from(0.2_f32);
            let size = species.size();
            let path =
                crate::pathfinding::find(&self.terrain, at, mob.bounds().min, size, to, 32., 8.);
            let Some(end) = path.filter(|p| p.len() > 1).map(|p| p.last()) else {
                continue;
            };
            let near = |a: i32, b: f64| (f64::from(a) - b).abs() < 1.5;
            if !(near(end.x, lying.x) && near(end.z, lying.z) && near(end.y, lying.y)) {
                continue;
            }
            let spot = self.bed_spot(bed, 1).unwrap_or(IVec3::new(x, top + 1, z));
            let at = DVec3::new(
                f64::from(spot.x as f32 + 0.5),
                f64::from(spot.y),
                f64::from(spot.z as f32 + 0.5),
            );
            (mob.position, mob.previous, mob.yaw, mob.pitch) = (at, at, 0., 0.);
            mob.living_mut().previous_yaw = 0.;
            let id = self.add_entity(mob);
            self.creature_init(species, id);
            self.wake(true, false, false);
            if let Some(mut mob) = id.and_then(|id| self.entities.remove(&id)) {
                mob.talk(self);
                self.entities.insert(id.expect("added"), mob);
            }
            return true;
        }
        false
    }

    /// EntityPlayer.onLivingUpdate: items in the body's box widened by a block across, once
    /// their delay is over (EntityItem.onCollideWithPlayer).
    fn pick_up(&mut self) {
        if self.player.health <= 0 {
            return;
        }
        // EntitySlime.onCollideWithPlayer, a magma cube's too.
        let reach = self.player_box().inflate(DVec3::new(1., 0., 1.));
        let slimes: Vec<i32> = self
            .entities
            .iter()
            .filter(|(_, e)| {
                e.living()
                    .is_some_and(|l| l.species.slimy())
                    && !e.dead
                    && e.bounds().intersects(reach)
            })
            .map(|(&id, _)| id)
            .collect();
        for id in slimes {
            if let Some(mut slime) = self.entities.remove(&id) {
                slime.touch_player(self);
                self.entities.insert(id, slime);
            }
        }
        let reach = self.player_box().inflate(DVec3::new(1., 0., 1.));
        if self.rules.mechanics.experience {
            self.take_orbs(reach);
        }
        let touching: Vec<i32> = self
            .entities
            .iter()
            .filter(|(_, e)| {
                let arrow =
                    matches!(&e.kind, Kind::Arrow(a) if a.in_ground && a.player && a.shake <= 0);
                (matches!(e.kind, Kind::Item { delay: 0, .. }) || arrow)
                    && !e.dead
                    && e.bounds().intersects(reach)
            })
            .map(|(&id, _)| id)
            .collect();
        for id in touching {
            let entity = self.entities.get_mut(&id).expect("listed above");
            // EntityArrow.onCollideWithPlayer.
            if let Kind::Arrow(a) = &mut entity.kind {
                let mut arrow = ItemStack {
                    id: 262,
                    count: 1,
                    damage: 0,
                    enchants: Default::default(),
                };
                if give(&mut self.player.slots, &mut arrow) {
                    // The pop's pitch; the session plays the pop for every pickup.
                    a.rand.float();
                    a.rand.float();
                    self.entities.remove(&id);
                    self.gone.push((id, true));
                }
                continue;
            }
            if let Kind::Item { stack, .. } = &mut entity.kind
                && give(&mut self.player.slots, stack)
            {
                self.entities.remove(&id);
                self.gone.push((id, true));
            }
        }
    }

    /// EntityPlayer.dropPlayerItemWithRandomChoice's start: 0.3 below posY, which is at the
    /// eyes in singleplayer, plus getEyeHeight's 0.12.
    fn drop_point(&self) -> DVec3 {
        let feet = self.player.feet;
        let y = feet.y + f64::from(1.62_f32) - f64::from(0.3_f32) + f64::from(0.12_f32);
        DVec3::new(feet.x, y, feet.z)
    }

    /// EntityPlayer.dropPlayerItemWithRandomChoice(stack, false): thrown where the player
    /// looks, picked up after 40 ticks.
    pub(crate) fn throw(&mut self, stack: ItemStack) {
        let at = self.drop_point();
        let pi = std::f32::consts::PI;
        let (yaw, pitch) = (self.player.yaw / 180. * pi, self.player.pitch / 180. * pi);
        let mut motion = DVec3::new(
            f64::from(-java_sin(yaw) * java_cos(pitch) * 0.3),
            f64::from(-java_sin(pitch) * 0.3 + 0.1),
            f64::from(java_cos(yaw) * java_cos(pitch) * 0.3),
        );
        let r = &mut self.player_random;
        let angle = r.float() * pi * 2.;
        let spread = 0.02 * r.float();
        motion.x += f64::from(angle).cos() * f64::from(spread);
        motion.y += f64::from((r.float() - r.float()) * 0.1);
        motion.z += f64::from(angle).sin() * f64::from(spread);
        self.drop_by_player(at, stack, motion);
    }

    /// EntityPlayer.dropPlayerItemWithRandomChoice(stack, true): flung any way at up to half a
    /// block a tick.
    fn scatter(&mut self, stack: ItemStack) {
        let at = self.drop_point();
        let r = &mut self.player_random;
        let speed = r.float() * 0.5;
        let angle = r.float() * std::f32::consts::PI * 2.;
        let motion = DVec3::new(
            f64::from(-java_sin(angle) * speed),
            f64::from(0.2_f32),
            f64::from(java_cos(angle) * speed),
        );
        self.drop_by_player(at, stack, motion);
    }

    /// The player's drops, which SinglePlayerCommands' drops setting spares: they start
    /// 6000 ticks younger than the items it takes (PlayerHelper.givePlayerItem).
    fn drop_by_player(&mut self, at: DVec3, stack: ItemStack, motion: DVec3) {
        let id = self.new_item(at, stack, Some(motion), 40);
        if !self.cheats.drops
            && let Some(Kind::Item { age, .. }) = id
                .and_then(|id| self.entities.get_mut(&id))
                .map(|e| &mut e.kind)
        {
            *age = -6000;
        }
    }

    /// Damage the movement code found: drowning (`fall` false) or a fall.
    pub(crate) fn queue_movement_damage(&mut self, amount: i32, fall: bool) {
        // SinglePlayerCommands: EntityPlayerSP.fall does nothing without fall damage, and
        // the air stays full without water damage.
        if fall && !self.cheats.fall_damage || !fall && !self.cheats.water_damage {
            return;
        }
        let list = if fall {
            &mut self.life.falls
        } else {
            &mut self.life.drowned
        };
        if list.len() < 64 {
            list.push(amount);
        }
    }

    /// The player's update as far as it needs the world (Entity and EntityLiving.
    /// onEntityUpdate, EntityPlayer.onLivingUpdate, Entity.moveEntity): fire, lava, the void,
    /// suffocation, drowning, Peaceful healing, falls, burning blocks and cactus. Oxide's
    /// movement code moves the player and finds the falls and drowning.
    fn tick_player_health(&mut self) {
        let feet = self.player.feet;
        let body = self.player_box();
        self.life.ticks += 1;
        // Entity.handleWaterMovement: the body less 0.4 at each end.
        let water = body
            .inflate(DVec3::new(0., -f64::from(0.4_f32), 0.))
            .inflate(DVec3::splat(-0.001));
        // SinglePlayerCommands' watermovement off: handleWaterMovement and
        // handleLavaMovement say no.
        let fluids = self.cheats.water_movement;
        let in_water =
            fluids && crate::movement_environment::water_current_box(&self.terrain, water).0;
        if in_water {
            self.player.fire = 0;
        }
        if self.player.fire > 0 {
            // Entity.onEntityUpdate: fire burns out four times as fast on the fireproof.
            if self.cheats.fire_immune {
                self.player.fire = (self.player.fire - 4).max(0);
            } else {
                if self.player.fire % 20 == 0 && !self.resists_fire() {
                    self.attack_from(None, 1, false, Source::Burn);
                }
                self.player.fire -= 1;
            }
        }
        // Entity.setOnFireFromLava.
        if fluids
            && !self.cheats.fire_immune
            && crate::movement_environment::in_lava(&self.terrain, body)
        {
            if !self.resists_fire() {
                self.attack_from(None, 4, false, Source::Fire);
            }
            self.player.fire = 600;
        }
        // EntityLiving.kill, once posY (the eyes) is below -64.
        if self.eyes().y < -64. {
            self.attack_unstoppably(None, 4);
        }
        if self.player.health > 0 && !self.player.sleeping && self.inside_opaque_block() {
            self.attack_from(None, 1, false, Source::Within);
        }
        // EntityLiving.onEntityUpdate: drowning, and eyes in water put out fire.
        for amount in std::mem::take(&mut self.life.drowned) {
            self.attack_from(None, amount, false, Source::Within);
        }
        let eyes = feet + DVec3::Y * crate::player::MATERIAL_EYE_HEIGHT;
        if self.player.health > 0 && crate::interactions::eyes_in_water(&self.terrain, eyes) {
            self.player.fire = 0;
        }
        self.life.hearts = (self.life.hearts - 1).max(0);
        if self.player.health <= 0 {
            self.life.death_time += 1;
            if self.life.death_time == 20 {
                self.leave_own_experience();
            }
        }
        self.tick_player_effects();
        if self.rules.mechanics.regeneration != Regeneration::None
            && self.difficulty == 0
            && self.player.health < 20
            && self.life.ticks % 20 == 0
        {
            self.heal(1);
        }
        // Entity.moveEntity: updateFallState, then burning and block collisions.
        for amount in std::mem::take(&mut self.life.falls) {
            self.attack_from(None, amount, false, Source::Fall);
        }
        // Entity.moveEntity: fire or lava touching the body burns; water or rain puts it out.
        let inside = body.inflate(DVec3::splat(-0.001));
        let blocks: Vec<IVec3> = crate::movement_environment::blocks(inside).collect();
        let burning = blocks.iter().any(|&p| {
            let id = self.terrain.block(p);
            id == block::FIRE || crate::movement_environment::lava(id)
        });
        let eyes = (feet + DVec3::Y * f64::from(1.62_f32)).floor().as_ivec3();
        let wet = in_water || self.blocks(|b| b.rained_on(eyes));
        if burning {
            // Entity.dealFireDamage spares the fireproof.
            if !self.cheats.fire_immune && !self.resists_fire() {
                self.attack_from(None, 1, false, Source::Fire);
            }
            if !wet {
                self.player.fire += 1;
                if self.player.fire == 0 {
                    self.player.fire = 300;
                }
            }
        } else if self.player.fire <= 0 {
            self.player.fire = -20;
        }
        if wet && self.player.fire > 0 {
            self.player_events.push(PlayerEvent::Fizz);
            self.player.fire = -20;
        }
        // Entity.doBlockCollisions: BlockCactus.onEntityCollidedWithBlock.
        if blocks
            .iter()
            .any(|&p| self.terrain.block(p) == block::CACTUS)
        {
            self.attack(1);
        }
        // BlockPortal.onEntityCollidedWithBlock and EntityPlayer.setInPortal, not when riding.
        if self.vehicle.is_none()
            && blocks
                .iter()
                .any(|&p| self.terrain.block(p) == block::PORTAL)
        {
            if self.portal_cooldown > 0 {
                self.portal_cooldown = 10;
            } else {
                self.in_portal = true;
            }
        }
        self.touch_end_portal(&blocks);
        self.press_plates(inside);
    }

    /// Entity.isEntityInsideOpaqueBlock: any corner of a small box at the eyes (posY plus
    /// getEyeHeight's 0.12) in a normal cube.
    fn inside_opaque_block(&self) -> bool {
        let eyes = self.eyes() + DVec3::Y * f64::from(0.12_f32);
        (0..8).any(|i| {
            let x = ((i & 1) as f32 - 0.5) * 0.6 * 0.9;
            let y = (((i >> 1) & 1) as f32 - 0.5) * 0.1;
            let z = (((i >> 2) & 1) as f32 - 0.5) * 0.6 * 0.9;
            let p = (eyes + DVec3::new(x.into(), y.into(), z.into()))
                .floor()
                .as_ivec3();
            block_update::normal(self.terrain.block(p))
        })
    }

    /// HowManyItems' heal button: heal(100), and a burning player put out at minus its
    /// fireResistance with random.fizz.
    pub(crate) fn cheat_heal(&mut self) {
        self.heal(100);
        if self.player.fire > 0 {
            self.player.fire = -20;
            self.player_events.push(PlayerEvent::Fizz);
        }
    }

    /// EntityLiving.heal.
    pub(super) fn heal(&mut self, amount: i16) {
        if self.player.health > 0 {
            self.player.health = (self.player.health + amount).min(20);
            self.life.hearts = 10;
        }
    }

    /// A hit that Creative mode does not stop: the void's, and the kill command's.
    pub(super) fn attack_unstoppably(&mut self, by: Option<Attacker>, amount: i32) -> bool {
        let before = std::mem::replace(&mut self.harms_creative, true);
        let hit = self.attack_from(by, amount, false, Source::Void);
        self.harms_creative = before;
        hit
    }

    /// EntityPlayer.attackEntityFrom with no attacker, then EntityLiving's: within the last
    /// fresh hit's invulnerability a hit only deals what it exceeds the last by, without the
    /// hurt. Returns whether it hit.
    pub(crate) fn attack(&mut self, amount: i32) -> bool {
        self.attack_by(None, amount, false)
    }

    /// EntityPlayer.attackEntityFrom: a sleeper wakes, and a monster's or an arrow's hit
    /// scales with the difficulty (none in Peaceful, a third plus one in Easy, half again in
    /// Hard). Then EntityLiving's, with the knockback from an attacker at `from`.
    pub(crate) fn attack_by(&mut self, by: Option<Attacker>, amount: i32, monster: bool) -> bool {
        self.attack_from(by, amount, monster, Source::Blow)
    }

    /// `attack_by`, for a hurt of the kind `source`.
    pub(super) fn attack_from(
        &mut self,
        by: Option<Attacker>,
        mut amount: i32,
        monster: bool,
        source: Source,
    ) -> bool {
        let from = by.map(|b| b.at);
        if self.player.health <= 0 {
            return false;
        }
        // Release 1.6.4's EntityPlayer.attackEntityFrom: in Creative (capabilities.
        // disableDamage) only what DamageSource.canHarmInCreative allows gets through, the
        // void and the kill command.
        if self.creative && !self.harms_creative {
            return false;
        }
        if self.player.sleeping {
            self.wake(true, true, false);
        }
        if monster {
            amount = match self.difficulty {
                0 => 0,
                1 => match self.rules.mechanics.easy_damage {
                    crate::rules::EasyDamage::Classic => amount / 3 + 1,
                    crate::rules::EasyDamage::Modern => amount / 2 + 1,
                },
                3 => amount * 3 / 2,
                _ => amount,
            };
        }
        if amount == 0 {
            return false;
        }
        // The player's wolves go for whoever hurt them, sitting or not.
        if let Some(Some(Target::Entity(foe))) = by.map(|b| b.who) {
            self.alert_wolves(foe, false);
        }
        let fresh = self.life.hearts <= 10;
        if fresh {
            self.life.last_hit = amount;
            self.life.hearts = 20;
            self.damage(amount, source);
        } else {
            if amount <= self.life.last_hit {
                return false;
            }
            self.damage(amount - self.life.last_hit, source);
            self.life.last_hit = amount;
        }
        // attackedAtYaw: towards the attacker, from where the player faces.
        let mut attacked_at = 0.;
        if fresh {
            match from {
                // EntityLiving.knockBack.
                Some(at) => {
                    let feet = self.player.feet;
                    let (mut dx, mut dz) = (at.x - feet.x, at.z - feet.z);
                    while dx * dx + dz * dz < 1e-4 {
                        dx = (self.math.double() - self.math.double()) * 0.01;
                        dz = (self.math.double() - self.math.double()) * 0.01;
                    }
                    let degrees = dz.atan2(dx) * 180. / f64::from(std::f32::consts::PI);
                    attacked_at = degrees as f32 - self.player.yaw;
                    let length = f64::from((dx * dx + dz * dz).sqrt() as f32);
                    let push = f64::from(0.4_f32);
                    let v = &mut self.motion;
                    *v /= 2.;
                    v.x -= dx / length * push;
                    v.y += push;
                    v.z -= dz / length * push;
                    v.y = v.y.min(push);
                    self.knocked = Some(*v);
                }
                // attackedAtYaw, for the hurt tilt.
                None => {
                    attacked_at = ((self.math.double() * 2.) as i32 * 180) as f32;
                }
            }
        }
        if self.player.health <= 0 {
            self.die(fresh, from.map(|_| attacked_at));
        } else if fresh && self.cheats.damage {
            // SinglePlayerCommands without damage: no hurt sound (getHurtSound), and the
            // tilt is reset before it shows.
            self.player_events.push(PlayerEvent::Hurt);
        }
        true
    }

    /// EntityPlayer.damageEntity: armour takes what it can, keeping the remainder for the
    /// next hit, and wears by the whole hit.
    ///
    /// Beta 1.8's first halves a blow met with a raised sword (rounding up), and every blow
    /// that lands tires the player by 0.3.
    ///
    /// Release 1.0's armour (`mechanics.durability`) is no help against what is `Within`, and
    /// wears by a quarter of the hit (InventoryPlayer.damageArmor). Resistance comes last.
    fn damage(&mut self, mut amount: i32, source: Source) {
        // SinglePlayerCommands' damage off: EntityPlayerSP.damageEntity does nothing.
        if !self.cheats.damage {
            return;
        }
        let late = self.rules.mechanics.durability == crate::rules::Age::Modern;
        let bare = matches!(source, Source::Starve | Source::Magic) || late && source.within();
        if bare {
            self.lose(amount, source);
            return;
        }
        if !source.within() {
            if self.blocking() {
                amount = (1 + amount) >> 1;
            }
            self.exhaust(0.3);
        }
        let total = amount * (25 - i32::from(crate::inventory::armor(&self.player.slots)))
            + self.life.remainder;
        // ItemStack.damageItem of Release 1.0 asks the item in the hand, not the armour.
        let held = self.player.slots[36 + usize::from(self.selected).min(8)];
        for slot in &mut self.player.slots[5..9] {
            if slot.is_some_and(|s| (298..=317).contains(&s.id))
                && !enchanting::spared(held, &mut self.random)
            {
                damage_item(slot, if late { (amount / 4).max(1) } else { amount } as u16);
            }
        }
        self.life.remainder = total % 25;
        self.lose(total / 25, source);
    }

    /// EntityLiving.func_40128_b and EntityPlayer's over it: what resistance leaves of a hurt,
    /// and then what the protections worn leave of that.
    fn lose(&mut self, amount: i32, source: Source) {
        let effects = &self.player.effects;
        let amount = effects.resist(amount, &mut self.life.remainder);
        self.player.health -= self.warded(amount, source) as i16;
    }

    /// EntityPlayer.onDeath: everything carried is flung about (InventoryPlayer.dropAllItems,
    /// the main inventory from the hotbar, then the armour from the boots).
    /// The body hops 0.1 up and, killed by something, 0.1 away from it (`attacked_at`).
    fn die(&mut self, fresh: bool, attacked_at: Option<f32>) {
        self.player.using = None;
        self.player.effects.clear();
        if fresh {
            self.player_events.push(PlayerEvent::Died);
        }
        let (x, z) = attacked_at.map_or((0., 0.), |a| {
            let angle = (a + self.player.yaw) * std::f32::consts::PI / 180.;
            (
                -crate::lighting::java_cos(angle) * 0.1,
                -crate::lighting::java_sin(angle) * 0.1,
            )
        });
        self.motion = DVec3::new(x.into(), f64::from(0.1_f32), z.into());
        self.knocked = Some(self.motion);
        // SinglePlayerCommands' keepitems: EntityPlayerSP.onDeath keeps the armour and main
        // inventory for the next player and empties them, so nothing drops.
        if self.cheats.keep_items {
            let mut kept = [None; 40];
            kept.copy_from_slice(&self.player.slots[5..45]);
            self.kept = Some(kept);
            self.player.slots[5..45].fill(None);
        }
        let order = (36..45).chain(9..36).chain((5..9).rev());
        for i in order {
            if let Some(stack) = self.player.slots[i].take() {
                self.scatter(stack);
            }
        }
    }

    /// EntityPlayer.addExhaustion: nothing in Creative (capabilities.disableDamage), and
    /// nothing in a world without hunger. FoodStats.addExhaustion holds it to 40.
    pub(crate) fn exhaust(&mut self, amount: f32) {
        if !self.rules.mechanics.hunger || self.creative {
            return;
        }
        let food = &mut self.player.food;
        food.exhaustion = (food.exhaustion + amount).min(40.);
    }

    /// FoodStats.addStats: the level to 20 at most, and saturation by twice the food times
    /// its modifier, never above the level.
    pub(super) fn feed(&mut self, points: i32, saturation: f32) {
        let food = &mut self.player.food;
        food.level = (points + food.level).min(20);
        food.saturation =
            (food.saturation + points as f32 * saturation * 2.).min(food.level as f32);
    }

    /// FoodStats.onUpdate, after the living update, in a world with hunger: every 4 of
    /// exhaustion costs one of saturation or, that gone and off Peaceful, one of the level.
    /// Fed to 18 and hurt, half a heart is healed every 80 ticks (where regeneration is by
    /// hunger); starved, half a heart is lost every 80: down to 5 hearts on Easy, to half a
    /// heart on Normal, to death on Hard.
    fn tick_food(&mut self) {
        // Creative too: only addExhaustion is stopped there, and a starved Creative player is
        // not hurt (`attack_from`).
        if !self.rules.mechanics.hunger || self.player.health <= 0 {
            return;
        }
        let difficulty = self.difficulty;
        let heals = self.rules.mechanics.regeneration == Regeneration::Hunger;
        let health = self.player.health;
        let mut food = self.player.food;
        let (mut heal, mut starve) = (false, false);
        if food.exhaustion > 4. {
            food.exhaustion -= 4.;
            if food.saturation > 0. {
                food.saturation = (food.saturation - 1.).max(0.);
            } else if difficulty > 0 {
                food.level = (food.level - 1).max(0);
            }
        }
        // EntityPlayer.shouldHeal: alive and short of 20.
        if heals && food.level >= 18 && health < 20 {
            food.timer += 1;
            if food.timer >= 80 {
                food.timer = 0;
                heal = true;
            }
        } else if food.level <= 0 {
            food.timer += 1;
            if food.timer >= 80 {
                food.timer = 0;
                starve = health > 10 || difficulty >= 3 || health > 1 && difficulty >= 2;
            }
        } else {
            food.timer = 0;
        }
        self.player.food = food;
        if heal {
            self.heal(1);
        }
        if starve {
            self.attack_from(None, 1, false, Source::Starve);
        }
    }

    /// EntityPlayer.func_35162_ad: a sword is raised.
    pub(super) fn blocking(&self) -> bool {
        self.player
            .using
            .is_some_and(|u| u.action == crate::world_save::UseAction::Block)
    }

    /// The start of Beta 1.8's EntityPlayer.onUpdate: an item in use is let go of when
    /// another is in the hand; food is eaten when its 32 ticks are up, with the sound and
    /// the crumbs of eating every fourth tick of the last 25.
    pub(super) fn tick_item_use(&mut self) {
        use crate::world_save::UseAction;
        let Some(mut using) = self.player.using else {
            return;
        };
        let held = self.player.slots[36 + usize::from(self.selected)];
        if using.slot != self.selected
            || held.is_none_or(|s| s.id != using.id)
            || self.player.health <= 0
            || self.player.sleeping
        {
            self.player.using = None;
            return;
        }
        // EntityPlayer.onUpdate: the count is looked at for the sound before it goes down.
        let before = EATING_TICKS - using.ticks;
        using.ticks += 1;
        self.player.using = Some(using);
        if !matches!(using.action, UseAction::Eat | UseAction::Drink) {
            return;
        }
        let left = EATING_TICKS - using.ticks;
        if left > 0 && before <= 25 && before % 4 == 0 {
            self.chew(using, 5);
        }
        if left <= 0 {
            self.chew(using, 16);
            let mut slots = self.player.slots;
            let index = 36 + usize::from(self.selected);
            // Release 1.6.4's Creative: the stack in the hand is not used up.
            let eaten = match using.action {
                UseAction::Drink if using.id == crate::late::POTION => {
                    self.drink_potion(&mut slots, index)
                }
                UseAction::Drink => self.drink(&mut slots[index]),
                _ => self.eat(&mut slots[index]),
            };
            if eaten && using.action == UseAction::Eat {
                self.burp();
            }
            if !self.creative || !eaten {
                self.player.slots = slots;
            }
            self.player.using = None;
        }
    }

    /// Minecraft.respawn without a bed: World.setSpawnLocation walks the spawn to solid
    /// ground, then a new player starts above it, and the terrain around is built.
    pub(crate) fn respawn(&mut self) -> Result<()> {
        // Back before the body was gone: what it leaves, it leaves now.
        if self.player.health <= 0 && self.life.death_time < 20 {
            self.leave_own_experience();
        }
        let experience = self.player.experience;
        // WorldProviderHell.canRespawnHere is false: back to the Overworld first, its terrain
        // built round where the player comes out ("Leaving the Nether").
        if self.in_nether() {
            self.leave()?;
            let centre = self.player.feet;
            self.building.push(Building {
                next: 0,
                title: "Leaving the Nether",
                centre,
                arrive: Arrival::Stay,
            });
        } else if self.player.dimension != 0 {
            // Nor can one respawn in the End, or in a dimension a mod added.
            let title = if self.in_end() {
                "Leaving the End"
            } else {
                "Loading level"
            };
            let centre = self.player.feet;
            self.leave_to(0, centre)?;
            self.building.push(Building {
                next: 0,
                title,
                centre,
                arrive: Arrival::Stay,
            });
        }
        // Minecraft.respawn: the bed slept in, if it's still there with room beside it
        // (EntityPlayer.func_25060_a loads the four chunks 3 blocks round it first).
        let home = self.player.spawn_bed;
        let mut at_bed = None;
        if let Some(b) = home {
            for (dx, dz) in [(-3, -3), (3, -3), (-3, 3), (3, 3)] {
                self.load(chunk_of(b + IVec3::new(dx, 0, dz)))?;
            }
            light_queue::drain(self);
            if self.terrain.block(b) == block::BED {
                at_bed = self.bed_spot(b, 0);
            }
            if at_bed.is_none() {
                self.messages
                    .push("Your home bed was missing or obstructed");
            }
        }
        let mut spawn = self.spawn;
        self.centre = (spawn.x >> 4, spawn.z >> 4);
        if spawn.y <= 0 {
            spawn.y = 64;
        }
        let step = |random: &mut JavaRandom| random.int(8) as i32 - random.int(8) as i32;
        while self.first_uncovered(spawn.x, spawn.z)? == block::AIR {
            spawn.x += step(&mut self.random);
            spawn.z += step(&mut self.random);
        }
        self.save.set_spawn(spawn);
        self.spawn = spawn;
        self.vehicle = None;
        let feet = spawn.as_dvec3() + DVec3::new(0.5, 1., 0.5);
        self.centre = current_chunk(feet);
        let feet = match at_bed {
            Some(b) => {
                let feet = DVec3::new(
                    f64::from(b.x as f32 + 0.5),
                    f64::from(b.y as f32 + 0.1),
                    f64::from(b.z as f32 + 0.5),
                );
                self.centre = current_chunk(feet);
                feet
            }
            None => feet,
        };
        // Then the "Respawning" screen while the terrain round the player is built.
        self.building.push(Building {
            next: 0,
            title: "Respawning",
            centre: feet,
            arrive: Arrival::Stay,
        });
        let mut new = self.new_player(feet);
        new.experience = experience;
        let before = std::mem::replace(&mut self.player, new);
        self.keep_from_the_end(before);
        if at_bed.is_some() {
            self.player.feet = feet;
            self.player.spawn_bed = home;
        }
        self.bed = None;
        // The new EntityPlayerSP has no fishEntity.
        (self.hook, self.hook_left) = (None, None);
        self.life = Life::default();
        self.player_order = self.next_entity;
        // PlayerHelper.setup: keepitems gives the new player what the last one died with.
        if let Some(kept) = self.kept.take() {
            self.player.slots[5..45].copy_from_slice(&kept);
        }
        Ok(())
    }

    /// BlockBed.blockActivated: from the foot, the head; a bed whose sleeper is gone is freed;
    /// then EntityPlayer.sleepInBedAt: only at night, from within 3 blocks across and 2 up.
    pub(super) fn use_bed(&mut self, mut p: IVec3) {
        // A world whose rules have no sleeping: a bed is furniture, here and in the Nether.
        if !self.rules.mechanics.beds {
            return;
        }
        let mut meta = self.terrain.block_state(p).1;
        if meta & 8 == 0 {
            p += bed_step(meta);
            if self.terrain.block(p) != block::BED {
                return;
            }
            meta = self.terrain.block_state(p).1;
        }
        // BlockBed.blockActivated: there's no sleeping in the Nether, nor in the End; the bed
        // blows up.
        if self.in_nether() || self.in_end() {
            self.set_block(p, block::AIR, 0);
            // Beta steps on from the head, not back to the foot (which goes with the head).
            let past = p + bed_step(meta);
            if self.terrain.block(past) == block::BED {
                self.set_block(past, block::AIR, 0);
            }
            let centre = |v: i32| f64::from(v as f32 + 0.5);
            let at = DVec3::new(centre(past.x), centre(past.y), centre(past.z));
            self.explode(at, 5., None, true);
            return;
        }
        if meta & 4 != 0 {
            if self.player.sleeping && self.bed == Some(p) {
                self.messages.push("This bed is occupied");
                return;
            }
            self.blocks(|b| b.set_meta_notify(p, meta & !4));
        }
        if self.player.sleeping || self.player.health <= 0 {
            return;
        }
        if self.sky_subtracted < 4 {
            self.messages.push("You can only sleep at night");
            return;
        }
        let eyes = self.eyes();
        let d = eyes - p.as_dvec3();
        if d.x.abs() > 3. || d.y.abs() > 2. || d.z.abs() > 3. {
            return;
        }
        self.player.sleeping = true;
        self.player.sleep_timer = 0;
        // Laid on the bed, a 0.2 block box with the eyes 0.2 up, and stopped.
        let feet = self.lying(p) - DVec3::Y * f64::from(0.2_f32);
        self.player.feet = feet;
        self.moved = Some(feet);
        self.knocked = Some(DVec3::ZERO);
        self.bed = Some(p);
        self.all_sleeping = true;
        let meta = self.terrain.block_state(p).1;
        self.blocks(|b| b.set_meta_notify(p, meta | 4));
    }

    /// EntityPlayer.wakeUpPlayer: the bed is freed and the player stands up beside it (or on
    /// it), with the fade starting over (`reset`) or finishing; `home` makes it the spawn.
    pub(crate) fn wake(&mut self, reset: bool, update: bool, home: bool) {
        if let Some(b) = self.bed
            && self.terrain.block(b) == block::BED
        {
            let meta = self.terrain.block_state(b).1;
            self.blocks(|x| x.set_meta_notify(b, meta & !4));
            let spot = self.bed_spot(b, 0).unwrap_or(b + IVec3::Y);
            let feet = DVec3::new(
                f64::from(spot.x as f32 + 0.5),
                f64::from(spot.y as f32 + 1.62 + 0.1) - f64::from(1.62_f32),
                f64::from(spot.z as f32 + 0.5),
            );
            self.player.feet = feet;
            self.moved = Some(feet);
        }
        self.player.sleeping = false;
        if update {
            self.all_sleeping = false;
        }
        self.player.sleep_timer = if reset { 0 } else { 100 };
        if home {
            self.player.spawn_bed = self.bed;
        }
    }

    /// BlockBed.getNearestEmptyChunkCoordinates: the `skip`th place around the bed's two
    /// halves to stand on, with two blocks of air above solid ground.
    fn bed_spot(&self, p: IVec3, mut skip: i32) -> Option<IVec3> {
        let step = bed_step(self.terrain.block_state(p).1);
        for half in 0..=1 {
            let x0 = p.x - step.x * half - 1;
            let z0 = p.z - step.z * half - 1;
            for x in x0..=x0 + 2 {
                for z in z0..=z0 + 2 {
                    let at = |y| IVec3::new(x, y, z);
                    if block_update::normal(self.terrain.block(at(p.y - 1)))
                        && self.terrain.block(at(p.y)) == block::AIR
                        && self.terrain.block(at(p.y + 1)) == block::AIR
                    {
                        if skip <= 0 {
                            return Some(at(p.y));
                        }
                        skip -= 1;
                    }
                }
            }
        }
        None
    }
}
