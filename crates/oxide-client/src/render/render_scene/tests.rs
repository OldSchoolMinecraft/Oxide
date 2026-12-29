use super::*;
use crate::mesh::Vertex;
fn triangle(z: f32) -> WaterSource {
    WaterSource::new(Mesh {
        vertices: [[0., 0., z], [1., 0., z], [0., 1., z]]
            .map(|position| Vertex {
                #[cfg(debug_assertions)]
                prism: Default::default(),
                position_low: [0.; 3],
                position,
                uv: [0.; 2],
                tint: [1.; 3],
                shade: 1.,
                mode: 11.,
                tile: 205,
            })
            .into(),
        indices: vec![0, 1, 2],
    })
}
fn view() -> Frustum {
    Frustum::new(Mat4::perspective_rh(1.2, 1., 0.1, 100.))
}
fn section_of(fill: impl Fn(usize, usize, usize) -> u8) -> crate::chunk::Chunk {
    let mut chunk = crate::chunk::Chunk::new();
    let c = std::sync::Arc::make_mut(&mut chunk);
    for x in 0..16 {
        for y in 0..16 {
            for z in 0..16 {
                c.set_block(
                    glam::IVec3::new(x, y, z),
                    fill(x as usize, y as usize, z as usize),
                    0,
                );
            }
        }
    }
    std::sync::Arc::unwrap_or_clone(chunk)
}
#[test]
fn section_graph_joins_through_clear_blocks() {
    use crate::block;
    assert_eq!(
        Visibility::of_section(&section_of(|_, _, _| 0), 0, false),
        Visibility::OPEN
    );
    assert_eq!(
        Visibility::of_section(&section_of(|_, _, _| block::STONE), 0, false),
        Visibility::CLOSED
    );
    // A stone wall at x = 8 splits the -X side from the +X side.
    let wall = Visibility::of_section(
        &section_of(|x, _, _| if x == 8 { block::STONE } else { 0 }),
        0,
        false,
    );
    assert!(!wall.connects(0, 1));
    assert!(wall.connects(0, 2) && wall.connects(1, 3) && wall.connects(4, 5));
    // A tunnel along z through solid stone joins only -Z and +Z.
    let tunnel = Visibility::of_section(
        &section_of(|x, y, _| if (x, y) == (7, 7) { 0 } else { block::STONE }),
        0,
        false,
    );
    assert!(tunnel.connects(4, 5));
    assert!(!tunnel.connects(4, 3) && !tunnel.connects(0, 1));
    // Leaves and glass do not block sight.
    let leaves = Visibility::of_section(
        &section_of(|x, _, _| if x == 8 { block::LEAVES } else { 0 }),
        0,
        false,
    );
    assert!(leaves.connects(0, 1));
    // Fast's do, where they have no hole.
    let whole = Visibility::of_section(
        &section_of(|x, _, _| if x == 8 { block::LEAVES } else { 0 }),
        0,
        true,
    );
    assert!(!whole.connects(0, 1));
}
#[test]
fn walk_stops_at_closed_sections() {
    let mut walk = SectionWalk::default();
    let camera = glam::DVec3::new(8., 72., 8.);
    // Solid sections below the camera's section hide everything under them.
    let mut graph = [Visibility::OPEN; crate::terrain::SECTIONS];
    graph[3] = Visibility::CLOSED;
    let graphs = (-2..=2)
        .flat_map(|x| (-2..=2).map(move |z| ((x, z), graph)))
        .collect();
    assert!(walk.run(camera, 2, &graphs, 0, |_| true));
    assert!(walk.reached(((0, 0), 4)) && walk.reached(((2, 2), 7)));
    assert!(
        walk.reached(((0, 0), 3)),
        "the closed section itself is seen"
    );
    assert!(!walk.reached(((0, 0), 2)) && !walk.reached(((1, 0), 1)));
    // Out of view sections are not entered.
    let none = BTreeMap::new();
    assert!(walk.run(camera, 2, &none, 1, |(key, _)| key.0 >= 0));
    assert!(walk.reached(((2, -2), 0)) && !walk.reached(((-1, 0), 4)));
    // Beyond the radius, and above the world, nothing is culled.
    assert!(walk.reached(((9, 9), 0)));
    assert!(!walk.run(glam::DVec3::new(0., 140., 0.), 2, &none, 1, |_| true));
}
#[test]
fn walk_reads_column_graphs() {
    // A distinct graph per column, including columns outside the window.
    let graph =
        |(x, z): ChunkPos| [Visibility(((x + 8) * 17 + z + 8) as u64); crate::terrain::SECTIONS];
    let mut graphs: BTreeMap<_, _> = (-8..=8)
        .flat_map(|x| (-8..=8).map(move |z| ((x, z), graph((x, z)))))
        .collect();
    graphs.remove(&(2, 1));
    let mut walk = SectionWalk::default();
    // Column (1, 2); a radius of 2 covers x -1..=3 and z 0..=4.
    assert!(walk.run(glam::DVec3::new(24., 40., 40.), 2, &graphs, 0, |_| false));
    for x in -1..=3 {
        for z in 0..=4 {
            let index = walk.index((x, z), 0).unwrap() / crate::terrain::SECTIONS;
            let expected = if (x, z) == (2, 1) {
                [Visibility::OPEN; crate::terrain::SECTIONS]
            } else {
                graph((x, z))
            };
            assert_eq!(walk.graphs[index], expected, "column ({x}, {z})");
        }
    }
    assert_eq!(walk.graphs.len(), 25);
}
#[test]
fn frustum_rejects_outside() {
    let f = view();
    assert!(f.contains(Bounds {
        min: Vec3::new(-1., -1., -5.),
        max: Vec3::new(1., 1., -3.)
    }));
    assert!(f.contains(Bounds {
        min: Vec3::splat(-1.),
        max: Vec3::splat(1.)
    }));
    for p in [
        Vec3::new(0., 0., 2.),
        Vec3::new(0., 0., -110.),
        Vec3::new(100., 0., -3.),
    ] {
        assert!(!f.contains(Bounds {
            min: p,
            max: p + Vec3::splat(0.1)
        }));
    }
}
#[test]
fn water_stops_at_the_buffer_limit() {
    let mut batch = WaterBatch {
        limit: Some(128),
        ..Default::default()
    };
    assert!(batch.insert(Some(((0, 0), 0)), triangle(-3.)));
    assert!(batch.insert(Some(((1, 0), 0)), triangle(-4.)));
    // A third slot would pass the limit: left out, and nothing else moves.
    assert!(!batch.insert(Some(((2, 0), 0)), triangle(-5.)));
    assert_eq!((batch.end, batch.entries.len()), (128, 2));
    // Water that changes in place, and a freed slot, are still usable.
    assert!(batch.insert(Some(((1, 0), 0)), triangle(-6.)));
    batch.remove(Some(((0, 0), 0)));
    assert!(batch.insert(Some(((2, 0), 0)), triangle(-5.)));
    assert_eq!(batch.entries[&Some(((2, 0), 0))].base, 0);
    assert_eq!(batch.end, 128);
}
#[test]
fn water_keeps_global_order() {
    let mut batch = WaterBatch::default();
    batch.insert(Some(((0, 0), 0)), triangle(-3.));
    batch.insert(Some(((1, 0), 0)), triangle(-8.));
    assert!(batch.prepare(Vec3::ZERO, &view(), 256.));
    assert_eq!(batch.indices, [64, 65, 66, 0, 1, 2]);
    assert!(!batch.prepare(Vec3::ZERO, &view(), 256.));
    batch.remove(Some(((0, 0), 0)));
    batch.insert(Some(((2, 0), 0)), triangle(-6.));
    assert_eq!(batch.entries[&Some(((2, 0), 0))].base, 0);
    assert_eq!(batch.end, 128);
    batch.remove(Some(((1, 0), 0)));
    assert_eq!(batch.end, 64);
    batch.insert(Some(((2, 0), 0)), triangle(3.));
    assert!(batch.prepare(Vec3::ZERO, &view(), 256.));
    assert!(batch.indices.is_empty());
}
#[test]
fn water_behind_a_depth_prepass_is_not_sorted() {
    let mut batch = WaterBatch::default();
    batch.insert(Some(((0, 0), 0)), triangle(-3.));
    batch.insert(Some(((1, 0), 0)), triangle(-8.));
    batch.set_nearest_only(true);
    assert!(batch.prepare(Vec3::ZERO, &view(), 256.));
    // Section order, not farthest first.
    assert_eq!(batch.indices, [0, 1, 2, 64, 65, 66]);
    // Moving does not rebuild it while the same sections are seen.
    assert!(!batch.prepare(Vec3::Z * 2., &view(), 256.));
    assert!(!batch.prepare(Vec3::Z * 0.5, &view(), 256.));
    // An edit still does.
    batch.insert(Some(((2, 0), 0)), triangle(-6.));
    assert!(batch.prepare(Vec3::Z * 0.5, &view(), 256.));
    assert_eq!(batch.indices, [0, 1, 2, 64, 65, 66, 128, 129, 130]);
    // Without the prepass the same water is sorted again, farthest first.
    batch.set_nearest_only(false);
    assert!(batch.prepare(Vec3::Z * 0.5, &view(), 256.));
    assert_eq!(batch.indices, [64, 65, 66, 128, 129, 130, 0, 1, 2]);
}
#[test]
fn radix_water_sort_matches_unstable_sort() {
    let mut seed = 1_u64;
    let mut next = || {
        seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        seed >> 33
    };
    let mut scratch = Vec::new();
    for (len, distinct) in [
        (0, 1),
        (1, 1),
        (7, 1),
        (1000, 3),
        (5000, 1 << 31),
        (5000, 40),
    ] {
        // Few distinct distances force ties; the ordinal keeps them in order.
        let mut keys: Vec<u64> = (0..len)
            .map(|ordinal| (next() % distinct) << 32 | ordinal)
            .collect();
        let mut expected = keys.clone();
        expected.sort_unstable();
        sort_by_high_bits(&mut keys, &mut scratch);
        assert_eq!(keys, expected, "{len} keys, {distinct} distances");
    }
    // Squared distances share their exponent byte, so passes are skipped.
    let mut keys: Vec<u64> = (0..300_u64)
        .map(|ordinal| {
            let distance = 100. + (ordinal * 7 % 300) as f32 * 0.25;
            u64::from(!distance.to_bits()) << 32 | ordinal
        })
        .collect();
    let mut expected = keys.clone();
    expected.sort_unstable();
    sort_by_high_bits(&mut keys, &mut scratch);
    assert_eq!(keys, expected);
}
#[test]
fn turning_reveals_water() {
    let mut batch = WaterBatch::default();
    batch.insert(Some(((0, 0), 0)), triangle(3.));
    batch.prepare(Vec3::ZERO, &view(), 256.);
    assert!(batch.indices.is_empty());
    let turned = Frustum::new(
        Mat4::perspective_rh(1.2, 1., 0.1, 100.) * Mat4::from_rotation_y(std::f32::consts::PI),
    );
    assert!(batch.prepare(Vec3::ZERO, &turned, 256.));
    assert_eq!(batch.indices, [0, 1, 2]);
}

#[test]
fn water_respects_render_distance_and_rebuilds_after_edits() {
    let mut batch = WaterBatch::default();
    for (i, z) in [-4., -8., -16., -17.].into_iter().enumerate() {
        batch.insert(Some(((i as i32, 0), 0)), triangle(z));
    }
    let eye = Vec3::ZERO;
    let f = view();
    assert!(batch.prepare(eye, &f, 32.));
    assert_eq!(batch.indices.len(), 12);
    // The exact boundary stays visible. A shorter range must drop even one
    // section that would otherwise fit in the fringe.
    assert!(batch.prepare(eye, &f, 16.));
    assert_eq!(batch.indices.len(), 9);
    assert!(!batch.prepare(eye, &f, 16.));
    batch.insert(Some(((0, 0), 0)), triangle(-19.));
    assert!(batch.prepare(eye, &f, 16.));
    assert_eq!(batch.indices.len(), 6);
    batch.remove(Some(((1, 0), 0)));
    assert!(batch.prepare(eye, &f, 16.));
    assert_eq!(batch.indices.len(), 3);
    assert!(batch.prepare(eye, &f, 32.));
    assert_eq!(batch.indices.len(), 9);
}

#[test]
fn water_reuses_the_fringe_without_missing_new_sections() {
    let mut batch = WaterBatch::default();
    for (i, x) in [1., 2., 5.5, 7., 9.].into_iter().enumerate() {
        let mut mesh = triangle(-10.).mesh;
        for v in &mut mesh.vertices {
            v.position[0] += x;
        }
        batch.insert(Some(((i as i32, 0), 0)), WaterSource::new(mesh));
    }
    // Change the field of view without changing any triangle's distance.
    let frustum = |width: f32| {
        Frustum::new(Mat4::perspective_rh(
            2. * (width / 10.).atan(),
            1.,
            0.1,
            100.,
        ))
    };
    let eye = Vec3::ZERO;
    assert!(batch.prepare(eye, &frustum(4.), 32.));
    assert_eq!(batch.indices.len(), 6);
    assert!(batch.prepare(eye, &frustum(6.), 32.));
    assert_eq!(batch.indices.len(), 12);
    assert!(!batch.prepare(eye, &frustum(6.5), 32.));
    assert!(!batch.prepare(eye, &frustum(7.5), 32.));
    assert!(batch.prepare(eye, &frustum(10.), 32.));
    assert_eq!(batch.indices.len(), 15);
    // Zooming in trims the excess. Walking still re-sorts after a quarter block.
    assert!(batch.prepare(eye, &frustum(4.), 32.));
    assert_eq!(batch.indices.len(), 6);
    assert!(batch.prepare(Vec3::Z * 0.25, &frustum(4.), 32.));
}
