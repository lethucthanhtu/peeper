# Dot-source this file (`. .\scripts\mobile-env.ps1`) AFTER `. .\scripts\env.ps1` in every shell that
# builds the Android/iOS targets or the Android app (cargo-ndk, gradle, adb, emulator).
# It is idempotent and never downloads anything. Windows PowerShell 5.1 syntax.
#
# Layout (everything on E:, nothing on C:):
#   E:\Applications\JDK\<17.x>                 JAVA_HOME (Temurin 17)
#   E:\Applications\Android\Sdk                ANDROID_HOME / ANDROID_SDK_ROOT (+ ndk\<ver> = ANDROID_NDK_HOME)
#   E:\Applications\Android\user               ANDROID_USER_HOME (+ emu\ = ANDROID_EMULATOR_HOME)
#   E:\Applications\Android\avd                ANDROID_AVD_HOME (AVD "peeper-test")
#   E:\Applications\Gradle\<8.x>               gradle distribution; Gradle\home = GRADLE_USER_HOME
#
# CI mode: the GitHub workflows set CAMDECK_CI=1. A hosted runner has no E: drive, so in that mode
# the runner-provided JAVA_HOME / ANDROID_HOME / ANDROID_SDK_ROOT / ANDROID_NDK_HOME and the
# user/AVD/Gradle homes are left alone (the NDK is only looked up under the SDK when the runner did
# not set ANDROID_NDK_HOME). Without CAMDECK_CI the E: layout above is forced, so a stray user-level
# JAVA_HOME on C: cannot leak into a build.
$camdeckCi = $env:CAMDECK_CI -eq '1'

function Get-CamDeckLatestDir([string]$Parent, [string]$Pattern, [string]$What) {
    if (-not (Test-Path -LiteralPath $Parent -PathType Container)) {
        throw "mobile-env.ps1: $What folder '$Parent' is missing. Install it first."
    }
    $dirs = @(Get-ChildItem -LiteralPath $Parent -Directory | Where-Object { $_.Name -match $Pattern })
    if ($dirs.Count -eq 0) { throw "mobile-env.ps1: no $What matching '$Pattern' under '$Parent'." }
    # Numeric version order, so 8.14.8 sorts above 8.9.
    $sorted = $dirs | Sort-Object { [version](($_.Name -replace '[^0-9.].*$', '').TrimEnd('.')) } -Descending
    return @($sorted)[0].FullName
}

function Assert-CamDeckDir([string]$Name, [string]$Path) {
    if (-not $Path -or -not (Test-Path -LiteralPath $Path -PathType Container)) {
        throw "mobile-env.ps1: $Name='$Path' is not an existing folder."
    }
}

function Assert-CamDeckOnE([string]$Name, [string]$Path) {
    if (-not ([bool]$Path -and ($Path -replace '/', '\').ToUpperInvariant().StartsWith('E:\'))) {
        throw "mobile-env.ps1: $Name='$Path' is not on E:\. Nothing CamDeck builds or writes may go on C:."
    }
}

if ($camdeckCi) {
    if (-not $env:ANDROID_SDK_ROOT) { $env:ANDROID_SDK_ROOT = $env:ANDROID_HOME }
    if (-not $env:ANDROID_HOME) { $env:ANDROID_HOME = $env:ANDROID_SDK_ROOT }
    if (-not $env:ANDROID_NDK_HOME -and $env:ANDROID_HOME) {
        $env:ANDROID_NDK_HOME = Get-CamDeckLatestDir (Join-Path $env:ANDROID_HOME 'ndk') '^\d' 'Android NDK'
    }
} else {
    $env:JAVA_HOME = Get-CamDeckLatestDir 'E:\Applications\JDK' '^17\.' 'JDK 17'
    $env:ANDROID_HOME = 'E:\Applications\Android\Sdk'
    $env:ANDROID_SDK_ROOT = $env:ANDROID_HOME
    $env:ANDROID_NDK_HOME = Get-CamDeckLatestDir (Join-Path $env:ANDROID_HOME 'ndk') '^\d' 'Android NDK'
    $env:ANDROID_USER_HOME = 'E:\Applications\Android\user'
    $env:ANDROID_EMULATOR_HOME = Join-Path $env:ANDROID_USER_HOME 'emu'
    $env:ANDROID_AVD_HOME = 'E:\Applications\Android\avd'
    $env:GRADLE_USER_HOME = 'E:\Applications\Gradle\home'
    $env:KONAN_DATA_DIR = 'E:\Applications\Gradle\konan'
    foreach ($dir in $env:ANDROID_USER_HOME, $env:ANDROID_EMULATOR_HOME, $env:ANDROID_AVD_HOME, $env:GRADLE_USER_HOME) {
        New-Item -ItemType Directory -Force -Path $dir | Out-Null
    }
}

$camdeckGradle = if ($camdeckCi) { $null } else { Get-CamDeckLatestDir 'E:\Applications\Gradle' '^8\.' 'Gradle 8.x' }

Assert-CamDeckDir 'JAVA_HOME' $env:JAVA_HOME
Assert-CamDeckDir 'ANDROID_HOME' $env:ANDROID_HOME
Assert-CamDeckDir 'ANDROID_NDK_HOME' $env:ANDROID_NDK_HOME
if (-not $camdeckCi) {
    foreach ($name in 'JAVA_HOME', 'ANDROID_HOME', 'ANDROID_SDK_ROOT', 'ANDROID_NDK_HOME', 'ANDROID_USER_HOME',
                      'ANDROID_AVD_HOME', 'GRADLE_USER_HOME', 'TMP', 'TEMP') {
        Assert-CamDeckOnE $name ([Environment]::GetEnvironmentVariable($name))
    }
}

$camdeckPathDirs = @(
    (Join-Path $env:JAVA_HOME 'bin'),
    (Join-Path $env:ANDROID_HOME 'platform-tools'),
    (Join-Path $env:ANDROID_HOME 'emulator'),
    (Join-Path $env:ANDROID_HOME 'cmdline-tools\latest\bin')
)
if ($camdeckGradle) { $camdeckPathDirs = @((Join-Path $camdeckGradle 'bin')) + $camdeckPathDirs }

# Every folder the build needs must exist, with one clear error instead of a cryptic "tool not found" later.
# The emulator folder is only needed to run an AVD, so a CI runner without it is tolerated.
foreach ($dir in $camdeckPathDirs) {
    if (-not (Test-Path -LiteralPath $dir -PathType Container)) {
        if ($camdeckCi -and $dir -like '*\emulator') { continue }
        throw "mobile-env.ps1: $dir is missing. Install the matching Android SDK package / JDK / Gradle first."
    }
}

# Prepend to PATH only once, so dot-sourcing twice is harmless.
foreach ($dir in $camdeckPathDirs) {
    if (-not (Test-Path -LiteralPath $dir -PathType Container)) { continue }
    $parts = $env:PATH -split ';'
    if ($parts -notcontains $dir) { $env:PATH = "$dir;$env:PATH" }
}
