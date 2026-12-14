//! The sky of a mod's own.

use super::*;

/// The Better Night Sky mod from `mods/`, run by the real mod host, and its sky as the
/// renderer draws it: the stars at midnight, the sun through the year, the moon's phases,
/// an eclipse of each kind, a meteor shower, a comet and a visitor, for looking at. The
/// pictures go to `.local/screenshots/better-night-sky/`.
#[test]
#[ignore = "GPU: captures the Better Night Sky mod's sky"]
fn better_night_sky_mod_renders() -> Result<()> {
    use crate::modding::{
        mod_events::HostView,
        mod_host::ModHost,
        mod_sky::{Place, SkyFrame, Sprite, Texture, equatorial},
    };
    use glam::Vec3;
    const DAY: f64 = 24_000.;
    let mut atlas = vanilla_test_atlas()?;
    let root = std::env::temp_dir().join(format!("oxide-gpu-night-sky-{}", std::process::id()));
    let installed = root.join("mods/local/better-night-sky");
    fn copy(source: &Path, target: &Path) -> Result<()> {
        std::fs::create_dir_all(target)?;
        for entry in std::fs::read_dir(source)?.flatten() {
            let to = target.join(entry.file_name());
            if entry.path().is_dir() {
                copy(&entry.path(), &to)?;
            } else {
                std::fs::copy(entry.path(), to)?;
            }
        }
        Ok(())
    }
    copy(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../mods/better-night-sky"),
        &installed,
    )?;
    let mut host = ModHost::new(root.join("mods"), None, Vec::new());
    // The visitor's picture, in the atlas's free tiles.
    let tiles = host.take_tiles().context("the mod filled no tiles")?;
    let mut drawing = crate::app::mods::Drawing::default();
    drawing.set_tiles(tiles);
    drawing.paint(&mut atlas, None);
    let sky = host.take_sky().flatten().context("the mod fixed no sky")?;
    let mut at = |time: f64| -> Result<Arc<SkyFrame>> {
        let view = HostView {
            in_world: true,
            singleplayer: true,
            world: "New World".into(),
            time: Some(time),
            ..HostView::default()
        };
        host.frame(Some(view), 0.016, true);
        host.sky_frame().context("the mod drew no sky")
    };
    let seen = |frame: &SkyFrame, sprite: &Sprite| match sprite.place {
        Place::Equatorial(ra, dec) => frame.rotation(0.) * equatorial(ra, dec),
        Place::Horizon(direction) => direction.normalize(),
    };
    let game = |name: &str| {
        Texture::Game(
            crate::assets::UI_FILES
                .iter()
                .position(|file| *file == name)
                .unwrap() as u8,
        )
    };
    let (sun, moon) = (game("terrain/sun.png"), game("terrain/moon.png"));
    let find = |frame: &SkyFrame, texture: Texture| {
        frame
            .sprites
            .iter()
            .rfind(|sprite| sprite.texture == texture)
            .map(|sprite| seen(frame, sprite))
    };

    let terrain = crate::terrain::Terrain::generate(173, (0, 0), 0);
    let mut camera = Camera::new(&terrain);
    let mut renderer =
        pollster::block_on(Renderer::new(None, &Mesh::default(), &atlas, (1280, 720)))?;
    let dir =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/screenshots/better-night-sky");
    std::fs::create_dir_all(&dir)?;
    let eye = Vec3::new(8., 90., 8.);
    let mut shoot = |renderer: &mut Renderer,
                     name: &str,
                     time: f64,
                     frame: Option<Arc<SkyFrame>>,
                     look: Vec3|
     -> Result<image::RgbaImage> {
        camera.look_at(eye, eye + look.normalize() * 100.);
        renderer.set_mod_sky(frame.map(|frame| frame.for_renderer()));
        // The sky's darkness reaches the environment a frame after the mod says it.
        renderer.set_environment(&terrain, time as i64, 0., eye);
        renderer.update_camera(&camera);
        renderer.atmosphere.clouds.count = 0;
        let image = renderer.capture_image()?;
        if !name.is_empty() {
            image.save(dir.join(format!("{name}.png")))?;
        }
        Ok(image)
    };
    let lit = |image: &image::RgbaImage| {
        image
            .pixels()
            .filter(|pixel| pixel[0].max(pixel[1]).max(pixel[2]) > 40)
            .count()
    };

    // Midnight of the first day, as the game draws it and as the mod does.
    let south = Vec3::new(1., 0.9, 0.2);
    let plain = shoot(&mut renderer, "game-midnight", 18_000., None, south)?;
    renderer.set_mod_stars(&sky.mesh(), true);
    let midnight = at(18_000.)?;
    let stars = shoot(
        &mut renderer,
        "midnight-south",
        18_000.,
        Some(midnight.clone()),
        south,
    )?;
    anyhow::ensure!(plain != stars, "the mod's sky is the game's");
    anyhow::ensure!(
        lit(&stars) > 1500,
        "only {} lit pixels at midnight",
        lit(&stars)
    );
    // The pole star's side of the sky, and the constellations' lines.
    let north = Vec3::new(-1., 0.7, 0.);
    shoot(
        &mut renderer,
        "midnight-north",
        18_000.,
        Some(midnight.clone()),
        north,
    )?;
    let lined = Arc::new(SkyFrame {
        lines: 0.5,
        ..(*midnight).clone()
    });
    let lines = shoot(
        &mut renderer,
        "midnight-north-lines",
        18_000.,
        Some(lined.clone()),
        north,
    )?;
    shoot(
        &mut renderer,
        "midnight-south-lines",
        18_000.,
        Some(lined),
        south,
    )?;
    let drawn = lines
        .pixels()
        .zip(shoot(&mut renderer, "", 18_000., Some(midnight.clone()), north)?.pixels())
        .filter(|(a, b)| a != b)
        .count();
    anyhow::ensure!(drawn > 2000, "the lines changed {drawn} pixels");
    // Without the mod's frame its stars turn as the game turns its own.
    shoot(&mut renderer, "midnight-no-frame", 18_000., None, south)?;

    // The sun at noon in spring, summer and winter, looking south.
    for (name, day) in [
        ("noon-spring", 0.),
        ("noon-summer", 24.),
        ("noon-winter", 72.),
    ] {
        let time = day * DAY + 6000.;
        let frame = at(time)?;
        let image = shoot(
            &mut renderer,
            name,
            time,
            Some(frame.clone()),
            Vec3::new(1., 1.2, 0.),
        )?;
        let none = Arc::new(SkyFrame {
            sprites: Vec::new(),
            ..(*frame).clone()
        });
        let without = shoot(&mut renderer, "", time, Some(none), Vec3::new(1., 1.2, 0.))?;
        let changed = image
            .pixels()
            .zip(without.pixels())
            .filter(|(a, b)| a != b)
            .count();
        anyhow::ensure!(changed > 2000, "{name}: the sun is {changed} pixels");
    }
    // Sunrise in summer: the sun and its glow north of east.
    let rise = (0..24_000)
        .min_by(|a, b| {
            let off =
                |tick: &i32| (crate::lighting::celestial_angle(i64::from(*tick), 0) - 0.77).abs();
            off(a).total_cmp(&off(b))
        })
        .unwrap();
    let time = 24. * DAY + f64::from(rise);
    let frame = at(time)?;
    let toward = find(&frame, sun).context("no sun")?;
    shoot(
        &mut renderer,
        "sunrise-summer",
        time,
        Some(frame),
        Vec3::new(toward.x, 0.25, toward.z),
    )?;

    // The moon through a month, each evening or night it is up.
    for (name, time) in [
        ("moon-full", 18_000.),
        ("moon-waning-gibbous", DAY + 20_000.),
        ("moon-last-quarter", 2. * DAY + 22_000.),
        ("moon-waxing-crescent", 5. * DAY + 12_500.),
        ("moon-first-quarter", 6. * DAY + 13_500.),
    ] {
        let frame = at(time)?;
        let toward = find(&frame, moon).context("no moon")?;
        anyhow::ensure!(toward.y > 0.1, "{name}: the moon is {} up", toward.y);
        shoot(&mut renderer, name, time, Some(frame), toward)?;
    }

    // An eclipse of the sun: the bite, and totality.
    let mut found = None;
    'days: for day in 0..800 {
        for part in [-0.1, -0.05, 0., 0.05, 0.1] {
            let time = (f64::from(day) + 0.25 + part) * DAY;
            if at(time)?.darkness > 0. {
                found = Some(time);
                break 'days;
            }
        }
    }
    let found = found.context("no eclipse of the sun in 800 days")?;
    let (mut darkest, mut total) = (0., found);
    for step in -300..300 {
        let time = found + f64::from(step) * 20.;
        let darkness = at(time)?.darkness;
        if darkness > darkest {
            (darkest, total) = (darkness, time);
        }
    }
    let mut brightness = Vec::new();
    for (name, time) in [
        ("eclipse-sun-before", total - 4400.),
        ("eclipse-sun-partial", total - 2400.),
        ("eclipse-sun-deep", total - 900.),
        ("eclipse-sun-total", total),
    ] {
        let frame = at(time)?;
        let toward = find(&frame, sun).context("no sun")?;
        // Twice: the darkness reaches the sky's colour a frame late.
        shoot(&mut renderer, "", time, Some(frame.clone()), toward)?;
        let image = shoot(&mut renderer, name, time, Some(frame), toward)?;
        brightness.push(u32::from(image.get_pixel(40, 40)[2]));
    }
    println!("an eclipse of the sun at {total}: the sky's blue {brightness:?}");
    anyhow::ensure!(
        brightness[3] * 3 < brightness[0],
        "totality is not dark: {brightness:?}"
    );

    // An eclipse of the moon: the shadow's edge, and the red moon.
    let mut found = None;
    'nights: for day in 0..800 {
        for part in [-0.1, -0.05, 0., 0.05, 0.1] {
            let time = (f64::from(day) + 0.75 + part) * DAY;
            let frame = at(time)?;
            if frame
                .sprites
                .iter()
                .any(|sprite| sprite.texture == moon && sprite.mask.is_some())
            {
                found = Some(time);
                break 'nights;
            }
        }
    }
    let found = found.context("no eclipse of the moon in 800 days")?;
    let red = |frame: &SkyFrame| {
        frame
            .sprites
            .iter()
            .find(|sprite| sprite.texture == moon && sprite.color[2] < 0.5)
            .map_or(0., |sprite| sprite.color[3])
    };
    let (mut deepest, mut total) = (0., found);
    for step in -400..400 {
        let time = found + f64::from(step) * 20.;
        let depth = red(&*at(time)?);
        if depth > deepest {
            (deepest, total) = (depth, time);
        }
    }
    for (name, time) in [
        ("eclipse-moon-partial", total - 2600.),
        ("eclipse-moon-total", total),
    ] {
        let frame = at(time)?;
        let toward = find(&frame, moon).context("no moon")?;
        shoot(&mut renderer, name, time, Some(frame), toward)?;
    }
    println!("an eclipse of the moon at {total}");

    // The Perseids: the moment of their night with the most in the air.
    let night = (140. / 360. * 96_f64).floor() * DAY + 17_000.;
    let streaks = |frame: &SkyFrame| {
        frame
            .sprites
            .iter()
            .filter(|sprite| sprite.texture == Texture::Streak && sprite.width < 12.)
            .filter(|sprite| seen(frame, sprite).y > 0.3)
            .count()
    };
    let mut best = (0, night);
    for step in 0..4000 {
        let time = night + f64::from(step);
        let count = streaks(&*at(time)?);
        if count > best.0 {
            best = (count, time);
        }
    }
    let frame = at(best.1)?;
    let toward = frame
        .sprites
        .iter()
        .filter(|sprite| sprite.texture == Texture::Streak)
        .map(|sprite| seen(&frame, sprite))
        .filter(|place| place.y > 0.3)
        .sum::<Vec3>();
    println!("the Perseids: {} in the air at {}", best.0, best.1);
    anyhow::ensure!(
        best.0 >= 2,
        "the Perseids had {} in the air at most",
        best.0
    );
    shoot(&mut renderer, "perseids", best.1, Some(frame), toward)?;

    // A comet at its brightest, in the dusk or the dawn it is seen in.
    let mut best: (f32, f64, Vec3) = (0., 0., Vec3::Y);
    for day in 0..400 {
        for part in [0.56, 0.6, 0.94, 0.98] {
            let time = (f64::from(day) + part) * DAY;
            let frame = at(time)?;
            let tail = frame.sprites.iter().find(|sprite| {
                sprite.texture == Texture::Streak && sprite.width >= 5. && sprite.height > 1.5
            });
            if let Some(tail) = tail {
                let place = seen(&frame, tail);
                if place.y > 0.25 && tail.color[3] > best.0 {
                    best = (tail.color[3], time, place);
                }
            }
        }
    }
    anyhow::ensure!(best.0 > 0., "no comet in 400 days");
    println!("a comet at {}", best.1);
    shoot(&mut renderer, "comet", best.1, Some(at(best.1)?), best.2)?;

    // A visitor.
    let mut visit = None;
    'visits: for day in 0..1500 {
        for step in 0..14 {
            let time = (f64::from(day) + 0.6) * DAY + f64::from(step) * 500.;
            let frame = at(time)?;
            let hull = frame.sprites.iter().find(|sprite| {
                matches!(sprite.texture, Texture::Tile(_)) && sprite.solid && sprite.width > 9.
            });
            if let Some(hull) = hull {
                visit = Some((time, seen(&frame, hull)));
                break 'visits;
            }
        }
    }
    let (time, toward) = visit.context("no visitor in 1500 nights")?;
    println!("a visitor at {time}");
    shoot(&mut renderer, "visitor", time, Some(at(time)?), toward)?;

    // Nothing of the mod's is left when it is gone.
    renderer.set_mod_stars(&Mesh::default(), false);
    let after = shoot(&mut renderer, "", 18_000., None, south)?;
    anyhow::ensure!(after == plain, "the game's sky did not come back");
    let chat = host.take_chat();
    anyhow::ensure!(
        !chat.iter().any(|line| line.contains("stopped")),
        "{chat:#?}\n{:#?}",
        host.log(40)
    );
    let _ = std::fs::remove_dir_all(&root);
    Ok(())
}
