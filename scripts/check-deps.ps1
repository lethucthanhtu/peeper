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

# 2. FFmpeg bindings: no bundled build, no GPL, no avdevice/avfilter. avformat is allowed for
# MP4 muxing in the recorder only (ADR-0013); rule 2b keeps it from becoming an input path.
$lines = Get-Tree @('-p', 'camdeck-media', '-i', 'ffmpeg-sys-next', '-e', 'features')
foreach ($feat in 'build', 'build-license-gpl', 'avdevice', 'avfilter') {
    $hit = $lines | Where-Object { $_ -match "ffmpeg-sys-next feature `"$feat`"" }
    if ($hit) { throw "ffmpeg-sys-next feature '$feat' is enabled" }
}

# 2b. libavformat stays an output-only muxer inside the recorder (ADR-0013): no avformat/avio
# call elsewhere, no network init anywhere, avio_open only on the recorder's `file:` URL, and
# avformat_open_input only in the recorder's tests (probing the local file it wrote).
$root = Split-Path -Parent $PSScriptRoot
$recorder = Join-Path $root 'src\camdeck-media\src\recorder.rs'
$sources = Get-ChildItem -Recurse -File -Filter '*.rs' -Path (Join-Path $root 'src'), (Join-Path $root 'tests')
foreach ($file in $sources) {
    $isRecorder = $file.FullName -eq $recorder
    $inTests = $false
    $n = 0
    foreach ($line in Get-Content -LiteralPath $file.FullName) {
        $n++
        if ($line -match '^mod tests\b|^#\[cfg\(test\)\]') { $inTests = $true }
        $where = "$($file.FullName.Substring($root.Length + 1)):$n"
        if ($line -match '\bavformat_network_init\b') { throw "avformat_network_init is not allowed ($where)" }
        if ($line -notmatch '\b(avformat_\w+|avio_\w+)\s*\(') { continue }
        if (-not $isRecorder) { throw "libavformat call outside the recorder ($where)" }
        if ($line -match '\bavformat_open_input\s*\(' -and -not $inTests) { throw "avformat_open_input outside recorder tests ($where)" }
        if ($line -match '\bavio_open2?\s*\(' -and $line -notmatch '\bfile_url\b') { throw "avio_open must use the recorder's file: URL ($where)" }
    }
}

# 3. The app must not pull in wgpu.
$lines = Get-Tree @('-p', 'camdeck-app', '-e', 'normal')
if ($lines | Where-Object { $_ -match '\bwgpu' }) { throw 'camdeck-app depends on wgpu' }

# 4. TLS lives only in the cloud bridges and camdeck-mobile, which embeds them (ADR-0012, ADR-0043).
# The desktop app's normal tree must have none.
$lines = Get-Tree @('-p', 'camdeck-app', '-e', 'normal', '--prefix', 'none')
$tls = '^(rustls|ring|aws-lc|native-tls|openssl|hyper-rustls|tokio-rustls|rustls-platform-verifier|webpki)[ -]'
$bad = $lines | Where-Object { $_ -match $tls } | Sort-Object -Unique
if ($bad) { throw "camdeck-app pulls in a TLS crate: $($bad -join ', ')" }

# 4b. The MCP server inside peeper.exe (the peeper-mcp library, ADR-0047) is a small hyper loop with
# rmcp's streamable-http server. No web framework: axum must not be in the desktop app's normal
# tree. hyper itself is allowed. (tower-http is not banned: reqwest pulls it in.)
$bad = $lines | Where-Object { $_ -match '^axum[ -]' } | Sort-Object -Unique
if ($bad) { throw "camdeck-app pulls in axum: $($bad -join ', ')" }

# 5. Every bridge (found by its bridge.toml, ADR-0018) is out-of-process and builds alone: wire
# types and the bridge SDK only, no other camdeck crate.
. (Join-Path $PSScriptRoot 'bridges.ps1')
$bridges = @(Get-CamDeckBridges)
$appTree = Get-Tree @('-p', 'camdeck-app', '-e', 'normal', '--prefix', 'none')
foreach ($b in $bridges) {
    $lines = Get-Tree @('-p', $b.Crate, '-e', 'normal', '--prefix', 'none')
    $allowed = '^(' + [regex]::Escape($b.Crate) + '|camdeck-bridge|camdeck-bridge-sdk) '
    $bad = $lines | Where-Object { $_ -match '^camdeck-' -and $_ -notmatch $allowed } | Sort-Object -Unique
    if ($bad) { throw "$($b.Crate) pulls in: $($bad -join ', ')" }
    if ($appTree | Where-Object { $_ -match ('^' + [regex]::Escape($b.Crate) + ' ') }) { throw "camdeck-app depends on $($b.Crate)" }

    # 6. A bridge's helpers (own workspaces) ship next to it and are never linked into the app.
    foreach ($h in $b.Helpers) {
        $name = [IO.Path]::GetFileNameWithoutExtension($h.Exe)
        if ($appTree | Where-Object { $_ -match ('^' + [regex]::Escape($name) + '[ -]') }) { throw "camdeck-app depends on $name" }
    }
}

# 7. UI color tokens: no Color32:: or from_rgb literals in src/camdeck-app/src/ui outside theme.rs.
# ui/bridges.rs and ui/record.rs are allow-listed because they are maintained by concurrent workers.
$uiDir = Join-Path $root 'src\camdeck-app\src\ui'
$allowList = @('theme.rs', 'bridges.rs', 'record.rs')
$uiFiles = Get-ChildItem -File -Filter '*.rs' -Path $uiDir
foreach ($file in $uiFiles) {
    if ($allowList -contains $file.Name) { continue }
    $n = 0
    foreach ($line in Get-Content -LiteralPath $file.FullName) {
        $n++
        if ($line -match '\bColor32::|\bfrom_rgb\b|\bfrom_rgba\b|\bfrom_white_alpha\b|\bfrom_black_alpha\b') {
            throw "hardcoded color literal outside theme.rs: $($file.Name):$($n): $line"
        }
    }
}

# 7b. The panorama crate (ADR-0046) stays light for the app: its default features hold only the
# manifest, geometry and protocol types. The stitcher (image, camdeck-geo, fastrand) belongs to
# the `stitch` feature and the peeper-stitch helper, so none of it may be in camdeck-app's tree.
$lines = Get-Tree @('-p', 'camdeck-pano', '-e', 'normal', '--prefix', 'none')
$heavy = $lines | Where-Object { $_ -match '^(image|camdeck-geo|camdeck-core|fastrand|zune-jpeg|png)[ -]' } | Sort-Object -Unique
if ($heavy) { throw "camdeck-pano default features pull in: $($heavy -join ', ')" }
# The camdeck-app check below only has something to find once the app depends on
# camdeck-pano (still to come in the app lane); until then it passes trivially.
$features = Get-Tree @('-p', 'camdeck-app', '-e', 'features')
if ($features | Where-Object { $_ -match 'camdeck-pano feature "(stitch|synth)"' }) {
    throw 'camdeck-app enables a camdeck-pano feature (stitch or synth); use default-features = false'
}

# 8. The mobile engine (camdeck-mobile, ADR-0042/0036) is built for Android and iOS: no Windows,
# FFmpeg, aws-lc, native-tls or OpenSSL crate may be in its tree, and `camdeck-app` (the desktop
# shell) must never become a dependency. `camdeck-media` (the access-unit seam) and `camdeck-bridge`
# (embedded as a library, ADR-0042) are legitimate mobile dependencies as of Phase 2. It is checked
# per mobile target so the Windows-only keyring dependency of camdeck-config does not show up;
# proc-macro (build-host) dependencies are pruned.
foreach ($target in 'aarch64-linux-android', 'aarch64-apple-ios') {
    $lines = Get-Tree @('-p', 'camdeck-mobile', '-e', 'normal,no-proc-macro', '--prefix', 'none', '--target', $target)
    $bad = $lines | Where-Object { $_ -match '^(windows|windows-sys|windows-link|ffmpeg-sys-next|aws-lc|native-tls|openssl|camdeck-app)[ -]' } | Sort-Object -Unique
    if ($bad) { throw "camdeck-mobile ($target) pulls in: $($bad -join ', ')" }
}

Write-Host 'check-deps: OK'
