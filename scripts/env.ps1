# Dot-source this file (`. .\scripts\env.ps1`) in every shell that runs cargo.
# It is idempotent and never downloads anything. Windows PowerShell 5.1 syntax.
#
# CI mode: the GitHub workflows set CAMDECK_CI=1. A hosted runner has no E: drive, so in that mode
# the runner's own cargo/rustup homes and temp folder are kept, the target dir defaults to
# <repo>\target (or CAMDECK_TARGET_DIR) and the E: checks are skipped. Without CAMDECK_CI
# nothing below changes.
$camdeckCi = $env:CAMDECK_CI -eq '1'

function Test-CamDeckOnE([string]$Path) {
    return [bool]$Path -and ($Path -replace '/', '\').ToUpperInvariant().StartsWith('E:\')
}

$camdeckRepo = (& git -C $PSScriptRoot rev-parse --show-toplevel) -replace '/', '\'
if (-not $camdeckRepo) { throw 'env.ps1: not inside a git checkout' }

if (-not $env:RUSTUP_HOME) {
    $env:RUSTUP_HOME = if ($camdeckCi) { Join-Path $env:USERPROFILE '.rustup' } else { 'E:\Applications\Rust\rustup' }
}
if (-not $env:CARGO_HOME) {
    $env:CARGO_HOME = if ($camdeckCi) { Join-Path $env:USERPROFILE '.cargo' } else { 'E:\Applications\Rust\cargo' }
}

# Always one target dir per worktree, so parallel workers never share or lock one, and the
# coordinator can delete it after merging. A user-level CARGO_TARGET_DIR (shared by other
# projects) is ignored here on purpose; set CAMDECK_TARGET_DIR to override.
$env:CARGO_TARGET_DIR = if ($env:CAMDECK_TARGET_DIR) { $env:CAMDECK_TARGET_DIR } elseif ($camdeckCi) {
    Join-Path $camdeckRepo 'target'
} else {
    Join-Path 'E:\Applications\CargoTarget\camdeck' (Split-Path -Leaf $camdeckRepo)
}

if (-not $camdeckCi) {
    $env:TMP = Join-Path $env:CARGO_TARGET_DIR 'tmp'
    $env:TEMP = $env:TMP
}

if (-not $env:CAMDECK_TOOLS) {
    $localTools = Join-Path $camdeckRepo 'tools'
    if (Test-Path -LiteralPath $localTools -PathType Container) {
        $env:CAMDECK_TOOLS = $localTools
    } else {
        $commonDir = (& git -C $camdeckRepo rev-parse --path-format=absolute --git-common-dir) -replace '/', '\'
        $env:CAMDECK_TOOLS = Join-Path (Split-Path -Parent $commonDir) 'tools'
    }
}

$env:FFMPEG_DIR = Join-Path $env:CAMDECK_TOOLS 'ffmpeg'
if (-not $env:LIBCLANG_PATH) {
    $env:LIBCLANG_PATH = if ($camdeckCi) { 'C:\Program Files\LLVM\bin' } else { 'E:\Applications\LLVM\bin' }
}
$env:CAMDECK_DECODE = 'cpu'
# Incremental caches are the largest part of target/ and workers build each worktree once.
if (-not $env:CARGO_INCREMENTAL) { $env:CARGO_INCREMENTAL = '0' }

if (-not $camdeckCi) {
    foreach ($name in 'CARGO_TARGET_DIR', 'CARGO_HOME', 'RUSTUP_HOME', 'TMP', 'TEMP', 'FFMPEG_DIR') {
        $value = [Environment]::GetEnvironmentVariable($name)
        if (-not (Test-CamDeckOnE $value)) {
            throw "env.ps1: $name='$value' is not on E:\. Nothing CamDeck builds or writes may go on C:."
        }
    }
}

$avcodec = Join-Path $env:FFMPEG_DIR 'bin\avcodec-63.dll'
if (-not (Test-Path -LiteralPath $avcodec -PathType Leaf)) {
    throw "env.ps1: $avcodec is missing. Run scripts\fetch-tools.ps1 first."
}

New-Item -ItemType Directory -Force -Path $env:TMP | Out-Null

# Prepend to PATH only once, so dot-sourcing twice is harmless.
foreach ($dir in (Join-Path $env:FFMPEG_DIR 'bin'), (Join-Path $env:CARGO_HOME 'bin')) {
    $parts = $env:PATH -split ';'
    if ($parts -notcontains $dir) { $env:PATH = "$dir;$env:PATH" }
}
