# Architecture and decisions

## Dependency direction

```text
core <- parser <- compiler -> ir -> core
                    ^         ^
                  runtime -> api <- Vulkan, DX12 (offline by default)
                                       |
                                  gpu (opt-in, wgpu)

minecraft -> core + api + ir (+ compiler/parser for optional shaderpacks)       cli -> compiler + both offline backends
                                  demo -> runtime + compiler + api + gpu
```

No core/compiler/runtime library depends on a rendering backend, Minecraft, Oxide,
or any server/client engine. The Minecraft adapter is a leaf consumer. Every
package uses workspace versions and the `prism-` prefix. Workspace lockfile is
included for reproducibility; no repository or shaderpack is a build input.

## Compiler choice (ADR 001)

Reusing GLSL avoids inventing a syntax that shaderpack authors must learn.
[Naga](https://docs.rs/naga/30.0.1/naga/) provides a Rust GLSL frontend,
validation, portable typed IR, SPIR-V emission, and HLSL emission. Its GLSL
frontend supports modern Vulkan semantics, not all legacy OpenGL extensions.
The AST is Naga's lowered `Module`; Prism does not pretend to expose a lossless
GLSL syntax tree. The small independent lexer serves editor/tooling token spans;
Naga remains the grammar/preprocessor authority.

[Slang](https://docs.shader-slang.org/en/stable/compilation-api.html) has strong
module/reflection facilities and several targets, but its dynamic native compiler
library adds a deployment dependency and moves the project away from an all-Rust
foundation. [DXIL requires a downstream compiler such as DXC](https://github.com/shader-slang/slang/blob/master/docs/building.md).
Naga does not directly emit DXIL. Prism emits HLSL and optionally invokes DXC with
isolated temporary files and direct process arguments. It preserves the translated
entry-point name. Naga 30.0.1 and wgpu 30.0.1 are pinned together to share IR types;
these now match Oxide, including shared GPU subcrates in the lockfile. The original
27.x foundation was upgraded in the shaderpack slice. See
[the experiment guide](SHADERPACK_EXPERIMENTS.md) for the package-only GLSL feature
workaround and WGSL artifact boundary. Core/runtime remain engine-independent.

## Public interfaces

- `SourceLoader::load_with_options`: canonical root confinement, bounded conditional
  includes, cycle rejection, dependencies and expanded-line origin map. Active
  includes use the compilation defines; they are textual modules, not link units.
- `compile(Source, ShaderStage, &ParseOptions) -> Result<ShaderModule>`:
  parse, resolve types/functions and validate portable capabilities. No device.
- `ShaderModule`: immutable validated IR, stage, entry name and resource reflection.
  Constructor validates; raw module/info access is an explicit backend seam.
  Naga types do not appear in reflection or ordinary runtime calls.
- `ShaderBackend::compile`: produces a typed `Artifact`, including entry name.
  Vulkan produces little-endian SPIR-V. DX12 produces HLSL; `Dxc::compile` produces
  a DXIL container. Offline artifacts are never mislabeled GPU pipelines.
- `Gpu::graphics_pipeline`: validated modules plus vertex layout, target format,
  and optional depth. Creates a real safe wgpu pipeline and returns validation
  diagnostics. Device-facing wgpu types are restricted to this integration crate.
  Applications can use its device/queue to allocate and bind buffers, textures,
  samplers and framebuffer attachments. Layouts derive from reflection in wgpu.
- `ShaderCache`: bounded FIFO, content-addressed validated IR shared with `Arc`.
  Keys include expanded source, stage, and sorted, length-framed defines; immutable
  process toolchain identity is versioned in the key. No timestamp-only invalidation.
- `LiveShader`: re-reads root and transitive includes on `poll`. Commits a new IR
  only on success; failed edits/deleted includes preserve the last valid module.
  The caller chooses polling frequency and rebuilds GPU pipelines separately.
- `ResourceStore<T>`: application-owned resources, monotonic IDs, explicit removal,
  and existence/kind checks against reflected bindings. `validate_bindings_with`
  adds device-free buffer-range and image/sampler metadata checks; it is not an allocator.
- `schedule`: deterministic topological ordering; rejects unknown dependencies,
  duplicate names and cycles. It is a pass scheduler, not automatic hazard analysis.

## Device integration (ADR 002)

Use wgpu's separate Vulkan and D3D12 implementations rather than duplicating
unsafe device lifetime, synchronization and descriptor code. Backend crates are
independent, share only `prism-gpu`, and select exactly one graphics API at device
request. Their `gpu` features are disabled by default. The CLI's normal dependency
graph includes Naga and DXC file support but no wgpu. GPU paths receive the same
validated Naga module and wgpu performs device-specific translation; they do not
currently consume offline SPIR-V/DXIL files. Direct native pipeline APIs can later
consume `Artifact` without changing parser/runtime dependencies.

## Lifetime and error boundaries

IR is immutable; old `Arc`s remain valid across reload and cache eviction. Resource
IDs are never recycled, so stale bindings cannot alias new values. GPU ownership,
submission and readback use safe Rust RAII. Cache eviction releases its own `Arc`
only. `CompileWorker` is explicit, bounded, and joins on drop. `LiveGraphics<T>`
commits both stage modules and a host-built GPU bundle only after complete success.
`LiveShader` remains available for IR-only applications. Device creation and pipeline errors
are returned. Direct device/queue use follows wgpu's validation/error-scope contract.

The public surface is deliberately small and version 0.1. Naga and wgpu integration
seams are version-bound; promising stable ABI there would be misleading. Stage and
artifact/resource enums are extensible where appropriate. Geometry/tessellation
require a different compiler frontend or new Naga support; their implementation is
not claimed by the current stage set.


## Foundation completion (ADR 003)

Reflection and portable pipeline/resource preflight are public renderer-independent
contracts. Backend validation still checks actual GPU limits. `LiveGraphics<T>`
places the transaction boundary around host-owned pipelines and bindings; no GPU
crate enters runtime dependencies. `DiskCache` stores versioned, checksummed emitted
artifacts rather than serializing Naga internals. One bounded std-thread compiler
worker avoids an executor dependency. Conditional include activity reuses pp-rs
with a prefix-replay work budget instead of inventing a second macro language.

Minecraft-only typed host schemas, legacy terrain mappings and manifest import
remain in the optional adapter. All stages in a manifest compile and link before
publication; pass inputs must have explicit producer dependencies or external
attachment declarations. No default world values or implicit Iris pass graph are
invented. See [public APIs and examples](FOUNDATION_COMPLETION.md) for exact limits.
