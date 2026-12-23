//! `automexia-update-helper check|stage|apply|rollback` prints one line of JSON.
//! `finish` is what `apply` starts from a copy to run a Windows installer, and
//! `install-system` is what it runs with administrator rights on Linux.

use std::ffi::OsString;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{self, ExitCode};
use std::thread;
use std::time::Duration;

use automexia_update::protocol::{ApplyReport, Failure};
use automexia_update::{Arch, Version, RELEASE_KEYS};
use serde::Serialize;

use crate::bundle::HostDiskImages;
use crate::installer::{self, finish, run_installer, start_detached};
use crate::policy::{machine_policy, Policy};
use crate::stage::package;
use crate::system_package::{
    self, elevate_with_pkexec, install_from, package_install_command,
};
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
        Some(system_package::INSTALL_SYSTEM) => match arguments.next() {
            Some(staging) => Command::InstallSystem(staging.into()),
            None => return usage(),
        },
        _ => return usage(),
    };
    if arguments.next().is_some() {
        return usage();
    }
    if !command.permitted(machine_policy()) {
        eprintln!("automexia-update-helper: this machine's policy turns this off");
        return ExitCode::FAILURE;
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
            with_system(|system| apply(installation, installed, RELEASE_KEYS, system))
        }
        Command::Rollback => {
            with_system(|system| rollback(installation, installed, system))
        }
        Command::Finish => run_finish(installation, installed),
        Command::InstallSystem(staging) => {
            run_install_system(installation, installed, &staging)
        }
    }
}

/// Changes this installation with what the system really offers, and prints
/// the answer.
fn with_system(change: impl FnOnce(&System) -> ApplyReport) -> ExitCode {
    let Ok(helper) = std::env::current_exe() else {
        return ExitCode::FAILURE;
    };
    let system = System {
        version_of: &started_version,
        helper: &helper,
        start: &start_detached,
        system_programs: Path::new(system_package::SYSTEM_PROGRAMS),
        elevate: &elevate_with_pkexec,
        images: &HostDiskImages,
    };
    print(&change(&system))
}

/// The privileged half of installing a system package. Its exit code is what the
/// unprivileged half reads; the words are for a person who ran it by hand.
fn run_install_system(
    installation: &dyn Installation,
    installed: Version,
    staging: &Path,
) -> ExitCode {
    let system_programs = Path::new(system_package::SYSTEM_PROGRAMS);
    // The receipt is read from this copy, which only an administrator can change.
    let Some(kind) = package(installation)
        .filter(|kind| system_package::takes(*kind))
        .filter(|_| installation.program().as_deref() == Some(system_programs))
    else {
        eprintln!("automexia-update-helper: this copy was not installed from a package");
        return ExitCode::FAILURE;
    };
    let outcome = install_from(
        staging,
        kind,
        installed,
        RELEASE_KEYS,
        Path::new(system_package::PRIVATE_WORK),
        &|package| {
            let mut command =
                package_install_command(kind, package).ok_or(io::ErrorKind::NotFound)?;
            Ok(command.status()?.success())
        },
    );
    match outcome {
        Ok(version) => {
            println!("Automexia {version} is installed.");
            ExitCode::SUCCESS
        }
        Err(failure) => {
            eprintln!("automexia-update-helper: not installed: {failure}");
            match failure {
                Failure::VerificationFailed | Failure::DownloadMismatch => {
                    ExitCode::from(system_package::REFUSED)
                }
                _ => ExitCode::FAILURE,
            }
        }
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

enum Command {
    Check,
    Stage,
    Apply,
    Rollback,
    Finish,
    InstallSystem(PathBuf),
}

impl Command {
    /// Whether this machine's policy lets the command run. All but a check
    /// lead to a changed installation.
    fn permitted(&self, policy: Policy) -> bool {
        match self {
            Self::Check => policy.check,
            Self::Stage
            | Self::Apply
            | Self::Rollback
            | Self::Finish
            | Self::InstallSystem(_) => policy.install,
        }
    }

    fn deadline(&self) -> Option<Duration> {
        match self {
            Self::Check => Some(CHECK_DEADLINE),
            Self::Stage => Some(STAGE_DEADLINE),
            Self::Apply | Self::Rollback | Self::Finish | Self::InstallSystem(_) => None,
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

        fn keep_notes(&self, _: &[u8]) -> io::Result<()> {
            Err(io::ErrorKind::Unsupported.into())
        }

        fn proof(&self) -> io::Result<Option<Proof>> {
            Ok(None)
        }

        fn held(&self, _: &str) -> io::Result<Option<Held>> {
            Ok(None)
        }

        fn staging_folder(&self) -> io::Result<PathBuf> {
            Err(io::ErrorKind::Unsupported.into())
        }

        fn finisher_folder(&self) -> io::Result<PathBuf> {
            Err(io::ErrorKind::Unsupported.into())
        }
    }

    #[test]
    fn a_policy_stops_what_it_takes_away() {
        let changes = [
            Command::Stage,
            Command::Apply,
            Command::Rollback,
            Command::Finish,
            Command::InstallSystem(PathBuf::new()),
        ];
        let no_install = Policy {
            check: true,
            install: false,
        };
        assert!(Command::Check.permitted(no_install));
        assert!(!Command::Check.permitted(Policy::CLOSED));
        for command in changes {
            assert!(command.permitted(Policy::OPEN));
            assert!(!command.permitted(no_install));
            assert!(!command.permitted(Policy::CLOSED));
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
            &["install-system"],
            &["install-system", "one", "two"],
            &["--check"],
        ] {
            let given = arguments.iter().map(OsString::from);
            assert_eq!(run(given, &Nothing), ExitCode::from(2), "{arguments:?}");
        }
        // A copy that no package installed does nothing with a folder.
        let asked = ["install-system", "/tmp"].map(OsString::from);
        assert_eq!(run(asked.into_iter(), &Nothing), ExitCode::FAILURE);
    }
}
