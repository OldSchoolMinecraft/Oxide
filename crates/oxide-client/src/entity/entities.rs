use std::{collections::BTreeMap, sync::OnceLock};
use web_time::{Duration, Instant};

use anyhow::{Result, ensure};
use glam::{DVec3, IVec3};

pub type Metadata = BTreeMap<u8, u8>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kind {
    Player(String),
    Painting {
        title: String,
        direction: u8,
        width: u16,
        height: u16,
    },
    Mob(u8),
    /// A creature of a mod's own, by its number (`content::mob_number`): the mod draws it.
    /// Its box is `width` by `height` in 256ths of a block, and with `body` the player can
    /// point at it.
    Modded {
        number: u8,
        width: u16,
        height: u16,
        body: bool,
    },
    Item {
        id: i16,
        damage: i16,
        count: u8,
    },
    Object {
        kind: u8,
    },
}

#[derive(Debug)]
pub enum Update {
    Equipment {
        id: i32,
        slot: u8,
        stack: Option<crate::inventory::ItemStack>,
    },
    EquippedSpawn {
        spawn: Box<Update>,
        held: Option<crate::inventory::ItemStack>,
    },
    Velocity {
        id: i32,
        velocity: DVec3,
    },
    MovingSpawn {
        spawn: Box<Update>,
        velocity: DVec3,
    },
    Spawn {
        id: i32,
        kind: Kind,
        position: DVec3,
        yaw: f32,
        pitch: f32,
        metadata: Metadata,
    },
    Relative {
        id: i32,
        delta: DVec3,
        look: Option<(f32, f32)>,
    },
    Teleport {
        id: i32,
        position: DVec3,
        yaw: f32,
        pitch: f32,
    },
    Remove(i32),
    Swing(i32),
    Metadata {
        id: i32,
        values: Metadata,
    },
    Status {
        id: i32,
        status: u8,
    },
    /// The numbers a mod's creature is drawn by (`Entity::shown`).
    Shown {
        id: i32,
        values: [f32; 8],
    },
}

pub struct Entity {
    /// Protocol order: hand, boots, leggings, chestplate, helmet.
    pub equipment: [Option<crate::inventory::ItemStack>; 5],
    pub riding: Option<i32>,
    /// A vehicle's timeSinceHit, currentDamage and rockDirection; only native singleplayer
    /// sets them (Beta's multiplayer client never has the damage to rock with).
    pub rock: (i32, i32, i32),
    pub sleeping: Option<IVec3>,
    pub drop_motion: crate::drop_physics::Motion,
    pub projectile: crate::projectile::Motion,
    pub drop_phase: f32,
    pub created: Instant,
    pub airborne: bool,
    pub mob_animation: crate::mob_animation::MobAnimation,
    /// The numbers a mod's creature is drawn by, on the tick before the last and on the last.
    pub shown: ([f32; 8], [f32; 8]),
    /// What a server says they are to be, and in how many ticks, as with where it is.
    shown_next: ([f32; 8], u8),
    pub kind: Kind,
    previous_position: DVec3,
    position: DVec3,
    target: DVec3,
    /// Entity.serverPosX/Y/Z: where relative moves count from, without a teleport's lift.
    server: DVec3,
    previous_yaw: f32,
    yaw: f32,
    target_yaw: f32,
    pub pitch: f32,
    previous_pitch: f32,
    target_pitch: f32,
    interpolation_ticks: u8,
    pub metadata: Metadata,
    pub phase: f32,
    pub body_yaw: f32,
    pub head_turn: f32,
    previous_body_yaw: f32,
    previous_head_turn: f32,
    limb_amount: f32,
    previous_limb_amount: f32,
    previous_phase: f32,
    animation_tick: Instant,
    pub moving: bool,
    hurt_ticks: u8,
    death_ticks: Option<u8>,
    attack_swing: crate::swing::Swing,
    local_pose: Option<crate::protocol::Pose>,
    local_swing: Option<f32>,
    in_water: Option<bool>,
    /// Native singleplayer's world moves it; the store only draws it.
    mirrored: bool,
    /// The tick on which `Entities::advance` last looked at the water and ground around it
    /// while it stood still: until the next tick, or until it moves, they are as it found them.
    settled: Option<Instant>,
    /// How a dropped item is drawn among others of its kind (`Entities::group_items`).
    pub item_group: ItemGroup,
    /// What an arrow's renderer keeps between frames; nothing until it is first drawn.
    pub(crate) arrow_look: std::cell::RefCell<Option<Box<crate::object_mesh::ArrowLook>>>,
    /// The emote a player is playing over its vanilla animation.
    pub emote: Option<crate::emote::Playing>,
    /// The player walks with the classic animation: this client's own setting for its player,
    /// and what a Hydra server passes on for the others.
    pub classic_walk: bool,
    /// Another player a Hydra server says is on the Oxide client
    /// (`hydra::channel::FLAG_OXIDE`): their name is marked. Never this client's own player.
    pub oxide_client: bool,
    /// Another player whose voice is being heard now (`audio::voice`); their nameplate shows
    /// it. Set each frame by the game.
    pub talking: bool,
}

/// Oxide draws dropped items of one kind lying together as one stack, as later releases
/// merge them, so piles cost one model. The server still has each item.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ItemGroup {
    #[default]
    Alone,
    /// Drawn with this many items in all.
    Leads(u8),
    /// Drawn by the item that leads its group.
    Joined,
}

/// A native singleplayer mob as its renderer reads it, on the last two ticks: the head's yaw
/// and pitch, the body's yaw (radians), the legs' phase and swing, the hurt and death times and
/// DataWatcher 16.
pub struct LivingPose {
    pub yaw: (f32, f32),
    pub pitch: (f32, f32),
    pub body_yaw: (f32, f32),
    pub limb_phase: (f32, f32),
    pub limb_amount: (f32, f32),
    pub hurt: u8,
    pub death: Option<u8>,
    pub flags: u8,
    /// DataWatcher 18, a wolf's health for its tail.
    pub health: u8,
    /// EntitySlime.field_768_a, and EntitySquid's tentacles, pitch and roll.
    pub squish: (f32, f32),
    pub squid: [(f32, f32); 3],
    /// EntityCreeper.timeSinceIgnited.
    pub fuse: i32,
    /// EntityWolf's looksWithInterest, shake times and isWolfShaking.
    pub wolf: (bool, (f32, f32), bool),
    /// EntityCreeper.getPowered, DataWatcher 17.
    pub powered: bool,
    /// A mod's creature's shown numbers, on the last tick and now.
    pub shown: ([f32; 8], [f32; 8]),
}

#[derive(Clone, Copy, Default)]
pub struct ModelAngles {
    pub body_yaw: f32,
    pub head_turn: f32,
    pub pitch: f32,
}

pub fn shortest_turn(from: f32, to: f32) -> f32 {
    (to - from + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI
}

fn sine_table() -> &'static [f32] {
    static TABLE: OnceLock<Vec<f32>> = OnceLock::new();
    TABLE.get_or_init(|| {
        (0..65536)
            .map(|i| (f64::from(i) * std::f64::consts::PI * 2. / 65536.).sin() as f32)
            .collect()
    })
}
pub fn animation_sin(value: f32) -> f32 {
    sine_table()[((value * 10430.378) as i32 & 65535) as usize]
}
pub fn animation_cos(value: f32) -> f32 {
    sine_table()[((value * 10430.378 + 16384.) as i32 & 65535) as usize]
}

impl Entity {
    pub fn current_position(&self) -> DVec3 {
        self.position
    }

    pub fn transform(&self, now: Instant) -> (DVec3, f32) {
        if let Some(pose) = self.local_pose {
            return (pose.feet, pose.yaw.to_radians());
        }
        let partial = self.partial_tick(now);
        (
            self.previous_position
                .lerp(self.position, f64::from(partial)),
            self.previous_yaw + shortest_turn(self.previous_yaw, self.yaw) * partial,
        )
    }

    /// When the tick it is drawn from happened: it has been as it is since then.
    pub(crate) fn animation_tick(&self) -> Instant {
        self.animation_tick
    }

    pub(crate) fn partial_tick(&self, now: Instant) -> f32 {
        (now.saturating_duration_since(self.animation_tick)
            .as_secs_f32()
            / 0.05)
            .clamp(0., 1.)
    }

    pub fn model_angles(&self, now: Instant) -> ModelAngles {
        let partial = self.partial_tick(now);
        let mut angles = ModelAngles {
            body_yaw: self.previous_body_yaw
                + shortest_turn(self.previous_body_yaw, self.body_yaw) * partial,
            head_turn: self.previous_head_turn
                + shortest_turn(self.previous_head_turn, self.head_turn) * partial,
            pitch: self.previous_pitch + shortest_turn(self.previous_pitch, self.pitch) * partial,
        };
        if let Some(pose) = self.local_pose {
            angles.head_turn = shortest_turn(angles.body_yaw, pose.yaw.to_radians());
            angles.pitch = pose.pitch.to_radians();
        }
        angles
    }

    pub fn attack_progress(&self, now: Instant) -> f32 {
        self.local_swing
            .unwrap_or_else(|| self.attack_swing.sample(self.partial_tick(now)))
    }

    /// RenderBoat and RenderMinecart: how far a vehicle just hit rolls, in degrees.
    pub fn rock_angle(&self, now: Instant) -> f32 {
        let (since_hit, damage, direction) = self.rock;
        let partial = self.partial_tick(now);
        let time = since_hit as f32 - partial;
        let damage = (damage as f32 - partial).max(0.);
        if time > 0. {
            crate::lighting::java_sin(time) * time * damage / 10. * direction as f32
        } else {
            0.
        }
    }

    pub fn hurt(&self, _now: Instant) -> bool {
        self.hurt_ticks > 0 || self.death_ticks.is_some_and(|ticks| ticks > 0)
    }
    /// EntityLiving.hurtTime and deathTime as the last tick left them.
    pub fn hurt_and_death(&self) -> (u8, Option<u8>) {
        (self.hurt_ticks, self.death_ticks)
    }
    pub fn dying(&self) -> bool {
        self.death_ticks.is_some()
    }
    pub fn death_rotation(&self, now: Instant) -> f32 {
        // RenderSquid overrides rotateCorpse without the generic death roll.
        if matches!(self.kind, Kind::Mob(94)) {
            return 0.;
        }
        let Some(ticks) = self.death_ticks.filter(|t| *t > 0) else {
            return 0.;
        };
        let fraction = ((f32::from(ticks) + self.partial_tick(now) - 1.) / 20. * 1.6)
            .sqrt()
            .min(1.);
        fraction
            * if matches!(self.kind, Kind::Mob(52)) {
                std::f32::consts::PI
            } else {
                std::f32::consts::FRAC_PI_2
            }
    }

    pub fn byte(&self, index: u8) -> u8 {
        self.metadata.get(&index).copied().unwrap_or(0)
    }
    /// A sneaking player who isn't this client's own.
    pub fn sneaking_other(&self) -> bool {
        matches!(self.kind, Kind::Player(_)) && self.byte(0) & 2 != 0 && self.local_pose.is_none()
    }

    pub fn limb_pose(&self, now: Instant) -> (f32, f32) {
        let partial = self.partial_tick(now);
        (
            self.previous_phase + (self.phase - self.previous_phase) * partial,
            self.previous_limb_amount + (self.limb_amount - self.previous_limb_amount) * partial,
        )
    }
    pub fn swing_pair(&self, now: Instant) -> [f32; 2] {
        let (phase, amount) = self.limb_pose(now);
        [0., std::f32::consts::PI]
            .map(|offset| animation_cos(phase * 0.6662 + offset) * 1.4 * amount)
    }
    fn animate(&mut self, now: Instant) {
        self.animate_world(now, None, &[]);
    }
    /// `boats` are the boats' boxes, which the items and falling blocks the client moves
    /// stop at (World.getCollidingBoundingBoxes).
    fn animate_world(
        &mut self,
        now: Instant,
        terrain: Option<&crate::terrain::Terrain>,
        boats: &[crate::geometry::BoundingBox],
    ) {
        // The local world poses its own entities every tick (`mirror`, `pose`); drawn past
        // its last tick before the next has run, they hold that pose rather than being
        // ticked again here.
        if self.mirrored {
            return;
        }
        let tick = Duration::from_millis(50);
        let mut steps = 0;
        while now.saturating_duration_since(self.animation_tick) >= tick && steps < 10 {
            self.animation_tick += tick;
            steps += 1;
            self.attack_swing.tick();
            self.hurt_ticks = self.hurt_ticks.saturating_sub(1);
            if let Some(ticks) = &mut self.death_ticks {
                *ticks = ticks.saturating_add(1).min(21);
            }
            self.previous_position = self.position;
            self.previous_yaw = self.yaw;
            self.previous_pitch = self.pitch;
            self.previous_body_yaw = self.body_yaw;
            self.previous_head_turn = self.head_turn;
            let (next, ticks) = &mut self.shown_next;
            self.shown.0 = self.shown.1;
            if *ticks > 0 {
                for (now, next) in self.shown.1.iter_mut().zip(*next) {
                    *now += (next - *now) / f32::from(*ticks);
                    if *ticks == 1 {
                        *now = next;
                    }
                }
                *ticks -= 1;
            }
            if let Some(terrain) = terrain
                && let Kind::Object {
                    kind: kind @ (60..=62),
                } = self.kind
            {
                self.projectile.tick(&mut self.position, kind, terrain);
                let velocity = self.projectile.velocity;
                if velocity.length_squared() > 0. {
                    let yaw = velocity.x.atan2(velocity.z) as f32;
                    let pitch = velocity.y.atan2(velocity.x.hypot(velocity.z)) as f32;
                    self.yaw += shortest_turn(self.yaw, yaw) * 0.2;
                    self.pitch += shortest_turn(self.pitch, pitch) * 0.2;
                }
            }
            if let Some(terrain) = terrain
                && !self.mirrored
                && matches!(
                    self.kind,
                    Kind::Item { .. } | Kind::Object { kind: 70 | 71 }
                )
            {
                self.drop_motion.tick_among(
                    &mut self.position,
                    terrain,
                    matches!(self.kind, Kind::Object { .. }),
                    boats,
                );
            }
            // EntityLiving / EntityOtherPlayerMP: three simulation ticks, followed
            // by RenderLiving's previous/current interpolation at render time.
            if self.interpolation_ticks > 0 {
                let ticks = f64::from(self.interpolation_ticks);
                self.position += (self.target - self.position) / ticks;
                self.yaw += shortest_turn(self.yaw, self.target_yaw) / ticks as f32;
                self.pitch += (self.target_pitch - self.pitch) / ticks as f32;
                self.yaw %= std::f32::consts::TAU;
                self.pitch %= std::f32::consts::TAU;
                self.interpolation_ticks -= 1;
            }
            let delta = self.position - self.previous_position;
            if let Kind::Mob(kind @ (55 | 94)) = self.kind {
                let grounded = terrain.map_or(delta.y.abs() < 1e-6, |t| {
                    let below = (self.position - DVec3::Y * 0.05).floor().as_ivec3();
                    let (id, meta) = t.block_state(below);
                    crate::shapes::collision(below, id, meta).any(|b| {
                        self.position.y >= b.max.y - 0.05 && self.position.y - b.max.y < 0.15
                    })
                });
                let wet = terrain
                    .is_none_or(|t| matches!(t.block(self.position.floor().as_ivec3()), 8 | 9));
                self.mob_animation
                    .tick(kind, delta, wet, grounded, self.drop_phase);
            }
            if matches!(self.kind, Kind::Mob(50)) {
                self.mob_animation.tick_fuse(self.byte(16) as i8);
            }
            // What a pet's model shows of a pat (`pet::PATTED_DATA`): a cat's head goes over
            // on one side, and a rabbit's legs go through a hop at each new pat.
            let patted = self.byte(crate::pet::PATTED_DATA);
            if matches!(self.kind, Kind::Mob(crate::pet::CAT | crate::pet::DOG)) {
                self.mob_animation.tick_patted(patted != 0);
            }
            if matches!(self.kind, Kind::Mob(crate::pet::RABBIT)) {
                self.mob_animation.tick_rabbit(self.airborne, patted);
            }
            if matches!(self.kind, Kind::Mob(crate::pet::PARROT)) {
                self.mob_animation.tick_parrot(self.airborne);
            }
            if matches!(
                self.kind,
                Kind::Mob(crate::pet::ENDER_DRAGON | crate::pet::RED_DRAGON)
            ) {
                self.mob_animation
                    .tick_dragon(self.yaw.to_degrees(), self.position.y, delta);
            }
            if matches!(self.kind, Kind::Mob(95)) && !self.mirrored {
                let wet = terrain
                    .is_some_and(|t| matches!(t.block(self.position.floor().as_ivec3()), 8 | 9));
                self.mob_animation.tick_wolf(wet);
            }
            let distance = (delta.x * delta.x + delta.z * delta.z).sqrt() as f32;
            let amount = (distance * 4.).min(1.);
            self.previous_phase = self.phase;
            self.previous_limb_amount = self.limb_amount;
            self.limb_amount += (amount - self.limb_amount) * 0.4;
            self.phase += self.limb_amount;
            let desired = if self.attack_swing.sample(1.) > 0. {
                self.yaw
            } else if distance > 0.05 {
                delta.z.atan2(delta.x) as f32 - std::f32::consts::FRAC_PI_2
            } else {
                self.body_yaw
            };
            self.body_yaw += shortest_turn(self.body_yaw, desired) * 0.3;
            let relative = shortest_turn(self.body_yaw, self.yaw)
                .clamp(-75_f32.to_radians(), 75_f32.to_radians());
            self.body_yaw = self.yaw - relative;
            if relative * relative > 50_f32.to_radians().powi(2) {
                self.body_yaw += relative * 0.2;
            }
            self.head_turn = shortest_turn(self.body_yaw, self.yaw);
        }
        if steps == 10 {
            self.animation_tick = now;
        }
    }
    fn move_to(&mut self, position: DVec3, look: Option<(f32, f32)>, now: Instant) {
        self.animate(now);
        let delta = position - self.target;
        let distance = (delta.x * delta.x + delta.z * delta.z).sqrt();
        self.moving = distance > 0.001;

        self.target = position;
        if matches!(
            self.kind,
            Kind::Item { .. }
                | Kind::Object {
                    kind: 60..=62 | 70 | 71
                }
        ) {
            self.position = position;
            self.yaw = look.map_or(self.yaw, |v| v.0);
            self.pitch = look.map_or(self.pitch, |v| v.1);
            self.drop_motion.landed = false;
            self.interpolation_ticks = 0;
            self.previous_position = position;
            self.previous_yaw = self.yaw;
            self.previous_pitch = self.pitch;
            self.projectile.correct();
            return;
        }
        // Move-only packets use current rotation; look-only packets still reset
        // the three-tick position target in NetClientHandler.handleEntity.
        (self.target_yaw, self.target_pitch) = look.unwrap_or((self.yaw, self.pitch));
        self.interpolation_ticks = match self.kind {
            Kind::Object { kind: 1 } => 7,
            Kind::Object { kind: 10..=12 } => 5,
            _ => 3,
        };
    }
}

#[derive(Default)]
pub struct Entities {
    pub tracked: BTreeMap<i32, Entity>,
    pub own_id: Option<i32>,
    pub death_bursts: Vec<DeathBurst>,
    pub own_flags: u8,
    pub own_feet: DVec3,
    pub water_entries: Vec<crate::visual_effects::WaterEntry>,
    pub pickups: Vec<Pickup>,
    pending_player_removals: BTreeMap<i32, Instant>,
    /// The items `group_items` last grouped.
    grouped: Vec<GroupedItem>,
}

/// A dropped item as `Entities::group_items` saw it: its ID, when it appeared, where it lay,
/// and its item ID, damage and count.
type GroupedItem = (i32, Instant, DVec3, (i16, i16, u8));

pub struct Pickup {
    pub entity: Entity,
    pub collector: i32,
    pub started: Instant,
    last_target: DVec3,
    fallback_to_own: bool,
}

#[derive(Clone, Copy)]
pub struct DeathBurst {
    pub position: DVec3,
    pub width: f32,
    pub height: f32,
}

impl Entities {
    pub fn set_local_swing(&mut self, progress: f32) {
        if let Some(local) = self.tracked.get_mut(&0) {
            local.local_swing = Some(progress);
        }
    }
    pub fn sleep(&mut self, id: i32, bed: IVec3, terrain: &crate::terrain::Terrain, now: Instant) {
        if let Some(player) = self.tracked.get_mut(&id)
            && matches!(player.kind, Kind::Player(_))
        {
            player.animate_world(now, Some(terrain), &[]);
            let position = crate::entity_pose::bed_position(terrain, bed);
            player.sleeping = Some(bed);
            player.position = position;
            player.previous_position = position;
            player.target = position;
            player.interpolation_ticks = 0;
            player.limb_amount = 0.;
            player.previous_limb_amount = 0.;
        }
    }
    pub fn set_local_damage(
        &mut self,
        feedback: &crate::damage_feedback::DamageFeedback,
        now: Instant,
    ) {
        if let Some(local) = self.tracked.get_mut(&0) {
            local.hurt_ticks = feedback.hurt_ticks(now);
            local.death_ticks = feedback.death_ticks(now);
        }
    }
    pub fn collect(&mut self, item: i32, collector: i32, now: Instant) {
        if let Some(mut entity) = self.tracked.remove(&item)
            && self.pickups.len() < 256
        {
            // The item flies to the collector alone, its group's others staying behind.
            entity.item_group = ItemGroup::Alone;
            let target = self.tracked.get(&collector).map(|e| e.transform(now).0);
            self.pickups.push(Pickup {
                entity,
                collector,
                started: now,
                last_target: target.unwrap_or(self.own_feet + DVec3::Y * f64::from(1.62_f32)),
                fallback_to_own: self.own_id == Some(collector) || target.is_none(),
            });
        }
    }
    pub fn pickup_target(&self, pickup: &Pickup, now: Instant) -> DVec3 {
        if pickup.fallback_to_own {
            self.own_feet + DVec3::Y * f64::from(1.62_f32)
        } else {
            self.tracked
                .get(&pickup.collector)
                .map_or(pickup.last_target, |entity| entity.transform(now).0)
        }
    }
    /// Whether this client's own player walks with the classic animation (its setting).
    pub fn set_local_classic_walk(&mut self, classic: bool) {
        if let Some(local) = self.tracked.get_mut(&0) {
            local.classic_walk = classic;
        }
    }
    pub fn set_local_held(&mut self, stack: Option<crate::inventory::ItemStack>) {
        if let Some(local) = self.tracked.get_mut(&0) {
            local.equipment[0] = stack;
        }
    }
    pub fn clear(&mut self) {
        self.tracked.clear();
        self.pending_player_removals.clear();
        self.death_bursts.clear();
        self.pickups.clear();
        self.water_entries.clear();
        self.own_flags = 0;
    }
    /// Local simulation supplies poses directly, without remote-player lag.
    pub fn update_local(
        &mut self,
        name: &str,
        pose: crate::protocol::Pose,
        sneaking: bool,
        now: Instant,
    ) {
        self.update_local_disguise(name, pose, sneaking, None, now);
    }

    /// A server-confirmed self disguise changes only the rendered body: a mob's, or another
    /// player's (`Kind::Player` with their name, so drawn in their skin).
    pub fn update_local_disguise(
        &mut self,
        name: &str,
        pose: crate::protocol::Pose,
        sneaking: bool,
        disguise: Option<&Kind>,
        now: Instant,
    ) {
        let yaw = pose.yaw.to_radians();
        let pitch = pose.pitch.to_radians();
        if self.tracked.get(&0).is_none_or(|entity| {
            !(match (&entity.kind, disguise) {
                (current, Some(disguise)) => current == disguise,
                (Kind::Player(current), None) => current == name,
                _ => false,
            }) || entity.position.distance_squared(pose.feet) > 16.
        }) {
            self.apply(
                Update::Spawn {
                    id: 0,
                    kind: disguise
                        .cloned()
                        .unwrap_or_else(|| Kind::Player(name.to_owned())),
                    position: pose.feet,
                    yaw,
                    pitch,
                    metadata: Metadata::new(),
                },
                now,
            )
            .expect("single local entity");
        }
        let entity = self.tracked.get_mut(&0).unwrap();
        entity.target = pose.feet;
        entity.target_yaw = yaw;
        entity.target_pitch = pitch;
        entity.interpolation_ticks = 1;
        entity.metadata.insert(0, if sneaking { 2 } else { 0 });
        entity.animate(now);
        entity.local_pose = Some(pose);
    }

    /// Native singleplayer: the world's own entity, drawn between its last two ticks as Beta's
    /// renderers do with partialTicks. `ticked` is when the last tick was due.
    pub fn mirror(
        &mut self,
        id: i32,
        kind: Kind,
        (previous, position): (DVec3, DVec3),
        yaw: f32,
        ticked: Instant,
    ) {
        if !self.tracked.contains_key(&id) {
            let metadata = Metadata::new();
            let spawn = Update::Spawn {
                id,
                kind: kind.clone(),
                position: previous,
                yaw,
                pitch: 0.,
                metadata,
            };
            if self.apply(spawn, ticked).is_err() {
                return;
            }
        }
        let Some(e) = self.tracked.get_mut(&id) else {
            return;
        };
        e.kind = kind;
        e.mirrored = true;
        (e.previous_position, e.position, e.target) = (previous, position, position);
        (e.previous_yaw, e.yaw, e.target_yaw) = (yaw, yaw, yaw);
        e.interpolation_ticks = 0;
        e.animation_tick = ticked;
    }

    /// Boats' boxes, solid to the player as Beta's client finds them (a minecart's
    /// getBoundingBox is null).
    pub fn vehicle_boxes(&self) -> Vec<crate::geometry::BoundingBox> {
        self.tracked
            .values()
            .filter(|e| matches!(e.kind, Kind::Object { kind: 1 }))
            .filter_map(|e| crate::targeting::entity_bounds(&e.kind, 0, e.position))
            .collect()
    }

    /// After `mirror`: a projectile's yaw and pitch (radians) on the last two ticks.
    pub fn aim(&mut self, id: i32, yaw: (f32, f32), pitch: (f32, f32)) {
        let Some(e) = self.tracked.get_mut(&id) else {
            return;
        };
        (e.previous_yaw, e.yaw, e.target_yaw) = (yaw.0, yaw.1, yaw.1);
        (e.previous_pitch, e.pitch, e.target_pitch) = (pitch.0, pitch.1, pitch.1);
    }

    /// After `mirror`: the mob's angles, legs and the rest as the world ticked them.
    pub fn pose(&mut self, id: i32, pose: LivingPose) {
        let Some(e) = self.tracked.get_mut(&id) else {
            return;
        };
        (e.previous_yaw, e.yaw, e.target_yaw) = (pose.yaw.0, pose.yaw.1, pose.yaw.1);
        (e.previous_pitch, e.pitch, e.target_pitch) = (pose.pitch.0, pose.pitch.1, pose.pitch.1);
        (e.previous_body_yaw, e.body_yaw) = pose.body_yaw;
        e.previous_head_turn = shortest_turn(pose.body_yaw.0, pose.yaw.0);
        e.head_turn = shortest_turn(pose.body_yaw.1, pose.yaw.1);
        (e.previous_phase, e.phase) = pose.limb_phase;
        (e.previous_limb_amount, e.limb_amount) = pose.limb_amount;
        e.hurt_ticks = pose.hurt;
        e.death_ticks = pose.death;
        e.shown = pose.shown;
        e.metadata.insert(16, pose.flags);
        e.metadata.insert(18, pose.health);
        if matches!(e.kind, Kind::Mob(50)) {
            e.metadata.insert(17, u8::from(pose.powered));
        }
        e.mob_animation.mirror(pose.squish, pose.squid);
        e.mob_animation.mirror_fuse(pose.fuse);
        if matches!(e.kind, Kind::Mob(95)) {
            let (interested, shake, wet) = pose.wolf;
            e.mob_animation.mirror_wolf(interested, shake, wet);
        }
    }

    pub fn advance(&mut self, now: Instant, terrain: &crate::terrain::Terrain) {
        self.pending_player_removals.retain(|id, deadline| {
            if now >= *deadline {
                self.tracked.remove(id);
                false
            } else {
                true
            }
        });
        self.pickups
            .retain(|p| now.saturating_duration_since(p.started).as_secs_f64() < 0.15);
        for pickup in &mut self.pickups {
            if let Some(collector) = self.tracked.get(&pickup.collector) {
                pickup.last_target = collector.transform(now).0;
            }
        }
        let boats = self.vehicle_boxes();
        for e in self.tracked.values_mut() {
            e.animate_world(now, Some(terrain), &boats);
            // What stands still is looked at once a tick, not every frame: most of a crowd of
            // skeletons' entities are arrows stuck in the ground.
            let still = e.previous_position == e.position && e.local_pose.is_none();
            if still && e.settled == Some(e.animation_tick) {
                continue;
            }
            e.settled = still.then_some(e.animation_tick);
            let pos = e.transform(now).0;
            if let Some(bounds) = crate::targeting::entity_bounds(&e.kind, e.byte(16), e.position)
                .or_else(|| {
                    matches!(e.kind, Kind::Item { .. }).then(|| {
                        crate::geometry::BoundingBox::new(-0.125, 0., -0.125, 0.125, 0.25, 0.125)
                            .offset(e.position)
                    })
                })
            {
                let in_water = crate::movement_environment::water_current(terrain, bounds).0;
                if in_water && e.in_water == Some(false) && self.water_entries.len() < 256 {
                    self.water_entries.push(crate::visual_effects::WaterEntry {
                        position: e.position,
                        velocity: e.position - e.previous_position,
                        width: bounds.size().x as f32,
                    });
                }
                e.in_water = Some(in_water);
            }
            let below = (pos - glam::DVec3::Y * 0.05).floor().as_ivec3();
            let (id, meta) = terrain.block_state(below);
            e.airborne = !crate::shapes::collision(below, id, meta)
                .any(|b| pos.y - b.max.y < 0.15 && pos.y >= b.max.y - 0.05);
        }
        let riders: Vec<_> = self
            .tracked
            .iter()
            .filter_map(|(&id, e)| {
                let vehicle = self.tracked.get(&e.riding?)?;
                (e.riding != Some(id)).then(|| (id, crate::entity_pose::rider_feet(vehicle, now)))
            })
            .collect();
        for (id, position) in riders {
            let rider = self.tracked.get_mut(&id).unwrap();
            rider.position = position;
            rider.previous_position = position;
            rider.interpolation_ticks = 0;
            rider.limb_amount = 0.;
            rider.previous_limb_amount = 0.;
        }
        self.group_items();
        self.tracked.retain(|_, e| {
            if e.death_ticks == Some(21) {
                if self.death_bursts.len() < 4096 {
                    let bounds = crate::targeting::entity_bounds(&e.kind, e.byte(16), e.position);
                    if let Some(bounds) = bounds {
                        self.death_bursts.push(DeathBurst {
                            position: e.position,
                            width: bounds.size().x as f32,
                            height: bounds.size().y as f32,
                        });
                    }
                }
                false
            } else {
                true
            }
        });
    }
    /// Groups dropped items as later releases merge them: in ID order, an item takes in the
    /// items of its kind whose boxes touch its own widened by half a block, while together
    /// they fit in one stack. Unstackable items stay apart.
    fn group_items(&mut self) {
        // The items that can be grouped, in ID order. While they are the ones last grouped,
        // each where it was, the groups stand: lying items aren't sorted again every frame.
        let items: Vec<GroupedItem> = self
            .tracked
            .iter()
            .filter_map(|(&id, e)| match e.kind {
                Kind::Item {
                    id: item,
                    damage,
                    count,
                } if item > 0 && count > 0 && crate::registry::max_stack(item as u16) > 1 => {
                    Some((id, e.created, e.position, (item, damage, count)))
                }
                _ => None,
            })
            .collect();
        if items == self.grouped {
            return;
        }
        self.grouped = items;
        for e in self.tracked.values_mut() {
            e.item_group = ItemGroup::Alone;
        }
        if self.grouped.len() < 2 {
            return;
        }
        let mut cells: std::collections::HashMap<_, Vec<(i32, DVec3, u8)>> = Default::default();
        for &(id, _, at, (item, damage, count)) in &self.grouped {
            let cell = at.floor().as_ivec3();
            cells
                .entry((item, damage, cell))
                .or_default()
                .push((id, at, count));
        }
        let mut grouped = std::collections::HashMap::new();
        for &(leader, _, at, (item, damage, count)) in &self.grouped {
            let cell = at.floor().as_ivec3();
            if grouped.contains_key(&leader) {
                continue;
            }
            let max = u16::from(crate::registry::max_stack(item as u16));
            let mut total = u16::from(count);
            let mut members = Vec::new();
            for dx in -1..=1 {
                for dy in -1..=1 {
                    for dz in -1..=1 {
                        let near = cells.get(&(item, damage, cell + IVec3::new(dx, dy, dz)));
                        for &(other, there, n) in near.into_iter().flatten() {
                            // An item's box is 0.25 across: widened by 0.5, it reaches 0.75.
                            let d = (there - at).abs();
                            if other != leader
                                && !grouped.contains_key(&other)
                                && d.x < 0.75
                                && d.z < 0.75
                                && d.y < 0.25
                                && total + u16::from(n) <= max
                            {
                                total += u16::from(n);
                                members.push(other);
                            }
                        }
                    }
                }
            }
            if !members.is_empty() {
                grouped.insert(leader, ItemGroup::Leads(total as u8));
                grouped.extend(members.into_iter().map(|m| (m, ItemGroup::Joined)));
            }
        }
        for (id, group) in grouped {
            if let Some(e) = self.tracked.get_mut(&id) {
                e.item_group = group;
            }
        }
    }

    pub fn apply_world(
        &mut self,
        update: Update,
        now: Instant,
        terrain: &crate::terrain::Terrain,
    ) -> Result<()> {
        let boats = self.vehicle_boxes();
        if let Update::Relative { id, .. }
        | Update::Teleport { id, .. }
        | Update::Velocity { id, .. } = &update
            && let Some(e) = self.tracked.get_mut(id)
            && matches!(
                e.kind,
                Kind::Item { .. }
                    | Kind::Object {
                        kind: 60..=62 | 70 | 71
                    }
                    | Kind::Mob(55 | 94)
            )
        {
            e.animate_world(now, Some(terrain), &boats);
        }
        self.apply(update, now)
    }

    pub fn apply(&mut self, update: Update, now: Instant) -> Result<()> {
        match update {
            Update::Equipment { id, slot, stack } => {
                if let Some(e) = self.tracked.get_mut(&id)
                    && let Some(target) = e.equipment.get_mut(usize::from(slot))
                {
                    *target = stack;
                }
            }
            Update::EquippedSpawn { spawn, held } => {
                let Update::Spawn { id, .. } = *spawn else {
                    return Ok(());
                };
                self.apply(*spawn, now)?;
                self.apply(
                    Update::Equipment {
                        id,
                        slot: 0,
                        stack: held,
                    },
                    now,
                )?;
            }
            Update::MovingSpawn { spawn, velocity } => {
                let id = if let Update::Spawn { id, .. } = *spawn {
                    id
                } else {
                    return Ok(());
                };
                self.apply(*spawn, now)?;
                self.apply(Update::Velocity { id, velocity }, now)?;
            }
            Update::Velocity { id, velocity } => {
                if let Some(entity) = self.tracked.get_mut(&id) {
                    entity.drop_motion.velocity = velocity;
                    entity.projectile.set_velocity(velocity);
                }
            }
            Update::Spawn {
                id,
                kind,
                position,
                yaw,
                pitch,
                metadata,
            } => {
                if self.own_id == Some(id) {
                    return Ok(());
                }
                ensure!(
                    self.tracked.len() < 4096 || self.tracked.contains_key(&id),
                    "Too many tracked server entities"
                );
                self.pending_player_removals.remove(&id);
                // A quick respawn reuses the network ID; finish the old corpse
                // under a render-only ID instead of replacing it immediately.
                if self.tracked.get(&id).is_some_and(|e| e.dying()) {
                    let mut corpse_id = i32::MIN;
                    while self.tracked.contains_key(&corpse_id) {
                        corpse_id += 1;
                    }
                    let corpse = self.tracked.remove(&id).unwrap();
                    self.tracked.insert(corpse_id, corpse);
                }
                self.tracked.insert(
                    id,
                    Entity {
                        equipment: [
                            match kind {
                                Kind::Mob(51) => Some(crate::inventory::ItemStack {
                                    id: 261,
                                    count: 1,
                                    damage: 0,
                                }),
                                Kind::Mob(57) => Some(crate::inventory::ItemStack {
                                    id: 283,
                                    count: 1,
                                    damage: 0,
                                }),
                                _ => None,
                            },
                            None,
                            None,
                            None,
                            None,
                        ],
                        riding: None,
                        rock: (0, 0, 1),
                        sleeping: None,
                        drop_motion: crate::drop_physics::Motion::seeded(id as u64),
                        projectile: Default::default(),
                        drop_phase: ((id as u32).wrapping_mul(2654435761) as f64 / u32::MAX as f64
                            * std::f64::consts::TAU) as f32,
                        created: now,
                        airborne: false,
                        mob_animation: Default::default(),
                        shown: Default::default(),
                        shown_next: Default::default(),
                        kind,
                        previous_position: position,
                        position,
                        target: position,
                        server: position,
                        previous_yaw: yaw,
                        yaw,
                        target_yaw: yaw,
                        pitch,
                        previous_pitch: pitch,
                        target_pitch: pitch,
                        interpolation_ticks: 0,
                        metadata,
                        phase: 0.,
                        body_yaw: yaw,
                        head_turn: 0.,
                        previous_body_yaw: yaw,
                        previous_head_turn: 0.,
                        limb_amount: 0.,
                        previous_limb_amount: 0.,
                        previous_phase: 0.,
                        animation_tick: now,
                        moving: false,
                        hurt_ticks: 0,
                        death_ticks: None,
                        attack_swing: Default::default(),
                        local_pose: None,
                        local_swing: None,
                        in_water: None,
                        mirrored: false,
                        settled: None,
                        item_group: ItemGroup::Alone,
                        arrow_look: Default::default(),
                        emote: None,
                        classic_walk: false,
                        oxide_client: false,
                        talking: false,
                    },
                );
            }
            Update::Relative { id, delta, look } => {
                if let Some(entity) = self.tracked.get_mut(&id) {
                    entity.server += delta;
                    entity.move_to(entity.server, look, now);
                }
            }
            Update::Teleport {
                id,
                position,
                yaw,
                pitch,
            } => {
                if let Some(entity) = self.tracked.get_mut(&id) {
                    // NetClientHandler.handleEntityTeleport shows it 1/64 of a block up.
                    entity.server = position;
                    entity.move_to(position + DVec3::Y / 64., Some((yaw, pitch)), now);
                }
            }
            Update::Swing(id) => {
                if let Some(entity) = self.tracked.get_mut(&id)
                    && matches!(entity.kind, Kind::Player(_))
                {
                    entity.animate(now);
                    entity.attack_swing.start();
                }
            }
            Update::Remove(id) => {
                for entity in self.tracked.values_mut() {
                    if entity.riding == Some(id) {
                        entity.riding = None;
                    }
                }
                // Keep an already-started corpse animation even if destroy arrives early.
                if self
                    .tracked
                    .get(&id)
                    .is_some_and(|e| matches!(e.kind, Kind::Player(_)) && !e.dying())
                {
                    self.pending_player_removals
                        .insert(id, now + std::time::Duration::from_millis(100));
                } else if let Some(e) = self
                    .tracked
                    .get_mut(&id)
                    .filter(|e| e.mirrored && e.dying())
                {
                    // EntityLiving.onDeathUpdate: the local world drops a corpse at its last
                    // death tick; the next advance bursts it.
                    e.death_ticks = Some(21);
                } else if self.tracked.get(&id).is_none_or(|e| !e.dying()) {
                    self.tracked.remove(&id);
                }
            }
            Update::Shown { id, values } => {
                if let Some(entity) = self.tracked.get_mut(&id) {
                    entity.shown_next = (values, 3);
                }
            }
            Update::Metadata { id, values } => {
                if self.own_id == Some(id)
                    && let Some(flags) = values.get(&0)
                {
                    self.own_flags = *flags;
                }
                if let Some(entity) = self.tracked.get_mut(&id) {
                    entity.metadata.extend(values);
                }
            }
            Update::Status { id, status } => {
                if let Some(entity) = self.tracked.get_mut(&id)
                    && matches!(entity.kind, Kind::Player(_) | Kind::Mob(_))
                {
                    entity.animate(now);
                    if status == 3 && !entity.dying() {
                        self.pending_player_removals.remove(&id);
                        entity.death_ticks = Some(0);
                    } else if status == 2 {
                        entity.hurt_ticks = 10;
                    } else if status == 8 && matches!(entity.kind, Kind::Mob(95)) {
                        entity.mob_animation.start_shake();
                    }
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
