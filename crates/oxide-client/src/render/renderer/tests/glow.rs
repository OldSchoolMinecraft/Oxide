//! Coloured light and the halo, as they are drawn (`renderer::glow`).
use super::*;
use crate::{
    block,
    glow::{Field, Halo, Lamps},
    terrain::Terrain,
};
use glam::{IVec3, Vec3};
use image::RgbaImage;

pub(super) type Lit = Vec<((u8, Option<u8>), [f32; 3])>;

/// What the better-light mod asks for, from the mod itself as the real host runs it.
fn better_light() -> Result<(Lit, Halo)> {
    let root = std::env::temp_dir().join(format!("oxide-gpu-glow-{}", std::process::id()));
    let installed = root.join("mods/local/better-light");
    std::fs::create_dir_all(installed.join("scripts"))?;
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../mods/better-light");
    for file in ["mod.json", "scripts/main.luau"] {
        std::fs::copy(source.join(file), installed.join(file))?;
    }
    let mut host = crate::modding::mod_host::ModHost::new(root.join("mods"), None, Vec::new());
    let looked = host.take_looks().context("the mod set no colours")?;
    let halo = host.halo().context("the mod set no halo")?;
    drop(host);
    let _ = std::fs::remove_dir_all(&root);
    Ok((looked.glows, halo))
}

/// The colours better-light had before: BetterLight's own.
fn old_lights() -> crate::mesh::LightColors {
    let warm = crate::biome::rgb(0xFFD249);
    crate::mesh::LightColors::new(
        [10, 11, 50, 51, 89]
            .map(|id| ((id, None), warm))
            .into_iter()
            .chain([((76, None), [1., 0., 0.])]),
    )
}

/// Flat land of `surface` at 63 with `blocks` on it, lit as the game lights it.
fn land(reach: i32, surface: u8, blocks: &[(IVec3, u8, u8)]) -> Terrain {
    let mut terrain = Terrain::empty();
    for x in -reach..reach {
        for z in -reach..reach {
            let mut chunk = crate::chunk::Chunk::new();
            let made = Arc::make_mut(&mut chunk);
            for column in 0..256 {
                for y in 0..64 {
                    let at = IVec3::new(column / 16, y, column % 16);
                    let id = if y == 63 { surface } else { block::STONE };
                    made.set_block(at, id, 0);
                    made.set_sky_light(at, 0);
                }
            }
            terrain.chunks.insert((x, z), chunk);
        }
    }
    let mut changed = Vec::new();
    let mut columns = std::collections::BTreeSet::new();
    for (at, id, state) in blocks {
        terrain.set_remote_block(*at, *id, *state);
        if columns.insert((at.x, at.z)) {
            changed.push(*at);
        }
    }
    terrain.relight_changed(&changed, &mut Default::default());
    terrain
}

/// Works out all of a world's coloured light and gives it to the renderer.
pub(super) fn light_up(renderer: &mut Renderer, terrain: &Terrain, glows: &Lit) -> usize {
    let mut field = Field::new(Arc::new(Lamps::new(glows.iter().copied())));
    for (key, chunk) in &terrain.chunks {
        field.set(*key, chunk.clone());
    }
    let mut lit = 0;
    while !field.idle() {
        for (key, brick) in field.work((0, 0)) {
            lit += usize::from(brick.is_some());
            renderer.set_glow_section(key, brick.as_ref());
        }
    }
    lit
}

pub(super) fn look(glows: &Lit, halo: Option<Halo>) -> GlowLook {
    GlowLook {
        lamp: Lamps::new(glows.iter().copied()).color(block::TORCH, 5),
        lamps: glows.iter().map(|((id, _), _)| *id).collect(),
        halo,
    }
}

struct Scene {
    name: &'static str,
    terrain: Terrain,
    eye: Vec3,
    target: Vec3,
}

/// The four scenes: a cave with torches, a lava lake, a hall of glowstone and what else
/// glows, and a village.
fn scenes() -> Vec<Scene> {
    let at = IVec3::new;
    let mut cave = Vec::new();
    for x in -14..=14_i32 {
        for z in -10..=10_i32 {
            for y in 64..=72_i32 {
                let (dx, dy, dz) = (x as f32 / 13., (y - 64) as f32 / 7., z as f32 / 9.);
                let rough = ((x * 7 + y * 13 + z * 5).rem_euclid(5)) as f32 * 0.04;
                let rock = dx * dx + dy * dy + dz * dz + rough > 1.;
                let id = match (rock, (x + y * 3 + z * 2).rem_euclid(17)) {
                    (false, _) => continue,
                    (_, 0) => block::COAL_ORE,
                    (_, 1) => block::IRON_ORE,
                    _ => block::STONE,
                };
                cave.push((at(x, y, z), id, 0));
            }
            cave.push((at(x, 73, z), block::STONE, 0));
            cave.push((at(x, 74, z), block::STONE, 0));
        }
    }
    for (x, z) in [(-7, -3), (0, 4), (6, -4), (3, 0)] {
        cave.push((at(x, 64, z), block::TORCH, 5));
    }
    cave.push((at(-3, 64, 1), block::REDSTONE_TORCH_LIT, 5));
    cave.push((at(9, 64, 2), block::REDSTONE_ORE_LIT, 0));
    cave.push((at(9, 64, 1), block::REDSTONE_ORE, 0));
    cave.push((at(1, 64, -4), block::COBBLESTONE, 0));

    let mut lake = Vec::new();
    for x in -20..=20_i32 {
        for z in -20..=20_i32 {
            let shore = (x * x + z * z) as f32 + ((x * 5 + z * 3).rem_euclid(7) * 6) as f32;
            if shore < 130. {
                lake.push((at(x, 63, z), block::LAVA_STILL, 0));
            } else if shore > 190. && (x * 3 + z * 11).rem_euclid(13) == 0 {
                lake.push((at(x, 64, z), block::NETHERRACK, 0));
                lake.push((at(x, 65, z), block::FIRE, 0));
            } else if (x * 5 + z * 7).rem_euclid(11) == 0 {
                lake.push((at(x, 64, z), block::STONE, 0));
                lake.push((at(x, 65, z), block::STONE, 0));
            }
        }
    }

    let mut hall = Vec::new();
    for x in -9..=9_i32 {
        for z in -9..=9_i32 {
            for y in 64..=70 {
                if x.abs() == 9 || z == -9 || y == 70 {
                    hall.push((at(x, y, z), block::SNOW_BLOCK, 0));
                }
            }
        }
    }
    for (x, id, state) in [
        (-7, block::GLOWSTONE, 0),
        (-5, block::PUMPKIN_LIT, 0),
        (-3, block::FURNACE_LIT, 3),
        (-1, block::REDSTONE_ORE_LIT, 0),
        (1, block::REDSTONE_ORE, 0),
        (3, block::TORCH, 5),
        (5, block::REDSTONE_TORCH_LIT, 5),
        (7, block::REPEATER_LIT, 0),
    ] {
        hall.push((at(x, 64, -5), id, state));
        hall.push((at(x - 1, 64, -5), block::WOOL, 11));
        hall.push((at(x - 1, 65, -5), block::WOOL, 11));
    }
    for x in -2..=1 {
        for y in 64..=68 {
            let frame = x == -2 || x == 1 || y == 64 || y == 68;
            let id = if frame {
                block::OBSIDIAN
            } else {
                block::PORTAL
            };
            hall.push((at(x, y, -8), id, u8::from(!frame)));
        }
    }
    for x in -8..=-4 {
        hall.push((at(x, 64, 0), block::SLAB, 0));
        hall.push((at(x, 64, 2), block::TALL_GRASS, 1));
        hall.push((at(x + 9, 63, 1), block::WATER_STILL, 0));
        hall.push((at(x + 9, 63, 2), block::WATER_STILL, 0));
    }

    // Signs on a wall of planks and on posts, by torches: their boards are planks too, so
    // they should take the light as the wall does.
    let mut signs = Vec::new();
    for x in -5..=5_i32 {
        for y in 64..=67 {
            signs.push((at(x, y, -3), block::WOOD, 0));
        }
    }
    for x in [-4, -1, 2] {
        signs.push((at(x, 65, -2), block::WALL_SIGN, 3));
    }
    for x in [-3, 3] {
        signs.push((at(x, 64, 0), block::SIGN, 0));
    }
    for x in [-2, 1, 4] {
        signs.push((at(x, 64, -2), block::TORCH, 5));
    }
    // And one sign right by a bright lamp.
    signs.push((at(0, 66, -3), block::GLOWSTONE, 0));

    let village = crate::benchmark::lights::scene(IVec3::new(0, 64, 0), |_, _| 63);
    let village: Vec<_> = village
        .into_iter()
        .filter(|(p, ..)| p.x.abs() < 46 && p.z.abs() < 46)
        .collect();
    vec![
        Scene {
            name: "cave",
            terrain: land(2, block::STONE, &cave),
            eye: Vec3::new(-9., 67., 4.5),
            target: Vec3::new(4., 64.5, -1.),
        },
        Scene {
            name: "lava",
            terrain: land(2, block::GRASS, &lake),
            eye: Vec3::new(-2., 72., 24.),
            target: Vec3::new(0., 63., 2.),
        },
        Scene {
            name: "hall",
            terrain: land(2, block::GRASS, &hall),
            eye: Vec3::new(0.5, 67.5, 7.5),
            target: Vec3::new(0., 65., -6.),
        },
        Scene {
            name: "signs",
            terrain: land(1, block::GRASS, &signs),
            eye: Vec3::new(0.5, 65.6, 4.),
            target: Vec3::new(0.5, 65., -2.),
        },
        Scene {
            name: "village",
            terrain: land(3, block::GRASS, &village),
            eye: Vec3::new(0.5, 76., 0.5),
            target: Vec3::new(20., 66., -8.),
        },
    ]
}

/// As the renderer draws it: without colour, as better-light drew it before, and now.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Way {
    Off,
    Old,
    New,
}

/// The clouds where they are at the start: pictures taken one after another then differ by
/// what is asked of them alone.
fn stop_clouds(renderer: &mut Renderer) {
    renderer.animations = false;
    renderer.atmosphere.started = web_time::Instant::now();
}

fn draw(
    scene: &mut Scene,
    atlas: &Atlas,
    size: (u32, u32),
    time: i64,
    way: Way,
) -> Result<Renderer> {
    scene.terrain.lighting.colors = Arc::new(atlas.colors.clone());
    scene.terrain.lighting.sky_subtracted = crate::lighting::sky_subtracted(time, 0, 0., 0.);
    crate::mesh::set_light_colors((way == Way::Old).then(old_lights));
    let mut renderer = pollster::block_on(Renderer::new_with_backend(
        None,
        &Mesh::default(),
        atlas,
        size,
        crate::settings::GraphicsBackend::Auto,
        std::env::var_os("OXIDE_INTEGRATED").is_some(),
    ))?;
    for key in scene.terrain.chunks.keys().copied().collect::<Vec<_>>() {
        renderer.rebuild_column(&scene.terrain, key);
    }
    crate::mesh::set_light_colors(None);
    let mut camera = Camera::new(&scene.terrain);
    camera.look_at(scene.eye, scene.target);
    renderer.set_environment(&scene.terrain, time, 0., scene.eye);
    renderer.update_water(&camera);
    if way == Way::New {
        let (glows, halo) = better_light()?;
        renderer.set_glow(Some(look(&glows, Some(halo))), atlas);
        renderer.wait_for_glow();
        light_up(&mut renderer, &scene.terrain, &glows);
    }
    stop_clouds(&mut renderer);
    renderer.update_camera(&camera);
    Ok(renderer)
}

fn pictures() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/screenshots/better-light")
}

/// Every scene at noon, at dusk and at midnight, side by side: without the mod, as it was,
/// and as it is. The old light is the mesher's, for the whole process: run it by itself.
#[test]
#[ignore = "GPU: captures better-light's scenes before and after; run it by itself"]
fn better_light_before_and_after() -> Result<()> {
    let atlas = vanilla_test_atlas()?;
    let dir = pictures();
    std::fs::create_dir_all(&dir)?;
    let size = (640, 360);
    let only = std::env::var("OXIDE_GLOW_SCENE").ok();
    for mut scene in scenes() {
        if only.as_deref().is_some_and(|only| only != scene.name) {
            continue;
        }
        let mut sheet = RgbaImage::new(size.0 * 3, size.1 * 3);
        for (row, (hour, time)) in [("noon", 6_000), ("dusk", 12_800), ("midnight", 18_000)]
            .into_iter()
            .enumerate()
        {
            for (column, way) in [Way::Off, Way::Old, Way::New].into_iter().enumerate() {
                let renderer = draw(&mut scene, &atlas, size, time, way)?;
                let mut picture = renderer.capture_image()?;
                for pixel in picture.pixels_mut() {
                    pixel[3] = 255;
                }
                if hour == "midnight" {
                    let large = draw(&mut scene, &atlas, (1280, 720), time, way)?;
                    let mut large = large.capture_image()?;
                    for pixel in large.pixels_mut() {
                        pixel[3] = 255;
                    }
                    large.save(dir.join(format!("{}-midnight-{way:?}.png", scene.name)))?;
                }
                image::imageops::replace(
                    &mut sheet,
                    &picture,
                    (column as u32 * size.0).into(),
                    (row as u32 * size.1).into(),
                );
            }
        }
        sheet.save(dir.join(format!("{}.png", scene.name)))?;
    }
    Ok(())
}

fn size_of_room() -> (u32, u32) {
    (480, 270)
}

/// A dark room of snow with `lamp` in the middle of its floor.
fn room(lamp: Option<(u8, u8)>) -> Scene {
    let mut blocks = Vec::new();
    for x in -6..=6_i32 {
        for z in -6..=6_i32 {
            for y in 63..=69 {
                if x.abs() == 6 || z.abs() == 6 || y == 63 || y == 69 {
                    blocks.push((IVec3::new(x, y, z), block::SNOW_BLOCK, 0));
                }
            }
        }
    }
    if let Some((id, state)) = lamp {
        blocks.push((IVec3::new(0, 64, 0), id, state));
    }
    Scene {
        name: "room",
        terrain: land(2, block::GRASS, &blocks),
        eye: Vec3::new(1.5, 66.5, 4.8),
        target: Vec3::new(0.5, 64.4, 0.5),
    }
}

/// How many pixels differ by more than `most` in some channel, and the greatest difference.
fn differences(a: &RgbaImage, b: &RgbaImage, most: u8) -> (usize, u8) {
    let gap = |(a, b): (&image::Rgba<u8>, &image::Rgba<u8>)| {
        (0..3).map(|c| a[c].abs_diff(b[c])).max().unwrap_or(0)
    };
    let gaps: Vec<u8> = a.pixels().zip(b.pixels()).map(gap).collect();
    (
        gaps.iter().filter(|gap| **gap > most).count(),
        gaps.into_iter().max().unwrap_or(0),
    )
}

/// Draws a scene again with this halo, everything else as it is.
fn with_halo(
    renderer: &mut Renderer,
    scene: &Scene,
    atlas: &Atlas,
    halo: Option<Halo>,
) -> Result<RgbaImage> {
    let (glows, _) = better_light()?;
    renderer.set_glow(Some(look(&glows, halo)), atlas);
    let mut camera = Camera::new(&scene.terrain);
    camera.look_at(scene.eye, scene.target);
    renderer.wait_for_glow();
    stop_clouds(renderer);
    renderer.update_camera(&camera);
    renderer.capture_image()
}

const STRONG: Option<Halo> = Some(Halo {
    strength: 4.,
    spread: 1.,
    sky: 0.,
});
/// One whose passes run and lay next to nothing on the scene.
const NONE: Option<Halo> = Some(Halo {
    strength: 1e-9,
    spread: 0.,
    sky: 0.,
});

#[test]
#[ignore = "GPU: what coloured light leaves alone, and what glows"]
fn only_lamps_glow_and_nothing_stays_behind() -> Result<()> {
    let atlas = vanilla_test_atlas()?;
    let size = size_of_room();

    // Switched on and off again, the renderer draws what it did, byte for byte.
    let mut scene = room(Some((block::TORCH, 5)));
    let mut renderer = draw(&mut scene, &atlas, size, 18_000, Way::Off)?;
    let before = renderer.capture_image()?;
    let (glows, halo) = better_light()?;
    renderer.set_glow(Some(look(&glows, Some(halo))), &atlas);
    light_up(&mut renderer, &scene.terrain, &glows);
    let lit = with_halo(&mut renderer, &scene, &atlas, Some(halo))?;
    anyhow::ensure!(
        differences(&before, &lit, 8).0 > 10_000,
        "the room took no colour"
    );
    renderer.set_glow(None, &atlas);
    anyhow::ensure!(renderer.glow.is_none());
    let after = renderer.capture_image()?;
    anyhow::ensure!(before == after, "something of the light stayed behind");

    // Land without lamps is the game's own by day, at dusk and at night: light that comes
    // from nowhere, or a surface lit otherwise, would show here. Under the open sky, with
    // water, plants, clouds and weather.
    let mut open = Vec::new();
    for x in -20..=20_i32 {
        for z in -20..=20_i32 {
            let id = match (x * 7 + z * 13).rem_euclid(23) {
                0..=3 => (63, block::WATER_STILL, 0),
                4..=6 => (64, block::SNOW_BLOCK, 0),
                7 | 8 => (64, block::TALL_GRASS, 1),
                9 => (64, block::ICE, 0),
                10 => (64, block::SLAB, 0),
                11 => (64, block::LEAVES, 0),
                12 => (64, block::REDSTONE_ORE, 0),
                13 => (64, block::WOOD_STAIR, 1),
                _ => continue,
            };
            open.push((IVec3::new(x, id.0, z), id.1, id.2));
        }
    }
    let mut scene = Scene {
        name: "open",
        terrain: land(2, block::GRASS, &open),
        eye: Vec3::new(-14., 69., 12.),
        target: Vec3::new(2., 65., -2.),
    };
    // A lamp shut in, so that the halo's passes run though nothing of it is seen.
    for d in [IVec3::X, IVec3::Y, IVec3::Z] {
        for at in [d, -d] {
            let wall = IVec3::new(3, 40, 3) + at;
            scene.terrain.set_remote_block(wall, block::STONE, 0);
        }
    }
    let shut_in = IVec3::new(3, 40, 3);
    scene.terrain.set_remote_block(shut_in, block::GLOWSTONE, 0);
    for time in [6_000, 12_800, 18_000, 23_300] {
        let plain = draw(&mut scene, &atlas, size, time, Way::Off)?.capture_image()?;
        let mut renderer = draw(&mut scene, &atlas, size, time, Way::New)?;
        let mut cracks = Mesh::default();
        crate::object_mesh::quad(
            &mut cracks,
            [
                [-6., 64., 2.],
                [-4., 64., 2.],
                [-4., 66., 2.],
                [-6., 66., 2.],
            ]
            .map(Vec3::from),
            [[0., 1.], [1., 1.], [1., 0.], [0., 0.]],
            9.,
            244,
            [1.; 3],
            1.,
        );
        let quiet = with_halo(&mut renderer, &scene, &atlas, NONE)?;
        let (many, worst) = differences(&plain, &quiet, 3);
        println!("open land at {time}: {many} pixels differ, by {worst} at most");
        if many >= 40 {
            std::fs::create_dir_all(pictures())?;
            plain.save(pictures().join("land-plain.png"))?;
            quiet.save(pictures().join("land-glow.png"))?;
        }
        anyhow::ensure!(many < 40, "{many} pixels of land without lamps changed");
        // The strongest halo there is finds nothing to spread: not the sun, not the snow,
        // not the glow of sunset, nor what any pass left in the alpha.
        for rain in [0., 1.] {
            renderer.set_environment(&scene.terrain, time, rain, scene.eye);
            upload_mesh(
                &renderer.device,
                &renderer.queue,
                &mut renderer.effects,
                &cracks,
            );
            renderer.breaking_count = cracks.indices.len() as u32;
            let quiet = with_halo(&mut renderer, &scene, &atlas, NONE)?;
            anyhow::ensure!(
                renderer.glow().is_some_and(|glow| glow.halo().is_some()),
                "the halo's passes did not run"
            );
            let strong = with_halo(&mut renderer, &scene, &atlas, STRONG)?;
            let (many, worst) = differences(&quiet, &strong, 0);
            anyhow::ensure!(
                many == 0,
                "at {time}, rain {rain}: {many} pixels bloom that are no lamp's, by {worst}"
            );
        }
    }
    Ok(())
}

#[test]
#[ignore = "GPU: each block that gives light glows and has a halo"]
fn every_lamp_glows() -> Result<()> {
    let atlas = vanilla_test_atlas()?;
    let size = size_of_room();
    for (name, id, state, glows) in [
        ("torch", block::TORCH, 5, true),
        ("fire", block::FIRE, 0, true),
        ("lava", block::LAVA_STILL, 0, true),
        ("lit furnace", block::FURNACE_LIT, 3, true),
        ("glowing ore", block::REDSTONE_ORE_LIT, 0, true),
        ("redstone torch", block::REDSTONE_TORCH_LIT, 5, true),
        ("glowstone", block::GLOWSTONE, 0, true),
        ("portal", block::PORTAL, 1, true),
        ("jack o'lantern", block::PUMPKIN_LIT, 0, true),
        ("repeater", block::REPEATER_LIT, 0, true),
        ("dull ore", block::REDSTONE_ORE, 0, false),
        ("furnace", block::FURNACE, 3, false),
        ("pumpkin", block::PUMPKIN, 0, false),
        ("unlit torch", block::REDSTONE_TORCH, 5, false),
    ] {
        let mut scene = room(Some((id, state)));
        if !glows {
            // Something lit, out of sight, so that the passes run.
            let lamp = IVec3::new(0, 30, 0);
            (scene.terrain).set_remote_block(lamp, block::TORCH, 5);
            (scene.terrain).set_remote_block(lamp + IVec3::X, block::AIR, 0);
        }
        // The mesher marks glowing ore only while the mod is on.
        let (colors, _) = better_light()?;
        crate::mesh::set_looks(crate::mesh::Looks::new([], colors));
        let drawn = draw(&mut scene, &atlas, size, 18_000, Way::New);
        crate::mesh::set_looks(None);
        let mut renderer = drawn?;
        let quiet = with_halo(&mut renderer, &scene, &atlas, NONE)?;
        let strong = with_halo(&mut renderer, &scene, &atlas, STRONG)?;
        let (around, most) = differences(&quiet, &strong, 4);
        println!("{name}: a halo over {around} pixels, {most} at its brightest");
        anyhow::ensure!(
            (around > 300) == glows && (around == 0) != glows,
            "{name}: {around} pixels of halo"
        );
        if glows {
            // Its light is on the floor beside it, in its own colour.
            let plain = draw(&mut scene, &atlas, size, 18_000, Way::Off)?.capture_image()?;
            let many = differences(&plain, &quiet, 6).0;
            anyhow::ensure!(many > 1_500, "{name}: its light colours {many} pixels");
        }
    }
    Ok(())
}

#[test]
#[ignore = "GPU: coloured light in stereo, at a lower resolution, without smooth lighting, and in a resized window"]
fn glow_works_however_the_scene_is_drawn() -> Result<()> {
    let atlas = vanilla_test_atlas()?;
    let dir = pictures();
    std::fs::create_dir_all(&dir)?;
    let (glows, halo) = better_light()?;
    let mut scene = scenes().remove(2);
    let mut renderer = draw(&mut scene, &atlas, (640, 360), 18_000, Way::New)?;
    let full = renderer.capture_image()?;
    let warm = |picture: &RgbaImage| {
        let sum = picture.pixels().fold([0_u64; 3], |sum, pixel| {
            std::array::from_fn(|c| sum[c] + u64::from(pixel[c]))
        });
        sum[0] as f64 / sum[2].max(1) as f64
    };
    renderer.set_render_scale(50);
    let half = with_halo(&mut renderer, &scene, &atlas, Some(halo))?;
    half.save(dir.join("half.png"))?;
    anyhow::ensure!((warm(&half) - warm(&full)).abs() < 0.1, "half resolution");
    anyhow::ensure!(differences(&full, &half, 90).0 < 8_000, "half resolution");
    renderer.set_render_scale(100);

    renderer.resize(800, 450);
    let larger = with_halo(&mut renderer, &scene, &atlas, Some(halo))?;
    anyhow::ensure!(larger.dimensions() == (800, 450));
    anyhow::ensure!((warm(&larger) - warm(&full)).abs() < 0.05, "resized");
    renderer.resize(640, 360);

    renderer.anaglyph = true;
    let stereo = with_halo(&mut renderer, &scene, &atlas, Some(halo))?;
    stereo.save(dir.join("stereo.png"))?;
    renderer.set_glow(None, &atlas);
    let mut camera = Camera::new(&scene.terrain);
    camera.look_at(scene.eye, scene.target);
    renderer.update_camera(&camera);
    let plain = renderer.capture_image()?;
    anyhow::ensure!(
        differences(&plain, &stereo, 8).0 > 50_000,
        "stereo took no colour"
    );
    renderer.anaglyph = false;

    // Without smooth lighting each face has one light: no gradient within a block's face.
    scene.terrain.lighting.smooth = false;
    let mut flat = draw(&mut scene, &atlas, (640, 360), 18_000, Way::New)?;
    anyhow::ensure!(flat.flat_light);
    let picture = with_halo(&mut flat, &scene, &atlas, NONE)?;
    picture.save(dir.join("flat.png"))?;
    anyhow::ensure!((warm(&picture) - warm(&full)).abs() < 0.25, "flat light");

    // More lit sections than one layer of bricks holds: the texture grows and keeps them.
    let before = with_halo(&mut flat, &scene, &atlas, Some(halo))?;
    let brick: crate::glow::Brick = vec![255; crate::glow::BRICK_BYTES]
        .into_boxed_slice()
        .try_into()
        .unwrap();
    for x in 0..40 {
        for z in 0..12 {
            flat.set_glow_section(((x - 20, z + 12), 2), Some(&brick));
        }
    }
    let after = with_halo(&mut flat, &scene, &atlas, Some(halo))?;
    anyhow::ensure!(differences(&before, &after, 1).0 == 0, "grown bricks");
    let _ = glows;
    Ok(())
}

/// Milliseconds the GPU takes for a frame, over `frames` of them: the median and the 95th
/// and 99th of a hundred.
fn gpu_times(renderer: &Renderer, frames: u32) -> Result<[f64; 3]> {
    let (device, queue) = (&renderer.device, &renderer.queue);
    let (width, height) = renderer.size;
    let target = device
        .create_texture(&wgpu::TextureDescriptor {
            label: Some("Timed frame"),
            size: wgpu::Extent3d {
                width,
                height,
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
    let set = device.create_query_set(&wgpu::QuerySetDescriptor {
        label: Some("Frame times"),
        ty: wgpu::QueryType::Timestamp,
        count: 2,
    });
    let buffer = |usage| {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Frame times"),
            size: 256,
            usage,
            mapped_at_creation: false,
        })
    };
    let resolved = buffer(wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC);
    let read = buffer(wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ);
    let mut times = Vec::new();
    for frame in 0..frames + 20 {
        let mut encoder = device.create_command_encoder(&Default::default());
        encoder.write_timestamp(&set, 0);
        renderer.encode(&mut encoder, &target);
        encoder.write_timestamp(&set, 1);
        encoder.resolve_query_set(&set, 0..2, &resolved, 0);
        encoder.copy_buffer_to_buffer(&resolved, 0, &read, 0, 16);
        queue.submit([encoder.finish()]);
        read.slice(..16).map_async(wgpu::MapMode::Read, |_| {});
        device.poll(wgpu::PollType::wait_indefinitely())?;
        let mapped = read.slice(..16).get_mapped_range()?;
        let [start, end]: [u64; 2] = bytemuck::pod_read_unaligned(&mapped);
        drop(mapped);
        read.unmap();
        if frame >= 20 {
            times.push((end - start) as f64 * f64::from(queue.get_timestamp_period()) / 1e6);
        }
    }
    times.sort_by(f64::total_cmp);
    Ok([50, 95, 99].map(|share| times[(times.len() * share / 100).min(times.len() - 1)]))
}

/// A HUD, as the game always has: a crosshair's worth. Its pass is the one the halo is laid
/// in, so the costs are only fair with one.
fn give_hud(renderer: &mut Renderer) {
    // A HUD, as the game always has: a crosshair's worth.
    let mut hud = Mesh::default();
    crate::object_mesh::quad(
        &mut hud,
        [
            [630., 350., 0.],
            [650., 350., 0.],
            [650., 370., 0.],
            [630., 370., 0.],
        ]
        .map(Vec3::from),
        [[0.; 2]; 4],
        12.,
        0,
        [1.; 3],
        1.,
    );
    renderer.replace_ui(&hud, false);
}

/// Microseconds the CPU takes to ready a frame as `Renderer::draw` does, the camera and the
/// commands, and to hand it in: the median of `frames`.
fn cpu_micros(renderer: &mut Renderer, scene: &Scene, frames: u32) -> Result<f64> {
    let (width, height) = renderer.size;
    let target = renderer
        .device
        .create_texture(&wgpu::TextureDescriptor {
            label: Some("Timed frame"),
            size: wgpu::Extent3d {
                width,
                height,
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
    let mut camera = Camera::new(&scene.terrain);
    let mut times = Vec::new();
    for frame in 0..frames + 30 {
        // A camera that moves, as the benchmark's turns.
        let turn = frame as f32 * 0.002;
        let eye = scene.eye + Vec3::new(turn.sin(), 0., turn.cos()) * 0.05;
        camera.look_at(eye, scene.target);
        let started = std::time::Instant::now();
        renderer.update_camera(&camera);
        let mut encoder = renderer.device.create_command_encoder(&Default::default());
        renderer.encode(&mut encoder, &target);
        renderer.queue.submit([encoder.finish()]);
        let spent = started.elapsed().as_secs_f64() * 1e6;
        renderer.device.poll(wgpu::PollType::wait_indefinitely())?;
        if frame >= 30 {
            times.push(spent);
        }
    }
    times.sort_by(f64::total_cmp);
    Ok(times[times.len() / 2])
}

/// What a frame costs the CPU: run it by itself, in a release build.
#[test]
#[ignore = "CPU timing of frames: run it by itself, in a release build"]
fn glow_cpu_costs() -> Result<()> {
    let atlas = vanilla_test_atlas()?;
    for at in [3, 0] {
        let mut scenes = scenes();
        let scene = &mut scenes[at];
        let mut ways = Vec::new();
        for (name, way, halo) in [
            ("off", Way::Off, None),
            ("old", Way::Old, None),
            ("new", Way::New, Some(true)),
            ("new without its halo", Way::New, Some(false)),
        ] {
            let mut renderer = draw(scene, &atlas, (1280, 720), 18_000, way)?;
            give_hud(&mut renderer);
            if halo == Some(false) {
                with_halo(&mut renderer, scene, &atlas, None)?;
            }
            ways.push((name, renderer, Vec::new()));
        }
        for _ in 0..5 {
            for (_, renderer, times) in &mut ways {
                times.push(cpu_micros(renderer, scene, 400)?);
            }
        }
        for (name, _, times) in &mut ways {
            times.sort_by(f64::total_cmp);
            println!("{} {name}: CPU {:.1} us a frame", scene.name, times[2]);
        }
    }
    Ok(())
}

/// What a frame costs the GPU, and the meshes the workers, each way. Take turns: what the
/// machine does besides changes from one minute to the next.
#[test]
#[ignore = "GPU timing: run it by itself, in a release build"]
fn glow_costs() -> Result<()> {
    let atlas = vanilla_test_atlas()?;
    let (glows, halo) = better_light()?;
    let started = std::time::Instant::now();
    let mut renderer =
        pollster::block_on(Renderer::new(None, &Mesh::default(), &atlas, (640, 360)))?;
    let opened = started.elapsed();
    let started = std::time::Instant::now();
    renderer.set_glow(Some(look(&glows, Some(halo))), &atlas);
    let on = started.elapsed();
    renderer.wait_for_glow();
    println!(
        "opening the renderer takes {:.0} ms; switching the light on {:.1} ms, and its shaders are there after {:.0} ms",
        opened.as_secs_f64() * 1e3,
        on.as_secs_f64() * 1e3,
        started.elapsed().as_secs_f64() * 1e3
    );
    drop(renderer);

    let mut scenes = scenes();
    for at in [3, 0, 1] {
        let scene = &mut scenes[at];
        scene.terrain.lighting.sky_subtracted = 11;
        // The meshes: how long a worker takes for all of them, and how large they are.
        let keys: Vec<_> = scene.terrain.chunks.keys().copied().collect();
        for way in [Way::Off, Way::Old, Way::New] {
            crate::mesh::set_light_colors((way == Way::Old).then(old_lights));
            let colors = (way == Way::New).then(|| glows.clone());
            crate::mesh::set_looks(colors.and_then(|colors| crate::mesh::Looks::new([], colors)));
            let mut best = f64::MAX;
            let (mut vertices, mut unmerged) = (0, 0);
            for _ in 0..8 {
                let started = std::time::Instant::now();
                (vertices, unmerged) = (0, 0);
                for key in &keys {
                    let sections =
                        crate::mesh::mesh_sections(&scene.terrain, *key, 255, || false).unwrap();
                    for section in sections {
                        vertices += section.prepared.packed.vertices.len();
                        unmerged += usize::from(section.greedy.faces == 0);
                    }
                }
                best = best.min(started.elapsed().as_secs_f64() * 1e3 / keys.len() as f64);
            }
            crate::mesh::set_light_colors(None);
            crate::mesh::set_looks(None);
            println!(
                "{} {way:?}: {best:.3} ms a column, {vertices} vertices, {unmerged} of {} sections meshed block by block or empty",
                scene.name,
                keys.len() * 8
            );
        }
        for size in [(1280, 720), (1920, 1080), (2560, 1440)] {
            let mut ways = Vec::new();
            for (name, way) in [
                ("off", Way::Off),
                ("old", Way::Old),
                ("new", Way::New),
                ("new without its halo", Way::New),
            ] {
                let mut renderer = draw(scene, &atlas, size, 18_000, way)?;
                give_hud(&mut renderer);
                if name == "new without its halo" {
                    with_halo(&mut renderer, scene, &atlas, None)?;
                }
                ways.push((name, renderer, Vec::new()));
            }
            for _ in 0..5 {
                for (_, renderer, times) in &mut ways {
                    times.push(gpu_times(renderer, 120)?);
                }
            }
            for (name, _, times) in &mut ways {
                let middle = |n: usize| {
                    let mut all: Vec<f64> = times.iter().map(|times| times[n]).collect();
                    all.sort_by(f64::total_cmp);
                    all[all.len() / 2]
                };
                println!(
                    "{} {}x{} {name}: GPU p50 {:.3} p95 {:.3} p99 {:.3} ms",
                    scene.name,
                    size.0,
                    size.1,
                    middle(0),
                    middle(1),
                    middle(2)
                );
            }
        }
    }
    Ok(())
}

#[test]
#[ignore = "GPU: light far from the origin, across it, and at the edge of the farthest view"]
fn light_is_the_same_wherever_it_is() -> Result<()> {
    let atlas = vanilla_test_atlas()?;
    let (glows, halo) = better_light()?;
    let mut lamp = IVec3::new(8, 64, 8);
    let mut pictures = Vec::new();
    // The same room around chunks 0 and -1, where the index comes round, and far out.
    for chunk in [
        (0, 0),
        (-1, 2),
        (63, -64),
        (127, 128),
        (-129, -1),
        (4_000, -9_000),
    ] {
        let mut terrain = land(2, block::STONE, &[(lamp, block::TORCH, 5)]);
        let chunks = std::mem::take(&mut terrain.chunks);
        for ((x, z), made) in chunks {
            terrain.chunks.insert((x + chunk.0, z + chunk.1), made);
        }
        let shift = Vec3::new(chunk.0 as f32 * 16., 0., chunk.1 as f32 * 16.);
        let mut scene = Scene {
            name: "far",
            terrain,
            eye: Vec3::new(4., 68., 15.) + shift,
            target: Vec3::new(8., 64., 8.) + shift,
        };
        let mut renderer = draw(&mut scene, &atlas, size_of_room(), 18_000, Way::New)?;
        // A column at the far edge of the view, on the other side, has its own place.
        let brick: crate::glow::Brick = vec![255; crate::glow::BRICK_BYTES]
            .into_boxed_slice()
            .try_into()
            .unwrap();
        for away in [-33, 33] {
            renderer.set_glow_section(((chunk.0 + away, chunk.1), 4), Some(&brick));
            renderer.set_glow_section(((chunk.0, chunk.1 + away), 4), Some(&brick));
        }
        pictures.push((chunk, with_halo(&mut renderer, &scene, &atlas, Some(halo))?));
        lamp = IVec3::new(8, 64, 8);
    }
    let (_, first) = &pictures[0];
    for (chunk, picture) in &pictures[1..] {
        // Texels at their edges fall either way as the numbers grow: no light does.
        let (many, worst) = differences(first, picture, 12);
        println!("around chunk {chunk:?}: {many} pixels differ, by {worst} at most");
        anyhow::ensure!(many < 400, "around {chunk:?}: {many} pixels");
    }
    let _ = glows;
    Ok(())
}

#[test]
#[ignore = "memory: run it by itself"]
fn glow_memory() -> Result<()> {
    let resident = || crate::debug_overlay::native_memory().map_or(0., |m| m.0 as f64 / 1e6);
    let atlas = vanilla_test_atlas()?;
    let mut scene = scenes().remove(3);
    let mut renderer = draw(&mut scene, &atlas, (1280, 720), 18_000, Way::Off)?;
    renderer.capture_image()?;
    let before = resident();
    let (glows, halo) = better_light()?;
    renderer.set_glow(Some(look(&glows, Some(halo))), &atlas);
    renderer.wait_for_glow();
    renderer.capture_image()?;
    let made = resident();
    let mut field = crate::glow::Field::new(Arc::new(Lamps::new(glows.iter().copied())));
    for (key, chunk) in &scene.terrain.chunks {
        field.set(*key, chunk.clone());
    }
    let mut bricks = 0;
    while !field.idle() {
        for (key, brick) in field.work((0, 0)) {
            bricks += usize::from(brick.is_some());
            renderer.set_glow_section(key, brick.as_ref());
        }
    }
    field.rest();
    let worked = resident();
    let image = with_halo(&mut renderer, &scene, &atlas, Some(halo))?;
    println!(
        "{bricks} bricks of {} chunks; resident {before:.0} MB, pipelines and textures +{:.0}, field and bricks +{:.0}, a frame with its halo +{:.0}",
        scene.terrain.chunks.len(),
        made - before,
        worked - made,
        resident() - worked
    );
    drop((field, image));
    Ok(())
}

/// Land at night with a lamp shut in under it: the halo's passes run, and nothing of the lamp
/// is seen.
fn land_with_a_hidden_lamp() -> Scene {
    let mut terrain = land(2, block::GRASS, &[]);
    for d in [IVec3::X, IVec3::Y, IVec3::Z] {
        for at in [d, -d] {
            terrain.set_remote_block(IVec3::new(3, 40, 3) + at, block::STONE, 0);
        }
    }
    terrain.set_remote_block(IVec3::new(3, 40, 3), block::GLOWSTONE, 0);
    Scene {
        name: "land",
        terrain,
        eye: Vec3::new(0.5, 66., 0.5),
        target: Vec3::new(8., 64., 8.),
    }
}

fn halo_with_sky(sky: f32) -> Option<Halo> {
    Some(Halo {
        strength: 4.,
        spread: 1.,
        sky,
    })
}

/// Pixels that a halo brightens, between two pictures.
fn halo_pixels(quiet: &RgbaImage, glowing: &RgbaImage) -> usize {
    differences(quiet, glowing, 4).0
}

#[test]
#[ignore = "GPU: the sky's lights, a mod's sky, spiders' eyes and lamps in the hand glow"]
fn the_sky_eyes_and_held_lamps_glow() -> Result<()> {
    use crate::entities::{Entities, Kind, Metadata, Update};
    let atlas = vanilla_test_atlas()?;
    let dir = pictures();
    std::fs::create_dir_all(&dir)?;
    let size = (640, 360);
    let mut scene = land_with_a_hidden_lamp();
    let look_around = |renderer: &mut Renderer, scene: &Scene, halo| -> Result<Vec<RgbaImage>> {
        let (glows, _) = better_light()?;
        renderer.set_glow(Some(look(&glows, halo)), &atlas);
        renderer.wait_for_glow();
        stop_clouds(renderer);
        renderer.atmosphere.clouds.count = 0;
        let mut pictures = Vec::new();
        // Up at the sky in four ways and straight up.
        for (x, y, z) in [
            (1., 0.6, 0.),
            (-1., 0.6, 0.),
            (0., 0.6, 1.),
            (0., 0.6, -1.),
            (0.01, 1., 0.),
        ] {
            let mut camera = Camera::new(&scene.terrain);
            camera.look_at(scene.eye, scene.eye + Vec3::new(x, y, z));
            renderer.update_camera(&camera);
            pictures.push(renderer.capture_image()?);
        }
        Ok(pictures)
    };
    // The sun at noon, the glow of sunset, the moon and the stars at midnight.
    for (name, time) in [("noon", 6_000), ("sunset", 12_400), ("midnight", 18_000)] {
        let mut renderer = draw(&mut scene, &atlas, size, time, Way::New)?;
        let quiet = look_around(&mut renderer, &scene, halo_with_sky(0.))?;
        let glowing = look_around(&mut renderer, &scene, halo_with_sky(4.))?;
        let most = quiet
            .iter()
            .zip(&glowing)
            .map(|(a, b)| halo_pixels(a, b))
            .max()
            .unwrap_or(0);
        println!("{name}: the sky's lights glow over {most} pixels");
        anyhow::ensure!(most > 400, "{name}: {most} pixels");
        let (at, _) = quiet
            .iter()
            .zip(&glowing)
            .enumerate()
            .max_by_key(|(_, (a, b))| halo_pixels(a, b))
            .unwrap();
        glowing[at].save(dir.join(format!("sky-{name}.png")))?;
    }

    // A mod's sky: Better Night Sky's stars, moon and planets at midnight.
    let root = std::env::temp_dir().join(format!("oxide-gpu-glow-sky-{}", std::process::id()));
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
        &root.join("mods/local/better-night-sky"),
    )?;
    let mut host = crate::modding::mod_host::ModHost::new(root.join("mods"), None, Vec::new());
    let sky = host.take_sky().flatten().context("the mod fixed no sky")?;
    host.frame(
        Some(crate::modding::mod_events::HostView {
            in_world: true,
            singleplayer: true,
            world: "New World".into(),
            time: Some(18_000.),
            ..Default::default()
        }),
        0.016,
        true,
    );
    let frame = host.sky_frame().context("the mod drew no sky")?;
    let mut renderer = draw(&mut scene, &atlas, size, 18_000, Way::New)?;
    renderer.set_mod_stars(&sky.mesh(), true);
    renderer.set_mod_sky(Some(frame.for_renderer()));
    renderer.set_environment(&scene.terrain, 18_000, 0., scene.eye);
    let quiet = look_around(&mut renderer, &scene, halo_with_sky(0.))?;
    let glowing = look_around(&mut renderer, &scene, halo_with_sky(4.))?;
    let most = (quiet.iter().zip(&glowing))
        .map(|(a, b)| halo_pixels(a, b))
        .max()
        .unwrap_or(0);
    println!("Better Night Sky: its sky glows over {most} pixels");
    glowing[0].save(dir.join("sky-better-night-sky.png"))?;
    anyhow::ensure!(most > 400, "a mod's sky: {most} pixels");
    drop(host);
    let _ = std::fs::remove_dir_all(&root);

    // A spider at night, its eyes toward the camera.
    let now = web_time::Instant::now();
    let mut entities = Entities::default();
    entities.apply(
        Update::Spawn {
            id: 1,
            kind: Kind::Mob(52),
            position: glam::DVec3::new(4.5, 64., 4.5),
            yaw: 225_f32.to_radians(),
            pitch: 0.,
            metadata: Metadata::new(),
        },
        now,
    )?;
    let mut renderer = draw(&mut scene, &atlas, size, 18_000, Way::New)?;
    let spider = |renderer: &mut Renderer, halo| -> Result<RgbaImage> {
        let (glows, _) = better_light()?;
        renderer.set_glow(Some(look(&glows, halo)), &atlas);
        renderer.wait_for_glow();
        stop_clouds(renderer);
        let mut camera = Camera::new(&scene.terrain);
        camera.look_at(Vec3::new(1.5, 65.2, 1.5), Vec3::new(4.5, 64.4, 4.5));
        let origin = camera.precise_position();
        let mesh = crate::entity_mesh::build_world_view(
            &entities,
            now,
            0.,
            Some(&scene.terrain),
            origin,
            camera.forward(),
        );
        renderer.replace_relative_entities(&mesh, origin);
        renderer.update_camera(&camera);
        renderer.capture_image()
    };
    let quiet = spider(&mut renderer, NONE)?;
    let glowing = spider(&mut renderer, halo_with_sky(0.))?;
    glowing.save(dir.join("spider.png"))?;
    let eyes = halo_pixels(&quiet, &glowing);
    println!("a spider's eyes glow over {eyes} pixels");
    anyhow::ensure!(eyes > 200, "a spider's eyes: {eyes} pixels");

    // Glowstone dropped on the ground at night: lit by its own light, as placed.
    let mut dropped = Entities::default();
    dropped.apply(
        Update::Spawn {
            id: 2,
            kind: Kind::Item {
                id: 89,
                damage: 0,
                count: 1,
            },
            position: glam::DVec3::new(3.5, 64.1, 3.5),
            yaw: 0.,
            pitch: 0.,
            metadata: Metadata::new(),
        },
        now,
    )?;
    let mut drop_shot = |way: Way| -> Result<u32> {
        let mut renderer = draw(&mut scene, &atlas, size, 18_000, way)?;
        let (glows, _) = better_light()?;
        if way == Way::New {
            crate::mesh::set_looks(crate::mesh::Looks::new([], glows));
        }
        let mut camera = Camera::new(&scene.terrain);
        camera.look_at(Vec3::new(1.5, 65.3, 1.5), Vec3::new(3.5, 64.3, 3.5));
        let origin = camera.precise_position();
        let mesh = crate::entity_mesh::build_world_view(
            &dropped,
            now,
            0.,
            Some(&scene.terrain),
            origin,
            camera.forward(),
        );
        crate::mesh::set_looks(None);
        renderer.replace_relative_entities(&mesh, origin);
        stop_clouds(&mut renderer);
        renderer.update_camera(&camera);
        let picture = renderer.capture_image()?;
        if way == Way::New {
            picture.save(dir.join("dropped-glowstone.png"))?;
        }
        Ok(picture
            .pixels()
            .map(|pixel| u32::from(pixel[0]) + u32::from(pixel[1]) + u32::from(pixel[2]))
            .max()
            .unwrap_or(0))
    };
    let (before, after) = (drop_shot(Way::Off)?, drop_shot(Way::New)?);
    println!("glowstone dropped: brightest {before} before, {after} now");
    anyhow::ensure!(
        after > before + 150,
        "dropped: {before} before, {after} now"
    );

    // Glowstone and a torch dropped, and held by another player, at night: they shine, and
    // glow with a halo.
    for (name, item) in [("glowstone", 89_u16), ("torch", 50)] {
        let stack = crate::inventory::ItemStack {
            id: item,
            count: 1,
            damage: 0,
            enchants: Default::default(),
        };
        let mut others = Entities::default();
        others.apply(
            Update::Spawn {
                id: 3,
                kind: Kind::Item {
                    id: item as i16,
                    damage: 0,
                    count: 1,
                },
                position: glam::DVec3::new(3.5, 64.1, 2.5),
                yaw: 0.,
                pitch: 0.,
                metadata: Metadata::new(),
            },
            now,
        )?;
        others.apply(
            Update::Spawn {
                id: 4,
                kind: Kind::Player("Alex".into()),
                position: glam::DVec3::new(5.5, 64., 5.5),
                yaw: 135_f32.to_radians(),
                pitch: 0.,
                metadata: Metadata::new(),
            },
            now,
        )?;
        others.apply(
            Update::Equipment {
                id: 4,
                slot: 0,
                stack: Some(stack),
            },
            now,
        )?;
        let mut shot = |way: Way, halo| -> Result<RgbaImage> {
            let mut renderer = draw(&mut scene, &atlas, size, 18_000, way)?;
            let (glows, _) = better_light()?;
            if way == Way::New {
                renderer.set_glow(Some(look(&glows, halo)), &atlas);
                renderer.wait_for_glow();
                crate::mesh::set_looks(crate::mesh::Looks::new([], glows));
            }
            let mut camera = Camera::new(&scene.terrain);
            camera.look_at(Vec3::new(1.5, 65.6, 0.5), Vec3::new(4.5, 64.6, 4.));
            let origin = camera.precise_position();
            let mesh = crate::entity_mesh::build_world_view(
                &others,
                now,
                0.,
                Some(&scene.terrain),
                origin,
                camera.forward(),
            );
            crate::mesh::set_looks(None);
            renderer.replace_relative_entities(&mesh, origin);
            stop_clouds(&mut renderer);
            renderer.update_camera(&camera);
            renderer.capture_image()
        };
        let brightest = |picture: &RgbaImage| {
            let mut values: Vec<u32> = picture
                .pixels()
                .map(|pixel| u32::from(pixel[0]) + u32::from(pixel[1]) + u32::from(pixel[2]))
                .collect();
            // A torch is a few pixels: its brightest one.
            values.sort_unstable();
            values[values.len() - 1]
        };
        let plain = shot(Way::Off, None)?;
        let quiet = shot(Way::New, NONE)?;
        let glowing = shot(Way::New, halo_with_sky(0.))?;
        glowing.save(dir.join(format!("held-by-another-and-dropped-{name}.png")))?;
        let (before, after) = (brightest(&plain), brightest(&quiet));
        let halo = halo_pixels(&quiet, &glowing);
        println!(
            "{name} dropped and held by another: brightest {before} before, {after} now; a halo over {halo} pixels"
        );
        anyhow::ensure!(after > before + 100, "{name}: {before} before, {after} now");
        anyhow::ensure!(halo > 300, "{name}: a halo over {halo} pixels");
    }

    // Glowstone, a torch and a jack o'lantern in the hand at night: as bright as placed, and
    // with a halo.
    // A jack o'lantern is held side on: its face, all that glows of it, is not seen.
    for (name, id, face_seen) in [
        ("glowstone", 89, true),
        ("torch", 50, true),
        ("jack", 91, false),
    ] {
        let held = Some(crate::inventory::ItemStack {
            id,
            count: 1,
            damage: 0,
            enchants: Default::default(),
        });
        let mut hand = crate::first_person::FirstPerson::default();
        for _ in 0..40 {
            hand.advance(0.05, Vec3::ZERO, false, held);
        }
        let mut shot = |way: Way, halo| -> Result<RgbaImage> {
            let mut renderer = draw(&mut scene, &atlas, size, 18_000, way)?;
            if way == Way::New {
                let (glows, _) = better_light()?;
                renderer.set_glow(Some(look(&glows, halo)), &atlas);
                renderer.wait_for_glow();
            }
            let mut inventory = crate::inventory::Inventory::default();
            inventory.slots[36] = held;
            renderer.update_hand(&crate::hud::Hud::default(), &inventory, &hand, true);
            stop_clouds(&mut renderer);
            let mut camera = Camera::new(&scene.terrain);
            camera.look_at(scene.eye, scene.target);
            renderer.update_camera(&camera);
            renderer.capture_image()
        };
        let plain = shot(Way::Off, None)?;
        let quiet = shot(Way::New, NONE)?;
        let glowing = shot(Way::New, halo_with_sky(0.))?;
        glowing.save(dir.join(format!("held-{name}.png")))?;
        // The hand is in the lower right; its brightest part there.
        let light = |picture: &RgbaImage| {
            let mut values: Vec<u32> = picture
                .enumerate_pixels()
                .filter(|(x, y, _)| *x > size.0 / 2 && *y > size.1 / 2)
                .map(|(_, _, pixel)| {
                    u32::from(pixel[0]) + u32::from(pixel[1]) + u32::from(pixel[2])
                })
                .collect();
            values.sort_unstable();
            values[values.len() * 98 / 100]
        };
        let (before, after) = (light(&plain), light(&quiet));
        let halo = halo_pixels(&quiet, &glowing);
        println!(
            "{name} in the hand: brightest {before} before, {after} now; a halo over {halo} pixels"
        );
        anyhow::ensure!(after > before + 60, "{name}: {before} before, {after} now");
        anyhow::ensure!(
            (halo > 300) == face_seen,
            "{name}: a halo over {halo} pixels"
        );
    }
    Ok(())
}
