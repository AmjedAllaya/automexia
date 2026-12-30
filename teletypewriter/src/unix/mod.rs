#![cfg(unix)]

#[cfg(any(target_os = "macos", test))]
mod macos;
mod passwd;
mod pty_name;
mod signals;
use passwd::get_pw_entry;
#[cfg(test)]
mod boundary_tests;
mod foreground;
pub use foreground::foreground;

extern crate libc;

use crate::{
    ChildEvent, EventedPty, ExactExecutable, ManagedPtyShutdown, ProcessReadWrite,
    Winsize, WinsizeBuilder,
};
use corcovado::unix::EventedFd;
#[cfg(target_os = "macos")]
use macos::*;
use signal_hook::consts as sigconsts;
use signals::Signals;
use std::ffi::CString;
use std::fs::File;
use std::io;
use std::io::Error;
use std::mem::MaybeUninit;
use std::ops::Deref;
#[cfg(not(any(target_os = "linux", target_os = "macos")))]
use std::os::fd::FromRawFd;
use std::os::fd::OwnedFd;
use std::os::fd::{AsRawFd, RawFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::ptr;
use std::sync::Arc;
use std::time::{Duration, Instant};

#[cfg(all(target_os = "linux", not(target_env = "musl")))]
const TIOCSWINSZ: libc::c_ulong = 0x5414;
#[cfg(all(target_os = "linux", target_env = "musl"))]
const TIOCSWINSZ: libc::c_int = 0x5414;
#[cfg(target_os = "freebsd")]
const TIOCSWINSZ: libc::c_ulong = 0x80087467;
#[cfg(target_os = "macos")]
const TIOCSWINSZ: libc::c_ulong = 2148037735;

#[link(name = "util")]
extern "C" {
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    fn openpty(
        main: *mut libc::c_int,
        child: *mut libc::c_int,
        name: *mut libc::c_char,
        termp: *const libc::termios,
        winsize: *const Winsize,
    ) -> libc::pid_t;

    fn waitpid(
        pid: libc::pid_t,
        status: *mut libc::c_int,
        options: libc::c_int,
    ) -> libc::pid_t;

}

pub struct Pty {
    pub child: Child,
    file: File,
    token: corcovado::Token,
    signals_token: corcovado::Token,
    signals: Signals,
    managed_owned_tree: bool,
    managed_leader_reaped: bool,
    managed_reconciled: bool,
}

impl Deref for Pty {
    type Target = Child;
    fn deref(&self) -> &Child {
        &self.child
    }
}

impl io::Write for Pty {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        match unsafe {
            libc::write(
                *self.child,
                buf.as_ptr() as *const _,
                buf.len() as libc::size_t,
            )
        } {
            n if n >= 0 => Ok(n as usize),
            _ => Err(io::Error::last_os_error()),
        }
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl io::Read for Pty {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match unsafe {
            libc::read(
                *self.child,
                buf.as_mut_ptr() as *mut _,
                buf.len() as libc::size_t,
            )
        } {
            n if n >= 0 => Ok(n as usize),
            _ => Err(io::Error::last_os_error()),
        }
    }
}

impl ProcessReadWrite for Pty {
    type Reader = File;
    type Writer = File;

    #[inline]
    fn reader(&mut self) -> &mut File {
        &mut self.file
    }

    #[inline]
    fn read_token(&self) -> corcovado::Token {
        self.token
    }

    #[inline]
    fn writer(&mut self) -> &mut File {
        &mut self.file
    }

    #[inline]
    fn write_token(&self) -> corcovado::Token {
        self.token
    }

    #[inline]
    fn set_winsize(&mut self, winsize: WinsizeBuilder) -> Result<(), std::io::Error> {
        self.child.set_winsize(winsize)
    }

    #[inline]
    fn register(
        &mut self,
        poll: &corcovado::Poll,
        token: &mut dyn Iterator<Item = corcovado::Token>,
        interest: corcovado::Ready,
        poll_opts: corcovado::PollOpt,
    ) -> io::Result<()> {
        self.token = token.next().unwrap();
        poll.register(
            &EventedFd(&self.file.as_raw_fd()),
            self.token,
            interest,
            poll_opts,
        )?;

        self.signals_token = token.next().unwrap();
        poll.register(
            &self.signals,
            self.signals_token,
            corcovado::Ready::readable(),
            corcovado::PollOpt::level(),
        )
    }

    fn reregister(
        &mut self,
        poll: &corcovado::Poll,
        interest: corcovado::Ready,
        poll_opts: corcovado::PollOpt,
    ) -> io::Result<()> {
        poll.reregister(
            &EventedFd(&self.file.as_raw_fd()),
            self.token,
            interest,
            poll_opts,
        )?;

        poll.reregister(
            &self.signals,
            self.signals_token,
            corcovado::Ready::readable(),
            corcovado::PollOpt::level(),
        )
    }

    fn deregister(&mut self, poll: &corcovado::Poll) -> io::Result<()> {
        poll.deregister(&EventedFd(&self.file.as_raw_fd()))?;
        poll.deregister(&self.signals)
    }
}

// From alacritty: https://github.com/alacritty/alacritty/blob/2df8f860b960d7c96efaf4f059fe2fbbdce82bcc/alacritty_terminal/src/tty/mod.rs#L83
/// Check if a terminfo entry exists on the system.
pub fn terminfo_exists(terminfo: &str) -> bool {
    // Get first terminfo character for the parent directory.
    let first = terminfo.get(..1).unwrap_or_default();
    let first_hex = format!("{:x}", first.chars().next().unwrap_or_default() as usize);

    // Return true if the terminfo file exists at the specified location.
    macro_rules! check_path {
        ($path:expr) => {
            if $path.join(first).join(terminfo).exists()
                || $path.join(&first_hex).join(terminfo).exists()
            {
                return true;
            }
        };
    }

    if let Some(dir) = std::env::var_os("TERMINFO") {
        check_path!(PathBuf::from(&dir));
    } else if let Some(home) = dirs::home_dir() {
        check_path!(home.join(".terminfo"));
    }

    if let Ok(dirs) = std::env::var("TERMINFO_DIRS") {
        for dir in dirs.split(':') {
            check_path!(PathBuf::from(dir));
        }
    }

    if let Ok(prefix) = std::env::var("PREFIX") {
        let path = PathBuf::from(prefix);
        check_path!(path.join("etc/terminfo"));
        check_path!(path.join("lib/terminfo"));
        check_path!(path.join("share/terminfo"));
    }

    check_path!(PathBuf::from("/etc/terminfo"));
    check_path!(PathBuf::from("/lib/terminfo"));
    check_path!(PathBuf::from("/usr/share/terminfo"));
    check_path!(PathBuf::from("/boot/system/data/terminfo"));

    // No valid terminfo path has been found.
    false
}

pub fn create_termp(utf8: bool) -> libc::termios {
    // musl libc does not provide c_ispeed and c_ospeed fields in struct termios.
    #[cfg(target_os = "linux")]
    let mut term = libc::termios {
        c_iflag: libc::ICRNL | libc::IXON | libc::IXANY | libc::IMAXBEL | libc::BRKINT,
        c_oflag: libc::OPOST | libc::ONLCR,
        c_cflag: libc::CREAD | libc::CS8 | libc::HUPCL,
        c_lflag: libc::ICANON
            | libc::ISIG
            | libc::IEXTEN
            | libc::ECHO
            | libc::ECHOE
            | libc::ECHOK
            | libc::ECHOKE
            | libc::ECHOCTL,
        c_cc: Default::default(),
        #[cfg(not(target_env = "musl"))]
        c_ispeed: Default::default(),
        #[cfg(not(target_env = "musl"))]
        c_ospeed: Default::default(),
        #[cfg(target_env = "musl")]
        __c_ispeed: Default::default(),
        #[cfg(target_env = "musl")]
        __c_ospeed: Default::default(),
        c_line: 0,
    };

    #[cfg(any(target_os = "macos", target_os = "freebsd"))]
    let mut term = libc::termios {
        c_iflag: libc::ICRNL | libc::IXON | libc::IXANY | libc::IMAXBEL | libc::BRKINT,
        c_oflag: libc::OPOST | libc::ONLCR,
        c_cflag: libc::CREAD | libc::CS8 | libc::HUPCL,
        c_lflag: libc::ICANON
            | libc::ISIG
            | libc::IEXTEN
            | libc::ECHO
            | libc::ECHOE
            | libc::ECHOK
            | libc::ECHOKE
            | libc::ECHOCTL,
        c_cc: Default::default(),
        c_ispeed: Default::default(),
        c_ospeed: Default::default(),
    };

    #[cfg(not(target_os = "freebsd"))]
    {
        // Enable utf8 support if requested
        if utf8 {
            term.c_iflag |= libc::IUTF8;
        }
    }

    // Set supported terminal characters
    term.c_cc[libc::VEOF] = 4;
    term.c_cc[libc::VEOL] = 255;
    term.c_cc[libc::VEOL2] = 255;
    term.c_cc[libc::VERASE] = 0x7f;
    term.c_cc[libc::VWERASE] = 23;
    term.c_cc[libc::VKILL] = 21;
    term.c_cc[libc::VREPRINT] = 18;
    term.c_cc[libc::VINTR] = 3;
    term.c_cc[libc::VQUIT] = 0x1c;
    term.c_cc[libc::VSUSP] = 26;
    term.c_cc[libc::VSTART] = 17;
    term.c_cc[libc::VSTOP] = 19;
    term.c_cc[libc::VLNEXT] = 22;
    term.c_cc[libc::VDISCARD] = 15;
    term.c_cc[libc::VMIN] = 1;
    term.c_cc[libc::VTIME] = 0;

    #[cfg(target_os = "macos")]
    {
        term.c_cc[libc::VDSUSP] = 25;
        term.c_cc[libc::VSTATUS] = 20;
    }

    // The BSD/XNU tty layer sizes the output-queue water marks from the baud
    // rate, so a zero speed clamps the queue to its ~100-byte floor and caps
    // PTY drain throughput at a fraction of what the kernel can move. Linux
    // sizes its PTY buffers independently, where the speed only fixes `stty`
    // reporting "0 baud". Set it on every Unix so no platform depends on that
    // difference. B230400 is the largest speed every supported Unix defines.
    // Adapted from raphamorim/rio 0cfe201 and 21082c0.
    // SAFETY: `term` is a valid, initialized termios that `cfsetspeed` only
    // writes through for the duration of the call.
    if unsafe { libc::cfsetspeed(&mut term, libc::B230400) } != 0 {
        tracing::warn!(
            "cfsetspeed(B230400) failed; the PTY output queue keeps its minimum size"
        );
    }

    term
}

#[derive(Default)]
struct ShellUser {
    user: String,
    home: String,
    shell: String,
}

/// Resolve the default shell using the same environment/passwd authority as
/// PTY creation. Explicit executables bypass this lookup.
pub fn default_shell() -> Result<String, Error> {
    match std::env::var("SHELL") {
        Ok(shell) => Ok(shell),
        Err(_) => get_pw_entry().map(|entry| entry.shell.to_owned()),
    }
}

impl ShellUser {
    /// look for shell, username, longname, and home dir in the respective environment variables
    /// before falling back on looking in to `passwd`.
    fn from_env() -> Result<Self, Error> {
        let pw = get_pw_entry();

        let user = match std::env::var("USER") {
            Ok(user) => user,
            Err(_) => match pw {
                Ok(ref pw) => pw.name.to_owned(),
                Err(err) => return Err(err),
            },
        };

        let home = match std::env::var("HOME") {
            Ok(home) => home,
            Err(_) => match pw {
                Ok(ref pw) => pw.dir.to_owned(),
                Err(err) => return Err(err),
            },
        };

        #[allow(unused_mut)]
        let mut shell = match std::env::var("SHELL") {
            Ok(env_shell) => env_shell,
            Err(_) => match pw {
                Ok(ref pw) => pw.shell.to_owned(),
                Err(err) => return Err(err),
            },
        };

        Ok(Self { user, home, shell })
    }
}

///
/// Build the argv passed to login(1) on macOS.
///
/// A custom command (non empty args) goes straight into login's argv:
/// login execvp's it, so args pass through as single words with no
/// intermediate shell that could word split them.
///
/// A bare shell becomes a login shell through a bash intermediate that
/// execs it with `-l`, which prepends the dash to argv[0]. bash runs
/// with `--noprofile --norc` so user startup files cannot interfere
/// with the exec.
#[cfg(any(target_os = "macos", test))]
fn login_argv(
    hushlogin: bool,
    username: &str,
    shell_program: &str,
    args: &[String],
) -> Vec<String> {
    let mut argv: Vec<String> = Vec::with_capacity(args.len() + 8);

    // -f: Bypasses authentication for already-logged-in user
    // -l: Skips changing directory to $HOME
    // -p: Preserves environment
    // -q: Act as if .hushlogin exists
    if hushlogin {
        argv.push("-q".to_string());
    }
    argv.push("-flp".to_string());
    argv.push(username.to_string());

    if args.is_empty() {
        let quoted = shell_program.replace('\'', "'\\''");
        argv.push("/bin/bash".to_string());
        argv.push("--noprofile".to_string());
        argv.push("--norc".to_string());
        argv.push("-c".to_string());
        argv.push(format!("exec -l '{quoted}'"));
    } else {
        argv.push(shell_program.to_string());
        argv.extend(args.iter().cloned());
    }

    argv
}

/// Creates a pseudoterminal using spawn.
///
/// The [`create_pty`] creates a pseudoterminal with similar behavior as tty,
/// which is a command in Unix and Unix-like operating systems to print the file name of the
/// terminal connected to standard input. tty stands for TeleTYpewriter.
///
/// `env`, when given, is applied on top of the inherited environment,
/// overriding inherited variables of the same name. `None` inherits as-is.
///
/// `shell` of `None` means no program was configured: the user's default shell
/// is looked up and, on macOS, wrapped in `/usr/bin/login` so the child gets a
/// login session. A caller that names a program gets exactly that program,
/// spawned directly, with no `login` in between.
///
/// It returns two [`Pty`] along with respective process name [`String`] and process id (`libc::pid_`)
///
#[allow(clippy::too_many_arguments)]
pub fn create_pty_with_spawn(
    shell: Option<&str>,
    args: Vec<String>,
    working_directory: &Option<String>,
    env: Option<Vec<(String, String)>>,
    columns: u16,
    rows: u16,
    width: u16,
    height: u16,
) -> Result<Pty, Error> {
    create_pty_with_spawn_inner(
        LaunchMode::Spawn,
        None,
        shell,
        args,
        working_directory,
        env,
        columns,
        rows,
        width,
        height,
    )
}

/// Create a managed Unix PTY from an opened, identity-bound executable.
///
/// The child executes the reviewed descriptor with fexecve, so replacing the
/// pathname after review cannot redirect execution. Only the supplied
/// application-owned environment is visible to the child.
#[allow(clippy::too_many_arguments)]
pub fn create_exact_pty(
    executable: ExactExecutable,
    args: Vec<String>,
    working_directory: &Option<String>,
    environment: Vec<(String, String)>,
    columns: u16,
    rows: u16,
    width: u16,
    height: u16,
) -> Result<Pty, Error> {
    let program = executable
        .path()
        .to_str()
        .ok_or_else(|| {
            Error::new(
                io::ErrorKind::InvalidInput,
                "the exact executable path is not valid Unicode",
            )
        })?
        .to_owned();
    create_pty_with_spawn_inner(
        LaunchMode::Spawn,
        Some(executable),
        Some(&program),
        args,
        working_directory,
        Some(environment),
        columns,
        rows,
        width,
        height,
    )
}

struct ExactExecData {
    executable: ExactExecutable,
    _arguments: Vec<CString>,
    argument_pointers: Vec<usize>,
    _environment: Vec<CString>,
    environment_pointers: Vec<usize>,
    #[cfg(target_os = "macos")]
    descriptor_path: CString,
}

impl ExactExecData {
    fn new(
        executable: ExactExecutable,
        args: &[String],
        environment: &[(String, String)],
    ) -> Result<Self, Error> {
        let mut arguments = Vec::with_capacity(args.len() + 1);
        arguments.push(
            CString::new(executable.path().as_os_str().as_bytes()).map_err(|_| {
                Error::new(io::ErrorKind::InvalidInput, "invalid executable path")
            })?,
        );
        for argument in args {
            arguments.push(CString::new(argument.as_bytes()).map_err(|_| {
                Error::new(io::ErrorKind::InvalidInput, "invalid argument")
            })?);
        }
        let mut argument_pointers = arguments
            .iter()
            .map(|argument| argument.as_ptr() as usize)
            .collect::<Vec<_>>();
        argument_pointers.push(0);

        let mut environment_values = Vec::with_capacity(environment.len());
        for (name, value) in environment {
            if name.is_empty() || name.contains('=') {
                return Err(Error::new(
                    io::ErrorKind::InvalidInput,
                    "invalid environment name",
                ));
            }
            environment_values.push(CString::new(format!("{name}={value}")).map_err(
                |_| Error::new(io::ErrorKind::InvalidInput, "invalid environment"),
            )?);
        }
        let mut environment_pointers = environment_values
            .iter()
            .map(|entry| entry.as_ptr() as usize)
            .collect::<Vec<_>>();
        environment_pointers.push(0);

        #[cfg(target_os = "macos")]
        let descriptor_path =
            CString::new(format!("/dev/fd/{}", executable.file.as_raw_fd()))
                .expect("a numeric file descriptor cannot contain NUL");

        Ok(Self {
            executable,
            _arguments: arguments,
            argument_pointers,
            _environment: environment_values,
            environment_pointers,
            #[cfg(target_os = "macos")]
            descriptor_path,
        })
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum LaunchMode {
    Spawn,
    ForkCompatibility,
}

#[cfg(any(target_os = "macos", test))]
fn macos_fork_arg0(shell: &str, args: &[String]) -> String {
    if args.is_empty() {
        format!("-{}", shell.rsplit('/').next().unwrap_or(shell))
    } else {
        shell.to_owned()
    }
}

// Preserve the existing bounded retry for transient native PTY admission
// failures. Each failed attempt releases both endpoints before retrying.
fn open_pty(winsize: &Winsize) -> io::Result<(OwnedFd, OwnedFd)> {
    for attempt in 0..4 {
        match open_pty_once(winsize) {
            Ok(pair) => return Ok(pair),
            Err(error) if attempt == 3 => return Err(error),
            Err(_) => std::thread::sleep(Duration::from_millis(5)),
        }
    }
    unreachable!("the final PTY attempt always returns")
}

// File::open/OpenOptions create close-on-exec descriptors atomically. Setting
// FD_CLOEXEC after openpty would still race other threads spawning children.
#[cfg(any(target_os = "linux", target_os = "macos"))]
fn open_pty_once(winsize: &Winsize) -> io::Result<(OwnedFd, OwnedFd)> {
    use std::os::unix::fs::OpenOptionsExt;
    let master = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .custom_flags(libc::O_NOCTTY)
        .open("/dev/ptmx")?;
    let fd = master.as_raw_fd();
    // SAFETY: master owns a live native PTY descriptor. These native calls
    // validate fd and do not retain pointers or transfer descriptor ownership.
    if unsafe { libc::grantpt(fd) } == -1 || unsafe { libc::unlockpt(fd) } == -1 {
        return Err(io::Error::last_os_error());
    }
    let slave = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .custom_flags(libc::O_NOCTTY)
        .open(pty_name::terminal_name(fd)?)?;
    let term = create_termp(true);
    // SAFETY: term/winsize are live correctly sized native ABI values. All
    // descriptors remain RAII-owned through each fallible setup operation.
    if unsafe { libc::tcsetattr(slave.as_raw_fd(), libc::TCSANOW, &term) } == -1
        || unsafe { libc::ioctl(slave.as_raw_fd(), TIOCSWINSZ, winsize) } == -1
    {
        return Err(io::Error::last_os_error());
    }
    Ok((master.into(), slave.into()))
}

// Compatibility for other Unix targets. Linux/macOS use atomic descriptor
// creation above; both raw descriptors are adopted before fallible setup here.
#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn open_pty_once(winsize: &Winsize) -> io::Result<(OwnedFd, OwnedFd)> {
    let mut main = -1;
    let mut child = -1;
    let term = create_termp(true);
    // SAFETY: output and input pointers refer to live, correctly sized stack
    // values; a null name requests no name output. Successful openpty returns
    // two distinct descriptors owned by this caller.
    let status =
        unsafe { openpty(&mut main, &mut child, ptr::null_mut(), &term, winsize) };
    if status < 0 {
        return Err(Error::last_os_error());
    }
    // SAFETY: neither endpoint has another Rust owner. Adopt both immediately.
    Ok(unsafe { (OwnedFd::from_raw_fd(main), OwnedFd::from_raw_fd(child)) })
}

#[allow(clippy::too_many_arguments)]
fn create_pty_with_spawn_inner(
    launch_mode: LaunchMode,
    exact_executable: Option<ExactExecutable>,
    shell: Option<&str>,
    args: Vec<String>,
    working_directory: &Option<String>,
    env: Option<Vec<(String, String)>>,
    columns: u16,
    rows: u16,
    width: u16,
    height: u16,
) -> Result<Pty, Error> {
    #[cfg(not(any(target_os = "macos", target_os = "freebsd")))]
    let mut is_controling_terminal = true;

    #[cfg(any(target_os = "macos", target_os = "freebsd"))]
    let is_controling_terminal = true;

    let winsize = Winsize {
        ws_row: rows as libc::c_ushort,
        ws_col: columns as libc::c_ushort,
        ws_xpixel: width as libc::c_ushort,
        ws_ypixel: height as libc::c_ushort,
    };
    let (owned_main, owned_child) = open_pty(&winsize)?;
    let main = owned_main.as_raw_fd();
    let child = owned_child.as_raw_fd();
    set_nonblocking(main)?;

    let user = match ShellUser::from_env() {
        Ok(data) => data,
        Err(..) => ShellUser {
            shell: shell.unwrap_or_default().to_string(),
            ..Default::default()
        },
    };

    // No program means the caller wants the user's default shell, which is the
    // only case that goes through `login`. A named program is spawned as given.
    #[cfg(target_os = "macos")]
    let uses_default_shell = shell.is_none();
    let shell_program = shell.unwrap_or(&user.shell);

    tracing::info!(
        "spawn exact={} argument_count={}",
        exact_executable.is_some(),
        args.len()
    );

    let exact_exec = exact_executable
        .map(|executable| {
            ExactExecData::new(executable, &args, env.as_deref().unwrap_or_default())
        })
        .transpose()?;
    let exact_launch = exact_exec.is_some();

    let mut builder = {
        #[cfg(target_os = "macos")]
        {
            if uses_default_shell && !exact_launch && launch_mode == LaunchMode::Spawn {
                // On macOS, use /usr/bin/login to ensure proper login shell environment
                // This ensures PATH includes directories like /usr/local/bin
                let hushlogin =
                    std::path::Path::new(&user.home).join(".hushlogin").exists();

                let mut login_cmd = Command::new("/usr/bin/login");
                login_cmd.args(login_argv(hushlogin, &user.user, shell_program, &args));

                login_cmd
            } else {
                let mut cmd = Command::new(shell_program);
                if launch_mode == LaunchMode::ForkCompatibility {
                    cmd.arg0(macos_fork_arg0(shell_program, &args));
                }
                cmd.args(args);
                cmd
            }
        }

        #[cfg(not(target_os = "macos"))]
        {
            let mut cmd = Command::new(shell_program);
            cmd.args(args);
            cmd
        }
    };

    #[cfg(target_os = "linux")]
    {
        // If running inside a flatpak sandbox.
        // Must retrieve $SHELL from outside the sandbox, so ask the host.
        if !exact_launch
            && launch_mode == LaunchMode::Spawn
            && std::path::PathBuf::from("/.flatpak-info").exists()
        {
            builder = Command::new("flatpak-spawn");

            // The host, not this sandbox, decides which terminal type its
            // shell can use, so ask it once together with the login shell. A
            // `TERM` set through `env-vars` is the user's choice and wins.
            let output = std::process::Command::new("flatpak-spawn")
                .args(["--host", "sh", "-c", FLATPAK_HOST_PROBE])
                .output()?;
            let configured = env.as_deref().and_then(configured_term);
            let (shell, term) = parse_flatpak_host_probe(
                &String::from_utf8_lossy(&output.stdout),
                configured,
            );

            let mut with_args = vec![
                "--host".to_string(),
                "--watch-bus".to_string(),
                "--env=COLORTERM=truecolor".to_string(),
                format!("--env=TERM={term}"),
            ];

            if let Some(directory) = working_directory {
                with_args.push(format!(
                    "--directory={}",
                    std::path::Path::new(directory).display()
                ));
            }

            with_args.push(shell);
            with_args.push("-l".to_string());

            builder.args(with_args);

            is_controling_terminal = false;
        }
    }

    // Each standard stream owns a distinct descriptor. The original slave
    // remains owned until it is transferred to stdout below.
    builder.stdin(owned_child.try_clone()?);
    builder.stderr(owned_child.try_clone()?);
    builder.stdout(owned_child);

    if exact_launch {
        builder.env_clear();
    } else {
        if launch_mode == LaunchMode::Spawn {
            builder.env("USER", user.user);
            builder.env("HOME", user.home);
        }
        if let Some(env) = env {
            builder.envs(env);
        }
    }

    // SAFETY: all allocations, strings, environment, stdio ownership and
    // exact-executable preparation happen in the parent. The child callback
    // only invokes async-signal-safe native operations and constructs OS-code
    // errors. Captured descriptor/argv owners remain live in Command for spawn;
    // child closes affect only its forked descriptor table, never the parent.
    unsafe {
        builder.pre_exec(move || {
            // Create a new process group.
            let err = libc::setsid();
            if err == -1 {
                return Err(Error::last_os_error());
            }

            if is_controling_terminal {
                set_controlling_terminal(child)?;
            }

            // Command has already mapped the slave to standard streams. A
            // launcher with closed stdio can receive descriptors 0, 1 or 2;
            // those now refer to the mapped streams and must remain open.
            if child > libc::STDERR_FILENO {
                libc::close(child);
            }
            if main > libc::STDERR_FILENO {
                libc::close(main);
            }

            // Ignored dispositions survive exec. Preserve the fork entry
            // point's complete reset, including Rust's ignored SIGPIPE.
            for signal in [
                libc::SIGABRT,
                libc::SIGALRM,
                libc::SIGBUS,
                libc::SIGCHLD,
                libc::SIGFPE,
                libc::SIGHUP,
                libc::SIGILL,
                libc::SIGINT,
                libc::SIGPIPE,
                libc::SIGQUIT,
                libc::SIGSEGV,
                libc::SIGTERM,
                libc::SIGTRAP,
            ] {
                if libc::signal(signal, libc::SIG_DFL) == libc::SIG_ERR {
                    return Err(Error::last_os_error());
                }
            }

            // The embedding process may run with signals blocked (e.g. on a
            // background thread); the child must not inherit that mask or
            // Ctrl-C and friends stop working in the spawned shell.
            let mut set: libc::sigset_t = std::mem::zeroed();
            if libc::sigemptyset(&mut set) == -1
                || libc::sigprocmask(libc::SIG_SETMASK, &set, ptr::null_mut()) == -1
            {
                return Err(Error::last_os_error());
            }

            if let Some(exact) = exact_exec.as_ref() {
                // Keep the replacement guard live on every platform even when
                // the descriptor number is embedded in a macOS /dev/fd path.
                let _replacement_guard = &exact.executable;
                #[cfg(target_os = "macos")]
                libc::execve(
                    exact.descriptor_path.as_ptr(),
                    exact.argument_pointers.as_ptr() as *const *const libc::c_char,
                    exact.environment_pointers.as_ptr() as *const *const libc::c_char,
                );
                #[cfg(not(target_os = "macos"))]
                libc::fexecve(
                    exact.executable.file.as_raw_fd(),
                    exact.argument_pointers.as_ptr() as *const *const libc::c_char,
                    exact.environment_pointers.as_ptr() as *const *const libc::c_char,
                );
                return Err(Error::last_os_error());
            }

            Ok(())
        });
    }

    // Handle set working directory option.
    if let Some(dir) = &working_directory {
        builder.current_dir(dir);
    }

    // Prepare signal handling before spawning child.
    let signals = Signals::new([sigconsts::SIGCHLD])?;

    match builder.spawn() {
        Ok(child_process) => {
            let ptsname: String = tty_ptsname(main).unwrap_or_else(|_| "".to_string());
            let child_unix = Child {
                id: Arc::new(main),
                ptsname,
                // std obtains this positive Unix ID from pid_t itself, so
                // converting its public u32 representation is lossless.
                pid: Arc::new(child_process.id() as libc::pid_t),
                process: Some(child_process),
            };

            Ok(Pty {
                child: child_unix,
                file: File::from(owned_main),
                managed_owned_tree: exact_launch,
                managed_leader_reaped: false,
                managed_reconciled: false,
                token: corcovado::Token::from(0),
                signals,
                signals_token: corcovado::Token::from(0),
            })
        }
        Err(err) => Err(Error::new(
            err.kind(),
            format!(
                "Failed to spawn command '{}': {}",
                builder.get_program().to_string_lossy(),
                err
            ),
        )),
    }
}

/// Create a PTY with the historical fork launch policy.
///
/// Argument boundaries and the inherited environment remain unchanged,
/// including macOS bare-shell login argv[0]. The shared transactional Command launcher
/// prepares data before fork and reports exec failures to the parent; no child
/// can return into the embedding application on failure.
pub fn create_pty_with_fork(
    shell: Option<&str>,
    args: &[String],
    columns: u16,
    rows: u16,
    width: u16,
    height: u16,
) -> Result<Pty, Error> {
    create_pty_with_fork_environment(
        shell, args, &None, None, columns, rows, width, height,
    )
}

/// Deliver an enriched launch descriptor while retaining fork compatibility
/// policy (including macOS bare-shell login argv[0]). This uses the same
/// transactional PTY/process owner as the legacy entry and ordinary spawn.
#[allow(clippy::too_many_arguments)]
pub fn create_pty_with_fork_environment(
    shell: Option<&str>,
    args: &[String],
    working_directory: &Option<String>,
    environment: Option<Vec<(String, String)>>,
    columns: u16,
    rows: u16,
    width: u16,
    height: u16,
) -> Result<Pty, Error> {
    create_pty_with_spawn_inner(
        LaunchMode::ForkCompatibility,
        None,
        shell,
        args.to_vec(),
        working_directory,
        environment,
        columns,
        rows,
        width,
        height,
    )
}

/// Really only needed on BSD, but should be fine elsewhere.
fn set_controlling_terminal(fd: libc::c_int) -> Result<(), Error> {
    let res = unsafe {
        // TIOSCTTY changes based on platform and the `ioctl` call is different
        // based on architecture (32/64). So a generic cast is used to make sure
        // there are no issues. To allow such a generic cast the clippy warning
        // is disabled.
        #[allow(clippy::cast_lossless)]
        libc::ioctl(fd, libc::TIOCSCTTY as _, 0)
    };

    if res < 0 {
        return Err(Error::last_os_error());
    }

    Ok(())
}

fn set_nonblocking(fd: libc::c_int) -> io::Result<()> {
    // SAFETY: fcntl validates the descriptor and does not access Rust memory.
    // Read the flags successfully before constructing the updated flag set.
    let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
    if flags == -1 {
        return Err(Error::last_os_error());
    }
    if unsafe { libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) } == -1 {
        return Err(Error::last_os_error());
    }
    Ok(())
}

#[derive(Debug)]
pub struct Child {
    pub id: Arc<libc::c_int>,
    pub pid: Arc<libc::pid_t>,
    #[allow(
        dead_code,
        reason = "kept with the child process and only shown through Debug"
    )]
    ptsname: String,
    #[allow(
        dead_code,
        reason = "kept with the child process and only shown through Debug"
    )]
    process: Option<std::process::Child>,
}

impl Child {
    /// The tcgetwinsize function fills in the winsize structure pointed to by
    ///  gws with values that represent the size of the terminal window for which
    ///  fd provides an open file descriptor.  If no error occurs tcgetwinsize()
    ///  returns zero (0).
    ///  The tcsetwinsize function sets the terminal window size, for the terminal
    ///  referenced by fd, to the sizes from the winsize structure pointed to by
    ///  sws.  If no error occurs tcsetwinsize() returns zero (0).
    ///  The winsize structure, defined in <termios.h>, contains (at least) the
    ///  following four fields
    ///  unsigned short ws_row;      /* Number of rows, in characters */
    ///  unsigned short ws_col;      /* Number of columns, in characters */
    ///  unsigned short ws_xpixel;   /* Width, in pixels */
    ///  unsigned short ws_ypixel;   /* Height, in pixels */
    /// If the actual window size of the controlling terminal of a process
    /// changes, the process is sent a SIGWINCH signal.  See signal(7).  Note
    /// simply changing the sizes using tcsetwinsize() does not necessarily
    /// change the actual window size, and if not, will not generate a SIGWINCH.
    pub fn set_winsize(&self, winsize_builder: WinsizeBuilder) -> io::Result<()> {
        let winsize: Winsize = winsize_builder.build();
        match unsafe { libc::ioctl(**self, TIOCSWINSZ, &winsize as *const _) } {
            -1 => Err(io::Error::last_os_error()),
            _ => Ok(()),
        }
    }

    /// Return the child’s exit status if it has already exited. If the child is still running, return Ok(None).
    /// https://linux.die.net/man/2/waitpid
    pub fn waitpid(&self) -> Result<Option<i32>, String> {
        let mut status = 0 as libc::c_int;
        // If WNOHANG was specified in options and there were no children in a waitable state, then waitid() returns 0 immediately and the state of the siginfo_t structure pointed to by infop is unspecified. To distinguish this case from that where a child was in a waitable state, zero out the si_pid field before the call and check for a nonzero value in this field after the call returns.
        let res =
            unsafe { waitpid(*self.pid, &mut status as *mut libc::c_int, libc::WNOHANG) };
        if res <= -1 {
            return Err(String::from("error"));
        }

        if res == 0 && status == 0 {
            return Ok(None);
        }

        Ok(Some(status))
    }

    fn exited_without_reaping(&self) -> io::Result<bool> {
        let mut info = MaybeUninit::<libc::siginfo_t>::zeroed();
        let result = unsafe {
            libc::waitid(
                libc::P_PID,
                *self.pid as libc::id_t,
                info.as_mut_ptr(),
                libc::WEXITED | libc::WNOHANG | libc::WNOWAIT,
            )
        };
        if result == -1 {
            return Err(io::Error::last_os_error());
        }
        let info = unsafe { info.assume_init() };
        Ok(unsafe { info.si_pid() } == *self.pid)
    }

    fn signal_owned_group(&self, signal: libc::c_int) -> io::Result<bool> {
        let pid = *self.pid;
        if pid <= 1 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "refusing to signal an invalid managed process group",
            ));
        }
        if unsafe { libc::kill(-pid, signal) } == 0 {
            Ok(true)
        } else {
            let error = io::Error::last_os_error();
            if error.raw_os_error() == Some(libc::ESRCH) {
                Ok(false)
            } else {
                Err(error)
            }
        }
    }

    fn wait_without_reaping(&self, timeout: Duration) -> io::Result<bool> {
        let deadline = Instant::now() + timeout;
        loop {
            if self.exited_without_reaping()? {
                return Ok(true);
            }
            if Instant::now() >= deadline {
                return Ok(false);
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn owned_group_exists(&self) -> io::Result<bool> {
        let pid = *self.pid;
        if unsafe { libc::kill(-pid, 0) } == 0 {
            return Ok(true);
        }
        let error = io::Error::last_os_error();
        match error.raw_os_error() {
            Some(libc::ESRCH) => Ok(false),
            Some(libc::EPERM) => Ok(true),
            _ => Err(error),
        }
    }

    fn wait_group_gone(&self, timeout: Duration) -> io::Result<bool> {
        let deadline = Instant::now() + timeout;
        loop {
            if !self.owned_group_exists()? {
                return Ok(true);
            }
            if Instant::now() >= deadline {
                return Ok(false);
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

pub fn kill_pid(pid: i32) {
    unsafe {
        libc::kill(pid, libc::SIGHUP);
    }
}

impl Deref for Child {
    type Target = libc::c_int;
    fn deref(&self) -> &libc::c_int {
        &self.id
    }
}

pub fn command_per_pid(pid: libc::pid_t) -> String {
    let current_process_name = Command::new("ps")
        .arg("-p")
        .arg(format!("{pid:}"))
        .arg("-o")
        .arg("comm=")
        .output()
        .expect("failed to execute process")
        .stdout;

    std::str::from_utf8(&current_process_name)
        .unwrap_or("")
        .to_string()
}

impl EventedPty for Pty {
    #[inline]
    fn next_child_event(&mut self) -> Option<ChildEvent> {
        self.signals.pending().next().and_then(|signal| {
            if signal != sigconsts::SIGCHLD {
                return None;
            }

            if self.managed_owned_tree
                && self.child.exited_without_reaping().ok() == Some(true)
            {
                // Keep the unreaped leader identity reserved until every
                // helper in this exact-launch session is force-closed.
                let _ = self.child.signal_owned_group(libc::SIGKILL);
            }
            match self.child.waitpid() {
                Err(_e) => {
                    // std::process::exit(1);
                    None
                }
                Ok(None) => None,
                Ok(Some(status)) => {
                    if self.managed_owned_tree {
                        self.managed_leader_reaped = true;
                        self.managed_reconciled = self
                            .child
                            .wait_group_gone(Duration::from_secs(3))
                            .unwrap_or(false);
                    }
                    Some(ChildEvent::Exited(Some(status)))
                }
            }
        })
    }

    #[inline]
    fn child_event_token(&self) -> corcovado::Token {
        self.signals_token
    }

    fn shutdown_owned_process_tree(&mut self) -> io::Result<ManagedPtyShutdown> {
        if !self.managed_owned_tree {
            return Ok(ManagedPtyShutdown::NotManaged);
        }
        if self.managed_reconciled {
            return Ok(ManagedPtyShutdown::Graceful);
        }
        if self.managed_leader_reaped {
            if self.child.wait_group_gone(Duration::from_secs(3))? {
                self.managed_reconciled = true;
                return Ok(ManagedPtyShutdown::Forced);
            }
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "the reaped managed Unix process group did not empty within the force budget",
            ));
        }
        let _ = self.child.signal_owned_group(libc::SIGHUP)?;
        let graceful = self.child.wait_without_reaping(Duration::from_secs(2))?;
        let forced = !graceful;
        // Even when the leader exited during grace, retain its unreaped PID
        // while killing helpers. No destructive signal occurs after reaping.
        let _ = self.child.signal_owned_group(libc::SIGKILL)?;
        if !self.child.wait_without_reaping(Duration::from_secs(3))? {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "the managed Unix process leader did not terminate within the force budget",
            ));
        }
        let _ = self.child.waitpid();
        self.managed_leader_reaped = true;
        if !self.child.wait_group_gone(Duration::from_secs(3))? {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "the managed Unix process group did not empty within the force budget",
            ));
        }
        self.managed_reconciled = true;
        Ok(if !forced {
            ManagedPtyShutdown::Graceful
        } else {
            ManagedPtyShutdown::Forced
        })
    }
}

impl Drop for Pty {
    fn drop(&mut self) {
        if self.managed_owned_tree && !self.managed_reconciled {
            let _ = self.shutdown_owned_process_tree();
        }
    }
}

/// Return the slave name for a live PTY master using caller-owned storage.
pub fn tty_ptsname(fd: libc::c_int) -> Result<String, String> {
    pty_name::terminal_name(fd).map_err(|error| error.to_string())
}

pub fn foreground_process_name(main_fd: RawFd, shell_pid: u32) -> String {
    let mut pid = unsafe { libc::tcgetpgrp(main_fd) };
    if pid < 0 {
        pid = shell_pid as libc::pid_t;
    }

    #[cfg(not(any(target_os = "macos", target_os = "freebsd")))]
    let comm_path = format!("/proc/{pid}/comm");
    #[cfg(target_os = "freebsd")]
    let comm_path = format!("/compat/linux/proc/{pid}/comm");

    #[cfg(not(target_os = "macos"))]
    let name = match std::fs::read(comm_path) {
        Ok(comm_str) => String::from_utf8_lossy(&comm_str)
            .trim_end()
            .parse()
            .unwrap_or_default(),
        Err(..) => String::from(""),
    };

    #[cfg(target_os = "macos")]
    let name = macos_process_name(pid);

    name
}

pub fn foreground_process_path(
    main_fd: RawFd,
    shell_pid: u32,
) -> Result<PathBuf, Box<dyn std::error::Error>> {
    let mut pid = unsafe { libc::tcgetpgrp(main_fd) };
    if pid < 0 {
        pid = shell_pid as libc::pid_t;
    }

    #[cfg(not(any(target_os = "macos", target_os = "freebsd")))]
    let link_path = format!("/proc/{pid}/cwd");
    #[cfg(target_os = "freebsd")]
    let link_path = format!("/compat/linux/proc/{pid}/cwd");

    #[cfg(not(target_os = "macos"))]
    let cwd = std::fs::read_link(link_path)?;

    #[cfg(target_os = "macos")]
    let cwd = macos_cwd(pid)?;

    Ok(cwd)
}

/// Start a new process in the background.
pub fn spawn_daemon<I, S>(
    program: &str,
    args: I,
    main_fd: RawFd,
    shell_pid: u32,
) -> io::Result<()>
where
    I: IntoIterator<Item = S> + Copy,
    S: AsRef<std::ffi::OsStr>,
{
    let mut command = Command::new(program);
    command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    if let Ok(cwd) = foreground_process_path(main_fd, shell_pid) {
        command.current_dir(cwd);
    }
    unsafe {
        command
            .pre_exec(|| {
                match libc::fork() {
                    -1 => return Err(io::Error::last_os_error()),
                    0 => (),
                    _ => libc::_exit(0),
                }

                if libc::setsid() == -1 {
                    return Err(io::Error::last_os_error());
                }

                Ok(())
            })
            .spawn()?
            .wait()
            .map(|_| ())
    }
}

/// Automexia's own terminal type, which only a host with its terminfo entry
/// can describe.
#[cfg(any(target_os = "linux", test))]
const FLATPAK_PRIVATE_TERM: &str = "xterm-automexia";

/// The terminal type every host knows.
#[cfg(any(target_os = "linux", test))]
const FLATPAK_PORTABLE_TERM: &str = "xterm-256color";

/// Runs on the host through `flatpak-spawn --host sh -c`. The first line is the
/// login shell and the second the terminal type the host can describe.
/// `infocmp` searches the host's own terminfo directories, which this sandbox
/// cannot see; a host without `infocmp` or without the entry reports the
/// portable type.
#[cfg(any(target_os = "linux", test))]
const FLATPAK_HOST_PROBE: &str = r#"echo "$SHELL"; if infocmp xterm-automexia >/dev/null 2>&1; then echo xterm-automexia; else echo xterm-256color; fi"#;

/// The last `TERM` a caller put in the launch environment, if any. The value
/// is passed as one argument and never evaluated by a shell.
#[cfg(any(target_os = "linux", test))]
fn configured_term(env: &[(String, String)]) -> Option<&str> {
    env.iter()
        .rev()
        .find(|(name, value)| name == "TERM" && !value.is_empty())
        .map(|(_, value)| value.as_str())
}

/// Splits the host probe output into the host's login shell and the `TERM`
/// its shell starts with. A configured `TERM` wins. Otherwise only Automexia's
/// own name, when the host reported it, is used; anything else, including
/// empty or unexpected output, selects the portable type.
#[cfg(any(target_os = "linux", test))]
fn parse_flatpak_host_probe(output: &str, configured: Option<&str>) -> (String, String) {
    let mut lines = output.lines();
    let shell = lines.next().unwrap_or_default().trim().to_string();
    let reported = match lines.next().map(str::trim) {
        Some(FLATPAK_PRIVATE_TERM) => FLATPAK_PRIVATE_TERM,
        _ => FLATPAK_PORTABLE_TERM,
    };
    (shell, configured.unwrap_or(reported).to_string())
}

#[cfg(test)]
mod flatpak_host_term_tests {
    use super::{configured_term, parse_flatpak_host_probe, FLATPAK_HOST_PROBE};

    #[test]
    fn a_host_that_describes_the_private_terminal_keeps_it() {
        let (shell, term) =
            parse_flatpak_host_probe("/usr/bin/fish\nxterm-automexia\n", None);
        assert_eq!(shell, "/usr/bin/fish");
        assert_eq!(term, "xterm-automexia");
    }

    #[test]
    fn a_host_without_the_entry_gets_the_portable_terminal() {
        let (shell, term) = parse_flatpak_host_probe("/bin/bash\nxterm-256color\n", None);
        assert_eq!(shell, "/bin/bash");
        assert_eq!(term, "xterm-256color");
    }

    #[test]
    fn missing_or_unexpected_probe_output_never_selects_the_private_terminal() {
        for output in [
            "",
            "\n",
            "/bin/sh",
            "/bin/sh\n",
            "/bin/sh\n\n",
            "/bin/sh\nXterm-Automexia\n",
            "/bin/sh\nxterm-automexia2\n",
            "/bin/sh\nautomexia\n",
            "/bin/sh\nunknown\n",
        ] {
            let (_, term) = parse_flatpak_host_probe(output, None);
            assert_eq!(term, "xterm-256color", "{output:?}");
        }
    }

    #[test]
    fn the_shell_line_is_trimmed_and_may_be_empty() {
        assert_eq!(
            parse_flatpak_host_probe("  /bin/zsh \r\nxterm-256color", None).0,
            "/bin/zsh"
        );
        assert_eq!(parse_flatpak_host_probe("", None).0, "");
    }

    #[test]
    fn a_configured_terminal_wins_over_the_host_report() {
        for output in [
            "/bin/sh\nxterm-automexia\n",
            "/bin/sh\nxterm-256color\n",
            "",
        ] {
            let (_, term) = parse_flatpak_host_probe(output, Some("tmux-256color"));
            assert_eq!(term, "tmux-256color", "{output:?}");
        }
    }

    #[test]
    fn the_last_non_empty_configured_terminal_is_used() {
        let pair = |name: &str, value: &str| (name.to_string(), value.to_string());
        assert_eq!(configured_term(&[]), None);
        assert_eq!(configured_term(&[pair("COLORTERM", "truecolor")]), None);
        assert_eq!(configured_term(&[pair("TERM", "")]), None);
        assert_eq!(
            configured_term(&[pair("TERM", "screen"), pair("TERM", "xterm-256color")]),
            Some("xterm-256color")
        );
        assert_eq!(
            configured_term(&[pair("TERM", "screen"), pair("TERM", "")]),
            Some("screen")
        );
    }

    /// Runs the real probe under `sh` with a login shell and search path the
    /// test controls. `infocmp` is a shell function so the test never writes an
    /// executable file; `None` leaves it unavailable, as on a minimal host.
    fn run_probe(infocmp_status: Option<i32>) -> String {
        let script = match infocmp_status {
            Some(status) => {
                format!("infocmp() {{ return {status}; }}; {FLATPAK_HOST_PROBE}")
            }
            None => FLATPAK_HOST_PROBE.to_string(),
        };
        let empty = tempfile::tempdir().unwrap();
        let output = std::process::Command::new("/bin/sh")
            .args(["-c", &script])
            .env_clear()
            .env("PATH", empty.path())
            .env("SHELL", "/fixture/login shell")
            .output()
            .unwrap();
        assert!(output.status.success());
        String::from_utf8(output.stdout).unwrap()
    }

    #[test]
    fn the_real_probe_reports_the_login_shell_and_the_terminal_the_host_describes() {
        let described = run_probe(Some(0));
        assert_eq!(described, "/fixture/login shell\nxterm-automexia\n");
        assert_eq!(
            parse_flatpak_host_probe(&described, None),
            (
                "/fixture/login shell".to_string(),
                "xterm-automexia".to_string()
            )
        );
    }

    #[test]
    fn the_real_probe_falls_back_when_infocmp_fails_or_is_missing() {
        for status in [Some(1), Some(127), None] {
            let output = run_probe(status);
            assert_eq!(
                output, "/fixture/login shell\nxterm-256color\n",
                "{status:?}"
            );
            assert_eq!(
                parse_flatpak_host_probe(&output, None).1,
                "xterm-256color",
                "{status:?}"
            );
        }
    }
}

#[cfg(test)]
mod login_argv_tests {
    use super::login_argv;

    #[test]
    fn bare_shell_becomes_login_shell() {
        let argv = login_argv(false, "alice", "/bin/zsh", &[]);
        assert_eq!(
            argv,
            vec![
                "-flp",
                "alice",
                "/bin/bash",
                "--noprofile",
                "--norc",
                "-c",
                "exec -l '/bin/zsh'",
            ]
        );
    }

    #[test]
    fn hushlogin_adds_quiet_flag() {
        let argv = login_argv(true, "alice", "/bin/zsh", &[]);
        assert_eq!(argv[0], "-q");
        assert_eq!(argv[1], "-flp");
    }

    #[test]
    fn custom_command_goes_directly_to_login() {
        let args = vec!["-c".to_string(), "echo hello world; sleep 1".to_string()];
        let argv = login_argv(false, "alice", "/bin/bash", &args);
        assert_eq!(
            argv,
            vec![
                "-flp",
                "alice",
                "/bin/bash",
                "-c",
                "echo hello world; sleep 1",
            ]
        );
    }

    #[test]
    fn quotes_in_shell_path_are_escaped() {
        let argv = login_argv(false, "alice", "/tmp/it's a shell", &[]);
        assert_eq!(argv.last().unwrap(), "exec -l '/tmp/it'\\''s a shell'");
    }
}

#[cfg(test)]
mod termp_tests {
    use super::*;

    /// The BSD/XNU output-queue size comes from the PTY's baud rate; zero
    /// clamps it to a ~100-byte floor and throttles drain throughput. The
    /// accessors are portable, so Linux CI exercises this too.
    #[test]
    fn create_termp_sets_a_nonzero_pty_speed() {
        for utf8 in [true, false] {
            let term = create_termp(utf8);
            // SAFETY: `term` is a valid termios owned by this test.
            let (output, input) =
                unsafe { (libc::cfgetospeed(&term), libc::cfgetispeed(&term)) };
            assert_eq!(output, libc::B230400, "utf8={utf8}");
            assert_eq!(input, libc::B230400, "utf8={utf8}");
        }
    }
}
