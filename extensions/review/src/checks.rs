//! Reading why a check failed, and running failed jobs again.

use automexia_git_screen::text::printable;

use crate::forge::{Error, Verb};
use crate::gh::Host;
use crate::inbox::is_repository;

/// Most lines shown before the first error, and after it.
const BEFORE: usize = 60;
const AFTER: usize = 5;
/// Most lines of the end shown when no error is marked.
const LAST: usize = 80;

/// One line of a log as written, without its time and colours.
fn plain(line: &str) -> String {
    let timed = line
        .split_once(' ')
        .filter(|(time, _)| time.ends_with('Z') && time.starts_with("20"));
    let line = timed.map_or(line, |(_, rest)| rest);
    let mut kept = String::with_capacity(line.len());
    let mut characters = line.chars();
    while let Some(character) = characters.next() {
        if character != '\u{1b}' {
            kept.push(character);
        } else if characters.next() == Some('[') {
            // A colour or cursor command ends at its first letter.
            let _ = characters.find(|last| ('@'..='~').contains(last));
        }
    }
    printable(kept.as_bytes())
}

/// The part of a job's log worth reading: what led to its first error, or
/// else how it ended.
pub fn excerpt(log: &str) -> Vec<String> {
    let lines: Vec<&str> = log
        .lines()
        .filter(|line| !line.ends_with("##[endgroup]"))
        .collect();
    let error = lines.iter().position(|line| line.contains("##[error]"));
    let (from, to) = match error {
        Some(at) => (at.saturating_sub(BEFORE), (at + AFTER + 1).min(lines.len())),
        None => (lines.len().saturating_sub(LAST), lines.len()),
    };
    let mut shown = Vec::new();
    if from > 0 {
        shown.push(format!("({from} earlier lines are on the web: o)"));
    }
    shown.extend(lines.get(from..to).unwrap_or_default().iter().map(|line| {
        plain(line)
            .replace("##[error]", "error: ")
            .replace("##[group]", "")
            .replace("##[section]", "")
    }));
    shown
}

/// The log of an Actions job, cut to what is worth reading.
pub fn log(host: &dyn Host, repository: &str, job: u64) -> Result<Vec<String>, Error> {
    if !is_repository(repository) {
        return Err(Error::Unreadable("the repository"));
    }
    let path = format!("repos/{repository}/actions/jobs/{job}/logs");
    let answer = host.get(&path, &[])?;
    Ok(excerpt(&String::from_utf8_lossy(&answer)))
}

/// Run the failed jobs of each of these workflow runs again.
pub fn rerun(host: &dyn Host, repository: &str, runs: &[u64]) -> Result<(), Error> {
    if !is_repository(repository) {
        return Err(Error::Unreadable("the repository"));
    }
    for run in runs {
        let path = format!("repos/{repository}/actions/runs/{run}/rerun-failed-jobs");
        host.send(Verb::Post, &path, None)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_log_is_cut_to_what_led_to_the_first_error() {
        let mut log = String::new();
        for index in 0..100 {
            log.push_str(&format!("2026-12-23T00:13:50.1Z line {index}\n"));
        }
        log.push_str("2026-12-23T00:13:51.0Z ##[group]Run tests\n");
        log.push_str("2026-12-23T00:13:51.1Z ##[endgroup]\n");
        log.push_str("2026-12-23T00:13:52.0Z \u{1b}[31;1massert failed\u{1b}[0m\n");
        log.push_str("2026-12-23T00:13:53.0Z ##[error]exit code 1\n");
        for index in 0..20 {
            log.push_str(&format!("after {index}\n"));
        }
        let shown = excerpt(&log);
        assert_eq!(shown[0], "(42 earlier lines are on the web: o)");
        assert_eq!(shown[1], "line 42");
        assert!(shown.contains(&"Run tests".to_owned()));
        assert!(shown.contains(&"assert failed".to_owned()));
        assert!(shown.contains(&"error: exit code 1".to_owned()));
        assert_eq!(shown.last().map(String::as_str), Some("after 4"));
        assert_eq!(excerpt("only\nthis\n"), ["only", "this"]);
    }
}
