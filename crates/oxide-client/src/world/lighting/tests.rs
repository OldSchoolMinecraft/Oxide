use super::*;
#[test]
fn entity_light_is_one_sample() {
    use crate::entities::{Entities, Kind, Update};
    let now = std::time::Instant::now();
    let mut entities = Entities::default();
    entities
        .apply(
            Update::Spawn {
                id: 1,
                kind: Kind::Mob(91),
                position: DVec3::new(8., 64., 8.),
                yaw: 0.3,
                pitch: 0.2,
                metadata: Default::default(),
            },
            now,
        )
        .unwrap();
    let mut terrain = Terrain::empty();
    let mut chunk = crate::chunk::Chunk::new();
    Arc::make_mut(&mut chunk).set_sky_light(IVec3::new(8, 64, 8), 7);
    terrain.chunks.insert((0, 0), chunk);
    let light = brightness(7, 0);
    assert_eq!(entity_brightness(&terrain, &entities.tracked[&1]), light);
    let unlit = crate::entity_mesh::build(&entities, now, 0.);
    let lit = crate::entity_mesh::build_world(&entities, now, 0., Some(&terrain), DVec3::ZERO);
    for (a, b) in unlit.vertices.iter().zip(&lit.vertices) {
        for i in 0..3 {
            assert!((b.tint[i] - a.tint[i] * light).abs() < 1e-7);
        }
        assert_eq!(a.shade, b.shade);
    }
    for face in lit.vertices.as_chunks::<4>().0 {
        assert!(
            face.iter()
                .all(|v| v.shade == face[0].shade && v.tint == face[0].tint)
        );
    }
    // Adjacent vertices reach the fully lit level above, but that must not
    // introduce diagonal gradients across a single rigid model face.
    assert_eq!(terrain.light_level(IVec3::new(8, 65, 8)), 15);
}

#[test]
fn model_light_matches_java() {
    let norm = (0.2_f64.powi(2) + 1. + 0.7_f64.powi(2)).sqrt();
    for (normal, expected) in [
        (Vec3::X, 0.4 + 0.6 * 0.2 / norm),
        (Vec3::NEG_X, 0.4 + 0.6 * 0.2 / norm),
        (Vec3::Y, 0.4 + 1.2 / norm),
        (Vec3::NEG_Y, 0.4),
        (Vec3::Z, 0.4 + 0.6 * 0.7 / norm),
        (Vec3::NEG_Z, 0.4 + 0.6 * 0.7 / norm),
    ] {
        assert!((f64::from(model_light(normal)) - expected).abs() < 2e-7);
    }
    assert!(model_light(Vec3::Y) > 1.);
}

#[test]
fn daylight_and_rain_match_java() {
    for line in include_str!("../../../../../data/vanilla-daylight.csv")
        .lines()
        .skip(1)
    {
        let c: Vec<_> = line.split(',').collect();
        let dimension = c[0].parse().unwrap();
        let time = c[1].parse().unwrap();
        let angle = celestial_angle(time, dimension);
        assert!(
            (angle - c[3].parse::<f32>().unwrap()).abs() < 1e-7,
            "{line}: {angle}"
        );
        assert_eq!(
            sky_subtracted(time, dimension, c[2].parse().unwrap(), 0.),
            c[4].parse::<u8>().unwrap(),
            "{line}"
        );
    }
}
#[test]
fn torch_removal_relights_borders() {
    let mut terrain = Terrain::empty();
    terrain.lighting.dimension = -1;
    for x in 0..2 {
        let mut chunk = crate::chunk::Chunk::new();
        Arc::make_mut(&mut chunk).sky_light.inner.fill(0);
        terrain.chunks.insert((x, 0), chunk);
    }
    let torch = IVec3::new(15, 64, 8);
    let glowstone = IVec3::new(20, 64, 8);
    terrain.set_remote_block(torch, block::TORCH, 0);
    terrain.set_remote_block(glowstone, block::GLOWSTONE, 0);
    let mut dirty = crate::terrain::Dirty::default();
    terrain.relight_changed(&[torch, glowstone], &mut dirty);
    assert_eq!(terrain.light_level(torch), 14);
    assert_eq!(terrain.light_level(torch + IVec3::X), 13);
    assert!(dirty.contains(&(0, 0)) && dirty.contains(&(1, 0)));
    terrain.set_remote_block(torch, 0, 0);
    terrain.relight_changed(&[torch], &mut dirty);
    assert_eq!(terrain.light_level(torch), 10);
    assert_eq!(terrain.light_level(glowstone), 15);
    terrain.set_remote_block(glowstone, 0, 0);
    terrain.relight_changed(&[glowstone], &mut dirty);
    assert!(
        terrain
            .chunks
            .values()
            .all(|chunk| chunk.block_light.inner.iter().all(|&b| b == 0))
    );
}
#[test]
fn removing_roof_opens_sky() {
    let mut terrain = Terrain::empty();
    let mut chunk = crate::chunk::Chunk::new();
    let chunk_mut = Arc::make_mut(&mut chunk);
    chunk_mut.sky_light.inner.fill(0);
    for x in 0..16 {
        for z in 0..16 {
            for y in 0..=63 {
                chunk_mut.set_block(IVec3::new(x, y, z), 1, 0);
            }
            chunk_mut.set_block(IVec3::new(x, 68, z), 1, 0);
            for y in 69..128 {
                chunk_mut.set_sky_light(IVec3::new(x, y, z), 15);
            }
        }
    }
    terrain.chunks.insert((0, 0), chunk);
    let roof = IVec3::new(8, 68, 8);
    terrain.set_remote_block(roof, 0, 0);
    let mut dirty = crate::terrain::Dirty::default();
    terrain.relight_changed(&[roof], &mut dirty);
    assert_eq!(terrain.light_level(IVec3::new(8, 64, 8)), 15);
    assert_eq!(terrain.light_level(IVec3::new(9, 64, 8)), 14);
    terrain.set_remote_block(roof, 1, 0);
    terrain.relight_changed(&[roof], &mut dirty);
    assert_eq!(terrain.light_level(IVec3::new(8, 64, 8)), 0);
}
#[test]
fn flat_and_smooth_faces_match_java() {
    let origin = IVec3::new(8, 64, 8);
    let rows: Vec<_> = include_str!("../../../../../data/vanilla-face-lighting.csv")
        .lines()
        .skip(1)
        .collect();
    for (index, line) in rows.iter().enumerate() {
        let c: Vec<_> = line.split(',').collect();
        let scenario: i32 = c[0].parse().unwrap();
        let smooth: bool = c[1].parse().unwrap();
        let mut terrain = Terrain::empty();
        let mut chunk = crate::chunk::Chunk::new();
        for x in -1..=1 {
            for y in -1..=1 {
                for z in -1..=1 {
                    let p = IVec3::new(x, y, z);
                    let chunk = Arc::make_mut(&mut chunk);
                    let code = x * 3 + y * 5 + z * 7 + scenario * 11;
                    let id = if scenario == 0 || code & 3 != 0 {
                        0
                    } else if scenario == 3 {
                        20
                    } else {
                        1
                    };
                    chunk.set_block(origin + p, id, 0);
                    chunk.set_block_light(origin + p, code.rem_euclid(16) as u8);
                    chunk.set_sky_light(origin + p, 0);
                }
            }
        }
        terrain.chunks.insert((0, 0), chunk);
        terrain.lighting.smooth = smooth;
        let face_index = [3, 2, 5, 4, 1, 0][(index % 36) / 6];
        let face = &crate::mesh::FACES[face_index];
        let corner = [
            c[2].parse().unwrap(),
            c[3].parse().unwrap(),
            c[4].parse().unwrap(),
        ];
        let result =
            (terrain.face_light(origin, 1, face.normal, corner, false) * face.shade * 255.) as i32;
        let expected: i32 = c[5].parse().unwrap();
        assert!((result - expected).abs() <= 1, "{line}: got {result}");
    }
}
#[test]
fn gpu_light_table_matches_cpu_face_light() {
    for dimension in [0, -1] {
        // Single-sample faces repeat one sample; the average must not round.
        for level in 0..16 {
            assert_eq!(
                sample_brightness([level; 4], 0, dimension),
                brightness(level, dimension)
            );
        }
        let table = light_table(dimension);
        let mut seed = 0x2545_f491_u32;
        for _ in 0..20_000 {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            let samples = seed.to_le_bytes();
            let factor = (seed >> 7) as usize % FACE_FACTORS.len();
            for sky_subtracted in [0, 3, 11, 15] {
                let levels = samples
                    .iter()
                    .enumerate()
                    .map(|(i, &s)| usize::from(sample_level(s, sky_subtracted)) << (4 * i))
                    .sum::<usize>();
                assert_eq!(
                    table[factor << 16 | levels],
                    FACE_FACTORS[factor] * sample_brightness(samples, sky_subtracted, dimension)
                );
            }
        }
    }
    // Slab neighbours and block emission combine block and sky separately.
    assert_eq!(max_sample(0x37, 0x52), 0x57);
    assert_eq!(sample_level(0x5C, 11), 5);
    assert_eq!(sample_level(0x5C, 0), 12);
}
#[test]
fn meshes_ignore_sky_darkening() {
    let mut terrain = crate::terrain::Terrain::generate(173, (0, 0), 1);
    for smooth in [true, false] {
        terrain.lighting.smooth = smooth;
        terrain.lighting.sky_subtracted = 0;
        let day = crate::mesh::Mesh::build(&terrain);
        terrain.lighting.sky_subtracted = 11;
        let night = crate::mesh::Mesh::build(&terrain);
        assert!(day.vertices.iter().all(|v| v.shade < 0.));
        assert_eq!(
            bytemuck::cast_slice::<_, u8>(&day.vertices),
            bytemuck::cast_slice::<_, u8>(&night.vertices)
        );
        // Decoding recovers atlas tiles; darkness never brightens a vertex.
        assert!(
            night
                .vertices
                .iter()
                .all(|v| v.atlas_tile() < 256 && v.lit_shade(11, 0) <= v.lit_shade(0, 0))
        );
        assert!(
            night
                .vertices
                .iter()
                .any(|v| v.lit_shade(11, 0) < v.lit_shade(0, 0))
        );
    }
}
#[test]
fn brightness_lifts_dark_light() {
    for level in 0..16 {
        let stored = brightness(level, 0);
        assert_eq!(lifted(stored, 0), stored, "Moody is Beta's light");
        let bright = lifted(stored, 100);
        assert!((bright - (1. - (1. - stored).powi(4))).abs() < 1e-6);
        assert!(bright >= stored && bright <= 1.);
        let half = lifted(stored, 50);
        assert!((half - (stored + bright) / 2.).abs() < 1e-6);
    }
    assert_eq!(lifted(1., 100), 1.);
    assert_eq!(lifted(0., 100), 0.);
    assert_eq!(lifted(0.5, 255), lifted(0.5, 100));
}
#[test]
fn brightness_tables_match_java() {
    for line in include_str!("../../../../../data/vanilla-brightness.csv")
        .lines()
        .skip(1)
    {
        let c: Vec<_> = line.split(',').collect();
        let expected: f32 = c[2].parse().unwrap();
        assert!((brightness(c[1].parse().unwrap(), c[0].parse().unwrap()) - expected).abs() < 1e-7);
    }
}
#[test]
fn climate_and_sky_colors_match_java() {
    for line in include_str!("../../../../../data/vanilla-climate.csv")
        .lines()
        .skip(1)
    {
        let c: Vec<_> = line.split(',').collect();
        let climate = Climate::new(c[0].parse().unwrap());
        let x = c[1].parse().unwrap();
        let z = c[2].parse().unwrap();
        let (t, h) = climate.at(x, z);
        assert!(
            (t - c[3].parse::<f64>().unwrap()).abs() < 1e-12,
            "temperature {line}: {t}"
        );
        assert!(
            (h - c[4].parse::<f64>().unwrap()).abs() < 1e-12,
            "humidity {line}: {h}"
        );
        let sky = climate.sky_temperature(x, z);
        assert!((f64::from(sky) - c[5].parse::<f64>().unwrap()).abs() < 1e-6);
        assert_eq!(sky_rgb(sky), rgb(c[6].parse().unwrap()));
    }
}

#[test]
fn thunder_darkens_sky() {
    // World.calculateSkylightSubtracted at noon.
    assert_eq!(sky_subtracted(6000, 0, 0., 0.), 0);
    assert_eq!(sky_subtracted(6000, 0, 1., 0.), 3);
    assert_eq!(sky_subtracted(6000, 0, 1., 1.), 5);
}
#[test]
fn shared_corners_match_samples() {
    let ids = [0, 1, 20, 18, 44, 60, 53, 89, 9];
    // Inside a chunk, on its edges beside loaded and unloaded chunks, and at the world's
    // top and bottom.
    let origins = [
        IVec3::new(8, 64, 8),
        IVec3::new(0, 64, 15),
        IVec3::new(15, 127, 0),
        IVec3::new(-1, 0, 16),
        IVec3::new(16, 1, -1),
    ];
    for seed in 0..64_i32 {
        let origin = origins[seed as usize % origins.len()];
        let mut terrain = Terrain::empty();
        for key in [(0, 0), (-1, 0), (0, 1), (1, -1)] {
            terrain.chunks.insert(key, crate::chunk::Chunk::new());
        }
        for x in -2..=2 {
            for y in -2..=2 {
                for z in -2..=2 {
                    let p = origin + IVec3::new(x, y, z);
                    let Some(chunk) = terrain.chunks.get_mut(&(p.x >> 4, p.z >> 4)) else {
                        continue;
                    };
                    if !(0..128).contains(&p.y) {
                        continue;
                    }
                    let c = Arc::make_mut(chunk);
                    let code = (x * 31 + y * 17 + z * 7 + seed * 13).rem_euclid(97);
                    c.set_block(p, ids[(code % 9) as usize], 0);
                    c.set_block_light(p, (code % 16) as u8);
                    c.set_sky_light(p, ((code / 3) % 16) as u8);
                }
            }
        }
        for smooth in [true, false] {
            terrain.lighting.smooth = smooth;
            for face in &crate::mesh::FACES {
                for inset in [false, true] {
                    let id = ids[(seed % 9) as usize];
                    let shared =
                        terrain.face_light_corners(origin, id, face.normal, &face.corners, inset);
                    for (corner, samples) in face.corners.iter().zip(shared) {
                        assert_eq!(
                            samples,
                            terrain.face_light_samples(origin, id, face.normal, *corner, inset)
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn model_light_is_two_lamps_and_ambient() {
    // RenderHelper's lights, from above to either side; faces turned from both keep 0.4.
    let lamps = [Vec3::new(0.2, 1., -0.7), Vec3::new(-0.2, 1., 0.7)].map(Vec3::normalize);
    for normal in [
        Vec3::X,
        Vec3::Y,
        Vec3::Z,
        -Vec3::X,
        -Vec3::Y,
        -Vec3::Z,
        lamps[0],
    ] {
        let lit: f32 = lamps.iter().map(|lamp| normal.dot(*lamp).max(0.)).sum();
        assert_eq!(model_light(normal), 0.4 + 0.6 * lit);
    }
    assert_eq!(model_light(-Vec3::Y), 0.4);
    assert!(model_light(Vec3::Y) > 1.3);
}

#[test]
fn a_mods_shading_changes_the_table_and_the_games_own_is_exact() {
    let plain = shaded_table(0, None);
    // The shading Beta has, said by a mod, is Beta's.
    let same = shaded_table(
        0,
        Some(Shading {
            faces: FACE_FACTORS,
            corners: 1.,
        }),
    );
    assert!(plain.iter().zip(&same).all(|(a, b)| (a - b).abs() < 1e-6));
    let flat = shaded_table(
        0,
        Some(Shading {
            faces: [1.; 4],
            corners: 0.,
        }),
    );
    // Three dark corners and a bright one: as bright as the bright one, on every face.
    let levels = 15;
    for face in 0..4 {
        let at = face << 16 | levels;
        assert!((flat[at] - display_brightness(15, 0)).abs() < 1e-6);
        assert!(plain[at] < flat[at]);
    }
}
