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
    let rows = if mode == 16. {
        crate::assets::ATLAS_ROWS as f32
    } else {
        16.
    };
    frame = frame
        * Mat4::from_translation(Vec3::new(0., -0.3, 0.))
        * Mat4::from_scale(Vec3::splat(1.5))
        * Mat4::from_rotation_y(50_f32.to_radians())
        * Mat4::from_rotation_z(335_f32.to_radians())
        * Mat4::from_translation(Vec3::new(-15. / 16., -1. / 16., 0.));
    sprite_quads_into([16; 2], [16; 2], &mut |points, uv| {
        let mut points = points.map(|p| frame.transform_point3(Vec3::from_array(p)));
        let mut uv = uv.map(|[u, v]| {
            [
                (tile % 16) as f32 / 16. + u / 16.,
                (tile / 16) as f32 / rows + v / rows,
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
        enchants: Default::default(),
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
    let quads = || sprite_quads([16; 2], [16; 2]);
    assert_eq!(quads().len(), 66);
    assert!(Arc::ptr_eq(&quads(), &quads()));
}

/// The strips of a sprite: each one's side, as the axis it crosses, where along that axis it
/// stands, and the middle of the row or column of pixels it reads, as a place on that axis.
fn sides(quads: &[SpriteQuad]) -> Vec<(usize, f32, f32)> {
    quads[2..]
        .iter()
        .map(|(points, uv)| {
            let axis = usize::from(points.iter().all(|p| p[1] == points[0][1]));
            assert!(points.iter().all(|p| p[axis] == points[0][axis]));
            assert!(uv.iter().all(|t| t[axis] == uv[0][axis]));
            // The picture runs the other way to the sprite, across and down.
            (axis, points[0][axis], 1. - uv[0][axis])
        })
        .collect()
}

#[test]
fn hd_sprites_have_a_side_for_every_pixel() {
    // An HD pack: items 128 pixels across and 64 down, terrain 32 pixels each way.
    set_sprite_pixels([[128, 64], [32, 32]]);
    let count = |mode: f32, frame: Mat4| {
        let mut mesh = Mesh::default();
        append_sprite(&mut mesh, 37, mode, frame, 1.);
        mesh.vertices.len() / 4
    };
    // A dropped item, half a block across, so far from the viewer.
    let dropped = |away: f32| {
        Mat4::from_translation(Vec3::new(0., -1., -away)) * Mat4::from_scale(Vec3::splat(0.5))
    };
    // Up close, the two faces and two sides for every row and column of the pack's pixels.
    assert_eq!(count(17., dropped(2.)), 2 + 2 * (128 + 64));
    assert_eq!(count(16., dropped(2.)), 2 + 2 * (32 + 32));
    // A model built about its own origin, as the inventory's is, keeps them all.
    assert_eq!(count(17., Mat4::IDENTITY), 2 + 2 * (128 + 64));
    // Further off they are halved, and never to fewer than Beta's.
    assert_eq!(count(17., dropped(6.)), 2 + 2 * (128 + 64));
    assert_eq!(count(17., dropped(12.)), 2 + 2 * (64 + 64));
    assert_eq!(count(17., dropped(24.)), 2 + 2 * (32 + 32));
    assert_eq!(count(17., dropped(200.)), 2 + 2 * (16 + 16));
    assert_eq!(count(16., dropped(200.)), 2 + 2 * (16 + 16));
    // Every strip's sides stand on its edges, and each reads the pixels just inside it: a
    // wall is where the picture beside it says, whatever the strips' width.
    for strips in [[128, 64], [64, 32], [16, 16]] {
        let pixels = [128, 64];
        let quads = sprite_quads(pixels, strips);
        let sides = sides(&quads);
        for axis in 0..2 {
            let (pixel, wide) = (1. / pixels[axis] as f32, 1. / strips[axis] as f32);
            let own: Vec<_> = sides.iter().filter(|side| side.0 == axis).collect();
            assert_eq!(own.len(), strips[axis] as usize * 2);
            for edge in 0..=strips[axis] {
                // Exactly on the edge, no way out from it or in: a side set out from its
                // pixels shows as a lip round them.
                let at = edge as f32 * wide;
                let mut read: Vec<f32> = own
                    .iter()
                    .filter(|side| side.1 == at)
                    .map(|side| side.2 - at)
                    .collect();
                read.sort_by(f32::total_cmp);
                // One side for the pixels before the edge and one for those after it, each
                // reading the middle of the pixel next to it; the sprite's own edges have
                // the one inside.
                let mut expected = vec![-pixel / 2., pixel / 2.];
                if edge == 0 {
                    expected.remove(0);
                } else if edge == strips[axis] {
                    expected.pop();
                }
                assert_eq!(read.len(), expected.len(), "{strips:?}: edge {edge}");
                for (read, expected) in read.iter().zip(expected) {
                    assert!(
                        (read - expected).abs() < 1e-6,
                        "{strips:?}: edge {edge} reads {read}"
                    );
                }
            }
            // At full detail, every row and column has both its sides.
            if strips == pixels {
                for i in 0..pixels[axis] {
                    let middle = (i as f32 + 0.5) * pixel;
                    let both = own
                        .iter()
                        .filter(|side| (side.2 - middle).abs() < 1e-6)
                        .count();
                    assert_eq!(both, 2, "axis {axis}, pixel {i}");
                }
            }
        }
    }
    // A width that doesn't halve to whole pixels is left as it is.
    set_sprite_pixels([[24, 24], [50, 50]]);
    assert_eq!(count(17., dropped(200.)), 2 + 2 * (24 + 24));
    assert_eq!(count(16., dropped(200.)), 2 + 2 * (25 + 25));
    // Beta's own textures have Beta's 64 strips wherever the sprite is.
    set_sprite_pixels([[16; 2]; 2]);
    for away in [0.5, 2., 30., 200.] {
        assert_eq!(count(17., dropped(away)), 66);
        assert_eq!(count(16., dropped(away)), 66);
    }
}
