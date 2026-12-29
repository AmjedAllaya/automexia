//! What a change brings that deserves a look before it is merged: a key or a
//! token on an added line, which is looked for here whatever the service, and
//! on GitHub the packages with known flaws it adds and what code scanning
//! found on its lines.

use std::collections::{BTreeMap, BTreeSet};

use automexia_git_screen::checks::has_secret;
use automexia_git_screen::text::printable;
use serde::Deserialize;

use crate::forge::Error;
use crate::gh::Host;
use crate::pull::ChangedFile;
use crate::screen::content::starts;

/// Most flaws of one kind listed.
const MAX_LISTED: usize = 20;

/// The checks GitHub is asked about, as they are named when they do not
/// answer.
const PACKAGES: &str = "added packages";
const SCANNING: &str = "code scanning";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Alerts {
    /// Each file that adds what looks like a key or token, with the number of
    /// the first such line.
    pub keys: Vec<(String, u64)>,
    /// What the service's own checks found, the worst first.
    pub found: Vec<String>,
    /// The service was asked about flaws.
    pub asked: bool,
    /// Those of its checks that did not answer.
    pub unchecked: Vec<&'static str>,
}

impl Alerts {
    /// What can be seen in the change itself.
    pub fn in_files(files: &[ChangedFile]) -> Self {
        let keys = files.iter().filter_map(|file| {
            let (number, _) = added(file.patch.as_deref()?)
                .find(|(_, line)| has_secret(line.as_bytes()))?;
            Some((file.path.clone(), number))
        });
        Self {
            keys: keys.collect(),
            ..Self::default()
        }
    }

    /// The line of `path` that looks like it holds a key, if one does.
    pub fn key_line(&self, path: &str) -> Option<u64> {
        let found = self.keys.iter().find(|(file, _)| file == path);
        found.map(|(_, line)| *line)
    }

    pub fn count(&self) -> usize {
        self.keys.len() + self.found.len()
    }
}

/// The lines a patch adds, with their numbers in the new file.
fn added(patch: &str) -> impl Iterator<Item = (u64, &str)> {
    let mut next = 0;
    patch.lines().filter_map(move |line| {
        match line.as_bytes().first() {
            Some(b'@') => next = starts(line).1,
            Some(b'+') => {
                next += 1;
                return Some((next - 1, line));
            }
            // A removed line, and the note that the last one has no newline.
            Some(b'-' | b'\\') => {}
            // Unchanged, as the screen numbers it.
            _ => next += 1,
        }
        None
    })
}

#[derive(Deserialize)]
struct Change {
    change_type: String,
    name: String,
    #[serde(default)]
    version: String,
    #[serde(default)]
    vulnerabilities: Vec<Vulnerability>,
}

#[derive(Deserialize)]
struct Vulnerability {
    severity: String,
    #[serde(default)]
    advisory_ghsa_id: String,
    #[serde(default)]
    advisory_summary: String,
}

#[derive(Deserialize)]
struct Scanned {
    rule: Rule,
    tool: Tool,
    most_recent_instance: Instance,
}

#[derive(Deserialize)]
struct Rule {
    description: Option<String>,
    severity: Option<String>,
    security_severity_level: Option<String>,
}

#[derive(Deserialize)]
struct Tool {
    name: String,
}

#[derive(Deserialize)]
struct Instance {
    location: Option<Location>,
}

#[derive(Deserialize)]
struct Location {
    path: String,
    start_line: u64,
}

/// How bad a service's word for it is, the worst being 0.
fn rank(severity: &str) -> u8 {
    match severity {
        "critical" => 0,
        "high" => 1,
        "moderate" | "medium" | "error" => 2,
        "low" | "warning" => 3,
        _ => 4,
    }
}

/// The flaws of the packages added between two commits.
fn packages(
    host: &dyn Host,
    repository: &str,
    base: &str,
    head: &str,
) -> Result<Vec<(u8, String)>, Error> {
    let unreadable = || Error::Unreadable("the dependency review");
    let commit =
        |sha: &str| !sha.is_empty() && sha.bytes().all(|byte| byte.is_ascii_hexdigit());
    if !commit(base) || !commit(head) {
        return Err(unreadable());
    }
    let path = format!("repos/{repository}/dependency-graph/compare/{base}...{head}");
    let answer = host.get(&path, &[])?;
    let changes: Vec<Change> =
        serde_json::from_slice(&answer).map_err(|_| unreadable())?;
    let flaws = changes
        .iter()
        .filter(|change| change.change_type == "added")
        .flat_map(|change| {
            change.vulnerabilities.iter().map(move |flaw| {
                let text = format!(
                    "{} {} has a {} severity flaw: {} ({})",
                    change.name,
                    change.version,
                    flaw.severity,
                    flaw.advisory_summary,
                    flaw.advisory_ghsa_id,
                );
                (rank(&flaw.severity), printable(text.as_bytes()))
            })
        });
    Ok(flaws.collect())
}

/// What code scanning has found on the pull request's branch.
fn scanning(
    host: &dyn Host,
    repository: &str,
    number: u64,
) -> Result<Vec<Scanned>, Error> {
    let merged = format!("refs/pull/{number}/merge");
    let fields = [
        ("ref", merged.as_str()),
        ("state", "open"),
        ("per_page", "100"),
    ];
    let path = format!("repos/{repository}/code-scanning/alerts");
    let answer = host.get(&path, &fields)?;
    serde_json::from_slice(&answer).map_err(|_| Error::Unreadable("code scanning"))
}

/// The findings on lines the pull request adds. The branch's list holds what
/// was there before it too.
fn on_new_lines(findings: Vec<Scanned>, files: &[ChangedFile]) -> Vec<(u8, String)> {
    let new: BTreeMap<&str, BTreeSet<u64>> = files
        .iter()
        .filter_map(|file| {
            let lines = added(file.patch.as_deref()?).map(|(number, _)| number);
            Some((file.path.as_str(), lines.collect()))
        })
        .collect();
    let ours = findings.into_iter().filter_map(|alert| {
        let at = alert.most_recent_instance.location?;
        if !new.get(at.path.as_str())?.contains(&at.start_line) {
            return None;
        }
        let rule = alert.rule;
        let level = rule
            .security_severity_level
            .or(rule.severity)
            .unwrap_or_default();
        let text = format!(
            "{}, {level}: {} at {}:{}",
            alert.tool.name,
            rule.description.unwrap_or_default(),
            at.path,
            at.start_line,
        );
        Some((rank(&level), printable(text.as_bytes())))
    });
    ours.collect()
}

/// What GitHub answered about a pull request's change.
pub(crate) struct Answers {
    flaws: Result<Vec<(u8, String)>, Error>,
    findings: Result<Vec<Scanned>, Error>,
}

/// Ask GitHub about the change between the commits of `base` and `head`.
pub(crate) fn ask_github(
    host: &dyn Host,
    repository: &str,
    number: u64,
    (base, head): (&str, &str),
) -> Result<Answers, Error> {
    std::thread::scope(|scope| {
        let flaws = scope.spawn(|| packages(host, repository, base, head));
        let findings = scanning(host, repository, number);
        let flaws = flaws.join().unwrap_or(Err(Error::TooSlow));
        Ok(Answers { flaws, findings })
    })
}

/// Everything known about a GitHub pull request's change. A check that is off,
/// or not allowed, is named and never stops it from opening.
pub(crate) fn from_github(
    answers: Result<Answers, Error>,
    files: &[ChangedFile],
) -> Alerts {
    let mut alerts = Alerts {
        asked: true,
        ..Alerts::in_files(files)
    };
    let Ok(Answers { flaws, findings }) = answers else {
        alerts.unchecked = vec![PACKAGES, SCANNING];
        return alerts;
    };
    let findings = findings.map(|found| on_new_lines(found, files));
    let mut found = Vec::new();
    for (name, answer) in [(PACKAGES, flaws), (SCANNING, findings)] {
        match answer {
            Ok(mut some) => {
                some.sort();
                some.dedup();
                let more = some.len().saturating_sub(MAX_LISTED);
                some.truncate(MAX_LISTED);
                if more > 0 {
                    let rest = format!("and {more} more from {name}, on the web");
                    some.push((u8::MAX, rest));
                }
                found.append(&mut some);
            }
            Err(_) => alerts.unchecked.push(name),
        }
    }
    found.sort_by_key(|(rank, _)| *rank);
    alerts.found = found.into_iter().map(|(_, text)| text).collect();
    alerts
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(path: &str, patch: &str) -> ChangedFile {
        ChangedFile {
            path: path.to_owned(),
            previous: None,
            added: false,
            removed: false,
            additions: 1,
            deletions: 0,
            patch: Some(patch.to_owned()),
        }
    }

    #[test]
    fn a_key_is_seen_on_an_added_line_only_and_numbered_in_the_new_file() {
        // Joined here so that secret scanners do not read a key in the source.
        let key = format!("AKIA{}", "Q".repeat(16));
        let patch =
            format!("@@ -10,3 +20,4 @@\n context\n-{key}\n+let a = 1;\n+id = \"{key}\"");
        let removed_only = format!("@@ -1,2 +1,1 @@\n-{key}\n kept");
        let files = [
            file("src/config.rs", &patch),
            file("src/old.rs", &removed_only),
        ];
        let alerts = Alerts::in_files(&files);
        assert_eq!(alerts.keys, [("src/config.rs".to_owned(), 22)]);
        assert_eq!(alerts.key_line("src/config.rs"), Some(22));
        assert_eq!(alerts.key_line("src/old.rs"), None);
        assert_eq!(alerts.count(), 1);
        assert!(!alerts.asked);
    }

    #[test]
    fn a_check_that_does_not_answer_is_named() {
        let both = from_github(Err(Error::TooSlow), &[]);
        assert_eq!(both.unchecked, [PACKAGES, SCANNING]);
        let answers = Answers {
            flaws: Err(Error::Unreadable("the dependency review")),
            findings: Ok(Vec::new()),
        };
        let one = from_github(Ok(answers), &[]);
        assert_eq!(one.unchecked, [PACKAGES]);
        assert!(one.asked && one.found.is_empty());
    }

    #[test]
    fn a_long_list_of_flaws_is_cut_and_counted() {
        let flaws = (0..25).map(|at| (1, format!("flaw {at:02}")));
        let answers = Answers {
            flaws: Ok(flaws.collect()),
            findings: Ok(Vec::new()),
        };
        let alerts = from_github(Ok(answers), &[]);
        assert_eq!(alerts.found.len(), MAX_LISTED + 1);
        let last = alerts.found.last().map(String::as_str);
        assert_eq!(last, Some("and 5 more from added packages, on the web"));
    }

    #[test]
    fn added_lines_are_numbered_across_hunks() {
        let patch =
            "@@ -1 +1,2 @@\n+one\n two\n@@ -9,2 +11,2 @@\n-gone\n+new\n\\ No newline";
        let lines: Vec<_> = added(patch).collect();
        assert_eq!(lines, [(1, "+one"), (11, "+new")]);
    }
}
