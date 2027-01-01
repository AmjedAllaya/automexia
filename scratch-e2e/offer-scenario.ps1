param([string]$App, [string]$Out)
$ErrorActionPreference = 'Continue'
$log = Join-Path $Out 'scenario.log'
$script:failures = @()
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
function Invoke-Automexia($arguments) {
    $stdout = Join-Path $Out 'cli.out'
    $stderr = Join-Path $Out 'cli.err'
    $process = Start-Process -FilePath $App -ArgumentList $arguments -Wait -PassThru -RedirectStandardOutput $stdout -RedirectStandardError $stderr
    Say "> automexia $arguments (exit $($process.ExitCode))"
    $script:said = (Get-Content $stdout, $stderr -ErrorAction SilentlyContinue) -join ' '
    Dump $script:said
    return $process.ExitCode
}
function Choice {
    Get-ItemProperty -LiteralPath 'HKCU:\Console\%%Startup' -ErrorAction SilentlyContinue |
        Select-Object DelegationConsole, DelegationTerminal
}
$root = Join-Path $env:LOCALAPPDATA 'Automexia\Terminal'
$answer = Join-Path $root 'default-terminal\question.json'
function Answer { if (Test-Path $answer) { Get-Content $answer -Raw | ConvertFrom-Json } }
function Now { [int64](([DateTime]::UtcNow - [DateTime]'1970-01-01').TotalSeconds) }
function Start-App {
    $id = [Standard]::Start("`"$App`"", $env:USERPROFILE)
    Start-Sleep 20
    $process = Get-Process -Id $id -ErrorAction SilentlyContinue
    if ($process) {
        $process.Refresh()
        [Front]::SetForegroundWindow($process.MainWindowHandle) | Out-Null
        Say "window '$($process.MainWindowTitle)' in front: $([Front]::GetForegroundWindow() -eq $process.MainWindowHandle)"
    } else { Say 'the app is not running' }
    Start-Sleep 5
}
function Stop-App { Get-Process automexia -ErrorAction SilentlyContinue | Stop-Process -Force; Start-Sleep 2 }
function Press($keys) { [System.Windows.Forms.SendKeys]::SendWait($keys); Start-Sleep 3 }
try {
    New-Item -ItemType Directory -Force $root | Out-Null
    Set-Content -LiteralPath (Join-Path $root 'config.toml') -Encoding ascii -Value @('[developer]', 'enable-log-file = true', 'log-level = "info"')
    $before = Choice
    Dump $before
    Check 'status before' ((Invoke-Automexia @('default-terminal', 'status')) -eq 0)

    # 1. A first start asks, and Escape means later.
    Start-App
    Shot '1-question.png'
    Check 'the question was noted' ((Answer) -ne $null -and (Answer).never -eq $false)
    Press '{ESC}'
    Shot '2-after-escape.png'
    $left = (Answer).not_before - (Now)
    Say "ask again in $left seconds"
    Check 'Escape asks in a week' ($left -gt 6 * 86400 -and $left -le 7 * 86400)
    Stop-App

    # 2. Not again right away.
    Start-App
    Shot '3-no-second-question.png'
    Stop-App

    # 3. Choosing it from the question.
    Remove-Item $answer -Force
    Start-App
    Press '{TAB}'
    Shot '4-set-selected.png'
    Press '{ENTER}'
    Start-Sleep 4
    Shot '5-after-set.png'
    $chosen = Choice
    Dump $chosen
    Check 'the choice was written' ($chosen.DelegationTerminal -and $chosen.DelegationTerminal -ne $before.DelegationTerminal)
    Check 'never asks again' ((Answer).never -eq $true)
    Check 'status after' ((Invoke-Automexia @('default-terminal', 'status')) -eq 0 -and $script:said -match 'is your default')
    Stop-App

    Check 'disable' ((Invoke-Automexia @('default-terminal', 'disable')) -eq 0)
    $after = Choice
    Dump $after
    Check 'the earlier choice is back' (($after.DelegationConsole -eq $before.DelegationConsole) -and ($after.DelegationTerminal -eq $before.DelegationTerminal))

    # 4. "No thanks" ends the asking.
    Remove-Item $answer -Force
    Start-App
    Press '+{TAB}'
    Press '{ENTER}'
    Shot '6-after-no.png'
    Check 'No thanks never asks' ((Answer).never -eq $true)
    $declined = Choice
    Check 'No thanks changes nothing' ($declined.DelegationTerminal -eq $before.DelegationTerminal)
    Stop-App

    # 5. Typing closes the question and reaches the shell.
    Remove-Item $answer -Force
    Start-App
    Press 'mkdir typed-past-question{ENTER}'
    Start-Sleep 3
    Shot '7-typed.png'
    Check 'typing reached the shell' (Test-Path (Join-Path $env:USERPROFILE 'typed-past-question'))
    Stop-App
    Copy-Item (Join-Path $root 'logs\automexia.log') (Join-Path $Out 'automexia.log') -ErrorAction SilentlyContinue
} catch {
    Say "error: $_ $($_.ScriptStackTrace)"
    $script:failures += 'error'
}
if ($script:failures.Count -eq 0) { Set-Content (Join-Path $Out 'done.txt') 'passed' }
else { Set-Content (Join-Path $Out 'done.txt') ($script:failures -join '; ') }
