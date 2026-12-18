//! Camera-facing Beta player labels: 64 blocks, 32 while sneaking, no own label. With F3's
//! debug screen up, every mob wears its entity ID the same way. A player a Hydra server
//! says is on the Oxide client has an omega before their name, and a microphone in its place
//! while they are heard on voice chat.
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
                    (false, None),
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
            &plate_text(name, entity.talking),
            pos,
            (right, up, forward),
            (sneak, Mark::of(entity.oxide_client, entity.talking)),
            1.,
            widths,
        );
    }
    (ghost, visible)
}

/// A nameplate's text: the name, green while the player's voice is heard. The mark before it
/// is not part of it ([`Mark`]).
pub fn plate_text(name: &str, talking: bool) -> std::borrow::Cow<'_, str> {
    if talking {
        format!("\u{a7}a{name}").into()
    } else {
        name.into()
    }
}

/// The vertices of the mark before a name carry this in `tile`, which a plain colour does not
/// use: they are drawn with the name's letters and write depth as those do, not with its
/// background.
pub const MARK_TILE: u32 = 1;

/// How far a marked name starts after its mark: the mark's seven pixels and one, and a space,
/// as if both were typed in Beta's font.
const MARK_ADVANCE: f32 = 12.;

/// The omega, as chat draws it too.
use crate::hud::OMEGA;

/// A microphone as wide as the omega, in rectangles of whole pixels (x, y, width, height): the
/// capsule, the cradle about it, and the stem on its foot. Drawn so for the omega's reason: no
/// font need have it.
const MICROPHONE: [[f32; 4]; 8] = [
    [2., 0., 3., 4.],
    [0., 2., 1., 2.],
    [6., 2., 1., 2.],
    [1., 4., 1., 1.],
    [5., 4., 1., 1.],
    [2., 5., 3., 1.],
    [3., 6., 1., 1.],
    [2., 7., 3., 1.],
];

/// What stands before a player's name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mark {
    /// They are on the Oxide client.
    Oxide,
    /// They are being heard on voice chat.
    Talking,
}

impl Mark {
    /// Only Oxide players are heard, so the microphone can take the omega's place.
    fn of(oxide: bool, talking: bool) -> Option<Self> {
        if talking {
            Some(Self::Talking)
        } else {
            oxide.then_some(Self::Oxide)
        }
    }

    /// Its rectangles and its colour, which is that of the name beside it.
    fn shape(self) -> (&'static [[f32; 4]], [f32; 3]) {
        match self {
            Self::Oxide => (&OMEGA, [1.; 3]),
            Self::Talking => (&MICROPHONE, [85. / 255., 1., 85. / 255.]),
        }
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
                (false, None),
                PET_SIZE,
                widths,
            );
        }
    }
    (ghost, visible)
}

/// One label facing the camera at `pos`, `size` times a player's: its faint pass, seen through
/// walls, and its plain one.
/// A sneaking player's has only a faint one that walls hide. `mark` stands before the name.
fn label(
    (ghost, visible): (&mut Mesh, &mut Mesh),
    name: &str,
    pos: Vec3,
    (right, up, forward): (Vec3, Vec3, Vec3),
    (sneak, mark): (bool, Option<Mark>),
    size: f32,
    widths: &[u8; 256],
) {
    {
        let mut b = crate::hud::Builder {
            mesh: Mesh::default(),
            scale: 1.,
            glyph_widths: widths,
        };
        let lead = if mark.is_some() { MARK_ADVANCE } else { 0. };
        let width = lead + b.width(name);
        b.alpha([-width / 2. - 1., -1., width + 2., 9.], [0.; 3], 0.25);
        let background = b.mesh.vertices.len();
        if let Some(mark) = mark {
            // On whole pixels, as the letters are.
            let left = (-width / 2.).floor();
            let (shape, color) = mark.shape();
            for &[x, y, w, h] in shape {
                b.alpha([left + x, y, w, h], color, 1.);
            }
        }
        b.text_plain(name, -width / 2. + lead, 0., [1.; 3]);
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
                // The mark is plain colour; the letters are the font's.
                if v.mode == 12. {
                    v.tile = MARK_TILE;
                } else {
                    v.mode = 13.;
                }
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
