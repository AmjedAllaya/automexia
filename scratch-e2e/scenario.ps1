param([string]$App, [string]$Out)
$ErrorActionPreference = 'Continue'
$log = Join-Path $Out 'scenario.log'
$script:failures = @()
$class = 'Software\Classes\CLSID\{5B4EB763-E18D-4EAC-A009-54EB2F24AC02}'
function Say($text) { Add-Content -LiteralPath $log -Value $text }
function Dump($value) { Say (($value | Out-String -Width 220).TrimEnd()) }
function Check($name, $condition) {
    if ($condition) { Say "PASS $name" } else { Say "FAIL $name"; $script:failures += $name }
}
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
Add-Type -TypeDefinition @'
using System;
using System.ComponentModel;
using System.Runtime.InteropServices;
using System.Security.Principal;
public static class Front {
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr window);
  [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
}
// Starts a program without administrator rights, as an ordinary sign-in would.
public static class Standard {
  [StructLayout(LayoutKind.Sequential)] struct SidAndAttributes { public IntPtr Sid; public uint Attributes; }
  [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)] struct StartupInfo {
    public int cb; public string reserved; public string desktop; public string title;
    public int x, y, width, height, columns, rows, fill, flags; public short show, reserved2Size;
    public IntPtr reserved2, input, output, error;
  }
  [StructLayout(LayoutKind.Sequential)] struct ProcessInformation { public IntPtr process, thread; public int processId, threadId; }
  [DllImport("kernel32.dll")] static extern IntPtr GetCurrentProcess();
  [DllImport("advapi32.dll", SetLastError = true)] static extern bool OpenProcessToken(IntPtr process, uint access, out IntPtr token);
  [DllImport("advapi32.dll", SetLastError = true)] static extern bool CreateRestrictedToken(IntPtr existing, uint flags, uint a, IntPtr b, uint c, IntPtr d, uint e, IntPtr f, out IntPtr token);
  [DllImport("advapi32.dll", SetLastError = true)] static extern bool SetTokenInformation(IntPtr token, int kind, IntPtr value, int length);
  [DllImport("advapi32.dll", SetLastError = true, CharSet = CharSet.Unicode)] static extern bool ConvertStringSidToSidW(string text, out IntPtr sid);
  [DllImport("advapi32.dll", SetLastError = true, CharSet = CharSet.Unicode)] static extern bool ConvertStringSecurityDescriptorToSecurityDescriptorW(string text, uint revision, out IntPtr descriptor, out uint size);
  [DllImport("advapi32.dll", SetLastError = true)] static extern bool GetSecurityDescriptorDacl(IntPtr descriptor, out bool present, out IntPtr dacl, out bool defaulted);
  [DllImport("advapi32.dll")] static extern int GetLengthSid(IntPtr sid);
  [DllImport("advapi32.dll", SetLastError = true, CharSet = CharSet.Unicode)] static extern bool CreateProcessWithTokenW(IntPtr token, uint logon, string application, string commandLine, uint flags, IntPtr environment, string folder, ref StartupInfo startup, out ProcessInformation process);
  static void Require(bool ok, string what) { if (!ok) throw new Win32Exception(Marshal.GetLastWin32Error(), what); }
  static void SetPointer(IntPtr token, int kind, IntPtr value, string what) {
    IntPtr buffer = Marshal.AllocHGlobal(IntPtr.Size);
    Marshal.WriteIntPtr(buffer, value);
    Require(SetTokenInformation(token, kind, buffer, IntPtr.Size), what);
  }
  public static int Start(string commandLine, string folder) {
    IntPtr own, token, user, medium, descriptor, dacl; uint size; bool present, defaulted;
    Require(OpenProcessToken(GetCurrentProcess(), 0xF01FF, out own), "open token");
    // LUA_TOKEN | DISABLE_MAX_PRIVILEGE
    Require(CreateRestrictedToken(own, 0x5, 0, IntPtr.Zero, 0, IntPtr.Zero, 0, IntPtr.Zero, out token), "restrict token");
    string name = WindowsIdentity.GetCurrent().User.Value;
    Require(ConvertStringSidToSidW(name, out user), "user");
    Require(ConvertStringSidToSidW("S-1-16-8192", out medium), "label");
    var label = new SidAndAttributes { Sid = medium, Attributes = 0x20 };
    IntPtr buffer = Marshal.AllocHGlobal(Marshal.SizeOf(label));
    Marshal.StructureToPtr(label, buffer, false);
    Require(SetTokenInformation(token, 25, buffer, Marshal.SizeOf(label) + GetLengthSid(medium)), "integrity");
    SetPointer(token, 4, user, "owner");
    Require(ConvertStringSecurityDescriptorToSecurityDescriptorW("D:(A;;GA;;;SY)(A;;GA;;;" + name + ")", 1, out descriptor, out size), "descriptor");
    Require(GetSecurityDescriptorDacl(descriptor, out present, out dacl, out defaulted), "dacl");
    SetPointer(token, 6, dacl, "default dacl");
    var startup = new StartupInfo();
    startup.cb = Marshal.SizeOf(typeof(StartupInfo));
    ProcessInformation process;
    Require(CreateProcessWithTokenW(token, 0, null, commandLine, 0x10, IntPtr.Zero, folder, ref startup, out process), "start");
    return process.processId;
  }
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
# Not "cli": that is a built-in alias, and an alias wins over a function.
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
    Dump (Get-CimInstance Win32_Process -Filter "Name='automexia.exe' or Name='OpenConsole.exe' or Name='cmd.exe'" |
        Select-Object ProcessId, ParentProcessId, Name, CommandLine | Format-Table -AutoSize -Wrap)
}
function New-Probe($name, $seconds, $ask) {
    $folder = Join-Path $Out $name
    New-Item -ItemType Directory -Force $folder | Out-Null
    $lines = @('@echo off', "title HANDOFF-$name", "echo HANDOFF-OK $name", 'echo running> "%~dp0ran.txt"', 'mode con > "%~dp0mode.txt"', 'whoami /groups | findstr Label > "%~dp0label.txt"')
    if ($ask) { $lines += @('set /p answer=Type here: ', 'echo %answer%> "%~dp0input.txt"', 'echo you typed %answer%') }
    $lines += @("ping -n $seconds 127.0.0.1 >nul", 'echo finished> "%~dp0finished.txt"')
    Set-Content -LiteralPath (Join-Path $folder 'probe.cmd') -Value $lines -Encoding ascii
    return $folder
}
function Start-Ordinary($folder) { Start-Process -FilePath $env:ComSpec -ArgumentList '/c', "`"$folder\probe.cmd`"" }
function Start-Standard($folder) { [Standard]::Start("`"$env:ComSpec`" /c `"$folder\probe.cmd`"", $folder) | Out-Null }
function Wait-For($seconds, [scriptblock]$condition) {
    $deadline = (Get-Date).AddSeconds($seconds)
    while ((Get-Date) -lt $deadline) { if (& $condition) { return $true }; Start-Sleep -Milliseconds 500 }
    return $false
}
function Test-Handoff($name, $starter) {
    $folder = New-Probe $name 20 $true
    try { & $starter $folder } catch { Say "could not start the probe: $_" }
    Check "$name - Windows started a terminal" (Wait-For 40 { @(Terminals).Count -ge 1 })
    Check "$name - the program runs" (Wait-For 30 { Test-Path (Join-Path $folder 'ran.txt') })
    Start-Sleep 12
    Dump (Get-Content (Join-Path $folder 'label.txt'), (Join-Path $folder 'mode.txt') -ErrorAction SilentlyContinue)
    Processes
    Dump (Get-Process automexia -ErrorAction SilentlyContinue | Select-Object Id, MainWindowTitle, MainWindowHandle, Responding)
    Shot "$name.png"
    $window = Get-Process automexia -ErrorAction SilentlyContinue | Where-Object MainWindowHandle -ne 0 | Select-Object -First 1
    if ($window) {
        Say "the window came to the front by itself: $([Front]::GetForegroundWindow() -eq $window.MainWindowHandle)"
        [Front]::SetForegroundWindow($window.MainWindowHandle) | Out-Null
        Start-Sleep 1
        Say "the terminal has the keyboard: $([Front]::GetForegroundWindow() -eq $window.MainWindowHandle)"
    }
    [System.Windows.Forms.SendKeys]::SendWait('typed by test{ENTER}')
    Check "$name - typing reaches the program" (Wait-For 15 { Test-Path (Join-Path $folder 'input.txt') })
    Dump (Get-Content (Join-Path $folder 'input.txt') -ErrorAction SilentlyContinue)
    Start-Sleep 2
    Shot "$name-typed.png"
    Check "$name - the program finishes" (Wait-For 60 { Test-Path (Join-Path $folder 'finished.txt') })
    Check "$name - the window closes with the program" (Wait-For 30 { @(Terminals).Count -eq 0 })
    Get-Process automexia -ErrorAction SilentlyContinue | Stop-Process -Force
}
try {
    Dump (whoami /groups | Select-String 'Mandatory Label')
    Say "build $([System.Environment]::OSVersion.Version) session $([System.Diagnostics.Process]::GetCurrentProcess().SessionId)"
    $before = (Get-ItemProperty -LiteralPath 'HKCU:\Console\%%Startup' -ErrorAction SilentlyContinue)
    $script:since = Get-Date
    $trace = Join-Path $env:TEMP 'automexia-handoff-trace.log'
    Remove-Item $trace -ErrorAction SilentlyContinue
    function Show-Evidence($name) {
        Say "--- trace after $name"
        Dump (Get-Content $trace -ErrorAction SilentlyContinue)
        Remove-Item $trace -ErrorAction SilentlyContinue
        Say "--- events after $name"
        Dump (Get-WinEvent -FilterHashtable @{ LogName = 'System', 'Application'; StartTime = $script:since } -ErrorAction SilentlyContinue |
            Where-Object { $_.ProviderName -match 'DistributedCOM|Application Error|Windows Error Reporting|AppModel' } |
            Select-Object -First 12 TimeCreated, Id, ProviderName, Message | Format-List)
        $script:since = Get-Date
    }
    $root = Join-Path $env:LOCALAPPDATA 'Automexia\Terminal'
    Say "configuration exists before: $(Test-Path (Join-Path $root 'config.toml'))"

    Check 'status before' ((Invoke-Automexia @('default-terminal', 'status')) -eq 0)
    Check 'enable' ((Invoke-Automexia @('default-terminal', 'enable')) -eq 0)

    # What a signed-in person does: no administrator rights, only the per-user
    # registration, and no configuration file yet.
    Test-Handoff 'standard' ${function:Start-Standard}
    Show-Evidence 'standard'

    # This runner's account has administrator rights, and Windows reads no
    # per-user class for such a program, so the second pass registers the class
    # for the whole computer to exercise the same code from an elevated program.
    New-Item -ItemType Directory -Force $root | Out-Null
    Set-Content -LiteralPath (Join-Path $root 'config.toml') -Encoding ascii -Value @('[developer]', 'enable-log-file = true', 'log-level = "info"')
    Dump (reg copy "HKCU\$class" "HKLM\$class" /s /f)
    Test-Handoff 'elevated' ${function:Start-Ordinary}
    Show-Evidence 'elevated'
    Copy-Item (Join-Path $root 'logs\automexia.log') (Join-Path $Out 'automexia.log') -ErrorAction SilentlyContinue

    $second = New-Probe 'second' 25 $false
    $third = New-Probe 'third' 25 $false
    Start-Ordinary $second
    Start-Ordinary $third
    Check 'two programs get two terminals' (Wait-For 60 { @(Terminals).Count -ge 2 })
    Start-Sleep 10
    Shot 'two.png'
    Check 'both programs run' ((Test-Path (Join-Path $second 'ran.txt')) -and (Test-Path (Join-Path $third 'ran.txt')))
    Check 'both finish' (Wait-For 60 { (Test-Path (Join-Path $second 'finished.txt')) -and (Test-Path (Join-Path $third 'finished.txt')) })
    Check 'both windows close' (Wait-For 30 { @(Terminals).Count -eq 0 })
    Dump (reg delete "HKLM\$class" /f)

    Check 'disable' ((Invoke-Automexia @('default-terminal', 'disable')) -eq 0)
    $after = (Get-ItemProperty -LiteralPath 'HKCU:\Console\%%Startup' -ErrorAction SilentlyContinue)
    Check 'the earlier choice is back' (($after.DelegationConsole -eq $before.DelegationConsole) -and ($after.DelegationTerminal -eq $before.DelegationTerminal))
    Check 'the class is gone' (-not (Test-Path "HKCU:\$class"))
    $fourth = New-Probe 'fourth' 5 $false
    Start-Ordinary $fourth
    Check 'after disable the program runs' (Wait-For 30 { Test-Path (Join-Path $fourth 'ran.txt') })
    Check 'after disable no terminal is started' (@(Terminals).Count -eq 0)
} catch {
    Say "error: $_ $($_.ScriptStackTrace)"
    $script:failures += 'error'
}
if ($script:failures.Count -eq 0) { Set-Content (Join-Path $Out 'done.txt') 'passed' }
else { Set-Content (Join-Path $Out 'done.txt') ($script:failures -join '; ') }
