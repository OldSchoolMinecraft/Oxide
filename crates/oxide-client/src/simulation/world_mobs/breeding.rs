//! EntityAnimal of Release 1.0, where the rules have it (`mobs.breeding`): animals fed wheat
//! fall in love, find each other and leave a young one, which its parent follows till it is
//! grown. And the fleeing of Beta 1.8 (`mobs.animals_flee`): a hurt animal runs about for
//! three seconds, twice as fast.

use super::*;

/// Item.wheat, all an animal of Release 1.0 eats.
const WHEAT: u16 = 296;

/// What EntityAnimal keeps beside the rest of `Living`. All zero in a world of Beta's.
#[derive(Default)]
pub(crate) struct State {
    /// DataWatcher 12: ticks till it is grown, below zero, or till it can breed again.
    pub(crate) age: i32,
    /// field_39004_a: ticks it stays in love.
    pub(crate) love: i32,
    /// field_39005_b: how long it has stood with its mate.
    courting: i32,
    /// EntityCreature.fleeingTick.
    pub(super) flee: i32,
}

impl Species {
    /// The animals that breed.
    pub(crate) fn breeds(self) -> bool {
        matches!(self, Self::Pig | Self::Sheep | Self::Cow | Self::Chicken)
    }
}

impl Living {
    /// EntityAnimal.isChild: not grown yet.
    pub(crate) fn young(&self) -> bool {
        self.growth.age < 0
    }
    /// EntityLiving.func_40123_ac: the middle of its voice's pitch, half again for the young.
    pub(super) fn voice(&self) -> f32 {
        if self.young() { 1.5 } else { 1. }
    }
}

impl Entity {
    /// `count` hearts about it. `drifting` ones each set off their own way.
    fn hearts(&mut self, count: usize, drifting: bool, world: &mut impl Surroundings) {
        let ((width, height), position) = (self.size(), self.position);
        let l = self.living_mut();
        for _ in 0..count {
            let mut speed = DVec3::ZERO;
            if drifting {
                speed = DVec3::new(l.rand.gaussian(), l.rand.gaussian(), l.rand.gaussian()) * 0.02;
            }
            let at = position
                + DVec3::new(
                    f64::from(l.rand.float() * width * 2.) - f64::from(width),
                    0.5 + f64::from(l.rand.float() * height),
                    f64::from(l.rand.float() * width * 2.) - f64::from(width),
                );
            world.particle(crate::ambient_particles::Spawned::Heart, at, speed);
        }
    }

    /// EntityAnimal.interact: a grown animal that is ready takes wheat, and is in love for
    /// half a minute. Whether it took what is `held`.
    pub(crate) fn feed(&mut self, held: Option<ItemStack>, world: &mut impl Surroundings) -> bool {
        let breeding = world.rules().mobs.breeding;
        let l = self.living_mut();
        if !breeding
            || !l.species.breeds()
            || l.growth.age != 0
            || held.is_none_or(|stack| stack.id != WHEAT)
        {
            return false;
        }
        l.growth.love = 600;
        l.target = None;
        self.hearts(7, true, world);
        true
    }

    /// EntityAnimal.onLivingUpdate after EntityLiving's: it grows, and love runs out. A young
    /// one still grows where the rules no longer have breeding.
    pub(super) fn grow(&mut self, world: &mut impl Surroundings) {
        let breeding = world.rules().mobs.breeding;
        let l = self.living_mut();
        l.growth.age -= l.growth.age.signum();
        if !breeding {
            return;
        }
        if l.growth.love > 0 {
            l.growth.love -= 1;
            if l.growth.love % 10 == 0 {
                self.hearts(1, true, world);
            }
        } else {
            l.growth.courting = 0;
        }
    }

    /// EntityAnimal.attackEntityFrom: it flees, and forgets who it loved or followed.
    pub(super) fn startle(&mut self, world: &impl Surroundings) {
        let mobs = &world.rules().mobs;
        let l = self.living_mut();
        if mobs.animals_flee && (l.species.breeds() || l.species == Species::Wolf) {
            l.growth.flee = 60;
            l.target = None;
        }
        if mobs.breeding && l.species.breeds() {
            l.target = None;
            l.growth.love = 0;
        }
    }

    /// EntityAnimal.findPlayerToAttack, which finds nobody to attack: one in love, another in
    /// love; a grown one, the player with wheat in the hand; a parent, a young one. The box
    /// they are looked for in reaches 8 blocks the one way only, as Java's does.
    pub(super) fn find_company(&self, world: &mut impl Surroundings) -> Option<Target> {
        let l = self.living()?;
        if !world.rules().mobs.breeding || !l.species.breeds() || l.growth.flee > 0 {
            return None;
        }
        let area = self.mob_bounds().expand(DVec3::splat(8.));
        if l.growth.love <= 0 && l.growth.age == 0 {
            let near = world.body(Target::Player)?.bounds.intersects(area);
            let wheat = world.held().is_some_and(|stack| stack.id == WHEAT);
            return (near && wheat).then_some(Target::Player);
        }
        if l.growth.love <= 0 && l.growth.age < 0 {
            return None;
        }
        let in_love = l.growth.love > 0;
        let id = l.id;
        let wanted = |other: &Living| match in_love {
            true => other.growth.love > 0,
            false => other.growth.age < 0,
        };
        world
            .mobs_in(area, l.species)
            .into_iter()
            .find(|&other| {
                other != id
                    && world
                        .mob_mut(other)
                        .and_then(|mob| mob.living())
                        .is_some_and(wanted)
            })
            .map(Target::Entity)
    }

    /// EntityAnimal.attackEntity, on the company it keeps, in sight and `distance` away: it
    /// stops by a player with wheat, a parent by its young, and two in love that have stood
    /// together for 60 ticks have a young one.
    pub(super) fn keep_company(
        &mut self,
        target: Target,
        body: &Body,
        distance: f32,
        world: &mut impl Surroundings,
    ) {
        let position = self.position;
        let other = match target {
            Target::Player => {
                if distance < 3. {
                    self.yaw = heading(body.position.z - position.z, body.position.x - position.x);
                    self.living_mut().has_attacked = true;
                }
                if world.held().is_none_or(|stack| stack.id != WHEAT) {
                    self.living_mut().target = None;
                }
                return;
            }
            Target::Entity(other) => other,
        };
        let l = self.living_mut();
        let Some(mate) = world.mob_mut(other).map(|mob| mob.living_mut()) else {
            return;
        };
        if l.growth.age > 0 && mate.growth.age < 0 {
            if distance < 2.5 {
                l.has_attacked = true;
            }
            return;
        }
        if l.growth.love <= 0 || mate.growth.love <= 0 {
            l.growth.courting = 0;
            return;
        }
        let me = Target::Entity(l.id);
        let theirs = *mate.target.get_or_insert(me);
        if theirs != me || distance >= 3.5 {
            l.growth.courting = 0;
            return;
        }
        mate.growth.love += 1;
        l.growth.love += 1;
        l.growth.courting += 1;
        let courting = l.growth.courting;
        if courting % 4 == 0 {
            self.hearts(1, false, world);
        }
        if courting == 60 {
            self.breed(other, world);
        }
    }

    /// EntityAnimal.func_40144_b: a young one where this one stands, and five minutes till
    /// either parent can breed again. A lamb has the fleece of one of the two.
    fn breed(&mut self, mate: i32, world: &mut impl Surroundings) {
        let species = self.living().expect("a mob").species;
        let seed = world.seed();
        let mut child = new_mob(species, self.position, seed, world);
        let l = self.living_mut();
        let Some(other) = world.mob_mut(mate).map(|mob| mob.living_mut()) else {
            return;
        };
        if species == Species::Sheep {
            let fleece = if l.rand.boolean() {
                l.flags
            } else {
                other.flags
            };
            child.living_mut().flags = fleece & 15;
        }
        for parent in [&mut *l, other] {
            parent.growth.age = 6000;
            parent.growth.love = 0;
            parent.growth.courting = 0;
            parent.target = None;
        }
        (child.yaw, child.pitch) = (self.yaw, self.pitch);
        let young = child.living_mut();
        young.growth.age = -24000;
        (young.previous_yaw, young.previous_pitch) = (self.yaw, self.pitch);
        self.hearts(7, true, world);
        world.spawn(child);
    }
}
