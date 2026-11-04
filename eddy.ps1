[CmdletBinding()]
param(
    [Parameter(ValueFromRemainingArguments = $true)]
    [string[]]$Arguments
)

$ErrorActionPreference = "Stop"
$ScriptDir = Split-Path -Parent $MyInvocation.MyCommand.Path

$ReleaseBin = Join-Path $ScriptDir "target\release\eddy.exe"
$DebugBin = Join-Path $ScriptDir "target\debug\eddy.exe"

if (-not (Test-Path $ReleaseBin) -and -not (Test-Path $DebugBin)) {
    Write-Host "[eddy] Compiling release binary..." -ForegroundColor Cyan
    Push-Location $ScriptDir
    try {
        cargo build --release
    } finally {
        Pop-Location
    }
}

$Bin = if (Test-Path $ReleaseBin) { $ReleaseBin } else { $DebugBin }

if ($Arguments.Length -gt 0 -and $Arguments[0] -eq "demo") {
    Write-Host "=== TideOS Eval Kit Tool 13: eddy Demo ===" -ForegroundColor Green
    & $Bin report --spec (Join-Path $ScriptDir "packs\softfactory.toml") --format table
    Write-Host "`n=== Testing Per-Category Production Drift Detection ===" -ForegroundColor Yellow
    & $Bin drift --spec (Join-Path $ScriptDir "packs\softfactory.toml") --traces (Join-Path $ScriptDir "packs\fixtures\production_traces_drifting.jsonl")
    Write-Host "`n=== Testing Shadow Deployment Replay & Gating ===" -ForegroundColor Yellow
    & $Bin shadow --spec (Join-Path $ScriptDir "packs\softfactory.toml") --traces (Join-Path $ScriptDir "packs\fixtures\production_traces_clean.jsonl") --candidate (Join-Path $ScriptDir "packs\fixtures\candidate_shadow_verdicts.jsonl")
} else {
    & $Bin @Arguments
}
