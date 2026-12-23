use super::*;
use crate::{
    decoration::tests::Area,
    generation::Generator,
    late::{Groups, Opened},
    late_growth::tests::{digest, fill, lit},
};

/// WorldGenBigMushroom of the real Release 1.0, four hundred tries in one box, against ours:
/// the same blocks and the random numbers at the same place.
#[test]
fn late_big_mushrooms_are_release_ones() {
    const JAVA: [(i64, u64, usize, i32); 3] = [
        (1, 0x38a4_e4b6_c1d4_f1ad, 0, 440_753),
        (2, 0x2ab3_a1ab_3b7a_8d85, 0, 797_649),
        (3, 0x84bd_3a60_026a_2de1, 0, 329_158),
    ];
    let _opened = Opened::new(Groups::all());
    let generator = Generator::new(1);
    let body = [
        0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 18,
    ];
    for (seed, box_after, _, next) in JAVA {
        let mut area = Area::new(&generator);
        lit(&mut area, 5);
        let mut r = JavaRandom::new(seed);
        fill(&mut area, &mut r, &[3, 2, 110, 110, 1], &body, 1, 0);
        let mut random = JavaRandom::new(seed + 100);
        let mut grew = 0;
        for _ in 0..400 {
            let (x, z) = (r.int(16) as i32, r.int(16) as i32);
            let kind = (r.int(3) as u8).checked_sub(1);
            grew += u32::from(grow(&mut area, &mut random, IVec3::new(x, 60, z), kind));
        }
        assert!(grew > 3);
        let next_drawn = random.int(1 << 20) as i32;
        assert_eq!(
            (digest(&area), next_drawn),
            (box_after, next),
            "seed {seed}"
        );
    }
}
