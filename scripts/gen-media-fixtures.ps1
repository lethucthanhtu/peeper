# Regenerates the committed test media in tests/fixtures/media (Task 16).
# Run once by a developer; tests never encode. Needs an NVIDIA GPU for hevc_nvenc.
# Windows PowerShell 5.1 syntax. Dot-source scripts\env.ps1 first (it sets FFMPEG_DIR).
$ErrorActionPreference = 'Stop'

$repo = (& git -C $PSScriptRoot rev-parse --show-toplevel) -replace '/', '\'
if (-not $env:FFMPEG_DIR) { throw 'gen-media-fixtures.ps1: FFMPEG_DIR is not set; dot-source scripts\env.ps1 first' }
$ffmpeg = Join-Path $env:FFMPEG_DIR 'bin\ffmpeg.exe'
if (-not (Test-Path -LiteralPath $ffmpeg -PathType Leaf)) { throw "gen-media-fixtures.ps1: $ffmpeg is missing" }

$out = Join-Path $repo 'tests\fixtures\media'
New-Item -ItemType Directory -Force -Path $out | Out-Null

$hevc = Join-Path $out 'hevc-1440p.mp4'
$h264 = Join-Path $out 'h264-720p.mp4'

# kvazaar crashes (0xC0000005) in the pinned build, so HEVC uses NVENC.
& $ffmpeg -hide_banner -loglevel error -y -f lavfi -i 'testsrc2=size=2560x1440:rate=25' -t 10 `
    -c:v hevc_nvenc -profile:v main -g 25 -bf 0 -pix_fmt yuv420p -an $hevc
if ($LASTEXITCODE -ne 0) { throw "ffmpeg failed for $hevc" }

# Profile high as in spike S1.
& $ffmpeg -hide_banner -loglevel error -y -f lavfi -i 'testsrc2=size=1280x720:rate=25' -t 10 `
    -c:v libopenh264 -profile:v high -g 25 -pix_fmt yuv420p -an $h264
if ($LASTEXITCODE -ne 0) { throw "ffmpeg failed for $h264" }

foreach ($f in $hevc, $h264) {
    $item = Get-Item -LiteralPath $f
    if ($item.Length -ge 5MB) { throw "$f is $($item.Length) bytes; the limit is 5 MB" }
    # .NET directly: Get-FileHash is not always loadable (module autoload off).
    $sha = [System.Security.Cryptography.SHA256]::Create()
    $stream = [System.IO.File]::OpenRead($f)
    try { $bytes = $sha.ComputeHash($stream) } finally { $stream.Dispose(); $sha.Dispose() }
    $hash = -join ($bytes | ForEach-Object { $_.ToString('x2') })
    Write-Output ("{0}  {1}  {2} bytes" -f $hash, $item.Name, $item.Length)
}
