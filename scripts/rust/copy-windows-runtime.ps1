param(
    [Parameter(Mandatory)][string]$Executable,
    [Parameter(Mandatory)][string]$Sdk,
    [Parameter(Mandatory)][string]$VisualStudio
)
$ErrorActionPreference = 'Stop'
$destination = Split-Path -Parent (Resolve-Path -LiteralPath $Executable).Path
$dumpbin = Get-ChildItem "$VisualStudio/VC/Tools/MSVC/*/bin/Hostx64/x64/dumpbin.exe" | Sort-Object FullName -Descending | Select-Object -First 1
$redist = Get-ChildItem "$VisualStudio/VC/Redist/MSVC/14.*/x64/Microsoft.VC*.CRT" -Directory | Sort-Object FullName -Descending | Select-Object -First 1
$pending = [Collections.Generic.Queue[string]]::new()
$pending.Enqueue($Executable)
$seen = [Collections.Generic.HashSet[string]]::new([StringComparer]::OrdinalIgnoreCase)
while ($pending.Count) {
    $imports = & $dumpbin.FullName /NOLOGO /DEPENDENTS $pending.Dequeue()
    if ($LASTEXITCODE) { throw 'Cannot read PE dependencies' }
    foreach ($line in $imports) {
        if ($line -notmatch '^\s+([\w.+-]+\.dll)\s*$') { continue }
        $dll = $Matches[1]
        if (!$seen.Add($dll)) { continue }
        $source = @("$Sdk/bin/$dll", "$($redist.FullName)/$dll") |
            Where-Object { Test-Path -LiteralPath $_ } | Select-Object -First 1
        if ($source) {
            $target = Join-Path $destination $dll
            if (!(Test-Path -LiteralPath $target) -or
                (Get-FileHash -LiteralPath $target).Hash -ne (Get-FileHash -LiteralPath $source).Hash) {
                Copy-Item -LiteralPath $source -Destination $target -Force
            }
            $pending.Enqueue($source)
        } elseif ($dll -notmatch '^(api|ext)-ms-' -and !(Test-Path "$env:SystemRoot/System32/$dll")) {
            throw "Unresolved runtime dependency $dll"
        }
    }
}
