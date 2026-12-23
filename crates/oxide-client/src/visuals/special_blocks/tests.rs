use super::*;
use std::sync::Arc;

#[test]
fn block_scenes_match_java() {
    let data: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../data/vanilla-special-block-scenes.json"
    ))
    .unwrap();
    for scene in data["scenes"].as_array().unwrap() {
        let blocks: Vec<[i32; 5]> = serde_json::from_value(scene["blocks"].clone()).unwrap();
        let mut terrain = Terrain::empty();
        let cx = blocks[0][2].div_euclid(16);
        let cz = blocks[0][4].div_euclid(16);
        for x in cx - 1..=cx + 1 {
            for z in cz - 1..=cz + 1 {
                let mut chunk = crate::chunk::Chunk::new();
                Arc::make_mut(&mut chunk).sky_light.inner.fill(255);
                terrain.chunks.insert((x, z), chunk);
            }
        }
        for &[id, meta, x, y, z] in &blocks {
            let chunk = terrain
                .chunks
                .entry((x.div_euclid(16), z.div_euclid(16)))
                .or_insert_with(crate::chunk::Chunk::new);
            Arc::make_mut(chunk).set_block(IVec3::new(x, y, z), id as u8, meta as u8);
        }
        let [id, meta, x, y, z] = blocks[0];
        let mut mesh = Mesh::default();
        assert!(append(
            &mut mesh,
            &terrain,
            IVec3::new(x, y, z),
            id as u8,
            meta as u8
        ));
        let want: Vec<CapturedVertex> = serde_json::from_value(scene["vertices"].clone()).unwrap();
        assert_eq!(mesh.vertices.len(), want.len(), "{}", scene["name"]);
        // Face order is stable in the original renderer and baked quads.
        for (i, (got, (x, y, z, u, v, color))) in mesh.vertices.iter().zip(want).enumerate() {
            // Java's atlas has 16 rows, Oxide's `ATLAS_ROWS`.
            let v = v * 16. / crate::assets::ATLAS_ROWS as f32;
            for (got, want) in got.position.into_iter().chain(got.uv).zip([x, y, z, u, v]) {
                assert!(
                    (got - want).abs() < 8e-6,
                    "{} vertex {i}: {got} vs {want}",
                    scene["name"]
                );
            }
            for (channel, byte) in got.tint.into_iter().zip((color as u32).to_le_bytes()) {
                assert_eq!(
                    (channel
                        * got
                            .lit_shade(terrain.lighting.sky_subtracted, terrain.lighting.dimension)
                        * 255.)
                        .round() as u8,
                    byte,
                    "{} lighting",
                    scene["name"]
                );
            }
        }
    }
}

#[test]
fn item_models_use_item_bounds() {
    for (id, count, min, max) in [
        (44, 24, [0., 0., 0.], [1., 0.5, 1.]),
        (77, 24, [0.3125, 0.375, 0.375], [0.6875, 0.625, 0.625]),
        (78, 24, [0., 0., 0.], [1., 0.125, 1.]),
        (53, 48, [0., 0., 0.], [1., 1., 1.]),
        (67, 48, [0., 0., 0.], [1., 1., 1.]),
    ] {
        let mesh = inventory_shape(id, 0).unwrap();
        assert_eq!(mesh.vertices.len(), count);
        assert_eq!(
            mesh.vertices
                .iter()
                .map(|v| Vec3::from_array(v.position))
                .fold(Vec3::splat(f32::INFINITY), Vec3::min),
            Vec3::from_array(min)
        );
        assert_eq!(
            mesh.vertices
                .iter()
                .map(|v| Vec3::from_array(v.position))
                .fold(Vec3::splat(f32::NEG_INFINITY), Vec3::max),
            Vec3::from_array(max)
        );
        assert_eq!(inventory_shape(id, 15).unwrap().vertices.len(), count);
        let now = std::time::Instant::now();
        let mut entities = crate::entities::Entities::default();
        entities
            .apply(
                crate::entities::Update::Spawn {
                    id: 1,
                    kind: crate::entities::Kind::Item {
                        id: i16::from(id),
                        damage: 0,
                        count: 1,
                    },
                    position: glam::DVec3::ZERO,
                    yaw: 0.,
                    pitch: 0.,
                    metadata: Default::default(),
                },
                now,
            )
            .unwrap();
        let dropped = crate::entity_mesh::build(&entities, now, 0.);
        assert_eq!(
            dropped.vertices.len(),
            count,
            "dropped item {id} used world geometry"
        );
    }
}

/// RenderBlocks.renderBlockFence is renderStandardBlock for the post and each rail: a side
/// is lit from the cell it faces under smooth lighting, and from the fence's own cell (the
/// bottom from the cell below) without it.
#[test]
fn fence_faces_are_lit_as_a_cube_is() {
    let pos = IVec3::new(8, 64, 8);
    for smooth in [true, false] {
        let mut terrain = Terrain::empty();
        terrain.lighting.smooth = smooth;
        let mut chunk = crate::chunk::Chunk::new();
        let c = Arc::make_mut(&mut chunk);
        c.sky_light.inner.fill(0);
        c.set_block(pos, 85, 0);
        // Dark, but for a lit column to the east of the fence.
        for y in 62..67 {
            for z in 6..11 {
                c.set_block_light(IVec3::new(9, y, z), 12);
            }
        }
        terrain.chunks.insert((0, 0), chunk);
        let mut mesh = Mesh::default();
        assert!(append(&mut mesh, &terrain, pos, 85, 0));
        let lit = |normal: Vec3| {
            let quads = mesh.vertices.as_chunks::<4>().0;
            let quad = quads
                .iter()
                .find(|q| {
                    let p = q.map(|v| Vec3::from_array(v.position));
                    (p[1] - p[0]).cross(p[2] - p[0]).normalize() == normal
                })
                .unwrap();
            quad.map(|v| v.lit_shade(0, 0))
        };
        let dark = crate::lighting::sample_brightness([0; 4], 0, 0);
        let east = lit(Vec3::X);
        if smooth {
            assert!(east.iter().all(|&shade| shade > dark), "{east:?}");
        } else {
            assert_eq!(east, [dark; 4]);
        }
        assert_eq!(lit(Vec3::NEG_X), [dark; 4]);
    }
}

/// A mod's torch is Beta's torch drawn from the mod's tile, wherever in the atlas it is.
#[test]
fn a_mods_torch_is_drawn_from_its_own_tile() {
    use crate::content::{BlockKind, Content, Installing, Shape};
    const OWN: u8 = 182;
    let tile = 300_u32;
    let mut content = Content::default();
    content.blocks.insert(
        OWN,
        BlockKind {
            shape: Shape::Torch,
            solid: false,
            opacity: 0,
            tiles: [[tile as u16; 6]; 16],
            ..BlockKind::default()
        },
    );
    let _installed = Installing::new(content);
    let pos = IVec3::new(8, 64, 8);
    let mut terrain = Terrain::empty();
    let mut chunk = crate::chunk::Chunk::new();
    Arc::make_mut(&mut chunk).set_block(pos, OWN, 5);
    terrain.chunks.insert((0, 0), chunk);
    let mut mesh = Mesh::default();
    assert!(append(&mut mesh, &terrain, pos, OWN, 5));
    let rows = crate::assets::ATLAS_ROWS as f32;
    let (x, y) = ((tile % 16) as f32, (tile / 16) as f32);
    assert!(!mesh.vertices.is_empty());
    for vertex in &mesh.vertices {
        assert_eq!(vertex.mode, 16.);
        let [u, v] = vertex.uv;
        let (u, v) = (u * 16., v * rows);
        assert!(
            (x - 1e-4..=x + 1. + 1e-4).contains(&u) && (y - 1e-4..=y + 1. + 1e-4).contains(&v),
            "{u}, {v} is outside tile {tile}"
        );
        assert_eq!(vertex.atlas_tile(), tile);
    }
}

/// A mod's block that stands as a model of its own is held, dropped and shown in a slot as
/// the boxes it gave its item, not as a cube of its tiles.
#[test]
fn a_mods_block_item_is_drawn_as_its_boxes() {
    use crate::content::{BlockKind, Content, Installing, Shape};
    use crate::mesh::{BlockShape, ShapeBox};
    let mut engine = BlockKind {
        name: "Engine".into(),
        shape: Shape::Cutout,
        tiles: [[154; 6]; 16],
        ..BlockKind::default()
    };
    engine.item_shape = BlockShape {
        boxes: vec![
            ShapeBox {
                low: [0., 0., 0.],
                high: [1., 0.25, 1.],
                tiles: [None, None, Some(155), None, None, None],
            },
            ShapeBox {
                low: [0.25, 0.25, 0.25],
                high: [0.75, 1., 0.75],
                tiles: [None, None, None, Some(crate::mesh::NO_FACE), None, None],
            },
        ],
        ..BlockShape::default()
    };
    let mut content = Content::default();
    content.blocks.insert(198, engine);
    // A pipe's item, a tube of its terrain tile; and a flat item beside it.
    content.items.insert(
        3000,
        crate::content::ItemKind {
            name: "Pipe".into(),
            icon: 160,
            atlas: true,
            shape: BlockShape {
                boxes: vec![ShapeBox {
                    low: [0.25, 0., 0.25],
                    high: [0.75, 1., 0.75],
                    tiles: [None; 6],
                }],
                ..BlockShape::default()
            },
            ..crate::content::ItemKind::default()
        },
    );
    content.items.insert(
        3001,
        crate::content::ItemKind {
            name: "Gear".into(),
            icon: 3,
            ..crate::content::ItemKind::default()
        },
    );
    let _installed = Installing::new(content);
    assert!(stack_in_3d(3000, 0) && !stack_in_3d(3001, 0));
    let tube = stack_shape(3000, 7).expect("the tube");
    assert_eq!(tube.vertices.len(), 6 * 4);
    assert!(tube.vertices.iter().all(|v| v.tile == 160));
    assert!(stack_shape(3001, 0).is_none());
    assert!(item_in_3d(198));
    // Six faces of the base, five of the trunk.
    let mesh = inventory_shape(198, 0).expect("its boxes");
    assert_eq!(mesh.vertices.len(), (6 + 5) * 4);
    let top = |low: f32| {
        mesh.vertices
            .iter()
            .filter(|v| (v.position[1] - low).abs() < 1e-5)
            .map(|v| v.tile)
            .collect::<Vec<_>>()
    };
    assert!(top(0.25).contains(&155));
    assert!(top(1.).iter().all(|&tile| tile == 154));
    // In a slot: the three faces seen of each box.
    let widths = [6; 256];
    let mut b = crate::hud::Builder {
        mesh: crate::mesh::Mesh::default(),
        scale: 1.,
        glyph_widths: &widths,
    };
    b.item(
        crate::inventory::ItemStack {
            id: 198,
            count: 1,
            damage: 0,
            enchants: Default::default(),
        },
        0.,
        0.,
    );
    assert_eq!(b.mesh.vertices.len(), 6 * 4);
    assert!(b.mesh.vertices.iter().any(|v| v.tile == 155));
}
