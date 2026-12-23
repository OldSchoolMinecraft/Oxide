//! What using an item does in the world while it goes on: the crumbs, the sounds and the end of
//! eating and drinking, by Release 1.0.
use super::*;
use crate::{
    ambient_particles::Spawned,
    sound_rules::Sound,
    world_save::{ItemUse, UseAction},
};

/// Item.bucketMilk.
pub(super) const MILK: u16 = 335;

/// Vec3D.rotateAroundX and rotateAroundY by the player's look, in that order.
fn along_look(v: DVec3, yaw: f32, pitch: f32) -> DVec3 {
    let pi = std::f32::consts::PI;
    let (a, b) = (-pitch * pi / 180., -yaw * pi / 180.);
    let (cos, sin) = (f64::from(java_cos(a)), f64::from(java_sin(a)));
    let v = DVec3::new(v.x, v.y * cos + v.z * sin, v.z * cos - v.y * sin);
    let (cos, sin) = (f64::from(java_cos(b)), f64::from(java_sin(b)));
    DVec3::new(v.x * cos + v.z * sin, v.y, v.z * cos - v.x * sin)
}

impl LocalWorld {
    /// EntityPlayer.func_35201_a: a mouthful of what is `using`: a gulp, or `crumbs` flecks of
    /// the food before the mouth and a bite. Beta 1.8 asks for "mob.eat", which it has no
    /// recording of; Release 1.0's "random.eat" is what is heard here. Beta 1.7.3's own
    /// sounds have none of them, and then nothing plays.
    pub(super) fn chew(&mut self, using: ItemUse, crumbs: usize) {
        let feet = self.player.feet;
        if using.action == UseAction::Drink {
            let pitch = self.random.float() * 0.1 + 0.9;
            self.sound(Sound::new("random.drink", 0.5, pitch, feet));
            return;
        }
        let (yaw, pitch) = (self.player.yaw, self.player.pitch);
        let mouth = self.eyes() + DVec3::Y * f64::from(0.12_f32);
        for _ in 0..crumbs {
            let r = &mut self.player_random;
            let speed = DVec3::new(
                (f64::from(r.float()) - 0.5) * 0.1,
                self.math.double() * 0.1 + 0.1,
                0.,
            );
            let at = DVec3::new(
                (f64::from(r.float()) - 0.5) * 0.3,
                f64::from(-r.float()) * 0.6 - 0.3,
                0.6,
            );
            let speed = along_look(speed, yaw, pitch) + DVec3::Y * 0.05;
            let at = mouth + along_look(at, yaw, pitch);
            self.particle(Spawned::ItemCrack(using.id), at, speed);
        }
        let r = &mut self.player_random;
        let volume = 0.5 + 0.5 * r.int(2) as f32;
        let pitch = (r.float() - r.float()) * 0.2 + 1.;
        self.sound(Sound::new("random.eat", volume, pitch, feet));
    }

    /// ItemFood.onFoodEaten's sound.
    pub(super) fn burp(&mut self) {
        let pitch = self.random.float() * 0.1 + 0.9;
        self.sound(Sound::new("random.burp", 0.5, pitch, self.player.feet));
    }

    /// What is left in `slot` once its drink is drunk (onFoodEaten of ItemBucketMilk). Returns
    /// whether there was a drink.
    pub(super) fn drink(&mut self, slot: &mut Option<ItemStack>) -> bool {
        match slot {
            Some(stack) if stack.id == MILK => {
                self.drink_milk(slot);
                true
            }
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests;
