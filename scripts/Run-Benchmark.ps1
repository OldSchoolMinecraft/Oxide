# Builds the optimized client and runs Oxide's standard benchmark (DocOps docs/BENCHMARK.md).
# Each run writes one JSON record; exit code 2 from the client means the record is invalid.
[CmdletBinding()]
param(
    [ValidateRange(1, 20)][int] $Runs = 1,
    [string] $OutputDirectory = '.local/benchmarks',
    [ValidateSet('auto', 'vulkan', 'dx12', 'metal', 'opengl')][string] $GraphicsBackend,
    [string] $Assets,
    # release, or shaders (release speed with shader packs), or dev.
    [ValidateSet('release', 'shaders', 'dev')][string] $BuildProfile = 'release',
    # A shader pack (ZIP or folder) to load: needs the shaders or dev profile.
    [string] $Shaders,
    [int] $View,
    [switch] $Flight,
    [switch] $Lights,
    [switch] $Shot,
    # A mod folder to run, and so many of BuildCraft's engines set out (from mods/buildcraft
    # unless Mod names another), standing idle with EnginesIdle.
    [string] $Mod,
    [ValidateRange(-1, 324)][int] $Engines = -1,
    [switch] $EnginesIdle
)

$ErrorActionPreference = 'Stop'
$projectRoot = Split-Path -Parent $PSScriptRoot
Push-Location -LiteralPath $projectRoot
try {
    & cargo build --profile $BuildProfile --locked -p oxide-client
    if ($LASTEXITCODE -ne 0) { throw "Build failed with code $LASTEXITCODE." }
    $binaryDirectory = if ($BuildProfile -eq 'dev') { 'debug' } else { $BuildProfile }
    $client = Join-Path $projectRoot "target/$binaryDirectory/oxide-client.exe"
    New-Item -ItemType Directory -Force -Path $OutputDirectory | Out-Null
    $stamp = (Get-Date).ToUniversalTime().ToString('yyyyMMddTHHmmssZ')
    $invalid = 0
    for ($run = 1; $run -le $Runs; $run++) {
        $record = Join-Path $OutputDirectory "$stamp-$run.json"
        $clientArguments = @('--benchmark', $record)
        if ($GraphicsBackend) { $clientArguments += @('--graphics-backend', $GraphicsBackend) }
        if ($Assets) { $clientArguments += @('--assets', $Assets) }
        if ($Shaders) { $clientArguments += @('--benchmark-shaders', $Shaders) }
        if ($View) { $clientArguments += @('--benchmark-view', $View.ToString()) }
        if ($Flight) { $clientArguments += '--benchmark-flight' }
        if ($Lights) { $clientArguments += '--benchmark-lights' }
        if ($Shot) { $clientArguments += '--benchmark-shot' }
        if ($Engines -ge 0) {
            if (-not $Mod) { $Mod = 'mods/buildcraft' }
            $clientArguments += @('--benchmark-engines', $Engines.ToString())
        }
        if ($Mod) { $clientArguments += @('--mod-dev', $Mod) }
        if ($EnginesIdle) { $clientArguments += '--benchmark-engines-idle' }
        Write-Host "Benchmark run $run of $Runs -> $record"
        & $client @clientArguments
        if ($LASTEXITCODE -eq 2) { $invalid++ }
        elseif ($LASTEXITCODE -ne 0) { throw "Benchmark run $run failed with code $LASTEXITCODE." }
    }
    if ($invalid -gt 0) { Write-Warning "$invalid of $Runs runs were invalid; see each record's validity." }
} finally {
    Pop-Location
}
