//! Release 1.0's boss bar (GuiIngame.func_41039_c): the ender dragon's health over the top of
//! the screen, for as long as it is near enough to be drawn.

use crate::{entities::Entities, hud::Builder};
use glam::DVec3;

/// BossStatus: how much of its health the dragon in sight has, from 0 to 1. The last one that
/// would be drawn, as there `RenderDragon` leaves it.
pub fn health(entities: &Entities, eye: DVec3) -> Option<f32> {
    // Entity.isInRangeToRenderDist for a box of 16 by 8 by 16.
    const RANGE: f64 = (16. + 8. + 16.) / 3. * 64.;
    (entities.tracked.values())
        .filter(|entity| entity.current_position().distance_squared(eye) < RANGE * RANGE)
        .filter_map(|entity| entity.mob_animation.dragon_look())
        .last()
        .map(|look| look.health as f32 / crate::world_end::HEALTH as f32)
}

/// Draws the bar across a screen `width` GUI pixels wide. `icons` says that `gui/icons.png` has
/// the bar in it, which Beta's own does not: without it, it is of plain colour.
pub(crate) fn draw(b: &mut Builder<'_>, width: f32, health: f32, icons: bool) {
    let (left, top) = ((width / 2.).floor() - 91., 12.);
    let filled = (health.clamp(0., 1.) * 183.) as i32 as f32;
    if icons {
        b.sprite([left, top, 182., 5.], [0., 74., 182., 5.], 5.);
        if filled > 0. {
            b.sprite([left, top, filled, 5.], [0., 79., filled, 5.], 5.);
        }
    } else {
        b.solid([left, top, 182., 5.], [0.16, 0., 0.16]);
        b.solid([left, top, filled.min(182.), 5.], [0.9, 0., 0.75]);
    }
    b.center("Boss health", width / 2., top - 10., [1., 0., 1.]);
}

/// Whether an icons sheet has the bar's two rows.
pub fn has_icons(icons: &image::RgbaImage) -> bool {
    let scale = icons.width() / 256;
    scale > 0
        && icons.height() >= 84 * scale
        && [76, 81].iter().all(|y| icons.get_pixel(90 * scale, y * scale)[3] > 25)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn late_boss_bar_is_as_long_as_the_dragon_is_well() {
        let widths = [6; 256];
        let drawn = |health: f32, icons: bool| {
            let mut b = Builder {
                mesh: Default::default(),
                scale: 1.,
                glyph_widths: &widths,
            };
            draw(&mut b, 427., health, icons);
            b.mesh
        };
        // The empty bar, then the full one over it as far as it goes.
        let half = drawn(0.5, true);
        let x: Vec<f32> = half.vertices[..8].iter().map(|v| v.position[0]).collect();
        assert_eq!((x[0], x[1], x[4], x[5]), (122., 304., 122., 213.));
        assert!((half.vertices[6].uv[1] - 79. / 256.).abs() < 1e-6);
        assert_eq!(drawn(0., true).vertices.len() + 4, half.vertices.len());
        assert_eq!(drawn(1., false).vertices[5].position[0], 304.);
    }
}
