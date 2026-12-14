//! The land a mod has drawn beyond the chunks (`oxide.lod.set`).
use super::*;

/// Seed 173's land: the chunks about the origin as the game draws them, and the land
/// beyond them as `mod_lod` builds it, seen from the ground and from high above: first as
/// estimated, then with its chunks generated for real. The pictures go to
/// `.local/screenshots/lod/`.
#[test]
#[ignore = "GPU: captures the far land of a mod"]
fn far_land_renders() -> Result<()> {
    use crate::modding::mod_lod::{Lod, LodSpec, World};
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
    let world = World {
        seed: 173,
        colors: terrain.lighting.colors.clone(),
        folder: None,
        level: None,
        fancy: true,
    };
    let spec = LodSpec {
        distance: 1024.,
        detail: 1.,
    };
    let views = [
        ("ground", surface + 2.6, Vec3::new(1., -0.02, 0.6)),
        ("hill", surface + 30., Vec3::new(-0.7, -0.15, 1.)),
        ("above", 220., Vec3::new(1., -0.45, -0.3)),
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
    renderer.set_lod(Some(spec.distance));
    let eye = DVec3::new(8., surface + 2.6, 8.);
    let started = std::time::Instant::now();
    let mut estimated = None;
    loop {
        renderer.update_lod(lod.update(eye, &world, &terrain));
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
    anyhow::ensure!(held > 200);
    println!("{} pages hold the tiles", renderer.lod_pages());
    // What a frame costs with the far land and without, from each place: the capture's
    // own cost is in both.
    for (name, y, look) in views {
        let eye = Vec3::new(8., y as f32, 8.);
        camera.look_at(eye, eye + look);
        let cost = |renderer: &mut Renderer, far: Option<f32>| -> Result<f64> {
            renderer.set_lod_distance_for_test(far);
            renderer.set_environment(&terrain, 6000, 0., eye);
            let started = std::time::Instant::now();
            let mut preparing = std::time::Duration::ZERO;
            for _ in 0..60 {
                let before = std::time::Instant::now();
                renderer.update_camera(&camera);
                preparing += before.elapsed();
                renderer.capture_image()?;
            }
            print!("(prepare {:.2} ms) ", preparing.as_secs_f64() * 1000. / 60.);
            Ok(started.elapsed().as_secs_f64() * 1000. / 60.)
        };
        let with = cost(&mut renderer, Some(spec.distance))?;
        let (_, visible) = renderer.lod_tiles();
        let triangles = renderer.lod_indices() / 3;
        let without = cost(&mut renderer, None)?;
        println!(
            "{name}: {with:.2} ms a frame with the far land ({visible} tiles, {triangles} triangles), {without:.2} ms without"
        );
    }
    Ok(())
}
