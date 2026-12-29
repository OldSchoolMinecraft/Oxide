//! Sky, weather, particles and clouds in the SEUS terrain pipeline.
use super::*;
use glam::{DVec3, IVec3, Vec3};

fn half(bits: u16) -> f32 {
    let sign = if bits >> 15 == 1 { -1. } else { 1. };
    let exponent = (bits >> 10) & 31;
    let fraction = f32::from(bits & 1023);
    sign * match exponent {
        0 => fraction * 2f32.powi(-24),
        31 if fraction == 0. => f32::INFINITY,
        31 => f32::NAN,
        _ => (1. + fraction / 1024.) * 2f32.powi(i32::from(exponent) - 15),
    }
}

/// Reads level 0 of a colour attachment, bottom row first as the pack sees it.
fn read_colors(renderer: &Renderer, texture: &wgpu::Texture) -> Result<Vec<[f32; 4]>> {
    let bytes = match texture.format() {
        wgpu::TextureFormat::Rgba8Unorm => 4,
        wgpu::TextureFormat::Rgba16Float => 8,
        other => bail!("No readback for {other:?}"),
    };
    let row = texture.width() * bytes;
    let stride = row.next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
    let buffer = renderer.device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: u64::from(stride * texture.height()),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = renderer.device.create_command_encoder(&Default::default());
    encoder.copy_texture_to_buffer(
        texture.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(stride),
                rows_per_image: Some(texture.height()),
            },
        },
        wgpu::Extent3d {
            width: texture.width(),
            height: texture.height(),
            depth_or_array_layers: 1,
        },
    );
    let submission = renderer.queue.submit([encoder.finish()]);
    let (sender, receiver) = mpsc::sync_channel(1);
    buffer
        .slice(..)
        .map_async(wgpu::MapMode::Read, move |result| {
            let _ = sender.send(result);
        });
    renderer.device.poll(wgpu::PollType::Wait {
        submission_index: Some(submission),
        timeout: Some(Duration::from_secs(20)),
    })?;
    receiver.recv_timeout(Duration::from_secs(20))??;
    let mapped = buffer.slice(..).get_mapped_range()?;
    Ok(mapped
        .chunks_exact(stride as usize)
        .flat_map(|line| {
            line[..row as usize]
                .chunks_exact(bytes as usize)
                .map(|texel| -> [f32; 4] {
                    if bytes == 4 {
                        std::array::from_fn(|i| f32::from(texel[i]) / 255.)
                    } else {
                        std::array::from_fn(|i| {
                            half(u16::from_le_bytes([texel[2 * i], texel[2 * i + 1]]))
                        })
                    }
                })
                .collect::<Vec<_>>()
        })
        .collect())
}

/// The texel under image pixel `(x, y)`; attachments keep GL row order.
fn texel(renderer: &Renderer, attachment: &str, (x, y): (u32, u32)) -> Result<[f32; 4]> {
    let pipeline = renderer
        .prism_terrain
        .as_ref()
        .context("Terrain pipeline")?;
    let texture = pipeline
        .debug_attachments
        .get(attachment)
        .with_context(|| format!("No attachment {attachment}"))?;
    let row = texture.height() - 1 - y;
    Ok(read_colors(renderer, texture)?[(row * texture.width() + x) as usize])
}

fn distance(a: [f32; 4], b: [f32; 4]) -> f32 {
    (0..3).map(|i| (a[i] - b[i]).abs()).fold(0., f32::max)
}

fn changed(a: &image::RgbaImage, b: &image::RgbaImage) -> usize {
    a.pixels().zip(b.pixels()).filter(|(a, b)| a != b).count()
}

/// Loads a copy of the archive without the named root programs.
fn load_without(
    archive: &Path,
    evidence: &Path,
    label: &str,
    dropped: &[&str],
) -> Result<crate::debug_shaders::Candidate> {
    load_with(
        archive,
        evidence,
        label,
        dropped,
        r#"{"terrain_pipeline":true,"options":{"shadowMapResolution":1024}}"#,
        "",
        &[],
    )
}

/// `properties` is appended to the copy's root `shaders.properties`. Each
/// `(program, name)` in `copies` adds a root program's stages under a new name.
fn load_with(
    archive: &Path,
    evidence: &Path,
    label: &str,
    dropped: &[&str],
    settings: &str,
    properties: &str,
    copies: &[(&str, &str)],
) -> Result<crate::debug_shaders::Candidate> {
    let appends: &[(&str, &str)] = if properties.is_empty() {
        &[]
    } else {
        &[("shaders.properties", properties)]
    };
    load_fixture(archive, evidence, label, dropped, settings, appends, copies)
}

/// Loads a copy of the archive. Each `(file, text)` in `appends` adds text to
/// the end of a root file, such as a loader constant in a fragment shader.
fn load_fixture(
    archive: &Path,
    evidence: &Path,
    label: &str,
    dropped: &[&str],
    settings: &str,
    appends: &[(&str, &str)],
    copies: &[(&str, &str)],
) -> Result<crate::debug_shaders::Candidate> {
    let local = evidence.join(format!("fixture-{label}-{}.zip", std::process::id()));
    let options = local.with_extension("zip.options");
    let written = (|| -> Result<()> {
        let mut source = zip::ZipArchive::new(std::fs::File::open(archive)?)?;
        let mut target = zip::ZipWriter::new(std::fs::File::create(&local)?);
        for index in 0..source.len() {
            use std::io::{Read, Write};
            let name = source.by_index_raw(index)?.name()?.into_owned();
            let stage = name
                .strip_prefix("shaders/")
                .and_then(|name| name.rsplit_once('.'));
            let root_program = stage.is_some_and(|(program, _)| dropped.contains(&program));
            let appended = appends
                .iter()
                .find(|(file, _)| name.strip_prefix("shaders/") == Some(*file));
            if let Some((_, addition)) = appended {
                let mut text = String::new();
                source.by_index(index)?.read_to_string(&mut text)?;
                text.push_str(addition);
                target.start_file(&name, zip::write::SimpleFileOptions::default())?;
                target.write_all(text.as_bytes())?;
            } else if !root_program {
                target.raw_copy_file(source.by_index_raw(index)?)?;
            }
            for (_, copy) in copies
                .iter()
                .filter(|(program, _)| stage.is_some_and(|stage| stage.0 == *program))
            {
                let mut text = Vec::new();
                source.by_index(index)?.read_to_end(&mut text)?;
                target.start_file(
                    format!("shaders/{copy}.{}", stage.expect("matched above").1),
                    zip::write::SimpleFileOptions::default(),
                )?;
                target.write_all(&text)?;
            }
        }
        target.finish()?;
        std::fs::write(&options, settings)?;
        Ok(())
    })();
    let candidate = written.and_then(|()| crate::debug_shaders::load(&local, 0));
    let _ = std::fs::remove_file(&options);
    let _ = std::fs::remove_file(&local);
    candidate
}

fn sky_program(candidate: &crate::debug_shaders::Candidate) -> Option<&str> {
    candidate
        .terrain
        .as_ref()?
        .programs
        .iter()
        .find(|program| program.info["name"] == crate::debug_shaders::terrain_pack::SKY)
        .map(|program| program.source.as_str())
}

#[test]
#[ignore = "GPU/converter: set OXIDE_TEST_SEUS_ZIP to a local SEUS V11 archive"]
fn seus_sky_weather_and_particles() -> Result<()> {
    let archive = std::env::var_os("OXIDE_TEST_SEUS_ZIP")
        .map(PathBuf::from)
        .context("Set OXIDE_TEST_SEUS_ZIP to a local SEUS V11 archive")?;
    let evidence = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/prism-gameplay");
    std::fs::create_dir_all(&evidence)?;
    let full = load_without(&archive, &evidence, "sky", &[])?;
    let basic = load_without(&archive, &evidence, "sky-basic", &["gbuffers_skybasic"])?;
    let none = load_without(
        &archive,
        &evidence,
        "sky-none",
        &["gbuffers_skybasic", "gbuffers_basic"],
    )?;
    assert_eq!(sky_program(&full), Some("gbuffers_skybasic"));
    assert_eq!(sky_program(&basic), Some("gbuffers_basic"));
    // With no program on the hook Oxide's stand-in draws the pass.
    assert_eq!(sky_program(&none), Some("oxide_default/basic"));
    assert!(
        basic.note.ends_with("sky program: gbuffers_basic"),
        "{}",
        basic.note
    );
    assert!(!full.terrain.as_ref().unwrap().native_clouds);

    let mut terrain = crate::terrain::Terrain::empty();
    // Per-block faces, as the client meshes while the terrain pipeline runs.
    terrain.lighting.greedy = false;
    let mut chunk = crate::chunk::Chunk::new();
    let blocks = std::sync::Arc::get_mut(&mut chunk).expect("New chunk owner");
    for x in 0..16 {
        for z in 0..16 {
            blocks.set_block(IVec3::new(x, 60, z), crate::block::STONE, 0);
            for y in 61..76 {
                blocks.set_sky_light(IVec3::new(x, y, z), 15);
            }
        }
    }
    for y in 61..70 {
        for x in 6..9 {
            for z in 6..9 {
                blocks.set_block(IVec3::new(x, y, z), crate::block::STONE, 0);
            }
        }
    }
    terrain.chunks.insert((0, 0), chunk);
    let mut atlas = Atlas::load(None, true)?;
    // Opaque rain and snow sheets, so precipitation is visible without assets.
    for layer in [12, 16] {
        let sheet = &mut atlas.ui.layers[layer];
        *sheet = image::RgbaImage::from_pixel(
            sheet.width(),
            sheet.height(),
            image::Rgba([40, 60, 255, 255]),
        );
    }
    let (width, height) = (256, 192);
    let mut renderer = pollster::block_on(Renderer::new_with_backend(
        None,
        &Mesh::default(),
        &atlas,
        (width, height),
        GraphicsBackend::Vulkan,
        false,
    ))?;
    renderer.replace_chunk((0, 0), &Mesh::build_chunk(&terrain, (0, 0)));
    renderer.set_clouds(false);

    // Looking up: every pixel is sky above the horizon.
    let mut up = Camera::new(&terrain);
    up.look_at(Vec3::new(8., 80., 30.), Vec3::new(8., 95., 8.));
    // Looking down past the platform: the lower corners see nothing at all.
    let mut down = Camera::new(&terrain);
    down.look_at(Vec3::new(18., 76., 23.), Vec3::new(8., 62., 8.));
    let center = (width / 2, height / 2);
    let corner = (2, height - 3);
    renderer.set_environment(&terrain, 6000, 0., up.position);
    let fog = renderer.fog_color;
    let sky = renderer.sky_color;
    assert!(
        distance(fog, sky) > 0.1,
        "The fixture needs distinct sky and fog"
    );

    // The pack's own sky program: SEUS writes the fog colour and material 0.
    renderer.install_debug_shaders(&full)?;
    drop(full);
    renderer.update_camera(&up);
    let lit = renderer.capture_image()?;
    let albedo = texel(&renderer, "color0_sky", center)?;
    let material = texel(&renderer, "color1_sky", center)?;
    println!("SEUS sky program wrote albedo {albedo:?}, material {material:?}; fog {fog:?}");
    assert!(
        distance(albedo, fog) < 0.01,
        "gbuffers_skybasic writes gl_Fog.color"
    );
    assert!(distance(material, [0., 0., 1., 1.]) < 0.01);
    let [r, _, b, _] = lit.get_pixel(center.0, center.1).0;
    assert!(
        b > 100 && b > r + 20,
        "Noon sky should be blue, got {r} red {b} blue"
    );
    lit.save(evidence.join("seus-sky-program.png"))?;
    // Below the horizon nothing draws, so the loader clear values remain.
    renderer.update_camera(&down);
    renderer.capture_image()?;
    let cleared = texel(&renderer, "color0_sky", corner)?;
    let cleared_material = texel(&renderer, "color1_sky", corner)?;
    assert!(
        distance(cleared, fog) < 0.01,
        "colortex0 clears to the fog colour"
    );
    assert!(
        distance(cleared_material, [1.; 4]) < 0.01,
        "colortex1 clears to white"
    );
    assert!(
        distance(texel(&renderer, "color1_sky", center)?, [1.; 4]) > 0.1,
        "Terrain must draw over the cleared material buffer"
    );

    // Native particles test against the pack's opaque depth.
    let mut level = Camera::new(&terrain);
    level.look_at(Vec3::new(7.5, 62.5, 1.), Vec3::new(7.5, 62.5, 7.));
    let origin = level.precise_position();
    renderer.replace_relative_particles(&Mesh::default(), origin);
    renderer.set_environment(&terrain, 6000, 0., level.position);
    renderer.update_camera(&level);
    let empty = renderer.capture_image()?;
    let particle = |z: f32| {
        let mut mesh = Mesh::default();
        crate::object_mesh::quad(
            &mut mesh,
            [
                [-0.3, -0.3, z],
                [0.3, -0.3, z],
                [0.3, 0.3, z],
                [-0.3, 0.3, z],
            ]
            .map(Vec3::from_array),
            [[0., 1.], [1., 1.], [1., 0.], [0., 0.]],
            8.,
            0,
            [1., 0., 0.],
            1.,
        );
        mesh
    };
    renderer.replace_relative_particles(&particle(2.5), origin);
    let visible = renderer.capture_image()?;
    let particle_pixels = changed(&empty, &visible);
    visible.save(evidence.join("seus-particle.png"))?;
    assert!(
        particle_pixels > 40,
        "Particle in front of the pillar: {particle_pixels}"
    );
    renderer.replace_relative_particles(&particle(9.), origin);
    assert_eq!(
        empty,
        renderer.capture_image()?,
        "The pillar must hide a particle behind it"
    );
    renderer.replace_relative_particles(&Mesh::default(), origin);

    // Native rain. The pack uniforms stay fixed between the two captures.
    renderer.set_environment(&terrain, 6000, 1., level.position);
    renderer.update_camera(&level);
    assert!(
        renderer.rain_mesh.count > 0,
        "The fixture needs a rain mesh"
    );
    let rain = renderer.capture_image()?;
    let count = std::mem::take(&mut renderer.rain_mesh.count);
    let dry = renderer.capture_image()?;
    renderer.rain_mesh.count = count;
    let rain_pixels = changed(&rain, &dry);
    rain.save(evidence.join("seus-rain.png"))?;
    assert!(
        rain_pixels > 200,
        "Rain should cover the view: {rain_pixels}"
    );

    // SEUS sets clouds=off, so the vanilla layer stays out until a pack allows it.
    renderer.set_clouds(true);
    renderer.set_environment(&terrain, 6000, 0., up.position);
    renderer.update_camera(&up);
    assert!(
        renderer.atmosphere.clouds.count > 0,
        "The fixture needs clouds"
    );
    let cloudless = renderer.capture_image()?;
    renderer.set_clouds(false);
    assert_eq!(
        cloudless,
        renderer.capture_image()?,
        "clouds=off must hide clouds"
    );
    renderer.set_clouds(true);
    renderer.update_camera(&up);
    let pipeline = renderer.prism_terrain.as_mut().unwrap();
    std::sync::Arc::get_mut(&mut pipeline.pack)
        .expect("Sole pack owner")
        .native_clouds = true;
    let clouded = renderer.capture_image()?;
    let cloud_pixels = changed(&cloudless, &clouded);
    clouded.save(evidence.join("seus-clouds-allowed.png"))?;
    assert!(
        cloud_pixels > 200,
        "Allowed clouds should draw: {cloud_pixels}"
    );
    // `clouds=fast` and `clouds=fancy` take the place of the player's setting.
    assert!(terrain.lighting.fancy && renderer.atmosphere.fancy_clouds);
    // The pack's image moves on with every camera update, so the cloud
    // mesh is compared, not the picture: the flat layer has fewer triangles.
    let mode = |renderer: &mut Renderer, fancy| {
        let pipeline = renderer.prism_terrain.as_mut().unwrap();
        std::sync::Arc::get_mut(&mut pipeline.pack)
            .expect("Sole pack owner")
            .fancy_clouds = fancy;
        renderer.set_environment(&terrain, 6000, 0., up.position);
        renderer.update_camera(&up);
        (
            renderer.atmosphere.fancy_clouds,
            renderer.atmosphere.clouds.count,
        )
    };
    let thick = renderer.atmosphere.clouds.count;
    let (fancy, flat) = mode(&mut renderer, Some(false));
    assert!(!fancy && renderer.atmosphere.fancy && flat > 0 && flat < thick);
    renderer
        .capture_image()?
        .save(evidence.join("seus-clouds-fast.png"))?;
    assert_eq!(mode(&mut renderer, Some(true)), (true, thick));
    assert_eq!(mode(&mut renderer, None), (true, thick));
    println!("SEUS clouds: {thick} indices fancy, {flat} with clouds=fast");
    renderer.set_clouds(false);

    // Without gbuffers_skybasic the hook falls back to gbuffers_basic, which
    // keeps the vertex colour: the sky colour, fogged toward the horizon.
    renderer.install_debug_shaders(&basic)?;
    renderer.set_environment(&terrain, 6000, 0., up.position);
    renderer.update_camera(&up);
    renderer
        .capture_image()?
        .save(evidence.join("seus-sky-fallback-basic.png"))?;
    let fallback = texel(&renderer, "color0_sky", center)?;
    println!("SEUS sky fallback wrote albedo {fallback:?}; sky {sky:?}");
    assert!(
        distance(fallback, sky) < distance(fallback, fog) && distance(fallback, fog) > 0.05,
        "gbuffers_basic should write the fogged sky colour"
    );
    // gbuffers_basic routes colour 0 only, so the terrain pass owns and clears
    // the material buffer.
    assert!(
        distance(
            texel(&renderer, "color1_gbuffers_terrain", center)?,
            [1.; 4]
        ) < 0.01,
        "The material buffer keeps its clear value under the fallback sky"
    );

    // With no program on the hook the terrain pass owns and clears the buffers.
    renderer.install_debug_shaders(&none)?;
    renderer.update_camera(&up);
    renderer.capture_image()?;
    let unprogrammed = texel(&renderer, "color0_gbuffers_terrain", center)?;
    assert!(
        distance(unprogrammed, fog) < 0.01,
        "The clear colour is the sky"
    );
    println!(
        "SEUS world: {particle_pixels} particle pixels, {rain_pixels} rain pixels, {cloud_pixels} cloud pixels"
    );
    Ok(())
}

#[test]
#[ignore = "GPU/converter: set OXIDE_TEST_SEUS_ZIP to a local SEUS V11 archive"]
fn seus_entities_cast_shadows() -> Result<()> {
    use crate::entities::{Entities, Kind, Update};
    let archive = std::env::var_os("OXIDE_TEST_SEUS_ZIP")
        .map(PathBuf::from)
        .context("Set OXIDE_TEST_SEUS_ZIP to a local SEUS V11 archive")?;
    let evidence = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/prism-gameplay");
    std::fs::create_dir_all(&evidence)?;
    let candidate = load_without(&archive, &evidence, "entity-shadow", &[])?;
    assert!(candidate.terrain.as_ref().unwrap().shadow.draw_entities);

    // A lit platform with nothing else on it, so the only caster is the pig.
    let mut terrain = crate::terrain::Terrain::empty();
    // Per-block faces, as the client meshes while the terrain pipeline runs.
    terrain.lighting.greedy = false;
    let mut chunk = crate::chunk::Chunk::new();
    let blocks = std::sync::Arc::get_mut(&mut chunk).expect("New chunk owner");
    for x in 0..16 {
        for z in 0..16 {
            blocks.set_block(IVec3::new(x, 60, z), crate::block::STONE, 0);
            for y in 61..76 {
                blocks.set_sky_light(IVec3::new(x, y, z), 15);
            }
        }
    }
    terrain.chunks.insert((0, 0), chunk);
    let mut atlas = Atlas::load(None, true)?;
    let mut renderer = pollster::block_on(Renderer::new_with_backend(
        None,
        &Mesh::default(),
        &atlas,
        (256, 192),
        GraphicsBackend::Vulkan,
        false,
    ))?;
    renderer.replace_chunk((0, 0), &Mesh::build_chunk(&terrain, (0, 0)));
    let mut camera = Camera::new(&terrain);
    camera.look_at(Vec3::new(8., 72., 20.), Vec3::new(8., 61., 8.));
    let origin = camera.precise_position();
    let now = std::time::Instant::now();
    let mut entities = Entities::default();
    entities.apply(
        Update::Spawn {
            id: 1,
            kind: Kind::Mob(90),
            position: DVec3::new(8., 63., 8.),
            yaw: 0.,
            pitch: 0.,
            metadata: Default::default(),
        },
        now,
    )?;
    // The pig floats two blocks up, so its shadow lands clear of its body.
    let pig = crate::entity_mesh::build_world_view(
        &entities,
        now,
        0.,
        Some(&terrain),
        origin,
        camera.forward(),
    );
    renderer.install_debug_shaders(&candidate)?;
    drop(candidate);
    renderer.set_environment(&terrain, 4000, 0., camera.position);
    renderer.replace_relative_entities(&pig, origin);
    renderer.update_camera(&camera);

    let sunlight = |renderer: &Renderer| -> Result<Vec<[u8; 4]>> {
        let pipeline = renderer
            .prism_terrain
            .as_ref()
            .context("Terrain pipeline")?;
        let texture = pipeline.debug_sunlight.as_ref().context("Sunlight")?;
        shadow::read_32bit_texels(
            &renderer.device,
            &renderer.queue,
            renderer.device.create_command_encoder(&Default::default()),
            texture,
        )
    };
    let casting_image = renderer.capture_image()?;
    let casting = sunlight(&renderer)?;
    let set_casting = |renderer: &mut Renderer, enabled| {
        let pipeline = renderer.prism_terrain.as_mut().unwrap();
        std::sync::Arc::get_mut(&mut pipeline.pack)
            .expect("Sole pack owner")
            .shadow
            .draw_entities = enabled;
    };
    set_casting(&mut renderer, false);
    let plain_image = renderer.capture_image()?;
    let plain = sunlight(&renderer)?;
    let darker = casting
        .iter()
        .zip(&plain)
        .filter(|(with, without)| with[0] < without[0] && without[0] > 64)
        .count();
    let brighter = casting
        .iter()
        .zip(&plain)
        .filter(|(with, without)| with[0] > without[0])
        .count();
    println!("SEUS entity shadow: {darker} sunlit pixels darkened, {brighter} brightened");
    casting_image.save(evidence.join("seus-entity-shadow.png"))?;
    plain_image.save(evidence.join("seus-entity-no-shadow.png"))?;
    assert!(darker > 40, "The pig should shade the platform under it");
    assert_eq!(brighter, 0, "An added caster cannot add sunlight");

    // With no entity mesh the two settings draw the same frame.
    renderer.replace_relative_entities(&Mesh::default(), origin);
    let without_entities = renderer.capture_image()?;
    let unshaded = sunlight(&renderer)?;
    set_casting(&mut renderer, true);
    assert_eq!(without_entities, renderer.capture_image()?);

    // The first-person body: it casts, but the camera pass does not draw it.
    renderer.replace_prism_shadow_only(&pig);
    let own_shadow = renderer.capture_image()?;
    let shaded = sunlight(&renderer)?;
    let own = shaded
        .iter()
        .zip(&unshaded)
        .filter(|(with, without)| with[0] < without[0] && without[0] > 64)
        .count();
    let body_pixels = |image: &image::RgbaImage| {
        image
            .pixels()
            .filter(|p| p[0] > p[1].saturating_add(25) && p[0] > p[2].saturating_add(15))
            .count()
    };
    println!(
        "SEUS shadow-only caster: {own} sunlit pixels darkened; body pixels {} with the entity, {} shadow-only",
        body_pixels(&casting_image),
        body_pixels(&own_shadow)
    );
    own_shadow.save(evidence.join("seus-own-shadow.png"))?;
    assert!(own > 40, "A shadow-only caster should shade the platform");
    assert!(
        body_pixels(&casting_image) > 20,
        "The fixture pig should be visible"
    );
    assert_eq!(
        body_pixels(&own_shadow),
        0,
        "A shadow-only caster stays out of view"
    );

    // Entity casters read their own skin. With a fully clear skin the alpha
    // test removes the body from the shadow map as well as from the view.
    renderer.replace_prism_shadow_only(&Mesh::default());
    let skin = &mut atlas.skins[crate::assets::Skin::Pig as usize];
    for pixel in skin.pixels_mut() {
        pixel[3] = 0;
    }
    renderer.reload_assets(&atlas);
    renderer.replace_relative_entities(&pig, origin);
    renderer.update_camera(&camera);
    let clear_image = renderer.capture_image()?;
    let clear = sunlight(&renderer)?;
    let clear_shadow = clear
        .iter()
        .zip(&unshaded)
        .filter(|(with, without)| with[0] < without[0])
        .count();
    println!(
        "SEUS clear-skinned entity: {clear_shadow} texels darkened, {} body pixels",
        body_pixels(&clear_image)
    );
    assert_eq!(body_pixels(&clear_image), 0, "A clear skin draws nothing");
    assert_eq!(clear_shadow, 0, "A clear skin casts nothing");
    Ok(())
}

/// The image pixel a world point lands on, through the pack's own matrices.
fn pixel_of(renderer: &Renderer, camera: &Camera, point: Vec3) -> (u32, u32) {
    let (width, height) = (renderer.size.0 as f32, renderer.size.1 as f32);
    let far = renderer.render_distance.max(16.);
    let (view, projection) = camera.prism_matrices(width / height, crate::camera::WORLD_NEAR, far);
    let relative = point - camera.precise_position().as_vec3();
    let ndc = (projection * view).project_point3(relative);
    (
        ((ndc.x * 0.5 + 0.5) * width) as u32,
        ((0.5 - ndc.y * 0.5) * height) as u32,
    )
}

#[test]
#[ignore = "GPU/converter: set OXIDE_TEST_SEUS_ZIP to a local SEUS V11 archive"]
fn seus_render_state_culls_and_blends() -> Result<()> {
    let archive = std::env::var_os("OXIDE_TEST_SEUS_ZIP")
        .map(PathBuf::from)
        .context("Set OXIDE_TEST_SEUS_ZIP to a local SEUS V11 archive")?;
    let evidence = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/prism-gameplay");
    std::fs::create_dir_all(&evidence)?;
    let candidate = load_without(&archive, &evidence, "state", &[])?;

    // A stone wall behind one glass block and one ice block.
    let mut terrain = crate::terrain::Terrain::empty();
    // Per-block faces, as the client meshes while the terrain pipeline runs.
    terrain.lighting.greedy = false;
    let mut chunk = crate::chunk::Chunk::new();
    let blocks = std::sync::Arc::get_mut(&mut chunk).expect("New chunk owner");
    for x in 0..16 {
        for z in 0..16 {
            blocks.set_block(IVec3::new(x, 60, z), crate::block::STONE, 0);
            for y in 61..76 {
                blocks.set_sky_light(IVec3::new(x, y, z), 15);
            }
        }
    }
    for x in 3..13 {
        for y in 61..67 {
            blocks.set_block(IVec3::new(x, y, 4), crate::block::STONE, 0);
        }
    }
    terrain.chunks.insert((0, 0), chunk);

    // Glass: an opaque rim around a clear pane. Ice: one translucent colour.
    let mut atlas = Atlas::load(None, true)?;
    let tile = atlas.pixels.width() / 16;
    let rim = tile / 8;
    for x in 0..tile {
        for y in 0..tile {
            let edge = x < rim || y < rim || x >= tile - rim || y >= tile - rim;
            atlas.pixels.put_pixel(
                tile + x,
                3 * tile + y,
                image::Rgba([255, 40, 40, if edge { 255 } else { 0 }]),
            );
            atlas
                .pixels
                .put_pixel(3 * tile + x, 4 * tile + y, image::Rgba([40, 255, 40, 160]));
        }
    }
    let mut renderer = pollster::block_on(Renderer::new_with_backend(
        None,
        &Mesh::default(),
        &atlas,
        (320, 240),
        GraphicsBackend::Vulkan,
        false,
    ))?;
    renderer.replace_chunk((0, 0), &Mesh::build_chunk(&terrain, (0, 0)));
    let mut camera = Camera::new(&terrain);
    camera.look_at(Vec3::new(8., 63., 14.), Vec3::new(8., 62.5, 4.));
    renderer.set_environment(&terrain, 6000, 0., camera.position);
    renderer.install_debug_shaders(&candidate)?;
    drop(candidate);
    renderer.update_water(&camera);
    renderer.update_camera(&camera);
    // All faces below look toward +Z, so they share one directional shade.
    let wall = pixel_of(&renderer, &camera, Vec3::new(8.5, 65.5, 5.));
    let pane = pixel_of(&renderer, &camera, Vec3::new(6.5, 62.5, 9.));
    let frame = pixel_of(&renderer, &camera, Vec3::new(6.03, 62.5, 9.));
    let ice = pixel_of(&renderer, &camera, Vec3::new(10.5, 62.5, 9.));
    let albedo = |renderer: &Renderer, at| texel(renderer, "color0_sky", at);
    // The bare wall first, as the reference for what shows through.
    renderer.capture_image()?;
    let bare_pane = albedo(&renderer, pane)?;
    let bare_frame = albedo(&renderer, frame)?;
    let bare_ice = albedo(&renderer, ice)?;
    let blocks = std::sync::Arc::make_mut(terrain.chunks.get_mut(&(0, 0)).unwrap());
    blocks.set_block(IVec3::new(6, 62, 8), crate::block::GLASS, 0);
    blocks.set_block(IVec3::new(10, 62, 8), crate::block::ICE, 0);
    renderer.replace_chunk((0, 0), &Mesh::build_chunk(&terrain, (0, 0)));
    renderer.update_water(&camera);
    renderer.update_camera(&camera);
    let image = renderer.capture_image()?;
    image.save(evidence.join("seus-glass-ice.png"))?;

    let depths = |renderer: &Renderer, at: (u32, u32)| -> Result<[f32; 2]> {
        let pipeline = renderer
            .prism_terrain
            .as_ref()
            .context("Terrain pipeline")?;
        let mut values = [0.; 2];
        for (value, texture) in values.iter_mut().zip(&pipeline.debug_camera_depths) {
            let texels = shadow::read_32bit_texels(
                &renderer.device,
                &renderer.queue,
                renderer.device.create_command_encoder(&Default::default()),
                texture,
            )?;
            let row = texture.height() - 1 - at.1;
            *value = f32::from_le_bytes(texels[(row * texture.width() + at.0) as usize]);
        }
        Ok(values)
    };
    let through_pane = albedo(&renderer, pane)?;
    let glass_frame = albedo(&renderer, frame)?;
    let through_ice = albedo(&renderer, ice)?;
    let [wall_opaque, wall_scene] = depths(&renderer, wall)?;
    let [pane_opaque, pane_scene] = depths(&renderer, pane)?;
    let [frame_opaque, _] = depths(&renderer, frame)?;
    let [ice_opaque, ice_scene] = depths(&renderer, ice)?;
    println!(
        "SEUS glass: pane albedo {through_pane:?} over bare wall {bare_pane:?}, rim {glass_frame:?}; depths pane {pane_opaque} rim {frame_opaque} wall {wall_opaque}"
    );
    println!(
        "SEUS ice: albedo {through_ice:?} over bare wall {bare_ice:?}; opaque depth {ice_opaque}, scene depth {ice_scene}"
    );
    // Glass is alpha-tested terrain: clear texels are discarded, so the wall
    // shows through with its own depth, and the rim is opaque glass.
    assert!(
        distance(through_pane, bare_pane) < 0.002,
        "The clear pane must show the wall"
    );
    assert!(
        distance(glass_frame, bare_frame) > 0.2,
        "The rim must be drawn"
    );
    assert!(
        glass_frame[0] > glass_frame[1] + 0.2,
        "The rim keeps its red texel"
    );
    assert!(
        frame_opaque < pane_opaque - 1e-5,
        "The rim is nearer than the wall behind"
    );
    assert_eq!(
        pane_opaque, pane_scene,
        "Glass draws in the opaque pass only"
    );
    assert_eq!(wall_opaque, wall_scene);
    // Ice is translucent: the water program blends over the wall with
    // GL_SRC_ALPHA, GL_ONE_MINUS_SRC_ALPHA and writes nearer scene depth.
    assert!(
        ice_scene < ice_opaque - 1e-5,
        "Ice writes depth in the translucent pass"
    );
    assert!(
        (ice_opaque - wall_opaque).abs() < 2e-3,
        "The wall stays behind the ice"
    );
    // SEUS writes black at alpha 0.2. Fancy graphics primes depth with colour
    // writes off, so only the near ice face blends: one layer at 80%.
    assert!(renderer.atmosphere.fancy);
    assert!(
        distance(through_ice, bare_ice.map(|c| c * 0.8)) < 0.01,
        "One blended ice face leaves 80% of the wall albedo"
    );
    assert!((through_ice[3] - (0.2 * 0.2 + bare_ice[3] * 0.8)).abs() < 0.01);
    // Fast graphics has no depth pre-pass. Culling is off in this pass and
    // the batch draws back to front, so the far and near faces each keep 80%.
    renderer.atmosphere.fancy = false;
    renderer.capture_image()?;
    let fast_ice = albedo(&renderer, ice)?;
    let [fast_opaque, fast_scene] = depths(&renderer, ice)?;
    println!("SEUS ice under Fast graphics: albedo {fast_ice:?}");
    assert!(
        distance(fast_ice, bare_ice.map(|c| c * 0.8 * 0.8)) < 0.01,
        "Two blended ice faces leave 64% of the wall albedo"
    );
    let alpha = (0.2 * 0.2 + bare_ice[3] * 0.8) * 0.8 + 0.2 * 0.2;
    assert!(
        (fast_ice[3] - alpha).abs() < 0.01,
        "Alpha blends with the same factors: {} against {alpha}",
        fast_ice[3]
    );
    assert_eq!([fast_opaque, fast_scene], [ice_opaque, ice_scene]);
    assert!(distance(albedo(&renderer, pane)?, bare_pane) < 0.002);
    renderer.atmosphere.fancy = true;

    // Back faces are culled in the terrain pass: from inside the wall the
    // view passes through its far side to the sky.
    let mut inside = Camera::new(&terrain);
    inside.look_at(Vec3::new(8.5, 64.5, 4.5), Vec3::new(8.5, 70., -40.));
    renderer.set_environment(&terrain, 6000, 0., inside.position);
    renderer.update_camera(&inside);
    renderer
        .capture_image()?
        .save(evidence.join("seus-inside-wall.png"))?;
    let center = (renderer.size.0 / 2, renderer.size.1 / 2);
    let material = texel(&renderer, "color1_sky", center)?;
    println!("SEUS culling: material seen from inside the wall {material:?}");
    assert!(
        distance(material, [0., 0., 1., 1.]) < 0.01,
        "A culled back face must leave the sky program's material"
    );
    // From outside, the same face is drawn.
    let mut outside = Camera::new(&terrain);
    outside.look_at(Vec3::new(8.5, 64.5, 2.), Vec3::new(8.5, 64.5, 4.));
    renderer.update_camera(&outside);
    renderer.capture_image()?;
    let front = texel(&renderer, "color1_sky", center)?;
    assert!(
        distance(front, material) > 0.05,
        "The front face must be drawn: {front:?}"
    );
    Ok(())
}

/// A lit stone platform, with an optional pillar, in one chunk.
fn platform(pillar: bool) -> crate::terrain::Terrain {
    platform_at(pillar, (0, 0))
}

/// The platform fixture in the chunk `key`.
fn platform_at(pillar: bool, key: (i32, i32)) -> crate::terrain::Terrain {
    let origin = IVec3::new(key.0 * 16, 0, key.1 * 16);
    let mut terrain = crate::terrain::Terrain::empty();
    // The client meshes per-block faces while a pack's terrain pipeline is
    // active. Merged quads would interpolate the pack's per-vertex shadow warp
    // across many blocks.
    terrain.lighting.greedy = false;
    let mut chunk = crate::chunk::Chunk::new();
    let blocks = std::sync::Arc::get_mut(&mut chunk).expect("New chunk owner");
    for x in 0..16 {
        for z in 0..16 {
            blocks.set_block(origin + IVec3::new(x, 60, z), crate::block::STONE, 0);
            for y in 61..76 {
                blocks.set_sky_light(origin + IVec3::new(x, y, z), 15);
            }
        }
    }
    if pillar {
        for y in 61..70 {
            for x in 6..9 {
                for z in 6..9 {
                    blocks.set_block(origin + IVec3::new(x, y, z), crate::block::STONE, 0);
                }
            }
        }
    }
    terrain.chunks.insert(key, chunk);
    terrain
}

/// Chunk vertices are world positions. The pack must still receive them
/// relative to the camera: a model-view matrix that carries the camera's
/// translation cancels block coordinates against it in single precision, and
/// the whole world then moves by a different rounding error for every view
/// direction and camera step. The same scene 300,000 and 600,000 blocks out
/// must draw as it does at the origin, through a turn of the camera.
#[test]
#[ignore = "GPU/converter: set OXIDE_TEST_SEUS_ZIP to a local SEUS V11 archive"]
fn seus_far_from_origin_matches_origin() -> Result<()> {
    let archive = std::env::var_os("OXIDE_TEST_SEUS_ZIP")
        .map(PathBuf::from)
        .context("Set OXIDE_TEST_SEUS_ZIP to a local SEUS V11 archive")?;
    let evidence = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/prism-gameplay");
    std::fs::create_dir_all(&evidence)?;
    let candidate = load_without(&archive, &evidence, "far-origin", &[])?;
    let atlas = Atlas::load(None, true)?;
    const TURNS: usize = 6;
    // Each frame's image and its opaque camera depth.
    // And colortex6 as `composite` leaves it.
    type Frame = (image::RgbaImage, Vec<u32>, Vec<[f32; 4]>);
    let frames = |key: (i32, i32)| -> Result<Vec<Frame>> {
        let terrain = platform_at(true, key);
        let origin = DVec3::new(f64::from(key.0) * 16., 0., f64::from(key.1) * 16.);
        let mut renderer = pollster::block_on(Renderer::new_with_backend(
            None,
            &Mesh::default(),
            &atlas,
            (256, 192),
            GraphicsBackend::Vulkan,
            false,
        ))?;
        renderer.replace_chunk(key, &Mesh::build_chunk(&terrain, key));
        let mut frames = Vec::new();
        for turn in 0..TURNS {
            // The eye is on the float grid at both distances, so the two
            // cameras differ by the chunk origin alone.
            let eye = Vec3::new(8.5, 74., 10.25);
            let mut camera = Camera::new(&terrain);
            camera.look_at(eye, Vec3::new(6.5 + turn as f32 * 0.75, 61., 8.));
            camera.set_position(origin + eye.as_dvec3());
            if turn == 0 {
                renderer.set_environment(&terrain, 6000, 0., camera.position);
                // Beta takes these from the biome under the camera. Hold
                // them, so the two places differ in position alone.
                renderer.sky_color = [0.5, 0.65, 1., 1.];
                renderer.fog_color = [0.75, 0.85, 1., 1.];
                renderer.install_debug_shaders(&candidate)?;
            }
            renderer.update_camera(&camera);
            let image = renderer.capture_image()?;
            let pipeline = renderer
                .prism_terrain
                .as_ref()
                .context("Terrain pipeline")?;
            let depth = shadow::read_32bit_texels(
                &renderer.device,
                &renderer.queue,
                renderer.device.create_command_encoder(&Default::default()),
                &pipeline.debug_camera_depths[0],
            )?
            .into_iter()
            .map(u32::from_le_bytes)
            .collect();
            let history = pipeline
                .debug_attachments
                .iter()
                .filter(|(name, _)| name.starts_with("color6_"))
                .map(|(name, texture)| Ok((name.clone(), read_colors(&renderer, texture)?)))
                .collect::<Result<Vec<_>>>()?;
            if turn == 0 && key == (0, 0) {
                println!(
                    "SEUS colortex6 versions: {:?}",
                    history.iter().map(|(name, _)| name).collect::<Vec<_>>()
                );
            }
            frames.push((
                image,
                depth,
                history.into_iter().flat_map(|(_, colors)| colors).collect(),
            ));
        }
        Ok(frames)
    };
    let near = frames((0, 0))?;
    // Whole multiples of the camera range, so the pack reads the same
    // `cameraPosition`, and of the shadow interval.
    let far = frames((18_750, 37_500))?;
    // colortex6 was seen to differ between the two places while the image
    // did not. A second run at the origin tells position from run-to-run
    // inputs (the pack's clock) as the cause.
    let again = frames((0, 0))?;
    let apart = |a: &[Frame], b: &[Frame]| -> Vec<(usize, f32)> {
        a.iter()
            .zip(b)
            .map(|(a, b)| {
                let mut count = 0;
                let mut largest = 0f32;
                for (a, b) in a.2.iter().zip(&b.2) {
                    let difference = (0..4).map(|i| (a[i] - b[i]).abs()).fold(0., f32::max);
                    if difference > 0. {
                        count += 1;
                        largest = largest.max(difference);
                    }
                }
                (count, largest)
            })
            .collect()
    };
    println!(
        "SEUS colortex6 texels differing (count, largest): origin against far {:?}; origin against a second run at the origin {:?}",
        apart(&near, &far),
        apart(&near, &again)
    );
    near[0].0.save(evidence.join("seus-far-origin-near.png"))?;
    far[0].0.save(evidence.join("seus-far-origin-far.png"))?;
    let turned: Vec<_> = near
        .windows(2)
        .map(|pair| changed(&pair[0].0, &pair[1].0))
        .collect();
    assert!(
        turned.iter().all(|&pixels| pixels > 1000),
        "Each turn should move the view: {turned:?}"
    );
    // Depth is geometry alone: every texel must hold the same bits.
    let depth: Vec<_> = near
        .iter()
        .zip(&far)
        .map(|(a, b)| a.1.iter().zip(&b.1).filter(|(a, b)| a != b).count())
        .collect();
    let shaded: Vec<_> = near
        .iter()
        .zip(&far)
        .map(|(a, b)| changed(&a.0, &b.0))
        .collect();
    println!(
        "SEUS far from the origin: each turn changed {turned:?} of {} pixels; against the origin, differing depth texels {depth:?} and differing pixels {shaded:?}",
        256 * 192
    );
    assert!(
        depth.iter().all(|&texels| texels == 0),
        "Terrain far from the origin must draw where it does at the origin: {depth:?}"
    );
    assert!(
        shaded.iter().all(|&pixels| pixels == 0),
        "Terrain far from the origin must shade as at the origin: {shaded:?}"
    );
    Ok(())
}

#[test]
#[ignore = "GPU/converter: set OXIDE_TEST_SEUS_ZIP to a local SEUS V11 archive"]
fn seus_history_resets_and_resources() -> Result<()> {
    let archive = std::env::var_os("OXIDE_TEST_SEUS_ZIP")
        .map(PathBuf::from)
        .context("Set OXIDE_TEST_SEUS_ZIP to a local SEUS V11 archive")?;
    let evidence = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/prism-gameplay");
    std::fs::create_dir_all(&evidence)?;
    // SEUS's motion blur reads the previous camera, so stale history shows.
    let candidate = load_with(
        &archive,
        &evidence,
        "history",
        &[],
        r#"{"terrain_pipeline":true,"options":{"shadowMapResolution":1024,"MOTION_BLUR":true}}"#,
        "",
        &[],
    )?;
    // SEUS ships no textures. One that is declared and missing is reported
    // and the pack still loads.
    let missing = load_with(
        &archive,
        &evidence,
        "resources",
        &[],
        r#"{"terrain_pipeline":true}"#,
        "\ntexture.composite.colortex7=textures/lut.png\n",
        &[],
    );
    let missing = missing?;
    let notes = &missing
        .terrain
        .as_ref()
        .context("No terrain pipeline")?
        .notes;
    println!("SEUS with a declared custom texture: {notes:?}");
    assert!(
        notes.iter().any(|note| note.contains("textures/lut.png")),
        "{notes:?}"
    );

    let terrain = platform(true);
    let atlas = Atlas::load(None, true)?;
    let size = (256, 192);
    let mut renderer = pollster::block_on(Renderer::new_with_backend(
        None,
        &Mesh::default(),
        &atlas,
        size,
        GraphicsBackend::Vulkan,
        false,
    ))?;
    let chunk = Mesh::build_chunk(&terrain, (0, 0));
    renderer.replace_chunk((0, 0), &chunk);
    let pose = |x: f32| {
        let mut camera = Camera::new(&terrain);
        camera.look_at(Vec3::new(x, 74., 10.), Vec3::new(x, 61., 8.));
        camera
    };
    let (near, here, far) = (pose(8.), pose(8.6), pose(108.6));
    renderer.set_environment(&terrain, 6000, 0., here.position);
    let native = renderer.capture_image()?;
    renderer.install_debug_shaders(&candidate)?;

    // Standing still: the previous camera equals this one, so nothing blurs.
    renderer.update_camera(&here);
    renderer.update_camera(&here);
    let still = renderer.capture_image()?;
    renderer.update_camera(&here);
    assert_eq!(
        still,
        renderer.capture_image()?,
        "A still camera must be stable"
    );
    assert_ne!(still, native);
    still.save(evidence.join("seus-history-still.png"))?;

    // A real step leaves history, and motion blur smears the frame.
    renderer.update_camera(&near);
    renderer.update_camera(&here);
    let moved = renderer.capture_image()?;
    let blurred = changed(&still, &moved);
    moved.save(evidence.join("seus-history-moved.png"))?;
    assert!(
        blurred > 500,
        "A step should blur the frame: {blurred} pixels"
    );

    // A teleport past 64 blocks drops history.
    renderer.update_camera(&far);
    renderer.update_camera(&here);
    assert_eq!(
        still,
        renderer.capture_image()?,
        "A teleport must reset history"
    );

    // A resize rebuilds the targets and drops history.
    renderer.update_camera(&near);
    renderer.resize(size.0, size.1);
    renderer.update_camera(&here);
    assert_eq!(
        still,
        renderer.capture_image()?,
        "A resize must reset history"
    );

    // Leaving and re-entering the dimension drops history.
    renderer.update_camera(&near);
    renderer.set_debug_dimension(-1);
    renderer.update_camera(&near);
    renderer.set_debug_dimension(0);
    renderer.update_camera(&here);
    assert_eq!(
        still,
        renderer.capture_image()?,
        "A dimension change must reset history"
    );

    // Reloading the pack drops history.
    renderer.update_camera(&near);
    renderer.install_debug_shaders(&candidate)?;
    renderer.update_camera(&here);
    assert_eq!(
        still,
        renderer.capture_image()?,
        "A pack reload must reset history"
    );

    // Leaving the world drops history.
    renderer.update_camera(&near);
    renderer.clear_world();
    renderer.replace_chunk((0, 0), &chunk);
    renderer.set_environment(&terrain, 6000, 0., here.position);
    renderer.update_camera(&here);
    assert_eq!(
        still,
        renderer.capture_image()?,
        "A new world must reset history"
    );
    println!(
        "SEUS history: a 0.6 block step blurred {blurred} pixels; five resets matched the still frame"
    );
    Ok(())
}

#[test]
#[ignore = "GPU/converter: set OXIDE_TEST_SEUS_ZIP to a local SEUS V11 archive"]
fn seus_shadow_sampling_on_open_ground() -> Result<()> {
    let archive = std::env::var_os("OXIDE_TEST_SEUS_ZIP")
        .map(PathBuf::from)
        .context("Set OXIDE_TEST_SEUS_ZIP to a local SEUS V11 archive")?;
    let evidence = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/prism-gameplay");
    std::fs::create_dir_all(&evidence)?;
    // The pack's default shadow resolution, not the fixtures' smaller map.
    let candidate = load_with(
        &archive,
        &evidence,
        "acne",
        &[],
        r#"{"terrain_pipeline":true}"#,
        "",
        &[],
    )?;
    let terrain = platform(false);
    let atlas = Atlas::load(None, true)?;
    let mut renderer = pollster::block_on(Renderer::new_with_backend(
        None,
        &Mesh::default(),
        &atlas,
        (256, 192),
        GraphicsBackend::Vulkan,
        false,
    ))?;
    renderer.replace_chunk((0, 0), &Mesh::build_chunk(&terrain, (0, 0)));
    let mut camera = Camera::new(&terrain);
    camera.look_at(Vec3::new(8., 70., 16.), Vec3::new(8., 61., 8.));
    renderer.install_debug_shaders(&candidate)?;
    drop(candidate);
    // Open ground has no caster, so any unlit texel is self-shadowing.
    let mut failures = 0;
    for time in [2000, 4000, 6000, 8500, 10000] {
        renderer.set_environment(&terrain, time, 0., camera.position);
        renderer.update_camera(&camera);
        let image = renderer.capture_image()?;
        let pipeline = renderer
            .prism_terrain
            .as_ref()
            .context("Terrain pipeline")?;
        let sunlight = shadow::read_32bit_texels(
            &renderer.device,
            &renderer.queue,
            renderer.device.create_command_encoder(&Default::default()),
            pipeline.debug_sunlight.as_ref().context("Sunlight")?,
        )?;
        let material = read_colors(&renderer, &pipeline.debug_attachments["color1_sky"])?;
        // Ground texels carry a material written by the terrain program.
        let ground: Vec<u8> = sunlight
            .iter()
            .zip(&material)
            .filter(|(_, material)| distance(**material, [1.; 4]) > 0.05 && material[0] > 0.)
            .map(|(light, _)| light[0])
            .collect();
        let lit = ground.iter().filter(|&&light| light >= 250).count();
        let dark = ground.iter().filter(|&&light| light < 224).count();
        println!(
            "SEUS open ground at {time}: {} ground texels, {lit} fully sunlit, {dark} below 88%, darkest {}",
            ground.len(),
            ground.iter().min().copied().unwrap_or_default()
        );
        image.save(evidence.join(format!("seus-open-ground-{time}.png")))?;
        assert!(ground.len() > 5000, "The platform should fill the view");
        // SEUS's own depth bias decides this. At the loaders' depth range a
        // low sun leaves a few percent of texels a little short of full
        // (the darkest measured is 236 of 255). None may fall below 88%.
        failures += usize::from(dark != 0 || lit * 100 < ground.len() * 95);
    }
    assert_eq!(failures, 0, "Unobstructed ground must not shadow itself");
    Ok(())
}

/// Frame cost and memory on a singleplayer world from the client's own Beta
/// generator, seen from the spawn point. This measures; its only assertions
/// are that the frames ran.
#[test]
#[ignore = "GPU/converter: set OXIDE_TEST_SEUS_ZIP to a local SEUS V11 archive"]
fn seus_frame_cost_on_singleplayer_world() -> Result<()> {
    use std::time::Instant;
    let archive = std::env::var_os("OXIDE_TEST_SEUS_ZIP")
        .map(PathBuf::from)
        .context("Set OXIDE_TEST_SEUS_ZIP to a local SEUS V11 archive")?;
    let evidence = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/prism-gameplay");
    std::fs::create_dir_all(&evidence)?;
    // The pack's defaults: 2048 shadow map, every composite enabled.
    let candidate = load_with(
        &archive,
        &evidence,
        "cost",
        &[],
        r#"{"terrain_pipeline":true}"#,
        "",
        &[],
    )?;
    let save = evidence.join(format!("world-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&save);
    let world = crate::local_world::LocalWorld::open(
        &save,
        "Cost",
        "173",
        0,
        &std::sync::atomic::AtomicBool::new(false),
    );
    let _ = std::fs::remove_dir_all(&save);
    let mut world = world?;
    let feet = world.player.feet.as_vec3();
    let terrain = &mut world.terrain;
    // The client meshes per-block faces while the terrain pipeline is active.
    terrain.lighting.greedy = false;
    let terrain = &world.terrain;
    let atlas = Atlas::load(None, true)?;
    let size = (1280, 720);
    let mut renderer = pollster::block_on(Renderer::new_with_backend(
        None,
        &Mesh::default(),
        &atlas,
        size,
        GraphicsBackend::Vulkan,
        false,
    ))?;
    let mut triangles = 0;
    for &key in terrain.chunks.keys() {
        let mesh = Mesh::build_chunk(terrain, key);
        triangles += mesh.indices.len() / 3;
        renderer.replace_chunk(key, &mesh);
    }
    let mut camera = Camera::new(terrain);
    let eye = feet + Vec3::Y * 1.62;
    camera.look_at(eye, eye + Vec3::new(1., -0.15, 0.4));
    renderer.set_environment(terrain, 6000, 0., camera.position);
    renderer.update_water(&camera);
    renderer.update_camera(&camera);
    let target = renderer.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("SEUS frame cost target"),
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
    });
    let view = target.create_view(&Default::default());
    // Median CPU encode time and wall time to GPU completion, in milliseconds.
    let measure = |renderer: &Renderer| -> Result<(f64, f64)> {
        let mut encode = Vec::new();
        let mut total = Vec::new();
        for frame in 0..40 {
            let start = Instant::now();
            let mut encoder = renderer.device.create_command_encoder(&Default::default());
            renderer.encode(&mut encoder, &view);
            let commands = encoder.finish();
            let encoded = start.elapsed().as_secs_f64() * 1000.;
            let done = renderer.queue.submit([commands]);
            renderer.device.poll(wgpu::PollType::Wait {
                submission_index: Some(done),
                timeout: Some(Duration::from_secs(30)),
            })?;
            if frame >= 8 {
                encode.push(encoded);
                total.push(start.elapsed().as_secs_f64() * 1000.);
            }
        }
        encode.sort_unstable_by(f64::total_cmp);
        total.sort_unstable_by(f64::total_cmp);
        Ok((encode[encode.len() / 2], total[total.len() / 2]))
    };
    let (native_encode, native_total) = measure(&renderer)?;
    renderer.capture_image()?;
    renderer.install_debug_shaders(&candidate)?;
    drop(candidate);
    renderer.update_camera(&camera);
    let update_start = Instant::now();
    for _ in 0..32 {
        renderer.update_camera(&camera);
    }
    let update = update_start.elapsed().as_secs_f64() * 1000. / 32.;
    // At midnight the star list is rebuilt on the CPU on every update.
    renderer.set_environment(terrain, 18000, 0., camera.position);
    renderer.update_camera(&camera);
    let night_start = Instant::now();
    for _ in 0..32 {
        renderer.update_camera(&camera);
    }
    let night = night_start.elapsed().as_secs_f64() * 1000. / 32.;
    let (_, stars) = renderer.prism_terrain.as_ref().unwrap().sky_counts();
    println!(
        "SEUS cost: camera and uniform update at midnight {night:.3} ms with {stars} star vertices, against {update:.3} ms at noon"
    );
    assert!(stars > 0, "Stars are out at midnight");
    renderer.set_environment(terrain, 6000, 0., camera.position);
    renderer.update_camera(&camera);
    let (pack_encode, pack_total) = measure(&renderer)?;
    println!(
        "SEUS cost at {}x{}, {} chunks, {triangles} terrain triangles, {} visible sections, render distance {}",
        size.0,
        size.1,
        terrain.chunks.len(),
        renderer.stats.visible_chunks,
        renderer.render_distance
    );
    println!(
        "SEUS cost: native frame {native_total:.2} ms (CPU encode {native_encode:.3} ms); pack frame {pack_total:.2} ms (CPU encode {pack_encode:.3} ms, camera and uniform update {update:.3} ms)"
    );
    // Encoding the first n passes gives each pass's cost as a difference.
    let names: Vec<String> = renderer
        .prism_terrain
        .as_ref()
        .context("Terrain pipeline")?
        .pass_names()
        .into_iter()
        .map(str::to_owned)
        .collect();
    let mut previous = 0.;
    for (index, name) in names.iter().enumerate() {
        renderer.prism_terrain.as_mut().unwrap().debug_pass_limit = Some(index + 1);
        let (_, cumulative) = measure(&renderer)?;
        println!(
            "SEUS cost: through {name:<18} {cumulative:>7.2} ms (+{:.2})",
            cumulative - previous
        );
        previous = cumulative;
    }
    let pipeline = renderer.prism_terrain.as_mut().unwrap();
    pipeline.debug_pass_limit = None;
    // The same passes by GPU timestamps, where the adapter has them: the
    // median of nine frames. The first write is before a pass begins and the
    // next before the following one, so a pass's time includes the copies
    // after it.
    if pipeline.time_passes(&renderer.device) {
        // Dry, then with rain falling across the view. No entities or
        // particles are in this world.
        for rain in [0., 1.] {
            renderer.set_environment(terrain, 6000, rain, camera.position);
            renderer.update_camera(&camera);
            let mut frames = Vec::new();
            for _ in 0..9 {
                renderer.capture_image()?;
                frames.push(
                    renderer
                        .prism_terrain
                        .as_ref()
                        .unwrap()
                        .pass_times(&renderer.device, &renderer.queue)?,
                );
            }
            let mut sum = 0.;
            for (index, (name, _)) in frames[0].iter().enumerate() {
                let mut times: Vec<f64> = frames.iter().map(|frame| frame[index].1).collect();
                times.sort_unstable_by(f64::total_cmp);
                sum += times[4];
                println!(
                    "SEUS GPU time, rain {rain}: {name:<18} {:>7.3} ms",
                    times[4]
                );
            }
            println!("SEUS GPU time, rain {rain}: all passes         {sum:>7.3} ms");
            assert!(sum > 0.);
        }
        renderer.set_environment(terrain, 6000, 0., camera.position);
        renderer.update_camera(&camera);
    } else {
        println!("SEUS GPU time: this adapter has no timestamp queries between passes");
    }
    let pipeline = renderer.prism_terrain.as_mut().unwrap();
    let attachments = pipeline.debug_attachment_bytes;
    let full = renderer.prism_chunk_mesh_bytes();
    println!(
        "SEUS memory: {:.1} MiB of pack attachments, {:.1} MiB of full-vertex chunk meshes for the pack",
        attachments as f64 / 1048576.,
        full as f64 / 1048576.
    );
    renderer
        .capture_image()?
        .save(evidence.join("seus-singleplayer-world.png"))?;
    assert!(pack_total > 0. && native_total > 0. && !names.is_empty());
    Ok(())
}

fn entity_program(candidate: &crate::debug_shaders::Candidate) -> Option<&str> {
    candidate
        .terrain
        .as_ref()?
        .programs
        .iter()
        .find(|program| program.info["name"] == crate::debug_shaders::terrain_pack::ENTITIES)
        .map(|program| program.source.as_str())
}

#[test]
#[ignore = "GPU/converter: set OXIDE_TEST_SEUS_ZIP to a local SEUS V11 archive"]
fn seus_entities_use_pack_program() -> Result<()> {
    use crate::entities::{Entities, Kind, Update};
    let archive = std::env::var_os("OXIDE_TEST_SEUS_ZIP")
        .map(PathBuf::from)
        .context("Set OXIDE_TEST_SEUS_ZIP to a local SEUS V11 archive")?;
    let evidence = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/prism-gameplay");
    std::fs::create_dir_all(&evidence)?;
    let full = load_without(&archive, &evidence, "entities", &[])?;
    let fallback = load_without(&archive, &evidence, "entities-lit", &["gbuffers_entities"])?;
    assert_eq!(entity_program(&full), Some("gbuffers_entities"));
    assert_eq!(entity_program(&fallback), Some("gbuffers_textured_lit"));
    // Oxide draws block entities as terrain, which is right only while the
    // pack's block-entity hook falls back to its terrain program. A pack
    // with its own still loads, and says so.
    let own_block = load_with(
        &archive,
        &evidence,
        "entities-block",
        &[],
        r#"{"terrain_pipeline":true}"#,
        "",
        &[("gbuffers_terrain", "gbuffers_block")],
    );
    let own_block = own_block?;
    let notes = &own_block
        .terrain
        .as_ref()
        .context("No terrain pipeline")?
        .notes;
    assert!(
        notes.iter().any(|note| note.contains("gbuffers_block")),
        "{notes:?}"
    );

    let terrain = platform(false);
    let mut atlas = Atlas::load(None, true)?;
    // Every texel distinct and opaque, so a wrong UV or layer shows.
    for (skin, seed) in [
        (crate::assets::Skin::Pig, 3u32),
        (crate::assets::Skin::Cow, 101),
    ] {
        let image = &mut atlas.skins[skin as usize];
        for (x, y, pixel) in image.enumerate_pixels_mut() {
            let hash = (x * 37 + y * 91 + seed).wrapping_mul(2_654_435_761);
            *pixel = image::Rgba([
                64 + (hash >> 8) as u8 % 192,
                64 + (hash >> 16) as u8 % 192,
                64 + (hash >> 24) as u8 % 192,
                255,
            ]);
        }
    }
    // The item sheet and the atlas get the same treatment.
    for (x, y, pixel) in atlas.ui.layers[2].enumerate_pixels_mut() {
        let hash = (x * 53 + y * 29 + 7).wrapping_mul(2_654_435_761);
        *pixel = image::Rgba([
            (hash >> 8) as u8 | 64,
            (hash >> 16) as u8 | 64,
            (hash >> 24) as u8 | 64,
            255,
        ]);
    }
    let mut renderer = pollster::block_on(Renderer::new_with_backend(
        None,
        &Mesh::default(),
        &atlas,
        (320, 240),
        GraphicsBackend::Vulkan,
        false,
    ))?;
    renderer.replace_chunk((0, 0), &Mesh::build_chunk(&terrain, (0, 0)));
    let mut camera = Camera::new(&terrain);
    camera.look_at(Vec3::new(8., 63.5, 12.5), Vec3::new(8., 61.6, 8.));
    let origin = camera.precise_position();
    let now = std::time::Instant::now();
    let mut entities = Entities::default();
    for (id, kind, x) in [(1, 90, 7.), (2, 92, 9.2)] {
        entities.apply(
            Update::Spawn {
                id,
                kind: Kind::Mob(kind),
                position: DVec3::new(x, 61., 8.),
                yaw: 40.,
                pitch: 0.,
                metadata: Default::default(),
            },
            now,
        )?;
    }
    let mobs = crate::entity_mesh::build_world_view(
        &entities,
        now,
        0.,
        Some(&terrain),
        origin,
        camera.forward(),
    );
    renderer.set_environment(&terrain, 6000, 0., camera.position);
    let albedo = |renderer: &Renderer| -> Result<Vec<[f32; 4]>> {
        renderer.capture_image()?;
        let pipeline = renderer
            .prism_terrain
            .as_ref()
            .context("Terrain pipeline")?;
        read_colors(renderer, &pipeline.debug_attachments["color0_sky"])
    };
    // Texels the entities changed, and how many of them two frames agree on.
    let compare = |empty: &[[f32; 4]], a: &[[f32; 4]], b: &[[f32; 4]]| {
        let mut covered = 0;
        let mut equal = 0;
        for ((empty, a), b) in empty.iter().zip(a).zip(b) {
            if distance(*empty, *a) > 0.004 || distance(*empty, *b) > 0.004 {
                covered += 1;
                equal += usize::from(distance(*a, *b) < 0.01);
            }
        }
        (covered, equal)
    };

    for (label, candidate, program) in [
        ("entities", &full, "gbuffers_entities"),
        ("textured-lit", &fallback, "gbuffers_textured_lit"),
    ] {
        renderer.install_debug_shaders(candidate)?;
        renderer.replace_relative_entities(&Mesh::default(), origin);
        renderer.update_camera(&camera);
        let empty = albedo(&renderer)?;
        renderer.replace_relative_entities(&mobs, origin);
        let batches = renderer
            .prism_entity_batches
            .as_ref()
            .context("The entity mesh should be sorted for the pack program")?;
        println!(
            "SEUS {program}: {} sheets {:?}, {} native indices of {}",
            batches.draws.len(),
            batches.draws.iter().map(|draw| draw.0).collect::<Vec<_>>(),
            batches.native.len(),
            mobs.indices.len()
        );
        assert!(
            batches.draws.len() >= 2,
            "A pig and a cow use two skin layers"
        );
        assert!(
            batches.native.is_empty(),
            "Plain mobs need no native triangles"
        );
        let pack_image = renderer.capture_image()?;
        let pack = albedo(&renderer)?;
        pack_image.save(evidence.join(format!("seus-{label}-program.png")))?;
        // The same mesh through Oxide's native entity writer.
        let batches = renderer.prism_entity_batches.take();
        let native = albedo(&renderer)?;
        renderer.prism_entity_batches = batches;
        let (covered, equal) = compare(&empty, &pack, &native);
        println!(
            "SEUS {program}: {covered} entity texels, {equal} with the native writer's albedo"
        );
        assert!(covered > 1500, "The mobs should cover the view: {covered}");
        assert!(
            equal * 1000 >= covered * 995,
            "The pack program must read the texels the native shader reads"
        );
    }

    // Other entity kinds read other images: a player skin, the item sheet,
    // atlas tiles for a dropped block, and the painting sheet.
    renderer.install_debug_shaders(&full)?;
    let mut others = Entities::default();
    for (id, kind, x) in [
        (1, Kind::Player("Fixture".into()), 6.5),
        (
            2,
            Kind::Item {
                id: 280,
                damage: 0,
                count: 1,
            },
            7.8,
        ),
        (
            3,
            Kind::Item {
                id: 1,
                damage: 0,
                count: 1,
            },
            8.8,
        ),
        (
            4,
            Kind::Painting {
                title: "Kebab".into(),
                direction: 0,
                width: 16,
                height: 16,
            },
            10.,
        ),
    ] {
        others.apply(
            Update::Spawn {
                id,
                kind,
                position: DVec3::new(x, 61.5, 8.),
                yaw: 0.,
                pitch: 0.,
                metadata: Default::default(),
            },
            now,
        )?;
    }
    let others = crate::entity_mesh::build_world_view(
        &others,
        now,
        0.,
        Some(&terrain),
        origin,
        camera.forward(),
    );
    renderer.replace_relative_entities(&Mesh::default(), origin);
    renderer.update_camera(&camera);
    let empty = albedo(&renderer)?;
    renderer.replace_relative_entities(&others, origin);
    let batches = renderer.prism_entity_batches.as_ref().context("Sorted")?;
    let sheets: Vec<_> = batches.draws.iter().map(|draw| draw.0).collect();
    let native_indices = batches.native.len();
    renderer
        .capture_image()?
        .save(evidence.join("seus-entities-other-kinds.png"))?;
    let pack = albedo(&renderer)?;
    let batches = renderer.prism_entity_batches.take();
    let native = albedo(&renderer)?;
    renderer.prism_entity_batches = batches;
    let (covered, equal) = compare(&empty, &pack, &native);
    println!(
        "SEUS other entity kinds: sheets {sheets:?}, {native_indices} native indices of {}; {covered} texels, {equal} with the native writer's albedo",
        others.indices.len()
    );
    assert!(
        covered > 500,
        "The other entities should be in view: {covered}"
    );
    assert!(
        equal * 1000 >= covered * 995,
        "Each kind must read the texels the native shader reads"
    );

    Ok(())
}

/// Hurt mobs, a flashing creeper and flashing TNT draw through the pack's
/// entity program with their overlay as `entityColor`, and the flames on a
/// burning entity through it with the atlas bound.
#[test]
#[ignore = "GPU/converter: set OXIDE_TEST_SEUS_ZIP to a local SEUS V11 archive"]
fn seus_entity_overlays_and_fire() -> Result<()> {
    use super::super::prism_entities::Sheet;
    use crate::entities::{Entities, Kind, Update};
    let archive = std::env::var_os("OXIDE_TEST_SEUS_ZIP")
        .map(PathBuf::from)
        .context("Set OXIDE_TEST_SEUS_ZIP to a local SEUS V11 archive")?;
    let evidence = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/prism-gameplay");
    std::fs::create_dir_all(&evidence)?;
    let full = load_without(&archive, &evidence, "overlays", &[])?;
    // SEUS's gbuffers_textured_lit never reads entityColor.
    let plain_program = load_without(&archive, &evidence, "overlays-lit", &["gbuffers_entities"])?;
    assert_eq!(entity_program(&full), Some("gbuffers_entities"));
    assert_eq!(
        entity_program(&plain_program),
        Some("gbuffers_textured_lit")
    );

    let terrain = platform(false);
    let mut atlas = Atlas::load(None, true)?;
    let image = &mut atlas.skins[crate::assets::Skin::Pig as usize];
    for (x, y, pixel) in image.enumerate_pixels_mut() {
        let hash = (x * 37 + y * 91 + 3).wrapping_mul(2_654_435_761);
        *pixel = image::Rgba([
            64 + (hash >> 8) as u8 % 128,
            64 + (hash >> 16) as u8 % 128,
            64 + (hash >> 24) as u8 % 128,
            255,
        ]);
    }
    // The two fire sheets, with clear texels the alpha test must cut.
    let tile = atlas.pixels.width() / 16;
    for sheet in [31, 47] {
        for y in 0..tile {
            for x in 0..tile {
                let hash = (x * 53 + y * 29 + sheet).wrapping_mul(2_654_435_761);
                let alpha = if (x / 2 + y / 2) % 3 == 0 { 0 } else { 255 };
                atlas.pixels.put_pixel(
                    sheet % 16 * tile + x,
                    sheet / 16 * tile + y,
                    image::Rgba([
                        (hash >> 8) as u8 | 64,
                        (hash >> 16) as u8 | 64,
                        (hash >> 24) as u8 | 64,
                        alpha,
                    ]),
                );
            }
        }
    }
    let mut renderer = pollster::block_on(Renderer::new_with_backend(
        None,
        &Mesh::default(),
        &atlas,
        (320, 240),
        GraphicsBackend::Vulkan,
        false,
    ))?;
    renderer.replace_chunk((0, 0), &Mesh::build_chunk(&terrain, (0, 0)));
    let mut camera = Camera::new(&terrain);
    camera.look_at(Vec3::new(8., 63.5, 12.5), Vec3::new(8., 61.6, 8.));
    let origin = camera.precise_position();
    let now = std::time::Instant::now();
    let pig = |burning: bool| -> Result<Mesh> {
        let mut entities = Entities::default();
        entities.apply(
            Update::Spawn {
                id: 1,
                kind: Kind::Mob(90),
                position: DVec3::new(8., 61., 8.),
                yaw: 40.,
                pitch: 0.,
                metadata: [(0, u8::from(burning))].into(),
            },
            now,
        )?;
        Ok(crate::entity_mesh::build_world_view(
            &entities,
            now,
            0.,
            Some(&terrain),
            origin,
            camera.forward(),
        ))
    };
    let plain = pig(false)?;
    assert!(plain.vertices.iter().all(|vertex| vertex.mode == 3.));
    let flagged = |flags: &dyn Fn(usize) -> f32| {
        let mut mesh = plain.clone();
        for (index, vertex) in mesh.vertices.iter_mut().enumerate() {
            // The builder adds four vertices to a face.
            vertex.mode += flags(index / 4);
        }
        mesh
    };
    renderer.set_environment(&terrain, 6000, 0., camera.position);
    let albedo = |renderer: &Renderer| -> Result<Vec<[f32; 4]>> {
        renderer.capture_image()?;
        let pipeline = renderer
            .prism_terrain
            .as_ref()
            .context("Terrain pipeline")?;
        read_colors(renderer, &pipeline.debug_attachments["color0_sky"])
    };
    // The mesh through the pack program, and through Oxide's native entity
    // writer, which mixes the overlays in itself.
    let both = |renderer: &mut Renderer, mesh: &Mesh| -> Result<[Vec<[f32; 4]>; 2]> {
        renderer.replace_relative_entities(mesh, origin);
        renderer.update_camera(&camera);
        let pack = albedo(renderer)?;
        let batches = renderer.prism_entity_batches.take();
        let native = albedo(renderer)?;
        renderer.prism_entity_batches = batches;
        Ok([pack, native])
    };
    let overlays = |renderer: &Renderer| -> Result<(Vec<[u8; 4]>, usize)> {
        let batches = renderer.prism_entity_batches.as_ref().context("Sorted")?;
        let mut overlays: Vec<_> = batches.draws.iter().map(|draw| draw.1).collect();
        overlays.sort();
        overlays.dedup();
        Ok((overlays, batches.native.len()))
    };
    // Texels the entity covers, and how many of them two frames agree on.
    let agree = |empty: &[[f32; 4]], a: &[[f32; 4]], b: &[[f32; 4]]| {
        let mut covered = 0;
        let mut equal = 0;
        for ((empty, a), b) in empty.iter().zip(a).zip(b) {
            if distance(*empty, *a) > 0.004 || distance(*empty, *b) > 0.004 {
                covered += 1;
                equal += usize::from(distance(*a, *b) < 0.01);
            }
        }
        (covered, equal)
    };

    renderer.install_debug_shaders(&full)?;
    renderer.replace_relative_entities(&Mesh::default(), origin);
    renderer.update_camera(&camera);
    let empty = albedo(&renderer)?;
    let [unhurt, _] = both(&mut renderer, &plain)?;

    // Hurt, flashing, and both: one overlay each, nothing left native, and
    // the albedo Oxide's own shader gives.
    let hurt = flagged(&|_| 64.);
    for (label, mesh, expected) in [
        ("hurt", hurt.clone(), [255, 0, 0, 102]),
        ("flash", flagged(&|_| 1024. * 51.), [255, 255, 255, 51]),
        (
            "hurt-flash",
            flagged(&|_| 64. + 1024. * 51.),
            [255, 98, 98, 133],
        ),
    ] {
        let [pack, native] = both(&mut renderer, &mesh)?;
        let (found, native_indices) = overlays(&renderer)?;
        let (covered, equal) = agree(&empty, &pack, &native);
        let (_, unchanged) = agree(&empty, &pack, &unhurt);
        println!(
            "SEUS {label}: overlays {found:?}, {native_indices} native indices; {covered} texels, {equal} with the native writer's albedo, {unchanged} as without the overlay"
        );
        assert_eq!(found, [expected]);
        assert_eq!(native_indices, 0);
        assert!(covered > 800, "The pig should cover the view: {covered}");
        assert!(
            equal * 1000 >= covered * 995,
            "The pack program must mix the overlay as the native shader does"
        );
        assert!(unchanged * 10 < covered, "The overlay must show");
        renderer
            .capture_image()?
            .save(evidence.join(format!("seus-entity-{label}.png")))?;
    }

    // The overlay's uniform block is written whichever comes first, the
    // camera or the mesh.
    let [first, _] = both(&mut renderer, &hurt)?;
    renderer.replace_relative_entities(&Mesh::default(), origin);
    renderer.update_camera(&camera);
    renderer.replace_relative_entities(&hurt, origin);
    let second = albedo(&renderer)?;
    assert!(
        first
            .iter()
            .zip(&second)
            .all(|(a, b)| distance(*a, *b) < 1e-4),
        "Uploading after the camera update must give the same frame"
    );

    // More overlays than the program has uniform blocks for: sixteen go
    // through the pack program, the rest stay native, and the frame is still
    // the native writer's.
    let many = flagged(&|face| 1024. * (1 + face % 20) as f32);
    let [pack, native] = both(&mut renderer, &many)?;
    let (found, native_indices) = overlays(&renderer)?;
    let (covered, equal) = agree(&empty, &pack, &native);
    println!(
        "SEUS twenty overlays: {} through the pack program, {native_indices} native indices of {}; {covered} texels, {equal} with the native writer's albedo",
        found.len(),
        many.indices.len()
    );
    assert_eq!(found.len(), 16);
    assert!(native_indices > 0 && native_indices < many.indices.len());
    assert!(equal * 1000 >= covered * 995);

    // Flashing TNT: the block's albedo moved toward white by the flash.
    let cube = |flash: Option<f32>| {
        let mut mesh = Mesh::default();
        let center = (DVec3::new(8., 61.5, 8.) - origin).as_vec3();
        crate::object_mesh::block_cube(&mut mesh, 46, 0, glam::Mat4::from_translation(center), 1.);
        if let Some(flash) = flash {
            for vertex in &mut mesh.vertices {
                vertex.mode = 38.;
                vertex.tint = [flash; 3];
            }
        }
        mesh
    };
    let [block, _] = both(&mut renderer, &cube(None))?;
    let [flashing, _] = both(&mut renderer, &cube(Some(128. / 255.)))?;
    let (found, native_indices) = overlays(&renderer)?;
    assert_eq!(
        (found.as_slice(), native_indices),
        (&[[255, 255, 255, 128]][..], 0)
    );
    let mut covered = 0;
    let mut mixed = 0;
    for ((empty, block), flashing) in empty.iter().zip(&block).zip(&flashing) {
        if distance(*empty, *block) > 0.004 {
            covered += 1;
            let expected = [0, 1, 2].map(|channel| block[channel] * (127. / 255.) + 128. / 255.);
            mixed += usize::from(
                (0..3).all(|channel| (flashing[channel] - expected[channel]).abs() < 0.01),
            );
        }
    }
    println!(
        "SEUS flashing TNT: {covered} texels, {mixed} hold the block mixed 128/255 toward white"
    );
    assert!(covered > 400, "The block should be in view: {covered}");
    assert!(mixed * 1000 >= covered * 995);

    // Without entityColor in the program the overlay is dropped, as under
    // the loaders: the hurt pig is the plain pig.
    renderer.install_debug_shaders(&plain_program)?;
    let [unhurt, _] = both(&mut renderer, &plain)?;
    let [dropped, _] = both(&mut renderer, &hurt)?;
    let (found, native_indices) = overlays(&renderer)?;
    assert_eq!((found.as_slice(), native_indices), (&[[0; 4]][..], 0));
    assert!(
        unhurt
            .iter()
            .zip(&dropped)
            .all(|(a, b)| distance(*a, *b) < 1e-4),
        "A program without entityColor draws a hurt mob as it draws any other"
    );

    // Flames: the atlas's fire sheets through the entity program, cut by the
    // alpha test, with the light of the entity they burn on.
    renderer.install_debug_shaders(&full)?;
    let burning = pig(true)?;
    let body_light = burning
        .vertices
        .iter()
        .find(|vertex| vertex.mode == 3.)
        .map(|vertex| vertex.prism.light)
        .context("A body vertex")?;
    let flames: Vec<_> = burning
        .vertices
        .iter()
        .filter(|vertex| vertex.mode == 11.)
        .collect();
    assert!(!flames.is_empty(), "A burning pig has flames");
    assert!(
        flames
            .iter()
            .all(|vertex| vertex.prism.color == [255; 4] && vertex.prism.light == body_light),
        "Flames are white and take the entity's light"
    );
    let mut fire = Mesh::default();
    crate::visual_effects::entity_fire(
        &mut fire,
        (DVec3::new(8., 61., 8.) - origin).as_vec3(),
        0.9,
        0.9,
        camera.forward(),
    );
    let [pack, native] = both(&mut renderer, &fire)?;
    let batches = renderer.prism_entity_batches.as_ref().context("Sorted")?;
    let sheets: Vec<_> = batches.draws.iter().map(|draw| draw.0).collect();
    let native_indices = batches.native.len();
    let (covered, equal) = agree(&empty, &pack, &native);
    // The quads' screen area, from the same quads with nothing cut.
    println!(
        "SEUS entity flames: sheets {sheets:?}, {native_indices} native indices of {}; {covered} texels, {equal} with the native writer's albedo",
        fire.indices.len()
    );
    assert_eq!(
        (sheets.as_slice(), native_indices),
        (&[Sheet::Atlas][..], 0)
    );
    assert!(covered > 300, "The flames should be in view: {covered}");
    assert!(equal * 1000 >= covered * 995);
    renderer
        .capture_image()?
        .save(evidence.join("seus-entity-flames.png"))?;
    let [pack, native] = both(&mut renderer, &burning)?;
    let (covered, equal) = agree(&empty, &pack, &native);
    let native_indices = renderer
        .prism_entity_batches
        .as_ref()
        .context("Sorted")?
        .native
        .len();
    println!(
        "SEUS burning pig: {native_indices} native indices; {covered} texels, {equal} with the native writer's albedo"
    );
    assert_eq!(native_indices, 0);
    assert!(equal * 1000 >= covered * 995);
    Ok(())
}

/// The unit vector toward the light the pack's shadow pass uses.
fn light_direction(time: i64, sun_rotation: f32) -> Vec3 {
    let angle = crate::lighting::celestial_angle(time, 0);
    let sun = glam::Mat3::from_rotation_z(sun_rotation.to_radians())
        * glam::Mat3::from_rotation_x(angle * std::f32::consts::TAU)
        * Vec3::Y;
    if (angle + 0.25).fract() < 0.5 {
        sun
    } else {
        -sun
    }
}

/// The shadow depth range decides how far SEUS's fixed depth bias reaches in
/// blocks. A half slab is the thinnest common caster, so it shows the bias.
#[test]
#[ignore = "GPU/converter: set OXIDE_TEST_SEUS_ZIP to a local SEUS V11 archive"]
fn seus_shadow_depth_range() -> Result<()> {
    let archive = std::env::var_os("OXIDE_TEST_SEUS_ZIP")
        .map(PathBuf::from)
        .context("Set OXIDE_TEST_SEUS_ZIP to a local SEUS V11 archive")?;
    let evidence = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/prism-gameplay");
    std::fs::create_dir_all(&evidence)?;
    // The pack's default 2048 map, whose bias the pack was tuned for.
    let candidate = load_with(
        &archive,
        &evidence,
        "depth-range",
        &[],
        r#"{"terrain_pipeline":true}"#,
        "",
        &[],
    )?;
    let sun_rotation = candidate.terrain.as_ref().unwrap().shadow.sun_rotation;

    let mut terrain = platform(false);
    let atlas = Atlas::load(None, true)?;
    let mut renderer = pollster::block_on(Renderer::new_with_backend(
        None,
        &Mesh::default(),
        &atlas,
        (320, 240),
        GraphicsBackend::Vulkan,
        false,
    ))?;
    renderer.replace_chunk((0, 0), &Mesh::build_chunk(&terrain, (0, 0)));
    renderer.install_debug_shaders(&candidate)?;
    drop(candidate);
    let overhead = |terrain: &crate::terrain::Terrain, target: Vec3| {
        let mut camera = Camera::new(terrain);
        camera.look_at(target + Vec3::new(0., 9., 1.5), target);
        camera
    };
    let sunlight = |renderer: &Renderer, camera: &Camera, point: Vec3| -> Result<u8> {
        let pipeline = renderer
            .prism_terrain
            .as_ref()
            .context("Terrain pipeline")?;
        let texture = pipeline.debug_sunlight.as_ref().context("Sunlight")?;
        let texels = shadow::read_32bit_texels(
            &renderer.device,
            &renderer.queue,
            renderer.device.create_command_encoder(&Default::default()),
            texture,
        )?;
        let (x, y) = pixel_of(renderer, camera, point);
        let row = texture.height() - 1 - y;
        Ok(texels[(row * texture.width() + x) as usize][0])
    };
    let centre = Vec3::new(8., 61., 8.);
    // Thin casters on open ground, as six by six patches. Noon is the hardest
    // case: the caster's top is nearest its shadow.
    for (caster, id, height, time) in [
        ("half slab", crate::block::SLAB, 0.5, 6000),
        ("half slab", crate::block::SLAB, 0.5, 9000),
        ("snow layer", crate::block::SNOW, 0.125, 6000),
        ("snow layer", crate::block::SNOW, 0.125, 9000),
    ] {
        for x in 5..11 {
            for z in 5..11 {
                terrain.set_remote_block(IVec3::new(x, 61, z), id, 0);
            }
        }
        renderer.replace_chunk((0, 0), &Mesh::build_chunk(&terrain, (0, 0)));
        let light = light_direction(time, sun_rotation);
        let horizontal = Vec3::new(light.x, 0., light.z);
        // Where shadows fall: away from the light, along the ground.
        let away = -horizontal.normalize();
        // The slab's top is half a block up, so its shadow reaches this far
        // past the patch's edge on the side away from the light.
        let reach = height * horizontal.length() / light.y;
        let edge = centre + away * (3. / away.x.abs().max(away.z.abs()));
        let ground = |fraction: f32| edge + away * (reach * fraction);
        let camera = overhead(&terrain, ground(0.5));
        renderer.set_environment(&terrain, time, 0., camera.position);
        renderer.update_camera(&camera);
        renderer
            .capture_image()?
            .save(evidence.join(format!("seus-thin-caster-{}-{time}.png", id)))?;
        let mut profile = Vec::new();
        for step in 1..=16 {
            let fraction = step as f32 * 0.1;
            profile.push((step, sunlight(&renderer, &camera, ground(fraction))?));
        }
        let shaded: Vec<u32> = profile
            .iter()
            .filter(|(step, light)| *step < 10 && *light < 128)
            .map(|(step, _)| *step)
            .collect();
        println!(
            "SEUS {caster} at {time}: top is {:.2} blocks toward the light from its shadow, geometric shadow length {reach:.2} blocks",
            height / light.y
        );
        println!("SEUS {caster} at {time}, sunlight by tenths of that length: {profile:?}");
        println!(
            "SEUS {caster} at {time}: {} of 9 probes inside the geometric shadow are shaded: {shaded:?}",
            shaded.len()
        );
        // Half a block past the tip is clear of the pack's soft edge.
        let beyond = sunlight(&renderer, &camera, edge + away * (reach + 0.5))?;
        assert!(
            beyond >= 250,
            "Past the {caster}'s shadow is sunlit: {beyond}"
        );
        assert!(
            shaded.len() >= 6,
            "A {caster} should shade most of its geometric shadow at {time}"
        );
    }
    for x in 5..11 {
        for z in 5..11 {
            terrain.set_remote_block(IVec3::new(x, 61, z), 0, 0);
        }
    }
    renderer.replace_chunk((0, 0), &Mesh::build_chunk(&terrain, (0, 0)));
    let time = 9000;
    let light = light_direction(time, sun_rotation);
    let away = -Vec3::new(light.x, 0., light.z).normalize();

    // A caster 40 blocks above the ground still casts: the range reaches 100
    // blocks toward the light from the camera.
    let probe = centre - away * 5.;
    let camera = overhead(&terrain, probe);
    renderer.set_environment(&terrain, time, 0., camera.position);
    renderer.update_camera(&camera);
    renderer.capture_image()?;
    let before = sunlight(&renderer, &camera, probe)?;
    let centre = (probe + light * (40. / light.y)).floor().as_ivec3();
    let mut chunks = std::collections::BTreeSet::new();
    for dx in -3..=3 {
        for dz in -3..=3 {
            let block = centre + IVec3::new(dx, 0, dz);
            let key = (block.x.div_euclid(16), block.z.div_euclid(16));
            terrain
                .chunks
                .get_or_insert_with(key, crate::chunk::Chunk::new);
            terrain.set_remote_block(block, crate::block::STONE, 0);
            chunks.insert(key);
        }
    }
    for &key in &chunks {
        renderer.replace_chunk(key, &Mesh::build_chunk(&terrain, key));
    }
    renderer.update_camera(&camera);
    renderer.capture_image()?;
    let under = sunlight(&renderer, &camera, probe)?;
    let along = (centre.as_vec3() - camera.precise_position().as_vec3()).dot(light);
    println!(
        "SEUS tall caster at {centre:?}, {along:.1} blocks toward the light from the camera: sunlight {before} without, {under} with"
    );
    assert!(before >= 250, "The probe starts sunlit");
    assert!(under < 64, "A caster 40 blocks up must shade the ground");

    // The near plane is 100.05 blocks toward the light, but it is not a
    // cut-off for SEUS: its shadow vertex shader squeezes clip depth to a
    // fifth (`mix(z, 0.5, 0.8)`), so casters several spans past the plane
    // still land in the map. Low ground makes room for one past the plane.
    let low_ground = || {
        let mut low = crate::terrain::Terrain::empty();
        low.lighting.greedy = false;
        low.chunks.insert((0, 0), crate::chunk::Chunk::new());
        for x in 0..16 {
            for z in 0..16 {
                low.set_remote_block(IVec3::new(x, 5, z), crate::block::STONE, 0);
            }
        }
        low
    };
    let probe = Vec3::new(8., 6., 8.);
    let camera = overhead(&low_ground(), probe);
    let mut placed = Vec::new();
    for (rise, past_near) in [(100., true), (60., false)] {
        for key in placed.drain(..) {
            renderer.replace_chunk(key, &Mesh::default());
        }
        let mut scene = low_ground();
        let centre = (probe + light * (rise / light.y)).floor().as_ivec3();
        for dx in -3..=3 {
            for dz in -3..=3 {
                let block = centre + IVec3::new(dx, 0, dz);
                let key = (block.x.div_euclid(16), block.z.div_euclid(16));
                scene
                    .chunks
                    .get_or_insert_with(key, crate::chunk::Chunk::new);
                scene.set_remote_block(block, crate::block::STONE, 0);
                placed.push(key);
            }
        }
        renderer.clear_world();
        placed.sort_unstable();
        placed.dedup();
        for &key in placed.iter().chain([&(0, 0)]) {
            renderer.replace_chunk(key, &Mesh::build_chunk(&scene, key));
        }
        renderer.set_environment(&scene, time, 0., camera.position);
        renderer.update_camera(&camera);
        renderer.capture_image()?;
        let lit = sunlight(&renderer, &camera, probe)?;
        let along = (centre.as_vec3() - camera.precise_position().as_vec3()).dot(light);
        println!(
            "SEUS caster {rise} blocks up, {along:.1} blocks toward the light from the camera: sunlight {lit}"
        );
        assert_eq!(
            along > 100.05,
            past_near,
            "The fixture straddles the near plane"
        );
        assert!(
            lit < 64,
            "The caster must shade the ground on either side of the plane"
        );
    }
    Ok(())
}

fn celestial_program(candidate: &crate::debug_shaders::Candidate) -> Option<&str> {
    candidate
        .terrain
        .as_ref()?
        .programs
        .iter()
        .find(|program| program.info["name"] == crate::debug_shaders::terrain_pack::CELESTIAL)
        .map(|program| program.source.as_str())
}

#[test]
#[ignore = "GPU/converter: set OXIDE_TEST_SEUS_ZIP to a local SEUS V11 archive"]
fn seus_sun_and_moon() -> Result<()> {
    let archive = std::env::var_os("OXIDE_TEST_SEUS_ZIP")
        .map(PathBuf::from)
        .context("Set OXIDE_TEST_SEUS_ZIP to a local SEUS V11 archive")?;
    let evidence = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/prism-gameplay");
    std::fs::create_dir_all(&evidence)?;
    let full = load_without(&archive, &evidence, "celestial", &[])?;
    let textured = load_without(
        &archive,
        &evidence,
        "celestial-textured",
        &["gbuffers_skytextured"],
    )?;
    let none = load_without(
        &archive,
        &evidence,
        "celestial-none",
        &[
            "gbuffers_skytextured",
            "gbuffers_textured",
            "gbuffers_basic",
        ],
    )?;
    assert_eq!(celestial_program(&full), Some("gbuffers_skytextured"));
    assert_eq!(celestial_program(&textured), Some("gbuffers_textured"));
    assert_eq!(celestial_program(&none), Some("oxide_default/textured"));
    let sun_rotation = full.terrain.as_ref().unwrap().shadow.sun_rotation;

    // Four opaque quadrants per body, so position, orientation and the blend
    // can all be read back. `quadrant(u, v)` is the texel at that UV.
    let layer = |file: &str| {
        crate::assets::UI_FILES
            .iter()
            .position(|name| *name == file)
            .expect("sky texture layer")
    };
    let sun_colors: [[u8; 3]; 4] = [[51, 26, 0], [0, 51, 0], [26, 0, 0], [77, 51, 102]];
    let moon_colors: [[u8; 3]; 4] = [[102, 0, 0], [0, 102, 0], [0, 0, 102], [128, 128, 26]];
    let quadrant = |colors: &[[u8; 3]; 4], u: f32, v: f32| -> [f32; 4] {
        let [r, g, b] = colors[usize::from(u >= 0.5) + 2 * usize::from(v >= 0.5)];
        [
            f32::from(r) / 255.,
            f32::from(g) / 255.,
            f32::from(b) / 255.,
            1.,
        ]
    };
    let mut atlas = Atlas::load(None, true)?;
    for (file, colors) in [
        ("terrain/sun.png", &sun_colors),
        ("terrain/moon.png", &moon_colors),
    ] {
        let image = &mut atlas.ui.layers[layer(file)];
        let (width, height) = image.dimensions();
        for (x, y, pixel) in image.enumerate_pixels_mut() {
            let [r, g, b] = colors[usize::from(x >= width / 2) + 2 * usize::from(y >= height / 2)];
            *pixel = image::Rgba([r, g, b, 255]);
        }
    }
    let terrain = platform(false);
    let mut renderer = pollster::block_on(Renderer::new_with_backend(
        None,
        &Mesh::default(),
        &atlas,
        (320, 240),
        GraphicsBackend::Vulkan,
        false,
    ))?;
    renderer.replace_chunk((0, 0), &Mesh::build_chunk(&terrain, (0, 0)));
    renderer.set_clouds(false);
    let eye = Vec3::new(8., 70., 8.);
    // The turn that carries the sun: the celestial angle about X, then the
    // pack's sunPathRotation. The sun is at +100 on its Y, the moon at -100.
    let turn = |time: i64| {
        glam::Mat3::from_rotation_z(sun_rotation.to_radians())
            * glam::Mat3::from_rotation_x(
                crate::lighting::celestial_angle(time, 0) * std::f32::consts::TAU,
            )
    };
    let facing = |direction: Vec3| {
        let mut camera = Camera::new(&terrain);
        camera.look_at(eye, eye + direction);
        camera
    };
    let albedo = |renderer: &Renderer, camera: &Camera, direction: Vec3| -> Result<[f32; 4]> {
        // The celestial pass draws into the sky pass's image when there is one.
        let name = if renderer
            .prism_terrain
            .as_ref()
            .is_some_and(|pipeline| pipeline.debug_attachments.contains_key("color0_sky"))
        {
            "color0_sky"
        } else {
            "color0_celestial"
        };
        texel(renderer, name, pixel_of(renderer, camera, eye + direction))
    };
    let fog_of = |renderer: &Renderer| -> [f32; 4] { renderer.fog_color };
    // GL_SRC_ALPHA, GL_ONE over the sky's colour, clamped by a normalized buffer.
    let added = |fog: [f32; 4], texel: [f32; 4]| -> [f32; 4] {
        std::array::from_fn(|channel| (fog[channel] + texel[channel]).min(1.))
    };
    let offsets = [(-15., -15.), (15., -15.), (-15., 15.), (15., 15.)];

    for (label, candidate) in [("skytextured", &full), ("textured", &textured)] {
        renderer.install_debug_shaders(candidate)?;
        // Noon: the sun, 60 wide at 100 blocks.
        let turned = turn(6000);
        let camera = facing(turned * Vec3::Y);
        renderer.set_environment(&terrain, 6000, 0., camera.position);
        renderer.update_camera(&camera);
        renderer
            .capture_image()?
            .save(evidence.join(format!("seus-sun-{label}.png")))?;
        let fog = fog_of(&renderer);
        let mut clamped = 0;
        for (x, z) in offsets {
            let texel = quadrant(&sun_colors, 0.5 + x / 60., 0.5 + z / 60.);
            let expected = added(fog, texel);
            let got = albedo(&renderer, &camera, turned * Vec3::new(x, 100., z))?;
            clamped += (0..3)
                .filter(|&channel| fog[channel] + texel[channel] > 1.)
                .count();
            assert!(
                distance(got, expected) < 0.01,
                "{label} sun at ({x}, {z}): {got:?}, expected {expected:?} over fog {fog:?}"
            );
        }
        assert!(clamped > 0, "The fixture must exercise the clamp at 1");
        // Just outside the quad the sky is untouched.
        let outside = albedo(&renderer, &camera, turned * Vec3::new(40., 100., 0.))?;
        assert!(
            distance(outside, fog) < 0.01,
            "Outside the sun: {outside:?}"
        );
        println!("SEUS {label}: sun quadrants match fog + texel, {clamped} channels clamped at 1");

        // Midnight: the moon, 40 wide, mirrored in U, on the far side.
        let turned = turn(18000);
        let camera = facing(turned * Vec3::NEG_Y);
        renderer.set_environment(&terrain, 18000, 0., camera.position);
        renderer.update_camera(&camera);
        renderer
            .capture_image()?
            .save(evidence.join(format!("seus-moon-{label}.png")))?;
        let fog = fog_of(&renderer);
        for (x, z) in offsets.map(|(x, z)| (x * 0.6, z * 0.6)) {
            let texel = quadrant(&moon_colors, 0.5 - x / 40., 0.5 + z / 40.);
            let expected = added(fog, texel);
            let got = albedo(&renderer, &camera, turned * Vec3::new(x, -100., z))?;
            assert!(
                distance(got, expected) < 0.01,
                "{label} moon at ({x}, {z}): {got:?}, expected {expected:?} over fog {fog:?}"
            );
        }
        println!("SEUS {label}: moon quadrants match fog + texel over night fog {fog:?}");
    }

    // Rain fades the vertex alpha to nothing.
    renderer.install_debug_shaders(&full)?;
    let turned = turn(6000);
    let camera = facing(turned * Vec3::Y);
    renderer.set_environment(&terrain, 6000, 1., camera.position);
    renderer.update_camera(&camera);
    renderer.capture_image()?;
    let wet = albedo(&renderer, &camera, turned * Vec3::new(15., 100., 15.))?;
    assert!(
        distance(wet, fog_of(&renderer)) < 0.01,
        "Full rain hides the sun: {wet:?}"
    );

    // At sunset the horizon cuts the sun, as Oxide's native sky shader does.
    let (time, turned) = (11_500..13_500)
        .step_by(25)
        .map(|time| (time, turn(time)))
        .find(|(_, turned)| {
            (*turned * Vec3::new(0., 100., 22.)).y > 4.
                && (*turned * Vec3::new(0., 100., -22.)).y < -4.
                || (*turned * Vec3::new(0., 100., -22.)).y > 4.
                    && (*turned * Vec3::new(0., 100., 22.)).y < -4.
        })
        .context("No sunset time straddles the horizon")?;
    let camera = facing(turned * Vec3::Y);
    renderer.set_environment(&terrain, time, 0., camera.position);
    renderer.update_camera(&camera);
    renderer
        .capture_image()?
        .save(evidence.join("seus-sun-horizon.png"))?;
    let fog = fog_of(&renderer);
    let mut above = 0;
    let mut below = 0;
    for z in [-22., 22.] {
        let direction = turned * Vec3::new(0., 100., z);
        let got = albedo(&renderer, &camera, direction)?;
        if direction.y > 0. {
            let expected = added(fog, quadrant(&sun_colors, 0.5, 0.5 + z / 60.));
            assert!(
                distance(got, expected) < 0.01,
                "Above the horizon: {got:?} vs {expected:?}"
            );
            above += 1;
        } else {
            assert!(
                distance(got, fog) < 0.01,
                "Below the horizon: {got:?} vs fog {fog:?}"
            );
            below += 1;
        }
    }
    assert_eq!((above, below), (1, 1));
    println!("SEUS sun at {time}: drawn above the horizon, cut below it");

    // With no program on the hook Oxide's stand-in adds the sun texture as
    // Beta's fixed pipeline does, and the final image differs from the one
    // the pack's program draws.
    let turned = turn(6000);
    let camera = facing(turned * Vec3::Y);
    renderer.install_debug_shaders(&full)?;
    renderer.set_environment(&terrain, 6000, 0., camera.position);
    renderer.update_camera(&camera);
    let with_sun = renderer.capture_image()?;
    renderer.install_debug_shaders(&none)?;
    renderer.update_camera(&camera);
    let without_sun = renderer.capture_image()?;
    let bare = albedo(&renderer, &camera, turned * Vec3::new(15., 100., 15.))?;
    let stand_in = added(fog_of(&renderer), quadrant(&sun_colors, 0.75, 0.75));
    assert!(
        distance(bare, stand_in) < 0.01,
        "No celestial program: {bare:?} vs {stand_in:?}"
    );
    let sun_pixels = changed(&with_sun, &without_sun);
    println!("SEUS sun texture changed {sun_pixels} pixels of the final image");
    assert!(
        sun_pixels > 100,
        "The sun texture should reach the final image"
    );
    Ok(())
}

fn hand_program(candidate: &crate::debug_shaders::Candidate) -> Option<&str> {
    candidate
        .terrain
        .as_ref()?
        .programs
        .iter()
        .find(|program| program.info["name"] == crate::debug_shaders::terrain_pack::HAND)
        .map(|program| program.source.as_str())
}

#[test]
#[ignore = "GPU/converter: set OXIDE_TEST_SEUS_ZIP to a local SEUS V11 archive"]
fn seus_hand_uses_pack_program() -> Result<()> {
    let archive = std::env::var_os("OXIDE_TEST_SEUS_ZIP")
        .map(PathBuf::from)
        .context("Set OXIDE_TEST_SEUS_ZIP to a local SEUS V11 archive")?;
    let evidence = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/prism-gameplay");
    std::fs::create_dir_all(&evidence)?;
    let full = load_without(&archive, &evidence, "hand", &[])?;
    let fallback = load_without(&archive, &evidence, "hand-lit", &["gbuffers_hand"])?;
    assert_eq!(hand_program(&full), Some("gbuffers_hand"));
    assert_eq!(hand_program(&fallback), Some("gbuffers_textured_lit"));

    let terrain = platform(false);
    let mut atlas = Atlas::load(None, true)?;
    // Every texel of the arm's skin and of the item sheet distinct and opaque.
    for (image, seed) in [
        (&mut atlas.skins[crate::assets::Skin::Player as usize], 5u32),
        (&mut atlas.ui.layers[2], 77),
    ] {
        for (x, y, pixel) in image.enumerate_pixels_mut() {
            let hash = (x * 37 + y * 91 + seed).wrapping_mul(2_654_435_761);
            *pixel = image::Rgba([
                64 + (hash >> 8) as u8 % 192,
                64 + (hash >> 16) as u8 % 192,
                64 + (hash >> 24) as u8 % 192,
                255,
            ]);
        }
    }
    // The grass block's tiles: top, dirt and side opaque, and the side's
    // overlay clear in its lower half, as terrain.png has it.
    let tile = atlas.pixels.width() / 16;
    for (index, seed) in [(0u32, 11u32), (2, 23), (3, 31), (38, 43)] {
        for y in 0..tile {
            for x in 0..tile {
                let hash = (x * 37 + y * 91 + seed).wrapping_mul(2_654_435_761);
                let alpha = if index == 38 && y >= tile / 2 { 0 } else { 255 };
                atlas.pixels.put_pixel(
                    index % 16 * tile + x,
                    index / 16 * tile + y,
                    image::Rgba([
                        64 + (hash >> 8) as u8 % 192,
                        64 + (hash >> 16) as u8 % 192,
                        64 + (hash >> 24) as u8 % 192,
                        alpha,
                    ]),
                );
            }
        }
    }
    let size = (320, 240);
    let mut renderer = pollster::block_on(Renderer::new_with_backend(
        None,
        &Mesh::default(),
        &atlas,
        size,
        GraphicsBackend::Vulkan,
        false,
    ))?;
    renderer.replace_chunk((0, 0), &Mesh::build_chunk(&terrain, (0, 0)));
    renderer.set_clouds(false);
    let mut camera = Camera::new(&terrain);
    camera.look_at(Vec3::new(8., 63., 14.), Vec3::new(8., 62., 4.));
    renderer.set_environment(&terrain, 6000, 0., camera.position);
    renderer.update_camera(&camera);
    // The native shader multiplies the hand by this; one keeps its frame
    // equal to the model's own colours.
    renderer.hand_brightness = 1.;

    let mut hud = crate::hud::Hud::new(20);
    let inventory = crate::inventory::Inventory::default();
    let mut bare = crate::first_person::FirstPerson::default();
    for _ in 0..4 {
        bare.advance(0.05, Vec3::ZERO, false, None);
    }
    let mut holding = crate::first_person::FirstPerson::default();
    let stick = crate::inventory::ItemStack {
        id: 280,
        count: 1,
        damage: 0,
    };
    for _ in 0..16 {
        holding.advance(0.05, Vec3::ZERO, false, Some(stick));
    }
    // A grass block's sides are two images on one face.
    let mut holding_grass = crate::first_person::FirstPerson::default();
    let grass = crate::inventory::ItemStack {
        id: u16::from(crate::block::GRASS),
        count: 1,
        damage: 0,
    };
    for _ in 0..16 {
        holding_grass.advance(0.05, Vec3::ZERO, false, Some(grass));
    }
    let show = |renderer: &mut Renderer,
                hud: &crate::hud::Hud,
                hand: &crate::first_person::FirstPerson| {
        renderer.update_overlay(hud, &inventory, hand, &atlas.ui.glyph_widths, None, true);
        // Only the view model is under test.
        renderer.replace_ui(&Mesh::default(), true);
    };

    // Oxide's own frames: what the native hand shader draws, and no hand.
    let mut native = Vec::new();
    for hand in [&bare, &holding, &holding_grass] {
        show(&mut renderer, &hud, hand);
        native.push(renderer.capture_image()?);
    }
    hud.third_person = true;
    show(&mut renderer, &hud, &bare);
    let native_hidden = renderer.capture_image()?;
    hud.third_person = false;

    let attachment = |renderer: &Renderer, name: &str| -> Result<Vec<[f32; 4]>> {
        let pipeline = renderer
            .prism_terrain
            .as_ref()
            .context("Terrain pipeline")?;
        read_colors(renderer, &pipeline.debug_attachments[name])
    };
    let opaque_depth = |renderer: &Renderer| -> Result<Vec<f32>> {
        let pipeline = renderer
            .prism_terrain
            .as_ref()
            .context("Terrain pipeline")?;
        Ok(shadow::read_32bit_texels(
            &renderer.device,
            &renderer.queue,
            renderer.device.create_command_encoder(&Default::default()),
            &pipeline.debug_camera_depths[0],
        )?
        .into_iter()
        .map(f32::from_le_bytes)
        .collect())
    };
    // Attachments keep GL row order; images do not.
    let at = |x: u32, y: u32| ((size.1 - 1 - y) * size.0 + x) as usize;

    for (label, candidate, program, material) in [
        ("hand", &full, "gbuffers_hand", 5.1 / 255.),
        (
            "hand-textured-lit",
            &fallback,
            "gbuffers_textured_lit",
            1.1 / 255.,
        ),
    ] {
        renderer.install_debug_shaders(candidate)?;
        renderer.update_camera(&camera);
        hud.third_person = true;
        show(&mut renderer, &hud, &bare);
        let hidden = renderer.capture_image()?;
        assert!(
            renderer.prism_hand_batches.is_none(),
            "Third person has no view model"
        );
        hud.third_person = false;
        for (index, (name, hand)) in [
            ("bare arm", &bare),
            ("held stick", &holding),
            ("held grass block", &holding_grass),
        ]
        .into_iter()
        .enumerate()
        {
            show(&mut renderer, &hud, hand);
            let batches = renderer
                .prism_hand_batches
                .as_ref()
                .context("The first-person mesh should be sorted for the pack program")?;
            let sheets: Vec<_> = batches.draws.iter().map(|draw| draw.0).collect();
            assert!(
                batches.native.is_empty(),
                "{name}: nothing is left to the native shader"
            );
            let image = renderer.capture_image()?;
            image.save(evidence.join(format!("seus-{label}-{index}.png")))?;
            let albedo = attachment(&renderer, "color0_sky")?;
            let materials = attachment(&renderer, "color1_sky")?;
            let depth = opaque_depth(&renderer)?;
            let (mut covered, mut same_albedo, mut marked, mut near) = (0, 0, 0, 0);
            for y in 0..size.1 {
                for x in 0..size.0 {
                    let reference = native[index].get_pixel(x, y);
                    if reference == native_hidden.get_pixel(x, y) {
                        continue;
                    }
                    covered += 1;
                    let texel = at(x, y);
                    let expected: [f32; 4] =
                        std::array::from_fn(|c| f32::from(reference[c]) / 255.);
                    same_albedo += usize::from(distance(albedo[texel], expected) < 0.01);
                    marked += usize::from((materials[texel][0] - material).abs() < 0.002);
                    // The 0.125 depth scale puts the hand between these.
                    near += usize::from((0.4375..=0.5625).contains(&depth[texel]));
                }
            }
            let lit = changed(&image, &hidden);
            println!(
                "SEUS {program}, {name}: sheets {sheets:?}; {covered} view-model texels, {same_albedo} with the native colour as albedo, {marked} with the program's material, {near} at hand depth; {lit} final pixels changed"
            );
            assert!(covered > 1500, "{name} should be in view: {covered}");
            for (count, what) in [
                (same_albedo, "albedo"),
                (marked, "material"),
                (near, "hand depth"),
            ] {
                assert!(
                    count * 100 >= covered * 99,
                    "{program}, {name}: {count} of {covered} texels have the expected {what}"
                );
            }
            assert!(
                lit * 10 >= covered * 9,
                "{name} should reach the final image"
            );
        }
    }

    // A burning player's fire overlay is the native shader's: it stays in the
    // remainder and still draws over the pack's image.
    renderer.install_debug_shaders(&full)?;
    renderer.update_camera(&camera);
    show(&mut renderer, &hud, &bare);
    let plain = renderer.capture_image()?;
    hud.on_fire = true;
    show(&mut renderer, &hud, &bare);
    let batches = renderer.prism_hand_batches.as_ref().context("Sorted")?;
    assert!(!batches.native.is_empty(), "The fire overlay stays native");
    assert!(
        !batches.draws.is_empty(),
        "The arm still goes to the pack program"
    );
    let burning = renderer.capture_image()?;
    let fire = changed(&plain, &burning);
    println!("SEUS first-person fire overlay changed {fire} pixels");
    assert!(fire > 500, "The native remainder must still draw");
    Ok(())
}

/// The pack program behind a pass of the terrain contract.
fn pass_program<'a>(candidate: &'a crate::debug_shaders::Candidate, pass: &str) -> Option<&'a str> {
    candidate
        .terrain
        .as_ref()?
        .programs
        .iter()
        .find(|program| program.info["name"] == pass)
        .map(|program| program.source.as_str())
}

#[test]
#[ignore = "GPU/converter: set OXIDE_TEST_SEUS_ZIP to a local SEUS V11 archive"]
fn seus_particles_and_weather_use_pack_programs() -> Result<()> {
    use crate::debug_shaders::terrain_pack::{PARTICLES, WEATHER};
    let archive = std::env::var_os("OXIDE_TEST_SEUS_ZIP")
        .map(PathBuf::from)
        .context("Set OXIDE_TEST_SEUS_ZIP to a local SEUS V11 archive")?;
    let evidence = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/prism-gameplay");
    std::fs::create_dir_all(&evidence)?;
    let settings = r#"{"terrain_pipeline":true,"options":{"shadowMapResolution":1024}}"#;
    let full = load_without(&archive, &evidence, "particles", &[])?;
    let basic = load_without(
        &archive,
        &evidence,
        "particles-basic",
        &["gbuffers_textured"],
    )?;
    let lit_weather = load_without(&archive, &evidence, "weather-lit", &["gbuffers_weather"])?;
    // A pack written for Iris ships gbuffers_particles.
    let iris = load_with(
        &archive,
        &evidence,
        "particles-iris",
        &[],
        settings,
        "",
        &[("gbuffers_textured_lit", "gbuffers_particles")],
    )?;
    assert_eq!(pass_program(&full, PARTICLES), Some("gbuffers_textured"));
    assert_eq!(pass_program(&full, WEATHER), Some("gbuffers_weather"));
    assert_eq!(pass_program(&basic, PARTICLES), Some("gbuffers_basic"));
    assert_eq!(
        pass_program(&lit_weather, WEATHER),
        Some("gbuffers_textured_lit")
    );
    assert_eq!(pass_program(&iris, PARTICLES), Some("gbuffers_particles"));

    let terrain = platform(true);
    let mut atlas = Atlas::load(None, true)?;
    let layer = |file: &str| {
        crate::assets::UI_FILES
            .iter()
            .position(|name| *name == file)
            .expect("weather layer")
    };
    let (rain_layer, snow_layer) = (layer("environment/rain.png"), layer("environment/snow.png"));
    // Every texel of the particle, rain and snow sheets distinct and opaque.
    let paint = |image: &mut image::RgbaImage, seed: u32| {
        for (x, y, pixel) in image.enumerate_pixels_mut() {
            let hash = (x * 37 + y * 91 + seed).wrapping_mul(2_654_435_761);
            *pixel = image::Rgba([
                64 + (hash >> 8) as u8 % 192,
                64 + (hash >> 16) as u8 % 192,
                64 + (hash >> 24) as u8 % 192,
                255,
            ]);
        }
    };
    paint(
        &mut atlas.skins[crate::assets::Skin::Particles as usize],
        11,
    );
    paint(&mut atlas.ui.layers[rain_layer], 23);
    paint(&mut atlas.ui.layers[snow_layer], 41);
    let sheets = [
        atlas.ui.layers[rain_layer].clone(),
        atlas.ui.layers[snow_layer].clone(),
    ];
    let size = (320, 240);
    let mut renderer = pollster::block_on(Renderer::new_with_backend(
        None,
        &Mesh::default(),
        &atlas,
        size,
        GraphicsBackend::Vulkan,
        false,
    ))?;
    renderer.replace_chunk((0, 0), &Mesh::build_chunk(&terrain, (0, 0)));
    renderer.set_clouds(false);
    // Level with the pillar's front face, which is 5 blocks ahead.
    let mut camera = Camera::new(&terrain);
    camera.look_at(Vec3::new(7.5, 62.5, 1.), Vec3::new(7.5, 62.5, 7.));
    let origin = camera.precise_position();
    let eye = origin.as_vec3();
    renderer.replace_relative_particles(&Mesh::default(), origin);
    renderer.set_environment(&terrain, 6000, 0., camera.position);
    renderer.update_camera(&camera);

    let tint = [0.9, 0.8, 0.7];
    // One sprite of the particle sheet, facing the camera at `z` ahead.
    let sprite = |z: f32, mode: f32| {
        let mut mesh = Mesh::default();
        let (u, v, side) = (3. / 16., 2. / 16., 1. / 16.);
        crate::object_mesh::quad(
            &mut mesh,
            [
                [-0.3, -0.3, z],
                [0.3, -0.3, z],
                [0.3, 0.3, z],
                [-0.3, 0.3, z],
            ]
            .map(Vec3::from_array),
            [[u, v + side], [u + side, v + side], [u + side, v], [u, v]],
            mode,
            crate::assets::Skin::Particles as u32,
            tint,
            1.,
        );
        mesh
    };
    let textured = sprite(2.5, 18.);
    // Oxide's own frames, for the colours its particle shader draws.
    let native_empty = renderer.capture_image()?;
    renderer.replace_relative_particles(&textured, origin);
    let native_particle = renderer.capture_image()?;
    renderer.replace_relative_particles(&Mesh::default(), origin);

    let attachment = |renderer: &Renderer, name: &str| -> Result<Vec<[f32; 4]>> {
        renderer.capture_image()?;
        let pipeline = renderer
            .prism_terrain
            .as_ref()
            .context("Terrain pipeline")?;
        read_colors(renderer, &pipeline.debug_attachments[name])
    };
    let depth = |renderer: &Renderer, which: usize| -> Result<Vec<f32>> {
        let pipeline = renderer
            .prism_terrain
            .as_ref()
            .context("Terrain pipeline")?;
        Ok(shadow::read_32bit_texels(
            &renderer.device,
            &renderer.queue,
            renderer.device.create_command_encoder(&Default::default()),
            &pipeline.debug_camera_depths[which],
        )?
        .into_iter()
        .map(f32::from_le_bytes)
        .collect())
    };
    let at = |x: u32, y: u32| ((size.1 - 1 - y) * size.0 + x) as usize;

    for (candidate, program, material, textured_albedo) in [
        (&full, "gbuffers_textured", 29.1 / 255., true),
        (&iris, "gbuffers_particles", 1.1 / 255., true),
        // gbuffers_basic has no texture: it writes the vertex colour.
        (&basic, "gbuffers_basic", f32::NAN, false),
    ] {
        renderer.install_debug_shaders(candidate)?;
        renderer.update_camera(&camera);
        renderer.replace_relative_particles(&Mesh::default(), origin);
        let bare_albedo = attachment(&renderer, "color0_sky")?;
        let bare_depth = depth(&renderer, 0)?;
        renderer.replace_relative_particles(&textured, origin);
        let batches = renderer
            .prism_particle_batches
            .as_ref()
            .context("The particle mesh should be sorted for the pack program")?;
        assert_eq!(batches.draws.len(), 1);
        assert!(batches.native.is_empty());
        let albedo = attachment(&renderer, "color0_sky")?;
        let materials = attachment(&renderer, "color1_sky")?;
        let opaque = depth(&renderer, 0)?;
        let (mut covered, mut same, mut marked, mut nearer) = (0, 0, 0, 0);
        for y in 0..size.1 {
            for x in 0..size.0 {
                let reference = native_particle.get_pixel(x, y);
                if reference == native_empty.get_pixel(x, y) {
                    continue;
                }
                covered += 1;
                let texel = at(x, y);
                let expected: [f32; 4] = if textured_albedo {
                    std::array::from_fn(|c| f32::from(reference[c]) / 255.)
                } else {
                    [tint[0], tint[1], tint[2], 1.]
                };
                same += usize::from(distance(albedo[texel], expected) < 0.01);
                marked += usize::from(
                    material.is_nan() || (materials[texel][0] - material).abs() < 0.002,
                );
                nearer += usize::from(opaque[texel] < bare_depth[texel]);
            }
        }
        println!(
            "SEUS {program}: {covered} particle texels, {same} with the expected albedo, {marked} with the program's material, {nearer} nearer in opaque depth"
        );
        assert!(covered > 500, "The particle should be in view: {covered}");
        for (count, what) in [
            (same, "albedo"),
            (marked, "material"),
            (nearer, "opaque depth"),
        ] {
            assert!(
                count * 100 >= covered * 99,
                "{program}: {count} of {covered} texels have the expected {what}"
            );
        }
        // Behind the pillar the particle changes nothing.
        renderer.replace_relative_particles(&sprite(9., 18.), origin);
        assert!(
            attachment(&renderer, "color0_sky")? == bare_albedo,
            "{program}: the pillar must hide a particle behind it"
        );
    }

    // An untextured particle has no image for the pack: it stays native and
    // still draws over the pack's frame.
    renderer.install_debug_shaders(&full)?;
    renderer.update_camera(&camera);
    renderer.replace_relative_particles(&textured, origin);
    let only_textured = renderer.capture_image()?;
    let mut mixed = textured.clone();
    let mut plain = sprite(2.4, 8.);
    for vertex in &mut plain.vertices {
        vertex.position[0] += 1.;
    }
    mixed.append(plain);
    renderer.replace_relative_particles(&mixed, origin);
    let batches = renderer.prism_particle_batches.as_ref().context("Sorted")?;
    assert_eq!((batches.draws.len(), batches.native.len()), (1, 6));
    let untextured = changed(&only_textured, &renderer.capture_image()?);
    println!("SEUS untextured native particle changed {untextured} pixels");
    assert!(untextured > 300, "The native remainder must still draw");

    // The client's own particle builder gives the pack each particle's colour
    // and the light where it is, and every triangle sorts onto an image.
    let mut effects = crate::ambient_particles::Ambient::default();
    effects.explosion(
        glam::DVec3::new(7.5, 62., 4.),
        4.,
        &[IVec3::new(7, 60, 4), IVec3::new(8, 60, 4)],
        0,
    );
    effects.advance(0.05, &terrain, origin);
    let built = effects.build(&terrain, origin, camera.forward());
    assert!(
        !built.indices.is_empty(),
        "The explosion should leave particles"
    );
    let lit = built
        .vertices
        .iter()
        .filter(|vertex| vertex.prism.color[3] == 255 && vertex.prism.light[1] == 8 + 16 * 15)
        .count();
    renderer.replace_relative_particles(&built, origin);
    let batches = renderer.prism_particle_batches.as_ref().context("Sorted")?;
    println!(
        "SEUS explosion particles: {} vertices, {lit} with their own colour and open-sky light, sheets {:?}, {} native indices",
        built.vertices.len(),
        batches.draws.iter().map(|draw| draw.0).collect::<Vec<_>>(),
        batches.native.len()
    );
    assert_eq!(
        lit,
        built.vertices.len(),
        "Every particle carries the pack's light inputs"
    );
    assert!(
        batches.native.is_empty(),
        "Every real particle mode has an image"
    );
    renderer
        .capture_image()?
        .save(evidence.join("seus-explosion-particles.png"))?;
    renderer.replace_relative_particles(&Mesh::default(), origin);

    // Rain and snow: one column quad each, with UVs that run past 1 as the
    // scrolling sheet's do. The UVs span few texels, so each texel covers
    // many pixels. `(alpha, brightness)` is its vertex colour.
    let (alpha, brightness) = (0.6, 0.8);
    let column = |z: f32, snow: bool| {
        let mut mesh = Mesh::default();
        crate::object_mesh::quad(
            &mut mesh,
            [[-0.5, -1., z], [0.5, -1., z], [0.5, 1., z], [-0.5, 1., z]].map(Vec3::from_array),
            [[0.99, 1.02], [1.01, 1.02], [1.01, 0.98], [0.99, 0.98]],
            if snow { 1. } else { 0. },
            0,
            [brightness; 3],
            alpha,
        );
        mesh
    };
    // The sheet texel under a point of the column, with GL_REPEAT.
    let sheet_texel = |sheet: &image::RgbaImage, x: f32, y: f32| -> [f32; 4] {
        let (u, v) = (1. + 0.02 * x, 1. - 0.02 * y);
        let side = sheet.width() as f32;
        let pixel = sheet.get_pixel(
            (u.rem_euclid(1.) * side) as u32,
            (v.rem_euclid(1.) * side) as u32,
        );
        std::array::from_fn(|c| f32::from(pixel[c]) / 255.)
    };
    // Texel centres on both sides of the wrap in U and in V.
    let centre = |texel: f32| (texel + 0.5) / 256.;
    let probes = [
        ((centre(254.) - 1.) / 0.02, -centre(1.) / 0.02),
        (centre(1.) / 0.02, (1. - centre(254.)) / 0.02),
        (centre(2.) / 0.02, -centre(3.) / 0.02),
    ];
    for (candidate, program) in [
        (&full, "gbuffers_weather"),
        (&lit_weather, "gbuffers_textured_lit"),
    ] {
        renderer.install_debug_shaders(candidate)?;
        renderer.update_camera(&camera);
        renderer.replace_precipitation(&Mesh::default());
        let bare = attachment(&renderer, "color0_sky")?;
        let bare_material = attachment(&renderer, "color1_sky")?;
        let bare_scene = depth(&renderer, 1)?;
        for (snow, sheet) in [(false, &sheets[0]), (true, &sheets[1])] {
            renderer.replace_precipitation(&column(3., snow));
            assert!(
                renderer.prism_weather.is_some(),
                "Precipitation should be sorted"
            );
            let wet = attachment(&renderer, "color0_sky")?;
            for (x, y) in probes {
                let (px, py) = pixel_of(&renderer, &camera, eye + Vec3::new(x, y, 3.));
                let texel = at(px, py);
                let source = sheet_texel(sheet, x, y);
                // GL_SRC_ALPHA, GL_ONE_MINUS_SRC_ALPHA over the G-buffer.
                let expected: [f32; 4] = std::array::from_fn(|c| {
                    bare[texel][c] * (1. - alpha) + source[c] * brightness * alpha
                });
                assert!(
                    distance(wet[texel], expected) < 0.012,
                    "{program}, snow {snow}, at ({x}, {y}): {:?}, expected {expected:?}",
                    wet[texel]
                );
            }
            assert!(
                depth(&renderer, 1)? == bare_scene,
                "Precipitation writes no depth"
            );
            if program == "gbuffers_weather" {
                // SEUS's weather program writes zero alpha to the other buffers.
                assert!(
                    attachment(&renderer, "color1_sky")? == bare_material,
                    "SEUS rain leaves the material buffer alone"
                );
            }
        }
        println!(
            "SEUS {program}: rain and snow blend the sheet texel over the G-buffer at 3 probes each"
        );
        // Behind the pillar a column changes nothing.
        renderer.replace_precipitation(&column(9., false));
        let hidden = attachment(&renderer, "color0_sky")?;
        let (px, py) = pixel_of(&renderer, &camera, eye + Vec3::new(0.1, 0.1, 9.));
        assert!(
            distance(hidden[at(px, py)], bare[at(px, py)]) < 0.001,
            "{program}: the pillar must hide rain behind it"
        );
    }
    renderer.replace_precipitation(&column(3., false));
    renderer
        .capture_image()?
        .save(evidence.join("seus-rain-column.png"))?;
    Ok(())
}

#[test]
#[ignore = "GPU/converter: set OXIDE_TEST_SEUS_ZIP to a local SEUS V11 archive"]
fn seus_stars_and_sunrise() -> Result<()> {
    use crate::debug_shaders::terrain_pack::{STARS, SUNRISE};
    let archive = std::env::var_os("OXIDE_TEST_SEUS_ZIP")
        .map(PathBuf::from)
        .context("Set OXIDE_TEST_SEUS_ZIP to a local SEUS V11 archive")?;
    let evidence = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/prism-gameplay");
    std::fs::create_dir_all(&evidence)?;
    let full = load_without(&archive, &evidence, "stars", &[])?;
    let basic = load_without(&archive, &evidence, "stars-basic", &["gbuffers_skybasic"])?;
    let none = load_without(
        &archive,
        &evidence,
        "stars-none",
        &["gbuffers_skybasic", "gbuffers_basic"],
    )?;
    for pass in [SUNRISE, STARS] {
        assert_eq!(pass_program(&full, pass), Some("gbuffers_skybasic"));
        assert_eq!(pass_program(&basic, pass), Some("gbuffers_basic"));
        assert_eq!(pass_program(&none, pass), Some("oxide_default/basic"));
    }

    let terrain = platform(false);
    let atlas = Atlas::load(None, true)?;
    // Large enough for a star, half a block wide at 100, to cover pixels.
    let size = (1280, 960);
    let mut renderer = pollster::block_on(Renderer::new_with_backend(
        None,
        &Mesh::default(),
        &atlas,
        size,
        GraphicsBackend::Vulkan,
        false,
    ))?;
    renderer.replace_chunk((0, 0), &Mesh::build_chunk(&terrain, (0, 0)));
    renderer.set_clouds(false);
    // Far from the platform and facing away from it: only sky, with the
    // horizon across the middle of the frame.
    let eye = Vec3::new(8., 70., 60.);
    let facing = |direction: Vec3| {
        let mut camera = Camera::new(&terrain);
        camera.look_at(eye, eye + direction);
        camera
    };
    let colors = |renderer: &Renderer, name: &str| -> Result<Vec<[f32; 4]>> {
        renderer.capture_image()?;
        let pipeline = renderer
            .prism_terrain
            .as_ref()
            .context("Terrain pipeline")?;
        read_colors(renderer, &pipeline.debug_attachments[name])
    };
    // Attachments keep GL row order: the first rows are the bottom of the frame.
    let below_horizon = (size.0 * size.1 / 2 - size.0 * 8) as usize;
    let above_horizon = (size.0 * size.1 / 2 + size.0 * 8) as usize;

    // Midnight stars. Each star adds its colour times its alpha.
    let night = 18000;
    let camera = facing(Vec3::Z);
    for (candidate, program) in [(&full, "gbuffers_skybasic"), (&basic, "gbuffers_basic")] {
        renderer.install_debug_shaders(candidate)?;
        renderer.set_environment(&terrain, night, 0., camera.position);
        renderer.update_camera(&camera);
        let brightness = renderer.atmosphere.brightness;
        assert!(
            brightness > 0.4,
            "Midnight stars should be bright: {brightness}"
        );
        let fog = renderer.fog_color;
        let albedo = colors(&renderer, "color0_sky")?;
        renderer
            .capture_image()?
            .save(evidence.join(format!("seus-stars-{program}.png")))?;
        // The same sky with the stars put out, as the reference under them.
        renderer.atmosphere.brightness = 0.;
        renderer.update_camera(&camera);
        let dark = colors(&renderer, "color0_sky")?;
        renderer.atmosphere.brightness = brightness;
        renderer.update_camera(&camera);
        // SEUS's sky program writes the fog colour whatever the star's colour;
        // gbuffers_basic writes the star's own.
        let source = if program == "gbuffers_skybasic" {
            [fog[0], fog[1], fog[2]]
        } else {
            [brightness; 3]
        };
        let added = |under: [f32; 4], stars: f32| -> [f32; 4] {
            std::array::from_fn(|c| {
                if c < 3 {
                    (under[c] + stars * source[c] * brightness).min(1.)
                } else {
                    under[c]
                }
            })
        };
        let (mut lit, mut single, mut overlapping) = (0, 0, 0);
        for (texel, under) in albedo[above_horizon..].iter().zip(&dark[above_horizon..]) {
            if distance(*texel, *under) > 0.0005 {
                lit += 1;
                single += usize::from(distance(*texel, added(*under, 1.)) < 0.002);
                overlapping += usize::from(distance(*texel, added(*under, 2.)) < 0.002);
            }
        }
        let low = albedo[..below_horizon]
            .iter()
            .zip(&dark[..below_horizon])
            .filter(|(texel, under)| distance(**texel, **under) > 0.0005)
            .count();
        println!(
            "SEUS {program} stars: {lit} texels above the horizon, {single} hold fog + star, {overlapping} two stars; {low} below the horizon"
        );
        assert!(
            lit > 300,
            "Stars should cover texels above the horizon: {lit}"
        );
        assert_eq!(
            single + overlapping,
            lit,
            "Every star texel is the additive blend"
        );
        assert_eq!(low, 0, "No star is drawn below the horizon");
        // The additive blend also hits the sky program's second buffer. The
        // clamp leaves it as it was: the sky plane's (0, 0, 1, 1), or the
        // cleared white in the band where the far plane cuts the sky plane.
        if program == "gbuffers_skybasic" {
            let material = colors(&renderer, "color1_sky")?;
            let wrong = albedo[above_horizon..]
                .iter()
                .zip(&material[above_horizon..])
                .zip(&dark[above_horizon..])
                .filter(|((albedo, material), under)| {
                    distance(**albedo, **under) > 0.0005
                        && distance(**material, [0., 0., 1., 1.]) > 0.002
                        && distance(**material, [1.; 4]) > 0.002
                })
                .count();
            assert_eq!(wrong, 0, "The stars leave the material buffer as it was");
        }
    }

    // Noon has no stars and no fan.
    renderer.install_debug_shaders(&basic)?;
    renderer.set_environment(&terrain, 6000, 0., camera.position);
    renderer.update_camera(&camera);
    let fog = renderer.fog_color;
    let noon = colors(&renderer, "color0_sky")?;
    let noon_low = noon[..below_horizon]
        .iter()
        .filter(|texel| distance(**texel, fog) > 0.0005)
        .count();
    assert_eq!(
        noon_low, 0,
        "Below the horizon the noon sky is the fog colour"
    );
    let pipeline = renderer.prism_terrain.as_ref().unwrap();
    assert_eq!(pipeline.sky_counts(), (0, 0));

    // The sunset fan: its centre is on the horizon toward the sun's side, and
    // its rim rises 40 times its alpha. Probe a quarter of the way up.
    let (time, color) = (11_500..13_500)
        .step_by(25)
        .filter_map(|time| {
            let angle = crate::lighting::celestial_angle(time, 0);
            Some((time, angle, crate::sky::sunrise_color(angle)?))
        })
        .max_by(|a, b| a.2[3].total_cmp(&b.2[3]))
        .map(|(time, angle, color)| ((time, angle), color))
        .context("No sunset colour")?;
    let (time, angle) = time;
    let flip = if angle > 0.5 { -1. } else { 1. };
    let alpha = color[3];
    let probe = Vec3::new(0., 40. * alpha * 0.25, flip * 105.);
    let camera = facing(Vec3::new(0., 0.05, flip));
    for (candidate, program) in [(&basic, "gbuffers_basic"), (&full, "gbuffers_skybasic")] {
        renderer.install_debug_shaders(candidate)?;
        renderer.set_environment(&terrain, time, 0., camera.position);
        renderer.update_camera(&camera);
        let fog = renderer.fog_color;
        renderer
            .capture_image()?
            .save(evidence.join(format!("seus-sunset-fan-{program}.png")))?;
        let got = texel(
            &renderer,
            "color0_sky",
            pixel_of(&renderer, &camera, eye + probe),
        )?;
        // GL_SRC_ALPHA, GL_ONE_MINUS_SRC_ALPHA with the fan's interpolated alpha.
        let blend = alpha * 0.75;
        let expected: [f32; 4] = if program == "gbuffers_basic" {
            std::array::from_fn(|c| {
                if c < 3 {
                    fog[c] * (1. - blend) + color[c] * blend
                } else {
                    1.
                }
            })
        } else {
            // SEUS's sky program writes the fog colour, so the fan is invisible.
            fog
        };
        println!(
            "SEUS {program} sunset fan at {time}: alpha {alpha:.3}, colour {got:?}, expected {expected:?}"
        );
        assert!(alpha > 0.5, "The fixture needs a strong fan");
        assert!(distance(got, expected) < 0.02, "{program}: fan colour");
        // Below the horizon the fan is cut.
        let under = texel(
            &renderer,
            "color0_sky",
            pixel_of(&renderer, &camera, eye + Vec3::new(0., -6., flip * 105.)),
        )?;
        assert!(
            distance(under, fog) < 0.002,
            "{program}: nothing below the horizon"
        );
    }
    Ok(())
}

#[test]
#[ignore = "GPU/converter: set OXIDE_TEST_SEUS_ZIP to a local SEUS V11 archive"]
fn seus_shadow_directives() -> Result<()> {
    use crate::entities::{Entities, Kind, Update};
    let archive = std::env::var_os("OXIDE_TEST_SEUS_ZIP")
        .map(PathBuf::from)
        .context("Set OXIDE_TEST_SEUS_ZIP to a local SEUS V11 archive")?;
    let evidence = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/prism-gameplay");
    std::fs::create_dir_all(&evidence)?;
    let settings = r#"{"terrain_pipeline":true}"#;
    let fixture = |label: &str, appends: &[(&str, &str)]| {
        load_fixture(&archive, &evidence, label, &[], settings, appends, &[])
    };
    // SEUS declares shadowDistance = 120 in composite1.fsh; the constants
    // under test go beside it.
    let plain = fixture("directives", &[])?;
    let terrain_mul = fixture(
        "directives-terrain",
        &[(
            "composite1.fsh",
            "\nconst float shadowDistanceRenderMul = 0.1;\n",
        )],
    )?;
    let entity_mul = fixture(
        "directives-entity",
        &[(
            "composite1.fsh",
            "\nconst float shadowDistanceRenderMul = 1.0;\nconst float entityShadowDistanceMul = 0.1;\n",
        )],
    )?;
    let player_only = fixture(
        "directives-player",
        &[(
            "shaders.properties",
            "\nshadowEntities=false\nshadowPlayer=true\n",
        )],
    )?;
    let unculled = fixture(
        "directives-unculled",
        &[("shaders.properties", "\nshadow.culling=false\n")],
    )?;
    let shadow = |candidate: &crate::debug_shaders::Candidate| {
        let shadow = &candidate.terrain.as_ref().expect("terrain pack").shadow;
        (
            shadow.terrain_range,
            shadow.entity_range,
            shadow.draw_entities,
            shadow.draw_player,
        )
    };
    // Without a multiplier there is no box: the caster planes alone cull.
    assert_eq!(shadow(&plain), (None, None, true, false));
    assert_eq!(shadow(&terrain_mul), (Some(12.), Some(12.), true, false));
    assert_eq!(shadow(&entity_mul), (Some(120.), Some(12.), true, false));
    assert_eq!(shadow(&player_only), (None, None, false, true));
    let planes = |candidate: &crate::debug_shaders::Candidate| {
        candidate.terrain.as_ref().unwrap().shadow.plane_culling
    };
    assert!(planes(&plain) && planes(&terrain_mul));
    let signless = fixture(
        "directives-signless",
        &[("shaders.properties", "\nshadowBlockEntities=false\n")],
    )?;
    let block_entities = |candidate: &crate::debug_shaders::Candidate| {
        candidate
            .terrain
            .as_ref()
            .unwrap()
            .shadow
            .draw_block_entities
    };
    assert!(block_entities(&plain) && !block_entities(&signless));
    assert!(
        shadow(&unculled).0.is_none() && !planes(&unculled),
        "shadow.culling=false culls nothing"
    );
    let sun_rotation = plain.terrain.as_ref().unwrap().shadow.sun_rotation;

    let time = 9000;
    let light = light_direction(time, sun_rotation);
    let atlas = Atlas::load(None, true)?;
    let mut renderer = pollster::block_on(Renderer::new_with_backend(
        None,
        &Mesh::default(),
        &atlas,
        (256, 192),
        GraphicsBackend::Vulkan,
        false,
    ))?;
    let sunlight = |renderer: &Renderer| -> Result<Vec<[u8; 4]>> {
        renderer.capture_image()?;
        let pipeline = renderer
            .prism_terrain
            .as_ref()
            .context("Terrain pipeline")?;
        shadow::read_32bit_texels(
            &renderer.device,
            &renderer.queue,
            renderer.device.create_command_encoder(&Default::default()),
            pipeline.debug_sunlight.as_ref().context("Sunlight")?,
        )
    };

    // Terrain: a ceiling 40 blocks up along the light is outside a 12 block
    // box around the camera; a single block 6 up is inside it, and clear of
    // the line of sight to the probe.
    let probe = Vec3::new(8., 61., 8.);
    let mut camera = Camera::new(&platform(false));
    camera.look_at(probe + Vec3::new(0., 9., 1.5), probe);
    let scene = |rise: f32, half: i32| {
        let mut terrain = platform(false);
        let centre = (probe + light * (rise / light.y)).floor().as_ivec3();
        let mut chunks = std::collections::BTreeSet::from([(0, 0)]);
        for dx in -half..=half {
            for dz in -half..=half {
                let block = centre + IVec3::new(dx, 0, dz);
                let key = (block.x.div_euclid(16), block.z.div_euclid(16));
                terrain
                    .chunks
                    .get_or_insert_with(key, crate::chunk::Chunk::new);
                terrain.set_remote_block(block, crate::block::STONE, 0);
                chunks.insert(key);
            }
        }
        (terrain, chunks)
    };
    let (px, py) = pixel_of(&renderer, &camera, probe);
    let at = ((192 - 1 - py) * 256 + px) as usize;
    for (candidate, label, far_casts) in [
        (&plain, "no multiplier", true),
        (&terrain_mul, "shadowDistanceRenderMul 0.1", false),
    ] {
        renderer.install_debug_shaders(candidate)?;
        let mut lit = Vec::new();
        for (rise, half) in [(6., 0), (40., 2)] {
            let (terrain, chunks) = scene(rise, half);
            renderer.clear_world();
            for &key in &chunks {
                renderer.replace_chunk(key, &Mesh::build_chunk(&terrain, key));
            }
            renderer.set_environment(&terrain, time, 0., camera.position);
            renderer.update_camera(&camera);
            lit.push(sunlight(&renderer)?[at][0]);
        }
        println!(
            "SEUS {label}: sunlight under a caster 6 blocks up {}, 40 blocks up {}",
            lit[0], lit[1]
        );
        assert!(lit[0] < 64, "{label}: a caster inside the box must cast");
        assert_eq!(lit[1] < 64, far_casts, "{label}: the far caster");
    }

    // Entities: a pig two blocks above the platform, seen from near and far.
    let terrain = platform(false);
    renderer.clear_world();
    renderer.replace_chunk((0, 0), &Mesh::build_chunk(&terrain, (0, 0)));
    let now = std::time::Instant::now();
    let mut entities = Entities::default();
    entities.apply(
        Update::Spawn {
            id: 1,
            kind: Kind::Mob(90),
            position: DVec3::new(8., 63., 8.),
            yaw: 0.,
            pitch: 0.,
            metadata: Default::default(),
        },
        now,
    )?;
    let view = |eye: Vec3| {
        let mut camera = Camera::new(&terrain);
        camera.look_at(eye, Vec3::new(8., 61., 8.));
        camera
    };
    let cast = |renderer: &mut Renderer,
                candidate: &crate::debug_shaders::Candidate,
                camera: &Camera,
                shadow_only: bool|
     -> Result<usize> {
        let origin = camera.precise_position();
        let pig = crate::entity_mesh::build_world_view(
            &entities,
            now,
            0.,
            Some(&terrain),
            origin,
            camera.forward(),
        );
        renderer.install_debug_shaders(candidate)?;
        renderer.set_environment(&terrain, 4000, 0., camera.position);
        renderer.replace_relative_entities(&Mesh::default(), origin);
        renderer.replace_prism_shadow_only(&Mesh::default());
        renderer.update_camera(camera);
        let albedo = |renderer: &Renderer| -> Result<Vec<[f32; 4]>> {
            let pipeline = renderer
                .prism_terrain
                .as_ref()
                .context("Terrain pipeline")?;
            read_colors(renderer, &pipeline.debug_attachments["color0_sky"])
        };
        let without = sunlight(renderer)?;
        let bare = albedo(renderer)?;
        if shadow_only {
            renderer.replace_prism_shadow_only(&pig);
        } else {
            renderer.replace_relative_entities(&pig, origin);
        }
        let with = sunlight(renderer)?;
        let covered = albedo(renderer)?;
        renderer.replace_prism_shadow_only(&Mesh::default());
        // Ground texels only: the pig's own body is shaded by its facing.
        Ok(with
            .iter()
            .zip(&without)
            .zip(bare.iter().zip(&covered))
            .filter(|((with, without), (bare, covered))| {
                bare == covered && with[0] < without[0] && without[0] > 64
            })
            .count())
    };
    // 6 blocks from the pig on its largest axis, then 18.
    let (near, far) = (view(Vec3::new(8., 68., 14.)), view(Vec3::new(8., 80., 26.)));
    let counts = [
        cast(&mut renderer, &plain, &near, false)?,
        cast(&mut renderer, &plain, &far, false)?,
        cast(&mut renderer, &entity_mul, &near, false)?,
        cast(&mut renderer, &entity_mul, &far, false)?,
    ];
    println!(
        "SEUS entity shadow texels on the ground: no multiplier near {} far {}; entityShadowDistanceMul 0.1 near {} far {}",
        counts[0], counts[1], counts[2], counts[3]
    );
    assert!(
        counts[0] > 40 && counts[1] > 10,
        "Without a multiplier the pig casts at both ranges"
    );
    assert!(
        counts[2] > 40,
        "Inside the 12 block entity box the pig casts"
    );
    assert_eq!(
        counts[3], 0,
        "Outside the 12 block entity box the pig casts nothing"
    );

    // shadowEntities=false with shadowPlayer=true: only the player's body.
    let as_entity = cast(&mut renderer, &player_only, &near, false)?;
    let as_player = cast(&mut renderer, &player_only, &near, true)?;
    println!(
        "SEUS player-only shadows: {as_entity} texels from an entity, {as_player} from the player's body"
    );
    assert_eq!(as_entity, 0, "Other entities cast nothing");
    assert!(as_player > 40, "The player's body still casts");
    assert!(
        renderer.prism_needs_own_shadow(true),
        "Third person needs the body mesh too"
    );
    renderer.install_debug_shaders(&plain)?;
    assert!(!renderer.prism_needs_own_shadow(true));
    assert!(renderer.prism_needs_own_shadow(false));
    Ok(())
}

/// The block outline, name tags and sign text have no pack program in Beta's
/// era of loaders that Oxide follows here. They draw with Oxide's own shaders
/// over the pack's image and must still obey the pack's depth: what Beta draws
/// before water tests the opaque depth, what it draws after it the depth with
/// water in it.
#[test]
#[ignore = "GPU/converter: set OXIDE_TEST_SEUS_ZIP to a local SEUS V11 archive"]
fn seus_outline_names_and_sign_text() -> Result<()> {
    use crate::{
        effects::Effects,
        entities::{Entities, Kind, Update},
        targeting::BlockHit,
    };
    let archive = std::env::var_os("OXIDE_TEST_SEUS_ZIP")
        .map(PathBuf::from)
        .context("Set OXIDE_TEST_SEUS_ZIP to a local SEUS V11 archive")?;
    let evidence = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/prism-gameplay");
    std::fs::create_dir_all(&evidence)?;
    let candidate = load_without(&archive, &evidence, "outline", &[])?;
    let atlas = Atlas::load(None, true)?;
    let widths = &atlas.ui.glyph_widths;
    let mut terrain = platform(true);
    let mut renderer = pollster::block_on(Renderer::new_with_backend(
        None,
        &Mesh::default(),
        &atlas,
        (256, 192),
        GraphicsBackend::Vulkan,
        false,
    ))?;
    renderer.replace_chunk((0, 0), &Mesh::build_chunk(&terrain, (0, 0)));
    let mut camera = Camera::new(&terrain);
    camera.look_at(Vec3::new(7.5, 62.5, 1.), Vec3::new(7.5, 62.5, 7.));
    let origin = camera.precise_position();
    renderer.replace_relative_entities(&Mesh::default(), origin);
    renderer.set_environment(&terrain, 6000, 0., camera.position);
    renderer.install_debug_shaders(&candidate)?;
    renderer.update_camera(&camera);
    let baseline = renderer.capture_image()?;

    // The outline of a block on the pillar's near face, then of one inside it.
    let effects = Effects::new(None, None, false);
    let outline = |terrain: &crate::terrain::Terrain, pos: IVec3, forward: Vec3| -> Mesh {
        let (id, meta) = terrain.block_state(pos);
        let hit = BlockHit {
            pos,
            face: 2,
            state: (id, meta),
            bounds: crate::shapes::selection(pos, id, meta).unwrap(),
            distance: 5.,
        };
        effects.build(terrain, Some(hit), None, forward)
    };
    // SEUS V11 has no gbuffers_line: the hook falls to gbuffers_basic, which
    // draws the outline into the albedo before the composites.
    for pass in [
        crate::debug_shaders::terrain_pack::LINES,
        crate::debug_shaders::terrain_pack::LINES_EARLY,
    ] {
        assert_eq!(pass_program(&candidate, pass), Some("gbuffers_basic"));
    }
    assert!(renderer.prism_terrain.as_ref().unwrap().runs_line_program());
    renderer.replace_effects(&outline(&terrain, IVec3::new(7, 62, 6), camera.forward()));
    let outlined = renderer.capture_image()?;
    let outline_pixels = changed(&baseline, &outlined);
    assert!(
        outline_pixels > 60,
        "Expected the outline on the pillar's near face, found {outline_pixels} pixels"
    );
    // Beta's outline is black at 0.4 alpha: it can only darken.
    outlined.save(evidence.join("seus-outline.png"))?;
    let brightened: Vec<i32> = baseline
        .pixels()
        .zip(outlined.pixels())
        .flat_map(|(a, b)| (0..3).map(move |i| i32::from(b[i]) - i32::from(a[i])))
        .filter(|rise| *rise > 0)
        .collect();
    println!(
        "SEUS outline: {} channels brightened, by at most {:?}",
        brightened.len(),
        brightened.iter().max()
    );
    assert!(
        brightened.iter().all(|rise| *rise <= 8),
        "The outline must only darken the pack's image"
    );
    renderer.replace_effects(&outline(&terrain, IVec3::new(7, 62, 8), camera.forward()));
    assert_eq!(
        baseline,
        renderer.capture_image()?,
        "Terrain must hide the outline of a block behind the pillar's face"
    );
    renderer.replace_effects(&Mesh::default());

    // A name over a player in front of the pillar, then behind it.
    let now = std::time::Instant::now();
    let names = |z: f64| -> Result<(Mesh, Mesh)> {
        let mut entities = Entities::default();
        entities.apply(
            Update::Spawn {
                id: 1,
                kind: Kind::Player("Notch".into()),
                position: DVec3::new(7.5, 61., z),
                yaw: 0.,
                pitch: 0.,
                metadata: Default::default(),
            },
            now,
        )?;
        Ok(crate::nameplates::build(
            &entities,
            now,
            origin,
            camera.forward(),
            widths,
            false,
        ))
    };
    let (ghost, visible) = names(4.)?;
    assert!(!ghost.indices.is_empty() && !visible.indices.is_empty());
    renderer.replace_labels(&ghost, &visible);
    let named = renderer.capture_image()?;
    named.save(evidence.join("seus-name.png"))?;
    let name_pixels = changed(&baseline, &named);
    // The pack lights and tone-maps the name, so it is no longer pure white:
    // count the pixels it made clearly brighter than the pillar behind it.
    let brighter = |image: &image::RgbaImage| {
        baseline
            .pixels()
            .zip(image.pixels())
            .filter(|(a, b)| (0..3).all(|i| b[i] >= a[i].saturating_add(60)))
            .count()
    };
    assert!(
        name_pixels > 150 && brighter(&named) > 20,
        "Expected the name in front of the pillar: {name_pixels} pixels changed, {} brighter",
        brighter(&named)
    );
    assert!(
        renderer
            .prism_terrain
            .as_ref()
            .unwrap()
            .runs_label_program()
            && renderer.prism_labels.is_some(),
        "The pack's entity program draws the name"
    );
    named.save(evidence.join("seus-name.png"))?;
    let (ghost, visible) = names(11.)?;
    renderer.replace_labels(&Mesh::default(), &visible);
    assert_eq!(
        baseline,
        renderer.capture_image()?,
        "Terrain must hide the name of a player behind the pillar"
    );
    // RenderLiving.renderLivingLabel draws a faint copy with no depth test.
    renderer.replace_labels(&ghost, &visible);
    let through = renderer.capture_image()?;
    let ghost_pixels = changed(&baseline, &through);
    assert!(
        ghost_pixels > 10 && brighter(&through) == 0,
        "Expected only the faint name through the pillar: {ghost_pixels} pixels changed, {} brighter",
        brighter(&through)
    );
    renderer.replace_labels(&Mesh::default(), &Mesh::default());
    assert_eq!(baseline, renderer.capture_image()?);

    // A lightning bolt in front of the pillar. SEUS V11 has no
    // gbuffers_lightning: the hook falls to the entity program, which draws
    // the bolt additively, so it can only brighten the albedo it writes.
    assert_eq!(
        pass_program(&candidate, crate::debug_shaders::terrain_pack::LIGHTNING),
        Some("gbuffers_entities")
    );
    let mut bolt = Mesh::default();
    crate::lightning::Strike::new(DVec3::new(7., 60., 4.), 7, now).append(&mut bolt, origin);
    assert!(!bolt.indices.is_empty());
    renderer.replace_lightning(&bolt);
    assert!(
        renderer.prism_lightning_mesh.count > 0 && renderer.lightning_mesh.count == 0,
        "The pack's program draws the whole bolt"
    );
    let struck = renderer.capture_image()?;
    struck.save(evidence.join("seus-lightning.png"))?;
    let bolt_pixels = changed(&baseline, &struck);
    assert!(bolt_pixels > 100, "Expected the bolt: {bolt_pixels} pixels");
    println!("SEUS lightning: {bolt_pixels} pixels changed");
    renderer.replace_lightning(&Mesh::default());
    assert_eq!(baseline, renderer.capture_image()?);

    // A wall sign on the pillar's near face, and the same sign on a block
    // behind the pillar.
    let lines = || {
        [
            "Oxide".to_string(),
            "WWWWWWWW".into(),
            "MMMMMMMM".into(),
            "####".into(),
        ]
    };
    let place = |terrain: &mut crate::terrain::Terrain, renderer: &mut Renderer, z: i32| {
        assert!(terrain.set_remote_block(IVec3::new(7, 62, z), crate::block::WALL_SIGN, 2));
        renderer.replace_chunk((0, 0), &Mesh::build_chunk(terrain, (0, 0)));
    };
    place(&mut terrain, &mut renderer, 5);
    renderer.update_sign_text(&terrain, &camera, widths);
    renderer.update_camera(&camera);
    let board = renderer.capture_image()?;
    assert!(changed(&baseline, &board) > 300, "Expected the sign board");
    // The fixture's sign skin is a red checker and its atlas is grey: with
    // the atlas bound for the board, nothing on the pillar is red.
    let red = |image: &image::RgbaImage| {
        image
            .pixels()
            .filter(|p| p[0] > p[1].saturating_add(15) && p[0] > p[2].saturating_add(8))
            .count()
    };
    assert_eq!(red(&baseline), 0);
    let board_pixels = red(&board);
    assert!(
        board_pixels > 150,
        "The sign board must read its own image, found {board_pixels} red pixels"
    );
    let pipeline = renderer
        .prism_terrain
        .as_ref()
        .context("Terrain pipeline")?;
    assert_eq!(
        pipeline.debug_block_sheets(),
        [1, 1],
        "The terrain and shadow programs are each bound to the sign's image"
    );
    terrain.update_sign(IVec3::new(7, 62, 5), lines());
    renderer.update_sign_text(&terrain, &camera, widths);
    let written = renderer.capture_image()?;
    let text_pixels = changed(&board, &written);
    assert!(
        text_pixels > 20,
        "Expected text on the sign, found {text_pixels} pixels"
    );
    // Sign text is black.
    // The pack's own filters run over the text, and next to a black glyph
    // they were seen to lift a channel by up to 3 levels, varying by run.
    // The text itself is far darker than that.
    let rise = board
        .pixels()
        .zip(written.pixels())
        .flat_map(|(a, b)| (0..3).map(move |i| i32::from(b[i]) - i32::from(a[i])))
        .max()
        .unwrap_or(0);
    let fall = board
        .pixels()
        .zip(written.pixels())
        .flat_map(|(a, b)| (0..3).map(move |i| i32::from(a[i]) - i32::from(b[i])))
        .max()
        .unwrap_or(0);
    assert!(fall > 40, "The text must darken the board: {fall}");
    assert!(
        rise <= 8,
        "Sign text must only darken the board, but a channel rose by {rise}"
    );
    written.save(evidence.join("seus-sign-text.png"))?;
    assert!(terrain.set_remote_block(IVec3::new(7, 62, 12), crate::block::STONE, 0));
    place(&mut terrain, &mut renderer, 11);
    renderer.update_sign_text(&terrain, &camera, widths);
    let before = renderer.capture_image()?;
    terrain.update_sign(IVec3::new(7, 62, 11), lines());
    renderer.update_sign_text(&terrain, &camera, widths);
    assert_eq!(
        renderer.stats.sign_text_batches, 1,
        "Both signs are in the one chunk's text mesh"
    );
    assert_eq!(
        before,
        renderer.capture_image()?,
        "Terrain must hide sign text behind the pillar"
    );

    // Water over the floor. From above it, Beta draws the outline after the
    // water, which hides the outline of a block below the surface. With the
    // eye in water Beta draws it first.
    let mut terrain = platform(true);
    let blocks = std::sync::Arc::make_mut(terrain.chunks.get_mut(&(0, 0)).unwrap());
    for x in 9..16 {
        for z in 3..14 {
            for y in 61..64 {
                blocks.set_block(IVec3::new(x, y, z), crate::block::WATER_STILL, 0);
            }
        }
    }
    renderer.replace_chunk((0, 0), &Mesh::build_chunk(&terrain, (0, 0)));
    renderer.update_sign_text(&terrain, &camera, widths);
    camera.look_at(Vec3::new(12., 69., 1.), Vec3::new(12., 62.5, 8.));
    let origin = camera.precise_position();
    renderer.replace_relative_entities(&Mesh::default(), origin);
    renderer.set_environment(&terrain, 6000, 0., camera.position);
    renderer.update_water(&camera);
    renderer.update_camera(&camera);
    let water = renderer.capture_image()?;
    let floor = outline(&terrain, IVec3::new(12, 60, 8), camera.forward());
    renderer.replace_effects(&floor);
    assert_eq!(
        water,
        renderer.capture_image()?,
        "Water must hide the outline of a block below it"
    );
    renderer.underwater = true;
    let submerged = changed(&water, &renderer.capture_image()?);
    assert!(
        submerged > 30,
        "With the eye in water the outline is drawn before it, found {submerged} pixels"
    );
    renderer.underwater = false;

    // Rain and a lightning bolt over the water, which no other test puts
    // together: both go through pack programs after the translucent pass
    // and before it, and the frame still draws.
    renderer.replace_effects(&Mesh::default());
    renderer.update_camera(&camera);
    let dry = renderer.capture_image()?;
    let still = changed(&dry, &renderer.capture_image()?);
    renderer.set_environment(&terrain, 6000, 1., camera.position);
    renderer.update_camera(&camera);
    assert!(
        renderer.prism_weather.is_some(),
        "The pack's weather program draws the rain"
    );
    let rained = renderer.capture_image()?;
    let rain_over_water = changed(&dry, &rained);
    let mut bolt = Mesh::default();
    crate::lightning::Strike::new(DVec3::new(12., 61., 8.), 7, now).append(&mut bolt, origin);
    renderer.replace_lightning(&bolt);
    let stormy = renderer.capture_image()?;
    stormy.save(evidence.join("seus-storm-over-water.png"))?;
    let bolt_over_water = changed(&rained, &stormy);
    println!(
        "SEUS storm over water: {still} pixels differ between two still frames, {rain_over_water} with rain, {bolt_over_water} more with a bolt"
    );
    assert!(rain_over_water > still + 2000 && bolt_over_water > 500);
    renderer.replace_lightning(&Mesh::default());
    renderer.set_environment(&terrain, 6000, 0., camera.position);
    renderer.update_camera(&camera);

    // The screen overlays draw over the pack's image as they do natively:
    // water halves the image and adds its tint, a block blacks it out.
    renderer.replace_effects(&Mesh::default());
    let wet = crate::view_overlays::Overlays {
        underwater: true,
        brightness: 1.,
        eye_light: 1.,
        ..Default::default()
    };
    renderer.update_view_overlays(wet, false);
    renderer.update_camera(&camera);
    let base = renderer.capture_image()?;
    renderer.update_view_overlays(wet, true);
    renderer.update_camera(&camera);
    let overlaid = renderer.capture_image()?;
    // The fixture's stand-in water sheet is mostly clear, so count pixels.
    let water_pixels = changed(&base, &overlaid);
    assert!(
        water_pixels > 1000,
        "The underwater overlay must draw over the pack image, found {water_pixels} pixels"
    );
    renderer.update_view_overlays(
        crate::view_overlays::Overlays {
            inside: Some(1),
            brightness: 1.,
            eye_light: 1.,
            ..Default::default()
        },
        true,
    );
    let inside = renderer.capture_image()?;
    assert!(inside.get_pixel(128, 96).0[..3].iter().all(|v| *v <= 26));
    println!(
        "SEUS native overlays: {outline_pixels} outline, {name_pixels} name, {ghost_pixels} \
         ghost name, {text_pixels} sign text, {submerged} submerged outline, {water_pixels} water overlay pixels"
    );
    Ok(())
}

#[test]
#[ignore = "GPU/converter: set OXIDE_TEST_SEUS_ZIP to a local SEUS V11 archive"]
fn seus_spider_eyes_use_pack_program() -> Result<()> {
    use crate::debug_shaders::terrain_pack::SPIDER_EYES;
    use crate::entities::{Entities, Kind, Update};
    let archive = std::env::var_os("OXIDE_TEST_SEUS_ZIP")
        .map(PathBuf::from)
        .context("Set OXIDE_TEST_SEUS_ZIP to a local SEUS V11 archive")?;
    let evidence = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/prism-gameplay");
    std::fs::create_dir_all(&evidence)?;
    let candidate = load_without(&archive, &evidence, "spider-eyes", &[])?;
    // SEUS V11 has no gbuffers_spidereyes: the hook falls to gbuffers_textured.
    assert_eq!(
        pass_program(&candidate, SPIDER_EYES),
        Some("gbuffers_textured")
    );

    let terrain = platform(false);
    let mut atlas = Atlas::load(None, true)?;
    // An opaque body, and eyes on every fourth texel: the rest is clear, as
    // most of mob/spider_eyes.png is.
    for pixel in atlas.skins[crate::assets::Skin::Spider as usize].pixels_mut() {
        *pixel = image::Rgba([90, 70, 60, 255]);
    }
    for (x, y, pixel) in
        atlas.skins[crate::assets::Skin::SpiderEyes as usize].enumerate_pixels_mut()
    {
        *pixel = if (x + y) % 4 == 0 {
            image::Rgba([255, 40, 40, 255])
        } else {
            image::Rgba([0; 4])
        };
    }
    let mut renderer = pollster::block_on(Renderer::new_with_backend(
        None,
        &Mesh::default(),
        &atlas,
        (320, 240),
        GraphicsBackend::Vulkan,
        false,
    ))?;
    renderer.replace_chunk((0, 0), &Mesh::build_chunk(&terrain, (0, 0)));
    let mut camera = Camera::new(&terrain);
    camera.look_at(Vec3::new(8., 63., 11.), Vec3::new(8., 61.5, 8.));
    let origin = camera.precise_position();
    let now = std::time::Instant::now();
    let mut entities = Entities::default();
    entities.apply(
        Update::Spawn {
            id: 1,
            kind: Kind::Mob(52),
            position: DVec3::new(8., 61., 8.),
            yaw: 0.,
            pitch: 0.,
            metadata: Default::default(),
        },
        now,
    )?;
    let spider = |alpha: f32| {
        let mut mesh = crate::entity_mesh::build_world_view(
            &entities,
            now,
            0.,
            Some(&terrain),
            origin,
            camera.forward(),
        );
        // The alpha RenderSpider works out from the spider's brightness.
        for vertex in &mut mesh.vertices {
            if vertex.mode == 48. {
                vertex.tint = [alpha; 3];
            }
        }
        mesh
    };
    renderer.set_environment(&terrain, 18000, 0., camera.position);
    renderer.install_debug_shaders(&candidate)?;
    assert!(
        renderer
            .prism_terrain
            .as_ref()
            .unwrap()
            .pass_names()
            .contains(&SPIDER_EYES)
    );
    let buffer = |renderer: &Renderer, name: &str| -> Result<Vec<[f32; 4]>> {
        renderer.capture_image()?;
        let pipeline = renderer
            .prism_terrain
            .as_ref()
            .context("Terrain pipeline")?;
        read_colors(renderer, &pipeline.debug_attachments[name])
    };
    let differing = |a: &[[f32; 4]], b: &[[f32; 4]]| {
        a.iter()
            .zip(b)
            .filter(|(a, b)| distance(**a, **b) > 0.004)
            .count()
    };
    // In the dark the eyes are half opaque. With Iris's state for this
    // program (additive, clear texels dropped) SEUS's program adds the eye
    // texels to the albedo and touches its material only where the eyes are,
    // not over the whole model as Beta's state did.
    renderer.replace_relative_entities(&spider(0.5), origin);
    renderer.update_camera(&camera);
    let batches = renderer
        .prism_entity_batches
        .as_ref()
        .context("The spider should be sorted for the pack programs")?;
    assert!(!batches.eyes.is_empty(), "The eyes go to the pack program");
    assert!(
        batches.native.is_empty(),
        "No spider triangle is left to the native writer"
    );
    let albedo = buffer(&renderer, "color0_sky")?;
    let material = buffer(&renderer, "color1_sky")?;
    renderer
        .capture_image()?
        .save(evidence.join("seus-spider-eyes.png"))?;
    let eyes = std::mem::take(&mut renderer.prism_entity_batches.as_mut().unwrap().eyes);
    let bare_albedo = buffer(&renderer, "color0_sky")?;
    let bare_material = buffer(&renderer, "color1_sky")?;
    renderer.prism_entity_batches.as_mut().unwrap().eyes = eyes;
    let eye_texels = differing(&albedo, &bare_albedo);
    let model_texels = differing(&material, &bare_material);
    assert!(
        eye_texels > 20,
        "The eyes must show in the dark: {eye_texels}"
    );
    assert!(
        model_texels > 0 && model_texels <= eye_texels,
        "The program's material is confined to the eyes: {model_texels} of {eye_texels}"
    );
    // Additive: no eye texel is darker than the spider under it.
    assert!(
        albedo
            .iter()
            .zip(&bare_albedo)
            .all(|(eyes, bare)| (0..3).all(|i| eyes[i] >= bare[i] - 0.004)),
        "The eyes only add light"
    );
    // In full light the alpha is below SEUS's own 0.1 step: no eye texel.
    renderer.replace_relative_entities(&spider(0.05), origin);
    let lit = buffer(&renderer, "color0_sky")?;
    let lit_eyes = differing(&lit, &bare_albedo);
    assert_eq!(lit_eyes, 0, "A lit spider's eyes do not show");
    println!(
        "SEUS spider eyes: {eye_texels} eye texels in the dark, {model_texels} material texels, \
         {lit_eyes} in the light"
    );
    Ok(())
}

/// A pack Oxide owns whose programs write what they are given: the block ID
/// and metadata, the tangent, the material maps, the entity ID and the
/// uniforms no other test reads back.
fn id_probe_pack(root: &Path) -> Result<PathBuf> {
    use std::io::Write;
    let path = root.join(format!("owned-id-probe-{}.zip", std::process::id()));
    let fullscreen = "#version 120\nvarying vec2 uv;\n\
        void main(){uv=gl_MultiTexCoord0.xy;gl_Position=ftransform();}";
    let terrain_vertex = "#version 120\nattribute vec4 mc_Entity;attribute vec4 at_tangent;\n\
        varying vec2 uv;varying vec4 ids;varying vec4 tangent;\n\
        void main(){uv=gl_MultiTexCoord0.xy;\n\
        ids=vec4(mc_Entity.x/255.0,mc_Entity.z/255.0,0.0,1.0);\n\
        tangent=vec4(at_tangent.xyz*0.5+0.5,at_tangent.w);gl_Position=ftransform();}";
    let terrain_fragment = "#version 120\nuniform sampler2D normals;uniform sampler2D specular;\n\
        varying vec2 uv;varying vec4 ids;varying vec4 tangent;\n\
        /* DRAWBUFFERS:0123 */\n\
        void main(){gl_FragData[0]=ids;gl_FragData[1]=texture2D(normals,uv);\n\
        gl_FragData[2]=texture2D(specular,uv);gl_FragData[3]=tangent;}";
    let entity_fragment = "#version 120\nuniform int entityId;varying vec2 uv;\n\
        /* DRAWBUFFERS:0 */\n\
        void main(){gl_FragData[0]=vec4(float(entityId)/255.0,0.0,1.0,1.0);}";
    let composite = "#version 120\nuniform int heldItemId;uniform bool hideGUI;\n\
        uniform vec4 lightningBoltPosition;uniform vec3 playerLookVector;varying vec2 uv;\n\
        /* DRAWBUFFERS:45 */\n\
        void main(){gl_FragData[0]=vec4(float(heldItemId)/255.0,hideGUI?1.0:0.0,\n\
        lightningBoltPosition.w,playerLookVector.y*0.5+0.5);\n\
        gl_FragData[1]=vec4(lightningBoltPosition.xyz/32.0+0.5,1.0);}";
    let final_fragment = "#version 120\nuniform sampler2D colortex0;varying vec2 uv;\n\
        void main(){gl_FragColor=vec4(texture2D(colortex0,uv).rgb,1.0);}";
    let mut zip = zip::ZipWriter::new(std::fs::File::create(&path)?);
    for (name, body) in [
        ("shaders/gbuffers_terrain.vsh", terrain_vertex),
        ("shaders/gbuffers_terrain.fsh", terrain_fragment),
        ("shaders/gbuffers_entities.vsh", fullscreen),
        ("shaders/gbuffers_entities.fsh", entity_fragment),
        ("shaders/composite.vsh", fullscreen),
        ("shaders/composite.fsh", composite),
        ("shaders/final.vsh", fullscreen),
        ("shaders/final.fsh", final_fragment),
        (
            "shaders/block.properties",
            "block.100=minecraft:grass_block\nblock.101=wool:14\nblock.102=minecraft:wool\n\
             block.103=minecraft:wheat:age=7\n",
        ),
        ("shaders/entity.properties", "entity.40=minecraft:pig\n"),
        ("shaders/item.properties", "item.60=minecraft:torch\n"),
    ] {
        zip.start_file(name, zip::write::SimpleFileOptions::default())?;
        zip.write_all(body.as_bytes())?;
    }
    zip.finish()?;
    // No settings file: a pack lights the world without one.
    Ok(path)
}

/// What a pack's shaders are handed for the IDs its `*.properties` map, the
/// texture pack's material maps, the tangent, and the uniforms Oxide fills
/// from the game: each is written to an attachment and read back.
#[test]
#[cfg_attr(
    not(target_os = "linux"),
    ignore = "GPU: unattended shader tests run on Linux/Vulkan only"
)]
fn pack_reads_ids_material_maps_and_uniforms() -> Result<()> {
    use crate::entities::{Entities, Kind, Update};
    let Some(_turn) =
        super::super::prism_tests::can_run("pack_reads_ids_material_maps_and_uniforms")
    else {
        return Ok(());
    };
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/shaderpack-tests");
    std::fs::create_dir_all(&root)?;
    let archive = id_probe_pack(&root)?;
    let candidate = crate::debug_shaders::load(&archive, 0);
    let _ = std::fs::remove_file(&archive);
    let candidate = candidate?;
    assert!(candidate.terrain.is_some(), "{}", candidate.note);

    // Stone, with one block each of what the pack's block.properties tells
    // apart: by name, by legacy metadata, and by a state that is metadata.
    let mut terrain = platform(false);
    let blocks: [(i32, u8, u8, [u8; 2]); 5] = [
        (3, crate::block::GRASS, 0, [100, 0]),
        (5, crate::block::WOOL, 14, [101, 14]),
        (7, crate::block::WOOL, 3, [102, 3]),
        (9, crate::block::STONE, 0, [1, 0]),
        (11, crate::block::WOOL, 0, [102, 0]),
    ];
    {
        let chunk = terrain.chunks.get_mut(&(0, 0)).context("Fixture chunk")?;
        let chunk = std::sync::Arc::get_mut(chunk).context("Fixture chunk owner")?;
        for (x, id, metadata, _) in blocks {
            chunk.set_block(IVec3::new(x, 60, 8), id, metadata);
        }
    }
    let mut atlas = Atlas::load(None, true)?;
    let (width, height) = atlas.pixels.dimensions();
    let (normal, specular) = ([200, 100, 50, 255], [30, 60, 90, 128]);
    atlas.material_maps = [normal, specular].map(|color| {
        Some(image::RgbaImage::from_pixel(
            width,
            height,
            image::Rgba(color),
        ))
    });
    let mut renderer = pollster::block_on(Renderer::new_with_backend(
        None,
        &Mesh::default(),
        &atlas,
        (320, 240),
        GraphicsBackend::Vulkan,
        false,
    ))?;
    renderer.replace_chunk((0, 0), &Mesh::build_chunk(&terrain, (0, 0)));
    let mut camera = Camera::new(&terrain);
    camera.look_at(Vec3::new(8., 68., 12.), Vec3::new(8., 61., 8.));
    renderer.set_environment(&terrain, 6000, 0., camera.position);
    renderer.install_debug_shaders(&candidate)?;
    let bolt = camera.precise_position() + DVec3::new(4., -8., -12.);
    renderer.prism_environment.held_item = u16::from(crate::block::TORCH);
    renderer.prism_environment.lightning = Some(bolt);
    renderer.set_prism_hud_hidden(true);
    renderer.update_camera(&camera);
    renderer.capture_image()?;
    let names: Vec<_> = renderer
        .prism_terrain
        .as_ref()
        .context("Terrain pipeline")?
        .debug_attachments
        .keys()
        .cloned()
        .collect();
    // The image a pass leaves colour buffer `index` in.
    let image = |index: usize, pass: &str| -> Result<String> {
        let name = format!("color{index}_{pass}");
        ensure!(names.contains(&name), "No image {name} among {names:?}");
        Ok(name)
    };
    let bytes = |color: [f32; 4]| color.map(|channel| (channel * 255.).round() as u8);

    for (x, _, _, [id, metadata]) in blocks {
        let pixel = pixel_of(&renderer, &camera, Vec3::new(x as f32 + 0.5, 61., 8.5));
        let ids = bytes(texel(&renderer, &image(0, "gbuffers_terrain")?, pixel)?);
        assert_eq!(
            [ids[0], ids[1]],
            [id, metadata],
            "mc_Entity at x {x}: {ids:?}"
        );
        assert_eq!(
            bytes(texel(&renderer, &image(1, "gbuffers_terrain")?, pixel)?),
            normal
        );
        assert_eq!(
            bytes(texel(&renderer, &image(2, "gbuffers_terrain")?, pixel)?),
            specular
        );
        // A top face's U axis is +X.
        let tangent = texel(&renderer, &image(3, "gbuffers_terrain")?, pixel)?;
        assert!(
            distance(tangent, [1., 0.5, 0.5, 1.]) < 0.01 && tangent[3] > 0.99,
            "at_tangent at x {x}: {tangent:?}"
        );
    }
    println!("Block IDs, metadata, material maps and tangents reach the terrain program");

    let uniforms = texel(&renderer, &image(4, "composite")?, (160, 120))?;
    let look = (Vec3::new(8., 61., 8.) - Vec3::new(8., 68., 12.)).normalize();
    assert_eq!(bytes(uniforms)[..3], [60, 255, 255], "{uniforms:?}");
    assert!(
        (uniforms[3] - (look.y * 0.5 + 0.5)).abs() < 0.01,
        "playerLookVector.y {} vs {}",
        uniforms[3],
        look.y * 0.5 + 0.5
    );
    let relative = texel(&renderer, &image(5, "composite")?, (160, 120))?;
    let expected = [4. / 32. + 0.5, -8. / 32. + 0.5, -12. / 32. + 0.5, 1.];
    assert!(distance(relative, expected) < 0.01, "{relative:?}");
    println!("heldItemId, hideGUI, lightningBoltPosition and playerLookVector are supplied");

    // A pig is the pack's entity 40; a cow, which it does not name, is 0.
    let origin = camera.precise_position();
    let now = std::time::Instant::now();
    for (kind, id) in [(90, 40u8), (92, 0), (90, 40)] {
        let mut entities = Entities::default();
        entities.apply(
            Update::Spawn {
                id: 1,
                kind: Kind::Mob(kind),
                position: DVec3::new(8., 61., 10.),
                yaw: 40.,
                pitch: 0.,
                metadata: Default::default(),
            },
            now,
        )?;
        let mob = crate::entity_mesh::build_world_view(
            &entities,
            now,
            0.,
            Some(&terrain),
            origin,
            camera.forward(),
        );
        renderer.replace_relative_entities(&mob, origin);
        // The pack's uniforms follow the entity mesh's origin from here.
        renderer.update_camera(&camera);
        renderer.capture_image()?;
        let colors = read_colors(
            &renderer,
            &renderer.prism_terrain.as_ref().unwrap().debug_attachments[&image(0, "entities")?],
        )?;
        // The entity program writes green 0 and blue 1: the terrain program
        // writes blue 0, and the sky has green.
        let drawn: Vec<_> = colors
            .iter()
            .filter(|color| color[2] > 0.99 && color[1] < 0.01)
            .collect();
        assert!(drawn.len() > 50, "The mob covers {} texels", drawn.len());
        assert!(
            drawn.iter().all(|color| bytes(**color)[0] == id),
            "entityId for mob {kind}: {:?}",
            drawn.first()
        );
    }
    println!("entityId follows entity.properties per mob");
    Ok(())
}

/// A pack Oxide owns that uses each shaders.properties setting that changes
/// how a program draws. Every program writes constants, so a wrong image, a
/// wrong size or a missing blend reads back as another number.
fn settings_pack(root: &Path) -> Result<PathBuf> {
    use std::io::Write;
    let path = root.join(format!("owned-settings-{}.zip", std::process::id()));
    let vertex = "#version 120\nvarying vec2 uv;\n\
        void main(){uv=gl_MultiTexCoord0.xy;gl_Position=ftransform();}";
    let terrain = "#version 120\n/* DRAWBUFFERS:01 */\n\
        void main(){gl_FragData[0]=vec4(1.0);gl_FragData[1]=vec4(0.0,0.5,0.0,0.0);}";
    let water = "#version 120\n/* DRAWBUFFERS:2 */\n\
        void main(){gl_FragData[0]=vec4(0.5);}";
    let deferred = "#version 120\n/* DRAWBUFFERS:8 */\n\
        void main(){gl_FragData[0]=vec4(1.0);}";
    let composite = "#version 120\nuniform sampler2D colortex8;varying vec2 uv;\n\
        const vec4 colortex1ClearColor = vec4(0.25, 0.0, 0.0, 1.0);\n\
        const vec4 colortex8ClearColor = vec4(0.25, 0.5, 0.75, 1.0);\n\
        /* DRAWBUFFERS:459 */\n\
        void main(){gl_FragData[0]=vec4(0.5,0.0,0.0,1.0);gl_FragData[1]=vec4(0.25);\n\
        gl_FragData[2]=texture2D(colortex8,uv);}";
    let composite1 = "#version 120\n/* DRAWBUFFERS:4 */\n\
        void main(){gl_FragData[0]=vec4(0.0,0.5,0.0,1.0);}";
    let composite2 = "#version 120\n/* DRAWBUFFERS:45 */\n\
        void main(){gl_FragData[0]=vec4(0.0,0.0,0.25,0.0);gl_FragData[1]=vec4(0.75);}";
    let composite3 = "#version 120\nuniform sampler2D colortex4;uniform sampler2D colortex5;\n\
        varying vec2 uv;\n/* DRAWBUFFERS:67 */\n\
        void main(){gl_FragData[0]=texture2D(colortex5,uv);\n\
        gl_FragData[1]=texture2D(colortex4,uv);}";
    let composite4 = "#version 120\nuniform sampler2D colortex5;varying vec2 uv;\n\
        /* DRAWBUFFERS:3 */\nvoid main(){gl_FragData[0]=texture2D(colortex5,uv);}";
    let composite5 = "#version 120\n/* DRAWBUFFERS:4 */\n\
        void main(){gl_FragData[0]=vec4(1.0);}";
    let fixed = "#version 120\n/* RENDERTARGETS: 10 */\n\
        void main(){gl_FragData[0]=vec4(gl_FragCoord.xy/vec2(64.0,32.0),0.0,1.0);}";
    let relative = "#version 120\n/* RENDERTARGETS: 11 */\n\
        void main(){gl_FragData[0]=vec4(gl_FragCoord.xy/vec2(160.0,60.0),0.0,1.0);}";
    let final_fragment = "#version 120\nuniform sampler2D colortex4;varying vec2 uv;\n\
        void main(){gl_FragColor=vec4(texture2D(colortex4,uv).rgb,1.0);}";
    let properties = "blend.gbuffers_terrain.colortex1=ONE ONE ONE ONE\n\
        blend.gbuffers_water=off\n\
        blend.composite2.colortex4=ONE ONE ONE ONE\n\
        scale.composite1=0.5 0.25 0.5\nscale.composite5=0.5\n\
        flip.composite2.colortex5=false\nflip.composite3.colortex5=true\n\
        flip.composite_pre.colortex8=true\n\
        size.buffer.colortex0=16 16\n\
        size.buffer.colortex10=64 32\nsize.buffer.colortex11=0.5 0.25\n";
    let mut zip = zip::ZipWriter::new(std::fs::File::create(&path)?);
    for (name, fragment) in [
        ("gbuffers_terrain", terrain),
        ("gbuffers_water", water),
        ("deferred", deferred),
        ("composite", composite),
        ("composite1", composite1),
        ("composite2", composite2),
        ("composite3", composite3),
        ("composite4", composite4),
        ("composite5", composite5),
        ("composite6", fixed),
        ("composite7", relative),
        ("final", final_fragment),
    ] {
        for (stage, body) in [("vsh", vertex), ("fsh", fragment)] {
            zip.start_file(
                format!("shaders/{name}.{stage}"),
                zip::write::SimpleFileOptions::default(),
            )?;
            zip.write_all(body.as_bytes())?;
        }
    }
    zip.start_file(
        "shaders/shaders.properties",
        zip::write::SimpleFileOptions::default(),
    )?;
    zip.write_all(properties.as_bytes())?;
    zip.finish()?;
    Ok(path)
}

/// `blend.`, `scale.`, `flip.`, `size.buffer.` and `colortexNClearColor` do
/// what the shader loaders do with them.
#[test]
#[cfg_attr(
    not(target_os = "linux"),
    ignore = "GPU: unattended shader tests run on Linux/Vulkan only"
)]
fn pack_settings_change_how_programs_draw() -> Result<()> {
    let Some(_turn) = super::super::prism_tests::can_run("pack_settings_change_how_programs_draw")
    else {
        return Ok(());
    };
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/shaderpack-tests");
    std::fs::create_dir_all(&root)?;
    let archive = settings_pack(&root)?;
    let candidate = crate::debug_shaders::load(&archive, 0);
    let _ = std::fs::remove_file(&archive);
    let candidate = candidate?;
    let pack = candidate
        .terrain
        .as_ref()
        .with_context(|| candidate.note.clone())?;
    assert!(
        pack.notes
            .iter()
            .any(|note| note.starts_with("size.buffer.colortex0 is not used")),
        "{:?}",
        pack.notes
    );

    let mut terrain = platform(false);
    {
        let chunk = terrain.chunks.get_mut(&(0, 0)).context("Fixture chunk")?;
        let chunk = std::sync::Arc::get_mut(chunk).context("Fixture chunk owner")?;
        chunk.set_block(IVec3::new(8, 60, 8), 9, 0);
    }
    let mut renderer = pollster::block_on(Renderer::new_with_backend(
        None,
        &Mesh::default(),
        &Atlas::load(None, true)?,
        (320, 240),
        GraphicsBackend::Vulkan,
        false,
    ))?;
    renderer.replace_chunk((0, 0), &Mesh::build_chunk(&terrain, (0, 0)));
    let mut camera = Camera::new(&terrain);
    camera.look_at(Vec3::new(8., 68., 12.), Vec3::new(8., 61., 8.));
    renderer.set_environment(&terrain, 6000, 0., camera.position);
    renderer.install_debug_shaders(&candidate)?;
    renderer.update_camera(&camera);
    renderer.update_water(&camera);
    // Twice: a frame must not start from what the last one drew.
    renderer.capture_image()?;
    renderer.capture_image()?;

    let check = |name: &str, pixel: (u32, u32), expected: [f32; 4]| -> Result<()> {
        let color = texel(&renderer, name, pixel)?;
        assert!(
            color
                .iter()
                .zip(expected)
                .all(|(channel, expected)| (channel - expected).abs() < 0.01),
            "{name} at {pixel:?}: {color:?}, not {expected:?}"
        );
        Ok(())
    };
    // Terrain adds to the clear colour; what it does not cover keeps it.
    let ground = pixel_of(&renderer, &camera, Vec3::new(5.5, 61., 8.5));
    check("color1_gbuffers_terrain", ground, [0.25, 0.5, 0., 1.])?;
    let attachments = &renderer
        .prism_terrain
        .as_ref()
        .context("Terrain pipeline")?
        .debug_attachments;
    let bare = read_colors(&renderer, &attachments["color1_gbuffers_terrain"])?
        .into_iter()
        .filter(|color| (color[0] - 0.25).abs() < 0.01 && color[1] == 0. && color[3] == 1.)
        .count();
    assert!(bare > 0, "No texel shows colortex1's clear colour");
    // Blended water would leave a quarter here.
    let water = pixel_of(&renderer, &camera, Vec3::new(8.5, 60.9, 8.5));
    check("color2_gbuffers_water", water, [0.5; 4])?;

    // Fullscreen programs are checked in OpenGL's coordinates, from the bottom.
    let drawn = |name: &str, (x, y): (u32, u32), expected| {
        check(name, (x, attachments[name].height() - 1 - y), expected)
    };
    // composite2 adds to what composite drew, two versions back.
    drawn("color7_composite3", (20, 20), [0.5, 0., 0.25, 1.])?;
    drawn("color7_composite3", (160, 180), [0.5, 0., 0.25, 1.])?;
    // composite5 covers a quarter of the image composite1 drew a part of.
    drawn("color4_composite5", (20, 20), [1.; 4])?;
    drawn("color4_composite5", (159, 119), [1.; 4])?;
    drawn("color4_composite5", (160, 120), [0., 0.5, 0., 1.])?;
    drawn("color4_composite5", (80, 239), [0., 0.5, 0., 1.])?;
    drawn("color4_composite5", (79, 239), [0.; 4])?;
    drawn("color4_composite5", (240, 239), [0.; 4])?;
    drawn("color4_composite5", (300, 20), [0.; 4])?;

    // Unflipped, composite2's version stays unread until composite3 swaps.
    drawn("color6_composite3", (160, 120), [0.25; 4])?;
    drawn("color3_composite4", (160, 120), [0.75; 4])?;
    // Swapped before composite, the image nothing drew to shows its colour.
    drawn("color9_composite", (160, 120), [0.25, 0.5, 0.75, 1.])?;

    for (name, size) in [
        ("color0_gbuffers_terrain", (320, 240)),
        ("color10_composite6", (64, 32)),
        ("color11_composite7", (160, 60)),
    ] {
        let image = &attachments[name];
        assert_eq!((image.width(), image.height()), size, "{name}");
    }
    drawn("color10_composite6", (63, 31), [0.992, 0.984, 0., 1.])?;
    drawn("color11_composite7", (159, 59), [0.997, 0.992, 0., 1.])?;
    Ok(())
}
