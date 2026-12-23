//! Client-side visual state from EntitySlime/EntitySquid, advanced at 20 Hz.
use glam::DVec3;

#[derive(Default)]
pub struct MobAnimation {
    previous_squish: f32,
    squish: f32,
    grounded: Option<bool>,
    phase: f32,
    rotation_speed: f32,
    previous_tentacle: f32,
    tentacle: f32,
    previous_pitch: f32,
    pitch: f32,
    previous_roll: f32,
    roll: f32,
    /// EntityCreeper.lastActiveTime and timeSinceIgnited.
    previous_fuse: f32,
    fuse: f32,
    /// EntityWolf's head tilt (field_25054_c, field_25048_b), its shake (prevTimeWolfIsShaking,
    /// timeWolfIsShaking), isWolfShaking (wet, so drawn darker) and field_25052_g (shaking).
    previous_interest: f32,
    interest: f32,
    previous_shake: f32,
    shake: f32,
    wet: bool,
    shaking: bool,
    /// A dragon's past headings and heights, kept once it has ticked.
    dragon: Option<Box<DragonTrail>>,
    /// What else Release 1.0's own dragon shows of itself.
    dragon_look: Option<Box<DragonLook>>,
    /// EntityRabbit's jump: how far through it the rabbit was a tick ago and is now
    /// (field_175540_bm of field_175538_bq ticks), and whether it was in the air.
    previous_hop: f32,
    hop: f32,
    hop_airborne: bool,
    /// The pat a pet rabbit last hopped to (`pet::PATTED_DATA`).
    pat: u8,
    /// EntityParrot's flap and flapSpeed, a tick ago and now, and its flapping.
    previous_flap: f32,
    flap: f32,
    previous_flap_speed: f32,
    flap_speed: f32,
    flapping: f32,
}

/// The ticks a rabbit's jump lasts: EnumMoveType's SPRINT has 8 and its HOP 10.
const HOP_TICKS: f32 = 8.;

/// EntityDragon's ringBuffer, ringBufferIndex, prevAnimTime and animTime: where it faced and
/// how high it was on each of its last 64 ticks, which its neck and tail curve along, and how
/// far through a beat its wings are.
pub struct DragonTrail {
    /// Degrees, as Minecraft turns.
    yaw: [f32; 64],
    /// Blocks.
    height: [f64; 64],
    index: usize,
    previous_beat: f32,
    beat: f32,
}

/// EntityDragon as native singleplayer's world has it, beside its trail.
#[derive(Clone, Debug, PartialEq)]
pub struct DragonLook {
    /// The boxes of its parts, which are what is hit.
    pub parts: [crate::geometry::BoundingBox; crate::world_end::PARTS],
    pub health: i32,
    /// Entity.ticksExisted, and the ticks of its death.
    pub ticks: i32,
    pub dying: i32,
    /// The crystal that heals it: where it is, and its innerRotation.
    pub crystal: Option<(DVec3, i32)>,
}

/// The most a pet dragon's remembered heading turns in a tick, in degrees. A pet turns to face
/// its owner far quicker than a dragon wheels about, and its neck and tail would be thrown
/// about by it.
const DRAGON_TURN: f32 = 10.;

impl DragonTrail {
    /// EntityDragon.getMovementOffsets: the heading and the height `ticks` ago.
    pub fn offsets(&self, ticks: usize, partial: f32) -> (f32, f64) {
        let back = 1. - partial;
        let at = self.index.wrapping_sub(ticks) & 63;
        let before = self.index.wrapping_sub(ticks + 1) & 63;
        let turn = (self.yaw[before] - self.yaw[at] + 180.).rem_euclid(360.) - 180.;
        (
            self.yaw[at] + turn * back,
            self.height[at] + (self.height[before] - self.height[at]) * f64::from(back),
        )
    }

    /// How far through its beats the wings are; a whole number is the start of one.
    pub fn beat(&self, partial: f32) -> f32 {
        self.previous_beat + (self.beat - self.previous_beat) * partial
    }
}

impl MobAnimation {
    /// EntityDragon.onLivingUpdate's part a pet has: the heading and height are remembered,
    /// and the wings beat on. `yaw` is in degrees, `delta` this tick's move.
    ///
    /// The dragon's own wings beat 0.2 of a beat a tick over ten times its speed and one,
    /// faster as it climbs. A pet is a fraction of the size and hardly moves, which would
    /// have it beat four times a second: its beat at rest is slower, and it glides sooner.
    pub fn tick_dragon(&mut self, yaw: f32, height: f64, delta: DVec3) {
        let trail = self.dragon.get_or_insert_with(|| {
            Box::new(DragonTrail {
                yaw: [yaw; 64],
                height: [height; 64],
                index: 0,
                previous_beat: 0.,
                beat: 0.,
            })
        });
        let last = trail.yaw[trail.index];
        let turn = (yaw - last + 180.).rem_euclid(360.) - 180.;
        trail.index = (trail.index + 1) & 63;
        trail.yaw[trail.index] = last + turn.clamp(-DRAGON_TURN, DRAGON_TURN);
        trail.height[trail.index] = height;
        let speed = delta.x.hypot(delta.z) as f32;
        let rate = 0.08 / (speed * 20. + 1.) * 2_f32.powf(delta.y as f32 * 8.);
        trail.previous_beat = trail.beat;
        trail.beat += rate;
    }

    /// Native singleplayer: the world's own dragon, once a tick. `remembered` is its heading
    /// and height from this tick back.
    pub fn mirror_dragon(
        &mut self,
        remembered: &[(f32, f64); 64],
        (previous_beat, beat): (f32, f32),
        look: DragonLook,
    ) {
        let ago = |i: usize| remembered[i.wrapping_neg() & 63];
        self.dragon = Some(Box::new(DragonTrail {
            yaw: std::array::from_fn(|i| ago(i).0),
            height: std::array::from_fn(|i| ago(i).1),
            index: 0,
            previous_beat,
            beat,
        }));
        self.dragon_look = Some(Box::new(look));
    }

    pub fn dragon_look(&self) -> Option<&DragonLook> {
        self.dragon_look.as_deref()
    }

    pub fn dragon(&self) -> Option<&DragonTrail> {
        self.dragon.as_deref()
    }

    /// EntityRabbit.onLivingUpdate: a jump begins as the rabbit leaves the ground, and runs
    /// its ticks whether or not it has come down. A pet's begins at each new pat as well
    /// (`patted` is its `pet::PATTED_DATA`), so that one this client does not move, and
    /// cannot have leave the ground, still goes through the hop.
    pub fn tick_rabbit(&mut self, airborne: bool, patted: u8) {
        let leaving = (airborne && !self.hop_airborne) || (patted != 0 && patted != self.pat);
        self.pat = patted;
        self.hop_airborne = airborne;
        self.previous_hop = self.hop;
        if self.hop > 0. || leaving {
            self.hop += 1. / HOP_TICKS;
            if self.hop > 1. {
                (self.previous_hop, self.hop) = (0., 0.);
            }
        }
    }

    /// EntityParrot.calculateFlapping, which is EntityChicken's: its wings come to full
    /// speed over a tick or so in the air and fold as quickly on the ground.
    pub fn tick_parrot(&mut self, airborne: bool) {
        self.previous_flap = self.flap;
        self.previous_flap_speed = self.flap_speed;
        self.flap_speed = (self.flap_speed + if airborne { 4. } else { -1. } * 0.3).clamp(0., 1.);
        if airborne && self.flapping < 1. {
            self.flapping = 1.;
        }
        self.flapping *= 0.9;
        self.flap += self.flapping * 2.;
    }

    /// RenderParrot.handleRotationFloat: the sine of the flap and one, by the flap's speed.
    /// The wings open by it, and the bird rides three tenths of it lower.
    pub fn parrot_beat(&self, partial: f32) -> f32 {
        let flap = self.previous_flap + (self.flap - self.previous_flap) * partial;
        let speed =
            self.previous_flap_speed + (self.flap_speed - self.previous_flap_speed) * partial;
        (crate::lighting::java_sin(flap) + 1.) * speed
    }

    /// EntityRabbit.func_175521_o: how far through its jump a rabbit is, from 0 to 1.
    pub fn hop(&self, partial: f32) -> f32 {
        self.previous_hop + (self.hop - self.previous_hop) * partial
    }

    pub fn tick(&mut self, kind: u8, delta: DVec3, wet: bool, grounded: bool, seed: f32) {
        if kind == 55 {
            self.previous_squish = self.squish;
            if let Some(was_grounded) = self.grounded {
                if grounded && !was_grounded {
                    self.squish = -0.5;
                }
                if !grounded && was_grounded && delta.y > 0. {
                    self.squish = 1.;
                }
            }
            self.grounded = Some(grounded);
            self.squish *= 0.6;
        } else if kind == 94 {
            self.previous_tentacle = self.tentacle;
            self.previous_pitch = self.pitch;
            self.previous_roll = self.roll;
            // The original chooses a per-entity random rate between .1 and .2.
            let rate = 0.2 / (1. + seed / std::f32::consts::TAU);
            self.phase = (self.phase + rate).rem_euclid(std::f32::consts::TAU);
            if wet {
                if self.phase < std::f32::consts::PI {
                    let fraction = self.phase / std::f32::consts::PI;
                    self.tentacle =
                        crate::entities::animation_sin(fraction * fraction * std::f32::consts::PI)
                            * std::f32::consts::FRAC_PI_4;
                    if fraction > 0.75 {
                        self.rotation_speed = 1.;
                    } else {
                        self.rotation_speed *= 0.8;
                    }
                } else {
                    self.tentacle = 0.;
                    self.rotation_speed *= 0.99;
                }
                self.roll += std::f32::consts::PI * self.rotation_speed * 1.5;
                let target = -(delta.x.hypot(delta.z).atan2(delta.y) as f32).to_degrees();
                self.pitch += (target - self.pitch) * 0.1;
            } else {
                self.tentacle =
                    crate::entities::animation_sin(self.phase).abs() * std::f32::consts::FRAC_PI_4;
                self.pitch += (-90. - self.pitch) * 0.02;
            }
        }
    }
    /// EntityCreeper.onUpdate on a multiplayer client: the fuse follows DataWatcher 16 (1 while
    /// swelling, -1 not), from 0 to 30.
    pub fn tick_fuse(&mut self, state: i8) {
        self.previous_fuse = self.fuse;
        self.fuse = (self.fuse + f32::from(state)).clamp(0., 30.);
    }
    /// Native singleplayer: the world's fuse, once a tick.
    pub fn mirror_fuse(&mut self, fuse: i32) {
        self.previous_fuse = self.fuse;
        self.fuse = fuse as f32;
    }
    /// EntityCreeper.setCreeperFlashTime: how far along the fuse is, of its 28 ticks.
    pub fn flash(&self, partial: f32) -> f32 {
        (self.previous_fuse + (self.fuse - self.previous_fuse) * partial) / 28.
    }
    /// EntityWolf.onUpdate on a multiplayer client: it has no target, so no interest; once
    /// dry, a shake the server started (status 8) runs for two seconds.
    pub fn tick_wolf(&mut self, wet: bool) {
        self.tilt(false);
        if wet {
            self.wet = true;
            self.shaking = false;
            (self.previous_shake, self.shake) = (0., 0.);
        } else if self.shaking {
            self.previous_shake = self.shake;
            self.shake += 0.05;
            if self.previous_shake >= 2. {
                (self.wet, self.shaking) = (false, false);
                (self.previous_shake, self.shake) = (0., 0.);
            }
        }
    }
    /// EntityWolf.handleHealthUpdate(8).
    pub fn start_shake(&mut self) {
        self.shaking = true;
        (self.previous_shake, self.shake) = (0., 0.);
    }
    /// Native singleplayer: the world wolf's interest, shake times and wetness, once a tick.
    pub fn mirror_wolf(&mut self, interested: bool, shake: (f32, f32), wet: bool) {
        self.tilt(interested);
        (self.previous_shake, self.shake) = shake;
        self.wet = wet;
    }
    /// A pet cat's tick: its head goes over on one side while it is patted, as a wolf's does
    /// with interest (`interest_angle`), and comes back after.
    pub fn tick_patted(&mut self, patted: bool) {
        self.tilt(patted);
    }
    fn tilt(&mut self, interested: bool) {
        self.previous_interest = self.interest;
        self.interest += (f32::from(u8::from(interested)) - self.interest) * 0.4;
    }
    /// EntityWolf.getInterestedAngle.
    pub fn interest_angle(&self, partial: f32) -> f32 {
        let interest = self.previous_interest + (self.interest - self.previous_interest) * partial;
        interest * 0.15 * std::f32::consts::PI
    }
    /// EntityWolf.getShakeAngle: how far a part `offset` behind the head sways in the shake.
    pub fn shake_angle(&self, partial: f32, offset: f32) -> f32 {
        use std::f32::consts::PI;
        let time = self.previous_shake + (self.shake - self.previous_shake) * partial;
        let t = ((time + offset) / 1.8).clamp(0., 1.);
        crate::lighting::java_sin(t * PI) * crate::lighting::java_sin(t * PI * 11.) * 0.15 * PI
    }
    /// EntityWolf.getShadingWhileShaking, while it's wet.
    pub fn wolf_shade(&self, partial: f32) -> Option<f32> {
        let time = self.previous_shake + (self.shake - self.previous_shake) * partial;
        self.wet.then_some(0.75 + time / 2. * 0.25)
    }
    /// Native singleplayer: the world's own values on the last two ticks.
    pub fn mirror(&mut self, squish: (f32, f32), squid: [(f32, f32); 3]) {
        (self.previous_squish, self.squish) = squish;
        (self.previous_tentacle, self.tentacle) = squid[0];
        (self.previous_pitch, self.pitch) = squid[1];
        (self.previous_roll, self.roll) = squid[2];
    }
    pub fn squish(&self, partial: f32) -> f32 {
        self.previous_squish + (self.squish - self.previous_squish) * partial
    }
    pub fn squid(&self, partial: f32) -> [f32; 3] {
        [
            self.previous_tentacle + (self.tentacle - self.previous_tentacle) * partial,
            (self.previous_pitch + (self.pitch - self.previous_pitch) * partial).to_radians(),
            (self.previous_roll + (self.roll - self.previous_roll) * partial).to_radians(),
        ]
    }
}

#[cfg(test)]
mod tests;
