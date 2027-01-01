//! Administrator windows (ADR 0132).
//!
//! Windows cannot run an elevated program inside a window that is not elevated,
//! so "Open as Administrator" asks User Account Control to start a second
//! Automexia window. A window whose rights were raised that way says so in its
//! title and tabs, and stays apart from the person's ordinary session.

use std::borrow::Cow;
use std::path::PathBuf;

use rio_backend::config::Shell;

/// The rights of this process, as far as Automexia cares about them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Elevation {
    /// No administrator rights.
    #[default]
    Standard,
    /// Rights that all of this person's programs have: User Account Control is
    /// off, or this is the built-in Administrator account.
    Everywhere,
    /// Rights raised for this process through User Account Control.
    Raised,
}

impl Elevation {
    /// `full` is whether the token is the raised half of a split token.
    fn classify(elevated: bool, full: bool) -> Self {
        match (elevated, full) {
            (false, _) => Self::Standard,
            (true, false) => Self::Everywhere,
            (true, true) => Self::Raised,
        }
    }

    /// This process. Read once: Windows cannot change it while it runs.
    pub fn current() -> Self {
        static CURRENT: std::sync::OnceLock<Elevation> = std::sync::OnceLock::new();
        *CURRENT.get_or_init(platform::rights)
    }
}

/// Whether this system asks before giving administrator rights.
pub const SUPPORTED: bool = platform::SUPPORTED;

/// Whether programs started here can change the whole computer.
pub fn has_administrator_rights() -> bool {
    Elevation::current() != Elevation::Standard
}

/// Whether this process has more rights than the person's other programs.
pub fn is_administrator_window() -> bool {
    Elevation::current() == Elevation::Raised
}

/// The window title, which also names the window in the taskbar and Alt+Tab.
pub fn window_title(title: &str, administrator: bool) -> Cow<'_, str> {
    if administrator {
        Cow::Owned(format!("Administrator: {title}"))
    } else {
        Cow::Borrowed(title)
    }
}

/// A tab label. Automexia draws its own title bar, so the tabs carry the mark.
pub fn tab_title(title: Cow<'_, str>, administrator: bool) -> Cow<'_, str> {
    if administrator {
        Cow::Owned(format!("Admin: {title}"))
    } else {
        title
    }
}

/// What the administrator window is asked to start.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Request {
    /// Without one, the new window starts its configured shell.
    pub shell: Option<Shell>,
    pub working_directory: Option<String>,
}

impl Request {
    /// `pane` is the shell the person is looking at, as it was asked for.
    /// `configured` is the start folder from the configuration or command
    /// line. Neither may come from terminal output: a folder that a program
    /// chose could hold a file that an elevated shell would run.
    pub fn new(
        pane: Option<&Shell>,
        configured: Option<&str>,
        home: Option<PathBuf>,
    ) -> Self {
        let home = home.and_then(|home| home.into_os_string().into_string().ok());
        Self {
            shell: pane
                .filter(|shell| {
                    shell
                        .program
                        .as_deref()
                        .is_some_and(|program| !program.is_empty())
                })
                .cloned(),
            working_directory: configured
                .filter(|directory| !directory.is_empty())
                .map(|directory| {
                    rio_backend::config::working_dir::expand_home(
                        directory,
                        home.as_deref().map(std::path::Path::new),
                    )
                })
                .or(home),
        }
    }

    /// Each value is joined to its option, so that no value can be read as
    /// another option.
    pub fn arguments(&self) -> Vec<String> {
        let mut arguments = Vec::new();
        if let Some(directory) = &self.working_directory {
            arguments.push(format!("--working-dir={directory}"));
        }
        if let Some((shell, program)) = self
            .shell
            .as_ref()
            .and_then(|shell| Some((shell, shell.program.as_deref()?)))
        {
            arguments.push(format!("--shell-program={program}"));
            arguments.extend(
                shell
                    .args
                    .iter()
                    .map(|argument| format!("--shell-arg={argument}")),
            );
        }
        arguments
    }
}

/// Show the User Account Control prompt and start the window. This returns at
/// once; `failed` runs if Windows could not start it. Declining the prompt is a
/// choice, not a failure.
pub fn open(
    request: &Request,
    owner: u64,
    failed: impl FnOnce() + Send + 'static,
) -> std::io::Result<()> {
    platform::open(request, owner, failed)
}

#[cfg(windows)]
mod platform {
    use std::ffi::OsStr;
    use std::io;
    use std::os::windows::ffi::{OsStrExt, OsStringExt};
    use std::path::{Path, PathBuf};

    use windows_sys::Win32::Foundation::{CloseHandle, ERROR_CANCELLED, HANDLE, HWND};
    use windows_sys::Win32::Security::{
        GetTokenInformation, TokenElevation, TokenElevationType, TokenElevationTypeFull,
        TOKEN_ELEVATION, TOKEN_ELEVATION_TYPE, TOKEN_INFORMATION_CLASS, TOKEN_QUERY,
    };
    use windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW;
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
    use windows_sys::Win32::UI::Shell::{
        ShellExecuteExW, SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SHELLEXECUTEINFOW,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    use super::{Elevation, Request};

    pub(super) const SUPPORTED: bool = true;

    struct Token(HANDLE);
    impl Drop for Token {
        fn drop(&mut self) {
            // SAFETY: OpenProcessToken returned this owned handle.
            unsafe { CloseHandle(self.0) };
        }
    }

    fn query<T: Default>(token: &Token, class: TOKEN_INFORMATION_CLASS) -> Option<T> {
        let mut value = T::default();
        let size = u32::try_from(std::mem::size_of::<T>()).ok()?;
        let mut written = 0;
        // SAFETY: the buffer is a live T of exactly the size that is passed.
        let read = unsafe {
            GetTokenInformation(
                token.0,
                class,
                std::ptr::from_mut(&mut value).cast(),
                size,
                &mut written,
            )
        };
        (read != 0 && written == size).then_some(value)
    }

    fn token_rights() -> Option<Elevation> {
        let mut handle = std::ptr::null_mut();
        // SAFETY: the out pointer is valid for the duration of the call.
        if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut handle) } == 0
        {
            return None;
        }
        let token = Token(handle);
        let elevated =
            query::<TOKEN_ELEVATION>(&token, TokenElevation)?.TokenIsElevated != 0;
        let full = query::<TOKEN_ELEVATION_TYPE>(&token, TokenElevationType)?
            == TokenElevationTypeFull;
        Some(Elevation::classify(elevated, full))
    }

    pub(super) fn rights() -> Elevation {
        token_rights().unwrap_or_default()
    }

    pub(super) fn open(
        request: &Request,
        owner: u64,
        failed: impl FnOnce() + Send + 'static,
    ) -> io::Result<()> {
        let program = std::env::current_exe()?;
        let parameters = teletypewriter::join_arguments(&request.arguments())?;
        // An elevated process looks in its own folder for programs before PATH.
        // Ordinary programs cannot write to the system folder.
        let directory = system_directory()?;
        std::thread::Builder::new()
            .name("open-administrator-window".into())
            .spawn(move || {
                if let Err(error) = run_as(owner, &program, &parameters, &directory) {
                    tracing::warn!(
                        "Windows could not open an administrator window: {error}"
                    );
                    failed();
                }
            })?;
        Ok(())
    }

    fn system_directory() -> io::Result<PathBuf> {
        let mut buffer = [0_u16; 1024];
        // SAFETY: the buffer and its length describe the same writable array.
        let length =
            unsafe { GetSystemDirectoryW(buffer.as_mut_ptr(), buffer.len() as u32) }
                as usize;
        if length == 0 || length >= buffer.len() {
            return Err(io::Error::other("the system folder is unavailable"));
        }
        Ok(std::ffi::OsString::from_wide(&buffer[..length]).into())
    }

    fn wide(value: &OsStr) -> Vec<u16> {
        value.encode_wide().chain(Some(0)).collect()
    }

    fn run_as(
        owner: u64,
        program: &Path,
        parameters: &str,
        directory: &Path,
    ) -> io::Result<()> {
        let verb = wide("runas".as_ref());
        let file = wide(program.as_os_str());
        let parameters = wide(parameters.as_ref());
        let directory = wide(directory.as_os_str());
        crate::automexia::desktop_open::with_com_apartment(|| {
            // SAFETY: an all-zero SHELLEXECUTEINFOW is a valid empty request.
            let mut info: SHELLEXECUTEINFOW = unsafe { std::mem::zeroed() };
            info.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
            info.fMask = SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI;
            // The prompt comes to the front for the window that asked.
            info.hwnd = owner as usize as HWND;
            info.lpVerb = verb.as_ptr();
            info.lpFile = file.as_ptr();
            info.lpParameters = parameters.as_ptr();
            info.lpDirectory = directory.as_ptr();
            info.nShow = SW_SHOWNORMAL;
            // SAFETY: every string is NUL-terminated and outlives this call,
            // which SEE_MASK_NOASYNC makes complete before it returns.
            if unsafe { ShellExecuteExW(&mut info) } != 0 {
                return Ok(());
            }
            let error = io::Error::last_os_error();
            if error.raw_os_error() == Some(ERROR_CANCELLED as i32) {
                return Ok(());
            }
            Err(error)
        })
    }
}

/// User Account Control is a Windows feature.
#[cfg(not(windows))]
mod platform {
    use super::{Elevation, Request};

    pub(super) const SUPPORTED: bool = false;

    pub(super) fn rights() -> Elevation {
        Elevation::classify(false, false)
    }

    pub(super) fn open(
        _request: &Request,
        _owner: u64,
        _failed: impl FnOnce() + Send + 'static,
    ) -> std::io::Result<()> {
        Err(std::io::ErrorKind::Unsupported.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shell(program: &str, args: &[&str]) -> Shell {
        Shell {
            program: Some(program.into()),
            args: args.iter().map(|argument| (*argument).into()).collect(),
        }
    }

    #[test]
    fn only_a_raised_token_makes_an_administrator_window() {
        assert_eq!(Elevation::classify(false, false), Elevation::Standard);
        // A limited token is the other half of a split token.
        assert_eq!(Elevation::classify(false, true), Elevation::Standard);
        assert_eq!(Elevation::classify(true, false), Elevation::Everywhere);
        assert_eq!(Elevation::classify(true, true), Elevation::Raised);
    }

    #[test]
    fn this_process_reports_its_rights_consistently() {
        let current = Elevation::current();
        assert_eq!(current, Elevation::current());
        assert_eq!(has_administrator_rights(), current != Elevation::Standard);
        assert_eq!(is_administrator_window(), current == Elevation::Raised);
        if cfg!(not(windows)) {
            assert_eq!(current, Elevation::Standard);
        }
    }

    #[test]
    fn titles_are_marked_only_in_an_administrator_window() {
        assert_eq!(window_title("Automexia", false), "Automexia");
        assert_eq!(window_title("Automexia", true), "Administrator: Automexia");
        assert_eq!(tab_title("PowerShell".into(), false), "PowerShell");
        assert_eq!(tab_title("PowerShell".into(), true), "Admin: PowerShell");
    }

    #[test]
    fn a_pane_without_a_chosen_program_leaves_the_shell_to_the_new_window() {
        let unnamed = Shell {
            program: None,
            args: vec!["-NoLogo".into()],
        };
        let empty = shell("", &[]);
        for pane in [None, Some(&unnamed), Some(&empty)] {
            let request = Request::new(pane, None, Some("/home/fixture".into()));
            assert_eq!(request.arguments(), ["--working-dir=/home/fixture"]);
        }
    }

    #[test]
    fn a_shell_is_passed_exactly_and_cannot_add_options() {
        let pane = shell("wsl.exe", &["-d", "Ubuntu", "--", "-e", "a b", ""]);
        let request =
            Request::new(Some(&pane), Some("~/work"), Some("/home/fixture".into()));
        let folder = std::path::Path::new("/home/fixture").join("work");
        assert_eq!(
            request.arguments(),
            [
                &format!("--working-dir={}", folder.display()),
                "--shell-program=wsl.exe",
                "--shell-arg=-d",
                "--shell-arg=Ubuntu",
                "--shell-arg=--",
                "--shell-arg=-e",
                "--shell-arg=a b",
                "--shell-arg=",
            ]
        );
    }

    #[test]
    fn the_new_window_reads_back_what_was_asked() {
        use clap::Parser;
        let pane = shell("cmd.exe", &["--", "--working-dir=elsewhere", "-e", ""]);
        let request = Request::new(
            Some(&pane),
            Some("/work tree"),
            Some("/home/fixture".into()),
        );
        let parsed = crate::cli::Cli::try_parse_from(
            std::iter::once("automexia".to_owned()).chain(request.arguments()),
        )
        .unwrap();
        let options = parsed.window_options.terminal_options;
        assert_eq!(options.working_dir.as_deref(), Some("/work tree"));
        assert_eq!(options.command(), Some(pane));
        assert!(parsed.command.is_none());
    }

    #[test]
    fn an_empty_or_unset_folder_means_the_home_folder() {
        for configured in [None, Some("")] {
            let request = Request::new(None, configured, Some("/home/fixture".into()));
            assert_eq!(request.working_directory.as_deref(), Some("/home/fixture"));
        }
        assert_eq!(
            Request::new(None, None, None).arguments(),
            Vec::<String>::new()
        );
    }
}
