use super::*;

#[test]
fn biome_lookup_and_trig_follow_beta() {
    assert_eq!(Biome::at(0.05, 0.5), Biome::Tundra);
    assert_eq!(Biome::SeasonalForest.name(), "Seasonal Forest");
    assert_eq!(Biome::at(0.99, 0.1), Biome::Desert);
    assert_eq!(Biome::at(1.0, 1.0), Biome::Rainforest);
    assert_eq!(Biome::at(0.6, 0.9), Biome::Swampland);
    // MathHelper.cos adds 16384 before truncating: -0.5 table steps lands on 16383.
    let value = -0.5 / 10430.378;
    assert_eq!(cos(value), table(16383));
    assert_eq!(sin(0.), 0.);
}

#[test]
fn chunks_are_deterministic() {
    let generator = Generator::new(173);
    let chunk = generator.chunk(0, 0);
    assert_eq!(chunk.block, generator.chunk(0, 0).block);
    assert_ne!(chunk.block, generator.chunk(1, 0).block);
    for x in 0..16 {
        for z in 0..16 {
            assert_eq!(chunk.get_block(glam::IVec3::new(x, 0, z)).0, block::BEDROCK);
        }
    }
    assert!(chunk.block.contains(&block::STONE));
}

/// What the default generator makes today, with no Java world to compare: a hash of the
/// blocks, metadata and sky light of chunks before decoration, near, negative and far out.
/// A change that is meant to leave Beta 1.7.3 worlds alone must leave these alone.
#[test]
fn undecorated_chunks_are_as_they_were() {
    use crate::decoration::tests::{FNV, fnv};
    let chunks = [(0, 0), (3, -7), (-12, 5), (200, -150)];
    let expected: [(i64, [u64; 4]); 3] = [
        (
            0,
            [
                0xe3a4_35f5_2a8e_60cd,
                0x6bc8_2362_adcc_b5dc,
                0x2220_7bdf_ff94_9990,
                0xe9ec_fa0e_e214_48cc,
            ],
        ),
        (
            173,
            [
                0x3e1c_77ef_ca88_0b0b,
                0x768b_a2e4_c69b_8cf2,
                0xbff4_78d6_b6a7_045d,
                0x217f_faf2_03d8_5ab0,
            ],
        ),
        (
            -4_172_144_997_902_289_642,
            [
                0xfe65_6eaa_f494_bb5a,
                0xf1d4_1e94_174d_6978,
                0x6f86_311a_2bd9_385f,
                0xac79_db83_8297_ff10,
            ],
        ),
    ];
    let got = expected.map(|(seed, _)| {
        let generator = Generator::new(seed);
        let hashes = chunks.map(|(cx, cz)| {
            let chunk = generator.chunk(cx, cz);
            let hash = fnv(FNV, &chunk.block);
            fnv(fnv(hash, &chunk.metadata.inner), &chunk.sky_light.inner)
        });
        (seed, hashes)
    });
    for ((seed, hashes), (_, wanted)) in got.iter().zip(&expected) {
        for ((chunk, hash), wanted) in chunks.iter().zip(hashes).zip(wanted) {
            assert_eq!(hash, wanted, "seed {seed}, chunk {chunk:?}: {got:#x?}");
        }
    }
}

/// `grid_height`, `sandy` and `tree_noise` as they are today: far land and populate's tree
/// counts are drawn from them.
#[test]
fn heights_sand_and_tree_noise_are_as_they_were() {
    let points = [
        (0, 0),
        (1, 0),
        (0, 1),
        (-1, -1),
        (4, 4),
        (17, -9),
        (-33, 21),
        (64, 64),
        (-100, 37),
        (250, -250),
        (-512, -512),
        (1000, 3),
        (3, -1000),
        (-2048, 4096),
        (31_250, -31_250),
    ];
    let expected: [(i64, [f32; 15], u16, [f64; 4]); 3] = [
        (
            0,
            [
                85.8478, 85.906685, 85.12489, 85.65391, 87.97871, 90.2566, 69.2931, 63.528698,
                69.29191, 71.574776, 67.74898, 62.440975, 62.202923, 102.9846, 70.28285,
            ],
            25664,
            [
                13.65954594115421,
                -22.233537262297105,
                -78.57006219352984,
                50.04928024671665,
            ],
        ),
        (
            173,
            [
                63.30349, 63.13029, 63.254982, 63.731934, 64.46303, 85.641975, 71.968575, 66.69573,
                60.541134, 65.17675, 61.311325, 61.691586, 69.856636, 61.174767, 70.18956,
            ],
            3797,
            [
                -58.13078751390914,
                -37.26081020776065,
                38.94693895386314,
                -43.89736273010579,
            ],
        ),
        (
            -4_172_144_997_902_289_642,
            [
                55.407642, 56.418217, 56.339405, 55.178955, 66.26793, 77.44799, 64.09073, 60.14602,
                62.552715, 63.809753, 71.10012, 69.116844, 54.948807, 63.77553, 62.649273,
            ],
            31951,
            [
                -23.28719608755656,
                -36.520811613236255,
                43.023477891355355,
                14.328847938788144,
            ],
        ),
    ];
    let got = expected.map(|(seed, ..)| {
        let generator = Generator::new(seed);
        // One bit a point, the first point lowest.
        let sandy = (points.iter().enumerate())
            .map(|(i, &(x, z))| u16::from(generator.sandy(x * 4, z * 4)) << i)
            .sum::<u16>();
        (
            seed,
            points.map(|(gx, gz)| generator.grid_height(gx, gz)),
            sandy,
            [(0, 0), (16, -112), (-192, 80), (3200, -2400)]
                .map(|(x, z)| generator.tree_noise(x, z)),
        )
    });
    assert_eq!(
        got, expected,
        "(seed, grid heights, sandy bits, tree noise)"
    );
}

/// Java decorates chunk (x, z) only once (x+1, z), (x, z+1) and (x+1, z+1) exist. Decoration
/// from the lower neighbours still reaches into an undecorated chunk, so in its quadrant
/// x 8..16, z 8..16 every difference must be one decoration or later ticking makes:
/// veins and plants, liquids, lakes carving stone, or caves' flowing lava since settled.
#[test]
#[ignore = "needs a Java-written Beta world in OXIDE_BETA_WORLD"]
fn undecorated_chunks_match_java() -> anyhow::Result<()> {
    let (source, dir, keys) = crate::world_save::java_world_copy("generation")?;
    let mut save = crate::world_save::Save::open(&dir)?;
    let generator = Generator::new(save.seed());
    let (mut checked, mut matched, mut explained, mut wrong) = (0, 0, 0, Vec::new());
    for key in keys {
        let Some(loaded) = save.load_chunk(key)? else {
            continue;
        };
        if loaded.extra.byte("TerrainPopulated") != 0 {
            continue;
        }
        checked += 1;
        let (java, ours) = (
            &loaded.chunk.block,
            generator.chunk(key.0, key.1).block.clone(),
        );
        for i in (0..32768).filter(|&i| (i >> 11) >= 8 && ((i >> 7) & 15) >= 8) {
            let decoration = matches!(
                java[i],
                // Veins, clay, trees and plants, springs and lakes, dungeons, snow and obsidian.
                3 | 13
                    | 14
                    | 15
                    | 16
                    | 21
                    | 56
                    | 73
                    | 74
                    | 82
                    | 17
                    | 18
                    | 31
                    | 32
                    | 37
                    | 38
                    | 39
                    | 40
                    | 81
                    | 83
                    | 86
                    | 8
                    | 9
                    | 10
                    | 11
                    | 4
                    | 48
                    | 52
                    | 54
                    | 49
                    | 78
            ) || (ours[i], java[i]) == (block::STONE, block::AIR);
            if ours[i] == java[i] {
                matched += 1;
            } else if decoration {
                explained += 1;
            } else if wrong.len() < 20 {
                wrong.push(format!(
                    "{key:?} x {} y {} z {}: ours {} java {}",
                    i >> 11,
                    i & 127,
                    (i >> 7) & 15,
                    ours[i],
                    java[i]
                ));
            }
        }
    }
    println!(
        "{checked} undecorated chunks of {} (seed {}): {matched} blocks equal, {explained} decoration differences",
        source.display(),
        save.seed()
    );
    drop(save);
    std::fs::remove_dir_all(dir)?;
    assert!(checked > 0, "no undecorated chunks");
    assert!(
        wrong.is_empty(),
        "unexplained differences:
{}",
        wrong.join(
            "
"
        )
    );
    Ok(())
}
