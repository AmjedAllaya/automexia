//! `automexia-update-helper check|stage|apply|rollback` prints one line of JSON.
//! `finish` is what `apply` starts from a copy to run a Windows installer.

use std::ffi::OsString;
use std::io::{self, Write};
use std::process::{self, ExitCode};
use std::thread;
use std::time::Duration;

use automexia_update::{Arch, Version, RELEASE_KEYS};
use serde::Serialize;

use crate::installer::{self, finish, run_installer, start_detached};
use crate::{
    apply, check, rollback, stage, started_version, Https, Installation, System,
};

/// Each request has its own time limit; these bound them all together.
const CHECK_DEADLINE: Duration = Duration::from_secs(120);
const STAGE_DEADLINE: Duration = Duration::from_secs(20 * 60);

/// The whole helper program, given the arguments after its own name.
pub fn run(
    mut arguments: impl Iterator<Item = OsString>,
    installation: &dyn Installation,
) -> ExitCode {
    let command = match arguments
        .next()
        .as_ref()
        .and_then(|command| command.to_str())
    {
        Some("check") => Command::Check,
        Some("stage") => Command::Stage,
        Some("apply") => Command::Apply,
        Some("rollback") => Command::Rollback,
        Some(installer::FINISH) => Command::Finish,
        _ => return usage(),
    };
    if arguments.next().is_some() {
        return usage();
    }
    // The workspace version is covered by a test, so this only fails for a build
    // with a version the updater cannot order.
    let Ok(installed) = Version::parse(env!("CARGO_PKG_VERSION")) else {
        eprintln!("automexia-update-helper: this build's version cannot be compared");
        return ExitCode::FAILURE;
    };
    // Ending the process at a deadline loses nothing: a check only reads, and an
    // unfinished download is never kept. Moving files has no deadline, because
    // stopping it half way is what its journal exists to repair.
    if let Some(deadline) = command.deadline() {
        thread::spawn(move || {
            thread::sleep(deadline);
            process::exit(1);
        });
    }
    match command {
        Command::Check => print(&check(&Https::new(), installed, RELEASE_KEYS)),
        Command::Stage => {
            print(&stage(&Https::new(), installation, installed, RELEASE_KEYS))
        }
        Command::Apply => {
            let Ok(helper) = std::env::current_exe() else {
                return ExitCode::FAILURE;
            };
            let system = System {
                version_of: &started_version,
                helper: &helper,
                start: &start_detached,
            };
            print(&apply(installation, installed, RELEASE_KEYS, &system))
        }
        Command::Rollback => print(&rollback(installation, installed)),
        Command::Finish => run_finish(installation, installed),
    }
}

/// Runs the installer. Nobody is waiting for an answer, so what happened is
/// left in a note beside the copy.
fn run_finish(installation: &dyn Installation, installed: Version) -> ExitCode {
    let arch = if cfg!(target_arch = "aarch64") {
        Arch::Arm64
    } else {
        Arch::X64
    };
    let outcome = finish(installation, installed, arch, RELEASE_KEYS, &run_installer);
    let note = match &outcome {
        Ok(code) => format!("Windows Installer ended with code {code}\n"),
        Err(failure) => format!("Not installed: {failure}\n"),
    };
    if let Ok(folder) = installation.finisher_folder() {
        let _ = std::fs::write(folder.join("last-install.txt"), note);
    }
    // 3010: installed, and Windows wants a restart to finish.
    match outcome {
        Ok(0 | 3010) => ExitCode::SUCCESS,
        _ => ExitCode::FAILURE,
    }
}

#[derive(Clone, Copy)]
enum Command {
    Check,
    Stage,
    Apply,
    Rollback,
    Finish,
}

impl Command {
    fn deadline(self) -> Option<Duration> {
        match self {
            Self::Check => Some(CHECK_DEADLINE),
            Self::Stage => Some(STAGE_DEADLINE),
            Self::Apply | Self::Rollback | Self::Finish => None,
        }
    }
}

fn usage() -> ExitCode {
    eprintln!("usage: automexia-update-helper check|stage|apply|rollback");
    ExitCode::from(2)
}

fn print(report: &impl Serialize) -> ExitCode {
    let written = serde_json::to_writer(io::stdout().lock(), report)
        .map_err(io::Error::from)
        .and_then(|()| writeln!(io::stdout().lock()));
    match written {
        Ok(()) => ExitCode::SUCCESS,
        Err(_) => ExitCode::FAILURE,
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::{Download, Held, Proof, Stored};

    /// Refuses everything, so a wrongly accepted command would not get far.
    struct Nothing;

    impl Installation for Nothing {
        fn program(&self) -> Option<PathBuf> {
            None
        }

        fn receipt(&self) -> io::Result<Option<Vec<u8>>> {
            Ok(None)
        }

        fn staged(&self, _: &str) -> io::Result<Option<Box<dyn Stored>>> {
            Ok(None)
        }

        fn create(&self, _: &str) -> io::Result<Box<dyn Download>> {
            Err(io::ErrorKind::Unsupported.into())
        }

        fn keep_proof(&self, _: &Proof) -> io::Result<()> {
            Err(io::ErrorKind::Unsupported.into())
        }

        fn proof(&self) -> io::Result<Option<Proof>> {
            Ok(None)
        }

        fn held(&self, _: &str) -> io::Result<Option<Held>> {
            Ok(None)
        }

        fn finisher_folder(&self) -> io::Result<PathBuf> {
            Err(io::ErrorKind::Unsupported.into())
        }
    }

    #[test]
    fn only_the_known_commands_are_accepted() {
        for arguments in [
            &[][..],
            &["erase"],
            &["apply", "now"],
            &["check", "--now"],
            &["stage", "other.msi"],
            &["finish", "other.msi"],
            &["--check"],
        ] {
            let given = arguments.iter().map(OsString::from);
            assert_eq!(run(given, &Nothing), ExitCode::from(2), "{arguments:?}");
        }
    }
}
