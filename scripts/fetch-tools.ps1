# Downloads the pinned FFmpeg and MediaMTX builds and the YOLOX-nano detection model
# (ADR-0025) into the shared tools folder. Each download is checked against the SHA-256 below and nothing downloaded is run.
# The URLs and hashes in this file are the pins; the CI workflow keys its tools cache on this file's hash.
# With CAMDECK_CI=1 (GitHub runners, which have no E: drive) the destination may be on any drive.
# Windows PowerShell 5.1 syntax.
param([string]$OutDir)

$ErrorActionPreference = 'Stop'

# BtbN deletes daily autobuilds after about two weeks but keeps month-end builds much longer.
# Pin a month-end autobuild (last day of a month). When it is gone, pick the newest month-end
# n9.0.x win64-lgpl-shared build, update the URL and hash, and check the DLL names below.
$FfmpegUrl = 'https://github.com/BtbN/FFmpeg-Builds/releases/download/autobuild-2026-10-31-12-59/ffmpeg-n9.0.2-39-g7adfbe40dc-win64-lgpl-shared-9.0.zip'
$FfmpegSha256 = 'e907b01fa4783913151237e37df2a10fa97d99a1598a021bf59d4ae62ffed4c0'
$MediamtxUrl = 'https://github.com/bluenviron/mediamtx/releases/download/v1.21.4/mediamtx_v1.21.4_windows_amd64.zip'
$MediamtxSha256 = '835645b2700ffce4d2b6cb04bfa0aadce95335da6dfc0d7c2114e6da585734f8'
# YOLOX-nano ONNX export from the YOLOX 0.1.1rc0 release (Apache-2.0).
$ModelUrl = 'https://github.com/Megvii-BaseDetection/YOLOX/releases/download/0.1.1rc0/yolox_nano.onnx'
$ModelSha256 = 'c789161ed43c8269fcd4e67c67eeeb4e80c622da2eb296a20bc6007bd18a0b7d'
$RequiredDlls = 'avcodec-63.dll', 'avformat-63.dll', 'avutil-61.dll', 'swscale-10.dll', 'swresample-7.dll'

if (-not $OutDir) {
    if ($env:CAMDECK_TOOLS) {
        $OutDir = $env:CAMDECK_TOOLS
    } else {
        $repo = (& git -C $PSScriptRoot rev-parse --show-toplevel) -replace '/', '\'
        $local = Join-Path $repo 'tools'
        if (Test-Path -LiteralPath $local -PathType Container) {
            $OutDir = $local
        } else {
            $commonDir = (& git -C $repo rev-parse --path-format=absolute --git-common-dir) -replace '/', '\'
            $OutDir = Join-Path (Split-Path -Parent $commonDir) 'tools'
        }
    }
}
$OutDir = $OutDir -replace '/', '\'
if (-not $OutDir.ToUpperInvariant().StartsWith('E:\') -and $env:CAMDECK_CI -ne '1') {
    throw "fetch-tools.ps1: destination '$OutDir' is not on E:\. Pass -OutDir E:\...\tools."
}

function Get-PinnedZip([string]$Url, [string]$Sha256, [string]$WorkDir) {
    $zip = Join-Path $WorkDir 'download.zip'
    Write-Host "Downloading $Url"
    Invoke-WebRequest -Uri $Url -OutFile $zip -UseBasicParsing
    $actual = (Get-FileHash -Algorithm SHA256 -LiteralPath $zip).Hash.ToLowerInvariant()
    if ($actual -ne $Sha256) {
        throw "fetch-tools.ps1: SHA-256 mismatch for $Url (expected $Sha256, got $actual)"
    }
    $unpacked = Join-Path $WorkDir 'unpacked'
    Expand-Archive -LiteralPath $zip -DestinationPath $unpacked
    return $unpacked
}

function New-FreshDir([string]$Path) {
    if (Test-Path -LiteralPath $Path) { Remove-Item -LiteralPath $Path -Recurse -Force }
    New-Item -ItemType Directory -Force -Path $Path | Out-Null
}

New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
$work = Join-Path $OutDir ('.fetch-' + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $work | Out-Null
try {
    $ffWork = Join-Path $work 'ffmpeg'
    New-Item -ItemType Directory -Path $ffWork | Out-Null
    $ffUnpacked = Get-PinnedZip $FfmpegUrl $FfmpegSha256 $ffWork
    $ffRoot = Get-ChildItem -LiteralPath $ffUnpacked -Directory | Select-Object -First 1
    $ffDest = Join-Path $OutDir 'ffmpeg'
    New-FreshDir $ffDest
    Copy-Item -Path (Join-Path $ffRoot.FullName '*') -Destination $ffDest -Recurse

    $mtxWork = Join-Path $work 'mediamtx'
    New-Item -ItemType Directory -Path $mtxWork | Out-Null
    $mtxUnpacked = Get-PinnedZip $MediamtxUrl $MediamtxSha256 $mtxWork
    $mtxDest = Join-Path $OutDir 'mediamtx'
    New-FreshDir $mtxDest
    Copy-Item -Path (Join-Path $mtxUnpacked '*') -Destination $mtxDest -Recurse

    $modelTmp = Join-Path $work 'yolox_nano.onnx'
    Write-Host "Downloading $ModelUrl"
    Invoke-WebRequest -Uri $ModelUrl -OutFile $modelTmp -UseBasicParsing
    $actual = (Get-FileHash -Algorithm SHA256 -LiteralPath $modelTmp).Hash.ToLowerInvariant()
    if ($actual -ne $ModelSha256) {
        throw "fetch-tools.ps1: SHA-256 mismatch for $ModelUrl (expected $ModelSha256, got $actual)"
    }
    $modelDest = Join-Path $OutDir 'models'
    New-Item -ItemType Directory -Force -Path $modelDest | Out-Null
    Copy-Item -LiteralPath $modelTmp -Destination (Join-Path $modelDest 'yolox_nano.onnx') -Force
} finally {
    Remove-Item -LiteralPath $work -Recurse -Force -ErrorAction SilentlyContinue
}

foreach ($dll in $RequiredDlls) {
    $path = Join-Path $OutDir "ffmpeg\bin\$dll"
    if (-not (Test-Path -LiteralPath $path -PathType Leaf)) {
        throw "fetch-tools.ps1: $path is missing from the FFmpeg build"
    }
}
if (-not (Test-Path -LiteralPath (Join-Path $OutDir 'mediamtx\mediamtx.exe') -PathType Leaf)) {
    throw 'fetch-tools.ps1: mediamtx.exe is missing from the MediaMTX build'
}
if (-not (Test-Path -LiteralPath (Join-Path $OutDir 'models\yolox_nano.onnx') -PathType Leaf)) {
    throw 'fetch-tools.ps1: models\yolox_nano.onnx is missing'
}
Write-Host "Tools ready in $OutDir"
