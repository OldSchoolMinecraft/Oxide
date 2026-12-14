#[test]
fn chests_soul_sand_and_foliage_bounds() {
    use super::*;
    let p = IVec3::new(15, 64, 8);
    let t = fixture(&[(p, block::CHEST), (p + IVec3::X, block::CHEST)]);
    assert_eq!(chest_texture(&t, p, IVec3::Z), 41);
    assert_eq!(chest_texture(&t, p + IVec3::X, IVec3::Z), 42);
    assert_eq!(chest_texture(&t, p, IVec3::NEG_Z), 58);
    assert_eq!(chest_texture(&t, p + IVec3::X, IVec3::NEG_Z), 57);
    for id in [block::SOULSAND, block::LEAVES] {
        let mesh = Mesh::build(&fixture(&[(IVec3::ZERO, id)]));
        for axis in 0..3 {
            assert_eq!(
                mesh.vertices
                    .iter()
                    .map(|v| v.position[axis])
                    .fold(f32::NEG_INFINITY, f32::max),
                1.
            );
        }
    }
    let mesh = Mesh::build(&fixture(&[(IVec3::ZERO, block::TALL_GRASS)]));
    for axis in [0, 2] {
        assert!(
            (mesh
                .vertices
                .iter()
                .map(|v| v.position[axis])
                .fold(f32::NEG_INFINITY, f32::max)
                - 0.95)
                .abs()
                < 1e-6
        );
        assert!(
            (mesh
                .vertices
                .iter()
                .map(|v| v.position[axis])
                .fold(f32::INFINITY, f32::min)
                - 0.05)
                .abs()
                < 1e-6
        );
    }
}
#[test]
fn lava_tiles_and_heights() {
    use super::*;
    let mut terrain = Terrain::empty();
    terrain.chunks.insert((0, 0), crate::chunk::Chunk::new());
    let pos = IVec3::new(8, 10, 8);
    terrain.set_remote_block(pos, 10, 0);
    let mut lava = Mesh::default();
    lava.liquid_block(&terrain, pos);
    assert!(
        lava.vertices
            .iter()
            .all(|v| v.mode == 37. && matches!(v.atlas_tile(), 237 | 238))
    );
    assert!(
        lava.vertices
            .iter()
            .any(|v| v.position[1] > 10. && v.position[1] < 11.)
    );
    assert!(
        lava.split_water().1.indices.is_empty(),
        "lava belongs to the opaque depth-writing pass"
    );
    terrain.set_remote_block(pos + IVec3::X, 10, 7);
    let mut flow = Mesh::default();
    flow.liquid_block(&terrain, pos);
    assert!(
        flow.vertices
            .iter()
            .any(|v| v.atlas_tile() == 238 && v.uv.iter().any(|u| *u > 1.))
    );
    assert!(
        flow.indices.len() < lava.indices.len(),
        "neighboring lava must hide its internal face"
    );
}
use std::{collections::BTreeMap, sync::Arc};

use crate::chunk::Chunk;
use glam::Vec3;

use super::*;
#[test]
fn water_uvs_match_java() {
    let data: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../data/vanilla-water-scenes.json"
    ))
    .unwrap();
    for scene in data["scenes"].as_array().unwrap() {
        let blocks: Vec<[i32; 5]> = serde_json::from_value(scene["blocks"].clone()).unwrap();
        let mut terrain = Terrain::empty();
        for &[id, meta, x, y, z] in &blocks {
            let chunk = terrain
                .chunks
                .entry((x.div_euclid(16), z.div_euclid(16)))
                .or_insert_with(Chunk::new);
            Arc::make_mut(chunk).set_block(IVec3::new(x, y, z), id as u8, meta as u8);
        }
        let [_, _, x, y, z] = blocks[0];
        let mut mesh = Mesh::default();
        mesh.water_block(&terrain, IVec3::new(x, y, z));
        let expected: Vec<[f64; 6]> = serde_json::from_value(scene["vertices"].clone()).unwrap();
        assert_eq!(mesh.vertices.len(), expected.len(), "{}", scene["name"]);
        for face in mesh.vertices.as_chunks::<4>().0 {
            let points = face.map(|v| Vec3::from_array(v.position));
            let normal = (points[1] - points[0])
                .cross(points[2] - points[0])
                .normalize();
            let want = expected
                .as_chunks::<4>()
                .0
                .iter()
                .find(|quad| {
                    let p = quad.map(|v| Vec3::new(v[0] as f32, v[1] as f32, v[2] as f32));
                    normal.dot((p[1] - p[0]).cross(p[2] - p[0]).normalize()) > 0.99
                        && points
                            .iter()
                            .all(|point| p.iter().any(|p| p.distance(*point) < 1e-5))
                })
                .expect("missing original face");
            for got in face {
                let want = want
                    .iter()
                    .find(|v| {
                        Vec3::new(v[0] as f32, v[1] as f32, v[2] as f32)
                            .distance(Vec3::from_array(got.position))
                            < 1e-5
                    })
                    .unwrap();
                let tile = got.atlas_tile();
                let uv = [
                    want[3] * 16. - f64::from(tile % 16),
                    want[4] * 16. - f64::from(tile / 16),
                ];
                for (got, want) in got.uv.into_iter().zip(uv) {
                    assert!(
                        (f64::from(got) - want).abs() < 0.0007,
                        "{} {:?}: UV {got} vs {want}",
                        scene["name"],
                        normal
                    );
                }
            }
        }
    }
}
#[test]
fn face_orientation_matches_java() {
    let reference: serde_json::Value =
        serde_json::from_str(include_str!("../../../../../data/vanilla-model-boxes.json")).unwrap();
    for vertex in reference["block_vertices"].as_array().unwrap() {
        let face = &FACES[[3, 2, 5, 4, 1, 0][vertex[0].as_u64().unwrap() as usize]];
        let p = glam::Vec3::from_array(std::array::from_fn(|i| {
            vertex[i + 1].as_f64().unwrap() as f32
        }));
        let uv = face_uv(face.normal, p);
        for k in 0..2 {
            assert_eq!(
                uv[k],
                vertex[k + 4].as_f64().unwrap().round() as f32,
                "Face {:?}, vertex {p:?}",
                face.normal
            );
        }
    }
}

#[test]
fn fronts_follow_metadata() {
    let tile = |id, meta, normal| {
        let face = FACES.iter().find(|f| f.normal == normal).unwrap();
        material(id, meta, face).0
    };
    assert_eq!(tile(block::DISPENSER, 2, IVec3::NEG_Z), 46);
    assert_eq!(tile(block::DISPENSER, 2, IVec3::Z), 45);
    assert_eq!(tile(block::FURNACE, 5, IVec3::X), 44);
    assert_eq!(tile(block::FURNACE_LIT, 4, IVec3::NEG_X), 61);
    assert_eq!(tile(block::FURNACE, 4, IVec3::Y), 62);
    // In the inventory the front is south.
    assert_eq!(tile(block::DISPENSER, 0, IVec3::Z), 46);
}

#[test]
fn material_split_keeps_vertices() {
    let original = Mesh::build(&fixture(&[
        (IVec3::ZERO, block::STONE),
        (IVec3::new(3, 0, 0), block::WATER_STILL),
    ]));
    let (opaque, water) = original.split_water();
    assert_eq!(opaque.vertices.len(), 24);
    assert!(water.vertices.len() < water.indices.len());
    for (mesh, wet) in [(&opaque, false), (&water, true)] {
        let expected: Vec<_> = original
            .indices
            .as_chunks::<3>()
            .0
            .iter()
            .filter(|t| (original.vertices[t[0] as usize].mode == 11.) == wet)
            .flat_map(|t| t.iter().map(|&i| original.vertices[i as usize]))
            .collect();
        let actual: Vec<_> = mesh
            .indices
            .iter()
            .map(|&i| mesh.vertices[i as usize])
            .collect();
        assert_eq!(
            bytemuck::cast_slice::<_, u8>(&actual),
            bytemuck::cast_slice::<_, u8>(&expected)
        );
    }
}

#[test]
#[ignore = "manual CPU timing; run with --nocapture and --test-threads=1"]
fn full_patch_remesh_timing() {
    let terrain = Terrain::generate(173, (0, 0), 3);
    let mut times = Vec::new();
    for _ in 0..5 {
        let start = std::time::Instant::now();
        let mesh = std::hint::black_box(Mesh::build(&terrain));
        times.push(start.elapsed().as_secs_f64() * 1000.);
        assert!(!mesh.indices.is_empty());
    }
    times.sort_by(f64::total_cmp);
    println!(
        "seed=173 chunks=49 full-patch CPU remesh median={:.2}ms samples={times:?}",
        times[2]
    );
}

#[test]
fn packed_vertices_round_trip() {
    let mut blocks = Vec::new();
    for id in 1..=255_u8 {
        for meta in 0..16_u8 {
            let i = i32::from(id) * 16 + i32::from(meta);
            blocks.push((
                IVec3::new(i % 64 * 2 - 40, 40 + i / 64 % 32 * 2, i / 2048 * 2 - 3),
                id,
                meta,
            ));
        }
    }
    let mut terrain = Terrain::empty();
    for &(pos, ..) in &blocks {
        let key = (pos.x.div_euclid(16), pos.z.div_euclid(16));
        terrain
            .chunks
            .entry(key)
            .or_insert_with(crate::chunk::Chunk::new);
    }
    for &(pos, id, meta) in &blocks {
        let key = (pos.x.div_euclid(16), pos.z.div_euclid(16));
        Arc::make_mut(terrain.chunks.get_mut(&key).unwrap()).set_block(pos, id, meta);
    }
    let keys: Vec<_> = terrain.chunks.keys().copied().collect();
    let mut checked = 0;
    for key in keys {
        let prepared = PreparedChunk::new(&Mesh::build_chunk(&terrain, key));
        let (mesh, packed) = (&prepared.opaque, &prepared.packed);
        assert_eq!(packed.indices.len(), mesh.indices.len());
        let origin = glam::Vec3::from_slice(&packed.origin[..3]);
        assert_eq!(origin, origin.floor());
        for (v, p) in mesh.vertices.iter().zip(&packed.vertices) {
            // The shader subtracts the camera before adding the parts, so
            // only rounding-level agreement is meaningful here.
            let position =
                glam::Vec3::from_array(v.position) + glam::Vec3::from_array(v.position_low);
            let error = (origin + glam::Vec3::from_array(p.local) - position).abs();
            assert!(error.max_element() <= 1e-6 * (1. + position.abs().max_element()));
            assert_eq!(p.uv, v.uv);
            for (c, &q) in v.tint.iter().zip(&p.tint_mode) {
                assert!(
                    (f32::from(q) / 255. - c).abs() < 1e-6,
                    "tint {:?} mode {}",
                    v.tint,
                    v.mode
                );
            }
            assert_eq!(f32::from(p.tint_mode[3]), v.mode);
            assert_eq!((p.shade, p.tile), (v.shade, v.tile));
            checked += 1;
        }
    }
    assert!(checked > 10_000, "{checked}");
}

fn fixture(blocks: &[(IVec3, u8)]) -> Terrain {
    let mut chunks = BTreeMap::new();
    for &(pos, id) in blocks {
        let chunk = chunks
            .entry((pos.x.div_euclid(16), pos.z.div_euclid(16)))
            .or_insert_with(Chunk::new);
        Arc::make_mut(chunk).set_block(pos, id, 0);
    }
    let mut terrain = Terrain::empty();
    terrain.chunks = chunks;
    terrain
}

#[test]
fn buried_culling_keeps_mesh_bytes() {
    let center = IVec3::new(-8, 64, -8);
    let mut blocks = FACES
        .map(|face| (center + face.normal, block::STONE))
        .to_vec();
    blocks.push((center, block::STONE));
    blocks.sort_by_key(|(pos, _)| (pos.x, pos.z, pos.y));

    // Exercise an enclosed cube, a cave opening, and a non-opaque neighbor.
    for adjacent in [block::STONE, block::AIR, block::GLASS] {
        blocks.last_mut().unwrap().1 = adjacent;
        // The per-block path; greedy meshing has its own byte checks.
        let mut terrain = fixture(&blocks);
        terrain.lighting.greedy = false;
        let actual = Mesh::build(&terrain);
        let mut expected = Mesh::default();
        for &(pos, id) in blocks.iter().filter(|(_, id)| *id != block::AIR) {
            #[cfg(debug_assertions)]
            let start = (expected.vertices.len(), expected.indices.len());
            expected.block_box(
                &terrain,
                &mut ColumnClimate::default(),
                pos,
                id,
                0,
                BoundingBox::CUBE,
            );
            #[cfg(debug_assertions)]
            expected.set_prism_attributes(&terrain, pos, id, start);
        }
        assert_eq!(actual.indices, expected.indices);
        assert_eq!(
            bytemuck::cast_slice::<_, u8>(&actual.vertices),
            bytemuck::cast_slice::<_, u8>(&expected.vertices)
        );
    }
}

#[test]
fn isolated_cube_has_six_outward_faces() {
    let mesh = Mesh::build(&fixture(&[(IVec3::ZERO, block::STONE)]));
    assert_eq!(mesh.indices.len(), 36);
    for face in mesh.vertices.as_chunks::<4>().0.iter() {
        let [a, b, c] =
            [face[0].position, face[1].position, face[2].position].map(Vec3::from_array);
        let normal = (b - a).cross(c - a);
        let center = face
            .iter()
            .map(|v| Vec3::from_array(v.position))
            .sum::<Vec3>()
            / 4.;
        assert!(normal.dot(center - Vec3::splat(0.5)) > 0.);
    }
}

#[test]
fn faces_between_chunks_are_removed() {
    let terrain = fixture(&[
        (IVec3::new(-1, 64, 0), block::STONE),
        (IVec3::new(0, 64, 0), block::STONE),
    ]);
    assert_eq!(Mesh::build(&terrain).indices.len(), 60);
    assert_eq!(terrain.block(IVec3::new(-1, 64, 0)), block::STONE);
    assert_eq!(terrain.block(IVec3::new(-17, 64, 0)), block::AIR);
    let left = terrain.meshing_snapshot((-1, 0));
    let right = terrain.meshing_snapshot((0, 0));
    assert_eq!(Mesh::build_chunk(&left, (-1, 0)).indices.len(), 30);
    assert_eq!(Mesh::build_chunk(&right, (0, 0)).indices.len(), 30);
    let mut unloaded = terrain;
    unloaded.chunks.remove(&(0, 0));
    assert_eq!(
        Mesh::build_chunk(&unloaded.meshing_snapshot((-1, 0)), (-1, 0))
            .indices
            .len(),
        36
    );
}

#[test]
fn water_has_no_internal_faces() {
    let terrain = fixture(&[
        (IVec3::ZERO, block::WATER_STILL),
        (IVec3::X, block::WATER_MOVING),
    ]);
    assert_eq!(Mesh::build(&terrain).indices.len(), 60);
}

#[test]
fn slabs_crop_side_uvs() {
    let terrain = fixture(&[(IVec3::ZERO, block::SLAB)]);
    let mesh = Mesh::build(&terrain);
    assert_eq!(mesh.indices.len(), 36);
    assert!(
        mesh.vertices
            .iter()
            .all(|v| v.position[1] >= 0. && v.position[1] <= 0.5)
    );
    for vertex in &mesh.vertices[..8] {
        assert!(vertex.uv[1] >= 0.5 && vertex.atlas_tile() == 5);
    }
}

#[test]
fn tall_grass_is_crossed_and_double_sided() {
    let mut terrain = fixture(&[(IVec3::ZERO, block::TALL_GRASS)]);
    terrain.set_remote_block(IVec3::ZERO, block::TALL_GRASS, 1);
    let mesh = Mesh::build(&terrain);
    assert_eq!(mesh.indices.len(), 24);
    assert!(mesh.vertices.iter().all(|v| v.atlas_tile() == 39));
    assert!(face_visible(block::STONE, block::TALL_GRASS));
    assert!(face_visible(block::STONE, block::SLAB));
}

#[test]
fn water_shows_no_face_against_ice() {
    // BlockFluid.shouldSideBeRendered.
    let terrain = fixture(&[(IVec3::ZERO, block::WATER_STILL), (IVec3::X, block::ICE)]);
    let water = Mesh::build(&terrain)
        .vertices
        .iter()
        .filter(|v| v.mode == 11.)
        .count();
    assert_eq!(water, 5 * 4);
}
#[test]
fn grass_items_follow_grass_block_render_fix() {
    use super::*;
    // ColorizerGrass.getGrassColor(0.96, 0.44) samples grasscolor.png at (10, 147).
    let mut grass = image::RgbaImage::new(256, 256);
    grass.put_pixel(10, 147, image::Rgba([1, 2, 3, 255]));
    let colors = crate::biome::ColorMaps {
        grass: Some(grass),
        foliage: None,
    };
    assert_eq!(item_grass_color(&colors), 0x010203);
    // Until an atlas sets one, items use Beta's own grasscolor.png value.
    let tint = crate::biome::rgb(0x8bc049);
    assert_eq!(material(block::GRASS, 0, &FACES[2]), (0, tint, 0.));
    assert_eq!(material(block::GRASS, 0, &FACES[3]), (2, [1.; 3], 0.));
    assert_eq!(material(block::GRASS, 0, &FACES[0]), (3, tint, 1.));
    // Digging particles read side 0: dirt. The side tile is unchanged.
    let textures = crate::registry::block(block::GRASS).unwrap().textures;
    assert!(textures.iter().all(|t| *t == [2, 0, 3, 3, 3, 3]));
}

#[test]
fn enclosed_liquid_is_skipped_without_changing_the_mesh() {
    use super::*;
    use std::sync::Arc;
    // Water, lava, ice, stone, glass and air mixed over two chunks, so liquid cells meet
    // every kind of neighbour inside a chunk, on its edges and at the world's floor.
    let ids = [
        block::WATER_STILL,
        block::WATER_STILL,
        block::WATER_STILL,
        block::WATER_MOVING,
        block::LAVA_STILL,
        block::ICE,
        block::STONE,
        block::GLASS,
        block::AIR,
    ];
    let mut terrain = Terrain::empty();
    terrain.lighting.greedy = false;
    let mut seed = 173_u32;
    for cx in 0..2 {
        let mut chunk = crate::chunk::Chunk::new();
        let c = Arc::make_mut(&mut chunk);
        for x in 0..16 {
            for z in 0..16 {
                for y in 0..12 {
                    seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    // Mostly water, as a flooded Far Lands chunk is.
                    let pick = (seed >> 16) % 24;
                    let id = ids[pick.saturating_sub(15) as usize];
                    c.set_block(IVec3::new(x, y, z), id, 0);
                }
            }
        }
        terrain.chunks.insert((cx, 0), chunk);
    }
    let (mut liquid, mut skipped) = (0, 0);
    for cx in 0..2 {
        let built = Mesh::build_chunk(&terrain, (cx, 0));
        let mut expected = Mesh::default();
        for x in 0..16 {
            for z in 0..16 {
                for y in 0..12 {
                    let pos = IVec3::new(cx * 16 + x, y, z);
                    if is_water(terrain.block(pos)) || is_lava(terrain.block(pos)) {
                        let before = expected.vertices.len();
                        expected.liquid_block(&terrain, pos);
                        liquid += 1;
                        skipped += usize::from(expected.vertices.len() == before);
                    }
                }
            }
        }
        // Debug builds add shader-pack attributes after a block is meshed; they are not compared.
        let plain = |v: &Vertex| (v.position, v.uv, v.tint, v.shade, v.mode, v.tile);
        let actual: Vec<_> = built
            .vertices
            .iter()
            .filter(|v| matches!(v.mode, 11. | 37.))
            .map(plain)
            .collect();
        let expected: Vec<_> = expected.vertices.iter().map(plain).collect();
        assert_eq!(actual, expected);
        // A face shows exactly where BlockFluid.shouldSideBeRendered says so.
        let mut faces = 0;
        for x in 0..16 {
            for z in 0..16 {
                for y in 0..12 {
                    let pos = IVec3::new(cx * 16 + x, y, z);
                    let id = terrain.block(pos);
                    if !(is_water(id) || is_lava(id)) {
                        continue;
                    }
                    for face in &FACES {
                        let n = terrain.block(pos + face.normal);
                        let same = if is_lava(id) { is_lava(n) } else { is_water(n) };
                        let solid = face.normal.y <= 0 && block::material::is_opaque_cube(n);
                        faces += usize::from(!(same || n == block::ICE || solid));
                    }
                }
            }
        }
        assert_eq!(actual.len(), faces * 4);
    }
    assert!(
        skipped > 500 && liquid - skipped > 500,
        "{skipped} of {liquid}"
    );
}

/// Better Leaves, as the Falling Leaves mod asks for it through `oxide.blocks.model`.
fn bushy(tile: u8) -> BlockModel {
    BlockModel {
        tiles: [Some(tile); 16],
        cube: true,
        rotate: true,
        cross: Some(Cross {
            size: 0.77,
            jitter: [0.45, 0.3, 0.45],
            shade: 0.85,
        }),
        hide_enclosed: true,
    }
}

#[test]
fn a_modelled_block_is_its_cube_and_its_cross() {
    let pos = IVec3::new(5, 70, 9);
    let mut terrain = fixture(&[(pos, block::LEAVES)]);
    terrain.lighting.fancy = true;
    let plain = Mesh::build(&terrain);
    assert_eq!(plain.indices.len(), 6 * 6);
    let mut mesh = Mesh::default();
    mesh.modelled_block(
        &terrain,
        &mut ColumnClimate::default(),
        pos,
        block::LEAVES,
        0,
        &bushy(200),
    );
    // Six faces and the two planes from both sides, all on the mod's tile.
    assert_eq!(mesh.vertices.len(), (6 + 4) * 4);
    assert_eq!(mesh.indices.len(), (6 + 4) * 6);
    assert!(mesh.vertices.iter().all(|v| v.atlas_tile() == 200));
    // The faces are where the game's own are, turned or not.
    for (modelled, own) in mesh.vertices[..24].iter().zip(&plain.vertices) {
        assert_eq!(modelled.position, own.position);
        assert_eq!(modelled.tint, own.tint);
    }
    let turns = (hash_fraction(position_hash(pos), 4) * 3.5) as u8;
    for (modelled, own) in mesh.vertices[..24].iter().zip(&plain.vertices) {
        let mut uv = own.uv;
        for _ in 0..turns {
            uv = [uv[1], 1. - uv[0]];
        }
        assert_eq!(modelled.uv, uv);
    }
    // The cross: 1.54 blocks wide and high about a centre within the jitter of the
    // block's own, darker than the faces, and each plane drawn from both sides.
    let cross = &mesh.vertices[24..];
    // Each vertex is the block's own corner, exact, and how far from it.
    assert!(cross.iter().all(|v| v.position == pos.as_vec3().to_array()));
    let place =
        |v: &Vertex| glam::Vec3::from_array(v.position) + glam::Vec3::from_array(v.position_low);
    let low = cross.iter().map(place).reduce(glam::Vec3::min).unwrap();
    let high = cross.iter().map(place).reduce(glam::Vec3::max).unwrap();
    assert!((high - low - glam::Vec3::splat(1.54)).abs().max_element() < 1e-4);
    let offset = (low + high) / 2. - (pos.as_vec3() + 0.5);
    assert!(offset.x.abs() <= 0.226 && offset.y.abs() <= 0.151 && offset.z.abs() <= 0.226);
    for (v, own) in cross.iter().zip(std::iter::repeat(&plain.vertices[0])) {
        for channel in 0..3 {
            assert!((v.tint[channel] - own.tint[channel] * 0.85).abs() < 1e-6);
        }
        assert_eq!(v.mode, 0.);
    }
    let corners = |quad: usize| -> Vec<[f32; 3]> {
        let mut corners: Vec<_> = cross[quad * 4..quad * 4 + 4]
            .iter()
            .map(|v| place(v).to_array())
            .collect();
        corners.sort_by(|a, b| a.partial_cmp(b).unwrap());
        corners
    };
    assert_eq!(corners(0), corners(2));
    assert_eq!(corners(1), corners(3));
    assert_ne!(corners(0), corners(1));
}

#[test]
fn a_modelled_block_shut_in_by_its_own_kind_is_not_drawn() {
    let pos = IVec3::new(5, 70, 9);
    let mut blocks = vec![(pos, block::LEAVES)];
    for face in &FACES {
        blocks.push((
            pos + face.normal,
            if face.normal.y == 0 {
                block::LEAVES
            } else {
                block::STONE
            },
        ));
    }
    let mut terrain = fixture(&blocks);
    terrain.lighting.fancy = true;
    let mut mesh = Mesh::default();
    let mut climate = ColumnClimate::default();
    mesh.modelled_block(&terrain, &mut climate, pos, block::LEAVES, 0, &bushy(200));
    assert!(mesh.vertices.is_empty());
    // Without the rule it is drawn: its cross, and the faces against the leaves beside it.
    let shown = BlockModel {
        hide_enclosed: false,
        ..bushy(200)
    };
    mesh.modelled_block(&terrain, &mut climate, pos, block::LEAVES, 0, &shown);
    assert_eq!(mesh.vertices.len(), (4 + 4) * 4);
    // A neighbour with an open side is drawn.
    mesh.vertices.clear();
    mesh.modelled_block(
        &terrain,
        &mut climate,
        pos + IVec3::X,
        block::LEAVES,
        0,
        &bushy(200),
    );
    assert!(!mesh.vertices.is_empty());
}

#[test]
fn a_model_keeps_the_blocks_own_tile_where_it_names_none() {
    let pos = IVec3::new(2, 64, 2);
    let terrain = fixture(&[(pos, block::GLASS)]);
    let model = BlockModel {
        tiles: [None; 16],
        cube: false,
        rotate: false,
        cross: Some(Cross {
            size: 0.5,
            jitter: [0.; 3],
            shade: 1.,
        }),
        hide_enclosed: false,
    };
    let mut mesh = Mesh::default();
    mesh.modelled_block(
        &terrain,
        &mut ColumnClimate::default(),
        pos,
        block::GLASS,
        0,
        &model,
    );
    // Only the cross, on glass's tile, corner to corner of the block.
    assert_eq!(mesh.vertices.len(), 16);
    assert!(mesh.vertices.iter().all(|v| v.atlas_tile() == 49));
    for v in &mesh.vertices {
        assert_eq!(v.position, pos.as_vec3().to_array());
        assert!(v.position_low.iter().all(|c| *c == 0. || *c == 1.));
    }
}

#[test]
fn a_cross_keeps_its_shape_far_from_the_origin() {
    // Where a float holds a block's place to a 256th: the planes must not be rounded to it.
    let near = IVec3::new(5, 70, 9);
    let far = IVec3::new(5 - 54_464, 70, 9 + 6_480);
    let model = bushy(200);
    let cross = |pos: IVec3| {
        let mut terrain = fixture(&[(pos, block::LEAVES)]);
        terrain.lighting.fancy = true;
        let mut mesh = Mesh::default();
        mesh.modelled_block(
            &terrain,
            &mut ColumnClimate::default(),
            pos,
            block::LEAVES,
            0,
            &model,
        );
        let offsets: Vec<[f32; 3]> = mesh.vertices[24..]
            .iter()
            .map(|v| {
                assert_eq!(v.position, pos.as_vec3().to_array());
                v.position_low
            })
            .collect();
        offsets
    };
    // The same block of the same hash would give the same offsets; another block's differ
    // only by its own jitter, never by where in the world it is.
    for offsets in [cross(near), cross(far)] {
        let low = offsets
            .iter()
            .map(|o| glam::Vec3::from_array(*o))
            .reduce(glam::Vec3::min)
            .unwrap();
        let high = offsets
            .iter()
            .map(|o| glam::Vec3::from_array(*o))
            .reduce(glam::Vec3::max)
            .unwrap();
        assert!((high - low - glam::Vec3::splat(1.54)).abs().max_element() < 1e-6);
    }
}

/// BetterLight's colours for a torch and a lit redstone torch.
fn torch_light() -> LightColors {
    LightColors::new([
        ((block::TORCH, None), [1., 0.82, 0.29]),
        ((76, None), [1., 0., 0.]),
        // One kind of wool alone, to check a colour by metadata.
        ((block::WOOL, Some(3)), [0., 0., 1.]),
    ])
}

/// The stone at `pos` as its faces are with these lights about: each face's four corners.
fn lit_faces(terrain: &Terrain, pos: IVec3, colors: Option<LightColors>) -> Vec<Vertex> {
    let mut climate = ColumnClimate([None; 256], colors.map(Arc::new));
    let mut mesh = Mesh::default();
    mesh.block_box(
        terrain,
        &mut climate,
        pos,
        terrain.block(pos),
        0,
        BoundingBox {
            min: glam::DVec3::ZERO,
            max: glam::DVec3::ONE,
        },
    );
    mesh.vertices
}

#[test]
fn corners_that_touch_a_coloured_light_take_its_colour() {
    let floor = IVec3::new(5, 64, 5);
    let mut terrain = fixture(&[
        (floor, block::STONE),
        (floor + IVec3::X, block::STONE),
        (floor + IVec3::X * 2, block::STONE),
        (floor + IVec3::Y, block::TORCH),
    ]);
    terrain.set_remote_block(floor + IVec3::Y, block::TORCH, 5);
    let plain = lit_faces(&terrain, floor, None);
    let lit = lit_faces(&terrain, floor, Some(torch_light()));
    assert_eq!(plain.len(), lit.len());
    let top = |v: &&Vertex| v.position[1] == 65.;
    // The block under the torch: every corner of its top is the torch's colour at full
    // light, by the GPU, so the hour does not change it and nothing is baked.
    for (plain, lit) in plain.iter().zip(&lit).filter(|(plain, _)| top(plain)) {
        assert_eq!(lit.tint, [1., 0.82, 0.29]);
        assert!(lit.shade < 0.);
        assert_eq!(lit.lit_shade(0, 0), 1.);
        assert_eq!(lit.lit_shade(11, 0), 1.);
        assert_eq!(lit.atlas_tile(), plain.atlas_tile());
        assert_eq!(
            (lit.position, lit.uv, lit.mode),
            (plain.position, plain.uv, plain.mode)
        );
    }
    // Its bottom corners touch no light and are as they were.
    for (plain, lit) in plain
        .iter()
        .zip(&lit)
        .filter(|(plain, _)| plain.position[1] == 64.)
    {
        assert_eq!(
            (lit.tint, lit.shade, lit.tile),
            (plain.tint, plain.shade, plain.tile)
        );
    }
    // The next block along: the two corners it shares with the torch's block glow, the far
    // two do not; and the block after that is untouched.
    let next = lit_faces(&terrain, floor + IVec3::X, Some(torch_light()));
    for v in next.iter().filter(top) {
        let near = v.position[0] == 6.;
        assert_eq!(v.tint == [1., 0.82, 0.29], near, "{:?}", v.position);
    }
    let far = lit_faces(&terrain, floor + IVec3::X * 2, Some(torch_light()));
    assert_eq!(
        far.iter().map(|v| v.tint).collect::<Vec<_>>(),
        lit_faces(&terrain, floor + IVec3::X * 2, None)
            .iter()
            .map(|v| v.tint)
            .collect::<Vec<_>>()
    );
}

#[test]
fn lights_add_up_and_follow_metadata() {
    let at = IVec3::new(5, 64, 5);
    let colors = torch_light();
    // Wool of another colour has no light; wool 3 has.
    let mut terrain = fixture(&[(at, block::STONE), (at + IVec3::Y, block::WOOL)]);
    assert!(colors.glow(&terrain, at, glam::Vec3::ONE).is_none());
    terrain.set_remote_block(at + IVec3::Y, block::WOOL, 3);
    assert_eq!(
        colors.glow(&terrain, at, glam::Vec3::ONE),
        Some(([0., 0., 1.], 1.))
    );
    // A dim blue alone would give way only in part: the share is its saturation.
    let dim = LightColors::new([((block::WOOL, None), [0.25, 0.25, 0.375])]);
    let (glow, share) = dim.glow(&terrain, at, glam::Vec3::ONE).unwrap();
    assert_eq!(glow, [0.25, 0.25, 0.375]);
    assert_eq!(share, 0.5);
    // Two torches at one corner: past one in green, the sum is brought back toward one.
    let mut terrain = fixture(&[
        (at, block::STONE),
        (at + IVec3::Y, block::TORCH),
        (at + IVec3::new(1, 1, 0), block::TORCH),
    ]);
    terrain.set_remote_block(at + IVec3::Y, block::TORCH, 5);
    let (glow, share) = colors
        .glow(&terrain, at, glam::Vec3::new(1., 1., 0.))
        .unwrap();
    let sum = glam::Vec3::new(2., 1.64, 0.58);
    let length = (sum.length() - 1.) * 0.3 + 1.;
    assert!(
        (glam::Vec3::from_array(glow) - sum / length)
            .abs()
            .max_element()
            < 1e-6
    );
    assert_eq!(share, 1.);
    // A corner half way up a block looks at the blocks half a block either side of it.
    assert!(
        colors
            .glow(&terrain, at, glam::Vec3::new(0., 0.5, 0.))
            .is_some()
    );
    assert!(
        colors
            .glow(&terrain, at, glam::Vec3::new(0., 0., 0.))
            .is_none()
    );
}

#[test]
fn a_dim_light_is_baked_with_the_corners_own_light() {
    let at = IVec3::new(5, 64, 5);
    let mut terrain = fixture(&[(at, block::STONE), (at + IVec3::Y, block::WOOL)]);
    terrain.set_remote_block(at + IVec3::Y, block::WOOL, 0);
    let dim = || LightColors::new([((block::WOOL, None), [0.25, 0.25, 0.375])]);
    let plain = lit_faces(&terrain, at, None);
    for sky in [0, 11] {
        terrain.lighting.sky_subtracted = sky;
        let lit = lit_faces(&terrain, at, Some(dim()));
        // A side face: its top corners touch the wool.
        let (plain, lit) = plain
            .iter()
            .zip(&lit)
            .find(|(plain, _)| plain.position == [6., 65., 6.] && plain.uv[1] == 0.)
            .unwrap();
        // Half the corner's own light at this hour and half the glow, with no more light
        // to come from the GPU.
        let own = plain.lit_shade(sky, 0);
        assert_eq!(lit.shade, 1.);
        assert_eq!(lit.tile, plain.atlas_tile());
        for channel in 0..3 {
            let expected = own * 0.5 + [0.25, 0.25, 0.375][channel] * 0.5;
            assert!((lit.tint[channel] - expected).abs() < 1e-6);
        }
    }
}

#[test]
fn sections_near_a_coloured_light_are_meshed_block_by_block() {
    let colors = torch_light();
    let mut blocks = Vec::new();
    for x in 0..16 {
        for z in 0..16 {
            blocks.push((IVec3::new(x, 40, z), block::STONE));
            blocks.push((IVec3::new(x + 16, 40, z), block::STONE));
        }
    }
    let mut terrain = fixture(&blocks);
    assert!(!colors.near_section(&terrain, (0, 0), 2));
    // A torch in the chunk beside it, against the border, and one section up.
    terrain.set_remote_block(IVec3::new(16, 48, 3), block::TORCH, 5);
    assert!(colors.near_section(&terrain, (1, 0), 3));
    assert!(
        colors.near_section(&terrain, (0, 0), 3),
        "across the chunk's side"
    );
    assert!(
        colors.near_section(&terrain, (1, 0), 2),
        "from the section above"
    );
    assert!(!colors.near_section(&terrain, (1, 0), 1));
    assert!(!colors.near_section(&terrain, (0, 0), 0));
}
