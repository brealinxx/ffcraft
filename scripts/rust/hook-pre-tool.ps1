# Workspace PreToolUse safety guard for Antigravity (Windows PowerShell 5.1)
# Protects check/guard infrastructure from silent edits and prevents killing user-owned app windows.
$ErrorActionPreference = 'SilentlyContinue'

function Emit-Result([string]$decision, [string]$reason) {
    if ($reason) {
        $obj = @{ decision = $decision; reason = $reason }
    } else {
        $obj = @{ decision = $decision }
    }
    [Console]::Out.WriteLine(($obj | ConvertTo-Json -Compress))
    exit 0
}

$raw = [Console]::In.ReadToEnd()
if ([string]::IsNullOrWhiteSpace($raw)) {
    Emit-Result 'allow' ''
}

try {
    $payload = $raw | ConvertFrom-Json
} catch {
    Emit-Result 'allow' ''
}

$toolName = [string]$payload.toolCall.name
$argsObj = $payload.toolCall.args

if ($toolName -in @('write_file', 'edit_file')) {
    $targetPath = ''
    foreach ($k in @('Path', 'path', 'AbsolutePath', 'TargetFile')) {
        if ($argsObj.PSObject.Properties[$k]) {
            $targetPath = [string]$argsObj.$k
            break
        }
    }
    $norm = $targetPath -replace '\\', '/'
    $protectedPatterns = @(
        '(?i)(^|/)\.agents/hooks\.json$',
        '(?i)(^|/)\.claude/settings(\.local)?\.json$',
        '(?i)(^|/)\.claude/hooks/',
        '(?i)(^|/)scripts/rust/(check|hook-[a-z0-9-]+)\.ps1$',
        '(?i)(^|/)REVIEW\.md$',
        '(?i)(^|/)\.github/CODEOWNERS$'
    )
    foreach ($pat in $protectedPatterns) {
        if ($norm -match $pat) {
            Emit-Result 'ask' "Editing verification/guard file ($targetPath) requires explicit user confirmation so checks cannot be silently weakened."
        }
    }
}

if ($toolName -eq 'run_command') {
    $cmd = ''
    foreach ($k in @('CommandLine', 'command', 'Command')) {
        if ($argsObj.PSObject.Properties[$k]) {
            $cmd = [string]$argsObj.$k
            break
        }
    }
    # Never blanket-kill FFGUITool.exe by process name (user may have their own live window open)
    if ($cmd -match '(?i)(Stop-Process[^\r\n]*-Name[^\r\n]*FFGUITool|taskkill[^\r\n]*/IM[^\r\n]*FFGUITool)') {
        Emit-Result 'deny' 'Blocked: do not blanket-kill FFGUITool.exe by name; only close the specific test PID started in this session.'
    }
}

Emit-Result 'allow' ''
