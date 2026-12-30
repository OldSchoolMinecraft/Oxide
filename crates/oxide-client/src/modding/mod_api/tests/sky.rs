//! `oxide.sky` and `oxide.world.time`.

use super::*;
use crate::modding::mod_sky::{Mask, Place, SkyFrame, Star, Texture};

#[test]
fn the_worlds_time_is_read_in_a_world() {
    let (vm, state, view) =
        running(r#"oxide.events.on("tick", function() print(oxide.world.time()) end)"#);
    let mut errors = Vec::new();
    view.borrow_mut().in_world = true;
    vm.emit(&Event::Tick, &mut budget(), &mut errors);
    view.borrow_mut().time = Some(30_000.5);
    vm.emit(&Event::Tick, &mut budget(), &mut errors);
    view.borrow_mut().in_world = false;
    vm.emit(&Event::Tick, &mut budget(), &mut errors);
    assert!(errors.is_empty(), "{errors:?}");
    assert_eq!(log_of(&state), ["", "30000.5", ""]);
}

#[test]
fn a_mods_fixed_sky_is_held_for_the_host() {
    let (_vm, state, _) = running(
        r#"
        oxide.sky.set({
            stars = { 101.29, -16.72, 1.4, 0x8090FF, 10, 200, 0.001, 0xFFFFFF },
            haze = { 266.4, -28.9, 90, 0x0A0C10 },
            lines = { 10, 0, 30, 0 },
        })
        -- What is wrong is said.
        print(pcall(oxide.sky.set, { stars = { 1, 2, 3 } }))
        print(pcall(oxide.sky.set, { lines = { 1, 2, 3, 4, 5 } }))
        print(pcall(oxide.sky.set, 5))
        "#,
    );
    let log = log_of(&state);
    assert!(
        log[0].contains("four numbers each (ra, dec, size, color)"),
        "{log:?}"
    );
    assert!(
        log[1].contains("four numbers each (ra, dec, ra, dec)"),
        "{log:?}"
    );
    assert!(log[2].contains("a table, or nil"), "{log:?}");
    let mut state = state.borrow_mut();
    assert!(std::mem::take(&mut state.sky_changed));
    let sky = state.sky.clone().expect("the sky is set");
    assert_eq!(
        sky.stars.as_deref(),
        Some(
            &[
                Star {
                    ra: 101.29,
                    dec: -16.72,
                    size: 1.4,
                    color: [128. / 255., 144. / 255., 1.],
                },
                // What is out of bounds is brought within them.
                Star {
                    ra: 10.,
                    dec: 90.,
                    size: 0.02,
                    color: [1.; 3],
                },
            ][..]
        )
    );
    assert_eq!(sky.lines, [[10., 0., 30., 0.]]);
    assert_eq!((sky.haze.len(), sky.haze[0].size), (1, 40.));
    drop(state);
    // The same sky again is no change; lines alone leave the game's stars; nil gives the
    // game's sky back.
    let (_vm, state, _) = running(
        r#"
        oxide.sky.set({ lines = { 10, 0, 30, 0 } })
        oxide.sky.set({ lines = { 10, 0, 30, 0 } })
        "#,
    );
    assert!(
        state
            .borrow()
            .sky
            .as_ref()
            .is_some_and(|sky| sky.stars.is_none())
    );
    let (_vm, state, _) = running("oxide.sky.set({ stars = {} }) oxide.sky.set(nil)");
    assert!(state.borrow().sky.is_none() && state.borrow().sky_changed);
}

#[test]
fn what_a_mod_draws_in_the_sky_is_held_until_it_draws_again() {
    let (vm, state, _) = running(
        r#"
        oxide.sky.draw({
            latitude = 35, sidereal = 400, stars = 2, twinkle = 0.3, lines = 0.5,
            line_color = 0x0000FF, sun = false, darkness = 0.8, glow = -20,
            sprites = {
                { ra = 10, dec = 120, size = 33, texture = "sun",
                  mask = { ra = 11, dec = 1, size = 9, round = true } },
                { x = 0, y = 3, z = 4, width = 6, height = 2, texture = "streak",
                  toward = { x = 0, y = 1, z = 0 }, color = 0xFF8000, alpha = 9, solid = true },
                { ra = 0, dec = 0, texture = 137, phase = 1.5, body = 0.25, dark = 0.5, round = true,
                  rotation = 45 },
                { ra = 0, dec = 0 },
                { ra = 0, dec = 0, texture = 511 },
            },
        })
        print(pcall(oxide.sky.draw, { sprites = { { size = 1 } } }))
        print(pcall(oxide.sky.draw, { sprites = { { ra = 0, dec = 0, texture = "star" } } }))
        print(pcall(oxide.sky.draw, true))
        print(pcall(oxide.sky.draw, { sprites = { { ra = 0, dec = 0, texture = 512 } } }))
        oxide.events.on("tick", function() oxide.sky.draw(nil) end)
        "#,
    );
    let log = log_of(&state);
    assert!(log[0].contains("a sprite needs its place"), "{log:?}");
    assert!(
        log[1].contains("dot, square, disc, glow, streak, sun, moon or a tile"),
        "{log:?}"
    );
    assert!(log[2].contains("a table, or nil"), "{log:?}");
    assert!(log[3].contains("from 0 to 511"), "{log:?}");
    let frame = state.borrow().sky_frame.clone().expect("a frame was drawn");
    let layer = |name: &str| {
        crate::assets::UI_FILES
            .iter()
            .position(|file| *file == name)
            .unwrap() as u8
    };
    assert_eq!(
        SkyFrame {
            sprites: Vec::new(),
            ..(*frame).clone()
        },
        SkyFrame {
            latitude: 35.,
            sidereal: Some(400.),
            stars: Some(1.),
            twinkle: 0.3,
            lines: 0.5,
            line_color: [0., 0., 1.],
            sun: false,
            moon: true,
            darkness: 0.8,
            glow: -20.,
            sprites: Vec::new(),
        }
    );
    let [sun, trail, moon, dot, low] = &frame.sprites[..] else {
        panic!("{:?}", frame.sprites);
    };
    assert_eq!(sun.place, Place::Equatorial(10., 90.));
    assert_eq!((sun.width, sun.height), (33., 33.));
    assert_eq!(sun.texture, Texture::Game(layer("terrain/sun.png")));
    assert_eq!(
        sun.mask,
        Some(Mask {
            place: Place::Equatorial(11., 1.),
            size: 9.,
            round: true,
        })
    );
    assert_eq!(trail.place, Place::Horizon(glam::Vec3::new(0., 3., 4.)));
    assert_eq!(
        (trail.width, trail.height, trail.texture),
        (6., 2., Texture::Streak)
    );
    assert_eq!(trail.toward, Some(Place::Horizon(glam::Vec3::Y)));
    assert_eq!(trail.color, [1., 128. / 255., 0., 4.]);
    assert!(trail.solid && !sun.solid);
    assert_eq!(
        (moon.texture, moon.phase),
        (Texture::Tile(137), Some((1.5, 0.25)))
    );
    assert!(moon.round && moon.rotation == 45. && moon.dark == 0.5 && sun.dark == 0.);
    assert_eq!(
        (dot.texture, dot.width, dot.color),
        (Texture::Dot, 1., [1.; 4])
    );
    assert_eq!(low.texture, Texture::Tile(511));
    // nil draws nothing.
    let mut errors = Vec::new();
    vm.emit(&Event::Tick, &mut budget(), &mut errors);
    assert!(errors.is_empty(), "{errors:?}");
    assert!(state.borrow().sky_frame.is_none());
}
