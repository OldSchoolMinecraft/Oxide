# Solas 3.9 / Noble 1.9.9 implementation and acceptance plan

Status: incomplete. Neither pack has full runtime compatibility. A preprocessed
stage, compiled stage or final filter is not pack compatibility. Linux/Vulkan is
the implementation target; Windows/DX12 is excluded. A later user request authorizes debug-only UI controls.

## Boundaries

Prism core/compiler/runtime/GPU APIs stay independent of Minecraft. Pack naming,
profiles, legacy interfaces, properties, uniforms and material conventions belong
in `prism-minecraft`. Oxide owns scene submission, Beta world data, texture atlases,
current/previous transforms, reset events and normal-renderer fallback. Keep wgpu,
Naga and their GPU dependency families at the shared 30.0.1 versions. Never publish
a candidate pipeline until every required stage/resource is validated. Failure
must preserve the active bundle or normal rendering.

## Incremental work and gates

1. **Pack resolution (in progress).** Read the user's archives without extraction;
   inherit profiles, edit source options (including commented boolean defines and
   OptiFine constants), evaluate conditional properties, discover dimension program
   sets, number passes numerically, order compute variants before raster, and
   resolve geometry fallbacks. Inventory every enabled stage's preprocessed
   declarations, extensions and builtins. Preserve unsupported conditions and
   diagnostics, including malformed pack property names; do not silently repair
   them. Typed image/SSBO/raw-texture property declarations and comment-directive candidate reporting are present. Active DRAWBUFFERS/RENDERTARGETS comment routing now follows macro conditions and
   includes, with original source locations. Other loader constants, complete option
   recognition/validation, custom expressions and macro expansion source maps remain open.
2. **GPU contracts and execution (in progress).** Integer/float target compatibility,
   typed MRT import and additional formats are present. Next: dimensioned textures,
   raw texture loading and mip chains.
   Implement shadow/depth-only and graphics/compute execution with SSBO/image
   bindings, load/clear state, persistent allocations, explicit per-pass main/alt
   flips and frame history. Compute image writes do not imply raster buffer flips.
   Verify hazards and device requirements before installing a pack.
3. **Solas conventional pipeline.** Lower all active legacy stage interfaces,
   samplers (including function parameters), texture matrices, MRT routing and
   host uniforms. Submit terrain, entities, particles, sky, weather, translucent
   water and hand geometry at their correct points around deferred. Supply shadow
   rendering, pack lighting, volumetrics, transparency, reflections, postprocessing
   and temporal data. A deliberately reduced configuration can be a milestone;
   it is never full compatibility for the default or higher profiles.
4. **Solas voxel lighting.** Implement integer voxel storage plus persistent 3D
   flood-fill images and shadowcomp compute. Verify voxel coordinates, camera-grid
   movement and volume borders against reference captures. Beta version guards
   disable this code in the unmodified pack; a deliberate compatibility policy and
   tested macro environment are necessary before enabling it for Beta content.
5. **Noble.** Implement required SSBO/compute features, exposure and illuminance
   buffers, prepare/composite compute, raw 3D cloud textures, integer packed
   Gbuffers, all declared target formats/scales, persistent temporal resources,
   atmosphere, clouds, AO/reflections/refractions and remaining post effects.
6. **Acceptance.** Compile/link every enabled graphics pair and compute variant for
   each supported dimension/profile and retain exhaustive per-stage diagnostics.
   Compare fixed seed/time/weather/camera captures against Iris/OptiFine using the
   same pack bytes, settings, material textures, resolution and documented host
   environment. Record image metrics and visual inspection, not just compilation.

## Controlled scene matrix (not yet run for full packs)

- Opaque/cutout terrain and emissive materials; sun/moon rotation and moving shadows.
- Water above/below surface, overlapping transparency, particles, entities and hand.
- Camera translation/rotation, stationary convergence, disocclusion and teleport.
- Day/night, rain/thunder, dimension changes and underwater state transitions.
- Non-aligned viewport sizes, resize, minimized windows and restoration.
- History invalidation after reload/world change/camera cut; no stale previous data.
- Invalid source, missing assets, incompatible resources, out-of-budget allocations
  and required-feature rejection preserve the old bundle/normal renderer.

Keep native captures and pack-derived shader text in ignored local storage.
Third-party pack assets remain in the user's archives; no redistribution is needed
for this work. The Rust implementation and synthetic fixtures are independent.

## Beta limitations and optional integrations

Beta has no End dimension, modern block states, modern biome/category IDs,
modern entities/items, enchantment glint, modern PBR textures or modern material
registries. Do not substitute modern names for Beta numeric IDs without an explicit
mapping. Beta light levels, terrain normals/tangents/midpoints, atlas coordinates,
AO and material IDs must be provided from actual mesh/world data. Entity/item
mappings and held-light values need explicit Beta tables. Modern-only uniforms
must have documented semantics/availability; invented world state is unacceptable.
Distant Horizons, Voxy, Vivecraft, physics/ocean mods and other optional integrations
are unsupported. Do not advertise their macros/features. End shaders can be
inspected offline but cannot establish Beta runtime acceptance.

## Evidence

The initial source tree has an explicit graphics-manifest importer, a restricted
single-final converter and an Oxide final-v1 experiment. It does not execute a full
pack. `pack-plan` adds an offline inventory; its `preprocessed-only` status explicitly
means not compiled, linked, bound, executed or visually compared. This report does
not authorize the host to run unsupported stages. Full pipeline captures and
Iris/OptiFine comparisons remain outstanding.

Reference semantics: [Iris program ordering](https://shaders.properties/current/reference/programs/overview/),
[geometry fallbacks](https://shaders.properties/current/reference/programs/gbuffers/),
[profiles](https://shaders.properties/current/reference/shadersproperties/shader_settings/),
[buffer flipping and rendering properties](https://shaders.properties/current/reference/shadersproperties/rendering/).

## Importer increment validation — 2026-11-20

- Prism workspace tests passed (including profile/conditional/resource planning,
  geometry fallbacks, typed integer MRT import and rejection of scalar mismatches).
  The CLI additionally tests profile selection followed by explicit overrides and
  rejection without publishing output. Targeted strict Clippy and workspace format
  checks pass. The existing DXC/GPU tests remain ignored in the device-free run.
- Local Solas HIGH, Beta macros: 142 standard stage files preprocessed, three
  disabled by resolved pack properties, 18 unrecognized Colorwheel integration
  files listed separately. The malformed `program.world0/deferred..enabled` key is
  preserved without silently interpreting it as a valid program toggle. The report
  is `.local/shaderpack-tests/solas-high-plan.json`.
- Local Noble MEDIUM, Beta macros plus an explicitly requested `IS_IRIS=1` inspection
  environment: 346 stage files preprocessed. Required features are `SSBO` and
  `COMPUTE_SHADERS`; buffer bindings 0/1 require 4/176 bytes. Five texture property
  bindings include raw 3D resources. This inspection environment is not an Oxide
  runtime capability claim. Report: `.local/shaderpack-tests/noble-medium-iris-plan.json`.
- All statuses above mean source preprocessing only. No enabled program set has
  been fully compiled/linked/executed or compared with Iris/OptiFine by this increment.
- Oxide CPU workspace suite: 436 passed, 84 ignored. Its existing Vulkan renderer
  suite: 58 passed, two failed (`entity_lighting_world_occlusion_and_animation_captures`
  and `nameplates_keep_depth_against_clouds`), matching the failures previously
  recorded in Oxide's PRISM_EXPERIMENT.md. Oxide formatting and strict Clippy still
  fail in existing files. This increment changes no Oxide runtime Rust code.

Input SHA-256 values (archive bytes):

- Solas: `e207c3c7e2ca572457e03b998dbfa383fb1251324ad78ea7b7faee90b533d748`
- Noble: `1bf8e45454dd72817507f37d6ea2a03b140e6e8a493d96db498797e431d0aae1`

## Debug preview increment

Oxide now exposes Video Settings shader controls only with debug assertions. Prism `pack-preview` attempts every standard Overworld program, exports eligible image passes with explicit input routing/mipmap requirements and records all blocked programs. Oxide executes the complete exported graph transactionally; local Solas composite13 (offscreen bloom branch) and final run on Vulkan. Native LDR scene aliases are explicit approximations; full world/material/HDR/compute/history and effect-combination integration remain open. See Oxide docs/DEBUG_SHADERS.md. This advances testing infrastructure and limited fullscreen execution, not the full compatibility gates.


## Conventional-pipeline prerequisites — 2026-11-20

`prism-minecraft` now resolves active `DRAWBUFFERS` (decimal digits 0–9) and
`RENDERTARGETS` (comma-separated indices 0–15) in fragment output-location order.
It evaluates comments through an inspection-only preprocessing pass; includes,
source defines and inactive conditions use the shader environment. Original
path/line provenance is retained. The last active comment controls the route,
following Iris precedence. Malformed targets in that route fail explicitly.
Raw directive candidates remain a separate audit;
`pack-plan` adds resolved `draw_buffers`, without claiming shader validation.
The syntax follows the Iris reference for [DRAWBUFFERS](https://shaders.properties/current/reference/constants/drawbuffers/)
and [RENDERTARGETS](https://shaders.properties/current/reference/constants/rendertargets/).

Both the explicit graphics importer and final/preview adapter lower named,
read-only scalar `sampler2D` function parameters to separate textures/samplers.
Forwarding, prototypes and multiple sampler parameters work. Arrays, out/inout
samplers, arbitrary sampler expressions and overloads with conflicting sampler
positions remain rejected. This is a supported subset, not complete GLSL interface
lowering. Texture dimensionality, comparison/integer samplers and host schemas
still need implementation.

Preview export uses the resolved routes to invalidate blocked producer outputs;
unknown routing discards earlier non-native intermediates. It also retains final
explicit-LOD mipmap requirements and compares vertex/fragment UV interfaces by
tokens. Oxide reports disabled counts separately and rejects device-limit resize
requests before replacing graph images/bindings. Synthetic end-to-end GPU tests
exercise sampler forwarding and conditional routing through conversion and native
execution, checking pixel equality and odd-size resize. These checks do not test
full-pack lighting, materials, shadows or temporal behavior.

Solas still exports only composite13 and final in the Beta preview. Composite13
remains offscreen; final reads the native scene. Noble remains blocked. No version
macros were raised to enable Solas voxel lighting, and no unsupported integration
macros or invented world data were supplied. Full conventional rendering, voxel
lighting, Noble execution and controlled Iris/OptiFine comparisons remain open.
No reference comparison was performed; no Iris/OptiFine installation was found in
the checked local launcher locations.

Preview diagnostics also record each output alias and whether the executed pass
contributes to the final image. Offscreen branches still execute; Oxide displays
their count separately from disabled and blocked programs.


Validation: workspace/all-target tests passed (53 passed, 4 ignored); workspace
format and strict all-feature Clippy passed. The importer/CLI subset passed again
after the final diagnostics changes. Solas HIGH inspection retains 142
preprocessed-only and three disabled stage files, with 65 resolved fragment
routes. Noble MEDIUM with explicit IS_IRIS inspection retains 346 preprocessed-only
stages and 166 resolved fragment routes. No stage was promoted to runtime
compatibility by these reports. Logs are `.local/compat-*`, and inventories are
`.local/shaderpack-tests/compat-{solas-high,noble-medium}.json`.

Oxide's CPU suite passed 437 tests; targeted shader Vulkan tests passed three
cases, including actual local Solas and the owned synthetic helper/routing ZIP.
Release-test compilation passed. The broad renderer suite returned 58 passed and
the same two previously documented entity/nameplate failures; existing Oxide
format/strict-Clippy debt remains outside these changes. No actual Iris/OptiFine
comparison was performed.

## Pack configuration increment - 2026-11-21

Continued option screens retain advertised source options. Boolean constant
settings accept CLI/profile true/false switches; numeric property conditions use
0/1 values. `PackSettings::shader_environment()` removes source-edited option
names from host defines and is used by preview, plan and explicit import. The
source edits therefore remain authoritative when a host definition overlaps.
Exact root stage inventory is separate from dimension override selection, so a
world0 directory cannot hide the root stages from the plan.

`Shaderpack::loader_constants` and program inspection resolve active recognized
loader constants, including block-comment declarations, through macro conditions
and includes. Reports retain original file/line, expanded expression, typed scalar
value or symbolic format name, and an explicit unresolved status. Bounded scalar
arithmetic supports prior recognized loader constants; unsupported functions,
vectors, unknown names, invalid arithmetic and excessive nesting remain unresolved.
The renderer does not yet consume these full-pack settings. Duplicate/conflict
policy, all loader aliases, complete option validation and custom uniform
expressions remain open; the pack-resolution gate is not complete.

Validation: workspace/all-target tests passed 60 tests with four ignored; workspace
format and strict all-feature Clippy passed. Local Solas default/HIGH at Beta
10703 each yield 145 stage entries (142 preprocessed, three disabled), no inspection
blockers, and 776 resolved recognized constants across 24 distinct names. Repeated
per-stage settings are not distinct pack options. Reports are under ignored
`.local/prism-todo/`; logs are `.local/prism-todo-*.log`. Native Hydra preview tests
passed three GPU tests; full pack rendering/reference acceptance remains open.


## Loader configuration follow-up

Prism discovers an option when an annotated single-line invocation expands to
one top-level scalar declaration. Options preserve the invocation's location
and use the same validation and substitution path as direct declarations.

`pack-plan` reports active legacy shadow, weather and color-format comments.
It groups canonical pack constants from enabled fragment stages by source
directory, preferring a modern declaration over its legacy comment counterpart
in the same fragment. Each report records agreement or conflict with origins,
and names fragment stages that could not be inspected. Compute dispatch and
per-pass color mipmaps remain in each stage's inventory. Resolving conflicts
according to renderer load order and applying property overrides remain open.
[OptiFine fragment settings](https://github.com/sp614x/optifine/blob/master/OptiFineDoc/doc/shaders.txt)
[Iris routing precedence](https://github.com/IrisShaders/Iris/blob/1.21.1/common/src/main/java/net/irisshaders/iris/shaderpack/properties/ProgramDirectives.java).
