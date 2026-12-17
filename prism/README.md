# Prism

A standalone Rust shader toolchain and runtime foundation. Prism accepts a
GLSL-inspired dialect (currently GLSL 450 with Vulkan semantics), validates a
renderer-independent IR, emits SPIR-V/WGSL/HLSL/DXIL, and supports safe iterative
loading. No Minecraft, Oxide, window system, or graphics device is required for
compilation. Every crate has a working implementation.

## Try it

Requires Rust 1.90+ (development verified with 1.98.1). From this directory:

```sh
cargo run --locked -p prism-cli -- validate examples/shaders terrain.vert vert
cargo run --locked -p prism-cli -- inspect examples/shaders terrain.frag frag
cargo run --locked -p prism-cli -- compile examples/shaders terrain.frag frag --target spirv --output /tmp/terrain.spv
cargo run --locked -p prism-cli -- compile examples/shaders terrain.frag frag --target hlsl --output /tmp/terrain.hlsl
cargo run --locked -p prism-cli -- compile examples/shaders terrain.frag frag --target dxil --dxc /path/to/dxc --output /tmp/terrain.dxil
cargo run --locked -p prism-demo -- prism-demo.ppm vulkan
cargo run --locked -p prism-runtime --example watch -- examples/shaders terrain.frag frag
```

A device-free hot-reload example is also available:

```sh
cargo run --locked -p prism-runtime --example watch -- examples/shaders terrain.frag frag
```

The headless demo renders a generated heightfield with a checker texture, a depth
shadow pass, three G-buffer attachments, HDR deferred lighting and tone mapping.
It writes a PPM image; all fixture
shaders and pixels are original. Vulkan needs a working driver (software Vulkan
also works). For a Windows DX12 build:

```sh
cargo run --locked -p prism-demo --no-default-features --features dx12 -- prism-demo.ppm dx12
```

DXC is optional and only needed for offline DXIL. HLSL output is **not** labeled
DXIL. Download DXC separately from Microsoft's official release; nothing native
is bundled or built by Prism's compiler. GPU integrations use wgpu's independent
Vulkan and DX12 implementations, with explicit selection and no API fallback.

## Crates

| Crate | Responsibility |
| --- | --- |
| `prism-core` | Stages, binding IDs, diagnostics, source locations |
| `prism-parser` | Source/include loading, tooling lexer, Naga GLSL parser/AST |
| `prism-compiler` | Device-free semantic validation and IR production |
| `prism-ir` | Validated Naga IR wrapper and portable resource reflection |
| `prism-api` | Offline backend contract, GPU value storage, pass/target contracts |
| `prism-backend-wgsl` | Device-free WGSL for renderer integration |
| `prism-backend-vulkan` | Offline SPIR-V; optional Vulkan device integration |
| `prism-backend-dx12` | Offline HLSL/DXIL; optional DX12 device integration |
| `prism-gpu` | Shared safe device, pipeline creation and texture readback helpers |
| `prism-runtime` | IR/disk caches, worker compilation, GPU bundle reload, resource ownership |
| `prism-cli` | Validation, compilation and binding inspection |
| `prism-demo` | Standalone headless terrain/deferred/post renderer |
| `prism-minecraft` | Optional typed host uniforms, terrain semantics, explicit multi-pass pack import |

## Check

```sh
cargo fmt --all -- --check
cargo test --locked --workspace --all-targets
cargo clippy --locked --workspace --all-targets --all-features -- -D warnings
cargo test --locked -p prism-demo -- --ignored --nocapture --test-threads=1
PRISM_DXC=/path/to/dxc cargo test --locked -p prism-cli --test pipeline dxc_output -- --ignored --nocapture
```

Equivalent scripts are in `scripts/check.sh` and `scripts/check.ps1`. Device-free
checks are the default; use `--gpu` / `-Gpu` for Vulkan and `--dxc PATH` / `-Dxc
PATH` for DXC. GPU and DXC tests are explicitly ignored in the normal test run,
and fail rather than skip silently when explicitly invoked without a device/tool.

See [architecture and public API](docs/ARCHITECTURE.md),
[language and porting guide](docs/LANGUAGE.md), [validation](docs/VALIDATION.md),
and [remaining work](docs/ROADMAP.md). This is a functional foundation, not a
claim of drop-in Iris/OptiFine shaderpack support.

Shaderpack conversion reports and the developer-only Oxide final-pass experiment are described in [the experiment guide](docs/SHADERPACK_EXPERIMENTS.md). Prism now pins wgpu/Naga 30.0.1 to match Oxide.

The remaining non-Windows foundation tasks are implemented. See [the completion/API guide](docs/FOUNDATION_COMPLETION.md) for portable reflection/contracts, conditional includes, GPU reload, persistent caching, worker compilation and the `pack-import` manifest example. Full shaderpack compatibility remains an explicit porting task; the hidden Oxide experiment still uses its restricted final-v1 ABI.

**Status note, 2026-12-11.** The sentence above and several passages in
`docs/` (ROADMAP.md "Real pack ports", SOLAS_NOBLE_PLAN.md "Evidence",
FOUNDATION_COMPLETION.md and SHADERPACK_EXPERIMENTS.md where they call Oxide's
use "final-v1 only") predate Oxide's debug-only terrain pipeline. Oxide's debug
builds now run SEUS V11's shadow, G-buffer, composite and final programs from
`pack-plan` and `pack-import` output (`prism-pack-plan-v1` and
`prism-explicit-pack-v1`), next to the older final-v1 and debug-chain paths.
That is one pack, with no reference comparison against Iris or OptiFine; Solas
and Noble remain unimplemented as the plan says. Three CLI behaviours that
integration relies on are not described elsewhere in these docs:

- `prism-cli abi` prints the artifact version names, the vertex-offset uniform
  name and the reported `MC_VERSION` as JSON. A host with no Cargo dependency on
  Prism compares them with its own table before trusting any output.
- `pack-import` reads `gl_Vertex` and `ftransform()` as the position attribute
  plus the `chunkOffset` host uniform.
- `pack-plan` reports `geometry_programs` per directory (each draw hook's
  program after the loader fallback chain) and `fragment_data` per fragment
  stage.

Oxide's side of this is documented in its own DocOps workspace, not here.

**Status note, 2026-12-17.** Prism now lives in the Oxide repository at
`prism/`, brought in with its history by `git subtree`. It keeps its own Cargo
workspace (run its tests here with `cargo test --locked --workspace
--all-targets`); Oxide builds its crates as path dependencies and calls
`prism_cli::run` in its own process, so no `prism-cli` build is needed to load a
pack. The binary still exists and behaves as before. The `abi` check now
compares two sides built together.

Pack compatibility work is tracked in [the Solas/Noble implementation plan](docs/SOLAS_NOBLE_PLAN.md). `prism-cli pack-plan PACK.zip --profile HIGH --output plan.json` resolves source settings and inventories program/resource requirements; it does not produce a runnable pack. Neither full Solas nor full Noble rendering is implemented.

For Oxide debug testing, `pack-preview PACK.zip OUTPUT_DIRECTORY` exports all eligible fullscreen image passes and their input graph. It uses explicit native LDR scene approximations and records unsupported programs. This is separate from full Solas/Noble compatibility; see docs/SHADERPACK_EXPERIMENTS.md.


The conventional-pipeline prerequisite increment resolves conditional draw-target
comments with source locations and lowers scalar 2D sampler helper parameters.
This improves importing and preview correctness; it does not enable additional
Solas lighting/effects or unblock Noble. See [scope and evidence](docs/SOLAS_NOBLE_PLAN.md).

Pack inspection now reports active recognized loader constants with include source
locations, scalar arithmetic and symbolic formats. Configuration fixes cover
continued option screens, boolean constant switches, source/host macro collisions
and exact root/dimension inventory. Full pack-resolution work remains open in
[the Solas/Noble plan](docs/SOLAS_NOBLE_PLAN.md).

Option resolution now supports wildcard screens and active defaults through stage
includes/conditions. Boolean/numeric types, allowed menu alternatives and active
duplicate declarations are validated before import; shipped defaults absent from
menus remain valid. Conditional profile dependencies, automatic re-defaulting and
some function-like preprocessor conditions remain unsupported; see
[the experiment guide](docs/SHADERPACK_EXPERIMENTS.md).
