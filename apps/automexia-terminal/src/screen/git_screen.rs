//! Open the Git screen for the folder of the focused pane.
//!
//! The screen is a program, `automexia git`. A shortcut starts it in a new tab
//! with a typed executable and arguments, so nothing is typed into the shell
//! the person was using.

use std::path::{Path, PathBuf};

use rio_backend::config::Shell;
use rio_backend::error::{RioError, RioErrorLevel, RioErrorType};

use super::Screen;
use crate::automexia::file_link;

const REMOTE: &str =
    "This pane is in a remote shell. Run `amx git` in it to see that machine's files.";
const NO_FOLDER: &str =
    "The folder of this pane is not known. Run `amx git` in its shell.";
const NO_PROGRAM: &str =
    "Automexia's command was not found. Run `automexia git` in a shell.";
const NO_TAB: &str = "A new tab could not be opened for the Git screen.";

/// Longest distribution name passed to the WSL launcher.
const MAX_DISTRIBUTION_BYTES: usize = 96;

/// Run inside a Linux distribution, where the pane's files and its Git are. A
/// login shell finds a command installed for one user. Exit code 2 is a usage
/// error, which an older Automexia gives for a command it does not have.
const GUEST_SCRIPT: &str = "command -v automexia >/dev/null 2>&1 || { \
echo 'The Git screen runs where your files are.'; \
echo 'Install Automexia in this Linux distribution, then try again.'; \
printf 'Press Enter to close. '; read -r _; exit 127; }; \
automexia git --wait; status=$?; \
if [ \"$status\" -eq 2 ]; then \
echo 'Update Automexia in this Linux distribution.'; \
printf 'Press Enter to close. '; read -r _; fi; \
exit \"$status\"";

/// What the new tab runs.
#[derive(Debug, PartialEq, Eq)]
struct Launch {
    program: String,
    args: Vec<String>,
    /// The folder the program starts in. A Linux distribution's folder is
    /// passed to its launcher instead.
    folder: Option<String>,
    name: String,
}

/// The programs a Git screen can be started with.
struct Programs<'a> {
    /// Automexia's own command.
    automexia: Option<&'a str>,
    /// The system's WSL launcher, on Windows.
    wsl: Option<&'a str>,
}

/// Decide what a pane in `cwd` starts. `distribution` names the Linux
/// distribution the pane's shell reported, if any.
fn launch(
    cwd: Option<&Path>,
    distribution: Option<&str>,
    programs: &Programs<'_>,
) -> Result<Launch, &'static str> {
    if let Some(folder) = file_link::local_directory(cwd) {
        // The folder is also an argument, since a forked session may not start
        // in the requested one.
        return Ok(Launch {
            program: programs.automexia.ok_or(NO_PROGRAM)?.to_owned(),
            args: vec!["git".to_owned(), "--wait".to_owned(), folder.clone()],
            name: tab_name(&folder),
            folder: Some(folder),
        });
    }
    // A folder that is not one of this computer's belongs to a distribution
    // only when its shell said so.
    let guest = cwd
        .and_then(Path::to_str)
        .filter(|path| path.starts_with('/') && !path.chars().any(char::is_control));
    let distribution = distribution.filter(|name| {
        name.len() <= MAX_DISTRIBUTION_BYTES
            && name.starts_with(|first: char| first.is_ascii_alphanumeric())
            && !name.chars().any(char::is_control)
    });
    match (programs.wsl, distribution, guest) {
        (Some(wsl), Some(distribution), Some(folder)) => Ok(Launch {
            program: wsl.to_owned(),
            args: [
                "--distribution",
                distribution,
                "--cd",
                folder,
                "--exec",
                "sh",
                "-lc",
                GUEST_SCRIPT,
            ]
            .map(str::to_owned)
            .to_vec(),
            folder: None,
            name: tab_name(folder),
        }),
        _ => Err(NO_FOLDER),
    }
}

/// The tab's title: the folder's own name, which survives the program's exit.
fn tab_name(folder: &str) -> String {
    let name = folder
        .trim_end_matches(['/', '\\'])
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or_default();
    if name.is_empty() {
        "Git".to_owned()
    } else {
        format!("Git · {name}")
    }
}

/// A program file that is there, as text.
fn program(path: PathBuf) -> Option<String> {
    path.is_file()
        .then(|| path.to_str().map(ToOwned::to_owned))?
}

/// Automexia's own command and the WSL launcher. The Windows desktop program
/// cannot use a pane's console, so the console command installed beside it is
/// used there.
#[cfg(windows)]
fn programs() -> (Option<String>, Option<String>) {
    let automexia = std::env::current_exe()
        .ok()
        .and_then(|current| program(current.with_file_name("amx.exe")));
    let wsl = crate::context::launch_broker::windows_system_directory()
        .and_then(|folder| program(folder.join("wsl.exe")));
    (automexia, wsl)
}

#[cfg(not(windows))]
fn programs() -> (Option<String>, Option<String>) {
    (std::env::current_exe().ok().and_then(program), None)
}

impl Screen<'_> {
    pub(crate) fn open_git_screen(&mut self) {
        if let Err(reason) = self.try_open_git_screen() {
            self.renderer.assistant.set_error(RioError {
                level: RioErrorLevel::Warning,
                report: RioErrorType::GitScreenNotOpened(reason),
            });
            self.context_manager.request_render();
        }
    }

    fn try_open_git_screen(&mut self) -> Result<(), &'static str> {
        let pane = self.local_pane().map_err(|_| REMOTE)?;
        let (automexia, wsl) = programs();
        let launch = launch(
            pane.cwd.as_deref(),
            pane.distribution.as_deref(),
            &Programs {
                automexia: automexia.as_deref(),
                wsl: wsl.as_deref(),
            },
        )?;
        let mut config = self.profile_base_config.clone();
        config.shell = Shell {
            program: Some(launch.program),
            args: launch.args,
        };
        config.working_dir = launch.folder;
        config.named_profile_identity = None;
        // A native macOS tab is a window of its own, so the screen opens beside
        // the pane there.
        if config.navigation.is_native() {
            self.split_right_with_config(config);
            return Ok(());
        }
        if !self.create_profile_tab(&config) {
            return Err(NO_TAB);
        }
        let index = self.context_manager.current_index();
        self.context_manager
            .set_custom_title(index, Some(launch.name));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PROGRAMS: Programs<'_> = Programs {
        automexia: Some("/opt/app/automexia"),
        wsl: Some("wsl.exe"),
    };

    #[test]
    fn a_local_folder_starts_automexia_there() {
        let parent = tempfile::tempdir().expect("a folder");
        let folder = parent.path().join("my app");
        std::fs::create_dir(&folder).expect("a folder");
        let started = launch(Some(&folder), None, &PROGRAMS).expect("a launch");
        assert_eq!(started.program, "/opt/app/automexia");
        assert_eq!(
            started.args,
            ["git", "--wait", folder.to_str().expect("text")]
        );
        assert_eq!(started.folder.as_deref(), folder.to_str());
        assert_eq!(started.name, "Git · my app");
        // A local folder wins over a distribution name.
        let named = launch(Some(&folder), Some("Ubuntu"), &PROGRAMS).expect("a launch");
        assert_eq!(named, started);
    }

    #[test]
    fn a_distribution_folder_starts_the_screen_inside_it() {
        let cwd = Path::new("/nonexistent-automexia/project");
        let started =
            launch(Some(cwd), Some("Ubuntu-24.04"), &PROGRAMS).expect("a launch");
        assert_eq!(started.program, "wsl.exe");
        assert_eq!(
            started.args[..7],
            [
                "--distribution",
                "Ubuntu-24.04",
                "--cd",
                "/nonexistent-automexia/project",
                "--exec",
                "sh",
                "-lc",
            ]
        );
        assert_eq!(started.args[7], GUEST_SCRIPT);
        assert_eq!(started.folder, None);
        assert_eq!(started.name, "Git · project");
    }

    #[test]
    fn nothing_is_started_without_a_usable_folder() {
        let missing = Some(Path::new("/nonexistent-automexia/project"));
        for (cwd, distribution) in [
            (None, None),
            (None, Some("Ubuntu")),
            (missing, None),
            (missing, Some("")),
            (missing, Some("--exec")),
            (Some(Path::new("relative/folder")), Some("Ubuntu")),
            (Some(Path::new("/two\nlines")), Some("Ubuntu")),
        ] {
            assert_eq!(launch(cwd, distribution, &PROGRAMS), Err(NO_FOLDER));
        }
        let without_wsl = Programs {
            wsl: None,
            ..PROGRAMS
        };
        assert_eq!(
            launch(missing, Some("Ubuntu"), &without_wsl),
            Err(NO_FOLDER)
        );
    }

    #[test]
    fn a_missing_automexia_command_is_said() {
        let folder = tempfile::tempdir().expect("a folder");
        let none = Programs {
            automexia: None,
            wsl: None,
        };
        assert_eq!(launch(Some(folder.path()), None, &none), Err(NO_PROGRAM));
    }

    #[test]
    fn tab_names_use_the_last_part_of_a_folder() {
        assert_eq!(tab_name("/"), "Git");
        assert_eq!(tab_name("/srv/site/"), "Git · site");
        assert_eq!(tab_name(r"C:\work\tool"), "Git · tool");
    }

    #[test]
    #[ignore = "explicit microbenchmark of deciding what a key press starts"]
    fn benchmark_deciding_what_to_start() {
        let folder = tempfile::tempdir().expect("a folder");
        let started = std::time::Instant::now();
        for _ in 0..10_000 {
            let launch = launch(Some(folder.path()), None, &PROGRAMS);
            assert!(std::hint::black_box(launch).is_ok());
        }
        eprintln!("10,000 decisions: {:?}", started.elapsed());
    }

    #[cfg(unix)]
    #[test]
    fn the_distribution_script_reports_a_missing_or_old_automexia() {
        use std::os::unix::fs::PermissionsExt;
        use std::process::{Command, Stdio};

        let folder = tempfile::tempdir().expect("a folder");
        let run = |path: &Path| {
            let output = Command::new("/bin/sh")
                .args(["-c", GUEST_SCRIPT])
                .env_clear()
                .env("PATH", path)
                .stdin(Stdio::null())
                .output()
                .expect("a shell");
            (
                output.status.code(),
                String::from_utf8_lossy(&output.stdout).into_owned(),
            )
        };
        let (status, shown) = run(folder.path());
        assert_eq!(status, Some(127));
        assert!(shown.contains("Install Automexia"), "{shown}");

        let program = folder.path().join("automexia");
        std::fs::write(&program, "#!/bin/sh\necho \"$@\"\nexit 2\n").expect("a file");
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755))
            .expect("executable");
        let (status, shown) = run(folder.path());
        assert_eq!(status, Some(2));
        assert!(shown.starts_with("git --wait\n"), "{shown}");
        assert!(shown.contains("Update Automexia"), "{shown}");
    }
}
