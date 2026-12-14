# Install matrix of the Peeper MSI in Windows Sandbox (release gate stage S3). The guest
# (scripts\sandbox\matrix-guest.ps1) runs four cases and writes result.json and result.md to -OutDir:
#   upgrade      the previous published release, then the candidate over it; data\ survives
#   downgrade    the previous release over the candidate fails with 1603 and the "newer version" message
#   other drive  the candidate with INSTALLFOLDER on a second drive (a VHD the guest attaches)
#   standard user  a per-user install by a non-admin user, no UAC, no new HKLM keys
# The host downloads the previous release (default: the latest published one) from GitHub and checks
# it the way the updater does: SHA-256 from the .sha256 asset, a prehashed (ED) minisign signature
# whose trusted comment names the file, verified with minisign against the key pinned in
# src\camdeck-app\src\update\release_key.rs. minisign must be on PATH, or pass -Minisign.
# Usage: scripts\sandbox-matrix.ps1 -Msi <candidate msi> [-PreviousVersion 0.5.50] [-OutDir <folder>]
#        [-TimeoutMin 40] [-Minisign <minisign.exe>] [-PublicKey RW...]
# The default -OutDir is <CARGO_TARGET_DIR>\dist\release-check\sandbox-matrix.
# Exit codes: 0 PASS, 1 FAIL or SKIP, 2 no result (setup failed, Sandbox missing or timeout),
# 3 a Sandbox already runs. This script never stops a Sandbox it did not start.
param(
    [Parameter(Mandatory)][string]$Msi,
    [string]$PreviousVersion,
    [string]$OutDir,
    [int]$TimeoutMin = 40,
    [string]$Minisign,
    [string]$PublicKey
)
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
trap { Write-Host "error: $_"; exit 2 }
. (Join-Path $PSScriptRoot 'env.ps1')
$repo = Split-Path -Parent $PSScriptRoot
$releaseRepo = 'lethucthanhtu/peeper'

$wsbCli = (Get-Command wsb.exe -ErrorAction SilentlyContinue).Source
function Get-SandboxId {
    if (-not $wsbCli) { return @() }
    @([regex]::Matches((& $wsbCli list 2>$null) -join ' ', '[0-9a-fA-F]{8}(-[0-9a-fA-F]{4}){3}-[0-9a-fA-F]{12}') |
        ForEach-Object { $_.Value } | Select-Object -Unique)
}
function Get-SandboxWindow {
    @(Get-Process -Name WindowsSandboxRemoteSession -ErrorAction SilentlyContinue)
}
function Assert-NoSandbox {
    if ((Get-SandboxWindow).Count -gt 0 -or (Get-SandboxId).Count -gt 0) {
        Write-Host 'A Windows Sandbox is already running. Windows Sandbox runs one instance at a time, and this'
        Write-Host 'script never closes a Sandbox it did not start. Close it, then run this script again.'
        exit 3
    }
}
function Get-MsiVersion([string]$name) {
    if ($name -notmatch '^Peeper-(\d+\.\d+\.\d+)-x64\.msi$') { throw "$name is not named Peeper-<version>-x64.msi" }
    $Matches[1]
}

Assert-NoSandbox
$launcher = Join-Path $env:WINDIR 'System32\WindowsSandbox.exe'
if (-not (Test-Path -LiteralPath $launcher)) {
    Write-Host 'Windows Sandbox is not installed. Turn on the Windows feature "Windows Sandbox" and restart.'
    exit 2
}

$Msi = (Resolve-Path -LiteralPath $Msi).Path
$msiName = Split-Path -Leaf $Msi
$candidate = Get-MsiVersion $msiName
if (-not $OutDir) { $OutDir = Join-Path $env:CARGO_TARGET_DIR 'dist\release-check\sandbox-matrix' }
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
$OutDir = (Resolve-Path -LiteralPath $OutDir).Path
# Remove only what an earlier run wrote, so a stale result is never read as this run's.
Get-ChildItem -LiteralPath $OutDir -File |
    Where-Object { $_.Name -match '^(result\.(json|md)(\.tmp)?|progress\.log|[a-z0-9-]+\.log|matrix\.wsb)$' } |
    Remove-Item -Force

# --- The previous release, checked as the updater checks a download ---------------------------------
if (-not $PreviousVersion) {
    $latest = Invoke-RestMethod -Uri "https://api.github.com/repos/$releaseRepo/releases/latest" -Headers @{ 'User-Agent' = 'peeper-sandbox-matrix' }
    $PreviousVersion = $latest.tag_name -replace '^v', ''
}
if ([version]$PreviousVersion -ge [version]$candidate) {
    throw "the previous release $PreviousVersion is not older than the candidate $candidate; pass -PreviousVersion"
}
$prevName = "Peeper-$PreviousVersion-x64.msi"
$prevDir = Join-Path $OutDir "previous-$PreviousVersion"
New-Item -ItemType Directory -Force -Path $prevDir | Out-Null
$prevMsi = Join-Path $prevDir $prevName
foreach ($f in $prevName, "$prevName.sha256", "$prevName.minisig") {
    $url = "https://github.com/$releaseRepo/releases/download/v$PreviousVersion/$f"
    Write-Host "download $url"
    Invoke-WebRequest -Uri $url -OutFile (Join-Path $prevDir $f) -UseBasicParsing
}
# .sha256 holds "<64 hex>" or "<64 hex>  <file name>" (a leading * on the name is allowed).
$shaLine = (Get-Content -LiteralPath "$prevMsi.sha256" -Raw).Trim()
if ($shaLine -notmatch '^([0-9a-fA-F]{64})(\s+\*?(\S+))?$' -or ($Matches[3] -and $Matches[3] -ne $prevName)) {
    throw "$prevName.sha256 is not '<sha256>  $prevName'"
}
$prevSha = $Matches[1].ToLowerInvariant()
if ((Get-FileHash -LiteralPath $prevMsi -Algorithm SHA256).Hash.ToLowerInvariant() -ne $prevSha) {
    throw "$prevName does not match its .sha256"
}
# The signature: a prehashed "ED" signature (the updater refuses legacy "Ed"), a trusted comment with
# the word file:<name>, and minisign's own check of the signature and the global signature.
$sigLines = @(Get-Content -LiteralPath "$prevMsi.minisig")
if ($sigLines.Count -lt 4) { throw "$prevName.minisig is not a minisign signature" }
$sigBytes = [Convert]::FromBase64String($sigLines[1].Trim())
if ($sigBytes.Length -ne 74 -or [Text.Encoding]::ASCII.GetString($sigBytes, 0, 2) -cne 'ED') {
    throw "$prevName.minisig is not a prehashed (ED) signature; the updater refuses it"
}
$trusted = @($sigLines | Where-Object { $_ -like 'trusted comment:*' } | Select-Object -First 1)
if ($trusted.Count -eq 0 -or (($trusted[0] -replace '^trusted comment:\s*', '') -split '\s+') -cnotcontains "file:$prevName") {
    throw "the trusted comment of $prevName.minisig lacks 'file:$prevName'"
}
if (-not $PublicKey) {
    $keySrc = Join-Path $repo 'src\camdeck-app\src\update\release_key.rs'
    $m = @(Select-String -LiteralPath $keySrc -Pattern '^pub const RELEASE_PUBLIC_KEY: &str = "([^"]*)";' -CaseSensitive)
    if ($m.Count -ne 1) { throw "no RELEASE_PUBLIC_KEY in $keySrc" }
    $PublicKey = $m[0].Matches[0].Groups[1].Value
}
if ($PublicKey -cnotmatch '^RW[A-Za-z0-9+/]{54}$') { throw 'the minisign public key is not valid; expected the "RW..." line' }
if (-not $Minisign) { $Minisign = (Get-Command minisign -ErrorAction SilentlyContinue).Source }
if (-not $Minisign) { throw 'minisign is not on PATH; install it (https://jedisct1.github.io/minisign/) or pass -Minisign' }
# Windows PowerShell 5.1 turns native stderr into a terminating error under Stop; read the exit code instead.
$ErrorActionPreference = 'Continue'
$verify = & $Minisign -Vm $prevMsi -P $PublicKey 2>&1
$ErrorActionPreference = 'Stop'
if ($LASTEXITCODE -ne 0) { throw "minisign refused $prevName`: $($verify -join ' ')" }
$verify | ForEach-Object { Write-Host "  minisign $_" }
Write-Host "previous $prevName sha256 $prevSha (sha256, ED signature, trusted comment and key checked)"

$sha = (Get-FileHash -LiteralPath $Msi -Algorithm SHA256).Hash.ToLowerInvariant()
Write-Host "candidate $Msi"
Write-Host "sha256    $sha"
Write-Host "output    $OutDir"

# --- The Sandbox ---------------------------------------------------------------------------------------
function Get-MappedFolder([string]$hostDir, [string]$guestDir, [bool]$readOnly) {
    $ro = if ($readOnly) { 'true' } else { 'false' }
    "    <MappedFolder><HostFolder>$([Security.SecurityElement]::Escape($hostDir))</HostFolder>" +
    "<SandboxFolder>$guestDir</SandboxFolder><ReadOnly>$ro</ReadOnly></MappedFolder>"
}
$command = 'powershell.exe -NoProfile -ExecutionPolicy Bypass -File C:\matrix\guest\matrix-guest.ps1 ' +
    "-Candidate `"C:\matrix\msi\$msiName`" -CandidateSha256 $sha -CandidateVersion $candidate " +
    "-Previous `"C:\matrix\prev\$prevName`" -PreviousSha256 $prevSha -PreviousVersion $PreviousVersion " +
    '-Out C:\matrix\out -Shutdown'
$wsb = @(
    '<Configuration>'
    '  <VGpu>Disable</VGpu>'
    '  <Networking>Disable</Networking>'
    '  <MemoryInMB>4096</MemoryInMB>'
    '  <MappedFolders>'
    (Get-MappedFolder (Split-Path -Parent $Msi) 'C:\matrix\msi' $true)
    (Get-MappedFolder $prevDir 'C:\matrix\prev' $true)
    (Get-MappedFolder (Join-Path $PSScriptRoot 'sandbox') 'C:\matrix\guest' $true)
    (Get-MappedFolder $OutDir 'C:\matrix\out' $false)
    '  </MappedFolders>'
    "  <LogonCommand><Command>$([Security.SecurityElement]::Escape($command))</Command></LogonCommand>"
    '</Configuration>'
) -join "`r`n"
$wsbPath = Join-Path $OutDir 'matrix.wsb'
[IO.File]::WriteAllText($wsbPath, $wsb, (New-Object System.Text.UTF8Encoding $false))

# The Sandbox this script started: the session ids and window processes that appeared after launch.
$own = @{ Ids = @(); Pids = @() }
function Test-OwnSandboxGone {
    $alive = @($own.Pids | Where-Object { Get-Process -Id $_ -ErrorAction SilentlyContinue })
    $ids = Get-SandboxId
    $alive.Count -eq 0 -and @($own.Ids | Where-Object { $ids -contains $_ }).Count -eq 0
}
function Wait-OwnSandboxGone([int]$seconds) {
    $until = (Get-Date).AddSeconds($seconds)
    while ((Get-Date) -lt $until) {
        if (Test-OwnSandboxGone) { return $true }
        Start-Sleep -Seconds 2
    }
    $false
}
function Close-OwnSandbox {
    # The guest shuts itself down after it writes the result; wait for that first.
    if (Wait-OwnSandboxGone 120) { return }
    Write-Host 'Closing the Sandbox this script started.'
    foreach ($id in $own.Ids) { & $wsbCli stop --id $id 2>$null | Out-Null }
    if (-not $own.Ids) { $own.Pids | ForEach-Object { Stop-Process -Id $_ -Force -ErrorAction SilentlyContinue } }
    if (-not (Wait-OwnSandboxGone 60)) { Write-Host 'The Sandbox is still running; close its window by hand.' }
}

$resultPath = Join-Path $OutDir 'result.json'
$progressPath = Join-Path $OutDir 'progress.log'
$result = $null
$started = $false
try {
    Assert-NoSandbox  # again: downloads and hashing take a while, and a Sandbox may have started meanwhile
    $launchedAt = (Get-Date).AddSeconds(-1)
    Start-Process -FilePath $launcher -ArgumentList "`"$wsbPath`""
    $until = (Get-Date).AddSeconds(90)
    while (-not ($own.Ids -or $own.Pids) -and (Get-Date) -lt $until) {
        Start-Sleep -Seconds 3
        $own.Ids = Get-SandboxId
        $own.Pids = @(Get-SandboxWindow | Where-Object { $_.StartTime -ge $launchedAt } | ForEach-Object { $_.Id })
    }
    if (-not ($own.Ids -or $own.Pids)) {
        Write-Host "FAIL: Windows Sandbox did not start within 90 s. Check $wsbPath."
        exit 2
    }
    $started = $true
    Write-Host "Sandbox started; waiting up to $TimeoutMin min for the guest."
    $deadline = (Get-Date).AddMinutes($TimeoutMin)
    $shown = 0
    while (-not $result -and (Get-Date) -lt $deadline) {
        Start-Sleep -Seconds 5
        try {
            # The guest appends to this file while we read it, so a read may fail; try again next round.
            $lines = @(Get-Content -LiteralPath $progressPath -Encoding UTF8 -ErrorAction Stop)
            $lines | Select-Object -Skip $shown | ForEach-Object { Write-Host "  guest $_" }
            $shown = $lines.Count
        } catch { }
        if (Test-Path -LiteralPath $resultPath) {
            try { $result = Get-Content -LiteralPath $resultPath -Raw -Encoding UTF8 | ConvertFrom-Json } catch { $result = $null }
        }
    }
} finally {
    if ($started) { Close-OwnSandbox }
}

if (-not $result) {
    Write-Host "FAIL: no result.json after $TimeoutMin min. See $progressPath."
    exit 2
}
$result.cases | ForEach-Object {
    [pscustomobject]@{ Case = $_.name; Result = $_.status; Detail = $_.detail }
} | Format-Table -AutoSize -Wrap | Out-String -Width 200 | Write-Host
$allPass = @($result.cases).Count -eq 4 -and @($result.cases | Where-Object { $_.status -ne 'PASS' }).Count -eq 0
if ($result.pass -and $allPass -and $result.candidate_sha256 -eq $sha -and $result.previous_sha256 -eq $prevSha) {
    Write-Host "PASS: upgrade, downgrade, other drive and standard user. Report: $(Join-Path $OutDir 'result.md')"
    exit 0
}
Write-Host "FAIL: a case failed or was skipped; see $(Join-Path $OutDir 'result.md') and the msiexec logs next to it."
exit 1
