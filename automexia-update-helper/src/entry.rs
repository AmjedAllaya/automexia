//! `automexia-update-helper check` or `stage`: print one line of JSON.

use std::ffi::OsString;
use std::io::{self, Write};
use std::process::{self, ExitCode};
use std::thread;
use std::time::Duration;

use automexia_update::{Version, RELEASE_KEYS};
use serde::Serialize;

use crate::{check, stage, Https, Installation};

/// Each request has its own time limit; these bound them all together.
const CHECK_DEADLINE: Duration = Duration::from_secs(120);
const STAGE_DEADLINE: Duration = Duration::from_secs(20 * 60);

/// The whole helper program, given the arguments after its own name.
pub fn run(
    mut arguments: impl Iterator<Item = OsString>,
    installation: &dyn Installation,
) -> ExitCode {
    let command = arguments.next();
    let download = match command.as_ref().and_then(|command| command.to_str()) {
        Some("check") => false,
        Some("stage") => true,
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
    // Ending the process at the deadline loses nothing: a check only reads, and an
    // unfinished download is never kept. The reader treats a run without a report
    // as a failure.
    let deadline = if download {
        STAGE_DEADLINE
    } else {
        CHECK_DEADLINE
    };
    thread::spawn(move || {
        thread::sleep(deadline);
        process::exit(1);
    });
    if download {
        print(&stage(&Https::new(), installation, installed, RELEASE_KEYS))
    } else {
        print(&check(&Https::new(), installed, RELEASE_KEYS))
    }
}

fn usage() -> ExitCode {
    eprintln!("usage: automexia-update-helper check|stage");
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
    use std::io::Read;

    use super::*;
    use crate::Download;

    /// Refuses everything, so a wrongly accepted command would not get far.
    struct Nothing;

    impl Installation for Nothing {
        fn receipt(&self) -> io::Result<Option<Vec<u8>>> {
            Ok(None)
        }

        fn staged(&self, _: &str) -> io::Result<Option<Box<dyn Read>>> {
            Ok(None)
        }

        fn create(&self, _: &str) -> io::Result<Box<dyn Download>> {
            Err(io::ErrorKind::Unsupported.into())
        }
    }

    #[test]
    fn only_the_two_commands_are_accepted() {
        for arguments in [
            &[][..],
            &["apply"],
            &["check", "--now"],
            &["stage", "other.msi"],
            &["--check"],
        ] {
            let given = arguments.iter().map(OsString::from);
            assert_eq!(run(given, &Nothing), ExitCode::from(2), "{arguments:?}");
        }
    }
}
