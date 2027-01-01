param([string]$App, [string]$Out)
$ErrorActionPreference = 'Continue'
$log = Join-Path $Out 'scenario.log'
$script:failures = @()
function Say($text) { Add-Content -LiteralPath $log -Value $text; }
function Dump($value) { Say (($value | Out-String -Width 220).TrimEnd()) }
function Check($name, $condition) {
    if ($condition) { Say "PASS $name" } else { Say "FAIL $name"; $script:failures += $name }
}
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class Front {
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr window);
  [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
}
'@
function Shot($name) {
    try {
        $bounds = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
        $bitmap = New-Object System.Drawing.Bitmap $bounds.Width, $bounds.Height
        $graphics = [System.Drawing.Graphics]::FromImage($bitmap)
        $graphics.CopyFromScreen($bounds.Location, [System.Drawing.Point]::Empty, $bounds.Size)
        $bitmap.Save((Join-Path $Out $name))
        $graphics.Dispose(); $bitmap.Dispose()
    } catch { Say "screenshot failed: $_" }
}
function Invoke-Automexia($arguments) {
    $stdout = Join-Path $Out 'cli.out'
    $stderr = Join-Path $Out 'cli.err'
    $process = Start-Process -FilePath $App -ArgumentList $arguments -Wait -PassThru -RedirectStandardOutput $stdout -RedirectStandardError $stderr
    Say "> automexia $arguments (exit $($process.ExitCode))"
    Dump (Get-Content $stdout, $stderr -ErrorAction SilentlyContinue)
    return $process.ExitCode
}
function Terminals {
    @(Get-CimInstance Win32_Process -Filter "Name='automexia.exe'" | Where-Object { $_.CommandLine -match '-Embedding' })
}
function Processes {
    Dump (Get-CimInstance Win32_Process -Filter "Name='automexia.exe' or Name='OpenConsole.exe' or Name='conhost.exe' or Name='WindowsTerminal.exe' or Name='cmd.exe'" |
        Select-Object ProcessId, ParentProcessId, Name, CommandLine | Format-Table -AutoSize -Wrap)
}
function Probe($name, $seconds, $ask) {
    $folder = Join-Path $Out $name
    New-Item -ItemType Directory -Force $folder | Out-Null
    $lines = @('@echo off', "title HANDOFF-$name", "echo HANDOFF-OK $name", 'echo running> "%~dp0ran.txt"', 'mode con > "%~dp0mode.txt"')
    if ($ask) { $lines += @('set /p answer=Type here: ', 'echo %answer%> "%~dp0input.txt"', 'echo you typed %answer%') }
    $lines += @("ping -n $seconds 127.0.0.1 >nul", 'echo finished> "%~dp0finished.txt"')
    $script = Join-Path $folder 'probe.cmd'
    Set-Content -LiteralPath $script -Value $lines -Encoding ascii
    Start-Process -FilePath $env:ComSpec -ArgumentList '/c', "`"$script`""
    return $folder
}
function Wait-For($seconds, [scriptblock]$condition) {
    $deadline = (Get-Date).AddSeconds($seconds)
    while ((Get-Date) -lt $deadline) { if (& $condition) { return $true }; Start-Sleep -Milliseconds 500 }
    return $false
}
try {
    Dump (whoami /groups | Select-String 'Mandatory Label')
    Say "build $([System.Environment]::OSVersion.Version) session $([System.Diagnostics.Process]::GetCurrentProcess().SessionId)"
    Dump (Get-AppxPackage *WindowsTerminal* | Select-Object Name, Version)
    $before = (Get-ItemProperty -LiteralPath 'HKCU:\Console\%%Startup' -ErrorAction SilentlyContinue)
    Dump $before
    $root = Join-Path $env:LOCALAPPDATA 'Automexia\Terminal'
    Say "configuration exists before: $(Test-Path (Join-Path $root 'config.toml'))"

    Check 'status before' ((Invoke-Automexia @('default-terminal', 'status')) -eq 0)
    Check 'enable' ((Invoke-Automexia @('default-terminal', 'enable')) -eq 0)
    Dump (reg query 'HKCU\Console\%%Startup')
    Dump (reg query 'HKCU\Software\Classes\CLSID\{5B4EB763-E18D-4EAC-A009-54EB2F24AC02}' /s)

    # First start: no configuration file, so this also covers the welcome screen.
    $first = Probe 'first' 25 $true
    Check 'a terminal was started by Windows' (Wait-For 40 { (Terminals).Count -ge 1 })
    Check 'the program runs' (Wait-For 30 { Test-Path (Join-Path $first 'ran.txt') })
    Start-Sleep 12
    Processes
    Dump (Get-Process automexia -ErrorAction SilentlyContinue | Select-Object Id, MainWindowTitle, MainWindowHandle, Responding)
    Dump (Get-Content (Join-Path $first 'mode.txt') -ErrorAction SilentlyContinue)
    Shot 'first.png'
    $window = Get-Process automexia -ErrorAction SilentlyContinue | Where-Object MainWindowHandle -ne 0 | Select-Object -First 1
    if ($window) {
        [Front]::SetForegroundWindow($window.MainWindowHandle) | Out-Null
        Start-Sleep 1
        Say "foreground is the terminal: $([Front]::GetForegroundWindow() -eq $window.MainWindowHandle)"
        [System.Windows.Forms.SendKeys]::SendWait('typed by test{ENTER}')
    }
    Check 'typing reaches the program' (Wait-For 15 { Test-Path (Join-Path $first 'input.txt') })
    Dump (Get-Content (Join-Path $first 'input.txt') -ErrorAction SilentlyContinue)
    Start-Sleep 2
    Shot 'typed.png'
    Check 'the program finishes' (Wait-For 60 { Test-Path (Join-Path $first 'finished.txt') })
    Check 'the window closes with the program' (Wait-For 30 { (Terminals).Count -eq 0 })
    Shot 'closed.png'
    Processes

    # Two programs at once, with a log file.
    New-Item -ItemType Directory -Force $root | Out-Null
    Set-Content -LiteralPath (Join-Path $root 'config.toml') -Encoding ascii -Value @('[developer]', 'enable-log-file = true', 'log-level = "info"')
    $second = Probe 'second' 30 $false
    $third = Probe 'third' 30 $false
    Check 'two terminals for two programs' (Wait-For 60 { (Terminals).Count -ge 2 })
    Start-Sleep 10
    Processes
    Shot 'two.png'
    Check 'both programs run' ((Test-Path (Join-Path $second 'ran.txt')) -and (Test-Path (Join-Path $third 'ran.txt')))
    Check 'both finish' (Wait-For 60 { (Test-Path (Join-Path $second 'finished.txt')) -and (Test-Path (Join-Path $third 'finished.txt')) })
    Check 'both windows close' (Wait-For 30 { (Terminals).Count -eq 0 })
    Copy-Item (Join-Path $root 'logs\automexia.log') (Join-Path $Out 'automexia.log') -ErrorAction SilentlyContinue

    Check 'disable' ((Invoke-Automexia @('default-terminal', 'disable')) -eq 0)
    Dump (reg query 'HKCU\Console\%%Startup')
    $after = (Get-ItemProperty -LiteralPath 'HKCU:\Console\%%Startup' -ErrorAction SilentlyContinue)
    Check 'the earlier choice is back' (($after.DelegationConsole -eq $before.DelegationConsole) -and ($after.DelegationTerminal -eq $before.DelegationTerminal))
    Check 'the class is gone' (-not (Test-Path 'HKCU:\Software\Classes\CLSID\{5B4EB763-E18D-4EAC-A009-54EB2F24AC02}'))
    $fourth = Probe 'fourth' 8 $false
    Check 'after disable the program runs' (Wait-For 30 { Test-Path (Join-Path $fourth 'ran.txt') })
    Check 'after disable no terminal is started' ((Terminals).Count -eq 0)
} catch {
    Say "error: $_ $($_.ScriptStackTrace)"
    $script:failures += 'error'
}
if ($script:failures.Count -eq 0) { Set-Content (Join-Path $Out 'done.txt') 'passed' }
else { Set-Content (Join-Path $Out 'done.txt') ($script:failures -join '; ') }
