//! What Release 1.0's potion effects do to the fog (EntityRenderer.setupFog and
//! updateFogColor).
use crate::gameplay::effects::{Effect, Effects};

/// How far the player can see, by the effects on them.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Sight {
    /// The ticks blindness has left.
    blind: Option<i32>,
    /// Water Breathing, which thins the fog under water by half.
    clear_water: bool,
}

impl Sight {
    pub fn of(effects: &Effects) -> Self {
        Self {
            blind: effects.left(Effect::Blindness),
            clear_water: effects.has(Effect::WaterBreathing),
        }
    }

    /// Where the fog of the blind is whole, with the land's own at `far`, and the share of
    /// its light the fog's colour keeps for eyes at the height `y`.
    pub(super) fn blind(self, far: f32, y: f32) -> Option<(f32, f32)> {
        let left = self.blind?;
        let clear = (1. - left as f32 / 20.).max(0.);
        let light = ((y / 32.).max(1.) * clear).min(1.);
        Some((5. + (far - 5.) * clear, light * light))
    }

    /// The thickness of a liquid's fog, or 1 for the land's.
    pub(super) fn thickness(self, own: f32) -> f32 {
        if self.clear_water && own == 0.1 {
            0.05
        } else {
            own
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn late_blindness_closes_the_fog_and_lets_go_in_a_second() {
        let of = |effect, left| {
            let mut effects = Effects::default();
            effects.add(effect, left, 0);
            Sight::of(&effects)
        };
        assert_eq!(Sight::default().blind(128., 70.), None);
        assert_eq!(of(Effect::Blindness, 200).blind(128., 70.), Some((5., 0.)));
        assert_eq!(
            of(Effect::Blindness, 10).blind(105., 32.),
            Some((55., 0.25))
        );
        let water = of(Effect::WaterBreathing, 200);
        assert_eq!((water.thickness(0.1), water.thickness(1.)), (0.05, 1.));
        assert_eq!(Sight::default().thickness(0.1), 0.1);
    }
}
