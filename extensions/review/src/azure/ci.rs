//! Checks: the builds that policies run and the statuses others posted, why
//! one failed, and running it again.

use std::collections::BTreeMap;

use automexia_git_screen::text::printable;
use serde::Deserialize;

use super::{is_id, list, load, names, parse, pull_path, Api};
use crate::checks::excerpt;
use crate::forge::{Error, Verb};
use crate::pull::{Check, Outcome, PullRequest};

/// The version that policy evaluations are asked for.
const PREVIEW: (&str, &str) = ("api-version", "7.1-preview.1");

/// One policy as it stands on a pull request.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Evaluation {
    evaluation_id: Option<String>,
    #[serde(default)]
    pub(super) status: String,
    pub(super) configuration: Configuration,
    context: Option<serde_json::Value>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Configuration {
    #[serde(default)]
    pub(super) is_blocking: bool,
    #[serde(default = "enabled")]
    pub(super) is_enabled: bool,
    #[serde(rename = "type")]
    pub(super) kind: PolicyKind,
    #[serde(default)]
    pub(super) settings: serde_json::Value,
}

fn enabled() -> bool {
    true
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct PolicyKind {
    #[serde(default)]
    pub(super) display_name: String,
}

impl Evaluation {
    /// The build this policy ran, if it is one that builds.
    fn build(&self) -> Option<u64> {
        self.context.as_ref()?.get("buildId")?.as_u64()
    }

    /// What the policy is called.
    pub(super) fn name(&self) -> String {
        let settings = &self.configuration.settings;
        let name = settings
            .get("displayName")
            .or_else(|| self.context.as_ref()?.get("buildDefinitionName"))
            .and_then(serde_json::Value::as_str)
            .filter(|name| !name.is_empty())
            .unwrap_or(&self.configuration.kind.display_name);
        printable(name.as_bytes())
    }

    fn outcome(&self) -> Outcome {
        match self.status.as_str() {
            "approved" => Outcome::Passed,
            "rejected" | "broken" => Outcome::Failed,
            "notApplicable" => Outcome::Skipped,
            _ => Outcome::Running,
        }
    }
}

/// A status another system posted on the pull request.
#[derive(Deserialize)]
pub(super) struct Status {
    #[serde(default)]
    id: u64,
    #[serde(default)]
    state: String,
    context: Option<StatusContext>,
}

#[derive(Deserialize)]
struct StatusContext {
    #[serde(default)]
    genre: Option<String>,
    #[serde(default)]
    name: Option<String>,
}

pub(super) fn evaluations(
    api: &dyn Api,
    repository: &str,
    project: &str,
    number: u64,
) -> Result<Vec<Evaluation>, Error> {
    if !is_id(project) {
        return Err(Error::Unreadable("the project"));
    }
    let (name, _) = names(repository)?;
    let artifact = format!("vstfs:///CodeReview/CodeReviewId/{project}/{number}");
    list(
        api,
        &format!("{name}/_apis/policy/evaluations"),
        &[("artifactId", &artifact), PREVIEW],
        "the policies",
    )
}

pub(super) fn statuses(
    api: &dyn Api,
    repository: &str,
    number: u64,
) -> Result<Vec<Status>, Error> {
    let path = format!("{}/statuses", pull_path(repository, number)?);
    list(api, &path, &[], "the checks")
}

/// Builds and statuses in one list, failures first.
pub(super) fn checks(evaluations: Vec<Evaluation>, statuses: Vec<Status>) -> Vec<Check> {
    let builds = evaluations
        .iter()
        .filter(|one| one.configuration.is_enabled)
        .filter(|one| {
            one.build().is_some() || one.configuration.kind.display_name == "Build"
        })
        .map(|one| Check {
            name: one.name(),
            outcome: one.outcome(),
            seconds: None,
            job: one.build().map(|build| (build, build)),
        });
    // Each keeps only what it last said.
    let mut latest: BTreeMap<String, Status> = BTreeMap::new();
    for status in statuses {
        let name = status.context.as_ref().map_or_else(String::new, |context| {
            let parts = [&context.genre, &context.name];
            let said: Vec<&str> = parts
                .iter()
                .filter_map(|part| part.as_deref())
                .filter(|part| !part.is_empty())
                .collect();
            said.join("/")
        });
        if latest.get(&name).is_none_or(|kept| kept.id < status.id) {
            latest.insert(name, status);
        }
    }
    let posted = latest.into_iter().map(|(name, status)| Check {
        name: printable(name.as_bytes()),
        outcome: match status.state.as_str() {
            "succeeded" => Outcome::Passed,
            "failed" | "error" => Outcome::Failed,
            "notApplicable" => Outcome::Skipped,
            _ => Outcome::Running,
        },
        seconds: None,
        job: None,
    });
    let mut checks: Vec<Check> = builds.chain(posted).collect();
    checks.sort_by_key(|check| check.outcome);
    checks
}

#[derive(Deserialize)]
struct Timeline {
    #[serde(default)]
    records: Vec<Record>,
}

#[derive(Deserialize)]
struct Record {
    #[serde(rename = "type", default)]
    kind: String,
    #[serde(default)]
    result: Option<String>,
    #[serde(default)]
    order: Option<u64>,
    log: Option<Log>,
}

#[derive(Deserialize)]
struct Log {
    id: u64,
}

/// The log worth reading: of the first step that failed, or else of the last
/// part that wrote one.
fn worth_reading(mut records: Vec<Record>) -> Option<u64> {
    records.retain(|record| record.log.is_some());
    records.sort_by_key(|record| record.order.unwrap_or(u64::MAX));
    let failed = |record: &&Record| record.result.as_deref() == Some("failed");
    records
        .iter()
        .find(|record| failed(record) && record.kind == "Task")
        .or_else(|| records.iter().find(failed))
        .or_else(|| records.last())
        .and_then(|record| record.log.as_ref())
        .map(|log| log.id)
}

#[derive(Deserialize)]
struct Lines {
    value: Vec<String>,
}

/// The part of a build's log worth reading.
pub(super) fn log(
    api: &dyn Api,
    pull: &PullRequest,
    build: u64,
) -> Result<Vec<String>, Error> {
    let (project, _) = names(&pull.repository)?;
    let base = format!("{project}/_apis/build/builds/{build}");
    let timeline: Timeline =
        parse(&api.get(&format!("{base}/timeline"), &[])?, "the build")?;
    let Some(log) = worth_reading(timeline.records) else {
        return Err(Error::Refused(
            "Azure DevOps: this build has no log yet (o opens the web).".to_owned(),
        ));
    };
    let answer = api.get(&format!("{base}/logs/{log}"), &[])?;
    // It comes as lines in JSON or as plain text.
    let text = match serde_json::from_slice::<Lines>(&answer) {
        Ok(lines) => lines.value.join("\n"),
        Err(_) => String::from_utf8_lossy(&answer).into_owned(),
    };
    Ok(excerpt(&text))
}

/// Queue the failed builds among `builds` again.
pub(super) fn rerun(
    api: &dyn Api,
    pull: &PullRequest,
    builds: &[u64],
) -> Result<(), Error> {
    let info = load::info(api, &pull.repository, pull.number)?;
    let (project, _) = names(&pull.repository)?;
    let all = evaluations(
        api,
        &pull.repository,
        &info.repository.project.id,
        pull.number,
    )?;
    let again: Vec<&str> = all
        .iter()
        .filter(|one| one.outcome() == Outcome::Failed)
        .filter(|one| one.build().is_some_and(|build| builds.contains(&build)))
        .filter_map(|one| one.evaluation_id.as_deref())
        .filter(|id| is_id(id))
        .collect();
    if again.is_empty() {
        return Err(Error::Refused(
            "Azure DevOps: no failed build is left to run again.".to_owned(),
        ));
    }
    for id in again {
        let path = format!("{project}/_apis/policy/evaluations/{id}");
        api.send(Verb::Patch, &path, &[PREVIEW], None)?;
    }
    Ok(())
}
