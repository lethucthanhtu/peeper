<#
.SYNOPSIS
  Builds the Rust engine (camdeck-mobile) for Android and generates the Kotlin bindings.
.DESCRIPTION
  Output (both gitignored, never committed):
    app/src/main/jniLibs/<abi>/libcamdeck_mobile.so   native libraries (arm64-v8a, x86_64)
    app/build/generated/uniffi/kotlin/                UniFFI Kotlin bindings
  Run once before `gradlew assembleDebug`, and again whenever src/camdeck-mobile changes.
  Windows PowerShell 5.1 syntax.
.PARAMETER Release
  Build the release profile (default is debug).
#>
param([switch]$Release)

$ErrorActionPreference = 'Stop'
$here = $PSScriptRoot
$repo = (Resolve-Path (Join-Path $here '..\..')).Path

# env.ps1 also demands the FFmpeg tools folder, which the mobile engine does not use. It sets the
# cargo variables before it checks that, so a failure there is tolerated and the cargo variables
# are filled in by hand when it did not get that far.
try {
    . (Join-Path $repo 'scripts\env.ps1')
} catch {
    Write-Warning "env.ps1 failed ($($_.Exception.Message)); using the cargo defaults for the mobile build."
}
$ci = $env:CAMDECK_CI -eq '1'
if (-not $env:RUSTUP_HOME) {
    $env:RUSTUP_HOME = if ($ci) { Join-Path $env:USERPROFILE '.rustup' } else { 'E:\Applications\Rust\rustup' }
}
if (-not $env:CARGO_HOME) {
    $env:CARGO_HOME = if ($ci) { Join-Path $env:USERPROFILE '.cargo' } else { 'E:\Applications\Rust\cargo' }
}
if (-not $env:CARGO_TARGET_DIR) {
    $env:CARGO_TARGET_DIR = if ($env:CAMDECK_TARGET_DIR) { $env:CAMDECK_TARGET_DIR } elseif ($ci) {
        Join-Path $repo 'target'
    } else {
        Join-Path 'E:\Applications\CargoTarget\camdeck' (Split-Path -Leaf $repo)
    }
}
$cargoBin = Join-Path $env:CARGO_HOME 'bin'
if ((Test-Path -LiteralPath $cargoBin) -and (($env:PATH -split ';') -notcontains $cargoBin)) {
    $env:PATH = "$cargoBin;$env:PATH"
}

. (Join-Path $repo 'scripts\mobile-env.ps1')

# Android 15 devices with 16 KB pages need 16 KB aligned segments; NDK r27 still defaults to 4 KB.
# Set per target so the host-side bindgen build (MSVC linker) is left alone.
$alignFlag = '-C link-arg=-Wl,-z,max-page-size=16384'
foreach ($name in 'CARGO_TARGET_AARCH64_LINUX_ANDROID_RUSTFLAGS', 'CARGO_TARGET_X86_64_LINUX_ANDROID_RUSTFLAGS') {
    $current = [Environment]::GetEnvironmentVariable($name)
    if ($current -notlike '*max-page-size*') {
        [Environment]::SetEnvironmentVariable($name, "$current $alignFlag".Trim())
    }
}

$profileDir = if ($Release) { 'release' } else { 'debug' }
$profileArgs = if ($Release) { @('--release') } else { @() }
$jniLibs = Join-Path $here 'app\src\main\jniLibs'
$outDir = Join-Path $here 'app\build\generated\uniffi\kotlin'

Push-Location $repo
try {
    cargo ndk -t arm64-v8a -t x86_64 -o $jniLibs build -p camdeck-mobile @profileArgs
    if ($LASTEXITCODE -ne 0) { throw "cargo ndk build failed (exit $LASTEXITCODE)" }

    $library = Join-Path $env:CARGO_TARGET_DIR "aarch64-linux-android\$profileDir\libcamdeck_mobile.so"
    if (-not (Test-Path -LiteralPath $library)) { throw "missing $library after the build" }

    if (Test-Path -LiteralPath $outDir) { Remove-Item -LiteralPath $outDir -Recurse -Force }
    New-Item -ItemType Directory -Force -Path $outDir | Out-Null
    # The bindgen binary is a host tool, so it must not be built for the Android target.
    $uniffiConfig = Join-Path $here 'uniffi.toml'
    cargo run -p camdeck-mobile --features bindgen --bin uniffi-bindgen @profileArgs -- generate `
        --library $library --language kotlin --config $uniffiConfig --out-dir $outDir
    if ($LASTEXITCODE -ne 0) { throw "uniffi-bindgen failed (exit $LASTEXITCODE)" }
} finally {
    Pop-Location
}
Write-Host "Native libraries: $jniLibs"
Write-Host "Kotlin bindings:  $outDir"
