//! What is seen of an item in use, by Release 1.0: the sword held up, food brought to the
//! mouth and the bow drawn, in the player's own hand (ItemRenderer.renderItemInFirstPerson)
//! and on their body (RenderPlayer, ModelBiped), and how far the view widens or narrows with
//! a sprint and a drawn bow (EntityPlayerSP.getFOVMultiplier). A world whose rules have none
//! of these never has an item in use, and is drawn as Beta 1.7.3 draws it.
use crate::{
    assets::late_textures::ITEM_PAGE,
    entities::{animation_cos, animation_sin},
    inventory::ItemStack,
    world_save::{ItemUse, UseAction},
};
use glam::{Mat4, Vec3};
use std::f32::consts::{FRAC_PI_2, PI};

const BOW: u16 = 261;

/// ItemFood, ItemPotion and ItemBucketMilk.getMaxItemUseDuration.
const MOUTHFUL: f32 = 32.;

fn shift(x: f32, y: f32, z: f32) -> Mat4 {
    Mat4::from_translation(Vec3::new(x, y, z))
}
fn turn_x(degrees: f32) -> Mat4 {
    Mat4::from_rotation_x(degrees.to_radians())
}
fn turn_y(degrees: f32) -> Mat4 {
    Mat4::from_rotation_y(degrees.to_radians())
}
fn turn_z(degrees: f32) -> Mat4 {
    Mat4::from_rotation_z(degrees.to_radians())
}

/// The item in use at a frame `partial` of the way from one tick to the next.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shown {
    pub item: ItemUse,
    pub partial: f32,
}

impl Shown {
    /// The ticks of use at this frame, drawn between the last two as all else is. A use begun
    /// since the last tick has not moved yet.
    fn elapsed(self) -> f32 {
        (self.item.ticks as f32 + self.partial - 1.).max(0.)
    }

    /// What takes the swing's place before the hand is put where it belongs: food and drink
    /// come to the mouth and shake there while they are chewed.
    pub fn at_mouth(self) -> Mat4 {
        if !matches!(self.item.action, UseAction::Eat | UseAction::Drink) {
            return Mat4::IDENTITY;
        }
        let left = MOUTHFUL - self.elapsed();
        let done = 1. - left / MOUTHFUL;
        let mut away = 1. - done;
        for _ in 0..3 {
            away = away * away * away;
        }
        let near = 1. - away;
        let chew = if done > 0.2 {
            (animation_cos(left / 4. * PI) * 0.1).abs()
        } else {
            0.
        };
        shift(0., chew, 0.)
            * shift(near * 0.6, -near * 0.5, 0.)
            * turn_y(near * 90.)
            * turn_x(near * 10.)
            * turn_z(near * 30.)
    }

    /// How the hand turns what it holds: a sword across the view, a bow drawn back, shaking
    /// the more the further.
    pub fn in_hand(self) -> Mat4 {
        match self.item.action {
            UseAction::Block => shift(-0.5, 0.2, 0.) * turn_y(30.) * turn_x(-80.) * turn_y(60.),
            UseAction::Bow => {
                let ticks = self.elapsed();
                let mut pull = ticks / 20.;
                pull = ((pull * pull + pull * 2.) / 3.).min(1.);
                let shake = if pull > 0.1 {
                    animation_sin((ticks - 0.1) * 1.3) * 0.01 * (pull - 0.1)
                } else {
                    0.
                };
                turn_z(-18.)
                    * turn_y(-12.)
                    * turn_x(-8.)
                    * shift(-0.9, 0.2, 0.)
                    * shift(0., shake, 0.)
                    * shift(0., 0., pull * 0.1)
                    * turn_z(-335.)
                    * turn_y(-50.)
                    * shift(0., 0.5, 0.)
                    * Mat4::from_scale(Vec3::new(1., 1., 1. + pull * 0.2))
                    * shift(0., -0.5, 0.)
                    * turn_y(50.)
                    * turn_z(335.)
            }
            UseAction::Eat | UseAction::Drink => Mat4::IDENTITY,
        }
    }

    /// EntityPlayer.getItemIcon: the terrain atlas's tile of a bow being drawn, one of three.
    pub fn picture(self, stack: ItemStack) -> Option<u32> {
        if self.item.action != UseAction::Bow || stack.id != self.item.id || stack.id != BOW {
            return None;
        }
        let tile = match self.item.ticks {
            18.. => 133,
            14.. => 117,
            1.. => 101,
            _ => return None,
        };
        Some(u32::from(ITEM_PAGE + tile))
    }
}

/// How a player's body holds what it holds: nothing out of the ordinary by default.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Held {
    pub using: Option<Shown>,
    /// The world's bows are drawn: RenderPlayer holds one upright, drawn or not, where Beta
    /// 1.7.3's holds it flat as it does a stick of wheat.
    pub upright_bow: bool,
}

impl Held {
    fn doing(self, action: UseAction) -> bool {
        self.using.is_some_and(|using| using.item.action == action)
    }

    /// ModelBiped.heldItemRight: how far the arm is brought up by what it holds.
    pub fn raised(self) -> f32 {
        if self.doing(UseAction::Block) { 3. } else { 1. }
    }

    /// ModelBiped.aimedBow: both arms out along the look (`[pitch, yaw]`), right then left.
    /// The sway of standing still is added after, as it is there.
    pub fn aim(self, [pitch, yaw]: [f32; 2], arms: &mut [[f32; 3]; 2]) {
        if self.doing(UseAction::Bow) {
            *arms = [-0.1, 0.5].map(|out| [pitch - FRAC_PI_2, yaw + out, 0.]);
        }
    }

    /// RenderPlayer's turn of a raised sword in the hand, before the handle is put there.
    pub fn blocking(self) -> Mat4 {
        if self.doing(UseAction::Block) {
            shift(0.05, 0., -0.1) * turn_y(-50.) * turn_x(-10.) * turn_z(-60.)
        } else {
            Mat4::IDENTITY
        }
    }

    /// RenderPlayer's place for a bow, from the hand.
    pub fn bow(self, stack: ItemStack) -> Option<Mat4> {
        (self.upright_bow && stack.id == BOW).then(|| {
            shift(0., 0.125, 0.3125)
                * turn_y(-20.)
                * Mat4::from_scale(Vec3::new(0.625, -0.625, 0.625))
                * turn_x(-100.)
                * turn_y(45.)
        })
    }

    /// The tile a bow being drawn is shown with.
    pub fn picture(self, stack: ItemStack) -> Option<u32> {
        self.using?.picture(stack)
    }
}

/// EntityPlayerSP.getFOVMultiplier: wider in a sprint, by half of what it adds to the speed,
/// and narrower the further a bow is drawn (`drawn`, in ticks).
pub fn view_width(sprinting: bool, drawn: Option<i32>) -> f32 {
    let speed = if sprinting { 1.3 } else { 1. };
    let mut width = (speed + 1.) / 2.;
    if let Some(ticks) = drawn {
        let mut pull = ticks as f32 / 20.;
        pull = if pull > 1. { 1. } else { pull * pull };
        width *= 1. - pull * 0.15;
    }
    width
}

/// EntityRenderer.updateFovModifierHand: the view goes half of the way there each tick.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ViewWidth {
    previous: f32,
    current: f32,
    since_tick: f64,
}

impl Default for ViewWidth {
    fn default() -> Self {
        Self {
            previous: 1.,
            current: 1.,
            since_tick: 0.,
        }
    }
}

impl ViewWidth {
    pub fn advance(&mut self, seconds: f64, wanted: f32) {
        self.since_tick += seconds.clamp(0., 0.25);
        while self.since_tick >= 0.05 {
            self.since_tick -= 0.05;
            self.previous = self.current;
            self.current += (wanted - self.current) * 0.5;
            // Halving never quite arrives: a view at rest is the player's own to the bit.
            if (wanted - self.current).abs() < 1e-5 {
                self.current = wanted;
            }
        }
    }

    pub fn now(&self) -> f32 {
        self.previous + (self.current - self.previous) * (self.since_tick / 0.05) as f32
    }
}

/// What the mouse's buttons do on a frame, by Minecraft.runTick.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Buttons {
    pub attack: bool,
    pub use_item: bool,
    /// The item in use is let go of.
    pub stopped: bool,
}

/// While an item is in use no click is made, and the use ends when the button is let go. A
/// button held on a block goes on breaking it all the same (sendClickBlockToController).
/// `allowed` is false behind a screen, where the letting go is not looked for either: what is
/// eaten behind an inventory is eaten, and a bow drawn behind one is still drawn.
pub fn buttons(
    allowed: bool,
    attack: bool,
    use_held: bool,
    using: bool,
    on_block: bool,
) -> Buttons {
    Buttons {
        attack: allowed && attack && (!using || on_block),
        use_item: allowed && use_held && !using,
        stopped: allowed && using && !use_held,
    }
}

#[cfg(test)]
mod tests;
