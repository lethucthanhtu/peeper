# Publishes a built Peeper MSI as a GitHub release (what "Check for updates" in Peeper reads).
#   1. checks the tree is clean, `gh` is signed in and tag v<version> does not exist yet
#      (locally or on origin),
#   2. requires <msi>.minisig next to the MSI (SEC-04, ADR-0057: Peeper refuses an MSI without a valid
#      minisign signature), checks that its trusted comment names this file and verifies it with
#      minisign against the key Peeper pins,
#   3. writes <msi>.sha256 next to the MSI, in `sha256sum` style: "<64 hex>  <file name>",
#   4. creates the annotated tag v<version> on HEAD and pushes it,
#   5. runs `gh release create v<version>` with the MSI, the .sha256 file and the .minisig file.
# The version comes from [workspace.package] version in Cargo.toml and must match the MSI name
# Peeper-<version>-x64.msi. The tag and the three asset names are the contract of ADR-0024 and
# ADR-0057; do not rename them. The release is a normal one (not a draft, not a prerelease): Peeper
# ignores both.
#
# Signing is done by the owner, outside this script, which never touches the secret key. From the
# folder that holds the MSI, under its final name and with the bare file name (no path):
#   minisign -Sm Peeper-<version>-x64.msi
# minisign puts the file name as given into the default trusted comment ("file:<name>"), and Peeper
# binds the signature to that name, so a path or another name makes the script refuse the signature.
# Use the default (prehashed) signature, not `-l`.
# minisign must be on PATH: the signature is verified before anything is published, with the key
# Peeper trusts (RELEASE_PUBLIC_KEY in src/camdeck-app/src/update/release_key.rs, or the key the
# previous v* tag pins during a rotation, as release.yml does). -PublicKey (the "RW..." line of the
# .pub file) overrides that choice for -DryRun only: a real release accepts no key but those two, and
# no signature made with the gate key (docs/release.md, Gate signing). The script fails when
# minisign or a valid key is missing.
#
# -DryRun does every check, writes the .sha256 and prints the commands, but creates no tag and no
# release. Build the MSI first with scripts\installer.ps1 and test it with scripts\installer-smoke.ps1.
# Usage: scripts\release.ps1 [-Msi <path>] [-NotesFile <path>] [-PublicKey <RW...>] [-DryRun]
param(
    [string]$Msi,
    [string]$NotesFile,
    [string]$PublicKey,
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

# Peeper refuses an MSI without a valid minisign signature, so a release without one would be useless.
# The owner signs with `minisign -Sm <msi>`; this script never sees the secret key.
$sigPath = "$Msi.minisig"
if (-not (Test-Path -LiteralPath $sigPath -PathType Leaf)) {
    throw "missing $sigPath; Peeper refuses an unsigned MSI. Sign it first, from its folder: cd `"$(Split-Path -Parent $Msi)`"; minisign -Sm $msiName (default signature, no -l), then run this script again"
}
$trusted = @(Get-Content -LiteralPath $sigPath | Where-Object { $_ -like 'trusted comment:*' } | Select-Object -First 1)
if ($trusted.Count -eq 0 -or (($trusted[0] -replace '^trusted comment:\s*', '') -split '\s+') -cnotcontains "file:$msiName") {
    throw "$sigPath does not look like a minisign signature of $msiName (trusted comment lacks 'file:$msiName'); sign it from the MSI's folder with the bare name: cd `"$(Split-Path -Parent $Msi)`"; minisign -Sm $msiName"
}
# The signature must verify before anything is published; there is no unverified path. The key is the
# one Peeper trusts, chosen as in release.yml: RELEASE_PUBLIC_KEY in release_key.rs at HEAD must be a
# valid key, and while the newest earlier v* tag pins a valid key, that key signs (a rotation release
# ships the new key but is still signed with the old one). -PublicKey overrides the choice only for
# -DryRun; a real release refuses any other key, so a gate-key signature can never be published.
$keySrc = 'src/camdeck-app/src/update/release_key.rs'
$keyPattern = '^RW[A-Za-z0-9+/]{54}$'
function Get-PinnedKey([string[]]$Lines) {
    $m = @($Lines | Select-String -Pattern '^pub const RELEASE_PUBLIC_KEY: &str = "([^"]*)";' -CaseSensitive)
    if ($m.Count -ne 1) { return $null }
    return $m[0].Matches[0].Groups[1].Value
}
$pinned = Get-PinnedKey (Get-Content -LiteralPath (Join-Path $repo $keySrc))
if (-not $pinned -or $pinned -cnotmatch $keyPattern) {
    throw "RELEASE_PUBLIC_KEY in $keySrc is empty or not a minisign public key; Peeper would refuse every update. Put the owner's public key there first (docs/release.md)"
}
$releaseKey = $pinned
$prev = @(& git -C $repo tag --list 'v*' --merged HEAD --sort=-v:refname | Where-Object { $_ -ne $tag } | Select-Object -First 1)
if ($prev.Count -eq 1) {
    $old = Get-PinnedKey @(& git -C $repo show "$($prev[0]):$keySrc" 2>$null)
    if ($old -and $old -cmatch $keyPattern) { $releaseKey = $old }
}
$global:LASTEXITCODE = 0
if (-not $PublicKey) { $PublicKey = $releaseKey }
if (-not $DryRun) {
    if ($PublicKey -cne $releaseKey) {
        throw '-PublicKey is not the release key installed copies pin; a real release is verified only with that key (another key works with -DryRun only)'
    }
    if (($trusted[0] -split '\s+') -ccontains 'gate-key') {
        throw "$sigPath was made with the gate key, which only proves the release check ran; CI signs releases with the release key"
    }
}
if ($PublicKey -cnotmatch $keyPattern) { throw 'the minisign public key is not valid; expected the "RW..." line (56 characters) of the .pub file' }
$minisign = Get-Command minisign -ErrorAction SilentlyContinue
if (-not $minisign) { throw 'minisign is not on PATH; install it (https://jedisct1.github.io/minisign/) so the signature is verified before anything is published' }
Invoke-Native $minisign.Source @('-Vm', $Msi, '-P', $PublicKey)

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
$createArgs = @('release', 'create', $tag, $Msi, $shaPath, $sigPath, '--repo', $slug, '--verify-tag',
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
