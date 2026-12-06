# Builds the Claude Desktop extension (MCPB) from extensions/claude-desktop into <OutDir>\peeper.mcpb.
#   -OutDir  folder for peeper.mcpb (created if missing, the file is overwritten)  (required)
#   -Test    run the extension's unit tests first (scripts/test-extension.ps1); stop if they fail
# The zip has manifest.json at its root and the files under server/ (no test/, no node_modules/).
# The manifest `version` is stamped, in the zipped copy only, from `[workspace.package] version` in
# the root Cargo.toml, so the extension always matches the app. The zip is deterministic: entries
# sorted by name (manifest.json first), forward slashes, fixed timestamps, no extra attributes.
# Runs under pwsh 7.
param(
    [Parameter(Mandatory = $true)]
    [string]$OutDir,
    [switch]$Test
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

$repo = Split-Path -Parent $PSScriptRoot
$src = Join-Path $repo 'extensions/claude-desktop'
$manifestPath = Join-Path $src 'manifest.json'

if ($Test) {
    Write-Host '==> extension tests'
    & (Join-Path $PSScriptRoot 'test-extension.ps1')
    if ($LASTEXITCODE -ne 0) { throw "extension tests failed (exit $LASTEXITCODE)" }
}

# The app version: the `version` line inside [workspace.package].
$cargo = Get-Content -LiteralPath (Join-Path $repo 'Cargo.toml') -Raw
$section = [regex]::Match($cargo, '(?ms)^\[workspace\.package\]\s*\r?\n(.*?)(?=^\[|\z)')
if (-not $section.Success) { throw 'Cargo.toml has no [workspace.package] section' }
$ver = [regex]::Match($section.Groups[1].Value, '(?m)^version\s*=\s*"([^"]+)"')
if (-not $ver.Success) { throw 'Cargo.toml [workspace.package] has no version' }
$version = $ver.Groups[1].Value
if ($version -notmatch '^\d+\.\d+\.\d+(-[0-9A-Za-z.-]+)?$') { throw "workspace version '$version' is not semver" }

# The manifest must parse and carry what the MCPB format requires.
$manifestText = [System.IO.File]::ReadAllText($manifestPath, [System.Text.UTF8Encoding]::new($false))
try { $manifest = $manifestText | ConvertFrom-Json } catch { throw "manifest.json is not valid JSON: $($_.Exception.Message)" }
foreach ($key in 'manifest_version', 'name', 'version', 'description', 'author', 'server') {
    if (-not $manifest.PSObject.Properties[$key]) { throw "manifest.json has no '$key'" }
}
$entry = Join-Path $src ($manifest.server.entry_point -replace '/', [System.IO.Path]::DirectorySeparatorChar)
if (-not (Test-Path -LiteralPath $entry -PathType Leaf)) { throw "server.entry_point '$($manifest.server.entry_point)' does not exist" }
if ($manifest.PSObject.Properties['icon'] -and -not (Test-Path -LiteralPath (Join-Path $src $manifest.icon) -PathType Leaf)) {
    throw "icon '$($manifest.icon)' does not exist"
}

# Stamp the top-level "version" (the line indented by two spaces) and check it took.
$stamp = [regex]::new('(?m)^(  "version"\s*:\s*")[^"]*(")')
if (-not $stamp.IsMatch($manifestText)) { throw 'manifest.json: top-level "version" line not found' }
$stamped = $stamp.Replace($manifestText, ('${1}' + $version + '${2}'), 1)
if ((($stamped | ConvertFrom-Json).version) -ne $version) { throw 'stamping the manifest version failed' }
if ($manifest.version -ne $version) {
    Write-Host "note: source manifest version is $($manifest.version); the package gets $version (Cargo.toml)"
}

# Files to pack: everything except test/ and node_modules/, manifest.json first, then by zip name.
$skip = '^(test|node_modules)/', '/node_modules/'
$files = Get-ChildItem -LiteralPath $src -Recurse -File | ForEach-Object {
    $rel = $_.FullName.Substring($src.Length).TrimStart('\', '/').Replace('\', '/')
    [pscustomobject]@{ Name = $rel; Path = $_.FullName }
} | Where-Object {
    $n = $_.Name
    -not ($skip | Where-Object { $n -match $_ })
} | Sort-Object -Property @{ Expression = { $_.Name -ne 'manifest.json' } }, Name -CaseSensitive

New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
$outFile = Join-Path (Resolve-Path -LiteralPath $OutDir).Path 'peeper.mcpb'
$tmp = "$outFile.tmp"
if (Test-Path -LiteralPath $tmp) { Remove-Item -LiteralPath $tmp -Force }

Add-Type -AssemblyName System.IO.Compression
$stamp1980 = [System.DateTimeOffset]::new(1980, 1, 1, 0, 0, 0, [System.TimeSpan]::Zero)
$fs = [System.IO.File]::Create($tmp)
try {
    $zip = [System.IO.Compression.ZipArchive]::new($fs, [System.IO.Compression.ZipArchiveMode]::Create, $false)
    try {
        foreach ($f in $files) {
            if ($f.Name -eq 'manifest.json') {
                $bytes = [System.Text.UTF8Encoding]::new($false).GetBytes($stamped)
            } else {
                $bytes = [System.IO.File]::ReadAllBytes($f.Path)
            }
            $e = $zip.CreateEntry($f.Name, [System.IO.Compression.CompressionLevel]::Optimal)
            $e.LastWriteTime = $stamp1980
            $s = $e.Open()
            try { $s.Write($bytes, 0, $bytes.Length) } finally { $s.Dispose() }
        }
    } finally { $zip.Dispose() }
} finally { $fs.Dispose() }
Move-Item -LiteralPath $tmp -Destination $outFile -Force

Write-Host "Peeper extension $version, $(@($files).Count) files"
Write-Output $outFile
