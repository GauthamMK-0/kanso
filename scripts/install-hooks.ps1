<#
.SYNOPSIS
    Installs Kanso's repo-local Git hooks (`core.hooksPath = .githooks`).
#>

$ErrorActionPreference = "Stop"

$repoRoot = Split-Path -Parent $PSScriptRoot
Push-Location $repoRoot
try {
    git config core.hooksPath .githooks
    if ($LASTEXITCODE -ne 0) {
        Write-Host "Failed to configure git core.hooksPath" -ForegroundColor Red
        exit $LASTEXITCODE
    }
    $configured = git config --get core.hooksPath
    Write-Host "Git hooks installed (core.hooksPath = $configured)." -ForegroundColor Green
    Write-Host "Active hooks: .githooks/pre-commit and .githooks/commit-msg" -ForegroundColor Cyan
    exit 0
} finally {
    Pop-Location
}
