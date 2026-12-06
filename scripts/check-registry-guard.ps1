<#
.SYNOPSIS
    Enforces the LappyTools zero Windows Registry write invariant across Rust sources.
.DESCRIPTION
    Scans all *.rs files under crates/ and apps/, strips single-line and block comments,
    and fails with exit code 1 if any forbidden Windows Registry write API or key token
    is present in executable/non-comment code.
#>

$ErrorActionPreference = "Stop"

$repoRoot = Split-Path -Parent $PSScriptRoot
$scanDirs = @(
    (Join-Path $repoRoot "crates"),
    (Join-Path $repoRoot "apps")
)

$forbiddenPattern = '\b(RegSetValue[AW]?|RegSetValueEx[AW]?|RegSetKeyValue[AW]?|RegCreateKey[AW]?|RegCreateKeyEx[AW]?|RegOpenKeyEx[AW]?|SPIF_UPDATEINIFILE|StuckRects\d*)\b'

$rustFiles = foreach ($dir in $scanDirs) {
    if (Test-Path $dir) {
        Get-ChildItem -Path $dir -Recurse -Filter "*.rs" -File
    }
}

$violations = @()

foreach ($file in $rustFiles) {
    $raw = Get-Content -Path $file.FullName -Raw
    # Strip block comments /* ... */ (non-nested approximation adequate for Rust source checks)
    $noBlock = [regex]::Replace($raw, '/\*[\s\S]*?\*/', '')
    $lines = $noBlock -split "`r?`n"

    for ($i = 0; $i -lt $lines.Count; $i++) {
        # Strip single-line // comments so architectural safety notes & docs never false-positive
        $codeOnly = $lines[$i] -replace '//.*$', ''
        if ($codeOnly -match $forbiddenPattern) {
            $relPath = $file.FullName.Substring($repoRoot.Length + 1)
            $violations += [PSCustomObject]@{
                File    = $relPath
                Line    = $i + 1
                Match   = $Matches[1]
                Snippet = $codeOnly.Trim()
            }
        }
    }
}

if ($violations.Count -gt 0) {
    Write-Host "ZERO-REGISTRY GUARD FAILED: Forbidden registry/OS-mutation token(s) detected:" -ForegroundColor Red
    foreach ($v in $violations) {
        Write-Host "  $($v.File):$($v.Line) [$($v.Match)] -> $($v.Snippet)" -ForegroundColor Red
    }
    exit 1
}

Write-Host "Zero-Registry Guard passed: checked $($rustFiles.Count) Rust source files, 0 forbidden APIs found." -ForegroundColor Green
exit 0
