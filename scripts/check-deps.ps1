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
# Only normal edges count: the app's tests may use `synth` (FakePtzCamera), which never links
# into peeper.exe.
$features = Get-Tree @('-p', 'camdeck-app', '-e', 'normal,features')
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

# 9. The app's core must not use UI code (ADR-0090). ADR-0089 made the Engine run without a
# window; that only holds while the code it calls needs no window either, and the next
# `use crate::ui::...` in a core module would break it unseen. Covered: the non-test .rs files of
# engine, state, sitemap, composition, record_sync, ports and actions/id.rs (actions/defaults.rs maps
# ids to egui::Key by design). Reported: egui, eframe, crate::ui, super::ui, `use ui::` and grouped
# imports that name ui. Ignored: comments, strings and chars (blanked first, so a `//` inside a
# string cannot hide code), tests.rs, *_tests.rs, tests/ and items marked #[cfg(test)] (only the
# item itself, not the code after it). A covered path that is missing, or a covered folder with no
# files, fails, so a rename cannot switch the rule off. engine/ may hold only tests.rs today, so it
# needs to exist but may be empty after the test files are skipped.
$coreSrc = Join-Path $root 'src\camdeck-app\src'
$coreCovered = @(
    @{ Path = 'engine.rs'; Folder = $false },
    @{ Path = 'engine'; Folder = $true; MayBeEmpty = $true },
    @{ Path = 'state'; Folder = $true },
    @{ Path = 'sitemap'; Folder = $true },
    @{ Path = 'composition'; Folder = $true },
    @{ Path = 'record_sync'; Folder = $true },
    @{ Path = 'ports'; Folder = $true },
    @{ Path = 'actions\id.rs'; Folder = $false }
)
$coreIsTest = [regex]::new('(^|\\)(tests|\w+_tests)(\.rs)?(\\|$)')

# Comments (line, doc, nested block), raw strings, strings and char literals in one pass. A lifetime
# like 'a is not a char literal because no closing quote follows one character.
$coreToken = [regex]::new((@(
    '//[^\r\n]*',
    '/\*(?>[^/*]+|/(?!\*)|\*(?!/)|/\*(?<n>)|\*/(?<-n>))*(?(n)(?!))\*/',
    '(?<!\w)[bc]?r(?<h>#*)"[\s\S]*?"\k<h>',
    '"(?:[^"\\]+|\\[\s\S])*"',
    '''(?:\\(?:x[0-9A-Fa-f]{2}|u\{[0-9A-Fa-f_]+\}|[^\r\n])|[\uD800-\uDBFF][\uDC00-\uDFFF]|[^\\''\r\n])'''
) -join '|'), 'Compiled')
$coreNotNewline = [regex]::new('[^\r\n]')
$coreBlank = [Text.RegularExpressions.MatchEvaluator] { param($m) $coreNotNewline.Replace($m.Value, ' ') }

# #[cfg(test)] and the attributes that follow it, then where its item ends: at a `;`, or after the
# first {...} block (plus a `;`, `.x`, `?` or `else` that continues it), or, for a field, variant or
# statement without an item keyword, at its `,`; an unmatched closer ends it too. Runs on text
# whose comments and strings are already blanked, so the brackets balance.
$coreCfgTest = [regex]::new('#\s*\[\s*cfg\s*\(\s*test\s*\)\s*\](?:\s*#\s*\[(?:[^\[\]]|\[[^\[\]]*\])*\])*')
$coreItemKw = [regex]::new('\G\s*(?:pub\b\s*(?:\([^()]*\)\s*)?)?(?:(?:fn|struct|enum|union|mod|use|impl|trait|const|static|type|unsafe|extern|async|macro_rules|let|if|match|for|while|loop)\b|\{)')
$coreBracket = [regex]::new('[(){}\[\];,]')
$coreTail = [regex]::new('\G\s*(?:(;)|([.?]|else\b)|([,)\]}]))')
function Get-CfgTestItemEnd([string]$s, [int]$from) {
    $isItem = $coreItemKw.Match($s, $from).Success
    $depth = 0
    $pos = $from
    while ($true) {
        $m = $coreBracket.Match($s, $pos)
        if (-not $m.Success) { return $s.Length }
        $c = $m.Value
        $pos = $m.Index + 1
        if ($c -eq '(' -or $c -eq '[' -or $c -eq '{') { $depth++; continue }
        if ($c -eq ';') { if ($depth -eq 0) { return $pos }; continue }
        if ($c -eq ',') { if ($depth -eq 0 -and -not $isItem) { return $pos }; continue }
        if ($depth -eq 0) { return $m.Index }
        $depth--
        if ($c -eq '}' -and $depth -eq 0) {
            $t = $coreTail.Match($s, $pos)
            if ($isItem) {
                if ($t.Groups[1].Success) { return $t.Index + $t.Length }
                if (-not $t.Groups[2].Success) { return $pos }
            } elseif (-not $t.Success) { return $pos }
        }
    }
}
function Remove-CfgTestItems([string]$s) {
    $sb = New-Object Text.StringBuilder
    $last = 0
    $m = $coreCfgTest.Match($s)
    while ($m.Success) {
        $end = Get-CfgTestItemEnd $s ($m.Index + $m.Length)
        [void]$sb.Append($s, $last, $m.Index - $last)
        [void]$sb.Append($coreNotNewline.Replace($s.Substring($m.Index, $end - $m.Index), ' '))
        $last = $end
        $m = $coreCfgTest.Match($s, $end)
    }
    [void]$sb.Append($s, $last, $s.Length - $last)
    return $sb.ToString()
}

# `use a::{b, c::{d}}` -> the full paths a::b, a::c::d, so a group that names ui is found.
$coreGroup = [regex]::new('([\w:]*)\{([^{}]*)\}')
$coreGroupExpand = [Text.RegularExpressions.MatchEvaluator] {
    param($m)
    $prefix = $m.Groups[1].Value
    (($m.Groups[2].Value -split ',' | Where-Object { $_ } | ForEach-Object { "$prefix$_" }) -join ',')
}
function Get-UsePaths([string]$body) {
    $t = [regex]::Replace($body, '\bas\s+\w+', '') -replace '\s+', ''
    for ($i = 0; $t.Contains('{') -and $i -lt 32; $i++) { $t = $coreGroup.Replace($t, $coreGroupExpand) }
    return @($t -split ',' | Where-Object { $_ })
}

# What the rule reports: egui/eframe and crate::ui/super::ui anywhere, `use ui::`, and any use path
# that starts at crate/super (or bare) and goes through ui.
$coreBanned = [regex]::new('\b(?:eframe|egui)\b|\b(?:crate|super)\s*::\s*ui\b|\buse\s+ui\s*::')
$coreUseStmt = [regex]::new('\buse\b([^;]*);')
$coreUiPath = [regex]::new('^(?:crate::|(?:super::)+)?ui(?:::|$)')
$coreWord = [regex]::new('\b(?:eframe|egui|ui)\b')

$coreFiles = @()
foreach ($c in $coreCovered) {
    $p = Join-Path $coreSrc $c.Path
    if (-not (Test-Path -LiteralPath $p)) { throw "core rule: covered path is missing: src/camdeck-app/src/$($c.Path -replace '\\','/') (renamed? update rule 9 and ADR-0090)" }
    $found = if ($c.Folder) { @(Get-ChildItem -LiteralPath $p -Recurse -File -Filter '*.rs') } else { @(Get-Item -LiteralPath $p) }
    $found = @($found | Where-Object { $_.Extension -eq '.rs' -and -not $coreIsTest.IsMatch($_.FullName.Substring($coreSrc.Length + 1)) })
    if ($found.Count -eq 0 -and -not $c.MayBeEmpty) { throw "core rule: covered folder has no .rs files: src/camdeck-app/src/$($c.Path -replace '\\','/')" }
    $coreFiles += $found
}
$coreHits = New-Object Collections.Generic.List[string]
foreach ($file in $coreFiles) {
    $raw = [IO.File]::ReadAllText($file.FullName)
    if (-not $coreWord.IsMatch($raw)) { continue }
    $code = Remove-CfgTestItems ($coreToken.Replace($raw, $coreBlank))
    $found = @{}
    foreach ($m in $coreBanned.Matches($code)) { $found[$m.Index] = $m.Value }
    foreach ($u in $coreUseStmt.Matches($code)) {
        if (-not $u.Groups[1].Value.Contains('{')) { continue }
        foreach ($path in (Get-UsePaths $u.Groups[1].Value)) {
            if ($coreUiPath.IsMatch($path)) { $found[$u.Index] = "use ... $path" }
        }
    }
    $seenLine = @{}
    foreach ($idx in ($found.Keys | Sort-Object)) {
        $n = 1
        for ($i = $code.IndexOf("`n"); $i -ge 0 -and $i -lt $idx; $i = $code.IndexOf("`n", $i + 1)) { $n++ }
        if ($seenLine.ContainsKey($n)) { continue }
        $seenLine[$n] = $true
        $s = $raw.LastIndexOf("`n", [Math]::Max($idx - 1, 0)) + 1
        $e = $raw.IndexOf("`n", $idx)
        if ($e -lt 0) { $e = $raw.Length }
        $coreHits.Add("$($file.FullName.Substring($root.Length + 1) -replace '\\','/'):$($n): $($raw.Substring($s, $e - $s).Trim())")
    }
}
if ($coreHits.Count -gt 0) { throw "the app's core uses UI code (ADR-0090):`n$($coreHits -join "`n")" }

Write-Host 'check-deps: OK'
