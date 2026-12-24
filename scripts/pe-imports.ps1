# Dot-source this file. It reads the DLL imports of Windows exe/dll files without dumpbin, so it
# runs the same on a dev PC and a CI runner. installer.ps1 uses Assert-CamDeckShippedImports to stop
# an MSI that would fail on a clean Windows with "VCRUNTIME140.dll was not found".
# Runs under Windows PowerShell 5.1 and pwsh 7.

# Visual C++ runtime DLLs: Microsoft files that a clean Windows does not have (they come with the
# VC++ Redistributable). msvcrt.dll is Windows' own and does not match.
$script:camdeckVcRuntime = '^(vcruntime\d|msvcp\d|msvcr\d|concrt\d|vccorlib\d|vcomp\d|mfc\d|atl\d|ucrtbased)'

# Returns @{ Machine = <COFF machine, 0x8664 x64 / 0x14c x86>; Dlls = <imported and delay-loaded DLL names> }.
function Get-CamDeckPeImports([string]$Path) {
    $b = [IO.File]::ReadAllBytes($Path)
    $u16 = { param($o) [BitConverter]::ToUInt16($b, $o) }
    $u32 = { param($o) [BitConverter]::ToUInt32($b, $o) }
    $pe = [int](& $u32 0x3C)
    if ($b.Length -lt $pe + 24 -or (& $u32 $pe) -ne 0x4550) { throw "$Path is not a PE file" }
    $coff = $pe + 4
    $machine = & $u16 $coff
    $sectionCount = & $u16 ($coff + 2)
    $opt = $coff + 20
    $dataDirs = $opt + $(if ((& $u16 $opt) -eq 0x20b) { 112 } else { 96 })
    $sectionTable = $opt + (& $u16 ($coff + 16))
    $sections = foreach ($i in 0..($sectionCount - 1)) {
        $s = $sectionTable + 40 * $i
        @{ Va = (& $u32 ($s + 12)); Size = [Math]::Max((& $u32 ($s + 8)), (& $u32 ($s + 16))); Raw = (& $u32 ($s + 20)) }
    }
    $toOffset = {
        param($rva)
        foreach ($s in $sections) {
            if ($rva -ge $s.Va -and $rva -lt $s.Va + $s.Size) { return [int]($rva - $s.Va + $s.Raw) }
        }
        throw "$Path`: RVA $rva is outside every section"
    }
    $readName = {
        param($rva)
        $start = & $toOffset $rva
        $end = [Array]::IndexOf($b, [byte]0, $start)
        [Text.Encoding]::ASCII.GetString($b, $start, $end - $start)
    }
    $dlls = New-Object System.Collections.Generic.List[string]
    # Data directory 1 = import table (20-byte entries, name RVA at +12);
    # 13 = delay-load table (32-byte entries, name RVA at +4). Both end with a zero name.
    foreach ($dir in @(@{ Index = 1; Entry = 20; Name = 12 }, @{ Index = 13; Entry = 32; Name = 4 })) {
        $rva = & $u32 ($dataDirs + 8 * $dir.Index)
        if ($rva -eq 0) { continue }
        $at = & $toOffset $rva
        while ($true) {
            $nameRva = & $u32 ($at + $dir.Name)
            if ($nameRva -eq 0) { break }
            $dlls.Add((& $readName $nameRva))
            $at += $dir.Entry
        }
    }
    return @{ Machine = $machine; Dlls = $dlls.ToArray() }
}

# True when Windows itself provides the DLL: an API set name, or a Microsoft file in the system
# folder that matches the binary's bitness and is not a Visual C++ runtime.
function Test-CamDeckWindowsDll([string]$Name, [int]$Machine) {
    $n = $Name.ToLowerInvariant()
    if ($n -match '^(api|ext)-ms-') { return $true }
    if ($n -match $script:camdeckVcRuntime) { return $false }
    $sysDir = [Environment]::GetFolderPath($(if ($Machine -eq 0x14c) { 'SystemX86' } else { 'System' }))
    $file = Join-Path $sysDir $Name
    if (-not (Test-Path -LiteralPath $file -PathType Leaf)) { return $false }
    return [string](Get-Item -LiteralPath $file).VersionInfo.CompanyName -like 'Microsoft*'
}

# Throws when an exe or dll under $Root imports a DLL that is neither Windows' own nor shipped in
# the same folder (where Windows looks first). Prints one line per binary.
function Assert-CamDeckShippedImports([string]$Root) {
    $problems = @()
    # $rel below cuts $Root off each file's full path, so $Root must be spelled the same way: a CI
    # runner's temp folder arrives as the 8.3 name C:\Users\RUNNER~1.
    $Root = (Get-Item -LiteralPath $Root).FullName
    $binaries = Get-ChildItem -LiteralPath $Root -Recurse -File | Where-Object { $_.Extension -in '.exe', '.dll' }
    foreach ($f in $binaries) {
        $imports = Get-CamDeckPeImports $f.FullName
        $missing = @($imports.Dlls | Sort-Object -Unique | Where-Object {
            -not (Test-Path -LiteralPath (Join-Path $f.DirectoryName $_) -PathType Leaf) -and
            -not (Test-CamDeckWindowsDll $_ $imports.Machine)
        })
        $rel = $f.FullName.Substring($Root.TrimEnd('\').Length + 1)
        if ($missing) {
            $problems += "  $rel needs $($missing -join ', ')"
        } else {
            Write-Host "  imports ok: $rel"
        }
    }
    if ($problems) {
        throw ("shipped binaries import DLLs that a clean Windows does not have and the MSI does not ship " +
            "(link with the static CRT, see .cargo/config.toml, or ship the DLL):`n" + ($problems -join "`n"))
    }
}
