# Language and shaderpack porting

The current language is GLSL 450 using Vulkan resource and interface semantics.
Use `#version 450`, `void main()`, and an explicit stage argument (`vert`, `frag`,
`comp`). Vectors, matrices, arrays, structs, user functions, control flow and the
GLSL math/texture builtins supported by Naga retain GLSL spelling. There is no
custom math ABI or second builtin library. Compute is supported by offline
compilation and demonstrated by `fill.comp`; the GPU helper is graphics-only.

```glsl
#version 450
layout(location=0) in vec3 position;
layout(set=0,binding=0,std140) uniform Camera { mat4 view_projection; } camera;
void main() { gl_Position = camera.view_projection * vec4(position, 1.0); }
```

Resource bindings use `(set,binding)` across all resource kinds; collisions are
rejected. Vertex inputs and fragment outputs require explicit `location`s. Matrices
are column-major; upload std140 uniform blocks explicitly. Rust array aliases do
not add std140 padding (particularly for vec3, mat3 and arrays). API types are
storage helpers, not an automatic layout serialization system.

Textures and samplers are separate resources:

```glsl
layout(set=0,binding=1) uniform texture2D albedo;
layout(set=0,binding=2) uniform sampler linear_sampler;
// In main(): texture(sampler2D(albedo, linear_sampler), uv)
```

Depth comparisons use a `texture2D` plus `samplerShadow` and `sampler2DShadow`.
Uniforms go in blocks; loose legacy OpenGL uniforms and combined sampler uniforms
require explicit porting. The examples exercise both ordinary and shadow sampling.

`#include "relative/path.glsl"` resolves relative to the including file, confined
to the configured canonical shader root. Absolute paths, escape through `..` or
symlinks, cycles, depth >= 32, and output > 4 MiB fail. Included files should omit
`#version`. Conditional activity is evaluated with the GLSL preprocessor before
opening each include; inactive includes need not exist. Use
`load_with_options(path, &options)` to pass the same defines as compilation.
Include guards do not break recursive loader cycles. Macro-generated include paths, angle includes and separate linking
are unsupported. Expanded lines retain original file/line mappings for diagnostics;
macro expansion may make a reported location less precise.

Use `ParseOptions::defines` or repeated CLI `--define NAME=VALUE` options for
compile-time configuration. These are cache-distinct variants, not native Vulkan
specialization constants or DX12 root constants.

## Porting Iris/OptiFine packs

1. Pick the pack's vertex/fragment pair for one pass and expand pack-specific
   configuration/includes. Resolve feature macros deliberately.
2. Replace fixed-function inputs (`gl_Vertex`, legacy matrices, `gl_FragData`,
   etc.) with explicitly located interfaces and uniform blocks.
3. Split combined texture/sampler declarations and assign explicit bindings.
4. Define the application's coordinate/depth convention and verify transforms.
   Modern Vulkan/DX12 clips use zero-to-one depth; legacy OpenGL assumptions need
   adjustment. Naga's backends handle target clip-space transformations; do not
   silently apply a second Y/depth adjustment in an engine adapter.
5. Supply pass textures, history, draw buffers and host uniforms through an adapter.
   `prism-minecraft` provides typed host packing and an explicit manifest importer
   for a supported terrain/composite subset. See [the API guide](FOUNDATION_COMPLETION.md).
6. Compile both targets and test images; source validation alone does not prove
   lighting, shadows or shaderpack compatibility.

Prism does not ship shaderpacks, Mojang sources, assets or a general GLSL 120
rewriter. Unsupported GLSL extensions/features return compiler diagnostics.

## Offline HLSL binding ABI

Naga 30 emits sampler heaps and sampler index buffers. Regular resources use
register = binding, space = group; groups 254 and 255 are reserved. Standard and
comparison sampler heaps use s0 in spaces 254 and 255. Each sampler-using group has
an index buffer at b[group], space254; entries are indexed by the original sampler
binding number. Native DX12 consumers must implement this ABI. wgpu's runtime
integration handles its own corresponding bindings and compilation. Offline HLSL
is not a promise of a manually created root signature or a direct artifact loader.

A conservative local ZIP final-pass adapter now exists; see [shaderpack experiments](SHADERPACK_EXPERIMENTS.md) for supported rewrites and explicit limits.
