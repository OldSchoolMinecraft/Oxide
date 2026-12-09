//! RenderPlayer/RenderBiped attachment transforms and ItemRenderer sprite extrusion.
use crate::{inventory::ItemStack, mesh::Mesh};
use glam::{Mat4, Vec3};
use std::sync::OnceLock;

fn flags(id: u16) -> (bool, bool) {
    static FLAGS: OnceLock<Vec<(u16, bool, bool)>> = OnceLock::new();
    FLAGS
        .get_or_init(|| {
            serde_json::from_str(include_str!("../../../../data/vanilla-equipment.json")).unwrap()
        })
        .iter()
        .find(|f| f.0 == id)
        .map_or((false, false), |f| (f.1, f.2))
}
pub fn rotates_in_first_person(id: u16) -> bool {
    flags(id).1
}
pub fn in_3d(stack: ItemStack) -> bool {
    stack.id < 256 && crate::special_blocks::item_in_3d(stack.id as u8)
}
pub fn hand_transform(stack: ItemStack, player: bool) -> Mat4 {
    let t = |x, y, z| Mat4::from_translation(Vec3::new(x, y, z));
    let s = |x, y, z| Mat4::from_scale(Vec3::new(x, y, z));
    let rx = |a: f32| Mat4::from_rotation_x(a.to_radians());
    let ry = |a: f32| Mat4::from_rotation_y(a.to_radians());
    let rz = |a: f32| Mat4::from_rotation_z(a.to_radians());
    let grip = t(-1. / 16., 7. / 16., 1. / 16.);
    if in_3d(stack) {
        grip * t(0., 3. / 16., -5. / 16.) * rx(20.) * ry(45.) * s(0.375, -0.375, 0.375)
    } else if flags(stack.id).0 {
        grip * if player && flags(stack.id).1 {
            rz(180.) * t(0., -2. / 16., 0.)
        } else {
            Mat4::IDENTITY
        } * t(0., 3. / 16., 0.)
            * s(0.625, -0.625, 0.625)
            * rx(-100.)
            * ry(45.)
    } else {
        grip * t(0.25, 3. / 16., -3. / 16.) * s(0.375, 0.375, 0.375) * rz(60.) * rx(-90.) * rz(20.)
    }
}
pub fn append(mesh: &mut Mesh, stack: ItemStack, mut frame: Mat4, brightness: f32) {
    if stack.id == 0
        || (stack.id < 256 && crate::registry::block(stack.id as u8).is_none())
        || (stack.id >= 256 && crate::hud::item_tile(stack).is_none())
    {
        return;
    }
    if in_3d(stack) {
        if let Some(shape) =
            crate::special_blocks::inventory_shape(stack.id as u8, stack.damage as u8)
        {
            let mut shape = shape.clone();
            for v in &mut shape.vertices {
                v.position = frame
                    .transform_point3(Vec3::from_array(v.position) - Vec3::splat(0.5))
                    .to_array();
                v.shade *= brightness;
            }
            // The attachment's Y flip reverses winding.
            if frame.determinant() < 0. {
                for tri in shape.indices.as_chunks_mut::<3>().0 {
                    tri.swap(1, 2);
                }
            }
            mesh.append(shape);
        } else {
            let start = mesh.indices.len();
            crate::object_mesh::block_cube(
                mesh,
                stack.id as u8,
                stack.damage as u8,
                frame,
                brightness,
            );
            if frame.determinant() < 0. {
                for tri in mesh.indices[start..].as_chunks_mut::<3>().0 {
                    tri.swap(1, 2);
                }
            }
        }
        return;
    }
    let tile = if stack.id < 256 {
        u32::from(
            crate::mesh::material(stack.id as u8, stack.damage as u8, &crate::mesh::FACES[5]).0,
        )
    } else {
        crate::hud::item_tile(stack).unwrap_or(0)
    };
    let mode = if stack.id < 256 { 16. } else { 17. };
    frame = frame
        * Mat4::from_translation(Vec3::new(0., -0.3, 0.))
        * Mat4::from_scale(Vec3::splat(1.5))
        * Mat4::from_rotation_y(50_f32.to_radians())
        * Mat4::from_rotation_z(335_f32.to_radians())
        * Mat4::from_translation(Vec3::new(-15. / 16., -1. / 16., 0.));
    append_sprite(mesh, tile, mode, frame, brightness);
}

/// ItemRenderer.renderItemIn2D's sprite of `tile` where `frame` puts it: a unit square from
/// the origin, a sixteenth thick behind it, read the right way round from behind.
pub(crate) fn append_sprite(mesh: &mut Mesh, tile: u32, mode: f32, frame: Mat4, brightness: f32) {
    // The sprite's quads are the same for every item and every frame; only where they stand,
    // their light and their tile differ. A crowd of skeletons draws one for each bow.
    let flipped = frame.determinant() < 0.;
    let corner = [(tile % 16) as f32 / 16., (tile / 16) as f32 / 16.];
    let quads = sprite_quads();
    mesh.vertices.reserve(quads.len() * 4);
    mesh.indices.reserve(quads.len() * 6);
    for (points, uv) in quads {
        let mut points = points.map(|p| frame.transform_point3(Vec3::from_array(p)));
        let mut uv = uv.map(|[u, v]| {
            [
                corner[0] + u * (15.99 / 256.),
                corner[1] + v * (15.99 / 256.),
            ]
        });
        if flipped {
            points.reverse();
            uv.reverse();
        }
        let normal = (points[1] - points[0])
            .cross(points[2] - points[0])
            .normalize_or_zero();
        crate::object_mesh::quad(
            mesh,
            points,
            uv,
            mode,
            0,
            [brightness; 3],
            crate::lighting::model_light(normal),
        );
    }
}

/// A quad's corners in the sprite's own space, and where in its tile each draws from.
type SpriteQuad = ([[f32; 3]; 4], [[f32; 2]; 4]);

/// ItemRenderer.renderItemIn2D: the sprite's front and back, a sixteenth apart, and the 64
/// strips between them that give each row and column of its pixels a side.
fn sprite_quads() -> &'static [SpriteQuad] {
    static QUADS: OnceLock<Vec<SpriteQuad>> = OnceLock::new();
    QUADS.get_or_init(|| {
        let mut quads = Vec::with_capacity(66);
        sprite_quads_into(&mut |points, uv| quads.push((points, uv)));
        quads
    })
}

fn sprite_quads_into(quad: &mut impl FnMut([[f32; 3]; 4], [[f32; 2]; 4])) {
    quad(
        [[0., 0., 0.], [1., 0., 0.], [1., 1., 0.], [0., 1., 0.]],
        [[1., 1.], [0., 1.], [0., 0.], [1., 0.]],
    );
    quad(
        [
            [0., 1., -1. / 16.],
            [1., 1., -1. / 16.],
            [1., 0., -1. / 16.],
            [0., 0., -1. / 16.],
        ],
        [[1., 0.], [0., 0.], [0., 1.], [1., 1.]],
    );
    // Entities draw without face culling, where Beta culls the strip faces turned away; each
    // strip's sides sit a hair outward so the one facing the viewer wins the depth test.
    const OUT: f32 = 1. / 512.;
    for i in 0..16 {
        let p = i as f32 / 16. - OUT;
        let q = (i + 1) as f32 / 16. + OUT;
        let t = 1. - (i as f32 + 0.5) / 16.;
        quad(
            [
                [p, 0., -1. / 16.],
                [p, 0., 0.],
                [p, 1., 0.],
                [p, 1., -1. / 16.],
            ],
            [[t, 1.], [t, 1.], [t, 0.], [t, 0.]],
        );
        quad(
            [
                [q, 1., -1. / 16.],
                [q, 1., 0.],
                [q, 0., 0.],
                [q, 0., -1. / 16.],
            ],
            [[t, 0.], [t, 0.], [t, 1.], [t, 1.]],
        );
        quad(
            [
                [0., q, 0.],
                [1., q, 0.],
                [1., q, -1. / 16.],
                [0., q, -1. / 16.],
            ],
            [[1., t], [0., t], [0., t], [1., t]],
        );
        quad(
            [
                [1., p, 0.],
                [0., p, 0.],
                [0., p, -1. / 16.],
                [1., p, -1. / 16.],
            ],
            [[0., t], [1., t], [1., t], [0., t]],
        );
    }
}

#[cfg(test)]
mod tests;
