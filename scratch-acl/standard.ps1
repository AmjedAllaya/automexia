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
