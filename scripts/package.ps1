# Builds CamDeck and lays out the EZVIZ bridge next to camdeck.exe, where the app discovers it:
#   <target>\<profile>\camdeck.exe
#   <target>\<profile>\bridges\ezviz\bridge.toml
#   <target>\<profile>\bridges\ezviz\camdeck-bridge-ezviz.exe
# Usage: scripts\package.ps1 [-Profile release|debug] [-NoBuild]
# Runs under Windows PowerShell 5.1 and pwsh 7. Exits non-zero when a file is missing.
param(
    [ValidateSet('release', 'debug')][string]$Profile = 'release',
    [switch]$NoBuild
)
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'env.ps1')

$repo = $camdeckRepo
$appExeName = 'camdeck.exe'            # [[bin]] name = "camdeck" in src\camdeck-app\Cargo.toml
$bridgeExeName = 'camdeck-bridge-ezviz.exe'
$manifest = Join-Path $repo 'src\camdeck-bridge-ezviz\bridge.toml'

function Invoke-Cargo([string[]]$CargoArgs) {
    # Native tools write progress to stderr; judge them by exit code only.
    $prev = $ErrorActionPreference
    $ErrorActionPreference = 'Continue'
    try {
        $global:LASTEXITCODE = 0
        & cargo @CargoArgs
        if ($LASTEXITCODE -ne 0) { throw "cargo $($CargoArgs -join ' ') failed (exit code $LASTEXITCODE)" }
    } finally {
        $ErrorActionPreference = $prev
    }
}

if (-not $NoBuild) {
    $profileFlag = if ($Profile -eq 'release') { @('--release') } else { @() }
    # Two separate builds on purpose. In one `cargo build -p a -p b`, Cargo unifies features, so
    # the reqwest features that camdeck-bridge-ezviz turns on (rustls) would also be compiled
    # into camdeck.exe. Built alone, camdeck.exe stays TLS-free (ADR-0012).
    Invoke-Cargo (@('build') + $profileFlag + @('-p', 'camdeck-app'))
    Invoke-Cargo (@('build') + $profileFlag + @('-p', 'camdeck-bridge-ezviz'))
}

$profileDir = Join-Path $env:CARGO_TARGET_DIR $Profile
$appExe = Join-Path $profileDir $appExeName
$bridgeExe = Join-Path $profileDir $bridgeExeName

foreach ($path in $appExe, $bridgeExe, $manifest) {
    if (-not (Test-Path -LiteralPath $path -PathType Leaf)) {
        throw "missing $path (build first, or drop -NoBuild)"
    }
}

$bridgeDir = Join-Path $profileDir 'bridges\ezviz'
New-Item -ItemType Directory -Force -Path $bridgeDir | Out-Null
Copy-Item -LiteralPath $manifest -Destination (Join-Path $bridgeDir 'bridge.toml') -Force
Copy-Item -LiteralPath $bridgeExe -Destination (Join-Path $bridgeDir $bridgeExeName) -Force

foreach ($name in 'bridge.toml', $bridgeExeName) {
    if (-not (Test-Path -LiteralPath (Join-Path $bridgeDir $name) -PathType Leaf)) {
        throw "package layout is incomplete: $name is missing in $bridgeDir"
    }
}
$execLine = Select-String -LiteralPath (Join-Path $bridgeDir 'bridge.toml') -Pattern '^\s*exec\s*=\s*"([^"]+)"'
if (-not $execLine -or $execLine.Matches[0].Groups[1].Value -ne $bridgeExeName) {
    throw "bridge.toml must have exec = `"$bridgeExeName`""
}

Write-Host "package layout ($Profile):"
Write-Host "  $appExe"
Get-ChildItem -LiteralPath $bridgeDir -File | ForEach-Object {
    Write-Host ("  {0}  ({1:N0} bytes)" -f $_.FullName, $_.Length)
}
