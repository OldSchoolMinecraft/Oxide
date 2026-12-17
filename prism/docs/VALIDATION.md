# Validation record

Environment inspected on 2026-11-20: Linux, rustc/Cargo 1.98.1, Vulkan loader
1.3.275. The workspace initially contained no files. Minimum Rust in manifests is
1.90 because the locked dependency graph includes ordered-float 5.5.1; a dedicated
minimum-version build has not been run.

## Original foundation baseline (Naga/wgpu 27)

- Workspace formatting, all-target tests, all-feature Clippy with warnings denied,
  and API documentation generation (see commands below).
- GLSL math, matrix uniforms, reusable functions, macro variants and type failures.
- Textual includes, cycle/root escape rejection (including Unix symlinks), original
  include diagnostic locations, invalid syntax and token boundaries.
- Reflection of textures/samplers/buffers; resource-kind and stale-ID checks.
- Bounded cache reuse/eviction, variant identity, transitive include reload,
  failed edit rollback and missing dependency diagnostics.
- Four standalone fixtures emit SPIR-V and HLSL without a device. SPIR-V is reparsed
  by Naga's separate SPIR-V frontend and validated again.
- Genuine DXIL compilation and `dxc -dumpbin` for vertex, fragment, shadow vertex
  and compute fixtures using official Microsoft DXC v1.9.2609 (1.9.2609.5).
  The local downloaded tool lives under ignored `.local/`; it is not bundled.
- Vulkan pipelines, generated texture upload, uniform binding, depth shadow pass
  and color readback on NVIDIA GeForce RTX 3050 and Mesa llvmpipe (LLVM 20.1.2).
  The 64x64 lit/shadowed comparison reports 420 darker pixels, with unchanged
  background, opaque pixels and distinct checker colors. The test also checks
  readback at width 65 to exercise 256-byte row padding.
- A 256x256 PPM was rendered and its converted preview visually inspected.
- DX12 backend including its device feature cross-checked for
  `x86_64-pc-windows-gnu`. This checks compilation, not Windows GPU execution.
- Normal CLI dependency graph contains no wgpu/prism-gpu, game engine or Minecraft
  adapter dependency. No modifications to the Hydra/Oxide project are needed.

## Reproduction

```sh
./scripts/check.sh --gpu --dxc "$PWD/.local/dxc/bin/dxc"
RUSTDOCFLAGS='-D warnings' cargo doc --locked --workspace --no-deps
VK_DRIVER_FILES=/usr/share/vulkan/icd.d/lvp_icd.json cargo test --locked -p prism-demo -- --ignored --nocapture --test-threads=1
cargo check --locked -p prism-backend-dx12 --features gpu --target x86_64-pc-windows-gnu
cargo run --locked -p prism-demo -- .local/preview.ppm vulkan
```

Use an independently installed official DXC if `.local/` is absent. `VK_DRIVER_FILES`
is specific to Vulkan loader configuration; select your installed software driver
manifest. No GPU/DXC tests silently pass when their prerequisites are unavailable.

## Not verified

Windows DX12 execution, PowerShell execution, minimum Rust 1.90 toolchain, full
shaderpacks, native artifact-to-pipeline ingestion,
and SPIRV-Tools validation. CI configuration is supplied for Linux and Windows,
but remote CI has not been run. Read ROADMAP.md before relying on broader support.

## Shaderpack slice (Naga/wgpu 30.0.1)

Prism now matches Oxide's locked wgpu/Naga and shared GPU package versions exactly.
Workspace tests, WGSL/SPIR-V roundtrip validation, package-only device-free builds,
strict Clippy, formatting and API documentation were checked after the upgrade.
The standalone Vulkan readback test still passes (420 shadow pixels). New owned
fixtures cover ZIP indexing, root/relative includes and blank lines before includes,
macro/version guards, unsupported contracts, and transactional CLI export.

Local pack reports and native Oxide results are recorded in
[shaderpack experiments](SHADERPACK_EXPERIMENTS.md). Solas root/End finals compile;
the root sharpening filter ran in Oxide's renderer and client snapshot executable.
Noble/Nostalgia and Solas Nether have explicit first blockers. Shaderpack source
and all derived artifacts remain in ignored local directories. No UI was added.
Windows/DX12 tests were not repeated in this slice; their previous evidence above
belongs to the original foundation and is not a validation of the new compiler.

Oxide checks: normal workspace suite 436 passed/84 ignored; both new experimental
GPU tests passed. The existing renderer GPU suite had 58 passes and two failures
(entity camera-relative mesh and cloud/nameplate depth), both reproduced on an
unmodified HEAD b64e1de snapshot. Oxide's existing formatting/strict Clippy debt
was also confirmed on HEAD; see its `docs/PRISM_EXPERIMENT.md` and ignored logs.


## Remaining-foundation checklist (Naga/wgpu 30.0.1)

`./scripts/check.sh --gpu` passed: formatting, 32 device-free tests (four explicit
GPU/DXC ignores), strict all-feature Clippy, and all three Vulkan GPU tests.
Strict `RUSTDOCFLAGS='-D warnings' cargo doc --locked --workspace --no-deps` and
package-only compiler/runtime checks also passed. Shared wgpu/Naga lockfile versions
still match all eight Oxide GPU packages at 30.0.1.

New coverage checks memory offsets, stage/resource ABI mismatches, vertex/target
contracts and capability limits; inactive includes and define propagation; typed
host packing, MRT terrain/composite import and producer dependencies; atomic CLI
publication with WGSL reparse/validation; SPIR-V roundtrip for all six deferred
shaders; worker success/errors, persistent cache restart/corruption/eviction and
undersized bound-buffer rejection; and transactional pipeline-build failure/retry.

On NVIDIA GeForce RTX 3050 Vulkan, the heightfield/deferred test changed 27,624
color channels through post-processing and darkened 249 pixels with terrain
shadows. GPU reload preserved the red image after a mismatched-stage edit and
rendered green after correction. The planar baseline still has 420 shadow pixels.
The rendered heightfield was also inspected visually. The persistent example
reported a disk hit on its second execution.

The newly exported conditional-loader Solas final ran in Oxide's hidden Vulkan
test: one pass, 1,900 of 64,000 pixels changed. Only five active includes/files are
tracked now. Noble/Nostalgia remain blocked in final-v1. No claim of a full-pack
port or native multi-pass Oxide execution is made. No UI or Windows testing was
added. Logs and derived artifacts remain under ignored `.local/` directories.
