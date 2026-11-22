# Dependency-shape checks that cargo-deny cannot express. Assumes env.ps1 is loaded.
$ErrorActionPreference = 'Stop'

function Get-Tree([string[]]$CargoArgs) {
    $out = & cargo tree @CargoArgs 2>&1
    if ($LASTEXITCODE -ne 0) { throw "cargo tree $($CargoArgs -join ' ') failed:`n$($out -join "`n")" }
    return @($out | ForEach-Object { "$_" })
}

# 1. camdeck-bridge without `host` must not depend on any other camdeck crate.
$lines = Get-Tree @('-p', 'camdeck-bridge', '--no-default-features', '-e', 'normal', '--prefix', 'none')
$bad = $lines | Where-Object { $_ -match '^camdeck-' -and $_ -notmatch '^camdeck-bridge ' }
if ($bad) { throw "camdeck-bridge (no host) pulls in: $($bad -join ', ')" }

# 2. FFmpeg bindings: no bundled build, no GPL, no avformat/avdevice/avfilter.
$lines = Get-Tree @('-p', 'camdeck-media', '-i', 'ffmpeg-sys-next', '-e', 'features')
foreach ($feat in 'build', 'build-license-gpl', 'avformat', 'avdevice', 'avfilter') {
    $hit = $lines | Where-Object { $_ -match "ffmpeg-sys-next feature `"$feat`"" }
    if ($hit) { throw "ffmpeg-sys-next feature '$feat' is enabled" }
}

# 3. The app must not pull in wgpu.
$lines = Get-Tree @('-p', 'camdeck-app', '-e', 'normal')
if ($lines | Where-Object { $_ -match '\bwgpu' }) { throw 'camdeck-app depends on wgpu' }

Write-Host 'check-deps: OK'
