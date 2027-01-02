//! Multiplayer: protocol 14 packets, the server session, the server list and saved logins.

pub mod auto_login;
#[cfg(not(target_arch = "wasm32"))]
pub mod discord;
pub mod evolutions;
#[cfg(not(target_arch = "wasm32"))]
pub mod hydra;
pub mod hydra_flags;
pub mod hydra_list;
pub mod network;
#[cfg(not(target_arch = "wasm32"))]
pub mod p2p;
pub mod protocol;
pub mod server_directory;
pub mod servers;
#[cfg(not(target_arch = "wasm32"))]
pub mod socket;
pub mod wire;
