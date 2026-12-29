use std::{
    collections::BTreeMap,
    path::Path,
    sync::{Arc, mpsc},
    time::Duration,
};

use anyhow::{Context, Result, bail};
use bytemuck::{Pod, Zeroable};
use wgpu::util::DeviceExt;
use winit::window::Window;

use crate::{
    assets::Atlas,
    camera::Camera,
    mesh::{Mesh, PreparedChunk, Vertex},
    render_scene::{
        Bounds, CullStats, Frustum, SectionOctree, SectionPos, SectionWalk, View, Visibility,
        WaterBatch, WaterSource,
    },
    settings::GraphicsBackend,
    terrain::ChunkPos,
};

mod arrivals;
mod atmosphere;
mod chunk_pages;
mod chunks;
mod cloud_volume;
mod dynamic;
mod frame;
#[cfg(not(target_arch = "wasm32"))]
mod glow;
#[cfg(not(target_arch = "wasm32"))]
mod hidden;
#[cfg(not(target_arch = "wasm32"))]
mod lod;
#[cfg(not(target_arch = "wasm32"))]
mod mod_draw;
mod scene_scale;
mod setup;
mod stereo;
mod vulkan_startup;
use chunk_pages::ChunkPages;
#[cfg(not(target_arch = "wasm32"))]
pub use glow::GlowLook;
use scene_scale::ScaledScene;
use vulkan_startup::VulkanStartup;

fn backend_order(windows: bool, allowed: wgpu::Backends) -> Vec<wgpu::Backends> {
    // The browser build has WebGPU alone.
    if cfg!(target_arch = "wasm32") {
        return [wgpu::Backends::BROWSER_WEBGPU]
            .into_iter()
            .filter(|b| allowed.contains(*b))
            .collect();
    }
    let order = if windows {
        [
            wgpu::Backends::DX12,
            wgpu::Backends::VULKAN,
            wgpu::Backends::METAL,
            wgpu::Backends::GL,
        ]
    } else {
        [
            wgpu::Backends::VULKAN,
            wgpu::Backends::METAL,
            wgpu::Backends::DX12,
            wgpu::Backends::GL,
        ]
    };
    order.into_iter().filter(|b| allowed.contains(*b)).collect()
}

// A failed device request does not make other adapters/backends unusable. Use a
// fresh instance per backend so a lost Vulkan device cannot poison the DX12 retry.
async fn open_gpu(
    window: Option<&Arc<Window>>,
    selection: GraphicsBackend,
    prefer_integrated: bool,
    mut startup: Option<&mut VulkanStartup>,
) -> Result<(
    wgpu::Instance,
    Option<wgpu::Surface<'static>>,
    wgpu::Adapter,
    wgpu::Device,
    wgpu::Queue,
)> {
    let environment = wgpu::Backends::from_env();
    let enabled = wgpu::Instance::enabled_backend_features();
    let recovery = startup.as_ref().is_some_and(|state| state.should_recover());
    let allowed = startup_backends(selection, environment, enabled, recovery);
    if allowed != selected_backends(selection, environment, enabled) {
        eprintln!(
            "Skipping Vulkan after an interrupted startup. Use --graphics-backend vulkan to retry."
        );
    }
    if allowed.is_empty() {
        bail!(
            "Graphics backend '{}' is unavailable on this platform/build or excluded by WGPU_BACKEND. Use --graphics-backend auto and unset WGPU_BACKEND to restore automatic selection.",
            selection.key()
        );
    }
    let mut failures = Vec::new();
    for backend in backend_order(cfg!(target_os = "windows"), allowed) {
        if let Some(state) = startup.as_deref_mut() {
            if backend == wgpu::Backends::VULKAN {
                state.begin();
            } else {
                state.cancel();
            }
        }
        let mut descriptor = wgpu::InstanceDescriptor::new_without_display_handle();
        // Every indirect draw's arguments are made here or by a shader of the game's own from
        // what it holds. Checking them again costs a pass on the card for each pass of theirs.
        (descriptor.flags).remove(wgpu::InstanceFlags::VALIDATION_INDIRECT_CALL);
        let mut descriptor = descriptor.with_env();
        if backend == wgpu::Backends::GL
            && let Some(window) = window
        {
            descriptor = descriptor.with_display_handle(Box::new(window.clone()));
        }
        descriptor.backends = backend;
        let instance = wgpu::Instance::new(descriptor);
        let surface = match window
            .map(|w| instance.create_surface(w.clone()))
            .transpose()
        {
            Ok(surface) => surface,
            Err(error) => {
                failures.push(format!("{backend:?} surface: {error}"));
                continue;
            }
        };
        let mut adapters = instance.enumerate_adapters(backend).await;
        adapters.sort_by_key(|adapter| match adapter.get_info().device_type {
            wgpu::DeviceType::DiscreteGpu => u8::from(prefer_integrated),
            wgpu::DeviceType::IntegratedGpu => u8::from(!prefer_integrated),
            wgpu::DeviceType::VirtualGpu => 2,
            wgpu::DeviceType::Other => 3,
            wgpu::DeviceType::Cpu => 4,
        });
        let mut compatible = false;
        let mut cannot_present = Vec::new();
        for adapter in adapters {
            let info = adapter.get_info();
            if surface
                .as_ref()
                .is_some_and(|s| !adapter.is_surface_supported(s))
            {
                cannot_present.push(format!("{} ({})", info.name, info.driver));
                continue;
            }
            compatible = true;
            println!(
                "Trying GPU: {} ({:?}); driver {} {}",
                info.name, info.backend, info.driver, info.driver_info
            );
            // The window, depth and scaled-scene textures follow the drawable,
            // which passes 4096 pixels on Retina displays such as a 5K monitor.
            let limits = wgpu::Limits {
                max_texture_dimension_2d: adapter.limits().max_texture_dimension_2d.max(4096),
                // All water shares one vertex buffer; flooded terrain (the Far Lands at Far)
                // needs more than the default 256 MB when the adapter allows it.
                max_buffer_size: adapter
                    .limits()
                    .max_buffer_size
                    .clamp(wgpu::Limits::downlevel_defaults().max_buffer_size, 1 << 30),
                // The far land's faces are in one buffer that the shaders read (`lod`).
                max_storage_buffer_binding_size: adapter
                    .limits()
                    .max_storage_buffer_binding_size
                    .clamp(
                        wgpu::Limits::downlevel_defaults().max_storage_buffer_binding_size,
                        1 << 30,
                    ),
                max_storage_buffers_per_shader_stage: adapter
                    .limits()
                    .max_storage_buffers_per_shader_stage
                    .clamp(4, 8),
                ..wgpu::Limits::downlevel_defaults()
            };
            #[cfg(debug_assertions)]
            let limits = {
                // Request enough for pack MRTs and varyings when the adapter supports them.
                let available = adapter.limits();
                wgpu::Limits {
                    max_color_attachments: available
                        .max_color_attachments
                        .clamp(limits.max_color_attachments, 8),
                    max_color_attachment_bytes_per_sample: available
                        .max_color_attachment_bytes_per_sample
                        .clamp(limits.max_color_attachment_bytes_per_sample, 64),
                    max_inter_stage_shader_variables: available
                        .max_inter_stage_shader_variables
                        .clamp(limits.max_inter_stage_shader_variables, 32),
                    ..limits
                }
            };
            #[cfg(debug_assertions)]
            let pack_features = adapter.features()
                & (wgpu::Features::FLOAT32_FILTERABLE
                    // To time a shader pack's passes on the GPU.
                    | wgpu::Features::TIMESTAMP_QUERY
                    | wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS);
            #[cfg(not(debug_assertions))]
            let pack_features = wgpu::Features::empty();
            // The GPU tests time what they draw.
            #[cfg(test)]
            let pack_features = pack_features
                | adapter.features()
                    & (wgpu::Features::TIMESTAMP_QUERY
                        | wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS
                        | wgpu::Features::PIPELINE_STATISTICS_QUERY);
            match adapter
                .request_device(&wgpu::DeviceDescriptor {
                    label: Some("Oxide GPU"),
                    // The chunks' draws are handed over many at a time (`chunk_pages::Batches`).
                    required_features: pack_features
                        | adapter.features() & wgpu::Features::INDIRECT_FIRST_INSTANCE,
                    required_limits: limits,
                    // Smaller backing allocations reduce Vulkan and DX12 stalls
                    // while streaming chunks. Other backends ignore the hint.
                    memory_hints: wgpu::MemoryHints::MemoryUsage,
                    ..Default::default()
                })
                .await
            {
                Ok((device, queue)) => {
                    println!("GPU: {} ({:?})", info.name, info.backend);
                    // Once the GPU is lost, everything made on it after is invalid and the
                    // next use of it fails with a message that names that, not the loss.
                    device.set_device_lost_callback(|reason, message| {
                        eprintln!("GPU device lost ({reason:?}): {message}");
                    });
                    return Ok((instance, surface, adapter, device, queue));
                }
                Err(error) => {
                    let failure = format!("{} ({:?}): {error}", info.name, info.backend);
                    eprintln!(
                        "GPU initialization failed, trying another adapter/backend: {failure}"
                    );
                    failures.push(failure);
                }
            }
        }
        if !compatible {
            failures.push(if cannot_present.is_empty() {
                format!("{backend:?}: no compatible GPU found")
            } else {
                format!(
                    "{backend:?}: cannot present to this window: {}",
                    cannot_present.join(", ")
                )
            });
        }
    }
    if let Some(state) = startup {
        state.cancel();
    }
    bail!(
        "Could not open a GPU device (graphics backend: {}). Attempts:\n{}\nUse --graphics-backend auto for automatic fallback; unset WGPU_BACKEND to remove environment restrictions in Auto mode.",
        selection.key(),
        failures.join("\n")
    )
}

fn startup_backends(
    selection: GraphicsBackend,
    environment: Option<wgpu::Backends>,
    enabled: wgpu::Backends,
    recovery: bool,
) -> wgpu::Backends {
    use wgpu::Backends as B;
    let allowed = selected_backends(selection, environment, enabled);
    if !recovery || !allowed.contains(B::VULKAN) {
        return allowed;
    }
    match selection {
        GraphicsBackend::Vulkan => enabled - B::VULKAN,
        GraphicsBackend::Auto if environment != Some(B::VULKAN) => allowed - B::VULKAN,
        _ => allowed,
    }
}

fn selected_backends(
    selection: GraphicsBackend,
    environment: Option<wgpu::Backends>,
    enabled: wgpu::Backends,
) -> wgpu::Backends {
    (match selection {
        GraphicsBackend::Auto => environment.unwrap_or(wgpu::Backends::all()),
        _ => selection.backends(),
    }) & enabled
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct CameraUniform {
    matrix: [[f32; 4]; 4],
    inverse_matrix: [[f32; 4]; 4],
    relative_matrix: [[f32; 4]; 4],
    position: [f32; 4],
    position_low: [f32; 4],
    viewport: [f32; 4],
    sky: [f32; 4],
    fog: [f32; 4],
    entity_offset: [f32; 4],
}

#[derive(Default)]
struct DynamicMesh {
    vertices: Option<wgpu::Buffer>,
    indices: Option<wgpu::Buffer>,
    count: u32,
    bounds: Option<Bounds>,
}
/// Opaque chunk geometry in the packed `ChunkVertex` format, stored in
/// `Renderer::chunk_pages` with its chunk origin, which is read as an instance.
#[derive(Default)]
struct ChunkMesh {
    storage: Option<chunk_pages::Allocation>,
    faces: crate::mesh::Faces,
    ways: crate::mesh::Ways,
    bounds: Option<Bounds>,
    /// Drawn only when the section walk reaches it. Test meshes installed
    /// whole are not tied to a real section.
    walked: bool,
    /// Full vertices for the debug shader-pack pipeline, in `Renderer::prism_pages`.
    #[cfg(debug_assertions)]
    full: Option<prism_pages::Allocation>,
    /// Indices of `full` before this read the terrain atlas.
    #[cfg(debug_assertions)]
    full_atlas: u32,
    /// The rest of `full`: sign boards, by the skin layer they read.
    #[cfg(debug_assertions)]
    full_sheets: Vec<(prism_entities::Sheet, std::ops::Range<u32>)>,
}
#[cfg(debug_assertions)]
impl ChunkMesh {
    /// Frees the shader pack's copy of this section.
    /// Forgets the shader pack's copy, returning its place to be released.
    fn take_full(&mut self) -> Option<prism_pages::Allocation> {
        self.full_atlas = 0;
        self.full_sheets.clear();
        self.full.take()
    }
}

/// The sky of a mod's making as a frame draws it (`modding::mod_sky`, where each field is
/// told of).
#[derive(Clone)]
pub struct ModSky {
    pub latitude: f32,
    pub sidereal: Option<f32>,
    pub stars: Option<f32>,
    pub twinkle: f32,
    pub lines: f32,
    pub line_color: [f32; 3],
    pub sun: bool,
    pub moon: bool,
    pub darkness: f32,
    pub glow: f32,
    /// The sprites' mesh, for the turn from the stars' frame to the world's.
    pub sprites: std::sync::Arc<dyn Fn(glam::Mat3) -> Mesh + Send + Sync>,
}

/// The weather of a mod's making as a frame draws it (`modding::mod_weather`).
pub struct ModWeather {
    /// Its rain, snow and rings on water, placed from the camera.
    pub rain: Mesh,
    /// How much of the ground about the camera is rained or snowed on, from 0 to 1.
    pub dim: f32,
    /// How far inside a cloud the camera is, from 0 to 1.
    pub cloud: f32,
    /// How much of its reach the fog loses in the thick of the rain, and how much of their
    /// light the sky and the fog lose, each from 0 to 1.
    pub fog: f32,
    pub darkness: f32,
    /// How much of the low sun's colour its clouds take at sunrise and sunset, from 0 to 1.
    pub glow: f32,
}

/// What drawing a section takes of its `ChunkMesh`: kept beside the octree's leaves, for every
/// section in view is asked for it each frame.
#[derive(Clone, Copy, Default)]
struct Drawn {
    storage: Option<chunk_pages::Allocation>,
    faces: crate::mesh::Faces,
    walked: bool,
}
impl ChunkMesh {
    fn drawn(&self) -> Drawn {
        Drawn {
            storage: self.storage,
            faces: self.faces,
            walked: self.walked,
        }
    }
}

/// Everything the native passes need after culling. A section upload or removal
/// invalidates the list before its allocation can be reused.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct VisibleChunk {
    /// What it is drawn by: its band, its page and its distance, or that alone.
    order: u128,
    key: SectionPos,
    /// Its leaf in the octree, if it has one.
    leaf: Option<u32>,
    storage: chunk_pages::Allocation,
    /// The ways its faces look that can be seen (`mesh::Faces::seen`).
    seen: u8,
    /// How many indices are drawn of it.
    count: u32,
}

#[derive(Clone, Copy, PartialEq)]
struct VisibilityOptions {
    distance: f32,
    frustum_culling: bool,
    linear_fog: bool,
    sky_drawn: bool,
    /// Two pictures are drawn of it, each from its own place.
    anaglyph: bool,
    in_leaves: bool,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct AtmosphereUniform {
    matrix: [[f32; 4]; 4],
    cloud: [f32; 4],
    stars: [f32; 4],
    celestial: [u32; 4],
    cloud_origin: [f32; 4],
    cloud_uv: [f32; 4],
    /// A mod's clouds: where their anchor is from the camera and how many blocks a cell
    /// is; the atlas tile a cell is drawn from, in tiles across and down, then where the
    /// low sun's glow is (x and z); and the colour the clouds toward the glow take and
    /// those across the sky from it, each with how much of it (`sky::cloud_glow`).
    volume_origin: [f32; 4],
    volume_tile: [f32; 4],
    volume_glow: [f32; 4],
    volume_blush: [f32; 4],
    /// A mod's sky: from the stars' frame to the world's; how bright its stars are, how
    /// much they twinkle, the seconds that time it and how strong its lines are; and the
    /// lines' colour with the turn of the sunrise glow.
    sky_rotation: [[f32; 4]; 4],
    sky: [f32; 4],
    sky_line: [f32; 4],
}

struct SignTextGpu {
    mesh: DynamicMesh,
    origin: glam::DVec3,
    revision: u64,
}

#[derive(Default, Clone, Copy)]
pub struct FrameStats {
    pub water_prepare_ms: f64,
    pub water_index_bytes: usize,
    pub texture_animation_ms: f64,
    pub ui_ms: f64,
    pub ui_upload_bytes: usize,
    pub minimap_ms: f64,
    pub atmosphere_ms: f64,
    pub cloud_mesh_upload_bytes: usize,
    pub surface_acquire_ms: f64,
    pub scene_encode_ms: f64,
    pub queue_submit_ms: f64,
    pub visible_chunks: usize,
    pub total_chunks: usize,
    /// Octree culling work for the visible-chunk list.
    pub culling: CullStats,
    pub sign_text_ms: f64,
    pub sign_text_upload_bytes: usize,
    pub sign_text_batches: usize,
    pub entity_mesh_ms: f64,
    pub entities: usize,
    pub visible_entities: usize,
    pub entity_mesh_bytes: usize,
    pub chunk_payload_bytes: usize,
    pub stream: crate::chunk_stream::StreamStats,
    /// Chunk invalidation, completed-mesh uploads and worker dispatch in the last update.
    pub chunk_ms: f64,
    pub chunk_uploads: usize,
    pub particles_ms: f64,
    /// Frustum culling and the visible-chunk list.
    pub visibility_ms: f64,
    /// Command encoding and queue submission.
    pub encode_ms: f64,
    pub present_ms: f64,
    pub terrain_draws: usize,
    pub terrain_triangles: usize,
    /// The land past the full-detail chunks: its triangles, its runs of them, and the time
    /// its tiles took to bring up to date.
    pub far_land_triangles: usize,
    pub far_land_draws: usize,
    pub far_land_ms: f64,
    pub water_triangles: usize,
    pub scaled_scene_size: Option<(u32, u32)>,
    pub local: crate::frame_metrics::LocalTiming,
}

const WORLD_VERTEX_ATTRIBUTES: [wgpu::VertexAttribute; 7] = wgpu::vertex_attr_array![
            0=>Float32x3,1=>Float32x2,2=>Float32x3,3=>Float32,4=>Float32,5=>Uint32,6=>Float32x3];
const CHUNK_VERTEX_ATTRIBUTES: [wgpu::VertexAttribute; 5] =
    wgpu::vertex_attr_array![0=>Float32x3,1=>Float32x2,2=>Unorm8x4,3=>Float32,5=>Uint32];
const CHUNK_ORIGIN_ATTRIBUTES: [wgpu::VertexAttribute; 1] = wgpu::vertex_attr_array![6=>Float32x4];

pub struct Renderer {
    #[cfg(debug_assertions)]
    prism_final: Option<crate::prism_postprocess::FinalPass>,
    #[cfg(debug_assertions)]
    debug_pipeline: Option<crate::debug_shaders::Pipeline>,
    #[cfg(debug_assertions)]
    prism_terrain: Option<prism_terrain::Pipeline>,
    #[cfg(debug_assertions)]
    prism_environment: prism_terrain::Environment,
    /// Sections uploaded while this is set also keep a full-vertex mesh for a
    /// shader pack's terrain programs. Set while a terrain pack is installed;
    /// the app remeshes every section when one is (it turns greedy meshing
    /// off), so each gets its mesh then.
    #[cfg(debug_assertions)]
    prism_chunk_meshes: bool,
    /// Where those full-vertex meshes live.
    #[cfg(debug_assertions)]
    prism_pages: prism_pages::PrismPages,
    /// Fixtures install their chunks once, before the pack, and switch packs
    /// under them, so they keep the meshes whatever is installed.
    #[cfg(debug_assertions)]
    prism_keep_chunk_meshes: bool,
    #[cfg(debug_assertions)]
    debug_dimension: i8,
    startup: Option<VulkanStartup>,
    /// What the chunks' opaque faces and their alpha-tested ones ask of the card, counted.
    #[cfg(test)]
    counting: Option<wgpu::QuerySet>,
    pub render_distance: f32,
    pub frustum_culling: bool,
    pub animations: bool,
    pub anaglyph: bool,
    stereo_uniforms: [wgpu::Buffer; 2],
    stereo_bindings: [wgpu::BindGroup; 2],
    stereo: Option<StereoComposite>,
    sky_color: [f32; 4],
    fog_color: [f32; 4],
    /// Thunder strength and the render distance setting, for the sky and fog.
    storm: (f32, u8),
    /// The weather a mod has put in the game's place, as this frame draws it.
    mod_weather: Option<ModWeather>,
    /// How far the fog reaches beside the render distance: less in a mod's rain and cloud.
    weather_fog: f32,
    /// Where a mod has the fog over the land begin and be whole, as shares of the far
    /// plane (`oxide.fog.set`); EntityRenderer.setupFog's own are 0.25 and 1.
    mod_fog: Option<(f32, f32)>,
    /// The Nether, where setupFog starts the fog at the eye and no sky is drawn.
    nether: bool,
    /// EntityRenderer.fogColor1, easing toward the light at the eye, and when it last moved.
    fog_light: (f32, web_time::Instant),
    hand_brightness: f32,
    hand_view: glam::Mat4,
    instance: wgpu::Instance,
    window: Option<Arc<Window>>,
    surface: Option<wgpu::Surface<'static>>,
    config: Option<wgpu::SurfaceConfiguration>,
    /// The surface's supported present modes, to report which one an Auto mode resolves to.
    present_modes: Vec<wgpu::PresentMode>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    format: wgpu::TextureFormat,
    effects_pipeline: wgpu::RenderPipeline,
    effects: DynamicMesh,
    particles_pipeline: wgpu::RenderPipeline,
    particles: DynamicMesh,
    shadow_pipeline: wgpu::RenderPipeline,
    breaking_pipeline: wgpu::RenderPipeline,
    #[cfg(debug_assertions)]
    prism_breaking_pipeline: wgpu::RenderPipeline,
    breaking_count: u32,
    effect_indices: Vec<u32>,
    /// The block outline and the fishing line as segments, for a shader
    /// pack's line program.
    #[cfg(debug_assertions)]
    prism_lines: Vec<prism_terrain::Line>,
    label_indices: Vec<u32>,
    shadows: DynamicMesh,
    /// Meshes the pack's shadow pass draws although the camera pass does not:
    /// the player's own body in first person.
    #[cfg(debug_assertions)]
    prism_shadow_only: DynamicMesh,
    /// The entity mesh's triangles sorted by texture for a pack's entity
    /// program, and where each group lies in `prism_entity_indices`.
    #[cfg(debug_assertions)]
    prism_entity_batches: Option<prism_entities::Batches>,
    #[cfg(debug_assertions)]
    prism_entity_indices: Option<wgpu::Buffer>,
    /// The same for the first-person mesh and a pack's hand program.
    #[cfg(debug_assertions)]
    prism_hand_batches: Option<prism_entities::Batches>,
    #[cfg(debug_assertions)]
    prism_hand_indices: Option<wgpu::Buffer>,
    /// The same for the particle mesh and a pack's particle program.
    #[cfg(debug_assertions)]
    prism_particle_batches: Option<prism_entities::Batches>,
    /// Skin layers that chunk geometry reads in place of the atlas. A shader
    /// pack's terrain and shadow programs are bound once more for each.
    #[cfg(debug_assertions)]
    prism_block_sheets: std::collections::BTreeSet<prism_entities::Sheet>,
    #[cfg(debug_assertions)]
    prism_particle_indices: Option<wgpu::Buffer>,
    /// The precipitation mesh's rain and snow ranges in
    /// `prism_weather_indices`, for a pack's weather program.
    #[cfg(debug_assertions)]
    prism_weather: Option<[std::ops::Range<u32>; 2]>,
    /// Name tags for a pack's entity program, and where in the mesh's
    /// indices lie the backgrounds and the glyphs seen through walls, then a
    /// sneaking player's background, then the plain glyphs.
    #[cfg(debug_assertions)]
    prism_labels: Option<[std::ops::Range<u32>; 4]>,
    #[cfg(debug_assertions)]
    prism_label_mesh: DynamicMesh,
    /// Lightning bolts for a pack's lightning program. `lightning_mesh` then
    /// holds only what is left: a charged creeper's glow.
    #[cfg(debug_assertions)]
    prism_lightning_mesh: DynamicMesh,
    #[cfg(debug_assertions)]
    prism_weather_indices: Option<wgpu::Buffer>,
    /// The skin array and the painting and particle sheets, which the native
    /// path only reaches through its bind group.
    #[cfg(debug_assertions)]
    prism_skins: wgpu::Texture,
    /// The texture pack's normal and specular atlases, if it has them.
    #[cfg(debug_assertions)]
    prism_material_maps: [Option<wgpu::Texture>; 2],
    #[cfg(debug_assertions)]
    prism_sheets: [wgpu::Texture; 2],
    player_textures: wgpu::Texture,
    server_icons: [Option<Arc<image::RgbaImage>>; crate::servers::SERVER_ICON_SLOTS],
    local_look: Option<crate::player_appearance::Look>,
    label_pipeline: wgpu::RenderPipeline,
    ghost_label_pipeline: wgpu::RenderPipeline,
    labels: DynamicMesh,
    label_background_count: u32,
    ghost_labels: DynamicMesh,
    sign_pipeline: wgpu::RenderPipeline,
    /// Sign text over a shader pack's image, against its restored depth.
    #[cfg(debug_assertions)]
    prism_sign_pipeline: wgpu::RenderPipeline,
    sign_layout: wgpu::BindGroupLayout,
    sign_uniform: Option<(wgpu::Buffer, wgpu::BindGroup)>,
    sign_uniform_data: Vec<u8>,
    sign_stride: u32,
    sign_text: BTreeMap<ChunkPos, SignTextGpu>,
    visible_sign_text: Vec<ChunkPos>,
    sign_font: [u8; 256],
    terrain_pipeline: wgpu::RenderPipeline,
    chunk_pipeline: wgpu::RenderPipeline,
    chunk_opaque_pipeline: wgpu::RenderPipeline,
    chunk_holed_pipeline: wgpu::RenderPipeline,
    entity_pipeline: wgpu::RenderPipeline,
    lightning_pipeline: wgpu::RenderPipeline,
    entity_origin: Option<glam::DVec3>,
    water_pipeline: wgpu::RenderPipeline,
    water_depth_pipeline: wgpu::RenderPipeline,
    underwater: bool,
    water_mesh: DynamicMesh,
    /// Every section's water indices beside its vertices, and the draws of those in view
    /// (`WaterBatch::draws`).
    water_indices: Option<wgpu::Buffer>,
    water_draws: Option<wgpu::Buffer>,
    water: WaterBatch,
    /// Sections with a portal, which glows through the water's pass.
    portals: std::collections::BTreeSet<SectionPos>,
    /// The console has been told that water was left out for want of buffer space.
    water_full_reported: bool,
    water_texture_initialized: bool,
    water_animation: crate::fluid::Water,
    lava_animation: crate::lava::Lava,
    special_animation: crate::texture_animation::Animated,
    pack_animations: Vec<crate::texture_animation::PackAnimation>,
    pack_animation_tick: u64,
    instruments: crate::item_animation::Instruments,
    ui_texture: wgpu::Texture,
    hand_sprite_sizes: [[u32; 2]; 2],
    minimap_texture: wgpu::Texture,
    light_table: wgpu::Texture,
    light_table_dimension: i8,
    light_table_gamma: u8,
    light_table_shading: Option<crate::lighting::Shading>,
    sky_subtracted: u8,
    /// Chunks whose meshes bake sky darkening on the CPU (sign models).
    sky_baked_chunks: std::collections::BTreeSet<SectionPos>,
    /// Light in colour, while a mod has it.
    #[cfg(not(target_arch = "wasm32"))]
    glow: Option<Box<glow::Glow>>,
    /// Smooth lighting is off.
    #[cfg(not(target_arch = "wasm32"))]
    flat_light: bool,
    water_last_tick: web_time::Instant,
    atlas_texture: wgpu::Texture,
    sky_pipeline: wgpu::RenderPipeline,
    atmosphere: Atmosphere,
    /// The land beyond the chunks drawn in full (`far_land`).
    #[cfg(not(target_arch = "wasm32"))]
    lod: lod::Tiles,
    rain_pipeline: wgpu::RenderPipeline,
    rain_mesh: DynamicMesh,
    hand_pipeline: wgpu::RenderPipeline,
    view_overlay_pipeline: wgpu::RenderPipeline,
    view_overlays: DynamicMesh,
    hud_pipeline: wgpu::RenderPipeline,
    crosshair_pipeline: wgpu::RenderPipeline,
    /// What the mods draw, and how many of the UI mesh's indices come before their HUD layers.
    #[cfg(not(target_arch = "wasm32"))]
    mod_draw: mod_draw::ModDraw,
    #[cfg(not(target_arch = "wasm32"))]
    ui_split: u32,
    bindings: wgpu::BindGroup,
    uniform: wgpu::Buffer,
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    index_count: u32,
    chunks: BTreeMap<SectionPos, ChunkMesh>,
    chunk_pages: ChunkPages,
    /// Meshes on their way to the card.
    arrivals: arrivals::Arrivals,
    /// Drawable sections with bounds, for hierarchical view culling.
    octree: SectionOctree,
    /// Drawable sections without bounds, which culling always keeps.
    unbounded: std::collections::BTreeSet<SectionPos>,
    /// Face connectivity of every meshed section, by column.
    section_graphs: BTreeMap<ChunkPos, [Visibility; crate::terrain::SECTIONS]>,
    /// Counts the columns that came and went from `section_graphs`.
    columns_changed: u64,
    /// Counts every change to `section_graphs`.
    graphs_changed: u64,
    /// The octree's leaves' sections, by their leaf.
    drawn: Vec<Drawn>,
    /// `ChunkMesh::ways` by the same leaves.
    ways: Vec<crate::mesh::Ways>,
    section_walk: std::cell::RefCell<SectionWalk>,
    visible_chunks: Vec<VisibleChunk>,
    /// The draws of `visible_chunks`, where the device can be given them all at once.
    batched: bool,
    batches: chunk_pages::Batches,
    /// Leaves out the draws of the sections hidden behind nearer ones, where it can.
    #[cfg(not(target_arch = "wasm32"))]
    hidden: Option<hidden::Hidden>,
    /// Distance, frustum culling and fog culling at `camera_position` and `frustum`.
    /// None after any change to the meshes or their connectivity.
    visibility_settings: Option<VisibilityOptions>,
    entities: DynamicMesh,
    lightning_mesh: DynamicMesh,
    hand: DynamicMesh,
    hud: DynamicMesh,
    crosshair: DynamicMesh,
    _depth: wgpu::Texture,
    depth_view: wgpu::TextureView,
    render_scale: u8,
    scaled_scene: Option<ScaledScene>,
    size: (u32, u32),
    frustum: Option<Frustum>,
    camera_position: glam::DVec3,
    /// The place the picture is seen from, which bobbing and the like move from
    /// `camera_position`; `None` for a view that has none.
    seen_from: Option<glam::DVec3>,
    /// How many indices a draw is worth (`mesh::Faces::runs`).
    draw_gap: u32,
    /// The eye is in leaves or a solid block, or so near leaves that it may be in them: what
    /// Fast's leaves cover shows.
    in_leaves: bool,
    pub stats: FrameStats,
}

fn asset_texture(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    label: &str,
    layers: &[image::RgbaImage],
) -> wgpu::Texture {
    let (width, height) = layers
        .first()
        .map_or((64, 64), image::RgbaImage::dimensions);
    let layer_count = layers.len().max(1) as u32;
    // wgpu's GL backend infers cube textures from square arrays with a multiple of six layers.
    // These assets are sampled as 2D arrays, so leave one unused layer in that case.
    let extra_layer = width == height
        && layer_count.is_multiple_of(6)
        && device.adapter_info().backend == wgpu::Backend::Gl;
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: layer_count + u32::from(extra_layer),
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    for (layer, pixels) in layers.iter().enumerate() {
        if pixels.dimensions() != (width, height) {
            // The native painting/particle sheets have separate bindings.
            continue;
        }
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &texture,
                mip_level: 0,
                origin: wgpu::Origin3d {
                    x: 0,
                    y: 0,
                    z: layer as u32,
                },
                aspect: wgpu::TextureAspect::All,
            },
            pixels.as_raw(),
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(width * 4),
                rows_per_image: Some(height),
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
    }
    texture
}

fn sheet_textures(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    atlas: &Atlas,
) -> (wgpu::Texture, wgpu::Texture) {
    let sheet = |index: usize, label| {
        asset_texture(
            device,
            queue,
            label,
            atlas.skins.get(index).map_or(&[], std::slice::from_ref),
        )
    };
    (
        sheet(crate::assets::Skin::Art as usize, "Native painting sheet"),
        sheet(
            crate::assets::Skin::Particles as usize,
            "Native particle sheet",
        ),
    )
}
fn asset_bindings(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    uniform: &wgpu::Buffer,
    textures: [&wgpu::Texture; 8],
) -> wgpu::BindGroup {
    let views: [_; 8] = std::array::from_fn(|i| {
        textures[i].create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(if i == 0 || i >= 4 {
                wgpu::TextureViewDimension::D2
            } else {
                wgpu::TextureViewDimension::D2Array
            }),
            ..Default::default()
        })
    });
    let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
        label: Some("Pixel texture sampling"),
        mag_filter: wgpu::FilterMode::Nearest,
        min_filter: wgpu::FilterMode::Nearest,
        ..Default::default()
    });
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("Terrain resources"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::TextureView(&views[0]),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::Sampler(&sampler),
            },
            wgpu::BindGroupEntry {
                binding: 3,
                resource: wgpu::BindingResource::TextureView(&views[1]),
            },
            wgpu::BindGroupEntry {
                binding: 4,
                resource: wgpu::BindingResource::TextureView(&views[2]),
            },
            wgpu::BindGroupEntry {
                binding: 5,
                resource: wgpu::BindingResource::TextureView(&views[3]),
            },
            wgpu::BindGroupEntry {
                binding: 6,
                resource: wgpu::BindingResource::TextureView(&views[4]),
            },
            wgpu::BindGroupEntry {
                binding: 7,
                resource: wgpu::BindingResource::TextureView(&views[5]),
            },
            wgpu::BindGroupEntry {
                binding: 8,
                resource: wgpu::BindingResource::TextureView(&views[6]),
            },
            wgpu::BindGroupEntry {
                binding: 9,
                resource: wgpu::BindingResource::TextureView(&views[7]),
            },
        ],
    })
}

/// `lighting::light_table` as a square R32Float texture read by terrain vertices.
fn light_table_texture(device: &wgpu::Device) -> wgpu::Texture {
    let size = crate::lighting::LIGHT_TABLE_SIZE;
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Terrain light table"),
        size: wgpu::Extent3d {
            width: size,
            height: size,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::R32Float,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    })
}
fn write_light_table(queue: &wgpu::Queue, texture: &wgpu::Texture, dimension: i8) {
    let size = crate::lighting::LIGHT_TABLE_SIZE;
    queue.write_texture(
        texture.as_image_copy(),
        bytemuck::cast_slice(&crate::lighting::light_table(dimension)),
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(size * 4),
            rows_per_image: Some(size),
        },
        wgpu::Extent3d {
            width: size,
            height: size,
            depth_or_array_layers: 1,
        },
    );
}

impl Renderer {
    /// The weather of a mod's making for the next `set_environment`: its rain in place of
    /// the game's, and the sky and the fog dimmed as BetterWeather dims them. `None` gives
    /// the game's own back.
    pub fn set_mod_weather(&mut self, weather: Option<ModWeather>) {
        self.mod_weather = weather;
    }
    /// The stars, haze and lines a mod fixes in the sky, as a mesh in the stars' own
    /// frame; with `replace` they stand in for the game's stars. An empty mesh that
    /// replaces nothing gives the game's sky back.
    pub fn set_mod_stars(&mut self, mesh: &Mesh, replace: bool) {
        upload_mesh(
            &self.device,
            &self.queue,
            &mut self.atmosphere.mod_stars,
            mesh,
        );
        self.atmosphere.mod_stars_replace = replace;
    }
    /// What a mod draws in the sky from the next frame on: how its stars are turned, its
    /// sprites, and whether the game's own sun and moon are drawn. `None` for nothing.
    pub fn set_mod_sky(&mut self, sky: Option<ModSky>) {
        self.atmosphere.mod_sky = sky;
    }
    /// Where a mod has the fog over the land begin and be whole from the next frame on, as
    /// shares of the far plane. `None` for the game's own.
    pub fn set_mod_fog(&mut self, fog: Option<(f32, f32)>) {
        self.mod_fog = fog;
    }
    /// What the next `set_environment` draws besides rain: thunder and the fog's reach.
    pub fn set_storm(&mut self, thunder: f32, render_distance: u8) {
        self.storm = (thunder, render_distance.min(3));
    }
    pub fn set_environment(
        &mut self,
        terrain: &crate::terrain::Terrain,
        time: i64,
        rain: f32,
        position: glam::Vec3,
    ) {
        let lighting = &terrain.lighting;
        // As far as bobbing moves the eye, and the near plane's corners are from it.
        const REACH: f32 = 0.3;
        let [low, high] = [-REACH, REACH].map(|by| (position + by).floor().as_ivec3());
        self.in_leaves = (low.x..=high.x).any(|x| {
            (low.y..=high.y).any(|y| {
                (low.z..=high.z)
                    .any(|z| terrain.block(glam::IVec3::new(x, y, z)) == crate::block::LEAVES)
            })
        });
        // From inside a trunk too: leaves have no face against it to stop what is seen there.
        let within = terrain.block(position.floor().as_ivec3());
        self.in_leaves |= crate::block::material::is_opaque_cube(within);
        // Terrain vertices keep stored light; the shader applies this darkening.
        self.sky_subtracted = lighting.sky_subtracted;
        let gamma = crate::lighting::display_gamma();
        let shading = crate::lighting::shading();
        if (self.light_table_dimension, self.light_table_gamma) != (lighting.dimension, gamma)
            || self.light_table_shading != shading
        {
            write_light_table(&self.queue, &self.light_table, lighting.dimension);
            self.light_table_dimension = lighting.dimension;
            self.light_table_gamma = gamma;
            self.light_table_shading = shading;
        }
        #[cfg(debug_assertions)]
        {
            self.set_debug_dimension(lighting.dimension);
            self.prism_environment = prism_terrain::Environment {
                time,
                rain,
                eye_light: terrain.prism_light(position.floor().as_ivec3()),
                ..self.prism_environment
            };
        }
        let day = crate::lighting::daylight(time, lighting.dimension);
        // A dimension a mod added may have a sky and a fog of its own colour.
        let own = crate::content::dimension(lighting.dimension);
        self.atmosphere.dimension_clouds = own.map(|dimension| dimension.clouds);
        let mut sky = (own.and_then(|dimension| dimension.sky))
            .unwrap_or_else(|| {
                crate::lighting::sky_rgb(
                    lighting
                        .climate
                        .sky_temperature(position.x.floor() as i32, position.z.floor() as i32),
                )
            })
            .map(|c| c * day);
        if rain > 0. {
            let gray = (sky[0] * 0.3 + sky[1] * 0.59 + sky[2] * 0.11) * 0.6;
            sky = sky.map(|c| c * (1. - rain * 0.75) + gray * rain * 0.75);
        }
        let (thunder, distance) = self.storm;
        if thunder > 0. {
            let gray = (sky[0] * 0.3 + sky[1] * 0.59 + sky[2] * 0.11) * 0.2;
            sky = sky.map(|c| c * (1. - thunder * 0.75) + gray * thunder * 0.75);
        }
        // EntityRenderer.updateFogColor: the nearer the fog, the less sky in it. The
        // Nether's fog (WorldProviderHell.func_4096_a) takes the same share of its sky,
        // which is black, so it is darker the farther it reaches; no weather falls there.
        self.nether = lighting.dimension == -1;
        let blend = 1. - (1. / f32::from(4 - distance)).powf(0.25);
        let mut fog =
            (own.and_then(|dimension| dimension.fog)).unwrap_or([192. / 255., 216. / 255., 1.]);
        for i in 0..3 {
            fog[i] *= day * if i == 2 { 0.91 } else { 0.94 } + if i == 2 { 0.09 } else { 0.06 };
        }
        let (fog_rain, fog_thunder) = if self.nether {
            sky = [0.; 3];
            fog = [0.2, 0.03, 0.03];
            (0., 0.)
        } else {
            (rain, thunder)
        };
        for i in 0..3 {
            fog[i] += (sky[i] - fog[i]) * blend;
            fog[i] *= 1. - fog_rain * if i == 2 { 0.4 } else { 0.5 };
            fog[i] *= 1. - fog_thunder * 0.5;
        }
        // mod_BetterWeather.inject_updateFogColor and mod_color3f: under rain the sky and
        // the fog lose some of their light and the fog closes in (three quarters of each
        // in the original; the mod says how much); inside a cloud the fog takes the
        // clouds' colour and all but shuts.
        self.weather_fog = 1.;
        if let Some(weather) = self
            .mod_weather
            .as_ref()
            .filter(|_| lighting.dimension != -1)
        {
            let rain = weather.dim.clamp(0., 1.);
            let dark = 1. - rain * weather.darkness.clamp(0., 1.);
            sky = sky.map(|c| c * dark);
            fog = fog.map(|c| c * dark);
            let dim = 1. - rain * weather.fog.clamp(0., 1.);
            self.weather_fog = dim;
            let cloud = weather.cloud.clamp(0., 1.);
            if cloud > 0. {
                let color = crate::sky::cloud_color(time, rain, thunder);
                for i in 0..3 {
                    fog[i] += (color[i] - fog[i]) * cloud;
                }
                self.weather_fog = dim + (0.02 - dim) * cloud;
            }
        }
        // A mod's sky may take light from the sky and the fog: an eclipse.
        if let Some(frame) = self
            .atmosphere
            .mod_sky
            .as_ref()
            .filter(|_| lighting.dimension != -1)
        {
            let dark = 1. - frame.darkness.clamp(0., 1.);
            sky = sky.map(|c| c * dark);
            fog = fog.map(|c| c * dark);
        }
        self.sky_color = [sky[0], sky[1], sky[2], 1.];
        self.fog_color = [fog[0], fog[1], fog[2], 1.];
        self.atmosphere.enabled = lighting.dimension != -1;
        self.atmosphere.fancy = lighting.fancy;
        self.atmosphere.fancy_clouds = lighting.fancy;
        // A shader pack's `clouds=fast` or `clouds=fancy` decides instead.
        #[cfg(debug_assertions)]
        if let Some(fancy) = self
            .prism_terrain
            .as_ref()
            .and_then(|pipeline| pipeline.pack.fancy_clouds)
        {
            self.atmosphere.fancy_clouds = fancy;
        }
        self.atmosphere.color = crate::sky::cloud_color(time, rain, thunder);
        self.atmosphere.angle =
            crate::lighting::celestial_angle(time, lighting.dimension) * std::f32::consts::TAU;
        self.atmosphere.brightness = crate::sky::star_brightness(time, rain);
        self.atmosphere.visible = 1. - rain;
        self.atmosphere.volume_glow = self.mod_weather.as_ref().map_or(0., |weather| weather.glow);
        // The mod's rain falls where its clouds bring it, whatever the game's does. It is
        // taken out for the upload, which borrows the renderer, and put back after.
        let weather = self.mod_weather.take();
        let built;
        let rain_mesh = match &weather {
            Some(weather) => &weather.rain,
            None => {
                built = crate::weather::build_precipitation(
                    terrain,
                    position.as_dvec3(),
                    self.atmosphere.started.elapsed().as_secs_f64() * 20.,
                    rain,
                    lighting.fancy,
                    false,
                );
                &built
            }
        };
        self.replace_precipitation(rain_mesh);
        self.mod_weather = weather;
        self.hand_brightness = terrain.brightness(position.floor().as_ivec3(), 0);
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.flat_light = !lighting.smooth || lighting.alpha;
        }
    }

    pub fn adapter_info(&self) -> wgpu::AdapterInfo {
        self.device.adapter_info()
    }

    /// The configured surface size, the present mode wgpu resolves an Auto mode to
    /// (its documented order over the supported modes), and the frame latency.
    pub fn surface_report(&self) -> Option<((u32, u32), wgpu::PresentMode, u32)> {
        let config = self.config.as_ref()?;
        use wgpu::PresentMode::{AutoNoVsync, AutoVsync, Fifo, FifoRelaxed, Immediate, Mailbox};
        let order: &[wgpu::PresentMode] = match config.present_mode {
            AutoVsync => &[FifoRelaxed, Fifo],
            AutoNoVsync => &[Immediate, Mailbox, Fifo],
            _ => &[],
        };
        let mode = order
            .iter()
            .copied()
            .find(|m| self.present_modes.contains(m))
            .unwrap_or(config.present_mode);
        Some((
            (config.width, config.height),
            mode,
            config.desired_maximum_frame_latency,
        ))
    }

    /// RenderEngine.refreshTextures: keep the device, window surface and dynamic animation state.
    pub fn reload_assets(&mut self, atlas: &Atlas) {
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(glow) = &mut self.glow {
            glow.remask(&self.device, &self.queue, &atlas.pixels);
        }
        let terrain = asset_texture(
            &self.device,
            &self.queue,
            "Local Beta terrain atlas",
            std::slice::from_ref(&atlas.pixels),
        );
        let skins = asset_texture(
            &self.device,
            &self.queue,
            "Classic entity skins",
            &atlas.skins,
        );
        let ui = asset_texture(
            &self.device,
            &self.queue,
            "Beta GUI, icons, items, font",
            &crate::creative_inventory::with_textures(crate::lang::with_glyph_pages(
                &atlas.ui.layers,
            )),
        );
        let layout = self.terrain_pipeline.get_bind_group_layout(0);
        let (paintings, particles) = sheet_textures(&self.device, &self.queue, atlas);
        let textures = [
            &terrain,
            &skins,
            &ui,
            &self.player_textures,
            &paintings,
            &particles,
            &self.minimap_texture,
            &self.light_table,
        ];
        self.bindings = asset_bindings(&self.device, &layout, &self.uniform, textures);
        self.stereo_bindings = std::array::from_fn(|i| {
            asset_bindings(&self.device, &layout, &self.stereo_uniforms[i], textures)
        });
        self.atlas_texture = terrain;
        #[cfg(not(target_arch = "wasm32"))]
        self.lod.set_atlas(&self.queue, atlas);
        // Before the pack pipeline rebuilds: it binds the sun and moon layers.
        self.ui_texture = ui;
        #[cfg(debug_assertions)]
        {
            self.prism_skins = skins;
            self.prism_sheets = [paintings, particles];
            self.prism_material_maps = material_maps(&self.device, &self.queue, atlas);
            self.rebuild_prism_terrain();
        }
        #[cfg(not(target_arch = "wasm32"))]
        self.reset_mod_fonts();
        self.hand_sprite_sizes = [
            atlas.ui.item_size.map(|side| side / 16),
            [atlas.pixels.width() / 16; 2],
        ];
        crate::equipment::set_sprite_pixels(self.hand_sprite_sizes);
        self.atmosphere.texture_size = atlas.ui.cloud_size;
        self.water_texture_initialized = false;
        self.pack_animations = atlas.animations.clone();
        self.pack_animation_tick = 0;
        self.instruments.reload(&atlas.ui);
        self.water_last_tick = web_time::Instant::now();
        if self.sign_font != atlas.ui.glyph_widths {
            self.sign_text.clear();
            self.sign_font = atlas.ui.glyph_widths;
        }
    }

    pub fn upload_minimap(&self, upload: &crate::minimap::Upload) {
        self.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &self.minimap_texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &upload.rgba,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(upload.side * 4),
                rows_per_image: Some(upload.side),
            },
            wgpu::Extent3d {
                width: upload.side,
                height: upload.side,
                depth_or_array_layers: 1,
            },
        );
    }

    pub fn set_clouds(&mut self, enabled: bool) {
        if !enabled && self.atmosphere.show_clouds {
            self.atmosphere.cloud_topology = None;
            self.atmosphere.clouds = DynamicMesh::default();
        }
        self.atmosphere.show_clouds = enabled;
    }

    pub fn set_render_scale(&mut self, percent: u8) {
        self.render_scale = percent;
        if percent == 100 || self.anaglyph {
            self.scaled_scene = None;
            return;
        }
        let scale = |dimension: u32| ((dimension * u32::from(percent)) / 100).max(1);
        let size = (scale(self.size.0), scale(self.size.1));
        if let Some(scene) = &mut self.scaled_scene {
            scene.resize(&self.device, self.format, size);
        } else {
            self.scaled_scene = Some(ScaledScene::new(&self.device, self.format, size));
        }
    }

    fn active_scaled_scene(&self) -> Option<&ScaledScene> {
        if self.anaglyph {
            return None;
        }
        #[cfg(debug_assertions)]
        if self.debug_shaders_active() {
            return None;
        }
        self.scaled_scene.as_ref()
    }

    /// What the device has allocated for buffers and textures, where the backend can tell.
    pub fn allocated_bytes(&self) -> Option<u64> {
        Some(
            self.device
                .generate_allocator_report()?
                .total_allocated_bytes,
        )
    }

    /// How far the chunks themselves are drawn: the render distance, or less where the land
    /// beyond them goes on at less detail (`set_lod`).
    pub(crate) fn chunk_distance(&self) -> f32 {
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(reach) = self.near_reach() {
            return reach;
        }
        self.render_distance
    }

    pub fn configure_options(&mut self, options: &crate::settings::Settings) {
        self.atmosphere.height = f32::from(options.cloud_height);
        self.render_distance = options.distance();
        self.frustum_culling = options.frustum_culling;
        self.set_clouds(options.clouds);
        self.animations = options.animations;
        self.anaglyph = options.anaglyph;
        self.set_render_scale(options.render_scale);
        if let (Some(surface), Some(config)) = (&self.surface, &mut self.config) {
            let mode = if options.vsync {
                wgpu::PresentMode::AutoVsync
            } else {
                wgpu::PresentMode::AutoNoVsync
            };
            // One queued frame shows input a refresh sooner; two keep the CPU
            // and GPU overlapped on slower machines. Metal turns this into the
            // layer's drawable count, and a windowed layer gets about one
            // drawable back per refresh, so two would cap the frame rate near
            // twice the refresh rate. Only VSync, already refresh-bound, uses it.
            let metal = self.device.adapter_info().backend == wgpu::Backend::Metal;
            let latency = if options.low_latency && (options.vsync || !metal) {
                1
            } else {
                2
            };
            if config.present_mode != mode || config.desired_maximum_frame_latency != latency {
                config.present_mode = mode;
                config.desired_maximum_frame_latency = latency;
                surface.configure(&self.device, config);
            }
        }
    }
    pub fn clear_world(&mut self) {
        #[cfg(debug_assertions)]
        {
            self.prism_environment = Default::default();
            self.prism_shadow_only = DynamicMesh::default();
            if let Some(pipeline) = &mut self.prism_terrain {
                pipeline.clear_world();
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        self.clear_glow();
        self.atmosphere.enabled = false;
        self.rain_mesh.count = 0;
        self.stats = FrameStats::default();
        self.entity_origin = None;
        self.arrivals.clear();
        self.water = WaterBatch::default();
        self.portals.clear();
        self.water_mesh = DynamicMesh::default();
        self.water_indices = None;
        self.water_draws = None;
        self.index_count = 0;
        self.chunks.clear();
        self.chunk_pages.clear();
        #[cfg(debug_assertions)]
        self.prism_pages.clear();
        self.octree.clear();
        self.unbounded.clear();
        self.section_graphs.clear();
        self.columns_changed += 1;
        self.graphs_changed += 1;
        self.sky_baked_chunks.clear();
        self.visible_chunks.clear();
        self.visibility_settings = None;
        self.entities = DynamicMesh::default();
        self.effects = DynamicMesh::default();
        self.particles = DynamicMesh::default();
        self.shadows = DynamicMesh::default();
        self.breaking_count = 0;
        self.view_overlays = DynamicMesh::default();
        self.underwater = false;
        self.labels = DynamicMesh::default();
        self.label_background_count = 0;
        self.ghost_labels = DynamicMesh::default();
        self.local_look = None;
        self.sign_text.clear();
        self.visible_sign_text.clear();
    }
    pub fn replace_ui(&mut self, mesh: &Mesh, modal: bool) {
        upload_mesh(&self.device, &self.queue, &mut self.hud, mesh);
        if modal {
            self.crosshair.count = 0;
        }
    }
    #[cfg(debug_assertions)]
    fn install_prism_final(&mut self, path: &Path) -> Result<()> {
        use std::io::Read;
        let mut source = String::new();
        std::fs::File::open(path)?
            .take(2 * 1024 * 1024 + 1)
            .read_to_string(&mut source)?;
        let candidate = crate::prism_postprocess::FinalPass::new(
            &self.device,
            self.format,
            self.size,
            &source,
        )?;
        self.prism_final = Some(candidate);
        println!(
            "Experimental Prism final active: {} (single final pass only)",
            path.display()
        );
        Ok(())
    }

    #[cfg(debug_assertions)]
    pub fn install_debug_shaders(
        &mut self,
        candidate: &crate::debug_shaders::Candidate,
    ) -> Result<()> {
        if let Some(pack) = &candidate.terrain {
            let dimension = candidate
                .dimension
                .context("Terrain shaders need a world dimension")?;
            let pipeline = prism_terrain::Pipeline::new(self, pack.clone(), dimension)?;
            self.prism_terrain = Some(pipeline);
            self.prism_chunk_meshes = true;
            // Sorted for the previous pipeline's bindings; the next entity
            // and hand uploads sort again.
            self.prism_entity_batches = None;
            self.prism_hand_batches = None;
            self.prism_particle_batches = None;
            self.debug_pipeline = None;
        } else {
            let pipeline = crate::debug_shaders::Pipeline::new(
                &self.device,
                self.format,
                self.size,
                candidate,
            )?;
            self.debug_pipeline = Some(pipeline);
            self.prism_terrain = None;
            self.drop_prism_chunk_meshes();
        }
        // Shader packs use strict depth order instead of shared-page groups.
        self.visibility_settings = None;
        self.prism_final = None;
        Ok(())
    }

    #[cfg(debug_assertions)]
    fn rebuild_prism_terrain(&mut self) {
        if let Some(pipeline) = self.prism_terrain.take() {
            self.visibility_settings = None;
            self.prism_entity_batches = None;
            self.prism_hand_batches = None;
            self.prism_particle_batches = None;
            self.prism_terrain =
                match prism_terrain::Pipeline::new(self, pipeline.pack.clone(), pipeline.dimension)
                {
                    Ok(new) => Some(new),
                    Err(error) => {
                        eprintln!(
                            "Terrain shaders disabled after target or atlas change: {error:#}"
                        );
                        None
                    }
                };
            if self.prism_terrain.is_none() {
                self.drop_prism_chunk_meshes();
            }
        }
    }

    /// Frees every section's full-vertex mesh once no terrain pack reads
    /// them, and stops new ones.
    #[cfg(debug_assertions)]
    fn drop_prism_chunk_meshes(&mut self) {
        self.prism_chunk_meshes = false;
        if self.prism_keep_chunk_meshes {
            return;
        }
        for chunk in self.chunks.values_mut() {
            if let Some(full) = chunk.take_full() {
                self.prism_pages.release(full);
            }
        }
    }

    /// Bytes of full-vertex section meshes held for a shader pack.
    #[cfg(all(test, debug_assertions))]
    pub(super) fn prism_chunk_mesh_bytes(&self) -> u64 {
        self.chunks
            .values()
            .map(|chunk| chunk.full.map_or(0, |full| full.bytes()))
            .sum()
    }

    #[cfg(debug_assertions)]
    pub fn disable_debug_shaders(&mut self) {
        self.visibility_settings = None;
        self.debug_pipeline = None;
        self.prism_terrain = None;
        self.drop_prism_chunk_meshes();
        self.prism_entity_batches = None;
        self.prism_hand_batches = None;
        self.prism_particle_batches = None;
        self.prism_weather = None;
        self.prism_labels = None;
        self.prism_lightning_mesh = DynamicMesh::default();
        self.prism_final = None;
    }

    #[cfg(debug_assertions)]
    pub fn prism_terrain_active(&self) -> bool {
        self.prism_terrain.is_some()
    }

    /// The pack's shadow pass needs the player's own body as a separate
    /// mesh: in first person, where the camera pass has none, and in any view
    /// when the pack shadows the player but no other entity.
    #[cfg(debug_assertions)]
    pub fn prism_needs_own_shadow(&self, third_person: bool) -> bool {
        self.prism_terrain
            .as_ref()
            .is_some_and(|pipeline| !third_person || pipeline.pack.shadow.draw_player)
    }

    #[cfg(debug_assertions)]
    pub fn debug_shaders_active(&self) -> bool {
        self.debug_pipeline.is_some() || self.prism_terrain.is_some() || self.prism_final.is_some()
    }

    #[cfg(debug_assertions)]
    pub fn set_debug_dimension(&mut self, dimension: i8) {
        if self.debug_dimension != dimension
            && let Some(pipeline) = &mut self.prism_terrain
        {
            pipeline.reset_history();
        }
        self.debug_dimension = dimension;
    }
    #[cfg(debug_assertions)]
    pub fn legacy_prism_final_active(&self) -> bool {
        self.prism_final.is_some()
    }
    pub fn resize(&mut self, width: u32, height: u32) {
        if width == 0 || height == 0 {
            return;
        }
        self.size = (width, height);
        #[cfg(debug_assertions)]
        self.rebuild_prism_terrain();
        #[cfg(debug_assertions)]
        if let Some(final_pass) = &mut self.prism_final {
            final_pass.resize(&self.device, &self.queue, self.size);
        }
        #[cfg(debug_assertions)]
        if let Some(error) = self
            .debug_pipeline
            .as_mut()
            .and_then(|pipeline| pipeline.resize(&self.device, &self.queue, self.size).err())
        {
            self.debug_pipeline = None;
            eprintln!("Debug shaders disabled after resize; normal renderer active: {error:#}");
        }
        if let (Some(surface), Some(config)) = (&self.surface, &mut self.config) {
            config.width = width;
            config.height = height;
            surface.configure(&self.device, config);
        }
        (self._depth, self.depth_view) = depth_texture(&self.device, self.size);
        self.set_render_scale(self.render_scale);
    }
}

fn depth_texture(device: &wgpu::Device, size: (u32, u32)) -> (wgpu::Texture, wgpu::TextureView) {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Depth"),
        size: wgpu::Extent3d {
            width: size.0,
            height: size.1,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Depth32Float,
        // The far land's faces are held against it (`lod`).
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    let view = texture.create_view(&Default::default());
    (texture, view)
}

// Separate uniforms leave terrain, stereo and cached sign origins independent.
struct Atmosphere {
    uniform: wgpu::Buffer,
    bindings: wgpu::BindGroup,
    star_pipeline: wgpu::RenderPipeline,
    celestial_pipeline: wgpu::RenderPipeline,
    sunrise_pipeline: wgpu::RenderPipeline,
    cloud_pipeline: wgpu::RenderPipeline,
    cloud_depth: wgpu::RenderPipeline,
    stars: DynamicMesh,
    sun_and_moon: DynamicMesh,
    sunrise: DynamicMesh,
    clouds: DynamicMesh,
    show_clouds: bool,
    /// The clouds of a mod's dimension: none, or at a height of its own; `None` for the
    /// game's own sky.
    dimension_clouds: Option<Option<f32>>,
    cloud_topology: Option<crate::sky::CloudTopology>,
    /// The clouds of a mod's weather, drawn in place of the game's while one is set.
    volume: cloud_volume::Volume,
    /// How much of the low sun's colour those clouds take, from 0 to 1.
    volume_glow: f32,
    /// A mod's sky (`modding::mod_sky`): its pipeline, the stars and lines it fixed, whether
    /// those stars stand in for the game's, what it draws for the time being, and that
    /// frame's sprites.
    mod_sky_pipeline: wgpu::RenderPipeline,
    mod_stars: DynamicMesh,
    mod_stars_replace: bool,
    mod_sky: Option<ModSky>,
    mod_sprites: DynamicMesh,
    texture_size: [u32; 2],
    started: web_time::Instant,
    enabled: bool,
    fancy: bool,
    /// Fancy clouds: `fancy`, unless a shader pack says otherwise.
    fancy_clouds: bool,
    height: f32,
    angle: f32,
    brightness: f32,
    /// 1 - rain: the sun and moon alpha.
    visible: f32,
    color: [f32; 3],
    /// How much the sky's lights glow, for the sky's pieces drawn from a mesh
    /// (`glow::SkyGlow`); 0 without a halo.
    glow_sky: f32,
}

fn upload_dynamic(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    buffer: &mut Option<wgpu::Buffer>,
    bytes: &[u8],
    usage: wgpu::BufferUsages,
) {
    upload_dynamic_parts(device, queue, buffer, &[bytes], usage);
}

/// Writes `parts` back to back, so callers need not copy them into one slice.
/// Each part's length must be a multiple of 4.
fn upload_dynamic_parts(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    buffer: &mut Option<wgpu::Buffer>,
    parts: &[&[u8]],
    usage: wgpu::BufferUsages,
) {
    let size: u64 = parts.iter().map(|part| part.len() as u64).sum();
    if size == 0 {
        return;
    }
    if buffer.as_ref().is_none_or(|b| b.size() < size) {
        *buffer = Some(device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Dynamic mesh"),
            size: size.next_power_of_two().max(4),
            usage: usage | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        }));
    }
    let mut offset = 0;
    for part in parts.iter().filter(|part| !part.is_empty()) {
        queue.write_buffer(buffer.as_ref().unwrap(), offset, part);
        offset += part.len() as u64;
    }
}

fn upload_mesh(device: &wgpu::Device, queue: &wgpu::Queue, gpu: &mut DynamicMesh, mesh: &Mesh) {
    upload_mesh_parts(device, queue, gpu, &mesh.vertices, &mesh.indices);
}

fn upload_mesh_parts(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    gpu: &mut DynamicMesh,
    vertices: &[Vertex],
    indices: &[u32],
) {
    upload_dynamic(
        device,
        queue,
        &mut gpu.vertices,
        bytemuck::cast_slice(vertices),
        wgpu::BufferUsages::VERTEX,
    );
    upload_dynamic(
        device,
        queue,
        &mut gpu.indices,
        bytemuck::cast_slice(indices),
        wgpu::BufferUsages::INDEX,
    );
    gpu.count = indices.len() as u32;
}

fn draw_dynamic(pass: &mut wgpu::RenderPass<'_>, gpu: &DynamicMesh) {
    draw_dynamic_range(pass, gpu, 0..gpu.count);
}

fn draw_dynamic_range(
    pass: &mut wgpu::RenderPass<'_>,
    gpu: &DynamicMesh,
    indices: std::ops::Range<u32>,
) {
    if indices.is_empty() {
        return;
    }
    pass.set_vertex_buffer(0, gpu.vertices.as_ref().unwrap().slice(..));
    pass.set_index_buffer(
        gpu.indices.as_ref().unwrap().slice(..),
        wgpu::IndexFormat::Uint32,
    );
    pass.draw_indexed(indices, 0, 0..1);
}

#[cfg(test)]
mod tests;

struct StereoTargets {
    size: (u32, u32),
    views: [wgpu::TextureView; 2],
    bindings: wgpu::BindGroup,
}

struct StereoComposite {
    layout: wgpu::BindGroupLayout,
    pipeline: wgpu::RenderPipeline,
    targets: Option<StereoTargets>,
}

#[cfg(all(test, debug_assertions))]
mod prism_tests;

#[cfg(debug_assertions)]
mod prism_entities;
#[cfg(debug_assertions)]
mod prism_link;
#[cfg(debug_assertions)]
mod prism_pages;
#[cfg(debug_assertions)]
mod prism_terrain;
#[cfg(debug_assertions)]
mod prism_uniforms;

#[cfg(all(test, debug_assertions))]
mod prism_gpu_tests;

/// Uploads the texture pack's normal and specular atlases.
#[cfg(debug_assertions)]
fn material_maps(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    atlas: &crate::assets::Atlas,
) -> [Option<wgpu::Texture>; 2] {
    ["Texture pack normals", "Texture pack specular"]
        .into_iter()
        .zip(&atlas.material_maps)
        .map(|(name, map)| {
            map.as_ref()
                .map(|map| asset_texture(device, queue, name, std::slice::from_ref(map)))
        })
        .collect::<Vec<_>>()
        .try_into()
        .expect("two maps")
}
