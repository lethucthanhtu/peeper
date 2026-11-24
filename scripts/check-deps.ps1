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

# 4. TLS lives only in camdeck-bridge-ezviz (ADR-0012). The app's normal tree must have none.
$lines = Get-Tree @('-p', 'camdeck-app', '-e', 'normal', '--prefix', 'none')
$tls = '^(rustls|ring|aws-lc|native-tls|openssl|hyper-rustls|tokio-rustls|rustls-platform-verifier|webpki)[ -]'
$bad = $lines | Where-Object { $_ -match $tls } | Sort-Object -Unique
if ($bad) { throw "camdeck-app pulls in a TLS crate: $($bad -join ', ')" }

# 5. The EZVIZ bridge is out-of-process and standalone: wire types only, no other camdeck crate.
$lines = Get-Tree @('-p', 'camdeck-bridge-ezviz', '-e', 'normal', '--prefix', 'none')
$bad = $lines | Where-Object { $_ -match '^camdeck-' -and $_ -notmatch '^camdeck-bridge-ezviz ' -and $_ -notmatch '^camdeck-bridge ' } | Sort-Object -Unique
if ($bad) { throw "camdeck-bridge-ezviz pulls in: $($bad -join ', ')" }

# 6. The 32-bit ezviz-cas helper (helpers\ezviz-cas, own workspace) ships next to the bridge and
# is never linked into the app: camdeck-app's normal tree must not contain it.
$lines = Get-Tree @('-p', 'camdeck-app', '-e', 'normal', '--prefix', 'none')
if ($lines | Where-Object { $_ -match '^ezviz-cas[ -]' }) { throw 'camdeck-app depends on ezviz-cas' }

Write-Host 'check-deps: OK'
