//! Texture packs, fonts and atlas sampling.

use super::*;

#[test]
#[ignore = "GPU: HD texel-wide silhouettes must have item and cloud side walls"]
fn hd_sprite_and_cloud_side_walls() -> Result<()> {
    use glam::Vec3;
    let mut atlas = Atlas::load(None, true)?;
    for layer in &mut atlas.ui.layers {
        *layer = image::RgbaImage::new(1024, 1024);
    }
    atlas.ui.item_size = [1024; 2];
    atlas.ui.cloud_size = [1024; 2];
    // Each original-resolution slice samples a transparent column.
    // The thin opaque columns require actual HD geometry to close the silhouette.
    for y in 0..1024 {
        for x in (0..1024).step_by(4) {
            atlas.ui.layers[2].put_pixel(x, y, image::Rgba([255, 0, 255, 255]));
            atlas.ui.layers[11].put_pixel(x, y, image::Rgba([255; 4]));
        }
    }
    let terrain = crate::terrain::Terrain::empty();
    let mut camera = Camera::new(&terrain);
    let mut renderer =
        pollster::block_on(Renderer::new(None, &Mesh::default(), &atlas, (256, 256)))?;
    renderer.update_camera(&camera);
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/screenshots/texture-packs");
    std::fs::create_dir_all(&dir)?;
    let mut hand = crate::first_person::FirstPerson::default();
    for _ in 0..12 {
        hand.advance(
            0.05,
            Vec3::ZERO,
            false,
            Some(crate::inventory::ItemStack {
                id: 284,
                count: 1,
                damage: 0,
                enchants: Default::default(),
            }),
        );
    }
    let mut counts = Vec::new();
    for (name, sizes) in [("coarse", [[16; 2]; 2]), ("hd", renderer.hand_sprite_sizes)] {
        let mut mesh = hand.build_with_model(false, false, sizes);
        // View directly along the sprite's X axis, exposing its thickness.
        let origin = Vec3::from_array(mesh.vertices[0].position);
        let x = Vec3::from_array(mesh.vertices[1].position) - origin;
        let y = Vec3::from_array(mesh.vertices[3].position) - origin;
        let z = x.cross(y).normalize() * x.length();
        for vertex in &mut mesh.vertices {
            let p = Vec3::from_array(vertex.position) - origin;
            let local = Vec3::new(
                p.dot(x) / x.length_squared(),
                p.dot(y) / y.length_squared(),
                p.dot(z) / z.length_squared(),
            );
            vertex.position = [local.z * 8. + 0.25, local.y - 0.5, -1. - local.x * 0.05];
        }
        upload_mesh(&renderer.device, &renderer.queue, &mut renderer.hand, &mesh);
        let image = renderer.capture_image()?;
        counts.push(
            image
                .pixels()
                .filter(|p| p[0] > 100 && p[1] < 10 && p[2] > 100)
                .count(),
        );
        image.save(dir.join(format!("thin-item-{name}.png")))?;
    }
    assert!(
        counts[1] > counts[0] + 3000,
        "HD item walls missing: {counts:?}"
    );
    renderer.hand.count = 0;
    camera.look_at(Vec3::new(0., 110., 0.), Vec3::new(100., 110., 0.));
    renderer.set_environment(&terrain, 6000, 0., camera.position);
    renderer.update_camera(&camera);
    let mut centers = Vec::new();
    for (name, size) in [("coarse", [256; 2]), ("hd", [1024; 2])] {
        renderer.atmosphere.texture_size = size;
        renderer.atmosphere.update(
            &renderer.device,
            &renderer.queue,
            &camera,
            renderer.size,
            0.,
        );
        let image = renderer.capture_image()?;
        centers.push(*image.get_pixel(128, 128));
        image.save(dir.join(format!("thin-cloud-{name}.png")))?;
    }
    assert_ne!(centers[0], centers[1], "HD cloud walls disappeared");
    let base = Atlas::load(None, true)?;
    renderer.reload_assets(&base);
    assert_eq!(renderer.hand_sprite_sizes, [[16; 2]; 2]);
    assert_eq!(renderer.atmosphere.texture_size, [256; 2]);
    Ok(())
}

#[test]
#[ignore = "GPU: HD texel-wide silhouettes must have side walls on dropped and held sprites"]
fn hd_entity_sprite_side_walls() -> Result<()> {
    use crate::entities::{Entities, Kind, Update};
    use glam::{DVec3, Vec3};
    let mut atlas = Atlas::load(None, true)?;
    for layer in &mut atlas.ui.layers {
        *layer = image::RgbaImage::new(1024, 1024);
    }
    atlas.ui.item_size = [1024; 2];
    // Lone opaque pixels. Each original-resolution strip reads a wholly transparent row or
    // column: only a strip for every HD pixel finds them and gives them their sides.
    for y in (0..1024).step_by(4) {
        for x in (0..1024).step_by(4) {
            atlas.ui.layers[2].put_pixel(x, y, image::Rgba([255, 0, 255, 255]));
        }
    }
    let terrain = crate::terrain::Terrain::empty();
    let mut camera = Camera::new(&terrain);
    let mut renderer =
        pollster::block_on(Renderer::new(None, &Mesh::default(), &atlas, (256, 256)))?;
    assert_eq!(renderer.hand_sprite_sizes[0], [64; 2]);
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/screenshots/texture-packs");
    std::fs::create_dir_all(&dir)?;
    let now = std::time::Instant::now();
    let spawn = |kind, held: Option<u16>| -> Result<Entities> {
        let mut entities = Entities::default();
        entities.apply(
            Update::Spawn {
                id: 1,
                kind,
                position: DVec3::new(8.5, 64., 8.5),
                yaw: 0.,
                pitch: 0.,
                metadata: Default::default(),
            },
            now,
        )?;
        if let Some(id) = held {
            entities.apply(
                Update::Equipment {
                    id: 1,
                    slot: 0,
                    stack: Some(crate::inventory::ItemStack {
                        id,
                        count: 1,
                        damage: 0,
                        enchants: Default::default(),
                    }),
                },
                now,
            )?;
        }
        Ok(entities)
    };
    let dropped = spawn(
        Kind::Item {
            id: 264,
            damage: 0,
            count: 1,
        },
        None,
    )?;
    // Another player, a diamond in hand.
    let holder = spawn(Kind::Player("Holder".into()), Some(264))?;
    crate::object_mesh::set_items_3d(true);
    // The drop has turned by its phase alone: along its own X it is seen edge on.
    let phase = dropped.tracked[&1].drop_phase;
    let edge_on = Vec3::new(phase.cos(), 0., -phase.sin());
    let face_on = Vec3::new(phase.sin(), 0., phase.cos());
    for (name, entities, target, eye) in [
        (
            "dropped",
            &dropped,
            Vec3::new(8.5, 64.35, 8.5),
            [
                edge_on * 0.9,
                -edge_on * 0.9,
                (edge_on + face_on * 0.5 + Vec3::Y * 0.4) * 0.8,
            ],
        ),
        (
            "held",
            &holder,
            Vec3::new(8.5, 64.9, 8.9),
            [
                Vec3::new(1.4, 0.2, 0.),
                Vec3::new(-1.4, 0.2, 0.3),
                Vec3::new(0.3, 1.2, 0.8),
            ],
        ),
    ] {
        let mut counts = Vec::new();
        for (detail, sizes) in [("coarse", [[16; 2]; 2]), ("hd", renderer.hand_sprite_sizes)] {
            crate::equipment::set_sprite_pixels(sizes);
            let mut count = 0;
            for (turn, eye) in eye.into_iter().enumerate() {
                camera.look_at(target + eye, target);
                let origin = camera.precise_position();
                let mesh = crate::entity_mesh::build_world(entities, now, 0., None, origin);
                renderer.replace_relative_entities(&mesh, origin);
                renderer.update_camera(&camera);
                let image = renderer.capture_image()?;
                count += image
                    .pixels()
                    .filter(|p| p[0] > 40 && p[1] < 10 && p[2] > 40)
                    .count();
                image.save(dir.join(format!("thin-{name}-{detail}-{turn}.png")))?;
            }
            counts.push(count);
        }
        assert!(
            counts[1] > counts[0] * 2 + 300,
            "HD {name} sprite walls missing: {counts:?}"
        );
    }
    crate::object_mesh::set_items_3d(false);
    // Default restores Beta's strips.
    let base = Atlas::load(None, true)?;
    renderer.reload_assets(&base);
    let mut mesh = Mesh::default();
    crate::equipment::append_sprite(&mut mesh, 0, 17., glam::Mat4::IDENTITY, 1.);
    assert_eq!(mesh.vertices.len(), 66 * 4);
    Ok(())
}

#[test]
#[ignore = "GPU: optional user-owned PureBDCraft pack, native HD sheets and MCPatcher strips"]
fn purebdcraft_pack_round_trip() -> Result<()> {
    let path = std::env::var_os("OXIDE_TEST_TEXTURE_PACK")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| crate::assets::texture_pack_folder().join("Sphax PureBDCraft.zip"));
    if !path.is_file() {
        eprintln!("Skipping optional PureBDCraft check: set OXIDE_TEST_TEXTURE_PACK to its ZIP");
        return Ok(());
    }
    let base = Atlas::load(None, false)?;
    let atlas = base.clone().with_pack(&path)?;
    assert_eq!(atlas.pixels.dimensions(), (2048, 4096));
    assert_eq!(atlas.skins[33].dimensions(), (4096, 4096));
    assert_eq!(atlas.skins[34].dimensions(), (2048, 2048));
    assert_eq!(atlas.skins[0].width(), 1024);
    assert_eq!(atlas.ui.layers[2].width(), 2048);
    assert_eq!(atlas.animations.len(), 6);
    let terrain = crate::terrain::Terrain::empty();
    let camera = Camera::new(&terrain);
    let mut renderer =
        pollster::block_on(Renderer::new(None, &Mesh::default(), &base, (1024, 512)))?;
    renderer.reload_assets(&atlas);
    renderer.update_camera(&camera);
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/screenshots/texture-packs");
    std::fs::create_dir_all(&dir)?;
    // Exact texels from 4K paintings and 2K particles, through the production shader.
    for (sheet, name) in [(33, "purebdcraft-paintings"), (34, "purebdcraft-particles")] {
        let mut b = crate::hud::Builder {
            mesh: Mesh::default(),
            scale: 1.,
            glyph_widths: &atlas.ui.glyph_widths,
        };
        b.quad(
            [0., 0., 512., 512.],
            [[0., 1.], [1., 1.], [1., 0.], [0., 0.]],
            14.,
            sheet,
            [1.; 3],
        );
        renderer.replace_ui(&b.mesh, true);
        let image = renderer.capture_image()?;
        let source = &atlas.skins[sheet as usize];
        let scale = source.width() / 512;
        let mut checked = 0;
        for y in 0..512 {
            for x in 0..512 {
                let expected = source.get_pixel(x * scale + scale / 2, y * scale + scale / 2);
                if expected[3] == 255 {
                    assert_eq!(image.get_pixel(x, y), expected, "{name} at {x},{y}");
                    checked += 1;
                }
            }
        }
        assert!(checked > 1000);
        image.save(dir.join(format!("{name}.png")))?;
    }
    let mut b = crate::hud::Builder {
        mesh: Mesh::default(),
        scale: 1.,
        glyph_widths: &atlas.ui.glyph_widths,
    };
    for (i, tile) in [205, 206, 237, 31, 47, 61].into_iter().enumerate() {
        b.quad(
            [i as f32 * 128., 0., 128., 128.],
            [[0., 1.], [1., 1.], [1., 0.], [0., 0.]],
            0.,
            tile,
            [1.; 3],
        );
    }
    renderer.replace_ui(&b.mesh, true);
    renderer.water_last_tick = std::time::Instant::now();
    renderer.update_water(&camera);
    let first = renderer.capture_image()?;
    for animation in &atlas.animations {
        let tile = animation.tiles[0];
        let index = [205, 206, 237, 31, 47, 61]
            .iter()
            .position(|t| *t == tile)
            .unwrap();
        for y in 0..128 {
            for x in 0..128 {
                let offset = (y * 128 + x) * 4;
                let expected = &animation.frame(0)[offset..offset + 4];
                if expected[3] == 255 {
                    assert_eq!(
                        &first.get_pixel(index as u32 * 128 + x as u32, y as u32).0,
                        expected,
                        "animation tile {tile} at {x},{y}"
                    );
                }
            }
        }
    }
    renderer.water_last_tick -= Duration::from_millis(100);
    renderer.update_water(&camera);
    let second = renderer.capture_image()?;
    assert!(first != second, "custom strips must advance on the GPU");
    first.save(dir.join("purebdcraft-animations-0.png"))?;
    second.save(dir.join("purebdcraft-animations-2.png"))?;
    renderer.animations = false;
    renderer.water_last_tick -= Duration::from_millis(200);
    renderer.update_water(&camera);
    assert!(
        second == renderer.capture_image()?,
        "disabled animations must freeze pack strips"
    );
    renderer.animations = true;
    renderer.reload_assets(&base);
    renderer.update_water(&camera);
    assert!(renderer.pack_animations.is_empty());
    assert_eq!(renderer.atlas_texture.width(), base.pixels.width());
    assert!(second != renderer.capture_image()?);
    renderer.reload_assets(&atlas);
    renderer.water_last_tick = std::time::Instant::now();
    renderer.update_water(&camera);
    assert_eq!(
        first,
        renderer.capture_image()?,
        "reselection starts strips at frame zero"
    );
    let mut gui = crate::gui::Gui::new(true);
    gui.screen = crate::gui::Screen::TexturePacks;
    gui.packs = crate::assets::texture_packs(None, &base, &[])?;
    gui.selected = gui
        .packs
        .iter()
        .position(|p| p.path.as_ref() == Some(&path));
    renderer.replace_ui(
        &gui.build((1024, 512), [0.; 2], &atlas.ui.glyph_widths, None),
        true,
    );
    renderer
        .capture_image()?
        .save(dir.join("purebdcraft-picker.png"))?;
    // Exercise the actual pack's extruded golden shovel and cloud texture.
    assert_eq!(renderer.hand_sprite_sizes, [[128; 2]; 2]);
    assert_eq!(renderer.atmosphere.texture_size, [2048; 2]);
    renderer.replace_ui(&Mesh::default(), false);
    let mut hand = crate::first_person::FirstPerson::default();
    for _ in 0..12 {
        hand.advance(
            0.05,
            glam::Vec3::ZERO,
            false,
            Some(crate::inventory::ItemStack {
                id: 284,
                count: 1,
                damage: 0,
                enchants: Default::default(),
            }),
        );
    }
    let mut camera = camera;
    camera.look_at(
        glam::Vec3::new(8., 104., 8.),
        glam::Vec3::new(8., 108., -40.),
    );
    renderer.set_environment(&terrain, 6000, 0., camera.position);
    renderer.update_camera(&camera);
    let mut captures = Vec::new();
    for (name, sizes, cloud_size) in [
        ("coarse", [[16; 2]; 2], [256; 2]),
        (
            "hd",
            renderer.hand_sprite_sizes,
            renderer.atmosphere.texture_size,
        ),
    ] {
        upload_mesh(
            &renderer.device,
            &renderer.queue,
            &mut renderer.hand,
            &hand.build_with_model(false, false, sizes),
        );
        renderer.atmosphere.texture_size = cloud_size;
        renderer.atmosphere.update(
            &renderer.device,
            &renderer.queue,
            &camera,
            renderer.size,
            0.,
        );
        let image = renderer.capture_image()?;
        image.save(dir.join(format!("purebdcraft-shovel-clouds-{name}.png")))?;
        captures.push(image);
    }
    assert_ne!(captures[0], captures[1]);
    println!(
        "PureBDCraft loaded with native HD sheets, six animated strips and default restoration: {}",
        path.display()
    );
    Ok(())
}

#[test]
#[ignore = "GPU: selected texture-pack font pixels, widths and default restoration"]
fn pack_font_reloads() -> Result<()> {
    use std::io::{Cursor, Write};
    let base = Atlas::load(None, false)?;
    let mut font = image::RgbaImage::new(256, 256);
    for y in 64..78 {
        for x in 16..22 {
            font.put_pixel(x, y, image::Rgba([0, 255, 255, 255]));
        }
    }
    let mut png = Cursor::new(Vec::new());
    font.write_to(&mut png, image::ImageFormat::Png)?;
    let path = std::env::temp_dir().join(format!("oxide-pack-font-{}.zip", std::process::id()));
    let mut archive = zip::ZipWriter::new(std::fs::File::create(&path)?);
    archive.start_file("font/default.png", zip::write::SimpleFileOptions::default())?;
    archive.write_all(png.get_ref())?;
    archive.finish()?;
    let selected = base.clone().with_pack(&path)?;
    std::fs::remove_file(path)?;
    assert_eq!(selected.ui.glyph_widths[65], 4);
    let build = |widths| {
        let mut b = crate::hud::Builder {
            mesh: Mesh::default(),
            scale: 1.,
            glyph_widths: widths,
        };
        b.text("AA", 8., 8., [1.; 3]);
        b.mesh
    };
    let mut terrain = crate::terrain::Terrain::empty();
    terrain.chunks.insert((0, 0), crate::chunk::Chunk::new());
    terrain.set_remote_block(glam::IVec3::new(0, 64, 0), crate::block::GRASS, 0);
    let world = Mesh::build(&terrain);
    assert!(!world.indices.is_empty());
    let mut renderer = pollster::block_on(Renderer::new(None, &world, &base, (128, 64)))?;
    renderer.update_camera(&Camera::new(&crate::terrain::Terrain::empty()));
    renderer.replace_ui(&build(&base.ui.glyph_widths), true);
    let before = renderer.capture_image()?;
    renderer.reload_assets(&selected);
    assert_eq!(renderer.index_count, world.indices.len() as u32);
    renderer.replace_ui(&build(&selected.ui.glyph_widths), true);
    let after = renderer.capture_image()?;
    let cyan = |pixels: &image::RgbaImage| {
        pixels
            .pixels()
            .filter(|p| p[0] < 30 && p[1] > 220 && p[2] > 220)
            .count()
    };
    assert!(
        cyan(&after) > cyan(&before) + 20,
        "The selected pack's glyphs must reach the GPU"
    );
    renderer.reload_assets(&base);
    assert_eq!(renderer.index_count, world.indices.len() as u32);
    renderer.replace_ui(&build(&base.ui.glyph_widths), true);
    assert_eq!(renderer.capture_image()?, before);
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/screenshots/texture-packs");
    std::fs::create_dir_all(&dir)?;
    before.save(dir.join("font-default.png"))?;
    after.save(dir.join("font-custom.png"))?;
    Ok(())
}

#[test]
#[ignore = "GPU: native HD item detail, instrument upload and texture pack menu capture"]
fn pack_native_ui_resolution() -> Result<()> {
    let base = Atlas::load(None, false)?;
    let mut atlas = base.clone();
    for pixels in &mut atlas.ui.layers {
        *pixels = image::imageops::resize(pixels, 512, 512, image::imageops::FilterType::Nearest);
    }
    atlas.ui.layers[2] = image::RgbaImage::from_fn(512, 512, |x, _| {
        image::Rgba(if x % 2 == 0 {
            [255, 0, 0, 255]
        } else {
            [0, 0, 255, 255]
        })
    });
    let mut renderer =
        pollster::block_on(Renderer::new(None, &Mesh::default(), &atlas, (512, 512)))?;
    renderer.update_camera(&Camera::new(&crate::terrain::Terrain::empty()));
    assert_eq!(renderer.ui_texture.width(), 512);
    let mut b = crate::hud::Builder {
        mesh: Mesh::default(),
        scale: 1.,
        glyph_widths: &atlas.ui.glyph_widths,
    };
    b.sprite([0., 0., 512., 512.], [0., 0., 256., 256.], 6.);
    renderer.replace_ui(&b.mesh, true);
    let image = renderer.capture_image()?;
    for x in 0..512 {
        let expected = if x % 2 == 0 {
            [255, 0, 0, 255]
        } else {
            [0, 0, 255, 255]
        };
        assert_eq!(image.get_pixel(x, 256).0, expected, "HD texel {x} was lost");
    }
    renderer.reload_assets(&base);
    assert_eq!(renderer.ui_texture.width(), base.ui.layers[0].width());
    assert_ne!(renderer.capture_image()?, image);
    renderer.reload_assets(&atlas);
    assert_eq!(renderer.capture_image()?, image);
    renderer.update_instruments(0.05, glam::DVec3::ZERO, 0., glam::IVec3::ZERO, 6000, 0);
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/screenshots/texture-packs");
    std::fs::create_dir_all(&dir)?;
    image.save(dir.join("native-512-items.png"))?;
    let mut gui = crate::gui::Gui::new(true);
    gui.screen = crate::gui::Screen::TexturePacks;
    gui.packs = vec![crate::assets::TexturePack::default_pack(&atlas); 16];
    for (i, pack) in gui.packs.iter_mut().enumerate().skip(1) {
        pack.name = format!("Synthetic pack {i}.zip");
        pack.description = [
            "First description line".into(),
            "Second description line".into(),
        ];
        pack.thumbnail = image::RgbaImage::from_pixel(
            32,
            32,
            image::Rgba([((30 * i) % 256) as u8, 80, 120, 255]),
        );
    }
    gui.selected = Some(1);
    let mut captures = Vec::new();
    for (name, scroll) in [("packs", 0.), ("packs-scrolled", 100.)] {
        gui.list.scrolled = scroll;
        renderer.replace_ui(
            &gui.build((512, 512), [0.; 2], &atlas.ui.glyph_widths, None),
            true,
        );
        let capture = renderer.capture_image()?;
        capture.save(dir.join(format!("{name}.png")))?;
        captures.push(capture);
    }
    assert_ne!(captures[0], captures[1], "The overflow list must scroll");
    Ok(())
}

#[test]
#[ignore = "requires a working GPU"]
fn legacy_tint_keeps_saturation() -> Result<()> {
    let mut atlas = Atlas::load(None, true)?;
    atlas.pixels = image::RgbaImage::from_pixel(256, 256, image::Rgba([128, 200, 64, 255]));
    let mesh = Mesh {
        vertices: [[-1., -1., 0.], [1., -1., 0.], [1., 1., 0.], [-1., 1., 0.]]
            .map(|position| Vertex {
                #[cfg(debug_assertions)]
                prism: Default::default(),
                position_low: [0.; 3],
                position,
                uv: [0.5; 2],
                tint: [0.25, 0.75, 0.5],
                shade: 0.5,
                mode: 0.,
                tile: 0,
            })
            .to_vec(),
        indices: vec![0, 1, 2, 0, 2, 3],
    };
    let renderer = pollster::block_on(Renderer::new(None, &mesh, &atlas, (64, 64)))?;
    let uniform = CameraUniform {
        matrix: glam::Mat4::IDENTITY.to_cols_array_2d(),
        inverse_matrix: glam::Mat4::IDENTITY.to_cols_array_2d(),
        relative_matrix: glam::Mat4::from_translation(glam::Vec3::new(0., 0., 0.5))
            .to_cols_array_2d(),
        entity_offset: [0.; 4],
        position: [0.; 4],
        position_low: [0.; 4],
        viewport: [64., 64., 64., 256.],
        sky: [0.; 4],
        fog: [0.; 4],
    };
    renderer
        .queue
        .write_buffer(&renderer.uniform, 0, bytemuck::bytes_of(&uniform));
    let image = renderer.capture_image()?;
    for pixel in image.pixels() {
        for (got, expected) in pixel.0.into_iter().zip([16, 75, 16, 255]) {
            assert!(
                got.abs_diff(expected) <= 1,
                "Legacy multiplication changed: {pixel:?}"
            );
        }
    }
    Ok(())
}

#[test]
#[ignore = "requires a working GPU"]
fn atlas_edge_texels_are_full_width() -> Result<()> {
    // A 16x16 tile fills a 256x256 screen. Every source pixel must occupy
    // exactly 16 screen pixels, including all four tile edges.
    let mut pixels = image::RgbaImage::from_pixel(256, 256, image::Rgba([255, 0, 255, 255]));
    for y in 0..16 {
        for x in 0..16 {
            pixels.put_pixel(
                48 + x,
                64 + y,
                image::Rgba([(x * 16) as u8, (y * 16) as u8, 64, 255]),
            );
        }
    }
    let atlas = Atlas {
        animations: Vec::new(),
        missing_textures: false,
        #[cfg(debug_assertions)]
        material_maps: Default::default(),
        pack_icons: Default::default(),
        colors: Default::default(),
        ui: Default::default(),
        pixels,
        source: "GPU regression fixture".into(),
        skins: Vec::new(),
    };
    let vertices = [
        ([-1., -1., 0.], [0., 1.]),
        ([1., -1., 0.], [1., 1.]),
        ([1., 1., 0.], [1., 0.]),
        ([-1., 1., 0.], [0., 0.]),
    ]
    .map(|(position, uv)| Vertex {
        #[cfg(debug_assertions)]
        prism: Default::default(),
        position_low: [0.; 3],
        position,
        uv,
        tint: [1.; 3],
        shade: 1.,
        mode: 0.,
        tile: 67,
    })
    .to_vec();
    let mesh = Mesh {
        vertices,
        indices: vec![0, 1, 2, 0, 2, 3],
    };
    let renderer = pollster::block_on(Renderer::new(None, &mesh, &atlas, (256, 256)))?;
    let uniform = CameraUniform {
        matrix: glam::Mat4::IDENTITY.to_cols_array_2d(),
        inverse_matrix: glam::Mat4::IDENTITY.to_cols_array_2d(),
        relative_matrix: glam::Mat4::from_translation(glam::Vec3::new(0., 0., 0.5))
            .to_cols_array_2d(),
        entity_offset: [0.; 4],
        position: [0.; 4],
        position_low: [0.; 4],
        viewport: [256., 256., 64., 256.],
        sky: [0.; 4],
        fog: [0.; 4],
    };
    renderer
        .queue
        .write_buffer(&renderer.uniform, 0, bytemuck::bytes_of(&uniform));
    let image = renderer.capture_image()?;
    for (x, y, pixel) in image.enumerate_pixels() {
        let expected = [(x / 16 * 16) as u8, (y / 16 * 16) as u8, 64, 255];
        for (got, want) in pixel.0.into_iter().zip(expected) {
            assert!(
                got.abs_diff(want) <= 1,
                "Uneven/bleeding texel at ({x},{y}): {pixel:?}, expected {expected:?}"
            );
        }
    }
    Ok(())
}
