//! Keeping a pet in the same place on every screen.
//!
//! A pet is moved by its owner's client alone. On a Hydra server that client says where the
//! pet is and what it is doing, as it changes (`Sender`), the server passes that on to the
//! players near the owner who can see them, and their clients draw the pet there (`Follower`)
//! rather than have one of their own follow that player. A client that is told nothing of a
//! pet (its owner's is an older one, or the server is) moves it itself, as before.
//!
//! What is told (`Told`) is small: where the pet is, where it looks, and whether it sits,
//! creeps, runs, dances or stays where it is. The place is not one in the world. It is how far
//! the pet is from where its owner stood a moment before (`BEHIND`), so that it says nothing
//! to a client that does not already know where the owner is, and so that the server can tell
//! a pet beside its owner from one sent somewhere it has no business (`REACH`). A moment
//! before, because that is about where the others see the owner by the time they are told:
//! they see a player later than they hear of their pet.
//!
//! A pet that stays where it is (`STILL`) is held where it was drawn while its owner walks
//! about it: its distance from them changes then, and what the others see of the owner is a
//! little off in time, which would have the pet slide to and fro. It is set right once the
//! owner has stopped (`SETTLED`), when nothing is off any longer.

// The browser has no channel to tell by or be told on.
#![cfg_attr(target_arch = "wasm32", allow(dead_code))]

use glam::DVec3;
use std::collections::VecDeque;
use web_time::{Duration, Instant};

use super::Pet;

/// The parts of a block a place is told in.
pub const UNIT: f64 = 32.;
/// The furthest from its owner a pet is told to be, along each axis, in those parts: 16
/// blocks. The server passes on nothing further, and neither is anything further drawn.
pub const REACH: i16 = 512;

/// The bits of what a pet is doing: it sits.
pub const SITTING: u8 = 1;
/// It creeps beside a sneaking owner.
pub const SNEAKING: u8 = 2;
/// It runs.
pub const SPRINTING: u8 = 4;
/// It dances to the music; or, for a mini ghast, it has been patted and is a happy ghast
/// (`Body::dancing`).
pub const DANCING: u8 = 8;
/// It stays where it is: if its distance from its owner changed, that was the owner.
pub const STILL: u8 = 16;

/// How long before a pet's tick its owner stood where the pet's place is counted from: about
/// how much later the others see a player than they hear of that player's pet (the server's
/// tick, its entity tracker's two, and the ticks a client takes to move a player there).
pub const BEHIND: Duration = Duration::from_millis(150);
/// The least time between two of a pet's states: ten a second.
const SEND_EVERY: Duration = Duration::from_millis(100);
/// How long an owner has to have stood for a pet that stays to be put where it is told.
const SETTLED: Duration = Duration::from_millis(250);
/// How far in a moment is no walk: an owner who went this far was taken there, a pet told
/// this far from where it is held is not held, and one told this far from where it was drawn
/// appears there.
pub const LEAP: f64 = 4.;
/// Less than this in a tick is not moving: what is left of a walk as it dies away.
const CREEP: f64 = 1. / 128.;

/// A pet as the client that moves it has it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    /// Its feet.
    pub position: DVec3,
    /// Where it looks, as Minecraft turns: radians, 0 toward +Z, and pitch down.
    pub yaw: f32,
    pub pitch: f32,
    pub sitting: bool,
    pub sneaking: bool,
    pub sprinting: bool,
    pub dancing: bool,
    /// It did not move in its last tick.
    pub still: bool,
}

/// Whether going from `from` to `to` in a tick is staying where one is.
pub fn stays(from: DVec3, to: DVec3) -> bool {
    from.distance_squared(to) < CREEP * CREEP
}

/// A pet's state as it is told: PET_STATE's `i16 x, i16 y, i16 z, i8 yaw, i8 pitch, u8 bits`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Told {
    /// How far the pet is from where its owner stood, in `UNIT`s of a block.
    pub offset: [i16; 3],
    /// Where it looks, in 256ths of a turn.
    pub yaw: i8,
    pub pitch: i8,
    /// `SITTING` and the rest.
    pub bits: u8,
}

fn turn(angle: f32) -> i8 {
    ((angle / std::f32::consts::TAU * 256.).round() as i32).rem_euclid(256) as u8 as i8
}

impl Told {
    /// `pose` as it is told, counted from where its owner stood (`from`). None for a pet too
    /// far from there to be told of (`REACH`): one left behind, in the tick before it is
    /// beside its owner again.
    pub fn of(pose: &Pose, from: DVec3) -> Option<Self> {
        let mut offset = [0; 3];
        for (axis, part) in offset.iter_mut().enumerate() {
            let parts = ((pose.position[axis] - from[axis]) * UNIT).round();
            if parts.abs() > f64::from(REACH) {
                return None;
            }
            *part = parts as i16;
        }
        let bit = |set: bool, bit: u8| if set { bit } else { 0 };
        Some(Self {
            offset,
            yaw: turn(pose.yaw),
            pitch: turn(pose.pitch),
            bits: bit(pose.sitting, SITTING)
                | bit(pose.sneaking, SNEAKING)
                | bit(pose.sprinting, SPRINTING)
                | bit(pose.dancing, DANCING)
                | bit(pose.still, STILL),
        })
    }

    /// Whether this is a state to draw a pet by: one no further from its owner than `REACH`.
    /// It is another client's word, so it is asked before it is believed.
    pub fn within_reach(self) -> bool {
        self.offset
            .iter()
            .all(|offset| (-REACH..=REACH).contains(offset))
    }

    /// The pet this tells of, with its owner at `from`.
    pub fn pose(self, from: DVec3) -> Pose {
        let [x, y, z] = self.offset.map(|offset| f64::from(offset) / UNIT);
        let angle = |turn: i8| f32::from(turn) / 256. * std::f32::consts::TAU;
        Pose {
            position: from + DVec3::new(x, y, z),
            yaw: angle(self.yaw),
            pitch: angle(self.pitch),
            sitting: self.bits & SITTING != 0,
            sneaking: self.bits & SNEAKING != 0,
            sprinting: self.bits & SPRINTING != 0,
            dancing: self.bits & DANCING != 0,
            still: self.still(),
        }
    }

    pub fn still(self) -> bool {
        self.bits & STILL != 0
    }
}

/// What the owner's client keeps to tell the server of its pet: where the player has been of
/// late, and what it last told.
#[derive(Default)]
pub struct Sender {
    /// Where the player was each frame of the last moments, oldest first.
    trail: VecDeque<(Instant, DVec3)>,
    /// What the server was last told, of which pet, and when.
    sent: Option<(Told, Pet, bool, Instant)>,
}

impl Sender {
    /// Each frame: `feet` is where the player is now, `pose` their pet and when its last tick
    /// was (`Companion::pose`). What is to be told now, if anything: the pet's state when it
    /// is not the one last told, ten times a second at most. `sent` then says it was told.
    pub fn due(
        &mut self,
        (pet, young): (Pet, bool),
        pose: Option<(Pose, Instant)>,
        feet: DVec3,
        now: Instant,
    ) -> Option<Told> {
        // The trail goes back as far as a pet's last tick may be counted from.
        self.trail.push_back((now, feet));
        let kept = BEHIND + Duration::from_millis(150);
        while self.trail.len() > 1 && now.saturating_duration_since(self.trail[1].0) >= kept {
            self.trail.pop_front();
        }
        let Some((pose, at)) = pose else {
            // No pet: the next one is told of from the start.
            self.sent = None;
            return None;
        };
        let mut from = self.stood(at.checked_sub(BEHIND).unwrap_or(at));
        // Taken somewhere, as by a command: the others see the player there at once.
        if from.distance_squared(feet) > LEAP * LEAP {
            from = feet;
        }
        let told = Told::of(&pose, from)?;
        match self.sent {
            Some((sent, of, was_young, _)) if (sent, of, was_young) == (told, pet, young) => None,
            Some((.., when)) if now.saturating_duration_since(when) < SEND_EVERY => None,
            _ => Some(told),
        }
    }

    /// The server was told `told` of `pet`.
    pub fn sent(&mut self, told: Told, (pet, young): (Pet, bool), now: Instant) {
        self.sent = Some((told, pet, young, now));
    }

    /// Where the player stood at `when`, from the trail: between the two frames about it.
    fn stood(&self, when: Instant) -> DVec3 {
        let mut before = self.trail[0];
        for &(at, feet) in &self.trail {
            if at >= when {
                let span = at.saturating_duration_since(before.0).as_secs_f64();
                if span <= 0. || when <= before.0 {
                    return if when <= before.0 { before.1 } else { feet };
                }
                let part = when.saturating_duration_since(before.0).as_secs_f64() / span;
                return before.1.lerp(feet, part);
            }
            before = (at, feet);
        }
        before.1
    }
}

/// What another client keeps of a pet it is told of, to draw it where it is.
#[derive(Default)]
pub struct Follower {
    /// Where the pet was last put.
    held: Option<DVec3>,
    /// It was put there as one that stays.
    stayed: bool,
    /// Where the owner was seen to stop, and when.
    stopped: Option<(DVec3, Instant)>,
}

impl Follower {
    /// Each frame: the pet `told` tells of, beside its owner as this client sees them
    /// (`owner`, their feet). A pet that moves is where it is told. One that stays is held
    /// where it was first put while its owner moves, and put where it is told once they have
    /// stood a while.
    pub fn place(&mut self, told: Told, owner: DVec3, now: Instant) -> Pose {
        let since = match self.stopped {
            Some((at, since)) if at.distance_squared(owner) < 1e-6 => since,
            _ => {
                self.stopped = Some((owner, now));
                now
            }
        };
        let settled = now.saturating_duration_since(since) >= SETTLED;
        let mut pose = told.pose(owner);
        if told.still()
            && self.stayed
            && !settled
            && let Some(held) = self.held
            && held.distance_squared(pose.position) < LEAP * LEAP
        {
            pose.position = held;
        }
        self.held = Some(pose.position);
        self.stayed = told.still();
        pose
    }
}
