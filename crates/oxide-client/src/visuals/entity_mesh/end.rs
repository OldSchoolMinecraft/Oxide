//! Release 1.0's dragon and crystals (RenderDragon, ModelEnderCrystal), from the player's own
//! pictures of them. With no jar to have those from the dragon is of a plain sheet, and has no
//! glowing eyes and does not wear away as it dies.

use super::*;
use crate::{
    lighting::{java_cos, java_sin},
    mob_animation::DragonLook,
};
use glam::DVec3;
use std::f32::consts::{PI, TAU};

/// The shader's modes for a sheet that is the whole of a skin's layer: lit, with what is worn
/// away left out, and unlit, the texture going round and round up it.
pub(super) const SHEET: f32 = 57.;
pub(crate) const BARE: f32 = 58.;
/// In an unlit sheet's tile: it is as clear as its picture is.
pub(crate) const CLEAR: u32 = 256;
/// ModelDragon.textureWidth.
const SIDE: f32 = 256.;

/// A sheet's layer for the shader, and how much of it is worn away: RenderDragon draws the
/// "shuffle" picture where its alpha is over the share of the death that is past, and the
/// dragon only where that was drawn.
fn worn(skin: Skin, dying: i32) -> u32 {
    let past = (dying.clamp(0, 200) * 255 / 200) as u32;
    skin as u32 | past << 8 | (Skin::DragonDeath as u32) << 16
}

/// Whether there are pictures of these at all, and not the stand-ins (`assets::preview_skins`).
fn pictured() -> bool {
    crate::assets::late_textures::sheets().is_some()
}

pub(super) fn dragon(b: &mut Builder<'_>, entity: &Entity, now: Instant) {
    let Some((trail, look)) =
        (entity.mob_animation.dragon()).zip(entity.mob_animation.dragon_look())
    else {
        return;
    };
    let partial = entity.partial_tick(now);
    // EntityDragon.func_40160_a holds a dead one still.
    let still = if look.health <= 0 { 0. } else { partial };
    let offsets = |ticks: usize| {
        let (yaw, height) = trail.offsets(ticks, still);
        (yaw, height as f32)
    };
    let pictured = pictured();
    b.material = Material::Sheet {
        tile: worn(Skin::Dragon, if pictured { look.dying } else { 0 }),
        mode: SHEET,
        side: SIDE,
    };
    let (stand, head_frame, jaw) = dragon::model(b, &offsets, trail.beat(partial) * TAU);
    if pictured {
        let lit = b.tint;
        b.tint = [1.; 3];
        b.material = Material::Sheet {
            tile: Skin::DragonEyes as u32,
            mode: BARE,
            side: SIDE,
        };
        dragon::head(b, head_frame, jaw, 0.02);
        b.tint = lit;
    }
    b.root = Some(java_mirror() * stand * java_mirror());
    if look.dying > 0 {
        light(b, (look.dying as f32 + partial) / 200.);
    }
    b.root = None;
    if let Some(crystal) = look.crystal {
        beam(b, entity.transform(now).0, crystal, look, partial);
    }
}

/// RenderDragon.func_40279_a: rays out of a dying dragon, longer and more of them as `past`
/// goes to 1, which is the end, and gone in the last fifth. They go through one another and
/// add up, so the farthest are drawn first.
fn light(b: &mut Builder<'_>, past: f32) {
    let fading = ((past - 0.8) / 0.2).max(0.);
    let mut random = crate::biome::JavaRandom::new(432);
    let place = b.place(&Part::java([0.; 3], [0.; 3], [0.; 3], [0, 0]));
    // In blocks, a block up and two back from the model's middle.
    let mut turn = Mat4::from_scale(Vec3::splat(16.))
        * Mat4::from_translation(Vec3::new(0., -1., -2.));
    let base = b.base;
    let mut triangles: Vec<([Vec3; 3], f32)> = Vec::new();
    let count = (past + past * past) / 2. * 60.;
    let mut ray = 0;
    while (ray as f32) < count {
        for axis in [Vec3::X, Vec3::Y, Vec3::Z, Vec3::X, Vec3::Y] {
            turn *= Mat4::from_axis_angle(axis, (random.float() * 360.).to_radians());
        }
        turn *= Mat4::from_rotation_z((random.float() * 360. + past * 90.).to_radians());
        let long = random.float() * 20. + 5. + fading * 10.;
        let wide = random.float() * 2. + 1. + fading * 2.;
        let at = |x: f32, y: f32, z: f32| base + place(turn.transform_point3(Vec3::new(x, y, z)));
        let tip = at(0., 0., 0.);
        let rim = [
            at(-0.866 * wide, long, -0.5 * wide),
            at(0.866 * wide, long, -0.5 * wide),
            at(0., long, wide),
        ];
        for i in 0..3 {
            let corners = [tip, rim[i], rim[(i + 1) % 3]];
            let normal = (corners[1] - corners[0]).cross(corners[2] - corners[0]);
            // GL_CULL_FACE: only the sides toward the eye, which is where the mesh is about.
            if normal.dot(corners[0]) < 0. {
                let far = corners.iter().map(|c| c.length()).sum();
                triangles.push((corners, far));
            }
        }
        ray += 1;
    }
    triangles.sort_by(|a, b| b.1.total_cmp(&a.1));
    for (corners, _) in triangles {
        let start = b.mesh.vertices.len() as u32;
        for (i, corner) in corners.into_iter().enumerate() {
            let (tint, shade) = if i == 0 {
                ([1.; 3], 1. - fading.min(1.))
            } else {
                ([1., 0., 1.], 0.)
            };
            b.mesh.vertices.push(vertex(corner, [0.; 2], tint, shade, 43., 0));
        }
        b.mesh.indices.extend([start, start + 1, start + 2]);
    }
}

fn vertex(at: Vec3, uv: [f32; 2], tint: [f32; 3], shade: f32, mode: f32, tile: u32) -> Vertex {
    Vertex {
        #[cfg(debug_assertions)]
        prism: Default::default(),
        position_low: [0.; 3],
        position: at.to_array(),
        uv,
        tint,
        shade,
        mode,
        tile,
    }
}

/// EntityEnderCrystal's rise and fall, `t` ticks into its turning.
fn bob(t: f32) -> f32 {
    let wave = java_sin(t * 0.2) / 2. + 0.5;
    (wave * wave + wave) * 0.2
}

/// RenderDragon.func_40281_a: from the dragon to the crystal that heals it, a tube of eight
/// sides that widens and lightens on the way, its picture running along it.
fn beam(
    b: &mut Builder<'_>,
    from: DVec3,
    (crystal, spin): (DVec3, i32),
    look: &DragonLook,
    partial: f32,
) {
    let mut way = (crystal - from).as_vec3();
    way.y += bob(spin as f32 + partial) - 1.;
    let across = way.x.hypot(way.z);
    let length = way.length();
    if length < 0.01 {
        return;
    }
    let turn = Mat4::from_translation(b.base + Vec3::Y * 2.)
        * Mat4::from_rotation_y(-way.z.atan2(way.x) - PI / 2.)
        * Mat4::from_rotation_x(-across.atan2(way.y) - PI / 2.);
    let run = -(look.ticks as f32 + partial) * 0.01;
    // The picture is 16 pixels wide, in a layer as wide as it is high.
    let u = |i: usize| (i % 8) as f32 / 8. * 16. / SIDE;
    let tile = Skin::DragonBeam as u32;
    let start = b.mesh.vertices.len() as u32;
    for i in 0..=8 {
        let angle = (i % 8) as f32 * PI * 2. / 8.;
        let (x, y) = (java_sin(angle) * 0.75, java_cos(angle) * 0.75);
        let at = |scale: f32, z: f32| turn.transform_point3(Vec3::new(x * scale, y * scale, z));
        let dark = vertex(at(0.2, 0.), [u(i), length / 32. + run], [0.; 3], 1., BARE, tile);
        let bright = vertex(at(1., length), [u(i), run], [1.; 3], 1., BARE, tile);
        b.mesh.vertices.extend([dark, bright]);
    }
    for i in 0..8 {
        let at = start + i * 2;
        // Seen from inside as well: RenderDragon does not cull it.
        let (one, two) = ([at, at + 1, at + 2], [at + 2, at + 1, at + 3]);
        b.mesh.indices.extend(one.into_iter().chain(two));
        b.mesh.indices.extend(one.into_iter().chain(two).rev());
    }
}

/// RenderEnderCrystal and ModelEnderCrystal: a slab of stone, and over it a cube that turns in
/// a turning frame in another.
pub(super) fn crystal(b: &mut Builder<'_>, entity: &Entity, now: Instant) {
    let t = entity.spin as f32 + entity.partial_tick(now);
    let turn = Mat4::from_rotation_y((t * 3.).to_radians());
    let tilt = Mat4::from_axis_angle(
        Vec3::new(0.7071, 0., 0.7071).normalize(),
        60_f32.to_radians(),
    );
    let shrink = Mat4::from_scale(Vec3::splat(0.875));
    b.material = Material::Skin(Skin::EnderCrystal);
    b.rotation = Quat::IDENTITY;
    // This model stands upright in the world as its boxes are given, where every other is
    // hung upside down: what turns those over is turned back, on both sides of its frame.
    let mut cuboid = |frame: Mat4, min: [f32; 3], size: [f32; 3], uv: [u8; 2]| {
        b.root = Some(
            Mat4::from_scale(Vec3::new(-1., 1., 1.))
                * frame
                * Mat4::from_scale(Vec3::new(1., -1., 1.)),
        );
        let [x, y, z] = min;
        b.add(Part::new([0.; 3], [x, -y - size[1], z], size, uv));
    };
    let base = Mat4::from_scale(Vec3::splat(2.)) * Mat4::from_translation(Vec3::Y * -8.);
    cuboid(base, [-6., 0., -6.], [12., 4., 12.], [0, 16]);
    let glass = base * turn * Mat4::from_translation(Vec3::Y * (0.8 + bob(t)) * 16.) * tilt;
    cuboid(glass, [-4.; 3], [8.; 3], [0, 0]);
    let inner = glass * shrink * tilt * turn;
    cuboid(inner, [-4.; 3], [8.; 3], [0, 0]);
    let core = inner * shrink * tilt * turn;
    cuboid(core, [-4.; 3], [8.; 3], [32, 0]);
    b.root = None;
}
