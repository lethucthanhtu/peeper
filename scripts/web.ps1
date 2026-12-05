# Web UI prerequisites for check.ps1, in their own file so tests can call them without the gate.

# True when the Web UI can be checked: web\package.json exists and pnpm is on PATH.
function Test-CamDeckWeb([string]$Repo) {
    $pkg = Join-Path $Repo 'web\package.json'
    (Test-Path -LiteralPath $pkg -PathType Leaf) -and [bool](Get-Command pnpm -ErrorAction SilentlyContinue)
}

# -E2E asks for the browser tests, so a missing web\ or pnpm is a failure, not a skip.
function Assert-CamDeckE2E([string]$Repo) {
    $pkg = Join-Path $Repo 'web\package.json'
    if (-not (Test-Path -LiteralPath $pkg -PathType Leaf)) {
        throw '-E2E needs web\package.json, which is missing'
    }
    if (-not (Get-Command pnpm -ErrorAction SilentlyContinue)) {
        throw '-E2E needs pnpm on PATH (Node 22 LTS and pnpm 9)'
    }
}
