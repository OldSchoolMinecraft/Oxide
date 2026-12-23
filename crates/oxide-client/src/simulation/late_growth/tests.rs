use super::*;
use crate::{
    biome::JavaRandom,
    chunk::Chunk,
    content::{Content, Installing},
    decoration::tests::Area,
    generation::Generator,
    late::{Group, Groups, Opened},
};
use std::sync::Arc;

/// The box the harness of the real classes fills and then sums up.
const FROM: IVec3 = IVec3::new(-16, 40, -16);
const SIZE: IVec3 = IVec3::new(48, 60, 48);

/// 3 by 3 chunks under a roof, so that what is built under it leaves the light as it is:
/// `light` everywhere.
pub(crate) fn lit(area: &mut Area, light: u8) {
    for x in -1..=1 {
        for z in -1..=1 {
            let chunk = area.chunks.entry((x, z)).or_insert_with(Chunk::new);
            let chunk = Arc::make_mut(chunk);
            for i in 0..16 {
                for k in 0..16 {
                    chunk.set_block(IVec3::new(i, 110, k), block::STONE, 0);
                    for y in 0..128 {
                        chunk.set_sky_light(IVec3::new(i, y, k), light);
                    }
                }
            }
        }
    }
}

fn put(area: &mut Area, p: IVec3, id: u8, meta: u8) {
    let key = (p.x >> 4, p.z >> 4);
    Arc::make_mut(area.chunks.get_mut(&key).expect("in the box")).set_block(p, id, meta);
}

/// The harness's fill: a floor at 59 and `layers` of `body` over it.
pub(crate) fn fill(
    area: &mut Area,
    random: &mut JavaRandom,
    floor: &[u8],
    body: &[u8],
    layers: i32,
    mask: u8,
) {
    for x in 0..16 {
        for z in 0..16 {
            for y in 59..60 + layers {
                let of = if y == 59 { floor } else { body };
                let id = of[random.int(of.len() as u32)];
                let meta = random.int(16) as u8 & mask;
                put(
                    area,
                    IVec3::new(x, y, z),
                    id,
                    if id == 0 { 0 } else { meta },
                );
            }
        }
    }
}

/// The harness's sum of every block and its metadata.
pub(crate) fn digest(area: &Area) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for x in 0..SIZE.x {
        for z in 0..SIZE.z {
            for y in 0..SIZE.y {
                let (id, meta) = area.block(FROM + IVec3::new(x, y, z));
                hash = (hash ^ (u64::from(id) * 16 + u64::from(meta)))
                    .wrapping_mul(0x0000_0100_0000_01b3);
            }
        }
    }
    hash
}

/// Thousands of updateTicks of Release 1.0's own classes (BlockVine, BlockStem,
/// BlockNetherStalk, BlockMycelium and BlockMushroom) in a box of random blocks, against ours:
/// the same blocks at the end, as many things dropped, and the random numbers at the same place.
#[test]
fn late_growth_is_release_ones_block_for_block() {
    // What, the seed, the light, the box after it, items dropped and the next random number.
    const JAVA: [(&str, i64, u8, u64, usize, i32); 21] = [
        ("vine", 1, 15, 0x76ef_9732_6f01_60f0, 0, 21_969),
        ("stem", 1, 15, 0x5b03_7f70_739a_d9be, 0, 962_881),
        ("wart", 1, 15, 0x7412_f83e_731c_62c0, 44, 466_119),
        ("mycelium", 1, 15, 0xf894_d25e_b824_2095, 0, 855_714),
        ("mycelium", 1, 3, 0x05ed_a8e3_67dd_a705, 0, 756_988),
        ("mushroom", 1, 15, 0x5878_d581_c8cb_a175, 3, 71_942),
        ("mushroom", 1, 5, 0x967d_9843_0587_01a5, 0, 329_561),
        ("vine", 2, 15, 0x4384_eee9_e57f_1bb1, 0, 832_319),
        ("stem", 2, 15, 0x057b_3f61_b302_09e6, 0, 158_902),
        ("wart", 2, 15, 0xc600_da3f_9a29_d847, 47, 272_374),
        ("mycelium", 2, 15, 0xdbed_894b_eaed_a045, 0, 763_613),
        ("mycelium", 2, 3, 0x1e41_91b2_5a0e_4d05, 0, 757_269),
        ("mushroom", 2, 15, 0xfaf7_6047_01b0_f115, 0, 423_641),
        ("mushroom", 2, 5, 0x1b36_7fba_6704_1d45, 0, 58_423),
        ("vine", 3, 15, 0xa28b_72be_8d03_ef07, 0, 667_986),
        ("stem", 3, 15, 0x04af_dd11_e6ed_bcba, 0, 553_581),
        ("wart", 3, 15, 0x4c18_c9cb_95bc_b6ec, 32, 710_825),
        ("mycelium", 3, 15, 0x7971_8da0_5c40_d515, 0, 226_119),
        ("mycelium", 3, 3, 0x652e_74aa_da7e_5a35, 0, 757_175),
        ("mushroom", 3, 15, 0xd7d1_c1c1_4b58_cde5, 2, 704_145),
        ("mushroom", 3, 5, 0x3e20_71dc_e34d_1de5, 0, 761_562),
    ];
    let _opened = Opened::new(Groups::all());
    let (overworld, nether) = (Generator::new(1), Generator::nether(1));
    let mushrooms = [
        0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 39, 40,
    ];
    for (what, seed, light, box_after, dropped, next) in JAVA {
        let dirt: &[u8] = if light == 15 {
            &[3, 110, 110]
        } else {
            &[3, 110, 1]
        };
        type Case<'a> = (&'a [u8], &'a [u8], i32, u8, &'a [u8], usize);
        let (floor, body, layers, mask, targets, ticks): Case = match what {
            "vine" => (
                &[1, 3],
                &[0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 18, 20, 106, 3],
                6,
                15,
                &[106],
                20000,
            ),
            "stem" => (
                &[60, 60, 60, 3],
                &[0, 0, 0, 104, 104, 105, 86, 103],
                1,
                7,
                &[104, 105],
                60000,
            ),
            "wart" => (&[88, 88, 88, 3], &[0, 115], 1, 3, &[115], 20000),
            "mycelium" => (
                &[3, 3, 110],
                &[0, 0, 0, 0, 3, 110, 1, 20],
                4,
                0,
                &[110],
                4000,
            ),
            _ => (dirt, &mushrooms, 1, 0, &[39, 40], 60000),
        };
        let generator = if what == "wart" { &nether } else { &overworld };
        let mut area = Area::new(generator);
        lit(&mut area, light);
        let mut r = JavaRandom::new(seed);
        fill(&mut area, &mut r, floor, body, layers, mask);
        for x in 0..16 {
            for z in 0..16 {
                let p = IVec3::new(x, 60, z);
                if stem(area.block(p).0) {
                    let (_, meta) = area.block(p - IVec3::Y);
                    put(&mut area, p - IVec3::Y, block::FARMLAND, meta);
                }
            }
        }
        let mut w = Blocks::new(&mut area, JavaRandom::new(0), JavaRandom::new(seed + 100));
        for _ in 0..ticks {
            let x = r.int(16) as i32;
            let y = 59 + r.int(8) as i32;
            let z = r.int(16) as i32;
            let p = IVec3::new(x, y, z);
            let id = w.id(p);
            if !targets.contains(&id) {
                continue;
            }
            if what == "mushroom" {
                w.late_mushroom(p, id);
            } else {
                w.late_random_tick(p, id);
            }
        }
        let drawn = w.draw(1 << 20);
        let got = (digest(&area), area.drops.len(), drawn);
        assert_eq!(
            got,
            (box_after, dropped, next),
            "{what} {seed} in light {light}"
        );
    }
}

/// Block.dropBlockAsItemWithChance of the real classes, for eighteen of the blocks at eight
/// metadata, whole and one in three: as many items and as many random numbers.
#[test]
fn late_drops_are_release_ones() {
    const JAVA: [(i64, u64, usize, i32); 3] = [
        (1, 0xa8e9_65f0_4d76_5325, 217, 954_761),
        (2, 0xa8e9_65f0_4d76_5325, 213, 757_657),
        (3, 0xa8e9_65f0_4d76_5325, 211, 918_981),
    ];
    let _opened = Opened::new(Groups::all());
    let generator = Generator::new(1);
    let blocks = [
        97, 98, 99, 100, 101, 102, 103, 104, 105, 106, 107, 108, 110, 111, 112, 115, 121, 122,
    ];
    for (seed, _, dropped, next) in JAVA {
        let mut area = Area::new(&generator);
        lit(&mut area, 15);
        let mut w = Blocks::new(&mut area, JavaRandom::new(0), JavaRandom::new(seed + 200));
        for id in blocks {
            for meta in 0..8 {
                for chance in [1., 0.3] {
                    w.drop_with_chance(IVec3::new(1, 60, 1), id, meta, chance);
                }
            }
        }
        let drawn = w.draw(1 << 20);
        assert_eq!((area.drops.len(), drawn), (dropped, next), "seed {seed}");
    }
}

fn dropped(id: u8, meta: u8) -> Vec<(u16, u8, u16)> {
    let generator = Generator::new(1);
    let mut area = Area::new(&generator);
    lit(&mut area, 15);
    let mut w = Blocks::new(&mut area, JavaRandom::new(0), JavaRandom::new(3));
    for _ in 0..20 {
        w.drop_as_item(IVec3::new(1, 60, 1), id, meta);
    }
    (area.drops.iter())
        .map(|(_, stack)| (stack.id, stack.count, stack.damage))
        .collect()
}

#[test]
fn late_drops_need_their_rule() {
    use late::*;
    // The block, its metadata, the rule it is of, and what it leaves.
    let cases = [
        (
            STONE_BRICK,
            2,
            Group::StoneBricks,
            u16::from(STONE_BRICK),
            2,
        ),
        (BRICK_STAIR, 0, Group::BrickStairs, BRICK_STAIR.into(), 0),
        (IRON_BARS, 0, Group::Panes, IRON_BARS.into(), 0),
        (FENCE_GATE, 5, Group::FenceGates, FENCE_GATE.into(), 0),
        (MELON_BLOCK, 0, Group::Melons, MELON, 0),
        (PUMPKIN_STEM, 7, Group::Melons, PUMPKIN_SEEDS, 0),
        (MELON_STEM, 7, Group::Melons, MELON_SEEDS, 0),
        (LILY_PAD, 0, Group::LilyPads, LILY_PAD.into(), 0),
        (NETHER_FENCE, 0, Group::NetherBrick, NETHER_FENCE.into(), 0),
        (NETHER_WART, 3, Group::NetherWart, NETHER_WART_ITEM, 0),
        (END_STONE, 0, Group::EndBlocks, END_STONE.into(), 0),
    ];
    let _opened = Opened::new(Groups::default());
    for (id, meta, group, item, damage) in cases {
        late::open(Some(Groups::default().with(group)));
        let left = dropped(id, meta);
        assert!(left.len() >= 15, "{id}: {left:?}");
        assert!(
            left.iter().all(|&s| s == (item, 1, damage)),
            "{id}: {left:?}"
        );
        late::open(Some(Groups::default()));
        assert_eq!(dropped(id, meta), [], "{id} without its rule");
    }
    // Beta's own things come out whatever the rules say, and some leave nothing at all.
    assert!(
        dropped(MYCELIUM, 0)
            .iter()
            .all(|s| s.0 == u16::from(block::DIRT))
    );
    let caps = dropped(RED_CAP, 5);
    assert!(!caps.is_empty() && caps.len() < 20);
    late::open(Some(Groups::all()));
    for id in [GLASS_PANE, SILVERFISH_STONE, VINE] {
        assert_eq!(dropped(id, 0), [], "{id}");
    }
    let warts = dropped(NETHER_WART, 3).len();
    assert!((40..=80).contains(&warts), "{warts}: two to four of each");
    assert_eq!(dropped(NETHER_WART, 2).len(), 20);
    let slices = dropped(MELON_BLOCK, 0).len();
    assert!(
        (60..=140).contains(&slices),
        "{slices}: three to seven of each"
    );
}

#[test]
fn late_random_ticks_leave_a_world_without_them_alone() {
    let generator = Generator::new(1);
    // A mushroom and the ids of these blocks, ticked: what is drawn and what is there after.
    let run = || {
        let mut area = Area::new(&generator);
        lit(&mut area, 5);
        let mut r = JavaRandom::new(1);
        let body = [0, 0, 0, 0, 39, 104, 106, 110, 111, 115, 122];
        fill(&mut area, &mut r, &[3, 60], &body, 1, 7);
        let mut lcg = 5;
        let mut w = Blocks::new(&mut area, JavaRandom::new(0), JavaRandom::new(9));
        for _ in 0..300 {
            w.random_ticks(
                (0, 0),
                &mut lcg,
                false,
                &mut JavaRandom::new(0),
                &mut 9,
                None,
            );
        }
        (w.draw(1 << 20), digest(&area))
    };
    let held = Installing::new(Content::default());
    let before = run();
    assert_eq!(run(), before);
    for id in 97..=122 {
        assert!(!ours(id) && !ticks_randomly(id) && !burns(id), "{id}");
        assert_eq!((fire_chances(id), mobility(id)), ((0, 0), None), "{id}");
    }
    assert!(!given(late::MYCELIUM));
    drop(held);
    let _opened = Opened::new(Groups::all());
    assert_ne!(run(), before, "and they live where they are known");
}

/// The mushrooms' rate is Release 1.0's with its mycelium, and Beta's without.
#[test]
fn late_mushrooms_crowd_only_with_mycelium() {
    let generator = Generator::new(1);
    let count = |groups: Option<Groups>| {
        late::open(groups);
        let mut area = Area::new(&generator);
        lit(&mut area, 5);
        fill(&mut area, &mut JavaRandom::new(1), &[1], &[0], 1, 0);
        put(&mut area, IVec3::new(8, 60, 8), block::BROWN_MUSHROOM, 0);
        let mut w = Blocks::new(&mut area, JavaRandom::new(0), JavaRandom::new(9));
        for _ in 0..3000 {
            for i in 0..256 {
                let p = IVec3::new(i % 16, 60, i / 16);
                if w.id(p) == block::BROWN_MUSHROOM {
                    w.random_tick(p, block::BROWN_MUSHROOM);
                }
            }
        }
        (0..256)
            .filter(|i| w.id(IVec3::new(i % 16, 60, i / 16)) == block::BROWN_MUSHROOM)
            .count()
    };
    let _opened = Opened::new(Groups::default());
    let beta = count(Some(Groups::default().with(Group::Vines)));
    let one = count(Some(Groups::default().with(Group::Mycelium)));
    // Beta's go on until they cover the floor; Release 1.0's stop at five about.
    assert!(one > 1 && beta > one * 2, "{beta} and {one}");
}

#[test]
fn late_plants_need_what_holds_them() {
    use late::*;
    let _opened = Opened::new(Groups::all());
    let generator = Generator::new(1);
    let mut area = Area::new(&generator);
    lit(&mut area, 15);
    let mut w = Blocks::new(&mut area, JavaRandom::new(0), JavaRandom::new(2));
    let p = IVec3::new(4, 60, 4);
    for (id, soil, other) in [
        (PUMPKIN_STEM, block::FARMLAND, block::SAND),
        (MELON_STEM, block::FARMLAND, block::DIRT),
        (NETHER_WART, block::SOULSAND, block::NETHERRACK),
        (LILY_PAD, block::WATER_STILL, block::STONE),
    ] {
        w.set(p - IVec3::Y, soil);
        w.set_with_meta_notify(p, id, 3);
        w.set_notify(p + IVec3::X, block::STONE);
        w.set_notify(p + IVec3::X, block::AIR);
        assert_eq!((w.id(p), w.meta(p)), (id, 3), "{id} stays");
        w.set_notify(p - IVec3::Y, other);
        assert_eq!(w.id(p), block::AIR, "{id} goes with its soil");
    }
    // A vine on two walls lets go of the one that is gone, hangs from the vine above it, and
    // the whole of it goes with the last wall.
    let (west, south) = (p + IVec3::NEG_X, p + IVec3::Z);
    w.set(west, block::STONE);
    w.set(south, block::GLASS);
    w.set_with_meta(p, VINE, 1 | 2);
    w.set_with_meta(p - IVec3::Y, VINE, 2);
    w.set_with_meta(p - IVec3::Y * 2, VINE, 2);
    w.set_notify(south, block::AIR);
    assert_eq!((w.id(p), w.meta(p)), (VINE, 2));
    w.set_notify(west, block::AIR);
    for down in 0..3 {
        assert_eq!(w.id(p - IVec3::Y * down), block::AIR, "{down} down");
    }
    // Farmland keeps for a stem as it does for wheat.
    let field = IVec3::new(8, 60, 8);
    let mut kept = |above: u8| {
        w.set(field, block::FARMLAND);
        w.set_with_meta(field + IVec3::Y, above, 0);
        for _ in 0..200 {
            w.farmland(field);
        }
        w.id(field) == block::FARMLAND
    };
    assert!(kept(PUMPKIN_STEM) && kept(MELON_STEM) && !kept(block::AIR));
}

#[test]
fn late_mycelium_keeps_mushrooms_in_the_light() {
    let _opened = Opened::new(Groups::all());
    let generator = Generator::new(1);
    let mut area = Area::new(&generator);
    lit(&mut area, 15);
    let mut w = Blocks::new(&mut area, JavaRandom::new(0), JavaRandom::new(2));
    let p = IVec3::new(4, 60, 4);
    for (soil, stays) in [(late::MYCELIUM, true), (block::DIRT, false)] {
        w.set(p - IVec3::Y, soil);
        assert_eq!(w.can_stay(p, block::RED_MUSHROOM), stays);
    }
}

#[test]
fn late_dragon_egg_falls() {
    let _opened = Opened::new(Groups::all());
    let generator = Generator::new(1);
    let mut area = Area::new(&generator);
    crate::block_update::tests::floor(&mut area);
    let p = IVec3::new(4, 70, 4);
    let mut w = Blocks::new(&mut area, JavaRandom::new(0), JavaRandom::new(2));
    w.set_notify(p, late::DRAGON_EGG);
    crate::block_update::tests::run(&mut area, 2);
    assert_eq!(
        area.block(p).0,
        late::DRAGON_EGG,
        "not before its three ticks"
    );
    crate::block_update::tests::run(&mut area, 2);
    assert_eq!(area.block(p).0, block::AIR);
    assert_eq!(area.block(IVec3::new(4, 64, 4)).0, late::DRAGON_EGG);
}

#[test]
fn late_vines_burn_and_pistons_know_the_rest() {
    let _opened = Opened::new(Groups::all());
    assert_eq!(fire_chances(late::VINE), (15, 100));
    assert_eq!(fire_chances(late::FENCE_GATE), (0, 0));
    assert!(burns(late::FENCE_GATE) && !burns(late::NETHER_FENCE));
    use crate::pistons::{container, mobility, movable};
    for id in [
        late::MELON_BLOCK,
        late::VINE,
        late::LILY_PAD,
        late::DRAGON_EGG,
    ] {
        assert_eq!(mobility(id), 1, "{id} breaks");
        assert!(movable(id, 0, true) && !movable(id, 0, false), "{id}");
    }
    for id in [
        late::STONE_BRICK,
        late::GLASS_PANE,
        late::FENCE_GATE,
        late::MYCELIUM,
    ] {
        assert!(mobility(id) == 0 && movable(id, 0, false), "{id} moves");
    }
    assert!(
        !movable(late::END_PORTAL_FRAME, 0, true),
        "it can't be dug either"
    );
    assert!(container(late::ENCHANTMENT_TABLE) && !container(late::CAULDRON));
    // A vine by a fire is burnt away.
    let generator = Generator::new(1);
    let mut area = Area::new(&generator);
    lit(&mut area, 15);
    let mut w = Blocks::new(&mut area, JavaRandom::new(0), JavaRandom::new(2));
    let p = IVec3::new(4, 60, 4);
    w.set(p - IVec3::Y, block::NETHERRACK);
    w.set(p + IVec3::X * 2, block::STONE);
    w.set_with_meta(p + IVec3::X, late::VINE, 8);
    w.set(p, block::FIRE);
    for _ in 0..50 {
        w.fire(p);
    }
    assert_ne!(w.id(p + IVec3::X), late::VINE);
}
