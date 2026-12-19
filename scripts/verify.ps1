<#
.SYNOPSIS
    Canonical one-command verification runner for Kanso (guards, lints, tests, build, and optional benchmarks).
.PARAMETER Bench
    Also runs the release benchmark suite with budget checks (`scripts/run-benchmarks.ps1 -Mode quick -CheckBudgets`).
.PARAMETER Coverage
    Generates `target/coverage/lcov.info` via `cargo-llvm-cov` and enforces the >= 80% line-coverage gate on pure-Rust crates.
.PARAMETER SkipBuild
    Skips the final `cargo build --workspace` step (tests and check still run).
#>
param(
    [switch]$Bench,
    [switch]$Coverage,
    [switch]$SkipBuild
)

$ErrorActionPreference = "Stop"

$repoRoot = Split-Path -Parent $PSScriptRoot
Push-Location $repoRoot

try {
    $env:PATH = "$env:USERPROFILE\.cargo\bin;C:\msys64\ucrt64\bin;$env:PATH"

    Write-Host "[1/6] Running Zero-Registry Safety Guard..." -ForegroundColor Cyan
    powershell -ExecutionPolicy Bypass -File (Join-Path $PSScriptRoot "check-registry-guard.ps1")
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

    Write-Host "[2/6] Running Architecture & Invariant Guard..." -ForegroundColor Cyan
    powershell -ExecutionPolicy Bypass -File (Join-Path $PSScriptRoot "check-architecture-guard.ps1")
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

    Write-Host "[3/6] Running cargo check --workspace --all-targets (RUSTFLAGS=-D warnings)..." -ForegroundColor Cyan
    $prevRustflags = $env:RUSTFLAGS
    $env:RUSTFLAGS = "-D warnings"
    try {
        cargo check --workspace --all-targets
        $checkExit = $LASTEXITCODE
    } finally {
        if ($null -eq $prevRustflags) {
            Remove-Item Env:RUSTFLAGS -ErrorAction SilentlyContinue
        } else {
            $env:RUSTFLAGS = $prevRustflags
        }
    }
    if ($checkExit -ne 0) { exit $checkExit }

    Write-Host "[4/6] Checking Clippy availability..." -ForegroundColor Cyan
    $clippyOk = $false
    try {
        $null = & cargo clippy --version 2>$null
        if ($LASTEXITCODE -eq 0) { $clippyOk = $true }
    } catch {
        $clippyOk = $false
    }
    if ($clippyOk) {
        cargo clippy --workspace --all-targets
        if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    } else {
        Write-Host "  Info: cargo-clippy is not installed locally; Clippy runs in GitHub Actions CI." -ForegroundColor Yellow
    }

    Write-Host "[5/6] Running cargo test --workspace..." -ForegroundColor Cyan
    cargo test --workspace
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

    if (-not $SkipBuild) {
        Write-Host "[6/6] Running cargo build --workspace..." -ForegroundColor Cyan
        cargo build --workspace
        if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    } else {
        Write-Host "[6/6] Skipped cargo build --workspace (-SkipBuild)." -ForegroundColor Yellow
    }

    if ($Coverage) {
        Write-Host "[Coverage] Running cargo-llvm-cov (lcov.info + >= 80% pure-crate gate)..." -ForegroundColor Cyan
        $covOk = $false
        try {
            $null = & cargo llvm-cov --version 2>$null
            if ($LASTEXITCODE -eq 0) { $covOk = $true }
        } catch {
            $covOk = $false
        }
        if (-not $covOk) {
            Write-Error "cargo-llvm-cov is not installed. Install with: cargo install cargo-llvm-cov; rustup component add llvm-tools-preview"
            exit 1
        }
        New-Item -ItemType Directory -Force -Path (Join-Path $repoRoot "target\coverage") | Out-Null
        cargo llvm-cov --workspace --lcov --output-path target/coverage/lcov.info
        if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
        cargo llvm-cov report -p kanso-core -p kanso-taskbar -p kanso-notch -p kanso-indexer --fail-under-lines 80
        if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    }

    if ($Bench) {
        Write-Host "[Bench] Running quick release resource & performance budget check..." -ForegroundColor Cyan
        powershell -ExecutionPolicy Bypass -File (Join-Path $PSScriptRoot "run-benchmarks.ps1") -Mode quick -CheckBudgets
        if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    }

    Write-Host "ALL KANSO VERIFICATION CHECKS PASSED." -ForegroundColor Green
    exit 0
} finally {
    Pop-Location
}
