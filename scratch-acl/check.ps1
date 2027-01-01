# Can an ordinary program read or load the proxy inside Windows Terminal's package?
param([string]$Out)
$ErrorActionPreference = 'Continue'
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class Loader {
  [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)] public static extern IntPtr LoadLibraryExW(string path, IntPtr file, uint flags);
}
'@
$script:lines = @()
function Say($text) { $script:lines += ($text | Out-String -Width 200).TrimEnd() }
Say (whoami /groups | Select-String 'Mandatory Label')
$folder = (Get-AppxPackage Microsoft.WindowsTerminal).InstallLocation
Say "folder $folder"
$dll = Join-Path $folder 'OpenConsoleProxy.dll'
Say (icacls $dll)
foreach ($source in $dll, (Join-Path $folder 'OpenConsole.exe')) {
    try { $bytes = [IO.File]::ReadAllBytes($source); Say "read $source : $($bytes.Length) bytes" } catch { Say "read $source : $($_.Exception.Message)" }
}
$copy = Join-Path $env:TEMP 'OpenConsoleProxy-copy.dll'
Remove-Item $copy -ErrorAction SilentlyContinue
try { [IO.File]::WriteAllBytes($copy, [IO.File]::ReadAllBytes($dll)); Say 'copied' } catch { Say "copy: $($_.Exception.Message)" }
foreach ($path in $dll, $copy) {
    $module = [Loader]::LoadLibraryExW($path, [IntPtr]::Zero, 0x900)
    Say "load $path : $module error $([Runtime.InteropServices.Marshal]::GetLastWin32Error())"
}
Say (Get-AuthenticodeSignature $copy -ErrorAction SilentlyContinue | Format-List Status, SignerCertificate)
Set-Content -LiteralPath $Out -Value $script:lines
