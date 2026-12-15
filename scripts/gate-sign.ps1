# Signs the release gate's MSI with the gate key, unattended (ADR-0080, "Gate signing").
#
# The gate key is a second minisign key pair that nothing trusts: Peeper pins only the release key,
# CI holds only the release key, and release.ps1 refuses any other key outside -DryRun. A gate
# signature lets stage a of release-check.ps1 prove the signature format, the trusted comment and the
# file-name binding without the owner's key. It is never a release signature: CI signs what ships.
#
# It signs only when all of these hold, and refuses otherwise:
#   - this is the main checkout (not a worktree) and HEAD is the local branch main     (else exit 7)
#   - the MSI is <CARGO_TARGET_DIR>\dist\Peeper-<Cargo.toml version>-x64.msi           (else exit 2)
#   - state.json (default <CARGO_TARGET_DIR>\dist\release-check\<version>\state.json) has the
#     verdict WAITING FOR SIGNATURE, the same version, commit == HEAD and msiSha256 == the MSI's
#     SHA-256, and no owner signature is next to the MSI                                (else exit 2)
#   - stages b, c, d, e and f are all PASS                                              (else exit 3)
#   - the gate key is set up and DPAPI unprotects it                                     (else exit 4)
#   - minisign signs and the new signature verifies with the gate public key            (else exit 6)
# Exit 0 means <msi>.minisig is written (with -DryRun: every check passed, nothing was signed).
#
# Gate key: %LOCALAPPDATA%\PeeperGate\gate.key.dpapi holds the passwordless (minisign -G -W) secret
# key, protected with DPAPI for the current user; %LOCALAPPDATA%\PeeperGate\gate.pub holds the public
# key. docs/release.md describes the one-time setup. The secret key is unprotected into memory and
# handed to minisign through a named pipe that only the current user can open and only the started
# minisign process may read (its process id is checked), so it is never written to disk, never on a
# command line and never printed. The buffer is cleared afterwards. Same-user processes are not a
# boundary: this keeps the key out of the repo, logs and output, which is all an untrusted key needs.
#
# Every run that gets past argument checks appends one JSON line (time, version, commit, MSI hash,
# public key, exit code, reason; never key material) to dist\release-check\<version>\signatures.jsonl.
# minisign must be on PATH, as for release.ps1, as the real minisign.exe: a launcher shim fails the
# pipe's process-id check, so signing then stops with exit 6.
# Usage: scripts\gate-sign.ps1 -Msi <path> [-StatePath <state.json>] [-DryRun]
param(
    [Parameter(Mandatory = $true)][string]$Msi,
    [string]$StatePath,
    [switch]$DryRun
)
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'env.ps1')

$exitMismatch = 2
$exitStages = 3
$exitKey = 4
$exitSign = 6
$exitRefused = 7
# Optional DPAPI entropy; the key setup must use the same bytes.
$dpapiEntropy = [Text.Encoding]::UTF8.GetBytes('PeeperGate/gate.key/v1')
$keyPattern = '^RW[A-Za-z0-9+/]{54}$'

$repo = $camdeckRepo
$version = (Select-String -LiteralPath (Join-Path $repo 'Cargo.toml') -Pattern '^version\s*=\s*"([^"]+)"' |
    Select-Object -First 1).Matches[0].Groups[1].Value
$distDir = Join-Path $env:CARGO_TARGET_DIR 'dist'
$outDir = Join-Path $distDir "release-check\$version"
$auditPath = Join-Path $outDir 'signatures.jsonl'
$gateDir = Join-Path $env:LOCALAPPDATA 'PeeperGate'
$audit = [ordered]@{ time = ''; version = $version; commit = ''; msi = (Split-Path -Leaf $Msi); msiSha256 = ''; key = 'gate'; publicKey = ''; dryRun = [bool]$DryRun; exit = 0; reason = '' }

function Exit-Gate([int]$Code, [string]$Reason) {
    $audit.time = (Get-Date).ToUniversalTime().ToString('yyyy-MM-ddTHH:mm:ssZ')
    $audit.exit = $Code
    $audit.reason = $Reason
    New-Item -ItemType Directory -Force -Path $outDir | Out-Null
    [IO.File]::AppendAllText($auditPath, ($audit | ConvertTo-Json -Compress) + "`n", (New-Object Text.UTF8Encoding($false)))
    Write-Host "gate-sign: $Reason"
    exit $Code
}
# The key pipe needs .NET types that Windows PowerShell 5.1 lacks.
if ($PSVersionTable.PSVersion.Major -lt 7) { Exit-Gate $exitSign 'gate-sign.ps1 needs PowerShell 7 (pwsh)' }

# Runs minisign with -s pointing at a one-shot named pipe and writes $Secret into that pipe. The pipe
# is created first (so nobody else holds the name), allows only the current user, and the key is
# written only when the connected client is the minisign process started here.
function Invoke-MinisignWithKey([string]$Exe, [byte[]]$Secret, [string]$WorkDir, [string[]]$SignArgs) {
    if (-not ('PeeperGate.PipeNative' -as [type])) {
        Add-Type -Namespace PeeperGate -Name PipeNative -MemberDefinition @'
[DllImport("kernel32.dll", SetLastError = true)]
public static extern bool GetNamedPipeClientProcessId(Microsoft.Win32.SafeHandles.SafePipeHandle pipe, out uint clientProcessId);
'@
    }
    $pipeName = 'peeper-gate-' + [guid]::NewGuid().ToString('N')
    $security = New-Object IO.Pipes.PipeSecurity
    $me = [Security.Principal.WindowsIdentity]::GetCurrent().User
    $security.AddAccessRule((New-Object IO.Pipes.PipeAccessRule($me, 'FullControl', 'Allow')))
    $options = [IO.Pipes.PipeOptions]::Asynchronous -bor [IO.Pipes.PipeOptions]::FirstPipeInstance
    $server = [IO.Pipes.NamedPipeServerStreamAcl]::Create($pipeName, 'Out', 1, 'Byte', $options, 0, 0, $security)
    $proc = $null
    try {
        $connect = $server.WaitForConnectionAsync()
        $psi = New-Object Diagnostics.ProcessStartInfo $Exe
        foreach ($a in @('-s', "\\.\pipe\$pipeName") + $SignArgs) { $psi.ArgumentList.Add($a) }
        $psi.WorkingDirectory = $WorkDir
        $psi.UseShellExecute = $false
        $psi.RedirectStandardInput = $true
        $psi.RedirectStandardOutput = $true
        $psi.RedirectStandardError = $true
        $proc = [Diagnostics.Process]::Start($psi)
        $proc.StandardInput.Close()
        $stdout = $proc.StandardOutput.ReadToEndAsync()
        $stderr = $proc.StandardError.ReadToEndAsync()
        $deadline = [DateTime]::UtcNow.AddSeconds(30)
        while (-not $connect.IsCompleted -and -not $proc.HasExited -and [DateTime]::UtcNow -lt $deadline) { Start-Sleep -Milliseconds 50 }
        if (-not $connect.IsCompleted) {
            if (-not $proc.HasExited) { $proc.Kill() }
            $proc.WaitForExit()
            return @{ ExitCode = 1; Error = "minisign did not open the key ($($stderr.Result.Trim()))" }
        }
        [uint32]$clientPid = 0
        if (-not [PeeperGate.PipeNative]::GetNamedPipeClientProcessId($server.SafePipeHandle, [ref]$clientPid) -or $clientPid -ne $proc.Id) {
            if (-not $proc.HasExited) { $proc.Kill() }
            $proc.WaitForExit()
            return @{ ExitCode = 1; Error = 'another process opened the key pipe; nothing was written to it' }
        }
        $server.Write($Secret, 0, $Secret.Length)
        $server.Flush()
        $server.WaitForPipeDrain()
        $server.Disconnect()
        if (-not $proc.WaitForExit(60000)) { $proc.Kill(); $proc.WaitForExit() }
        return @{ ExitCode = $proc.ExitCode; Error = ($stderr.Result + $stdout.Result).Trim() }
    } finally {
        $server.Dispose()
        if ($proc) { $proc.Dispose() }
    }
}

function Get-Git([string[]]$GitArgs) {
    $out = & git -C $repo @GitArgs 2>$null
    if ($LASTEXITCODE -ne 0) { return '' }
    return ([string]$out).Trim()
}

# Only the main checkout on main may sign: a worker's worktree or branch never does.
$gitDir = (Get-Git @('rev-parse', '--path-format=absolute', '--git-dir')) -replace '/', '\'
$commonDir = (Get-Git @('rev-parse', '--path-format=absolute', '--git-common-dir')) -replace '/', '\'
$head = Get-Git @('rev-parse', 'HEAD')
$audit.commit = $head
if (-not $gitDir -or $gitDir -ne $commonDir) { Exit-Gate $exitRefused 'refused: this is a git worktree; run it from the main checkout' }
if ((Get-Git @('symbolic-ref', '--quiet', '--short', 'HEAD')) -cne 'main') { Exit-Gate $exitRefused 'refused: HEAD is not the local branch main' }

$expectedMsi = Join-Path $distDir "Peeper-$version-x64.msi"
if (-not (Test-Path -LiteralPath $Msi -PathType Leaf)) { Exit-Gate $exitMismatch "the MSI $Msi does not exist" }
$Msi = (Resolve-Path -LiteralPath $Msi).Path
if ($Msi -ne [IO.Path]::GetFullPath($expectedMsi)) { Exit-Gate $exitMismatch "the MSI must be $expectedMsi" }
$msiName = Split-Path -Leaf $Msi
$msiHash = (Get-FileHash -LiteralPath $Msi -Algorithm SHA256).Hash.ToLowerInvariant()
$audit.msiSha256 = $msiHash

if (-not $StatePath) { $StatePath = Join-Path $outDir 'state.json' }
if (-not (Test-Path -LiteralPath $StatePath -PathType Leaf)) { Exit-Gate $exitMismatch "no gate run recorded in $StatePath" }
$state = Get-Content -LiteralPath $StatePath -Raw | ConvertFrom-Json
if ($state.verdict -cne 'WAITING FOR SIGNATURE') { Exit-Gate $exitMismatch "the gate run is not waiting for a signature (verdict: $($state.verdict))" }
if ($state.version -cne $version) { Exit-Gate $exitMismatch "state.json is for version $($state.version), Cargo.toml says $version" }
if (-not $head -or $state.commit -cne $head) { Exit-Gate $exitMismatch 'HEAD changed since the gate run' }
if ($state.msiSha256 -cne $msiHash) { Exit-Gate $exitMismatch 'the MSI changed since the gate run (SHA-256 differs)' }
foreach ($id in 'b', 'c', 'd', 'e', 'f') {
    $stage = @($state.stages | Where-Object { $_.Id -ceq $id })
    if ($stage.Count -ne 1 -or $stage[0].Status -cne 'PASS') { Exit-Gate $exitStages "stage $id did not pass; the gate signs only after b to f all PASS" }
}

$sigPath = "$Msi.minisig"
if (Test-Path -LiteralPath $sigPath -PathType Leaf) {
    $old = @(Get-Content -LiteralPath $sigPath | Where-Object { $_ -like 'trusted comment:*' })
    if ($old.Count -ne 1 -or (($old[0] -replace '^trusted comment:\s*', '') -split '\s+') -cnotcontains 'gate-key') {
        Exit-Gate $exitMismatch "$sigPath exists and is not a gate signature; it is left alone"
    }
}

$keyPath = Join-Path $gateDir 'gate.key.dpapi'
$pubPath = Join-Path $gateDir 'gate.pub'
if (-not (Test-Path -LiteralPath $keyPath -PathType Leaf) -or -not (Test-Path -LiteralPath $pubPath -PathType Leaf)) {
    Exit-Gate $exitKey 'the gate key is not set up (see docs/release.md, Gate signing)'
}
$publicKey = @(Get-Content -LiteralPath $pubPath | Where-Object { $_ -cmatch $keyPattern } | Select-Object -First 1)
if ($publicKey.Count -ne 1) { Exit-Gate $exitKey 'gate.pub holds no minisign public key' }
$audit.publicKey = $publicKey[0]

$minisign = Get-Command minisign -ErrorAction SilentlyContinue
if (-not $minisign) { Exit-Gate $exitSign 'minisign is not on PATH' }
if ($DryRun) { Exit-Gate 0 "dry run: every check passed; would sign $msiName with the gate key" }

$secret = $null
try {
    $secret = [Security.Cryptography.ProtectedData]::Unprotect([IO.File]::ReadAllBytes($keyPath), $dpapiEntropy, 'CurrentUser')
} catch {
    Exit-Gate $exitKey 'the gate key could not be unprotected (DPAPI); it belongs to another user or is damaged'
}

$timestamp = [DateTimeOffset]::UtcNow.ToUnixTimeSeconds()
$trustedComment = "timestamp:$timestamp file:$msiName Peeper $version commit:$($head.Substring(0, 12)) gate-key"
$tmpSig = "$sigPath.tmp"
$result = $null
try {
    try {
        $result = Invoke-MinisignWithKey $minisign.Source $secret (Split-Path -Parent $Msi) `
            @('-S', '-m', $msiName, '-x', (Split-Path -Leaf $tmpSig), '-t', $trustedComment, '-c', 'gate key signature, not a release signature')
    } finally {
        [Array]::Clear($secret, 0, $secret.Length)
    }
} catch {
    Remove-Item -LiteralPath $tmpSig -Force -ErrorAction SilentlyContinue
    Exit-Gate $exitSign "minisign could not be run: $($_.Exception.Message)"
}
if ($result.ExitCode -ne 0) {
    Remove-Item -LiteralPath $tmpSig -Force -ErrorAction SilentlyContinue
    Exit-Gate $exitSign "minisign could not sign: $($result.Error)"
}
& $minisign.Source -Vm $Msi -x $tmpSig -P $publicKey[0] -q
if ($LASTEXITCODE -ne 0) {
    Remove-Item -LiteralPath $tmpSig -Force -ErrorAction SilentlyContinue
    Exit-Gate $exitSign 'the new signature does not verify with gate.pub; gate.pub and gate.key.dpapi do not match'
}
if ((Get-FileHash -LiteralPath $Msi -Algorithm SHA256).Hash.ToLowerInvariant() -cne $msiHash) {
    Remove-Item -LiteralPath $tmpSig -Force -ErrorAction SilentlyContinue
    Exit-Gate $exitMismatch 'the MSI changed while it was being signed (SHA-256 differs); nothing was signed'
}
try {
    Move-Item -LiteralPath $tmpSig -Destination $sigPath -Force
} catch {
    Remove-Item -LiteralPath $tmpSig -Force -ErrorAction SilentlyContinue
    Exit-Gate $exitSign "the signature could not be written to ${sigPath}: $($_.Exception.Message)"
}
Exit-Gate 0 "signed $msiName with the gate key -> $sigPath"
