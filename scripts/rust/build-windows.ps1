param(
    [string]$Cargo = 'cargo.exe',
    [switch]$Test,
    [string]$TargetDirectory
)

# Run natively on Windows, including when invoked from WSL through powershell.exe.
# A native Cargo/Rust toolchain and Visual Studio C++/Windows SDK must be installed.
$ErrorActionPreference = 'Stop'
$workspace = (Resolve-Path (Join-Path $PSScriptRoot '../..')).Path
$cargoPath = (Get-Command $Cargo -ErrorAction Stop).Source
$vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe'
if (!(Test-Path $vswhere)) { throw 'Visual Studio Installer / vswhere.exe is required.' }
$vs = & $vswhere -latest -products '*' -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
if ($LASTEXITCODE -ne 0 -or !$vs) { throw 'Visual Studio C++ x64 build tools and Windows SDK are required.' }

$sdk = $env:FFMPEG_DIR
if (!$sdk) { $sdk = Join-Path $workspace '../.cargo-targets/libff-sdk/installed/x64-windows-release' }
if (!(Test-Path "$sdk/include/libavcodec/avcodec.h")) {
    throw 'Set FFMPEG_DIR to the SDK produced by scripts/rust/build-libff-sdk.ps1'
}
$previousLink = $env:LINK
$previousSdk = $env:FFMPEG_DIR
$previousPath = $env:PATH
$previousTarget = $env:CARGO_TARGET_DIR
$previousData = $env:FFCRAFT_APP_DATA
$testAppData = $null
Push-Location $workspace
try {
    Import-Module (Join-Path $vs 'Common7/Tools/Microsoft.VisualStudio.DevShell.dll')
    Enter-VsDevShell -VsInstallPath $vs -SkipAutomaticLocation -DevCmdArguments '-arch=x64 -host_arch=x64' | Out-Null
    $env:FFMPEG_DIR = (Resolve-Path -LiteralPath $sdk).Path
    $env:PATH = "$env:FFMPEG_DIR/bin;$(Split-Path $cargoPath);$env:PATH"
    $env:LINK = "$previousLink /STACK:33554432"
    if ($TargetDirectory) { $env:CARGO_TARGET_DIR = [IO.Path]::GetFullPath($TargetDirectory) }
    $metadata = & $cargoPath metadata --no-deps --format-version 1 --locked
    if ($LASTEXITCODE -ne 0) { throw 'Cargo could not resolve the workspace target directory.' }
    $targetRoot = [IO.Path]::GetFullPath(($metadata | ConvertFrom-Json).target_directory)
    if ($Test) {
        $testAppData = Join-Path ([IO.Path]::GetTempPath()) ('ffcraft-native-tests-' + [Guid]::NewGuid().ToString('N'))
        $env:FFCRAFT_APP_DATA = $testAppData
        New-Item -ItemType Directory -Path $testAppData | Out-Null
        & $cargoPath test --workspace --release --locked --target x86_64-pc-windows-msvc
        if ($LASTEXITCODE -ne 0) { throw "Native Windows Release tests failed: $LASTEXITCODE" }
    }
    & $cargoPath build -p ffcraft-desktop -p ffcraft-cli --release --locked --target x86_64-pc-windows-msvc
    if ($LASTEXITCODE -ne 0) { throw "Native Windows build failed: $LASTEXITCODE" }
    $executable = Join-Path $targetRoot 'x86_64-pc-windows-msvc/release/ffcraft-desktop.exe'
    if (!(Test-Path $executable)) { throw "Build did not produce $executable" }
    $vcpkgRoot = [IO.Path]::GetFullPath((Join-Path $env:FFMPEG_DIR '../..'))
    $testApp = & "$PSScriptRoot/publish-windows-test.ps1" -Executable $executable -VcpkgRoot $vcpkgRoot
    Remove-Item -LiteralPath $executable
    Write-Output $testApp
} finally {
    $env:LINK = $previousLink
    $env:FFMPEG_DIR = $previousSdk
    $env:PATH = $previousPath
    $env:CARGO_TARGET_DIR = $previousTarget
    $env:FFCRAFT_APP_DATA = $previousData
    if ($testAppData -and (Test-Path -LiteralPath $testAppData)) {
        Remove-Item -LiteralPath $testAppData -Recurse -Force -ErrorAction SilentlyContinue
    }
    Pop-Location
}
