//! Terminal modes on Unix, through `termios`.

use std::io;

const INPUT: libc::c_int = libc::STDIN_FILENO;

/// The modes to put back.
pub struct Saved(libc::termios);

fn check(result: libc::c_int) -> io::Result<libc::c_int> {
    if result < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(result)
    }
}

/// Raw mode: no echo, no line editing, and no signals from keys.
pub fn enter_raw() -> io::Result<Saved> {
    // SAFETY: a zeroed `termios` is only an output buffer for `tcgetattr`.
    let mut modes: libc::termios = unsafe { std::mem::zeroed() };
    // SAFETY: `modes` is a valid, writable `termios`.
    check(unsafe { libc::tcgetattr(INPUT, &mut modes) })?;
    let saved = Saved(modes);
    let mut raw = modes;
    // SAFETY: `raw` is a valid `termios` that `cfmakeraw` edits in place.
    unsafe { libc::cfmakeraw(&mut raw) };
    // SAFETY: `raw` was read from this terminal and then edited.
    check(unsafe { libc::tcsetattr(INPUT, libc::TCSAFLUSH, &raw) })?;
    Ok(saved)
}

pub fn restore(saved: &Saved) -> io::Result<()> {
    // SAFETY: the value came from `tcgetattr` on the same terminal.
    check(unsafe { libc::tcsetattr(INPUT, libc::TCSADRAIN, &saved.0) })?;
    Ok(())
}

pub fn size() -> Option<(usize, usize)> {
    // SAFETY: a zeroed `winsize` is only an output buffer.
    let mut size: libc::winsize = unsafe { std::mem::zeroed() };
    // SAFETY: TIOCGWINSZ writes one `winsize` and keeps no pointer.
    let result = unsafe { libc::ioctl(libc::STDOUT_FILENO, libc::TIOCGWINSZ, &mut size) };
    (result == 0 && size.ws_col > 0 && size.ws_row > 0)
        .then(|| (usize::from(size.ws_col), usize::from(size.ws_row)))
}

/// Wait at most `milliseconds` for input and read what is there.
pub fn read(milliseconds: u32) -> io::Result<Vec<u8>> {
    let mut wait = libc::pollfd {
        fd: INPUT,
        events: libc::POLLIN,
        revents: 0,
    };
    let timeout = libc::c_int::try_from(milliseconds).unwrap_or(libc::c_int::MAX);
    // SAFETY: one valid `pollfd`, and the count says one.
    let ready = unsafe { libc::poll(&mut wait, 1, timeout) };
    if ready < 0 {
        let error = io::Error::last_os_error();
        return if error.kind() == io::ErrorKind::Interrupted {
            Ok(Vec::new())
        } else {
            Err(error)
        };
    }
    if ready == 0 {
        return Ok(Vec::new());
    }
    let mut buffer = [0_u8; 4096];
    // SAFETY: the pointer and length describe `buffer`.
    let read = unsafe { libc::read(INPUT, buffer.as_mut_ptr().cast(), buffer.len()) };
    let read = usize::try_from(read).map_err(|_| io::Error::last_os_error())?;
    if read == 0 {
        return Err(io::Error::new(
            io::ErrorKind::UnexpectedEof,
            "the terminal closed",
        ));
    }
    Ok(buffer.get(..read).unwrap_or_default().to_vec())
}

extern "C" fn noted(_: libc::c_int) {}

/// Catches Ctrl+C while another program is in the foreground. A handler, not
/// "ignore", because a child inherits an ignored signal and must not.
pub struct Shield(Option<libc::sigaction>);

impl Shield {
    pub fn new() -> Self {
        // SAFETY: a zeroed `sigaction` is a valid starting value.
        let mut action: libc::sigaction = unsafe { std::mem::zeroed() };
        // SAFETY: as above, used only as an output buffer.
        let mut previous: libc::sigaction = unsafe { std::mem::zeroed() };
        action.sa_sigaction = noted as extern "C" fn(libc::c_int) as usize;
        action.sa_flags = libc::SA_RESTART;
        // SAFETY: the handler does nothing, so it is async-signal-safe.
        let installed = unsafe { libc::sigaction(libc::SIGINT, &action, &mut previous) };
        Self((installed == 0).then_some(previous))
    }
}

impl Drop for Shield {
    fn drop(&mut self) {
        if let Some(previous) = &self.0 {
            // SAFETY: `previous` was filled by `sigaction` for this signal.
            unsafe {
                libc::sigaction(libc::SIGINT, previous, std::ptr::null_mut());
            }
        }
    }
}
