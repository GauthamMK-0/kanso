<#
.SYNOPSIS
    Builds release binaries and runs Kanso's CPU, RAM, Storage & Latency benchmark suite.
.PARAMETER Mode
    Benchmark scale: quick (CI), standard (default), or full (1M-entry indexer + 120-frame GPU).
.PARAMETER CheckBudgets
    Fails with exit code 1 if any resource or latency budget is exceeded.
.PARAMETER JsonOut
    Output path for structured JSON benchmark metrics.
.PARAMETER SkipGpu
    Skips D3D11/Direct2D/HLSL GPU benchmarks.
#>
param(
    [ValidateSet("quick", "standard", "full")]
    [string]$Mode = "standard",
    [switch]$CheckBudgets,
    [string]$JsonOut = "target/benchmarks/latest.json",
    [switch]$SkipGpu
)

$ErrorActionPreference = "Stop"

$repoRoot = Split-Path -Parent $PSScriptRoot
Push-Location $repoRoot
try {
    $env:PATH = "$env:USERPROFILE\.cargo\bin;C:\msys64\ucrt64\bin;$env:PATH"

    Write-Host "Building release binaries (kanso-daemon, kanso-index-bench, kanso-bench)..." -ForegroundColor Cyan
    cargo build --release --bin kanso-daemon --bin kanso-index-bench --bin kanso-bench
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

    $benchExe = Join-Path $repoRoot "target\release\kanso-bench.exe"
    $benchArgs = @("--$Mode", "--release-dir", (Join-Path $repoRoot "target\release"), "--json", $JsonOut)
    if ($CheckBudgets) { $benchArgs += "--check-budgets" }
    if ($SkipGpu) { $benchArgs += "--skip-gpu" }

    Write-Host "Running $benchExe $($benchArgs -join ' ')..." -ForegroundColor Cyan
    & $benchExe @benchArgs
    exit $LASTEXITCODE
} finally {
    Pop-Location
}
