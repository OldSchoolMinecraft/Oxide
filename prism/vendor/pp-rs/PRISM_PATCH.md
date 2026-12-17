# Prism patch to pp-rs 0.2.1

Sources and license come from the crates.io release. The conditional parser
uses the macro processor's continuation-aware token operation and preserves
actual errors. Iteration replaces recursion when skipping expansion steps.
Two explicit lifetime annotations keep builds clean on current Rust toolchains.

The workspace patches the shared package so Prism and Naga use the same
preprocessor for conditional includes, inspection and direct GLSL compilation.
