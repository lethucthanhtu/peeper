# Local CI. Runs under Windows PowerShell 5.1 and pwsh 7. Stops at the first failure.
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'env.ps1')

$repo = (& git -C $PSScriptRoot rev-parse --show-toplevel).Trim()
Set-Location $repo

function Invoke-Step([string]$Name, [scriptblock]$Body) {
    Write-Host "==> $Name"
    # Native tools write progress to stderr; under 'Stop' PowerShell can treat that as an error.
    # Judge native steps by exit code only.
    $prev = $ErrorActionPreference
    $ErrorActionPreference = 'Continue'
    try {
        $global:LASTEXITCODE = 0
        & $Body
        if ($LASTEXITCODE -ne 0) { throw "exit code $LASTEXITCODE" }
    } catch {
        Write-Host "FAILED: $Name ($($_.Exception.Message))"
        exit 1
    } finally {
        $ErrorActionPreference = $prev
    }
}

Invoke-Step 'fmt' { cargo fmt --all -- --check }
Invoke-Step 'clippy' { cargo clippy --workspace --all-targets --all-features -- -D warnings }
Invoke-Step 'check bridge without host' { cargo check -p camdeck-bridge --no-default-features }
Invoke-Step 'build test binaries' { cargo build -p camdeck-bridge-testkit -p camdeck-app }
Invoke-Step 'nextest' { cargo nextest run --workspace --all-features }
Invoke-Step 'deny' { cargo deny check }
Invoke-Step 'audit' { cargo audit }
Invoke-Step 'check-deps' { & (Join-Path $PSScriptRoot 'check-deps.ps1'); $global:LASTEXITCODE = 0 }
Invoke-Step 'third-party notices' {
    $path = Join-Path $repo 'THIRD_PARTY_NOTICES.md'
    if (-not (Test-Path $path)) { throw 'THIRD_PARTY_NOTICES.md is missing' }
    $text = Get-Content -Raw $path
    if ($text -notmatch 'FFmpeg' -or $text -notmatch 'LGPL-2\.1') { throw 'notice must mention FFmpeg LGPL-2.1' }
    if ($text -notmatch 'https://ffmpeg\.org/releases/ffmpeg-9\.0\.2\.tar\.xz') { throw 'notice must link the FFmpeg source' }
    foreach ($needle in @('avcodec-63', 'avutil-61', 'swscale-10', 'swresample-7', 'mediamtx',
            'LGPL-2.1-or-later', 'https://github.com/BtbN/FFmpeg-Builds')) {
        if (-not $text.Contains($needle)) { throw "notice must mention $needle" }
    }
    $ffmpeg = Join-Path $env:FFMPEG_DIR 'bin\ffmpeg.exe'
    if (-not (Test-Path $ffmpeg)) { throw "ffmpeg.exe not found at $ffmpeg" }
    $buildconf = (& $ffmpeg -hide_banner -buildconf 2>&1 | Out-String)
    if ($buildconf -match '--enable-gpl') { throw 'shipped FFmpeg build must not use --enable-gpl' }
    $global:LASTEXITCODE = 0
}

Write-Host 'All checks passed.'
