# Guest side of scripts\sandbox-matrix.ps1. Runs inside a fresh Windows Sandbox (Windows PowerShell
# 5.1) and runs four install cases, each PASS, FAIL or SKIP:
#   upgrade        install the previous release, let Peeper create data\, add a marker file, install
#                  the candidate over it: one Peeper entry with the candidate's version, same folder,
#                  data\ and the marker still there
#   downgrade      the previous release over the candidate: msiexec exits 1603, the log has "A newer
#                  version of Peeper is already installed." and the candidate stays; then uninstall
#   other drive    attach a VHD as a second drive, install the candidate with INSTALLFOLDER on it,
#                  start Peeper from there, uninstall: only data\ left on that drive
#   standard user  a new non-admin user installs and uninstalls the candidate with /qn (a package that
#                  needs elevation fails there instead of prompting); no new HKLM keys
# Writes result.json and result.md (UTF-8, no BOM) to -Out; result.json appears last.
param(
    [Parameter(Mandatory)][string]$Candidate,
    [Parameter(Mandatory)][string]$CandidateSha256,
    [Parameter(Mandatory)][string]$CandidateVersion,
    [Parameter(Mandatory)][string]$Previous,
    [Parameter(Mandatory)][string]$PreviousSha256,
    [Parameter(Mandatory)][string]$PreviousVersion,
    [Parameter(Mandatory)][string]$Out,
    [switch]$Shutdown
)
$ErrorActionPreference = 'Continue'
$utf8 = New-Object System.Text.UTF8Encoding $false
$cases = New-Object System.Collections.ArrayList
$log = New-Object System.Collections.ArrayList
$R = [ordered]@{ candidate = (Split-Path -Leaf $Candidate); previous = (Split-Path -Leaf $Previous) }
$newerMessage = 'A newer version of Peeper is already installed.'
$defaultDir = Join-Path $env:LOCALAPPDATA 'Programs\Peeper'

function Log([string]$m) {
    $line = '{0} {1}' -f (Get-Date -Format 'HH:mm:ss'), $m
    [void]$log.Add($line)
    [IO.File]::AppendAllText((Join-Path $Out 'progress.log'), "$line`r`n", $utf8)
}
# A case collects named checks; it passes when every check passed, SKIP is set by the case itself.
function New-Case([string]$name) { [ordered]@{ name = $name; status = $null; checks = (New-Object System.Collections.ArrayList) } }
function Check($case, [string]$name, [bool]$pass, [string]$detail) {
    [void]$case.checks.Add([ordered]@{ name = $name; pass = $pass; detail = $detail })
    Log ('{0} {1} / {2}: {3}' -f $(if ($pass) { 'ok  ' } else { 'FAIL' }), $case.name, $name, $detail)
    if (-not $pass) { throw "$name failed" }
}
function Complete-Case($case, [string]$reason) {
    if ($reason -and -not $case.status) { [void]$case.checks.Add([ordered]@{ name = 'ran to the end'; pass = $false; detail = $reason }) }
    if (-not $case.status) {
        $failed = @($case.checks | Where-Object { -not $_.pass })
        $case.status = if ($case.checks.Count -gt 0 -and $failed.Count -eq 0) { 'PASS' } else { 'FAIL' }
    }
    $case.detail = (@($case.checks | ForEach-Object { '{0}{1}: {2}' -f $(if ($_.pass) { '' } else { 'FAILED ' }), $_.name, $_.detail })) -join '; '
    Log "case $($case.name): $($case.status)"
    [void]$cases.Add($case)
}
function Write-Utf8([string]$name, [string]$text) {
    $tmp = Join-Path $Out "$name.tmp"
    [IO.File]::WriteAllText($tmp, $text, $utf8)
    Move-Item -LiteralPath $tmp -Destination (Join-Path $Out $name) -Force
}
# msiexec logs are UTF-16LE; read them as text.
function Read-MsiLog([string]$path) {
    if (-not (Test-Path -LiteralPath $path)) { return '' }
    $bytes = [IO.File]::ReadAllBytes($path)
    $utf16 = $bytes.Length -gt 1 -and (($bytes[0] -eq 0xFF -and $bytes[1] -eq 0xFE) -or $bytes[1] -eq 0)
    $(if ($utf16) { [Text.Encoding]::Unicode } else { $utf8 }).GetString($bytes)
}
# Runs msiexec and returns its exit code ('timeout' after 7 minutes). The log goes to -Out, or for
# another user to a folder that user can write, and is copied to -Out afterwards.
function Invoke-Msiexec([string]$msiArgs, [string]$logName, $credential) {
    $logPath = if ($credential) { Join-Path $script:userDir $logName } else { Join-Path $Out $logName }
    $argLine = "$msiArgs /qn /norestart /l*v `"$logPath`""
    Log "msiexec $argLine$(if ($credential) { " as $($credential.UserName)" })"
    $p = if ($credential) {
        Start-Process msiexec.exe -ArgumentList $argLine -Credential $credential -LoadUserProfile -WorkingDirectory $script:userDir -PassThru
    } else { Start-Process msiexec.exe -ArgumentList $argLine -PassThru }
    $null = $p.Handle
    $code = if ($p.WaitForExit(420000)) { $p.ExitCode } else { $p.Kill(); 'timeout' }
    if ($credential -and (Test-Path -LiteralPath $logPath)) { Copy-Item -LiteralPath $logPath -Destination (Join-Path $Out $logName) -Force }
    $code
}
function Get-PeeperEntry {
    # Windows Installer keeps a per-user product's ARP data under its UserData\<SID> key, not under
    # HKCU\...\Uninstall.
    $sid = [Security.Principal.WindowsIdentity]::GetCurrent().User.Value
    $products = "HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Installer\UserData\$sid\Products"
    @(Get-ChildItem -LiteralPath $products -ErrorAction SilentlyContinue |
        ForEach-Object { Get-ItemProperty -LiteralPath (Join-Path $_.PSPath 'InstallProperties') -ErrorAction SilentlyContinue } |
        Where-Object { $_.DisplayName -eq 'Peeper' })
}
function Test-OnlyCandidate($entries) {
    $entries = @($entries)
    $entries.Count -eq 1 -and "$($entries[0].DisplayVersion)" -match "^$([regex]::Escape($CandidateVersion))(\.0)?$"
}
function Get-InstallDir {
    $d = (Get-ItemProperty 'HKCU:\Software\Peeper' -ErrorAction SilentlyContinue).InstallFolder
    if ($d) { $d.TrimEnd('\') } else { $null }
}
function Stop-FolderProcess([string]$dir) {
    Get-Process | Where-Object { $_.Path -and $_.Path.StartsWith("$dir\", [StringComparison]::OrdinalIgnoreCase) } |
        Stop-Process -Force -ErrorAction SilentlyContinue
    Start-Sleep -Seconds 2
}
# Starts peeper.exe for $seconds and reports whether it was still running; stops it either way.
function Test-PeeperRuns([string]$dir, [int]$seconds) {
    $p = Start-Process -FilePath (Join-Path $dir 'peeper.exe') -WorkingDirectory $dir -PassThru
    $null = $p.Handle
    Start-Sleep -Seconds $seconds
    $alive = -not $p.HasExited
    Stop-FolderProcess $dir
    $alive
}
function Get-Leftover([string]$dir) {
    @(if (Test-Path -LiteralPath $dir) { Get-ChildItem -LiteralPath $dir -Recurse -Force |
            ForEach-Object { $_.FullName.Substring($dir.Length + 1) } | Where-Object { $_ -ne 'data' -and -not $_.StartsWith('data\') } })
}
# Machine-wide keys a per-machine install would add: products, uninstall entries, software and Run.
function Get-HklmSnapshot {
    $keys = 'HKLM:\SOFTWARE', 'HKLM:\SOFTWARE\WOW6432Node', 'HKLM:\SOFTWARE\Classes\Installer\Products',
        'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall', 'HKLM:\SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall'
    $names = foreach ($k in $keys) { Get-ChildItem -LiteralPath $k -ErrorAction SilentlyContinue | ForEach-Object { $_.Name } }
    $runs = foreach ($k in 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Run', 'HKLM:\SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Run') {
        $item = Get-Item -LiteralPath $k -ErrorAction SilentlyContinue
        if ($item) { $item.GetValueNames() | ForEach-Object { "$k : $_" } }
    }
    @(@($names) + @($runs) | Sort-Object -Unique)
}

try {
    Log 'start'
    $os = Get-CimInstance Win32_OperatingSystem
    $R.os = "$($os.Caption) build $($os.BuildNumber)"
    $R.candidate_sha256 = (Get-FileHash -LiteralPath $Candidate -Algorithm SHA256).Hash.ToLowerInvariant()
    $R.previous_sha256 = (Get-FileHash -LiteralPath $Previous -Algorithm SHA256).Hash.ToLowerInvariant()
    Log "candidate $($R.candidate_sha256) (host $CandidateSha256), previous $($R.previous_sha256) (host $PreviousSha256)"
    if ($R.candidate_sha256 -ne $CandidateSha256.ToLowerInvariant() -or $R.previous_sha256 -ne $PreviousSha256.ToLowerInvariant()) {
        throw 'an MSI in the Sandbox does not match the SHA-256 the host computed'
    }
} catch {
    $R.script_error = $_.Exception.Message
    Log "error: $($R.script_error)"
}

if (-not $R.script_error) {
    # 1. Upgrade from the previous release.
    $c = New-Case 'upgrade'
    try {
        $code = Invoke-Msiexec "/i `"$Previous`"" 'upgrade-1-previous.log'
        Check $c "install $PreviousVersion" ($code -eq 0) "msiexec exit $code"
        $dir = Get-InstallDir
        Check $c 'install folder' ($dir -eq $defaultDir) "$dir"
        $ran = Test-PeeperRuns $dir 10
        Check $c "$PreviousVersion starts" $ran 'peeper.exe ran 10 s'
        $data = Join-Path $dir 'data'
        New-Item -ItemType Directory -Force -Path $data | Out-Null
        [IO.File]::WriteAllText((Join-Path $data 'matrix-marker.txt'), $PreviousVersion, $utf8)
        $before = @(Get-ChildItem -LiteralPath $data -Recurse -Force | ForEach-Object { $_.FullName.Substring($data.Length + 1) })
        $code = Invoke-Msiexec "/i `"$Candidate`"" 'upgrade-2-candidate.log'
        Check $c "install $CandidateVersion over it" ($code -eq 0) "msiexec exit $code"
        $entries = @(Get-PeeperEntry)
        Check $c 'one Peeper entry with the new version' (Test-OnlyCandidate $entries) `
            ((@($entries | ForEach-Object { $_.DisplayVersion })) -join ', ')
        $exeVersion = (Get-Item -LiteralPath (Join-Path $dir 'peeper.exe')).VersionInfo.ProductVersion
        Check $c 'peeper.exe has the new version' ("$exeVersion" -match "^$([regex]::Escape($CandidateVersion))(\.0)?$") "$exeVersion"
        Check $c 'same install folder' ((Get-InstallDir) -eq $dir) "$(Get-InstallDir)"
        $after = @(Get-ChildItem -LiteralPath $data -Recurse -Force -ErrorAction SilentlyContinue | ForEach-Object { $_.FullName.Substring($data.Length + 1) })
        $lost = @($before | Where-Object { $after -notcontains $_ })
        $marker = Get-Content -LiteralPath (Join-Path $data 'matrix-marker.txt') -Raw -ErrorAction SilentlyContinue
        Check $c 'data\ survives' ($lost.Count -eq 0 -and $marker -eq $PreviousVersion) "$($before.Count) entries before, lost: $($lost -join '; ')"
        Check $c "$CandidateVersion starts" (Test-PeeperRuns $dir 10) 'peeper.exe ran 10 s'
        Complete-Case $c
    } catch { Complete-Case $c $_.Exception.Message }

    # 2. Downgrade refused, then remove the candidate for the next cases.
    $c = New-Case 'downgrade refused'
    try {
        $entries = @(Get-PeeperEntry)
        if (-not (Test-OnlyCandidate $entries)) {
            $c.status = 'SKIP'
            [void]$c.checks.Add([ordered]@{ name = 'candidate installed'; pass = $false; detail = "the upgrade case left no candidate install: $((@($entries | ForEach-Object { $_.DisplayVersion })) -join ', ')" })
            throw 'no candidate install'
        }
        Check $c 'candidate installed' $true 'from the upgrade case'
        $code = Invoke-Msiexec "/i `"$Previous`"" 'downgrade.log'
        Check $c 'msiexec exits 1603' ($code -eq 1603) "msiexec exit $code"
        $hasMessage = (Read-MsiLog (Join-Path $Out 'downgrade.log')).Contains($newerMessage)
        Check $c 'newer-version message' $hasMessage $(if ($hasMessage) { $newerMessage } else { 'not in downgrade.log' })
        $entries = @(Get-PeeperEntry)
        Check $c 'candidate still installed' (Test-OnlyCandidate $entries) `
            ((@($entries | ForEach-Object { $_.DisplayVersion })) -join ', ')
        Complete-Case $c
    } catch { Complete-Case $c $_.Exception.Message }
    $dir = Get-InstallDir
    if ($dir) { Stop-FolderProcess $dir }
    $code = Invoke-Msiexec "/x `"$Candidate`"" 'uninstall-candidate.log'
    $dirty = @(Get-PeeperEntry).Count
    Log "uninstall after upgrade and downgrade: msiexec exit $code; Peeper entries left: $dirty; files left besides data\: $((Get-Leftover $defaultDir).Count)"
    # Cases 3 and 4 need a box without Peeper; a leftover install would make them test the wrong thing.
    $clean = $dirty -eq 0

    # 3. Another drive: a VHD attached with diskpart.
    $c = New-Case 'other drive'
    $vhd = 'C:\matrix-drive.vhdx'
    try {
        if (-not $clean) { Check $c 'Peeper removed before this case' $false "$dirty Peeper entries left after the uninstall" }
        $letter = @(68..90 | ForEach-Object { [string][char]$_ } | Where-Object { -not (Test-Path "$($_):\") })[0]
        if (-not $letter) {
            $c.status = 'SKIP'
            [void]$c.checks.Add([ordered]@{ name = 'second drive'; pass = $false; detail = 'no free drive letter D-Z' })
            throw 'no free drive letter'
        }
        $dp = Join-Path $env:TEMP 'matrix-diskpart.txt'
        Set-Content -LiteralPath $dp -Encoding ASCII -Value @("create vdisk file=`"$vhd`" maximum=2048 type=expandable",
            "select vdisk file=`"$vhd`"", 'attach vdisk', 'create partition primary', 'format fs=ntfs quick label=Matrix', "assign letter=$letter")
        $dpOut = (& diskpart.exe /s $dp 2>&1) -join ' '
        if (-not (Test-Path "$($letter):\")) {
            $c.status = 'SKIP'
            [void]$c.checks.Add([ordered]@{ name = 'second drive'; pass = $false; detail = "diskpart could not attach a VHD: $(($dpOut -replace '\s+', ' ') -replace '^(.{300}).*', '$1')" })
            throw 'no second drive'
        }
        Check $c 'second drive' $true "VHD attached as $($letter):"
        $target = "$($letter):\Peeper"
        $code = Invoke-Msiexec "/i `"$Candidate`" INSTALLFOLDER=`"$target\`"" 'other-drive-install.log'
        Check $c "install to $target" ($code -eq 0) "msiexec exit $code"
        Check $c 'install folder saved' ((Get-InstallDir) -eq $target) "$(Get-InstallDir)"
        Check $c 'files on that drive' (Test-Path -LiteralPath (Join-Path $target 'peeper.exe')) "$((Get-ChildItem -LiteralPath $target -Recurse -File).Count) files"
        Check $c 'nothing in the default folder' (-not (Test-Path -LiteralPath (Join-Path $defaultDir 'peeper.exe'))) $defaultDir
        Check $c 'peeper.exe starts there' (Test-PeeperRuns $target 10) 'ran 10 s'
        $code = Invoke-Msiexec "/x `"$Candidate`"" 'other-drive-uninstall.log'
        Check $c 'uninstall' ($code -eq 0) "msiexec exit $code"
        $left = @(Get-Leftover $target)
        Check $c 'only data\ left' ($left.Count -eq 0) (($left | Select-Object -First 5) -join '; ')
        Complete-Case $c
    } catch { Complete-Case $c $_.Exception.Message }
    if (Test-Path -LiteralPath $vhd) {
        Set-Content -LiteralPath $dp -Encoding ASCII -Value @("select vdisk file=`"$vhd`"", 'detach vdisk')
        & diskpart.exe /s $dp | Out-Null
    }

    # 4. A standard user installs and uninstalls without elevation and without machine-wide keys.
    $c = New-Case 'standard user'
    try {
        if (-not $clean) { Check $c 'Peeper removed before this case' $false "$dirty Peeper entries left after the uninstall" }
        $user = 'matrixuser'
        $pw = 'Aa1!' + [guid]::NewGuid().ToString('N')
        $secure = ConvertTo-SecureString $pw -AsPlainText -Force
        New-LocalUser -Name $user -Password $secure -PasswordNeverExpires -ErrorAction Stop | Out-Null
        Add-LocalGroupMember -Group 'Users' -Member $user -ErrorAction SilentlyContinue
        $admins = @(Get-LocalGroupMember -Group 'Administrators' | Where-Object { $_.Name -like "*\$user" })
        Check $c 'user is not an admin' ($admins.Count -eq 0) "$user in Users only"
        $cred = New-Object System.Management.Automation.PSCredential ($user, $secure)
        # The user reads the MSI and writes the log in a folder it can reach.
        $script:userDir = 'C:\Users\Public\matrix'
        New-Item -ItemType Directory -Force -Path $script:userDir | Out-Null
        $userMsi = Join-Path $script:userDir (Split-Path -Leaf $Candidate)
        Copy-Item -LiteralPath $Candidate -Destination $userMsi -Force
        $hklmBefore = Get-HklmSnapshot
        $code = Invoke-Msiexec "/i `"$userMsi`"" 'standard-user-install.log' $cred
        Check $c 'install as standard user (/qn, no elevation)' ($code -eq 0) "msiexec exit $code"
        $text = Read-MsiLog (Join-Path $Out 'standard-user-install.log')
        $perMachine = $text -match 'Property\([SC]\): ALLUSERS = 1'
        Check $c 'per-user install' ($text.Contains('Installation completed successfully') -and -not $perMachine) $(if ($perMachine) { 'ALLUSERS = 1 in the log' } else { 'ALLUSERS not 1' })
        $userExe = "C:\Users\$user\AppData\Local\Programs\Peeper\peeper.exe"
        Check $c "files in the user's profile" (Test-Path -LiteralPath $userExe) $userExe
        # Registry ops from the package's own tables: RegOpenKey Root -2147483646 is HKLM.
        $hklmOps = @([regex]::Matches($text, 'Executing op: RegOpenKey\(Root=-2147483646,[^)]*\)') | ForEach-Object { $_.Value })
        Check $c 'package writes no HKLM values' ($hklmOps.Count -eq 0) $(if ($hklmOps.Count) { ($hklmOps | Select-Object -First 3) -join '; ' } else { 'all RegOpenKey ops are HKCU' })
        # Windows Installer itself registers every product, per-user ones too, under Uninstall\<ProductCode>;
        # that one key is expected, anything else is not.
        $productCode = if ($text -match 'Property\(S\): ProductCode = (\{[0-9A-F-]+\})') { $Matches[1] } else { '' }
        $arpKey = "HKEY_LOCAL_MACHINE\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\$productCode"
        $hklmNew = @((Get-HklmSnapshot) | Where-Object { $hklmBefore -notcontains $_ -and $_ -ne $arpKey })
        Check $c 'no other new HKLM keys' ($hklmNew.Count -eq 0) $(if ($hklmNew.Count) { ($hklmNew | Select-Object -First 5) -join '; ' } else { "$($hklmBefore.Count) keys and Run values unchanged besides the Windows Installer entry Uninstall\$productCode" })
        $code = Invoke-Msiexec "/x `"$userMsi`"" 'standard-user-uninstall.log' $cred
        Check $c 'uninstall as standard user' ($code -eq 0) "msiexec exit $code"
        $left = @(Get-Leftover (Split-Path -Parent $userExe))
        Check $c 'only data\ left' ($left.Count -eq 0) (($left | Select-Object -First 5) -join '; ')
        Complete-Case $c
    } catch { Complete-Case $c $_.Exception.Message }
}

try {
    if ($R.script_error) {
        foreach ($n in 'upgrade', 'downgrade refused', 'other drive', 'standard user') { $c = New-Case $n; Complete-Case $c "not run: $($R.script_error)" }
    }
} finally {
    $R.cases = @($cases.ToArray() | ForEach-Object { [ordered]@{ name = $_.name; status = $_.status; detail = $_.detail; checks = $_.checks.ToArray() } })
    $R.pass = $cases.Count -eq 4 -and @($cases | Where-Object { $_.status -ne 'PASS' }).Count -eq 0
    $R.finished = Get-Date -Format 's'
    $md = @("# Peeper MSI install matrix: $(if ($R.pass) { 'PASS' } else { 'FAIL' })", '',
        "Candidate: $($R.candidate) ($CandidateVersion)  ", "Previous: $($R.previous) ($PreviousVersion)  ", "Windows: $($R.os)", '',
        '| Case | Result | Detail |', '|---|---|---|')
    $md += @($R.cases | ForEach-Object { '| {0} | {1} | {2} |' -f $_.name, $_.status, ($_.detail -replace '\|', '/') })
    $md += @('', 'Only PASS in every case passes; SKIP counts as a failure unless the owner accepts it.', '', '## Log', '', '```') + $log.ToArray() + @('```', '')
    Write-Utf8 'result.md' ($md -join "`n")
    Write-Utf8 'result.json' ($R | ConvertTo-Json -Depth 6)
    if ($Shutdown) { shutdown.exe /s /t 5 /f }
}
