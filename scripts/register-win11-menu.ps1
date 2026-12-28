# Adds FlixRAR to the Windows 11 main right-click menu. Run by the installer from the program folder.
# The package is not signed, so Windows only accepts it from an elevated PowerShell.
$ErrorActionPreference = 'Stop'
if ([Environment]::OSVersion.Version.Build -lt 22000) { return }
$dir = $PSScriptRoot.Replace("'", "''")
$command = "`$ErrorActionPreference='Stop'; Get-AppxPackage -Name FlixRAR.ShellExtension | Remove-AppxPackage; " +
    "Add-AppxPackage -Path '$dir\FlixRAR.ShellExtension.msix' -ExternalLocation '$dir' -AllowUnsigned"
$encoded = [Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes($command))
$process = Start-Process -FilePath "$env:SystemRoot\System32\WindowsPowerShell\v1.0\powershell.exe" `
    -ArgumentList "-NoProfile -EncodedCommand $encoded" -Verb RunAs -WindowStyle Hidden -Wait -PassThru
$settings = 'HKCU:\Software\FlixRAR'
if ($process.ExitCode -or !(Get-AppxPackage -Name FlixRAR.ShellExtension)) {
    Remove-ItemProperty -Path $settings -Name ModernMenu -ErrorAction SilentlyContinue
    exit 1
}
# Tells the classic menu that the right-click menu is already there.
if (!(Test-Path $settings)) { New-Item -Path $settings | Out-Null }
Set-ItemProperty -Path $settings -Name ModernMenu -Value '1'
