# File-size ratchet for tracked .rs files. Runs under Windows PowerShell 5.1 and pwsh 7; needs
# only git, no cargo. check.ps1 runs it before any build step.
#
# Rule: a .rs file may have at most 800 lines (counted like `wc -l`: newline characters). Files
# that were already longer when the ratchet began are listed in scripts/file-size-baseline.txt
# (`<lines> <path>`, sorted by path). A baselined file may not grow past its baseline count.
#
# Check mode (default) fails on:
#   - a file not in the baseline that is over 800 lines,
#   - a baselined file that is longer than its baseline count,
#   - a stale baseline entry: the file is gone, or is now 800 lines or fewer. The baseline must
#     stay tight, so run -Update and commit the result.
# A baselined file that shrank but is still over 800 lines passes, with a hint to run -Update.
#
#   -Update  rewrites the baseline from the tree: drops files now <= 800, lowers counts. It never
#            raises a count or adds a file; it refuses (and writes nothing) while a violation
#            of the first two kinds above exists.
#   -Init    creates the baseline from the tree. Refuses to overwrite an existing baseline.
#
# vendored code under third_party/ is skipped: it follows upstream's layout, not ours.
# -Root and -Baseline exist for tests; the defaults are the repo that holds this script.
param(
    [switch]$Update,
    [switch]$Init,
    [string]$Root,
    [string]$Baseline
)
$ErrorActionPreference = 'Stop'

$limit = 800
$skipPrefixes = @('third_party/')
if ($Update -and $Init) { throw '-Update and -Init are mutually exclusive' }
if (-not $Root) { $Root = (& git -C $PSScriptRoot rev-parse --show-toplevel).Trim() }
if (-not $Baseline) { $Baseline = Join-Path $PSScriptRoot 'file-size-baseline.txt' }

$header = @(
    '# Line counts of .rs files that were over the 800-line limit when the ratchet began.',
    '# scripts/check-file-size.ps1 (run by check.ps1) fails when a listed file grows past its',
    '# count, when an unlisted .rs file passes 800 lines, or when an entry is stale (file gone or',
    '# now <= 800 lines). Shrink a file, then run `scripts\check-file-size.ps1 -Update` and commit',
    '# this file. Never edit counts upwards by hand; split the file instead.',
    '# Format: <lines> <repo-relative path>, sorted by path.'
)

# Current line counts of every tracked .rs file that exists in the work tree.
$tracked = @(& git -C $Root -c core.quotepath=off ls-files '*.rs')
if ($LASTEXITCODE -ne 0) { throw 'git ls-files failed' }
$current = @{}
foreach ($path in $tracked) {
    $skip = $false
    foreach ($prefix in $skipPrefixes) { if ($path.StartsWith($prefix)) { $skip = $true } }
    $full = Join-Path $Root $path
    if ($skip -or -not (Test-Path -LiteralPath $full -PathType Leaf)) { continue }
    $text = [IO.File]::ReadAllText($full)
    $current[$path] = $text.Length - $text.Replace("`n", '').Length
}

# Ordinal order, so 5.1 and 7 (and every culture) write the same file.
function Get-Sorted($Keys) {
    $arr = [string[]]@($Keys)
    [Array]::Sort($arr, [StringComparer]::Ordinal)
    return $arr
}

function Write-Baseline([hashtable]$Counts) {
    $lines = @($header)
    foreach ($path in (Get-Sorted $Counts.Keys)) { $lines += "$($Counts[$path]) $path" }
    [IO.File]::WriteAllText($Baseline, (($lines -join "`n") + "`n"), (New-Object Text.UTF8Encoding $false))
}

if ($Init) {
    if (Test-Path -LiteralPath $Baseline) { Write-Host "check-file-size: $Baseline exists; delete it to re-create"; exit 1 }
    $counts = @{}
    foreach ($path in $current.Keys) { if ($current[$path] -gt $limit) { $counts[$path] = $current[$path] } }
    Write-Baseline $counts
    Write-Host "check-file-size: wrote $($counts.Count) entries to $Baseline"
    exit 0
}

if (-not (Test-Path -LiteralPath $Baseline)) { Write-Host "check-file-size: baseline $Baseline is missing (-Init creates it)"; exit 1 }
$base = @{}
foreach ($line in [IO.File]::ReadAllLines($Baseline)) {
    if ($line -match '^\s*(#|$)') { continue }
    if ($line -notmatch '^(\d+) (\S.*)$') { throw "malformed baseline line: $line" }
    $base[$Matches[2]] = [int]$Matches[1]
}

$grew = @()    # over the limit and new, or longer than the baseline: fails check and update
$stale = @()   # baseline entry for a missing or now small file: fails check, update drops it
$shrunk = @()  # still over the limit but below the baseline: passes, update lowers it
foreach ($path in (Get-Sorted $current.Keys)) {
    $n = $current[$path]
    if ($n -le $limit) { continue }
    if (-not $base.ContainsKey($path)) { $grew += "$path has $n lines; the limit is $limit and it is not in the baseline. Split it." }
    elseif ($n -gt $base[$path]) { $grew += "$path grew from $($base[$path]) to $n lines (limit $limit). Split it instead of growing it." }
    elseif ($n -lt $base[$path]) { $shrunk += $path }
}
foreach ($path in (Get-Sorted $base.Keys)) {
    if (-not $current.ContainsKey($path)) { $stale += "$path is in the baseline but no longer exists." }
    elseif ($current[$path] -le $limit) { $stale += "$path is now $($current[$path]) lines (limit $limit) but is still in the baseline." }
}

if ($Update) {
    if ($grew.Count -gt 0) {
        $grew | ForEach-Object { Write-Host "check-file-size: $_" }
        Write-Host 'check-file-size: -Update never raises or adds entries; baseline not changed.'
        exit 1
    }
    $counts = @{}
    foreach ($path in $base.Keys) { if ($current.ContainsKey($path) -and $current[$path] -gt $limit) { $counts[$path] = $current[$path] } }
    Write-Baseline $counts
    Write-Host "check-file-size: baseline updated ($($base.Count) -> $($counts.Count) entries)"
    exit 0
}

$failed = @($grew) + @($stale)
if ($failed.Count -gt 0) {
    $failed | ForEach-Object { Write-Host "check-file-size: $_" }
    if ($stale.Count -gt 0) { Write-Host 'check-file-size: run scripts\check-file-size.ps1 -Update and commit the baseline.' }
    exit 1
}
if ($shrunk.Count -gt 0) {
    Write-Host "check-file-size: $($shrunk.Count) baselined file(s) shrank; run scripts\check-file-size.ps1 -Update to lower the baseline."
}
Write-Host "check-file-size: OK ($($current.Count) files, $($base.Count) baselined over $limit)"
exit 0
