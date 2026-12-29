use super::*;
use crate::chunk::Chunk;
use std::sync::Arc;

/// One unit face's four corners as raw bits: position, UV, tint, shade,
/// mode and tile. Debug shader-pack attributes are not compared.
type Record = Vec<u32>;

fn record(corners: impl Iterator<Item = (Vec3, [f32; 2], Vertex)>) -> Record {
    let mut out = Vec::new();
    for (p, uv, v) in corners {
        out.extend(p.to_array().map(f32::to_bits));
        out.extend(uv.map(f32::to_bits));
        out.extend(v.tint.map(f32::to_bits));
        out.extend([v.shade.to_bits(), v.mode.to_bits(), v.tile]);
        out.extend(v.position_low.map(f32::to_bits));
    }
    out
}

/// Splits every axis-aligned quad with whole-block corners into unit
/// faces, keeping corner order and repeating UVs per block, so a merged
/// mesh and a per-block mesh can be compared face by face.
fn unit_faces(mesh: &Mesh) -> Vec<Record> {
    let mut faces = Vec::new();
    for (quad, indices) in mesh
        .vertices
        .as_chunks::<4>()
        .0
        .iter()
        .zip(mesh.indices.as_chunks::<6>().0)
    {
        let base = indices[0];
        assert_eq!(
            indices.map(|i| i - base),
            [0, 1, 2, 0, 2, 3],
            "quads are emitted as two triangles"
        );
        let points = quad.map(|v| Vec3::from_array(v.position));
        let min = points.into_iter().reduce(Vec3::min).unwrap();
        let size = points.into_iter().reduce(Vec3::max).unwrap() - min;
        let whole = |v: Vec3| v == v.round();
        let flat = (0..3).filter(|&a| size[a] == 0.).count() == 1;
        // A proper rectangle: each corner of the box appears exactly once.
        let rectangle = flat && {
            let mut seen = [false; 4];
            points.iter().all(|p| {
                let at_edges = (0..3).all(|a| p[a] == min[a] || p[a] == min[a] + size[a]);
                let bits: Vec<bool> = (0..3)
                    .filter(|&a| size[a] > 0.)
                    .map(|a| p[a] != min[a])
                    .collect();
                let slot = usize::from(bits[0]) | usize::from(bits[1]) << 1;
                at_edges && !std::mem::replace(&mut seen[slot], true)
            })
        };
        if !(rectangle && whole(min) && whole(size)) {
            faces.push(record(
                quad.iter()
                    .map(|v| (Vec3::from_array(v.position), v.uv, *v)),
            ));
            continue;
        }
        let axes: Vec<usize> = (0..3).filter(|&a| size[a] > 0.).collect();
        let (a1, a2) = (axes[0], axes[1]);
        // UVs are affine in position: find the rate along each axis.
        let rate = |axis: usize| {
            let k = (0..4)
                .find(|&k| points[k][axis] != points[0][axis])
                .unwrap();
            let other = if axis == a1 { a2 } else { a1 };
            let j = (0..4)
                .find(|&j| {
                    points[j][other] == points[k][other] && points[j][axis] != points[k][axis]
                })
                .unwrap();
            let d = points[k][axis] - points[j][axis];
            [0, 1].map(|c| (quad[k].uv[c] - quad[j].uv[c]) / d)
        };
        let (r1, r2) = (rate(a1), rate(a2));
        let uv_at = |q: Vec3| {
            let (d1, d2) = (q[a1] - points[0][a1], q[a2] - points[0][a2]);
            [0, 1].map(|c| quad[0].uv[c] + d1 * r1[c] + d2 * r2[c])
        };
        for i in 0..size[a1] as i32 {
            for j in 0..size[a2] as i32 {
                let corners = (0..4).map(|k| {
                    let mut q = points[k];
                    q[a1] = min[a1] + i as f32 + (points[k][a1] - min[a1]) / size[a1];
                    q[a2] = min[a2] + j as f32 + (points[k][a2] - min[a2]) / size[a2];
                    q
                });
                let corners: Vec<Vec3> = corners.collect();
                let uvs: Vec<[f32; 2]> = corners.iter().map(|&q| uv_at(q)).collect();
                let low = [0, 1].map(|c| {
                    uvs.iter()
                        .map(|uv| uv[c])
                        .fold(f32::INFINITY, f32::min)
                        .floor()
                });
                faces.push(record((0..4).map(|k| {
                    (
                        corners[k],
                        [uvs[k][0] - low[0], uvs[k][1] - low[1]],
                        quad[k],
                    )
                })));
            }
        }
    }
    faces.sort();
    faces
}

/// Per-block and greedy meshes of one column; greedy as plain quads.
fn meshes(terrain: &Terrain, key: (i32, i32)) -> (Mesh, Mesh) {
    let mut snapshot = terrain.meshing_snapshot(key);
    snapshot.lighting.greedy = false;
    let legacy = Mesh::build_chunk(&snapshot, key);
    snapshot.lighting.greedy = true;
    PLAIN_QUADS.set(true);
    let greedy = Mesh::build_chunk(&snapshot, key);
    PLAIN_QUADS.set(false);
    (legacy, greedy)
}

/// What each block cell of every axis-aligned triangle shows at one
/// off-centre point: tile, light, tint, mode and the texel drawn there.
/// Other triangles are kept whole. Equal results mean equal pixels up to
/// rasterization of the triangle edges themselves.
fn coverage(mesh: &Mesh) -> Vec<Vec<i64>> {
    let mut out = Vec::new();
    for triangle in mesh.indices.as_chunks::<3>().0 {
        let v = triangle.map(|i| mesh.vertices[i as usize]);
        let p = v.map(|v| glam::DVec3::from_array(v.position.map(f64::from)));
        let normal = (p[1] - p[0]).cross(p[2] - p[0]);
        let Some(axis) = (0..3).find(|&a| normal[a].abs() == normal.abs().element_sum()) else {
            // As drawn natively: a shader pack's inputs are filled in only where a pack
            // draws the terrain, which is where meshing is not greedy.
            #[cfg(debug_assertions)]
            let v = v.map(|mut v| {
                v.prism = Default::default();
                v
            });
            out.push(
                v.iter()
                    .flat_map(|v| {
                        bytemuck::cast_slice::<_, u32>(std::slice::from_ref(v))
                            .iter()
                            .map(|&b| i64::from(b))
                    })
                    .collect(),
            );
            continue;
        };
        let (u, w) = ((axis + 1) % 3, (axis + 2) % 3);
        let lo = p.iter().copied().reduce(glam::DVec3::min).unwrap().floor();
        let hi = p.iter().copied().reduce(glam::DVec3::max).unwrap().ceil();
        let area = normal[axis];
        let mut lit: Vec<i64> = v
            .iter()
            .flat_map(|v| [i64::from(v.shade.to_bits()), i64::from(v.tile)])
            .collect();
        lit.sort();
        lit.dedup();
        for i in lo[u] as i64..hi[u] as i64 {
            for j in lo[w] as i64..hi[w] as i64 {
                let mut q = p[0];
                q[u] = i as f64 + 0.414_213_56;
                q[w] = j as f64 + 0.577_215_66;
                // Barycentric weights in the triangle's plane.
                let weight = |a: glam::DVec3, b: glam::DVec3| (b - a).cross(q - a)[axis] / area;
                let l = [weight(p[1], p[2]), weight(p[2], p[0]), weight(p[0], p[1])];
                if l.iter().any(|&l| l < 0.) {
                    continue;
                }
                let uv = [0, 1].map(|c| (0..3).map(|k| l[k] * f64::from(v[k].uv[c])).sum::<f64>());
                let mut record = vec![
                    axis as i64,
                    i64::from(normal[axis] > 0.),
                    i,
                    j,
                    (p[0][axis] * 16.).round() as i64,
                    i64::from(v[0].mode.to_bits()),
                ];
                record.extend(v[0].tint.map(|t| i64::from(t.to_bits())));
                record.extend(uv.map(|t| ((t - t.floor()) * 16.).floor() as i64));
                record.extend(&lit);
                out.push(record);
            }
        }
    }
    out.sort();
    out
}

/// Asserts that no long edge passes another face's corner. Edges shared
/// by two triangles are interior to a surface; the rest meet other faces.
fn assert_no_t_junctions(mesh: &Mesh) {
    let key = |p: [f32; 3]| p.map(f32::to_bits);
    let points: std::collections::HashSet<[u32; 3]> = mesh
        .vertices
        .iter()
        .filter(|v| v.position_low == [0.; 3])
        .map(|v| key(v.position))
        .collect();
    let mut edges = std::collections::HashMap::<([u32; 3], [u32; 3]), u32>::new();
    for t in mesh.indices.as_chunks::<3>().0 {
        for k in 0..3 {
            let (a, b) = (
                key(mesh.vertices[t[k] as usize].position),
                key(mesh.vertices[t[(k + 1) % 3] as usize].position),
            );
            *edges.entry((a.min(b), a.max(b))).or_default() += 1;
        }
    }
    for (&(a, b), &count) in &edges {
        let [a, b] = [a, b].map(|p| Vec3::from_array(p.map(f32::from_bits)));
        let along: Vec<usize> = (0..3).filter(|&i| a[i] != b[i]).collect();
        if count != 1 || along.len() != 1 || a != a.round() || b != b.round() {
            continue;
        }
        let axis = along[0];
        let (from, to) = (a[axis].min(b[axis]) as i32, a[axis].max(b[axis]) as i32);
        for t in from + 1..to {
            let mut q = a;
            q[axis] = t as f32;
            assert!(
                !points.contains(&key(q.to_array())),
                "T-junction at {q} on edge {a}..{b}"
            );
        }
    }
}

fn whole_mesh(terrain: &Terrain, greedy: bool) -> Mesh {
    let mut terrain_copy = Terrain::empty();
    terrain_copy.lighting = terrain.lighting.clone();
    terrain_copy.lighting.greedy = greedy;
    terrain_copy.chunks = terrain.chunks.clone();
    Mesh::build(&terrain_copy)
}

fn assert_watertight_and_equal(terrain: &Terrain) {
    let greedy = whole_mesh(terrain, true);
    let legacy = whole_mesh(terrain, false);
    assert_no_t_junctions(&greedy);
    assert_no_t_junctions(&legacy);
    assert_eq!(coverage(&greedy), coverage(&legacy));
}

fn assert_same_faces(terrain: &Terrain) -> (usize, usize) {
    let (mut legacy_quads, mut greedy_quads) = (0, 0);
    for &key in terrain.chunks.keys() {
        let (legacy, greedy) = meshes(terrain, key);
        let expected = unit_faces(&legacy);
        assert_eq!(unit_faces(&greedy), expected, "chunk {key:?}");
        legacy_quads += legacy.indices.len() / 6;
        greedy_quads += greedy.indices.len() / 6;
    }
    (legacy_quads, greedy_quads)
}

/// A small deterministic generator for fuzzed scenes.
struct Lcg(u64);
impl Lcg {
    fn next(&mut self) -> u32 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (self.0 >> 33) as u32
    }
    fn below(&mut self, n: u32) -> u32 {
        self.next() % n
    }
}

fn fuzzed(seed: u64, smooth: bool, fancy: bool) -> Terrain {
    let mut rng = Lcg(seed);
    let mut terrain = Terrain::empty();
    terrain.lighting.smooth = smooth;
    terrain.lighting.fancy = fancy;
    let others = [
        block::AIR,
        block::AIR,
        block::AIR,
        block::GLASS,
        block::LEAVES,
        block::WATER_STILL,
        block::SLAB,
        block::SNOW,
        block::TORCH,
        block::TALL_GRASS,
        block::CHEST,
        block::ICE,
        block::SOULSAND,
    ];
    for cx in -1..=1 {
        for cz in -1..=1 {
            let mut chunk = Chunk::new();
            let c = Arc::make_mut(&mut chunk);
            // Uneven light so smooth corners differ and faces stay apart.
            for byte in c.sky_light.inner.iter_mut().chain(&mut c.block_light.inner) {
                *byte = if rng.below(4) == 0 {
                    rng.below(256) as u8
                } else {
                    0xff
                };
            }
            for x in 0..16 {
                for z in 0..16 {
                    for y in 0..20 {
                        let roll = rng.below(10);
                        let id = if roll < 3 {
                            CANDIDATES[rng.below(CANDIDATES.len() as u32) as usize]
                        } else if roll < 7 {
                            // Runs of one block, so merging is exercised.
                            [block::STONE, block::GRASS, block::DIRT][(x / 6) as usize % 3]
                        } else {
                            others[rng.below(others.len() as u32) as usize]
                        };
                        let meta = rng.below(16) as u8;
                        let meta = if id == block::GRASS { 0 } else { meta };
                        c.set_block(IVec3::new(x, y, z), id, meta);
                    }
                }
            }
            terrain.chunks.insert((cx, cz), chunk);
        }
    }
    terrain
}

#[test]
fn merged_faces_match_per_block() {
    for (seed, smooth, fancy) in [(1, true, true), (2, false, true), (3, true, false)] {
        let terrain = fuzzed(seed, smooth, fancy);
        let (legacy, greedy) = assert_same_faces(&terrain);
        assert!(greedy < legacy, "seed {seed}: {greedy} vs {legacy} quads");
    }
}

#[test]
fn generated_terrain_matches_and_merges() {
    let mut terrain = Terrain::generate(173, (0, 0), 1);
    for smooth in [true, false] {
        terrain.lighting.smooth = smooth;
        let (legacy, greedy) = assert_same_faces(&terrain);
        assert!(
            greedy * 10 < legacy * 9,
            "smooth {smooth}: {greedy} vs {legacy} quads"
        );
    }
}

#[test]
fn every_candidate_matches() {
    for id in CANDIDATES {
        assert!(mergeable(id), "{id} is an opaque cube");
        for meta in 0..16 {
            let mut terrain = Terrain::empty();
            let mut chunk = Chunk::new();
            for x in 3..6 {
                Arc::make_mut(&mut chunk).set_block(IVec3::new(x, 40, 7), id, meta);
            }
            Arc::make_mut(&mut chunk).set_block(IVec3::new(9, 40, 7), id, meta);
            terrain.chunks.insert((0, 0), chunk);
            assert_same_faces(&terrain);
        }
    }
    for id in [
        block::LEAVES,
        block::GLASS,
        block::CHEST,
        block::SOULSAND,
        block::ICE,
    ] {
        assert!(!mergeable(id), "{id} keeps its own path");
    }
}

#[test]
fn flat_layer_is_one_quad_per_side() {
    let mut terrain = Terrain::empty();
    let mut chunk = Chunk::new();
    for x in 0..16 {
        for z in 0..16 {
            Arc::make_mut(&mut chunk).set_block(IVec3::new(x, 40, z), block::STONE, 0);
        }
    }
    terrain.chunks.insert((0, 0), chunk);
    terrain.lighting.smooth = false;
    let (legacy, greedy) = meshes(&terrain, (0, 0));
    assert_eq!(legacy.indices.len() / 6, 256 * 2 + 64);
    // Top, bottom and the four 16×1 sides (no neighbours are loaded).
    assert_eq!(greedy.indices.len() / 6, 6);
    let top = greedy
        .vertices
        .as_chunks::<4>()
        .0
        .iter()
        .find(|q| q.iter().all(|v| v.position[1] == 41.))
        .unwrap();
    assert!(
        top.iter()
            .all(|v| v.uv.iter().all(|&u| u == 0. || u == 16.))
    );
    assert_eq!(unit_faces(&greedy), unit_faces(&legacy));
}

#[test]
fn merges_stay_within_sections() {
    let mut terrain = Terrain::empty();
    terrain.lighting.smooth = false;
    for cx in [-1, 0] {
        let mut chunk = Chunk::new();
        for x in 0..16 {
            // A column of stone crossing the section boundary at y = 16.
            for y in 12..20 {
                Arc::make_mut(&mut chunk).set_block(IVec3::new(cx * 16 + x, y, 0), 1, 0);
            }
        }
        terrain.chunks.insert((cx, 0), chunk);
    }
    let (legacy, greedy) = meshes(&terrain, (0, 0));
    assert_eq!(unit_faces(&greedy), unit_faces(&legacy));
    // Two sections, each with ±Z sides, a top or bottom, and a +X end; the
    // -X side touches the loaded neighbour's stone and is hidden.
    let quads = greedy.indices.len() / 6;
    assert_eq!(quads, 2 * 4, "{quads}");
    assert!(
        !greedy
            .vertices
            .as_chunks::<4>()
            .0
            .iter()
            .any(|q| q.iter().all(|v| v.position[0] == 0.))
    );
    // With the neighbour unloaded, its side shows again.
    terrain.chunks.remove(&(-1, 0));
    let (legacy, greedy) = meshes(&terrain, (0, 0));
    assert_eq!(unit_faces(&greedy), unit_faces(&legacy));
    assert_eq!(greedy.indices.len() / 6, 2 * 5);
}

#[test]
fn neighbour_opacity_hides_faces() {
    let mut terrain = Terrain::empty();
    let mut chunk = Chunk::new();
    let c = Arc::make_mut(&mut chunk);
    for (x, id) in [
        (1, block::STONE),
        (2, block::GLASS),
        (3, block::STONE),
        (4, block::WATER_STILL),
        (5, block::STONE),
        (6, block::STONE),
    ] {
        c.set_block(IVec3::new(x, 30, 8), id, 0);
    }
    terrain.chunks.insert((0, 0), chunk);
    let (legacy, greedy) = meshes(&terrain, (0, 0));
    assert_eq!(unit_faces(&greedy), unit_faces(&legacy));
    let toward = |x: f32| {
        greedy
            .vertices
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|q| q.iter().all(|v| v.position[0] == x) && q[0].mode == 0.)
            .count()
    };
    // Stone shows a face to glass and water but not to stone.
    assert_eq!(toward(2.), 1);
    assert_eq!(toward(5.), 1);
    assert_eq!(toward(6.), 0);
}

#[test]
fn grass_sides_and_tints_stay_per_block() {
    let mut terrain = Terrain::generate(173, (0, 0), 0);
    let chunk = Arc::make_mut(terrain.chunks.get_mut(&(0, 0)).unwrap());
    for x in 0..16 {
        chunk.set_block(IVec3::new(x, 100, 3), block::GRASS, 0);
        if x % 2 == 0 {
            chunk.set_block(IVec3::new(x, 101, 3), block::SNOW, 0);
        }
    }
    assert_same_faces(&terrain);
}

/// Seed-173 Beta terrain with caves and column skylight, 7×7 chunks.
fn beta_fixture() -> Terrain {
    let generator = crate::generation::Generator::new(173);
    let mut terrain = Terrain::empty();
    terrain.lighting.climate = Arc::new(crate::biome::Climate::new(173));
    for cx in -3..=3 {
        for cz in -3..=3 {
            terrain.chunks.insert((cx, cz), generator.chunk(cx, cz));
        }
    }
    terrain
}

#[test]
fn beta_terrain_matches_per_block_faces() {
    let terrain = beta_fixture();
    let (legacy, greedy) = assert_same_faces(&terrain);
    assert!(greedy * 2 < legacy, "{greedy} vs {legacy} quads");
}

#[test]
#[ignore = "manual CPU timing; run in release with --nocapture and --test-threads=1"]
fn meshing_benchmark() {
    let mut terrain = beta_fixture();
    for smooth in [true, false] {
        terrain.lighting.smooth = smooth;
        let mut results = Vec::new();
        for greedy in [false, true] {
            terrain.lighting.greedy = greedy;
            let snapshots: Vec<_> = terrain
                .chunks
                .keys()
                .map(|&key| (key, terrain.meshing_snapshot(key)))
                .collect();
            let mut times = Vec::new();
            let (mut triangles, mut vertices, mut bytes, mut stats) =
                (0, 0, 0, GreedyStats::default());
            for run in 0..7 {
                let start = std::time::Instant::now();
                let mut meshed = Vec::new();
                for (key, snapshot) in &snapshots {
                    meshed.push(
                        crate::mesh::mesh_sections(
                            snapshot,
                            *key,
                            crate::terrain::ALL_SECTIONS,
                            || false,
                        )
                        .unwrap(),
                    );
                }
                times.push(start.elapsed().as_secs_f64() * 1000.);
                if run == 0 {
                    for section in meshed.iter().flatten() {
                        let opaque = &section.prepared.opaque;
                        triangles += opaque.indices.len() / 3;
                        vertices += opaque.vertices.len();
                        bytes += section.prepared.bytes();
                        stats += section.greedy;
                    }
                }
                std::hint::black_box(meshed);
            }
            times.sort_by(f64::total_cmp);
            println!(
                "smooth={smooth} greedy={greedy} chunks={} median={:.2}ms min={:.2}ms \
                     opaque_triangles={triangles} vertices={vertices} upload_bytes={bytes} \
                     cube_faces={} cube_quads={}",
                snapshots.len(),
                times[3],
                times[0],
                stats.faces,
                stats.quads,
            );
            results.push((times[3], triangles, vertices, bytes));
        }
        let [(t0, q0, v0, b0), (t1, q1, v1, b1)] = [results[0], results[1]];
        let change = |a: f64, b: f64| (b / a - 1.) * 100.;
        println!(
            "smooth={smooth}: time {:+.1}%, triangles {:+.1}%, vertices {:+.1}%, \
                 upload bytes {:+.1}%",
            change(t0, t1),
            change(q0 as f64, q1 as f64),
            change(v0 as f64, v1 as f64),
            change(b0 as f64, b1 as f64),
        );
    }
}

#[test]
fn split_edges_leave_no_t_junctions() {
    assert_watertight_and_equal(&fuzzed(4, true, true));
    assert_watertight_and_equal(&fuzzed(5, false, false));
    assert_watertight_and_equal(&beta_fixture());
}

#[test]
fn floor_step_splits_only_touching_edges() {
    let mut terrain = Terrain::empty();
    terrain.lighting.smooth = false;
    let mut chunk = Chunk::new();
    for x in 2..14 {
        for z in 2..14 {
            Arc::make_mut(&mut chunk).set_block(IVec3::new(x, 40, z), block::STONE, 0);
        }
    }
    // One block on the floor: its walls meet the floor's top inside the
    // merged rectangles, so their corners must be on those edges.
    Arc::make_mut(&mut chunk).set_block(IVec3::new(7, 41, 7), block::DIRT, 0);
    terrain.chunks.insert((0, 0), chunk);
    assert_watertight_and_equal(&terrain);
    // Unsplit quads do have T-junctions here, so the check is not vacuous.
    PLAIN_QUADS.set(true);
    let plain = whole_mesh(&terrain, true);
    PLAIN_QUADS.set(false);
    let caught = std::panic::catch_unwind(|| assert_no_t_junctions(&plain));
    assert!(
        caught.is_err(),
        "plain quads should fail the T-junction check"
    );
    let mesh = whole_mesh(&terrain, true);
    let legacy = whole_mesh(&terrain, false);
    assert!(
        mesh.indices.len() * 3 < legacy.indices.len(),
        "{} vs {} indices",
        mesh.indices.len(),
        legacy.indices.len()
    );
}

/// Seed-173 terrain around chunk (cx, cz) with its light spread, as a loaded world has it.
fn lit_fixture(cx: i32, cz: i32, radius: i32) -> Terrain {
    let generator = crate::generation::Generator::new(173);
    let mut terrain = Terrain::empty();
    terrain.lighting.climate = Arc::new(crate::biome::Climate::new(173));
    for x in cx - radius..=cx + radius {
        for z in cz - radius..=cz + radius {
            terrain.chunks.insert((x, z), generator.chunk(x, z));
        }
    }
    let columns: Vec<IVec3> = terrain
        .chunks
        .keys()
        .flat_map(|&(x, z)| (0..256).map(move |i| IVec3::new(x * 16 + i / 16, 0, z * 16 + i % 16)))
        .collect();
    terrain.relight_changed(&columns, &mut Default::default());
    terrain
}

#[test]
#[ignore = "manual CPU timing; run in release with --nocapture and --test-threads=1"]
fn far_lands_meshing_benchmark() {
    for (name, cx) in [("ordinary", 0), ("far lands", 12_551_000 / 16)] {
        let mut terrain = lit_fixture(cx, 0, 3);
        for smooth in [true, false] {
            terrain.lighting.smooth = smooth;
            // The inner 5x5, whose neighbours are all loaded.
            let snapshots: Vec<_> = terrain
                .chunks
                .keys()
                .filter(|&&(x, z)| (x - cx).abs() <= 2 && z.abs() <= 2)
                .map(|&key| (key, terrain.meshing_snapshot(key)))
                .collect();
            let mut phases = [[0.; 7]; 4];
            let (mut triangles, mut vertices, mut bytes, mut stats) =
                (0, 0, 0, GreedyStats::default());
            let mut blocks = 0;
            // `run` indexes each phase's samples.
            #[allow(clippy::needless_range_loop)]
            for run in 0..7 {
                let ms = |t: std::time::Instant| t.elapsed().as_secs_f64() * 1000.;
                for (key, snapshot) in &snapshots {
                    let chunk = &snapshot.chunks[key];
                    let mut climate = ColumnClimate::default();
                    for section in 0..crate::terrain::SECTIONS {
                        let t = std::time::Instant::now();
                        let mut rects = Vec::new();
                        append_section(&mut rects, snapshot, *key, section, &mut climate, None);
                        phases[0][run] += ms(t);
                        std::hint::black_box(rects);
                        let t = std::time::Instant::now();
                        let mut mesh = Mesh::default();
                        let greedy = mesh.append_chunk_cancellable(
                            snapshot,
                            *key,
                            section * 16..section * 16 + 16,
                            &mut climate,
                            &|| false,
                        );
                        phases[1][run] += ms(t);
                        let t = std::time::Instant::now();
                        let prepared = crate::mesh::PreparedChunk::new(&mesh);
                        phases[2][run] += ms(t);
                        let t = std::time::Instant::now();
                        std::hint::black_box(crate::render_scene::Visibility::of_section(
                            chunk, section, false,
                        ));
                        phases[3][run] += ms(t);
                        if run == 0 {
                            triangles += prepared.opaque.indices.len() / 3;
                            vertices += prepared.opaque.vertices.len();
                            bytes += prepared.bytes();
                            stats += greedy;
                        }
                    }
                    if run == 0 {
                        blocks += chunk.block.iter().filter(|&&id| id != 0).count();
                    }
                }
            }
            let median = phases.map(|mut p| {
                p.sort_by(f64::total_cmp);
                p[3] / snapshots.len() as f64
            });
            let n = snapshots.len();
            println!(
                "{name} smooth={smooth} chunks={n} per chunk: greedy_scan={:.3}ms \
                 mesh_total={:.3}ms prepare={:.3}ms visibility={:.3}ms | triangles={} \
                 vertices={} bytes={} faces={} quads={} blocks={}",
                median[0],
                median[1],
                median[2],
                median[3],
                triangles / n,
                vertices / n,
                bytes / n,
                stats.faces as usize / n,
                stats.quads as usize / n,
                blocks / n,
            );
        }
    }
}

/// Fast leaves without a hole hide what is against them: every face left out for them lies
/// flat against such a leaf, and every other is as it was.
#[test]
fn only_what_whole_leaves_cover_is_left_out() {
    use super::super::WHOLE_LEAVES;
    let mut left_out = 0;
    for seed in 10..18 {
        for greedy in [true, false] {
            let terrain = fuzzed(seed, seed % 2 == 0, false);
            WHOLE_LEAVES.set(Some(false));
            let all = coverage(&whole_mesh(&terrain, greedy));
            WHOLE_LEAVES.set(Some(true));
            let shown = coverage(&whole_mesh(&terrain, greedy));
            WHOLE_LEAVES.set(None);
            // Both are in order: what is not in one after the other has been left out.
            let mut shown = shown.into_iter().peekable();
            for face in all {
                if shown.next_if_eq(&face).is_some() {
                    continue;
                }
                let [axis, up, u, w, plane] = face[..5].try_into().unwrap();
                assert_eq!(plane % 16, 0, "it is flat against the next block");
                let mut leaf = IVec3::ZERO;
                leaf[axis as usize] = (plane / 16 - 1 + up) as i32;
                leaf[(axis as usize + 1) % 3] = u as i32;
                leaf[(axis as usize + 2) % 3] = w as i32;
                assert_eq!(terrain.block(leaf), block::LEAVES, "nothing hides {face:?}");
                let mut behind = leaf;
                behind[axis as usize] -= if up == 1 { 1 } else { -1 };
                assert_ne!(terrain.block(behind), block::LEAVES);
                left_out += 1;
            }
            assert_eq!(shown.next(), None, "a face is not as it was");
            // In Fancy they are seen through, whatever the tiles.
            let fancy = fuzzed(seed, true, true);
            let expected = coverage(&whole_mesh(&fancy, greedy));
            WHOLE_LEAVES.set(Some(true));
            assert_eq!(coverage(&whole_mesh(&fancy, greedy)), expected);
            WHOLE_LEAVES.set(None);
        }
    }
    assert!(left_out > 1000, "{left_out} left out");
}
