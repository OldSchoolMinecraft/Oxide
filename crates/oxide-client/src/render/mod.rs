//! Drawing: terrain meshing and streaming, visibility, the wgpu renderer and its shaders, sky
//! and animated textures.

pub mod chunk_stream;
#[cfg(debug_assertions)]
pub mod debug_shaders;
pub mod fluid;
pub mod frame_metrics;
#[cfg(not(target_arch = "wasm32"))] // for the mods, of which the browser has none
pub mod glow;
pub mod item_animation;
pub mod lava;
pub mod mesh;
#[cfg(debug_assertions)]
pub mod prism_postprocess;
pub mod render_scene;
pub mod renderer;
pub mod sky;
pub mod texture_animation;
