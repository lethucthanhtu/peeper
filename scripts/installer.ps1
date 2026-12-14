# Builds the Peeper installer: <target>\dist\Peeper-<version>-x64.msi.
#   1. scripts\package.ps1 builds peeper.exe and lays out bridges\ next to it.
#   2. The shipped files are copied to a clean stage dir:
#        peeper.exe, peeper.mcpb (the Claude Desktop extension, built by scripts\build-mcpb.ps1),
#        the FFmpeg DLLs from tools\ffmpeg\bin, bridges\<id>\*, models\yolox_nano.onnx,
#        THIRD_PARTY_NOTICES.md
#      Then every staged exe/dll is checked for DLL imports a clean Windows lacks (scripts\pe-imports.ps1).
#   3. WiX Toolset 6 compiles installer\peeper.wxs from that stage dir.
# WiX is found through -Wix, $env:CAMDECK_WIX, E:\Applications\WiX\6.0.2, or `wix` on PATH.
# A WiX folder holds wix.dll (run with `dotnet`, any runtime >= 6) and ext\WixToolset.{UI,Util}.wixext.dll.
# Usage: scripts\installer.ps1 [-NoBuild] [-NoSync] [-Wix <folder or wix.exe>]
# Cloud sync is compiled in from PEEPER_SYNC_URL and PEEPER_SYNC_ANON_KEY, so the script stops before
# building when either is empty or invalid (an MSI without them shows "Local mode", no Google sign-in).
# -NoSync builds an MSI without sync on purpose (the CI smoke test) and only warns. The check also runs
# with -NoBuild; it reads the environment, so make sure the reused exe was built with the same values.
# Runs under Windows PowerShell 5.1 and pwsh 7. Exits non-zero when anything is missing.
param(
    [switch]$NoBuild,
    [switch]$NoSync,
    [string]$Wix
)
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'env.ps1')
. (Join-Path $PSScriptRoot 'sync-guard.ps1')
. (Join-Path $PSScriptRoot 'pe-imports.ps1')

$repo = $camdeckRepo
Set-Location $repo

Assert-CamDeckSyncBuild -NoSync:$NoSync

# Returns @{ Cmd = <exe>; Pre = <args before 'build'>; Ext = <folder with the .wixext.dll files or $null> }.
function Find-Wix {
    $candidates = @()
    if ($Wix) { $candidates += $Wix }
    if ($env:CAMDECK_WIX) { $candidates += $env:CAMDECK_WIX }
    $candidates += 'E:\Applications\WiX\6.0.2'
    foreach ($c in $candidates) {
        if (Test-Path -LiteralPath $c -PathType Leaf) {
            return @{ Cmd = $c; Pre = @(); Ext = $null }
        }
        $dll = Join-Path $c 'wix.dll'
        if (Test-Path -LiteralPath $dll -PathType Leaf) {
            $dotnet = Get-Command 'dotnet' -ErrorAction SilentlyContinue
            if (-not $dotnet) { throw "dotnet not found; it is needed to run $dll" }
            return @{ Cmd = $dotnet.Source; Pre = @($dll); Ext = (Join-Path $c 'ext') }
        }
    }
    $onPath = Get-Command 'wix.exe' -ErrorAction SilentlyContinue
    if ($onPath) { return @{ Cmd = $onPath.Source; Pre = @(); Ext = $null } }
    throw 'WiX 6 not found. Unpack the wix nupkg to E:\Applications\WiX\6.0.2 or pass -Wix.'
}

function Get-WorkspaceVersion {
    $match = Select-String -LiteralPath (Join-Path $repo 'Cargo.toml') -Pattern '^version\s*=\s*"([^"]+)"' |
        Select-Object -First 1
    if (-not $match) { throw 'workspace version not found in Cargo.toml' }
    return $match.Matches[0].Groups[1].Value
}

$wixTool = Find-Wix
$version = Get-WorkspaceVersion

$packageArgs = @{ Profile = 'release' }
if ($NoBuild) { $packageArgs.NoBuild = $true }
& (Join-Path $PSScriptRoot 'package.ps1') @packageArgs

$profileDir = Join-Path $env:CARGO_TARGET_DIR 'release'
$stage = Join-Path $env:CARGO_TARGET_DIR 'installer-stage'
$wixObj = Join-Path $env:CARGO_TARGET_DIR 'installer-obj'
$dist = Join-Path $env:CARGO_TARGET_DIR 'dist'

foreach ($d in $stage, $wixObj) {
    if (Test-Path -LiteralPath $d) { Remove-Item -LiteralPath $d -Recurse -Force }
}
New-Item -ItemType Directory -Force -Path $stage, $wixObj, $dist | Out-Null

function Copy-Shipped([string]$Src, [string]$DestDir) {
    if (-not (Test-Path -LiteralPath $Src -PathType Leaf)) { throw "missing $Src" }
    Copy-Item -LiteralPath $Src -Destination $DestDir -Force
}

Copy-Shipped (Join-Path $profileDir 'peeper.exe') $stage
Copy-Shipped (Join-Path $profileDir 'peeper-stitch.exe') $stage
Copy-Shipped (Join-Path $repo 'THIRD_PARTY_NOTICES.md') $stage

# The Claude Desktop extension (ADR-0047): scripts\build-mcpb.ps1 writes <stage>\peeper.mcpb, which
# peeper.wxs installs next to peeper.exe. It runs in its own PowerShell so its exit code is judged here.
$pwsh = Get-Command 'pwsh' -ErrorAction SilentlyContinue
$psExe = if ($pwsh) { $pwsh.Source } else { (Get-Process -Id $PID).Path }
$prevEap = $ErrorActionPreference
$ErrorActionPreference = 'Continue'
try {
    $global:LASTEXITCODE = 0
    & $psExe -NoProfile -File (Join-Path $PSScriptRoot 'build-mcpb.ps1') -OutDir $stage
    if ($LASTEXITCODE -ne 0) { throw "build-mcpb.ps1 failed (exit code $LASTEXITCODE)" }
} finally {
    $ErrorActionPreference = $prevEap
}
if (-not (Test-Path -LiteralPath (Join-Path $stage 'peeper.mcpb') -PathType Leaf)) { throw "build-mcpb.ps1 did not produce $stage\peeper.mcpb" }

# Only the DLLs peeper.exe links against; ffmpeg.exe, ffplay.exe and ffprobe.exe stay out.
$ffmpegBin = Join-Path $env:FFMPEG_DIR 'bin'
$dlls = @(Get-ChildItem -LiteralPath $ffmpegBin -Filter '*.dll' -File)
foreach ($prefix in 'avcodec-', 'avdevice-', 'avfilter-', 'avformat-', 'avutil-', 'swresample-', 'swscale-') {
    if (-not ($dlls | Where-Object { $_.Name.StartsWith($prefix) })) { throw "missing $prefix*.dll in $ffmpegBin" }
}
foreach ($d in $dlls) { Copy-Shipped $d.FullName $stage }

$bridgesSrc = Join-Path $profileDir 'bridges'
if (-not (Test-Path -LiteralPath $bridgesSrc -PathType Container)) { throw "missing $bridgesSrc" }
Copy-Item -LiteralPath $bridgesSrc -Destination $stage -Recurse -Force

# The object detection model (ADR-0025) that package.ps1 put next to peeper.exe.
$modelStage = Join-Path $stage 'models'
New-Item -ItemType Directory -Force -Path $modelStage | Out-Null
Copy-Shipped (Join-Path $profileDir 'models\yolox_nano.onnx') $modelStage

Write-Host "installer stage ($stage):"
Get-ChildItem -LiteralPath $stage -Recurse -File | ForEach-Object {
    Write-Host ("  {0}  ({1:N0} bytes)" -f $_.FullName.Substring($stage.Length + 1), $_.Length)
}

# A clean Windows has no VC++ Redistributable: every DLL a shipped exe or dll imports must be
# Windows' own or sit next to it in the stage (.cargo/config.toml links the static CRT).
Assert-CamDeckShippedImports $stage

$msi = Join-Path $dist "Peeper-$version-x64.msi"
$extensions = foreach ($name in 'WixToolset.UI.wixext', 'WixToolset.Util.wixext') {
    if ($wixTool.Ext) {
        $p = Join-Path $wixTool.Ext "$name.dll"
        if (-not (Test-Path -LiteralPath $p -PathType Leaf)) { throw "missing $p" }
        $p
    } else { $name }
}
$wixArgs = @($wixTool.Pre) + @('build', (Join-Path $repo 'installer\peeper.wxs'),
    '-arch', 'x64',
    '-d', "AppVersion=$version",
    '-bindpath', "Stage=$stage",
    '-bindpath', "Brand=$(Join-Path $repo 'assets\brand')",
    '-bindpath', "Installer=$(Join-Path $repo 'installer')",
    '-intermediatefolder', $wixObj,
    '-pdbtype', 'none',
    '-o', $msi)
foreach ($e in $extensions) { $wixArgs += @('-ext', $e) }

# wix.dll targets net6; roll forward so any newer installed runtime can run it.
$prevRoll = $env:DOTNET_ROLL_FORWARD
$env:DOTNET_ROLL_FORWARD = 'Major'
$prev = $ErrorActionPreference
$ErrorActionPreference = 'Continue'
try {
    if (Test-Path -LiteralPath $msi) { Remove-Item -LiteralPath $msi -Force }
    $global:LASTEXITCODE = 0
    & $wixTool.Cmd @wixArgs
    if ($LASTEXITCODE -ne 0) { throw "wix build failed (exit code $LASTEXITCODE)" }
} finally {
    $ErrorActionPreference = $prev
    $env:DOTNET_ROLL_FORWARD = $prevRoll
}

if (-not (Test-Path -LiteralPath $msi -PathType Leaf)) { throw "wix did not produce $msi" }
Remove-Item -LiteralPath $stage, $wixObj -Recurse -Force
Write-Host ("installer: {0}  ({1:N0} bytes)" -f $msi, (Get-Item -LiteralPath $msi).Length)
