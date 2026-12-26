param(
    [Parameter(Mandatory)][string]$Executable,
    [Parameter(Mandatory)][string]$VcpkgRoot,
    [Parameter(Mandatory)][string]$OutputDirectory
)
$ErrorActionPreference = 'Stop'
$workspace = (Resolve-Path "$PSScriptRoot/../..").Path
$installed = (Resolve-Path "$VcpkgRoot/installed/x64-windows-release").Path
$vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio/Installer/vswhere.exe'
$vs = & $vswhere -latest -products '*' -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
$stage = Join-Path ([IO.Path]::GetFullPath($OutputDirectory)) 'FFCraft-libff-Windows-x64'
$zip = "$stage.zip"
if ((Test-Path $stage) -or (Test-Path $zip)) { throw "Output already exists: $stage" }
New-Item -ItemType Directory -Path $stage | Out-Null
Copy-Item -LiteralPath $Executable -Destination "$stage/FFCraft.exe"
Copy-Item -LiteralPath (Join-Path (Split-Path -Parent $Executable) 'ffcraft-cli.exe') -Destination $stage
Copy-Item -LiteralPath (Join-Path (Split-Path -Parent $Executable) 'ffc.exe') -Destination $stage
Copy-Item -LiteralPath "$workspace/docs/CLI.md" -Destination $stage
& "$PSScriptRoot/copy-windows-runtime.ps1" -Executable "$stage/FFCraft.exe" -Sdk $installed -VisualStudio $vs
$materials = New-Item -ItemType Directory -Path "$stage/licenses"
Copy-Item "$workspace/LICENSE" "$materials/FFCraft-LICENSE"
Copy-Item "$workspace/crates/ui/assets/glisse/LICENSE" "$materials/Glisse-LICENSE"
foreach ($component in 'ffmpeg','aom','mp3lame','libogg','opus','libvorbis','libvpx','libwebp','x264','x265','zlib','libass','freetype','fribidi','harfbuzz','libpng','brotli','bzip2') {
    if (!(Test-Path "$installed/share/$component/copyright")) { continue }
    $licenseDir = New-Item -ItemType Directory -Path "$materials/$component"
    Copy-Item "$installed/share/$component/copyright","$installed/share/$component/vcpkg.spdx.json" $licenseDir
}
Copy-Item "$workspace/Cargo.lock","$PSScriptRoot/libff-vpx-stats.patch","$PSScriptRoot/build-libff-sdk.ps1","$workspace/docs/LIBFF_DEPENDENCIES.md" $materials
Copy-Item "$VcpkgRoot/buildtrees/ffmpeg/x64-windows-release-rel/config.h" "$materials/ffmpeg/config.h"
$manifest = [ordered]@{
    platform = 'Windows x64 MSVC Release'
    app_revision = (git -C $workspace rev-parse HEAD)
    ports_revision = (git -C $VcpkgRoot rev-parse HEAD)
    files = @(Get-ChildItem $stage -File | Sort-Object Name | ForEach-Object {
        [ordered]@{ name = $_.Name; bytes = $_.Length; sha256 = (Get-FileHash $_.FullName).Hash }
    })
}
$manifest | ConvertTo-Json -Depth 4 | Set-Content -Encoding utf8 "$stage/manifest.json"
Compress-Archive -Path "$stage/*" -DestinationPath $zip -CompressionLevel Optimal
Write-Output $zip
