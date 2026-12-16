//! How much rain there is about, near and as far as can be seen, where it does not fall
//! everywhere: a mod's weather has it under some clouds and not others. Rain that can be
//! seen is heard, if only just, and rain that cannot is not: what a ring of land adds falls off with how far it is, and
//! duller, for the air takes the highs first.
use crate::acoustics::BANDS;
use glam::DVec3;

/// Places looked at close by, and how far off the furthest of them is.
const NEAR: usize = 32;
const BESIDE: f64 = 12.;
/// Rings further out, as far as rain is ever drawn, and the places looked at in each.
const RINGS: [f64; 4] = [16., 22., 30., 39.];
const AROUND: usize = 16;
const PLACES: usize = NEAR + RINGS.len() * AROUND;
/// Places looked at again each frame: all of them in under half a second.
const A_FRAME: usize = 4;

/// Where it rains around the listener, as last looked at.
pub struct FarRain {
    wet: [bool; PLACES],
    next: usize,
    /// Loudness of it, by band, eased so that a place turning wet is no step; rain all
    /// around is 1.
    heard: [f32; BANDS],
    near: f32,
}

impl Default for FarRain {
    fn default() -> Self {
        Self {
            wet: [false; PLACES],
            next: 0,
            heard: [0.; BANDS],
            near: 0.,
        }
    }
}

impl FarRain {
    /// Looks at some of the places around `listener`, as far as `sight` blocks off; `wet`
    /// says whether rain falls on a column.
    pub fn advance(
        &mut self,
        listener: DVec3,
        sight: f64,
        seconds: f32,
        wet: impl Fn(i32, i32) -> bool,
    ) {
        for _ in 0..A_FRAME {
            let index = self.next;
            self.next = (index + 1) % PLACES;
            let (away, turn) = if index < NEAR {
                // A spiral that covers the disc evenly.
                let away = BESIDE * ((index as f64 + 0.5) / NEAR as f64).sqrt();
                (away, index as f64 * 2.399_963)
            } else {
                let (ring, place) = ((index - NEAR) / AROUND, (index - NEAR) % AROUND);
                // Each ring's places lie between those of the last.
                let turn = (place as f64 + 0.5 * (ring % 2) as f64) / AROUND as f64;
                (RINGS[ring], turn * std::f64::consts::TAU)
            };
            let (sin, cos) = turn.sin_cos();
            self.wet[index] = away <= sight
                && wet(
                    (listener.x + away * cos).floor() as i32,
                    (listener.z + away * sin).floor() as i32,
                );
        }
        let share = |places: &[bool]| {
            places.iter().filter(|wet| **wet).count() as f32 / places.len() as f32
        };
        let near = share(&self.wet[..NEAR]);
        let mut energy = [near; BANDS];
        for (ring, places) in RINGS.iter().zip(self.wet[NEAR..].chunks_exact(AROUND)) {
            let away = *ring as f32;
            // As much land lies in each ring for how far it is; a hill and a wood in
            // between, and the game's short hearing, take the rest.
            let part = share(places) * 0.15 / (1. + (away / 16.).powi(2));
            for (energy, dulled) in energy.iter_mut().zip([0., 1. / 150., 1. / 30.]) {
                *energy += part * (-away * dulled).exp();
            }
        }
        let ease = 1. - (-seconds.max(0.) / 0.5).exp();
        self.near += (near - self.near) * ease;
        for (heard, energy) in self.heard.iter_mut().zip(energy) {
            *heard += (energy.sqrt().min(1.) - *heard) * ease;
            // All the way to silence once there is none.
            if energy == 0. && *heard < 1e-3 {
                *heard = 0.;
            }
        }
    }

    pub fn heard(&self) -> [f32; BANDS] {
        self.heard
    }

    /// The share of the ground close by that is rained on.
    pub fn near(&self) -> f32 {
        self.near
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Rain from `from` blocks east on, heard from the origin once it has been looked at.
    fn front(from: f64, sight: f64) -> [f32; BANDS] {
        let mut rain = FarRain::default();
        for _ in 0..600 {
            rain.advance(DVec3::ZERO, sight, 1. / 60., |x, _| f64::from(x) >= from);
        }
        rain.heard()
    }

    #[test]
    fn rain_in_sight_is_heard_if_only_just() {
        let distances = [-1000., 0., 13., 20., 28., 36.];
        let heard = distances.map(|from| front(from, 40.));
        assert!(heard[0].iter().all(|band| *band > 0.99), "{heard:?}");
        // Fainter the further off, and duller, but there as long as it can be seen.
        for pair in heard.windows(2) {
            assert!(pair[0][1] > pair[1][1], "{heard:?}");
        }
        for far in &heard[2..] {
            assert!(far[0] > 0.01 && far[0] < 0.4, "{heard:?}");
            assert!(far[0] > far[1] && far[1] > far[2], "{heard:?}");
        }
        // Not what is out of sight, nor where there is none.
        assert_eq!(front(41., 40.), [0.; BANDS]);
        assert_eq!(front(25., 20.), [0.; BANDS]);
        assert_eq!(front(f64::INFINITY, 40.), [0.; BANDS]);
    }

    #[test]
    fn walking_into_rain_is_no_step() {
        let mut rain = FarRain::default();
        let mut before: Option<f32> = None;
        // From well out of sight into the thick of it, at a run.
        for frame in 0..1800 {
            let x = -100. + f64::from(frame) / 60. * 5.6;
            rain.advance(DVec3::new(x, 64., 0.), 40., 1. / 60., |x, _| x >= 0);
            let now = rain.heard()[1];
            if frame > 120 {
                assert!(before.is_none_or(|before| (now - before).abs() < 0.02));
            }
            before = Some(now);
        }
        assert!(before.unwrap() > 0.99);
    }
}
