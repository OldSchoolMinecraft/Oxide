//! The happy ghast a patted mini ghast is (`pet::ghast`), drawn where and as large as the
//! mini ghast it was: a ghast's body with release 1.21.6's HappyGhastModel's short tentacles
//! under it (`pet::ghast::TENTACLES`), each swaying as a ghast's does, in the ghast's own
//! texture with the happy face painted on it.

use super::*;
use crate::emote::model::layers;

/// Draws a happy ghast in the builder's frame, which the mini ghast's size is already part
/// of. `None` before the ghast's texture has been read, and when the happy one has no layer
/// to be drawn from this frame: the ghast is then drawn as it was.
pub(super) fn happy(b: &mut Builder<'_>, entity: &Entity, now: Instant) -> Option<()> {
    let texture = crate::pet::ghast::texture()?;
    let layer = layers::layer(&texture)?;
    b.material = Material::Wide(layer);
    // ModelGhast's body, and its places for the tentacles: three rows of three, the middle
    // row half a place over.
    b.add(Part::java(
        [0., 8., 0.],
        [-8., -8., -8.],
        [16., 16., 16.],
        [0, 0],
    ));
    let age = now.saturating_duration_since(entity.created).as_secs_f32() * 20.;
    for (i, length) in crate::pet::ghast::TENTACLES.into_iter().enumerate() {
        b.add(
            Part::java(
                [
                    ((i % 3) as f32 - (i / 3 % 2) as f32 * 0.5 - 0.75) * 5.,
                    15.,
                    (i / 3) as f32 * 5. - 5.,
                ],
                [-1., 0., -1.],
                [2., length, 2.],
                [0, 0],
            )
            .java_rotate(0.4 + animation_sin(age * 0.3 + i as f32) * 0.2, 0., 0.),
        );
    }
    Some(())
}
