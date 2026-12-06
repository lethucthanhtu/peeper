# Runs the unit tests of the Claude Desktop extension (extensions/claude-desktop/test) with Node's
# built-in test runner. Needs only `node` on PATH (Node 20 or newer); installs nothing.
# Exits with the exit code of `node --test`.
$ErrorActionPreference = 'Stop'

$repo = Split-Path -Parent $PSScriptRoot
if (-not (Get-Command node -ErrorAction SilentlyContinue)) {
    Write-Error 'node is not on PATH. Install Node.js 20 or newer to run the extension tests.'
}

Push-Location $repo
try {
    # A glob, not the folder: newer Node versions refuse a bare directory argument.
    & node --test 'extensions/claude-desktop/test/*.test.js'
    exit $LASTEXITCODE
}
finally {
    Pop-Location
}
