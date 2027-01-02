//! The creatures a mod adds, as the mod draws them.

use super::*;

/// The creatures of a mod kept outside the repository, drawn by the mod itself through the
/// real mod host, for looking at: `OXIDE_TEST_MOD` names the mod's folder. Each kind it adds
/// stands on a floor, seen from its front left a few blocks off, mid-stride; the pictures
/// go into one sheet, `.local/screenshots/mod-creatures/<mod id>.png`, in the order of the
/// kinds' names, which are printed. `OXIDE_TEST_MOD_FLAGS` gives every creature that flags
/// byte (a saddle, a colour), and `OXIDE_TEST_MOD_SHOWN` its shown numbers (commas between
/// them, eight at most).
#[test]
#[ignore = "GPU: needs OXIDE_TEST_MOD, the folder of a mod whose creatures to draw"]
fn a_mods_creatures_are_drawn() -> Result<()> {
    use crate::modding::{
        mod_events::{CameraView, EntityView, HostView, PlayerView, PoseView, WorldView},
        mod_host::ModHost,
        mod_world::WorldComposite,
    };
    use glam::{DVec3, IVec3};
    let Some(source) = std::env::var_os("OXIDE_TEST_MOD") else {
        return Ok(());
    };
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
    let atlas = vanilla_test_atlas()?;
    // A floor of stone at y 64 under an open sky.
    let mut terrain = crate::terrain::Terrain::empty();
    terrain.lighting.colors = Arc::new(atlas.colors.clone());
    for cx in -1..=0 {
        for cz in -1..=0 {
            terrain.chunks.insert((cx, cz), crate::chunk::Chunk::new());
        }
    }
    for x in -16..16 {
        for z in -16..16 {
            terrain.set_remote_block(IVec3::new(x, 63, z), crate::block::STONE, 0);
        }
    }
    let root = std::env::temp_dir().join(format!("oxide-gpu-creatures-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    copy(Path::new(&source), &root.join("mods/local/tested"))?;
    let mut host = ModHost::new(root.join("mods"), None, Vec::new());
    let content = host
        .take_content()
        .with_context(|| format!("the mod added nothing: {:#?}", host.log(40)))?;
    // `OXIDE_TEST_MOD_ONLY` keeps the kinds whose names hold one of its words (commas
    // between them), and `OXIDE_TEST_MOD_SHEET` names the sheet in place of the mod's id.
    let only = std::env::var("OXIDE_TEST_MOD_ONLY").unwrap_or_default();
    let names: Vec<String> = content
        .mobs
        .keys()
        .filter(|name| only.is_empty() || only.split(',').any(|word| name.contains(word.trim())))
        .cloned()
        .collect();
    anyhow::ensure!(!names.is_empty(), "the mod adds no creatures");
    let mod_id = std::env::var("OXIDE_TEST_MOD_SHEET")
        .unwrap_or_else(|_| names[0].split(':').next().unwrap_or("mod").to_owned());
    let _installed = crate::content::Installing::new(content);

    let size = (480, 360);
    let mut renderer =
        pollster::block_on(Renderer::new(None, &Mesh::build(&terrain), &atlas, size))?;
    let mut camera = Camera::new(&terrain);
    let blocks = Arc::new(WorldView {
        chunks: terrain.chunks.clone(),
        ..WorldView::default()
    });
    let flags = std::env::var("OXIDE_TEST_MOD_FLAGS")
        .ok()
        .and_then(|flags| flags.parse::<u8>().ok())
        .unwrap_or(0);
    let mut given_shown = [0.; 8];
    if let Ok(list) = std::env::var("OXIDE_TEST_MOD_SHOWN") {
        for (at, number) in list.split(',').take(8).enumerate() {
            given_shown[at] = number.trim().parse::<f32>().unwrap_or(0.);
        }
    }
    let feet = DVec3::new(0.5, 64., 0.5);
    let time = 6_000.;
    let mut world = WorldComposite::default();
    let mut shots = Vec::new();
    for (number, name) in names.iter().enumerate() {
        let shown = given_shown;
        // The one creature, facing -Z, a stride into its walk.
        let entity = EntityView {
            id: 100 + number as i32,
            kind: "mod",
            species: 0,
            name: name.clone(),
            position: feet.to_array(),
            yaw: 180.,
            invisible: false,
            pose: Some(PoseView {
                body_yaw: 180.,
                head_turn: 0.,
                pitch: 0.,
                limb_phase: 1.3,
                limb_amount: 0.6,
                hurt: 0,
                death: None,
                health: 10,
                flags,
                burning: false,
                partial: 0.5,
                shown: (shown, shown),
            }),
        };
        let kind = crate::content::mob(crate::content::mob_number(name).unwrap_or(0));
        let (width, height) = kind.map_or((0.6, 1.8), |kind| kind.size);
        let reach = f64::from(width.max(height)).max(1.) * 1.3 + 0.9;
        let eye = feet + DVec3::new(reach * 0.6, f64::from(height) * 0.7 + 0.6, -reach);
        camera.look_at(
            eye.as_vec3(),
            (feet + DVec3::Y * f64::from(height) * 0.5).as_vec3(),
        );
        let view = HostView {
            in_world: true,
            singleplayer: true,
            world: "Gallery".into(),
            gui: (240., 180.),
            gui_scale: 2.,
            window: size,
            glyph_widths: atlas.ui.glyph_widths,
            player: PlayerView {
                position: (feet + DVec3::new(0., 0., -8.)).to_array(),
                health: 20,
                ..PlayerView::default()
            },
            camera: Some(CameraView {
                matrix: camera.relative_matrix(size.0 as f32 / size.1 as f32),
                eye: camera.precise_position(),
            }),
            blocks: Some(blocks.clone()),
            time: Some(time),
            entities: vec![entity].into(),
            ..HostView::default()
        };
        // Twice: the first frame loads the kind's model and pictures.
        for _ in 0..2 {
            host.frame(Some(view.clone()), 0.016, false);
            for upload in host.take_textures().0 {
                renderer.upload_mod_texture(upload.id, upload.width, upload.height, &upload.rgba);
            }
        }
        host.compose_world(&mut world);
        renderer.replace_mod_world(&world);
        renderer.set_environment(&terrain, time as i64, 0., eye.as_vec3());
        renderer.update_camera(&camera);
        renderer.atmosphere.clouds.count = 0;
        println!("{number}: {name}, {} corners", world.vertices.len());
        shots.push(renderer.capture_image()?);
    }
    let columns = 4.min(shots.len() as u32).max(1);
    let rows = (shots.len() as u32).div_ceil(columns);
    let mut sheet = image::RgbaImage::new(columns * size.0, rows * size.1);
    for (number, shot) in shots.iter().enumerate() {
        let (column, row) = (number as u32 % columns, number as u32 / columns);
        image::imageops::replace(
            &mut sheet,
            shot,
            i64::from(column * size.0),
            i64::from(row * size.1),
        );
    }
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/screenshots/mod-creatures");
    std::fs::create_dir_all(&dir)?;
    sheet.save(dir.join(format!("{mod_id}.png")))?;
    let wrong: Vec<String> = host
        .log(200)
        .into_iter()
        .filter(|line| line.to_lowercase().contains("error"))
        .collect();
    assert!(wrong.is_empty(), "the mod logged errors: {wrong:#?}");
    let _ = std::fs::remove_dir_all(&root);
    Ok(())
}
