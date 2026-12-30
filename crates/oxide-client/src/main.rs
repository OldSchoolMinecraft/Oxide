#[cfg(not(target_arch = "wasm32"))]
mod alloc_report;
mod app;
mod assets;
mod audio;
mod benchmark;
mod entity;
mod fs;
mod gameplay;
#[cfg(not(target_arch = "wasm32"))]
mod modding;
mod net;
mod render;
mod save;
mod settings;
mod simulation;
mod threads;
mod ui;
mod visuals;
#[cfg(target_arch = "wasm32")]
mod web;
mod world;
mod worldgen;

// Each folder's modules are also reachable by their own name, as `crate::<module>`.
#[cfg(not(target_arch = "wasm32"))]
use modding::*;
use {
    audio::*, entity::*, gameplay::*, net::*, render::*, save::*, simulation::*, ui::*, visuals::*,
    world::*, worldgen::*,
};

use std::{collections::HashSet, path::PathBuf, sync::Arc};

// An allocation that fails says where it was asked for before the process aborts.
// `alloc-stats` has an allocator of its own, which reports the same way.
#[cfg(not(any(target_arch = "wasm32", feature = "alloc-stats")))]
#[global_allocator]
static ALLOCATOR: alloc_report::Reporting = alloc_report::Reporting;
use web_time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};
use clap::Parser;
use winit::{
    application::ApplicationHandler,
    dpi::LogicalSize,
    event::{DeviceEvent, DeviceId, ElementState, MouseButton, MouseScrollDelta, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy},
    keyboard::{KeyCode, PhysicalKey},
    window::{CursorGrabMode, Window, WindowId},
};

use assets::Atlas;
use camera::Camera;
use mesh::Mesh;
use renderer::Renderer;
use terrain::Terrain;

#[derive(Parser)]
#[command(
    version,
    about = "Oxide Client: native Minecraft Beta 1.7.3 terrain viewer"
)]
struct Options {
    /// Override the saved graphics backend for this run.
    #[arg(long, value_enum, ignore_case = true)]
    graphics_backend: Option<settings::GraphicsBackend>,
    /// Override saved Smooth Lighting for this run (true or false).
    #[arg(long)]
    smooth_lighting: Option<bool>,
    /// Run singleplayer worlds on this vanilla Beta 1.7.3 server JAR instead of natively.
    #[arg(long)]
    singleplayer_server: Option<PathBuf>,
    /// Copy a Java Beta 1.7.3 world folder into Oxide saves, then show the menu.
    #[arg(long, value_name = "WORLD_FOLDER")]
    import_world: Option<PathBuf>,
    /// Copy pet textures: the cats' from a Minecraft 1.2 or later JAR or a resource pack ZIP,
    /// the Aether animals' from the Aether mod's ZIP.
    #[arg(long, value_name = "JAR")]
    pet_textures: Option<PathBuf>,
    /// Time of day for diagnostic previews and snapshots (6000 is noon).
    #[arg(long, default_value_t = 6000)]
    time: i64,
    /// Show FPS, frame-time statistics and renderer counters (F3 toggles).
    #[arg(long)]
    fps: bool,
    /// Record frame timings and coordinates to a CSV file.
    #[arg(long, value_name = "CSV")]
    frame_log: Option<PathBuf>,
    /// Run the standard benchmark, write its JSON record here and exit (DocOps docs/BENCHMARK.md).
    #[arg(long, value_name = "JSON", conflicts_with_all = [
        "server", "snapshot", "entity_preview", "import_world", "singleplayer_server",
        "smooth_lighting", "fps", "width", "height", "username",
    ])]
    benchmark: Option<PathBuf>,
    /// Run the benchmark at this render distance in chunks instead of the standard one.
    #[arg(long, value_name = "CHUNKS", requires = "benchmark")]
    benchmark_view: Option<i32>,
    /// Fly the benchmark's route, streaming the world, instead of turning above spawn.
    #[arg(long, requires = "benchmark")]
    benchmark_flight: bool,
    /// Turn the flown route back at the end of each pass, over land that was let go.
    #[arg(long, requires = "benchmark_flight")]
    benchmark_return: bool,
    /// End the benchmark once the world has loaded: how long that took, and what it cost.
    #[arg(long, requires = "benchmark")]
    benchmark_load: bool,
    /// Run the benchmark in a copy of the world kept in this folder, or keep the run's there
    /// if there is none yet.
    #[arg(long, value_name = "FOLDER", requires = "benchmark")]
    benchmark_world: Option<PathBuf>,
    /// Hold the benchmark to this many frames a second.
    #[arg(long, value_name = "FPS", requires = "benchmark")]
    benchmark_fps: Option<u16>,
    /// Build a night scene of torches, lava and lamps in the benchmark's world. With
    /// `--mod-dev` the benchmark runs with that mod.
    #[arg(long, requires = "benchmark")]
    benchmark_lights: bool,
    /// Grow a dense forest about the spawn in the benchmark's world.
    #[arg(long, requires = "benchmark")]
    benchmark_forest: bool,
    /// The benchmark's forest is bare trunks, and there is no leaf in the world: what its
    /// leaves cost is the difference.
    #[arg(long, requires = "benchmark_forest")]
    benchmark_forest_bare: bool,
    /// Run the benchmark with Fast graphics in place of Fancy.
    #[arg(long, requires = "benchmark")]
    benchmark_fast: bool,
    /// Build this many BuildCraft engines, at work, in the benchmark's world. Needs
    /// `--mod-dev mods/buildcraft`.
    #[arg(long, value_name = "COUNT", requires_all = ["benchmark", "mod_dev"],
        value_parser = clap::value_parser!(u32).range(0..=benchmark::engines::MOST as i64))]
    benchmark_engines: Option<u32>,
    /// The benchmark's engines stand idle: no power and nothing to give theirs to.
    #[arg(long, requires = "benchmark_engines")]
    benchmark_engines_idle: bool,
    /// Save a picture of a frame beside the benchmark's record, as a PNG of the same name.
    #[arg(long, requires = "benchmark")]
    benchmark_shot: bool,
    /// Draw this many chunks in full in the benchmark, and the rest at less detail.
    #[arg(long, value_name = "CHUNKS", requires = "benchmark")]
    benchmark_full: Option<i32>,
    /// Whether the benchmark draws land past the chunks drawn in full (Distant Land).
    #[arg(long, value_name = "ON", requires = "benchmark")]
    benchmark_distant_land: Option<bool>,
    /// How fine the land is in the benchmark (Land Detail): low, auto, high or ultra.
    #[arg(long, value_name = "LEVEL", requires = "benchmark")]
    benchmark_land_detail: Option<String>,
    /// How many times as far as Beta's the benchmark draws entities (Entity Distance).
    #[arg(long, value_name = "TIMES", requires = "benchmark")]
    benchmark_entity_distance: Option<f64>,
    /// Run the benchmark with this shader pack (a ZIP or folder) loaded. Debug builds only:
    /// release builds have no shader packs.
    #[arg(long, value_name = "PACK", requires = "benchmark")]
    benchmark_shaders: Option<PathBuf>,
    /// Play one of the saved worlds from a script, with the saved options and the mods, and exit
    /// (`benchmark::rehearsal`). For a frame log of a real world: use it on a copy of the data
    /// folder (OXIDE_HOME), as the world is played and saved.
    #[arg(long, value_name = "FILE", conflicts_with_all = [
        "benchmark", "server", "snapshot", "entity_preview", "import_world",
    ])]
    rehearse: Option<PathBuf>,
    /// Local legacy resources or Minecraft/launcher directory for sounds and music.
    #[arg(long)]
    sounds: Option<PathBuf>,
    #[arg(long)]
    mute: bool,
    // Older Oxide launchers always pass this option. The swing now always uses eight ticks.
    #[arg(long = "animation-preset", hide = true, value_parser = ["vanilla", "hydra"])]
    legacy_animation_preset: Option<String>,
    /// Inspect the baseline entity models using local skins, without a server.
    #[arg(long, conflicts_with = "server")]
    entity_preview: bool,
    /// Join a local/offline-mode Beta 1.7.3 server, e.g. 127.0.0.1:25565.
    #[arg(long, value_name = "HOST:PORT")]
    server: Option<String>,
    /// Player name. Without one the game asks for it before anything can be played.
    #[arg(long = "username", id = "username", value_name = "NAME", value_parser = parse_username)]
    launch_username: Option<String>,
    /// The name played under: `--username`, or what the player typed when asked.
    #[arg(skip = UNNAMED)]
    username: String,
    /// Override the default textures with a Beta directory, JAR, ZIP, or terrain.png.
    #[arg(long)]
    assets: Option<PathBuf>,
    /// Never download anything: the default textures and sounds must already be present.
    #[arg(long)]
    offline: bool,
    /// Use development colors without loading game assets.
    #[arg(long)]
    preview_colors: bool,
    #[arg(long, default_value_t = 173, allow_hyphen_values = true)]
    seed: i64,
    /// Number of chunks around the center; 0 displays a single chunk.
    #[arg(long,default_value_t=2,value_parser=clap::value_parser!(i32).range(0..=4))]
    radius: i32,
    #[arg(long,default_value_t=0,allow_hyphen_values=true,value_parser=clap::value_parser!(i32).range(-100_000..=100_000))]
    chunk_x: i32,
    #[arg(long,default_value_t=0,allow_hyphen_values=true,value_parser=clap::value_parser!(i32).range(-100_000..=100_000))]
    chunk_z: i32,
    #[arg(long,default_value_t=1280,value_parser=clap::value_parser!(u32).range(64..=4096))]
    width: u32,
    #[arg(long,default_value_t=800,value_parser=clap::value_parser!(u32).range(64..=4096))]
    height: u32,
    /// Load the unpacked mod in this folder, and load it again whenever a file in it changes.
    #[arg(long, value_name = "FOLDER")]
    mod_dev: Option<PathBuf>,
    /// Run without any Lua mods.
    #[arg(long)]
    no_mods: bool,
    /// Render a PNG without opening a window, then exit.
    #[arg(long, value_name = "PNG")]
    snapshot: Option<PathBuf>,
}

/// The player's name in a preview or a snapshot, which ask for none.
const UNNAMED: &str = "Oxide_Explorer";

fn parse_username(value: &str) -> std::result::Result<String, String> {
    if player_appearance::valid_name(value) {
        Ok(value.into())
    } else {
        Err("Use a Beta username of 1 to 16 ASCII letters, numbers, or underscores".into())
    }
}

impl Options {
    /// Whether the player is to be asked for their name: they gave none, and will play.
    fn asks_username(&self) -> bool {
        self.launch_username.is_none()
            && self.benchmark.is_none()
            && self.snapshot.is_none()
            && !self.entity_preview
    }
    fn effective_graphics_backend(&self, saved: &settings::Settings) -> settings::GraphicsBackend {
        self.graphics_backend.unwrap_or(saved.graphics_backend)
    }
}

fn main() -> Result<()> {
    #[cfg(not(target_arch = "wasm32"))]
    let mut options = Options::parse();
    // The page has no command line: it supplies the player's jar and name.
    #[cfg(target_arch = "wasm32")]
    let Some(launch) = web::launch() else {
        return Ok(());
    };
    #[cfg(target_arch = "wasm32")]
    let mut options = Options::try_parse_from(["oxide-client", "--username", &launch.username])
        .map_err(|error| anyhow::anyhow!("{error}"))?;
    let benchmark = options
        .benchmark
        .clone()
        .map(|path| benchmark::Benchmark::new(path, options.frame_log.is_some()))
        .transpose()
        .context("Preparing the benchmark")?
        .map(|run| {
            run.scenario(benchmark::Scenario {
                view: options.benchmark_view,
                flight: options.benchmark_flight,
                lights: options.benchmark_lights,
                engines: (options.benchmark_engines)
                    .map(|count| (count, options.benchmark_engines_idle)),
                forest: (options.benchmark_forest).then_some(!options.benchmark_forest_bare),
                fast: options.benchmark_fast,
                mods: options.mod_dev.is_some() && !options.no_mods,
                shaders: options.benchmark_shaders.is_some(),
                back: options.benchmark_return,
                load: options.benchmark_load,
                saved: false,
            })
            .with_shot(options.benchmark_shot)
            .with_shaders(options.benchmark_shaders.clone())
            .in_world(options.benchmark_world.clone())
        })
        .transpose()
        .context("Preparing the benchmark's world")?;
    #[cfg(not(debug_assertions))]
    anyhow::ensure!(
        options.benchmark_shaders.is_none(),
        "--benchmark-shaders needs a debug build: release builds have no shader packs"
    );
    if let Some(name) = &options.launch_username {
        options.username = name.clone();
    }
    if benchmark.is_some() {
        options.username = benchmark::USERNAME.into();
        options.mute = true;
    }
    #[cfg(not(target_arch = "wasm32"))]
    if let Some(path) = &options.pet_textures {
        let count = pet::import_textures(path)?;
        println!(
            "Pet textures: {count} copied to {}",
            pet::folder().display()
        );
    }
    if let Some(path) = &options.import_world {
        let world = singleplayer::import_world(&singleplayer::worlds_root(), path)?;
        println!("Imported world: {} ({})", world.name, world.path.display());
    }
    let started = Instant::now();
    // Nobody plays without having said who they are: a server given at launch waits for it.
    let ask_username = options.asks_username();
    let main_menu = (options.server.is_none() || ask_username)
        && options.snapshot.is_none()
        && !options.entity_preview;
    // The benchmark never reads or writes the player's options.
    let mut saved = if benchmark.is_some() {
        let mut fixed = benchmark::settings(options.graphics_backend);
        if let Some(chunks) = options.benchmark_view {
            fixed.set_view_chunks(chunks);
        }
        fixed.fancy = !options.benchmark_fast;
        if let Some(fps) = options.benchmark_fps {
            fixed.frame_limit = fps;
        }
        if let Some(chunks) = options.benchmark_full {
            fixed.set_full_chunks(chunks);
        }
        if let Some(on) = options.benchmark_distant_land {
            fixed.distant_land = on;
        }
        if let Some(level) = &options.benchmark_land_detail {
            anyhow::ensure!(
                fixed.set_land_detail(level),
                "--benchmark-land-detail takes low, auto, high or ultra, not {level}"
            );
        }
        if let Some(times) = options.benchmark_entity_distance {
            fixed.set_entity_distance(times);
        }
        fixed
    } else {
        settings::Settings::load(&settings::path())
    };
    if let Some(smooth) = options.smooth_lighting {
        saved.smooth_lighting = smooth;
    }
    if ask_username && !saved.username.is_empty() {
        options.username = saved.username.clone();
    }
    let smooth = saved.smooth_lighting;
    // Before the first mesh: signs bake display light.
    lighting::set_display_gamma(saved.gamma);
    hud::set_gui_scale(saved.gui_scale);
    tooltip::set_modern(saved.modern_tooltips);
    object_mesh::set_items_3d(saved.dropped_items_3d);
    settings::set_offline(options.offline);
    // The pets' textures are fetched beside the game's own. The benchmark has no pet.
    #[cfg(not(target_arch = "wasm32"))]
    if benchmark.is_none() {
        pet::download_textures();
    }
    // The "Default" texture pack lives in the data folder, fetched on first launch.
    #[cfg(not(target_arch = "wasm32"))]
    let texture_problem = if options.preview_colors {
        String::new()
    } else {
        match assets::default_textures::ensure(options.offline) {
            Ok(()) => String::new(),
            Err(error) => {
                eprintln!("Default textures unavailable: {error:#}");
                format!("{error:#}")
            }
        }
    };
    #[cfg(target_arch = "wasm32")]
    let texture_problem = String::new();
    #[cfg(not(target_arch = "wasm32"))]
    let base_atlas = Atlas::load(options.assets.as_deref(), options.preview_colors)?;
    #[cfg(target_arch = "wasm32")]
    let base_atlas = Atlas::from_jar(launch.jar)?;
    let atlas = if saved.texture_pack.is_empty() {
        base_atlas.clone()
    } else {
        match base_atlas
            .clone()
            .with_pack(std::path::Path::new(&saved.texture_pack))
        {
            Ok(atlas) => atlas,
            Err(e) => {
                eprintln!("Selected texture pack unavailable: {e:#}");
                saved.texture_pack.clear();
                base_atlas.clone()
            }
        }
    };
    // Only the title screen can wait for the player to add a pack.
    if atlas.missing_textures && (!main_menu || benchmark.is_some()) {
        anyhow::bail!(
            "No textures are available ({texture_problem}). Add a Beta 1.7.3 texture pack to {} \
             or pass --assets.",
            assets::texture_pack_folder().display()
        );
    }
    mesh::set_opaque_tiles(atlas.opaque_tiles());
    mesh::set_item_grass_tint(&atlas.colors);
    println!(
        "Textures: {} ({}x{})",
        atlas.source,
        atlas.pixels.width(),
        atlas.pixels.height()
    );
    let mut appearances =
        player_appearance::Appearances::new(&atlas.skins[assets::Skin::Player as usize])?;
    appearances.set_osm_disabled(saved.disable_osm_cosmetics);
    let emote_layout = emote_wheel::Layout::from_saved(&saved.emote_wheel);
    let mut remote = options
        .server
        .as_deref()
        .filter(|_| !main_menu)
        .map(|server| network::Session::join(server, &options.username))
        .transpose()?;
    let (mut offline, preview_entities) = if options.entity_preview {
        let (terrain, entities) = entity_mesh::preview();
        (Some(terrain), Some(entities))
    } else if main_menu {
        (Some(Terrain::empty()), None)
    } else if remote.is_none() {
        println!(
            "Generating Beta terrain: seed {}, center ({}, {}), radius {}...",
            options.seed, options.chunk_x, options.chunk_z, options.radius
        );
        (
            Some(Terrain::generate(
                options.seed,
                (options.chunk_x, options.chunk_z),
                options.radius,
            )),
            None,
        )
    } else {
        (None, None)
    };
    if let Some(terrain) = remote.as_mut().map(|s| &mut s.terrain).or(offline.as_mut()) {
        terrain.lighting.colors = Arc::new(atlas.colors.clone());
        terrain.lighting.smooth = smooth;
    }
    if let Some(session) = &mut remote {
        session.terrain.lighting.sky_subtracted = lighting::sky_subtracted(
            session.visual_time(),
            session.dimension,
            session.visual_rain_strength(),
            session.visual_thunder_strength(),
        );
    } else if let Some(terrain) = &mut offline {
        terrain.lighting.sky_subtracted = lighting::sky_subtracted(options.time, 0, 0., 0.);
    }
    let terrain = remote
        .as_ref()
        .map(|session| &session.terrain)
        .or(offline.as_ref())
        .unwrap();
    // Interactive servers start streaming as soon as the window opens. Static
    // previews and snapshots keep their synchronous, complete-mesh path.
    let mesh = if remote.is_some() && options.snapshot.is_none() {
        Mesh::default()
    } else {
        Mesh::build(terrain)
    };
    if remote.is_some() && options.snapshot.is_none() {
        println!(
            "{} chunks received in {:.2}s; meshing continues in the background.",
            terrain.chunks.len(),
            started.elapsed().as_secs_f32()
        );
    } else {
        println!(
            "{} chunks, {} visible faces, {} triangles; ready in {:.2}s.",
            terrain.chunks.len(),
            mesh.indices.len() / 6,
            mesh.indices.len() / 3,
            started.elapsed().as_secs_f32()
        );
    }
    let chunk_count = terrain.chunks.len();
    let mut camera = Camera::new(terrain);
    if let Some(pose) = remote.as_ref().and_then(|s| s.spawn) {
        camera.set_remote(pose);
    }
    if options.entity_preview {
        camera.look_at(glam::Vec3::new(21., 13., 24.), glam::Vec3::new(8., 1.5, 7.));
    }
    let player_feet = remote
        .as_ref()
        .and_then(|session| session.spawn)
        .map_or(terrain.target.as_dvec3(), |pose| pose.feet);
    #[cfg(not(target_arch = "wasm32"))]
    if let Some(path) = &options.snapshot {
        let mut renderer = pollster::block_on(Renderer::new_with_backend(
            None,
            &mesh,
            &atlas,
            (options.width, options.height),
            options.effective_graphics_backend(&saved),
            saved.prefer_integrated_gpu,
        ))?;
        renderer.set_clouds(saved.clouds);
        renderer.set_render_scale(saved.render_scale);
        renderer.set_environment(
            terrain,
            remote.as_ref().map_or(options.time, |s| s.visual_time()),
            remote.as_ref().map_or(0., |s| s.visual_rain_strength()),
            camera.position,
        );
        if let Some(entities) = remote
            .as_ref()
            .map(|session| &session.entities)
            .or(preview_entities.as_ref())
        {
            let origin = camera.precise_position();
            if remote.is_some() {
                appearances.sync(
                    entities,
                    Some(options.username.as_str()),
                    std::iter::empty(),
                    &mut renderer,
                );
            }
            let entities_mesh = entity_mesh::build_world_appearance(
                entities,
                Instant::now(),
                0.,
                Some(terrain),
                origin,
                camera.forward(),
                Some(&appearances),
            );
            let (ghost, labels) = nameplates::build(
                entities,
                Instant::now(),
                origin,
                camera.forward(),
                &atlas.ui.glyph_widths,
                false,
            );
            renderer.replace_labels(&ghost, &labels);
            renderer.update_sign_text(terrain, &camera, &atlas.ui.glyph_widths);
            renderer.replace_relative_entities(&entities_mesh, origin);
            // The textures that mesh drew from layers of their own: the pets'.
            for (layer, pixels) in emote::model::layers::take_uploads() {
                renderer.upload_player_texture(layer, &pixels);
            }
            if saved.entity_shadows {
                renderer.replace_shadows(&entity_shadows::build(
                    entities,
                    terrain,
                    Instant::now(),
                    origin,
                    origin,
                ));
            }
            println!("Rendered {} tracked entities.", entities.tracked.len());
        }
        if !options.entity_preview {
            let empty = inventory::Inventory::default();
            let inventory = remote.as_ref().map_or(&empty, |session| &session.inventory);
            let health = remote.as_ref().map_or(20, |session| session.health);
            let mut hand = first_person::FirstPerson::default();
            for _ in 0..8 {
                hand.advance(0.05, camera.position, false, inventory.held());
            }
            renderer.update_overlay(
                &hud::Hud::new(health),
                inventory,
                &hand,
                &atlas.ui.glyph_widths,
                None,
                true,
            );
        }
        return renderer.snapshot(&camera, path);
    }
    let mut chunk_stream = remote
        .as_ref()
        .map(|_| chunk_stream::ChunkStream::configured(saved.mesh_threads))
        .transpose()?;
    if let Some(session) = &mut remote {
        if let Some(pose) = session.correction.take() {
            camera.set_remote(pose);
        }
        session.dirty.clear();
        for &key in session.terrain.chunks.keys() {
            chunk_stream
                .as_mut()
                .unwrap()
                .invalidate(&session.terrain, key);
        }
    }
    println!(
        "WASD: move; Space: jump; Shift: sneak; 1-9/wheel: hotbar; Q: drop; E: inventory; T or /: chat; Esc: pause; F2: screenshot; R: flight where the server permits it; Tab+wheel: flight speed."
    );
    let title = if let Some(server) = options.server.as_ref().filter(|_| !main_menu) {
        format!("Oxide | Beta server {server} | {chunk_count} chunks")
    } else {
        format!(
            "Oxide | Beta 1.7.3 | Seed {} | {chunk_count} chunks",
            options.seed
        )
    };
    let health = remote.as_ref().map_or(20, |session| session.health);
    let hand = first_person::FirstPerson::default();
    let audio_installation = assets::configured_path(options.assets.as_deref());
    let effects = effects::Effects::new(
        options.sounds.as_deref(),
        audio_installation.as_deref(),
        !options.mute,
    );
    let frame_log = options
        .frame_log
        .as_deref()
        .map(frame_metrics::FrameLog::create)
        .transpose()
        .context("Opening frame timing log")?;
    let rehearsal = (options.rehearse.as_deref())
        .map(benchmark::rehearsal::Rehearsal::read)
        .transpose()?;
    let mut statistics = match &benchmark {
        Some(b) => statistics::Statistics::from_path(&b.root().join("stats.json")),
        None => statistics::Statistics::load(&options.username),
    };
    // Who plays is not known yet while the name is asked for; it is counted then.
    if !ask_username {
        statistics.add(1000, 1);
    }
    let flight = flight::Flight::default();
    let mut auto_login = auto_login::AutoLogin::new(settings::root().join("login-passwords.json"));
    if remote.as_ref().is_some_and(|s| !s.is_local())
        && let Some(address) = &options.server
    {
        auto_login.begin(address, &options.username)?;
    }
    let event_loop = EventLoop::<()>::with_user_event().build()?;
    // mod_HowManyItems: Config.init.
    let item_config = item_browser::Config::load(&item_browser::Config::path());
    let spc = commands::Spc::new(commands::Spc::folder());
    // Lua mods. The previews run without them, and so does the benchmark unless it is given one.
    #[cfg(not(target_arch = "wasm32"))]
    let mods = mod_lane::Lane::new(
        if benchmark.is_some() && options.mod_dev.is_none()
            || options.entity_preview
            || options.no_mods
        {
            mod_host::ModHost::inactive()
        } else {
            mod_host::ModHost::new(
                settings::root().join("mods"),
                options.mod_dev.clone(),
                app::mods::taken_keys(&saved),
            )
        },
    );
    let mut app = App {
        #[cfg(not(target_arch = "wasm32"))]
        mods,
        #[cfg(not(target_arch = "wasm32"))]
        mod_draw: Default::default(),
        #[cfg(not(target_arch = "wasm32"))]
        party: Default::default(),
        far_land: Default::default(),
        items: item_browser::ItemBrowser::new(&item_config),
        spc,
        wake: event_loop.create_proxy(),
        local_server: None,
        saving: None,
        save_return: gui::Screen::Main,
        restart_world: None,
        worlds: Vec::new(),
        world_import: None,
        last_pack_scan: Instant::now(),
        base_atlas,
        statistics,
        last_stat_save: Instant::now(),
        last_entity_attack: None,
        show_performance: options.fps,
        frame_meter: frame_metrics::FrameMeter::default(),
        frame_log,
        update_cpu_ms: 0.,
        gui: {
            let mut gui = gui::Gui::new(main_menu);
            gui.startup_graphics_backend = saved.graphics_backend;
            gui.startup_integrated_gpu = saved.prefer_integrated_gpu;
            gui.active_mesh_threads = chunk_stream.as_ref().map(|_| saved.mesh_threads);
            gui.options = saved;
            gui.ask_username = ask_username;
            if atlas.missing_textures {
                gui.screen = gui::Screen::MissingTextures;
                gui.textures_problem = texture_problem;
            } else if main_menu {
                gui.open_title();
            }
            gui.graphics_backend_override = options.graphics_backend;
            gui.items = item_config;
            let wake = event_loop.create_proxy();
            gui.servers.set_wake(move || {
                let _ = wake.send_event(());
            });
            gui
        },
        connecting: None,
        options,
        atlas,
        mesh,
        offline,
        preview_entities,
        offline_inventory: inventory::Inventory::default(),
        hud: hud::Hud::new(health),
        hand,
        effects,
        #[cfg(not(target_arch = "wasm32"))]
        voice: Default::default(),
        ambient: ambient_particles::Ambient::default(),
        appearances,
        local_entities: entities::Entities::default(),
        pet: Default::default(),
        other_pets: Default::default(),
        #[cfg(not(target_arch = "wasm32"))]
        presence: discord::Presence::new(),
        #[cfg(not(target_arch = "wasm32"))]
        presence_checked: Instant::now(),
        #[cfg(not(target_arch = "wasm32"))]
        presence_since: (String::new(), 0),
        playing_world: String::new(),
        playing_level: None,
        playing_lod: None,
        new_world_creative: false,
        creative: Default::default(),
        language_job: None,
        #[cfg(not(target_arch = "wasm32"))]
        catalog: Default::default(),
        creative_job: None,
        perspective: camera::Perspective::FirstPerson,
        orbit: None,
        // The wheel reads the folder and gives its clips their slots each time it opens.
        emotes: emote::Library::built_in(),
        emote_layout,
        emote_wheel: Default::default(),
        emote_view: None,
        emote_anchor: glam::DVec3::ZERO,
        emote_shared: false,
        emote_next: None,
        emote_sneak: None,
        emote_particles_at: Instant::now(),
        emote_editor: None,
        emote_editor_view: camera::Perspective::FirstPerson,
        zoom_mouse: Default::default(),
        feedback: Vec::new(),
        cursor: [0.; 2],
        interaction: interactions::Controller::default(),
        target: None,
        using_item: false,
        last_interaction: Instant::now(),
        hud_visible: true,
        wheel: 0.,
        attacking: false,
        player: player::Player::new(player_feet),
        flight,
        auto_login,
        last_physics: Instant::now(),
        rider_turn: entity_pose::RiderTurn::default(),
        animation_start: Instant::now(),
        remote,
        chunk_stream,
        camera,
        title,
        window: None,
        renderer: None,
        #[cfg(target_arch = "wasm32")]
        opening_renderer: Default::default(),
        #[cfg(target_arch = "wasm32")]
        touch: Default::default(),
        pad: Default::default(),
        keys: HashSet::new(),
        shift: false,
        clipboard: Default::default(),
        captured: false,
        occluded: false,
        surface_sized: true,
        window_size: (0, 0),
        last_frame: Instant::now(),
        redraw_requested: None,
        error: None,
        rehearsal,
        rehearsed: Instant::now(),
        benchmark_root: benchmark.as_ref().map(|b| b.root().to_owned()),
        benchmark,
        benchmark_valid: None,
    };
    if let Some(address) = app.options.server.clone() {
        app.read_old_minimap(&format!("server:{address}"));
    }
    event_loop.set_control_flow(ControlFlow::Wait);
    // The browser's own event loop drives the page; this returns at once.
    #[cfg(target_arch = "wasm32")]
    {
        use winit::platform::web::EventLoopExtWebSys;
        // The page's server field, ready in Direct Connect for a phone without a keyboard.
        if !launch.server.is_empty() {
            app.gui.address = launch.server;
        }
        event_loop.spawn_app(app);
        return Ok(());
    }
    #[cfg_attr(target_arch = "wasm32", allow(unreachable_code))]
    app.start_language();
    // The Creative inventory's textures, if an earlier run fetched them.
    creative_inventory::load_textures();
    creative_inventory::load_classic_texture();
    let ran = event_loop.run_app(&mut app);
    if let Some(renderer) = &mut app.renderer {
        renderer.cancel_startup();
    }
    // A run the event loop left early (an error, a failed renderer) is still recorded.
    app.write_benchmark();
    let (error, root, valid) = (
        app.error.take(),
        app.benchmark_root.take(),
        app.benchmark_valid,
    );
    // The world's save threads finish as the app drops, before its folder is removed.
    drop(app);
    if let Some(root) = root
        && let Err(e) = std::fs::remove_dir_all(&root)
    {
        eprintln!("Removing benchmark world {}: {e}", root.display());
    }
    ran?;
    if let Some(error) = error {
        return Err(error);
    }
    if valid == Some(false) {
        // The record is written; the exit status tells scripts it is not a valid result.
        std::process::exit(2);
    }
    Ok(())
}

struct Connecting {
    result:
        std::sync::mpsc::Receiver<Result<(network::Session, Option<singleplayer::LocalServer>)>>,
    cancel: Arc<std::sync::atomic::AtomicBool>,
    stage: Arc<std::sync::atomic::AtomicU8>,
    /// The web build joins on the game thread, a step each frame, until this deadline.
    #[cfg(target_arch = "wasm32")]
    joining: Option<(network::Session, Instant)>,
}
impl Drop for Connecting {
    fn drop(&mut self) {
        self.cancel
            .store(true, std::sync::atomic::Ordering::Relaxed);
    }
}
struct App {
    /// The Lua mods (`app::mods`).
    #[cfg(not(target_arch = "wasm32"))]
    mods: mod_lane::Lane,
    /// What the mods draw, their maps being drawn, and whether a mod's screen is shown.
    #[cfg(not(target_arch = "wasm32"))]
    mod_draw: app::mods::Drawing,
    /// The worlds of friends, and this player's own open to them (`app::friends`).
    #[cfg(not(target_arch = "wasm32"))]
    party: app::friends::Party,
    far_land: app::far_land::FarLand,
    wake: EventLoopProxy<()>,
    local_server: Option<singleplayer::LocalServer>,
    saving: Option<std::sync::mpsc::Receiver<Result<()>>>,
    save_return: gui::Screen,
    restart_world: Option<singleplayer::World>,
    worlds: Vec<singleplayer::World>,
    world_import: Option<std::sync::mpsc::Receiver<Result<Option<singleplayer::World>>>>,
    last_pack_scan: Instant,
    base_atlas: Atlas,
    statistics: statistics::Statistics,
    last_stat_save: Instant,
    last_entity_attack: Option<(i32, Instant)>,
    show_performance: bool,
    frame_meter: frame_metrics::FrameMeter,
    frame_log: Option<frame_metrics::FrameLog>,
    update_cpu_ms: f64,
    gui: gui::Gui,
    /// HowManyItems' overlay and recipe viewer; its config is the GUI's.
    items: item_browser::ItemBrowser,
    /// SinglePlayerCommands.
    spc: commands::Spc,
    connecting: Option<Connecting>,
    options: Options,
    atlas: Atlas,
    mesh: Mesh,
    offline: Option<Terrain>,
    preview_entities: Option<entities::Entities>,
    offline_inventory: inventory::Inventory,
    hud: hud::Hud,
    hand: first_person::FirstPerson,
    hud_visible: bool,
    wheel: f64,
    effects: effects::Effects,
    /// Voice chat on a Hydra server (`app::voice_chat`).
    #[cfg(not(target_arch = "wasm32"))]
    voice: voice::VoiceChat,
    ambient: ambient_particles::Ambient,
    appearances: player_appearance::Appearances,
    local_entities: entities::Entities,
    /// The animal that follows the player. On a server it is there only for a player with
    /// `oxide.pets`, and a Hydra server has the other players' clients draw it too.
    pet: pet::Companion,
    /// The other players' pets, which a Hydra server tells of.
    other_pets: pet::Others,
    /// What Discord shows of the game (`app::presence`).
    #[cfg(not(target_arch = "wasm32"))]
    presence: discord::Presence,
    #[cfg(not(target_arch = "wasm32"))]
    presence_checked: Instant,
    /// The first line of the activity shown and when it began, in seconds since 1970.
    #[cfg(not(target_arch = "wasm32"))]
    presence_since: (String, u64),
    /// The name of the singleplayer world being played.
    playing_world: String,
    /// The singleplayer world's level folder, and where its far land is kept for a mod.
    playing_level: Option<PathBuf>,
    playing_lod: Option<PathBuf>,
    /// The world about to open was just created in Creative mode.
    new_world_creative: bool,
    /// The Creative inventory, which a Creative world opens in place of the player's own.
    creative: creative_inventory::Creative,
    /// A language being fetched (`app::languages`).
    language_job: Option<std::sync::mpsc::Receiver<Result<()>>>,
    /// The Get Mods screen's list of the repository's mods, and its downloads (`app::mods`).
    #[cfg(not(target_arch = "wasm32"))]
    catalog: app::mods::CatalogJobs,
    /// The Creative inventory's textures being fetched (`app::creative`).
    creative_job: Option<std::sync::mpsc::Receiver<Result<()>>>,
    perspective: camera::Perspective,
    /// Where the 360 camera looks, while it is on in place of `perspective`.
    orbit: Option<camera::Orbit>,
    /// The emotes the wheel offers.
    emotes: emote::Library,
    /// Which emote sits in which of the wheel's slots.
    emote_layout: emote_wheel::Layout,
    emote_wheel: emote_wheel::Wheel,
    /// The view to return to when the emote that turned the camera ends.
    emote_view: Option<camera::Perspective>,
    /// Where the player stood when the emote began.
    emote_anchor: glam::DVec3,
    /// The emote playing was sent to the Hydra channel, so its end is owed there too.
    emote_shared: bool,
    /// The emote to play once the held one being let go has played back to its start.
    emote_next: Option<Arc<emote::Clip>>,
    /// When the player began to sneak, while they do (`emote::sneak_tapped`).
    emote_sneak: Option<Instant>,
    /// When the emotes' particles were last given off.
    emote_particles_at: Instant,
    /// The emote editor, while it is open (`app::editing`).
    emote_editor: Option<emote_editor::Editor>,
    /// The view to return to when the editor closes.
    emote_editor_view: camera::Perspective,
    zoom_mouse: camera::MouseSmoothing,
    feedback: Vec<(targeting::BlockHit, u8, Instant)>,
    cursor: [f32; 2],
    interaction: interactions::Controller,
    target: Option<targeting::Target>,
    using_item: bool,
    last_interaction: Instant,
    attacking: bool,
    player: player::Player,
    flight: flight::Flight,
    auto_login: auto_login::AutoLogin,
    last_physics: Instant,
    rider_turn: entity_pose::RiderTurn,
    animation_start: Instant,
    remote: Option<network::Session>,
    chunk_stream: Option<chunk_stream::ChunkStream>,
    camera: Camera,
    title: String,
    window: Option<Arc<Window>>,
    renderer: Option<Renderer>,
    /// The browser opens the GPU asynchronously; the renderer arrives here.
    #[cfg(target_arch = "wasm32")]
    opening_renderer: std::rc::Rc<std::cell::RefCell<Option<Result<Renderer>>>>,
    /// Touch play in the browser.
    #[cfg(target_arch = "wasm32")]
    touch: app::touch::Controls,
    pad: app::gamepad::Pad,
    keys: HashSet<KeyCode>,
    /// The system says that Shift is held (`App::shift_held`).
    shift: bool,
    clipboard: clipboard::Clipboard,
    captured: bool,
    occluded: bool,
    surface_sized: bool,
    /// The window's inner size in physical pixels, as its creation and last `Resized` gave it
    /// (`App::window_size`).
    window_size: (u32, u32),
    last_frame: Instant,
    /// When the frame now due was asked of the window, until its `RedrawRequested` comes.
    redraw_requested: Option<Instant>,
    error: Option<anyhow::Error>,
    benchmark: Option<benchmark::Benchmark>,
    /// The script the game is played from (`--rehearse`), and when it was last looked at.
    rehearsal: Option<benchmark::rehearsal::Rehearsal>,
    rehearsed: Instant,
    benchmark_root: Option<PathBuf>,
    benchmark_valid: Option<bool>,
}

/// Runs a one-off job in the background: on its own thread natively. The browser build has no
/// threads, so the game thread runs it as soon as the current screen has been drawn.
#[cfg(not(target_arch = "wasm32"))]
fn spawn_job(job: impl FnOnce() + Send + 'static) {
    std::thread::spawn(job);
}
#[cfg(target_arch = "wasm32")]
fn spawn_job(job: impl FnOnce() + 'static) {
    web::defer(job);
}

fn frame_deadline(
    drawable: bool,
    limit: u16,
    last_frame: Instant,
    now: Instant,
) -> Option<Instant> {
    drawable.then(|| {
        if limit == 0 {
            now
        } else {
            last_frame + Duration::from_secs_f64(1. / f64::from(limit))
        }
    })
}

/// How long a requested redraw may stay unanswered before it is asked for again.
const REDRAW_PATIENCE: Duration = Duration::from_millis(250);

/// What the event loop does about the frame due at `frame_due`: whether to ask the window
/// for a redraw now, and when to wake for it. A redraw already asked for is waited for, not
/// asked for again: the window system delivers it when it is ready for a frame (Wayland
/// holds it back until the compositor has shown the last one), and asking again in a loop
/// only keeps the main thread busy until then.
fn redraw_step(frame_due: Instant, requested: Option<Instant>, now: Instant) -> (bool, Instant) {
    match requested {
        Some(at) if now < at + REDRAW_PATIENCE => (false, at + REDRAW_PATIENCE),
        _ if now >= frame_due => (true, now + REDRAW_PATIENCE),
        _ => (false, frame_due),
    }
}

#[cfg(test)]
mod tests;
