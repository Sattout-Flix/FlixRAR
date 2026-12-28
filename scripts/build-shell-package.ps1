# Builds target\release\FlixRAR.ShellExtension.msix (the Windows 11 menu entry).
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$tool = Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin\*\x64\makeappx.exe" |
    Sort-Object { [version]$_.Directory.Parent.Name } -Descending | Select-Object -First 1
if (!$tool) { throw 'Install the Windows SDK with MakeAppx first.' }
$out = Join-Path $root 'target\release'
New-Item -ItemType Directory -Force -Path $out | Out-Null
& $tool.FullName pack /d "$PSScriptRoot\shell-package" /p (Join-Path $out 'FlixRAR.ShellExtension.msix') /nv /o
if ($LASTEXITCODE) { throw 'MakeAppx failed.' }
