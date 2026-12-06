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
