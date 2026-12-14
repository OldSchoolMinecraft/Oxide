//! The land a mod has drawn beyond the chunks (`oxide.lod.set`).
use super::*;

/// Seed 173's land: the chunks about the origin as the game draws them, and the land
/// beyond them as `mod_lod` builds it, seen from the ground and from high above. The
/// pictures go to `.local/screenshots/lod/`.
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
    renderer.render_distance = 64.;
    let world = World {
        seed: 173,
        colors: terrain.lighting.colors.clone(),
    };
    let spec = LodSpec {
        distance: 1024.,
        detail: 1.,
    };
    let mut camera = Camera::new(&terrain);
    for (name, eye, look) in [
        (
            "ground",
            DVec3::new(8., surface + 2.6, 8.),
            Vec3::new(1., -0.02, 0.6),
        ),
        (
            "hill",
            DVec3::new(8., surface + 30., 8.),
            Vec3::new(-0.7, -0.15, 1.),
        ),
        (
            "above",
            DVec3::new(8., 220., 8.),
            Vec3::new(1., -0.45, -0.3),
        ),
    ] {
        camera.set_far(0.);
        camera.look_at(eye.as_vec3(), eye.as_vec3() + look);
        renderer.set_lod(None);
        renderer.set_environment(&terrain, 6000, 0., eye.as_vec3());
        renderer.update_camera(&camera);
        let plain = renderer.capture_image()?;
        plain.save(dir.join(format!("{name}-game.png")))?;
        let mut lod = Lod::new(spec);
        renderer.set_lod(Some(spec.distance));
        camera.set_far(spec.distance * 1.5 + 512.);
        let started = std::time::Instant::now();
        loop {
            renderer.update_lod(lod.update(eye, &world, &terrain));
            let (built, wanted) = lod.progress();
            if wanted > 0 && built == wanted && started.elapsed().as_secs() >= 3 {
                break;
            }
            anyhow::ensure!(
                started.elapsed().as_secs() < 180,
                "only {built} of {wanted} tiles were built"
            );
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let took = started.elapsed();
        renderer.set_environment(&terrain, 6000, 0., eye.as_vec3());
        renderer.update_camera(&camera);
        let far = renderer.capture_image()?;
        far.save(dir.join(format!("{name}-lod.png")))?;
        let changed = plain
            .pixels()
            .zip(far.pixels())
            .filter(|(a, b)| a != b)
            .count();
        let (held, visible) = renderer.lod_tiles();
        println!("{name}: {held} tiles in {took:?}, {visible} in view, {changed} pixels changed");
        anyhow::ensure!(held > 50 && visible > 10 && changed > 20_000);
    }
    Ok(())
}
