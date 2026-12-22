//! `automexia-update-helper check` prints one line of JSON and changes nothing.

#![forbid(unsafe_code)]

use std::io::{self, Write};
use std::process::{self, ExitCode};
use std::thread;
use std::time::Duration;

use automexia_update::{Version, RELEASE_KEYS};
use automexia_update_helper::{check, Https};

/// Each request has its own time limit; this bounds them all together.
const DEADLINE: Duration = Duration::from_secs(120);

fn main() -> ExitCode {
    let mut arguments = std::env::args_os().skip(1);
    if arguments.next().is_none_or(|argument| argument != "check")
        || arguments.next().is_some()
    {
        eprintln!("usage: automexia-update-helper check");
        return ExitCode::from(2);
    }
    // The workspace version is covered by a test, so this only fails for a build
    // with a version the updater cannot order.
    let Ok(installed) = Version::parse(env!("CARGO_PKG_VERSION")) else {
        eprintln!("automexia-update-helper: this build's version cannot be compared");
        return ExitCode::FAILURE;
    };
    // A check only reads, so ending the process at the deadline loses nothing.
    // The reader treats a run without a report as a failed check.
    thread::spawn(|| {
        thread::sleep(DEADLINE);
        process::exit(1);
    });
    let report = check(&Https::new(), installed, RELEASE_KEYS);
    let written = serde_json::to_writer(io::stdout().lock(), &report)
        .map_err(io::Error::from)
        .and_then(|()| writeln!(io::stdout().lock()));
    match written {
        Ok(()) => ExitCode::SUCCESS,
        Err(_) => ExitCode::FAILURE,
    }
}
