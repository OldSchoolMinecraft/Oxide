# Remaining production and compatibility work

The non-Windows foundation checklist is implemented. See
[the completion guide](FOUNDATION_COMPLETION.md) for tested public APIs and scope.
The items below extend those implementations; they are not empty foundation crates.

- **Windows owner:** execute DX12 rendering/image tests on hardware, validate the
  sampler/root-signature ABI and exercise the upgraded shared GPU helpers. This
  slice deliberately performs no Windows/DX12 debugging or hardware validation.
- **Real pack ports:** build explicit manifests for complete user-supplied packs,
  supply real world uniforms/terrain values and compare images against Iris.
  The final-v1 Oxide experiment remains single-pass/default-off/no-UI. Manifest
  artifacts are a different ABI and cannot be loaded by that final filter.
- **Broader GLSL adaptation:** remaining combined sampler shapes, mat3 and array
  host schemas, uniform shadowing, extension semantics, custom explicit fragment
  outputs, `ftransform`, dynamic draw-buffer indices, automatic pack options,
  shaders.properties/program fallback rules and implicit texture aliases. Current
  import rejects unsupported contracts instead of substituting fake values.
- **Include tooling:** virtual filesystem/search policies, recursive include guards,
  macro-generated include names, precise macro expansion source maps and incremental
  preprocessing. Prefix replay is bounded but intentionally not an incremental engine.
- **Runtime scaling:** cancel/supersede/debounce requests, cache in-flight IR work,
  worker isolation/timeouts, nonblocking shutdown, process-safe strict disk eviction,
  stale temporary cleanup and device-loss recovery. Current worker/task handles and
  host-built reload bundles are functional explicit APIs.
- **Pipeline breadth:** extra color formats/integer render targets, application blend/
  raster contracts, native specialization constants, adapter-derived profiles and
  differential glslang/SPIRV-Tools validation. Portable contracts cover the current
  floating-point graphics subset; actual hardware checks remain in wgpu.
- **Render engine features:** render-graph hazard inference, attachment pools,
  resizing/history ownership, perspective camera controls, terrain chunk streaming,
  cascaded/filtered shadows and temporal effects. The sample already renders a real
  generated heightfield, depth shadows, three MRTs, HDR light and post-processing.
- **Other integrations:** window/surface presentation, compute pipeline execution,
  geometry/tessellation frontend evaluation and direct native artifact ingestion.
  Device-free compute compilation and headless Vulkan rendering work now.
- **Toolchain:** Naga/wgpu and all shared GPU lockfile packages remain pinned to
  Oxide 30.0.1. Verify the minimum Rust version separately; development uses 1.98.1
  and the declared minimum is 1.90.

No UI was introduced and no third-party shaderpack sources/assets are distributed.

## Solas 3.9 / Noble 1.9.9

See [the incremental implementation and acceptance plan](SOLAS_NOBLE_PLAN.md). Profile inheritance/source edits, conditional properties, program discovery/fallbacks, typed property resources and integer MRT contracts are implemented. Full legacy stage lowering, graphics/compute execution, Oxide geometry and host integration, shadows, temporal resources, Solas voxel lighting, Noble required storage/compute effects and reference image acceptance remain open.

The later debug testing increment adds `pack-preview`: maximal eligible fullscreen-pass export with per-program blockers, explicit routing and mipmap requirements. Oxide debug builds execute the exported graph; Solas composite13 remains offscreen until its combination passes are implemented. Complete compatibility remains open.


Conditional draw-target directives now resolve with include provenance; scalar
read-only 2D sampler helper parameters lower through the graphics/final adapters.
Preview routing invalidates blocked producers using active targets. These are
conventional-pipeline prerequisites; the full rendering and reference gates above
remain open. See SOLAS_NOBLE_PLAN.md for exact supported shapes and evidence.

Preview diagnostics also record each output alias and whether the executed pass
contributes to the final image. Offscreen branches still execute; Oxide displays
their count separately from disabled and blocked programs.

Option-resolution increment (2026-11-21) supports continued defines, multiline
scalar options, branch re-defaulting, conditional inherited profiles and
function-like macros in conditions. Offline loader inspection reports selected
vector expressions, macro-generated declarations and per-stage alias conflicts.
Annotated single-line macro invocations can now supply scalar menu options.
Offline planning resolves legacy fragment comments and reports cross-fragment
agreement by program directory. Conflicting pack settings, custom uniform
evaluation and renderer integration remain open.
