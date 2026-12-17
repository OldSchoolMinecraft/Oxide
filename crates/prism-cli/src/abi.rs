//! The host-facing artifact versions, recorded in one place.
//!
//! Hosts such as Oxide have no Cargo dependency on Prism. They run this
//! executable and read JSON and WGSL, so `prism-cli abi` prints these names and
//! the host compares them with its own table before trusting any output.

/// One WGSL fragment with a fixed scene, sampler and viewport group.
pub const FINAL: &str = "prism-final-v1";
/// `pack-preview` and hand-written pass bundles: ordered final-v1 fragments.
pub const DEBUG_CHAIN: &str = "prism-debug-chain-v1";
/// `pack-plan`: resolved options, programs, stages and loader constants.
pub const PACK_PLAN: &str = "prism-pack-plan-v1";
/// `pack-import`: linked programs with reflected bindings and layouts.
pub const EXPLICIT_PACK: &str = "prism-explicit-pack-v1";
/// `pack-report`: source inventory only.
pub const PACK_REPORT: &str = "prism-pack-report-v1";
/// The host uniform `pack-import` adds to the legacy vertex position.
pub const VERTEX_OFFSET: &str = prism_minecraft::shaderpack::CHUNK_OFFSET;
/// The Minecraft version every pack command reports to the shaders.
pub const MC_VERSION: &str = "10703";

/// The macros OptiFine and Iris define for every pack, as a Linux host
/// with no vendor workarounds reports them.
pub fn environment() -> std::collections::BTreeMap<String, String> {
    [
        ("MC_VERSION", MC_VERSION),
        ("MC_RENDER_QUALITY", "1.0"),
        ("MC_SHADOW_QUALITY", "1.0"),
        ("MC_HAND_DEPTH", "0.125"),
        ("MC_GL_VERSION", "320"),
        ("MC_GLSL_VERSION", "150"),
        ("MC_OS_LINUX", "1"),
        ("MC_GL_VENDOR_OTHER", "1"),
        ("MC_GL_RENDERER_OTHER", "1"),
    ]
    .map(|(name, value)| (name.to_owned(), value.to_owned()))
    .into()
}

/// The first line of every final-v1 WGSL artifact.
pub fn final_header() -> Vec<u8> {
    format!("// {FINAL}\n").into_bytes()
}

pub fn print(output: &mut dyn std::io::Write) -> prism_core::Result<()> {
    writeln!(
        output,
        "{}",
        serde_json::json!({
            "final": FINAL,
            "debug_chain": DEBUG_CHAIN,
            "pack_plan": PACK_PLAN,
            "explicit_pack": EXPLICIT_PACK,
            "pack_report": PACK_REPORT,
            "vertex_offset": VERTEX_OFFSET,
            "mc_version": MC_VERSION,
        })
    )?;
    Ok(())
}
