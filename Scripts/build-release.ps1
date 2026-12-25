# Builds target\release\CarbonStrap.exe and its setup, CarbonStrap-Setup-<version>.exe
# Needs Rust and NSIS 3 (https://nsis.sourceforge.io)
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot -Parent

$makensis = @(
    (Get-Command makensis -ErrorAction SilentlyContinue).Source
    "${env:ProgramFiles(x86)}\NSIS\makensis.exe"
    "$env:ProgramFiles\NSIS\makensis.exe"
    "$env:LOCALAPPDATA\tauri\NSIS\makensis.exe"
) | Where-Object { $_ -and (Test-Path $_) } | Select-Object -First 1
if (-not $makensis) { throw 'NSIS was not found. Install it from https://nsis.sourceforge.io' }

$version = (Select-String -Path "$root\Cargo.toml" -Pattern '^version = "(.+)"').Matches[0].Groups[1].Value

# error messages contain paths of source files, which should not tell who built it
$cargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { "$env:USERPROFILE\.cargo" }
$flags = "'--remap-path-prefix=$cargoHome=cargo', '--remap-path-prefix=$root=carbonstrap'"

Push-Location $root
try {
    cargo build --release --locked --config "target.x86_64-pc-windows-msvc.rustflags=[$flags]"
    if ($LASTEXITCODE) { throw 'The app could not be built' }
    & $makensis /V2 "/DVERSION=$version" installer\CarbonStrap.nsi
    if ($LASTEXITCODE) { throw 'The setup could not be built' }
} finally {
    Pop-Location
}
Get-Item "$root\target\release\CarbonStrap.exe", "$root\target\release\CarbonStrap-Setup-$version.exe" | Format-Table Name, Length
