<#
.SYNOPSIS
Unified local verification entrypoint for FFGUITool (fast / targeted / full).
Automatically configures FFMPEG_DIR, PATH, LINK stack size, and isolated FFGUITOOL_APP_DATA.
#>
param(
    [ValidateSet('fast', 'targeted', 'full')]
    [string]$Mode = 'fast',
    [string]$Package = '',
    [string]$Filter = '',
    [switch]$AutoFmt
)

$ErrorActionPreference = 'Stop'
$repoRoot = (Resolve-Path (Join-Path $PSScriptRoot '..\..')).Path
Push-Location $repoRoot

$prevFfmpeg = $env:FFMPEG_DIR
$prevPath = $env:PATH
$prevLink = $env:LINK
$prevReq = $env:FFGUITOOL_REQUIRE_FFMPEG
$prevAppData = $env:FFGUITOOL_APP_DATA
$tmpAppData = Join-Path $env:TEMP ('ffguitool-check-' + [guid]::NewGuid().ToString('N').Substring(0, 8))
$failures = New-Object System.Collections.Generic.List[string]

function Run-Step([string]$label, [scriptblock]$action) {
    Write-Output "==> $label"
    $global:LASTEXITCODE = 0
    try {
        & $action
        if ($LASTEXITCODE -ne 0) {
            $failures.Add("$label (exit $LASTEXITCODE)")
        }
    } catch {
        $failures.Add("$label ($($_.Exception.Message))")
    }
}

try {
    $defaultSdk = Join-Path (Split-Path $repoRoot -Parent) '.cargo-targets\libff-sdk\installed\x64-windows-release'
    if ([string]::IsNullOrWhiteSpace($env:FFMPEG_DIR) -and (Test-Path $defaultSdk)) {
        $env:FFMPEG_DIR = $defaultSdk
    }
    if (-not [string]::IsNullOrWhiteSpace($env:FFMPEG_DIR)) {
        $sdkBin = Join-Path $env:FFMPEG_DIR 'bin'
        if ((Test-Path $sdkBin) -and ($env:PATH -notlike "*$sdkBin*")) {
            $env:PATH = "$sdkBin;$env:PATH"
        }
    }
    $env:LINK = '/STACK:33554432'
    New-Item -ItemType Directory -Path $tmpAppData -Force | Out-Null
    $env:FFGUITOOL_APP_DATA = $tmpAppData

    if ($AutoFmt) {
        Run-Step 'cargo fmt --all' { cargo fmt --all }
    } else {
        Run-Step 'cargo fmt --all -- --check' { cargo fmt --all -- --check }
    }

    Run-Step 'cargo clippy --workspace --all-targets --locked -- -D warnings' {
        cargo clippy --workspace --all-targets --locked -- -D warnings
    }

    Run-Step 'git diff --check' {
        git diff --check
    }

    if ($Mode -eq 'targeted') {
        $env:FFGUITOOL_REQUIRE_FFMPEG = '1'
        $testArgs = @('test', '--locked')
        if (-not [string]::IsNullOrWhiteSpace($Package)) {
            $testArgs += @('-p', $Package)
        } else {
            $testArgs += '--workspace'
        }
        if (-not [string]::IsNullOrWhiteSpace($Filter)) {
            $testArgs += $Filter
        }
        Run-Step ("cargo " + ($testArgs -join ' ')) {
            & cargo @testArgs
        }
    } elseif ($Mode -eq 'full') {
        $env:FFGUITOOL_REQUIRE_FFMPEG = '1'
        Run-Step 'cargo test --workspace --locked' {
            cargo test --workspace --locked
        }
        Run-Step 'cargo test --workspace --release --locked' {
            cargo test --workspace --release --locked
        }
    }

    if ($failures.Count -gt 0) {
        Write-Error ("Check failed:`n - " + ($failures -join "`n - "))
        exit 1
    }
    Write-Output "OK: check.ps1 ($Mode) passed."
    exit 0
} finally {
    $env:FFMPEG_DIR = $prevFfmpeg
    $env:PATH = $prevPath
    $env:LINK = $prevLink
    $env:FFGUITOOL_REQUIRE_FFMPEG = $prevReq
    $env:FFGUITOOL_APP_DATA = $prevAppData
    if (Test-Path $tmpAppData) {
        Remove-Item -Path $tmpAppData -Recurse -Force -ErrorAction SilentlyContinue
    }
    Pop-Location
}
