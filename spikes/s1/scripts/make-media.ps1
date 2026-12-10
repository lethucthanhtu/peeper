# make-media.ps1 - generate the S1 test media under <S1Dir>\media (never on C:, never in the repo).
param([switch]$Force, [ValidateSet('auto','nvenc','kvazaar')][string]$Hevc = 'auto')
$ErrorActionPreference = 'Stop'
$dataDir = if ($env:CAMDECK_HOME) { $env:CAMDECK_HOME } else { 'E:\Applications\CamDeck\data' }
$media = Join-Path $dataDir 'spike-s1\media'
New-Item -ItemType Directory -Force -Path $media | Out-Null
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
if (-not (Test-Path $ffmpeg)) { Write-Error "ffmpeg not found: $ffmpeg"; exit 1 }
$src = @('-hide_banner','-loglevel','error','-y','-f','lavfi','-i','testsrc2=size=2560x1440:rate=15','-t','30','-pix_fmt','yuv420p')
$out = @('-movflags','+faststart')
function Encode($file, $codecArgs) { & $ffmpeg @src @codecArgs @out $file; return $LASTEXITCODE }
$h264 = Join-Path $media 's1-h264.mp4'
if ($Force -or -not (Test-Path $h264)) {
  $rc = Encode $h264 @('-c:v','libopenh264','-profile:v','high','-b:v','4M','-maxrate','4M','-g','30')
  if ($rc -ne 0) { Write-Error "libopenh264 failed ($rc)"; exit 1 }
  Write-Host "s1-h264.mp4: libopenh264"
}
$h265 = Join-Path $media 's1-h265.mp4'
if ($Force -or -not (Test-Path $h265)) {
  $rc = 1
  if ($Hevc -ne 'kvazaar') {
    $rc = Encode $h265 @('-c:v','hevc_nvenc','-profile:v','main','-b:v','4M','-maxrate','4M','-bufsize','4M','-g','30','-bf','0')
    if ($rc -eq 0) { Write-Host "s1-h265.mp4: hevc_nvenc" }
  }
  if ($rc -ne 0 -and $Hevc -ne 'nvenc') {
    # CPU fallback. kvazaar's SIMD path segfaults in this FFmpeg build, so cpuid=0 is mandatory;
    # gop=0 must come after the preset, or period=30 is rejected (B-gop 16).
    $rc = Encode $h265 @('-c:v','libkvazaar','-b:v','4M','-kvazaar-params','preset=ultrafast,cpuid=0,gop=0,period=30')
    if ($rc -eq 0) { Write-Host "s1-h265.mp4: libkvazaar (cpuid=0, CPU fallback)" }
  }
  if ($rc -ne 0) { Remove-Item -ErrorAction SilentlyContinue $h265; Write-Error "no HEVC encoder worked ($rc)"; exit 1 }
}
exit 0
