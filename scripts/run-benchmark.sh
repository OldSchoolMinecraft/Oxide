#!/usr/bin/env bash
# Builds the optimized client and runs Oxide's standard benchmark (DocOps docs/BENCHMARK.md).
# Each run writes one JSON record; exit code 2 from the client means the record is invalid.
# Usage: scripts/run-benchmark.sh [--runs N] [--output-directory DIR]
#        [--graphics-backend auto|vulkan|dx12|metal|opengl] [--assets PATH]
#        [--profile release|shaders|dev] [--shaders PACK] [--view CHUNKS] [--flight]
#        [--lights] [--shot] [--mod FOLDER] [--engines COUNT] [--engines-idle]
# --engines sets out so many of BuildCraft's engines, from mods/buildcraft or --mod's folder.
# --shaders needs a profile with shader packs: shaders (release speed) or dev.
set -euo pipefail
project_root=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)
cd -- "$project_root"

runs=1
output_directory=.local/benchmarks
profile=release
client_arguments=()
mod=
engines=
while [[ $# -gt 0 ]]; do
    case "$1" in
        --runs) runs=$2; shift 2 ;;
        --output-directory) output_directory=$2; shift 2 ;;
        --graphics-backend | --assets) client_arguments+=("$1" "$2"); shift 2 ;;
        --profile) profile=$2; shift 2 ;;
        --shaders) client_arguments+=(--benchmark-shaders "$2"); shift 2 ;;
        --view) client_arguments+=(--benchmark-view "$2"); shift 2 ;;
        --flight | --lights | --shot) client_arguments+=("--benchmark-${1#--}"); shift ;;
        --mod) mod=$2; shift 2 ;;
        --engines) engines=$2; client_arguments+=(--benchmark-engines "$2"); shift 2 ;;
        --engines-idle) client_arguments+=(--benchmark-engines-idle); shift ;;
        *) echo "Unknown option: $1" >&2; exit 1 ;;
    esac
done
if ! [[ $runs =~ ^[0-9]+$ ]] || ((runs < 1 || runs > 20)); then
    echo "--runs must be 1 to 20" >&2
    exit 1
fi

[[ -n $engines && -z $mod ]] && mod=mods/buildcraft
[[ -n $mod ]] && client_arguments+=(--mod-dev "$mod")

cargo build --profile "$profile" --locked -p oxide-client
binary_directory=$profile
[[ $profile == dev ]] && binary_directory=debug
mkdir -p -- "$output_directory"
stamp=$(date -u +%Y%m%dT%H%M%SZ)
invalid=0
for ((run = 1; run <= runs; run++)); do
    record="$output_directory/$stamp-$run.json"
    echo "Benchmark run $run of $runs -> $record"
    status=0
    # The guarded expansion keeps an empty array working under set -u in bash 3.2.
    "target/$binary_directory/oxide-client" --benchmark "$record" ${client_arguments[@]+"${client_arguments[@]}"} || status=$?
    if ((status == 2)); then
        invalid=$((invalid + 1))
    elif ((status != 0)); then
        echo "Benchmark run $run failed with code $status." >&2
        exit "$status"
    fi
done
if ((invalid > 0)); then
    echo "Warning: $invalid of $runs runs were invalid; see each record's validity." >&2
fi
