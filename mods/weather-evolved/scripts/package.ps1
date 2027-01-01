# Builds the release DLL and puts the files to copy into larp's mods folder in dist\.
#   powershell -ExecutionPolicy Bypass -File scripts\package.ps1
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
Push-Location $root
try {
    cargo test --release
    if ($LASTEXITCODE -ne 0) { throw 'tests failed' }
    cargo build --release
    if ($LASTEXITCODE -ne 0) { throw 'build failed' }
    $dist = Join-Path $root 'dist'
    New-Item -ItemType Directory -Force $dist | Out-Null
    Copy-Item target\release\WeatherEvolved.dll $dist -Force
    Copy-Item WeatherEvolved.ini $dist -Force
    Copy-Item README.md $dist -Force
    Copy-Item LICENSE (Join-Path $dist 'LICENSE.txt') -Force
    Get-FileHash -Algorithm SHA256 (Join-Path $dist 'WeatherEvolved.dll') | Format-List
} finally {
    Pop-Location
}
