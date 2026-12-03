//! The Prism artifact versions this client reads, recorded in one place.
//!
//! Oxide has no Cargo dependency on Prism. It runs `prism-cli` and reads JSON
//! and WGSL, so the two sides agree through these names. Prism keeps the same
//! table in `crates/prism-cli/src/abi.rs` and prints it with `prism-cli abi`.
use anyhow::{Context, Result, ensure};
use std::path::Path;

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
pub fn check(cli: &Path) -> Result<()> {
    let result = std::process::Command::new(cli)
        .arg("abi")
        .output()
        .with_context(|| format!("Starting {}", cli.display()))?;
    ensure!(
        result.status.success(),
        "prism-cli predates the `abi` command; rebuild it from the Prism checkout"
    );
    let table: serde_json::Value =
        serde_json::from_slice(&result.stdout).context("Reading the prism-cli ABI table")?;
    for (field, expected) in EXPECTED {
        ensure!(
            table[field] == expected,
            "prism-cli reports {field} = {}, but this client reads {expected}; rebuild both",
            table[field]
        );
    }
    Ok(())
}
