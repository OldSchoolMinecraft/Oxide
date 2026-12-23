//! What Release 1.0's potion effects show: the bars, the list by the inventory, the fog of
//! the blind, the sway of the sick and the specks about them.
use super::*;
use crate::gameplay::effects::{Effect, Effects};
use glam::{DVec3, Vec3};

fn of(all: &[(Effect, i32, u8)]) -> Effects {
    let mut effects = Effects::default();
    for &(effect, ticks, amplifier) in all {
        effects.add(effect, ticks, amplifier);
    }
    effects
}

fn folder() -> Result<std::path::PathBuf> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/screenshots/world-rules");
    std::fs::create_dir_all(&dir)?;
    Ok(dir)
}

#[test]
#[ignore = "GPU: captures the bars and the inventory of a player with potion effects"]
fn late_effects_on_the_screen() -> Result<()> {
    use crate::{hud::Hud, inventory::Inventory};
    let atlas = vanilla_test_atlas()?;
    let dir = folder()?;
    let camera = Camera::new(&crate::terrain::Terrain::empty());
    let mut hud = Hud::new(15);
    (hud.food, hud.food_icons) = (Some((13, 2.)), true);
    let mut inventory = Inventory::default();
    let three = [
        (Effect::Regeneration, 600, 0),
        (Effect::Hunger, 500, 0),
        (Effect::Poison, 100, 1),
    ];
    let all: Vec<_> = (Effect::ALL.iter())
        .map(|&effect| (effect, 2400, effect as u8 % 4))
        .collect();
    for (size, name) in [((1280, 720), "wide"), ((640, 480), "narrow")] {
        let mut renderer = pollster::block_on(Renderer::new(None, &Mesh::default(), &atlas, size))?;
        for (effects, window, title) in [
            (&[][..], false, "bars-plain"),
            (&three[..], false, "bars"),
            (&three[..], true, "list"),
            (&all[..], true, "list-of-all"),
        ] {
            hud.effects = of(effects);
            inventory.window = None;
            if window {
                inventory.open_player();
            }
            let (ui, _) = hud.build(&inventory, size, &atlas.ui.glyph_widths, None);
            renderer.replace_ui(&ui, true);
            renderer.snapshot(&camera, &dir.join(format!("effects-{title}-{name}.png")))?;
        }
    }
    Ok(())
}

#[test]
#[ignore = "GPU: captures blindness, nausea and an effect's specks over land"]
fn late_effects_on_the_world() -> Result<()> {
    use crate::ambient_particles::{Ambient, Spawned};
    let dir = folder()?;
    let atlas = vanilla_test_atlas()?;
    let terrain = crate::terrain::Terrain::generate(173, (0, 0), 3);
    let mut camera = Camera::new(&terrain);
    let ground = (0..127)
        .rev()
        .find(|&y| terrain.block(glam::IVec3::new(8, y, 8)) != 0)
        .unwrap_or(64) as f32;
    let eye = Vec3::new(8.5, ground + 2.62, 8.5);
    camera.look_at(eye, eye + Vec3::new(6., -1.5, 5.));
    let mesh = Mesh::build(&terrain);
    let mut renderer = pollster::block_on(Renderer::new(None, &mesh, &atlas, (960, 540)))?;
    let mut shot = |camera: &Camera, effects: &Effects, name: &str| -> Result<f32> {
        renderer.set_environment(&terrain, 6000, 0., camera.position);
        renderer.set_sight(crate::renderer::Sight::of(effects));
        renderer.update_water(camera);
        renderer.update_camera(camera);
        let image = renderer.capture_image()?;
        image.save(dir.join(format!("effects-{name}.png")))?;
        let light: u64 = image
            .pixels()
            .map(|p| u64::from(p[0]) + u64::from(p[1]))
            .sum();
        Ok(light as f32 / (960. * 540. * 2.))
    };
    let plain = shot(&camera, &Effects::default(), "world-plain")?;
    let blind = shot(&camera, &of(&[(Effect::Blindness, 200, 0)]), "world-blind")?;
    let ending = shot(
        &camera,
        &of(&[(Effect::Blindness, 14, 0)]),
        "world-blind-ending",
    )?;
    assert!(blind < plain * 0.4, "{plain} {blind}");
    assert!(ending > blind && ending < plain, "{plain} {ending} {blind}");
    camera.set_portal(1., 40. * 7. / 20.);
    shot(&camera, &Effects::default(), "world-nausea")?;
    camera.set_portal(0., 0.);
    let mut particles = Ambient::default();
    let color = of(&[(Effect::Poison, 100, 0)]).mixed().expect("poison");
    let feet = camera.precise_position() + DVec3::new(2.5, -1.8, 2.);
    particles.advance(0.05, &terrain, feet);
    for i in 0..60 {
        let at = |n: i32| f64::from(i * n % 17) / 17.;
        let at = feet + DVec3::new(at(5) * 0.6, at(7) * 1.8, at(3) * 0.6);
        let color = DVec3::from_array(color.map(f64::from));
        particles.spawned(Spawned::MobSpell, at, color, terrain.lighting.dimension);
        if i % 10 == 0 {
            particles.advance(0.05, &terrain, feet);
        }
    }
    assert!(particles.count() > 20);
    let origin = camera.precise_position();
    let specks = particles.build(&terrain, origin, camera.forward());
    renderer.replace_relative_particles(&specks, origin);
    renderer.set_sight(Default::default());
    renderer.update_camera(&camera);
    let image = renderer.capture_image()?;
    image.save(dir.join("effects-world-specks.png"))?;
    Ok(())
}
