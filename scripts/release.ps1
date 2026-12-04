# Publishes a built Peeper MSI as a GitHub release (what "Check for updates" in Peeper reads).
#   1. checks the tree is clean, `gh` is signed in and tag v<version> does not exist yet
#      (locally or on origin),
#   2. writes <msi>.sha256 next to the MSI, in `sha256sum` style: "<64 hex>  <file name>",
#   3. creates the annotated tag v<version> on HEAD and pushes it,
#   4. runs `gh release create v<version>` with the MSI and the .sha256 file.
# The version comes from [workspace.package] version in Cargo.toml and must match the MSI name
# Peeper-<version>-x64.msi. The tag and the two asset names are the contract of ADR-0024; do not
# rename them. The release is a normal one (not a draft, not a prerelease): Peeper ignores both.
#
# -DryRun does every check, writes the .sha256 and prints the commands, but creates no tag and no
# release. Build the MSI first with scripts\installer.ps1 and test it with scripts\installer-smoke.ps1.
# Usage: scripts\release.ps1 [-Msi <path>] [-NotesFile <path>] [-DryRun]
param(
    [string]$Msi,
    [string]$NotesFile,
    [switch]$DryRun
)
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'env.ps1')

$repo = $camdeckRepo
$slug = 'lethucthanhtu/peeper'

function Invoke-Native([string]$Exe, [string[]]$CmdArgs) {
    $global:LASTEXITCODE = 0
    & $Exe @CmdArgs
    if ($LASTEXITCODE -ne 0) { throw "$Exe $($CmdArgs -join ' ') failed (exit code $LASTEXITCODE)" }
}

# `git push` asks the credential helper (Git Credential Manager) for a token. With Git for
# Windows' usr\bin missing from PATH, which is how the agent build wrapper (wt-build.ps1) runs
# so that GNU link.exe does not shadow MSVC's, `git credential fill` crashes (0xC0000005) and
# the push dies with exit code 128. So the push gets usr\bin back on PATH, for that one command.
function Invoke-GitPush([string]$Tag) {
    $oldPath = $env:PATH
    try {
        $execPath = (& git --exec-path) -replace '/', '\'
        $usrBin = Join-Path (Split-Path -Parent (Split-Path -Parent (Split-Path -Parent $execPath))) 'usr\bin'
        if ((Test-Path -LiteralPath $usrBin -PathType Container) -and (($env:PATH -split ';') -notcontains $usrBin)) {
            $env:PATH = "$env:PATH;$usrBin"
        }
        Invoke-Native 'git' @('-C', $repo, 'push', 'origin', $Tag)
    } finally {
        $env:PATH = $oldPath
    }
}

$version = (Select-String -LiteralPath (Join-Path $repo 'Cargo.toml') -Pattern '^version\s*=\s*"([^"]+)"' |
    Select-Object -First 1).Matches[0].Groups[1].Value
if ($version -notmatch '^\d+\.\d+\.\d+$') { throw "version '$version' in Cargo.toml is not major.minor.patch" }
$tag = "v$version"

if (-not $Msi) { $Msi = Join-Path $env:CARGO_TARGET_DIR "dist\Peeper-$version-x64.msi" }
if (-not (Test-Path -LiteralPath $Msi -PathType Leaf)) { throw "missing $Msi; run scripts\installer.ps1 first" }
$Msi = (Resolve-Path -LiteralPath $Msi).Path
$msiName = Split-Path -Leaf $Msi
if ($msiName -ne "Peeper-$version-x64.msi") {
    throw "the MSI is named $msiName but Cargo.toml says version $version; expected Peeper-$version-x64.msi"
}
if ($NotesFile -and -not (Test-Path -LiteralPath $NotesFile -PathType Leaf)) { throw "missing notes file $NotesFile" }

# A release must come from committed code.
$dirty = @(& git -C $repo status --porcelain)
if ($LASTEXITCODE -ne 0) { throw 'git status failed' }
if ($dirty.Count -gt 0) {
    throw "the working tree is not clean ($($dirty.Count) change(s)); commit or stash them before a release"
}

# The tag must be new, here and on origin.
if (@(& git -C $repo tag --list $tag).Count -gt 0) { throw "tag $tag already exists locally" }
$remoteTag = @(& git -C $repo ls-remote --tags origin "refs/tags/$tag")
if ($LASTEXITCODE -ne 0) { throw 'git ls-remote origin failed' }
if ($remoteTag.Count -gt 0) { throw "tag $tag already exists on origin" }

if (-not $DryRun) {
    $gh = Get-Command gh -ErrorAction SilentlyContinue
    if (-not $gh) { $gh = Get-Command 'C:\Program Files\GitHub CLI\gh.exe' -ErrorAction SilentlyContinue }
    if (-not $gh) { throw 'the GitHub CLI (gh) is not installed' }
    Invoke-Native $gh.Source @('auth', 'status')
}

# <hash>  <file name>, LF, no BOM: the format Peeper reads (update::parse_sha256).
$hash = (Get-FileHash -LiteralPath $Msi -Algorithm SHA256).Hash.ToLowerInvariant()
$shaPath = "$Msi.sha256"
[System.IO.File]::WriteAllText($shaPath, "$hash  $msiName`n", (New-Object System.Text.UTF8Encoding($false)))
Write-Host "sha256 $hash  ->  $shaPath"

$head = (& git -C $repo rev-parse --short HEAD)
$createArgs = @('release', 'create', $tag, $Msi, $shaPath, '--repo', $slug, '--verify-tag',
    '--title', "Peeper $version", '--latest')
if ($NotesFile) { $createArgs += @('--notes-file', $NotesFile) } else { $createArgs += '--generate-notes' }

if ($DryRun) {
    Write-Host "dry run: would tag $tag on $head and push it to origin"
    Write-Host "dry run: would run: gh $($createArgs -join ' ')"
    Write-Host 'dry run: nothing was created'
    exit 0
}

Invoke-Native 'git' @('-C', $repo, 'tag', '-a', $tag, '-m', "Peeper $version")
try {
    Invoke-GitPush $tag
} catch {
    & git -C $repo tag -d $tag | Out-Null
    throw
}
Invoke-Native $gh.Source $createArgs
Write-Host "released $tag on ${head}: https://github.com/$slug/releases/tag/$tag"
