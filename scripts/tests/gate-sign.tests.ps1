# Tests for scripts\gate-sign.ps1, the -GateSign path of scripts\release-check.ps1 and the key guard
# of scripts\release.ps1. Plain PowerShell, no Pester. Nothing here touches a real key: every key
# pair is a throwaway made with minisign -G -W in a temp folder, and the gate key's DPAPI blob and
# public key live in a temp LOCALAPPDATA.
# The scripts run inside a throwaway git repo (branch main, a local bare repo as origin, stub stage
# scripts) under <CARGO_TARGET_DIR>\tmp, which is removed at the end.
# Usage: scripts\tests\gate-sign.tests.ps1 [-Minisign <path to minisign.exe>]
# Exit code 0 when every test passes, 1 otherwise.
param([string]$Minisign)
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot '..\env.ps1')
$realScripts = Join-Path $camdeckRepo 'scripts'

if (-not $Minisign) {
    $cmd = Get-Command minisign -ErrorAction SilentlyContinue
    if (-not $cmd) { throw 'minisign is not on PATH; pass -Minisign <path to minisign.exe>' }
    $Minisign = $cmd.Source
}
$Minisign = (Resolve-Path -LiteralPath $Minisign).Path
$minisignDir = Split-Path -Parent $Minisign
$pathWithMinisign = "$minisignDir;" + (($env:PATH -split ';' | Where-Object { $_ -and -not (Test-Path -LiteralPath (Join-Path $_ 'minisign.exe')) }) -join ';')
$pathWithoutMinisign = ($env:PATH -split ';' | Where-Object { $_ -and -not (Test-Path -LiteralPath (Join-Path $_ 'minisign.exe')) }) -join ';'
$entropy = [Text.Encoding]::UTF8.GetBytes('PeeperGate/gate.key/v1')
$version = '9.9.9'

$work = Join-Path $env:CARGO_TARGET_DIR ('tmp\gate-sign-tests-' + [guid]::NewGuid().ToString('N'))
$repo = Join-Path $work 'repo'
$keys = Join-Path $work 'keys'
$lad = Join-Path $work 'localappdata'
$target = Join-Path $work 'target'
$gateDir = Join-Path $lad 'PeeperGate'
$dist = Join-Path $target 'dist'
$msi = Join-Path $dist "Peeper-$version-x64.msi"
$outDir = Join-Path $dist "release-check\$version"
$statePath = Join-Path $outDir 'state.json'
$ghVars = 'GH_CONFIG_DIR', 'GH_HOST', 'GH_TOKEN', 'GITHUB_TOKEN', 'GH_ENTERPRISE_TOKEN', 'GITHUB_ENTERPRISE_TOKEN'
$saved = @{ LOCALAPPDATA = $env:LOCALAPPDATA; CAMDECK_TARGET_DIR = $env:CAMDECK_TARGET_DIR; PATH = $env:PATH }
foreach ($v in $ghVars) { $saved[$v] = [Environment]::GetEnvironmentVariable($v) }
$script:failures = 0
$script:allOutput = New-Object Collections.Generic.List[string]

function Assert([bool]$Condition, [string]$Name, [string]$Detail = '') {
    if ($Condition) { Write-Host "PASS  $Name" } else { $script:failures++; Write-Host "FAIL  $Name $Detail" }
}

function Invoke-FixtureGit([string[]]$GitArgs) {
    $out = & git -C $repo -c user.name=gate-test -c user.email=gate-test@example.invalid @GitArgs 2>&1
    if ($LASTEXITCODE -ne 0) { throw "git $($GitArgs -join ' ') failed: $out" }
    return $out
}

# Runs a script in a child pwsh, keeps its output for the key-material check, returns code and text.
function Run([string]$Script, [string[]]$ScriptArgs) {
    $out = & (Get-Process -Id $PID).Path -NoProfile -ExecutionPolicy Bypass -File $Script @ScriptArgs 2>&1 | Out-String
    $code = $LASTEXITCODE
    $script:allOutput.Add($out)
    return [pscustomobject]@{ Code = $code; Out = $out }
}

function New-KeyPair([string]$Name) {
    $pub = Join-Path $keys "$Name.pub"
    $key = Join-Path $keys "$Name.key"
    $null = & $Minisign -G -W -p $pub -s $key 2>&1
    if ($LASTEXITCODE -ne 0) { throw "minisign -G failed for $Name" }
    $line = @(Get-Content -LiteralPath $pub | Where-Object { $_ -cmatch '^RW[A-Za-z0-9+/]{54}$' })[0]
    return [pscustomobject]@{ Pub = $pub; Key = $key; Line = $line }
}

# Installs a gate key the way the one-time setup does: DPAPI blob + public key file.
function Set-GateKey($Pair, $PubPair = $Pair) {
    New-Item -ItemType Directory -Force -Path $gateDir | Out-Null
    $blob = [Security.Cryptography.ProtectedData]::Protect([IO.File]::ReadAllBytes($Pair.Key), $entropy, 'CurrentUser')
    [IO.File]::WriteAllBytes((Join-Path $gateDir 'gate.key.dpapi'), $blob)
    Copy-Item -LiteralPath $PubPair.Pub -Destination (Join-Path $gateDir 'gate.pub') -Force
}

function Write-State([string]$Verdict = 'WAITING FOR SIGNATURE', [string]$Commit, [string]$Hash, [hashtable]$Status = @{}) {
    if (-not $Commit) { $Commit = (Invoke-FixtureGit @('rev-parse', 'HEAD')).Trim() }
    if (-not $Hash) { $Hash = (Get-FileHash -LiteralPath $msi -Algorithm SHA256).Hash.ToLowerInvariant() }
    $stages = foreach ($id in 'b', 'c', 'd', 'e', 'f', 'a', 'g') {
        $s = if ($Status.ContainsKey($id)) { $Status[$id] } elseif ($id -in 'a', 'g') { 'SKIP' } else { 'PASS' }
        [ordered]@{ Id = $id; Name = $id; Status = $s; Reason = 'test'; Seconds = 0 }
    }
    New-Item -ItemType Directory -Force -Path $outDir | Out-Null
    $state = [ordered]@{ version = $version; commit = $Commit; msiSha256 = $Hash; verdict = $Verdict; stages = @($stages) }
    [IO.File]::WriteAllText($statePath, ($state | ConvertTo-Json -Depth 4))
}

function Reset-Signature { Remove-Item -LiteralPath "$msi.minisig" -Force -ErrorAction SilentlyContinue }

function GateSign([string[]]$Extra = @()) {
    return Run (Join-Path $repo 'scripts\gate-sign.ps1') (@('-Msi', $msi) + $Extra)
}

try {
    New-Item -ItemType Directory -Force -Path $repo, $keys, $lad, $dist | Out-Null
    $env:LOCALAPPDATA = $lad
    $env:CAMDECK_TARGET_DIR = $target
    $env:PATH = $pathWithMinisign
    # release.ps1 runs here without -DryRun. gh gets an empty config, no token and a host that does
    # not exist, so even a broken guard cannot reach GitHub; the fixture's origin is a local bare repo.
    New-Item -ItemType Directory -Force -Path (Join-Path $work 'gh') | Out-Null
    foreach ($v in $ghVars) { [Environment]::SetEnvironmentVariable($v, $null) }
    $env:GH_CONFIG_DIR = Join-Path $work 'gh'
    $env:GH_HOST = 'gate-test.invalid'
    foreach ($gh in @(Get-Command gh, 'C:\Program Files\GitHub CLI\gh.exe' -ErrorAction SilentlyContinue)) {
        $null = & $gh.Source auth status 2>&1
        if ($LASTEXITCODE -eq 0) { throw 'gh is still signed in inside the test environment; refusing to run release.ps1' }
    }

    $release = New-KeyPair 'release'
    $gate = New-KeyPair 'gate'
    $other = New-KeyPair 'other'

    # The fixture repo: Cargo.toml, the pin file, the scripts under test and stub stage scripts.
    & git init -q -b main $repo
    & git init -q --bare (Join-Path $work 'origin.git')
    Invoke-FixtureGit @('remote', 'add', 'origin', (Join-Path $work 'origin.git')) | Out-Null
    New-Item -ItemType Directory -Force -Path (Join-Path $repo 'scripts'), (Join-Path $repo 'src\camdeck-app\src\update') | Out-Null
    Set-Content -LiteralPath (Join-Path $repo 'Cargo.toml') -Value @('[workspace.package]', "version = `"$version`"")
    Set-Content -LiteralPath (Join-Path $repo 'src\camdeck-app\src\update\release_key.rs') -Value "pub const RELEASE_PUBLIC_KEY: &str = `"$($release.Line)`";"
    foreach ($f in 'env.ps1', 'gate-sign.ps1', 'release.ps1', 'release-check.ps1') {
        Copy-Item -LiteralPath (Join-Path $realScripts $f) -Destination (Join-Path $repo 'scripts')
    }
    foreach ($f in 'check.ps1', 'installer-smoke.ps1', 'sandbox-smoke.ps1', 'sandbox-matrix.ps1', 'sync-live-test.ps1') {
        Set-Content -LiteralPath (Join-Path $repo "scripts\$f") -Value 'exit 0'
    }
    Set-Content -LiteralPath (Join-Path $repo 'scripts\installer.ps1') -Value @"
New-Item -ItemType Directory -Force -Path '$dist' | Out-Null
[IO.File]::WriteAllBytes('$msi', [byte[]](1..200))
exit 0
"@
    Set-Content -LiteralPath (Join-Path $repo '.gitignore') -Value ''
    Invoke-FixtureGit @('add', '.') | Out-Null
    Invoke-FixtureGit @('commit', '-q', '-m', 'fixture') | Out-Null
    [IO.File]::WriteAllBytes($msi, [byte[]](1..200))
    Set-GateKey $gate

    # --- gate-sign.ps1, one test per exit code ---
    Write-State
    $r = GateSign
    $sig = "$msi.minisig"
    Assert ($r.Code -eq 0 -and (Test-Path -LiteralPath $sig)) 'exit 0: signs when every check holds' $r.Out
    $trusted = @(Get-Content -LiteralPath $sig | Where-Object { $_ -like 'trusted comment:*' })[0]
    $head12 = (Invoke-FixtureGit @('rev-parse', 'HEAD')).Trim().Substring(0, 12)
    Assert ($trusted -cmatch "^trusted comment: timestamp:\d+ file:Peeper-$version-x64\.msi Peeper $([regex]::Escape($version)) commit:$head12 gate-key$") 'trusted comment format' $trusted
    $null = & $Minisign -Vm $msi -P $gate.Line -q
    Assert ($LASTEXITCODE -eq 0) 'the gate signature verifies with gate.pub'
    $null = & $Minisign -Vm $msi -P $release.Line -q 2>&1
    Assert ($LASTEXITCODE -ne 0) 'the gate signature does not verify with the release key'
    $r = GateSign
    Assert ($r.Code -eq 0) 'exit 0: re-signs over an earlier gate signature' $r.Out

    $r = GateSign @('-DryRun')
    Assert ($r.Code -eq 0 -and $r.Out -match 'dry run') 'exit 0: -DryRun checks only' $r.Out

    Reset-Signature
    Write-State -Hash ('0' * 64)
    $r = GateSign
    Assert ($r.Code -eq 2 -and -not (Test-Path -LiteralPath $sig)) 'exit 2: MSI SHA-256 differs from state.json' $r.Out
    Write-State -Commit ('1' * 40)
    $r = GateSign
    Assert ($r.Code -eq 2) 'exit 2: commit differs from HEAD' $r.Out
    Write-State -Verdict 'NOT RELEASABLE'
    $r = GateSign
    Assert ($r.Code -eq 2) 'exit 2: verdict is not WAITING FOR SIGNATURE' $r.Out
    Write-State
    $copy = Join-Path $work 'Peeper-9.9.9-x64.msi'
    Copy-Item -LiteralPath $msi -Destination $copy
    $r = Run (Join-Path $repo 'scripts\gate-sign.ps1') @('-Msi', $copy)
    Assert ($r.Code -eq 2) 'exit 2: MSI outside dist' $r.Out
    Set-Content -LiteralPath $sig -Value "untrusted comment: owner`nAAAA`ntrusted comment: timestamp:1 file:Peeper-$version-x64.msi`nAAAA"
    $r = GateSign
    Assert ($r.Code -eq 2 -and (Get-Content -LiteralPath $sig -Raw) -match 'owner') 'exit 2: an owner signature is left alone' $r.Out
    Reset-Signature

    Write-State -Status @{ d = 'FAIL' }
    $r = GateSign
    Assert ($r.Code -eq 3) 'exit 3: a stage b-f did not pass' $r.Out
    Write-State -Status @{ e = 'SKIP' }
    $r = GateSign
    Assert ($r.Code -eq 3) 'exit 3: a stage b-f was skipped' $r.Out

    Write-State
    Remove-Item -LiteralPath (Join-Path $gateDir 'gate.key.dpapi')
    $r = GateSign
    Assert ($r.Code -eq 4) 'exit 4: gate key missing' $r.Out
    [IO.File]::WriteAllBytes((Join-Path $gateDir 'gate.key.dpapi'), [byte[]](1..64))
    $r = GateSign
    Assert ($r.Code -eq 4) 'exit 4: DPAPI cannot unprotect the blob' $r.Out
    Set-GateKey $gate

    Set-GateKey $gate $other
    $r = GateSign
    Assert ($r.Code -eq 6 -and -not (Test-Path -LiteralPath $sig) -and -not (Test-Path -LiteralPath "$sig.tmp")) 'exit 6: signature does not verify with gate.pub' $r.Out
    Set-GateKey $gate
    $env:PATH = $pathWithoutMinisign
    $r = GateSign
    Assert ($r.Code -eq 6) 'exit 6: minisign not on PATH' $r.Out
    $env:PATH = $pathWithMinisign

    Invoke-FixtureGit @('checkout', '-q', '-b', 'side') | Out-Null
    Write-State
    $r = GateSign
    Assert ($r.Code -eq 7) 'exit 7: not on branch main' $r.Out
    Invoke-FixtureGit @('checkout', '-q', 'main') | Out-Null
    $wt = Join-Path $work 'wt'
    Invoke-FixtureGit @('worktree', 'add', '-q', $wt, 'side') | Out-Null
    $r = Run (Join-Path $wt 'scripts\gate-sign.ps1') @('-Msi', $msi)
    Assert ($r.Code -eq 7) 'exit 7: run from a git worktree' $r.Out
    Invoke-FixtureGit @('worktree', 'remove', '--force', $wt) | Out-Null

    $audit = @(Get-Content -LiteralPath (Join-Path $outDir 'signatures.jsonl') | ForEach-Object { $_ | ConvertFrom-Json })
    Assert ($audit.Count -eq 16 -and @($audit | Where-Object { $_.exit -eq 0 -and -not $_.dryRun }).Count -eq 2) 'audit: one JSON line per run' "$($audit.Count) lines"

    # --- release.ps1 refuses a gate-signed MSI outside -DryRun ---
    Write-State
    $r = GateSign
    Assert ($r.Code -eq 0) 'setup: gate-signed MSI' $r.Out
    $r = Run (Join-Path $repo 'scripts\release.ps1') @('-Msi', $msi, '-PublicKey', $gate.Line)
    Assert ($r.Code -ne 0 -and $r.Out -match 'not the release key' -and @(& git -C $repo tag --list).Count -eq 0) 'release.ps1 refuses -PublicKey <gate key> without -DryRun' $r.Out
    $r = Run (Join-Path $repo 'scripts\release.ps1') @('-Msi', $msi, '-PublicKey', $release.Line)
    Assert ($r.Code -ne 0 -and $r.Out -match 'gate key' -and @(& git -C $repo tag --list).Count -eq 0) 'release.ps1 refuses a gate-key signature with the release key' $r.Out
    $r = Run (Join-Path $repo 'scripts\release.ps1') @('-Msi', $msi)
    Assert ($r.Code -ne 0 -and @(& git -C $repo tag --list).Count -eq 0) 'release.ps1 refuses a gate-signed MSI with the pinned key' $r.Out
    $r = Run (Join-Path $repo 'scripts\release.ps1') @('-Msi', $msi, '-DryRun', '-PublicKey', $gate.Line)
    Assert ($r.Code -eq 0) 'release.ps1 -DryRun accepts the gate key' $r.Out
    Remove-Item -LiteralPath "$msi.sha256" -Force -ErrorAction SilentlyContinue
    Reset-Signature

    # --- release-check.ps1 ---
    $check = Join-Path $repo 'scripts\release-check.ps1'
    $r = Run $check @('-ManualOk', '-SignedOffBy', 'Gate Test')
    Assert ($r.Code -eq 5) 'release-check without -GateSign still stops with exit 5' $r.Out
    $r = Run $check @('-GateSign', '-ManualOk', '-SignedOffBy', 'Gate Test')
    $state = Get-Content -LiteralPath $statePath -Raw | ConvertFrom-Json
    $summary = Get-Content -LiteralPath (Join-Path $outDir 'summary.md') -Raw
    Assert ($r.Code -eq 0 -and $state.verdict -eq 'RELEASABLE' -and $state.signature -eq 'gate key') 'release-check -GateSign: RELEASABLE, state records the gate key' $r.Out
    Assert ($summary -match 'Signature: gate key' -and $summary -match 'stage a proved the signature format, not an owner signature' -and $r.Out -match 'CI signs the release') 'release-check -GateSign: summary and output say gate-signed' $summary
    Reset-Signature
    Push-Location -LiteralPath (Split-Path -Parent $msi)
    $null = & $Minisign -S -s $release.Key -m (Split-Path -Leaf $msi) -x $sig -t "timestamp:1 file:$(Split-Path -Leaf $msi)" 2>&1
    Pop-Location
    $auditBefore = @(Get-Content -LiteralPath (Join-Path $outDir 'signatures.jsonl')).Count
    $r = Run $check @('-GateSign', '-ManualOk', '-SignedOffBy', 'Gate Test')
    $state = Get-Content -LiteralPath $statePath -Raw | ConvertFrom-Json
    $auditAfter = @(Get-Content -LiteralPath (Join-Path $outDir 'signatures.jsonl')).Count
    Assert ($r.Code -eq 0 -and $state.signature -eq 'release key' -and $auditAfter -eq $auditBefore -and (Get-Content -LiteralPath $sig -Raw) -notmatch 'gate-key') 'release-check -GateSign: an owner signature is used as before, no gate signing' $r.Out
    Reset-Signature
    Remove-Item -LiteralPath (Join-Path $gateDir 'gate.key.dpapi')
    $r = Run $check @('-GateSign', '-ManualOk', '-SignedOffBy', 'Gate Test')
    $state = Get-Content -LiteralPath $statePath -Raw | ConvertFrom-Json
    Assert ($r.Code -eq 6 -and $state.verdict -eq 'WAITING FOR SIGNATURE' -and -not (Test-Path -LiteralPath $sig)) 'release-check -GateSign: exit 6 when gate signing fails, run waits for a signature' $r.Out
    Set-GateKey $gate

    # --- no key material anywhere ---
    $secretLines = foreach ($p in $gate, $release, $other) { @(Get-Content -LiteralPath $p.Key) }
    $blobB64 = [Convert]::ToBase64String([IO.File]::ReadAllBytes((Join-Path $gateDir 'gate.key.dpapi')))
    $records = @($script:allOutput) + @(Get-ChildItem -LiteralPath $outDir -File | ForEach-Object { Get-Content -LiteralPath $_.FullName -Raw })
    $text = $records -join "`n"
    $leaks = @($secretLines | Where-Object { $_ -and $text.Contains($_) })
    Assert ($leaks.Count -eq 0 -and -not $text.Contains($blobB64.Substring(0, 40)) -and $text -notmatch 'secret key') 'no secret key, DPAPI blob or secret-key header in any output or record' "$($leaks.Count) leaked line(s)"
} finally {
    $env:LOCALAPPDATA = $saved.LOCALAPPDATA
    $env:CAMDECK_TARGET_DIR = $saved.CAMDECK_TARGET_DIR
    $env:PATH = $saved.PATH
    foreach ($v in $ghVars) { [Environment]::SetEnvironmentVariable($v, $saved[$v]) }
    Remove-Item -LiteralPath $work -Recurse -Force -ErrorAction SilentlyContinue
}
if ($script:failures -gt 0) { Write-Host "$($script:failures) test(s) failed"; exit 1 }
Write-Host 'all gate-sign tests passed'
exit 0
