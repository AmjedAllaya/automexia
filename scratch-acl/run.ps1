$ErrorActionPreference = 'Stop'
$out = Join-Path $env:RUNNER_TEMP 'acl'
New-Item -ItemType Directory -Force $out | Out-Null
icacls $out /grant "$($env:USERNAME):(OI)(CI)F" /Q | Out-Null
icacls $env:GITHUB_WORKSPACE /grant "$($env:USERNAME):(OI)(CI)RX" /Q | Out-Null
$check = Join-Path $env:GITHUB_WORKSPACE 'scratch-acl\check.ps1'
'--- elevated'
& powershell.exe -NoProfile -ExecutionPolicy Bypass -File $check -Out (Join-Path $out 'elevated.txt')
Get-Content (Join-Path $out 'elevated.txt')
'--- standard'
. (Join-Path $env:GITHUB_WORKSPACE 'scratch-acl\standard.ps1')
$result = Join-Path $out 'standard.txt'
[Standard]::Start("`"powershell.exe`" -NoProfile -ExecutionPolicy Bypass -File `"$check`" -Out `"$result`"", $out) | Out-Null
for ($i = 0; $i -lt 60 -and -not (Test-Path $result); $i++) { Start-Sleep 2 }
Start-Sleep 2
Get-Content $result
'--- the unpackaged Windows Terminal release of the installed version'
$version = (Get-AppxPackage Microsoft.WindowsTerminal).Version
"installed $version"
