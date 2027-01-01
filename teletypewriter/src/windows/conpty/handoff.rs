//! Console sessions that Windows hands to this terminal.
//!
//! When a terminal is the "default terminal", Windows does not ask it to start a
//! program. It gives it a session that already has a console host and a running
//! program, and the pipes the host will use are made by the terminal.

use std::io::{Error, ErrorKind, Result};
use std::os::windows::io::{
    AsRawHandle, BorrowedHandle, FromRawHandle, IntoRawHandle, OwnedHandle, RawHandle,
};

use miow::pipe::{AnonRead, AnonWrite};
use tracing::warn;
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, S_OK};
use windows_sys::Win32::System::Console::HPCON;

use super::{checked_coord, Conpty, ConptyApi};
use crate::windows::child::ChildExitWatcher;
use crate::windows::pipes::{EventedAnonRead, EventedAnonWrite};
use crate::windows::Pty;
use crate::Winsize;

/// The console host's ends of the two pipes. Whoever receives them owns them.
pub struct ConsoleHandoffPipes {
    /// The host reads keyboard input from this.
    pub input: OwnedHandle,
    /// The host writes screen output to this.
    pub output: OwnedHandle,
}

struct TerminalPipes {
    conout: AnonRead,
    conin: AnonWrite,
}

fn pipes() -> Result<(TerminalPipes, ConsoleHandoffPipes)> {
    let (conout, host_output) = miow::pipe::anonymous(0)?;
    let (host_input, conin) = miow::pipe::anonymous(0)?;
    // SAFETY: each raw handle was just released by its only owner.
    let host = unsafe {
        ConsoleHandoffPipes {
            input: OwnedHandle::from_raw_handle(host_input.into_raw_handle()),
            output: OwnedHandle::from_raw_handle(host_output.into_raw_handle()),
        }
    };
    Ok((TerminalPipes { conout, conin }, host))
}

/// A session waiting for this terminal to show it.
pub struct ConsoleHandoff {
    signal: OwnedHandle,
    reference: OwnedHandle,
    server: OwnedHandle,
    client: OwnedHandle,
    terminal: TerminalPipes,
}

impl ConsoleHandoff {
    /// Keep copies of the handles that come with a session, and create the
    /// pipes its console host will use. The caller still owns its own handles.
    ///
    /// # Safety
    /// Each value must be null or a handle of this process that stays open for
    /// this call.
    pub unsafe fn accept(
        signal: RawHandle,
        reference: RawHandle,
        server: RawHandle,
        client: RawHandle,
    ) -> Result<(Self, ConsoleHandoffPipes)> {
        let keep = |handle: RawHandle| {
            if handle.is_null() {
                return Err(Error::new(ErrorKind::InvalidInput, "a handle is missing"));
            }
            // SAFETY: not null, and open for this call as the caller promised.
            unsafe { BorrowedHandle::borrow_raw(handle) }.try_clone_to_owned()
        };
        let (signal, reference) = (keep(signal)?, keep(reference)?);
        let (server, client) = (keep(server)?, keep(client)?);
        let (terminal, host) = pipes()?;
        let session = Self {
            signal,
            reference,
            server,
            client,
            terminal,
        };
        Ok((session, host))
    }

    /// Show the session in a window of this size. The result behaves like a
    /// session that was started here. It needs the bundled console library.
    pub fn attach(self, columns: u16, rows: u16) -> Result<Pty> {
        let size = || Winsize {
            ws_row: rows,
            ws_col: columns,
            ws_xpixel: 0,
            ws_ypixel: 0,
        };
        // Refuse a size the console cannot have before anything is taken over.
        checked_coord(size())?;
        let api = ConptyApi::new();
        let Some((pack, release)) = api.adopt else {
            return Err(Error::new(
                ErrorKind::Unsupported,
                "the console files next to this program cannot take over a session",
            ));
        };
        let Self {
            signal,
            reference,
            server,
            client,
            terminal,
        } = self;
        let mut handle: HPCON = 0;
        // SAFETY: three live handles and a writable out pointer.
        let packed = unsafe {
            pack(
                server.as_raw_handle() as HANDLE,
                reference.as_raw_handle() as HANDLE,
                signal.as_raw_handle() as HANDLE,
                &mut handle,
            )
        };
        if packed != S_OK {
            return Err(Error::other(format!(
                "ConPTY could not take over the session (HRESULT {packed:#010x})"
            )));
        }
        // The pseudoconsole owns the three handles now and closes them.
        let _ = (
            signal.into_raw_handle(),
            reference.into_raw_handle(),
            server.into_raw_handle(),
        );
        let conin = EventedAnonWrite::new(terminal.conin);
        let conout = EventedAnonRead::new(terminal.conout);
        let mut conpty = Conpty {
            handle,
            api,
            managed_job: None,
        };
        // As for a session started here: let the host end once the last program
        // has left it.
        // SAFETY: the pseudoconsole is live and `api` keeps the function loaded.
        let released = unsafe { release(conpty.handle) };
        if released != S_OK {
            warn!("ConPTY kept its reference (HRESULT {released:#010x})");
        }
        if let Err(error) = conpty.on_resize(size()) {
            warn!("the session kept its first size: {error}");
        }
        let client = client.into_raw_handle() as HANDLE;
        match ChildExitWatcher::new(client) {
            Ok(watcher) => Ok(Pty::new(conpty, conout, conin, watcher, false)),
            Err(error) => {
                // SAFETY: the watcher did not take the handle.
                unsafe { CloseHandle(client) };
                conout.discard_remaining();
                Err(error)
            }
        }
    }
}

/// Whether the console files next to this program can take over a session.
pub fn console_handoff_available() -> bool {
    ConptyApi::new().adopt.is_some()
}

#[cfg(test)]
mod tests {
    use std::io::{Read as _, Write as _};
    use std::time::{Duration, Instant};

    use windows_sys::Win32::System::Console::COORD;

    use super::*;
    use crate::windows::conpty::{attach_child, bundled_conpty_path};
    use crate::{ChildEvent, EventedPty, ProcessReadWrite};

    const WAIT: Duration = Duration::from_secs(60);

    /// winconpty.h: what an `HPCON` points to.
    #[repr(C)]
    struct PseudoConsoleMembers {
        signal: HANDLE,
        reference: HANDLE,
        server: HANDLE,
    }

    fn bundled_console_is_beside_this_test() -> bool {
        use std::os::windows::ffi::OsStringExt;
        let executable = std::env::current_exe().unwrap();
        let path = bundled_conpty_path(&executable).unwrap();
        let path = std::ffi::OsString::from_wide(&path[..path.len() - 1]);
        std::path::Path::new(&path).is_file()
    }

    fn read_until(pty: &mut Pty, output: &mut Vec<u8>, marker: &str) {
        let deadline = Instant::now() + WAIT;
        let mut buffer = [0; 4096];
        while !String::from_utf8_lossy(output).contains(marker) {
            assert!(
                Instant::now() < deadline,
                "no {marker:?} in {:?}",
                String::from_utf8_lossy(output)
            );
            match pty.reader().read(&mut buffer).expect("output stays open") {
                0 => std::thread::sleep(Duration::from_millis(10)),
                count => output.extend_from_slice(&buffer[..count]),
            }
        }
    }

    #[test]
    fn a_missing_handle_is_refused() {
        let null = std::ptr::null_mut();
        // SAFETY: a null value is allowed and refused.
        let refused = unsafe { ConsoleHandoff::accept(null, null, null, null) };
        assert_eq!(refused.err().unwrap().kind(), ErrorKind::InvalidInput);
    }

    /// The bundled library plays the console host that Windows would have
    /// started, so the handles and the running program are real.
    #[test]
    fn a_handed_over_session_carries_output_input_size_and_exit() {
        let (terminal, host) = pipes().unwrap();
        if !bundled_console_is_beside_this_test() {
            // Without it the session must be refused, not half accepted.
            assert!(!console_handoff_available());
            let session = ConsoleHandoff {
                signal: host.input.try_clone().unwrap(),
                reference: host.input.try_clone().unwrap(),
                server: host.input.try_clone().unwrap(),
                client: host.output.try_clone().unwrap(),
                terminal,
            };
            let refused = session.attach(80, 24);
            assert_eq!(refused.err().unwrap().kind(), ErrorKind::Unsupported);
            return;
        }
        assert!(console_handoff_available());

        let api = ConptyApi::new();
        let mut hosted: HPCON = 0;
        // SAFETY: two live pipe handles and a writable out pointer.
        let created = unsafe {
            (api.create)(
                COORD { X: 80, Y: 24 },
                host.input.as_raw_handle() as HANDLE,
                host.output.as_raw_handle() as HANDLE,
                0,
                &mut hosted,
            )
        };
        assert_eq!(created, S_OK);
        let mut hosting = Conpty {
            handle: hosted,
            api,
            managed_job: None,
        };
        let program = attach_child(
            &mut hosting,
            None,
            Some(
                "cmd.exe /d /v:on /c \"echo handoff-started& set /p answer=& \
                 echo got-!answer!& mode con\"",
            ),
            &None,
            None,
            false,
        )
        .unwrap();
        drop(host);

        // SAFETY: a live HPCON points to these three handles.
        let members = unsafe { &*(hosted as *const PseudoConsoleMembers) };
        // SAFETY: all four handles are open until `hosting` is dropped.
        let (mut session, unused) = unsafe {
            ConsoleHandoff::accept(
                members.signal as RawHandle,
                members.reference as RawHandle,
                members.server as RawHandle,
                program.raw_handle() as RawHandle,
            )
        }
        .unwrap();
        drop(unused);
        // The host above already has its pipes.
        session.terminal = terminal;
        // A console host closes its own handles once it has handed them over.
        drop(hosting);

        let mut pty = session.attach(137, 23).unwrap();
        let mut output = Vec::new();
        read_until(&mut pty, &mut output, "handoff-started");
        pty.writer().write_all(b"hello\r").unwrap();
        read_until(&mut pty, &mut output, "got-hello");
        // `mode con` reports the size the terminal asked for.
        read_until(&mut pty, &mut output, "137");

        let deadline = Instant::now() + WAIT;
        loop {
            if let Some(ChildEvent::Exited(code)) = pty.next_child_event() {
                assert_eq!(code, Some(0));
                break;
            }
            assert!(Instant::now() < deadline, "no exit event");
            std::thread::sleep(Duration::from_millis(10));
        }
        // With the program gone the host ends and closes its output.
        let mut buffer = [0; 4096];
        loop {
            match pty.reader().read(&mut buffer) {
                Err(error) => {
                    assert_eq!(error.kind(), ErrorKind::BrokenPipe);
                    break;
                }
                Ok(_ignored) => {
                    assert!(Instant::now() < deadline, "the console host stayed");
                    std::thread::sleep(Duration::from_millis(10));
                }
            }
        }
    }
}
