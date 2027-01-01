mod child;
mod conpty;
pub use conpty::{console_handoff_available, ConsoleHandoff, ConsoleHandoffPipes};
mod foreground;
pub use foreground::foreground;
mod pipes;
mod spsc;

use std::ffi::OsStr;
use std::io::{self, Write};
use std::iter::once;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::process::CommandExt;
use std::process::{Command, Stdio};
use std::sync::mpsc::TryRecvError;
use std::time::{Duration, Instant};

use crate::windows::child::ChildExitWatcher;
use crate::{
    ChildEvent, EventedPty, ExactExecutable, ManagedPtyShutdown, ProcessReadWrite,
    Winsize, WinsizeBuilder,
};
use windows_sys::Win32::Foundation::MAX_PATH;
use windows_sys::Win32::System::Threading::{CREATE_NEW_PROCESS_GROUP, CREATE_NO_WINDOW};

use conpty::Conpty as Backend;
use pipes::{EventedAnonRead as ReadPipe, EventedAnonWrite as WritePipe};

pub struct Pty {
    // Backend is required to be the first field, to ensure correct drop order. Dropping
    // `conout` before `backend` will cause a deadlock (with Conpty).
    backend: Backend,
    conout: ReadPipe,
    conin: WritePipe,
    read_token: corcovado::Token,
    write_token: corcovado::Token,
    child_event_token: corcovado::Token,
    child_watcher: ChildExitWatcher,
    managed_owned_tree: bool,
}

impl Pty {
    /// Name the terminal window that shows this session, so that windows its
    /// programs open appear in front of it. `window` is its native handle.
    pub fn set_owner_window(&self, window: u64) {
        self.backend
            .set_owner_window(window as usize as windows_sys::Win32::Foundation::HWND);
    }
}

impl Drop for Pty {
    fn drop(&mut self) {
        // Backend drops first and may wait for conout. A live reader alone is
        // insufficient when its bounded ring is full and VT has stopped.
        self.conout.discard_remaining();
    }
}

// Creates conpty instead of pty
// Windows Pseudo Console (ConPTY)
//
// `env`, when given, is applied on top of the inherited environment,
// overriding inherited variables of the same name. `None` inherits as-is.
//
// `shell` of `None` means no program was configured, and the default console
// host is used. Every ordinary terminal session remains in a kill-on-close Job
// Object so closing its owning route cannot detach the shell or descendants.
pub fn create_pty(
    shell: Option<&str>,
    args: Vec<String>,
    working_directory: &Option<String>,
    env: Option<Vec<(String, String)>>,
    columns: u16,
    rows: u16,
) -> Result<Pty, std::io::Error> {
    let exec = shell
        .map(|shell| build_shell_command_line(shell, &args))
        .transpose()?;
    conpty::new(
        None,
        exec.as_deref(),
        working_directory,
        env,
        true,
        true,
        columns,
        rows,
    )
}

/// Create one managed PTY from an already-opened exact executable.
///
/// The guard remains live through native process creation. The child receives
/// only the supplied application-owned environment and is suspended until it
/// is assigned to a kill-on-close Job Object.
pub fn create_exact_pty(
    executable: ExactExecutable,
    args: Vec<String>,
    working_directory: &Option<String>,
    environment: Vec<(String, String)>,
    columns: u16,
    rows: u16,
) -> Result<Pty, std::io::Error> {
    let program = executable.path().to_str().ok_or_else(|| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "the exact executable path is not valid Unicode",
        )
    })?;
    let program = win32_launch_path(program);
    let command_line = build_command_line(program, &args)?;
    let _replacement_guard = &executable.file;
    conpty::new(
        Some(program),
        Some(&command_line),
        working_directory,
        Some(environment),
        false,
        true,
        columns,
        rows,
    )
}

fn win32_launch_path(program: &str) -> &str {
    let Some(ordinary) = program.strip_prefix(r"\\?\") else {
        return program;
    };
    let [drive, b':', b'\\', ..] = ordinary.as_bytes() else {
        return program;
    };
    let limit = MAX_PATH as usize;
    if !drive.is_ascii_alphabetic()
        || ordinary.encode_utf16().take(limit).count() == limit
    {
        return program;
    }

    // Older .NET Framework applications can fail when the image is launched
    // through a verbatim path. Only change its spelling when Win32 confirms
    // that it would not normalize the ordinary path to a different target.
    if std::path::absolute(ordinary)
        .is_ok_and(|path| path.as_os_str() == OsStr::new(ordinary))
    {
        ordinary
    } else {
        program
    }
}

fn invalid_command_line() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, "invalid Windows launch string")
}

/// Interactive shell launches may carry one complete CMD command string.
/// CMD does not decode MSVC backslash-escaped quotes. /S removes only our outer
/// quotes, preserving the command's own quoted paths and shell syntax.
/// Structured exact-executable launches keep build_command_line's argv contract.
fn build_shell_command_line(program: &str, args: &[String]) -> io::Result<String> {
    let basename = program.rsplit(['/', '\\']).next().unwrap_or(program);
    let command_tail = args.split_last().filter(|(_, prefix)| {
        (basename.eq_ignore_ascii_case("cmd") || basename.eq_ignore_ascii_case("cmd.exe"))
            && prefix.last().is_some_and(|flag| {
                flag.eq_ignore_ascii_case("/C") || flag.eq_ignore_ascii_case("/K")
            })
    });
    let Some((command, prefix)) = command_tail else {
        return build_command_line(program, args);
    };
    // Validate before allocating the command or its native UTF-16 copy. Reuse
    // the existing prefix validator; count the raw tail, separator and quotes.
    let prefix_line = build_command_line(program, prefix)?;
    let add_strip_quotes = !prefix.iter().any(|flag| flag.eq_ignore_ascii_case("/S"));
    let overhead = if add_strip_quotes { 6 } else { 3 };
    let remaining = conpty::MAX_NATIVE_STRING_UNITS
        .checked_sub(1 + prefix_line.encode_utf16().count() + overhead)
        .ok_or_else(invalid_command_line)?;
    let mut units = 0;
    for character in command.chars() {
        units += character.len_utf16();
        if character == '\0' || units > remaining {
            return Err(invalid_command_line());
        }
    }
    // /S must precede /C or /K: everything after that switch is CMD language.
    let mut line = if add_strip_quotes {
        let (mode, switches) = prefix.split_last().ok_or_else(invalid_command_line)?;
        format!("{} /S {mode}", build_command_line(program, switches)?)
    } else {
        prefix_line
    };
    line.push_str(" \"");
    line.push_str(command);
    line.push('"');
    Ok(line)
}

fn quoted_argument_units(argument: &str, limit: usize) -> io::Result<usize> {
    let mut units = 0usize;
    let mut needs_quotes = argument.is_empty();
    let mut extra_escapes = 0usize;
    let mut backslashes = 0usize;
    for character in argument.chars() {
        units = units
            .checked_add(character.len_utf16())
            .filter(|units| *units <= limit)
            .ok_or_else(invalid_command_line)?;
        match character {
            '\0' => return Err(invalid_command_line()),
            '\\' => backslashes += 1,
            '"' => {
                needs_quotes = true;
                extra_escapes += backslashes + 1;
                backslashes = 0;
            }
            _ => {
                needs_quotes |= character.is_whitespace();
                backslashes = 0;
            }
        }
    }
    // Counts above are bounded by the native string limit. A quoted argument
    // adds one escape per quote/backslash before a quote, doubles trailing
    // backslashes, and adds its two surrounding quotes.
    if needs_quotes {
        units += extra_escapes + backslashes + 2;
    }
    if units > limit {
        Err(invalid_command_line())
    } else {
        Ok(units)
    }
}

/// Build the single UTF-16 command line consumed by CreateProcessW using the
/// documented CommandLineToArgvW/MSVC escaping rules. Joining argv with spaces
/// corrupts paths, commands, and Unicode-adjacent quoting as soon as an
/// argument contains whitespace or a literal quote.
fn build_command_line(program: &str, args: &[String]) -> io::Result<String> {
    quote_arguments(std::iter::once(program).chain(args.iter().map(String::as_str)))
}

/// Quote the arguments for a Windows API that takes the program separately,
/// such as ShellExecuteExW, so that the started process reads them back exactly.
pub fn join_arguments(args: &[String]) -> io::Result<String> {
    quote_arguments(args.iter().map(String::as_str))
}

fn quote_arguments<'a>(
    arguments: impl Iterator<Item = &'a str> + Clone,
) -> io::Result<String> {
    let mut remaining = conpty::MAX_NATIVE_STRING_UNITS - 1;
    for (index, argument) in arguments.clone().enumerate() {
        if index != 0 {
            remaining = remaining.checked_sub(1).ok_or_else(invalid_command_line)?;
        }
        remaining -= quoted_argument_units(argument, remaining)?;
    }
    // Keep the established quoting contract. Only bounded arguments reach its
    // allocations; validation includes expansion, separators and final NUL.
    Ok(arguments
        .map(quote_windows_argument)
        .collect::<Vec<_>>()
        .join(" "))
}

fn quote_windows_argument(argument: &str) -> String {
    if !argument.is_empty()
        && !argument
            .chars()
            .any(|character| character.is_whitespace() || character == '"')
    {
        return argument.to_string();
    }

    let mut quoted = String::with_capacity(argument.len() + 2);
    quoted.push('"');
    let mut backslashes = 0usize;
    for character in argument.chars() {
        match character {
            '\\' => backslashes += 1,
            '"' => {
                quoted.extend(std::iter::repeat_n('\\', backslashes * 2 + 1));
                quoted.push('"');
                backslashes = 0;
            }
            _ => {
                quoted.extend(std::iter::repeat_n('\\', backslashes));
                backslashes = 0;
                quoted.push(character);
            }
        }
    }
    // Backslashes immediately before the closing quote must be doubled.
    quoted.extend(std::iter::repeat_n('\\', backslashes * 2));
    quoted.push('"');
    quoted
}

impl Pty {
    fn new(
        backend: impl Into<Backend>,
        conout: impl Into<ReadPipe>,
        conin: impl Into<WritePipe>,
        child_watcher: ChildExitWatcher,
        managed_owned_tree: bool,
    ) -> Self {
        Self {
            backend: backend.into(),
            conout: conout.into(),
            conin: conin.into(),
            read_token: 0.into(),
            write_token: 0.into(),
            child_event_token: 0.into(),
            child_watcher,
            managed_owned_tree,
        }
    }

    pub fn child_watcher(&self) -> &ChildExitWatcher {
        &self.child_watcher
    }
}

impl ProcessReadWrite for Pty {
    type Reader = ReadPipe;
    type Writer = WritePipe;

    #[inline]
    fn register(
        &mut self,
        poll: &corcovado::Poll,
        token: &mut dyn Iterator<Item = corcovado::Token>,
        interest: corcovado::Ready,
        poll_opts: corcovado::PollOpt,
    ) -> io::Result<()> {
        self.read_token = token.next().unwrap();
        self.write_token = token.next().unwrap();

        if interest.is_readable() {
            poll.register(
                &self.conout,
                self.read_token,
                corcovado::Ready::readable(),
                poll_opts,
            )?
        } else {
            poll.register(
                &self.conout,
                self.read_token,
                corcovado::Ready::empty(),
                poll_opts,
            )?
        }
        if interest.is_writable() {
            poll.register(
                &self.conin,
                self.write_token,
                corcovado::Ready::writable(),
                poll_opts,
            )?
        } else {
            poll.register(
                &self.conin,
                self.write_token,
                corcovado::Ready::empty(),
                poll_opts,
            )?
        }

        self.child_event_token = token.next().unwrap();
        poll.register(
            self.child_watcher.event_rx(),
            self.child_event_token,
            corcovado::Ready::readable(),
            poll_opts,
        )?;

        Ok(())
    }

    #[inline]
    fn reregister(
        &mut self,
        poll: &corcovado::Poll,
        interest: corcovado::Ready,
        poll_opts: corcovado::PollOpt,
    ) -> io::Result<()> {
        if interest.is_readable() {
            poll.reregister(
                &self.conout,
                self.read_token,
                corcovado::Ready::readable(),
                poll_opts,
            )?;
        } else {
            poll.reregister(
                &self.conout,
                self.read_token,
                corcovado::Ready::empty(),
                poll_opts,
            )?;
        }
        if interest.is_writable() {
            poll.reregister(
                &self.conin,
                self.write_token,
                corcovado::Ready::writable(),
                poll_opts,
            )?;
        } else {
            poll.reregister(
                &self.conin,
                self.write_token,
                corcovado::Ready::empty(),
                poll_opts,
            )?;
        }

        poll.reregister(
            self.child_watcher.event_rx(),
            self.child_event_token,
            corcovado::Ready::readable(),
            poll_opts,
        )?;

        Ok(())
    }

    #[inline]
    fn deregister(&mut self, poll: &corcovado::Poll) -> io::Result<()> {
        poll.deregister(&self.conout)?;
        poll.deregister(&self.conin)?;
        poll.deregister(self.child_watcher.event_rx())?;
        Ok(())
    }

    #[inline]
    fn reader(&mut self) -> &mut Self::Reader {
        &mut self.conout
    }

    #[inline]
    fn read_token(&self) -> corcovado::Token {
        self.read_token
    }

    #[inline]
    fn writer(&mut self) -> &mut Self::Writer {
        &mut self.conin
    }

    #[inline]
    fn write_token(&self) -> corcovado::Token {
        self.write_token
    }

    #[inline]
    fn set_winsize(
        &mut self,
        winsize_builder: WinsizeBuilder,
    ) -> Result<(), std::io::Error> {
        let winsize: Winsize = winsize_builder.build();
        self.backend.on_resize(winsize)
    }
}

impl EventedPty for Pty {
    fn child_event_token(&self) -> corcovado::Token {
        self.child_event_token
    }

    fn next_child_event(&mut self) -> Option<ChildEvent> {
        match self.child_watcher.event_rx().try_recv() {
            Ok(ev) => Some(ev),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(ChildEvent::Exited(None)),
        }
    }

    fn shutdown_owned_process_tree(&mut self) -> io::Result<ManagedPtyShutdown> {
        if !self.managed_owned_tree {
            return Ok(ManagedPtyShutdown::NotManaged);
        }
        self.conout.discard_remaining();
        let _ = self.conin.write_all(&[0x03]);
        if wait_for_job_empty(&self.backend, Duration::from_secs(2))? {
            return Ok(ManagedPtyShutdown::Graceful);
        }
        self.backend.terminate_managed_job()?;
        if wait_for_job_empty(&self.backend, Duration::from_secs(3))? {
            Ok(ManagedPtyShutdown::Forced)
        } else {
            Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "the managed Job Object did not terminate within the force budget",
            ))
        }
    }
}

fn wait_for_job_empty(backend: &Backend, timeout: Duration) -> io::Result<bool> {
    let deadline = Instant::now() + timeout;
    loop {
        if backend.managed_job_is_empty()? {
            return Ok(true);
        }
        if Instant::now() >= deadline {
            return Ok(false);
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn cmdline(shell: Option<&str>) -> String {
    if let Some(shell) = shell.filter(|shell| !shell.is_empty()) {
        return shell.to_string();
    }

    once("powershell")
        // .chain(shell.args().iter().map(|a| a.as_ref()))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Converts the string slice into a Windows-standard representation for "W"-
/// suffixed function variants, which accept UTF-16 encoded string values.
pub fn win32_string<S: AsRef<OsStr> + ?Sized>(value: &S) -> Vec<u16> {
    OsStr::new(value).encode_wide().chain(once(0)).collect()
}

pub fn spawn_daemon<I, S>(program: &str, args: I) -> io::Result<()>
where
    I: IntoIterator<Item = S> + Copy,
    S: AsRef<OsStr>,
{
    Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NEW_PROCESS_GROUP | CREATE_NO_WINDOW)
        .spawn()
        .map(|_| ())
}

#[cfg(test)]
mod command_line_tests {
    use super::*;

    #[test]
    fn quotes_program_arguments_spaces_unicode_and_embedded_quotes() {
        let args = vec![
            "--cd".to_string(),
            "/home/alice/work tree/项目".to_string(),
            "say \"hello\"".to_string(),
            r"C:\trailing path\".to_string(),
            String::new(),
        ];
        assert_eq!(
            build_command_line(r"C:\Program Files\PowerShell\7\pwsh.exe", &args).unwrap(),
            r#""C:\Program Files\PowerShell\7\pwsh.exe" --cd "/home/alice/work tree/项目" "say \"hello\"" "C:\trailing path\\" """#
        );
    }

    #[test]
    fn joins_arguments_without_a_program_for_shell_execute() {
        let args = vec![
            "--working-dir".to_string(),
            r"C:\Users\fixture\work tree".to_string(),
            r#"--shell-arg=say "hello""#.to_string(),
            "--shell-arg=--".to_string(),
        ];
        assert_eq!(
            join_arguments(&args).unwrap(),
            r#"--working-dir "C:\Users\fixture\work tree" "--shell-arg=say \"hello\"" --shell-arg=--"#
        );
        assert_eq!(join_arguments(&[]).unwrap(), "");
        assert!(join_arguments(&["embedded\0nul".into()]).is_err());
        assert!(join_arguments(&["x".repeat(conpty::MAX_NATIVE_STRING_UNITS)]).is_err());
    }

    #[test]
    fn leaves_simple_arguments_unquoted() {
        assert_eq!(
            build_command_line("wsl.exe", &["--distribution".into(), "Ubuntu".into()])
                .unwrap(),
            "wsl.exe --distribution Ubuntu"
        );
    }

    #[test]
    fn cmd_shell_command_preserves_native_quotes_without_changing_exact_argv() {
        let command = r#"set "FIXTURE=hello world" & call "%FIXTURE_ROOT%\hook.cmd""#;
        for program in ["cmd.exe", r"C:\Windows\System32\CMD.EXE", "cmd"] {
            for mode in ["/C", "/k"] {
                let args = vec!["/D".into(), mode.into(), command.into()];
                let expected = format!("{program} /D /S {mode} \"{command}\"");
                assert_eq!(build_shell_command_line(program, &args).unwrap(), expected);
                assert!(build_command_line(program, &args)
                    .unwrap()
                    .contains(r#"\"FIXTURE"#));
                let with_s = vec!["/D".into(), "/S".into(), mode.into(), command.into()];
                assert_eq!(
                    build_shell_command_line(program, &with_s).unwrap(),
                    expected
                );
            }
        }
        for program in ["pwsh.exe", "not-cmd.exe"] {
            let args = vec!["/K".into(), command.into()];
            assert_eq!(
                build_shell_command_line(program, &args).unwrap(),
                build_command_line(program, &args).unwrap()
            );
        }
        let args = vec!["/C".into(), "fixture.cmd".into(), "literal argument".into()];
        assert_eq!(
            build_shell_command_line("cmd.exe", &args).unwrap(),
            build_command_line("cmd.exe", &args).unwrap()
        );
    }

    #[test]
    fn cmd_shell_command_retains_native_length_and_nul_guards() {
        for prefix in [vec!["/K".to_string()], vec!["/S".into(), "/K".into()]] {
            let empty = build_shell_command_line(
                "cmd.exe",
                &[prefix.clone(), vec![String::new()]].concat(),
            )
            .unwrap();
            let available =
                conpty::MAX_NATIVE_STRING_UNITS - 1 - empty.encode_utf16().count();
            for tail in [
                "x".repeat(available),
                format!("{}x", "🙂".repeat((available - 1) / 2)),
            ] {
                let mut args = prefix.clone();
                args.push(tail);
                assert!(build_shell_command_line("cmd.exe", &args).is_ok());
            }
            for tail in ["x".repeat(available + 1), "bad\0tail".into()] {
                let mut args = prefix.clone();
                args.push(tail);
                assert_eq!(
                    build_shell_command_line("cmd.exe", &args)
                        .unwrap_err()
                        .kind(),
                    io::ErrorKind::InvalidInput
                );
            }
        }
    }
}

#[cfg(test)]
mod command_boundary_tests {
    use super::*;

    #[test]
    fn command_limit_counts_utf16_and_all_argument_separators() {
        let accepted = build_command_line("p", &["a".repeat(32_764)]).unwrap();
        assert_eq!(accepted.encode_utf16().count(), 32_766);
        assert!(build_command_line("p", &["a".repeat(32_765)]).is_err());
        let accepted = build_command_line("p", &["🙂".repeat(16_382)]).unwrap();
        assert_eq!(accepted.encode_utf16().count(), 32_766);
        assert!(build_command_line("p", &["🙂".repeat(16_383)]).is_err());
        assert!(build_command_line("p", &vec![String::new(); 10_921]).is_ok());
        assert!(build_command_line("p", &vec![String::new(); 10_922]).is_err());
    }

    #[test]
    fn quoted_expansion_is_included_at_the_exact_native_boundary() {
        let accepted_argument = format!("z {}", "\\".repeat(16_380));
        let accepted = build_command_line("p", &[accepted_argument]).unwrap();
        assert_eq!(accepted.encode_utf16().count(), 32_766);
        let rejected_argument = format!("z {}", "\\".repeat(16_381));
        assert!(build_command_line("p", &[rejected_argument]).is_err());
        assert!(build_command_line("p", &["\0".into()]).is_err());
    }
}

#[cfg(test)]
mod exact_spawn_tests {
    use std::path::PathBuf;
    use std::time::Duration;

    use corcovado::{event::Events, Poll, PollOpt, Ready, Token};

    use super::*;

    /// How long a program may take to start and fill the output ring. This is
    /// setup for the close tests, not something they assert: PowerShell has
    /// needed more than ten seconds to start on a loaded machine. Their close
    /// budgets begin after this wait.
    const SATURATION_ALLOWANCE: Duration = Duration::from_secs(60);

    /// Waits for the ring to fill. Returns whether it did, what it held, and
    /// how long that took, so a failure tells a silent program from a slow one.
    fn wait_for_saturation(pty: &Pty) -> (bool, usize, Duration) {
        let started = Instant::now();
        while !pty.conout.is_saturated() && started.elapsed() < SATURATION_ALLOWANCE {
            std::thread::sleep(Duration::from_millis(1));
        }
        let buffered = pty.conout.buffered_bytes();
        (pty.conout.is_saturated(), buffered, started.elapsed())
    }

    /// The wait must outlast a program that is slow to write. This one stays
    /// silent for longer than the ten seconds that once failed a close test.
    #[test]
    fn native_conpty_saturation_wait_covers_a_slow_program() {
        let command = "Start-Sleep -Seconds 11; \
                       while ($true) { [Console]::Out.Write(('x' * 4096)) }";
        let pty = create_pty(
            Some("powershell.exe"),
            vec![
                "-NoLogo".into(),
                "-NoProfile".into(),
                "-NonInteractive".into(),
                "-Command".into(),
                command.into(),
            ],
            &None,
            None,
            80,
            24,
        )
        .expect("slow fixture starts");
        let (saturated, buffered, waited) = wait_for_saturation(&pty);
        assert!(saturated, "{buffered} bytes after {waited:?}");
        assert!(waited >= Duration::from_secs(10), "{waited:?}");
    }

    #[test]
    fn native_conpty_saturated_shutdown_and_drop_release_exact_processes() {
        use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
        use windows_sys::Win32::Foundation::WAIT_OBJECT_0;
        use windows_sys::Win32::System::Threading::{OpenProcess, WaitForSingleObject};

        let script = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/shutdown-output.ps1");
        for explicit_shutdown in [false, true, false, true] {
            let mut pty = create_pty(
                Some("powershell.exe"),
                vec![
                    "-NoLogo".into(),
                    "-NoProfile".into(),
                    "-NonInteractive".into(),
                    "-File".into(),
                    script.to_string_lossy().into_owned(),
                ],
                &None,
                None,
                80,
                24,
            )
            .expect("native output fixture starts");
            // Preserve the kernel identity before teardown, not a later PID
            // lookup. Querying saturation observes the actual native pipe.
            // SAFETY: the live watcher supplies the just-created child identity;
            // request synchronization only, with no borrowed handle ownership.
            let process = unsafe {
                OpenProcess(0x0010_0000, 0, pty.child_watcher.pid().unwrap().get())
            };
            assert!(!process.is_null(), "fixture synchronization handle");
            // SAFETY: OpenProcess transferred one owned non-null handle.
            let process = unsafe { OwnedHandle::from_raw_handle(process) };
            let (saturated, buffered, waited) = wait_for_saturation(&pty);
            let started = Instant::now();
            if explicit_shutdown {
                assert_ne!(
                    pty.shutdown_owned_process_tree().unwrap(),
                    ManagedPtyShutdown::NotManaged
                );
                assert!(pty.backend.managed_job_is_empty().unwrap());
                // Repeated requests must not add another grace wait.
                assert_eq!(
                    pty.shutdown_owned_process_tree().unwrap(),
                    ManagedPtyShutdown::Graceful
                );
            }
            drop(pty);
            let remaining = Duration::from_secs(10).saturating_sub(started.elapsed());
            assert_eq!(
                unsafe {
                    WaitForSingleObject(
                        process.as_raw_handle(),
                        remaining.as_millis() as u32,
                    )
                },
                WAIT_OBJECT_0
            );
            assert!(
                saturated,
                "real ConPTY output filled its consumer ring: {buffered} bytes after {waited:?}"
            );
            assert!(started.elapsed() < Duration::from_secs(10));
            eprintln!("native saturated ConPTY close (explicit={explicit_shutdown}): {} microseconds; exact process exited", started.elapsed().as_micros());
        }
    }

    /// Closing a pane must not depend on its program: one that never reads its
    /// input, while silent or while flooding output that nothing consumes.
    #[test]
    fn native_conpty_close_completes_while_the_program_never_reads_input() {
        use std::io::Write;
        use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
        use std::sync::mpsc;
        use windows_sys::Win32::Foundation::WAIT_OBJECT_0;
        use windows_sys::Win32::System::Threading::{OpenProcess, WaitForSingleObject};

        for (label, command) in [
            ("silent", "Start-Sleep -Seconds 120"),
            (
                "flooding",
                "while ($true) { [Console]::Out.Write(('x' * 4096)) }",
            ),
        ] {
            let mut pty = create_pty(
                Some("powershell.exe"),
                vec![
                    "-NoLogo".into(),
                    "-NoProfile".into(),
                    "-NonInteractive".into(),
                    "-Command".into(),
                    command.into(),
                ],
                &None,
                None,
                80,
                24,
            )
            .expect("non-reading fixture starts");
            // SAFETY: the live watcher supplies the just-created child identity;
            // request synchronization only, with no borrowed handle ownership.
            let process = unsafe {
                OpenProcess(0x0010_0000, 0, pty.child_watcher.pid().unwrap().get())
            };
            assert!(!process.is_null(), "fixture synchronization handle");
            // SAFETY: OpenProcess transferred one owned non-null handle.
            let process = unsafe { OwnedHandle::from_raw_handle(process) };
            if label == "flooding" {
                let (saturated, buffered, waited) = wait_for_saturation(&pty);
                assert!(
                    saturated,
                    "output filled its consumer ring: {buffered} bytes after {waited:?}"
                );
            }

            // Queue far more input than the ring and the native pipe hold, or
            // stop early once the console host takes nothing more.
            let chunk = [b'x'; 4096];
            let deadline = Instant::now() + Duration::from_secs(20);
            let (mut sent, mut stalled) = (0, 0);
            while sent < 1 << 20 && stalled < 200 && Instant::now() < deadline {
                let accepted = pty.writer().write(&chunk).unwrap();
                sent += accepted;
                if accepted == 0 {
                    stalled += 1;
                    std::thread::sleep(Duration::from_millis(1));
                } else {
                    stalled = 0;
                }
            }

            let (dropped, observed) = mpsc::channel();
            let started = Instant::now();
            let closer = std::thread::spawn(move || {
                drop(pty);
                let _ = dropped.send(());
            });
            observed
                .recv_timeout(Duration::from_secs(20))
                .unwrap_or_else(|_| panic!("closing the {label} pane did not complete"));
            closer.join().unwrap();
            // SAFETY: the owned synchronization handle outlives this wait.
            let exited = unsafe { WaitForSingleObject(process.as_raw_handle(), 10_000) };
            assert_eq!(exited, WAIT_OBJECT_0, "the {label} program exited");
            eprintln!(
                "native ConPTY close ({label}): {sent} bytes of unread input accepted, \
                 input stalled: {}, closed in {} microseconds",
                stalled >= 200,
                started.elapsed().as_micros()
            );
        }
    }

    #[test]
    fn exact_spawn_uses_explicit_program_and_does_not_inherit_path() {
        let system_root = std::env::var("SystemRoot").unwrap();
        let executable = crate::ExactExecutable::open(
            &PathBuf::from(&system_root).join("System32/cmd.exe"),
        )
        .unwrap();
        let pty = create_exact_pty(
            executable,
            vec![
                "/D".into(),
                "/S".into(),
                "/C".into(),
                "if defined PATH (exit 73) else (exit 0)".into(),
            ],
            &None,
            vec![("SystemRoot".into(), system_root)],
            80,
            24,
        )
        .unwrap();

        let mut events = Events::with_capacity(1);
        let poll = Poll::new().unwrap();
        poll.register(
            pty.child_watcher().event_rx(),
            Token::from(0usize),
            Ready::readable(),
            PollOpt::oneshot(),
        )
        .unwrap();
        poll.poll(&mut events, Some(Duration::from_secs(5)))
            .unwrap();

        assert!(matches!(
            pty.child_watcher().event_rx().try_recv(),
            Ok(ChildEvent::Exited(Some(0)))
        ));
    }
}
