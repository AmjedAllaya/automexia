//! `automexia update install` and `rollback`. The helper downloads, verifies and
//! replaces files; this starts it, one step at a time, and says what happened.

use std::ffi::OsStr;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};

use automexia_update::protocol::{
    ApplyReport, ApplyResult, StageReport, StageResult, MAX_REPORT_BYTES,
};
use automexia_update::{Candidate, Version};

use super::update_check::{HELPER, RELEASES_PAGE};

/// Installing stays switched off until the whole update path has passed on every
/// platform (ADR 0114). Set this to `1` to try it before then.
pub(super) const PREVIEW_VARIABLE: &str = "AUTOMEXIA_UPDATE_PREVIEW";

pub(super) fn switched_on() -> bool {
    enabled(std::env::var_os(PREVIEW_VARIABLE).as_deref())
}

fn enabled(value: Option<&OsStr>) -> bool {
    value.is_some_and(|value| value == "1")
}

/// Runs the helper with one argument and returns what it printed.
type Ask<'a> = &'a dyn Fn(&str) -> Option<Vec<u8>>;

/// `progress` adds a line before each long step, for a person watching a
/// terminal. Without it only the outcome is written.
pub(super) fn install<W: Write>(
    helper: &Path,
    running: &str,
    switched_on: bool,
    progress: bool,
    output: &mut W,
) -> io::Result<u8> {
    if !switched_on {
        writeln!(
            output,
            "Installing from inside Automexia is not switched on yet. Download \
             releases from {RELEASES_PAGE}\n\
             To try it before then, set {PREVIEW_VARIABLE}=1."
        )?;
        return Ok(1);
    }
    if !helper.is_file() {
        return absent(output);
    }
    install_with(&|argument| ask(helper, argument), running, progress, output)
}

fn install_with<W: Write>(
    ask: Ask,
    running: &str,
    progress: bool,
    output: &mut W,
) -> io::Result<u8> {
    if progress {
        writeln!(
            output,
            "Looking for a newer release and downloading it. This can take a few \
             minutes."
        )?;
        output.flush()?;
    }
    let staged = match stage(ask, running) {
        Ok(staged) => staged,
        Err(why) => return unusable(why, output),
    };
    match staged {
        StageResult::Current => {
            writeln!(output, "Automexia {running} is up to date.")?;
            return Ok(0);
        }
        StageResult::Manual { version } => {
            let Ok(version) = Version::parse(&version) else {
                return unusable(Unusable::NoAnswer, output);
            };
            writeln!(
                output,
                "Automexia {version} is available, but this installation cannot \
                 update itself yet.\nDownload it from {}",
                Candidate::release_page(version)
            )?;
            return Ok(1);
        }
        StageResult::Failed {
            failure,
            retry_after_seconds,
        } => {
            writeln!(output, "Could not download the update: {failure}.")?;
            if let Some(seconds) = retry_after_seconds {
                let minutes = seconds.div_ceil(60).max(1);
                let unit = if minutes == 1 { "minute" } else { "minutes" };
                writeln!(output, "Try again in {minutes} {unit}.")?;
            }
            return Ok(1);
        }
        StageResult::Staged { version } => {
            if progress {
                writeln!(output, "Automexia {version} is verified. Installing it.")?;
                output.flush()?;
            }
        }
    }
    let applied = match change(ask, "apply", running) {
        Ok(applied) => applied,
        Err(why) => return unusable(why, output),
    };
    match applied {
        ApplyResult::Applied { version } => {
            writeln!(
                output,
                "Automexia {version} is installed. Restart to use it: windows that are \
                 already open keep running {running}.\n\
                 To go back: amx update rollback"
            )?;
            Ok(0)
        }
        ApplyResult::Installer { version } => {
            writeln!(
                output,
                "The Windows installer for Automexia {version} is starting. Approve it \
                 when Windows asks. If it says Automexia is in use, close those windows \
                 so it can finish."
            )?;
            Ok(0)
        }
        ApplyResult::SystemInstalled { version } => {
            writeln!(
                output,
                "Automexia {version} is installed. Restart to use it: windows that are \
                 already open keep running {running}.\n\
                 To go back, uninstall it and install the earlier release from \
                 {RELEASES_PAGE}"
            )?;
            Ok(0)
        }
        ApplyResult::Command { version, command } => {
            writeln!(
                output,
                "Automexia {version} is verified but not installed: your system did not \
                 give approval.\nTo install it yourself, run:\n  {command}"
            )?;
            Ok(1)
        }
        ApplyResult::Failed { failure } => {
            writeln!(output, "Could not install the update: {failure}.")?;
            Ok(1)
        }
        ApplyResult::Manual => {
            writeln!(
                output,
                "This installation cannot update itself yet.\n\
                 Releases: {RELEASES_PAGE}"
            )?;
            Ok(1)
        }
        ApplyResult::Nothing => {
            writeln!(output, "There is nothing newer to install.")?;
            Ok(1)
        }
        ApplyResult::Restored { .. } => unusable(Unusable::NoAnswer, output),
    }
}

pub(super) fn rollback<W: Write>(
    helper: &Path,
    running: &str,
    output: &mut W,
) -> io::Result<u8> {
    if !helper.is_file() {
        return absent(output);
    }
    rollback_with(&|argument| ask(helper, argument), running, output)
}

fn rollback_with<W: Write>(ask: Ask, running: &str, output: &mut W) -> io::Result<u8> {
    let changed = match change(ask, "rollback", running) {
        Ok(changed) => changed,
        Err(why) => return unusable(why, output),
    };
    match changed {
        ApplyResult::Restored { version } => {
            writeln!(
                output,
                "Automexia {version} is back. Restart open windows to use it."
            )?;
            Ok(0)
        }
        ApplyResult::Nothing => {
            writeln!(output, "There is no earlier version to go back to.")?;
            Ok(1)
        }
        ApplyResult::Manual => {
            writeln!(
                output,
                "Automexia cannot go back by itself on this installation. Uninstall it, \
                 then install the earlier release from {RELEASES_PAGE}"
            )?;
            Ok(1)
        }
        ApplyResult::Failed { failure } => {
            writeln!(output, "Could not go back: {failure}.")?;
            Ok(1)
        }
        ApplyResult::Applied { .. }
        | ApplyResult::Installer { .. }
        | ApplyResult::SystemInstalled { .. }
        | ApplyResult::Command { .. } => unusable(Unusable::NoAnswer, output),
    }
}

/// Why the helper's answer is no use.
#[derive(Clone, Copy)]
enum Unusable {
    NoAnswer,
    OtherVersion,
}

fn stage(ask: Ask, running: &str) -> Result<StageResult, Unusable> {
    let report = ask("stage")
        .and_then(|line| StageReport::parse(&line).ok())
        .ok_or(Unusable::NoAnswer)?;
    if report.installed != running {
        return Err(Unusable::OtherVersion);
    }
    Ok(report.result)
}

fn change(ask: Ask, command: &str, running: &str) -> Result<ApplyResult, Unusable> {
    let report = ask(command)
        .and_then(|line| ApplyReport::parse(&line).ok())
        .ok_or(Unusable::NoAnswer)?;
    if report.installed != running {
        return Err(Unusable::OtherVersion);
    }
    Ok(report.result)
}

/// Runs the helper with one argument and returns its bounded answer. The helper
/// limits its own network time, and stopping it while it moves files is what its
/// journal repairs, so no deadline is added here.
fn ask(helper: &Path, argument: &str) -> Option<Vec<u8>> {
    let mut command = Command::new(helper);
    command
        .arg(argument)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = command.spawn().ok()?;
    let mut answer = Vec::new();
    // The report is one line. Reading to the end would also wait for a program
    // the helper started, which on Windows can keep the pipe open.
    let report = child.stdout.take()?.take(MAX_REPORT_BYTES as u64 + 1);
    let read = BufReader::new(report).read_until(b'\n', &mut answer);
    // The pipe is closed by now, so a helper that says too much cannot block.
    let status = child.wait().ok()?;
    (read.is_ok() && status.success()).then_some(answer)
}

fn absent(output: &mut impl Write) -> io::Result<u8> {
    writeln!(
        output,
        "This installation does not include {HELPER}.\nReleases: {RELEASES_PAGE}"
    )?;
    Ok(1)
}

fn unusable(why: Unusable, output: &mut impl Write) -> io::Result<u8> {
    match why {
        Unusable::NoAnswer => writeln!(
            output,
            "The update helper did not answer. Run the command again; an interrupted \
             installation is repaired first."
        )?,
        Unusable::OtherVersion => writeln!(
            output,
            "The update helper belongs to another version. Reinstall from \
             {RELEASES_PAGE}"
        )?,
    }
    Ok(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    const RUNNING: &str = "0.0.6-alpha";

    /// Runs `command` against a helper that answers from a list.
    fn said(
        command: fn(Ask, &str, &mut Vec<u8>) -> io::Result<u8>,
        answers: &[(&str, &str)],
    ) -> (u8, String) {
        let ask = |argument: &str| {
            let (_, result) = answers.iter().find(|(known, _)| *known == argument)?;
            Some(
                format!(r#"{{"protocol":1,"installed":"{RUNNING}",{result}}}"#)
                    .into_bytes(),
            )
        };
        let mut output = Vec::new();
        let code = command(&ask, RUNNING, &mut output).unwrap();
        (code, String::from_utf8(output).unwrap())
    }

    fn installing(ask: Ask, running: &str, output: &mut Vec<u8>) -> io::Result<u8> {
        install_with(ask, running, true, output)
    }

    fn quietly(ask: Ask, running: &str, output: &mut Vec<u8>) -> io::Result<u8> {
        install_with(ask, running, false, output)
    }

    const STAGED: (&str, &str) =
        ("stage", r#""result":"staged","version":"0.0.7-alpha""#);

    #[test]
    fn a_verified_release_is_installed() {
        let (code, text) = said(
            installing,
            &[
                STAGED,
                ("apply", r#""result":"applied","version":"0.0.7-alpha""#),
            ],
        );
        assert_eq!(code, 0, "{text}");
        assert!(text.contains("0.0.7-alpha is installed"), "{text}");
        assert!(text.contains("amx update rollback"), "{text}");
    }

    #[test]
    fn without_progress_only_the_outcome_is_written() {
        let (code, text) = said(
            quietly,
            &[
                STAGED,
                ("apply", r#""result":"applied","version":"0.0.7-alpha""#),
            ],
        );
        assert_eq!(code, 0, "{text}");
        assert!(
            text.starts_with("Automexia 0.0.7-alpha is installed"),
            "{text}"
        );
    }

    #[test]
    fn an_installer_copy_is_told_what_happens_next() {
        let (code, text) = said(
            installing,
            &[
                STAGED,
                ("apply", r#""result":"installer","version":"0.0.7-alpha""#),
            ],
        );
        assert_eq!(code, 0, "{text}");
        assert!(
            text.contains("Windows installer for Automexia 0.0.7-alpha"),
            "{text}"
        );
        assert!(!text.contains("rollback"), "{text}");
    }

    #[test]
    fn nothing_is_applied_unless_a_package_was_staged() {
        for (stage, code, expected) in [
            (r#""result":"current""#, 0, "is up to date"),
            (
                r#""result":"manual","version":"0.0.7-alpha""#,
                1,
                "releases/tag/v0.0.7-alpha",
            ),
            (
                r#""result":"failed","failure":"storage""#,
                1,
                "could not be written",
            ),
        ] {
            // There is no answer for `apply`, so asking would show.
            let (got, text) = said(installing, &[("stage", stage)]);
            assert_eq!(got, code, "{text}");
            assert!(text.contains(expected), "{text}");
            assert!(!text.contains("did not answer"), "{text}");
        }
    }

    #[test]
    fn a_failed_missing_or_foreign_answer_is_not_success() {
        let (code, text) = said(
            installing,
            &[
                STAGED,
                ("apply", r#""result":"failed","failure":"unstartable""#),
            ],
        );
        assert_eq!(code, 1);
        assert!(text.contains("did not start"), "{text}");
        let (code, text) = said(installing, &[STAGED]);
        assert_eq!(code, 1);
        assert!(text.contains("did not answer"), "{text}");

        // A helper of another version, answering in the form each command reads.
        let other = |argument: &str| {
            let result = if argument == "rollback" {
                r#""result":"nothing""#
            } else {
                r#""result":"current""#
            };
            Some(
                format!(r#"{{"protocol":1,"installed":"0.0.5-alpha",{result}}}"#)
                    .into_bytes(),
            )
        };
        for command in [installing, rollback_with] {
            let mut output = Vec::new();
            assert_eq!(command(&other, RUNNING, &mut output).unwrap(), 1);
            let text = String::from_utf8(output).unwrap();
            assert!(text.contains("belongs to another version"), "{text}");
        }
    }

    #[test]
    fn going_back_names_the_version_that_returned() {
        for (result, code, expected) in [
            (
                r#""result":"restored","version":"0.0.5-alpha""#,
                0,
                "0.0.5-alpha is back",
            ),
            (r#""result":"nothing""#, 1, "no earlier version"),
            (r#""result":"manual""#, 1, "cannot go back by itself"),
            (
                r#""result":"failed","failure":"busy""#,
                1,
                "already running",
            ),
        ] {
            let (got, text) = said(rollback_with, &[("rollback", result)]);
            assert_eq!(got, code, "{text}");
            assert!(text.contains(expected), "{text}");
        }
    }

    #[test]
    fn an_absent_helper_is_not_started() {
        let directory = tempfile::tempdir().unwrap();
        let absent = directory.path().join(HELPER);
        let mut output = Vec::new();
        assert_eq!(
            install(&absent, RUNNING, true, true, &mut output).unwrap(),
            1
        );
        assert_eq!(rollback(&absent, RUNNING, &mut output).unwrap(), 1);
        assert!(String::from_utf8(output)
            .unwrap()
            .contains("does not include"));
    }

    #[test]
    fn installing_is_off_unless_it_is_asked_for() {
        for (value, expected) in [
            (None, false),
            (Some(""), false),
            (Some("0"), false),
            (Some("true"), false),
            (Some("1"), true),
        ] {
            assert_eq!(enabled(value.map(OsStr::new)), expected, "{value:?}");
        }
        let directory = tempfile::tempdir().unwrap();
        let helper = directory.path().join(HELPER);
        std::fs::write(&helper, "never run").unwrap();
        let mut output = Vec::new();
        assert_eq!(
            install(&helper, RUNNING, false, true, &mut output).unwrap(),
            1
        );
        let text = String::from_utf8(output).unwrap();
        assert!(text.contains("not switched on yet"), "{text}");
        assert!(text.contains(PREVIEW_VARIABLE), "{text}");
    }

    // System programs stand in for the helper: writing a script while other
    // tests start processes can leave it briefly impossible to run.
    #[cfg(unix)]
    #[test]
    fn only_a_successful_run_has_an_answer() {
        assert_eq!(
            ask(Path::new("/bin/echo"), "stage").as_deref(),
            Some(b"stage\n".as_slice())
        );
        assert_eq!(ask(Path::new("/bin/false"), "stage"), None);
        assert_eq!(ask(Path::new("/nonexistent/helper"), "stage"), None);
    }
}
