//! Held items against ItemRenderer's quads built one by one.
use super::*;

/// The sprite as it was built before its quads were kept: each quad placed, turned and lit
/// by itself. `append` has to give these numbers.
fn sprite_quad_by_quad(mesh: &mut Mesh, stack: ItemStack, mut frame: Mat4, brightness: f32) {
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
    sprite_quads_into(&mut |points, uv| {
        let mut points = points.map(|p| frame.transform_point3(Vec3::from_array(p)));
        let mut uv = uv.map(|[u, v]| {
            [
                (tile % 16) as f32 / 16. + u * (15.99 / 256.),
                (tile / 16) as f32 / 16. + v * (15.99 / 256.),
            ]
        });
        if frame.determinant() < 0. {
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
    });
}

#[test]
fn held_sprites_match_quad_by_quad() {
    let stack = |id| ItemStack {
        id,
        count: 1,
        damage: 0,
    };
    // A bow, a sword, an arrow, and a sapling, which is a block drawn as a sprite.
    let items = [261, 267, 262, 6];
    let mut random = crate::biome::JavaRandom::new(261);
    let mut frames = vec![Mat4::IDENTITY, Mat4::from_scale(Vec3::new(1., -1., 1.))];
    frames.extend((0..40).map(|i| {
        let mut turn = || random.float() * 6. - 3.;
        let hand = Mat4::from_translation(Vec3::new(turn() * 9., turn() * 9., turn() * 9.))
            * Mat4::from_rotation_y(turn())
            * Mat4::from_rotation_x(turn())
            * Mat4::from_scale(Vec3::splat(0.2 + turn().abs()));
        // Every other hand is mirrored, as an arm's attachment flips the item.
        if i % 2 == 0 {
            hand * Mat4::from_scale(Vec3::new(0.625, -0.625, 0.625))
        } else {
            hand
        }
    }));
    for id in items {
        for (i, frame) in frames.iter().enumerate() {
            let light = 0.25 + (i % 4) as f32 * 0.25;
            let (mut kept, mut one_by_one) = (Mesh::default(), Mesh::default());
            // After another mesh, so the indices have somewhere to start from.
            for mesh in [&mut kept, &mut one_by_one] {
                crate::object_mesh::quad(mesh, [Vec3::ZERO; 4], [[0.; 2]; 4], 3., 0, [1.; 3], 1.);
            }
            append(&mut kept, stack(id), *frame, light);
            sprite_quad_by_quad(&mut one_by_one, stack(id), *frame, light);
            assert_eq!(kept.vertices.len(), 4 + 66 * 4, "item {id}");
            assert_eq!(kept.indices, one_by_one.indices, "item {id}, frame {i}");
            for (n, (a, b)) in kept.vertices.iter().zip(&one_by_one.vertices).enumerate() {
                let what = format!("item {id}, frame {i}, vertex {n}");
                assert_eq!(a.position, b.position, "{what}");
                assert_eq!(a.uv, b.uv, "{what}");
                assert_eq!(a.tint, b.tint, "{what}");
                assert_eq!(
                    (a.shade, a.mode, a.tile),
                    (b.shade, b.mode, b.tile),
                    "{what}"
                );
            }
        }
    }
    // The quads are worked out once and are the same ones every time.
    assert_eq!(sprite_quads().len(), 66);
    assert!(std::ptr::eq(sprite_quads(), sprite_quads()));
}
