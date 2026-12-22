use crate::{
    decoration::tests::{Area, with_stack},
    generation::Generator,
};
use glam::IVec3;
use std::collections::BTreeMap;

#[test]
#[ignore = "needs OXIDE_BETA_WORLD, a level a Java Beta 1.7.3 server made with the Nether"]
fn nether_chunks_match_java() -> anyhow::Result<()> {
    let (_, dir, _) = crate::world_save::java_world_copy("nether")?;
    let mut save = crate::world_save::Save::open(&dir)?;
    let generator = Generator::nether(save.seed());
    save.set_dimension(-1)?;
    let mut keys = Vec::new();
    for entry in std::fs::read_dir(dir.join("DIM-1").join("region"))? {
        let name = entry?.file_name().to_string_lossy().into_owned();
        if let ["r", x, z, "mcr"] = name.split('.').collect::<Vec<_>>()[..] {
            let (x, z): (i32, i32) = (x.parse()?, z.parse()?);
            keys.extend((0..1024).map(|i| (x * 32 + i % 32, z * 32 + i / 32)));
        }
    }
    let mut java = BTreeMap::new();
    for key in keys {
        if let Some(loaded) = save.load_chunk(key)? {
            java.insert(key, loaded);
        }
    }
    let low = (
        java.keys().map(|k| k.0).min().unwrap_or(0),
        java.keys().map(|k| k.1).min().unwrap_or(0),
    );
    let area = with_stack(|| {
        let mut area = Area::new(&generator);
        // WorldProviderHell.canCoordinateBeSpawn's walk starts at (0, 0); the rest of it
        // used an unseeded Random. Then MinecraftServer.initWorld's loop, X outer.
        area.load((0, 0));
        for dx in 0..25 {
            for dz in 0..25 {
                area.load((low.0 + dx, low.1 + dz));
            }
        }
        area
    });
    let (mut terrain, mut terrain_total, mut decorated, mut decorated_total) = (0, 0, 0, 0);
    let mut wrong: BTreeMap<(u8, u8), usize> = BTreeMap::new();
    for (key, loaded) in &java {
        let populated = loaded.extra.byte("TerrainPopulated") != 0;
        let Some(ours) = area.chunks.get(key) else {
            continue;
        };
        for i in 0..32768 {
            let p = IVec3::new(i >> 11, i & 127, (i >> 7) & 15);
            let (j, o) = (loaded.chunk.get_block(p).0, ours.get_block(p).0);
            if populated {
                decorated_total += 1;
                decorated += usize::from(j == o);
            } else {
                terrain_total += 1;
                terrain += usize::from(j == o);
            }
            if j != o {
                *wrong.entry((j, o)).or_default() += 1;
            }
        }
    }
    println!(
        "undecorated {terrain}/{terrain_total}, decorated {decorated}/{decorated_total}; (java, ours): {wrong:?}"
    );
    assert!(terrain_total > 0 && terrain == terrain_total);
    assert!(decorated as f64 >= decorated_total as f64 * 0.999);
    Ok(())
}

/// What the Nether's generator and populate make today, with no Java world to compare: a
/// hash of the blocks and metadata of four chunks before decoration, and of the four that
/// loading 3 by 3 chunks, X outer, decorates. A change that is meant to leave Beta 1.7.3
/// worlds alone must leave these alone.
#[test]
fn nether_chunks_are_as_they_were() {
    use crate::decoration::tests::{FNV, fnv};
    let chunks = [(0, 0), (3, -7), (-12, 5), (200, -150)];
    let expected: [(i64, [u64; 4], u64, [usize; 4]); 2] = [
        (
            173,
            [
                0x90d6_bbf8_5da1_f366,
                0xd043_956f_f2e1_f46b,
                0x5d93_cdbe_b1bc_f36f,
                0xd1c9_7dfd_d9d2_d15f,
            ],
            0x16f2_3541_0066_2e6f,
            [22, 0, 0, 0],
        ),
        (
            -4_172_144_997_902_289_642,
            [
                0xd7f5_9a44_c932_4ee7,
                0x1a05_ec4e_3715_8f93,
                0x03d0_47de_7cc3_2a97,
                0xd65f_178d_d227_8e07,
            ],
            0xc8d8_20c2_83c5_a95d,
            [11, 2, 0, 0],
        ),
    ];
    // Glowstone, fire, brown and red mushrooms.
    let counted = [
        crate::block::GLOWSTONE,
        crate::block::FIRE,
        crate::block::BROWN_MUSHROOM,
        crate::block::RED_MUSHROOM,
    ];
    let got = with_stack(|| {
        expected.map(|(seed, ..)| {
            let generator = Generator::nether(seed);
            let plain = chunks.map(|(cx, cz)| {
                let chunk = generator.chunk(cx, cz);
                fnv(fnv(FNV, &chunk.block), &chunk.metadata.inner)
            });
            let mut area = Area::new(&generator);
            for x in 0..3 {
                for z in 0..3 {
                    area.load((x, z));
                }
            }
            assert_eq!(area.populated.len(), 4, "seed {seed}");
            let (mut hash, mut counts) = (FNV, [0; 4]);
            for key in &area.populated {
                let chunk = &area.chunks[key];
                hash = fnv(fnv(hash, &chunk.block), &chunk.metadata.inner);
                for (count, id) in counts.iter_mut().zip(counted) {
                    *count += chunk.block.iter().filter(|&&b| b == id).count();
                }
            }
            (seed, plain, hash, counts)
        })
    });
    assert_eq!(got, expected, "(seed, undecorated, decorated, counts)");
}

#[test]
fn decoration_starts_from_world_chunk() {
    let hell = crate::nether::Hell::new(173);
    let next = || hell.random.lock().unwrap().long();
    hell.provided(3, -2);
    let first = next();
    // A chunk made ahead of time, as the worker thread does.
    hell.provided(3, -2);
    hell.chunk(9, 9);
    assert_eq!(next(), first);
    hell.provided(4, -2);
    assert_ne!(next(), first);
}
