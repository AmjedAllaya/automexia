//! What the update helper prints and the terminal reads.
//!
//! The report is one line of JSON. It carries no free text, so nothing a server
//! or proxy sent can reach the person's screen through it.

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::version::Version;

/// Raised when a report's meaning changes. A reader refuses other numbers.
pub const PROTOCOL_VERSION: u32 = 1;
/// A reader takes no more than this from the helper.
pub const MAX_REPORT_BYTES: usize = 4 * 1024;
/// The longest command a report asks the person to run.
pub const MAX_COMMAND_BYTES: usize = 2 * 1024;
/// A longer pause asked for by a server is cut to this.
pub const MAX_RETRY_SECONDS: u64 = 24 * 60 * 60;

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct CheckReport {
    pub protocol: u32,
    /// The version of the build that checked.
    pub installed: String,
    #[serde(flatten)]
    pub result: CheckResult,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "result", rename_all = "snake_case")]
pub enum CheckResult {
    /// No newer release counts for this build.
    Current,
    /// A newer release whose signed files verified.
    Available {
        version: String,
        source_commit: String,
    },
    Failed {
        failure: Failure,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        retry_after_seconds: Option<u64>,
    },
}

/// Why a check could not answer.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Failure {
    /// No connection, or the connection or proxy failed.
    Unreachable,
    /// The server's certificate was not accepted.
    UntrustedConnection,
    RateLimited,
    /// The server answered with something this build does not follow or read.
    Refused,
    TooLarge,
    ServerError,
    BadListing,
    VerificationFailed,
    /// The download is not the file the release signed.
    DownloadMismatch,
    /// A file could not be written, for example because the disk is full.
    Storage,
    /// Another copy of the helper is already downloading or installing.
    Busy,
    /// The folder Automexia is installed in cannot be changed by this user.
    NotWritable,
    /// The package could not be unpacked safely.
    BadPackage,
    /// The new version did not start, so it was not installed.
    Unstartable,
    /// The system's own installer could not be started or did not finish.
    Installer,
    /// The person did not approve the installation.
    NotApproved,
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Unreachable => "GitHub could not be reached",
            Self::UntrustedConnection => {
                "the connection's certificate is not trusted by this system"
            }
            Self::RateLimited => "GitHub asked to wait before checking again",
            Self::Refused => "the answer was not one this build accepts",
            Self::TooLarge => "the answer was larger than allowed",
            Self::ServerError => "GitHub returned an error",
            Self::BadListing => "the release list is not readable",
            Self::VerificationFailed => {
                "the newest release did not pass signature checks"
            }
            Self::DownloadMismatch => "the download did not match its signed checksum",
            Self::Storage => "the files could not be written",
            Self::Busy => "another download or installation is already running",
            Self::NotWritable => {
                "you are not allowed to change the folder Automexia is installed in"
            }
            Self::BadPackage => "the package could not be unpacked safely",
            Self::Unstartable => "the new version did not start",
            Self::Installer => "the system's installer did not finish",
            Self::NotApproved => "the installation was not approved",
        })
    }
}

/// What `stage` prints: whether a verified package is waiting to be installed.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct StageReport {
    pub protocol: u32,
    pub installed: String,
    #[serde(flatten)]
    pub result: StageResult,
}

impl StageReport {
    pub fn new(installed: Version, result: StageResult) -> Self {
        Self {
            protocol: PROTOCOL_VERSION,
            installed: installed.to_string(),
            result,
        }
    }

    /// Reads a helper's answer with the same rules as [`CheckReport::parse`].
    pub fn parse(bytes: &[u8]) -> Result<Self, UnreadableReport> {
        let report: Self = read(bytes)?;
        let well_formed = accepted(report.protocol, &report.installed)
            && match &report.result {
                StageResult::Staged { version } | StageResult::Manual { version } => {
                    Version::parse(version).is_ok()
                }
                StageResult::Failed {
                    retry_after_seconds,
                    ..
                } => bounded_wait(*retry_after_seconds),
                StageResult::Current => true,
            };
        well_formed.then_some(report).ok_or(UnreadableReport)
    }
}

/// What `apply` and `rollback` print.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct ApplyReport {
    pub protocol: u32,
    pub installed: String,
    #[serde(flatten)]
    pub result: ApplyResult,
}

impl ApplyReport {
    pub fn new(installed: Version, result: ApplyResult) -> Self {
        Self {
            protocol: PROTOCOL_VERSION,
            installed: installed.to_string(),
            result,
        }
    }

    /// Reads a helper's answer with the same rules as [`CheckReport::parse`].
    pub fn parse(bytes: &[u8]) -> Result<Self, UnreadableReport> {
        let report: Self = read(bytes)?;
        let well_formed = accepted(report.protocol, &report.installed)
            && match &report.result {
                ApplyResult::Command { version, command } => {
                    Version::parse(version).is_ok() && printable(command)
                }
                ApplyResult::Applied { version }
                | ApplyResult::SystemInstalled { version }
                | ApplyResult::Installer { version }
                | ApplyResult::Restored { version } => Version::parse(version).is_ok(),
                ApplyResult::Nothing
                | ApplyResult::Manual
                | ApplyResult::Failed { .. } => true,
            };
        well_formed.then_some(report).ok_or(UnreadableReport)
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "result", rename_all = "snake_case")]
pub enum ApplyResult {
    /// The new version is in place; the previous one is kept.
    Applied {
        version: String,
    },
    /// Windows Installer was started and finishes the job.
    Installer {
        version: String,
    },
    /// The system's package tool installed the new version.
    SystemInstalled {
        version: String,
    },
    /// The new version is verified, and the person has to install it with
    /// `command` because the system cannot ask them for approval here.
    Command {
        version: String,
        command: String,
    },
    /// The previous version is back in place.
    Restored {
        version: String,
    },
    /// Nothing is waiting to be installed, or there is nothing to restore.
    Nothing,
    /// This installation is updated by hand.
    Manual,
    Failed {
        failure: Failure,
    },
}

fn read<T: serde::de::DeserializeOwned>(bytes: &[u8]) -> Result<T, UnreadableReport> {
    if bytes.len() > MAX_REPORT_BYTES {
        return Err(UnreadableReport);
    }
    serde_json::from_slice(bytes).map_err(|_| UnreadableReport)
}

/// A command line that is safe to print as it is.
fn printable(command: &str) -> bool {
    !command.is_empty()
        && command.len() <= MAX_COMMAND_BYTES
        && !command.chars().any(char::is_control)
}

fn accepted(protocol: u32, installed: &str) -> bool {
    protocol == PROTOCOL_VERSION && Version::parse(installed).is_ok()
}

fn bounded_wait(seconds: Option<u64>) -> bool {
    seconds.is_none_or(|wait| wait <= MAX_RETRY_SECONDS)
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "result", rename_all = "snake_case")]
pub enum StageResult {
    Current,
    /// Downloaded, verified and waiting to be installed.
    Staged {
        version: String,
    },
    /// A newer release exists, but this installation is updated by hand.
    Manual {
        version: String,
    },
    Failed {
        failure: Failure,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        retry_after_seconds: Option<u64>,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct UnreadableReport;

impl fmt::Display for UnreadableReport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("the update helper's answer is not readable")
    }
}

impl std::error::Error for UnreadableReport {}

impl CheckReport {
    pub fn new(installed: Version, result: CheckResult) -> Self {
        Self {
            protocol: PROTOCOL_VERSION,
            installed: installed.to_string(),
            result,
        }
    }

    /// Reads a helper's answer, refusing another protocol, oversize input and
    /// versions or commits that are not well formed.
    pub fn parse(bytes: &[u8]) -> Result<Self, UnreadableReport> {
        let report: Self = read(bytes)?;
        let well_formed = accepted(report.protocol, &report.installed)
            && match &report.result {
                CheckResult::Available {
                    version,
                    source_commit,
                } => {
                    Version::parse(version).is_ok()
                        && source_commit.len() == 40
                        && source_commit
                            .bytes()
                            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
                }
                CheckResult::Failed {
                    retry_after_seconds,
                    ..
                } => bounded_wait(*retry_after_seconds),
                CheckResult::Current => true,
            };
        well_formed.then_some(report).ok_or(UnreadableReport)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn version() -> Version {
        Version::parse("0.0.6-alpha").unwrap()
    }

    #[test]
    fn stage_and_apply_reports_are_read_with_the_same_care() {
        let staged = StageReport::new(
            version(),
            StageResult::Staged {
                version: "0.0.7-alpha".to_owned(),
            },
        );
        let line = serde_json::to_vec(&staged).unwrap();
        assert_eq!(StageReport::parse(&line), Ok(staged));
        for result in [
            ApplyResult::Applied {
                version: "0.0.7-alpha".to_owned(),
            },
            ApplyResult::Restored {
                version: "0.0.6-alpha".to_owned(),
            },
            ApplyResult::SystemInstalled {
                version: "0.0.7-alpha".to_owned(),
            },
            ApplyResult::Command {
                version: "0.0.7-alpha".to_owned(),
                command: "sudo '/usr/bin/automexia-update-helper'".to_owned(),
            },
            ApplyResult::Nothing,
            ApplyResult::Manual,
            ApplyResult::Failed {
                failure: Failure::Unstartable,
            },
        ] {
            let report = ApplyReport::new(version(), result);
            let line = serde_json::to_vec(&report).unwrap();
            assert_eq!(ApplyReport::parse(&line), Ok(report));
        }
        for text in [
            r#"{"protocol":2,"installed":"0.0.6-alpha","result":"nothing"}"#,
            r#"{"protocol":1,"installed":"x","result":"nothing"}"#,
            r#"{"protocol":1,"installed":"0.0.6-alpha","result":"applied","version":"$(x)"}"#,
            r#"{"protocol":1,"installed":"0.0.6-alpha","result":"erased"}"#,
            r#"{"protocol":1,"installed":"0.0.6-alpha","result":"command","version":"0.0.7-alpha","command":""}"#,
            r#"{"protocol":1,"installed":"0.0.6-alpha","result":"command","version":"0.0.7-alpha","command":"a\nb"}"#,
            r#"{"protocol":1,"installed":"0.0.6-alpha","result":"command","version":"x","command":"a"}"#,
            r#"{"protocol":1,"installed":"0.0.6-alpha","result":"system_installed","version":"x"}"#,
        ] {
            assert!(ApplyReport::parse(text.as_bytes()).is_err(), "{text}");
            assert!(StageReport::parse(text.as_bytes()).is_err(), "{text}");
        }
    }

    #[test]
    fn every_result_survives_the_round_trip() {
        let commit = "0123456789abcdef0123456789abcdef01234567".to_owned();
        for result in [
            CheckResult::Current,
            CheckResult::Available {
                version: "0.0.7-alpha".to_owned(),
                source_commit: commit,
            },
            CheckResult::Failed {
                failure: Failure::RateLimited,
                retry_after_seconds: Some(60),
            },
            CheckResult::Failed {
                failure: Failure::Unreachable,
                retry_after_seconds: None,
            },
        ] {
            let report = CheckReport::new(version(), result);
            let line = serde_json::to_vec(&report).unwrap();
            assert_eq!(CheckReport::parse(&line), Ok(report));
        }
    }

    #[test]
    fn the_wire_names_are_stable() {
        let report = CheckReport::new(
            version(),
            CheckResult::Failed {
                failure: Failure::UntrustedConnection,
                retry_after_seconds: None,
            },
        );
        assert_eq!(
            serde_json::to_string(&report).unwrap(),
            r#"{"protocol":1,"installed":"0.0.6-alpha","result":"failed","failure":"untrusted_connection"}"#
        );
    }

    #[test]
    fn other_protocols_and_malformed_answers_are_refused() {
        for line in [
            "",
            "{}",
            r#"{"protocol":2,"installed":"0.0.6-alpha","result":"current"}"#,
            r#"{"protocol":1,"installed":"latest","result":"current"}"#,
            r#"{"protocol":1,"installed":"0.0.6-alpha","result":"failed","failure":"rate_limited","retry_after_seconds":86401}"#,
            r#"{"protocol":1,"installed":"0.0.6-alpha","result":"unknown"}"#,
            r#"{"protocol":1,"installed":"0.0.6-alpha","result":"available","version":"x","source_commit":"0123456789abcdef0123456789abcdef01234567"}"#,
            r#"{"protocol":1,"installed":"0.0.6-alpha","result":"available","version":"0.0.7-alpha","source_commit":"abc"}"#,
        ] {
            assert_eq!(
                CheckReport::parse(line.as_bytes()),
                Err(UnreadableReport),
                "{line}"
            );
        }
        let oversize = vec![b' '; MAX_REPORT_BYTES + 1];
        assert_eq!(CheckReport::parse(&oversize), Err(UnreadableReport));
    }
}
