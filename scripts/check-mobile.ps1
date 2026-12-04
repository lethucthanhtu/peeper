# Mobile gate (ADR-0035): `cargo check --lib` of every non-UI crate for the mobile targets.
# Runs under Windows PowerShell 5.1 and pwsh 7. Stops at the first failure.
#   -Target  android | ios | all   (default: all)
# ring (ADR-0036) needs Apple's C toolchain on iOS. On a host that is not macOS the iOS pass
# therefore checks only the crates that do not depend on ring and skips the rest with a notice;
# ios.yml runs the full pass on a macOS runner.
param(
    [ValidateSet('android', 'ios', 'all')]
    [string]$Target = 'all'
)
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'env.ps1')
. (Join-Path $PSScriptRoot 'mobile-env.ps1')

$repo = (& git -C $PSScriptRoot rev-parse --show-toplevel).Trim()
Set-Location $repo

# Every crate that is not UI and not test support. camdeck-app (egui) and camdeck-bridge-testkit
# are desktop-only.
$crates = @(
    'camdeck-core'
    'camdeck-config'
    'camdeck-lan'
    'camdeck-media'
    'camdeck-bridge'
    'camdeck-bridge-sdk'
    'camdeck-bridge-ezviz'
    'camdeck-bridge-imou'
    'camdeck-mobile'
)
# Crates that pull in ring (rustls) and so need a C toolchain for the target.
$needsRing = @('camdeck-bridge-ezviz', 'camdeck-bridge-imou', 'camdeck-mobile')
$triples = @{
    android = 'aarch64-linux-android'
    ios     = 'aarch64-apple-ios'
}
$wanted = if ($Target -eq 'all') { @('android', 'ios') } else { @($Target) }

function Invoke-Step([string]$Name, [scriptblock]$Body) {
    Write-Host "==> $Name"
    # Native tools write progress to stderr; judge native steps by exit code only.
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

foreach ($t in $wanted) {
    $triple = $triples[$t]
    $noApple = $t -eq 'ios' -and -not $IsMacOS -and $env:OS -eq 'Windows_NT'
    if ($t -eq 'android') {
        # ring (ADR-0036) compiles C and assembly: point cc-rs at the NDK clang. cargo-ndk does
        # this for real builds; a bare `cargo check` has to do it itself.
        $prebuilt = Get-ChildItem -LiteralPath (Join-Path $env:ANDROID_NDK_HOME 'toolchains\llvm\prebuilt') -Directory |
            Select-Object -First 1
        $llvm = Join-Path $prebuilt.FullName 'bin'
        $ext = if ($env:OS -eq 'Windows_NT') { '.cmd' } else { '' }
        $env:CC_aarch64_linux_android = Join-Path $llvm "aarch64-linux-android24-clang$ext"
        $env:AR_aarch64_linux_android = Join-Path $llvm ('llvm-ar' + $(if ($env:OS -eq 'Windows_NT') { '.exe' } else { '' }))
    }
    $installed = @(rustup target list --installed)
    if ($installed -notcontains $triple) {
        Invoke-Step "rustup target add $triple" { rustup target add $triple }
    }
    foreach ($c in $crates) {
        if ($noApple -and $needsRing -contains $c) {
            Write-Host "SKIPPED: check $c ($triple): ring needs a macOS host; ios.yml covers it"
            continue
        }
        Invoke-Step "check $c ($triple)" { cargo check -p $c --lib --target $triple }
    }
}
Write-Host 'mobile check: OK'
