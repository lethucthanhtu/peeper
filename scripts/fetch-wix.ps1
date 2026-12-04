# Downloads the pinned WiX Toolset 6.0.2 from the official NuGet packages and lays it out the way
# scripts\installer.ps1 expects: <OutDir>\wix.dll (run with `dotnet`) and <OutDir>\ext\*.wixext.dll.
#   wix                      the compiler (tools\net6.0\any\*)
#   WixToolset.UI.wixext     the UI extension (wixext6\WixToolset.UI.wixext.dll)
#   WixToolset.Util.wixext   the Util extension (wixext6\WixToolset.Util.wixext.dll)
# Each package is checked against the SHA-256 below (they also match the SHA-512 that nuget.org
# publishes for these versions) and nothing downloaded is run. The tree is built in a temp folder
# and swapped in only when complete; an existing destination is replaced only if it is empty or
# already a WiX folder (has wix.dll), so a wrong -OutDir cannot delete anything else.
# Default folder: $env:CAMDECK_WIX, else E:\Applications\WiX\6.0.2. With CAMDECK_CI=1 (GitHub
# runners, which have no E: drive) any folder is accepted.
# Usage: scripts\fetch-wix.ps1 [-OutDir <folder>] [-Force]
# Windows PowerShell 5.1 syntax.
param(
    [string]$OutDir,
    [switch]$Force
)
$ErrorActionPreference = 'Stop'

$WixVersion = '6.0.2'
$Packages = @(
    @{ Id = 'wix'; Sha256 = '13caed0aa86898c9952eb8ba82c6ac6b43d1575bb731ac848e5edf5490a10428' },
    @{ Id = 'wixtoolset.ui.wixext'; Sha256 = '5a9b12517290ca6fe8ba4280845291e31964dd2a2dd671aacebd2faa10c04a95' },
    @{ Id = 'wixtoolset.util.wixext'; Sha256 = '19166934d5bcb47857869e943bc55822955d95a0cac17c9dd9956a4705335b3b' }
)

if (-not $OutDir) {
    $OutDir = if ($env:CAMDECK_WIX) { $env:CAMDECK_WIX } else { "E:\Applications\WiX\$WixVersion" }
}
$OutDir = $OutDir -replace '/', '\'
if (-not $OutDir.ToUpperInvariant().StartsWith('E:\') -and $env:CAMDECK_CI -ne '1') {
    throw "fetch-wix.ps1: destination '$OutDir' is not on E:\. Pass -OutDir E:\...\WiX\$WixVersion."
}
$ready = (Test-Path -LiteralPath (Join-Path $OutDir 'wix.dll') -PathType Leaf) -and
    (Test-Path -LiteralPath (Join-Path $OutDir 'ext\WixToolset.UI.wixext.dll') -PathType Leaf) -and
    (Test-Path -LiteralPath (Join-Path $OutDir 'ext\WixToolset.Util.wixext.dll') -PathType Leaf)
if ($ready -and -not $Force) {
    Write-Host "WiX $WixVersion already in $OutDir (use -Force to download it again)"
    return
}

$work = Join-Path ([IO.Path]::GetTempPath()) ('fetch-wix-' + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $work | Out-Null
try {
    $unpacked = @{}
    foreach ($p in $Packages) {
        $url = "https://api.nuget.org/v3-flatcontainer/$($p.Id)/$WixVersion/$($p.Id).$WixVersion.nupkg"
        $zip = Join-Path $work "$($p.Id).zip"
        Write-Host "Downloading $url"
        Invoke-WebRequest -Uri $url -OutFile $zip -UseBasicParsing
        $actual = (Get-FileHash -Algorithm SHA256 -LiteralPath $zip).Hash.ToLowerInvariant()
        if ($actual -ne $p.Sha256) {
            throw "fetch-wix.ps1: SHA-256 mismatch for $url (expected $($p.Sha256), got $actual)"
        }
        $dir = Join-Path $work $p.Id
        Expand-Archive -LiteralPath $zip -DestinationPath $dir
        $unpacked[$p.Id] = $dir
    }

    # Lay the tree out in the temp folder first and check it there, so a failed download or a
    # broken package never leaves a half-written OutDir behind.
    $stage = Join-Path $work 'out'
    New-Item -ItemType Directory -Force -Path (Join-Path $stage 'ext') | Out-Null
    Copy-Item -Path (Join-Path $unpacked['wix'] 'tools\net6.0\any\*') -Destination $stage -Recurse
    Copy-Item -LiteralPath (Join-Path $unpacked['wixtoolset.ui.wixext'] 'wixext6\WixToolset.UI.wixext.dll') -Destination (Join-Path $stage 'ext')
    Copy-Item -LiteralPath (Join-Path $unpacked['wixtoolset.util.wixext'] 'wixext6\WixToolset.Util.wixext.dll') -Destination (Join-Path $stage 'ext')
    foreach ($f in 'wix.dll', 'ext\WixToolset.UI.wixext.dll', 'ext\WixToolset.Util.wixext.dll') {
        if (-not (Test-Path -LiteralPath (Join-Path $stage $f) -PathType Leaf)) { throw "fetch-wix.ps1: $f is missing from the unpacked packages" }
    }

    # Only an earlier WiX layout (it has wix.dll) or an empty folder is ever replaced. Any other
    # folder, and a drive root, is refused instead of deleted.
    $full = [IO.Path]::GetFullPath($OutDir).TrimEnd('\')
    if ($full.Length -le 3 -or [IO.Path]::GetPathRoot($full).TrimEnd('\') -eq $full) {
        throw "fetch-wix.ps1: refusing to use a drive root as the destination ('$OutDir')"
    }
    if (Test-Path -LiteralPath $full) {
        $isWix = Test-Path -LiteralPath (Join-Path $full 'wix.dll') -PathType Leaf
        $existing = @(Get-ChildItem -LiteralPath $full -Force)
        if ($existing.Count -gt 0 -and -not $isWix) {
            throw "fetch-wix.ps1: '$full' exists, is not empty and is not a WiX folder (no wix.dll); not replacing it"
        }
        Remove-Item -LiteralPath $full -Recurse -Force
    }
    New-Item -ItemType Directory -Force -Path $full | Out-Null
    Copy-Item -Path (Join-Path $stage '*') -Destination $full -Recurse
    $OutDir = $full
} finally {
    Remove-Item -LiteralPath $work -Recurse -Force -ErrorAction SilentlyContinue
}

foreach ($f in 'wix.dll', 'ext\WixToolset.UI.wixext.dll', 'ext\WixToolset.Util.wixext.dll') {
    if (-not (Test-Path -LiteralPath (Join-Path $OutDir $f) -PathType Leaf)) { throw "fetch-wix.ps1: $f is missing from $OutDir" }
}
Write-Host "WiX $WixVersion ready in $OutDir"
