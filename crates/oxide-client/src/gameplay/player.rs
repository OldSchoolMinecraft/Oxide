//! Fixed 20 Hz player movement. Scalar constants follow the local Beta client
//! bytecode; static block shapes are owned by Oxide.
use crate::{block, geometry::BoundingBox, movement_environment as environment};
use glam::{DVec3, IVec3};

use crate::terrain::Terrain;

pub const TICK: f64 = 0.05;
pub const EYE_HEIGHT: f64 = 1.62;
// EntityPlayer's position includes yOffset, then isInsideOfMaterial adds
// getEyeHeight() (0.12F). Beta's material probe is above the render camera.
pub const MATERIAL_EYE_HEIGHT: f64 = 1.62_f32 as f64 + 0.12_f32 as f64;
const HALF_WIDTH: f64 = 0.6_f32 as f64 * 0.5;
const HEIGHT: f64 = 1.8_f32 as f64;

#[derive(Clone, Copy, Default)]
pub struct Input {
    pub forward: f32,
    pub strafe: f32,
    pub jump: bool,
    pub sneak: bool,
}

/// SinglePlayerCommands' changes to EntityPlayerSP's movement, in native singleplayer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cheats {
    /// setjump's gravity: jump() gives 0.42 times it when above 1.
    pub jump: f64,
    /// setspeed: moveFlying pushes this many times harder when above 1.
    pub speed: f64,
    /// fly, and /flymode standard, which doesn't climb looking up.
    pub fly: bool,
    pub standard_fly: bool,
    /// Entity.stepHeight: longerlegs makes it a whole block.
    pub step: f32,
    /// watermovement: off, handleWaterMovement and handleLavaMovement say no.
    pub fluids: bool,
    /// The view's pitch, which flying forward climbs or dives by.
    pub pitch: f32,
}

impl Default for Cheats {
    fn default() -> Self {
        Self {
            jump: 1.,
            speed: 1.,
            fly: false,
            standard_fly: false,
            step: 0.5,
            fluids: true,
            pitch: 0.,
        }
    }
}

impl Cheats {
    /// EntityPlayerSP.jump.
    fn jump(self) -> f64 {
        if self.jump > 1. {
            0.4199999868869782 * self.jump
        } else {
            0.41999998688697815
        }
    }
}

/// What mods change of the player's movement (`oxide.player.set_movement`), all of them
/// together. The default changes nothing: every factor is one, and multiplying by one is
/// exact.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Movement {
    /// How many times harder the player pushes themselves along, walking and in the air.
    pub speed: f64,
    /// The same of Creative flight, its rising and sinking included.
    pub fly_speed: f64,
    pub jump: f64,
    /// What is taken from the upward speed every tick, beside Beta's 0.08.
    pub gravity: f64,
    /// Entity.stepHeight in place of the game's.
    pub step: Option<f32>,
    /// Creative flight, on a second press of jump: allowed or not, whatever the game mode.
    pub fly: Option<bool>,
    /// Falls hurt, in singleplayer. A server counts falls for itself.
    pub fall_damage: bool,
}

impl Default for Movement {
    fn default() -> Self {
        Self {
            speed: 1.,
            fly_speed: 1.,
            jump: 1.,
            gravity: 1.,
            step: None,
            fly: None,
            fall_damage: true,
        }
    }
}

/// What Release 1.0's potion effects change in how the player moves.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Status {
    /// EntityLiving.func_35166_t_: the speed on the ground.
    pub walking: f32,
    /// EntityLiving.jump: added to a jump.
    pub leap: f32,
    /// EntityLiving.onEntityUpdate: no air is used under water.
    pub breathing: bool,
    /// EntityPlayerSP.onLivingUpdate: the blind start no sprint.
    pub blind: bool,
}

impl Default for Status {
    fn default() -> Self {
        Self {
            walking: 1.,
            leap: 0.,
            breathing: false,
            blind: false,
        }
    }
}

impl Status {
    pub fn of(effects: &crate::gameplay::effects::Effects) -> Self {
        use crate::gameplay::effects::Effect;
        Self {
            walking: effects.walking(),
            leap: effects.leap(),
            breathing: effects.has(Effect::WaterBreathing),
            blind: effects.has(Effect::Blindness),
        }
    }
}

pub struct Player {
    pub status: Status,
    pub feet: DVec3,
    /// A dead singleplayer body, which moves in EntityPlayer.onDeath's 0.2 block box.
    pub dead: bool,
    pub flight_speed: Option<u16>,
    /// Release 1.6.4's PlayerCapabilities in Creative mode: allowFlying, and isFlying.
    pub can_fly: bool,
    pub flying: bool,
    /// What the mods make of the player's movement, and whether one has them sprint
    /// wherever they can.
    pub movement: Movement,
    pub sprint: bool,
    /// Release 1.6.4's isSprinting, as of the last tick. Beta has no sprinting: only a mod
    /// starts it.
    pub sprinting: bool,
    /// Beta 1.8's sprinting, where the world's rules have it: started by a second press of
    /// forward within seven ticks of the first, or by `sprint_key` held.
    pub sprint_rule: bool,
    pub sprint_key: bool,
    /// The player is fed enough to sprint (FoodStats.getFoodLevel above 6), where there is
    /// hunger.
    pub can_sprint: bool,
    /// EntityPlayer.isUsingItem of Beta 1.8: eating, drawing a bow or holding a sword up,
    /// which slows the player to a fifth and stops a sprint.
    pub using_item: bool,
    /// How much wider or narrower the view is for a sprint and a drawn bow, where the
    /// world's rules have them.
    pub view_width: crate::item_use::ViewWidth,
    /// EntityPlayerSP.sprintToggleTimer, whether forward was held on the last tick, and
    /// the sprint the two started.
    sprint_toggle: u8,
    was_forward: bool,
    sprint_started: bool,
    /// EntityPlayerSP.sprintingTicksLeft: a sprint is over after 600 ticks.
    sprint_left: u16,
    /// EntityPlayer.addExhaustion of Beta 1.8 since the last look, for native singleplayer:
    /// what walking, sprinting, swimming and jumping cost.
    pub exertion: f32,
    /// Entity.isCollidedHorizontally after the last tick.
    blocked: bool,
    /// EntityPlayerSP.flyToggleTimer: the ticks left for a second press of jump to start or
    /// stop flying, and whether jump was held on the last tick.
    fly_toggle: u8,
    was_jumping: bool,
    previous: DVec3,
    pub velocity: DVec3,
    pub on_ground: bool,
    pub waiting_for_chunks: bool,
    pub air: i16,
    /// The level of respiration worn (Release 1.0), and the random numbers it goes by.
    pub respiration: u8,
    pub breath: crate::biome::JavaRandom,
    pub submerged: bool,
    in_web: bool,
    accumulator: f64,
    walked: f32,
    previous_walked: f32,
    /// Entity.ySize after the last two moves: how far posY, the eyes, dips below 1.62 up
    /// (0.08 sneaking, more just after stepping up part of a block).
    previous_y_size: f32,
    pub y_size: f32,
    next_step: u32,
    pub fall_distance: f32,
    was_in_water: Option<bool>,
    sound_random: crate::biome::JavaRandom,
    pub sounds: Vec<crate::sound_rules::Sound>,
    pub water_entries: Vec<crate::visual_effects::WaterEntry>,
    /// Damage from drowning (false) and falls (true) since the last look, for native
    /// singleplayer (EntityLiving.onEntityUpdate's air and EntityLiving.fall).
    pub harm: Vec<(i32, bool)>,
    /// Boats' boxes, which World.getCollidingBoundingBoxes counts as solid.
    pub vehicles: Vec<BoundingBox>,
    camera_yaw: f32,
    previous_camera_yaw: f32,
    camera_pitch: f32,
    previous_camera_pitch: f32,
    /// EntityPlayerSP.inPortal, and prevTimeInPortal and timeInPortal: how far into a portal's
    /// tint and wobble the player is. The sound of stepping into one is left in
    /// `portal_trigger`.
    in_portal: bool,
    pub portal_time: (f32, f32),
    pub portal_trigger: Option<crate::sound_rules::Sound>,
    /// Set on a tick spent in a portal, which closes the open screen.
    pub portal_closes: bool,
    pub cheats: Cheats,
    /// Alpha 1.2.6's movement: steps that never settle back down, ladders that reach one
    /// block higher, and fluids felt across the whole width.
    pub alpha: bool,
}

pub fn body(feet: DVec3) -> BoundingBox {
    BoundingBox {
        min: feet - DVec3::new(HALF_WIDTH, 0., HALF_WIDTH),
        max: feet + DVec3::new(HALF_WIDTH, HEIGHT, HALF_WIDTH),
    }
}

pub(crate) fn clip(
    mut bb: BoundingBox,
    delta: DVec3,
    boxes: &[BoundingBox],
) -> (BoundingBox, DVec3) {
    let mut moved = delta;
    for obstacle in boxes {
        moved.y = obstacle.calc_y_delta(bb, moved.y);
    }
    bb = bb.offset(DVec3::Y * moved.y);
    for obstacle in boxes {
        moved.x = obstacle.calc_x_delta(bb, moved.x);
    }
    bb = bb.offset(DVec3::X * moved.x);
    for obstacle in boxes {
        moved.z = obstacle.calc_z_delta(bb, moved.z);
    }
    (bb.offset(DVec3::Z * moved.z), moved)
}

impl Player {
    pub fn new(feet: DVec3) -> Self {
        Self {
            status: Status::default(),
            feet,
            dead: false,
            flight_speed: None,
            can_fly: false,
            flying: false,
            movement: Movement::default(),
            sprint: false,
            sprinting: false,
            sprint_rule: false,
            sprint_key: false,
            can_sprint: true,
            using_item: false,
            view_width: Default::default(),
            sprint_toggle: 0,
            was_forward: false,
            sprint_started: false,
            sprint_left: 0,
            exertion: 0.,
            blocked: false,
            fly_toggle: 0,
            was_jumping: false,
            previous: feet,
            velocity: DVec3::ZERO,
            on_ground: false,
            waiting_for_chunks: false,
            air: 300,
            respiration: 0,
            breath: crate::biome::JavaRandom::new(5),
            submerged: false,
            in_web: false,
            accumulator: 0.,
            walked: 0.,
            previous_walked: 0.,
            previous_y_size: 0.,
            y_size: 0.,
            next_step: 1,
            fall_distance: 0.,
            harm: Vec::new(),
            vehicles: Vec::new(),
            was_in_water: None,
            sound_random: crate::biome::JavaRandom::new(173),
            sounds: Vec::new(),
            water_entries: Vec::new(),
            camera_yaw: 0.,
            previous_camera_yaw: 0.,
            camera_pitch: 0.,
            previous_camera_pitch: 0.,
            in_portal: false,
            portal_time: (0., 0.),
            portal_trigger: None,
            portal_closes: false,
            cheats: Cheats::default(),
            alpha: false,
        }
    }

    /// A portal timer between the last two ticks, at this frame.
    pub fn portal(&self, time: (f32, f32)) -> f32 {
        let alpha = (self.accumulator / TICK).clamp(0., 1.) as f32;
        time.0 + (time.1 - time.0) * alpha
    }

    pub fn teleport(&mut self, feet: DVec3) {
        self.feet = feet;
        self.previous = feet;
        (self.previous_y_size, self.y_size) = (0., 0.);
        self.velocity = DVec3::ZERO;
        self.on_ground = false;
        self.waiting_for_chunks = false;
        self.in_web = false;
        self.accumulator = 0.;
        self.walked = 0.;
        self.previous_walked = 0.;
        self.next_step = 1;
        self.fall_distance = 0.;
        self.was_in_water = None;
        self.sounds.clear();
        self.water_entries.clear();
        self.camera_yaw = 0.;
        self.previous_camera_yaw = 0.;
        self.camera_pitch = 0.;
        self.previous_camera_pitch = 0.;
    }

    /// A moving block carried the player (already clipped by the world).
    pub fn shove(&mut self, moved: DVec3) {
        self.feet += moved;
    }

    /// The eyes' ySize dip, between the last two ticks.
    pub fn eye_dip(&self) -> f32 {
        let alpha = (self.accumulator / TICK).clamp(0., 1.) as f32;
        self.previous_y_size + (self.y_size - self.previous_y_size) * alpha
    }

    pub fn eye(&self) -> DVec3 {
        self.previous
            .lerp(self.feet, (self.accumulator / TICK).clamp(0., 1.))
            + DVec3::Y * EYE_HEIGHT
    }

    pub fn view_bobbing(&self) -> glam::Mat4 {
        let alpha = (self.accumulator / TICK).clamp(0., 1.) as f32;
        let phase = -(self.walked + (self.walked - self.previous_walked) * alpha);
        let amount =
            self.previous_camera_yaw + (self.camera_yaw - self.previous_camera_yaw) * alpha;
        let pitch =
            self.previous_camera_pitch + (self.camera_pitch - self.previous_camera_pitch) * alpha;
        let sin = crate::entities::animation_sin(phase * std::f32::consts::PI);
        let cos = crate::entities::animation_cos(phase * std::f32::consts::PI);
        glam::Mat4::from_translation(glam::Vec3::new(sin * amount * 0.5, -cos.abs() * amount, 0.))
            * glam::Mat4::from_rotation_z((sin * amount * 3.).to_radians())
            * glam::Mat4::from_rotation_x(
                (crate::entities::animation_cos(phase * std::f32::consts::PI - 0.2).abs()
                    * amount
                    * 5.)
                    .to_radians(),
            )
            * glam::Mat4::from_rotation_x(pitch.to_radians())
    }

    pub fn advance(&mut self, seconds: f64, terrain: &Terrain, input: Input, yaw: f32) {
        self.accumulator += seconds.clamp(0., 0.25);
        while self.accumulator + 1e-12 >= TICK {
            self.previous = self.feet;
            self.previous_y_size = self.y_size;
            self.tick(terrain, input, yaw);
            self.accumulator = (self.accumulator - TICK).max(0.);
        }
    }

    /// EntityLiving.isOnLadder, which in Alpha also counts a ladder at head height.
    fn on_ladder(&self, terrain: &Terrain) -> bool {
        environment::on_ladder(terrain, self.feet)
            || self.alpha && environment::on_ladder(terrain, self.feet + DVec3::Y)
    }

    /// EntityPlayerSP.onLivingUpdate of Beta 1.8, where the world's rules have sprinting: on
    /// the ground, a press of forward within seven ticks of the last starts a sprint, if the
    /// player is fed and using nothing; it lasts while forward is held, nothing is in the
    /// way and the food does. The sprint key held starts one the same way without the
    /// second press.
    fn tick_sprint(&mut self, input: Input) {
        self.sprint_toggle = self.sprint_toggle.saturating_sub(1);
        if !self.sprint_rule {
            (self.sprint_toggle, self.sprint_started, self.was_forward) = (0, false, false);
            self.sprint_left = 0;
            return;
        }
        // EntityPlayerSP.onLivingUpdate: setSprinting(true) gave it 600 ticks.
        if self.sprint_left > 0 {
            self.sprint_left -= 1;
            if self.sprint_left == 0 {
                self.sprint_started = false;
            }
        }
        if self.using_item {
            self.sprint_toggle = 0;
        }
        // MovementInputFromOptions: sneaking has already brought moveForward to 0.3.
        let forward = input.forward * if input.sneak { 0.3 } else { 1. } >= 0.8;
        let may = self.can_sprint && !self.using_item && !self.status.blind;
        if self.on_ground && forward && !self.sprint_started && may {
            if self.sprint_key {
                self.sprint_started = true;
                self.sprint_toggle = 0;
                self.sprint_left = 600;
            } else if !self.was_forward {
                if self.sprint_toggle == 0 {
                    self.sprint_toggle = 7;
                } else {
                    self.sprint_started = true;
                    self.sprint_toggle = 0;
                    self.sprint_left = 600;
                }
            }
        }
        if self.sprint_started && (!forward || self.blocked || !self.can_sprint) {
            self.sprint_started = false;
        }
        if !self.sprint_started {
            self.sprint_left = 0;
        }
        self.was_forward = forward;
    }

    fn colliders(&self, terrain: &Terrain, bb: BoundingBox) -> Vec<BoundingBox> {
        let min = bb.min.floor().as_ivec3() - IVec3::Y;
        let max = (bb.max + DVec3::ONE).floor().as_ivec3();
        let mut boxes = Vec::new();
        for x in min.x..max.x {
            for z in min.z..max.z {
                for y in min.y.max(0)..max.y.min(128) {
                    let pos = IVec3::new(x, y, z);
                    boxes.extend(terrain.collision(pos));
                }
            }
        }
        boxes.extend(self.vehicles.iter().copied().filter(|b| b.intersects(bb)));
        boxes
    }

    fn supported(&self, terrain: &Terrain, bb: BoundingBox) -> bool {
        self.colliders(terrain, bb).iter().any(|b| b.intersects(bb))
    }

    /// Whether the last tick was spent in a portal: its timer rose, or is full.
    pub fn in_portal(&self) -> bool {
        self.portal_time.1 > self.portal_time.0 || self.portal_time.1 >= 1.
    }

    /// EntityPlayer.setSprinting(false), as a sprinter's hit does.
    pub fn stop_sprinting(&mut self) {
        (self.sprint_started, self.sprinting, self.sprint_left) = (false, false, 0);
    }

    fn tick(&mut self, terrain: &Terrain, mut input: Input, yaw: f32) {
        // EntityPlayerSP.onLivingUpdate of Beta 1.8: using an item slows to a fifth.
        if self.using_item {
            input.forward *= 0.2;
            input.strafe *= 0.2;
        }
        self.previous_walked = self.walked;
        self.previous_camera_yaw = self.camera_yaw;
        self.previous_camera_pitch = self.camera_pitch;
        // EntityPlayerSP.onLivingUpdate: the portal's tint grows in a portal and fades out of one.
        self.portal_time.0 = self.portal_time.1;
        if std::mem::take(&mut self.in_portal) {
            self.portal_closes = true;
            if self.portal_time.1 == 0. {
                let pitch = self.sound_random.float() * 0.4 + 0.8;
                self.portal_trigger = Some(crate::sound_rules::Sound::new(
                    "portal.trigger",
                    1.,
                    pitch,
                    self.feet,
                ));
            }
            self.portal_time.1 = (self.portal_time.1 + 0.0125).min(1.);
        } else {
            if self.portal_time.1 > 0. {
                self.portal_time.1 -= 0.05;
            }
            if self.portal_time.1 < 0. {
                self.portal_time.1 = 0.;
            }
        }
        let count_walking = !(input.sneak && self.on_ground);
        let initial = if self.dead {
            let half = DVec3::new(f64::from(0.1_f32), 0., f64::from(0.1_f32));
            BoundingBox {
                min: self.feet - half,
                max: self.feet + half + DVec3::Y * f64::from(0.2_f32),
            }
        } else {
            body(self.feet)
        };
        self.waiting_for_chunks = !terrain.area_loaded(initial.min, initial.max);
        if self.waiting_for_chunks {
            self.velocity = DVec3::ZERO;
            return;
        }
        let cheats = self.cheats;
        // SinglePlayerCommands' fly (PlayerHelper.fly, from beforeUpdate's keys): on the
        // ground in the air; forward and back climb or dive with the view, sneak and jump
        // drop and rise at a jump's speed.
        let spc_fly = cheats.fly && self.flight_speed.is_none();
        // Release 1.6.4's EntityPlayerSP.onLivingUpdate in Creative: a second press of jump
        // within seven ticks of the first starts or stops flying.
        self.fly_toggle = self.fly_toggle.saturating_sub(1);
        if !self.can_fly || self.dead {
            self.flying = false;
        } else if input.jump && !self.was_jumping {
            if self.fly_toggle == 0 {
                self.fly_toggle = 7;
            } else {
                self.flying = !self.flying;
                self.fly_toggle = 0;
            }
        }
        self.was_jumping = input.jump;
        // The other ways of flying have their own rules.
        let flying = self.flying && self.flight_speed.is_none() && !spc_fly;
        let changed = self.movement;
        // EntityPlayerSP.onLivingUpdate: sprinting takes running forward, upright, with
        // nothing in the way.
        self.tick_sprint(input);
        self.sprinting = (self.sprint || self.sprint_started)
            && !self.dead
            && !input.sneak
            && !self.blocked
            && input.forward >= 0.8;
        // A mod's flight in Survival: what was flown down is not fallen.
        if flying && changed.fly == Some(true) {
            self.fall_distance = 0.;
        }
        if spc_fly {
            self.on_ground = true;
            let horizontal = |velocity: &mut DVec3, pitch: f32| {
                if cheats.standard_fly || velocity.x.abs() <= 0.01 && velocity.z.abs() <= 0.01 {
                    velocity.y = 0.;
                } else {
                    velocity.y += f64::from(pitch / 360.) * cheats.speed;
                }
            };
            if input.forward > 0. {
                horizontal(&mut self.velocity, -cheats.pitch);
            } else if input.forward < 0. {
                horizontal(&mut self.velocity, cheats.pitch);
            }
            if input.sneak {
                self.velocity.y = -cheats.jump();
            }
            if input.jump {
                self.velocity.y = cheats.jump();
            }
        }
        // Alpha's handleWaterMovement and handleLavaMovement only lower the box.
        let wet = initial.inflate(DVec3::new(0., -f64::from(0.4_f32), 0.));
        let (in_water, current) = if !cheats.fluids {
            (false, DVec3::ZERO)
        } else if self.alpha {
            environment::water_current_box(terrain, wet)
        } else {
            environment::water_current(terrain, initial)
        };
        if in_water && self.was_in_water == Some(false) {
            self.water_entries.push(crate::visual_effects::WaterEntry {
                position: self.feet,
                velocity: self.velocity,
                width: 0.6,
            });
            let v = self.velocity;
            let volume =
                ((v.x * v.x * f64::from(0.2_f32) + v.y * v.y + v.z * v.z * f64::from(0.2_f32))
                    .sqrt() as f32
                    * 0.2)
                    .min(1.);
            let pitch = 1. + (self.sound_random.float() - self.sound_random.float()) * 0.4;
            self.sounds.push(crate::sound_rules::Sound::new(
                "random.splash",
                volume,
                pitch,
                self.feet,
            ));
        }
        self.was_in_water = Some(in_water);
        if in_water {
            self.fall_distance = 0.;
        }
        self.velocity += current;
        // EntityPlayerSP.onLivingUpdate: sneak wins over jump; releasing both hovers.
        if self.flight_speed.is_some() {
            self.velocity.y = if input.sneak {
                self.velocity.y - 0.15
            } else if input.jump {
                self.velocity.y + 0.15
            } else {
                0.
            };
        }
        // Release 1.6.4's Creative flying: sneak sinks and jump rises, 0.15 a tick each.
        if flying {
            if input.sneak {
                self.velocity.y -= 0.15 * changed.fly_speed;
            }
            if input.jump {
                self.velocity.y += 0.15 * changed.fly_speed;
            }
        }
        let in_lava = cheats.fluids
            && if self.alpha {
                environment::blocks(wet).any(|p| environment::lava(terrain.block(p)))
            } else {
                environment::in_lava(terrain, initial)
            };
        let in_fluid = in_water || in_lava;
        self.submerged = crate::interactions::eyes_in_water(
            terrain,
            self.feet + DVec3::Y * (MATERIAL_EYE_HEIGHT - f64::from(self.y_size)),
        );
        self.air = if self.submerged && !self.status.breathing {
            if self.air <= -19 {
                if self.harm.len() < 64 {
                    self.harm.push((2, false));
                }
                0
            } else if self.respiration > 0
                && self.breath.int(u32::from(self.respiration) + 1) > 0
            {
                // EntityPlayer.func_40116_f: a breath held.
                self.air
            } else {
                self.air - 1
            }
        } else {
            300
        };
        let ground = terrain.block(IVec3::new(
            self.feet.x.floor() as i32,
            self.feet.y.floor() as i32 - 1,
            self.feet.z.floor() as i32,
        ));
        let friction = if self.on_ground {
            block::material::get_slipperiness(ground) * 0.91_f32
        } else {
            0.91_f32
        };
        let accel = if in_fluid {
            0.02_f32
        } else if self.on_ground {
            0.1_f32 * (0.16277136_f32 / (friction * friction * friction))
        } else if flying {
            // PlayerCapabilities.getFlySpeed in place of jumpMovementFactor.
            0.05_f32
        } else {
            0.02_f32
        };
        if input.jump {
            if in_fluid {
                self.velocity.y += f64::from(0.04_f32);
            } else if self.on_ground {
                self.velocity.y = cheats.jump() * changed.jump + f64::from(self.status.leap);
                // EntityPlayer.jump of Beta 1.8.
                self.exertion += if self.sprinting { 0.8 } else { 0.2 };
                // EntityLivingBase.jump: a sprinter leaps forward.
                if self.sprinting {
                    let (sin, cos) = crate::geometry::mc_sin_cos(yaw * std::f32::consts::PI / 180.);
                    self.velocity.x -= f64::from(sin * 0.2);
                    self.velocity.z += f64::from(cos * 0.2);
                }
            }
        }
        // EntityPlayer.moveEntityWithHeading while flying: the move leaves motionY at six
        // tenths of what it began with, in place of gravity.
        let lift = self.velocity.y;
        let sneak = if input.sneak { 0.3_f32 } else { 1. };
        let mut forward = input.forward * sneak * 0.98_f32;
        let mut strafe = input.strafe * sneak * 0.98_f32;
        let length = (forward * forward + strafe * strafe).sqrt();
        if length >= 0.01 {
            let scale = accel / length.max(1.);
            forward *= scale;
            strafe *= scale;
            let (sin, cos) = crate::geometry::mc_sin_cos(yaw * std::f32::consts::PI / 180.);
            // SinglePlayerCommands' setspeed: EntityPlayerSP.moveFlying's push times the speed.
            let boost = if cheats.speed > 1. { cheats.speed } else { 1. }
                * if flying {
                    changed.fly_speed
                } else if self.flight_speed.is_some() {
                    1.
                } else if self.sprinting && !in_fluid {
                    // The sprinting speed boost is 0.3 of the speed, on the ground and off it.
                    changed.speed * f64::from(1.3_f32)
                } else {
                    changed.speed
                }
                // EntityLiving.onLivingUpdate: landMovementFactor by speed and slowness.
                * if self.on_ground && !in_fluid && !flying && self.flight_speed.is_none() {
                    f64::from(self.status.walking)
                } else {
                    1.
                };
            self.velocity.x += f64::from(strafe * cos - forward * sin) * boost;
            self.velocity.z += f64::from(forward * cos + strafe * sin) * boost;
        }
        if !in_fluid && self.on_ladder(terrain) {
            self.fall_distance = 0.;
            // Alpha neither slows a climber sideways nor holds a sneaking one in place.
            if !self.alpha {
                let limit = f64::from(0.15_f32);
                self.velocity.x = self.velocity.x.clamp(-limit, limit);
                self.velocity.z = self.velocity.z.clamp(-limit, limit);
            }
            self.velocity.y = self.velocity.y.max(-0.15);
            if input.sneak && self.velocity.y < 0. && !self.alpha {
                self.velocity.y = 0.;
            }
        }
        let motion = self.velocity
            * self.flight_speed.map_or(DVec3::ONE, |speed| {
                DVec3::new(
                    f64::from(speed),
                    f64::from((speed / 2).max(1)),
                    f64::from(speed),
                )
            });
        let step_height = changed.step.unwrap_or(cheats.step);
        let swept = initial
            .expand(motion)
            .expand(DVec3::Y * changed.step.map_or(0.5, |step| f64::from(step).max(0.5)));
        self.waiting_for_chunks = !terrain.area_loaded(swept.min, swept.max);
        if self.waiting_for_chunks {
            self.velocity = DVec3::ZERO;
            return;
        }
        // EntityPlayerSP.onLivingUpdate holds ySize at 0.2 while sneaking; moveEntity
        // shrinks it to 0.4 of itself before moving, or in Alpha after, so its eyes dip
        // the whole 0.2.
        if self.alpha {
            self.y_size *= 0.4;
        }
        if input.sneak && self.y_size < 0.2 {
            self.y_size = 0.2;
        }
        if !self.alpha {
            self.y_size *= 0.4;
        }
        let mut desired = motion;
        if self.in_web {
            self.in_web = false;
            desired *= DVec3::new(0.25, f64::from(0.05_f32), 0.25);
            self.velocity = DVec3::ZERO;
        }
        // Entity.moveEntity: each axis on its own; Beta has no check of the two together, so
        // a sneaker can still slip into a hole diagonally across a corner.
        if input.sneak && self.on_ground {
            let reduce = |value: f64| {
                if value.abs() < 0.05 {
                    0.
                } else {
                    value - value.signum() * 0.05
                }
            };
            while desired.x != 0.
                && !self.supported(terrain, initial.offset(DVec3::new(desired.x, -1., 0.)))
            {
                desired.x = reduce(desired.x);
            }
            while desired.z != 0.
                && !self.supported(terrain, initial.offset(DVec3::new(0., -1., desired.z)))
            {
                desired.z = reduce(desired.z);
            }
        }
        let obstacles = self.colliders(terrain, swept);
        let (mut result, mut moved) = clip(initial, desired, &obstacles);
        let horizontal_collision = moved.x != desired.x || moved.z != desired.z;
        // Another step waits for the last one's dip to settle, unless sneaking on the ground
        // (which Alpha's dip never lets settle).
        let settled = input.sneak && self.on_ground && !self.alpha || self.y_size < 0.05;
        if horizontal_collision
            && (self.on_ground || (desired.y < 0. && moved.y != desired.y))
            && settled
        {
            let height = f64::from(step_height);
            let (raised, step) = clip(
                initial,
                DVec3::new(desired.x, height, desired.z),
                &obstacles,
            );
            let (lowered, down) = clip(raised, DVec3::new(0., -step.y, 0.), &obstacles);
            if step.x * step.x + step.z * step.z > moved.x * moved.x + moved.z * moved.z {
                if self.alpha {
                    // Alpha stays raised, to fall back onto anything lower, and dips by 0.5.
                    (result, moved) = (raised, step);
                    self.y_size = (f64::from(self.y_size) + 0.5) as f32;
                } else {
                    result = lowered;
                    moved = DVec3::new(step.x, step.y + down.y, step.z);
                    // The eyes dip by how far into its block the step lands.
                    let into = result.min.y - f64::from(result.min.y as i32);
                    if into > 0. {
                        self.y_size = (f64::from(self.y_size) + into + 0.01) as f32;
                    }
                }
            }
        }
        let horizontal_collision = moved.x != desired.x || moved.z != desired.z;
        self.blocked = horizontal_collision;
        self.feet = DVec3::new(
            (result.min.x + result.max.x) * 0.5,
            result.min.y,
            (result.min.z + result.max.z) * 0.5,
        );
        self.on_ground = desired.y < 0. && moved.y != desired.y;
        if self.on_ground {
            let damage = (self.fall_distance - 3.).ceil() as i32;
            if damage > 0 && changed.fall_damage && self.harm.len() < 64 {
                self.harm.push((damage, true));
            }
            if self.fall_distance > 3. {
                let cell = (self.feet - DVec3::Y * f64::from(0.2_f32))
                    .floor()
                    .as_ivec3();
                if let Some(sound) = crate::sound_rules::block(
                    terrain.block(cell),
                    crate::sound_rules::BlockEvent::Land,
                    self.feet,
                ) {
                    self.sounds.push(sound);
                }
            }
            self.fall_distance = 0.;
        } else if moved.y < 0. {
            self.fall_distance -= moved.y as f32;
        }
        if moved.x != desired.x {
            self.velocity.x = 0.;
        }
        if moved.y != desired.y {
            self.velocity.y = 0.;
        }
        if moved.z != desired.z {
            self.velocity.z = 0.;
        }
        // Block callbacks run inside moveEntity, before the medium's drag.
        for pos in environment::blocks(result.inflate(DVec3::splat(-0.001))) {
            match terrain.block(pos) {
                block::COBWEB => self.in_web = true,
                // BlockPortal.onEntityCollidedWithBlock.
                block::PORTAL => self.in_portal = true,
                block::SOULSAND => {
                    self.velocity.x *= 0.4;
                    self.velocity.z *= 0.4;
                }
                _ => {}
            }
        }
        if in_fluid {
            self.velocity *= if in_water { f64::from(0.8_f32) } else { 0.5 };
            self.velocity.y -= 0.02;
            let offset = DVec3::new(
                self.velocity.x,
                self.velocity.y + f64::from(0.6_f32) - self.feet.y + initial.min.y,
                self.velocity.z,
            );
            let escape = result.offset(offset);
            if horizontal_collision
                && !self.supported(terrain, escape)
                && !environment::any_liquid(terrain, escape)
            {
                self.velocity.y = f64::from(0.3_f32);
            }
        } else {
            if horizontal_collision && self.on_ladder(terrain) {
                self.velocity.y = 0.2;
            }
            self.velocity.y = (self.velocity.y
                - if self.flight_speed.is_some() {
                    0.
                } else {
                    0.08 * changed.gravity
                })
                * f64::from(0.98_f32);
            self.velocity.x *= f64::from(friction);
            self.velocity.z *= f64::from(friction);
        }
        if flying {
            self.velocity.y = lift * 0.6;
            // EntityPlayerSP.onLivingUpdate: landing ends the flight.
            if self.on_ground {
                self.flying = false;
            }
        }
        // Entity.moveEntity omits walking distance while sneaking on ground; flying with
        // SinglePlayerCommands, afterUpdate puts the distance back, so no steps sound.
        if count_walking && !spc_fly {
            let delta = self.feet - self.previous;
            self.walked = (f64::from(self.walked)
                + f64::from((delta.x * delta.x + delta.z * delta.z).sqrt() as f32) * 0.6)
                as f32;
            let id = crate::sound_rules::walking_block(terrain, self.feet);
            if self.walked > self.next_step as f32 && id > 0 {
                // Discard skipped thresholds after airborne travel or a fast flight tick.
                self.next_step = (self.walked as u32).saturating_add(1);
                if !matches!(id, 8..=11)
                    && let Some(sound) = crate::sound_rules::block(
                        id,
                        crate::sound_rules::BlockEvent::Step,
                        self.feet,
                    )
                {
                    self.sounds.push(sound);
                }
            }
        }
        // EntityPlayer.addMovementStat of Beta 1.8, in whole centimetres: diving and swimming
        // cost 0.015 a metre, walking 0.01 and sprinting 0.1; climbing and the air nothing.
        if !spc_fly && !self.dead {
            let delta = self.feet - self.previous;
            let cm = |squared: f64| ((squared.sqrt() as f32) * 100.).round() as i32;
            let across = cm(delta.x * delta.x + delta.z * delta.z);
            if self.submerged {
                let all = cm(delta.length_squared());
                self.exertion += 0.015 * all as f32 * 0.01;
            } else if in_water {
                self.exertion += 0.015 * across as f32 * 0.01;
            } else if self.on_ladder(terrain) {
            } else if self.on_ground {
                self.exertion += if self.sprinting {
                    10.0_f32 * 0.01 * across as f32 * 0.01
                } else {
                    0.01 * across as f32 * 0.01
                };
            }
            // Never drained on a server: it only has to stay a number.
            self.exertion = self.exertion.min(40.);
        }
        let speed = if self.on_ground {
            ((self.velocity.x * self.velocity.x + self.velocity.z * self.velocity.z).sqrt() as f32)
                .min(0.1)
        } else {
            0.
        };
        let pitch = if self.on_ground {
            0.
        } else {
            (-self.velocity.y * f64::from(0.2_f32)).atan() as f32 * 15.
        };
        self.camera_yaw += (speed - self.camera_yaw) * 0.4;
        self.camera_pitch += (pitch - self.camera_pitch) * 0.8;
        // PlayerHelper.afterUpdate's fly(-1): no motion up or down until the keys give some.
        if spc_fly {
            self.velocity.y = 0.;
            self.on_ground = true;
        }
    }
}

#[cfg(test)]
mod tests;
