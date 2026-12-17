# Shaderpack conversion and Oxide experiments

## Scope of this slice

Prism now shares **wgpu 30.0.1 and Naga 30.0.1** with Oxide, including the locked
wgpu-core/hal/types/naga-bridge and naga-types packages. There is no engine source
or build dependency in Prism. `prism-backend-wgsl` emits device-free WGSL to support
artifact exchange as well as shared-version IR consumers. The IR cache namespace
was advanced for the compiler upgrade. Naga 30.0.1's GLSL-only feature combination
fails to compile its default interpolation helper; `prism-parser` enables
`wgsl-in` as the upstream feature-gating workaround. Test package-only builds as
well as workspace builds, which can otherwise hide missing feature dependencies.

The optional `prism-minecraft::shaderpack` adapter (`shaderpacks` crate feature,
enabled by the CLI) reads a local ZIP in memory,
indexes its unique `shaders/` root, resolves root-relative and relative includes,
evaluates preprocessor macros, and conservatively converts a **single final
fragment** to Prism's existing GLSL 450 dialect. This is the beginning of an
import/report tool, not a complete shaderpack renderer. Final is an image pass at
the end of the Iris pipeline ([Iris reference](https://shaders.properties/current/reference/programs/final/)).
No terrain, shadow, composite or history passes from the pack run in this slice.

The converter supports one vec2 varying, one scene `sampler2D`, viewport uniforms
(`viewWidth`, `viewHeight`, `aspectRatio`, `viewSize`, `pixelSize`), ordinary
functions/math, legacy texture calls, and one legacy/explicit color output.
It splits the scene sampler into texture and sampler bindings, supplies a uniform
block and explicit interface locations, initializes the output and forces alpha
opaque for the final backbuffer. The caller must provide an image already suitable
for that final pass; compiling it does not recreate the pack's preceding effects.

Unsupported host uniforms, extra input textures, sampler function parameters,
multiple outputs, draw-buffer arrays, depth outputs and active extensions fail
explicitly. Unknown preprocessor environment macros follow GLSL's undefined-macro
rules; reports record the supplied environment. The original `__VERSION__` is
provided during preprocessing. No missing scene data is fabricated.

ZIP limits: 8192 entries, 2 MiB per text source, 64 MiB total text; expansion limits:
32 levels and 8 MiB. Traversal, duplicate paths/roots and cycles are rejected.
Nothing is extracted. Conditional include activity uses the GLSL macro engine;
inactive includes need not exist. Active include cycles and macro-generated
include names remain unsupported.
Compilation cost/GPU execution are not sandboxed by these source-size limits.

## Commands

From Prism:

```sh
cargo run --locked -p prism-cli -- pack-report '/path/to/pack.zip' --output .local/pack-report.json
cargo run --locked -p prism-cli -- pack-final '/path/to/pack.zip' final.fsh .local/final.wgsl --glsl .local/final.glsl --preprocessed .local/active.glsl --define MC_VERSION=12000
cargo run --locked -p prism-cli -- compile examples/shaders terrain.frag frag --target wgsl --output .local/terrain.wgsl
```

`pack-report` inventories the archive and attempts final fragments in the root and
world directories. Each result distinguishes a successful isolated compilation
from a blocker and includes its compilation phase. An archive report can succeed
while every program is blocked: inspect the `programs` statuses. `pack-final`
exits unsuccessfully and does not replace the WGSL artifact if conversion or
compilation fails. `--glsl` and `--preprocessed` are explicit diagnostic exports;
they may be written before a later compilation failure. Keep local pack-derived
sources/artifacts with their original packs, outside tracked source files.

## Local results (Linux Vulkan)

Local reference archives under `~/.local/share/hydra-client/shaderpacks` were read
without modification. The test environment used `MC_VERSION=12000` and
`MC_RENDER_QUALITY=1.0`; other shader settings retained pack defaults. The version
override exercises Solas sharpening; it does not identify Oxide as Minecraft 1.20.

| Archive | Final fragments | Result |
| --- | --- | --- |
| Solas Shader V3.9_OPTIFINE.zip | root, world1 | Compiled to validated IR and WGSL |
| Solas Shader V3.9_OPTIFINE.zip | world-1 | Blocked: separate `shadowtex0` input |
| Noble v1.9.9.zip | world-1, world0, world1 | Blocked: unsupported `vec3 sunVector` host uniform |
| Nostalgia_v5.1_IRIS.zip | world-1, world0, world1 | Blocked: unsupported `int hideGUI` host uniform |

These are the **first reported blockers**, not an exhaustive list or evidence that
supplying that single uniform would make the other packs work. Reports and derived
Solas code are in ignored `.local/shaderpack-tests/`. No pack implementation or
third-party shader fixture is included in this repository.

The converted Solas root final was executed inside Oxide's real offscreen terrain
renderer on an NVIDIA RTX 3050. Its sharpening changed 1900 of 64000 pixels in the
320x200 deterministic preview. The native renderer saved baseline and processed
PNGs under Oxide's ignored `.local/screenshots/prism/`. This verifies this isolated
filter on an Oxide scene; it is **not** full Solas lighting/shadow compatibility.

Oxide's developer-only `experimental-prism` feature consumes the artifact through
`OXIDE_PRISM_FINAL`. It adds no menus, settings, automatic ZIP discovery or persisted
selection. A normal build ignores the experiment. WGSL artifacts use the
`// prism-final-v1` marker, fragment entry `main`, location 0 vec2 input and RGBA
output, group 0 bindings 0 (scene), 1 (filtering sampler), 2 (16-byte viewport).
The fullscreen vertex preserves image orientation. The pass runs after the world,
hand/overlays and stereo composite, before HUD/crosshair. Initial failures keep
normal rendering; replacement validation completes before the active pass changes.
The experiment currently requires non-sRGB RGBA8/BGRA8 targets and LDR input.
Resize rebuilds the intermediate attachment and bindings. File watching and complete
shaderpack pipeline execution are future work.

From Oxide's source checkout:

```sh
OXIDE_PRISM_FINAL=/absolute/path/to/final.wgsl cargo run --locked -p hydra-client --features experimental-prism -- --graphics-backend vulkan --preview-colors --mute --radius 0 --width 320 --height 200 --snapshot .local/screenshots/prism/client-final.png
PRISM_TEST_FINAL=/absolute/path/to/final.wgsl cargo test --locked -p hydra-client --features experimental-prism renderer::prism_tests -- --ignored --nocapture --test-threads=1
```

The local-pack test expects an effect that changes the image (Solas sharpening was
used). The synthetic contract test checks pixel-exact identity, inversion, failure
rollback, resize and HUD isolation, without pack files or game assets.

## Next work

Expand uniform/texture reflection and perform a complete active-resource report;
prune unreachable library declarations safely before accepting more final filters.
Add genuine host uniform providers, sampler-parameter lowering and accurate
coordinate/color-space contracts. Then design an explicit multi-pass pack manifest
with attachment formats/history and terrain vertex semantics. Keep this experiment
out of UI until pack-level rendering and safe pipeline reload are verified.
Windows/DX12 validation is owned by a separate developer and was not pursued here.


The later foundation checklist adds an **explicit manifest importer** for supported
terrain/composite/final stage pairs, typed host uniforms, terrain attributes,
multiple textures and MRT outputs. See [the completion guide](FOUNDATION_COMPLETION.md)
and `examples/shaderpack/manifest.json`. This is a separate ABI from the restricted
final-v1 artifact above; it does not make Oxide execute a complete shaderpack.
The conditional-loader Solas final was rerun successfully in Oxide (1,900/64,000
pixels changed), with five active file dependencies. Final-v1 blockers for Noble,
Nostalgia and the Solas Nether program remain explicit.

## Full-pack work: offline planning increment

`pack-plan PACK.zip [--profile NAME] [--option NAME=VALUE] [--define NAME=VALUE]
[--output plan.json]` resolves inherited profiles, source option edits, conditional
properties/continuations and exact dimension program sets. Booleans use
`--option FOG=true` / `--option FOG=false`. Numeric/constant values use their GLSL
literal spelling. Host macros are separate from source options; no Iris/mod feature
macros are supplied automatically. Profiles apply before explicit option overrides.
Only options advertised by pack screens/sliders/profiles are recognized when
shaders.properties is present; complete shader-option language support remains open.
When active declarations disagree about a shared option, the plan lists the name
under `stage_local_options` and each stage retains its shipped declaration.

Plans sort numbered programs numerically, group compute variants before raster
stages, retain per-stage diagnostics and source dependencies, report active GLSL
declarations/extensions/builtins, and list unrecognized stage files separately.
Geometry program ordering is host-driven, not alphabetical. Root shaders use the
world0 qualifier for conditional program properties. The API also provides explicit
dimension selection and geometry fallback resolution.

Image/SSBO/raw texture property declarations are typed, with format strings retained
for adapter validation. Properties and computed uniform expressions are preserved;
they are not evaluated as host values. Commented buffer-format constants and
DRAWBUFFERS/RENDERTARGETS annotations are reported as unresolved loader-directive
candidates because GLSL preprocessing alone discards them. Standard source inspection
must not treat these as absent resource requirements. Unrecognized properties remain
in the report; their presence does not imply implemented behavior.

Portable target contracts and the explicit graphics importer now distinguish float,
unsigned and signed integer outputs. Explicit location-qualified vec4/uvec4/ivec4
outputs and legacy MRT outputs use attachment scalar types. Additional portable
formats have exact wgpu mappings; actual adapter features/usages remain backend
validation. Integer samplers, automatic pack manifests and full runtime execution
are still missing. No new pack assets or derived pack source are distributed.

See [the full plan](SOLAS_NOBLE_PLAN.md) for implementation ordering, Beta limitations,
unsupported optional integrations and the outstanding reference-scene matrix.

Explicit `pack-import` manifests may also provide a root `profile` string and/or `options` object (JSON booleans or GLSL literal strings). Profile expansion and explicit option overrides run before compiling every manifest stage. This does not infer attachments, pass scheduling, property semantics or host resources from the pack; the explicit manifest remains required.

Explicit graphics manifests can declare `clip_space` per pass. `native` is
the default. `opengl` converts vertex clip depth from OpenGL's range to
WebGPU's range. `opengl_offscreen` also flips clip Y for intermediate textures
that use GL-style UVs. The host accounts for the resulting winding when choosing
culling. An optional `alpha_cutoff` in [0, 1] applies GL_GREATER to the alpha of
the first floating color output.

The export reports vertex attributes and `gpu_bindings` with the shader stages
that declare each slot. For comparison LODs, bind the named depth attachment in
the texture slot, with only the specified `mip_level` exposed when present.
A positive literal LOD uses that level's view and the original comparison
sampler. The host allocates and populates the levels. Fractional and dynamic
comparison LODs are rejected by this importer.


## Debug native-scene multi-pass preview

`prism-cli pack-preview PACK.zip OUTPUT_DIRECTORY` considers standard programs in
the selected dimension and exports eligible fullscreen image passes in numeric order.
Use `--dimension world0|world-1|world1`, `--profile NAME`, and repeated
`--option NAME=VALUE` flags. The default selection is `world0`.
It requires canonical fullscreen vertex semantics, supported viewport uniforms,
no compute/storage/MRT/custom blending work, one available image input and one
unambiguous DRAWBUFFERS output (final is the presentation exception). The generated
`pipeline.json` uses `prism-debug-chain-v1`, explicit predecessor inputs, per-pass
mipmap requirements and a diagnostic for every considered program. Disabled programs
are distinguished from unsupported ones. Diagnostics show the selected source
paths. An active mipmap directive on the sampled color buffer takes precedence
over the explicit-LOD heuristic. A runnable final output is mandatory.

When a final needs unsupported fullscreen vertex work, the preview can use a
recognized color-only tone mapping section from the active fragment source.
SEUS V11 uses this path in its Overworld and Nether variants. The exporter tags
it `tone-mapping-only` and runs the original curve over the native scene with
fixed exposure. The full pack's vertex stage and scene attachments remain part
of the separate full-pipeline contract.

This preview explicitly seeds colortex0/1 from Oxide's ordinary LDR image. Blocked
producers invalidate their outputs; only those two native preview aliases may fall
back to the original scene. It must never be described as reconstructing missing
pack stages or resources. Unknown resources, transforms, lighting, weather and
history are rejected. Loader-directive candidates remain conservative; ambiguous
routing is rejected. Output alpha is opaque. Only a single vec2 fullscreen varying,
scene sampler and floating RGBA output fit this testing ABI.

Solas's default Overworld composite13 and final export successfully. Oxide's debug
graph executes composite13 with generated 2D mipmaps; it remains an offscreen bloom
branch because composite14/15 are blocked. Final samples the native scene preview,
not that uncombined bloom data. Noble remains blocked. The engine validates every
candidate stage before replacing the active graph, supports multiple intermediate
images and rebinding after resize, and draws HUD afterward. Release builds expose
no shader menu. The current conventional, voxel, compute/storage and reference
acceptance work in SOLAS_NOBLE_PLAN.md remains incomplete.


Option-resolution follow-up (2026-11-21): Prism now discovers wildcard screen
options, resolves conditional defaults through active stage includes and host
macros, and rechecks branch activity after overrides. Numeric/boolean option
validation enforces types and menu alternatives while retaining shipped defaults
that a pack omits from its menu. Active duplicate options must agree on defaults,
types and allowed-value sets; internal macros cannot be selected as unadvertised
options. These checks also run before explicit imports publish artifacts.

Wildcard discovery includes numeric declarations with menu annotations and boolean
switches referenced in conditions, while excluding adjacent #ifndef/#define
include guards. Explicitly advertised options remain available for overrides even
when inactive. Inactive overrides must match a declaration in some branch; active
overrides must match each active declaration. Allowed alternatives compare literal
spellings. GLSL signed decimal/octal/hex int32 values and finite float values with
optional f/F suffixes are accepted for typed constants. Discovery does not execute
shader code and ignores #error only in its private probe stream; ordinary stage
inspection/compilation still diagnoses those directives. Discovery is limited to
256 MiB of aggregate expanded source. Libraries are traversed from stage entries;
only library-only indexes use each file as a discovery root. Dimension/stage
variants with conflicting simultaneously discovered defaults fail explicitly.

Validation (2026-11-21): workspace/all-target tests passed 66 tests with four
platform/GPU tests ignored; format and all-feature strict Clippy passed. The
shaderpack module passed 36 tests. Local Solas default/HIGH plans at MC_VERSION=10703
retain 396 options, 145 stage entries (142 preprocessed, three disabled), zero
inspection blockers and 776 resolved loader declarations across 24 names. Logs and
reports are in .local/prism-todo-session/.

Pack planning and explicit import resolve inherited profiles and recalculate
defaults in the branches selected by overrides. Explicit values take precedence
over profile values. The resolver reports missing parents and non-converging
profiles. Continued defines and multiline scalar options retain their physical
line count when edited. Program conditions use macro definitions in effect at
the property declaration. One shared patch of pp-rs supports function-style
macros in conditions for Prism and Naga.

Loader constant inspection now reads the preprocessed token stream with source
locations. Macro-generated declarations use the origin of the macro's const
token. Supported values include vec2, vec4 and ivec3 constructors and selected
numeric functions such as min, max and clamp. Equivalent declarations within
a stage are both retained for provenance. Conflicting declarations, including
legacy aliases of the same buffer or sampler setting, produce diagnostics with
both locations. Full-pack directive precedence and renderer consumption remain
open.
