# Bridge discovery for the scripts (ADR-0018): a bridge is a workspace package whose directory
# holds a bridge.toml. Nothing here names a vendor. Dot-source after env.ps1.
# Windows PowerShell 5.1 syntax.
#
# Per bridge crate:
#   bridge.toml              the manifest shipped next to the exe (`id` and `exec` are read here)
#   fixtures\fake.json       the fake-account fixture the conformance runner logs in with
#   Cargo.toml, optional     extra exes built from their own workspace and shipped alongside:
#     [package.metadata.camdeck]
#     helpers = [{ manifest = "../../helpers/x/Cargo.toml", target = "<triple>", exe = "x.exe" }]

function Get-TomlString([string]$Path, [string]$Key) {
    $hit = Select-String -LiteralPath $Path -Pattern ('^\s*' + $Key + '\s*=\s*"([^"]+)"') | Select-Object -First 1
    if (-not $hit) { throw "$Path has no $Key = `"...`"" }
    return $hit.Matches[0].Groups[1].Value
}

function Get-CamDeckBridges {
    $prev = $ErrorActionPreference
    $ErrorActionPreference = 'Continue'
    try {
        $global:LASTEXITCODE = 0
        $json = & cargo metadata --format-version 1 --no-deps 2>$null
        if ($LASTEXITCODE -ne 0) { throw "cargo metadata failed (exit code $LASTEXITCODE)" }
    } finally {
        $ErrorActionPreference = $prev
    }
    $meta = ($json -join "`n") | ConvertFrom-Json
    $bridges = @()
    foreach ($pkg in $meta.packages) {
        $dir = Split-Path -Parent $pkg.manifest_path
        $toml = Join-Path $dir 'bridge.toml'
        if (-not (Test-Path -LiteralPath $toml -PathType Leaf)) { continue }
        $helpers = @()
        if ($pkg.metadata -and $pkg.metadata.camdeck -and $pkg.metadata.camdeck.helpers) {
            foreach ($h in $pkg.metadata.camdeck.helpers) {
                $helpers += [pscustomobject]@{
                    Manifest = [IO.Path]::GetFullPath((Join-Path $dir $h.manifest))
                    Target   = $h.target
                    Exe      = $h.exe
                }
            }
        }
        $bridges += [pscustomobject]@{
            Crate    = $pkg.name
            Id       = Get-TomlString $toml 'id'
            Exec     = Get-TomlString $toml 'exec'
            Dir      = $dir
            Manifest = $toml
            Fixture  = Join-Path $dir 'fixtures\fake.json'
            Helpers  = $helpers
        }
    }
    if ($bridges.Count -eq 0) { throw 'no bridge crate found (no bridge.toml next to a workspace Cargo.toml)' }
    return $bridges
}
