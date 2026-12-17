# Foundation completion

The non-Windows foundation tasks in TODO.txt now have executable implementations.
This is a supported, explicit subset, not automatic compatibility with arbitrary
Iris/OptiFine packs. Windows/DX12 execution belongs to the separate Windows owner.
No shader controls or other UI were added to Oxide.

## Reflection and portable contracts

`prism-ir::ShaderModule` exposes sorted inputs/outputs, resource stage visibility,
compute workgroup size, scalar/vector/matrix types, struct sizes/member offsets,
array stride/count, minimum buffer sizes and storage access. Images expose view
shape, array/multisample status, sample scalar/depth class or storage format/access;
samplers expose comparison status. Buffer ABI comparisons ignore member names.
Reflection conservatively includes declared resources even when unused.

`prism-api::validate_graphics` checks stage linkage and interpolation, shared
resource layouts, vertex fetch values, color/depth formats and sample count against
an explicit `GraphicsContract` and `CapabilityProfile`. The default profile allows
four groups, sixteen bindings per group, four floating-point color attachments,
16 KiB uniform buffers, and 256 compute invocations; storage is opt-in. Profiles
are application-selected policy, not promises about any particular adapter.
Device format support, blend/raster states, vertex byte strides and GPU alignment
still receive backend validation. `BindingDescriptor::validate` checks host-supplied
buffer ranges and texture/sampler metadata. `ResourceStore::validate_bindings_with`
adds these checks to stale-ID/kind validation without owning an allocator.

## Compilation and reload

`CompileWorker::new(queue_capacity)` starts one named Rust worker. `submit` uses a
bounded nonblocking queue; full/disconnected queues return an error. A `CompileTask`
can be polled with `try_result` or consumed with `wait`. Handles keep results tied
to requests; applications decide whether an older request is still relevant.
Dropping the worker drains queued requests and joins it; cancellation/timeouts and
process isolation are future work. File IO and GPU creation remain host-owned.

`LiveGraphics<T>::load`/`poll` loads both stages and their conditional transitive
includes, compiles through `ShaderCache`, then invokes a candidate builder. Return
a bundle containing the GPU pipeline **and its layout-dependent bind groups**.
Only a successful complete builder commits both modules, fingerprints, bundle and
revision. Invalid source, missing includes or GPU errors preserve everything and
retry on the next poll. A builder must avoid mutating live resources before success.
Old command buffers retain wgpu's normal handle lifetimes.

`DiskCache` stores backend artifacts using expanded source, stage, defines, format,
Prism/Naga schema, required backend/toolchain identity and required configuration
identity. The caller must include every backend option/profile in those identities.
Entries have checksums, bounded reads, typed format checks and atomic sibling-file
publication. Invalid/truncated entries become misses. Oldest-written completed
entries are evicted to the configured byte budget. Concurrent writers can cause
extra misses/approximate eviction; this is a disposable cache, not durable storage.
Cache directories should be dedicated to Prism. Interrupted temporary files can be
removed when no writers are active. Nothing serializes unchecked Naga IR.

Run the cache/worker example twice to observe a persistent hit:

```sh
cargo run --locked -p prism-runtime --example offline_cache -- .local/artifacts .local/cached.frag.wgsl
```

## Conditional includes

`SourceLoader::load_with_options` uses the same `ParseOptions` as compilation;
`load` uses default options. CLI defines and runtime reload propagate these options.
Only active includes are opened, confined to the canonical root, included in the
dependency set and mapped to original lines. Pack ZIP loading has the equivalent
`expand_with_defines`. Defines in earlier includes affect later include conditions.

Include activity replays the source prefix through `pp-rs`, the macro engine used
by Naga. There is no second expression evaluator. Prefix replay has a 256 MiB work
budget per expansion, in addition to depth/source/output bounds. Invalid complete
conditionals are diagnosed during parsing/preprocessing. Recursive include cycles
are still rejected, even when source guards might terminate a C preprocessor;
macro-generated paths and angle includes remain unsupported.

## Explicit shaderpack import

`Shaderpack::import(&PackManifest, &defines)` preprocesses, converts and compiles
all declared vertex/fragment passes offline. It returns a pack only when every
pass and its portable pipeline contract validate. Hosts provide:

- Typed loose uniforms through `HostLayout`, with checked `UniformValue` uploads.
  Scalars and vectors occupy sixteen-byte slots. Column-major `mat3` and
  `mat4` use forty-eight and sixty-four bytes, respectively. Boolean fields use
  a 32-bit zero or one followed by padding. Fields are ordered lexically.
- Named terrain attributes and varyings with explicit locations. The importer
  preserves flat varyings, including integer material IDs. Fixed-function
  position, normal, color, texture and light coordinates use explicit attributes.
  `ftransform()` uses `modelViewMatrix`, `projectionMatrix` and `position`.
  `gl_TextureMatrix[i]` uses the corresponding `textureMatrix0` through
  `textureMatrix7` field. Legacy fog start and end use `fogStart` and `fogEnd`.
  `vertexNormal` and `vertexColor` are available when the pack already uses
  `normal` and `color` as varying names.
- Sampler-to-attachment mappings, external inputs, output-location order and
  producer dependencies. Texture/sampler pairs are assigned in lexical order,
  with eight pairs per bind group starting at group 1. `gl_FragData` uses
  constant output indices. Distinct attachment names express ping-pong storage.

Legacy uniform arrays and blocks, unsupported sampler helper shapes, dynamic
draw-buffer indices, and unsupported built-ins and extensions produce conversion
errors. Imported host, resource and interface names must be distinct. Uniform
members retain GLSL lexical scoping in functions. The host supplies compatibility
matrix values, camera conventions, textures and pass execution. The manifest
specifies draw-target routing, the selected stages and external resources.

The original `pack-final` ABI remains unchanged and intentionally limited. General
imports use a separate ABI and cannot be installed as an Oxide final-v1 artifact.

The authored fixture in `examples/shaderpack` demonstrates terrain MRT followed by
composite lighting. Create a ZIP without adding game assets:

```sh
python3 - <<'PY'
from pathlib import Path
from zipfile import ZipFile
root=Path('examples/shaderpack')
Path('.local').mkdir(exist_ok=True)
with ZipFile('.local/owned-pack.zip','w') as archive:
    for path in sorted((root/'shaders').iterdir()):
        archive.write(path,path.relative_to(root))
PY
cargo run --locked -p prism-cli -- pack-import .local/owned-pack.zip examples/shaderpack/manifest.json .local/imported-pack
```

The destination must not exist. All WGSL outputs and the execution/uniform/binding
manifest are staged together, then published as one directory. Failure publishes
nothing. The example manifest documents the JSON schema; values under `defines`
are strings. Output files use generated numeric names, independent of pack paths.

## Standalone rendering

The default demo generates a 32x32 heightfield (6,144 vertices), smooth analytic
normals and an original checker texture. Separate camera/light transforms drive a
depth shadow pass, three-attachment G-buffer (albedo, normal, world position), HDR
deferred lighting and tone mapping/gamma post-processing. Pass order uses Prism's
scheduler. The post pipeline and bindings are owned by `LiveGraphics`; uniforms use
uploadable buffers. The original planar shadow fixture remains a regression test.

```sh
cargo run --locked -p prism-demo -- .local/deferred-terrain.ppm vulkan
cargo test --locked -p prism-demo -- --ignored --nocapture --test-threads=1
```

The GPU suite checks localized shadows, a visible post-processing change, unaligned
readback widths and transactional failed GPU reload followed by a corrected edit.
It is headless and deterministic. There is no surface dependency, render engine,
temporal history, general render-graph allocator or Minecraft asset dependency.
