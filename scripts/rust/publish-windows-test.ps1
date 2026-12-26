param(
    [Parameter(Mandatory)][string]$Executable,
    [Parameter(Mandatory)][string]$VcpkgRoot
)
$ErrorActionPreference = 'Stop'
$output = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '../../TestResults/libff-current'))
$null = [IO.Directory]::CreateDirectory($output)
$lock = [IO.FileStream]::new((Join-Path $output '.publish.lock'), [IO.FileMode]::OpenOrCreate,
    [IO.FileAccess]::ReadWrite, [IO.FileShare]::None, 1, [IO.FileOptions]::DeleteOnClose)
$scratch = Join-Path $output ('.publish-' + [guid]::NewGuid().ToString('N'))
$published = [Collections.Generic.List[object]]::new()
$canClean = $true
try {
    $zip = & "$PSScriptRoot/package-windows.ps1" -Executable $Executable -VcpkgRoot $VcpkgRoot -OutputDirectory $scratch
    $app = Join-Path $scratch ([IO.Path]::GetFileNameWithoutExtension($zip))
    $size = (Get-ChildItem -LiteralPath $app -File -Recurse | Measure-Object Length -Sum).Sum
    $currentZipPath = Join-Path $output ([IO.Path]::GetFileName($zip))
    $appRoot = Join-Path $output (Split-Path -Leaf $app)
    if ([IO.File]::Exists($currentZipPath)) {
        Add-Type -AssemblyName System.IO.Compression.FileSystem
        $previous = [IO.Compression.ZipFile]::OpenRead($currentZipPath)
        try {
            foreach ($member in $previous.Entries) {
                if (!$member.Name) { continue }
                $target = [IO.Path]::GetFullPath((Join-Path $appRoot $member.FullName))
                if (!$target.StartsWith("$appRoot\", [StringComparison]::OrdinalIgnoreCase)) { throw "Invalid package entry: $target" }
                if ([IO.File]::Exists($target) -and ![IO.File]::Exists((Join-Path $app $member.FullName))) {
                    $backup = Join-Path $scratch ([guid]::NewGuid().ToString('N'))
                    [IO.File]::Move($target, $backup)
                    $published.Add([pscustomobject]@{ Target = $target; Backup = $backup })
                }
            }
        } finally { $previous.Dispose() }
    }
    # Publish only package files. Test media or reports alongside the app stay in place.
    # Keep the previous files until the ZIP and runnable tree have both been updated.
    $files = @(Get-ChildItem -LiteralPath $app -File -Recurse) + @(Get-Item -LiteralPath $zip)
    foreach ($file in $files) {
        $relative = $file.FullName.Substring($scratch.Length + 1)
        $target = Join-Path $output $relative
        $null = [IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($target))
        $backup = $null
        if ([IO.File]::Exists($target)) {
            $backup = Join-Path $scratch ([guid]::NewGuid().ToString('N'))
            [IO.File]::Replace($file.FullName, $target, $backup)
        } else {
            [IO.File]::Move($file.FullName, $target)
        }
        $published.Add([pscustomobject]@{ Target = $target; Backup = $backup })
    }
    $currentZip = Get-Item -LiteralPath $currentZipPath
    Write-Host ('Windows x64 ZIP  {0:N2} MiB ({1:N0} bytes)  {2}' -f ($currentZip.Length / 1MB), $currentZip.Length, $currentZip.FullName)
    Write-Host ('Unpacked         {0:N2} MiB' -f ($size / 1MB))
    Write-Output (Join-Path $output ((Split-Path -Leaf $app) + '/FFCraft.exe'))
} catch {
    $canClean = $false
    for ($i = $published.Count - 1; $i -ge 0; $i--) {
        $entry = $published[$i]
        if ($entry.Backup -and ![IO.File]::Exists($entry.Target)) {
            [IO.File]::Move($entry.Backup, $entry.Target)
        } elseif ($entry.Backup) {
            [IO.File]::Replace($entry.Backup, $entry.Target, [NullString]::Value)
        } else {
            [IO.File]::Delete($entry.Target)
        }
    }
    $canClean = $true
    throw
} finally {
    try {
        if ($canClean -and (Test-Path -LiteralPath $scratch)) {
            $dir = Get-Item -LiteralPath $scratch
            if ($dir.Parent.FullName -ne $output -or $dir.Name -notmatch '^\.publish-[0-9a-f]{32}$' -or
                $dir.Attributes.HasFlag([IO.FileAttributes]::ReparsePoint)) { throw "Unexpected staging path: $scratch" }
            Remove-Item -LiteralPath $dir.FullName -Recurse -Force
        }
    } finally { $lock.Dispose() }
}
