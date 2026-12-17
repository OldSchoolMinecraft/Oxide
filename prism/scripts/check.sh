#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
gpu=false
dxc=""
while (($#)); do
    case "$1" in
        --gpu) gpu=true; shift ;;
        --dxc) dxc="${2:?--dxc requires an executable path}"; shift 2 ;;
        *) echo "usage: $0 [--gpu] [--dxc PATH]" >&2; exit 2 ;;
    esac
done
cargo fmt --all -- --check
cargo test --locked --workspace --all-targets
cargo clippy --locked --workspace --all-targets --all-features -- -D warnings
if "$gpu"; then
    cargo test --locked -p prism-demo -- --ignored --nocapture --test-threads=1
fi
if [[ -n "$dxc" ]]; then
    PRISM_DXC="$dxc" cargo test --locked -p prism-cli --test pipeline dxc_output -- --ignored --nocapture
fi
