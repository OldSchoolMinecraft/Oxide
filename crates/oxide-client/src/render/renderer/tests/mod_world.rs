//! What mods draw in the world and make of its blocks, captured from a script the real mod
//! host runs. The pictures go to `.local/screenshots/mod-world/`.

use super::*;
use crate::modding::{
    mod_events::{CameraView, HostView, WorldView},
    mod_host::ModHost,
    mod_world::WorldComposite,
};
use glam::{IVec3, Vec3};

const SCRIPT: &str = r#"
    local dot = oxide.assets.image("dot.png")
    local cube = oxide.assets.model("cube.geo.json")
    oxide.blocks.glow(50, 0xFF3020)
    oxide.blocks.glow(89, 0x3060FF)
    oxide.blocks.shape(85, { boxes = {
        { 0.3, 0, 0.3, 0.7, 0.6, 0.7, tile = 4 },
        { 0.1, 0.6, 0.1, 0.9, 0.8, 0.9, tile = 4, tiles = { top = 22 } },
    } })
    -- Standing, and drawn before the particles, which the coloured lights light.
    oxide.render.place(oxide.render.shape({ { image = dot, quads = {
        { -0.5, 0, 0, 0, 1, 0.5, 0, 0, 1, 1, 0.5, 1, 0, 1, 0, -0.5, 1, 0, 0, 0 },
    } } }), 5, 64, 12.5)
    oxide.render.world("marks", function(w)
        w:box(3, 64, 10, 4, 65, 11, { color = 0x40FF40, alpha = 0.5 })
        w:box(3, 64, 10, 4, 65, 11, { color = 0xFFFFFF, edges = true, width = 0.04 })
        -- Behind the wall: one hidden by it, one that shows through.
        w:box(7, 64, 5, 8, 65, 6, { color = 0xFF00FF })
        w:box(9, 64, 5, 10, 65, 6, { color = 0xFFFF00, edges = true, width = 0.06, through = true })
        w:image(dot, 12.5, 65, 10.5, 1, 1)
        w:text(8, 67.5, 9, "§aHello §fworld", { shadow = true, scale = 1.5 })
        w:model(cube, 6, 64, 11, { yaw = 30, scale = 0.8 })
        w:line(0, 64.05, 13, 16, 64.05, 13, { color = 0x00FFFF, width = 0.08 })
    end)
"#;

/// A pack with the script, a picture of a ring and a striped cube.
fn install(root: &Path) -> Result<()> {
    let pack = root.join("mods/local/shown");
    std::fs::create_dir_all(pack.join("scripts"))?;
    std::fs::create_dir_all(pack.join("assets"))?;
    std::fs::write(
        pack.join("mod.json"),
        r#"{"format":1,"id":"shown","name":"Shown","version":"1.0.0","api":"0.13"}"#,
    )?;
    std::fs::write(pack.join("scripts/main.luau"), SCRIPT)?;
    std::fs::write(
        pack.join("assets/cube.geo.json"),
        r#"{"format_version":"1.12.0","minecraft:geometry":[{"description":
        {"identifier":"geometry.cube","texture_width":64,"texture_height":64},"bones":
        [{"name":"it","pivot":[0,0,0],"cubes":[
            {"origin":[-8,0,-8],"size":[16,12,16],"uv":[0,0]},
            {"origin":[-3,12,-3],"size":[6,6,6],"uv":[0,28]}]}]}]}"#,
    )?;
    image::RgbaImage::from_fn(64, 64, |x, y| {
        image::Rgba(if (x / 4 + y / 4) % 2 == 0 {
            [230, 160, 40, 255]
        } else {
            [90, 50, 20, 255]
        })
    })
    .save(pack.join("assets/cube.png"))?;
    image::RgbaImage::from_fn(32, 32, |x, y| {
        let far = ((x as f32 - 15.5).powi(2) + (y as f32 - 15.5).powi(2)).sqrt();
        image::Rgba(if (9. ..15.).contains(&far) {
            [255, 80, 80, 255]
        } else {
            [0; 4]
        })
    })
    .save(pack.join("assets/dot.png"))?;
    Ok(())
}

/// Stores a light's block light about it, as the world does: a step takes one, and stone
/// lets none through.
fn shine(terrain: &mut crate::terrain::Terrain, light: IVec3, level: u8) {
    let mut edge = vec![(light, level)];
    while let Some((at, level)) = edge.pop() {
        let Some(chunk) = terrain.chunks.get_mut(&(at.x >> 4, at.z >> 4)) else {
            continue;
        };
        if chunk.get_block_light(at) >= level || at != light && chunk.block_id(at) == 1 {
            continue;
        }
        Arc::make_mut(chunk).set_block_light(at, level);
        if level > 1 {
            for way in [IVec3::X, IVec3::Y, IVec3::Z] {
                edge.extend([(at + way, level - 1), (at - way, level - 1)]);
            }
        }
    }
}

/// It sets the mesher's looks, which every mesh in the process reads: run it by itself.
#[test]
#[ignore = "GPU: captures what a mod draws in the world; run it by itself"]
fn a_mod_draws_in_the_world() -> Result<()> {
    let atlas = vanilla_test_atlas().or_else(|_| Atlas::load(None, false))?;
    let root = std::env::temp_dir().join(format!("oxide-gpu-mod-world-{}", std::process::id()));
    install(&root)?;
    let mut host = ModHost::new(root.join("mods"), None, Vec::new());
    let looks = host.take_looks().context("the mod changed no looks")?;

    let mut terrain = crate::terrain::Terrain::empty();
    terrain.chunks.insert((0, 0), crate::chunk::Chunk::new());
    terrain.lighting.colors = Arc::new(atlas.colors.clone());
    // Night: the sky gives four of its fifteen.
    terrain.lighting.sky_subtracted = 11;
    for x in 0..16 {
        for z in 0..16 {
            terrain.set_remote_block(IVec3::new(x, 63, z), crate::block::STONE, 0);
        }
    }
    for x in 5..12 {
        for y in 64..66 {
            terrain.set_remote_block(IVec3::new(x, y, 8), crate::block::STONE, 0);
        }
    }
    terrain.set_remote_block(IVec3::new(2, 64, 8), crate::block::TORCH, 5);
    terrain.set_remote_block(IVec3::new(13, 64, 8), crate::block::GLOWSTONE, 0);
    terrain.set_remote_block(IVec3::new(9, 64, 11), 85, 0);
    for (light, level) in [(IVec3::new(2, 64, 8), 14), (IVec3::new(13, 64, 8), 15)] {
        shine(&mut terrain, light, level);
    }
    let mut camera = Camera::new(&terrain);
    camera.look_at(Vec3::new(8., 69., 19.), Vec3::new(8., 64.5, 8.));
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/screenshots/mod-world");
    std::fs::create_dir_all(&dir)?;
    let size = (854, 480);
    let place = Vec3::new(8., 69., 19.);

    let mut renderer =
        pollster::block_on(Renderer::new(None, &Mesh::build(&terrain), &atlas, size))?;
    renderer.set_environment(&terrain, 18_000, 0., place);
    renderer.update_camera(&camera);
    let plain = renderer.capture_image()?;
    plain.save(dir.join("plain.png"))?;

    crate::mesh::set_looks(looks.looks);
    let mesh = Mesh::build(&terrain);
    crate::mesh::set_looks(None);
    let mut renderer = pollster::block_on(Renderer::new(None, &mesh, &atlas, size))?;
    renderer.set_glow(Some(super::glow::look(&looks.glows, None)), &atlas);
    renderer.wait_for_glow();
    super::glow::light_up(&mut renderer, &terrain, &looks.glows);
    renderer.set_environment(&terrain, 18_000, 0., place);
    renderer.update_camera(&camera);
    let looked = renderer.capture_image()?;
    looked.save(dir.join("looks.png"))?;

    let view = HostView {
        in_world: true,
        gui: (427., 240.),
        camera: Some(CameraView {
            matrix: camera.relative_matrix(size.0 as f32 / size.1 as f32),
            eye: camera.precise_position(),
        }),
        blocks: Some(Arc::new(WorldView {
            chunks: terrain.chunks.clone(),
            ..WorldView::default()
        })),
        glyph_widths: atlas.ui.glyph_widths,
        ..HostView::default()
    };
    host.frame(Some(view), 0.016, true);
    let (uploads, _) = host.take_textures();
    anyhow::ensure!(uploads.len() == 2, "{} textures", uploads.len());
    for upload in uploads {
        renderer.upload_mod_texture(upload.id, upload.width, upload.height, &upload.rgba);
    }
    let mut world = WorldComposite::default();
    host.compose_world(&mut world);
    renderer.replace_mod_world(&world);
    // What a mod has standing binds its own where the coloured lights are bound: what they
    // light after it needs them back, or the card is told to stop.
    renderer.replace_relative_particles(&Mesh::build(&terrain), glam::DVec3::ZERO);
    anyhow::ensure!(world.standing.len() == 1, "nothing stands");
    anyhow::ensure!(renderer.particles.count > 0 && renderer.glow().is_some());
    let drawn = renderer.capture_image()?;
    drawn.save(dir.join("drawn.png"))?;

    let count = |image: &image::RgbaImage, test: fn([u8; 4]) -> bool| {
        image.pixels().filter(|pixel| test(pixel.0)).count()
    };
    // The torch's light is red on the ground and the glowstone's blue; neither was.
    let red: fn([u8; 4]) -> bool = |[r, g, b, _]| r > 60 && g < r / 2 && b < r / 2;
    let blue: fn([u8; 4]) -> bool = |[r, g, b, _]| b > 60 && r < b / 2 && g < b;
    let coloured = (count(&looked, red), count(&looked, blue));
    println!(
        "red {} to {}, blue {} to {}",
        count(&plain, red),
        coloured.0,
        count(&plain, blue),
        coloured.1
    );
    anyhow::ensure!(coloured.0 > 3_000 && coloured.1 > 3_000, "{coloured:?}");
    // The wall hides the one box, and the other shows through it.
    let magenta: fn([u8; 4]) -> bool = |[r, g, b, _]| r > 200 && b > 200 && g < 60;
    let yellow: fn([u8; 4]) -> bool = |[r, g, b, _]| r > 230 && g > 230 && b < 30;
    let seen = (count(&drawn, magenta), count(&drawn, yellow));
    println!("hidden {} and shown {}", seen.0, seen.1);
    anyhow::ensure!(seen.1 > 200, "the box behind the wall does not show");
    let changed = looked
        .pixels()
        .zip(drawn.pixels())
        .filter(|(a, b)| a != b)
        .count();
    anyhow::ensure!(changed > 5_000, "the mod drew {changed} pixels");
    drop(host);
    let _ = std::fs::remove_dir_all(&root);
    Ok(())
}

/// What a mod draws seen through (alpha below 1) writes no depth, so it comes after the
/// clouds, which do: a cloud behind it does not paint over it, and a cloud before it still
/// hides it. Before, the beam of Better Night Sky's visitor was lost behind Beta's clouds and
/// Better Weather's.
#[test]
#[ignore = "GPU: a mod's seen-through shapes and the clouds"]
fn a_mods_seen_through_shapes_show_over_the_clouds_behind_them() -> Result<()> {
    use crate::modding::{
        mod_ui::Source,
        mod_world::{Look, WorldList},
    };
    let mut atlas = Atlas::load(None, false)?;
    // White clouds, so the shape's green tells.
    atlas.ui.layers[11] = image::RgbaImage::from_pixel(256, 256, image::Rgba([255; 4]));
    let mut camera = Camera::new(&crate::terrain::Terrain::empty());
    camera.look_at(Vec3::new(0., 0., 3.), Vec3::ZERO);
    let size = (256, 256);
    let mut renderer = pollster::block_on(Renderer::new(None, &Mesh::default(), &atlas, size))?;
    renderer.atmosphere.fancy = true;
    renderer.update_camera(&camera);
    // A green square, half seen through, where the camera looks.
    let mut list = WorldList::default();
    list.begin(Some(CameraView {
        matrix: camera.relative_matrix(1.),
        eye: camera.precise_position(),
    }));
    let corner = |x: f64, y: f64| (glam::DVec3::new(x, y, 0.), [0., 0.]);
    list.quad(
        Source::White,
        false,
        [
            corner(-1., -1.),
            corner(1., -1.),
            corner(1., 1.),
            corner(-1., 1.),
        ],
        Look {
            rgb: 0x00FF00,
            alpha: 0.5,
            through: false,
        },
    );
    let mut world = WorldComposite::default();
    world.append(&list);
    renderer.replace_mod_world(&world);
    // A cloud as a plane across the view at `z`, white.
    let cloud_at = |renderer: &mut Renderer, z: f32| {
        let mut cloud = Mesh::default();
        crate::object_mesh::quad(
            &mut cloud,
            [
                Vec3::new(-2., -2., z),
                Vec3::new(2., -2., z),
                Vec3::new(2., 2., z),
                Vec3::new(-2., 2., z),
            ]
            .map(|corner| corner - camera.position),
            [[0., 1.], [1., 1.], [1., 0.], [0., 0.]],
            0.,
            0,
            [1.; 3],
            1.,
        );
        renderer.atmosphere.enabled = true;
        renderer.atmosphere.update(
            &renderer.device,
            &renderer.queue,
            &camera,
            renderer.size,
            0.,
            256.,
        );
        super::upload_baked_clouds(renderer, &cloud);
        renderer.atmosphere.enabled = true;
        renderer.capture_image()
    };
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/screenshots/mod-world");
    std::fs::create_dir_all(&dir)?;
    let behind = cloud_at(&mut renderer, -0.5)?;
    behind.save(dir.join("seen-through-cloud-behind.png"))?;
    let before = cloud_at(&mut renderer, 1.)?;
    before.save(dir.join("seen-through-cloud-before.png"))?;
    let [r, g, b, _] = behind.get_pixel(128, 128).0;
    println!("a cloud behind: {r} {g} {b}");
    anyhow::ensure!(
        i32::from(g) - i32::from(r).max(i32::from(b)) > 60,
        "a cloud behind the shape painted over it: {r} {g} {b}"
    );
    let [r, g, b, _] = before.get_pixel(128, 128).0;
    println!("a cloud before: {r} {g} {b}");
    anyhow::ensure!(
        i32::from(g) - i32::from(r).max(i32::from(b)) < 12,
        "a cloud before the shape did not hide it: {r} {g} {b}"
    );
    Ok(())
}
