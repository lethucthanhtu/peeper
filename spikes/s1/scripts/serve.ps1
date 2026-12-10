# serve.ps1 - start/stop MediaMTX (RTSP/TCP on 127.0.0.1:8554) and two looping publishers for S1.
# Writes only under <S1Dir> (CAMDECK_HOME or E:\Applications\CamDeck\data, \spike-s1). Never runs from the source tree.
param([switch]$Stop)
$ErrorActionPreference = 'Stop'
$dataDir = if ($env:CAMDECK_HOME) { $env:CAMDECK_HOME } else { 'E:\Applications\CamDeck\data' }
$s1 = Join-Path $dataDir 'spike-s1'
$reports = Join-Path $s1 'reports'
$pidFile = Join-Path $reports '.serve.pids'
New-Item -ItemType Directory -Force -Path $reports | Out-Null

if ($Stop) {
  if (Test-Path $pidFile) {
    foreach ($p in Get-Content $pidFile) {
      if ($p) { Stop-Process -Id ([int]$p) -Force -ErrorAction SilentlyContinue }
    }
    Remove-Item $pidFile -Force
    Write-Host "serve: stopped"
  } else { Write-Host "serve: nothing to stop" }
  exit 0
}
if (Test-Path $pidFile) { Write-Error "serve: already running (pids in $pidFile); run with -Stop first"; exit 1 }

$tools = $env:CAMDECK_TOOLS
if (-not $tools) {
  # PS 5.1 turns redirected native stderr into a terminating error under 'Stop'; relax it for this call.
  $ErrorActionPreference = 'Continue'
  $common = git -C $PSScriptRoot rev-parse --path-format=absolute --git-common-dir 2>$null
  $ErrorActionPreference = 'Stop'
  if ($LASTEXITCODE -eq 0 -and $common) { $tools = Join-Path (Split-Path $common -Parent) 'tools' }
}
if (-not $tools -or -not (Test-Path (Join-Path $tools 'ffmpeg\bin\ffmpeg.exe'))) { $tools = 'E:\lethu\LETU\projects\apps\camdeck\tools' }
$ffmpeg = Join-Path $tools 'ffmpeg\bin\ffmpeg.exe'
$mediamtx = Join-Path $tools 'mediamtx\mediamtx.exe'
foreach ($b in @($ffmpeg, $mediamtx)) { if (-not (Test-Path $b)) { Write-Error "not found: $b"; exit 1 } }

$work = Join-Path $s1 'tmp\mediamtx-serve'
New-Item -ItemType Directory -Force -Path $work | Out-Null
Copy-Item -Force (Join-Path $PSScriptRoot '..\mediamtx-s1.yml') (Join-Path $work 'mediamtx.yml')

$mtx = Start-Process -FilePath $mediamtx -ArgumentList 'mediamtx.yml' -WorkingDirectory $work -WindowStyle Hidden -PassThru
$pids = @($mtx.Id)
Start-Sleep -Milliseconds 800
if ($mtx.HasExited) { Write-Error "mediamtx exited early (code $($mtx.ExitCode))"; exit 1 }

foreach ($codec in @('h264', 'h265')) {
  $file = Join-Path $s1 "media\s1-$codec.mp4"
  if (-not (Test-Path $file)) { Stop-Process -Id $pids -Force; Write-Error "media missing: $file (run make-media.ps1)"; exit 1 }
  $args = @('-hide_banner', '-loglevel', 'error', '-re', '-stream_loop', '-1', '-i', "`"$file`"", '-c', 'copy',
            '-f', 'rtsp', '-rtsp_transport', 'tcp', "rtsp://127.0.0.1:8554/s1-$codec")
  $p = Start-Process -FilePath $ffmpeg -ArgumentList $args -WorkingDirectory $work -WindowStyle Hidden -PassThru
  $pids += $p.Id
}
$pids | Set-Content $pidFile
Write-Host "serve: mediamtx pid $($mtx.Id), publishers $($pids[1..2] -join ',')"
exit 0
