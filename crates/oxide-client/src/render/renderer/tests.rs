//! GPU tests of the renderer, by what they draw. Shared helpers are here.
use super::*;

mod blocks;
mod device;
mod entities;
mod glow;
mod late_effects;
mod late_blocks;
mod late_mobs;
mod late_item_use;
mod late_enchanting;
mod late_brewing;
mod lod;
mod mod_world;
mod nether_mobs;
mod night_sky;
mod rules_screen;
mod sky;
mod terrain;
mod texture_packs;
mod the_end;
mod ui;

fn upload_baked_clouds(renderer: &mut Renderer, mesh: &Mesh) {
    let atmosphere = &mut renderer.atmosphere;
    upload_mesh(
        &renderer.device,
        &renderer.queue,
        &mut atmosphere.clouds,
        mesh,
    );
    let identity: [[f32; 4]; 2] = [[0., 0., 0., 1.], [0., 0., 1., 0.]];
    renderer.queue.write_buffer(
        &atmosphere.uniform,
        std::mem::offset_of!(AtmosphereUniform, cloud_origin) as u64,
        bytemuck::bytes_of(&identity),
    );
    atmosphere.cloud_topology = None;
}

fn vanilla_test_atlas() -> Result<Atlas> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let path = if let Some(path) = std::env::var_os("OXIDE_ASSETS") {
        std::path::PathBuf::from(path)
    } else {
        let config = [".local/reference-path.txt", ".local/assets-path.txt"]
            .into_iter()
            .find_map(|path| std::fs::read_to_string(root.join(path)).ok())
            .context("GPU reference checks require OXIDE_ASSETS or local asset configuration")?;
        root.join(config.trim())
    };
    Atlas::load(Some(&path), false)
}
