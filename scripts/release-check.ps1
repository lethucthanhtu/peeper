# Pre-tag release gate (ADR-0080): runs every release check in one go and writes one record.
# Stages, in the order they run (the letters are the ADR's):
#   b  scripts\check.ps1                        format, lint, tests, in-process sync tests
#   c  scripts\installer.ps1                    MSI with the sync settings (no -NoSync) + PE-import scan
#   d  scripts\installer-smoke.ps1              install, upgrade, uninstall on this PC
#   e  scripts\sandbox-smoke.ps1                clean install + install matrix in Windows Sandbox
#   f  scripts\sync-live-test.ps1               live sync contract against a local Supabase
#   a  scripts\release.ps1 -DryRun              every release check on the MSI built in c
#   g  manual sign-off                          the second-device checklist, recorded with -ManualOk
# Stage a needs <msi>.minisig, and only the owner can sign. When the signature is missing the run
# stops after f; sign the MSI, then run again with -Resume. -Resume runs only a and g, and only when
# HEAD and the MSI's SHA-256 are the ones the stopped run recorded. This script never reads,
# asks for or handles the signing key or its password.
# With -GateSign the run does not stop for a signature: scripts\gate-sign.ps1 signs the MSI with the
# untrusted gate key and stage a verifies with that key. Such a run is gate-signed: stage a proved the
# signature format, not an owner signature, and CI signs the release (docs/release.md, Gate signing).
# An owner signature already next to the MSI is used as before.
# Any FAIL, or any stage skipped with -Skip, makes the run NOT RELEASABLE. A stage that fails stops
# the run; later stages are recorded as SKIP. Nothing prompts, so it runs unattended.
# Writes summary.md and state.json (stage table, version, commit, MSI SHA-256, durations; no URLs,
# keys or e-mail addresses) to <CARGO_TARGET_DIR>\dist\release-check\<version>\.
# Usage: scripts\release-check.ps1 [-SignedOffBy <name> -ManualOk] [-Skip <letters>] [-Resume]
#                                  [-GateSign] [-DryRunPlan]
# Exit codes: 0 releasable, 1 a stage failed or was skipped, 3 a Windows Sandbox is already open
# (left alone), 5 stopped before stage a because <msi>.minisig is missing, 6 -GateSign could not
# sign (the run then waits for a signature as with 5; gate-sign.ps1 prints why).
param(
    [ValidateSet('a', 'b', 'c', 'd', 'e', 'f', 'g')][string[]]$Skip = @(),
    [string]$SignedOffBy,
    [switch]$ManualOk,
    [switch]$Resume,
    [switch]$GateSign,
    [switch]$DryRunPlan
)
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'env.ps1')

$stages = @(
    [pscustomobject]@{ Id = 'b'; Name = 'check.ps1'; Proves = 'format, lint and tests pass, including the in-process sync tests' }
    [pscustomobject]@{ Id = 'c'; Name = 'MSI build + PE-import scan'; Proves = 'the MSI has sync built in and needs no DLL a clean Windows lacks' }
    [pscustomobject]@{ Id = 'd'; Name = 'installer-smoke.ps1'; Proves = 'install, upgrade and uninstall work on this PC' }
    [pscustomobject]@{ Id = 'e'; Name = 'sandbox-smoke.ps1'; Proves = 'the MSI installs, starts and uninstalls on a clean Windows' }
    [pscustomobject]@{ Id = 'f'; Name = 'sync-live-test.ps1'; Proves = 'the sync client and the real server API agree' }
    [pscustomobject]@{ Id = 'a'; Name = 'release.ps1 -DryRun'; Proves = 'signature, version, clean tree and a free tag' }
    [pscustomobject]@{ Id = 'g'; Name = 'manual sign-off'; Proves = 'sign-in, unlock and remote view on a real second device' }
)
$checklist = @(
    'Easy on PC B: signs in and unlocks without the recovery code or an approval'
    'Strict on PC B: waits for approval with a short code, syncs nothing until approved'
    'Windows Sandbox as device 2'
    'Password needed once on the second device, again after a host or user change'
    'Sign out clears the session'
    'Remote view on a phone hotspot'
    'Wi-Fi isolation noted'
)
$exitSandboxOpen = 3
$exitNeedsSignature = 5
$exitGateSign = 6
$signature = 'none'
$gateSignedNote = 'Gate-signed; CI signs the release; stage a proved the signature format, not an owner signature.'

$version = (Select-String -LiteralPath (Join-Path $camdeckRepo 'Cargo.toml') -Pattern '^version\s*=\s*"([^"]+)"' |
    Select-Object -First 1).Matches[0].Groups[1].Value
$msi = Join-Path $env:CARGO_TARGET_DIR "dist\Peeper-$version-x64.msi"
$outDir = Join-Path $env:CARGO_TARGET_DIR "dist\release-check\$version"
$statePath = Join-Path $outDir 'state.json'
$matrixScript = Join-Path $PSScriptRoot 'sandbox-matrix.ps1'

if ($DryRunPlan) {
    Write-Host "release-check plan for Peeper $version (nothing runs)"
    foreach ($s in $stages) {
        $note = if ($Skip -contains $s.Id) { '  [SKIP: -Skip, NOT RELEASABLE]' } else { '' }
        Write-Host ("  {0}  {1,-28} {2}{3}" -f $s.Id, $s.Name, $s.Proves, $note)
    }
    $m = if (Test-Path -LiteralPath $matrixScript) { 'runs after the clean-install check' } else { 'script missing, stage fails' }
    Write-Host "  e+ sandbox matrix: $m"
    Write-Host "  MSI:      $msi"
    Write-Host "  evidence: $outDir\summary.md"
    exit 0
}

function Get-MsiHash {
    if (-not (Test-Path -LiteralPath $msi -PathType Leaf)) { return '' }
    return (Get-FileHash -LiteralPath $msi -Algorithm SHA256).Hash.ToLowerInvariant()
}

# Runs a repo script in a child PowerShell (same edition as this one) and returns its exit code.
function Invoke-Stage([string]$Script, [string[]]$StageArgs) {
    $hostExe = (Get-Process -Id $PID).Path
    & $hostExe -NoProfile -ExecutionPolicy Bypass -File (Join-Path $PSScriptRoot $Script) @StageArgs | Out-Host
    return $LASTEXITCODE
}

function Invoke-Sandbox {
    $code = Invoke-Stage 'sandbox-smoke.ps1' @('-Msi', $msi, '-OutDir', (Join-Path $outDir 'sandbox'))
    switch ($code) {
        0 { }
        1 { return @('FAIL', 'a clean-install check failed; see sandbox\result.md') }
        2 { return @('FAIL', 'no result: Windows Sandbox missing, did not start, or timed out') }
        3 { return @('STOP', 'a Windows Sandbox is already open; it was left alone. Close it and run again') }
        default { return @('FAIL', "sandbox-smoke.ps1 exit code $code") }
    }
    if (-not (Test-Path -LiteralPath $matrixScript)) { return @('FAIL', 'scripts\sandbox-matrix.ps1 is missing') }
    $code = Invoke-Stage 'sandbox-matrix.ps1' @('-Msi', $msi, '-OutDir', (Join-Path $outDir 'sandbox-matrix'))
    if ($code -eq 3) { return @('STOP', 'a Windows Sandbox is already open; it was left alone. Close it and run again') }
    if ($code -ne 0) { return @('FAIL', "sandbox matrix exit code $code") }
    return @('PASS', 'clean install and sandbox matrix')
}

# Returns why the sign-off arguments are not usable, or nothing when they are.
function Test-SignOffArgs {
    if (-not $ManualOk -or -not $SignedOffBy) { return 'no sign-off: pass -ManualOk and -SignedOffBy <name>' }
    if ($SignedOffBy -notmatch "^[\p{L}\p{N} .'-]{1,64}$") { return '-SignedOffBy must be a plain name (letters, digits, space, dot, apostrophe, hyphen)' }
}

function Stop-Gate([string]$Message) {
    Write-Host "error: $Message"
    exit 1
}

function Invoke-SignOff {
    Write-Host 'Manual second-device checklist (docs/sync-setup.md, Two PCs):'
    foreach ($item in $checklist) { Write-Host "  [ ] $item" }
    $problem = Test-SignOffArgs
    if ($problem) { return @('FAIL', $problem) }
    return @('PASS', "signed off by $SignedOffBy")
}

# True when <msi>.minisig is missing or was made with the gate key (its trusted comment says gate-key).
function Test-NeedsGateSignature {
    $sig = "$msi.minisig"
    if (-not (Test-Path -LiteralPath $sig -PathType Leaf)) { return $true }
    $trusted = @(Get-Content -LiteralPath $sig | Where-Object { $_ -like 'trusted comment:*' })
    return $trusted.Count -eq 1 -and (($trusted[0] -replace '^trusted comment:\s*', '') -split '\s+') -ccontains 'gate-key'
}

# Records the run as waiting for a signature (gate-sign.ps1 checks that record), signs with the gate
# key, then runs stage a against the gate public key.
function Invoke-GateSignedStage {
    $script:msiHash = Get-MsiHash
    Write-Summary $rows 'WAITING FOR SIGNATURE' $true
    $code = Invoke-Stage 'gate-sign.ps1' @('-Msi', $msi, '-StatePath', $statePath)
    if ($code -ne 0) { return @('GATEFAIL', "gate signing failed (gate-sign.ps1 exit code $code)") }
    $pubPath = Join-Path $env:LOCALAPPDATA 'PeeperGate\gate.pub'
    $pub = @(Get-Content -LiteralPath $pubPath | Where-Object { $_ -cmatch '^RW[A-Za-z0-9+/]{54}$' } | Select-Object -First 1)
    if ($pub.Count -ne 1) { return @('GATEFAIL', 'gate.pub holds no minisign public key') }
    $script:signature = 'gate key'
    $code = Invoke-Stage 'release.ps1' @('-Msi', $msi, '-DryRun', '-PublicKey', $pub[0])
    if ($code -eq 0) { return @('PASS', 'exit code 0; signature: gate key') }
    return @('FAIL', "exit code $code; signature: gate key")
}

# Returns @(status, reason); status is PASS, FAIL, STOP (Sandbox open), WAIT (no signature) or
# GATEFAIL (-GateSign could not sign).
function Invoke-GateStage([string]$Id) {
    switch ($Id) {
        'b' { $code = Invoke-Stage 'check.ps1' @() }
        'c' { $code = Invoke-Stage 'installer.ps1' @() }
        'd' { $code = Invoke-Stage 'installer-smoke.ps1' @('-Msi', $msi) }
        'e' { return Invoke-Sandbox }
        'f' {
            $code = Invoke-Stage 'sync-live-test.ps1' @()
            if ($code -eq 4) { return @('FAIL', 'the podman machine is not running') }
        }
        'a' {
            if ($GateSign -and (Test-NeedsGateSignature)) { return Invoke-GateSignedStage }
            if (-not (Test-Path -LiteralPath "$msi.minisig" -PathType Leaf)) {
                return @('WAIT', 'the MSI is not signed yet')
            }
            $script:signature = 'release key'
            $code = Invoke-Stage 'release.ps1' @('-Msi', $msi, '-DryRun')
        }
        'g' { return Invoke-SignOff }
    }
    if ($code -eq 0) { return @('PASS', 'exit code 0') }
    return @('FAIL', "exit code $code")
}

function Write-Utf8([string]$Path, [string]$Text) {
    [IO.File]::WriteAllText($Path, $Text, (New-Object Text.UTF8Encoding($false)))
}

function Write-Summary($Rows, [string]$Verdict, [bool]$SaveState) {
    $lines = @(
        "# Release check: Peeper $version", '',
        "- Verdict: **$Verdict**",
        "- Signature: $signature",
        "- Commit: $commit",
        "- MSI: Peeper-$version-x64.msi",
        "- MSI SHA-256: $(if ($msiHash) { $msiHash } else { 'none' })",
        "- Finished: $((Get-Date).ToString('yyyy-MM-dd HH:mm'))", '',
        '| Stage | What | Status | Duration | Reason |',
        '| --- | --- | --- | --- | --- |'
    )
    foreach ($r in $Rows) {
        $lines += "| $($r.Id) | $($r.Name) | $($r.Status) | $($r.Seconds) s | $($r.Reason) |"
    }
    if ($Verdict -eq 'RELEASABLE' -and $signature -eq 'gate key') { $lines += '', $gateSignedNote }
    if ($Verdict -eq 'RELEASABLE') {
        $names = ($Rows | ForEach-Object { $_.Name }) -join ', '
        if ($signature -eq 'gate key') { $names += '; gate-signed' }
        $lines += '', "Release notes line: ``Verified: release gate passed ($names).``"
    }
    Write-Utf8 (Join-Path $outDir 'summary.md') (($lines -join "`n") + "`n")
    if (-not $SaveState) { return }
    $state = [ordered]@{ version = $version; commit = $commit; msiSha256 = $msiHash; verdict = $Verdict; signature = $signature; stages = @($Rows) }
    Write-Utf8 $statePath ($state | ConvertTo-Json -Depth 4)
}

$commit = (& git -C $camdeckRepo rev-parse HEAD).Trim()
if (@(& git -C $camdeckRepo status --porcelain).Count -gt 0) { Stop-Gate 'the working tree is not clean; commit or stash first' }
if ($Skip -notcontains 'g') {
    $problem = Test-SignOffArgs
    if ($problem) { Stop-Gate $problem }
}
New-Item -ItemType Directory -Force -Path $outDir | Out-Null

$rows = @()
foreach ($s in $stages) {
    $rows += [pscustomobject]@{ Id = $s.Id; Name = $s.Name; Status = 'SKIP'; Reason = 'not run'; Seconds = 0 }
}
if ($Resume -and $GateSign) { Stop-Gate '-GateSign signs during a full run; use -Resume only after signing by hand' }
if ($Resume) {
    if (-not (Test-Path -LiteralPath $statePath)) { Stop-Gate "-Resume: no earlier run recorded in $statePath" }
    $prev = Get-Content -LiteralPath $statePath -Raw | ConvertFrom-Json
    if ($prev.verdict -ne 'WAITING FOR SIGNATURE') { Stop-Gate "-Resume: the earlier run did not stop for a signature (verdict: $($prev.verdict)); run the whole gate" }
    if ($prev.commit -ne $commit) { Stop-Gate '-Resume: HEAD changed since the stopped run; run the whole gate' }
    if ($prev.msiSha256 -ne (Get-MsiHash)) { Stop-Gate '-Resume: the MSI changed since the stopped run; run the whole gate' }
    foreach ($r in $rows) {
        $old = @($prev.stages | Where-Object { $_.Id -eq $r.Id })[0]
        if ($r.Id -notin 'a', 'g' -and $old) { $r.Status = $old.Status; $r.Reason = $old.Reason; $r.Seconds = $old.Seconds }
    }
}

$verdict = 'RELEASABLE'
$exitCode = 0
foreach ($r in $rows) {
    if ($Resume -and $r.Id -notin 'a', 'g') { continue }
    if ($Skip -contains $r.Id) { $r.Reason = 'skipped with -Skip'; continue }
    if ($exitCode -ne 0) { $r.Reason = 'not run: an earlier stage stopped the run'; continue }
    Write-Host "=== stage $($r.Id): $($r.Name)"
    $watch = [Diagnostics.Stopwatch]::StartNew()
    $result = Invoke-GateStage $r.Id
    $r.Seconds = [int]$watch.Elapsed.TotalSeconds
    $r.Status = $result[0]
    $r.Reason = $result[1]
    if ($r.Status -eq 'STOP') { $r.Status = 'FAIL'; $exitCode = $exitSandboxOpen }
    elseif ($r.Status -eq 'WAIT') {
        $r.Status = 'SKIP'; $exitCode = $exitNeedsSignature; $verdict = 'WAITING FOR SIGNATURE'
    } elseif ($r.Status -eq 'GATEFAIL') {
        $r.Status = 'SKIP'; $exitCode = $exitGateSign; $verdict = 'WAITING FOR SIGNATURE'
    } elseif ($r.Status -ne 'PASS') { $exitCode = 1 }
    if ($r.Id -eq 'c') { $msiHash = Get-MsiHash }
}
if (-not $msiHash) { $msiHash = Get-MsiHash }

if ($verdict -eq 'WAITING FOR SIGNATURE' -and ($Skip.Count -gt 0 -or @($rows | Where-Object { $_.Id -notin 'a', 'g' -and $_.Status -ne 'PASS' }).Count -gt 0)) {
    $verdict = 'NOT RELEASABLE'; $exitCode = 1
}
if ($verdict -eq 'RELEASABLE' -and @($rows | Where-Object { $_.Status -ne 'PASS' }).Count -gt 0) {
    $verdict = 'NOT RELEASABLE'
    if ($exitCode -eq 0) { $exitCode = 1 }
}
# A failed resumed run keeps the stopped run's state, so it can be resumed again after a fix.
Write-Summary $rows $verdict (-not $Resume -or $verdict -eq 'RELEASABLE')

foreach ($r in $rows) { Write-Host ("  {0}  {1,-4}  {2,-28} {3}" -f $r.Id, $r.Status, $r.Name, $r.Reason) }
Write-Host "$verdict  ->  $(Join-Path $outDir 'summary.md')"
if ($verdict -eq 'RELEASABLE' -and $signature -eq 'gate key') { Write-Host $gateSignedNote }
if ($verdict -eq 'WAITING FOR SIGNATURE') {
    if ($GateSign) { Write-Host 'Gate signing failed (see the gate-sign line above); fix it and run the gate again, or sign by hand:' }
    Write-Host "Sign the MSI from its folder, then run: scripts\release-check.ps1 -Resume -ManualOk -SignedOffBy <name>"
    Write-Host "  cd `"$(Split-Path -Parent $msi)`"; minisign -Sm $(Split-Path -Leaf $msi)"
}
exit $exitCode
