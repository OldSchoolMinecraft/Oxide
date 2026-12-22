//! The land past the full-detail chunks.
use super::*;

/// Seed 173's land: the chunks about the origin as the game draws them, and the land
/// beyond them as `far_land` builds it, seen from the ground and from high above: first as
/// estimated, then with its chunks generated for real. The pictures go to
/// `.local/screenshots/lod/`.
#[test]
#[ignore = "GPU: captures the far land and times it"]
fn far_land_renders() -> Result<()> {
    use crate::far_land::{Lod, LodSpec, World};
    use glam::{DVec3, Vec3};
    let atlas = vanilla_test_atlas()?;
    let generator = crate::generation::Generator::new(173);
    let mut terrain = crate::terrain::Terrain::empty();
    terrain.lighting.climate = Arc::new(crate::biome::Climate::new(173));
    terrain.lighting.colors = Arc::new(atlas.colors.clone());
    for cx in -5..=5 {
        for cz in -5..=5 {
            terrain.chunks.insert((cx, cz), generator.chunk(cx, cz));
        }
    }
    let surface = (0..128)
        .rev()
        .find(|&y| terrain.block(glam::IVec3::new(8, y, 8)) != crate::block::AIR)
        .unwrap() as f64;
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/screenshots/lod");
    std::fs::create_dir_all(&dir)?;
    let mut renderer =
        pollster::block_on(Renderer::new(None, &Mesh::default(), &atlas, (1280, 720)))?;
    for &key in terrain.chunks.keys() {
        renderer.rebuild_column(&terrain.meshing_snapshot(key), key);
    }
    renderer.render_distance = 256.;
    // They drift by the clock, and the pictures are compared.
    renderer.set_clouds(false);
    let world = World {
        seed: 173,
        rules: crate::rules::WorldGen::shared(),
        colors: terrain.lighting.colors.clone(),
        // Kept from one run to the next, the land is generated once for them all.
        folder: std::env::var_os("OXIDE_LOD_FOLDER").map(Into::into),
        level: None,
        fancy: true,
        smooth: true,
    };
    let given = |name: &str, default: f32| {
        std::env::var(name).map_or(default, |value| value.parse().unwrap())
    };
    let spec = LodSpec {
        distance: given("OXIDE_LOD_DISTANCE", 1024.),
        detail: given("OXIDE_LOD_DETAIL", 1.),
        loaded: 0,
    };
    // Above first: drawn with none of the land waiting for the depth of the rest, before
    // anything ever has, which once left a buffer of no size.
    let views = [
        ("above", 220., Vec3::new(1., -0.45, -0.3)),
        ("ground", surface + 2.6, Vec3::new(1., -0.02, 0.6)),
        ("hill", surface + 30., Vec3::new(-0.7, -0.15, 1.)),
    ];
    let mut camera = Camera::new(&terrain);
    let mut capture =
        |renderer: &mut Renderer, far: bool, stage: &str| -> Result<Vec<image::RgbaImage>> {
            let mut pictures = Vec::new();
            for (name, y, look) in views {
                let eye = Vec3::new(8., y as f32, 8.);
                camera.set_far(if far { spec.distance * 1.5 + 512. } else { 0. });
                camera.look_at(eye, eye + look);
                renderer.set_environment(&terrain, 6000, 0., eye);
                renderer.update_camera(&camera);
                let picture = renderer.capture_image()?;
                picture.save(dir.join(format!("{name}-{stage}.png")))?;
                pictures.push(picture);
            }
            Ok(pictures)
        };
    let plain = capture(&mut renderer, false, "game")?;
    let mut lod = Lod::new(spec);
    renderer.set_lod(Some((spec.distance, 6)));
    let eye = DVec3::new(8., surface + 2.6, 8.);
    let started = std::time::Instant::now();
    let mut estimated = None;
    loop {
        renderer.update_lod(lod.update(eye, None, &world, &terrain));
        let progress = lod.progress();
        if estimated.is_none() && progress.wanted > 0 && progress.built == progress.wanted {
            estimated = Some(started.elapsed());
            capture(&mut renderer, true, "estimate")?;
        }
        if lod.settled() {
            break;
        }
        anyhow::ensure!(
            started.elapsed().as_secs() < 900,
            "the land did not settle: {progress:?}"
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let exact = started.elapsed();
    let far = capture(&mut renderer, true, "lod")?;
    let (held, _) = renderer.lod_tiles();
    println!("{held} tiles: drawn as estimated in {estimated:?}, exact in {exact:?}");
    for ((name, ..), (plain, far)) in views.iter().zip(plain.iter().zip(&far)) {
        let changed = plain
            .pixels()
            .zip(far.pixels())
            .filter(|(a, b)| a != b)
            .count();
        println!("{name}: {changed} pixels changed");
        anyhow::ensure!(changed > 20_000);
    }
    anyhow::ensure!(held > 20);
    let (room, held_bytes) = renderer.lod_bytes();
    let mib = |bytes: u64| bytes as f64 / f64::from(1 << 20);
    println!(
        "{:.1} MiB of faces in a buffer of {:.1} MiB",
        mib(held_bytes),
        mib(room)
    );
    // What the card leaves out of the land shows nowhere: the same with all of it drawn.
    renderer.lod_keep_all(true);
    let all = capture(&mut renderer, true, "all")?;
    renderer.lod_keep_all(false);
    for ((name, ..), (all, far)) in views.iter().zip(all.iter().zip(&far)) {
        let differing = all.pixels().zip(far.pixels()).filter(|(a, b)| a != b);
        assert_eq!(differing.count(), 0, "pixels of {name} differ");
    }
    // What the far land adds to a frame from each place: the scene is drawn many times in
    // one submission with it and without, in turn, so that neither the waits about a single
    // frame nor an idle card's slow clock are counted. The CPU's part is its encoding and
    // `update_camera`; the GPU's is the time to finish what was submitted.
    let target = renderer
        .device
        .create_texture(&wgpu::TextureDescriptor {
            label: Some("Timing"),
            size: wgpu::Extent3d {
                width: renderer.size.0,
                height: renderer.size.1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: renderer.format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        })
        .create_view(&Default::default());
    const SCENES: u32 = 40;
    const ROUNDS: usize = 15;
    for (name, y, look) in views {
        let eye = Vec3::new(8., y as f32, 8.);
        camera.look_at(eye, eye + look);
        renderer.set_environment(&terrain, 6000, 0., eye);
        // [with, without] of [CPU, GPU], in milliseconds a scene.
        let mut times = [[Vec::new(), Vec::new()], [Vec::new(), Vec::new()]];
        let (mut tiles, mut triangles) = (0, 0);
        for round in 0..ROUNDS * 2 {
            let far = (round % 2 == 0).then_some(spec.distance);
            renderer.set_lod_distance_for_test(far);
            let started = std::time::Instant::now();
            let mut encoder = renderer.device.create_command_encoder(&Default::default());
            for turn in 0..SCENES {
                // A little to the side each time, as a frame that moves.
                let aside = Vec3::new(0.01 * turn as f32, 0., 0.);
                camera.look_at(eye, eye + look + aside);
                renderer.update_camera(&camera);
                renderer.encode_scene(
                    &mut encoder,
                    &target,
                    &renderer.bindings,
                    &renderer.depth_view,
                );
            }
            let commands = encoder.finish();
            let encoded = started.elapsed();
            renderer.queue.submit([commands]);
            renderer.device.poll(wgpu::PollType::wait_indefinitely())?;
            let drawn = started.elapsed() - encoded;
            let each = |time: std::time::Duration| time.as_secs_f64() * 1000. / f64::from(SCENES);
            times[round % 2][0].push(each(encoded));
            times[round % 2][1].push(each(drawn));
            if far.is_some() {
                (tiles, triangles) = (renderer.lod_tiles().1, renderer.lod_indices() / 3);
            }
        }
        let median = |values: &mut Vec<f64>| {
            values.sort_by(f64::total_cmp);
            values[values.len() / 2]
        };
        let [[cpu, gpu], [cpu_off, gpu_off]] = &mut times;
        let (cpu, gpu) = (median(cpu) - median(cpu_off), median(gpu) - median(gpu_off));
        println!(
            "{name}: far land {:.3} ms a frame: CPU {cpu:.3}, GPU {gpu:.3} ({tiles} tiles, {triangles} triangles); the rest is GPU {:.3}",
            cpu + gpu,
            median(gpu_off)
        );
    }
    Ok(())
}

/// A world drawn in full to 32 chunks, and drawn so only to a few with the far land past
/// them: how far the pictures differ, by day, at dusk and by night, and whether there are
/// holes. `OXIDE_FULL` says how many chunks are drawn in full (12 if not given) and
/// `OXIDE_LOD_DETAIL` how fine the land is. The pictures go to `.local/screenshots/lod/`.
#[test]
#[ignore = "GPU: compares the far land with the chunks it stands for"]
fn far_land_matches_full_detail() -> Result<()> {
    use crate::far_land::{Lod, LodSpec, World};
    use glam::{DVec3, Vec3};
    let given = |name: &str, default: f32| {
        std::env::var(name).map_or(default, |value| value.parse().unwrap())
    };
    let full = given("OXIDE_FULL", 12.) as i32;
    let seed = std::env::var("OXIDE_LOD_SEED").unwrap_or("173".into());
    let atlas = vanilla_test_atlas()?;
    let (mut terrain, feet) = crate::local_world::LocalWorld::surveyed(&seed, 32)?;
    terrain.lighting.colors = Arc::new(atlas.colors.clone());
    terrain.lighting.smooth = true;
    terrain.lighting.fancy = true;
    let (cx, cz) = ((feet.x / 16.).floor() as i32, (feet.z / 16.).floor() as i32);
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/screenshots/lod");
    std::fs::create_dir_all(&dir)?;
    let size = (
        given("OXIDE_WIDTH", 2560.) as u32,
        given("OXIDE_HEIGHT", 1440.) as u32,
    );
    let mut renderer = pollster::block_on(Renderer::new(None, &Mesh::default(), &atlas, size))?;
    renderer.set_clouds(false);
    for &key in terrain.chunks.keys() {
        renderer.rebuild_column(&terrain.meshing_snapshot(key), key);
    }
    renderer.render_distance = 512.;
    let zoom = given("OXIDE_ZOOM", 1.) as i32;
    let eye = feet + DVec3::Y * 1.62;
    // Where the chunks drawn in full end there is to be water in one view and ice in
    // another, seen from over them: what is under the surface shows there.
    let edge = f64::from(full * 16 - 8);
    let toward = |id: u8| {
        let count = |turn: i32| {
            let angle = f64::from(turn) * std::f64::consts::TAU / 48.;
            (-24..=24)
                .filter(|off| {
                    let aside = angle + f64::from(*off) * 0.02;
                    let (x, z) = (eye.x + edge * aside.cos(), eye.z + edge * aside.sin());
                    terrain.block(glam::IVec3::new(x as i32, 63, z as i32)) == id
                })
                .count()
        };
        let best = (0..48).max_by_key(|&turn| count(turn)).unwrap();
        println!("{} of 49 columns at the edge are block {id}", count(best));
        (best as f32 * std::f32::consts::TAU / 48.).sin_cos()
    };
    let (water, ice) = (toward(crate::block::WATER_STILL), toward(crate::block::ICE));
    let down = -30. / edge as f32;
    let views = [
        ("east", 1.62, Vec3::new(1., -0.03, 0.2)),
        ("west", 1.62, Vec3::new(-1., -0.03, -0.3)),
        ("hill", 25., Vec3::new(0.4, -0.12, 1.)),
        ("north", 25., Vec3::new(-0.2, -0.12, -1.)),
        ("above", 90., Vec3::new(1., -0.35, -0.4)),
        ("water", 30., Vec3::new(water.1, down, water.0)),
        ("ice", 30., Vec3::new(ice.1, down, ice.0)),
    ];
    let mut camera = Camera::new(&terrain);
    if zoom > 1 {
        camera.scroll_zoom(zoom - 10);
    }
    let mut lod = Lod::new(LodSpec {
        distance: 512.,
        detail: given("OXIDE_LOD_DETAIL", 1.),
        loaded: 64,
    });
    let world = World {
        seed: crate::world_save::java_seed(&seed),
        rules: crate::rules::WorldGen::shared(),
        colors: terrain.lighting.colors.clone(),
        folder: None,
        level: None,
        fancy: true,
        smooth: true,
    };
    let started = std::time::Instant::now();
    let mut changes = Vec::new();
    while !lod.settled() {
        changes.push(lod.update(eye, None, &world, &terrain));
        anyhow::ensure!(started.elapsed().as_secs() < 300, "{:?}", lod.progress());
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    let mut shoot = |renderer: &mut Renderer, what: &str| -> Result<Vec<image::RgbaImage>> {
        let mut pictures = Vec::new();
        for (hour, time) in [("noon", 6000), ("dusk", 12500), ("night", 18000)] {
            for (name, rise, look) in views {
                let eye = (feet + DVec3::Y * rise).as_vec3();
                camera.set_far(512. * 1.5 + 512.);
                camera.look_at(eye, eye + look);
                renderer.set_environment(&terrain, time, 0., eye);
                renderer.update_water(&camera);
                renderer.update_camera(&camera);
                let picture = renderer.capture_image()?;
                picture.save(dir.join(format!("match-{name}-{hour}-{what}.png")))?;
                pictures.push(picture);
            }
        }
        Ok(pictures)
    };
    let whole = shoot(&mut renderer, "full")?;
    renderer.set_lod(Some((512., full)));
    for change in changes {
        renderer.update_lod(change);
    }
    let land = shoot(&mut renderer, "lod")?;
    println!(
        "{full} chunks in full about ({cx}, {cz}); far land: {} triangles in the last view",
        renderer.lod_indices() / 3
    );
    let light = |p: &image::Rgba<u8>| {
        0.299 * f64::from(p[0]) + 0.587 * f64::from(p[1]) + 0.114 * f64::from(p[2])
    };
    let names: Vec<String> = ["noon", "dusk", "night"]
        .iter()
        .flat_map(|hour| views.map(|(name, ..)| format!("{name}-{hour}")))
        .collect();
    for (name, (whole, land)) in names.iter().zip(whole.iter().zip(&land)) {
        let (mut changed, mut far, mut before, mut after) = (0_usize, 0_usize, 0., 0.);
        let mut difference = 0.;
        for (a, b) in whole.pixels().zip(land.pixels()) {
            if a == b {
                continue;
            }
            changed += 1;
            let off = (light(a) - light(b)).abs();
            difference += off;
            far += usize::from(off > 48.);
            before += light(a);
            after += light(b);
        }
        let pixels = (whole.width() * whole.height()) as f64;
        println!(
            "{name:>12}: {:5.1}% of pixels differ, by {:5.2} on average; {:5.3}% by more than 48; \
             those are {:+.2}% as bright",
            changed as f64 / pixels * 100.,
            difference / changed.max(1) as f64,
            far as f64 / pixels * 100.,
            (after / f64::max(before, 1.) - 1.) * 100.
        );
    }
    Ok(())
}

/// What the far land takes on the card by its own clock, and how many of its faces show.
#[test]
#[ignore = "GPU: times the far land's drawing"]
fn far_land_steps() -> Result<()> {
    use crate::far_land::{Lod, LodSpec, World};
    use glam::{DVec3, Vec3};
    let atlas = vanilla_test_atlas()?;
    let terrain = crate::terrain::Terrain::empty();
    let mut renderer =
        pollster::block_on(Renderer::new(None, &Mesh::default(), &atlas, (1280, 720)))?;
    renderer.render_distance = 256.;
    let world = World {
        seed: 173,
        rules: crate::rules::WorldGen::shared(),
        colors: Arc::new(atlas.colors.clone()),
        folder: std::env::var_os("OXIDE_LOD_FOLDER").map(Into::into),
        level: None,
        fancy: true,
        smooth: true,
    };
    let detail = std::env::var("OXIDE_LOD_DETAIL").map_or(1., |value| value.parse().unwrap());
    let spec = LodSpec {
        distance: 2048.,
        detail,
        loaded: 0,
    };
    let mut lod = Lod::new(spec);
    renderer.set_lod(Some((spec.distance, 6)));
    let started = std::time::Instant::now();
    while !lod.settled() && started.elapsed().as_secs() < 100 {
        renderer.update_lod(lod.update(DVec3::new(8., 70., 8.), None, &world, &terrain));
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    let target = renderer
        .device
        .create_texture(&wgpu::TextureDescriptor {
            label: Some("Timing"),
            size: wgpu::Extent3d {
                width: 1280,
                height: 720,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: renderer.format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        })
        .create_view(&Default::default());
    const SCENES: u32 = 30;
    let mut camera = Camera::new(&terrain);
    camera.set_far(spec.distance * 1.5 + 512.);
    for (name, y, look) in [
        ("ground", 72., Vec3::new(1., -0.02, 0.6)),
        ("hill", 100., Vec3::new(-0.7, -0.15, 1.)),
        ("above", 220., Vec3::new(1., -0.45, -0.3)),
    ] {
        let eye = Vec3::new(8., y, 8.);
        camera.look_at(eye, eye + look);
        renderer.set_environment(&terrain, 6000, 0., eye);
        renderer.update_camera(&camera);
        let queries = renderer.device.create_query_set(&wgpu::QuerySetDescriptor {
            label: None,
            ty: wgpu::QueryType::Timestamp,
            count: SCENES + 1,
        });
        let bytes = u64::from(SCENES + 1) * 8;
        let buffer = |usage| {
            renderer.device.create_buffer(&wgpu::BufferDescriptor {
                label: None,
                size: bytes,
                usage,
                mapped_at_creation: false,
            })
        };
        let resolved = buffer(wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC);
        let back = buffer(wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ);
        let mut encoder = renderer.device.create_command_encoder(&Default::default());
        encoder.write_timestamp(&queries, 0);
        for scene in 0..SCENES {
            renderer.encode_scene(
                &mut encoder,
                &target,
                &renderer.bindings,
                &renderer.depth_view,
            );
            encoder.write_timestamp(&queries, scene + 1);
        }
        encoder.resolve_query_set(&queries, 0..SCENES + 1, &resolved, 0);
        encoder.copy_buffer_to_buffer(&resolved, 0, &back, 0, bytes);
        let counts = [renderer.lod.read_draws(&renderer.device, &mut encoder)];
        renderer.queue.submit([encoder.finish()]);
        back.slice(..).map_async(wgpu::MapMode::Read, |_| {});
        for counts in counts.iter().flatten() {
            counts.slice(..).map_async(wgpu::MapMode::Read, |_| {});
        }
        renderer.device.poll(wgpu::PollType::wait_indefinitely())?;
        let times: Vec<u64> = bytemuck::cast_slice(&back.slice(..).get_mapped_range()?).to_vec();
        let period = f64::from(renderer.queue.get_timestamp_period()) / 1e6;
        let mut each: Vec<f64> = (times.windows(2))
            .map(|pair| (pair[1] - pair[0]) as f64 * period)
            .collect();
        each.sort_by(f64::total_cmp);
        print!("{name} {detail}: {:.3} ms", each[each.len() / 2]);
        for counts in counts.iter().flatten() {
            let counts = counts.slice(..).get_mapped_range()?;
            let counts: &[u32] = bytemuck::cast_slice(&counts);
            print!("; {:?} x 4096 faces", [1, 6, 11].map(|at| counts[at]));
        }
        println!(" of {}", renderer.lod_indices() / 6);
    }
    Ok(())
}

/// What the far land takes of the CPU a frame: to prepare and to encode.
#[test]
#[ignore = "CPU timing of the far land: run it by itself, in a release build"]
fn far_land_cpu() -> Result<()> {
    use crate::far_land::{Lod, LodSpec, World};
    use glam::{DVec3, Vec3};
    let atlas = vanilla_test_atlas()?;
    let terrain = crate::terrain::Terrain::empty();
    let mut renderer =
        pollster::block_on(Renderer::new(None, &Mesh::default(), &atlas, (1280, 720)))?;
    renderer.render_distance = 256.;
    let world = World {
        seed: 173,
        rules: crate::rules::WorldGen::shared(),
        colors: Arc::new(atlas.colors.clone()),
        folder: std::env::var_os("OXIDE_LOD_FOLDER").map(Into::into),
        level: None,
        fancy: true,
        smooth: true,
    };
    let detail = std::env::var("OXIDE_LOD_DETAIL").map_or(1., |value| value.parse().unwrap());
    let spec = LodSpec {
        distance: 2048.,
        detail,
        loaded: 0,
    };
    let mut lod = Lod::new(spec);
    renderer.set_lod(Some((spec.distance, 6)));
    let started = std::time::Instant::now();
    while !lod.settled() && started.elapsed().as_secs() < 100 {
        renderer.update_lod(lod.update(DVec3::new(8., 70., 8.), None, &world, &terrain));
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    let mut camera = Camera::new(&terrain);
    camera.set_far(spec.distance * 1.5 + 512.);
    let (_, target) = {
        let texture = renderer.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Timing"),
            size: wgpu::Extent3d {
                width: 1280,
                height: 720,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: renderer.format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let view = texture.create_view(&Default::default());
        (texture, view)
    };
    const FRAMES: usize = 400;
    let mut medians = Vec::new();
    for far in [Some(spec.distance), None, Some(spec.distance), None] {
        renderer.set_lod_distance_for_test(far);
        let mut times = [Vec::new(), Vec::new(), Vec::new()];
        for frame in 0..FRAMES {
            let turn = frame as f32 * 0.01;
            let eye = Vec3::new(8., 100., 8.);
            camera.look_at(eye, eye + Vec3::new(turn.cos(), -0.1, turn.sin()));
            let start = std::time::Instant::now();
            renderer.update_camera(&camera);
            let prepared = start.elapsed();
            let mut encoder = renderer.device.create_command_encoder(&Default::default());
            renderer.encode_scene(
                &mut encoder,
                &target,
                &renderer.bindings,
                &renderer.depth_view,
            );
            let commands = encoder.finish();
            let encoded = start.elapsed();
            renderer.queue.submit([commands]);
            let sent = start.elapsed();
            renderer.device.poll(wgpu::PollType::wait_indefinitely())?;
            for (times, took) in
                (times.iter_mut()).zip([prepared, encoded - prepared, sent - encoded])
            {
                times.push(took.as_secs_f64() * 1e6);
            }
        }
        medians.push(times.map(|mut times| {
            times.sort_by(f64::total_cmp);
            times[times.len() / 2]
        }));
    }
    let each = |part: usize| {
        (medians[0][part] + medians[2][part] - medians[1][part] - medians[3][part]) / 2.
    };
    println!(
        "land at {detail}: prepare {:.1} us, encode {:.1} us, submit {:.1} us",
        each(0),
        each(1),
        each(2)
    );
    Ok(())
}
