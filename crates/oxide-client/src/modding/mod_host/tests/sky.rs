//! The Better Night Sky mod in `mods/better-night-sky`, run by the real host.

use super::*;
use crate::modding::mod_sky::{Place, SkyFrame, Sprite, Texture, equatorial};
use glam::Vec3;
use std::sync::Arc;

/// The sky the mod draws at a time of the world's.
fn sky_at(host: &mut ModHost, time: f64) -> Arc<SkyFrame> {
    let view = HostView {
        time: Some(time),
        ..standing(true, (0., 0.))
    };
    host.frame(Some(view), 0.016, true);
    host.sky_frame().expect("the mod draws a sky in a world")
}

fn layer(name: &str) -> Texture {
    Texture::Game(
        crate::assets::UI_FILES
            .iter()
            .position(|file| *file == name)
            .unwrap() as u8,
    )
}

fn body<'a>(frame: &'a SkyFrame, picture: &str) -> &'a Sprite {
    let texture = layer(picture);
    frame
        .sprites
        .iter()
        .rfind(|sprite| sprite.texture == texture)
        .unwrap_or_else(|| panic!("no {picture} in the sky"))
}

/// Where a sprite is by the world's axes, as the frame turns the stars.
fn seen(frame: &SkyFrame, sprite: &Sprite) -> Vec3 {
    match sprite.place {
        Place::Equatorial(ra, dec) => frame.rotation(0.) * equatorial(ra, dec),
        Place::Horizon(direction) => direction.normalize(),
    }
}

fn height(place: Vec3) -> f32 {
    place.y.asin().to_degrees()
}

const DAY: f64 = 24_000.;

#[test]
fn the_better_night_sky_mod_fixes_the_real_stars() {
    let (root, mut host) = bundled("host-night-sky-stars", "better-night-sky");
    let row = host.rows().remove(0);
    assert_eq!(
        (row.name.as_str(), row.version.as_str(), &row.status),
        ("Better Night Sky", "1.1.0", &Status::Enabled),
        "{:#?}",
        host.log(20)
    );
    let sky = host
        .take_sky()
        .expect("the sky changed")
        .expect("the mod fixed one");
    assert!(host.take_sky().is_none(), "taken once");
    // The visitor is models in the world now, not a picture in the sky: it takes none of
    // the atlas's tiles, and loads its saucer and cow (`tests/visitor.rs` follows a visit).
    assert!(host.take_tiles().is_none_or(|tiles| tiles.is_empty()));
    let (uploads, _) = host.take_textures();
    assert_eq!(
        uploads
            .iter()
            .filter(|upload| (upload.width, upload.height) == (64, 64))
            .count(),
        7,
        "the visitor's seven models"
    );
    // The catalogue to magnitude 6 and the Milky Way's haze; the 88 constellations' lines.
    let stars = sky.stars.as_ref().expect("stars of its own");
    assert_eq!((stars.len(), sky.lines.len()), (5044 + 1200, 743));
    assert_eq!(sky.haze.len(), 600);
    // Sirius first, the brightest and so the largest; the faint ones small and dim.
    let sirius = stars[0];
    assert_eq!((sirius.ra, sirius.dec), (101.29, -16.72));
    assert!(sirius.size > 1.3 && sirius.color[2] > 0.95, "{sirius:?}");
    assert!(stars[..5044].iter().all(|star| star.size <= sirius.size));
    let faint = stars[5043];
    assert!(faint.size == 0.28 && faint.color[0] < 0.35, "{faint:?}");
    // Betelgeuse is red and Rigel blue.
    let near = |ra: f32, dec: f32| {
        stars[..5044]
            .iter()
            .find(|star| (star.ra - ra).abs() < 0.05 && (star.dec - dec).abs() < 0.05)
            .unwrap_or_else(|| panic!("no star at {ra}, {dec}"))
    };
    let (betelgeuse, rigel) = (near(88.79, 7.41), near(78.63, -8.2));
    assert!(
        betelgeuse.color[0] > betelgeuse.color[2] * 1.5,
        "{betelgeuse:?}"
    );
    assert!(rigel.color[2] > rigel.color[0], "{rigel:?}");
    // The Milky Way keeps to its plane: most of its haze within 20 degrees of it.
    let pole = equatorial(192.86, 27.13);
    let in_plane = stars[5044..]
        .iter()
        .filter(|star| equatorial(star.ra, star.dec).dot(pole).abs() < 20_f32.to_radians().sin())
        .count();
    assert!(in_plane > 1000, "{in_plane}");
    assert!(
        sky.haze
            .iter()
            .all(|patch| patch.size >= 4. && patch.color[1] < 0.12)
    );
    // Outside a world nothing is drawn but the fixed stars.
    host.frame(Some(HostView::default()), 0.016, true);
    assert!(host.sky_frame().is_none());
    healthy_mod(&mut host, "better-night-sky");
    // Switched off: the game's sky back.
    assert!(host.set_enabled("better-night-sky", false).is_ok());
    assert_eq!(host.take_sky(), Some(None));
    assert!(host.sky_frame().is_none());
    drop(host);
    cleanup(&root);
}

#[test]
fn the_better_night_sky_mod_moves_the_sun_and_the_moon() {
    let (root, mut host) = bundled("host-night-sky-sun", "better-night-sky");
    // The mod's sun and moon stand in for the game's, seen from 30 degrees north.
    let noon = sky_at(&mut host, 6000.);
    assert!(!noon.sun && !noon.moon && noon.latitude == 30.);
    assert_eq!(noon.stars, Some(0.), "no stars at noon");
    let sun = body(&noon, "terrain/sun.png");
    assert!((sun.width - 33.4).abs() < 0.01 && sun.mask.is_none());
    // Spring: the noon sun is on the equator, 60 degrees up and due south (+X).
    let place = seen(&noon, sun);
    assert!(
        (height(place) - 60.).abs() < 1. && place.x > 0. && place.z.abs() < 0.01,
        "{place}"
    );
    // Midsummer, a quarter of the 96-day year on, it rides 23 degrees higher; midwinter
    // as much lower.
    let summer = sky_at(&mut host, 24. * DAY + 6000.);
    let winter = sky_at(&mut host, 72. * DAY + 6000.);
    let (high, low) = (
        height(seen(&summer, body(&summer, "terrain/sun.png"))),
        height(seen(&winter, body(&winter, "terrain/sun.png"))),
    );
    assert!(
        (high - 83.4).abs() < 1. && (low - 36.6).abs() < 1.,
        "{high} {low}"
    );
    // Whatever the season, it is on the horizon when the game's own sun is: the light of
    // day is the game's. In summer it rises north of east (-X), in winter south of it.
    for (day, north) in [(0., 0.), (24., 1.), (48., 0.), (72., -1.)] {
        for rising in [true, false] {
            // The tick at which the game's sun crosses the horizon.
            let wanted = if rising { 0.75 } else { 0.25 };
            let tick = (0..24_000)
                .min_by(|a, b| {
                    let off = |tick: &i32| {
                        (crate::lighting::celestial_angle(i64::from(*tick), 0) - wanted).abs()
                    };
                    off(a).total_cmp(&off(b))
                })
                .unwrap();
            let frame = sky_at(&mut host, day * DAY + f64::from(tick));
            let place = seen(&frame, body(&frame, "terrain/sun.png"));
            assert!(height(place).abs() < 0.6, "day {day}: {} up", height(place));
            assert_eq!(place.z < 0., rising, "it rises at -Z and sets at +Z");
            if north != 0. {
                assert!(place.x * -north > 0.3, "day {day}: {place}");
            }
            // The glow of sunrise and sunset is turned to where the sun is.
            let (sin, cos) = frame.glow.to_radians().sin_cos();
            let fan = if rising { Vec3::NEG_Z } else { Vec3::Z };
            let turned = Vec3::new(fan.x * cos - fan.z * sin, 0., fan.x * sin + fan.z * cos);
            let level = Vec3::new(place.x, 0., place.z).normalize();
            assert!(turned.dot(level) > 0.999, "day {day}: {turned} for {level}");
        }
    }
    // The first night's moon is full, high in the south at midnight, the stars out.
    let midnight = sky_at(&mut host, 18_000.);
    assert!(midnight.stars.is_some_and(|light| light > 0.7));
    let moon = body(&midnight, "terrain/moon.png");
    let (lit, share) = moon.phase.expect("the moon has a phase");
    assert!((lit - 1.).abs() < 0.01 && share == 0.25, "{lit}");
    assert!(height(seen(&midnight, moon)) > 40.);
    // Two days on it is waning, half lit, and rises about midnight; four days on it is new.
    let half = sky_at(&mut host, 2. * DAY + 18_000.);
    let (lit, _) = body(&half, "terrain/moon.png").phase.unwrap();
    assert!((lit - 1.5).abs() < 0.02, "{lit}");
    let new = sky_at(&mut host, 4. * DAY + 18_000.);
    let (lit, _) = body(&new, "terrain/moon.png").phase.unwrap();
    assert!(!(0.01..=1.99).contains(&lit), "{lit}");
    // Six days on it is waxing, an evening moon; eight days on it is full again.
    let waxing = sky_at(&mut host, 6. * DAY + 13_000.);
    let (lit, _) = body(&waxing, "terrain/moon.png").phase.unwrap();
    assert!((lit - 0.5).abs() < 0.1, "{lit}");
    assert!(height(seen(&waxing, body(&waxing, "terrain/moon.png"))) > 20.);
    // The planets are out at night: five of them and four asteroids at most, along the
    // sun's path, each a steady point among the stars.
    let points = midnight
        .sprites
        .iter()
        .filter(|sprite| {
            sprite.texture == Texture::Square && matches!(sprite.place, Place::Equatorial(..))
        })
        .count();
    assert!(points >= 4, "{points} points of light");
    healthy_mod(&mut host, "better-night-sky");
    drop(host);
    cleanup(&root);
}

#[test]
fn the_better_night_sky_mod_has_its_rare_nights() {
    let (root, mut host) = bundled("host-night-sky-events", "better-night-sky");
    let streaks = |host: &mut ModHost, from: f64| {
        (0..1200)
            .map(|step| {
                sky_at(host, from + f64::from(step) * 2.)
                    .sprites
                    .iter()
                    .filter(|sprite| sprite.texture == Texture::Streak && sprite.width < 12.)
                    .count()
            })
            .sum::<usize>()
    };
    // Two minutes of an ordinary night have a shooting star or two; two minutes of the
    // Perseids' night, when the sun is 140 degrees round its path, have many times more.
    let ordinary = streaks(&mut host, 20. * DAY + 17_000.);
    let perseids = streaks(&mut host, (140. / 360. * 96_f64).floor() * DAY + 17_000.);
    assert!(ordinary > 0, "no shooting star in two minutes");
    assert!(perseids > ordinary * 4, "{perseids} against {ordinary}");
    // And they are the same ones every time: the sky is worked out, not rolled.
    assert_eq!(streaks(&mut host, 20. * DAY + 17_000.), ordinary);
    let chat = host.take_chat();
    assert!(
        chat.iter().any(|line| line.contains("Perseids")),
        "{chat:?}"
    );

    // An eclipse of the sun, somewhere in the first years: the moon's bite, then darkness
    // and the stars by day.
    let mut total = None;
    'days: for day in 0..800 {
        for part in [-0.1, -0.05, 0., 0.05, 0.1] {
            let time = (f64::from(day) + 0.25 + part) * DAY;
            if sky_at(&mut host, time).darkness > 0. {
                total = Some(time);
                break 'days;
            }
        }
    }
    let found = total.expect("no eclipse of the sun in 800 days");
    let (mut darkest, mut at) = (0., found);
    for step in -300..300 {
        let time = found + f64::from(step) * 20.;
        let frame = sky_at(&mut host, time);
        if frame.darkness > darkest {
            (darkest, at) = (frame.darkness, time);
        }
    }
    let frame = sky_at(&mut host, at);
    assert!((frame.darkness - 0.85).abs() < 1e-4, "{darkest} at {at}");
    assert!(
        frame.stars.is_some_and(|light| light > 0.5),
        "stars at totality"
    );
    let sun = body(&frame, "terrain/sun.png");
    let mask = sun.mask.expect("the moon is before the sun");
    let Place::Equatorial(ra, dec) = mask.place else {
        panic!("{mask:?}");
    };
    let apart = equatorial(ra, dec)
        .angle_between(match sun.place {
            Place::Equatorial(ra, dec) => equatorial(ra, dec),
            Place::Horizon(_) => panic!("the sun is among the stars"),
        })
        .to_degrees();
    assert!(
        apart < 0.7 && mask.size > 33.4 * 0.25,
        "{apart} apart, {} across",
        mask.size
    );
    assert!(height(seen(&frame, sun)) > 20., "an eclipse is seen by day");
    // A few minutes either side it is day again, the moon still taking its bite.
    for side in [-3000., 3000.] {
        let frame = sky_at(&mut host, at + side);
        assert_eq!(frame.darkness, 0.);
        assert_eq!(frame.stars, Some(0.));
        assert!(body(&frame, "terrain/sun.png").mask.is_some());
    }
    // And well before or after there is no bite at all.
    assert!(
        body(&sky_at(&mut host, at + 8000.), "terrain/sun.png")
            .mask
            .is_none()
    );
    let chat = host.take_chat();
    assert!(
        chat.iter().any(|line| line.contains("Totality")),
        "{chat:?}"
    );

    // An eclipse of the moon: the earth's shadow across it, and a red moon under.
    let mut red = None;
    'nights: for day in 0..800 {
        for part in [-0.1, -0.05, 0., 0.05, 0.1] {
            let time = (f64::from(day) + 0.75 + part) * DAY;
            let frame = sky_at(&mut host, time);
            if body(&frame, "terrain/moon.png").mask.is_some() {
                red = Some(frame);
                break 'nights;
            }
        }
    }
    let frame = red.expect("no eclipse of the moon in 800 days");
    let moons: Vec<_> = frame
        .sprites
        .iter()
        .filter(|sprite| sprite.texture == layer("terrain/moon.png"))
        .collect();
    assert_eq!(moons.len(), 2);
    assert!(
        moons[0].color[0] > moons[0].color[2] * 2.,
        "{:?}",
        moons[0].color
    );
    assert!(moons[1].mask.is_some_and(|mask| mask.round));
    assert!(
        height(seen(&frame, moons[1])) > 20.,
        "an eclipse of the moon is seen by night"
    );

    // The lines of the constellations come and go with the mod's key.
    assert_eq!(sky_at(&mut host, 18_000.).lines, 0.);
    let view = standing(true, (0., 0.));
    step(&mut host, &view, 0.05);
    assert!(host.key_pressed(KeyCode::KeyL));
    for _ in 0..200 {
        sky_at(&mut host, 18_000.);
    }
    assert!(sky_at(&mut host, 18_000.).lines > 0.3);
    healthy_mod(&mut host, "better-night-sky");
    drop(host);
    cleanup(&root);
}
