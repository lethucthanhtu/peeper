# Builds Peeper (internal name CamDeck) and lays out every bridge next to peeper.exe, where the app discovers it:
#   <target>\<profile>\peeper.exe
#   <target>\<profile>\peeper-mcp.exe                (the stdio MCP server AI apps launch, ADR-0035)
#   <target>\<profile>\av*.dll, sw*.dll              (the FFmpeg DLLs peeper.exe links against)
#   <target>\<profile>\bridges\<id>\bridge.toml
#   <target>\<profile>\bridges\<id>\<exec from bridge.toml>
#   <target>\<profile>\bridges\<id>\<helper exes>   (see below)
#   <target>\<profile>\models\yolox_nano.onnx      (object detection model, ADR-0025)
# Bridges are the workspace crates with a bridge.toml (scripts\bridges.ps1, ADR-0018). A bridge
# may list helpers in [package.metadata.camdeck]; each is its own workspace and lockfile, built
# for its own target (output under <target>\<triple>\<profile>). Helpers are not members of the
# main workspace and must never end up in peeper.exe's dependency tree (scripts\check-deps.ps1).
# Usage: scripts\package.ps1 [-Profile release|debug] [-NoBuild]
# Runs under Windows PowerShell 5.1 and pwsh 7. Exits non-zero when a file is missing.
param(
    [ValidateSet('release', 'debug')][string]$Profile = 'release',
    [switch]$NoBuild
)
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'env.ps1')
. (Join-Path $PSScriptRoot 'bridges.ps1')

$repo = $camdeckRepo
Set-Location $repo
$appExeName = 'peeper.exe'             # [[bin]] name = "peeper" in src\camdeck-app\Cargo.toml
$mcpExeName = 'peeper-mcp.exe'         # [[bin]] name = "peeper-mcp" in src\peeper-mcp\Cargo.toml
$bridges = @(Get-CamDeckBridges)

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
    # Separate builds on purpose. In one `cargo build -p a -p b`, Cargo unifies features, so the
    # reqwest features a bridge turns on (rustls) would also be compiled into peeper.exe. Built
    # alone, peeper.exe stays TLS-free (ADR-0012).
    Invoke-Cargo (@('build') + $profileFlag + @('-p', 'camdeck-app'))
    Invoke-Cargo (@('build') + $profileFlag + @('-p', 'peeper-mcp'))
    foreach ($b in $bridges) {
        Invoke-Cargo (@('build') + $profileFlag + @('-p', $b.Crate))
        foreach ($h in $b.Helpers) {
            Invoke-Cargo (@('build') + $profileFlag + @('--manifest-path', $h.Manifest, '--target', $h.Target))
        }
    }
}

$profileDir = Join-Path $env:CARGO_TARGET_DIR $Profile
$appExe = Join-Path $profileDir $appExeName
if (-not (Test-Path -LiteralPath $appExe -PathType Leaf)) { throw "missing $appExe (build first, or drop -NoBuild)" }

$mcpExe = Join-Path $profileDir $mcpExeName
if (-not (Test-Path -LiteralPath $mcpExe -PathType Leaf)) { throw "missing $mcpExe (build first, or drop -NoBuild)" }

Write-Host "package layout ($Profile):"
Write-Host "  $appExe"
Write-Host "  $mcpExe"

# The FFmpeg DLLs peeper.exe links against. Without them Windows refuses to start the exe
# ("avcodec-63.dll was not found"), so a missing one is an error. Same set as installer.ps1;
# ffmpeg.exe, ffplay.exe and ffprobe.exe stay out.
$ffmpegBin = Join-Path $env:FFMPEG_DIR 'bin'
$dlls = @(Get-ChildItem -LiteralPath $ffmpegBin -Filter '*.dll' -File -ErrorAction SilentlyContinue)
foreach ($prefix in 'avcodec-', 'avdevice-', 'avfilter-', 'avformat-', 'avutil-', 'swresample-', 'swscale-') {
    if (-not ($dlls | Where-Object { $_.Name.StartsWith($prefix) })) { throw "missing $prefix*.dll in $ffmpegBin (run scripts\fetch-tools.ps1)" }
}
foreach ($d in $dlls) {
    $dest = Join-Path $profileDir $d.Name
    Copy-Item -LiteralPath $d.FullName -Destination $dest -Force
    if (-not (Test-Path -LiteralPath $dest -PathType Leaf)) { throw "package layout is incomplete: $($d.Name) is missing in $profileDir" }
    Write-Host ("  {0}  ({1:N0} bytes)" -f $dest, $d.Length)
}
foreach ($b in $bridges) {
    # Each file to ship: source path -> name in bridges\<id>.
    $files = @([pscustomobject]@{ Src = $b.Manifest; Name = 'bridge.toml' })
    $files += [pscustomobject]@{ Src = (Join-Path $profileDir $b.Exec); Name = $b.Exec }
    foreach ($h in $b.Helpers) {
        # --target puts a helper under <target dir>\<triple>\<profile>, apart from the host builds.
        $src = Join-Path (Join-Path (Join-Path $env:CARGO_TARGET_DIR $h.Target) $Profile) $h.Exe
        $files += [pscustomobject]@{ Src = $src; Name = $h.Exe }
    }
    foreach ($f in $files) {
        if (-not (Test-Path -LiteralPath $f.Src -PathType Leaf)) { throw "missing $($f.Src) (build first, or drop -NoBuild)" }
    }

    $bridgeDir = Join-Path (Join-Path $profileDir 'bridges') $b.Id
    New-Item -ItemType Directory -Force -Path $bridgeDir | Out-Null
    foreach ($f in $files) {
        $dest = Join-Path $bridgeDir $f.Name
        Copy-Item -LiteralPath $f.Src -Destination $dest -Force
        if (-not (Test-Path -LiteralPath $dest -PathType Leaf)) {
            throw "package layout is incomplete: $($f.Name) is missing in $bridgeDir"
        }
    }
    Get-ChildItem -LiteralPath $bridgeDir -File | ForEach-Object {
        Write-Host ("  {0}  ({1:N0} bytes)" -f $_.FullName, $_.Length)
    }
}

# The object detection model (ADR-0025). Without it Peeper still runs; object mode reports the model
# as missing. Only a warning here so a dev build works before fetch-tools.ps1; installer.ps1 requires it.
$modelSrc = Join-Path $env:CAMDECK_TOOLS 'models\yolox_nano.onnx'
if (Test-Path -LiteralPath $modelSrc -PathType Leaf) {
    $modelDir = Join-Path $profileDir 'models'
    New-Item -ItemType Directory -Force -Path $modelDir | Out-Null
    Copy-Item -LiteralPath $modelSrc -Destination $modelDir -Force
    Write-Host ("  {0}  ({1:N0} bytes)" -f (Join-Path $modelDir 'yolox_nano.onnx'), (Get-Item -LiteralPath $modelSrc).Length)
} else {
    Write-Warning "missing $modelSrc (run scripts\fetch-tools.ps1); object detection will be unavailable"
}
