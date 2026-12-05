# Runs `cargo deny check` with every bridge crate and camdeck-mobile (which embeds the bridges,
# ADR-0043) added to the rustls wrapper list: TLS is allowed only there (ADR-0012). Bridges are
# found by their bridge.toml (ADR-0018), so deny.toml does not name them. Assumes env.ps1 is loaded.
# Windows PowerShell 5.1 syntax.
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'bridges.ps1')

$repo = (& git -C $PSScriptRoot rev-parse --show-toplevel).Trim()
$crates = @(Get-CamDeckBridges | ForEach-Object { "`"$($_.Crate)`"" })
$text = Get-Content -Raw -LiteralPath (Join-Path $repo 'deny.toml')
$pattern = '(\{ crate = "rustls", wrappers = \[)'
if ([regex]::Matches($text, $pattern).Count -ne 1) { throw 'deny.toml: expected one rustls wrappers list' }
$text = [regex]::Replace($text, $pattern, ('$1' + ($crates -join ', ') + ', ' + '"camdeck-mobile"' + ', '))

# deny.toml has no relative paths, so the copy can live in the target dir.
$config = Join-Path $env:CARGO_TARGET_DIR 'deny.generated.toml'
New-Item -ItemType Directory -Force -Path $env:CARGO_TARGET_DIR | Out-Null
[IO.File]::WriteAllText($config, $text)
Set-Location $repo
$ErrorActionPreference = 'Continue'
& cargo deny --config $config check
exit $LASTEXITCODE
