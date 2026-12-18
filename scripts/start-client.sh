#!/usr/bin/env bash
# Flight uses profile permissions and in-game bindings; --fly is removed.
# Optimized Linux launch; client arguments (including --frame-log) pass through.
# --shaders (first) builds the `shaders` profile: release speed with shader packs.
set -euo pipefail
project_root=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)
cd -- "$project_root"
profile=--release
if [[ ${1-} == --shaders ]]; then
    profile="--profile=shaders"
    shift
fi
exec cargo run "$profile" --locked -p oxide-client -- "$@"
