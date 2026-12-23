use super::*;
use anyhow::ensure;
use serde_json::Value;
use std::path::PathBuf;
use wgpu::util::DeviceExt;

use super::prism_link::{self, LinkOptions, LinkedPass, number, texture_format};

fn link_pass(
    device: &wgpu::Device,
    artifact: &Path,
    info: &Value,
    formats: &Value,
    reads: &BTreeMap<String, wgpu::Texture>,
    depth: Option<wgpu::TextureFormat>,
    uniform_data: Option<&[u8]>,
) -> Result<LinkedPass> {
    let formats = formats
        .as_object()
        .context("Missing formats")?
        .iter()
        .map(|(name, format)| {
            Ok((
                name.clone(),
                texture_format(format.as_str().context("Missing format")?)?,
            ))
        })
        .collect::<Result<_>>()?;
    let stage = |key: &str| -> Result<String> {
        Ok(std::fs::read_to_string(
            artifact.join(info[key].as_str().context("Missing shader file")?),
        )?)
    };
    let mips = reads
        .iter()
        .filter(|(_, image)| image.format() != wgpu::TextureFormat::Depth32Float)
        .map(|(name, _)| name.clone())
        .collect();
    prism_link::link(
        device,
        info,
        &stage("vertex")?,
        &stage("fragment")?,
        LinkOptions {
            formats: &formats,
            textures: reads,
            vertex: None,
            depth,
            depth_write: true,
            blend: None,
            cull: None,
            front_face: Default::default(),
            color_writes: wgpu::ColorWrites::ALL,
            uniform_data,
            mipmaps: &mips,
            linear: &Default::default(),
            repeat: &Default::default(),
        },
    )
}

fn test_texture(
    device: &wgpu::Device,
    name: &str,
    size: u32,
    levels: u32,
    format: wgpu::TextureFormat,
) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some(name),
        size: wgpu::Extent3d {
            width: size,
            height: size,
            depth_or_array_layers: 1,
        },
        mip_level_count: levels,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    })
}

#[test]
#[ignore = "GPU/converter: set OXIDE_TEST_SEUS_ZIP, or OXIDE_TEST_PRISM_IMPORTS to existing per-program imports"]
fn seus_programs_link() -> Result<()> {
    // Kept alive so the generated imports outlive linking.
    let generated;
    let artifacts = match std::env::var_os("OXIDE_TEST_PRISM_IMPORTS") {
        Some(path) => PathBuf::from(path),
        None => {
            generated = imports::Imports::from_environment("link")?;
            for (directory, program) in generated.enabled()? {
                generated.import(&directory, &program, &[], Value::Null)?;
            }
            generated.root.clone()
        }
    };
    let (_, _, _, device, _) =
        pollster::block_on(open_gpu(None, GraphicsBackend::Vulkan, false, None))?;
    let mut programs = Vec::new();
    for entry in std::fs::read_dir(artifacts)? {
        let path = entry?.path();
        if !path.is_dir() {
            continue;
        }
        let result = (|| -> Result<()> {
            let manifest: Value =
                serde_json::from_slice(&std::fs::read(path.join("manifest.json"))?)?;
            ensure!(
                manifest["abi"] == crate::debug_shaders::abi::EXPLICIT_PACK,
                "Wrong manifest ABI"
            );
            let formats = &manifest["attachments"];
            for pass in manifest["passes"].as_array().context("Missing passes")? {
                let mut reads = BTreeMap::new();
                for binding in pass["gpu_bindings"]
                    .as_array()
                    .context("Missing bindings")?
                {
                    if binding["kind"] != "texture" {
                        continue;
                    }
                    let name = binding["attachment"]
                        .as_str()
                        .context("Missing attachment")?;
                    let format = texture_format(formats[name].as_str().context("Missing format")?)?;
                    let levels = binding
                        .get("mip_level")
                        .map(number)
                        .transpose()?
                        .unwrap_or_default()
                        + 1;
                    if reads
                        .get(name)
                        .is_none_or(|texture: &wgpu::Texture| texture.mip_level_count() < levels)
                    {
                        reads.insert(
                            name.to_owned(),
                            test_texture(&device, name, 1 << (levels - 1), levels, format),
                        );
                    }
                }
                programs.push(link_pass(
                    &device, &path, pass, formats, &reads, None, None,
                )?);
            }
            Ok(())
        })();
        result.with_context(|| format!("Linking {}", path.display()))?;
    }
    assert_eq!(programs.len(), 32, "Expected both dimension directories");
    for pass in &programs {
        let _ = (&pass.pipeline, &pass.bindings);
    }
    Ok(())
}

mod imports;
mod shadow;
mod world;

#[test]
#[ignore = "GPU/converter: set OXIDE_TEST_SEUS_ZIP to a local SEUS V11 archive"]
fn seus_terrain_renders_chunks() -> Result<()> {
    use glam::{IVec3, Vec3};

    let archive = std::env::var_os("OXIDE_TEST_SEUS_ZIP")
        .map(PathBuf::from)
        .context("Set OXIDE_TEST_SEUS_ZIP to a local SEUS V11 archive")?;
    let evidence = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/prism-gameplay");
    std::fs::create_dir_all(&evidence)?;
    let local = evidence.join(format!("fixture-{}.zip", std::process::id()));
    let options = local.with_extension("zip.options");
    std::fs::copy(archive, &local)?;
    std::fs::write(
        &options,
        r#"{"terrain_pipeline":true,"options":{"shadowMapResolution":1024}}"#,
    )?;
    let candidate = crate::debug_shaders::load(&local, 0);
    std::fs::write(&options, r#"{"terrain_pipeline":true,"profile":"LOW"}"#)?;
    let nether = crate::debug_shaders::load(&local, -1);
    std::fs::remove_file(&options)?;
    std::fs::remove_file(&local)?;
    let candidate = candidate?;
    let nether = nether?;
    assert!(candidate.terrain.is_some());
    assert!(
        nether
            .terrain
            .as_ref()
            .context("Nether shader set")?
            .programs
            .iter()
            .all(|program| program.info["name"] != "composite3")
    );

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
    let skin = &mut atlas.skins[crate::assets::Skin::Player as usize];
    *skin =
        image::RgbaImage::from_pixel(skin.width(), skin.height(), image::Rgba([0, 255, 255, 255]));
    let pig = &mut atlas.skins[crate::assets::Skin::Pig as usize];
    *pig = image::RgbaImage::from_pixel(pig.width(), pig.height(), image::Rgba([0, 255, 0, 255]));
    let squid = &mut atlas.skins[crate::assets::Skin::Squid as usize];
    *squid = image::RgbaImage::from_pixel(
        squid.width(),
        squid.height(),
        image::Rgba([56, 175, 74, 255]),
    );
    let tile_size = atlas.pixels.width() / 16;
    for (tile, shade) in [(240, 92), (249, 31)] {
        for x in 0..tile_size {
            for y in 0..tile_size {
                let alpha = if (x + y) % (tile / 240 + 2) == 0 {
                    255
                } else {
                    0
                };
                atlas.pixels.put_pixel(
                    (tile % 16) * tile_size + x,
                    (tile / 16) * tile_size + y,
                    image::Rgba([shade, shade, shade, alpha]),
                );
            }
        }
    }
    let items = &mut atlas.ui.layers[2];
    *items = image::RgbaImage::from_pixel(
        items.width(),
        items.height(),
        image::Rgba([255, 0, 255, 255]),
    );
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
    camera.look_at(Vec3::new(18., 76., 23.), Vec3::new(8., 62., 8.));
    let now = 4000;
    renderer.set_environment(&terrain, now, 0., camera.position);
    renderer.update_camera(&camera);
    let native = renderer.capture_image()?;
    renderer.install_debug_shaders(&candidate)?;
    drop(candidate);
    renderer.update_camera(&camera);
    let day = renderer.capture_image()?;
    let size = renderer.size;
    renderer.size = (8192, 8192);
    let oversized = renderer.install_debug_shaders(&nether);
    renderer.size = size;
    assert!(oversized.is_err(), "Oversized pipeline must be rejected");
    assert_eq!(renderer.prism_terrain.as_ref().unwrap().dimension, 0);

    assert_ne!(day, native);
    assert!(
        day.get_pixel(145, 122)[0] < 245,
        "Missing eye chunk should not overexpose the receiver"
    );
    assert!(renderer.prism_environment.eye_light.is_none());
    day.save(evidence.join("seus-terrain-day.png"))?;

    // The camera is outside the loaded chunk to exercise the SEUS exposure
    // fallback. Use daylight hand brightness for the native texture check.
    renderer.hand_brightness = 1.;
    let mut hand = crate::first_person::FirstPerson::default();
    for _ in 0..4 {
        hand.advance(0.05, Vec3::ZERO, false, None);
    }
    let mut hud = crate::hud::Hud::new(20);
    let inventory = crate::inventory::Inventory::default();
    let capture_hand = |renderer: &mut Renderer,
                        hud: &crate::hud::Hud,
                        hand: &crate::first_person::FirstPerson| {
        renderer.update_overlay(hud, &inventory, hand, &atlas.ui.glyph_widths, None, true);
        renderer.capture_image()
    };
    let bare = capture_hand(&mut renderer, &hud, &hand)?;
    let stack = crate::inventory::ItemStack {
        id: 287,
        count: 1,
        damage: 0,
        enchants: Default::default(),
    };
    for _ in 0..12 {
        hand.advance(0.05, Vec3::ZERO, false, Some(stack));
    }
    let held = capture_hand(&mut renderer, &hud, &hand)?;
    hud.third_person = true;
    let hidden = capture_hand(&mut renderer, &hud, &hand)?;
    // The pack's hand program lights the view model and it feeds the pack's
    // exposure and bloom, so texel colours and coverage are not readable from
    // the final frame. seus_hand_uses_pack_program reads them from the
    // G-buffers; here the three frames only have to differ.
    assert_ne!(bare, hidden, "The bare arm should show in first person");
    assert_ne!(held, hidden, "The held item should show in first person");
    assert_ne!(held, bare, "The held item should replace the bare arm");
    assert_eq!(renderer.hand.count, 0);
    renderer.update_overlay(&hud, &inventory, &hand, &atlas.ui.glyph_widths, None, false);

    let shadow_enabled = |renderer: &mut Renderer, enabled| {
        let installed = renderer.prism_terrain.as_mut().expect("Terrain pipeline");
        std::sync::Arc::get_mut(&mut installed.pack)
            .expect("Sole pack owner")
            .shadow
            .draw_terrain = enabled;
    };
    let read_lighting = |renderer: &Renderer| -> Result<_> {
        let installed = renderer
            .prism_terrain
            .as_ref()
            .context("Terrain pipeline")?;
        let sunlight = installed
            .debug_sunlight
            .as_ref()
            .context("SEUS sunlight attachment")?;
        shadow::read_32bit_texels(
            &renderer.device,
            &renderer.queue,
            renderer.device.create_command_encoder(&Default::default()),
            sunlight,
        )
    };
    let shadowed = read_lighting(&renderer)?;
    shadow_enabled(&mut renderer, false);
    let unshadowed_image = renderer.capture_image()?;
    let unshadowed = read_lighting(&renderer)?;
    let darker = shadowed
        .iter()
        .zip(unshadowed)
        .filter(|(a, b)| a[0] < b[0] && b[0] > 64)
        .count();
    println!("SEUS gameplay pixels with shadowed sunlight: {darker}");
    assert!(
        darker > 20,
        "Expected a visible cast shadow in gameplay G-buffers"
    );
    assert_ne!(day, unshadowed_image);
    unshadowed_image.save(evidence.join("seus-terrain-unshadowed.png"))?;

    shadow_enabled(&mut renderer, true);
    renderer.set_environment(&terrain, 8500, 0., camera.position);
    renderer.update_camera(&camera);
    renderer
        .capture_image()?
        .save(evidence.join("seus-terrain-afternoon.png"))?;
    let afternoon = read_lighting(&renderer)?;
    assert!(
        shadowed
            .iter()
            .zip(afternoon)
            .filter(|(a, b)| a[0] != b[0])
            .count()
            > 20
    );

    renderer.set_environment(&terrain, 18000, 0., camera.position);
    renderer.update_camera(&camera);
    let night = renderer.capture_image()?;
    assert_ne!(day, night);
    night.save(evidence.join("seus-terrain-night.png"))?;

    renderer.set_debug_dimension(-1);
    assert!(renderer.prism_terrain.is_some());
    let fallback = renderer.capture_image()?;
    renderer.set_debug_dimension(0);
    renderer.resize(239, 181);
    renderer.set_environment(&terrain, now, 0., camera.position);
    renderer.update_camera(&camera);
    let resized = renderer.capture_image()?;
    assert_eq!(resized.dimensions(), (239, 181));
    assert!(renderer.prism_terrain.is_some());

    let old_chunk = terrain.chunks[&(0, 0)].clone();
    let blocks = std::sync::Arc::make_mut(terrain.chunks.get_mut(&(0, 0)).unwrap());
    for x in 10..15 {
        for z in 4..12 {
            blocks.set_block(IVec3::new(x, 61, z), crate::block::WATER_STILL, 0);
        }
    }
    renderer.replace_chunk((0, 0), &Mesh::build_chunk(&terrain, (0, 0)));
    renderer.update_water(&camera);
    renderer
        .capture_image()?
        .save(evidence.join("seus-terrain-water.png"))?;
    let installed = renderer
        .prism_terrain
        .as_ref()
        .context("Terrain pipeline")?;
    let read_depth = |texture: &wgpu::Texture| {
        let encoder = renderer.device.create_command_encoder(&Default::default());
        shadow::read_32bit_texels(&renderer.device, &renderer.queue, encoder, texture)
    };
    let [opaque, scene] = &installed.debug_camera_depths;
    let water_pixels = read_depth(opaque)?
        .into_iter()
        .zip(read_depth(scene)?)
        .filter(|(a, b)| f32::from_le_bytes(*a) - f32::from_le_bytes(*b) > 1.0e-6)
        .count();
    println!("SEUS gameplay water pixels with separate camera depths: {water_pixels}");
    assert!(
        water_pixels > 20,
        "The translucent pass must retain opaque depth and write scene depth"
    );
    let shadow_depth_differences = |renderer: &Renderer| -> Result<usize> {
        let installed = renderer
            .prism_terrain
            .as_ref()
            .context("Terrain pipeline")?;
        let read = |texture| {
            let encoder = renderer.device.create_command_encoder(&Default::default());
            shadow::read_32bit_texels(&renderer.device, &renderer.queue, encoder, texture)
        };
        let [opaque, scene] = &installed.debug_shadow_depths;
        Ok(read(opaque)?
            .into_iter()
            .zip(read(scene)?)
            .filter(|(a, b)| f32::from_le_bytes(*a) - f32::from_le_bytes(*b) > 1.0e-6)
            .count())
    };
    assert_eq!(
        shadow_depth_differences(&renderer)?,
        0,
        "SEUS excludes water from its shadow shader"
    );

    // Keep the translucent geometry in the same arena, but use a material that
    // SEUS allows to cast shadows to exercise the two independent depth views.
    let mut caster = Mesh::build_chunk(&terrain, (0, 0));
    for vertex in &mut caster.vertices {
        if vertex.mode == 11. {
            vertex.prism.material = f32::from(crate::block::STONE);
        }
    }
    renderer.replace_chunk((0, 0), &caster);
    renderer.update_water(&camera);
    renderer.capture_image()?;
    let shadow_texels = shadow_depth_differences(&renderer)?;
    println!(
        "SEUS gameplay translucent-batch caster texels with separate shadow depths: {shadow_texels}"
    );
    assert!(
        shadow_texels > 20,
        "Shadow depth should keep a separate opaque snapshot"
    );
    terrain.chunks.insert((0, 0), old_chunk);
    renderer.replace_chunk((0, 0), &Mesh::build_chunk(&terrain, (0, 0)));
    renderer.update_water(&camera);

    check_world_additions(&mut renderer, &terrain, &evidence)?;
    check_submerged_squid(&mut renderer, &mut terrain, &evidence)?;
    if std::env::var_os("OXIDE_TEST_SEUS_TIMING").is_some() {
        time_gameplay_frames(&mut renderer, &terrain, &camera)?;
    }

    let mut pack = renderer.prism_terrain.take().unwrap().pack;
    let final_program = std::sync::Arc::get_mut(&mut pack)
        .unwrap()
        .programs
        .last_mut()
        .unwrap();
    let bloom = final_program.info["reads"]["gcolor"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(!final_program.sampling.mipmaps.contains(&bloom));
    assert!(
        final_program.sampling.linear.remove(&bloom),
        "SEUS bicubic bloom taps need bilinear base-level samples"
    );
    renderer.resize(640, 400);
    let mut sunset = camera.clone();
    let time = 11_850;
    let angle = crate::lighting::celestial_angle(time, 0) * std::f32::consts::TAU;
    let sun = glam::Mat3::from_rotation_z(pack.shadow.sun_rotation.to_radians())
        * glam::Mat3::from_rotation_x(angle)
        * Vec3::Y;
    let eye = Vec3::new(3., 64., -17.);
    sunset.look_at(eye, eye + sun + Vec3::X * 0.08 - Vec3::Y * 0.07);
    renderer.set_environment(&terrain, time, 0., sunset.position);

    renderer.prism_terrain = Some(prism_terrain::Pipeline::new(&renderer, pack.clone(), 0)?);
    renderer.update_camera(&sunset);
    let nearest = renderer.capture_image()?;
    renderer.prism_terrain = None;
    let final_program = std::sync::Arc::get_mut(&mut pack)
        .unwrap()
        .programs
        .last_mut()
        .unwrap();
    final_program.sampling.linear.insert(bloom);
    renderer.prism_terrain = Some(prism_terrain::Pipeline::new(&renderer, pack, 0)?);
    renderer.update_camera(&sunset);
    let sunset_filtered = renderer.capture_image()?;
    // Sample the fog under the platform, away from terrain and cloud edges.
    // Nearest bloom taps introduce sharp horizontal changes there as well.
    let halo_edge_energy = |image: &image::RgbaImage| {
        let luminance = |x, y| {
            image.get_pixel(x, y).0[..3]
                .iter()
                .map(|&c| i32::from(c))
                .sum::<i32>()
        };
        (319..369)
            .flat_map(|y| (205..425).map(move |x| (x, y)))
            .map(|(x, y)| (luminance(x, y) - luminance(x - 1, y)).pow(2))
            .sum::<i32>()
    };
    let nearest_edges = halo_edge_energy(&nearest);
    let filtered_edges = halo_edge_energy(&sunset_filtered);
    println!("SEUS sunset halo edge energy: {nearest_edges} nearest, {filtered_edges} filtered");
    assert!(
        filtered_edges < nearest_edges,
        "Bilinear bloom taps should smooth the halo"
    );
    nearest.save(evidence.join("seus-sunset-nearest.png"))?;
    sunset_filtered.save(evidence.join("seus-sunset-filtered.png"))?;

    renderer.resize(256, 192);
    renderer.set_environment(&terrain, 18000, 0., camera.position);
    renderer.update_camera(&camera);
    renderer.disable_debug_shaders();
    assert_eq!(fallback, renderer.capture_image()?);
    terrain.lighting.dimension = -1;
    renderer.set_environment(&terrain, 6000, 0., camera.position);
    renderer.update_camera(&camera);
    let native_nether = renderer.capture_image()?;
    renderer.install_debug_shaders(&nether)?;
    renderer.update_camera(&camera);
    let pack_nether = renderer.capture_image()?;
    assert_ne!(native_nether, pack_nether);
    pack_nether.save(evidence.join("seus-terrain-nether.png"))?;

    // Outside fixtures a section keeps its full-vertex mesh only while a
    // terrain pack is installed.
    assert!(renderer.prism_chunk_mesh_bytes() > 0);
    renderer.prism_keep_chunk_meshes = false;
    renderer.disable_debug_shaders();
    assert_eq!(renderer.prism_chunk_mesh_bytes(), 0);
    let chunk = Mesh::build_chunk(&terrain, (0, 0));
    renderer.replace_chunk((0, 0), &chunk);
    assert_eq!(renderer.prism_chunk_mesh_bytes(), 0);
    renderer.install_debug_shaders(&nether)?;
    renderer.update_camera(&camera);
    assert_eq!(renderer.prism_chunk_mesh_bytes(), 0);
    // The app remeshes every section when a terrain pack installs.
    renderer.replace_chunk((0, 0), &chunk);
    assert!(renderer.prism_chunk_mesh_bytes() > 0);
    renderer.update_camera(&camera);
    assert_eq!(pack_nether, renderer.capture_image()?);
    Ok(())
}

fn check_world_additions(
    renderer: &mut Renderer,
    terrain: &crate::terrain::Terrain,
    evidence: &Path,
) -> Result<()> {
    use crate::{
        effects::Effects,
        entities::{Entities, Kind, Update},
        targeting::BlockHit,
    };
    use glam::{DVec3, IVec3, Vec3};

    let mut camera = Camera::new(terrain);
    camera.look_at(Vec3::new(7.5, 62.5, 1.), Vec3::new(7.5, 62.5, 7.));
    let origin = camera.precise_position();
    renderer.replace_relative_entities(&Mesh::default(), origin);
    renderer.set_environment(terrain, 6000, 0., camera.position);
    renderer.update_camera(&camera);
    let baseline = renderer.capture_image()?;

    let now = std::time::Instant::now();
    let pig = |z| -> Result<Mesh> {
        let mut entities = Entities::default();
        entities.apply(
            Update::Spawn {
                id: 1,
                kind: Kind::Mob(90),
                position: DVec3::new(7.5, 61., z),
                yaw: 0.,
                pitch: 0.,
                metadata: Default::default(),
            },
            now,
        )?;
        Ok(crate::entity_mesh::build_world_view(
            &entities,
            now,
            0.,
            Some(terrain),
            origin,
            camera.forward(),
        ))
    };
    renderer.replace_relative_entities(&pig(4.)?, origin);
    let visible = renderer.capture_image()?;
    let mob_pixels = visible
        .pixels()
        .filter(|p| p[1] > p[0].saturating_add(15) && p[1] > p[2].saturating_add(15))
        .count();
    visible.save(evidence.join("seus-world-mob.png"))?;
    assert!(
        mob_pixels > 40,
        "Expected the pig in front of the pillar, found {mob_pixels}"
    );
    renderer.replace_relative_entities(&pig(11.)?, origin);
    // The body is hidden, but its shadow may reach the ground beside the pillar.
    let is_mob =
        |p: &image::Rgba<u8>| p[1] > p[0].saturating_add(15) && p[1] > p[2].saturating_add(15);
    assert_eq!(
        renderer
            .capture_image()?
            .pixels()
            .filter(|p| is_mob(p))
            .count(),
        baseline.pixels().filter(|p| is_mob(p)).count(),
        "Terrain must hide the pig behind the pillar"
    );
    let entity_shadows = |renderer: &mut Renderer, enabled| {
        let installed = renderer.prism_terrain.as_mut().expect("Terrain pipeline");
        std::sync::Arc::get_mut(&mut installed.pack)
            .expect("Sole pack owner")
            .shadow
            .draw_entities = enabled;
    };
    entity_shadows(renderer, false);
    assert_eq!(
        baseline,
        renderer.capture_image()?,
        "Without its shadow a hidden pig must leave the frame unchanged"
    );
    entity_shadows(renderer, true);
    renderer.replace_relative_entities(&Mesh::default(), origin);

    let effects = Effects::new(None, None, false);
    let crack = |z, stage| -> Mesh {
        let pos = IVec3::new(7, 62, z);
        let (id, meta) = terrain.block_state(pos);
        let hit = BlockHit {
            pos,
            face: 2,
            state: (id, meta),
            bounds: crate::shapes::selection(pos, id, meta).unwrap(),
            distance: 5.,
        };
        effects.build(terrain, None, Some((hit, stage)), camera.forward())
    };
    renderer.replace_effects(&crack(6, 0));
    let first = renderer.capture_image()?;
    renderer.replace_effects(&crack(6, 9));
    let last = renderer.capture_image()?;
    let crack_pixels = baseline
        .pixels()
        .zip(last.pixels())
        .filter(|(a, b)| a != b)
        .count();
    assert!(crack_pixels > 40, "Expected cracks on the front block face");
    assert_ne!(first, baseline, "Early cracks must be visible");
    assert_ne!(
        first, last,
        "Cracks must change when the break stage advances"
    );
    last.save(evidence.join("seus-world-cracks.png"))?;
    renderer.replace_effects(&crack(8, 9));
    assert_eq!(
        baseline,
        renderer.capture_image()?,
        "Terrain must hide cracks behind the pillar"
    );
    renderer.replace_effects(&Mesh::default());
    assert_eq!(
        baseline,
        renderer.capture_image()?,
        "Clearing the crack mesh must remove the overlay"
    );
    println!("SEUS world additions: {mob_pixels} visible mob pixels, {crack_pixels} crack pixels");
    Ok(())
}

fn check_submerged_squid(
    renderer: &mut Renderer,
    terrain: &mut crate::terrain::Terrain,
    evidence: &Path,
) -> Result<()> {
    use crate::entities::{Entities, Kind, Update};
    use glam::{DVec3, IVec3, Vec3};

    let old_chunk = terrain.chunks[&(0, 0)].clone();
    let blocks = std::sync::Arc::make_mut(terrain.chunks.get_mut(&(0, 0)).unwrap());
    for x in 9..16 {
        for z in 3..14 {
            for y in 61..64 {
                blocks.set_block(IVec3::new(x, y, z), crate::block::WATER_STILL, 0);
            }
        }
    }
    renderer.replace_chunk((0, 0), &Mesh::build_chunk(terrain, (0, 0)));
    let mut camera = Camera::new(terrain);
    camera.look_at(Vec3::new(12., 69., 1.), Vec3::new(12., 62.5, 8.));
    let origin = camera.precise_position();
    renderer.replace_relative_entities(&Mesh::default(), origin);
    renderer.set_environment(terrain, 6000, 0., camera.position);
    renderer.update_water(&camera);
    renderer.update_camera(&camera);
    let water = renderer.capture_image()?;
    let read_depths = |renderer: &Renderer| -> Result<_> {
        let pipeline = renderer
            .prism_terrain
            .as_ref()
            .context("Terrain pipeline")?;
        let read = |texture| {
            let encoder = renderer.device.create_command_encoder(&Default::default());
            shadow::read_32bit_texels(&renderer.device, &renderer.queue, encoder, texture)
        };
        let [opaque, scene] = &pipeline.debug_camera_depths;
        Ok((read(opaque)?, read(scene)?))
    };
    let (background, surface) = read_depths(renderer)?;
    let mut entities = Entities::default();
    let now = std::time::Instant::now();
    entities.apply(
        Update::Spawn {
            id: 94,
            kind: Kind::Mob(94),
            position: DVec3::new(12., 62., 8.),
            yaw: 0.,
            pitch: 0.,
            metadata: Default::default(),
        },
        now,
    )?;
    let mesh = crate::entity_mesh::build_world_view(
        &entities,
        now,
        0.,
        Some(terrain),
        origin,
        camera.forward(),
    );
    renderer.replace_relative_entities(&mesh, origin);
    let squid = renderer.capture_image()?;
    let (opaque, scene) = read_depths(renderer)?;
    let covered = background
        .into_iter()
        .zip(opaque)
        .zip(scene)
        .zip(surface)
        .filter(|(((old, mob), depth), surface)| {
            depth == surface
                && f32::from_le_bytes(*mob) < f32::from_le_bytes(*old)
                && f32::from_le_bytes(*depth) < f32::from_le_bytes(*mob)
        })
        .count();
    println!("SEUS squid pixels with intact water in front: {covered}");
    assert!(
        covered > 30,
        "Squid should supply opaque depth behind the water surface"
    );
    assert!(
        water
            .pixels()
            .zip(squid.pixels())
            .filter(|(a, b)| a != b)
            .count()
            > 30
    );
    squid.save(evidence.join("seus-squid-below-water.png"))?;

    terrain.chunks.insert((0, 0), old_chunk);
    renderer.replace_chunk((0, 0), &Mesh::build_chunk(terrain, (0, 0)));
    renderer.replace_relative_entities(&Mesh::default(), origin);
    renderer.update_water(&camera);
    Ok(())
}

fn time_gameplay_frames(
    renderer: &mut Renderer,
    terrain: &crate::terrain::Terrain,
    camera: &Camera,
) -> Result<()> {
    use std::time::{Duration, Instant};
    renderer.resize(1280, 800);
    renderer.set_environment(terrain, 6000, 0., camera.position);
    renderer.update_camera(camera);
    let target = renderer.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("SEUS frame timing target"),
        size: wgpu::Extent3d {
            width: 1280,
            height: 800,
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
    let mut samples = Vec::new();
    for index in 0..29 {
        let start = Instant::now();
        let mut encoder = renderer.device.create_command_encoder(&Default::default());
        renderer.encode(&mut encoder, &view);
        let done = renderer.queue.submit([encoder.finish()]);
        renderer.device.poll(wgpu::PollType::Wait {
            submission_index: Some(done),
            timeout: Some(Duration::from_secs(30)),
        })?;
        if index >= 8 {
            samples.push(start.elapsed().as_secs_f64() * 1000.);
        }
    }
    samples.sort_unstable_by(f64::total_cmp);
    println!(
        "SEUS 1280x800 frame encode + GPU completion median: {:.3} ms ({} samples)",
        samples[samples.len() / 2],
        samples.len()
    );
    Ok(())
}
