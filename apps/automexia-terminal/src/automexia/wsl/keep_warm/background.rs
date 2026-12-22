//! The background warm-up, `automexia.exe --automexia-wsl-warm-up`.
//!
//! One runs per Windows sign-in session and owns the anchor that keeps WSL
//! warm, so WSL stays ready after Automexia closes. Automexia starts it when it
//! opens, and the installer's sign-in `Run` entry starts it at Windows sign-in.
//! It warms the distribution Automexia would warm, but only when keep-warm is
//! on and that person opened Automexia with keep-warm on in the last two
//! weeks. Otherwise it exits at once.
//!
//! While it holds WSL warm, the process runs at below-normal priority in
//! background mode, trims its working set, and blocks without a timer until
//! the anchor exits (for example after `wsl --shutdown`), Automexia turns
//! keep-warm off, or Windows ends it. A use in Automexia asks it to read the
//! use record again and follow the distribution used.
//!
//! With a time after closing chosen, it also checks once a minute (every ten
//! seconds to stop on close) whether an Automexia is still open, and ends once
//! none has been for that long.
//!
//! A hidden window answers sign-out and the installer's Restart Manager, and a
//! restart registration brings the warm-up back after an upgrade.

use super::service::process::launch_wsl;
use super::{
    after_close_limit, closed_long_enough, warm_target, warm_up_target, WARM_UP_FLAG,
};
use crate::automexia::cli_process::Lease;
use std::ffi::OsStr;
use std::os::windows::io::{FromRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::ptr::{null, null_mut};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, ERROR_ACCESS_DENIED, ERROR_ALREADY_EXISTS, HANDLE, HWND,
    LPARAM, LRESULT, WAIT_OBJECT_0, WAIT_TIMEOUT, WPARAM,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Recovery::{
    RegisterApplicationRestart, RESTART_NO_CRASH, RESTART_NO_HANG, RESTART_NO_REBOOT,
};
use windows_sys::Win32::System::Threading::{
    CreateEventExW, CreateEventW, GetCurrentProcess, OpenEventW, SetEvent,
    SetPriorityClass, SetProcessWorkingSetSize, BELOW_NORMAL_PRIORITY_CLASS,
    CREATE_BREAKAWAY_FROM_JOB, CREATE_NEW_PROCESS_GROUP, DETACHED_PROCESS,
    EVENT_MODIFY_STATE, INFINITE, PROCESS_MODE_BACKGROUND_BEGIN,
    SYNCHRONIZATION_SYNCHRONIZE,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW,
    MsgWaitForMultipleObjects, PeekMessageW, PostQuitMessage, RegisterClassW, MSG,
    PM_REMOVE, QS_ALLINPUT, WM_CLOSE, WM_ENDSESSION, WM_QUERYENDSESSION, WM_QUIT,
    WNDCLASSW, WS_OVERLAPPED,
};

/// One per sign-in session: Automexia sets it to end the warm-up, and a second
/// warm-up in the same session finds it taken and exits.
const STOP_EVENT: &str = r"Local\AutomexiaWslWarmUp";
/// Automexia sets it after recording a use; the warm-up then reads the record.
const RETARGET_EVENT: &str = r"Local\AutomexiaWslWarmUpTarget";
/// Every open Automexia holds a handle to it, and Windows removes it with the
/// last one, however that Automexia ended.
const OPEN_EVENT: &str = r"Local\AutomexiaWslWarmUpOpen";
/// How often a warm-up with a time after closing looks for an open Automexia,
/// and the shortest wait, so that stopping on close does not linger.
const CHECK_EVERY: Duration = Duration::from_secs(60);
const CHECK_SOONEST: Duration = Duration::from_secs(10);
const WINDOW_CLASS: &str = "AutomexiaWslWarmUp";

fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(Some(0)).collect()
}

/// Run the warm-up when Windows or Automexia starts this executable with
/// exactly the warm-up flag. None leaves every other launch on its existing
/// path.
pub fn dispatch(program: impl FnOnce() -> Option<PathBuf>) -> Option<i32> {
    let mut arguments = std::env::args_os().skip(1);
    if arguments.next().as_deref() != Some(OsStr::new(WARM_UP_FLAG)) {
        return None;
    }
    if arguments.next().is_some() {
        return Some(2);
    }
    warm_up(program);
    // Nothing is printed: the warm-up has no console to show it.
    Some(0)
}

/// Opens a named event of this session. None when no warm-up created it.
fn open(name: &str) -> Option<HANDLE> {
    let name = wide(name);
    // SAFETY: a NUL-terminated name that outlives the call. The caller closes
    // a returned handle.
    let event = unsafe { OpenEventW(EVENT_MODIFY_STATE, 0, name.as_ptr()) };
    (!event.is_null()).then_some(event)
}

fn signal(name: &str) {
    if let Some(event) = open(name) {
        // SAFETY: a handle just opened with EVENT_MODIFY_STATE, closed here.
        unsafe {
            SetEvent(event);
            CloseHandle(event);
        }
    }
}

/// A handle that marks this Automexia as open for as long as it is held. It
/// asks only to synchronize, which an elevated Automexia's event also allows.
pub(super) fn presence() -> Option<OwnedHandle> {
    let name = wide(OPEN_EVENT);
    // SAFETY: default security, no flags and a NUL-terminated name that
    // outlives the call. The new handle is owned by the returned value.
    unsafe {
        let handle =
            CreateEventExW(null(), name.as_ptr(), 0, SYNCHRONIZATION_SYNCHRONIZE);
        (!handle.is_null()).then(|| OwnedHandle::from_raw_handle(handle.cast()))
    }
}

/// Whether any Automexia in this session is open.
fn automexia_open() -> bool {
    let name = wide(OPEN_EVENT);
    // SAFETY: a NUL-terminated name that outlives the call; a returned handle
    // is closed at once, and the error is read before any other call.
    unsafe {
        let handle = OpenEventW(SYNCHRONIZATION_SYNCHRONIZE, 0, name.as_ptr());
        if handle.is_null() {
            // One this process may not open still exists.
            return GetLastError() == ERROR_ACCESS_DENIED;
        }
        CloseHandle(handle);
        true
    }
}

/// Ends this session's warm-up, if one is running. Automexia calls it when
/// keep-warm is off.
pub(super) fn stop() {
    signal(STOP_EVENT);
}

/// Asks this session's warm-up, if one is running, to read the use record
/// again.
pub(super) fn retarget() {
    signal(RETARGET_EVENT);
}

/// Starts this session's warm-up unless one runs. True when one runs or was
/// started. The new process reads the records Automexia already wrote.
pub(super) fn start() -> bool {
    if let Some(event) = open(STOP_EVENT) {
        // SAFETY: a handle just opened, closed here.
        unsafe {
            CloseHandle(event);
        }
        return true;
    }
    let Ok(program) = std::env::current_exe() else {
        return false;
    };
    match spawn_detached(&program) {
        Ok(()) => true,
        Err(_) => {
            tracing::debug!("WSL keep-warm could not start its background warm-up");
            false
        }
    }
}

/// Starts the warm-up as its own low-priority process, outside any job
/// Automexia runs in when Windows allows it, so closing Automexia never ends
/// it. Its handles close here; it owns its own lifetime.
#[allow(clippy::zombie_processes)]
fn spawn_detached(program: &Path) -> std::io::Result<()> {
    use std::os::windows::process::CommandExt;
    let spawn = |flags: u32| {
        Command::new(program)
            .arg(WARM_UP_FLAG)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(
                flags
                    | DETACHED_PROCESS
                    | CREATE_NEW_PROCESS_GROUP
                    | BELOW_NORMAL_PRIORITY_CLASS,
            )
            .spawn()
    };
    // A job that forbids breakaway refuses the flag; the warm-up then still
    // runs, and ends with that job.
    spawn(CREATE_BREAKAWAY_FROM_JOB)
        .or_else(|_| spawn(0))
        .map(drop)
}

/// The `[wsl]` settings. Automexia itself falls back to defaults when its
/// configuration cannot be read.
fn settings() -> rio_backend::config::Wsl {
    rio_backend::config::Config::try_load_settings()
        .map(|config| config.wsl)
        .unwrap_or_default()
}

fn warm_up(program: impl FnOnce() -> Option<PathBuf>) {
    enter_background();
    let root = rio_backend::config::config_dir_path();
    let wsl = settings();
    let Some(mut target) = warm_up_target(&root, wsl.keep_warm) else {
        return;
    };
    let mut limit = after_close_limit(&root, wsl.keep_warm_after_close_minutes);
    // With nothing to hold WSL for, a sign-in start warms nothing.
    if limit == Some(Duration::ZERO) && !automexia_open() {
        return;
    }
    let Some(mut stop) = Event::create(STOP_EVENT, true) else {
        return;
    };
    let program = program();
    let Ok(mut lease) = launch_wsl(program.as_deref(), &target) else {
        return;
    };
    // Without it, a use cannot switch the distribution; WSL still stays warm.
    let retarget = Event::create(RETARGET_EVENT, false);
    let window = SessionWindow::create();
    if window.is_some() {
        register_restart();
    }
    trim_working_set();
    let mut closed_since = None;
    loop {
        let tick = limit.map(|limit| limit.clamp(CHECK_SOONEST, CHECK_EVERY));
        match wait(&lease, &stop, retarget.as_ref(), window.is_some(), tick) {
            Wake::End => break,
            Wake::Retarget => {
                // Only an open Automexia asks, so the time starts over even if
                // it closes again before the next check.
                closed_since = None;
                limit =
                    after_close_limit(&root, settings().keep_warm_after_close_minutes);
                let next = warm_target(&root);
                if next == target {
                    continue;
                }
                // The new anchor starts before the old one ends, so the VM they
                // share never stops in between.
                match launch_wsl(program.as_deref(), &next) {
                    Ok(replacement) => {
                        let _ = std::mem::replace(&mut lease, replacement).release();
                        target = next;
                    }
                    Err(_) => {
                        tracing::debug!("WSL keep-warm could not switch distribution")
                    }
                }
            }
            Wake::Check => {
                let Some(limit) = limit else {
                    continue;
                };
                let open = automexia_open();
                if !closed_long_enough(&mut closed_since, open, Instant::now(), limit) {
                    continue;
                }
                // Give up the name first: an Automexia that opens from here on
                // starts its own warm-up. One that opened just before is seen
                // by the second look, and this warm-up stays.
                drop(stop);
                if !automexia_open() {
                    break;
                }
                let Some(again) = Event::create(STOP_EVENT, true) else {
                    break;
                };
                stop = again;
                closed_since = None;
            }
        }
    }
    drop(window);
    // A failed retirement still ends with this process: the anchor's stdin
    // closes and its job object goes with it.
    let _ = lease.release();
}

/// Below-normal priority is inherited by the `wsl.exe` anchor. Background
/// mode also lowers this process's I/O and memory priority.
fn enter_background() {
    // SAFETY: the current-process pseudo-handle is always valid and is never
    // closed.
    unsafe {
        let process = GetCurrentProcess();
        SetPriorityClass(process, BELOW_NORMAL_PRIORITY_CLASS);
        SetPriorityClass(process, PROCESS_MODE_BACKGROUND_BEGIN);
    }
}

fn trim_working_set() {
    // SAFETY: the current-process pseudo-handle is always valid; the maximum
    // values ask Windows to trim the working set and change no limit.
    unsafe {
        SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX);
    }
}

/// After the installer's Restart Manager closes the warm-up for an upgrade,
/// Windows starts it again with the same flag. Crashes, hangs and reboots
/// never restart it; sign-in and Automexia do.
fn register_restart() {
    let arguments = wide(WARM_UP_FLAG);
    // SAFETY: a NUL-terminated argument string that outlives the call; Windows
    // copies it.
    unsafe {
        RegisterApplicationRestart(
            arguments.as_ptr(),
            RESTART_NO_CRASH | RESTART_NO_HANG | RESTART_NO_REBOOT,
        );
    }
}

struct Event(HANDLE);

impl Event {
    /// An unset event this warm-up creates. None when it cannot be created, or
    /// when another warm-up in this session already owns it.
    fn create(name: &str, manual_reset: bool) -> Option<Self> {
        let name = wide(name);
        // SAFETY: default security, an event that starts unset, and a
        // NUL-terminated name that outlives the call. The handle is owned by
        // the returned value, whose drop closes it.
        unsafe {
            let handle = CreateEventW(null(), i32::from(manual_reset), 0, name.as_ptr());
            if handle.is_null() {
                return None;
            }
            let event = Self(handle);
            (GetLastError() != ERROR_ALREADY_EXISTS).then_some(event)
        }
    }
}

impl Drop for Event {
    fn drop(&mut self) {
        // SAFETY: the handle came from CreateEventW and is closed only here.
        unsafe {
            CloseHandle(self.0);
        }
    }
}

/// A hidden top-level window, so sign-out and the Restart Manager can ask the
/// warm-up to close like any other app.
struct SessionWindow(HWND);

impl SessionWindow {
    fn create() -> Option<Self> {
        let class = wide(WINDOW_CLASS);
        // SAFETY: the class name outlives both calls, the window procedure is a
        // plain `extern "system"` function, and the window is never shown. The
        // window is owned by the returned value and destroyed on drop.
        unsafe {
            let instance = GetModuleHandleW(null());
            let description = WNDCLASSW {
                lpfnWndProc: Some(session_window),
                hInstance: instance,
                lpszClassName: class.as_ptr(),
                ..Default::default()
            };
            if RegisterClassW(&description) == 0 {
                return None;
            }
            let window = CreateWindowExW(
                0,
                class.as_ptr(),
                null(),
                WS_OVERLAPPED,
                0,
                0,
                0,
                0,
                null_mut(),
                null_mut(),
                instance,
                null(),
            );
            (!window.is_null()).then_some(Self(window))
        }
    }
}

impl Drop for SessionWindow {
    fn drop(&mut self) {
        // SAFETY: a window this thread created, destroyed only here.
        unsafe {
            DestroyWindow(self.0);
        }
    }
}

/// Never refuses: sign-out and upgrades always win over keeping WSL warm.
unsafe extern "system" fn session_window(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match message {
        WM_QUERYENDSESSION => 1,
        WM_ENDSESSION | WM_CLOSE => {
            if message == WM_CLOSE || wparam != 0 {
                // SAFETY: posts to this thread's own message queue.
                unsafe { PostQuitMessage(0) };
            }
            0
        }
        // SAFETY: the arguments Windows passed to this window procedure.
        _ => unsafe { DefWindowProcW(window, message, wparam, lparam) },
    }
}

enum Wake {
    /// Automexia recorded a use.
    Retarget,
    /// The anchor exited, Automexia turned keep-warm off, the session window
    /// was asked to close, or the wait failed.
    End,
    /// The time to look for an open Automexia; only with a time after closing.
    Check,
}

/// Block until something in [`Wake`] happens, with a timer only when `tick` is
/// given.
fn wait(
    lease: &Lease,
    stop: &Event,
    retarget: Option<&Event>,
    window: bool,
    tick: Option<Duration>,
) -> Wake {
    let Ok(process) = lease.process_handle() else {
        return Wake::End;
    };
    let mut handles = vec![process, stop.0];
    handles.extend(retarget.map(|event| event.0));
    // Two or three handles.
    let count = handles.len() as u32;
    let messages = if window { QS_ALLINPUT } else { 0 };
    // Window messages do not put the next check off.
    let due = tick.map(|tick| Instant::now() + tick);
    loop {
        let timeout = due.map_or(INFINITE, |due| {
            u32::try_from(due.saturating_duration_since(Instant::now()).as_millis())
                .unwrap_or(INFINITE - 1)
        });
        // SAFETY: live handles owned by `lease`, `stop` and `retarget`, which
        // outlive this call, and their exact count.
        let result = unsafe {
            MsgWaitForMultipleObjects(count, handles.as_ptr(), 0, timeout, messages)
        };
        if result == WAIT_TIMEOUT {
            return Wake::Check;
        }
        if retarget.is_some() && result == WAIT_OBJECT_0 + 2 {
            return Wake::Retarget;
        }
        // The anchor exited, the stop event was set, or the wait failed.
        if result != WAIT_OBJECT_0 + count {
            return Wake::End;
        }
        let mut message = MSG::default();
        // SAFETY: a live MSG buffer, and this thread's own queue.
        while unsafe { PeekMessageW(&mut message, null_mut(), 0, 0, PM_REMOVE) } != 0 {
            if message.message == WM_QUIT {
                return Wake::End;
            }
            // SAFETY: a message this thread just removed from its queue.
            unsafe {
                DispatchMessageW(&message);
            }
        }
    }
}
