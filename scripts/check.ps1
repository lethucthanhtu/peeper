# Local CI. Runs under Windows PowerShell 5.1 and pwsh 7. Stops at the first failure.
param(
    [switch]$E2E
)
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'env.ps1')
. (Join-Path $PSScriptRoot 'bridges.ps1')
. (Join-Path $PSScriptRoot 'web.ps1')

$repo = (& git -C $PSScriptRoot rev-parse --show-toplevel).Trim()
Set-Location $repo
# Every bridge crate, found by its bridge.toml (ADR-0018); no step below names a vendor.
$bridges = @(Get-CamDeckBridges)
$excludeBridges = @($bridges | ForEach-Object { '--exclude'; $_.Crate })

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

# Fail at once, not after the whole run: -E2E must not skip the browser tests.
if ($E2E) {
    Invoke-Step 'web e2e prerequisites' { Assert-CamDeckE2E $repo }
}

# Cheap and git-only, so it runs before any cargo step. Baseline: scripts\file-size-baseline.txt.
Invoke-Step 'file size' { & (Join-Path $PSScriptRoot 'check-file-size.ps1') }
# fuzz/ is its own workspace, so a version bump leaves its lock file behind and only the Security
# workflow would notice. Fix: cargo update --workspace --manifest-path fuzz/Cargo.toml
Invoke-Step 'fuzz lock file' { cargo metadata --locked --format-version 1 --manifest-path fuzz/Cargo.toml | Out-Null }
Invoke-Step 'fmt' { cargo fmt --all -- --check }
Invoke-Step 'clippy' { cargo clippy --workspace --all-targets --all-features -- -D warnings }
Invoke-Step 'typos' { typos }
Invoke-Step 'machete' { cargo machete src tests helpers }
Invoke-Step 'check bridge without host' { cargo check -p camdeck-bridge --no-default-features }
# Each bridge is built in its own cargo run: one run with camdeck-app would unify the reqwest
# features and put rustls into peeper.exe (ADR-0012). The runs build the crates' bins
# (camdeck-bridge-conformance, camdeck-bridge-fake, camdeck and every bridge exe).
Invoke-Step 'build test binaries' {
    cargo build -p camdeck-bridge-testkit -p camdeck-app
    if ($LASTEXITCODE -ne 0) { return }
    # The panorama stitcher helper (ADR-0046) is built on its own, as package.ps1 does.
    cargo build -p camdeck-pano --features stitch --bin peeper-stitch
    foreach ($b in $bridges) {
        if ($LASTEXITCODE -ne 0) { return }
        cargo build -p $b.Crate
    }
}
# Bridge helpers are their own workspaces (not covered by --workspace above); package.ps1 copies
# their exes next to the bridge exe.
foreach ($b in $bridges) {
    foreach ($h in $b.Helpers) {
        Invoke-Step "helper $($h.Exe) ($($h.Target))" {
            cargo fmt --manifest-path $h.Manifest -- --check
            if ($LASTEXITCODE -ne 0) { return }
            cargo clippy --manifest-path $h.Manifest --target $h.Target --all-targets -- -D warnings
            if ($LASTEXITCODE -ne 0) { return }
            cargo test --manifest-path $h.Manifest --target $h.Target
            if ($LASTEXITCODE -ne 0) { return }
            cargo build --manifest-path $h.Manifest --target $h.Target
        }
    }
}
Invoke-Step 'package layout (debug)' { & (Join-Path $PSScriptRoot 'package.ps1') -Profile debug -NoBuild; $global:LASTEXITCODE = 0 }
foreach ($b in $bridges) {
    Invoke-Step "$($b.Id) conformance" {
        $debugDir = Join-Path $env:CARGO_TARGET_DIR 'debug'
        & (Join-Path $debugDir 'camdeck-bridge-conformance.exe') `
            --bridge (Join-Path (Join-Path (Join-Path $debugDir 'bridges') $b.Id) $b.Exec) `
            --fixture $b.Fixture
    }
}
# camdeck-lan also uses reqwest. Building a TLS bridge in the same cargo run would turn on
# reqwest's rustls-no-provider for camdeck-lan too, and its HTTP client would then panic for lack
# of a crypto provider (ADR-0012). So each bridge is tested in its own run.
# helper_decode runs the i686 helper built above; it must not skip here.
Invoke-Step 'nextest' {
    $env:CAMDECK_REQUIRE_HELPER = '1'
    cargo nextest run --workspace --all-features --exclude camdeck-mobile @excludeBridges
}
# camdeck-mobile installs ring as the rustls default provider (ADR-0043), which other crates'
# tests must not inherit, so it runs on its own.
Invoke-Step 'nextest camdeck-mobile' { cargo nextest run -p camdeck-mobile }
foreach ($b in $bridges) {
    Invoke-Step "nextest $($b.Crate)" {
        $env:CAMDECK_REQUIRE_CONFORMANCE = '1'
        cargo nextest run -p $b.Crate --all-features
    }
}
Invoke-Step 'deny' { & (Join-Path $PSScriptRoot 'deny.ps1') }
Invoke-Step 'audit' { cargo audit }
Invoke-Step 'check-deps' { & (Join-Path $PSScriptRoot 'check-deps.ps1'); $global:LASTEXITCODE = 0 }
Invoke-Step 'third-party notices' {
    $path = Join-Path $repo 'THIRD_PARTY_NOTICES.md'
    if (-not (Test-Path $path)) { throw 'THIRD_PARTY_NOTICES.md is missing' }
    $text = Get-Content -Raw $path
    if ($text -notmatch 'FFmpeg' -or $text -notmatch 'LGPL-2\.1') { throw 'notice must mention FFmpeg LGPL-2.1' }
    if ($text -notmatch 'https://ffmpeg\.org/releases/ffmpeg-9\.0\.2\.tar\.xz') { throw 'notice must link the FFmpeg source' }
    foreach ($needle in @('avcodec-63', 'avformat-63', 'avutil-61', 'swscale-10', 'swresample-7', 'mediamtx',
            'LGPL-2.1-or-later', 'https://github.com/BtbN/FFmpeg-Builds', 'yolox_nano.onnx', 'tract')) {
        if (-not $text.Contains($needle)) { throw "notice must mention $needle" }
    }
    $ffmpeg = Join-Path $env:FFMPEG_DIR 'bin\ffmpeg.exe'
    if (-not (Test-Path $ffmpeg)) { throw "ffmpeg.exe not found at $ffmpeg" }
    $buildconf = (& $ffmpeg -hide_banner -buildconf 2>&1 | Out-String)
    if ($buildconf -match '--enable-gpl') { throw 'shipped FFmpeg build must not use --enable-gpl' }
    $global:LASTEXITCODE = 0
}

# The Claude Desktop extension (ADR-0047) is a Node program with no dependencies; its tests use
# Node's built-in runner (scripts\test-extension.ps1). Skipped, not failed, when Node is missing.
Invoke-Step 'claude-desktop extension tests' {
    if (-not (Get-Command node -ErrorAction SilentlyContinue)) {
        Write-Host 'skip: claude-desktop extension tests (no node)'
        $global:LASTEXITCODE = 0
        return
    }
    & (Join-Path $PSScriptRoot 'test-extension.ps1')
}

$hasWeb = Test-CamDeckWeb $repo
Invoke-Step 'web' {
    if (-not $hasWeb) {
        Write-Host 'skip: web (no web/ or no pnpm)'
        $global:LASTEXITCODE = 0
        return
    }
    pnpm -C web install --frozen-lockfile
    if ($LASTEXITCODE -ne 0) { return }
    pnpm -C web test
    if ($LASTEXITCODE -ne 0) { return }
    pnpm -C web build
}
if ($E2E) {
    Invoke-Step 'web e2e' {
        Assert-CamDeckE2E $repo
        pnpm -C web e2e
    }
}

Write-Host 'All checks passed.'
