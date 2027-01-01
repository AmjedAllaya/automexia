//! The COM server that Windows calls to hand a session over (ADR 0133).
//!
//! The console host is Windows Terminal's. It starts this program as a local
//! server, creates the class below and calls one method with the handles of a
//! session whose program already runs.

// The method names and the parameter list are those of the Windows interfaces.
#![allow(non_snake_case, clippy::too_many_arguments)]

use std::ffi::{c_void, OsStr, OsString};
use std::fs::File;
use std::io::{self, Read};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::{AsRawHandle, IntoRawHandle};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{sync_channel, SyncSender};
use std::time::Duration;

use teletypewriter::{ConsoleHandoff, Pty};
use windows_core::{
    implement, interface, IUnknown, IUnknown_Vtbl, Interface, BOOL, GUID, HRESULT,
};
use windows_sys::core::GUID as SystemGuid;
use windows_sys::s;
use windows_sys::Win32::Foundation::{
    SysStringLen, CLASS_E_NOAGGREGATION, E_FAIL, E_POINTER, HANDLE, S_OK,
};
use windows_sys::Win32::Storage::FileSystem::{
    GetFinalPathNameByHandleW, FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ,
};
use windows_sys::Win32::System::Com::{
    CoGetClassObject, CoGetPSClsid, CoInitializeEx, CoRegisterClassObject,
    CoRegisterPSClsid, CLSCTX_INPROC_SERVER, CLSCTX_LOCAL_SERVER, COINIT_MULTITHREADED,
    REGCLS_MULTIPLEUSE, REGCLS_SINGLEUSE,
};
use windows_sys::Win32::System::LibraryLoader::{
    GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32,
};

use crate::automexia::private_fs::{
    atomic_write_private, ensure_private_child_directory,
};

/// Windows Terminal's proxy, in the package folder and in the copies.
const PROXY_FILE: &str = "OpenConsoleProxy.dll";
/// The installed proxy is a few tens of KiB.
const MAX_PROXY_BYTES: usize = 4 << 20;
const MAX_PATH_UNITS: usize = 32_768;
/// How many folders one cleanup looks at.
const MAX_OLD_COPIES: usize = 64;

/// The class registered for Automexia; `TERMINAL_CLASS` is the same identifier.
const CLASS: SystemGuid = SystemGuid::from_u128(0x5b4eb763_e18d_4eac_a009_54eb2f24ac02);
const HANDOFF_INTERFACE: SystemGuid =
    SystemGuid::from_u128(0x6f23da90_15c5_4203_9db0_64e73f1b1b00);
const PROXY_FACTORY_INTERFACE: SystemGuid =
    SystemGuid::from_u128(0xd5f569d0_593b_101a_b569_08002b2dbf7a);

/// How long the console host waits for a window before it keeps the session.
const WAIT_FOR_WINDOW: Duration = Duration::from_secs(20);
/// Longer titles are cut.
const MAX_TITLE_UNITS: u32 = 1024;

/// A session that Windows handed over and that waits to be shown.
pub struct Session {
    handoff: ConsoleHandoff,
    title: Option<String>,
    shown: SyncSender<bool>,
}

impl Session {
    /// The title that the console window would have had.
    pub fn title(&self) -> Option<&str> {
        self.title.as_deref()
    }

    /// Show the session. If this fails, or the session is dropped, the console
    /// host shows the program in its own window instead.
    pub fn attach(self, columns: u16, rows: u16) -> io::Result<Pty> {
        let pty = self.handoff.attach(columns, rows);
        let _ = self.shown.send(pty.is_ok());
        pty
    }
}

/// The start of `TERMINAL_STARTUP_INFO`; the rest places a console window.
#[repr(C)]
struct StartupInfo {
    title: *const u16,
}

/// # Safety
/// `startup` is null or points to a `TERMINAL_STARTUP_INFO` whose title is null
/// or a `BSTR`.
unsafe fn startup_title(startup: *const StartupInfo) -> Option<String> {
    let title = unsafe { startup.as_ref() }?.title;
    if title.is_null() {
        return None;
    }
    // SAFETY: a BSTR carries its own length, and that many units follow it.
    let units = unsafe {
        let length = SysStringLen(title).min(MAX_TITLE_UNITS);
        std::slice::from_raw_parts(title, length as usize)
    };
    let title: String = String::from_utf16_lossy(units)
        .chars()
        .filter(|character| !character.is_control())
        .collect();
    (!title.is_empty()).then_some(title)
}

#[interface("00000001-0000-0000-C000-000000000046")]
unsafe trait IClassFactory: IUnknown {
    unsafe fn CreateInstance(
        &self,
        outer: *mut c_void,
        iid: *const GUID,
        object: *mut *mut c_void,
    ) -> HRESULT;
    unsafe fn LockServer(&self, lock: BOOL) -> HRESULT;
}

/// Windows Terminal's `ITerminalHandoff3`.
#[interface("6F23DA90-15C5-4203-9DB0-64E73F1B1B00")]
unsafe trait ITerminalHandoff3: IUnknown {
    unsafe fn EstablishPtyHandoff(
        &self,
        input: *mut HANDLE,
        output: *mut HANDLE,
        signal: HANDLE,
        reference: HANDLE,
        server: HANDLE,
        client: HANDLE,
        startup: *const StartupInfo,
    ) -> HRESULT;
}

#[implement(ITerminalHandoff3)]
struct Terminal {
    sessions: SyncSender<Session>,
    wait: Duration,
}

impl ITerminalHandoff3_Impl for Terminal_Impl {
    unsafe fn EstablishPtyHandoff(
        &self,
        input: *mut HANDLE,
        output: *mut HANDLE,
        signal: HANDLE,
        reference: HANDLE,
        server: HANDLE,
        client: HANDLE,
        startup: *const StartupInfo,
    ) -> HRESULT {
        if input.is_null() || output.is_null() {
            return HRESULT(E_POINTER);
        }
        // SAFETY: both out pointers are writable; COM passes the handles and
        // the startup information for the length of this call.
        let (accepted, title) = unsafe {
            input.write(std::ptr::null_mut());
            output.write(std::ptr::null_mut());
            (
                ConsoleHandoff::accept(signal, reference, server, client),
                startup_title(startup),
            )
        };
        trace(&format!("handoff called, accepted={}", accepted.is_ok()));
        let Ok((handoff, pipes)) = accepted else {
            return HRESULT(E_FAIL);
        };
        let (shown, answer) = sync_channel(1);
        let session = Session {
            handoff,
            title,
            shown,
        };
        // Only a session that a window shows is taken from the console host.
        let sent = self.sessions.try_send(session).is_ok();
        trace(&format!("session sent={sent}"));
        let shown = if sent {
            answer.recv_timeout(self.wait)
        } else {
            Ok(false)
        };
        trace(&format!("window answered {shown:?}"));
        if !sent || shown != Ok(true) {
            return HRESULT(E_FAIL);
        }
        // SAFETY: as above. The console host owns the pipe ends from here.
        unsafe {
            input.write(pipes.input.into_raw_handle());
            output.write(pipes.output.into_raw_handle());
        }
        HRESULT(S_OK)
    }
}

#[implement(IClassFactory)]
struct Factory {
    sessions: SyncSender<Session>,
    wait: Duration,
}

impl IClassFactory_Impl for Factory_Impl {
    unsafe fn CreateInstance(
        &self,
        outer: *mut c_void,
        iid: *const GUID,
        object: *mut *mut c_void,
    ) -> HRESULT {
        // SAFETY: trace only.
        trace(&format!("create instance {:?}", unsafe { iid.as_ref() }));
        if iid.is_null() || object.is_null() {
            return HRESULT(E_POINTER);
        }
        // SAFETY: the out pointer is writable.
        unsafe { object.write(std::ptr::null_mut()) };
        if !outer.is_null() {
            return HRESULT(CLASS_E_NOAGGREGATION);
        }
        let terminal: ITerminalHandoff3 = Terminal {
            sessions: self.sessions.clone(),
            wait: self.wait,
        }
        .into();
        // SAFETY: both pointers were checked and come from the caller.
        unsafe { terminal.query(iid, object) }
    }

    unsafe fn LockServer(&self, _lock: BOOL) -> HRESULT {
        HRESULT(S_OK)
    }
}

pub(crate) fn trace(message: &str) {
    use std::io::Write;
    let path = std::env::temp_dir().join("automexia-handoff-trace.log");
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    {
        let _ = writeln!(file, "{} {message}", std::process::id());
    }
}

fn check(result: i32) -> io::Result<()> {
    if result < 0 {
        Err(io::Error::other(format!(
            "COM failed (HRESULT {result:#010x})"
        )))
    } else {
        Ok(())
    }
}

/// Register the class for one use and wait for the session. `proxies` are the
/// proxy classes and folders of the installed Windows Terminal editions.
pub(super) fn receive(
    wait: Duration,
    proxies: Vec<(u128, PathBuf)>,
    copies: PathBuf,
) -> io::Result<Session> {
    let late = |_| io::Error::new(io::ErrorKind::TimedOut, "Windows sent no session");
    let (sessions, incoming) = sync_channel(1);
    let (ready, registered) = sync_channel(1);
    std::thread::Builder::new()
        .name("console-handoff".into())
        .spawn(move || {
            let result = register(sessions, &proxies, &copies);
            let serving = result.is_ok();
            let _ = ready.send(result);
            // The apartment, and with it the class, lasts as long as this thread.
            if serving {
                loop {
                    std::thread::park();
                }
            }
        })?;
    let ready = registered.recv_timeout(wait).map_err(late).and_then(|r| r);
    trace(&format!("class registered {ready:?}"));
    ready?;
    let session = incoming.recv_timeout(wait).map_err(late);
    trace(&format!("session received={}", session.is_ok()));
    session
}

fn register(
    sessions: SyncSender<Session>,
    proxies: &[(u128, PathBuf)],
    copies: &Path,
) -> io::Result<()> {
    // SAFETY: this thread has no apartment yet, and the reserved value is null.
    check(unsafe { CoInitializeEx(std::ptr::null(), COINIT_MULTITHREADED as u32) })?;
    trace(&format!("proxies {proxies:?}"));
    let proxy = ensure_proxy(proxies, copies);
    trace(&format!(
        "proxy {proxy:?} registered_loads={}",
        registered_proxy_loads()
    ));
    proxy?;
    let factory: IClassFactory = Factory {
        sessions,
        wait: WAIT_FOR_WINDOW,
    }
    .into();
    let mut cookie = 0;
    // SAFETY: the factory is a live COM object, and COM keeps its own reference.
    check(unsafe {
        CoRegisterClassObject(
            &CLASS,
            factory.as_raw(),
            CLSCTX_LOCAL_SERVER,
            REGCLS_SINGLEUSE as u32,
            &mut cookie,
        )
    })
}

/// Calls from the console host are carried by a proxy that comes with Windows
/// Terminal. A package's registrations and code are for its own processes, so
/// unless the proxy is registered for everyone, a copy of it is loaded for this
/// process only.
fn ensure_proxy(proxies: &[(u128, PathBuf)], copies: &Path) -> io::Result<()> {
    if registered_proxy_loads() {
        return Ok(());
    }
    let mut last = io::Error::new(
        io::ErrorKind::NotFound,
        "Windows Terminal's proxy is not available",
    );
    for (class, folder) in proxies {
        match load_proxy(*class, folder, copies) {
            Ok(()) => return Ok(()),
            Err(error) => last = error,
        }
    }
    Err(last)
}

/// A checked copy of the proxy, closed to writers while this value lives.
struct ProxyCopy {
    /// Where the checked file is, with every link in the way resolved.
    path: PathBuf,
    _held: File,
}

impl ProxyCopy {
    /// The path comes from the open file, not from the one that was opened: a
    /// folder link that is pointed elsewhere afterwards changes nothing.
    fn of(held: File) -> io::Result<Self> {
        let mut path = vec![0_u16; MAX_PATH_UNITS];
        // SAFETY: an open file, and the length is that of the writable buffer.
        let length = unsafe {
            GetFinalPathNameByHandleW(
                held.as_raw_handle() as HANDLE,
                path.as_mut_ptr(),
                path.len() as u32,
                0,
            )
        } as usize;
        if length == 0 || length >= path.len() {
            return Err(io::Error::last_os_error());
        }
        Ok(Self {
            path: OsString::from_wide(&path[..length]).into(),
            _held: held,
        })
    }
}

/// Copy the proxy of the package in `folder` below `copies`, unless the copy
/// there already has the same bytes as the installed file.
fn copy_proxy(folder: &Path, copies: &Path) -> io::Result<ProxyCopy> {
    let installed = read_bounded(&folder.join(PROXY_FILE))?;
    // A folder for each package version, so that an update never has to replace
    // a copy that a running window has loaded.
    let version = folder.file_name().ok_or_else(|| {
        io::Error::new(io::ErrorKind::InvalidInput, "the package has no folder")
    })?;
    let directory = copies.join(version);
    let path = directory.join(PROXY_FILE);
    if let Some(held) = open_if_same(&path, &installed)? {
        return ProxyCopy::of(held);
    }
    std::fs::create_dir_all(copies)?;
    let private = |error| io::Error::other(format!("proxy copy: {error:?}"));
    ensure_private_child_directory(&directory).map_err(private)?;
    let written =
        atomic_write_private(&directory, &path, &installed, MAX_PROXY_BYTES, ".proxy-");
    // Another copy of Automexia may have written it in the meantime.
    let Some(held) = open_if_same(&path, &installed)? else {
        return Err(written.err().map_or_else(
            || io::Error::other("the proxy copy differs from the installed file"),
            private,
        ));
    };
    remove_other_versions(copies, version);
    ProxyCopy::of(held)
}

/// Delete the copies for earlier package versions. One that a running window
/// still uses cannot be deleted and stays until a later update.
fn remove_other_versions(copies: &Path, keep: &OsStr) {
    let Ok(entries) = std::fs::read_dir(copies) else {
        return;
    };
    for entry in entries.flatten().take(MAX_OLD_COPIES) {
        let is_folder = entry.file_type().is_ok_and(|kind| kind.is_dir());
        if is_folder && entry.file_name() != keep {
            let _ = std::fs::remove_file(entry.path().join(PROXY_FILE));
            let _ = std::fs::remove_dir(entry.path());
        }
    }
}

fn read_bounded(path: &Path) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    File::open(path)?
        .take(MAX_PROXY_BYTES as u64 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.is_empty() || bytes.len() > MAX_PROXY_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "the proxy has an unexpected size",
        ));
    }
    Ok(bytes)
}

/// The file at `path`, open and closed to writers, if it is an ordinary file
/// with exactly these bytes.
fn open_if_same(path: &Path, installed: &[u8]) -> io::Result<Option<File>> {
    let opened = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path);
    let file = match opened {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    if !file.metadata()?.is_file() {
        return Ok(None);
    }
    let mut bytes = Vec::new();
    (&file)
        .take(installed.len() as u64 + 1)
        .read_to_end(&mut bytes)?;
    Ok((bytes == installed).then_some(file))
}

fn registered_proxy_loads() -> bool {
    let mut class = SystemGuid::from_u128(0);
    // SAFETY: a lookup with a readable IID and a writable class.
    if unsafe { CoGetPSClsid(&HANDOFF_INTERFACE, &mut class) } < 0 {
        return false;
    }
    let mut factory = std::ptr::null_mut();
    // SAFETY: readable identifiers and a writable out pointer.
    let result = unsafe {
        CoGetClassObject(
            &class,
            CLSCTX_INPROC_SERVER,
            std::ptr::null(),
            &PROXY_FACTORY_INTERFACE,
            &mut factory,
        )
    };
    if result < 0 || factory.is_null() {
        return false;
    }
    // SAFETY: a successful call returned an owned interface pointer.
    drop(unsafe { IUnknown::from_raw(factory) });
    true
}

pub(super) fn load_proxy(class: u128, folder: &Path, copies: &Path) -> io::Result<()> {
    type GetClassObject = unsafe extern "system" fn(
        *const SystemGuid,
        *const SystemGuid,
        *mut *mut c_void,
    ) -> i32;
    let copy = copy_proxy(folder, copies)?;
    let path: Vec<u16> = copy.path.as_os_str().encode_wide().chain(Some(0)).collect();
    // SAFETY: an absolute, terminated path; dependencies come only from the
    // system's folder, never from the folder of the copy. The module stays
    // loaded.
    let module = unsafe {
        LoadLibraryExW(
            path.as_ptr(),
            std::ptr::null_mut(),
            LOAD_LIBRARY_SEARCH_SYSTEM32,
        )
    };
    if module.is_null() {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the module is loaded, and the name is terminated.
    let entry = unsafe { GetProcAddress(module, s!("DllGetClassObject")) }
        .ok_or_else(io::Error::last_os_error)?;
    // SAFETY: this is the documented signature of the export.
    let entry: GetClassObject = unsafe { std::mem::transmute(entry) };
    let class = SystemGuid::from_u128(class);
    let mut factory = std::ptr::null_mut();
    // SAFETY: readable identifiers and a writable out pointer.
    check(unsafe { entry(&class, &PROXY_FACTORY_INTERFACE, &mut factory) })?;
    if factory.is_null() {
        return Err(io::Error::other("the proxy gave no factory"));
    }
    // SAFETY: a successful call returned an owned interface pointer.
    let factory = unsafe { IUnknown::from_raw(factory) };
    let mut cookie = 0;
    // SAFETY: a live factory; COM keeps its own reference. The identifiers are
    // readable for both calls.
    check(unsafe {
        CoRegisterClassObject(
            &class,
            factory.as_raw(),
            CLSCTX_INPROC_SERVER,
            REGCLS_MULTIPLEUSE as u32,
            &mut cookie,
        )
    })?;
    check(unsafe { CoRegisterPSClsid(&HANDOFF_INTERFACE, &class) })
}

#[cfg(test)]
mod tests {
    use std::fs::File;
    use std::os::windows::io::AsRawHandle;
    use std::sync::mpsc::Receiver;

    use super::*;

    fn terminal(wait: Duration) -> (ITerminalHandoff3, Receiver<Session>) {
        let (sessions, incoming) = sync_channel(1);
        let factory: IClassFactory = Factory { sessions, wait }.into();
        let mut object = std::ptr::null_mut();
        // SAFETY: a readable identifier and a writable out pointer.
        let created = unsafe {
            factory.CreateInstance(
                std::ptr::null_mut(),
                &ITerminalHandoff3::IID,
                &mut object,
            )
        };
        assert_eq!(created, HRESULT(S_OK));
        // SAFETY: CreateInstance returned an owned pointer of this interface.
        (unsafe { ITerminalHandoff3::from_raw(object) }, incoming)
    }

    /// Call the method with stand-in handles; returns its result and whether
    /// it gave both pipe ends.
    fn call(terminal: &ITerminalHandoff3) -> (HRESULT, bool) {
        let file = File::open("NUL").unwrap();
        let handle = file.as_raw_handle() as HANDLE;
        let mut input = std::ptr::null_mut();
        let mut output = std::ptr::null_mut();
        // SAFETY: four open handles, two writable out pointers, no startup.
        let result = unsafe {
            terminal.EstablishPtyHandoff(
                &mut input,
                &mut output,
                handle,
                handle,
                handle,
                handle,
                std::ptr::null(),
            )
        };
        let given = !input.is_null() && !output.is_null();
        if given {
            use std::os::windows::io::{FromRawHandle, OwnedHandle};
            // SAFETY: the method gave these two handles to its caller.
            unsafe {
                drop(OwnedHandle::from_raw_handle(input));
                drop(OwnedHandle::from_raw_handle(output));
            }
        }
        (result, given)
    }

    #[test]
    fn pipes_are_given_only_for_a_session_that_a_window_shows() {
        for shown in [true, false] {
            let (terminal, incoming) = terminal(Duration::from_secs(30));
            let window = std::thread::spawn(move || {
                let session = incoming.recv().unwrap();
                session.shown.send(shown).unwrap();
            });
            let expected = if shown { S_OK } else { E_FAIL };
            assert_eq!(call(&terminal), (HRESULT(expected), shown));
            window.join().unwrap();
        }
    }

    #[test]
    fn a_dropped_or_ignored_session_stays_with_the_console_host() {
        let (dropped, incoming) = terminal(Duration::from_secs(30));
        let window = std::thread::spawn(move || drop(incoming.recv().unwrap()));
        assert_eq!(call(&dropped), (HRESULT(E_FAIL), false));
        window.join().unwrap();

        let (ignored, _incoming) = terminal(Duration::from_millis(50));
        assert_eq!(call(&ignored), (HRESULT(E_FAIL), false));
    }

    #[test]
    fn the_title_is_read_from_the_startup_information() {
        // A BSTR is its byte length, then the units, then a zero.
        let mut memory: Vec<u16> = vec![8, 0];
        memory.extend("ab\u{7}c".encode_utf16());
        memory.push(0);
        let startup = StartupInfo {
            title: memory[2..].as_ptr(),
        };
        // SAFETY: a structure whose title is laid out as a BSTR.
        assert_eq!(unsafe { startup_title(&startup) }.as_deref(), Some("abc"));
        let untitled = StartupInfo {
            title: std::ptr::null(),
        };
        // SAFETY: as above, with no title.
        assert_eq!(unsafe { startup_title(&untitled) }, None);
        // SAFETY: null is allowed.
        assert_eq!(unsafe { startup_title(std::ptr::null()) }, None);
    }

    #[test]
    fn waiting_without_a_call_ends() {
        // Either no proxy can be found or nothing calls; both must return.
        let waited = receive(Duration::from_millis(500), Vec::new(), PathBuf::new());
        assert!(waited.is_err());
    }

    /// A folder that stands in for an installed package.
    fn installed(root: &Path, version: &str, proxy: &[u8]) -> PathBuf {
        let folder = root.join(version);
        std::fs::create_dir(&folder).unwrap();
        std::fs::write(folder.join(PROXY_FILE), proxy).unwrap();
        folder
    }

    #[test]
    fn the_proxy_is_copied_checked_and_closed_to_writers() {
        let root = tempfile::tempdir().unwrap();
        let copies = root.path().join("state").join("handoff");
        let first = installed(root.path(), "Terminal_1.0", b"first proxy");

        let copy = copy_proxy(&first, &copies).unwrap();
        let path = copy.path.clone();
        assert_eq!(std::fs::read(&path).unwrap(), b"first proxy");
        // Nothing can change the file while it is being loaded.
        assert!(std::fs::write(&path, b"other").is_err());
        assert!(std::fs::remove_file(&path).is_err());
        drop(copy);

        // A copy that differs from the installed file is replaced.
        std::fs::write(&path, b"changed").unwrap();
        drop(copy_proxy(&first, &copies).unwrap());
        assert_eq!(std::fs::read(&path).unwrap(), b"first proxy");

        // An update gets its own folder, and the earlier copy is removed.
        let second = installed(root.path(), "Terminal_2.0", b"second proxy");
        let copy = copy_proxy(&second, &copies).unwrap();
        assert_eq!(std::fs::read(&copy.path).unwrap(), b"second proxy");
        assert!(!path.exists());
        assert!(!copies.join("Terminal_1.0").exists());
    }

    #[test]
    fn a_missing_empty_or_oversized_proxy_is_not_copied() {
        let root = tempfile::tempdir().unwrap();
        let copies = root.path().join("handoff");
        let empty = installed(root.path(), "Empty", b"");
        let oversized =
            installed(root.path(), "Oversized", &vec![0; MAX_PROXY_BYTES + 1]);
        for folder in [root.path().join("Missing"), empty, oversized] {
            assert!(copy_proxy(&folder, &copies).is_err(), "{folder:?}");
        }
        assert!(!copies.exists());
    }
}
