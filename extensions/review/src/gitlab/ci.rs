//! The newest pipeline of a merge request: its jobs, why one failed, and
//! running the failed ones again.

use automexia_git_screen::text::printable;
use serde::Deserialize;

use super::load::Pipeline;
use super::{project, Api};
use crate::checks::excerpt;
use crate::forge::{Error, Verb};
use crate::pull::{Check, Outcome, PullRequest};

/// A job, or a job that starts another pipeline.
#[derive(Deserialize)]
pub(super) struct Job {
    id: u64,
    name: String,
    #[serde(default)]
    status: String,
    duration: Option<f64>,
    #[serde(default)]
    allow_failure: bool,
}

fn outcome(status: &str) -> Outcome {
    match status {
        "success" => Outcome::Passed,
        "failed" | "canceled" => Outcome::Failed,
        // A manual job waits for someone, which is not running.
        "skipped" | "manual" => Outcome::Skipped,
        _ => Outcome::Running,
    }
}

fn check(job: &Job, extra: &str, log: Option<(u64, u64)>) -> Check {
    let outcome = outcome(&job.status);
    let allowed = if job.allow_failure && outcome == Outcome::Failed {
        " (allowed to fail)"
    } else {
        ""
    };
    Check {
        name: format!("{}{extra}{allowed}", printable(job.name.as_bytes())),
        outcome,
        seconds: job
            .duration
            .filter(|seconds| seconds.is_finite() && *seconds >= 0.0)
            .map(|seconds| seconds.round() as u64),
        job: log,
    }
}

/// The jobs, failures first. A pipeline with none to show is one check.
pub(super) fn checks(
    jobs: Vec<Job>,
    bridges: Vec<Job>,
    pipeline: Option<&Pipeline>,
) -> Vec<Check> {
    let Some(pipeline) = pipeline else {
        return Vec::new();
    };
    let mut checks: Vec<Check> = jobs
        .iter()
        .map(|job| check(job, "", Some((pipeline.id, job.id))))
        .collect();
    checks.extend(
        bridges
            .iter()
            .map(|job| check(job, " (another pipeline)", None)),
    );
    if checks.is_empty() {
        checks.push(Check {
            name: "pipeline".to_owned(),
            outcome: outcome(&pipeline.status),
            seconds: None,
            job: None,
        });
    }
    checks.sort_by_key(|check| check.outcome);
    checks
}

/// The project the pipeline ran in, as a part of a request path.
fn ran_in(pull: &PullRequest) -> Result<String, Error> {
    match pull.ci_project {
        Some(id) => Ok(id.to_string()),
        None => project(&pull.repository),
    }
}

/// A job's log without GitLab's marks for folding sections.
fn unfolded(log: &str) -> String {
    log.lines()
        .filter_map(|line| {
            // What a carriage return wrote over is not seen.
            let seen = line.trim_end_matches('\r').rsplit('\r').next()?;
            (!seen.contains("section_start:") && !seen.contains("section_end:"))
                .then_some(seen)
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// The log of a job, cut to what is worth reading.
pub(super) fn log(
    api: &dyn Api,
    pull: &PullRequest,
    job: u64,
) -> Result<Vec<String>, Error> {
    let path = format!("projects/{}/jobs/{job}/trace", ran_in(pull)?);
    let answer = api.get(&path, &[])?;
    Ok(excerpt(&unfolded(&String::from_utf8_lossy(&answer))))
}

/// Run the failed jobs of each of these pipelines again.
pub(super) fn rerun(
    api: &dyn Api,
    pull: &PullRequest,
    pipelines: &[u64],
) -> Result<(), Error> {
    let project = ran_in(pull)?;
    for pipeline in pipelines {
        let path = format!("projects/{project}/pipelines/{pipeline}/retry");
        api.send(Verb::Post, &path, None)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn section_marks_are_taken_out_of_a_log() {
        let log = "section_start:1:prepare\r\u{1b}[0KPreparing\n\
                   50%\r100%\r\nsection_end:2:prepare\r\u{1b}[0K\nERROR: Job failed";
        assert_eq!(
            unfolded(log),
            "\u{1b}[0KPreparing\n100%\n\u{1b}[0K\nERROR: Job failed"
        );
    }
}
