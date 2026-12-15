//! Camera-facing Beta player labels: 64 blocks, 32 while sneaking, no own label. With F3's
//! debug screen up, every mob wears its entity ID the same way. A player a Hydra server says
//! plays on Oxide wears the Ohm sign after their name.
use crate::{
    entities::{Entities, Kind},
    mesh::Mesh,
};
use glam::{DVec3, Mat4, Vec3, Vec4};
use web_time::Instant;
pub fn build(
    entities: &Entities,
    now: Instant,
    origin: DVec3,
    forward: Vec3,
    widths: &[u8; 256],
    debug: bool,
) -> (Mesh, Mesh) {
    let mut ghost = Mesh::default();
    let mut visible = Mesh::default();
    let right = forward.cross(Vec3::Y).normalize_or_zero();
    let up = right.cross(forward).normalize_or_zero();
    for (id, entity) in &entities.tracked {
        if entity.dying() {
            continue;
        }
        // RenderLiving.passSpecialRender: with the debug screen up, a mob's entity ID 2.3
        // over its feet, out to 64 blocks. RenderPlayer's own keeps a player's name.
        if debug && matches!(entity.kind, Kind::Mob(_)) && *id != crate::pet::ID {
            let position = entity.transform(now).0;
            if position.distance_squared(origin) <= 64. * 64. {
                label(
                    (&mut ghost, &mut visible),
                    &id.to_string(),
                    (position - origin).as_vec3() + Vec3::Y * 2.3,
                    (right, up, forward),
                    false,
                    1.,
                    widths,
                );
            }
            continue;
        }
        let Kind::Player(name) = &entity.kind else {
            continue;
        };
        if entity.byte(0) & 0x20 != 0 || name.is_empty() {
            continue;
        }
        let sneak = entity.byte(0) & 2 != 0;
        let position = entity.transform(now).0;
        let distance = if sneak { 32. } else { 64. };
        if position.distance_squared(origin) >= distance * distance {
            continue;
        }
        let pos = (position - origin).as_vec3()
            + Vec3::Y
                * if entity.sleeping.is_some() {
                    0.6
                } else if sneak {
                    2.3 - 0.125
                } else {
                    2.3
                };
        label(
            (&mut ghost, &mut visible),
            &plate_text(name, entity.oxide, entity.talking),
            pos,
            (right, up, forward),
            sneak,
            1.,
            widths,
        );
    }
    (ghost, visible)
}

/// The sign after the name of a player who plays on Oxide.
pub const OXIDE_MARK: char = 'Ω';

/// A player's name as their nameplate reads: with [`OXIDE_MARK`] after it when a Hydra server
/// says they play on Oxide (`Entity::oxide`).
pub fn shown_name(name: &str, oxide: bool) -> std::borrow::Cow<'_, str> {
    if oxide {
        format!("{name} {OXIDE_MARK}").into()
    } else {
        name.into()
    }
}

/// The sign before the name of a player being heard on voice chat.
pub const TALKING_MARK: char = '\u{266a}';

/// A nameplate's text: the name as [`shown_name`] has it, green behind [`TALKING_MARK`] while
/// the player's voice is heard (green even where a font lacks the mark).
pub fn plate_text(name: &str, oxide: bool, talking: bool) -> std::borrow::Cow<'_, str> {
    let shown = shown_name(name, oxide);
    if talking {
        format!("\u{a7}a{TALKING_MARK} {shown}").into()
    } else {
        shown
    }
}

/// A pet's name is drawn this much the size of a player's.
const PET_SIZE: f32 = 0.75;

/// A pet's name over it (`pet`), drawn as a player's is: `text` may color itself with section
/// signs, and `lift` is how far over the pet's feet it floats. Nothing for an empty name.
pub fn pet(
    entities: &Entities,
    text: &str,
    lift: f32,
    now: Instant,
    origin: DVec3,
    forward: Vec3,
    widths: &[u8; 256],
) -> (Mesh, Mesh) {
    let mut ghost = Mesh::default();
    let mut visible = Mesh::default();
    let right = forward.cross(Vec3::Y).normalize_or_zero();
    let up = right.cross(forward).normalize_or_zero();
    if let Some(entity) = entities.tracked.get(&crate::pet::ID)
        && !text.is_empty()
    {
        let position = entity.transform(now).0;
        if position.distance_squared(origin) < 64. * 64. {
            label(
                (&mut ghost, &mut visible),
                text,
                (position - origin).as_vec3() + Vec3::Y * lift,
                (right, up, forward),
                false,
                PET_SIZE,
                widths,
            );
        }
    }
    (ghost, visible)
}

/// One label facing the camera at `pos`, `size` times a player's: its faint pass, seen through
/// walls, and its plain one.
/// A sneaking player's has only a faint one that walls hide.
fn label(
    (ghost, visible): (&mut Mesh, &mut Mesh),
    name: &str,
    pos: Vec3,
    (right, up, forward): (Vec3, Vec3, Vec3),
    sneak: bool,
    size: f32,
    widths: &[u8; 256],
) {
    {
        let mut b = crate::hud::Builder {
            mesh: Mesh::default(),
            scale: 1.,
            glyph_widths: widths,
        };
        let width = b.width(name);
        b.alpha([-width / 2. - 1., -1., width + 2., 9.], [0.; 3], 0.25);
        let background = b.mesh.vertices.len();
        b.text_plain(name, -width / 2., 0., [1.; 3]);
        let scale = 1.6 / 60. * size;
        let frame = Mat4::from_cols(
            (right * scale).extend(0.),
            (-up * scale).extend(0.),
            (-forward * scale).extend(0.),
            Vec4::new(pos.x, pos.y, pos.z, 1.),
        );
        for (i, v) in b.mesh.vertices.iter_mut().enumerate() {
            v.position = frame
                .transform_point3(Vec3::from_array(v.position))
                .to_array();
            if i >= background {
                v.mode = 13.;
                // RenderPlayer.renderName: colour 0x20FFFFFF, an eighth of full alpha.
                v.shade = if sneak { 0.125 } else { 1. };
            }
        }
        if !sneak {
            let mut faint = b.mesh.clone();
            for v in &mut faint.vertices[background..] {
                v.shade = 0.125;
            }
            ghost.append(faint);
            // The background is drawn once, in the faint pass.
            visible.append(Mesh {
                vertices: b.mesh.vertices,
                indices: b.mesh.indices.into_iter().skip(6).collect(),
            });
        } else {
            visible.append(b.mesh);
        }
    }
}

#[cfg(test)]
mod tests;
