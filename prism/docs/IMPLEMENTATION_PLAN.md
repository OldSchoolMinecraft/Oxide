# Foundation plan

Inspection: Prism was empty, with no parent AGENTS.md or existing workspace.
Rust 1.98.1, Cargo 1.98.1, Naga 27.0.3 and wgpu 27.0.1 are available locally.
Vulkan exposes an NVIDIA RTX 3050 and llvmpipe. DXC is not installed.
No supported corpus exists for graphify to inspect yet.

1. Establish independent Prism crates and document dependency direction.
2. Parse GLSL 450 with bounded, root-confined includes and compile-time defines;
   delegate full syntax and semantics to Naga rather than inventing a new language.
3. Wrap validated Naga IR; expose reflection and device-free backend compilation.
4. Emit SPIR-V and HLSL, with optional external DXC for actual DXIL.
5. Add content caching, transactional polling reload, pass scheduling and binding
   validation without device or engine dependencies.
6. Exercise real Vulkan rendering in a standalone headless textured-geometry demo.
7. Isolate Minecraft names and conventions in an optional consumer crate.
8. Test failures as well as success, run formatting, tests, Clippy, documentation,
   and GPU readback; record platform limitations and follow-up work honestly.

Each crate must contain working behavior, not empty future scaffolding.


## Remaining-checklist implementation (completed)

Keep Naga/wgpu aligned with Oxide 30.0.1 and leave Windows execution to its owner.
Implement in dependency order: portable layout/stage reflection and pipeline
contracts; conditional includes sharing the GLSL macro engine; bounded compile
worker, atomic disk artifacts and transactional host GPU bundles; explicit typed
Minecraft host/terrain/pass manifests; then real MRT terrain/deferred/post rendering.
Verify success and failure paths offline and with Vulkan readback, rerun the local
Solas artifact in Oxide with no UI, and document supported scope and production
limits. See FOUNDATION_COMPLETION.md and the current ROADMAP.md.
