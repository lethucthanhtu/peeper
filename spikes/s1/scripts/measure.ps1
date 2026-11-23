# measure.ps1 - run the S1 measurement matrix with the release s1.exe.
# Usage: measure.ps1 -KnobLevel <n> [-Decode hw,cpu] [-Codecs h264,h265] [-Runs 3] [-FirstRun 1] [-Suffix <s>] [-Renderer wgpu]
# -Renderer wgpu needs a build with --features wgpu-compare (owner comparison only).
# A run that has not exited Duration+120 s after start is logged as HANG, killed and retried once.
# Reports go to <S1Dir>\reports\<decode>-<codec>-k<level>-r<i>[-<suffix>].json. Close heavy apps first.
param(
  [Parameter(Mandatory = $true)][ValidateRange(0, 3)][int]$KnobLevel,
  [string[]]$Decode = @('hw', 'cpu'),
  [string[]]$Codecs = @('h264', 'h265'),
  [int]$Runs = 3,
  [int]$FirstRun = 1,
  [string]$Suffix = '',
  [int]$Duration = 75,
  [ValidateSet('glow', 'wgpu')][string]$Renderer = 'glow'
)
$ErrorActionPreference = 'Stop'
$hint = 'run `cargo build --release` from spikes/s1 with the Global Constraints environment (env.sh) first'
if (-not $env:CARGO_TARGET_DIR) { Write-Error "CARGO_TARGET_DIR is not set; $hint"; exit 1 }
$exe = Join-Path $env:CARGO_TARGET_DIR 'release\s1.exe'
if (-not (Test-Path $exe)) { Write-Error "not found: $exe; $hint"; exit 1 }
if ($env:FFMPEG_DIR) { $env:PATH = (Join-Path $env:FFMPEG_DIR 'bin') + ';' + $env:PATH }

$dataDir = if ($env:CAMDECK_HOME) { $env:CAMDECK_HOME } else { 'E:\Applications\CamDeck\data' }
$reports = Join-Path (Join-Path $dataDir 'spike-s1') 'reports'
New-Item -ItemType Directory -Force -Path $reports | Out-Null

& (Join-Path $PSScriptRoot 'serve.ps1')
if ($LASTEXITCODE -ne 0) { Write-Error 'serve.ps1 failed'; exit 1 }
Start-Sleep -Seconds 3
$failed = 0
# Free system RAM in MB; under 4 GB the OS may trim working sets, so flag those runs.
function FreeMb { [int]((Get-CimInstance Win32_OperatingSystem).FreePhysicalMemory / 1024) }
function LogFree([string]$label, [string]$when) {
  $mb = FreeMb
  Write-Host "measure: $label free_ram_mb_$when=$mb"
  if ($mb -lt 4096) { Write-Warning "measure: $label LOW_RAM free $mb MB at $when (< 4 GB), numbers may read low" }
}
try {
  $first = $true
  foreach ($d in $Decode) {
    foreach ($c in $Codecs) {
      for ($i = $FirstRun; $i -lt $FirstRun + $Runs; $i++) {
        if (-not $first) { Start-Sleep -Seconds 5 }
        $first = $false
        $label = "$d-$c-k$KnobLevel-r$i"
        if ($Suffix) { $label = "$label-$Suffix" }
        $out = Join-Path $reports "$label.json"
        for ($attempt = 1; $attempt -le 2; $attempt++) {
          LogFree $label 'start'
          $runArgs = @('run', '--codec', $c, '--decode', $d, '--knob-level', $KnobLevel,
            '--duration', $Duration, '--label', $label, '--report', $out)
          if ($Renderer -ne 'glow') { $runArgs += @('--renderer', $Renderer) }
          $p = Start-Process -FilePath $exe -NoNewWindow -PassThru -ArgumentList $runArgs
          $null = $p.Handle # cache the handle so ExitCode is readable after exit
          if ($p.WaitForExit(($Duration + 120) * 1000)) {
            $rc = $p.ExitCode
            LogFree $label 'end'
            break
          }
          $p.Refresh()
          Write-Warning ("measure: $label HANG attempt $attempt pid {0} hwnd {1} title [{2}] responding {3} cpu_s {4:N1} ws_mb {5:N0}; killing" -f `
              $p.Id, $p.MainWindowHandle, $p.MainWindowTitle, $p.Responding, $p.TotalProcessorTime.TotalSeconds, ($p.WorkingSet64 / 1MB))
          Stop-Process -Id $p.Id -Force
          $p.WaitForExit()
          $rc = 124
          if (Test-Path $out) { Remove-Item $out }
          Start-Sleep -Seconds 5
        }
        if ($rc -ne 0) { $failed++; Write-Warning "measure: $label exited $rc" }
      }
    }
  }
} finally {
  & (Join-Path $PSScriptRoot 'serve.ps1') -Stop
}
Write-Host "measure: done, $failed run(s) with a non-zero exit"
