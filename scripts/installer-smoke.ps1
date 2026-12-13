# Smoke test for the Peeper MSI. It installs silently into a scratch folder, checks the result,
# uninstalls, and checks that nothing is left behind except a data folder the test planted.
# Before that it checks, without installing, that the default folder is %LOCALAPPDATA%\Programs\Peeper.
#   - files: peeper.exe, peeper.mcpb (the Claude Desktop extension; peeper-mcp.exe must be absent),
#     the FFmpeg DLLs, bridges\ezviz, bridges\imou, models\yolox_nano.onnx, THIRD_PARTY_NOTICES.md
#   - Start Menu shortcut with AppUserModelID "Peeper"; no desktop shortcut by default
#   - an "Apps & features" entry named Peeper with the right version, whose InstallLocation and
#     HKCU\Software\Peeper\InstallFolder name the install folder
#   - the in-app update (the helper's msiexec command line, a package with a bumped version) and
#     then a manual major upgrade without INSTALLFOLDER (bumped again) each replace the product,
#     install the new version into the same custom folder, not the default one, and keep data\
#     (ADR-0039)
#   - uninstall removes the files, shortcut, entry, HKCU\Software\Peeper and the Run value
#     HKCU\...\Run\Peeper (the app's "Start Peeper when I sign in") but keeps data\
# It never starts peeper.exe and never touches a Peeper or CamDeck the owner already runs.
# Usage: scripts\installer-smoke.ps1 [-Msi <path>] [-InstallDir <scratch dir>]
# The default scratch dir is E:\tmp\peeper-msi-smoke, or <TEMP>\peeper-msi-smoke when CAMDECK_CI=1.
param(
    [string]$Msi,
    [string]$InstallDir = $(if ($env:CAMDECK_CI -eq '1') { Join-Path ([IO.Path]::GetTempPath()) 'peeper-msi-smoke' } else { 'E:\tmp\peeper-msi-smoke' })
)
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'env.ps1')

$version = (Select-String -LiteralPath (Join-Path $camdeckRepo 'Cargo.toml') -Pattern '^version\s*=\s*"([^"]+)"' |
    Select-Object -First 1).Matches[0].Groups[1].Value
if (-not $Msi) { $Msi = Join-Path $env:CARGO_TARGET_DIR "dist\Peeper-$version-x64.msi" }
if (-not (Test-Path -LiteralPath $Msi -PathType Leaf)) { throw "missing $Msi; run scripts\installer.ps1 first" }
$Msi = (Resolve-Path -LiteralPath $Msi).Path

# Per-user MSI products are not listed under HKCU\...\Uninstall, so ask Windows Installer for the
# products that share the package's UpgradeCode (installer\peeper.wxs).
$upgradeCode = '{3B8E6C1A-52D4-4F0B-9A7E-6D2C1F48B930}'
$msiApi = New-Object -ComObject WindowsInstaller.Installer
function Get-ArpEntry {
    foreach ($code in @($msiApi.RelatedProducts($upgradeCode))) {
        [pscustomobject]@{
            ProductCode = $code
            DisplayName = $msiApi.ProductInfo($code, 'ProductName')
            DisplayVersion = $msiApi.ProductInfo($code, 'VersionString')
            Publisher = $msiApi.ProductInfo($code, 'Publisher')
            InstallLocation = $msiApi.ProductInfo($code, 'InstallLocation')
        }
    }
}
if (Get-ArpEntry) { throw 'a Peeper MSI is already installed for this user; uninstall it before the smoke test' }
if (Test-Path -LiteralPath $InstallDir) { throw "$InstallDir already exists; pick an empty scratch dir" }

$startMenuLnk = Join-Path ([Environment]::GetFolderPath('Programs')) 'Peeper.lnk'
$desktopLnk = Join-Path ([Environment]::GetFolderPath('Desktop')) 'Peeper.lnk'
$runKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
$runBackup = (Get-ItemProperty -LiteralPath $runKey -Name 'Peeper' -ErrorAction SilentlyContinue).Peeper
# One verbose msiexec log per step, so a failed upgrade is not overwritten by the uninstall.
$log = Join-Path $env:CARGO_TARGET_DIR 'dist\installer-smoke.log'
$upgradeLog = Join-Path $env:CARGO_TARGET_DIR 'dist\installer-smoke-upgrade.log'
$uninstallLog = Join-Path $env:CARGO_TARGET_DIR 'dist\installer-smoke-uninstall.log'
$failures = [System.Collections.Generic.List[string]]::new()
function Check([bool]$Ok, [string]$What) {
    if ($Ok) { Write-Host "  ok    $What" } else { Write-Host "  FAIL  $What"; $failures.Add($What) }
}

function Invoke-Msiexec([string[]]$MsiArgs) {
    $p = Start-Process -FilePath 'msiexec.exe' -ArgumentList $MsiArgs -Wait -PassThru
    return $p.ExitCode
}

# The upgrade packages are copies of the MSI with a newer ProductVersion and a new ProductCode
# and PackageCode, standing in for the next releases.
$helperMsi = Join-Path (Split-Path $log) 'installer-smoke-helper.msi'
$helperLog = Join-Path $env:CARGO_TARGET_DIR 'dist\installer-smoke-helper.log'
$upgradeMsi = Join-Path (Split-Path $log) 'installer-smoke-upgrade.msi'

function Get-BumpedVersion([string]$Version, [int]$By) {
    $v = [version]$Version
    return '{0}.{1}.{2}' -f $v.Major, $v.Minor, ($v.Build + $By)
}

# Copies the MSI to $Path with ProductVersion $Version and new codes; returns the ProductCode.
# MajorUpgrade bakes the build's version into the Upgrade table (VersionMax of the upgrade row,
# VersionMin of the downgrade row), so those move too; otherwise a later copy sees an earlier
# copy as a newer version. They are key columns, so the rows are deleted and inserted again.
# COM calls are voided so the function returns only the code.
function New-UpgradeMsi([string]$Path, [string]$Version) {
    Copy-Item -LiteralPath $Msi -Destination $Path -Force
    $db = $msiApi.OpenDatabase($Path, 1)
    $newCode = '{' + [guid]::NewGuid().ToString().ToUpper() + '}'
    function Invoke-Sql([string]$Query, $Params) {
        $view = $db.OpenView($Query)
        if ($Params) { [void]$view.Execute($Params) } else { [void]$view.Execute() }
        $rows = if ($Query -like 'SELECT*') { @(while ($r = $view.Fetch()) { $r }) } else { @() }
        [void]$view.Close()
        [void][Runtime.InteropServices.Marshal]::ReleaseComObject($view)
        return , $rows
    }
    $columns = '`UpgradeCode`, `VersionMin`, `VersionMax`, `Language`, `Attributes`, `Remove`, `ActionProperty`'
    $upgradeRows = Invoke-Sql "SELECT $columns FROM ``Upgrade``"
    [void](Invoke-Sql 'DELETE FROM `Upgrade`')
    foreach ($row in $upgradeRows) {
        foreach ($field in 2, 3) {
            if ($row.StringData($field) -eq $script:version) {
                [void][System.__ComObject].InvokeMember('StringData', 'SetProperty', $null, $row, @($field, $Version))
            }
        }
        [void](Invoke-Sql "INSERT INTO ``Upgrade`` ($columns) VALUES (?, ?, ?, ?, ?, ?, ?)" $row)
    }
    [void](Invoke-Sql "UPDATE ``Property`` SET ``Value`` = '$newCode' WHERE ``Property`` = 'ProductCode'")
    [void](Invoke-Sql "UPDATE ``Property`` SET ``Value`` = '$Version' WHERE ``Property`` = 'ProductVersion'")
    $info = $db.SummaryInformation(1)
    [void][System.__ComObject].InvokeMember('Property', 'SetProperty', $null, $info, @(9, ('{' + [guid]::NewGuid().ToString().ToUpper() + '}')))
    [void]$info.Persist()
    [void]$db.Commit()
    [void][Runtime.InteropServices.Marshal]::ReleaseComObject($info)
    [void][Runtime.InteropServices.Marshal]::ReleaseComObject($db)
    return $newCode
}

# With no INSTALLFOLDER given and no saved folder, the default must be the user's own programs
# folder: a user without admin rights cannot write C:\Program Files. Resolved without installing,
# once per sequence (InstallExecuteSequence is what /qn and the in-app updater run); AppSearch is
# skipped so a folder saved on this PC does not hide the default.
function Get-DefaultInstallFolder([string]$Path, [string]$Sequence) {
    $release = { param($o) if ($o) { [void][Runtime.InteropServices.Marshal]::FinalReleaseComObject($o) } }
    $installer = New-Object -ComObject WindowsInstaller.Installer
    $db = $null; $view = $null; $session = $null
    try {
        $db = $installer.OpenDatabase($Path, 0)
        $view = $db.OpenView("SELECT ``Action``, ``Condition`` FROM ``$Sequence`` ORDER BY ``Sequence``")
        [void]$view.Execute()
        $steps = @()
        while ($row = $view.Fetch()) {
            $steps += , @($row.StringData(1), $row.StringData(2))
            & $release $row
        }
        [void]$view.Close()
        & $release $view; $view = $null
        & $release $db; $db = $null
        [GC]::Collect(); [GC]::WaitForPendingFinalizers()
        $installer.UILevel = 2
        $session = $installer.OpenPackage($Path, 1)
        foreach ($step in $steps) {
            $action, $condition = $step
            if ($action -notin 'SetINSTALLFOLDER', 'SetDefaultInstallFolder', 'CostInitialize', 'FileCost', 'CostFinalize') { continue }
            if ($condition -and $session.EvaluateCondition($condition) -ne 1) { continue }
            [void]$session.DoAction($action)
            # Folders are fixed at CostFinalize; a folder set after it would not reach the install.
            if ($action -eq 'CostFinalize') { break }
        }
        return $session.Property('INSTALLFOLDER')
    } finally {
        & $release $session; & $release $view; & $release $db; & $release $installer
    }
}
$expectedDefault = Join-Path ([Environment]::GetFolderPath('LocalApplicationData')) 'Programs\Peeper'
foreach ($sequence in 'InstallUISequence', 'InstallExecuteSequence') {
    $resolvedDefault = Get-DefaultInstallFolder $Msi $sequence
    Check ($resolvedDefault.TrimEnd('\') -ieq $expectedDefault) "$sequence default folder is $expectedDefault (got '$resolvedDefault')"
}

Write-Host "install $Msi -> $InstallDir"
$code = Invoke-Msiexec @('/i', "`"$Msi`"", '/qn', '/norestart', "INSTALLFOLDER=`"$InstallDir\`"", '/l*v', "`"$log`"")
Check ($code -eq 0) "msiexec /i exit code 0 (got $code, log $log)"

try {
    foreach ($f in 'peeper.exe', 'peeper-stitch.exe', 'peeper.mcpb', 'THIRD_PARTY_NOTICES.md', 'bridges\ezviz\bridge.toml',
        'bridges\ezviz\camdeck-bridge-ezviz.exe', 'bridges\ezviz\ezviz-cas.exe',
        'bridges\imou\bridge.toml', 'bridges\imou\camdeck-bridge-imou.exe', 'models\yolox_nano.onnx') {
        Check (Test-Path -LiteralPath (Join-Path $InstallDir $f) -PathType Leaf) "installed $f"
    }
    # The MCP server runs inside peeper.exe now (ADR-0047); the helper program must not come back.
    Check (-not (Test-Path -LiteralPath (Join-Path $InstallDir 'peeper-mcp.exe'))) 'peeper-mcp.exe is not installed'
    foreach ($prefix in 'avcodec-', 'avdevice-', 'avfilter-', 'avformat-', 'avutil-', 'swresample-', 'swscale-') {
        Check ([bool](Get-ChildItem -LiteralPath $InstallDir -Filter "$prefix*.dll" -File -ErrorAction SilentlyContinue)) "installed $prefix*.dll"
    }
    Check (-not (Test-Path -LiteralPath (Join-Path $InstallDir 'data'))) 'no data folder shipped'

    Check (Test-Path -LiteralPath $startMenuLnk -PathType Leaf) "Start Menu shortcut $startMenuLnk"
    if (Test-Path -LiteralPath $startMenuLnk) {
        $target = (New-Object -ComObject WScript.Shell).CreateShortcut($startMenuLnk).TargetPath
        Check ($target -ieq (Join-Path $InstallDir 'peeper.exe')) "shortcut target is peeper.exe (got $target)"
        $shell = New-Object -ComObject Shell.Application
        $item = $shell.Namespace((Split-Path $startMenuLnk)).ParseName((Split-Path $startMenuLnk -Leaf))
        $aumid = $item.ExtendedProperty('System.AppUserModel.ID')
        Check ($aumid -eq 'Peeper') "shortcut AppUserModelID is Peeper (got '$aumid')"
    }
    Check (-not (Test-Path -LiteralPath $desktopLnk)) 'no desktop shortcut by default'

    $arp = Get-ArpEntry
    Check ([bool]$arp) 'Apps & features entry Peeper'
    if ($arp) {
        Check ($arp.DisplayName -eq 'Peeper') "entry name Peeper (got $($arp.DisplayName))"
        Check ($arp.DisplayVersion -eq $version) "entry version $version (got $($arp.DisplayVersion))"
        Check ($arp.Publisher -eq 'Peeper') "entry publisher Peeper (got $($arp.Publisher))"
    }

    # Plant the Run value the app writes when the user turns on start-at-sign-in. The path is a
    # fake: nothing ever starts it, and uninstall must remove it.
    Set-ItemProperty -LiteralPath $runKey -Name 'Peeper' -Value ('"{0}\peeper.exe"' -f $InstallDir) -Type String

    # The app creates data\ next to peeper.exe at runtime; uninstall must leave it alone.
    $data = Join-Path $InstallDir 'data'
    New-Item -ItemType Directory -Force -Path $data | Out-Null
    Set-Content -LiteralPath (Join-Path $data 'keep.txt') -Value 'smoke' -Encoding ascii

    # The folder is remembered for upgrades.
    $saved = (Get-ItemProperty -LiteralPath 'HKCU:\Software\Peeper' -Name 'InstallFolder' -ErrorAction SilentlyContinue).InstallFolder
    Check ($saved -and $saved.TrimEnd('\') -ieq $InstallDir.TrimEnd('\')) "InstallFolder saved (got '$saved')"
    if ($arp) {
        Check ($arp.InstallLocation.TrimEnd('\') -ieq $InstallDir.TrimEnd('\')) "InstallLocation is the folder (got '$($arp.InstallLocation)')"
    }

    $defaultDir = Join-Path ([Environment]::GetFolderPath('LocalApplicationData')) 'Programs\Peeper'
    $defaultExisted = Test-Path -LiteralPath $defaultDir
    function Test-Upgrade([string]$What, [string]$NewCode, [string]$NewVersion, [string]$UpgradeLog, [int]$Code) {
        Check ($Code -eq 0) "$What exit code 0 (got $Code, log $UpgradeLog)"
        $after = @(Get-ArpEntry)
        Check ($after.Count -eq 1 -and $after[0].ProductCode -eq $NewCode) "$What replaced the old product ($($after.ProductCode -join ', '))"
        Check ($after.Count -eq 1 -and $after[0].DisplayVersion -eq $NewVersion) "$What installed version $NewVersion (got $($after.DisplayVersion -join ', '))"
        Check (Test-Path -LiteralPath (Join-Path $InstallDir 'peeper.exe') -PathType Leaf) "$What kept the custom folder"
        Check (Test-Path -LiteralPath (Join-Path $InstallDir 'peeper.mcpb') -PathType Leaf) "$What installed peeper.mcpb"
        Check (-not (Test-Path -LiteralPath (Join-Path $InstallDir 'peeper-mcp.exe'))) "$What left no peeper-mcp.exe"
        if (-not $defaultExisted) {
            Check (-not (Test-Path -LiteralPath (Join-Path $defaultDir 'peeper.exe'))) "$What did not install into $defaultDir"
        }
        Check ((Get-Content -LiteralPath (Join-Path $data 'keep.txt') -ErrorAction SilentlyContinue) -eq 'smoke') "$What kept data\keep.txt"
    }

    # 1. The in-app update: the helper's exact command line (ADR-0039), run by the absolute
    # msiexec path, with INSTALLFOLDER quoted and its trailing backslash stripped.
    $helperVersion = Get-BumpedVersion $version 1
    $helperCode = New-UpgradeMsi $helperMsi $helperVersion
    $msiexecExe = Join-Path ([Environment]::SystemDirectory) 'msiexec.exe'
    $helperArgs = '/i "{0}" /qn /norestart /l*v "{1}" INSTALLFOLDER="{2}"' -f $helperMsi, $helperLog, $InstallDir.TrimEnd('\')
    Write-Host "update $helperMsi ($helperVersion) as the helper does: $msiexecExe $helperArgs"
    $code = (Start-Process -FilePath $msiexecExe -ArgumentList $helperArgs -Wait -PassThru).ExitCode
    Test-Upgrade 'helper update' $helperCode $helperVersion $helperLog $code

    # 2. A manual upgrade without INSTALLFOLDER on the command line, the way a user runs a newer
    # MSI: the remembered folder must win.
    $upgradeVersion = Get-BumpedVersion $version 2
    $manualCode = New-UpgradeMsi $upgradeMsi $upgradeVersion
    Write-Host "upgrade $upgradeMsi ($upgradeVersion, no INSTALLFOLDER)"
    $code = Invoke-Msiexec @('/i', "`"$upgradeMsi`"", '/qn', '/norestart', '/l*v', "`"$upgradeLog`"")
    Test-Upgrade 'manual upgrade' $manualCode $upgradeVersion $upgradeLog $code
} finally {
    $arp = Get-ArpEntry
    if ($arp) {
        Write-Host 'uninstall'
        $code = Invoke-Msiexec @('/x', $arp.ProductCode, '/qn', '/norestart', '/l*v', "`"$uninstallLog`"")
        Check ($code -eq 0) "msiexec /x exit code 0 (got $code, log $uninstallLog)"
    }
}

Check (-not (Get-ArpEntry)) 'Apps & features entry removed'
Check (-not (Test-Path -LiteralPath $startMenuLnk)) 'Start Menu shortcut removed'
Check (-not (Test-Path -LiteralPath 'HKCU:\Software\Peeper')) 'HKCU\Software\Peeper removed'
Check ($null -eq (Get-ItemProperty -LiteralPath $runKey -Name 'Peeper' -ErrorAction SilentlyContinue)) 'Run value Peeper removed'
if ($runBackup) { Set-ItemProperty -LiteralPath $runKey -Name 'Peeper' -Value $runBackup -Type String }
Check (Test-Path -LiteralPath (Join-Path $InstallDir 'data\keep.txt')) 'data folder kept'
$left = @(Get-ChildItem -LiteralPath $InstallDir -Recurse -Force -ErrorAction SilentlyContinue |
    Where-Object { $_.FullName -notlike (Join-Path $InstallDir 'data*') })
Check ($left.Count -eq 0) "no installed files left ($($left.Count) found: $($left.FullName -join ', '))"

Remove-Item -LiteralPath $InstallDir -Recurse -Force -ErrorAction SilentlyContinue
Remove-Item -LiteralPath $helperMsi, $upgradeMsi -Force -ErrorAction SilentlyContinue
if ($failures.Count -gt 0) {
    Write-Host "installer smoke: $($failures.Count) check(s) failed; logs kept in $(Split-Path $log)"
    exit 1
}
Remove-Item -LiteralPath $log, $helperLog, $upgradeLog, $uninstallLog -Force -ErrorAction SilentlyContinue
Write-Host 'installer smoke: all checks passed'
