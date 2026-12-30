//! Oxide's minimap as its mod (`mods/oxide-minimap`) draws it, on Beta's own terrain.

use std::{path::PathBuf, sync::Arc};

use winit::keyboard::KeyCode;

use super::*;
use crate::{
    camera::Camera,
    modding::{
        mod_events::{CameraView, EntityView, HostView, PlayerView},
        mod_host::{ModHost, Status},
        mod_map,
        mod_pack::tests::scratch,
        mod_ui::Composite,
    },
    terrain::Terrain,
};

const SIZE: (u32, u32) = (1280, 720);
const SEED: i64 = 3257840388504953787;

/// The renderer, the land and the player of the pictures.
struct Stage {
    renderer: Renderer,
    terrain: Terrain,
    tiles: mod_map::TileColors,
    view: HostView,
    folder: PathBuf,
}

impl Stage {
    fn new() -> Result<Self> {
        let atlas = vanilla_test_atlas()?;
        let mut renderer = pollster::block_on(Renderer::new(None, &Mesh::default(), &atlas, SIZE))?;
        let camera = Camera::new(&Terrain::empty());
        renderer.update_camera(&camera);
        // Two skins: a red face with half a blue hat, and a green one.
        for (layer, face) in [(0, [220, 40, 40, 255]), (2, [40, 200, 60, 255])] {
            let mut skin = image::RgbaImage::new(64, 64);
            for y in 8..16 {
                for x in 8..16 {
                    skin.put_pixel(x, y, image::Rgba(face));
                }
                for x in 40..44 {
                    skin.put_pixel(x, y, image::Rgba([40, 40, 220, 255]));
                }
            }
            renderer.upload_player_texture(layer, &skin);
        }
        let generator = crate::generation::Generator::new(SEED);
        let mut terrain = Terrain::empty();
        terrain.lighting.climate = Arc::new(crate::biome::Climate::new(SEED));
        terrain.lighting.colors = Arc::new(atlas.colors.clone());
        for x in -14..=9 {
            for z in -14..=14 {
                terrain.chunks.insert((x, z), generator.chunk(x, z));
            }
        }
        let entity = |id, kind, species, name: &str, position, yaw| EntityView {
            id,
            kind,
            species,
            name: name.into(),
            position,
            yaw,
            invisible: false,
            pose: None,
        };
        let (gui_scale, gui) = crate::hud::gui_size(SIZE);
        let view = HostView {
            in_world: true,
            singleplayer: true,
            world: "New World".into(),
            username: "Steve".into(),
            window: SIZE,
            gui,
            gui_scale,
            glyph_widths: atlas.ui.glyph_widths,
            player: PlayerView {
                position: [8.3, 70., 8.7],
                yaw: 30.,
                health: 20,
                ..Default::default()
            },
            camera: Some(CameraView {
                matrix: camera.relative_matrix(SIZE.0 as f32 / SIZE.1 as f32),
                eye: camera.precise_position(),
            }),
            entities: Arc::new(vec![
                entity(5, "player", 0, "Alex", [20.5, 72., 8.5], 90.),
                entity(6, "animal", 90, "", [8.5, 70., 30.5], 0.),
                entity(7, "mob", 50, "", [-10.5, 60., -4.5], 200.),
                entity(8, "squid", 94, "", [0.5, 50., 24.], 0.),
                entity(9, "slime", 55, "", [30.5, 66., 0.5], 0.),
            ]),
            heads: Arc::new([("steve".into(), 0), ("alex".into(), 2)].into()),
            ..HostView::default()
        };
        let folder =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/screenshots/oxide-minimap");
        std::fs::create_dir_all(&folder)?;
        Ok(Self {
            renderer,
            terrain,
            tiles: mod_map::TileColors::from_atlas(&atlas.pixels),
            view,
            folder,
        })
    }

    /// The mod started afresh with these of its storage's entries.
    fn start(&self, storage: serde_json::Value) -> ModHost {
        fn copy(source: &Path, target: &Path) {
            std::fs::create_dir_all(target).unwrap();
            for entry in std::fs::read_dir(source).unwrap().flatten() {
                let to = target.join(entry.file_name());
                if entry.path().is_dir() {
                    copy(&entry.path(), &to);
                } else {
                    std::fs::copy(entry.path(), to).unwrap();
                }
            }
        }
        let root = scratch("render-oxide-minimap").join("mods");
        let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../mods/oxide-minimap");
        copy(&source, &root.join("local/oxide-minimap"));
        let data = root.join("data/local/oxide-minimap");
        std::fs::create_dir_all(&data).unwrap();
        std::fs::write(data.join("storage.json"), storage.to_string()).unwrap();
        ModHost::new(root, None, Vec::new())
    }

    /// Some frames of the game: the mod's turns, its maps drawn at once, and what it drew.
    fn frames(&mut self, host: &mut ModHost) {
        let mut view = self.view.clone();
        if host.screen_open() {
            view.screen = Some("mod");
        }
        for _ in 0..4 {
            host.advance(view.clone(), false, Vec::new(), &[], 0.05);
            host.frame(Some(view.clone()), 0.05, true);
            for upload in host.take_textures().0 {
                self.renderer.upload_mod_texture(
                    upload.id,
                    upload.width,
                    upload.height,
                    &upload.rgba,
                );
            }
            for request in host.take_map_requests() {
                let rgba = mod_map::draw(
                    &self.terrain,
                    Some(SEED),
                    &request,
                    &mut mod_map::Biomes::default(),
                    Some(&self.tiles),
                    &std::sync::atomic::AtomicBool::new(false),
                )
                .unwrap();
                let center = [request.center[0], request.center[2]];
                assert!(host.map_drawn(request.texture, Some(center)));
                self.renderer.upload_mod_texture(
                    request.texture,
                    request.side,
                    request.side,
                    &rgba,
                );
            }
        }
        let (mut hud, mut screen) = (Composite::default(), Composite::default());
        host.compose(&mut hud, &mut screen);
        self.renderer.replace_mod_draw(&hud, &screen, u32::MAX);
        let chat = host.take_chat();
        assert_eq!(chat, [""; 0], "{:#?}", host.log(20));
        assert_eq!(host.rows()[0].status, Status::Enabled);
    }

    fn save(&self, name: &str) -> Result<image::RgbaImage> {
        let pixels = self.renderer.capture_image()?;
        pixels.save(self.folder.join(format!("{name}.png")))?;
        Ok(pixels)
    }
}

/// Where the middle of a row of a panel is, `tall` being how high its rows are together.
fn row(tall: f32, from_top: f32) -> (f32, f32) {
    let (w, h) = crate::hud::gui_size(SIZE).1;
    (
        w / 2. - 40.,
        ((h - tall - 48.) / 2.).floor() + 22. + from_top + 6.,
    )
}

fn click(host: &mut ModHost, at: (f32, f32)) {
    use crate::modding::mod_api::Pointer;
    host.screen_pointer(Pointer::Pressed(0), at);
    host.screen_pointer(Pointer::Released(0), at);
}

/// The map in each of its shapes, and its screens, to be looked at.
#[test]
#[ignore = "GPU: captures Oxide's minimap, drawn by its Lua mod"]
fn oxide_minimap_mod_renders() -> Result<()> {
    let mut stage = Stage::new()?;
    let places = serde_json::json!([["Home", 40, 70, -10, 0], ["Far", 900, 70, 400, 0]]);
    let mut seen = vec![stage.save("0-blank")?];
    for (name, options) in [
        ("1-square", serde_json::json!({})),
        (
            "2-round",
            serde_json::json!({ "round": true, "headingUp": true, "zoom": 4, "shape": 5,
                "animals": true, "mobs": true, "headings": true }),
        ),
        (
            "3-transparent",
            serde_json::json!({ "transparent": true, "zoom": 6, "corner": 3, "scale": 5 }),
        ),
        // The edges between blocks this near differ with the smoothing.
        (
            "3-transparent-nearest",
            serde_json::json!({ "transparent": true, "zoom": 6, "corner": 3, "scale": 5,
                "filtering": false }),
        ),
        ("4-cave", serde_json::json!({ "cave": true })),
    ] {
        let storage = serde_json::json!({ "settings": options, "world:New World": places });
        let mut host = stage.start(storage);
        stage.frames(&mut host);
        let picture = stage.save(name)?;
        assert!(!seen.contains(&picture), "{name} is like one before it");
        seen.push(picture);
    }
    let mut host = stage.start(serde_json::json!({ "world:New World": places }));
    stage.frames(&mut host);
    assert!(host.key_pressed(KeyCode::KeyX));
    stage.frames(&mut host);
    seen.push(stage.save("5-large")?);
    for (name, page) in [
        ("6-settings", None),
        ("7-options", Some(0.)),
        ("8-surface", Some(1.)),
        ("9-radar", Some(2.)),
        ("10-controls", Some(3.)),
        ("11-waypoints", Some(4.3)),
    ] {
        assert!(host.key_pressed(KeyCode::KeyM));
        stage.frames(&mut host);
        if let Some(page) = page {
            click(&mut host, row(128., 56. + page * 14.));
            stage.frames(&mut host);
        }
        let picture = stage.save(name)?;
        assert!(!seen.contains(&picture), "{name} is like one before it");
        seen.push(picture);
        while host.screen_open() {
            host.screen_key(KeyCode::Escape, None, false);
        }
        stage.frames(&mut host);
    }
    assert!(host.key_pressed(KeyCode::KeyC));
    for letter in ["B", "a", "s", "e"] {
        host.screen_key(KeyCode::KeyB, Some(letter), false);
    }
    stage.frames(&mut host);
    assert!(!seen.contains(&stage.save("12-add")?));
    Ok(())
}
