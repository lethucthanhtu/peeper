# Guest side of scripts\sandbox-smoke.ps1. Runs inside a fresh Windows Sandbox (Windows PowerShell
# 5.1) and checks that the Peeper MSI installs, runs and uninstalls on a clean Windows:
#   - the MSI's SHA-256 equals the host's value
#   - before install: no VC++ Redistributable entry, no vcruntime140*/msvcp140* in System32/SysWOW64
#   - msiexec /i /qn exits 0
#   - every exe in the install folder starts: peeper.exe stays up 15 s with a window titled Peeper;
#     the other exes run with --version and --help, exit within 5 s and never with a loader or
#     crash status (0xC0000135 and friends); no Application Error, SideBySide or WER event
#   - msiexec /x /qn exits 0, HKCU\Software\Peeper is gone, only data\ is left in the folder
# Writes result.json and result.md (UTF-8, no BOM) to -Out; result.json appears last.
# -Shutdown turns the Sandbox off at the end (the host passes it).
param(
    [Parameter(Mandatory)][string]$Msi,
    [Parameter(Mandatory)][string]$Out,
    [Parameter(Mandatory)][string]$ExpectedSha256,
    [switch]$Shutdown
)
$ErrorActionPreference = 'Continue'
$utf8 = New-Object System.Text.UTF8Encoding $false
$checks = New-Object System.Collections.ArrayList
$log = New-Object System.Collections.ArrayList
$R = [ordered]@{ msi = (Split-Path -Leaf $Msi); expected_sha256 = $ExpectedSha256.ToLowerInvariant() }

function Log([string]$m) {
    $line = '{0} {1}' -f (Get-Date -Format 'HH:mm:ss'), $m
    [void]$log.Add($line)
    [IO.File]::AppendAllText((Join-Path $Out 'progress.log'), "$line`r`n", $utf8)
}
function Check([string]$name, [bool]$pass, [string]$detail) {
    [void]$checks.Add([ordered]@{ name = $name; pass = $pass; detail = $detail })
    Log ('{0} {1}: {2}' -f $(if ($pass) { 'PASS' } else { 'FAIL' }), $name, $detail)
}
function Write-Utf8([string]$name, [string]$text) {
    $tmp = Join-Path $Out "$name.tmp"
    [IO.File]::WriteAllText($tmp, $text, $utf8)
    Move-Item -LiteralPath $tmp -Destination (Join-Path $Out $name) -Force
}
# msiexec writes UTF-16LE logs; return the lines that explain a failure, as plain text.
function Get-MsiLogSummary([string]$path) {
    if (-not (Test-Path -LiteralPath $path)) { return @() }
    $bytes = [IO.File]::ReadAllBytes($path)
    $utf16 = $bytes.Length -gt 1 -and (($bytes[0] -eq 0xFF -and $bytes[1] -eq 0xFE) -or $bytes[1] -eq 0)
    $enc = if ($utf16) { [Text.Encoding]::Unicode } else { $utf8 }
    $lines = $enc.GetString($bytes) -split "`r?`n"
    @($lines | Where-Object { $_ -match 'Return value 3|Error \d{4}|MainEngineThread is returning|-- Installation|-- Removal' } |
        Select-Object -Last 15)
}
function Invoke-Msiexec([string]$verb, [string]$logName) {
    $p = Start-Process msiexec.exe -ArgumentList "$verb `"$Msi`" /qn /norestart /l*v `"$(Join-Path $Out $logName)`"" -PassThru
    $null = $p.Handle
    if (-not $p.WaitForExit(420000)) { $p.Kill(); return 'timeout' }
    $p.ExitCode
}
function Get-CrashEvent([datetime]$since) {
    try {
        $events = Get-WinEvent -FilterHashtable @{ LogName = 'Application'; StartTime = $since } -ErrorAction Stop
    } catch {
        if ($_.FullyQualifiedErrorId -notlike 'NoMatchingEventsFound*') { throw }
        $events = @()
    }
    @($events | Where-Object { $_.ProviderName -match '^(Application Error|SideBySide|Windows Error Reporting)$' } |
        ForEach-Object { '[{0}] id={1} {2}' -f $_.ProviderName, $_.Id, (($_.Message -replace '\s+', ' ') -replace '^(.{300}).*', '$1') })
}
function Save-Shot([string]$name) {
    try {
        $b = [System.Windows.Forms.SystemInformation]::VirtualScreen
        $bmp = New-Object System.Drawing.Bitmap $b.Width, $b.Height
        $g = [System.Drawing.Graphics]::FromImage($bmp)
        $g.CopyFromScreen($b.Left, $b.Top, 0, 0, $bmp.Size)
        $bmp.Save((Join-Path $Out $name), [System.Drawing.Imaging.ImageFormat]::Png)
        $g.Dispose(); $bmp.Dispose()
        Log "screenshot $name"
    } catch { Log "screenshot $name failed: $($_.Exception.Message)" }
}

Add-Type -AssemblyName System.Drawing, System.Windows.Forms
Add-Type @'
using System; using System.Text; using System.Collections.Generic; using System.Runtime.InteropServices;
public static class SmokeWindows {
  delegate bool EnumProc(IntPtr h, IntPtr l);
  [DllImport("user32.dll")] static extern bool EnumWindows(EnumProc p, IntPtr l);
  [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] static extern int GetWindowText(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
  public static List<string> Visible() {
    var r = new List<string>();
    EnumWindows((h, l) => {
      if (!IsWindowVisible(h)) return true;
      var t = new StringBuilder(256); GetWindowText(h, t, 256);
      uint pid; GetWindowThreadProcessId(h, out pid);
      if (t.Length > 0) r.Add(pid + "|" + t);
      return true;
    }, IntPtr.Zero);
    return r;
  }
}
'@

$dir = $null
try {
    Log 'start'
    $os = Get-CimInstance Win32_OperatingSystem
    $R.os = "$($os.Caption) build $($os.BuildNumber)"
    $R.sha256 = (Get-FileHash -LiteralPath $Msi -Algorithm SHA256).Hash.ToLowerInvariant()
    Check 'sha256' ($R.sha256 -eq $R.expected_sha256) $R.sha256

    $keys = 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\*',
            'HKLM:\SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\*',
            'HKCU:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\*'
    $vcApps = @(Get-ItemProperty $keys -ErrorAction SilentlyContinue | Where-Object { $_.DisplayName -match 'Visual C\+\+|VC\+\+ ' } |
        ForEach-Object { $_.DisplayName })
    $vcDlls = @('System32', 'SysWOW64' | ForEach-Object { Join-Path $env:WINDIR $_ } | Where-Object { Test-Path $_ } |
        ForEach-Object { Get-ChildItem -LiteralPath $_ -File -ErrorAction SilentlyContinue | Where-Object { $_.Name -match '^(vcruntime140|msvcp140)(_1|_2|_atomic_wait|_codecvt_ids|_threads)?\.dll$' } } |
        ForEach-Object { $_.FullName })
    Check 'clean Windows (no VC++ runtime)' (($vcApps.Count + $vcDlls.Count) -eq 0) ((@($vcApps) + @($vcDlls) | Select-Object -First 5) -join '; ')

    $tInstall = (Get-Date).AddSeconds(-5)
    $code = Invoke-Msiexec '/i' 'install.log'
    $R.install_log = Get-MsiLogSummary (Join-Path $Out 'install.log')
    Check 'install' ($code -eq 0) "msiexec exit $code"
    if ($code -ne 0) { throw 'install failed; see install.log' }

    $dir = (Get-ItemProperty 'HKCU:\Software\Peeper' -ErrorAction SilentlyContinue).InstallFolder
    if (-not $dir) { $dir = Join-Path $env:LOCALAPPDATA 'Programs\Peeper' }
    $dir = $dir.TrimEnd('\')
    $R.install_dir = $dir
    $R.installed_files = @(Get-ChildItem -LiteralPath $dir -Recurse -File | ForEach-Object { $_.FullName.Substring($dir.Length + 1) })
    Log "install dir $dir, $($R.installed_files.Count) files"

    # peeper.exe: alive for 15 s with a window titled Peeper.
    $peeper = Start-Process -FilePath (Join-Path $dir 'peeper.exe') -WorkingDirectory $dir -PassThru
    $null = $peeper.Handle
    Start-Sleep -Seconds 8; Save-Shot 'peeper-8s.png'
    Start-Sleep -Seconds 7; Save-Shot 'peeper-15s.png'
    $pids = @(Get-Process -Name peeper -ErrorAction SilentlyContinue | ForEach-Object { [string]$_.Id })
    $R.windows = @([SmokeWindows]::Visible())
    $titled = @($R.windows | Where-Object { $parts = $_ -split '\|', 2; ($pids -contains $parts[0]) -and $parts[1] -eq 'Peeper' })
    $alive = -not $peeper.HasExited
    $detail = if ($alive) { "running, windows: $($titled.Count)" } else { 'exited with 0x{0:X8}' -f $peeper.ExitCode }
    Check 'peeper.exe starts' ($alive -and $titled.Count -gt 0) $detail
    $shots = @('peeper-8s.png', 'peeper-15s.png' | Where-Object { Test-Path -LiteralPath (Join-Path $Out $_) })
    Check 'screenshots at 8 s and 15 s' ($shots.Count -eq 2) ($shots -join ', ')
    Get-Process -Name peeper -ErrorAction SilentlyContinue | Stop-Process -Force
    Start-Sleep -Seconds 2

    # Every other exe: a loader failure (0xC0000135 DLL not found) or a crash is a negative exit code.
    # One still running after 5 s fails too: a missing DLL can leave it on a System Error dialog.
    $R.helpers = [ordered]@{}
    foreach ($exe in Get-ChildItem -LiteralPath $dir -Recurse -Filter *.exe | Where-Object { $_.Name -ne 'peeper.exe' }) {
        $rel = $exe.FullName.Substring($dir.Length + 1)
        $runs = @()
        foreach ($arg in '--version', '--help') {
            $stem = Join-Path $Out ('helper-{0}{1}' -f $exe.BaseName, $arg)
            $p = Start-Process -FilePath $exe.FullName -ArgumentList $arg -WorkingDirectory $exe.DirectoryName -PassThru -WindowStyle Hidden `
                -RedirectStandardOutput "$stem.out.txt" -RedirectStandardError "$stem.err.txt"
            $null = $p.Handle
            if ($p.WaitForExit(5000)) { $runs += $p.ExitCode } else { $p.Kill(); $runs += 'running after 5 s' }
        }
        $R.helpers[$rel] = $runs
        $bad = @($runs | Where-Object { -not ($_ -is [int]) -or $_ -lt 0 })
        Check "$rel starts" ($bad.Count -eq 0) (($runs | ForEach-Object { if ($_ -is [int]) { 'exit 0x{0:X8}' -f $_ } else { $_ } }) -join ', ')
    }
    Start-Sleep -Seconds 10  # Application Error and WER events arrive a few seconds after a crash.
    $R.events = Get-CrashEvent $tInstall
    Check 'no crash events' ($R.events.Count -eq 0) (($R.events | Select-Object -First 3) -join ' | ')
} catch {
    $R.script_error = "$($_.Exception.Message) at line $($_.InvocationInfo.ScriptLineNumber)"
    Log "error: $($R.script_error)"
}

try {
    if ($dir) {
        # Nothing from the install folder may hold files open during uninstall, even after an error above.
        Get-Process | Where-Object { $_.Path -and $_.Path.StartsWith("$dir\", [StringComparison]::OrdinalIgnoreCase) } |
            Stop-Process -Force -ErrorAction SilentlyContinue
        Start-Sleep -Seconds 2
        $code = Invoke-Msiexec '/x' 'uninstall.log'
        $R.uninstall_log = Get-MsiLogSummary (Join-Path $Out 'uninstall.log')
        Check 'uninstall' ($code -eq 0) "msiexec exit $code"
        Check 'HKCU\Software\Peeper removed' (-not (Test-Path 'HKCU:\Software\Peeper')) ''
        $R.leftovers = @(if (Test-Path -LiteralPath $dir) {
                Get-ChildItem -LiteralPath $dir -Recurse -Force | ForEach-Object { $_.FullName.Substring($dir.Length + 1) } })
        $extra = @($R.leftovers | Where-Object { $_ -ne 'data' -and -not $_.StartsWith('data\') })
        Check 'only data\ left' ($extra.Count -eq 0) ("left: $($R.leftovers.Count); not allowed: " + (($extra | Select-Object -First 5) -join '; '))
    }
} catch {
    $R.script_error = "$($R.script_error) / uninstall: $($_.Exception.Message)"
    Log "error: $($_.Exception.Message)"
} finally {
    if ($R.script_error) { Check 'script ran to the end' $false $R.script_error }
    $R.checks = $checks.ToArray()
    $R.pass = $checks.Count -gt 0 -and @($checks | Where-Object { -not $_.pass }).Count -eq 0
    $R.finished = Get-Date -Format 's'
    $md = @("# Peeper MSI clean-install check: $(if ($R.pass) { 'PASS' } else { 'FAIL' })", '', "MSI: $($R.msi)  ", "Windows: $($R.os)", '',
        '| Check | Result | Detail |', '|---|---|---|')
    $md += @($checks | ForEach-Object { '| {0} | {1} | {2} |' -f $_.name, $(if ($_.pass) { 'PASS' } else { 'FAIL' }), ($_.detail -replace '\|', '/') })
    $md += @('', '## Log', '', '```') + $log.ToArray() + @('```', '')
    Write-Utf8 'result.md' ($md -join "`n")
    Write-Utf8 'result.json' ($R | ConvertTo-Json -Depth 6)
    if ($Shutdown) { shutdown.exe /s /t 5 /f }
}
