param([switch]$Gpu, [string]$Dxc = "")
$ErrorActionPreference = "Stop"
Push-Location (Join-Path $PSScriptRoot "..")
try {
    cargo fmt --all -- --check
    if ($LASTEXITCODE -ne 0) { throw "cargo fmt failed" }
    cargo test --locked --workspace --all-targets
    if ($LASTEXITCODE -ne 0) { throw "cargo test failed" }
    cargo clippy --locked --workspace --all-targets --all-features -- -D warnings
    if ($LASTEXITCODE -ne 0) { throw "cargo clippy failed" }
    if ($Gpu) {
        cargo test --locked -p prism-demo -- --ignored --nocapture --test-threads=1
        if ($LASTEXITCODE -ne 0) { throw "Vulkan readback test failed" }
    }
    if ($Dxc) {
        $previous = $env:PRISM_DXC
        try {
            $env:PRISM_DXC = $Dxc
            cargo test --locked -p prism-cli --test pipeline dxc_output -- --ignored --nocapture
            if ($LASTEXITCODE -ne 0) { throw "DXIL test failed" }
        } finally { $env:PRISM_DXC = $previous }
    }
} finally { Pop-Location }
