use super::*;
#[test]
fn wet_wolf_shakes_and_tilts_head() {
    let mut wolf = MobAnimation::default();
    // Wet, it waits; the server's status 8 starts the shake once it's out.
    wolf.tick_wolf(true);
    wolf.start_shake();
    assert_eq!(wolf.wolf_shade(0.), Some(0.75));
    let mut swayed = 0_f32;
    let mut ticks = 0;
    while wolf.shaking {
        wolf.tick_wolf(false);
        swayed = swayed.max(wolf.shake_angle(1., 0.).abs());
        ticks += 1;
    }
    assert_eq!(
        ticks, 42,
        "prevTimeWolfIsShaking reaches 2 on the 42nd tick"
    );
    assert!(swayed > 0.3, "{swayed}");
    assert_eq!((wolf.wolf_shade(0.), wolf.shake_angle(1., 0.)), (None, 0.));
    // getInterestedAngle eases in by 0.4 a tick to 0.15 pi.
    wolf.mirror_wolf(true, (0., 0.), false);
    assert!((wolf.interest_angle(1.) - 0.4 * 0.15 * std::f32::consts::PI).abs() < 1e-6);
    for _ in 0..40 {
        wolf.mirror_wolf(true, (0., 0.), false);
    }
    assert!((wolf.interest_angle(1.) - 0.15 * std::f32::consts::PI).abs() < 1e-5);
}
#[test]
fn slime_squish_decays() {
    let mut state = MobAnimation::default();
    state.tick(55, DVec3::ZERO, false, true, 0.);
    state.tick(55, DVec3::Y * 0.1, false, false, 0.);
    assert!((state.squish(1.) - 0.6).abs() < 1e-6);
    state.tick(55, -DVec3::Y * 0.1, false, true, 0.);
    assert!((state.squish(1.) + 0.3).abs() < 1e-6);
    state.tick(55, DVec3::ZERO, false, true, 0.);
    assert!((state.squish(1.) + 0.18).abs() < 1e-6);
}
#[test]
fn squid_pulse_and_dry_pose() {
    let mut state = MobAnimation::default();
    let mut maximum = 0_f32;
    for _ in 0..31 {
        state.tick(94, DVec3::Z * 0.02, true, false, 0.);
        maximum = maximum.max(state.squid(1.)[0]);
    }
    assert!(maximum > 0.7);
    assert_eq!(state.squid(1.)[0], 0.);
    for _ in 0..200 {
        state.tick(94, DVec3::ZERO, false, false, 0.);
    }
    assert!(state.squid(1.)[1] < -1.5);
}

#[test]
fn dragon_remembers_where_it_faced_and_how_high_it_was() {
    let mut animation = MobAnimation::default();
    assert!(animation.dragon().is_none());
    for tick in 0..20 {
        animation.tick_dragon(90., 10. + f64::from(tick) * 0.5, DVec3::Y * 0.5);
    }
    let trail = animation.dragon().unwrap();
    // A whole tick in, it is this tick's; at its start, the tick before's.
    assert_eq!(trail.offsets(0, 1.), (90., 19.5));
    assert_eq!(trail.offsets(0, 0.), (90., 19.));
    assert_eq!(trail.offsets(3, 1.).1, 18.);
    assert_eq!(trail.offsets(3, 0.5).1, 17.75);
    // Before its first tick it was where it began.
    assert_eq!(trail.offsets(40, 1.), (90., 10.));
}

#[test]
fn dragon_turns_its_trail_no_faster_than_a_dragon_wheels() {
    let mut animation = MobAnimation::default();
    animation.tick_dragon(170., 0., DVec3::ZERO);
    // Twenty degrees on, across where the angle wraps: ten of them this tick.
    animation.tick_dragon(-170., 0., DVec3::ZERO);
    let (yaw, _) = animation.dragon().unwrap().offsets(0, 1.);
    assert_eq!(yaw, 180.);
    // Halfway through that tick it is halfway there.
    assert_eq!(animation.dragon().unwrap().offsets(0, 0.5).0, 175.);
    animation.tick_dragon(-170., 0., DVec3::ZERO);
    animation.tick_dragon(-170., 0., DVec3::ZERO);
    let (yaw, _) = animation.dragon().unwrap().offsets(0, 1.);
    assert_eq!((yaw + 180.).rem_euclid(360.) - 180., -170.);
    // The other way round is the short way too.
    animation.tick_dragon(175., 0., DVec3::ZERO);
    let (yaw, _) = animation.dragon().unwrap().offsets(0, 1.);
    assert_eq!((yaw + 180.).rem_euclid(360.) - 180., -180.);
}

#[test]
fn dragon_beats_its_wings_slower_the_faster_it_flies() {
    let beats = |delta: DVec3| {
        let mut animation = MobAnimation::default();
        for _ in 0..10 {
            animation.tick_dragon(0., 0., delta);
        }
        let trail = animation.dragon().unwrap();
        // The beat is drawn between the last tick's and this one's.
        assert!(trail.beat(0.) < trail.beat(0.5) && trail.beat(0.5) < trail.beat(1.));
        trail.beat(1.)
    };
    let hovering = beats(DVec3::ZERO);
    assert!((hovering - 0.8).abs() < 1e-5, "{hovering}");
    assert!(beats(DVec3::X * 0.1) < hovering / 2.);
    assert!(beats(DVec3::Y * 0.05) > hovering);
    assert!(beats(DVec3::NEG_Y * 0.05) < hovering);
}

#[test]
fn rabbit_stretches_through_a_jump_from_leaving_the_ground() {
    let mut animation = MobAnimation::default();
    // On the ground there is no jump to be part-way through.
    for _ in 0..5 {
        animation.tick_rabbit(false, 0);
        assert_eq!(animation.hop(1.), 0.);
    }
    // It leaves the ground: the jump runs its eight ticks, whether or not it has landed.
    let mut last = 0.;
    for tick in 1..=8 {
        animation.tick_rabbit(tick < 6, 0);
        let now = animation.hop(1.);
        assert!(
            (now - tick as f32 / 8.).abs() < 1e-6,
            "{now} at tick {tick}"
        );
        // Between ticks it is drawn between the two.
        assert!((animation.hop(0.5) - (last + now) / 2.).abs() < 1e-6);
        last = now;
    }
    // Then it is over, until it leaves the ground again.
    animation.tick_rabbit(false, 0);
    assert_eq!((animation.hop(0.), animation.hop(1.)), (0., 0.));
    animation.tick_rabbit(false, 0);
    assert_eq!(animation.hop(1.), 0.);
    animation.tick_rabbit(true, 0);
    assert!(animation.hop(1.) > 0.);
    // Staying in the air, as in a long fall, does not begin another.
    for _ in 0..8 {
        animation.tick_rabbit(true, 0);
    }
    assert_eq!(animation.hop(1.), 0.);
    animation.tick_rabbit(true, 0);
    assert_eq!(animation.hop(1.), 0.);
}

/// A patted pet rabbit goes through a hop at each new pat, on the ground as well: one whose
/// owner's client moves it cannot be made to leave it here. A pat that is still the same one
/// begins no other.
#[test]
fn a_rabbit_hops_at_each_new_pat() {
    let mut animation = MobAnimation::default();
    animation.tick_rabbit(false, 1);
    assert!((animation.hop(1.) - 0.125).abs() < 1e-6);
    // The same pat for the rest of the hop and after it: the one hop.
    for _ in 0..8 {
        animation.tick_rabbit(false, 1);
    }
    assert_eq!(animation.hop(1.), 0.);
    animation.tick_rabbit(false, 1);
    assert_eq!(animation.hop(1.), 0.);
    // The next pat is told apart from it, and so is one after the pats are over.
    animation.tick_rabbit(false, 2);
    assert!(animation.hop(1.) > 0.);
    for _ in 0..10 {
        animation.tick_rabbit(false, 0);
    }
    assert_eq!(animation.hop(1.), 0.);
    animation.tick_rabbit(false, 2);
    assert!(animation.hop(1.) > 0.);
}

/// A patted cat's head goes over on one side, as far as a wolf's does with interest, and
/// comes back when the pat is over.
#[test]
fn a_patted_cat_holds_its_head_on_one_side() {
    let mut animation = MobAnimation::default();
    assert_eq!(animation.interest_angle(1.), 0.);
    for _ in 0..20 {
        animation.tick_patted(true);
    }
    let over = animation.interest_angle(1.);
    assert!((over - 0.15 * std::f32::consts::PI).abs() < 1e-3, "{over}");
    for _ in 0..20 {
        animation.tick_patted(false);
    }
    assert!(animation.interest_angle(1.) < 1e-3);
}

#[test]
fn parrot_opens_its_wings_in_the_air_and_folds_them_on_the_ground() {
    let mut animation = MobAnimation::default();
    // On the ground they are folded: there is no beat.
    for _ in 0..5 {
        animation.tick_parrot(false);
        assert_eq!(animation.parrot_beat(1.), 0.);
    }
    // In the air they are at full speed within a tick, and beat between nothing and two.
    animation.tick_parrot(true);
    let mut beats = Vec::new();
    for _ in 0..20 {
        animation.tick_parrot(true);
        let beat = animation.parrot_beat(1.);
        assert!((0. ..=2.).contains(&beat), "{beat}");
        // Between ticks it is drawn between the two.
        let (before, half) = (animation.parrot_beat(0.), animation.parrot_beat(0.5));
        assert!(half >= before.min(beat) - 0.6 && half <= before.max(beat) + 0.6);
        beats.push(beat);
    }
    let (least, most) = beats
        .iter()
        .fold((f32::MAX, f32::MIN), |(lo, hi), b| (lo.min(*b), hi.max(*b)));
    assert!(least < 0.5 && most > 1.5, "{least} to {most}");
    // Down again, they fold over a few ticks and stay folded.
    for _ in 0..5 {
        animation.tick_parrot(false);
    }
    assert_eq!(animation.parrot_beat(1.), 0.);
}
