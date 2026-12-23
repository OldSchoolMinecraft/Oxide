//! The World Rules screen.

use super::*;

/// Every category at the smallest screen and at a large one, a hint, a mob's biomes and what
/// is said without a Release 1.0 jar.
#[test]
#[ignore = "GPU: captures the World Rules screen's tabs at two sizes"]
fn late_world_rules_screen_renders() -> Result<()> {
    use crate::gui::Gui;
    let atlas = vanilla_test_atlas()?;
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/screenshots/world-rules");
    std::fs::create_dir_all(&dir)?;
    for size in [(320, 240), (1280, 720)] {
        let mut renderer =
            pollster::block_on(Renderer::new(None, &Mesh::default(), &atlas, size))?;
        renderer.update_camera(&Camera::new(&crate::terrain::Terrain::empty()));
        let mut gui = Gui::new(true);
        gui.rules.start_new(false);
        gui.rules.no_jar = false;
        gui.open_world_rules();
        let mut capture = |gui: &Gui, mouse: [f32; 2], name: &str| -> Result<image::RgbaImage> {
            let mesh = gui.build(size, mouse, &atlas.ui.glyph_widths, None);
            renderer.replace_ui(&mesh, true);
            let pixels = renderer.capture_image()?;
            pixels.save(dir.join(format!("screen-{}-{name}.png", size.0)))?;
            Ok(pixels)
        };
        let mut seen = Vec::new();
        for (tab, name) in crate::rules::Category::ALL.iter().enumerate() {
            gui.rules.show_category(tab);
            let pixels = capture(&gui, [0.; 2], name.id())?;
            assert!(!seen.contains(&pixels), "{} is as another tab", name.id());
            seen.push(pixels);
        }
        let scale = crate::hud::gui_size(size).0;
        let find = |key: &str| {
            let mut all = crate::rules::catalog().entries().iter();
            all.position(|e| e.key == key).expect("an option")
        };
        gui.rules.show_category(0);
        gui.rules.change(find("mechanics.critical_hits"));
        let middle = (size.0 as f32 / scale / 2.).floor();
        capture(&gui, [(middle - 100.) * scale, 158. * scale], "hint")?;
        gui.rules.show_category(5);
        gui.rules.change(find("mobs.wolf.biomes"));
        capture(&gui, [0.; 2], "biomes")?;
        gui.rules.show_category(0);
        gui.rules.no_jar = true;
        capture(&gui, [middle * scale, 172. * scale], "no-jar")?;
    }
    Ok(())
}
