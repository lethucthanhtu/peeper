# Read-only snapshot of a folder: relative path | size | mtime (UTC ticks). Excludes nothing.
param([Parameter(Mandatory)][string]$Root, [Parameter(Mandatory)][string]$Out)
$rootFull = (Resolve-Path -LiteralPath $Root).Path.TrimEnd('\')
Get-ChildItem -LiteralPath $rootFull -Recurse -Force -ErrorAction SilentlyContinue |
  ForEach-Object {
    $rel = $_.FullName.Substring($rootFull.Length)
    if ($_.PSIsContainer) { "D|$rel" } else { "F|$rel|$($_.Length)|$($_.LastWriteTimeUtc.Ticks)" }
  } | Sort-Object | Set-Content -LiteralPath $Out -Encoding UTF8
