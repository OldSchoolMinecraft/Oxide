//! What a forest costs the card, with and without its leaves.
use super::*;
use crate::terrain::Terrain;
use std::sync::atomic::{AtomicUsize, Ordering};

/// The world of `--benchmark-forest`, `radius` chunks about the spawn, and the player's feet.
pub(super) fn forest(radius: i32, leaves: bool, atlas: &Atlas) -> Result<(Terrain, glam::DVec3)> {
    let (mut terrain, feet) =
        crate::local_world::LocalWorld::surveyed_after("173", radius, |world| {
            println!("{} blocks of forest", world.build_benchmark_forest(leaves));
        })?;
    terrain.lighting.colors = Arc::new(atlas.colors.clone());
    terrain.lighting.smooth = true;
    terrain.lighting.fancy = true;
    crate::mesh::set_opaque_tiles(atlas.opaque_tiles());
    Ok((terrain, feet))
}

/// Meshes the whole world on every thread and installs it in order. Gives the milliseconds of
/// all threads together it took to mesh.
pub(super) fn install(renderer: &mut Renderer, terrain: &Terrain) -> f64 {
    let keys: Vec<_> = terrain.chunks.keys().copied().collect();
    let (next, spent) = (AtomicUsize::new(0), AtomicUsize::new(0));
    let (give, take) = std::sync::mpsc::channel();
    std::thread::scope(|scope| {
        for _ in 0..std::thread::available_parallelism().map_or(4, |n| n.get() / 2) {
            let (give, next, spent, keys) = (give.clone(), &next, &spent, &keys);
            scope.spawn(move || {
                while let Some(&key) = keys.get(next.fetch_add(1, Ordering::Relaxed)) {
                    let started = std::time::Instant::now();
                    let all = crate::terrain::ALL_SECTIONS;
                    let meshed = crate::mesh::mesh_sections(terrain, key, all, || false);
                    let took = started.elapsed().as_nanos() as usize;
                    spent.fetch_add(took, Ordering::Relaxed);
                    give.send((key, meshed.expect("not cancelled"))).unwrap();
                }
            });
        }
        drop(give);
        let mut meshed: Vec<_> = take.iter().collect();
        meshed.sort_by_key(|(key, _)| *key);
        // The order they come in is chance's in the game: it settles which page each is on.
        if std::env::var_os("OXIDE_REVERSED").is_some() {
            meshed.reverse();
        }
        for (key, sections) in meshed {
            renderer.replace_sections(key, sections);
        }
    });
    spent.into_inner() as f64 / 1e6
}

fn median(mut times: Vec<f64>) -> f64 {
    times.sort_by(f64::total_cmp);
    times[times.len() / 2]
}

/// The four of Fancy and Fast, with leaves and without, at three sizes: where the time of a
/// frame goes. `OXIDE_FOREST_VIEW` is the render distance in chunks, and
/// `OXIDE_INTEGRATED` takes the integrated GPU.
#[test]
#[ignore = "timing of a forest: run it by itself, in a release build"]
fn forest_costs() -> Result<()> {
    let atlas = vanilla_test_atlas()?;
    let radius = std::env::var("OXIDE_FOREST_VIEW").map_or(16, |value| value.parse().unwrap());
    const FRAMES: usize = 20;
    // Enough of them one after another that the card keeps its clock up.
    let times: u32 = if std::env::var_os("OXIDE_INTEGRATED").is_some() { 6 } else { 80 };
    let mut worlds = [
        forest(radius, true, &atlas)?,
        forest(radius, false, &atlas)?,
    ];
    println!("size, graphics, leaves: GPU ms (orbit, eye, above) | find+encode us | orbit triangles, draws | orbit opaque, holed and other: vertices, fragments a pixel | mesh ms");
    // `OXIDE_SIZES` takes the first so many.
    let sizes = std::env::var("OXIDE_SIZES").map_or(3, |value| value.parse().unwrap());
    for size in [(1280, 720), (320, 180), (2560, 1440)].into_iter().take(sizes) {
        for fancy in [true, false] {
            for (terrain, feet) in &mut worlds {
                terrain.lighting.fancy = fancy;
                let terrain = &*terrain;
                let leaves = terrain.chunks.values().any(|c| c.block.contains(&crate::block::LEAVES));
                let mut renderer =
                    pollster::block_on(Renderer::new_with_backend(
                        None,
                        &Mesh::default(),
                        &atlas,
                        size,
                        crate::settings::GraphicsBackend::Auto,
                        std::env::var_os("OXIDE_INTEGRATED").is_some(),
                    ))?;
                renderer.set_clouds(false);
                let meshing = install(&mut renderer, terrain);
                renderer.render_distance = (radius * 16) as f32;
                let device = renderer.device.clone();
                let target = device
                    .create_texture(&wgpu::TextureDescriptor {
                        label: Some("Timing"),
                        size: wgpu::Extent3d {
                            width: size.0,
                            height: size.1,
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
                let clock = device.create_query_set(&wgpu::QuerySetDescriptor {
                    label: None,
                    ty: wgpu::QueryType::Timestamp,
                    count: 2,
                });
                let buffer = |usage| {
                    device.create_buffer(&wgpu::BufferDescriptor {
                        label: None,
                        size: 512,
                        usage,
                        mapped_at_creation: false,
                    })
                };
                let resolved =
                    buffer(wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC);
                let mut camera = Camera::new(terrain);
                let (mut gpu, mut cpu) = (Vec::new(), Vec::new());
                let (mut triangles, mut draws, mut counted) = (0, 0, [0_u64; 6]);
                for rise in [13.62, 1.62, 60.] {
                    let eye = (*feet + glam::DVec3::Y * rise).as_vec3();
                    renderer.set_environment(terrain, 6000, 0., eye);
                    let (mut card, mut game, mut coding) = (Vec::new(), Vec::new(), Vec::new());
                    // The game's part by itself, with nothing to wait for.
                    for frame in 0..600 {
                        let t = Duration::from_secs_f64(20. * f64::from(frame) / 600.);
                        camera.look_at(eye, eye + crate::benchmark::path_direction(t));
                        let started = std::time::Instant::now();
                        renderer.update_camera(&camera);
                        let found = started.elapsed();
                        let mut encoder = device.create_command_encoder(&Default::default());
                        let encoding = std::time::Instant::now();
                        renderer.encode_scene(
                            &mut encoder,
                            &target,
                            &renderer.bindings,
                            &renderer.depth_view,
                        );
                        game.push(found.as_secs_f64() * 1e6);
                        coding.push(encoding.elapsed().as_secs_f64() * 1e6);
                        renderer.queue.submit([encoder.finish()]);
                        device.poll(wgpu::PollType::wait_indefinitely())?;
                    }
                    for frame in 0..FRAMES {
                        let t = Duration::from_secs_f64(20. * frame as f64 / FRAMES as f64);
                        camera.look_at(eye, eye + crate::benchmark::path_direction(t));
                        renderer.update_camera(&camera);
                        // Queries of the pass cost time of their own: every tenth frame, untimed.
                        let count = rise == 13.62
                            && frame % 4 == 1
                            && device
                                .features()
                                .contains(wgpu::Features::PIPELINE_STATISTICS_QUERY);
                        renderer.counting = count.then(|| {
                            device.create_query_set(&wgpu::QuerySetDescriptor {
                                label: None,
                                ty: wgpu::QueryType::PipelineStatistics(
                                    wgpu::PipelineStatisticsTypes::VERTEX_SHADER_INVOCATIONS
                                        | wgpu::PipelineStatisticsTypes::FRAGMENT_SHADER_INVOCATIONS,
                                ),
                                count: 4,
                            })
                        });
                        let mut encoder = device.create_command_encoder(&Default::default());
                        for time in 0..if count { 1 } else { times + 1 } {
                            // The first is not timed: the last stamp written stands.
                            if time <= 1 {
                                encoder.write_timestamp(&clock, 0);
                            }
                            renderer.encode_scene(
                                &mut encoder,
                                &target,
                                &renderer.bindings,
                                &renderer.depth_view,
                            );
                        }
                        encoder.write_timestamp(&clock, 1);
                        encoder.resolve_query_set(&clock, 0..2, &resolved, 0);
                        if let Some(set) = &renderer.counting {
                            encoder.resolve_query_set(set, 0..4, &resolved, 256);
                        }
                        let back =
                            buffer(wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ);
                        encoder.copy_buffer_to_buffer(&resolved, 0, &back, 0, 512);
                        renderer.queue.submit([encoder.finish()]);
                        back.slice(..).map_async(wgpu::MapMode::Read, |_| {});
                        device.poll(wgpu::PollType::wait_indefinitely())?;
                        let read: Vec<u64> =
                            bytemuck::cast_slice(&back.slice(..).get_mapped_range()?).to_vec();
                        if count {
                            for (sum, found) in counted.iter_mut().zip(&read[32..38]) {
                                *sum += found;
                            }
                        } else {
                            let period = f64::from(renderer.queue.get_timestamp_period()) / 1e6;
                            card.push((read[1] - read[0]) as f64 * period / f64::from(times));
                        }
                        if rise == 13.62 {
                            triangles += renderer.stats.terrain_triangles;
                            draws += renderer.stats.terrain_draws;
                        }
                    }
                    gpu.push(median(card));
                    cpu.push((median(game), median(coding)));
                }
                let pixels = f64::from(size.0 * size.1);
                let each = counted.map(|sum| sum as f64 / (FRAMES / 4) as f64);
                println!(
                    "{}x{} {} {}: {:.3} {:.3} {:.3} | {:.0}+{:.0} | {} {} | {:.0}k {:.2}, {:.0}k {:.2}, {:.0}k {:.2} | {meshing:.0}",
                    size.0,
                    size.1,
                    if fancy { "fancy" } else { "fast " },
                    if leaves { "leaves" } else { "bare  " },
                    gpu[0],
                    gpu[1],
                    gpu[2],
                    cpu[0].0,
                    cpu[0].1,
                    triangles / FRAMES,
                    draws / FRAMES,
                    each[0] / 1e3,
                    each[1] / pixels,
                    each[2] / 1e3,
                    each[3] / pixels,
                    each[4] / 1e3,
                    each[5] / pixels,
                );
            }
        }
    }
    Ok(())
}

/// Pictures of the forest from above it, under it, inside its crowns and far off, in Fancy and
/// Fast, smooth and flat, to `OXIDE_PICTURES`: those of two builds are to be the same.
/// `OXIDE_PACK_HOLES` makes holes in Fast's leaves, as some texture packs do.
#[test]
#[ignore = "GPU: writes pictures to compare two builds by"]
fn forest_pictures() -> Result<()> {
    let dir = std::path::PathBuf::from(std::env::var("OXIDE_PICTURES")?);
    std::fs::create_dir_all(&dir)?;
    let mut atlas = vanilla_test_atlas()?;
    if std::env::var_os("OXIDE_PACK_HOLES").is_some() {
        let side = atlas.pixels.width() / 16;
        for tile in [53, 133] {
            for i in 0..side {
                let (x, y) = (tile % 16 * side + i, tile / 16 * side + (i * 5 + 3) % side);
                atlas.pixels.get_pixel_mut(x, y)[3] = 0;
            }
        }
    }
    let (mut terrain, feet) = forest(8, true, &atlas)?;
    let integrated = std::env::var_os("OXIDE_INTEGRATED").is_some();
    let mut state = 11_u64;
    let mut roll = || {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (state >> 33) as f64 / (1_u64 << 31) as f64
    };
    // Half over the crowns, half at any height among them.
    let views: Vec<_> = (0..40)
        .map(|i| {
            let rise = if i % 2 == 0 { 8. + 30. * roll() } else { 9. * roll() };
            let eye = feet + glam::DVec3::new(roll() * 80. - 40., rise, roll() * 80. - 40.);
            let (yaw, pitch) = (roll() * std::f64::consts::TAU, roll() * 1.6 - 1.);
            let look = glam::DVec3::new(
                yaw.cos() * pitch.cos(),
                pitch.sin(),
                yaw.sin() * pitch.cos(),
            );
            (eye.as_vec3(), look.as_vec3())
        })
        .collect();
    for (fancy, smooth) in [(true, true), (true, false), (false, true), (false, false)] {
        (terrain.lighting.fancy, terrain.lighting.smooth) = (fancy, smooth);
        let mut renderer = pollster::block_on(Renderer::new_with_backend(
            None,
            &Mesh::default(),
            &atlas,
            (1280, 720),
            crate::settings::GraphicsBackend::Auto,
            integrated,
        ))?;
        renderer.set_clouds(false);
        install(&mut renderer, &terrain);
        renderer.render_distance = 128.;
        let mut camera = Camera::new(&terrain);
        for (at, &(eye, look)) in views.iter().enumerate() {
            camera.look_at(eye, eye + look);
            renderer.set_environment(&terrain, 6000, 0., eye);
            renderer.update_camera(&camera);
            let name = format!("{at:02}-{}-{}.png", ["fast", "fancy"][usize::from(fancy)], ["flat", "smooth"][usize::from(smooth)]);
            renderer.capture_image()?.save(dir.join(name))?;
        }
    }
    Ok(())
}

/// How few quads the forest's leaves could be drawn with: as they are, merged where they are
/// lit alike, and merged whatever their light, which their shader would have to look up.
#[test]
#[ignore = "counts what merging leaves could save"]
fn leaves_that_could_merge() -> Result<()> {
    let atlas = vanilla_test_atlas()?;
    let (mut terrain, _) = forest(8, true, &atlas)?;
    use crate::block::LEAVES;
    use glam::IVec3;
    for (fancy, smooth) in [(true, true), (true, false), (false, true), (false, false)] {
        terrain.lighting.smooth = smooth;
        let (mut faces, mut alike, mut any) = (0, 0, 0);
        for &(cx, cz) in terrain.chunks.keys() {
            for section in 0..crate::terrain::SECTIONS as i32 {
                let base = IVec3::new(cx * 16, section * 16, cz * 16);
                for face in &crate::mesh::FACES {
                    let axis = (0..3).find(|&i| face.normal[i] != 0).unwrap();
                    let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
                    for s in 0..16 {
                        let mut cells = [[None; 16]; 16];
                        for (a, row) in cells.iter_mut().enumerate() {
                            for (b, cell) in row.iter_mut().enumerate() {
                                let mut p = base;
                                (p[axis], p[u], p[v]) =
                                    (p[axis] + s, p[u] + a as i32, p[v] + b as i32);
                                let next = terrain.block(p + face.normal);
                                if terrain.block(p) == LEAVES
                                    && !crate::block::material::is_opaque_cube(next)
                                    && (fancy || next != LEAVES)
                                {
                                    let light = terrain
                                        .face_light_corners(p, LEAVES, face.normal, &face.corners, false);
                                    let kind = terrain.block_state(p).1 & 3;
                                    let even = light.iter().all(|corner| *corner == light[0]);
                                    // One lit unevenly merges with none.
                                    let own = if even { 0 } else { 1 + a * 16 + b };
                                    *cell = Some((kind, light[0], own));
                                    faces += 1;
                                }
                            }
                        }
                        let merge = |same: &dyn Fn((usize, usize), (usize, usize)) -> bool| {
                            let mut left = cells.map(|row| row.map(|cell| cell.is_some()));
                            let mut quads = 0;
                            for a in 0..16 {
                                for b in 0..16 {
                                    if !left[a][b] {
                                        continue;
                                    }
                                    let fits = |left: &[[bool; 16]; 16], x: usize, y: usize| {
                                        x < 16 && y < 16 && left[x][y] && same((a, b), (x, y))
                                    };
                                    let mut wide = 1;
                                    while fits(&left, a, b + wide) {
                                        wide += 1;
                                    }
                                    let mut tall = 1;
                                    while (b..b + wide).all(|y| fits(&left, a + tall, y)) {
                                        tall += 1;
                                    }
                                    for row in &mut left[a..a + tall] {
                                        row[b..b + wide].fill(false);
                                    }
                                    quads += 1;
                                }
                            }
                            quads
                        };
                        alike += merge(&|p, q| cells[p.0][p.1] == cells[q.0][q.1]);
                        any += merge(&|_, _| true);
                    }
                }
            }
        }
        println!("fancy {fancy} smooth {smooth}: {faces} faces; {alike} quads merged where alike; {any} merged whatever the light");
    }
    Ok(())
}

/// With the game's own textures every solid block is solid, so Fast's leaves do hide what is
/// against them.
#[test]
#[ignore = "requires local vanilla assets"]
fn vanilla_leaves_are_whole() -> Result<()> {
    let atlas = vanilla_test_atlas()?;
    crate::mesh::set_opaque_tiles(atlas.opaque_tiles());
    let mut terrain = crate::terrain::Terrain::empty();
    terrain.lighting.fancy = false;
    terrain.lighting.greedy = true;
    assert_eq!(crate::mesh::tiles_that_open_leaves(&atlas.opaque_tiles()), [0_usize; 0]);
    assert!(crate::mesh::leaves_are_whole(&terrain, (0, 0)));
    Ok(())
}
