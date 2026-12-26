[CmdletBinding()]
param([string]$Tag = $env:RELEASE_TAG)

$ErrorActionPreference = "Stop"
$repoRoot = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
$cargoToml = Get-Content -LiteralPath (Join-Path $repoRoot "Cargo.toml") -Raw
if ($cargoToml -notmatch '(?m)^version\s*=\s*"([^"]+)"') {
    throw "Could not locate workspace package version in Cargo.toml"
}
$version = $Matches[1]
if (-not [string]::IsNullOrWhiteSpace($Tag)) {
    $expected = $Tag.TrimStart('v')
    if ($version -ne $expected) {
        throw "Release tag '$Tag' does not match Cargo.toml version '$version'"
    }
}
$changelog = Join-Path $repoRoot "CHANGELOG.md"
if (-not (Test-Path -LiteralPath $changelog)) {
    throw "Missing CHANGELOG.md"
}
Write-Output "OK: release metadata verified (version $version)."
