# Runs the scenario as a signed-in person would: in the interactive session,
# without administrator rights.
$ErrorActionPreference = 'Stop'
$out = Join-Path $env:RUNNER_TEMP 'handoff'
New-Item -ItemType Directory -Force $out | Out-Null
$app = Join-Path $env:GITHUB_WORKSPACE 'target\debug\automexia.exe'
$scenario = Join-Path $env:GITHUB_WORKSPACE 'scratch-e2e\offer-scenario.ps1'
icacls $env:GITHUB_WORKSPACE /grant "$($env:USERNAME):(OI)(CI)RX" /Q | Out-Null
icacls $out /grant "$($env:USERNAME):(OI)(CI)F" /Q | Out-Null
$action = New-ScheduledTaskAction -Execute 'powershell.exe' -Argument "-NoProfile -WindowStyle Hidden -ExecutionPolicy Bypass -File `"$scenario`" -App `"$app`" -Out `"$out`""
$principal = New-ScheduledTaskPrincipal -UserId "$env:USERDOMAIN\$env:USERNAME" -LogonType Interactive -RunLevel Limited
Register-ScheduledTask -TaskName handoff-e2e -Action $action -Principal $principal -Force | Out-Null
Start-ScheduledTask -TaskName handoff-e2e
$done = Join-Path $out 'done.txt'
for ($i = 0; $i -lt 220 -and -not (Test-Path $done); $i++) { Start-Sleep 4 }
"task state: $((Get-ScheduledTask -TaskName handoff-e2e).State)"
Get-ScheduledTaskInfo -TaskName handoff-e2e | Format-List LastTaskResult
Get-Content (Join-Path $out 'scenario.log') -ErrorAction SilentlyContinue
Get-ChildItem $out | Format-Table Name, Length
Get-Content (Join-Path $out 'automexia.log') -ErrorAction SilentlyContinue
# The artifact store is not always reachable from where the results are read,
# so small copies of the screenshots go into this log too.
Add-Type -AssemblyName System.Drawing
foreach ($shot in Get-ChildItem $out -Filter *.png) {
    $image = [System.Drawing.Image]::FromFile($shot.FullName)
    $small = New-Object System.Drawing.Bitmap $image, ([int]($image.Width * 0.6)), ([int]($image.Height * 0.6))
    $stream = New-Object System.IO.MemoryStream
    $small.Save($stream, [System.Drawing.Imaging.ImageFormat]::Png)
    $text = [Convert]::ToBase64String($stream.ToArray())
    for ($at = 0; $at -lt $text.Length; $at += 2000) {
        "SHOT $($shot.Name) $($text.Substring($at, [Math]::Min(2000, $text.Length - $at)))"
    }
    $image.Dispose(); $small.Dispose(); $stream.Dispose()
}
if (-not (Test-Path $done)) { throw 'the scenario did not finish' }
if ((Get-Content $done) -ne 'passed') { throw "scenario: $(Get-Content $done)" }
