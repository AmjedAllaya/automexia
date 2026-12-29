//! `automexia update`: run the update helper and say what it found.
//!
//! The terminal opens no connection itself. The helper beside this executable
//! does, and only the fields of its fixed report reach the screen.

use std::io::{self, Write};
use std::path::Path;
use std::process::Command;
use std::time::Duration;

use automexia_update::protocol::{CheckReport, CheckResult, MAX_REPORT_BYTES};
use automexia_update::{Candidate, Version};
use automexia_update_helper::{installs_itself, machine_policy, Policy};

use super::cli_process::{self, Limits};
use super::update_staging::ThisCopy;
use crate::cli::{UpdateAction, UpdateCommand};

pub(super) const HELPER: &str = if cfg!(windows) {
    "automexia-update-helper.exe"
} else {
    "automexia-update-helper"
};
/// The longest a check may take before the helper is ended.
pub(super) const DEADLINE: Duration = Duration::from_secs(60);
pub(super) const RELEASES_PAGE: &str =
    "https://github.com/AmjedAllaya/automexia/releases";

/// How a newer release gets onto this copy.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Way {
    /// `update install` works here.
    Install,
    /// The person downloads it.
    Download,
    /// This machine's policy leaves updates to an administrator.
    Administrator,
}

/// `switched_on` says whether installing from inside Automexia is.
pub(super) fn way(copy: &ThisCopy, policy: Policy, switched_on: bool) -> Way {
    if !policy.install {
        Way::Administrator
    } else if switched_on && installs_itself(copy) {
        Way::Install
    } else {
        Way::Download
    }
}

/// Why the policy of this machine does not let `action` run, if it does not.
fn forbidden(action: &UpdateAction, policy: Policy) -> Option<&'static str> {
    match action {
        UpdateAction::Check => {
            (!policy.check).then_some("This machine's policy turns update checks off.")
        }
        UpdateAction::Install | UpdateAction::Rollback => (!policy.install)
            .then_some("This machine's policy leaves updates to an administrator."),
    }
}

/// Run the command and return its exit code: 0 when the check answered, and 1
/// when it could not.
pub fn execute(command: &UpdateCommand) -> io::Result<u8> {
    let helper = super::update_staging::running_program()?.with_file_name(HELPER);
    let running = env!("CARGO_PKG_VERSION");
    let mut output = io::stdout().lock();
    let policy = machine_policy();
    if let Some(why) = forbidden(&command.action, policy) {
        writeln!(output, "{why}")?;
        output.flush()?;
        return Ok(1);
    }
    let code = match command.action {
        UpdateAction::Check => {
            let answer = ask(&helper, DEADLINE, || false);
            let way = way(
                &ThisCopy::current(),
                policy,
                super::update_install::switched_on(),
            );
            report(&answer, running, way, &mut output)?
        }
        UpdateAction::Install => {
            let switched_on = super::update_install::switched_on();
            super::update_install::install(
                &helper,
                running,
                switched_on,
                true,
                &mut output,
            )?
        }
        UpdateAction::Rollback => {
            super::update_install::rollback(&helper, running, &mut output)?
        }
    };
    output.flush()?;
    Ok(code)
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Answer {
    Report(CheckReport),
    /// The helper is not part of this installation.
    Missing,
    /// It did not finish with a readable report.
    None,
}

/// `cancelled` ends the helper early, for a terminal that is closing.
pub(super) fn ask(
    helper: &Path,
    deadline: Duration,
    cancelled: impl Fn() -> bool,
) -> Answer {
    if !helper.is_file() {
        return Answer::Missing;
    }
    let mut command = Command::new(helper);
    command.arg("check");
    let limits = Limits {
        timeout: deadline,
        stdout: MAX_REPORT_BYTES,
        stderr: 4 * 1024,
    };
    // On Windows the helper must not open a console window of its own.
    #[cfg(windows)]
    let captured = cli_process::capture_background(command, limits, cancelled);
    #[cfg(not(windows))]
    let captured = cli_process::capture(command, limits, cancelled);
    match captured {
        Ok(captured) if captured.status.success() => {
            CheckReport::parse(&captured.stdout).map_or(Answer::None, Answer::Report)
        }
        _ => Answer::None,
    }
}

pub(super) fn report(
    answer: &Answer,
    running: &str,
    way: Way,
    output: &mut impl Write,
) -> io::Result<u8> {
    let report = match answer {
        Answer::Report(report) if report.installed == running => report,
        Answer::Report(_) => {
            writeln!(
                output,
                "Could not check for updates: the update helper belongs to another \
                 version. Reinstall from {RELEASES_PAGE}"
            )?;
            return Ok(1);
        }
        Answer::Missing => {
            writeln!(
                output,
                "This installation does not include the update helper.\n\
                 Releases: {RELEASES_PAGE}"
            )?;
            return Ok(1);
        }
        Answer::None => {
            writeln!(
                output,
                "Could not check for updates: the update helper did not answer."
            )?;
            return Ok(1);
        }
    };
    match &report.result {
        CheckResult::Current => {
            writeln!(output, "Automexia {running} is up to date.")?;
        }
        CheckResult::Available { version, .. } => {
            let Ok(version) = Version::parse(version) else {
                writeln!(output, "Could not check for updates: unreadable version.")?;
                return Ok(1);
            };
            writeln!(
                output,
                "Automexia {version} is available. You have {running}."
            )?;
            let page = Candidate::release_page(version);
            match way {
                Way::Install => writeln!(
                    output,
                    "To install it: amx update install\nAbout it: {page}"
                )?,
                Way::Download => writeln!(output, "Download it from {page}")?,
                Way::Administrator => writeln!(
                    output,
                    "Your administrator manages updates on this machine.\n\
                     About it: {page}"
                )?,
            }
        }
        CheckResult::Failed {
            failure,
            retry_after_seconds,
        } => {
            writeln!(output, "Could not check for updates: {failure}.")?;
            if let Some(seconds) = retry_after_seconds {
                let minutes = seconds.div_ceil(60).max(1);
                let unit = if minutes == 1 { "minute" } else { "minutes" };
                writeln!(output, "Try again in {minutes} {unit}.")?;
            }
            return Ok(1);
        }
    }
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use automexia_update::protocol::Failure;

    const RUNNING: &str = "0.0.6-alpha";

    fn said(answer: &Answer) -> (u8, String) {
        said_of(answer, Way::Download)
    }

    fn said_of(answer: &Answer, way: Way) -> (u8, String) {
        let mut output = Vec::new();
        let code = report(answer, RUNNING, way, &mut output).unwrap();
        (code, String::from_utf8(output).unwrap())
    }

    fn answered(result: CheckResult) -> Answer {
        Answer::Report(CheckReport::new(Version::parse(RUNNING).unwrap(), result))
    }

    #[test]
    fn a_current_build_is_reported_as_current() {
        let (code, text) = said(&answered(CheckResult::Current));
        assert_eq!(code, 0);
        assert_eq!(text, "Automexia 0.0.6-alpha is up to date.\n");
    }

    #[test]
    fn a_newer_release_is_named_with_its_page() {
        let newer = answered(CheckResult::Available {
            version: "0.0.7-alpha".to_owned(),
            source_commit: "0123456789abcdef0123456789abcdef01234567".to_owned(),
        });
        let (code, text) = said_of(&newer, Way::Install);
        assert_eq!(code, 0);
        assert!(text.contains("amx update install"), "{text}");
        let (code, text) = said_of(&newer, Way::Administrator);
        assert_eq!(code, 0);
        assert!(text.contains("Your administrator manages"), "{text}");
        assert!(!text.contains("Download it"), "{text}");
        let (code, text) = said(&newer);
        assert_eq!(code, 0);
        assert!(!text.contains("update install"), "{text}");
        assert!(text.contains("0.0.7-alpha is available"), "{text}");
        assert!(
            text.contains(
                "https://github.com/AmjedAllaya/automexia/releases/tag/v0.0.7-alpha"
            ),
            "{text}"
        );
    }

    #[test]
    fn a_policy_names_what_it_stops() {
        let no_install = Policy {
            check: true,
            install: false,
        };
        assert_eq!(forbidden(&UpdateAction::Check, no_install), None);
        assert!(forbidden(&UpdateAction::Check, Policy::CLOSED).is_some());
        for action in [UpdateAction::Install, UpdateAction::Rollback] {
            assert_eq!(forbidden(&action, Policy::OPEN), None);
            assert!(forbidden(&action, no_install).is_some());
        }
    }

    #[test]
    fn a_failed_check_says_why_and_when_to_retry() {
        for (seconds, expected) in [
            (None, None),
            (Some(0), Some("in 1 minute.")),
            (Some(61), Some("in 2 minutes.")),
        ] {
            let (code, text) = said(&answered(CheckResult::Failed {
                failure: Failure::RateLimited,
                retry_after_seconds: seconds,
            }));
            assert_eq!(code, 1);
            assert!(text.contains("GitHub asked to wait"), "{text}");
            match expected {
                Some(expected) => assert!(text.contains(expected), "{text}"),
                None => assert!(!text.contains("Try again"), "{text}"),
            }
        }
    }

    #[test]
    fn answers_that_cannot_be_trusted_are_failures() {
        let other = Answer::Report(CheckReport::new(
            Version::parse("0.0.5-alpha").unwrap(),
            CheckResult::Current,
        ));
        for (answer, expected) in [
            (other, "belongs to another version"),
            (Answer::Missing, "does not include the update helper"),
            (Answer::None, "did not answer"),
        ] {
            let (code, text) = said(&answer);
            assert_eq!(code, 1, "{text}");
            assert!(text.contains(expected), "{text}");
        }
    }

    #[test]
    fn an_absent_helper_is_not_started() {
        let directory = tempfile::tempdir().unwrap();
        let absent = directory.path().join(HELPER);
        assert_eq!(ask(&absent, DEADLINE, || false), Answer::Missing);
    }

    /// A helper stood in for by a shell script.
    #[cfg(unix)]
    fn script(body: &str, deadline: Duration) -> Answer {
        use std::os::unix::fs::PermissionsExt;
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join(HELPER);
        std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).unwrap();
        ask(&path, deadline, || false)
    }

    #[cfg(unix)]
    #[test]
    fn only_a_complete_readable_report_is_accepted() {
        let line = r#"{"protocol":1,"installed":"0.0.6-alpha","result":"current"}"#;
        let patient = Duration::from_secs(30);
        assert_eq!(
            script(&format!("echo '{line}'"), patient),
            answered(CheckResult::Current)
        );
        // Only the one argument is passed.
        assert_eq!(
            script(
                &format!("[ \"$#\" = 1 ] && [ \"$1\" = check ] && echo '{line}'"),
                patient
            ),
            answered(CheckResult::Current)
        );
        for body in [
            "echo not-json".to_owned(),
            format!("echo '{line}'; exit 1"),
            "head -c 100000 /dev/zero".to_owned(),
        ] {
            assert_eq!(script(&body, patient), Answer::None, "{body}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_helper_that_does_not_finish_is_ended() {
        let started = std::time::Instant::now();
        assert_eq!(script("sleep 30", Duration::from_millis(300)), Answer::None);
        assert!(started.elapsed() < Duration::from_secs(10));
    }
}
