//! The other players' pets, on a Hydra server.
//!
//! The server does not move a pet: it says which pet a player has with them (the pet's
//! number and whether it is a young one, in that player's status flags), and passes on what
//! that player's client says of where the pet is (`sync`). The pet is drawn there, with the
//! same `Companion` this client's own is drawn with, so it is in the same place on every
//! screen. Of a pet nothing is told of (its owner's client is an older one, or has not said
//! yet) each client has one follow that player on its own, as it has its own player's follow
//! them: beside the same player everywhere, though not on the same block.
//!
//! A mini player is its owner over again here too: it wears that player's skin and plays the
//! emote they play, in time with them.
//!
//! A pet's name comes with it, as its owner typed it, and is drawn over it as one's own pet's
//! is. It is another player's text, so it is drawn only as `name_text` makes it: no longer
//! than a name may be, with nothing in it but what can be typed and the colors of its `&`
//! codes. The server has already put it through its chat filter.

use super::{Companion, Owner, Pat, Pet, SIGHT, Sight, name_text, sync};
use crate::{
    emote::Playing, entities::Entities, geometry::BoundingBox, player_appearance::Look,
    terrain::Terrain,
};
use glam::DVec3;
use std::collections::BTreeMap;
use web_time::Instant;

/// How far from this client's player another player may be for their pet to be with them:
/// beyond it the ground it would walk on may not be there yet.
pub const RANGE: f64 = 64.;
/// How far from a pet's owner what the pet may look at can be.
pub const SIGHT_REACH: f64 = SIGHT + 4.;

/// Another player's pet, as the game finds it this frame.
pub struct Theirs {
    /// The player's entity.
    pub owner: i32,
    pub pet: Pet,
    pub young: bool,
    /// Its name as its owner typed it; empty for none.
    pub name: String,
    /// Where that player is and what they are doing.
    pub at: Owner,
    /// Where their client says the pet is and what it is doing, if it has said.
    pub told: Option<sync::Told>,
    /// The look of that player, for a mini player to wear.
    pub look: Option<Look>,
    /// The emote that player is playing, for a mini player to play with them.
    pub emote: Option<Playing>,
}

#[derive(Default)]
struct Other {
    companion: Companion,
    /// Which pet it is, and whether it is a young one.
    pet: Pet,
    young: bool,
    /// What is kept to put it where its owner's client says it is.
    follower: sync::Follower,
    look: Option<Look>,
    /// Its name as its owner typed it, and as it is drawn (`name_text`).
    name: String,
    label: String,
    /// How far over its feet the name is drawn (`Pet::name_height`).
    lift: f32,
}

/// One of the other players' pets, to be drawn.
pub struct Drawn<'a> {
    /// The entities that draw it.
    pub entities: &'a Entities,
    /// Its owner's look, for a mini player to be drawn in (`upright::set_owner_look`).
    pub look: Option<Look>,
    /// Its name as it is drawn over it, colors and all; empty for none.
    pub name: &'a str,
    /// How far over its feet that is.
    pub lift: f32,
}

/// The other players' pets, by their owner's entity.
#[derive(Default)]
pub struct Others {
    pets: BTreeMap<i32, Other>,
}

impl Others {
    /// Each frame: `theirs` are the pets there are now. One that is new appears beside its
    /// owner, the rest go on after theirs, and one whose owner is not among them is gone.
    /// `sights` are the mobs and the players about for them to look at, this client's own
    /// among them.
    pub fn update(
        &mut self,
        theirs: Vec<Theirs>,
        sights: &[Sight],
        terrain: &Terrain,
        now: Instant,
    ) {
        self.pets
            .retain(|owner, _| theirs.iter().any(|their| their.owner == *owner));
        let reach = SIGHT_REACH * SIGHT_REACH;
        for their in theirs {
            let other = self.pets.entry(their.owner).or_default();
            // Its owner is looked at as its owner, not as another player about.
            other.companion.sights = sights
                .iter()
                .filter(|(id, at)| {
                    *id != their.owner && at.distance_squared(their.at.feet) <= reach
                })
                .copied()
                .collect();
            match their.told {
                Some(told) => {
                    let pose = other.follower.place(told, their.at.feet, now);
                    other.companion.update_led(
                        their.pet,
                        their.young,
                        their.at,
                        pose,
                        terrain,
                        now,
                    );
                }
                // Nothing is told of it: it follows its owner here.
                None => {
                    other.follower = sync::Follower::default();
                    other.companion.update(
                        their.pet,
                        their.young,
                        Some(their.at),
                        Some(terrain),
                        now,
                    );
                }
            }
            other
                .companion
                .mirror_emote(their.pet, their.emote.as_ref());
            other.look = their.look;
            (other.pet, other.young) = (their.pet, their.young);
            other.lift = their.pet.name_height(their.young);
            if other.name != their.name {
                other.label = name_text(&their.name);
                other.name = their.name;
            }
        }
    }

    /// Takes them all out of the world, as when the player leaves it or arrives in another.
    pub fn clear(&mut self) {
        self.pets.clear();
    }

    /// Each pet as it is to be drawn: its entities, its owner's look and its name.
    pub fn drawn(&self) -> impl Iterator<Item = Drawn<'_>> {
        self.pets.values().map(|other| Drawn {
            entities: &other.companion.entities,
            look: other.look,
            name: &other.label,
            lift: other.lift,
        })
    }

    /// The nearest of them that a look from `eye` along `look` meets within `reach`, of
    /// those that are patted (`Companion::reached`): its owner's entity, and how far it is.
    pub fn reached(
        &self,
        (eye, look): (DVec3, DVec3),
        reach: f64,
        now: Instant,
    ) -> Option<(i32, f64)> {
        self.pets
            .iter()
            .filter_map(|(owner, other)| {
                let distance =
                    other
                        .companion
                        .reached(other.pet, other.young, (eye, look), reach, now)?;
                Some((*owner, distance))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1))
    }

    /// The box of the pet of the player whose entity is `owner`, where it is drawn now
    /// (`Companion::bounds`).
    pub fn bounds(&self, owner: i32, now: Instant) -> Option<BoundingBox> {
        let other = self.pets.get(&owner)?;
        other.companion.bounds(other.pet, other.young, now)
    }

    /// That pet was patted by the player whose entity is `by`: what comes of it
    /// (`Companion::patted`). On this screen only: its owner's client moves it, and is told
    /// nothing of the pat.
    pub fn patted(&mut self, owner: i32, by: i32, now: Instant) -> Option<Pat> {
        let other = self.pets.get_mut(&owner)?;
        other
            .companion
            .patted(other.pet, other.young, Some(by), now)
    }

    /// The portal particles the mini endermen among them gave off since this was last asked
    /// (`Companion::take_particles`).
    pub fn take_particles(&mut self) -> Vec<(DVec3, DVec3)> {
        self.pets
            .values_mut()
            .flat_map(|other| other.companion.take_particles())
            .collect()
    }

    #[cfg(test)]
    pub(super) fn companion(&self, owner: i32) -> Option<&Companion> {
        self.pets.get(&owner).map(|other| &other.companion)
    }
}
