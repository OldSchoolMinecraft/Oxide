//! Release 1.0's End: the island, its towers and its sky, the dragon and the crystals.

use super::*;
use crate::local_world::{LocalWorld, end_for_pictures as stage};
use glam::DVec3;
use web_time::Instant;

struct Studio {
    renderer: Renderer,
    atlas: Atlas,
    camera: Camera,
    dir: std::path::PathBuf,
}

const SIZE: (u32, u32) = (1280, 720);

impl Studio {
    fn new(world: &LocalWorld) -> Result<Self> {
        let atlas = vanilla_test_atlas()?;
        let renderer =
            pollster::block_on(Renderer::new(None, &Mesh::default(), &atlas, SIZE))?;
        let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../.local/screenshots/world-rules/the-end");
        std::fs::create_dir_all(&dir)?;
        let camera = Camera::new(&world.terrain);
        let mut studio = Self {
            renderer,
            atlas,
            camera,
            dir,
        };
        studio.renderer.render_distance = 256.;
        studio.build(world);
        Ok(studio)
    }

    fn build(&mut self, world: &LocalWorld) {
        for &key in world.terrain.chunks.keys() {
            let snapshot = world.terrain.meshing_snapshot(key);
            self.renderer.rebuild_column(&snapshot, key);
        }
    }

    /// The world as it is, seen from `from` toward `to`, with its boss bar.
    fn picture(&mut self, world: &LocalWorld, name: &str, from: DVec3, to: DVec3) -> Result<image::RgbaImage> {
        let now = Instant::now();
        let mut entities = crate::entities::Entities::default();
        crate::network::mirror_entities(&mut entities, world, now);
        (self.camera).look_at(from.as_vec3(), to.as_vec3());
        let eye = self.camera.precise_position();
        let terrain = &world.terrain;
        let (mut mesh, _) = crate::entity_mesh::build_visible_world(
            &entities,
            now,
            0.,
            Some(terrain),
            &self.camera,
            SIZE,
            1.,
            None,
        );
        let mut light = mesh.take_mode(45.);
        light.append(mesh.take_mode(43.));
        self.renderer.replace_lightning(&light);
        self.renderer.replace_relative_entities(&mesh, eye);
        self.renderer.set_storm(0., 0);
        self.renderer
            .set_environment(terrain, world.sky_time(), 0., eye.as_vec3());
        let mut hud = crate::hud::Hud::new(20);
        hud.boss = crate::boss_bar::health(&entities, eye);
        hud.boss_icons = crate::boss_bar::has_icons(&self.atlas.ui.layers[1]);
        let widths = &self.atlas.ui.glyph_widths;
        let (ui, _) = hud.build(&Default::default(), SIZE, widths, None);
        self.renderer.replace_ui(&ui, true);
        let path = self.dir.join(format!("{name}.png"));
        self.renderer.snapshot(&self.camera, &path)?;
        self.renderer.capture_image()
    }
}

#[test]
#[ignore = "GPU: pictures of the End, its dragon alive, healed and dying, and the way out"]
fn late_end_review() -> Result<()> {
    let _open = crate::late::Opened::new(crate::late::Groups::all());
    let (dir, mut world) = stage::entered("review")?;
    world.terrain.lighting.smooth = true;
    let atlas = vanilla_test_atlas()?;
    world.terrain.lighting.colors = Arc::new(atlas.colors.clone());
    let mut studio = Studio::new(&world)?;
    let eyes = world.player.feet + DVec3::Y * 1.62;
    studio.picture(&world, "platform", eyes, DVec3::new(0., 66., 0.))?;
    studio.picture(&world, "island", DVec3::new(120., 110., 70.), DVec3::new(0., 55., 0.))?;
    let crystals = stage::crystals(&world);
    let near = crystals[0];
    studio.picture(&world, "tower", near + DVec3::new(18., 4., 14.), near - DVec3::Y * 6.)?;
    studio.picture(&world, "crystal", near + DVec3::new(4., 1.5, 3.), near)?;

    // Flying: it banks and trails its tail.
    for _ in 0..120 {
        world.tick()?;
    }
    studio.build(&world);
    let at = |world: &LocalWorld| stage::dragon_at(world).expect("a dragon");
    let dragon = at(&world);
    studio.picture(&world, "dragon-side", dragon + DVec3::new(17., 5., 9.), dragon)?;
    studio.picture(&world, "dragon-front", dragon + DVec3::new(-9., 3., -17.), dragon)?;
    studio.picture(&world, "dragon-above", dragon + DVec3::new(3., 24., 6.), dragon)?;

    // Healed: put beside a crystal, and hurt.
    stage::place_dragon(&mut world, near + DVec3::new(20., 6., 0.), 90);
    for _ in 0..60 {
        world.tick()?;
        if stage::healed(&world) {
            break;
        }
    }
    assert!(stage::healed(&world));
    let dragon = at(&world);
    let middle = (dragon + near) / 2.;
    studio.picture(&world, "beam", middle + DVec3::new(6., 9., 30.), middle)?;

    // Dying over the middle of the island.
    stage::place_dragon(&mut world, DVec3::new(0., 85., 0.), 0);
    let mut ticks = 0;
    let mut pictures = Vec::new();
    for (name, until) in [("dying-20", 20), ("dying-110", 110), ("dying-185", 185)] {
        while ticks < until {
            world.tick()?;
            ticks += 1;
        }
        let dragon = at(&world);
        let from = dragon + DVec3::new(20., 4., 16.);
        pictures.push(studio.picture(&world, name, from, dragon + DVec3::Y * 2.)?);
    }
    assert_ne!(pictures[0], pictures[1]);
    while stage::dragon_at(&world).is_some() {
        world.tick()?;
    }
    crate::light_queue::drain(&mut world);
    studio.build(&world);
    studio.picture(&world, "way-out", DVec3::new(9., 72., 9.), DVec3::new(0., 65., 0.))?;
    drop(world);
    std::fs::remove_dir_all(dir)?;

    // The end of the game, if the jar with its words is there.
    let widths = &studio.atlas.ui.glyph_widths;
    if let Some(mut win) = crate::win_screen::WinScreen::from_jar("Player", widths) {
        for (name, seconds) in [("win-title", 24.), ("win-text", 26.)] {
            win.advance(seconds, 240.);
            studio.renderer.replace_ui(&win.build(SIZE, widths), true);
            let path = studio.dir.join(format!("{name}.png"));
            studio.renderer.snapshot(&studio.camera, &path)?;
        }
    }
    Ok(())
}
