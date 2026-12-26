# Claude Code Stop hook wrapper (Windows PowerShell 5.1)
# Exit 0 = checks passed (or no Rust/shader changes); Exit 2 = send stderr back to Claude for auto-fix (3-try circuit breaker).
$ErrorActionPreference = 'SilentlyContinue'
$repoRoot = (Resolve-Path (Join-Path $PSScriptRoot '..\..')).Path
Push-Location $repoRoot
try {
    $dirty = git status --porcelain -- crates apps xtask third_party Cargo.toml 2>$null
    if ([string]::IsNullOrWhiteSpace(($dirty -join ''))) {
        exit 0
    }

    $triesFile = Join-Path $env:TEMP 'ffguitool-claude-stop-tries.txt'
    $logFile = Join-Path $env:TEMP 'ffguitool-claude-stop-check.log'
    $checkScript = Join-Path $repoRoot 'scripts\rust\check.ps1'

    $out = & powershell.exe -NoProfile -NonInteractive -ExecutionPolicy Bypass -File $checkScript -Mode fast 2>&1
    $exitCode = $LASTEXITCODE
    ($out | Out-String) | Set-Content -Path $logFile -Encoding UTF8

    if ($exitCode -eq 0) {
        Remove-Item -Path $triesFile -Force -ErrorAction SilentlyContinue
        exit 0
    }

    Add-Content -Path $triesFile -Value 'try' -Encoding ASCII
    $tries = (Get-Content -Path $triesFile -ErrorAction SilentlyContinue | Measure-Object -Line).Lines
    if ($tries -gt 3) {
        Remove-Item -Path $triesFile -Force -ErrorAction SilentlyContinue
        Write-Output '{"systemMessage": "scripts/rust/check.ps1 is still failing after three tries"}'
        exit 0
    }

    $tail = (Get-Content -Path $logFile -Tail 60 -ErrorAction SilentlyContinue) -join "`n"
    if ($tail.Length -gt 6000) {
        $tail = $tail.Substring($tail.Length - 6000)
    }
    [Console]::Error.WriteLine("scripts/rust/check.ps1 -Mode fast failed (attempt $tries/3):")
    [Console]::Error.WriteLine($tail)
    [Console]::Error.WriteLine("If a check is genuinely blocked, stop and explain instead of working around it.")
    Write-Output "Checks failed"
    exit 2
} finally {
    Pop-Location
}
