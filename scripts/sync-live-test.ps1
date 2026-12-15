# Live sync contract test: runs the ignored tests in `cloud::live_tests` against a throwaway local
# Supabase (Postgres, GoTrue, PostgREST and the API gateway) on podman, with this repo's
# migrations applied. It never talks to a hosted Supabase project.
# Usage: scripts\sync-live-test.ps1
# Prerequisites: podman with a running machine, Node.js (npx), Rust. The local stack, the npm
# cache and podman's data stay on E:.
# The stack's URL and anon key go only into the environment of the child cargo process; they are
# never printed or written to a file. The stack is always stopped (without a backup) at the end.
# Writes a summary (scenarios, image versions; no URLs, keys or e-mail addresses) to
# <CARGO_TARGET_DIR>\sync-live\last-run.md.
# Exit codes: 0 PASS, 1 a test or a step failed, 4 the podman machine is not running.
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'env.ps1')

$cliVersion = '3.6.0'
$projectId = 'peeper-sync-live'
# Only what the sync client calls runs: Postgres, GoTrue, PostgREST and the gateway.
$excluded = 'studio,realtime,storage-api,imgproxy,edge-runtime,logflare,vector,supavisor,mailpit,postgres-meta'
$scenarios = [ordered]@{
    a = 'Device A signs in and pushes 3 sealed camera records'
    b = 'Device B unlocks the account key from the Easy escrow and pulls and opens all 3'
    c = 'B edits one record; A pulls the edit (newest HLC wins)'
    d = 'A deletes a record; the tombstone reaches B'
    e = 'A second user reads none of the first user''s records (RLS)'
    f = 'After sign-out the old access token is refused'
    # g runs before f (f signs A out); the table keeps the letters in order.
    g = 'A pushes a fake cloud bridge sign-in; B opens only its allowed fields; a second user reads none (RLS)'
}

$repo = (& git -C $PSScriptRoot rev-parse --show-toplevel) -replace '/', '\'
$work = Join-Path $env:CARGO_TARGET_DIR 'sync-live'
$report = Join-Path $work 'last-run.md'
if (-not $env:npm_config_cache -or -not (Test-CamDeckOnE $env:npm_config_cache)) {
    $env:npm_config_cache = 'E:\Applications\npm-cache'
}
$env:DOCKER_HOST = 'npipe:////./pipe/podman-machine-default'

function Invoke-Supabase([string[]]$CliArgs) {
    # The CLI prints keys and connection strings; keep only lines that carry neither. Progress
    # goes to stderr, which must not stop the script.
    $ErrorActionPreference = 'Continue'
    $out = & npx --yes "supabase@$cliVersion" @CliArgs --workdir $work 2>&1
    $code = $LASTEXITCODE
    $out | ForEach-Object { "$_" } |
        Where-Object { $_ -notmatch '(?i)key|secret|jwt|token|password|://|sb_' } |
        ForEach-Object { Write-Host "  $_" }
    if ($code -ne 0) { throw "supabase $($CliArgs[0]) failed with exit code $code" }
}

function Get-StackEnv {
    $ErrorActionPreference = 'Continue'
    $vars = @{}
    $lines = & npx --yes "supabase@$cliVersion" status -o env --workdir $work 2>$null
    if ($LASTEXITCODE -ne 0) { throw 'supabase status failed' }
    foreach ($line in $lines) {
        if ("$line" -match '^([A-Z_]+)="?([^"]*)"?$') { $vars[$Matches[1]] = $Matches[2] }
    }
    return $vars
}

function Test-Loopback([string]$Url) {
    $uri = $null
    if (-not [uri]::TryCreate($Url, [UriKind]::Absolute, [ref]$uri)) { return $false }
    return $uri.Scheme -eq 'http' -and @('127.0.0.1', 'localhost', '[::1]', '::1') -contains $uri.Host
}

function Write-Report([string]$Result, [hashtable]$Seen, [string[]]$Images, [string]$Note) {
    $lines = @('# Live sync test', '', "Result: **$Result** ($(Get-Date -Format 'yyyy-MM-dd HH:mm'))", '')
    if ($Note) { $lines += @($Note, '') }
    $lines += @('| Scenario | What | Result |', '|---|---|---|')
    foreach ($id in $scenarios.Keys) {
        $state = if ($Seen.ContainsKey($id)) { $Seen[$id] } else { 'NOT RUN' }
        $lines += "| $id | $($scenarios[$id]) | $state |"
    }
    $lines += @('', "Supabase CLI: $cliVersion", '', 'Images:', '')
    $lines += @($Images | ForEach-Object { "- ``$_``" })
    Set-Content -LiteralPath $report -Value ($lines -join "`n") -Encoding utf8
}

function Test-PodmanMachine {
    $ErrorActionPreference = 'Continue'
    $json = & podman machine list --format json 2>$null
    if ($LASTEXITCODE -ne 0 -or -not $json) { return $false }
    return [bool](($json -join "`n") | ConvertFrom-Json | Where-Object { $_.Running })
}

function Get-StackImage {
    $ErrorActionPreference = 'Continue'
    @(& podman ps --filter "label=com.supabase.cli.project=$projectId" --format '{{.Image}}' 2>$null | Sort-Object)
}

# 1. The podman machine must already run; this script never starts or stops it.
if (-not (Test-PodmanMachine)) {
    Write-Host 'The podman machine is not running. Start it (podman machine start), then run this script again.'
    exit 4
}

New-Item -ItemType Directory -Force -Path $work | Out-Null
$seen = @{}
$images = @()
$result = 'FAIL'
$note = ''
$started = $false
try {
    # 2. A scratch copy of supabase/ outside the repo, with the peeper schema exposed.
    $scratch = Join-Path $work 'supabase'
    if (Test-Path -LiteralPath $scratch) { Remove-Item -LiteralPath $scratch -Recurse -Force }
    Invoke-Supabase @('init')
    $config = Join-Path $scratch 'config.jsonc'
    $text = Get-Content -LiteralPath $config -Raw
    $text = $text -replace '"project_id":\s*"[^"]*"', "`"project_id`": `"$projectId`""
    $text = $text -replace '"schemas":\s*\["public",\s*"graphql_public"\]', '"schemas": ["public", "graphql_public", "peeper"]'
    if ($text -notmatch '"peeper"') { throw 'could not expose the peeper schema in config.jsonc' }
    Set-Content -LiteralPath $config -Value $text -Encoding utf8
    foreach ($dir in 'migrations', 'tests') {
        Copy-Item -Recurse -Force -LiteralPath (Join-Path $repo "supabase\$dir") -Destination $scratch
    }

    # 3. Start the stack; `start` applies the migrations.
    Write-Host 'Starting the local Supabase stack...'
    $started = $true
    Invoke-Supabase @('start', '-x', $excluded)
    $images = Get-StackImage

    $stack = Get-StackEnv
    if (-not $stack['API_URL'] -or -not $stack['ANON_KEY']) { throw 'supabase status gave no API URL or anon key' }
    if (-not (Test-Loopback $stack['API_URL'])) { throw 'the stack URL is not a loopback address; refusing to run' }

    # 4. The tests, with the stack's address only in the child's environment.
    $psi = New-Object System.Diagnostics.ProcessStartInfo
    $psi.FileName = 'cargo'
    $psi.Arguments = 'test -p camdeck-app --lib cloud::live_tests -- --ignored --nocapture --test-threads=1'
    $psi.WorkingDirectory = $repo
    $psi.UseShellExecute = $false
    $psi.RedirectStandardOutput = $true
    $psi.EnvironmentVariables['PEEPER_TEST_SYNC_URL'] = $stack['API_URL']
    $psi.EnvironmentVariables['PEEPER_TEST_SYNC_KEY'] = $stack['ANON_KEY']
    $psi.EnvironmentVariables['CAMDECK_REQUIRE_SYNC_LIVE'] = '1'
    if (-not $env:CARGO_BUILD_JOBS) { $psi.EnvironmentVariables['CARGO_BUILD_JOBS'] = '2' }
    $stack = $null
    $proc = [System.Diagnostics.Process]::Start($psi)
    while ($null -ne ($line = $proc.StandardOutput.ReadLine())) {
        Write-Host $line
        if ($line -match '(^|\s)SCENARIO ([a-g]) (PASS|FAIL)') { $seen[$Matches[2]] = $Matches[3] }
    }
    $proc.WaitForExit()
    $allPass = ($scenarios.Keys | Where-Object { $seen[$_] -ne 'PASS' }).Count -eq 0
    if ($proc.ExitCode -eq 0 -and $allPass) { $result = 'PASS' }
    else { $note = "cargo test exit code: $($proc.ExitCode)" }
} catch {
    $note = "Stopped: $($_.Exception.Message)"
    Write-Host "error: $($_.Exception.Message)"
} finally {
    if ($started) {
        Write-Host 'Stopping the local Supabase stack...'
        try { Invoke-Supabase @('stop', '--no-backup') } catch { Write-Host "warning: $($_.Exception.Message)" }
    }
    Write-Report $result $seen $images $note
    Write-Host "Summary: $report"
}
Write-Host "Live sync test: $result"
if ($result -eq 'PASS') { exit 0 } else { exit 1 }
