//! The Windows sign-in warm-up, `automexia.exe --automexia-wsl-warm-up`.
//!
//! The installer registers this command under the machine's sign-in `Run` key.
//! For each person who signs in, it warms the distribution Automexia would warm,
//! but only when keep-warm is on and that person opened Automexia with
//! keep-warm on in the last two weeks. Otherwise it exits at once.
//!
//! While it holds WSL warm, the process runs at below-normal priority in
//! background mode, trims its working set, and blocks without a timer until
//! the anchor exits (for example after `wsl --shutdown`), Automexia turns
//! keep-warm off, or Windows ends it. A hidden window answers sign-out and the
//! installer's Restart Manager, and a restart registration brings the warm-up
//! back after an upgrade.

use super::service::process::launch_wsl;
use super::{sign_in_target, WARM_UP_FLAG};
use crate::automexia::cli_process::Lease;
use std::ffi::OsStr;
use std::path::PathBuf;
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HANDLE, HWND, LPARAM, LRESULT,
    WAIT_OBJECT_0, WPARAM,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Recovery::{
    RegisterApplicationRestart, RESTART_NO_CRASH, RESTART_NO_HANG, RESTART_NO_REBOOT,
};
use windows_sys::Win32::System::Threading::{
    CreateEventW, GetCurrentProcess, OpenEventW, SetEvent, SetPriorityClass,
    SetProcessWorkingSetSize, BELOW_NORMAL_PRIORITY_CLASS, EVENT_MODIFY_STATE, INFINITE,
    PROCESS_MODE_BACKGROUND_BEGIN,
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
const WINDOW_CLASS: &str = "AutomexiaWslWarmUp";

fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(Some(0)).collect()
}

/// Run the warm-up when Windows starts this executable with exactly the
/// warm-up flag. None leaves every other launch on its existing path.
pub fn dispatch(program: impl FnOnce() -> Option<PathBuf>) -> Option<i32> {
    let mut arguments = std::env::args_os().skip(1);
    if arguments.next().as_deref() != Some(OsStr::new(WARM_UP_FLAG)) {
        return None;
    }
    if arguments.next().is_some() {
        return Some(2);
    }
    warm_up(program);
    // Nothing is printed: the sign-in entry has no console to show it.
    Some(0)
}

/// Ends this session's sign-in warm-up, if one is running. Automexia calls it
/// when keep-warm is off.
pub(super) fn stop() {
    let name = wide(STOP_EVENT);
    // SAFETY: a NUL-terminated name that outlives the call. The returned
    // handle is checked, used once and closed here.
    unsafe {
        let event = OpenEventW(EVENT_MODIFY_STATE, 0, name.as_ptr());
        if !event.is_null() {
            SetEvent(event);
            CloseHandle(event);
        }
    }
}

fn warm_up(program: impl FnOnce() -> Option<PathBuf>) {
    enter_background();
    let root = rio_backend::config::config_dir_path();
    // Automexia itself falls back to defaults, where keep-warm is on, when its
    // configuration cannot be read.
    let keep_warm = rio_backend::config::Config::try_load()
        .ok()
        .is_none_or(|config| config.wsl.keep_warm);
    let Some(target) = sign_in_target(&root, keep_warm) else {
        return;
    };
    let Some(stop) = StopEvent::create() else {
        return;
    };
    let Ok(lease) = launch_wsl(program().as_deref(), &target) else {
        return;
    };
    let window = SessionWindow::create();
    if window.is_some() {
        register_restart();
    }
    trim_working_set();
    wait(&lease, &stop, window.is_some());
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
/// never restart it; sign-in does.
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

struct StopEvent(HANDLE);

impl StopEvent {
    /// None when the event cannot be created, or when another warm-up in this
    /// session already owns it.
    fn create() -> Option<Self> {
        let name = wide(STOP_EVENT);
        // SAFETY: default security, a manual-reset event that starts unset, and
        // a NUL-terminated name that outlives the call. The handle is owned by
        // the returned value, or closed here.
        unsafe {
            let handle = CreateEventW(null(), 1, 0, name.as_ptr());
            if handle.is_null() {
                return None;
            }
            let event = Self(handle);
            (GetLastError() != ERROR_ALREADY_EXISTS).then_some(event)
        }
    }
}

impl Drop for StopEvent {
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

/// Block, without a timer, until the anchor exits, Automexia sets the stop
/// event, or the session window is asked to close.
fn wait(lease: &Lease, stop: &StopEvent, window: bool) {
    let Ok(process) = lease.process_handle() else {
        return;
    };
    let handles: [HANDLE; 2] = [process, stop.0];
    let messages = if window { QS_ALLINPUT } else { 0 };
    loop {
        // SAFETY: two live handles owned by `lease` and `stop`, which outlive
        // this call.
        let result = unsafe {
            MsgWaitForMultipleObjects(2, handles.as_ptr(), 0, INFINITE, messages)
        };
        // The anchor exited, the stop event was set, or the wait failed.
        if result != WAIT_OBJECT_0 + 2 {
            return;
        }
        let mut message = MSG::default();
        // SAFETY: a live MSG buffer, and this thread's own queue.
        while unsafe { PeekMessageW(&mut message, null_mut(), 0, 0, PM_REMOVE) } != 0 {
            if message.message == WM_QUIT {
                return;
            }
            // SAFETY: a message this thread just removed from its queue.
            unsafe {
                DispatchMessageW(&message);
            }
        }
    }
}
