//! The End against Release 1.0's own classes: `tests/fixtures/worldgen-1.0/end.txt.gz` is what
//! a World of WorldProviderEnd held after its chunks were loaded, with World.rand given the
//! chunk's seed before each populate (the README there).
use super::*;
use crate::{
    decoration::tests::{Area, with_stack},
    generation::Generator,
    layered::tests::fixture,
    rules::WorldGen,
};

fn rules(end: bool) -> Arc<WorldGen> {
    Arc::new(WorldGen {
        end,
        ..WorldGen::default()
    })
}

#[test]
fn late_end_chunks_are_java_s() {
    let _open = late::Opened::new(late::Groups::all());
    let text = fixture(include_bytes!(
        "../../../tests/fixtures/worldgen-1.0/end.txt.gz"
    ));
    let mut lines = text.iter().peekable();
    let (mut chunks, mut crystals, mut dragons, mut stone, mut towers) = (0, 0, 0, 0, 0);
    while let Some(world) = lines.next() {
        let head: Vec<i64> = (world.split(' ').skip(1))
            .map(|n| n.parse().unwrap())
            .collect();
        let (seed, x0, z0, n) = (head[0], head[1] as i32, head[2] as i32, head[3] as i32);
        let generator = Generator::with(seed, DIMENSION, rules(true)).expect("the End");
        with_stack(|| {
            let mut area = Area::new(&generator);
            for x in x0..x0 + n {
                for z in z0..z0 + n {
                    area.load((x, z));
                }
            }
            while lines.peek().is_some_and(|line| line.starts_with("chunk")) {
                let c: Vec<i32> = (lines.next().unwrap().split(' ').skip(1))
                    .map(|n| n.parse().unwrap())
                    .collect();
                let key = (c[0], c[1]);
                assert_eq!(area.populated.contains(&key), c[2] == 1, "{key:?}");
                let mut at = 0;
                let ours = &area.chunks[&key];
                for run in lines.next().unwrap().split(' ').skip(1) {
                    let (id, count) = run.split_once('x').unwrap();
                    let (id, count): (u8, usize) = (id.parse().unwrap(), count.parse().unwrap());
                    for i in at..at + count {
                        assert_eq!(ours.block[i], id, "seed {seed} chunk {key:?} block {i}");
                    }
                    stone += if id == late::END_STONE { count } else { 0 };
                    towers += if id == block::OBSIDIAN { count } else { 0 };
                    at += count;
                }
                assert_eq!(at, 32768);
                assert!(ours.sky_light.inner.iter().all(|&light| light == 0));
                chunks += 1;
            }
            let mut java = Vec::new();
            while lines.peek().is_some_and(|line| line.starts_with("entity")) {
                java.push(lines.next().unwrap().clone());
            }
            let mut ours: Vec<String> = (area.made.iter())
                .map(|&(what, at, yaw)| {
                    // An EntityEnderCrystal's posY is half its height up it (yOffset).
                    let (name, up) = match what {
                        Made::Crystal => ("EntityEnderCrystal", 1.),
                        Made::Dragon => ("EntityDragon", 0.),
                    };
                    format!("{name} {:?} {:?} {:?} {yaw}", at.x, at.y + up, at.z)
                })
                .collect();
            let mut theirs: Vec<String> = (java.iter())
                .map(|line| {
                    let v: Vec<&str> = line.split(' ').collect();
                    // Float.toHexString: a mantissa in hex and a power of two.
                    let (mantissa, power) = v[5].strip_prefix("0x1.").unwrap().split_once('p').unwrap();
                    let part = f64::from(u32::from_str_radix(mantissa, 16).unwrap())
                        / 16_f64.powi(mantissa.len() as i32);
                    let yaw = ((1. + part) * 2_f64.powi(power.parse().unwrap())) as f32;
                    format!("{} {} {} {} {yaw}", v[1], v[2], v[3], v[4])
                })
                .collect();
            ours.sort();
            theirs.sort();
            assert_eq!(ours, theirs, "seed {seed}");
            crystals += ours.iter().filter(|e| e.contains("Crystal")).count();
            dragons += ours.iter().filter(|e| e.contains("Dragon")).count();
        });
    }
    assert_eq!((chunks, crystals, dragons), (83, 7, 1));
    assert!(stone > 100_000 && towers > 500, "{stone} {towers}");
}

#[test]
fn late_end_is_the_rule_s_and_a_mod_s_dimension_comes_first() {
    assert!(Generator::with(5, DIMENSION, rules(false)).is_none());
    let generator = Generator::with(5, DIMENSION, rules(true)).expect("the End");
    assert!(generator.end.is_some());
    // A mod that has dimension 1 keeps it, whatever the world's rules say.
    let mut content = crate::content::Content::default();
    content
        .dimensions
        .insert(DIMENSION, crate::dimension::Dimension::default());
    let _held = crate::content::Installing::new(content);
    late::open(Some(late::Groups::all()));
    let generator = Generator::with(5, DIMENSION, rules(true)).expect("the mod's");
    assert!(generator.end.is_none() && generator.islands.is_some());
    assert!(!is(DIMENSION));
    late::open(None);
}

#[test]
fn late_end_light_is_dim_and_never_dark() {
    let dark = lightmap(0);
    assert!(dark[1] > dark[2] && dark[2] > dark[0]);
    assert!((dark[0] - 0.2412).abs() < 1e-4);
    assert!(lightmap(15).iter().all(|&c| c > 0.98));
}
