//! The Prism artifact versions this client reads, recorded in one place.
//!
//! Prism is built with the client (`prism/` in this repository, run in-process by
//! `debug_shaders::prism`), and the two sides agree through these names. Prism keeps the
//! same table in `prism/crates/prism-cli/src/abi.rs` and gives it from its `abi` command; a
//! change on one side alone is refused before any conversion.
use anyhow::{Context, Result, ensure};

/// One WGSL fragment with a fixed scene, sampler and viewport group.
pub const FINAL: &str = "prism-final-v1";
/// `pack-preview` output and hand-written bundles: ordered final-v1 fragments.
pub const DEBUG_CHAIN: &str = "prism-debug-chain-v1";
/// `pack-plan`: resolved options, programs, stages and loader constants.
pub const PACK_PLAN: &str = "prism-pack-plan-v1";
/// `pack-import`: linked programs with reflected bindings and layouts.
pub const EXPLICIT_PACK: &str = "prism-explicit-pack-v1";
/// The host uniform `pack-import` adds to `gl_Vertex`, so that world-space
/// vertices reach the pack's matrices relative to the camera.
pub const VERTEX_OFFSET: &str = "chunkOffset";
/// Beta 1.7.3. Packs see no newer version and no integration macros.
pub const MC_VERSION: &str = "10703";

/// The first line of every final-v1 WGSL artifact.
pub const FINAL_HEADER: &str = "// prism-final-v1\n";

/// The fields of `prism-cli abi` this client depends on.
const EXPECTED: [(&str, &str); 6] = [
    ("final", FINAL),
    ("debug_chain", DEBUG_CHAIN),
    ("pack_plan", PACK_PLAN),
    ("explicit_pack", EXPLICIT_PACK),
    ("vertex_offset", VERTEX_OFFSET),
    ("mc_version", MC_VERSION),
];

/// Fail before conversion when the converter speaks another version.
pub fn check() -> Result<()> {
    let result = super::prism::Command::new("abi").output()?;
    ensure!(
        result.success,
        "Prism has no `abi` command: {}",
        super::prism::failure(&result)
    );
    let table: serde_json::Value =
        serde_json::from_slice(&result.stdout).context("Reading Prism's ABI table")?;
    for (field, expected) in EXPECTED {
        ensure!(
            table[field] == expected,
            "Prism reports {field} = {}, but this client reads {expected}; change both sides",
            table[field]
        );
    }
    Ok(())
}
