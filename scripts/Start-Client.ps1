# Flight uses profile permissions and in-game bindings; --fly is removed.
[CmdletBinding()]
param(
    [string] $Assets,
    [string] $Server,
    # Without one the game asks for it.
    [string] $Username,
    [string] $Sounds,
    [switch] $Mute,
    [switch] $DebugBuild,
    # Release speed with shader packs (the `shaders` profile).
    [switch] $Shaders,
    [switch] $ShowFps,
    [string] $FrameLog,
    [switch] $EntityPreview,
    [long] $Seed = 173,
    [ValidateRange(0, 4)][int] $Radius = 2,
    [switch] $PreviewColors,
    [string] $Snapshot
)

$ErrorActionPreference = 'Stop'
$projectRoot = Split-Path -Parent $PSScriptRoot
$clientArguments = @('--seed', $Seed.ToString(), '--radius', $Radius.ToString())
if ($Username) { $clientArguments += @('--username', $Username) }
if ($Sounds) { $clientArguments += @('--sounds', $Sounds) }
if ($Mute) { $clientArguments += '--mute' }
if ($ShowFps) { $clientArguments += '--fps' }
if ($FrameLog) { $clientArguments += @('--frame-log', $FrameLog) }
if ($Assets) { $clientArguments += @('--assets', $Assets) }
if ($Server) { $clientArguments += @('--server', $Server) }
if ($EntityPreview) { $clientArguments += '--entity-preview' }
if ($PreviewColors) { $clientArguments += '--preview-colors' }
if ($Snapshot) { $clientArguments += @('--snapshot', $Snapshot) }

Push-Location -LiteralPath $projectRoot
try {
    $cargoArguments = @('run', '--locked', '-p', 'oxide-client')
    if ($Shaders) { $cargoArguments += '--profile=shaders' }
    elseif (-not $DebugBuild) { $cargoArguments += '--release' }
    & cargo @cargoArguments -- @clientArguments
    if ($LASTEXITCODE -ne 0) { throw "Oxide exited with code $LASTEXITCODE." }
} finally {
    Pop-Location
}
