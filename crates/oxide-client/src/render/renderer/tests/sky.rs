//! Sky, clouds and weather.

use super::*;

#[test]
#[ignore = "GPU: verifies ice/glass alpha, cloud occlusion and environmental overlay ordering"]
fn transparent_surfaces_and_overlays() -> Result<()> {
    use glam::Vec3;
    let mut atlas = Atlas::load(None, false)?;
    for y in 0..16 {
        for x in 0..16 {
            atlas
                .pixels
                .put_pixel(16 + x, y, image::Rgba([255, 0, 0, 255]));
            atlas
                .pixels
                .put_pixel(48 + x, 64 + y, image::Rgba([0, 0, 255, 128]));
            atlas.pixels.put_pixel(
                16 + x,
                48 + y,
                image::Rgba([255, 255, 255, if x < 8 { 0 } else { 255 }]),
            );
        }
    }
    atlas.ui.layers[11] = image::RgbaImage::from_pixel(256, 256, image::Rgba([255; 4]));
    atlas.ui.layers[15] = image::RgbaImage::from_pixel(256, 256, image::Rgba([0, 255, 0, 255]));
    let plane = |mesh: &mut Mesh, z, mode, tile| {
        crate::object_mesh::quad(
            mesh,
            [
                Vec3::new(-2., -2., z),
                Vec3::new(2., -2., z),
                Vec3::new(2., 2., z),
                Vec3::new(-2., 2., z),
            ],
            [[0., 1.], [1., 1.], [1., 0.], [0., 0.]],
            mode,
            tile,
            [1.; 3],
            1.,
        )
    };
    let mut mesh = Mesh::default();
    plane(&mut mesh, -1., 0., 1);
    plane(&mut mesh, -0.5, 11., 67);
    plane(&mut mesh, 0., 40., 67);
    let mut camera = Camera::new(&crate::terrain::Terrain::empty());
    camera.look_at(Vec3::new(0., 0., 3.), Vec3::ZERO);
    let mut renderer = pollster::block_on(Renderer::new(None, &mesh, &atlas, (256, 256)))?;
    renderer.atmosphere.enabled = false;
    renderer.update_water(&camera);
    renderer.update_camera(&camera);
    let ice = renderer.capture_image()?;
    let p = ice.get_pixel(128, 128).0;
    assert!(
        (i32::from(p[0]) - 127).abs() <= 1 && p[1] == 0 && (i32::from(p[2]) - 128).abs() <= 1,
        "ice alpha lost: {p:?}"
    );
    let dir =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/screenshots/pose-environment");
    std::fs::create_dir_all(&dir)?;
    ice.save(dir.join("ice-alpha.png"))?;
    renderer.atmosphere.fancy = false;
    let fast = renderer.capture_image()?;
    let p = fast.get_pixel(128, 128).0;
    assert!(
        (i32::from(p[0]) - 63).abs() <= 1 && p[1] == 0 && (i32::from(p[2]) - 192).abs() <= 1,
        "Fast water/ice order: {p:?}"
    );
    fast.save(dir.join("water-ice-fast.png"))?;
    renderer.atmosphere.fancy = true;
    // Cloud lies behind ice but ahead of the opaque red backdrop.
    let mut cloud = Mesh::default();
    plane(&mut cloud, -0.5, 0., 0);
    for v in &mut cloud.vertices {
        v.position = (Vec3::from_array(v.position) - camera.position).to_array();
    }
    renderer.atmosphere.enabled = true;
    renderer.atmosphere.update(
        &renderer.device,
        &renderer.queue,
        &camera,
        renderer.size,
        0.,
        256.,
    );
    upload_baked_clouds(&mut renderer, &cloud);
    renderer.atmosphere.enabled = true;
    assert_eq!(
        ice,
        renderer.capture_image()?,
        "clouds drew over foreground ice"
    );

    renderer.clear_world();
    let mut glass = Mesh::default();
    plane(&mut glass, -1., 0., 1);
    plane(&mut glass, 0., 0., 49);
    renderer.replace_chunk((0, 0), &glass);
    renderer.update_camera(&camera);
    let clear = renderer.capture_image()?;
    assert_eq!(clear.get_pixel(64, 128).0, [255, 0, 0, 255]);
    assert_eq!(clear.get_pixel(192, 128).0, [255; 4]);
    upload_baked_clouds(&mut renderer, &cloud);
    renderer.atmosphere.enabled = true;
    let clouds = renderer.capture_image()?;
    assert!(
        clouds.get_pixel(64, 128)[1] > 30,
        "clouds must show through cutout glass holes"
    );
    assert_eq!(clouds.get_pixel(192, 128), clear.get_pixel(192, 128));
    clouds.save(dir.join("glass-cloud-order.png"))?;

    renderer.atmosphere.enabled = false;
    let wet = crate::view_overlays::Overlays {
        underwater: true,
        brightness: 1.,
        ..Default::default()
    };
    renderer.update_view_overlays(wet, false);
    renderer.update_camera(&camera);
    let base = renderer.capture_image()?;
    renderer.update_view_overlays(wet, true);
    let water = renderer.capture_image()?;
    let before = base.get_pixel(128, 128);
    let after = water.get_pixel(128, 128);
    for i in 0..3 {
        let expected = f32::from(before[i]) * 0.5 + if i == 1 { 127.5 } else { 0. };
        assert!(
            (f32::from(after[i]) - expected).abs() <= 1.,
            "water overlay channel {i}"
        );
    }
    water.save(dir.join("underwater-overlay.png"))?;
    renderer.update_view_overlays(
        crate::view_overlays::Overlays {
            inside: Some(1),
            brightness: 1.,
            ..Default::default()
        },
        true,
    );
    let inside = renderer.capture_image()?;
    assert!(inside.get_pixel(128, 128).0[..3].iter().all(|v| *v <= 26));
    let widths = [6; 256];
    let mut hud = crate::hud::Builder {
        mesh: Mesh::default(),
        scale: 1.,
        glyph_widths: &widths,
    };
    hud.solid([10., 10., 20., 20.], [1.; 3]);
    renderer.replace_ui(&hud.mesh, true);
    let screen = renderer.capture_image()?;
    assert_eq!(
        screen.get_pixel(15, 15).0,
        [255; 4],
        "overlay covered the HUD"
    );
    screen.save(dir.join("inside-block-overlay-and-hud.png"))?;
    renderer.clear_world();
    renderer.atmosphere.enabled = false;
    let mut rear = Mesh::default();
    plane(&mut rear, -0.5, 11., 67);
    plane(&mut rear, -1., 0., 1);
    renderer.replace_chunk((0, 0), &rear);
    renderer.update_water(&camera);
    renderer.update_camera(&camera);
    let rear_image = renderer.capture_image()?;
    for mode in [11., 19., 40.] {
        let mut layers = Mesh::default();
        plane(&mut layers, 0., mode, 49);
        for vertex in &mut layers.vertices {
            if mode == 19. {
                vertex.uv = crate::assets::atlas_uv(0, 1. + vertex.uv[0], 3. + vertex.uv[1]);
            }
            vertex.tile |= 0x0f0f0f00;
            vertex.shade = -61.; // Top-face factor with four level-15 sky samples.
        }
        layers.append(rear.clone());
        renderer.replace_chunk((0, 0), &layers);
        renderer.update_water(&camera);
        renderer.update_camera(&camera);
        let image = renderer.capture_image()?;
        assert_eq!(
            image.get_pixel(64, 128),
            rear_image.get_pixel(64, 128),
            "mode {mode}: transparent texel wrote depth"
        );
        assert_ne!(
            image.get_pixel(192, 128),
            rear_image.get_pixel(192, 128),
            "mode {mode}: opaque texel did not cover the rear layer"
        );
    }
    Ok(())
}

#[test]
#[ignore = "GPU: verifies rain, splashes, dry transitions and roof occlusion"]
fn rain_and_splashes_render() -> Result<()> {
    use glam::{DVec3, IVec3, Vec3};
    let atlas = Atlas::load(None, false)?;
    let mut terrain = crate::weather::test_world();
    let mut camera = Camera::new(&terrain);
    camera.look_at(Vec3::new(8., 67., 13.), Vec3::new(8., 65.8, 4.));
    let mut renderer = pollster::block_on(Renderer::new(
        None,
        &Mesh::build(&terrain),
        &atlas,
        (640, 480),
    ))?;
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/screenshots/weather");
    std::fs::create_dir_all(&dir)?;
    renderer.set_environment(&terrain, 6000, 1., camera.position);
    renderer.snapshot(&camera, &dir.join("rain.png"))?;
    let wet = renderer.capture_image()?;
    let count = renderer.rain_mesh.count;
    assert!(count > 0);
    renderer.rain_mesh.count = 0;
    let dry = renderer.capture_image()?;
    assert!(
        wet.pixels()
            .zip(dry.pixels())
            .filter(|(a, b)| a != b)
            .count()
            > 500,
        "Rain must change visible pixels"
    );
    renderer.rain_mesh.count = count;
    // Looking up: the rain sheets end ten blocks above the eye, far below the clouds, so
    // the clouds must not be painted over them.
    camera.look_at(Vec3::new(8., 67., 13.), Vec3::new(8., 80., 9.));
    renderer.update_camera(&camera);
    renderer.snapshot(&camera, &dir.join("rain-under-clouds.png"))?;
    let over = renderer.capture_image()?;
    renderer.rain_mesh.count = 0;
    let clouds = renderer.capture_image()?;
    renderer.atmosphere.show_clouds = false;
    let sky = renderer.capture_image()?;
    renderer.rain_mesh.count = count;
    let open = renderer.capture_image()?;
    renderer.atmosphere.show_clouds = true;
    let change = |a: &image::Rgba<u8>, b: &image::Rgba<u8>| {
        (0..3).map(|i| u32::from(a[i].abs_diff(b[i]))).sum::<u32>()
    };
    let (mut covered, mut under_clouds, mut under_sky) = (0, 0, 0);
    for (x, y, pixel) in clouds.enumerate_pixels() {
        if pixel != sky.get_pixel(x, y) {
            covered += 1;
            under_clouds += change(over.get_pixel(x, y), pixel);
            under_sky += change(open.get_pixel(x, y), sky.get_pixel(x, y));
        }
    }
    assert!(covered > 10_000, "the view must hold clouds");
    // Painted over by clouds of alpha 0.8, the rain changed them a fifth as much as the sky.
    assert!(
        under_clouds * 2 > under_sky,
        "Rain below the clouds must be drawn over them: {under_clouds} against {under_sky}"
    );
    camera.look_at(Vec3::new(8., 67., 13.), Vec3::new(8., 65.8, 4.));
    renderer.update_camera(&camera);
    let mut ambient = crate::ambient_particles::Ambient::default();
    for _ in 0..4 {
        ambient.advance(0.05, &terrain, camera.precise_position());
        ambient.advance_rain(0.05, &terrain, camera.precise_position(), 1., true);
    }
    let particles = ambient.build(&terrain, camera.precise_position(), camera.forward());
    assert!(!particles.indices.is_empty());
    renderer.replace_relative_particles(&particles, camera.precise_position());
    renderer.snapshot(&camera, &dir.join("rain-and-splashes.png"))?;
    let with_splashes = renderer.capture_image()?;
    let splash_count = renderer.particles.count;
    renderer.particles.count = 0;
    let no_splashes = renderer.capture_image()?;
    assert!(
        with_splashes
            .pixels()
            .zip(no_splashes.pixels())
            .filter(|(a, b)| a != b)
            .count()
            > 10,
        "Impact splashes must change visible pixels"
    );
    renderer.particles.count = splash_count;
    renderer.set_environment(&terrain, 6000, 0., camera.position);
    assert_eq!(renderer.rain_mesh.count, 0);
    // Full shelter: rain exists above the roof, and depth hides it indoors.
    for x in -2..=18 {
        for z in -2..=18 {
            terrain.set_remote_block(IVec3::new(x, 70, z), 1, 0);
        }
    }
    renderer.clear_world();
    for key in terrain.chunks.keys() {
        renderer.replace_chunk(*key, &Mesh::build_chunk(&terrain, *key));
    }
    renderer.set_environment(&terrain, 6000, 1., camera.position);
    renderer.snapshot(&camera, &dir.join("sheltered.png"))?;
    let shelter = renderer.capture_image()?;
    renderer.rain_mesh.count = 0;
    assert_eq!(
        shelter,
        renderer.capture_image()?,
        "Roof must occlude rain above it"
    );
    terrain.lighting.dimension = -1;
    renderer.set_environment(&terrain, 6000, 1., DVec3::new(8., 67., 13.).as_vec3());
    assert_eq!(renderer.rain_mesh.count, 0);
    Ok(())
}

#[test]
#[ignore = "GPU: captures the sun, moon and sunrise glow"]
fn sun_moon_and_sunrise_render() -> Result<()> {
    use glam::Vec3;
    let atlas = Atlas::load(None, false)?;
    let terrain = crate::terrain::Terrain::generate(173, (0, 0), 0);
    let mut camera = Camera::new(&terrain);
    let mut renderer =
        pollster::block_on(Renderer::new(None, &Mesh::default(), &atlas, (640, 480)))?;
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/screenshots/sky");
    std::fs::create_dir_all(&dir)?;
    // Noon sun and midnight moon overhead; the dawn sun and glow sit low toward -Z.
    for (name, time, target, dawn) in [
        ("sun-noon", 6000, Vec3::new(8.2, 200., 8.), false),
        ("moon-midnight", 18000, Vec3::new(8.2, 200., 8.), false),
        ("sunrise", 0, Vec3::new(8., 100., -40.), true),
    ] {
        camera.look_at(Vec3::new(8., 80., 8.), target);
        renderer.set_environment(&terrain, time, 0., camera.position);
        renderer.update_camera(&camera);
        renderer.atmosphere.clouds.count = 0;
        let with = renderer.capture_image()?;
        with.save(dir.join(format!("{name}.png")))?;
        let quads = renderer.atmosphere.sun_and_moon.count;
        let fan = renderer.atmosphere.sunrise.count;
        renderer.atmosphere.sun_and_moon.count = 0;
        renderer.atmosphere.sunrise.count = 0;
        let without = renderer.capture_image()?;
        renderer.atmosphere.sun_and_moon.count = quads;
        let changed = with
            .pixels()
            .zip(without.pixels())
            .filter(|(a, b)| a != b)
            .count();
        assert!(changed > 2000, "{name}: only {changed} pixels changed");
        assert_eq!(fan > 0, dawn, "{name}: sunrise fan");
        if dawn {
            let glow = renderer.capture_image()?;
            renderer.atmosphere.sunrise.count = fan;
            let both = renderer.capture_image()?;
            // The whole fan covers about 35,700 pixels. OpenGL clipping once
            // left only about 6,700 when the sky required exactly zero depth.
            let fan_pixels = both
                .pixels()
                .zip(glow.pixels())
                .filter(|(a, b)| a != b)
                .count();
            assert!(
                fan_pixels > 30000,
                "sunrise fan covers only {fan_pixels} pixels"
            );
        }
    }
    // Rain fades the sun out completely.
    camera.look_at(Vec3::new(8., 80., 8.), Vec3::new(8.2, 200., 8.));
    renderer.set_environment(&terrain, 6000, 1., camera.position);
    renderer.update_camera(&camera);
    renderer.atmosphere.clouds.count = 0;
    renderer.rain_mesh.count = 0;
    let rain = renderer.capture_image()?;
    renderer.atmosphere.sun_and_moon.count = 0;
    assert_eq!(rain, renderer.capture_image()?);

    renderer.set_environment(&terrain, 6000, 0., camera.position);
    renderer.update_camera(&camera);
    renderer.atmosphere.clouds.count = 0;
    renderer.atmosphere.sun_and_moon.count = 12;
    let open_sun = renderer.capture_image()?;
    renderer.atmosphere.sun_and_moon.count = 0;
    let open_sky = renderer.capture_image()?;

    // A roof covers part of the sun while leaving the rest of the sky open.
    let mut roof = Mesh::default();
    crate::object_mesh::quad(
        &mut roof,
        [
            Vec3::new(4., 84., 8.),
            Vec3::new(12., 84., 8.),
            Vec3::new(12., 84., 12.),
            Vec3::new(4., 84., 12.),
        ],
        [[0., 0.], [1., 0.], [1., 1.], [0., 1.]],
        2.,
        0,
        [0.2; 3],
        1.,
    );
    renderer.replace_chunk((0, 0), &roof);
    renderer.update_camera(&camera);
    renderer.atmosphere.clouds.count = 0;
    let roof_without_sun = renderer.capture_image()?;
    renderer.atmosphere.sun_and_moon.count = 12;
    let roof_with_sun = renderer.capture_image()?;
    let mut covered = 0;
    let mut visible = 0;
    for (x, y, sky) in open_sky.enumerate_pixels() {
        let sun = open_sun.get_pixel(x, y);
        let before = roof_without_sun.get_pixel(x, y);
        let after = roof_with_sun.get_pixel(x, y);
        if sky == before {
            assert_eq!(sun, after);
            visible += usize::from(sky != sun);
        } else {
            assert_eq!(before, after);
            covered += usize::from(sky != sun);
        }
    }
    assert!(covered > 100 && visible > 100);

    // Exercise the same reset/configuration sequence used when joining from
    // the main menu, then follow each body across the sky at server coordinates.
    renderer.clear_world();
    renderer.configure_options(&crate::settings::Settings::default());
    renderer.resize(960, 540);
    renderer.atmosphere.sun_and_moon.count = 12;
    for time in [
        2000, 4000, 6000, 8000, 10000, 14000, 16000, 18000, 20000, 22000,
    ] {
        let angle = crate::lighting::celestial_angle(time, 0) * std::f32::consts::TAU;
        let sign = if angle.cos() >= 0. { 1. } else { -1. };
        let direction = Vec3::new(0., sign * angle.cos(), sign * angle.sin());
        let position = Vec3::new(24000., 80., -24000.);
        camera.look_at(position, position + direction * 100.);
        renderer.set_environment(&terrain, time, 0., camera.position);
        renderer.update_camera(&camera);
        renderer.atmosphere.clouds.count = 0;
        let visible = renderer.capture_image()?;
        renderer.atmosphere.sun_and_moon.count = 0;
        let hidden = renderer.capture_image()?;
        renderer.atmosphere.sun_and_moon.count = 12;
        let changed = visible
            .pixels()
            .zip(hidden.pixels())
            .filter(|(a, b)| a != b)
            .count();
        assert!(
            changed > 2000,
            "time {time}: celestial body missing after world reset ({changed} pixels)"
        );
    }
    Ok(())
}

#[test]
#[ignore = "GPU: sky darkening in the terrain shader matches CPU-baked light"]
fn sky_darkening_matches_baked_light() -> Result<()> {
    use glam::Vec3;
    let atlas = Atlas::load(None, false)?;
    let mut terrain = crate::terrain::Terrain::generate(173, (0, 0), 1);
    let mut camera = Camera::new(&terrain);
    let start = terrain.target + Vec3::Y * 3.;
    camera.look_at(start, start + Vec3::new(1., -0.4, 1.));
    let mut renderer =
        pollster::block_on(Renderer::new(None, &Mesh::default(), &atlas, (640, 480)))?;
    let bake = |mesh: &Mesh, sky_subtracted: u8, dimension: i8| {
        let mut baked = mesh.clone();
        for v in &mut baked.vertices {
            *v = v.baked(sky_subtracted, dimension);
        }
        baked
    };
    for (dimension, smooth) in [(0, true), (0, false), (-1, true)] {
        terrain.lighting.dimension = dimension;
        terrain.lighting.smooth = smooth;
        let meshes: Vec<_> = terrain
            .chunks
            .keys()
            .map(|&key| (key, Mesh::build_chunk(&terrain, key)))
            .collect();
        let mut images = Vec::new();
        for sky_subtracted in [0, 4, 11] {
            terrain.lighting.sky_subtracted = sky_subtracted;
            renderer.set_environment(&terrain, 6000, 0., camera.position);
            for (key, mesh) in &meshes {
                renderer.replace_chunk(*key, mesh);
            }
            renderer.update_camera(&camera);
            renderer.atmosphere.clouds.count = 0;
            let shaded = renderer.capture_image()?;
            for (key, mesh) in &meshes {
                renderer.replace_chunk(*key, &bake(mesh, sky_subtracted, dimension));
            }
            let baked = renderer.capture_image()?;
            let differing = shaded
                .pixels()
                .zip(baked.pixels())
                .filter(|(a, b)| a != b)
                .count();
            assert_eq!(
                differing, 0,
                "dimension {dimension}, smooth {smooth}, darkness {sky_subtracted}"
            );
            images.push(shaded);
        }
        if dimension == 0 {
            let changed = images[0]
                .pixels()
                .zip(images[2].pixels())
                .filter(|(a, b)| a != b)
                .count();
            assert!(
                changed > 50_000,
                "night darkening changed only {changed} pixels"
            );
        }
    }
    Ok(())
}

#[test]
#[ignore = "GPU: captures cloud modes and the seeded night sky"]
fn clouds_and_stars_render() -> Result<()> {
    use glam::Vec3;
    let atlas = Atlas::load(None, false)?;
    let mut terrain = crate::terrain::Terrain::generate(173, (0, 0), 0);
    let mut camera = Camera::new(&terrain);
    camera.look_at(Vec3::new(8., 72., 8.), Vec3::new(8., 105., -40.));
    let mut renderer =
        pollster::block_on(Renderer::new(None, &Mesh::default(), &atlas, (640, 480)))?;
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/screenshots/sky");
    std::fs::create_dir_all(&dir)?;
    terrain.lighting.fancy = false;
    renderer.set_environment(&terrain, 6000, 0., camera.position);
    renderer.snapshot(&camera, &dir.join("fast-day.png"))?;
    let fast = renderer.capture_image()?;
    terrain.lighting.fancy = true;
    renderer.set_environment(&terrain, 6000, 0., camera.position);
    renderer.snapshot(&camera, &dir.join("fancy-day.png"))?;
    assert_ne!(
        fast,
        renderer.capture_image()?,
        "Graphics must change cloud scale and shape"
    );
    renderer.set_environment(&terrain, 18000, 0., camera.position);
    renderer.snapshot(&camera, &dir.join("fancy-night.png"))?;
    renderer.atmosphere.enabled = false;
    renderer.update_camera(&camera);
    let without = renderer.capture_image()?;
    renderer.atmosphere.enabled = true;
    renderer.update_camera(&camera);
    let with = renderer.capture_image()?;
    assert_ne!(without, with);
    // Isolate additive stars from cloud geometry and prove rain hides them.
    let cloud_count = renderer.atmosphere.clouds.count;
    renderer.atmosphere.clouds.count = 0;
    let stars = renderer.capture_image()?;
    let brightness = renderer.atmosphere.brightness;
    renderer.atmosphere.brightness = 0.;
    let starless = renderer.capture_image()?;
    renderer.atmosphere.brightness = brightness;
    // About 1,050 star pixels; clipped stars once dropped to about 200 on OpenGL.
    let star_only = stars
        .pixels()
        .zip(starless.pixels())
        .filter(|(a, b)| a != b)
        .count();
    assert!(star_only > 900, "only {star_only} star pixels drawn");
    let sky = renderer.sky_color;
    let fog = renderer.fog_color;
    renderer.set_environment(&terrain, 18000, 1., camera.position);
    assert_eq!(renderer.atmosphere.brightness, 0.);
    renderer.sky_color = sky;
    renderer.fog_color = fog;
    renderer.update_camera(&camera);
    renderer.atmosphere.clouds.count = 0;
    let empty = renderer.capture_image()?;
    renderer.atmosphere.clouds.count = cloud_count;
    assert!(
        stars
            .pixels()
            .zip(empty.pixels())
            .filter(|(a, b)| a != b)
            .count()
            > 50
    );
    let mut options = crate::settings::Settings {
        cloud_height: 108,
        ..Default::default()
    };
    renderer.configure_options(&options);
    renderer.set_environment(&terrain, 6000, 0., camera.position);
    renderer.snapshot(&camera, &dir.join("height-108.png"))?;
    let low = renderer.capture_image()?;
    options.cloud_height = 160;
    renderer.configure_options(&options);
    renderer.set_environment(&terrain, 6000, 0., camera.position);
    renderer.snapshot(&camera, &dir.join("height-160.png"))?;
    assert_ne!(
        low,
        renderer.capture_image()?,
        "Cloud height must update the rendered layer live"
    );
    let mut gui = crate::gui::Gui::new(false);
    gui.screen = crate::gui::Screen::VideoSettings;
    gui.options = options;
    renderer.replace_ui(
        &gui.build((640, 480), [0.; 2], &atlas.ui.glyph_widths, None),
        true,
    );
    renderer.snapshot(&camera, &dir.join("cloud-height-settings.png"))?;
    terrain.lighting.dimension = -1;
    renderer.set_environment(&terrain, 18000, 0., camera.position);
    assert!(!renderer.atmosphere.enabled);
    Ok(())
}

#[test]
#[ignore = "GPU: draws the clouds of long views and writes pictures"]
fn clouds_fill_long_views() -> Result<()> {
    use glam::Vec3;
    let mut atlas = Atlas::load(None, false)?;
    // Cloud in every other square of 8 texels, so that any stretch of sky has some.
    atlas.ui.layers[11] = image::RgbaImage::from_fn(256, 256, |x, y| {
        image::Rgba([
            255,
            255,
            255,
            if (x / 8 + y / 8) % 2 == 0 { 255 } else { 0 },
        ])
    });
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/screenshots/sky");
    std::fs::create_dir_all(&dir)?;
    let mut terrain = crate::terrain::Terrain::empty();
    let mut camera = Camera::new(&terrain);
    let mut renderer =
        pollster::block_on(Renderer::new(None, &Mesh::default(), &atlas, (640, 360)))?;
    // Looking west, where Beta's Fancy clouds end soonest.
    let eye = Vec3::new(5., 64., 5.);
    camera.look_at(eye, eye + Vec3::new(-1., 0.1, 0.));
    for fancy in [false, true] {
        terrain.lighting.fancy = fancy;
        for view in [256., 320., 512.] {
            renderer.render_distance = view;
            renderer.set_environment(&terrain, 6000, 0., camera.position);
            renderer.update_camera(&camera);
            let name = if fancy { "fancy" } else { "fast" };
            let with = renderer.capture_image()?;
            with.save(dir.join(format!("clouds-{name}-{view}.png")))?;
            renderer.set_clouds(false);
            renderer.update_camera(&camera);
            let without = renderer.capture_image()?;
            renderer.set_clouds(true);
            if view == 256. {
                continue;
            }
            // From where Beta's clouds end to nine tenths of the view, a band of the sky.
            let row = |distance: f32| {
                let at =
                    camera.matrix(640. / 360.) * (eye + Vec3::new(-distance, 44.33, 0.)).extend(1.);
                ((1. - at.y / at.w) * 180.) as u32
            };
            let rows = row(280.)..row(view * 0.9);
            assert!(!rows.is_empty());
            let clouded = rows
                .clone()
                .flat_map(|y| (0..640).map(move |x| (x, y)))
                .filter(|&(x, y)| with.get_pixel(x, y) != without.get_pixel(x, y))
                .count();
            let share = clouded as f32 / (rows.len() * 640) as f32;
            println!("{name} at {view}: rows {rows:?}, {share:.2} of them cloud");
            assert!(share > 0.3, "{name} clouds end before {view} blocks");
        }
    }
    Ok(())
}

#[test]
#[ignore = "GPU: checks cloud cache uploads and matches CPU-baked cloud pixels"]
fn cached_clouds_match_baked_geometry() -> Result<()> {
    use glam::Vec3;
    let atlas = Atlas::load(None, false)?;
    let mut terrain = crate::terrain::Terrain::empty();
    let mut camera = Camera::new(&terrain);
    let mut renderer =
        pollster::block_on(Renderer::new(None, &Mesh::default(), &atlas, (320, 240)))?;
    let mut uploads = Vec::new();
    for (fancy, size, y, pitch, expect_upload) in [
        (false, [256; 2], 64., 0.6, true),
        (false, [256; 2], 72., 0.6, false),
        (true, [256; 2], 72., 0.6, true),
        (true, [1024; 2], 72., 0.6, true),
        (true, [1024; 2], 80., 0.6, false),
        (true, [1024; 2], 110., 0., true),
        (true, [1024; 2], 120., -0.5, true),
    ] {
        let position = Vec3::new(-24.5, y, -24_577.125);
        camera.look_at(position, position + Vec3::new(0.25, pitch, -1.) * 64.);
        terrain.lighting.fancy = fancy;
        renderer.set_environment(&terrain, 6000, 0., camera.position);
        renderer.atmosphere.texture_size = size;
        renderer.update_camera(&camera);
        let bytes = renderer.stats.cloud_mesh_upload_bytes;
        assert_eq!(bytes > 0, expect_upload);
        uploads.push(bytes);
    }
    for (fancy, size, y, pitch, ticks) in [
        (false, [256; 2], 72., 0.6, 173.25),
        (true, [256; 2], 72., 0.6, 327.5),
        (true, [1024; 2], 110., 0., 583.75),
        (true, [1024; 2], 120., -0.5, 811.),
    ] {
        let position = Vec3::new(-24.5, y, -24_577.125);
        camera.look_at(position, position + Vec3::new(0.25, pitch, -1.) * 64.);
        terrain.lighting.fancy = fancy;
        renderer.set_environment(&terrain, 6000, 0., camera.position);
        renderer.atmosphere.texture_size = size;
        renderer.update_camera(&camera);
        assert_eq!(
            renderer.atmosphere.update(
                &renderer.device,
                &renderer.queue,
                &camera,
                renderer.size,
                ticks,
                256.,
            ),
            0,
            "advancing cloud drift must leave GPU geometry resident",
        );
        let cached = renderer.capture_image()?;
        renderer.atmosphere.clouds.count = 0;
        assert!(
            cached != renderer.capture_image()?,
            "fixture must show clouds at {y}"
        );
        let mesh = crate::sky::clouds(camera.position, ticks, fancy, 108., size, 256.);
        upload_baked_clouds(&mut renderer, &mesh);
        let baked = renderer.capture_image()?;
        let mismatches = cached
            .pixels()
            .zip(baked.pixels())
            .filter(|(a, b)| a != b)
            .count();
        assert_eq!(mismatches, 0, "cloud pixels diverged at {y}");
    }
    renderer.set_clouds(false);
    renderer.update_camera(&camera);
    assert_eq!(renderer.stats.cloud_mesh_upload_bytes, 0);
    assert_eq!(renderer.atmosphere.clouds.count, 0);
    assert!(renderer.atmosphere.enabled, "the sky stays enabled");
    renderer.set_clouds(true);
    renderer.update_camera(&camera);
    assert!(renderer.stats.cloud_mesh_upload_bytes > 0);
    assert!(renderer.atmosphere.clouds.count > 0);
    println!("Cloud mesh upload bytes by view: {uploads:?}");
    Ok(())
}

/// At sunset the stars are only beginning to show: too faint to see on the screen. A
/// screenshot must not show them either. They once left their brightness in the picture's
/// alpha, so that each was a hole in it, as plain as at midnight in anything that shows a
/// picture over a background.
#[test]
#[ignore = "GPU: a screenshot at sunset is as opaque where the stars are as elsewhere"]
fn sunset_screenshot_has_no_holes_where_the_stars_are() -> Result<()> {
    use glam::Vec3;
    let atlas = Atlas::load(None, false)?;
    let terrain = crate::terrain::Terrain::generate(173, (0, 0), 0);
    let mut camera = Camera::new(&terrain);
    camera.look_at(Vec3::new(8., 72., 8.), Vec3::new(8., 105., -40.));
    let mut renderer =
        pollster::block_on(Renderer::new(None, &Mesh::default(), &atlas, (640, 480)))?;
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/screenshots/sky");
    std::fs::create_dir_all(&dir)?;
    // The sun is going down: the stars are a hundredth or so of their brightness.
    let sunset = 12_600;
    renderer.set_environment(&terrain, sunset, 0., camera.position);
    let brightness = renderer.atmosphere.brightness;
    assert!(brightness > 0. && brightness < 0.05, "{brightness}");
    renderer.update_camera(&camera);
    renderer.atmosphere.clouds.count = 0;
    let stars = renderer.capture_image()?;
    renderer.atmosphere.brightness = 0.;
    let starless = renderer.capture_image()?;
    renderer.atmosphere.brightness = brightness;
    // They are drawn, and so faintly that no color of a pixel moves by more than a few
    // steps of 255.
    let (mut drawn, mut most, mut holes) = (0, 0, 0);
    for (a, b) in stars.pixels().zip(starless.pixels()) {
        let moved = (0..3).map(|c| a[c].abs_diff(b[c])).max().unwrap();
        drawn += usize::from(moved > 0);
        most = most.max(moved);
        holes += usize::from(a[3] != b[3]);
    }
    assert!(most <= 4, "a star moved a color by {most}");
    // And they leave the picture's alpha as it was.
    assert_eq!(
        holes, 0,
        "{holes} pixels' alpha changed where the stars are ({drawn} drawn)"
    );
    // The screenshot itself is opaque throughout, as a picture of the screen is.
    let path = dir.join("sunset-screenshot.png");
    renderer.snapshot(&camera, &path)?;
    let saved = image::open(&path)?.to_rgba8();
    assert_eq!(saved.dimensions(), (640, 480));
    let clear = saved.pixels().filter(|p| p[3] != 255).count();
    assert_eq!(
        clear, 0,
        "{clear} pixels of the screenshot can be seen through"
    );
    Ok(())
}

/// The sky's fog is EntityRenderer.setupFog(-1) on RenderGlobal's two sky planes: linear
/// from the eye to 80% of the far plane, above the horizon and below it; no sky at all at
/// Short and Tiny or in the Nether, where the fog is also mixed with the black sky.
#[test]
#[ignore = "GPU: the sky's fog band, the sky below the horizon and the distances without a sky"]
fn sky_fog_matches_java() -> Result<()> {
    use glam::Vec3;
    let atlas = Atlas::load(None, false)?;
    let mut terrain = crate::terrain::Terrain::generate(173, (0, 0), 0);
    let mut camera = Camera::new(&terrain);
    let mut renderer =
        pollster::block_on(Renderer::new(None, &Mesh::default(), &atlas, (640, 480)))?;
    renderer.set_clouds(false);
    let eye = Vec3::new(8., 80., 8.);
    let mut center = |renderer: &mut Renderer, terrain: &crate::terrain::Terrain, rise: f32| {
        let turn = rise.to_radians();
        camera.look_at(eye, eye + Vec3::new(turn.cos(), turn.sin(), 0.) * 100.);
        renderer.set_environment(terrain, 6000, 0., camera.position);
        renderer.update_camera(&camera);
        renderer
            .capture_image()
            .map(|image| image.get_pixel(320, 240).0)
    };
    let near = |pixel: [u8; 4], color: [f32; 3], what: &str| {
        for i in 0..3 {
            let want = color[i] * 255.;
            assert!(
                (f32::from(pixel[i]) - want).abs() <= 2.5,
                "{what}: {pixel:?} for {color:?}"
            );
        }
    };
    let mixed = |renderer: &Renderer, fog: f32| {
        [0, 1, 2]
            .map(|i| renderer.sky_color[i] + (renderer.fog_color[i] - renderer.sky_color[i]) * fog)
    };
    // Far: 16 blocks up at 30 degrees is 32 blocks away, of 204.8.
    for rise in [30., -30.] {
        let pixel = center(&mut renderer, &terrain, rise)?;
        near(pixel, mixed(&renderer, 32. / 204.8), "far");
    }
    // At 9 degrees the plane is 102.3 blocks away: half fog, where terrain's fog from
    // 64 to 256 would give a fifth.
    let pixel = center(&mut renderer, &terrain, 9.)?;
    near(
        pixel,
        mixed(&renderer, 16. / 9_f32.to_radians().sin() / 204.8),
        "band",
    );
    let pixel = center(&mut renderer, &terrain, 2.)?;
    near(pixel, mixed(&renderer, 1.), "horizon");
    // Short: the fog's colour everywhere, and no sun overhead.
    renderer.render_distance = 64.;
    renderer.set_storm(0., 2);
    for rise in [30., 89.] {
        let pixel = center(&mut renderer, &terrain, rise)?;
        near(pixel, mixed(&renderer, 1.), "short");
    }
    // The Nether at Far: its fog less the share of a black sky, from the eye on.
    renderer.render_distance = 256.;
    renderer.set_storm(0., 0);
    terrain.lighting.dimension = -1;
    let pixel = center(&mut renderer, &terrain, 30.)?;
    let share = 1. - 0.25_f32.powf(0.25);
    let fog = [0.2, 0.03, 0.03].map(|c| c * (1. - share));
    for i in 0..3 {
        assert!((renderer.fog_color[i] - fog[i]).abs() < 1e-6);
    }
    near(pixel, fog, "nether");
    assert!(renderer.nether);
    Ok(())
}

/// BetterWeather's clouds, from the mod's own maps: the volume built by its worker and
/// drawn in place of the game's clouds, seen from the ground and from among them. The
/// pictures go to `.local/screenshots/better-weather/`.
#[test]
#[ignore = "GPU: captures the cloud volume of a mod's weather"]
fn cloud_volume_renders() -> Result<()> {
    use crate::modding::{
        mod_events::TileSlot,
        mod_sky::{Place, SkyFrame, Sprite, Texture},
        mod_weather::{CloudVolume, tests::better_weather},
    };
    use glam::{DVec3, Vec3};
    let mut atlas = vanilla_test_atlas()?;
    let spec = better_weather();
    let cloud = image::open(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../mods/better-weather/assets/textures/cloud.png"),
    )?
    .into_rgba8();
    let mut drawing = crate::app::mods::Drawing::default();
    let differing = |a: &image::RgbaImage, b: &image::RgbaImage| {
        a.pixels().zip(b.pixels()).filter(|(a, b)| a != b).count()
    };
    // The same picture in a row of Beta's and in one below them.
    let low_tile = spec.cloud_tile + 256;
    let slot = TileSlot {
        frames: None,
        tile: spec.cloud_tile,
        width: cloud.width(),
        height: cloud.height(),
        rgba: Arc::new(cloud.into_raw()),
        pack: None,
    };
    let low = TileSlot {
        tile: low_tile,
        ..slot.clone()
    };
    drawing.set_tiles(vec![slot, low]);
    drawing.paint(&mut atlas, None);
    let mut terrain = crate::terrain::Terrain::empty();
    terrain.chunks.insert((0, 0), crate::chunk::Chunk::new());
    terrain.lighting.colors = Arc::new(atlas.colors.clone());
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/screenshots/better-weather");
    std::fs::create_dir_all(&dir)?;
    let mut renderer =
        pollster::block_on(Renderer::new(None, &Mesh::default(), &atlas, (854, 480)))?;
    renderer.render_distance = 256.;
    let mut camera = Camera::new(&terrain);
    for (name, eye, look, wait) in [
        (
            "ground",
            DVec3::new(8., 66., 8.),
            Vec3::new(0.3, 0.45, 1.),
            120,
        ),
        (
            "above",
            DVec3::new(8., 190., 8.),
            Vec3::new(0.2, -0.5, 1.),
            120,
        ),
    ] {
        camera.look_at(eye.as_vec3(), eye.as_vec3() + look);
        renderer.set_environment(&terrain, 6000, 0., eye.as_vec3());
        renderer.update_camera(&camera);
        let plain = renderer.capture_image()?;
        plain.save(dir.join(format!("{name}-game.png")))?;
        let mut volume = CloudVolume::new(Arc::new(spec.clone()));
        renderer.set_cloud_volume(Some(spec.cloud_tile));
        let started = std::time::Instant::now();
        let mut built = 0;
        while built < wait && started.elapsed() < std::time::Duration::from_secs(60) {
            let changes = volume.update(eye, 0., 0., 108);
            built += changes.built.len();
            renderer.update_cloud_volume(changes);
            std::thread::yield_now();
        }
        renderer.set_environment(&terrain, 6000, 0., eye.as_vec3());
        renderer.update_camera(&camera);
        let clouds = renderer.capture_image()?;
        clouds.save(dir.join(format!("{name}-volume.png")))?;
        renderer.set_cloud_volume(Some(low_tile));
        renderer.update_camera(&camera);
        let low = differing(&clouds, &renderer.capture_image()?);
        // A texel's edge may round the other way that far down the atlas.
        anyhow::ensure!(low < 10, "{name}: {low} pixels differ from the lower tile");
        let changed = plain
            .pixels()
            .zip(clouds.pixels())
            .filter(|(a, b)| a != b)
            .count();
        println!(
            "{name}: {built} chunks, {} cells, {changed} pixels changed",
            renderer.cloud_volume_cells()
        );
        anyhow::ensure!(built >= wait, "only {built} chunks were built");
        anyhow::ensure!(renderer.cloud_volume_cells() > 1000 && changed > 5_000);
        renderer.set_cloud_volume(None);
    }
    // The low sun on the clouds: toward the glow (+Z at dusk, -Z at dawn) and across the
    // sky from it, with the mod's share of it and with none. At noon it changes nothing.
    // The far cases are at Short's render distance, where every cloud in sight is past
    // the end of the fog: those change colour too, which they did not while a cloud faded
    // into the fog's own colour.
    let eye = DVec3::new(8., 66., 8.);
    let mut volume = CloudVolume::new(Arc::new(spec.clone()));
    renderer.set_cloud_volume(Some(spec.cloud_tile));
    let started = std::time::Instant::now();
    let mut built = 0;
    while built < 361 && started.elapsed() < std::time::Duration::from_secs(60) {
        let changes = volume.update(eye, 0., 0., 108);
        built += changes.built.len();
        renderer.update_cloud_volume(changes);
        std::thread::yield_now();
    }
    anyhow::ensure!(built >= 120, "only {built} chunks were built");
    let weather = |glow| crate::renderer::ModWeather {
        rain: Mesh::default(),
        dim: 0.,
        cloud: 0.,
        fog: 0.,
        darkness: 0.,
        glow,
    };
    let (west, side, east) = (
        Vec3::new(0.3, 0.45, 1.),
        Vec3::new(1., 0.45, 0.2),
        Vec3::new(-0.3, 0.45, -1.),
    );
    let low = Vec3::new(1., 2. / 3., 1.);
    for (name, time, look, reach, glows) in [
        ("noon", 6000, west, 256., false),
        ("before-sunset", 12300, west, 256., true),
        ("sunset-toward", 13000, west, 256., true),
        ("sunset-side", 13000, side, 256., true),
        ("sunset-across", 13000, east, 256., true),
        ("after-sunset", 13500, west, 256., true),
        ("sunrise-toward", 23000, east, 256., true),
        ("sunset-far-toward", 13000, west * low, 64., true),
        ("sunset-far-across", 13000, east * low, 64., true),
        ("noon-far", 6000, west * low, 64., false),
    ] {
        renderer.render_distance = reach;
        camera.look_at(eye.as_vec3(), eye.as_vec3() + look);
        let shot = |renderer: &mut Renderer, glow| -> Result<_> {
            renderer.set_mod_weather(Some(weather(glow)));
            renderer.set_environment(&terrain, time, 0., eye.as_vec3());
            renderer.update_camera(&camera);
            renderer.capture_image()
        };
        let plain = shot(&mut renderer, 0.)?;
        let lit = shot(&mut renderer, 1.)?;
        lit.save(dir.join(format!("glow-{name}.png")))?;
        if glows {
            plain.save(dir.join(format!("glow-{name}-without.png")))?;
        }
        let (mut changed, mut warmer, mut pink) = (0, 0, 0);
        for (a, b) in plain.pixels().zip(lit.pixels()).filter(|(a, b)| a != b) {
            changed += 1;
            // Warmer: more red beside the blue than it had.
            if i32::from(b[0]) - i32::from(b[2]) > i32::from(a[0]) - i32::from(a[2]) {
                warmer += 1;
            }
            // Pink or, far across the sky, mauve: green the least of the three, where
            // orange and yellow have more green than blue.
            if b[0] > b[1] && b[2] > b[1] {
                pink += 1;
            }
        }
        println!("glow {name}: {changed} pixels changed, {warmer} warmer, {pink} pink");
        anyhow::ensure!(
            if glows {
                changed > 5_000 && warmer * 10 > changed * 9 && pink * 10 > changed * 9
            } else {
                changed == 0
            },
            "{name}: {changed} pixels changed, {warmer} warmer, {pink} pink"
        );
    }
    renderer.render_distance = 256.;
    renderer.set_mod_weather(None);
    // A sprite in a mod's sky, from either tile, with no clouds: the game's own drift.
    renderer.set_cloud_volume(None);
    renderer.set_cloud_volume(Some(spec.cloud_tile));
    camera.look_at(eye.as_vec3(), eye.as_vec3() + west);
    let mut sprite = |texture: Option<Texture>| -> Result<_> {
        let sprites = texture.map(|texture| Sprite {
            place: Place::Horizon(west),
            width: 30.,
            height: 30.,
            rotation: 0.,
            toward: None,
            texture,
            color: [1.; 4],
            solid: true,
            round: false,
            phase: None,
            dark: 0.,
            mask: None,
        });
        let frame = Arc::new(SkyFrame {
            sprites: sprites.into_iter().collect(),
            ..SkyFrame::default()
        });
        renderer.set_mod_sky(Some(frame.for_renderer()));
        renderer.set_environment(&terrain, 6000, 0., eye.as_vec3());
        renderer.update_camera(&camera);
        renderer.capture_image()
    };
    let none = sprite(None)?;
    let high = sprite(Some(Texture::Tile(spec.cloud_tile)))?;
    let low = sprite(Some(Texture::Tile(low_tile)))?;
    let (drawn, low) = (differing(&none, &high), differing(&high, &low));
    println!("sprite: {drawn} pixels drawn, {low} differ from the lower tile");
    anyhow::ensure!(drawn > 5_000 && low == 0);
    renderer.set_cloud_volume(None);
    Ok(())
}

/// The rings rain makes on water in BetterWeather, as the mod has them and as Legacypack
/// does. The pictures go to `.local/screenshots/better-weather/`.
#[test]
#[ignore = "GPU: captures the rings of a mod's rain on water"]
fn water_rings_follow_the_texture_pack() -> Result<()> {
    use crate::modding::{
        mod_events::{PackPicture, TileSlot},
        mod_weather::{RainColumns, WeatherField, precipitation, tests::better_weather},
    };
    use glam::{DVec3, IVec3};
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let sheet = image::open(root.join("mods/better-weather/assets/textures/water_circles.png"))?
        .into_rgba8();
    let mut spec = better_weather();
    spec.eternal_rain = true;
    let tiles: Vec<_> = (0_u32..)
        .zip(spec.circle_tiles.context("the mod has rings")?)
        .map(|(frame, tile)| TileSlot {
            tile,
            width: 16,
            height: 16,
            rgba: Arc::new(
                image::imageops::crop_imm(&sheet, 0, frame * 16, 16, 16)
                    .to_image()
                    .into_raw(),
            ),
            pack: Some(PackPicture {
                path: "assets/better_weather/textures/water_circles.png".into(),
                part: [0, frame * 16, 16, 16],
                of: [16, 96],
            }),
            frames: None,
        })
        .collect();
    let mut terrain = crate::weather::test_world();
    for x in 0..16 {
        for z in 0..16 {
            terrain.set_remote_block(IVec3::new(x, 64, z), crate::block::WATER_STILL, 0);
        }
    }
    let eye = DVec3::new(8.5, 67.5, 2.5);
    let rain = WeatherField {
        spec: Arc::new(spec),
        time: 3.,
        storm: 0.,
        height: 108,
    };
    let dir = root.join(".local/screenshots/better-weather");
    std::fs::create_dir_all(&dir)?;
    let mut shots = Vec::new();
    for (name, pack) in [
        ("mod", None),
        (
            "legacypack",
            Some(root.join("assets/texturepacks/legacypack.zip")),
        ),
    ] {
        let mut atlas = vanilla_test_atlas()?;
        let mut drawing = crate::app::mods::Drawing::default();
        drawing.set_tiles(tiles.clone());
        drawing.paint(&mut atlas, pack.as_deref());
        let mut renderer = pollster::block_on(Renderer::new(
            None,
            &Mesh::build(&terrain),
            &atlas,
            (1280, 720),
        ))?;
        let mut camera = Camera::new(&terrain);
        camera.look_at(eye.as_vec3(), eye.as_vec3() + glam::Vec3::new(0., -0.8, 1.));
        // The rings alone, without the sheets of rain in front of them.
        let mut mesh = precipitation(&rain, &terrain, eye, true, &mut RainColumns::default());
        let ringed: Vec<u32> = mesh
            .indices
            .iter()
            .copied()
            .filter(|&index| mesh.vertices[index as usize].mode == 2.)
            .collect();
        anyhow::ensure!(!ringed.is_empty());
        mesh.indices = ringed;
        renderer.set_mod_weather(Some(crate::renderer::ModWeather {
            rain: mesh,
            dim: 0.,
            cloud: 0.,
            fog: 0.,
            darkness: 0.,
            glow: 0.,
        }));
        renderer.set_environment(&terrain, 6000, 0., eye.as_vec3());
        renderer.update_water(&camera);
        renderer.update_camera(&camera);
        let shot = renderer.capture_image()?;
        shot.save(dir.join(format!("rings-{name}.png")))?;
        shots.push(shot);
    }
    let changed = shots[0]
        .pixels()
        .zip(shots[1].pixels())
        .filter(|(a, b)| a != b)
        .count();
    println!("{changed} pixels differ between the mod's rings and the pack's");
    anyhow::ensure!(changed > 500);
    Ok(())
}

/// What BetterWeather's clouds cost a frame, at 1920x1080 with the whole volume built: the
/// time of a frame with them and without, from places and in directions that see few of
/// them and many. With `OXIDE_COST_OUT` the pictures go to that folder, so that two builds
/// can be compared pixel for pixel.
#[test]
#[ignore = "GPU: prints what the cloud volume costs a frame"]
fn cloud_volume_cost() -> Result<()> {
    use crate::modding::{
        mod_events::TileSlot,
        mod_weather::{CloudVolume, tests::better_weather},
    };
    use glam::{DVec3, Vec3};
    let mut atlas = vanilla_test_atlas()?;
    let spec = better_weather();
    let cloud = image::open(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../mods/better-weather/assets/textures/cloud.png"),
    )?
    .into_rgba8();
    let mut drawing = crate::app::mods::Drawing::default();
    drawing.set_tiles(vec![TileSlot {
        frames: None,
        tile: spec.cloud_tile,
        width: cloud.width(),
        height: cloud.height(),
        rgba: Arc::new(cloud.into_raw()),
        pack: None,
    }]);
    drawing.paint(&mut atlas, None);
    let mut terrain = crate::terrain::Terrain::empty();
    terrain.chunks.insert((0, 0), crate::chunk::Chunk::new());
    terrain.lighting.colors = Arc::new(atlas.colors.clone());
    let out = std::env::var_os("OXIDE_COST_OUT").map(std::path::PathBuf::from);
    if let Some(out) = &out {
        std::fs::create_dir_all(out)?;
    }
    let mut renderer =
        pollster::block_on(Renderer::new(None, &Mesh::default(), &atlas, (1920, 1080)))?;
    renderer.render_distance = 256.;
    let mut camera = Camera::new(&terrain);
    let target = renderer.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Cost"),
        size: wgpu::Extent3d {
            width: 1920,
            height: 1080,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: renderer.format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    let view = target.create_view(&Default::default());
    // Frames one after another with nothing between them, so that it is the GPU that is
    // waited for; the median of several runs of them.
    let cost = |renderer: &Renderer| -> Result<f64> {
        let mut runs = Vec::new();
        for _ in 0..15 {
            let started = std::time::Instant::now();
            for _ in 0..20 {
                let mut encoder = renderer.device.create_command_encoder(&Default::default());
                renderer.encode(&mut encoder, &view);
                renderer.queue.submit([encoder.finish()]);
            }
            renderer.device.poll(wgpu::PollType::wait_indefinitely())?;
            runs.push(started.elapsed().as_secs_f64() * 1000. / 20.);
        }
        runs.sort_by(f64::total_cmp);
        Ok(runs[runs.len() / 2])
    };
    let ground = DVec3::new(8., 66., 8.);
    for (weather, storm) in [("fair", 0.), ("storm", 0.25)] {
        let mut volume = CloudVolume::new(Arc::new(spec.clone()));
        renderer.set_cloud_volume(Some(spec.cloud_tile));
        let started = std::time::Instant::now();
        let mut built = 0;
        while built < 361 && started.elapsed() < std::time::Duration::from_secs(120) {
            let changes = volume.update(ground, 0., storm, 108);
            built += changes.built.len();
            renderer.update_cloud_volume(changes);
            std::thread::yield_now();
        }
        anyhow::ensure!(built >= 361, "only {built} chunks were built");
        println!("{weather}: {} cells", renderer.cloud_volume_cells());
        for (name, eye, look) in [
            ("ahead", ground, Vec3::new(0.3, 0.1, 1.)),
            ("up", ground, Vec3::new(0.3, 0.45, 1.)),
            ("down", ground, Vec3::new(0.3, -1., 1.)),
            ("inside", DVec3::new(8., 130., 8.), Vec3::new(1., 0.05, 0.4)),
            ("above", DVec3::new(8., 190., 8.), Vec3::new(0.2, -0.5, 1.)),
        ] {
            // The worker has no more to do: this only moves the volume under the camera.
            renderer.update_cloud_volume(volume.update(eye, 0., storm, 108));
            camera.look_at(eye.as_vec3(), eye.as_vec3() + look);
            renderer.set_environment(&terrain, 6000, 0., eye.as_vec3());
            renderer.update_camera(&camera);
            let with = cost(&renderer)?;
            if let Some(out) = &out {
                renderer
                    .capture_image()?
                    .save(out.join(format!("{weather}-{name}.png")))?;
            }
            renderer.atmosphere.show_clouds = false;
            let without = cost(&renderer)?;
            renderer.atmosphere.show_clouds = true;
            println!(
                "{weather} {name}: {with:.3} ms with, {without:.3} without, {:.3} for the clouds",
                with - without
            );
        }
    }
    renderer.set_cloud_volume(None);
    Ok(())
}
