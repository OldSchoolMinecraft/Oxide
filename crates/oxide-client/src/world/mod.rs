//! The block world both game modes share: block IDs and data, chunks, loaded terrain, biomes,
//! light and collision shapes.

pub mod biome;
pub mod block;
pub mod chunk;
pub mod chunk_map;
pub mod content;
#[cfg(not(target_arch = "wasm32"))]
pub mod far_land;
pub mod geometry;
pub mod lighting;
pub mod registry;
pub mod shapes;
pub mod terrain;
