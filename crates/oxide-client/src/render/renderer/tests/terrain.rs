//! Terrain sections, water, culling and sign text.

use super::*;

#[test]
#[ignore = "GPU: render distance changes reach terrain past the old Far setting"]
fn extended_render_distance_draws_distant_terrain() -> Result<()> {
    use crate::settings::{Setting, Settings};
    use glam::Vec3;
    let key = (0, 30);
    let terrain = crate::terrain::Terrain::generate(173, key, 0);
    let atlas = Atlas::load(None, true)?;
    let mut renderer =
        pollster::block_on(Renderer::new(None, &Mesh::default(), &atlas, (512, 320)))?;
    renderer.rebuild_column(&terrain, key);
    let mut camera = Camera::new(&terrain);
    camera.look_at(Vec3::new(8., 68., 8.), Vec3::new(8., 50., 480.));
    let mut settings = Settings::default();
    renderer.configure_options(&settings);
    renderer.update_camera(&camera);
    assert_eq!(renderer.stats.terrain_draws, 0);
    for _ in 0..4 {
        settings.change(Setting::RenderDistance);
    }
    renderer.configure_options(&settings);
    renderer.update_camera(&camera);
    assert_eq!(renderer.render_distance, 512.);
    assert!(renderer.stats.terrain_draws > 0);
    let distant = renderer.capture_image()?;
    renderer.remove_chunk(key);
    renderer.update_camera(&camera);
    assert!(renderer.capture_image()? != distant);
    Ok(())
}

#[test]
#[ignore = "GPU: fully fogged terrain below the horizon can be skipped"]
fn fog_culling_preserves_pixels() -> Result<()> {
    use glam::Vec3;
    let terrain = crate::terrain::Terrain::generate(173, (0, 0), 3);
    let atlas = Atlas::load(None, true)?;
    let mut r = pollster::block_on(Renderer::new(None, &Mesh::default(), &atlas, (512, 320)))?;
    for &key in terrain.chunks.keys() {
        r.rebuild_column(&terrain, key);
    }
    let mut camera = Camera::new(&terrain);
    let eye = Vec3::new(8., 68., 8.);
    camera.look_at(eye, eye + Vec3::new(1., -0.25, 1.));
    r.render_distance = 32.;
    // Zero and one both use linear fog in terrain.wgsl. Only one indicates
    // normal world fog to the CPU, so zero gives a full reference draw.
    r.fog_color[3] = 0.;
    r.update_camera(&camera);
    let draws = r.stats.terrain_draws;
    let reference = r.capture_image()?;
    r.fog_color[3] = 1.;
    r.update_camera(&camera);
    assert!(r.stats.terrain_draws < draws);
    assert_eq!(r.capture_image()?, reference);
    // Changing to underwater fog without moving must invalidate the list.
    r.fog_color[3] = 0.1;
    r.update_camera(&camera);
    assert_eq!(r.stats.terrain_draws, draws);
    // At a steep downward angle the lower sky plane can still be blue
    // behind fully fogged terrain. Keep the terrain covering it.
    let high = Vec3::new(8., 110., 8.);
    camera.look_at(high, eye);
    r.set_environment(&terrain, 6000, 0., high);
    r.set_clouds(false);
    r.fog_color[3] = 0.;
    r.update_camera(&camera);
    let reference = r.capture_image()?;
    r.fog_color[3] = 1.;
    r.update_camera(&camera);
    assert!(r.capture_image()? == reference);
    Ok(())
}

#[test]
#[ignore = "GPU: cached terrain matches a fresh walk after view and mesh changes"]
fn terrain_visibility_cache() -> Result<()> {
    use glam::Vec3;
    let terrain = crate::terrain::Terrain::generate(173, (0, 0), 3);
    let atlas = Atlas::load(None, true)?;
    let mut r = pollster::block_on(Renderer::new(None, &Mesh::default(), &atlas, (512, 320)))?;
    for &key in terrain.chunks.keys() {
        r.rebuild_column(&terrain, key);
    }
    let mut camera = Camera::new(&terrain);
    let eye = Vec3::new(8., 68., 8.);
    let check = |r: &mut Renderer, camera: &Camera| {
        r.update_camera(camera);
        assert_eq!(r.camera_position, camera.precise_position());
        let matrix = camera.relative_matrix(r.size.0 as f32 / r.size.1 as f32);
        assert!(r.frustum.as_ref() == Some(&Frustum::new(matrix)));
        let mut expected = Vec::new();
        let (stats, indices, draws) = r.collect_visible_chunks(&mut expected);
        assert_eq!(r.visible_chunks, expected);
        assert_eq!(r.stats.culling, stats);
        assert_eq!(r.stats.terrain_triangles, indices / 3);
        assert_eq!(r.stats.terrain_draws, draws);
    };
    camera.look_at(eye, eye + Vec3::Z);
    check(&mut r, &camera);
    assert!(!r.visible_chunks.is_empty());
    let original = r.capture_image()?;
    check(&mut r, &camera);
    assert_eq!(r.capture_image()?, original);
    camera.look_at(eye, eye - Vec3::Z);
    check(&mut r, &camera);
    camera.set_position((eye + Vec3::X).as_dvec3());
    check(&mut r, &camera);
    camera.set_fov(35.);
    check(&mut r, &camera);
    r.resize(320, 512);
    check(&mut r, &camera);
    r.render_distance = 32.;
    check(&mut r, &camera);
    r.frustum_culling = false;
    check(&mut r, &camera);
    let key = r.visible_chunks[0].key.0;
    r.remove_chunk(key);
    assert!(r.visibility_settings.is_none());
    assert!(
        r.visible_chunks_in_depth_order()
            .iter()
            .all(|c| c.key.0 != key)
    );
    check(&mut r, &camera);
    r.rebuild_column(&terrain, key);
    check(&mut r, &camera);
    r.clear_world();
    check(&mut r, &camera);
    assert!(r.visible_chunks.is_empty());
    Ok(())
}

#[test]
#[ignore = "GPU: verifies actual cached sign text pixels against the Beta palette"]
fn sign_text_palette_matches_java_pixels() -> Result<()> {
    use glam::{IVec3, Vec3};
    let atlas = vanilla_test_atlas()?;
    let palette = [
        0x000000_u32,
        0x0000aa,
        0x00aa00,
        0x00aaaa,
        0xaa0000,
        0xaa00aa,
        0xffaa00,
        0xaaaaaa,
        0x555555,
        0x5555ff,
        0x55ff55,
        0x55ffff,
        0xff5555,
        0xff55ff,
        0xffff55,
        0xffffff,
    ];
    let mut terrain = crate::terrain::Terrain::empty();
    terrain.chunks.insert((0, 0), crate::chunk::Chunk::new());
    for column in 0..4 {
        let pos = IVec3::new(6 + column, 64, 8);
        terrain.set_remote_block(pos, 63, 0);
        terrain.update_sign(
            pos,
            std::array::from_fn(|row| format!("§{:x}MMMM", column as usize * 4 + row)),
        );
    }
    let mut camera = Camera::new(&terrain);
    camera.look_at(Vec3::new(8., 65., 12.), Vec3::new(8., 64.85, 8.));
    let mut renderer =
        pollster::block_on(Renderer::new(None, &Mesh::default(), &atlas, (1280, 720)))?;
    renderer.update_camera(&camera);
    renderer.update_sign_text(&terrain, &camera, &atlas.ui.glyph_widths);
    let image = renderer.capture_image()?;
    for color in palette {
        let rgb = [(color >> 16) as u8, (color >> 8) as u8, color as u8];
        assert!(
            image.pixels().filter(|p| p.0[..3] == rgb).count() > 5,
            "Missing exact Java sign colour #{color:06X}"
        );
    }
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/screenshots/sign-colours");
    std::fs::create_dir_all(&dir)?;
    image.save(dir.join("java-palette.png"))?;
    Ok(())
}

#[test]
#[ignore = "GPU: compares terrain during sub-block movement at million-block coordinates"]
fn large_coordinate_terrain_matches_origin() -> Result<()> {
    use glam::{DVec3, Vec3};
    let atlas = Atlas::load(None, false)?;
    let terrain = crate::terrain::Terrain::empty();
    let mut camera = Camera::new(&terrain);
    camera.look_at(Vec3::new(0., 0., 4.), Vec3::ZERO);
    let mesh = Mesh {
        vertices: [[-1., -1., 0.], [1., -1., 0.], [1., 1., 0.], [-1., 1., 0.]]
            .map(|position| Vertex {
                #[cfg(debug_assertions)]
                prism: Default::default(),
                position_low: [0.; 3],
                position,
                uv: [0.; 2],
                tint: [1., 0.3, 0.2],
                shade: 1.,
                mode: 2.,
                tile: 0,
            })
            .to_vec(),
        indices: vec![0, 1, 2, 0, 2, 3],
    };
    let mut renderer =
        pollster::block_on(Renderer::new(None, &Mesh::default(), &atlas, (256, 256)))?;
    let mut reference = Vec::new();
    for displacement in [0., 1_000_000., -1_000_000.] {
        let origin = DVec3::new(displacement, 0., displacement);
        let mut translated = mesh.clone();
        for vertex in &mut translated.vertices {
            vertex.position = (Vec3::from_array(vertex.position) + origin.as_vec3()).to_array();
        }
        renderer.replace_chunk((0, 0), &translated);
        for (frame, step) in [0, 8, 24, 31, 32, 33, 40, 56, 64].into_iter().enumerate() {
            camera.set_position(origin + DVec3::new(f64::from(step) / 1024., 0., 4.));
            renderer.update_camera(&camera);
            let image = renderer.capture_image()?;
            assert_eq!(renderer.stats.visible_chunks, 1);
            assert_ne!(
                image.get_pixel(128, 128),
                image.get_pixel(0, 0),
                "terrain must be visible"
            );
            if displacement == 0. {
                reference.push(image);
            } else {
                assert_eq!(
                    image, reference[frame],
                    "terrain jumped at {displacement}, step {step}"
                );
            }
        }
    }
    assert_ne!(
        reference[0], reference[8],
        "movement must change the rendered image"
    );
    Ok(())
}

#[test]
#[ignore = "GPU: terrain without the alpha test matches the alpha-tested pixels"]
fn opaque_pipeline_matches_alpha_test() -> Result<()> {
    use crate::block;
    use glam::{IVec3, Vec3};
    let atlas = Atlas::load(None, false)?;
    let mut terrain = crate::terrain::Terrain::generate(173, (0, 0), 1);
    let base = terrain.target.floor().as_ivec3();
    let cutouts = [
        block::GLASS,
        block::LEAVES,
        block::TORCH,
        block::DANDELION,
        block::SAPLING,
        block::COBWEB,
        block::CACTUS,
        block::FENCE,
        block::WHEAT,
        block::RAIL,
    ];
    let solids = [
        block::STONE,
        block::GRASS,
        block::LOG,
        block::IRON_ORE,
        block::GOLD_ORE,
    ];
    for (i, id) in cutouts.into_iter().chain(solids).enumerate() {
        let pos = base + IVec3::new(2 + i as i32 % 5, 1 + i as i32 / 5, 4);
        let key = (pos.x.div_euclid(16), pos.z.div_euclid(16));
        if let Some(chunk) = terrain.chunks.get_mut(&key) {
            Arc::make_mut(chunk).set_block(pos, id, 0);
        }
    }
    let mut renderer =
        pollster::block_on(Renderer::new(None, &Mesh::default(), &atlas, (640, 480)))?;
    let mut camera = Camera::new(&terrain);
    let views = [
        (Vec3::new(4., 2.5, 0.), Vec3::new(4., 1.5, 4.)),
        (Vec3::new(0., 6., -6.), Vec3::new(8., 0., 10.)),
    ];
    let mut capture = |opaque: [u64; 8]| -> Result<Vec<image::RgbaImage>> {
        crate::mesh::set_opaque_tiles(opaque);
        for &key in terrain.chunks.keys() {
            renderer.replace_chunk(key, &Mesh::build_chunk(&terrain, key));
        }
        crate::mesh::set_opaque_tiles([0; 8]);
        let split = renderer
            .chunks
            .values()
            .filter(|gpu| (1..gpu.faces.count()).contains(&gpu.faces.of(crate::mesh::Coat::Opaque).end))
            .count();
        assert_eq!(split > 0, opaque != [0; 8], "{split} split chunks");
        views
            .iter()
            .map(|&(eye, target)| {
                let origin = base.as_vec3();
                camera.look_at(origin + eye, origin + target);
                // The sky colour follows the biome at the camera.
                renderer.set_environment(&terrain, 6000, 0., camera.position);
                renderer.update_camera(&camera);
                renderer.atmosphere.clouds.count = 0;
                renderer.capture_image()
            })
            .collect()
    };
    let tested = capture([0; 8])?;
    let split = capture(atlas.opaque_tiles())?;
    for (view, (a, b)) in tested.iter().zip(&split).enumerate() {
        let differing = a.pixels().zip(b.pixels()).filter(|(a, b)| a != b).count();
        assert_eq!(differing, 0, "view {view}");
    }
    Ok(())
}

#[test]
#[ignore = "GPU: flowing water must sample the original repeated 2x2 atlas area without magnification or clamping"]
fn flowing_water_sampling_matches_java() -> Result<()> {
    let mut atlas = Atlas::load(None, true)?;
    for tile in [206, 207, 222, 223] {
        for y in 0..16 {
            for x in 0..16 {
                atlas.pixels.put_pixel(
                    tile % 16 * 16 + x,
                    tile / 16 * 16 + y,
                    image::Rgba([(x * 16) as u8, (y * 16) as u8, 97, 255]),
                );
            }
        }
    }
    let mut mesh = Mesh::default();
    crate::object_mesh::quad(
        &mut mesh,
        [[-1., -1., 0.], [1., -1., 0.], [1., 1., 0.], [-1., 1., 0.]].map(glam::Vec3::from_array),
        [[0.31, 1.69], [1.69, 1.69], [1.69, 0.31], [0.31, 0.31]],
        11.,
        206,
        [1.; 3],
        1.,
    );
    let mut r = pollster::block_on(Renderer::new(None, &Mesh::default(), &atlas, (256, 256)))?;
    let uniform = CameraUniform {
        matrix: glam::Mat4::IDENTITY.to_cols_array_2d(),
        inverse_matrix: glam::Mat4::IDENTITY.to_cols_array_2d(),
        relative_matrix: glam::Mat4::from_translation(glam::Vec3::new(0., 0., 0.5))
            .to_cols_array_2d(),
        position: [0.; 4],
        position_low: [0.; 4],
        viewport: [256., 256., 64., 256.],
        sky: [0.; 4],
        fog: [0.; 4],
        entity_offset: [0.; 4],
    };
    r.queue
        .write_buffer(&r.uniform, 0, bytemuck::bytes_of(&uniform));
    r.replace_entities(&mesh);
    let actual = r.capture_image()?;
    for v in &mut mesh.vertices {
        v.mode = 19.;
        v.uv = [
            (14. + v.uv[0]) / 16.,
            (12. + v.uv[1]) / crate::assets::ATLAS_ROWS as f32,
        ];
    }
    r.replace_entities(&mesh);
    let expected = r.capture_image()?;
    let differences = actual
        .pixels()
        .zip(expected.pixels())
        .filter(|(a, b)| a != b)
        .count();
    assert_eq!(
        differences, 0,
        "flowing sprite differs from native repeated atlas sampling"
    );
    Ok(())
}

#[test]
#[ignore = "GPU regression: sign glyphs crossing the 64-block boundary must not stretch through walls"]
fn sign_range_edge_draws_no_lines() -> Result<()> {
    use glam::{DVec3, Vec3};
    let mut atlas = Atlas::load(None, true)?;
    atlas.ui.layers[3] = image::RgbaImage::from_pixel(256, 256, image::Rgba([255; 4]));
    let mut wall = Mesh::default();
    crate::object_mesh::quad(
        &mut wall,
        [
            [-40., -40., -30.],
            [40., -40., -30.],
            [40., 40., -30.],
            [-40., 40., -30.],
        ]
        .map(Vec3::from_array),
        [[0.; 2]; 4],
        2.,
        0,
        [0.25; 3],
        1.,
    );
    let mut camera = Camera::new(&crate::terrain::Terrain::empty());
    camera.look_at(Vec3::ZERO, Vec3::NEG_Z);
    let mut r = pollster::block_on(Renderer::new(None, &wall, &atlas, (512, 320)))?;
    r.update_camera(&camera);
    let reference = r.capture_image()?;
    let stride = r.sign_stride as usize;
    let buffer = r.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("Boundary test origin"),
        size: stride as u64,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let group = r.device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &r.sign_layout,
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                buffer: &buffer,
                offset: 0,
                size: std::num::NonZeroU64::new(16),
            }),
        }],
    });
    r.queue
        .write_buffer(&buffer, 0, bytemuck::bytes_of(&[0_f32; 4]));
    r.sign_uniform = Some((buffer, group));
    for z in [63.0_f32, 63.5, 63.9, 63.99, 64.01] {
        let edge = (4096. - z * z).max(0.).sqrt();
        for side in [-1., 1.] {
            let mut glyph = Mesh::default();
            let x = edge * side;
            let anchor = ((x.floor() as i32 as u32) & 255) | ((-64_i32 as u32 & 255) << 16);
            crate::object_mesh::quad(
                &mut glyph,
                [
                    [x - 0.2, -0.2, -z],
                    [x + 0.2, -0.2, -z],
                    [x + 0.2, 0.2, -z],
                    [x - 0.2, 0.2, -z],
                ]
                .map(Vec3::from_array),
                [[0.; 2]; 4],
                13.,
                anchor,
                [1., 0., 0.],
                1.,
            );
            glyph.indices.extend([0, 2, 1, 0, 3, 2]);
            let mut gpu = DynamicMesh::default();
            upload_mesh(&r.device, &r.queue, &mut gpu, &glyph);
            r.sign_text.insert(
                (0, 0),
                SignTextGpu {
                    mesh: gpu,
                    origin: DVec3::ZERO,
                    revision: 0,
                },
            );
            r.visible_sign_text = vec![(0, 0)];
            let actual = r.capture_image()?;
            let changed = reference
                .pixels()
                .zip(actual.pixels())
                .filter(|(a, b)| a != b)
                .count();
            assert_eq!(
                changed, 0,
                "hidden sign leaked {changed} pixels at z={z}, side={side}"
            );
        }
    }
    Ok(())
}

#[test]
#[ignore = "GPU: compares cached sign pixels, update invalidation, culling and resource lifetime"]
fn cached_sign_text_matches_pixels() -> Result<()> {
    use crate::{chunk::Chunk, object_mesh, terrain::Terrain};
    use glam::{IVec3, Vec3};
    let mut t = Terrain::empty();
    for key in [(0, 0), (1, 0), (12, 0)] {
        let mut c = Chunk::new();
        Arc::make_mut(&mut c).sky_light.inner.fill(255);
        t.chunks.insert(key, c);
    }
    for x in [8, 24, 200] {
        let pos = IVec3::new(x, 64, 8);
        t.set_remote_block(pos, 63, 0);
        t.update_sign(
            pos,
            [
                "Cached signs".into(),
                "Line two".into(),
                "0123456789".into(),
                "RetroMCP".into(),
            ],
        );
    }
    let atlas = vanilla_test_atlas()?;
    let mut camera = Camera::new(&t);
    camera.look_at(Vec3::new(16., 66., 24.), Vec3::new(16., 65., 8.));
    let origin = camera.precise_position();
    let mut renderer =
        pollster::block_on(Renderer::new(None, &Mesh::build(&t), &atlas, (800, 480)))?;
    let mut reference = Mesh::default();
    object_mesh::sign_text(&mut reference, &t, origin, &atlas.ui.glyph_widths);
    renderer.replace_relative_entities(&reference, origin);
    renderer.update_camera(&camera);
    let before = renderer.capture_image()?;
    renderer.replace_relative_entities(&Mesh::default(), origin);
    renderer.update_sign_text(&t, &camera, &atlas.ui.glyph_widths);
    renderer.update_camera(&camera);
    let cached = renderer.capture_image()?;
    let differences = before
        .pixels()
        .zip(cached.pixels())
        .filter(|(a, b)| a != b)
        .count();
    assert!(
        differences <= 16,
        "cached font transform changed {differences} pixels"
    );
    assert!(
        !renderer.sign_text.contains_key(&(12, 0)),
        "out-of-range text was built"
    );
    let stable = renderer.sign_text[&(1, 0)]
        .mesh
        .vertices
        .as_ref()
        .unwrap()
        .clone();
    let first = renderer.sign_text[&(0, 0)]
        .mesh
        .vertices
        .as_ref()
        .unwrap()
        .clone();
    renderer.update_sign_text(&t, &camera, &atlas.ui.glyph_widths);
    assert_eq!(renderer.stats.sign_text_upload_bytes, 0);
    t.update_sign(
        IVec3::new(8, 64, 8),
        [
            "Changed".into(),
            String::new(),
            String::new(),
            String::new(),
        ],
    );
    renderer.update_sign_text(&t, &camera, &atlas.ui.glyph_widths);
    assert!(renderer.stats.sign_text_upload_bytes > 0);
    assert_eq!(
        renderer.sign_text[&(1, 0)].mesh.vertices.as_ref().unwrap(),
        &stable
    );
    assert_ne!(
        renderer.sign_text[&(0, 0)].mesh.vertices.as_ref().unwrap(),
        &first
    );
    t.set_remote_block(IVec3::new(8, 64, 8), 63, 4);
    renderer.update_sign_text(&t, &camera, &atlas.ui.glyph_widths);
    assert!(renderer.stats.sign_text_upload_bytes > 0);
    let widths = [5; 256];
    renderer.update_sign_text(&t, &camera, &widths);
    assert_ne!(
        renderer.sign_text[&(1, 0)].mesh.vertices.as_ref().unwrap(),
        &stable
    );
    t.unload_signs((0, 0));
    renderer.update_sign_text(&t, &camera, &widths);
    assert!(!renderer.sign_text.contains_key(&(0, 0)));
    camera.look_at(Vec3::new(16., 66., 24.), Vec3::new(16., 66., 40.));
    renderer.update_sign_text(&t, &camera, &widths);
    assert!(renderer.visible_sign_text.is_empty());
    renderer.clear_world();
    assert!(renderer.sign_text.is_empty());
    let mut reference_image = None;
    for offset in [0, 16_384, 1_048_576, 30_000_000] {
        let mut translated = Terrain::empty();
        for x in [8, 24] {
            let p = IVec3::new(x + offset, 64, 8 + offset);
            let key = (p.x.div_euclid(16), p.z.div_euclid(16));
            translated.chunks.insert(key, Chunk::new());
            translated.set_remote_block(p, 63, 0);
            translated.update_sign(
                p,
                [
                    "Coordinate test".into(),
                    "Stable text".into(),
                    String::new(),
                    String::new(),
                ],
            );
        }
        let translation = Vec3::new(offset as f32, 0., offset as f32);
        camera.look_at(
            Vec3::new(16., 66., 24.) + translation,
            Vec3::new(16., 65., 8.) + translation,
        );
        renderer.update_sign_text(&translated, &camera, &atlas.ui.glyph_widths);
        renderer.update_camera(&camera);
        let image = renderer.capture_image()?;
        if let Some(reference) = &reference_image {
            assert!(&image == reference, "text precision changed at {offset}");
        } else {
            reference_image = Some(image);
        }
    }
    Ok(())
}

#[test]
#[ignore = "GPU: verifies sign boards cannot occlude plain/colored text at large coordinates"]
fn large_coordinate_signs_match_origin() -> Result<()> {
    use crate::{chunk::Chunk, object_mesh, terrain::Terrain};
    use glam::{DVec3, IVec3, Vec3};
    let atlas = vanilla_test_atlas()?;
    let mut renderer =
        pollster::block_on(Renderer::new(None, &Mesh::default(), &atlas, (480, 360)))?;
    for (id, meta) in (0..16)
        .map(|meta| (63, meta))
        .chain((2..=5).map(|meta| (68, meta)))
    {
        let mut reference: Option<image::RgbaImage> = None;
        for offset in [
            0,
            65_536,
            -65_536,
            1_048_576,
            -1_048_576,
            30_000_000,
            -30_000_000,
        ] {
            let mut terrain = Terrain::empty();
            let pos = IVec3::new(offset + 9, 64, offset + 9);
            let key = (pos.x.div_euclid(16), pos.z.div_euclid(16));
            let mut chunk = Chunk::new();
            Arc::make_mut(&mut chunk).sky_light.inner.fill(255);
            terrain.chunks.insert(key, chunk);
            terrain.set_remote_block(pos, id, meta);
            terrain.update_sign(
                pos,
                [
                    "Plain black".into(),
                    "Sign text".into(),
                    "§cColored".into(),
                    "§aText".into(),
                ],
            );
            renderer.clear_world();
            renderer.replace_chunk(key, &Mesh::build(&terrain));
            let mut camera = Camera::new(&terrain);
            let frame = object_mesh::sign_frame(Vec3::new(9., 64., 9.), id, meta);
            let target = frame.transform_point3(Vec3::new(0., 1. / 3., 0.));
            let eye = frame.transform_point3(Vec3::new(0., 1. / 3., 3.));
            camera.look_at(eye, target);
            camera.set_position(eye.as_dvec3() + DVec3::new(offset as f64, 0., offset as f64));
            renderer.update_camera(&camera);
            let board_only = renderer.capture_image()?;
            renderer.update_sign_text(&terrain, &camera, &atlas.ui.glyph_widths);
            renderer.update_camera(&camera);
            let image = renderer.capture_image()?;
            let changed = image
                .pixels()
                .zip(board_only.pixels())
                .filter(|(a, b)| a != b)
                .count();
            assert!(
                changed > 100,
                "sign text is hidden: id={id}, meta={meta}, offset={offset}, pixels={changed}"
            );
            if let Some(reference) = &reference {
                let changed = image
                    .pixels()
                    .zip(reference.pixels())
                    .filter(|(a, b)| a != b)
                    .count();
                assert!(
                    changed <= 16,
                    "sign board/text changed {changed} pixels: id={id}, meta={meta}, offset={offset}"
                );
            } else {
                reference = Some(image);
            }
        }
    }
    Ok(())
}

#[test]
#[ignore = "GPU dense-sign regression and CPU preparation benchmark; run in release with --nocapture"]
fn dense_sign_text_cache_service_timing() -> Result<()> {
    use crate::{chunk::Chunk, object_mesh, terrain::Terrain};
    use glam::{IVec3, Vec3};
    let mut t = Terrain::empty();
    for cx in -4..=4 {
        for cz in -4..=4 {
            t.chunks.insert((cx, cz), Chunk::new());
            for x in 0..8 {
                for z in 0..8 {
                    let p = IVec3::new(cx * 16 + x * 2, 64, cz * 16 + z * 2);
                    t.set_remote_block(p, 63, 0);
                    t.update_sign(p, std::array::from_fn(|_| "ABCDEFGHIJKLMNO".into()));
                }
            }
        }
    }
    assert_eq!(t.all_signs().count(), 5184);
    let atlas = Atlas::load(None, true)?;
    let mut camera = Camera::new(&t);
    camera.look_at(Vec3::new(8., 67., 32.), Vec3::new(8., 65., 0.));
    let mut renderer =
        pollster::block_on(Renderer::new(None, &Mesh::default(), &atlas, (320, 240)))?;
    for _ in 0..81 {
        renderer.update_sign_text(&t, &camera, &atlas.ui.glyph_widths);
    }
    let mut old = Vec::new();
    let mut new = Vec::new();
    let mut glyph_bytes = 0;
    for i in 0..16 {
        camera.look_at(
            Vec3::new(8. + i as f32 * 0.005, 67., 32.),
            Vec3::new(8., 65., 0.),
        );
        let start = std::time::Instant::now();
        let mut mesh = Mesh::default();
        object_mesh::sign_text(
            &mut mesh,
            &t,
            camera.precise_position(),
            &atlas.ui.glyph_widths,
        );
        old.push(start.elapsed().as_secs_f64() * 1000.);
        glyph_bytes = mesh.vertices.len() * size_of::<Vertex>() + mesh.indices.len() * 4;
        std::hint::black_box(&mesh);
        let start = std::time::Instant::now();
        renderer.update_sign_text(&t, &camera, &atlas.ui.glyph_widths);
        new.push(start.elapsed().as_secs_f64() * 1000.);
        assert_eq!(
            renderer.stats.sign_text_upload_bytes, 0,
            "walking rebuilt glyphs"
        );
        renderer.queue.submit(std::iter::empty());
    }
    old.sort_by(f64::total_cmp);
    new.sort_by(f64::total_cmp);
    let median = |v: &[f64]| v[v.len() / 2];
    let p95 = |v: &[f64]| v[(v.len() - 1) * 95 / 100];
    println!(
        "5184 signs / 311040 glyphs: former per-frame layout median={:.3}ms p95={:.3}ms; cached prepare median={:.3}ms p95={:.3}ms; avoided glyph uploads={glyph_bytes} bytes/frame",
        median(&old),
        p95(&old),
        median(&new),
        p95(&new)
    );
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../.local/reference/dense-sign-text.json");
    std::fs::create_dir_all(path.parent().unwrap())?;
    std::fs::write(
        path,
        serde_json::to_vec_pretty(
            &serde_json::json!({"profile":if cfg!(debug_assertions) {"debug"} else {"release"},"signs":5184,"glyphs":311040,"samples":16,"old_layout_median_ms":median(&old),"old_layout_p95_ms":p95(&old),"cached_prepare_median_ms":median(&new),"cached_prepare_p95_ms":p95(&new),"avoided_glyph_upload_bytes_per_frame":glyph_bytes,"steady_frame_glyph_upload_bytes":0}),
        )?,
    )?;
    Ok(())
}

#[test]
#[ignore = "manual dense-world walking benchmark; requires GPU; run with --nocapture --test-threads=1"]
fn dense_world_walking_service_timing() -> Result<()> {
    use crate::{block, chunk::Chunk, terrain::Terrain};
    use glam::{IVec3, Vec3};
    use std::time::Instant;
    let mut terrain = Terrain::empty();
    for cx in -4..=4 {
        for cz in -4..=4 {
            terrain.chunks.insert((cx, cz), Chunk::new());
        }
    }
    for cx in -4..=4 {
        for cz in -4..=4 {
            for x in 0..16 {
                for z in 0..16 {
                    let p = IVec3::new(cx * 16 + x, 1, cz * 16 + z);
                    terrain.set_remote_block(p, block::STONE, 0);
                    terrain.set_remote_block(p + IVec3::Y, block::WATER_STILL, 0);
                    if x % 2 == 0 && z % 2 == 0 {
                        terrain.set_remote_block(p + IVec3::Y * 3, block::SIGN, 0);
                    }
                }
            }
        }
    }
    let atlas = Atlas::load(None, true)?;
    let mut camera = Camera::new(&terrain);
    camera.look_at(Vec3::new(8., 6., 8.), Vec3::new(8., 4., 40.));
    let mut r = pollster::block_on(Renderer::new(None, &Mesh::default(), &atlas, (960, 720)))?;
    for &key in terrain.chunks.keys() {
        r.replace_chunk(key, &Mesh::build_chunk(&terrain, key));
    }
    r.update_water(&camera);
    r.queue.submit(std::iter::empty());
    let water_vertices = r.water_mesh.vertices.as_ref().unwrap().clone();
    // Reproduce the previous runtime path with its expanded vertices, clones,
    // centroid calculation, global stable sort and both buffer uploads.
    let legacy_sources: Vec<Mesh> = r
        .water
        .entries
        .values()
        .map(|entry| {
            let source = &entry.source.mesh;
            Mesh {
                vertices: source
                    .indices
                    .iter()
                    .map(|&i| source.vertices[i as usize])
                    .collect(),
                indices: (0..source.indices.len() as u32).collect(),
            }
        })
        .collect();
    let original_position = camera.position;
    let mut legacy_gpu = DynamicMesh::default();
    let mut legacy = Vec::new();
    for _ in 0..32 {
        camera.position.z += 0.3;
        let started = Instant::now();
        let mut mesh = Mesh::default();
        for source in &legacy_sources {
            mesh.append(source.clone());
        }
        let mut triangles = mesh.indices.as_chunks::<3>().0.to_vec();
        triangles.sort_by_cached_key(|t| {
            let center = t
                .iter()
                .map(|&i| Vec3::from_array(mesh.vertices[i as usize].position))
                .sum::<Vec3>()
                / 3.;
            std::cmp::Reverse(center.distance_squared(camera.position).to_bits())
        });
        mesh.indices = triangles.into_iter().flatten().collect();
        upload_mesh(&r.device, &r.queue, &mut legacy_gpu, &mesh);
        legacy.push(started.elapsed().as_secs_f64() * 1000.);
        r.queue.submit(std::iter::empty());
    }
    camera.position = original_position;
    r.update_water(&camera);
    let mut stationary = Vec::new();
    let mut walking = Vec::new();
    for moving in [false, true] {
        for _ in 0..32 {
            if moving {
                camera.position.z += 0.3;
            }
            let started = Instant::now();
            r.update_water(&camera);
            let ms = started.elapsed().as_secs_f64() * 1000.;
            if moving {
                walking.push(ms);
            } else {
                stationary.push(ms);
            }
            r.queue.submit(std::iter::empty());
        }
    }
    for (name, times) in [
        ("legacy walking", &mut legacy),
        ("stationary", &mut stationary),
        ("walking", &mut walking),
    ] {
        times.sort_by(f64::total_cmp);
        println!(
            "dense scene: 81 chunks, 5184 signs, continuous water; {name} transparency CPU median={:.3}ms p95={:.3}ms",
            times[16], times[30]
        );
    }
    assert_eq!(
        r.water_mesh.vertices.as_ref().unwrap(),
        &water_vertices,
        "Walking replaced the persistent water vertex buffer"
    );
    r.update_camera(&camera);
    println!(
        "visible opaque chunks={}/{}, visible water triangles={}, final index upload={} bytes, walking vertex uploads=0",
        r.stats.visible_chunks,
        r.stats.total_chunks,
        r.water.count / 3,
        r.stats.water_index_bytes
    );
    let profile = if cfg!(debug_assertions) {
        "debug"
    } else {
        "release"
    };
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!(
        "../../.local/performance/dense-world-{profile}.json"
    ));
    std::fs::create_dir_all(path.parent().unwrap())?;
    std::fs::write(
        path,
        serde_json::to_vec_pretty(&serde_json::json!({
            "profile": profile, "chunks": 81, "sign_blocks": 5184, "samples": 32,
            "scope": "transparency CPU preparation and GPU buffer staging; excludes GPU execution, drawing, networking and entity work",
            "legacy_walk_median_ms": legacy[16], "legacy_walk_p95_ms": legacy[30],
            "walk_median_ms": walking[16], "walk_p95_ms": walking[30],
            "stationary_median_ms": stationary[16], "stationary_p95_ms": stationary[30],
            "visible_chunks": r.stats.visible_chunks, "visible_water_triangles": r.water.count / 3,
            "walking_water_vertex_uploads": 0
        }))?,
    )?;
    Ok(())
}

#[test]
#[ignore = "GPU pixel comparison with the former global water sort"]
fn water_and_culling_match_reference() -> Result<()> {
    use crate::{block, chunk::Chunk, terrain::Terrain};
    use glam::{IVec3, Vec3};
    let mut terrain = Terrain::empty();
    for x in -1..=1 {
        for z in -1..=1 {
            terrain.chunks.insert((x, z), Chunk::new());
        }
    }
    for x in -16..32 {
        for z in -16..32 {
            terrain.set_remote_block(IVec3::new(x, 0, z), block::STONE, 0);
            terrain.set_remote_block(
                IVec3::new(x, 1, z),
                block::WATER_STILL,
                (x.rem_euclid(4)) as u8,
            );
            if x % 4 == 0 && z % 4 == 0 {
                terrain.set_remote_block(IVec3::new(x, 2, z), block::SIGN, 0);
            }
        }
    }
    let mesh = Mesh::build(&terrain);
    let atlas = Atlas::load(None, false)?;
    let mut camera = Camera::new(&terrain);
    let mut reference = pollster::block_on(Renderer::new(None, &mesh, &atlas, (512, 320)))?;
    // It is given its water as indices already in order.
    reference.batched = false;
    let mut streamed =
        pollster::block_on(Renderer::new(None, &Mesh::default(), &atlas, (512, 320)))?;
    for &key in terrain.chunks.keys() {
        streamed.replace_chunk(key, &Mesh::build_chunk(&terrain, key));
    }
    for (eye, target) in [
        (Vec3::new(8., 4., 4.), Vec3::new(8., 1., 25.)),
        (Vec3::new(8., 4., 25.), Vec3::new(8., 1., -10.)),
        (Vec3::new(-3., 1.5, 6.), Vec3::new(20., 1., 6.)),
    ] {
        camera.look_at(eye, target);
        reference.water_last_tick = std::time::Instant::now();
        streamed.water_last_tick = std::time::Instant::now();
        reference.update_water(&camera);
        let (_, mut water) = mesh.split_water();
        let mut triangles = water.indices.as_chunks::<3>().0.to_vec();
        triangles.sort_by_cached_key(|t| {
            let center = t
                .iter()
                .map(|&i| Vec3::from_array(water.vertices[i as usize].position))
                .sum::<Vec3>()
                / 3.;
            std::cmp::Reverse(center.distance_squared(eye).to_bits())
        });
        water.indices = triangles.into_iter().flatten().collect();
        upload_mesh(
            &reference.device,
            &reference.queue,
            &mut reference.water_mesh,
            &water,
        );
        reference.update_camera(&camera);
        streamed.update_water(&camera);
        streamed.update_camera(&camera);
        let actual = streamed.capture_image()?;
        let expected = reference.capture_image()?;
        let changed = actual
            .pixels()
            .zip(expected.pixels())
            .filter(|(a, b)| a != b)
            .count();
        if changed > 0 {
            let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/screenshots");
            actual.save(dir.join("water-optimized.png"))?;
            expected.save(dir.join("water-reference.png"))?;
        }
        anyhow::ensure!(changed == 0, "Water changed {changed} pixels at {eye:?}");
    }
    let mut hud = crate::hud::Hud::new(20);
    hud.show_debug = true;
    hud.debug.performance = true;
    let mut meter = crate::frame_metrics::FrameMeter::default();
    meter.observe(1. / 120.);
    hud.debug.update(
        1. / 120.,
        1.,
        &mut meter,
        streamed.stats,
        camera.network_pose(),
        [0, 9],
        (true, 0),
    );
    streamed.update_overlay(
        &hud,
        &crate::inventory::Inventory::default(),
        &crate::first_person::FirstPerson::default(),
        &atlas.ui.glyph_widths,
        None,
        true,
    );
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../.local/screenshots/performance-overlay.png");
    streamed.snapshot(&camera, &path)?;
    Ok(())
}

#[test]
#[ignore = "requires a GPU adapter"]
fn greedy_terrain_matches_per_block_pixels() -> Result<()> {
    use crate::terrain::Terrain;
    use glam::Vec3;
    // Seed-173 Beta terrain with caves: hills, cliffs, ores and grass tints.
    let generator = crate::generation::Generator::new(173);
    let mut terrain = Terrain::empty();
    terrain.lighting.climate = std::sync::Arc::new(crate::biome::Climate::new(173));
    for cx in -2..=2 {
        for cz in -2..=2 {
            terrain.chunks.insert((cx, cz), generator.chunk(cx, cz));
        }
    }
    let surface = (0..128)
        .rev()
        .find(|&y| terrain.block(glam::IVec3::new(8, y, 8)) != crate::block::AIR)
        .unwrap() as f32;
    let atlas = Atlas::load(None, false)?;
    let size = (640, 400);
    // Per-block terrain, greedy terrain, and no terrain (only sky).
    let mut renderers = Vec::new();
    for greedy in [Some(false), Some(true), None] {
        let mut renderer = pollster::block_on(Renderer::new(None, &Mesh::default(), &atlas, size))?;
        for &key in terrain.chunks.keys().filter(|_| greedy.is_some()) {
            let mut snapshot = terrain.meshing_snapshot(key);
            snapshot.lighting.greedy = greedy.unwrap();
            renderer.rebuild_column(&snapshot, key);
        }
        renderers.push(renderer);
    }
    let mut camera = Camera::new(&terrain);
    for (i, (eye, target)) in [
        (
            Vec3::new(8., surface + 2.6, 8.),
            Vec3::new(40., surface, 30.),
        ),
        (
            Vec3::new(8., surface + 12., 8.),
            Vec3::new(20., surface - 8., -20.),
        ),
        (
            Vec3::new(-30., surface + 30., -30.),
            Vec3::new(10., surface - 10., 10.),
        ),
        (
            Vec3::new(8., surface + 1.7, 8.),
            Vec3::new(-40., surface + 4., 8.),
        ),
        (Vec3::new(8., 30., 8.), Vec3::new(30., 20., 12.)),
    ]
    .into_iter()
    .enumerate()
    {
        let mut images = Vec::new();
        camera.look_at(eye, target);
        for renderer in &mut renderers {
            renderer.update_camera(&camera);
            images.push(renderer.capture_image()?);
        }
        // Per-block terrain 0.0001 blocks aside: the texel-sampling noise floor.
        camera.look_at(eye + Vec3::splat(1e-4), target);
        renderers[0].update_camera(&camera);
        images.push(renderers[0].capture_image()?);
        let [legacy, greedy, sky, nudged] = [0, 1, 2, 3].map(|k| &images[k]);
        let differ = |a: &image::RgbaImage, b: &image::RgbaImage| {
            a.pixels().zip(b.pixels()).filter(|(a, b)| a != b).count()
        };
        // A crack shows the sky where per-block terrain covers it.
        let holes = (legacy.pixels().zip(greedy.pixels()))
            .zip(sky.pixels())
            .filter(|((l, g), s)| g == s && l != s)
            .count();
        let covered = (legacy.pixels().zip(greedy.pixels()))
            .zip(sky.pixels())
            .filter(|((l, g), s)| l == s && g != s)
            .count();
        println!(
            "view {i}: greedy differs in {} pixels; nudged per-block camera differs in {}; \
                 holes {holes}; newly covered {covered}",
            differ(legacy, greedy),
            differ(legacy, nudged),
        );
        if holes + covered > 0 {
            let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/screenshots");
            std::fs::create_dir_all(&dir)?;
            legacy.save(dir.join(format!("greedy-{i}-per-block.png")))?;
            greedy.save(dir.join(format!("greedy-{i}-merged.png")))?;
        }
        anyhow::ensure!(holes == 0 && covered == 0, "View {i} changed coverage");
        anyhow::ensure!(
            differ(legacy, greedy) <= differ(legacy, nudged),
            "View {i} differs beyond texel-sampling noise"
        );
    }
    Ok(())
}

#[test]
#[ignore = "requires a working GPU; also reports manual streaming CPU service timings"]
fn streamed_chunks_match_full_mesh() -> Result<()> {
    use crate::{chunk_stream::ChunkStream, terrain::Terrain};
    use std::{thread, time::Instant};
    let terrain = Terrain::generate(173, (0, 0), 3);
    let atlas = Atlas::load(None, true)?;
    let mesh = Mesh::build(&terrain);
    let camera = Camera::new(&terrain);
    let mut renderer = pollster::block_on(Renderer::new(None, &mesh, &atlas, (512, 320)))?;
    renderer.update_camera(&camera);
    let full_image = renderer.capture_image()?;
    renderer.index_count = 0;
    let empty_image = renderer.capture_image()?;
    assert_ne!(full_image, empty_image);
    // Shared pages with origins selected by instance, the same with origins
    // bound per draw as on OpenGL, and per-section buffers without base vertex.
    for (shared, origin_per_draw) in [(true, false), (true, true), (false, false)] {
        renderer.chunk_pages = ChunkPages::with_sharing(shared, origin_per_draw);
        let mut stream = ChunkStream::new()?;
        for &key in terrain.chunks.keys() {
            stream.invalidate(&terrain, key);
        }
        let deadline = Instant::now() + Duration::from_secs(20);
        let mut count = 0;
        let mut upload_frames = Vec::new();
        let mut service_max = 0_f64;
        while count < terrain.chunks.len() {
            let started = Instant::now();
            let uploaded =
                stream.upload_ready(|key, sections| renderer.replace_sections(key, sections))?;
            stream.dispatch(&terrain, (0, 0))?;
            let service = started.elapsed().as_secs_f64() * 1000.;
            service_max = service_max.max(service);
            if uploaded > 0 {
                upload_frames.push(service);
            }
            count += uploaded;
            assert!(uploaded <= 2);
            anyhow::ensure!(Instant::now() < deadline, "Streaming timed out");
            // Mimic frame submission so queued staging buffers are retired.
            renderer.queue.submit(std::iter::empty());
            thread::sleep(Duration::from_millis(1));
        }
        upload_frames.sort_by(f64::total_cmp);
        println!(
            "seed=173 chunks=49 shared={shared} origin_per_draw={origin_per_draw} debug streaming CPU service (dispatch + GPU staging; excludes draw/network/entities): upload-frame median={:.3}ms p95={:.3}ms all-frame max={service_max:.3}ms; upload_frames={}",
            upload_frames[upload_frames.len() / 2],
            upload_frames[(upload_frames.len() - 1) * 95 / 100],
            upload_frames.len()
        );
        assert_eq!(
            renderer.capture_image()?,
            full_image,
            "Per-chunk rendering changed pixels (shared={shared}, origin_per_draw={origin_per_draw})"
        );
        // The surface of this fixture lies in section 3.
        let other_storage = renderer.chunks[&((1, 0), 3)].storage;
        assert!(other_storage.is_some());
        renderer.remove_chunk((0, 0));
        assert!(
            renderer
                .chunks
                .range(((0, 0), 0)..=((0, 0), u8::MAX))
                .next()
                .is_none()
        );
        assert_eq!(renderer.chunks[&((1, 0), 3)].storage, other_storage);
        renderer.replace_chunk(
            (0, 0),
            &Mesh::build_chunk(&terrain.meshing_snapshot((0, 0)), (0, 0)),
        );
        assert_eq!(renderer.capture_image()?, full_image);
        renderer.replace_chunk((0, 0), &Mesh::default());
        assert!(!renderer.chunks.contains_key(&((0, 0), 0)));
        for &key in terrain.chunks.keys() {
            renderer.remove_chunk(key);
        }
        assert_eq!(renderer.capture_image()?, empty_image);
        assert_eq!(renderer.chunk_pages.pages(), 0, "Unloading kept pages");
    }
    Ok(())
}

/// What a world drawn in full to 32 chunks takes a frame, as the view turns over the spawn:
/// to find what is in view, to encode it and to draw it. The pictures of a few views go to
/// `.local/screenshots/full/`.
#[test]
#[ignore = "timing of a world drawn in full: run it by itself, in a release build"]
fn full_world_frame() -> Result<()> {
    let atlas = vanilla_test_atlas()?;
    let radius = std::env::var("OXIDE_FULL").map_or(32, |value| value.parse().unwrap());
    let (mut terrain, feet) = crate::local_world::LocalWorld::surveyed("173", radius)?;
    terrain.lighting.colors = Arc::new(atlas.colors.clone());
    terrain.lighting.smooth = true;
    terrain.lighting.fancy = true;
    // As the game does it: without, no face is known for opaque.
    crate::mesh::set_opaque_tiles(atlas.opaque_tiles());
    let mut renderer =
        pollster::block_on(Renderer::new(None, &Mesh::default(), &atlas, (1280, 720)))?;
    renderer.set_clouds(false);
    // Meshed on every thread, installed in order.
    let keys: Vec<_> = terrain.chunks.keys().copied().collect();
    let next = std::sync::atomic::AtomicUsize::new(0);
    let (give, take) = std::sync::mpsc::sync_channel(64);
    std::thread::scope(|scope| {
        for _ in 0..std::thread::available_parallelism().map_or(4, usize::from) {
            let (give, next, keys, terrain) = (give.clone(), &next, &keys, &terrain);
            scope.spawn(move || {
                while let Some(&key) =
                    keys.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed))
                {
                    let all = crate::terrain::ALL_SECTIONS;
                    let sections = crate::mesh::mesh_sections(terrain, key, all, || false);
                    give.send((key, sections.expect("not cancelled"))).unwrap();
                }
            });
        }
        drop(give);
        let mut meshed: Vec<_> = take.iter().collect();
        meshed.sort_by_key(|(key, _)| *key);
        for (key, sections) in meshed {
            renderer.replace_sections(key, sections);
        }
    });
    renderer.render_distance = (radius * 16) as f32;
    // `OXIDE_DIRECT` draws the sections one by one, to compare.
    renderer.batched &= std::env::var_os("OXIDE_DIRECT").is_none();
    // `OXIDE_BANDS` sets how many are drawn before the rest are held against them; 99, all.
    if let (Some(hidden), Ok(bands)) = (&mut renderer.hidden, std::env::var("OXIDE_BANDS")) {
        (hidden.bands, hidden.worth) = (bands.parse()?, 0);
    }
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/screenshots/full");
    std::fs::create_dir_all(&dir)?;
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
    let mut camera = Camera::new(&terrain);
    for (name, rise) in [("ground", 1.62), ("orbit", 13.62), ("above", 90.)] {
        let eye = (feet + glam::DVec3::Y * rise).as_vec3();
        renderer.set_environment(&terrain, 6000, 0., eye);
        let mut times = [Vec::new(), Vec::new(), Vec::new(), Vec::new()];
        let (mut draws, mut triangles) = (0, 0);
        const FRAMES: usize = 400;
        for frame in 0..FRAMES {
            let t = std::time::Duration::from_secs_f64(20. * frame as f64 / FRAMES as f64);
            camera.look_at(eye, eye + crate::benchmark::path_direction(t));
            let start = std::time::Instant::now();
            renderer.update_camera(&camera);
            let found = start.elapsed();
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
            let drawn = start.elapsed();
            let parts = [found, encoded - found, sent - encoded, drawn - sent];
            for (times, took) in times.iter_mut().zip(parts) {
                times.push(took.as_secs_f64() * 1e6);
            }
            draws += renderer.stats.terrain_draws;
            triangles += renderer.stats.terrain_triangles;
            if frame % 80 == 10 {
                let picture = renderer.capture_image()?;
                picture.save(dir.join(format!("{name}-{frame}.png")))?;
            }
        }
        let [find, encode, submit, wait] = times.map(|mut times| {
            times.sort_by(f64::total_cmp);
            times[times.len() / 2]
        });
        println!(
            "{radius} {name}: find {find:.0} us, encode {encode:.0} us, submit {submit:.0} us, \
             wait {wait:.0} us; {} draws, {} triangles",
            draws / FRAMES,
            triangles / FRAMES
        );
    }
    Ok(())
}

/// Sections found hidden on the GPU and left out against all of them drawn: from the ground,
/// above it and under it, by day and in a small picture as in a large one, the land's far
/// parts being behind its hills. Every pixel is the same.
#[test]
#[ignore = "GPU pixel comparison"]
fn leaving_hidden_sections_out_looks_the_same() -> Result<()> {
    use crate::terrain::Terrain;
    use glam::Vec3;
    let atlas = vanilla_test_atlas()?;
    // Only opaque faces are known to hide what is behind them.
    crate::mesh::set_opaque_tiles(atlas.opaque_tiles());
    let (mut left_out, mut tested) = (0, 0);
    for (seed, size) in [(173, (854, 480)), (99, (333, 217))] {
        let generator = crate::generation::Generator::new(seed);
        let mut terrain = Terrain::empty();
        terrain.lighting.climate = Arc::new(crate::biome::Climate::new(seed));
        for x in -10..=10 {
            for z in -10..=10 {
                terrain.chunks.insert((x, z), generator.chunk(x, z));
            }
        }
        let make = |finds: bool| -> Result<Renderer> {
            let mut r = pollster::block_on(Renderer::new(None, &Mesh::default(), &atlas, size))?;
            r.animations = false;
            r.render_distance = 160.;
            let hidden = r.hidden.as_mut().context("this device finds none")?;
            (hidden.bands, hidden.worth) = (3, 0);
            if !finds {
                r.hidden = None;
            }
            for &key in terrain.chunks.keys() {
                r.replace_chunk(key, &Mesh::build_chunk(&terrain, key));
            }
            Ok(r)
        };
        let (mut finds, mut all) = (make(true)?, make(false)?);
        let mut camera = Camera::new(&terrain);
        for shot in 0..60 {
            let turn = shot as f32 * 0.7;
            let y = [66., 72., 80., 110., 40., 160.][shot % 6];
            let eye = Vec3::new(turn.sin() * 70., y, turn.cos() * 70.);
            let down = [-0.05, -0.3, 0.1, -0.6][shot % 4];
            camera.look_at(eye, eye + Vec3::new(turn.cos(), down, -turn.sin()) * 30.);
            let mut pictures = Vec::new();
            for r in [&mut finds, &mut all] {
                r.update_water(&camera);
                r.update_camera(&camera);
                // Twice, for what the first left in the draws not to change the second.
                pictures.push(r.capture_image()?);
                pictures.push(r.capture_image()?);
            }
            for picture in &pictures[..2] {
                let differ = picture.pixels().zip(pictures[2].pixels());
                let differ = differ.filter(|(a, b)| a != b).count();
                assert_eq!(differ, 0, "seed {seed}, view {shot}");
            }
            let (found, of) = finds.sections_left_out()?;
            left_out += found;
            tested += of;
        }
    }
    println!("{left_out} of {tested} sections left out");
    assert!(left_out * 10 > tested, "{left_out} of {tested}");
    Ok(())
}

/// The water's buffers grow as sections come, with others let go and meshed anew between: every
/// section's vertices and indices are in their place in the last of them.
#[test]
#[ignore = "needs a GPU"]
fn water_is_all_there_after_its_buffers_grow() -> Result<()> {
    use crate::terrain::Terrain;
    let mut terrain = Terrain::empty();
    // Water in lone blocks, whose faces are not joined into a few.
    for x in -3..=3 {
        for z in -3..=3 {
            let mut chunk = crate::chunk::Chunk::new();
            let blocks = Arc::make_mut(&mut chunk);
            for at in (0..16 * 16 * 4).filter(|at| (at + at / 16) % 2 == 0) {
                let place = glam::IVec3::new(at % 16, 8 + at / 256 * 16, at / 16 % 16);
                blocks.set_block(place, crate::block::WATER_STILL, 0);
            }
            terrain.chunks.insert((x, z), chunk);
        }
    }
    let atlas = Atlas::load(None, true)?;
    let mut r = pollster::block_on(Renderer::new(None, &Mesh::default(), &atlas, (64, 64)))?;
    anyhow::ensure!(r.batched, "this device draws nothing from a buffer");
    let (mut grown, mut last) = (0, 0);
    let keys: Vec<_> = terrain.chunks.keys().copied().collect();
    for (at, &key) in keys.iter().enumerate() {
        r.replace_chunk(key, &Mesh::build_chunk(&terrain, key));
        if at % 7 == 6 {
            r.remove_chunk(keys[at - 3]);
        }
        if at % 11 == 10 {
            r.replace_chunk(keys[at - 9], &Mesh::build_chunk(&terrain, keys[at - 9]));
        }
        let size = r.water_mesh.vertices.as_ref().map_or(0, |b| b.size());
        grown += usize::from(size > last && last > 0);
        last = size;
    }
    assert!(grown >= 5, "grew {grown} times");
    let read = |buffer: &wgpu::Buffer| -> Result<Vec<u8>> {
        let back = r.device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: buffer.size(),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = r.device.create_command_encoder(&Default::default());
        encoder.copy_buffer_to_buffer(buffer, 0, &back, 0, buffer.size());
        r.queue.submit([encoder.finish()]);
        back.slice(..)
            .map_async(wgpu::MapMode::Read, |result| result.unwrap());
        r.device.poll(wgpu::PollType::wait_indefinitely())?;
        Ok(back.slice(..).get_mapped_range()?.to_vec())
    };
    let vertices = read(r.water_mesh.vertices.as_ref().context("vertices")?)?;
    let indices = read(r.water_indices.as_ref().context("indices")?)?;
    // `replace_chunk` keeps a chunk as one, and every seventh was let go.
    assert_eq!(r.water.entries.len(), keys.len() - keys.len() / 7);
    for (key, entry) in &r.water.entries {
        let mesh = &entry.source.mesh;
        let base = entry.base as usize;
        let bytes: &[u8] = bytemuck::cast_slice(&mesh.vertices);
        let from = base * size_of::<Vertex>();
        assert!(vertices[from..from + bytes.len()] == *bytes, "{key:?}");
        let bytes: &[u8] = bytemuck::cast_slice(&mesh.indices);
        let from = base * 12;
        assert!(indices[from..from + bytes.len()] == *bytes, "{key:?}");
    }
    Ok(())
}

/// Water drawn from the indices that stay on the GPU against the same copied each frame, over
/// a generated coast, from above, at its level and as the camera goes on.
#[test]
#[ignore = "GPU pixel comparison"]
fn water_kept_on_the_gpu_looks_the_same() -> Result<()> {
    use crate::terrain::Terrain;
    use glam::Vec3;
    let generator = crate::generation::Generator::new(173);
    let mut terrain = Terrain::empty();
    let climate = Arc::new(crate::biome::Climate::new(173));
    terrain.lighting.climate = climate;
    for x in -6..=6 {
        for z in -6..=6 {
            terrain.chunks.insert((x, z), generator.chunk(x, z));
        }
    }
    let atlas = Atlas::load(None, true)?;
    let make = |kept: bool| -> Result<Renderer> {
        let mut r = pollster::block_on(Renderer::new(None, &Mesh::default(), &atlas, (640, 480)))?;
        anyhow::ensure!(r.batched, "this device draws nothing from a buffer");
        r.batched = kept;
        r.animations = false;
        for &key in terrain.chunks.keys() {
            r.replace_chunk(key, &Mesh::build_chunk(&terrain, key));
        }
        Ok(r)
    };
    let (mut kept, mut copied) = (make(true)?, make(false)?);
    let mut camera = Camera::new(&terrain);
    let mut wet = 0;
    for shot in 0..24 {
        let turn = shot as f32 * 0.7;
        let y = [66., 80., 110., 60.][shot % 4];
        let eye = Vec3::new(turn.sin() * 40., y, turn.cos() * 40.);
        camera.look_at(eye, eye + Vec3::new(turn.cos(), -0.25, -turn.sin()) * 30.);
        let mut pictures = Vec::new();
        for r in [&mut kept, &mut copied] {
            if shot == 12 {
                // A section let go and one meshed anew, in their places among the rest.
                r.remove_chunk((1, 1));
                r.replace_chunk((0, 0), &Mesh::build_chunk(&terrain, (0, 0)));
            }
            r.update_water(&camera);
            r.update_camera(&camera);
            pictures.push(r.capture_image()?);
        }
        assert!(kept.water.stored() && !copied.water.stored());
        assert_eq!(kept.water.count, copied.water.count);
        assert_eq!(
            kept.water.count,
            kept.water.draws.iter().map(|d| d[0]).sum::<u32>()
        );
        wet += usize::from(kept.water.count > 0);
        let differ = (pictures[0].pixels().zip(pictures[1].pixels())).filter(|(a, b)| a != b);
        assert_eq!(differ.count(), 0, "view {shot}");
    }
    assert!(wet > 12, "water in {wet} views");
    Ok(())
}
