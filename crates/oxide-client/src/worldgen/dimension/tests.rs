use super::*;
use crate::{
    content::{BlockKind, Content, Installing, Shape},
    decoration::tests::Area,
    generation::Generator,
};

const STONE: u8 = 210;
const GRASS: u8 = 211;
const DIRT: u8 = 212;
const ORE: u8 = 213;
const CLOUD: u8 = 214;
const LOG: u8 = 215;
const LEAVES: u8 = 216;
const FLOWER: u8 = 217;

fn sky_land() -> Content {
    let mut content = Content::default();
    for id in [STONE, GRASS, DIRT, ORE, LOG] {
        content.blocks.insert(id, BlockKind::default());
    }
    for id in [CLOUD, LEAVES] {
        content.blocks.insert(
            id,
            BlockKind {
                shape: Shape::Cutout,
                opacity: 1,
                ..BlockKind::default()
            },
        );
    }
    content.blocks.insert(
        FLOWER,
        BlockKind {
            shape: Shape::Cross,
            solid: false,
            opacity: 0,
            stands_on: vec![GRASS, DIRT],
            ..BlockKind::default()
        },
    );
    content.dimensions.insert(
        3,
        Dimension {
            name: "the Sky".into(),
            land: Land {
                stone: STONE,
                top: GRASS,
                filler: DIRT,
            },
            features: vec![
                Feature::Vein {
                    block: (ORE, 0),
                    size: 16,
                    count: 20,
                    below: 128,
                },
                Feature::Plants {
                    block: FLOWER,
                    count: 2,
                    chance: 1,
                },
                Feature::Cloud {
                    block: (CLOUD, 1),
                    size: 16,
                    flat: false,
                    chance: 1,
                    from: 32,
                    span: 64,
                },
                Feature::Trees {
                    count: 2,
                    kinds: vec![
                        (
                            Tree {
                                log: (LOG, 0),
                                leaves: (LEAVES, 0),
                                tall: false,
                            },
                            3,
                        ),
                        (
                            Tree {
                                log: (LOG, 2),
                                leaves: (LEAVES, 0),
                                tall: true,
                            },
                            1,
                        ),
                    ],
                },
                Feature::Spring {
                    liquid: crate::block::WATER_MOVING,
                    count: 50,
                },
                Feature::Lake {
                    liquid: crate::block::WATER_STILL,
                    chance: 3,
                },
            ],
            ..Dimension::default()
        },
    );
    content
}

#[test]
fn islands_float_in_an_empty_sky_and_are_the_same_for_a_seed() {
    let _installed = Installing::new(sky_land());
    let generator = Generator::of(1234, 3).expect("the mod's dimension");
    assert!(Generator::of(1234, 9).is_none(), "no mod added dimension 9");
    let mut counts = std::collections::BTreeMap::new();
    let mut land = 0;
    for cx in -4..4 {
        for cz in -4..4 {
            let chunk = generator.chunk(cx, cz);
            assert_eq!(chunk.block, generator.chunk(cx, cz).block, "the same again");
            for x in 0..16 {
                for z in 0..16 {
                    let column = chunk.column(x, z);
                    // Nothing at the very bottom or the very top: the land floats.
                    assert!(column[..4].iter().all(|&id| id == 0), "{cx} {cz}");
                    assert!(column[124..].iter().all(|&id| id == 0), "{cx} {cz}");
                    land += usize::from(column.iter().any(|&id| id != 0));
                    for (y, &id) in column.iter().enumerate() {
                        *counts.entry(id).or_insert(0_usize) += 1;
                        // The top of an island is its top block, with its filler under it.
                        if id == GRASS {
                            assert_eq!(column[y + 1], 0);
                            assert!(matches!(column[y - 1], DIRT | STONE | 0));
                        }
                    }
                }
            }
        }
    }
    assert!(
        counts.keys().all(|id| [0, STONE, GRASS, DIRT].contains(id)),
        "{counts:?}"
    );
    assert!(
        counts[&STONE] > 20_000 && counts[&GRASS] > 1_000 && counts[&DIRT] > 1_000,
        "{counts:?}"
    );
    // Islands, not a plain: some columns hold land and some hold none.
    let columns = 8 * 8 * 256;
    assert!(
        land > columns / 10 && land < columns * 9 / 10,
        "{land} of {columns}"
    );
    assert_ne!(
        generator.chunk(0, 0).block,
        Generator::of(4321, 3).unwrap().chunk(0, 0).block,
        "another seed, other islands"
    );
}

#[test]
fn the_land_is_decorated_with_what_the_mod_listed() {
    let _installed = Installing::new(sky_land());
    let generator = Generator::of(99, 3).unwrap();
    let mut area = Area::new(&generator);
    for cx in -3..=3 {
        for cz in -3..=3 {
            area.load((cx, cz));
        }
    }
    let mut counts = std::collections::BTreeMap::new();
    let mut flowers_standing = true;
    for (&(cx, cz), chunk) in &area.chunks {
        if !area.populated.contains(&(cx, cz)) {
            continue;
        }
        for x in 0..16 {
            for z in 0..16 {
                let column = chunk.column(x, z);
                for (y, &id) in column.iter().enumerate() {
                    *counts.entry(id).or_insert(0_usize) += 1;
                    if id == FLOWER {
                        flowers_standing &= matches!(column[y - 1], GRASS | DIRT);
                    }
                }
            }
        }
    }
    for id in [ORE, CLOUD, LOG, LEAVES, FLOWER] {
        assert!(
            counts.get(&id).copied().unwrap_or(0) > 0,
            "no block {id}: {counts:?}"
        );
    }
    assert!(flowers_standing, "a flower stands on the land's top");
    assert!(counts[&LEAVES] > counts[&LOG], "{counts:?}");
    // The clouds keep the metadata they were given.
    let cloud = area.chunks.iter().find_map(|(&(cx, cz), chunk)| {
        (0..32768).find(|&i| chunk.block[i] == CLOUD).map(|i| {
            let p = IVec3::new(
                cx * 16 + (i >> 11) as i32,
                (i & 127) as i32,
                cz * 16 + ((i >> 7) & 15) as i32,
            );
            area.block(p)
        })
    });
    assert_eq!(cloud, Some((CLOUD, 1)));
}
