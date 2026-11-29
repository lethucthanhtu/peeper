# Builds the Peeper installer: <target>\dist\Peeper-Setup-<version>.exe.
#   1. scripts\package.ps1 builds peeper.exe and lays out bridges\ next to it.
#   2. The shipped files are copied to a clean stage dir:
#        peeper.exe, the FFmpeg DLLs from tools\ffmpeg\bin, bridges\<id>\*, THIRD_PARTY_NOTICES.md
#   3. Inno Setup (ISCC.exe) compiles installer\peeper.iss from that stage dir.
# ISCC is found through -Iscc, $env:CAMDECK_ISCC, E:\Applications\Inno Setup, or PATH.
# Usage: scripts\installer.ps1 [-NoBuild] [-Iscc <path to ISCC.exe>]
# Runs under Windows PowerShell 5.1 and pwsh 7. Exits non-zero when anything is missing.
param(
    [switch]$NoBuild,
    [string]$Iscc
)
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'env.ps1')

$repo = $camdeckRepo
Set-Location $repo

function Find-Iscc {
    $candidates = @()
    if ($Iscc) { $candidates += $Iscc }
    if ($env:CAMDECK_ISCC) { $candidates += $env:CAMDECK_ISCC }
    $candidates += 'E:\Applications\Inno Setup\ISCC.exe'
    $onPath = Get-Command 'ISCC.exe' -ErrorAction SilentlyContinue
    if ($onPath) { $candidates += $onPath.Source }
    foreach ($c in $candidates) {
        if (Test-Path -LiteralPath $c -PathType Leaf) { return $c }
    }
    throw 'ISCC.exe not found. Install Inno Setup 6.5+ to E:\Applications\Inno Setup or pass -Iscc.'
}

function Get-WorkspaceVersion {
    $match = Select-String -LiteralPath (Join-Path $repo 'Cargo.toml') -Pattern '^version\s*=\s*"([^"]+)"' |
        Select-Object -First 1
    if (-not $match) { throw 'workspace version not found in Cargo.toml' }
    return $match.Matches[0].Groups[1].Value
}

$isccExe = Find-Iscc
$version = Get-WorkspaceVersion

$packageArgs = @{ Profile = 'release' }
if ($NoBuild) { $packageArgs.NoBuild = $true }
& (Join-Path $PSScriptRoot 'package.ps1') @packageArgs

$profileDir = Join-Path $env:CARGO_TARGET_DIR 'release'
$stage = Join-Path $env:CARGO_TARGET_DIR 'installer-stage'
$dist = Join-Path $env:CARGO_TARGET_DIR 'dist'

if (Test-Path -LiteralPath $stage) { Remove-Item -LiteralPath $stage -Recurse -Force }
New-Item -ItemType Directory -Force -Path $stage, $dist | Out-Null

function Copy-Shipped([string]$Src, [string]$DestDir) {
    if (-not (Test-Path -LiteralPath $Src -PathType Leaf)) { throw "missing $Src" }
    Copy-Item -LiteralPath $Src -Destination $DestDir -Force
}

Copy-Shipped (Join-Path $profileDir 'peeper.exe') $stage
Copy-Shipped (Join-Path $repo 'THIRD_PARTY_NOTICES.md') $stage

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

Write-Host "installer stage ($stage):"
Get-ChildItem -LiteralPath $stage -Recurse -File | ForEach-Object {
    Write-Host ("  {0}  ({1:N0} bytes)" -f $_.FullName.Substring($stage.Length + 1), $_.Length)
}

$iss = Join-Path $repo 'installer\peeper.iss'
$prev = $ErrorActionPreference
$ErrorActionPreference = 'Continue'
try {
    $global:LASTEXITCODE = 0
    & $isccExe '/Q' "/DAppVersion=$version" "/DStageDir=$stage" "/DOutputDir=$dist" $iss
    if ($LASTEXITCODE -ne 0) { throw "ISCC failed (exit code $LASTEXITCODE)" }
} finally {
    $ErrorActionPreference = $prev
}

$setup = Join-Path $dist "Peeper-Setup-$version.exe"
if (-not (Test-Path -LiteralPath $setup -PathType Leaf)) { throw "ISCC did not produce $setup" }
Remove-Item -LiteralPath $stage -Recurse -Force
Write-Host ("installer: {0}  ({1:N0} bytes)" -f $setup, (Get-Item -LiteralPath $setup).Length)
