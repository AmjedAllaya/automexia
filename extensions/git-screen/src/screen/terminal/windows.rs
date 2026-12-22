//! Console modes on Windows, asking the console for the same byte sequences a
//! Unix terminal sends.

use std::io;

use windows_sys::core::BOOL;
use windows_sys::Win32::Foundation::{HANDLE, INVALID_HANDLE_VALUE, WAIT_OBJECT_0};
use windows_sys::Win32::System::Console::{
    FlushConsoleInputBuffer, GetConsoleMode, GetConsoleScreenBufferInfo,
    GetNumberOfConsoleInputEvents, GetStdHandle, ReadConsoleInputW,
    SetConsoleCtrlHandler, SetConsoleMode, CONSOLE_MODE, CONSOLE_SCREEN_BUFFER_INFO,
    DISABLE_NEWLINE_AUTO_RETURN, ENABLE_ECHO_INPUT, ENABLE_EXTENDED_FLAGS,
    ENABLE_LINE_INPUT, ENABLE_PROCESSED_INPUT, ENABLE_PROCESSED_OUTPUT,
    ENABLE_QUICK_EDIT_MODE, ENABLE_VIRTUAL_TERMINAL_INPUT,
    ENABLE_VIRTUAL_TERMINAL_PROCESSING, INPUT_RECORD, KEY_EVENT, STD_INPUT_HANDLE,
    STD_OUTPUT_HANDLE,
};
use windows_sys::Win32::System::Threading::WaitForSingleObject;

/// Virtual key code of Alt, whose release carries a typed code point.
const VK_MENU: u16 = 0x12;
/// Most input events taken in one read.
const EVENTS: usize = 256;

/// The modes to put back.
pub struct Saved {
    input: CONSOLE_MODE,
    output: CONSOLE_MODE,
}

fn handle(which: u32) -> io::Result<HANDLE> {
    // SAFETY: asks for one of the process's standard handles.
    let handle = unsafe { GetStdHandle(which) };
    if handle.is_null() || handle == INVALID_HANDLE_VALUE {
        Err(io::Error::last_os_error())
    } else {
        Ok(handle)
    }
}

fn check(result: BOOL) -> io::Result<()> {
    if result == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

fn mode(handle: HANDLE) -> io::Result<CONSOLE_MODE> {
    let mut mode = 0;
    // SAFETY: `mode` is a valid output location.
    check(unsafe { GetConsoleMode(handle, &mut mode) })?;
    Ok(mode)
}

fn set_mode(handle: HANDLE, mode: CONSOLE_MODE) -> io::Result<()> {
    // SAFETY: `handle` is a console handle of this process.
    check(unsafe { SetConsoleMode(handle, mode) })
}

pub fn enter_raw() -> io::Result<Saved> {
    let input = handle(STD_INPUT_HANDLE)?;
    let output = handle(STD_OUTPUT_HANDLE)?;
    let saved = Saved {
        input: mode(input)?,
        output: mode(output)?,
    };
    let raw = (saved.input
        & !(ENABLE_ECHO_INPUT
            | ENABLE_LINE_INPUT
            | ENABLE_PROCESSED_INPUT
            | ENABLE_QUICK_EDIT_MODE))
        | ENABLE_EXTENDED_FLAGS
        | ENABLE_VIRTUAL_TERMINAL_INPUT;
    set_mode(input, raw)?;
    let drawn = saved.output
        | ENABLE_PROCESSED_OUTPUT
        | ENABLE_VIRTUAL_TERMINAL_PROCESSING
        | DISABLE_NEWLINE_AUTO_RETURN;
    if let Err(error) = set_mode(output, drawn) {
        let _ = set_mode(input, saved.input);
        return Err(error);
    }
    // SAFETY: discards input typed before the screen opened.
    unsafe { FlushConsoleInputBuffer(input) };
    Ok(saved)
}

pub fn restore(saved: &Saved) -> io::Result<()> {
    let input = set_mode(handle(STD_INPUT_HANDLE)?, saved.input);
    let output = set_mode(handle(STD_OUTPUT_HANDLE)?, saved.output);
    input.and(output)
}

pub fn size() -> Option<(usize, usize)> {
    let output = handle(STD_OUTPUT_HANDLE).ok()?;
    // SAFETY: a zeroed structure is only an output buffer.
    let mut info: CONSOLE_SCREEN_BUFFER_INFO = unsafe { std::mem::zeroed() };
    // SAFETY: `info` is valid and writable.
    check(unsafe { GetConsoleScreenBufferInfo(output, &mut info) }).ok()?;
    let columns = i32::from(info.srWindow.Right) - i32::from(info.srWindow.Left) + 1;
    let rows = i32::from(info.srWindow.Bottom) - i32::from(info.srWindow.Top) + 1;
    Some((
        usize::try_from(columns).ok().filter(|value| *value > 0)?,
        usize::try_from(rows).ok().filter(|value| *value > 0)?,
    ))
}

/// Wait at most `milliseconds` for input and return the typed text as UTF-8.
pub fn read(milliseconds: u32) -> io::Result<Vec<u8>> {
    let input = handle(STD_INPUT_HANDLE)?;
    // SAFETY: waits on a console input handle.
    if unsafe { WaitForSingleObject(input, milliseconds) } != WAIT_OBJECT_0 {
        return Ok(Vec::new());
    }
    let mut waiting = 0;
    // SAFETY: `waiting` is a valid output location.
    check(unsafe { GetNumberOfConsoleInputEvents(input, &mut waiting) })?;
    let mut units = Vec::new();
    let mut remaining = usize::try_from(waiting).unwrap_or(0);
    while remaining > 0 {
        // SAFETY: a zeroed record array is only an output buffer.
        let mut records: [INPUT_RECORD; EVENTS] = unsafe { std::mem::zeroed() };
        let wanted = u32::try_from(remaining.min(EVENTS)).unwrap_or(1);
        let mut read = 0;
        // SAFETY: `wanted` is at most the length of `records`.
        check(unsafe {
            ReadConsoleInputW(input, records.as_mut_ptr(), wanted, &mut read)
        })?;
        if read == 0 {
            break;
        }
        for record in records.iter().take(usize::try_from(read).unwrap_or(0)) {
            if u32::from(record.EventType) != KEY_EVENT {
                continue;
            }
            // SAFETY: the event type says this is a key event.
            let key = unsafe { record.Event.KeyEvent };
            // SAFETY: the Unicode member is what `ReadConsoleInputW` fills.
            let unit = unsafe { key.uChar.UnicodeChar };
            let typed =
                key.bKeyDown != 0 || (key.wVirtualKeyCode == VK_MENU && unit != 0);
            if typed && unit != 0 {
                for _ in 0..key.wRepeatCount.max(1) {
                    units.push(unit);
                }
            }
        }
        remaining = remaining.saturating_sub(usize::try_from(read).unwrap_or(0));
    }
    Ok(String::from_utf16_lossy(&units).into_bytes())
}

unsafe extern "system" fn noted(_: u32) -> BOOL {
    1
}

/// Catches Ctrl+C while another program is in the foreground. A handler is not
/// inherited, so the child still stops on Ctrl+C.
pub struct Shield(bool);

impl Shield {
    pub fn new() -> Self {
        // SAFETY: registers a handler that only reports the event as handled.
        Self(unsafe { SetConsoleCtrlHandler(Some(noted), 1) } != 0)
    }
}

impl Drop for Shield {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: removes the handler registered above.
            unsafe { SetConsoleCtrlHandler(Some(noted), 0) };
        }
    }
}
