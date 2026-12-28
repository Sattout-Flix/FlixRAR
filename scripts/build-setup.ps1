# Builds target\release\FlixRAR-windows-x64-setup.exe. Build the program, the CLI, the menu DLL
# and the Windows 11 package first; NSIS must be installed.
param([string]$Version = '1.0.0')
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$release = Join-Path $root 'target\release'
Copy-Item "$root\crates\flixrar-ui\target\release\flixrar-desktop.exe" $release -Force
# The silent engine: it copies the files and writes the registry.
$payload = Join-Path $release 'flixrar-payload.exe'
& makensis "/DAPP_VERSION=$Version" "/DOUT_FILE=$payload" "$PSScriptRoot\installer.nsi"
if ($LASTEXITCODE) { throw 'makensis failed.' }
# The setup window that carries it.
$env:FLIXRAR_PAYLOAD = $payload
& cargo build --release --features setup --manifest-path "$root\crates\flixrar-ui\Cargo.toml" --target-dir "$root\target\setup"
if ($LASTEXITCODE) { throw 'cargo failed.' }
Copy-Item "$root\target\setup\release\flixrar-desktop.exe" (Join-Path $release 'FlixRAR-windows-x64-setup.exe') -Force
