# Cloud-sync build guard for installer.ps1, in its own file so tests can call it without a build.
# peeper.exe has cloud sync only if PEEPER_SYNC_URL and PEEPER_SYNC_ANON_KEY were set when it was
# compiled (src\camdeck-app\src\cloud\config.rs). Without them the MSI installs fine but shows
# "Local mode", with no Google sign-in. Never prints the values.

# Fails when either value would make the app drop sync. The checks mirror SyncConfig::new:
# an https:// URL that is only host[:port] (one trailing slash allowed), and a key of 1 to 4096
# printable ASCII characters without spaces. -NoSync skips them and warns instead.
function Assert-CamDeckSyncBuild([switch]$NoSync) {
    if ($NoSync) {
        Write-Host 'WARNING: -NoSync: this MSI is built without cloud sync (Local mode only); do not ship it.'
        return
    }
    $problems = @()
    $url = "$env:PEEPER_SYNC_URL".Trim()
    if (-not $url) {
        $problems += 'PEEPER_SYNC_URL is empty'
    } elseif (-not (Test-CamDeckSyncUrl $url)) {
        $problems += 'PEEPER_SYNC_URL is not a valid https://<host> URL'
    }
    $key = "$env:PEEPER_SYNC_ANON_KEY".Trim()
    if (-not $key) {
        $problems += 'PEEPER_SYNC_ANON_KEY is empty'
    } elseif ($key -cnotmatch '^[\x21-\x7E]{1,4096}\z') {
        $problems += 'PEEPER_SYNC_ANON_KEY is not a valid key (1 to 4096 printable characters, no spaces)'
    }
    if ($problems) {
        throw ("this MSI would ship without cloud sync: " + ($problems -join '; ') +
            '. Set both variables (docs\sync-setup.md, step 6), or pass -NoSync to build without sync.')
    }
}

function Test-CamDeckSyncUrl([string]$Url) {
    if (-not $Url.StartsWith('https://', [StringComparison]::Ordinal)) { return $false }
    $authority = $Url.Substring('https://'.Length)
    if ($authority.EndsWith('/')) { $authority = $authority.Substring(0, $authority.Length - 1) }
    if ($authority -cnotmatch '^(?<host>[A-Za-z0-9.-]+)(:(?<port>[0-9]{1,5}))?\z') { return $false }
    $h = $Matches['host']
    if ($h.StartsWith('.') -or $h.StartsWith('-') -or $h.EndsWith('.')) { return $false }
    if ($Matches['port'] -and (([int]$Matches['port'] -lt 1) -or ([int]$Matches['port'] -gt 65535))) { return $false }
    return $true
}
