# dev-mtx.ps1 - developer helper (Task 21 manual check): a local MediaMTX with looping
# publishers of the committed media fixtures, so CamDeck can show a grid of LAN cameras.
#
# Usage (Windows PowerShell 5.1 or pwsh 7):
#   .\scripts\dev-mtx.ps1
#   .\scripts\dev-mtx.ps1 -Port 8554 -Count 2
#   .\scripts\dev-mtx.ps1 -CamdeckHome E:\camdeck-dev-home
#
# Parameters:
#   -Port <int>          RTSP port on 127.0.0.1. Default: a free port picked at start.
#   -Count <int>         Number of streams cam1..camN, 1..4. Default 4. Odd streams publish
#                        hevc-1440p.mp4, even streams h264-720p.mp4.
#   -CamdeckHome <dir>   Also write a matching config.toml into <dir> (must be on E:, refused
#                        on C:). Start the app with CAMDECK_HOME=<dir> to use it.
#
# Starts mediamtx and one `ffmpeg -c copy` publisher per stream, prints the RTSP URLs and a
# config.toml snippet, then waits for Enter (or Ctrl+C). The finally block stops exactly the
# PIDs this script started and removes its temp dir. It never kills anything by image name.
[CmdletBinding()]
param(
    [ValidateRange(0, 65535)][int]$Port = 0,
    [ValidateRange(1, 4)][int]$Count = 4,
    [string]$CamdeckHome = ''
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

if (-not ($env:CAMDECK_TOOLS -and $env:FFMPEG_DIR -and $env:CARGO_TARGET_DIR -and $env:TMP)) {
    . (Join-Path $PSScriptRoot 'env.ps1')
}

function Test-OnE([string]$Path) {
    return [bool]$Path -and ($Path -replace '/', '\').ToUpperInvariant().StartsWith('E:\')
}

function Get-FreePort {
    $l = New-Object System.Net.Sockets.TcpListener([System.Net.IPAddress]::Loopback, 0)
    $l.Start()
    try { return ([System.Net.IPEndPoint]$l.LocalEndpoint).Port } finally { $l.Stop() }
}

function Test-PortOpen([int]$P) {
    $c = New-Object System.Net.Sockets.TcpClient
    try {
        $c.Connect('127.0.0.1', $P)
        return $true
    } catch {
        return $false
    } finally {
        $c.Close()
    }
}

# Same settings as tests/support/mediamtx.rs (no read credentials).
function New-MediaMtxYml([int]$P) {
    $lines = @(
        'logLevel: warn',
        'logDestinations: [stdout]',
        'api: false',
        'metrics: false',
        'pprof: false',
        'playback: false',
        'rtsp: true',
        'rtspTransports: [tcp]',
        'rtspEncryption: "no"',
        "rtspAddress: 127.0.0.1:$P",
        'rtspAuthMethods: [digest, basic]',
        'rtmp: false',
        'hls: false',
        'webrtc: false',
        'srt: false',
        'moq: false',
        'authMethod: internal',
        'authInternalUsers:',
        '  - user: any',
        '    pass:',
        "    ips: ['127.0.0.1']",
        '    permissions:',
        '      - action: publish',
        '  - user: any',
        '    pass:',
        "    ips: ['127.0.0.1']",
        '    permissions:',
        '      - action: read',
        'paths:',
        '  all_others:'
    )
    return ($lines -join "`n") + "`n"
}

# [[camera]] entries matching camdeck-config CameraConfig. Ids are fixed so that re-running
# the script gives the app the same cameras.
function New-CameraToml([int]$P, [int]$N) {
    $out = New-Object System.Collections.Generic.List[string]
    for ($i = 1; $i -le $N; $i++) {
        $out.Add('[[camera]]')
        $out.Add(('id = "lan:00000000-0000-4000-8000-00000000dc{0:x2}"' -f $i))
        $out.Add("name = ""dev-mtx cam$i""")
        $out.Add('provider = "lan"')
        $out.Add('preset = "generic"')
        $out.Add('host = "127.0.0.1"')
        $out.Add("rtsp_port = $P")
        $out.Add("main_path = ""/cam$i""")
        $out.Add("sub_path = ""/cam$i""")
        $out.Add('')
    }
    return ($out -join "`n")
}

function Quote-Arg([string]$A) {
    return '"' + $A + '"'
}

# ---- checks before anything is started ----
$repo = (& git -C $PSScriptRoot rev-parse --show-toplevel) -replace '/', '\'
$mediamtx = Join-Path $env:CAMDECK_TOOLS 'mediamtx\mediamtx.exe'
$ffmpeg = Join-Path $env:FFMPEG_DIR 'bin\ffmpeg.exe'
$fixtures = @(
    (Join-Path $repo 'tests\fixtures\media\hevc-1440p.mp4'),
    (Join-Path $repo 'tests\fixtures\media\h264-720p.mp4')
)
foreach ($f in @($mediamtx, $ffmpeg) + $fixtures) {
    if (-not (Test-Path -LiteralPath $f -PathType Leaf)) {
        throw "dev-mtx.ps1: $f is missing. Run scripts\fetch-tools.ps1 (tools) or scripts\gen-media-fixtures.ps1 (fixtures)."
    }
}
if ($CamdeckHome) {
    $CamdeckHome = $CamdeckHome -replace '/', '\'
    if (-not (Test-OnE $CamdeckHome)) {
        throw "dev-mtx.ps1: -CamdeckHome '$CamdeckHome' is not on E:\. Nothing CamDeck writes may go on C:."
    }
}
if (-not (Test-OnE $env:TMP)) {
    throw "dev-mtx.ps1: TMP='$env:TMP' is not on E:\. Dot-source scripts\env.ps1 first."
}

$mtxProc = $null
$pubProcs = New-Object System.Collections.Generic.List[object]
$tmpDir = Join-Path $env:TMP ('dev-mtx-' + [guid]::NewGuid().ToString('N'))
try {
    New-Item -ItemType Directory -Force -Path $tmpDir | Out-Null
    $ymlPath = Join-Path $tmpDir 'mediamtx.yml'

    # A port picked by bind-and-drop can be taken before mediamtx binds it: retry 3 times.
    $fixedPort = $Port -ne 0
    $listening = $false
    for ($attempt = 1; $attempt -le 3 -and -not $listening; $attempt++) {
        if (-not $fixedPort) { $Port = Get-FreePort }
        if ($fixedPort -and (Test-PortOpen $Port)) {
            throw "dev-mtx.ps1: port $Port is already in use."
        }
        [System.IO.File]::WriteAllText($ymlPath, (New-MediaMtxYml $Port), [System.Text.Encoding]::ASCII)
        $mtxProc = Start-Process -FilePath $mediamtx -ArgumentList (Quote-Arg $ymlPath) `
            -WorkingDirectory $tmpDir -WindowStyle Hidden -PassThru `
            -RedirectStandardOutput (Join-Path $tmpDir 'mediamtx.log') `
            -RedirectStandardError (Join-Path $tmpDir 'mediamtx.err.log')
        $deadline = [DateTime]::UtcNow.AddSeconds(10)
        while ([DateTime]::UtcNow -lt $deadline) {
            if ($mtxProc.HasExited) { break }
            if (Test-PortOpen $Port) { $listening = $true; break }
            Start-Sleep -Milliseconds 100
        }
        if (-not $listening) {
            if (-not $mtxProc.HasExited) { Stop-Process -Id $mtxProc.Id -Force -ErrorAction SilentlyContinue }
            $mtxProc = $null
            if ($fixedPort) { break }
        }
    }
    if (-not $listening) {
        $log = ''
        foreach ($n in 'mediamtx.log', 'mediamtx.err.log') {
            $p = Join-Path $tmpDir $n
            if (Test-Path -LiteralPath $p) { $log += (Get-Content -LiteralPath $p -Raw -ErrorAction SilentlyContinue) }
        }
        throw "dev-mtx.ps1: mediamtx did not accept connections on 127.0.0.1:$Port within 10 s. Log: $log"
    }
    Write-Host "mediamtx pid $($mtxProc.Id) listening on 127.0.0.1:$Port"

    $urls = @()
    for ($i = 1; $i -le $Count; $i++) {
        $fixture = $fixtures[($i - 1) % 2]
        $url = "rtsp://127.0.0.1:$Port/cam$i"
        $ffArgs = @(
            '-hide_banner', '-loglevel', 'error', '-stream_loop', '-1', '-re',
            '-i', (Quote-Arg $fixture),
            '-c', 'copy', '-rtsp_transport', 'tcp', '-f', 'rtsp', $url
        )
        $pub = Start-Process -FilePath $ffmpeg -ArgumentList $ffArgs -WorkingDirectory $tmpDir `
            -WindowStyle Hidden -PassThru `
            -RedirectStandardOutput (Join-Path $tmpDir "ffmpeg-cam$i.log") `
            -RedirectStandardError (Join-Path $tmpDir "ffmpeg-cam$i.err.log")
        $pubProcs.Add($pub)
        $urls += $url
        Write-Host ("publisher cam{0} pid {1}: {2}" -f $i, $pub.Id, (Split-Path -Leaf $fixture))
    }

    Start-Sleep -Seconds 2
    for ($i = 0; $i -lt $pubProcs.Count; $i++) {
        if ($pubProcs[$i].HasExited) {
            $errFile = Join-Path $tmpDir ('ffmpeg-cam{0}.err.log' -f ($i + 1))
            $msg = ''
            if (Test-Path -LiteralPath $errFile) { $msg = (Get-Content -LiteralPath $errFile -Raw -ErrorAction SilentlyContinue) }
            throw "dev-mtx.ps1: publisher cam$($i + 1) exited early (code $($pubProcs[$i].ExitCode)). $msg"
        }
    }

    Write-Host ''
    Write-Host 'RTSP URLs (no credentials needed; any user name works):'
    foreach ($u in $urls) { Write-Host "  $u" }

    $cameraToml = New-CameraToml $Port $Count
    Write-Host ''
    Write-Host 'config.toml snippet:'
    Write-Host $cameraToml

    if ($CamdeckHome) {
        New-Item -ItemType Directory -Force -Path $CamdeckHome | Out-Null
        $cfgPath = Join-Path $CamdeckHome 'config.toml'
        $body = "version = 1`n`n" + $cameraToml + "`n"
        [System.IO.File]::WriteAllText($cfgPath, $body, [System.Text.Encoding]::ASCII)
        Write-Host "Wrote $cfgPath (run the app with CAMDECK_HOME=$CamdeckHome)"
    }

    Write-Host ''
    [void](Read-Host 'Press Enter to stop mediamtx and the publishers')
} finally {
    foreach ($p in $pubProcs) {
        try { if (-not $p.HasExited) { Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue } } catch { }
    }
    if ($null -ne $mtxProc) {
        try { if (-not $mtxProc.HasExited) { Stop-Process -Id $mtxProc.Id -Force -ErrorAction SilentlyContinue } } catch { }
    }
    # Let Windows release the log files before deleting the folder.
    Start-Sleep -Milliseconds 300
    if (Test-Path -LiteralPath $tmpDir) {
        Remove-Item -LiteralPath $tmpDir -Recurse -Force -ErrorAction SilentlyContinue
    }
}
