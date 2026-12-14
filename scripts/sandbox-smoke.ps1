# Clean-install check of the Peeper MSI in Windows Sandbox: a fresh Windows with no network, no GPU
# and no VC++ Redistributable. The guest (scripts\sandbox\guest.ps1) installs the MSI, starts every
# exe, takes screenshots, uninstalls and writes result.json and result.md to -OutDir.
# Usage: scripts\sandbox-smoke.ps1 -Msi <path> [-OutDir <folder>] [-TimeoutMin 10]
# The default -OutDir is <CARGO_TARGET_DIR>\dist\release-check\sandbox.
# Exit codes: 0 PASS, 1 FAIL, 2 no result (Sandbox missing or timeout), 3 a Sandbox already runs.
# Windows Sandbox runs one instance at a time. This script never stops a Sandbox it did not start.
# A running Sandbox is a session in `wsb list` or a WindowsSandboxRemoteSession window; the
# WindowsSandboxServer process alone is not one, because it stays up idle after any wsb command.
param(
    [Parameter(Mandatory)][string]$Msi,
    [string]$OutDir,
    [int]$TimeoutMin = 10
)
$ErrorActionPreference = 'Stop'
trap { Write-Host "error: $_"; exit 2 }
. (Join-Path $PSScriptRoot 'env.ps1')

$wsbCli = (Get-Command wsb.exe -ErrorAction SilentlyContinue).Source
function Get-SandboxId {
    if (-not $wsbCli) { return @() }
    @([regex]::Matches((& $wsbCli list 2>$null) -join ' ', '[0-9a-fA-F]{8}(-[0-9a-fA-F]{4}){3}-[0-9a-fA-F]{12}') |
        ForEach-Object { $_.Value } | Select-Object -Unique)
}
function Get-SandboxWindow {
    @(Get-Process -Name WindowsSandboxRemoteSession -ErrorAction SilentlyContinue)
}
function Test-SandboxRunning {
    (Get-SandboxWindow).Count -gt 0 -or (Get-SandboxId).Count -gt 0
}
function Assert-NoSandbox {
    if (Test-SandboxRunning) {
        Write-Host 'A Windows Sandbox is already running. Windows Sandbox runs one instance at a time, and this'
        Write-Host 'script never closes a Sandbox it did not start. Close it, then run this script again.'
        exit 3
    }
}

Assert-NoSandbox
$launcher = Join-Path $env:WINDIR 'System32\WindowsSandbox.exe'
if (-not (Test-Path -LiteralPath $launcher)) {
    Write-Host 'Windows Sandbox is not installed. Turn on the Windows feature "Windows Sandbox" and restart.'
    exit 2
}

$Msi = (Resolve-Path -LiteralPath $Msi).Path
if (-not $OutDir) { $OutDir = Join-Path $env:CARGO_TARGET_DIR 'dist\release-check\sandbox' }
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
$OutDir = (Resolve-Path -LiteralPath $OutDir).Path
# Remove only what an earlier run wrote, so a stale result is never read as this run's.
Get-ChildItem -LiteralPath $OutDir -File |
    Where-Object { $_.Name -match '^(result\.(json|md)(\.tmp)?|progress\.log|(un)?install\.log|peeper-\d+s\.png|helper-.*\.txt|smoke\.wsb)$' } |
    Remove-Item -Force

$sha = (Get-FileHash -LiteralPath $Msi -Algorithm SHA256).Hash.ToLowerInvariant()
Write-Host "MSI    $Msi"
Write-Host "sha256 $sha"
Write-Host "output $OutDir"

function Get-MappedFolder([string]$hostDir, [string]$guestDir, [bool]$readOnly) {
    $ro = if ($readOnly) { 'true' } else { 'false' }
    "    <MappedFolder><HostFolder>$([Security.SecurityElement]::Escape($hostDir))</HostFolder>" +
    "<SandboxFolder>$guestDir</SandboxFolder><ReadOnly>$ro</ReadOnly></MappedFolder>"
}
$msiName = Split-Path -Leaf $Msi
$command = 'powershell.exe -NoProfile -ExecutionPolicy Bypass -File C:\smoke\guest\guest.ps1 ' +
    "-Msi `"C:\smoke\msi\$msiName`" -Out C:\smoke\out -ExpectedSha256 $sha -Shutdown"
$wsb = @(
    '<Configuration>'
    '  <VGpu>Disable</VGpu>'
    '  <Networking>Disable</Networking>'
    '  <MemoryInMB>4096</MemoryInMB>'
    '  <MappedFolders>'
    (Get-MappedFolder (Split-Path -Parent $Msi) 'C:\smoke\msi' $true)
    (Get-MappedFolder (Join-Path $PSScriptRoot 'sandbox') 'C:\smoke\guest' $true)
    (Get-MappedFolder $OutDir 'C:\smoke\out' $false)
    '  </MappedFolders>'
    "  <LogonCommand><Command>$([Security.SecurityElement]::Escape($command))</Command></LogonCommand>"
    '</Configuration>'
) -join "`r`n"
$wsbPath = Join-Path $OutDir 'smoke.wsb'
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
    Assert-NoSandbox  # again: hashing a large MSI takes a while, and a Sandbox may have started meanwhile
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
$result.checks | ForEach-Object {
    [pscustomobject]@{ Check = $_.name; Result = $(if ($_.pass) { 'PASS' } else { 'FAIL' }); Detail = $_.detail }
} | Format-Table -AutoSize -Wrap | Out-String -Width 200 | Write-Host
if ($result.pass -and $result.sha256 -eq $sha) {
    Write-Host "PASS: clean install, start and uninstall. Report: $(Join-Path $OutDir 'result.md')"
    exit 0
}
Write-Host "FAIL: see $(Join-Path $OutDir 'result.md') and the msiexec logs next to it."
exit 1
