# Antigravity Stop hook: automatic fast verification + self-correction loop with 3-try circuit breaker.
# Zero overhead (0ms skip) when no Rust/shader source files were modified.
param(
    [switch]$SimulateFailure
)
$ErrorActionPreference = 'SilentlyContinue'

function Emit-Allow() {
    [Console]::Out.WriteLine('{}')
    exit 0
}

function Emit-Continue([string]$reason) {
    $obj = @{ decision = 'continue'; reason = $reason }
    [Console]::Out.WriteLine(($obj | ConvertTo-Json -Compress))
    exit 0
}

$raw = [Console]::In.ReadToEnd()
$payload = $null
if (-not [string]::IsNullOrWhiteSpace($raw)) {
    try { $payload = $raw | ConvertFrom-Json } catch { $payload = $null }
}

# Only gate normal NO_TOOL_CALL completion; never block user cancellation or hard errors
if ($payload -and $payload.terminationReason -and ($payload.terminationReason -ne 'NO_TOOL_CALL')) {
    Emit-Allow
}

$repoRoot = (Resolve-Path (Join-Path $PSScriptRoot '..\..')).Path
Push-Location $repoRoot
try {
    # Fast path: skip immediately if no code/shader/manifest files are dirty
    $dirty = git status --porcelain -- crates apps xtask Cargo.toml 2>$null
    if (-not $SimulateFailure -and [string]::IsNullOrWhiteSpace(($dirty -join ''))) {
        Emit-Allow
    }

    $convId = if ($payload -and $payload.conversationId) {
        ([string]$payload.conversationId) -replace '[^a-zA-Z0-9_-]', ''
    } else {
        'default'
    }
    $triesFile = Join-Path $env:TEMP ("ffguitool-stop-tries-$convId.txt")
    $logFile = Join-Path $env:TEMP ("ffguitool-stop-check-$convId.log")

    $checkPassed = $false
    if ($SimulateFailure) {
        Set-Content -Path $logFile -Value "Simulated check failure: error[E0001] demo lint/compile issue" -Encoding UTF8
        $checkPassed = $false
    } else {
        $checkScript = Join-Path $PSScriptRoot 'check.ps1'
        $out = & powershell.exe -NoProfile -NonInteractive -ExecutionPolicy Bypass -File $checkScript -Mode fast 2>&1
        $exitCode = $LASTEXITCODE
        ($out | Out-String) | Set-Content -Path $logFile -Encoding UTF8
        $checkPassed = ($exitCode -eq 0)
    }

    if ($checkPassed) {
        Remove-Item -Path $triesFile -Force -ErrorAction SilentlyContinue
        Emit-Allow
    }

    Add-Content -Path $triesFile -Value 'try' -Encoding ASCII
    $tries = (Get-Content -Path $triesFile -ErrorAction SilentlyContinue | Measure-Object -Line).Lines
    if ($tries -gt 3) {
        Remove-Item -Path $triesFile -Force -ErrorAction SilentlyContinue
        Emit-Allow
    }

    $tail = (Get-Content -Path $logFile -Tail 60 -ErrorAction SilentlyContinue) -join "`n"
    if ($tail.Length -gt 6000) {
        $tail = $tail.Substring($tail.Length - 6000)
    }
    $reason = "Automated Stop verification (scripts/rust/check.ps1 -Mode fast) failed (attempt $tries/3). Fix the root cause instead of weakening checks:`n$tail"
    Emit-Continue $reason
} finally {
    Pop-Location
}
