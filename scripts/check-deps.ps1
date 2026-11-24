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

Write-Host 'check-deps: OK'
