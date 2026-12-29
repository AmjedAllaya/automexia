//! Completing a pull request: how the branch's policies allow it, what stands
//! in the way, and doing it.
//!
//! Azure DevOps decides whether it is allowed. What is worked out here is only
//! the reason, so that it can be said before asking.

use std::thread;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use super::ci::{self, Evaluation};
use super::load::{self, Info};
use super::{is_id, pull_path, read, repository_path, Api};
use crate::forge::{Error, Verb};
use crate::inbox::State;
use crate::merge::{Gate, Merged, Method};
use crate::pull::PullRequest;

/// How many times and how long apart it is asked whether a completion is done.
const LOOKS: u32 = 5;
const BETWEEN: Duration = Duration::from_millis(if cfg!(test) { 1 } else { 1000 });

/// The ways the branch's policies allow, or every way when none says.
fn methods(evaluations: &[Evaluation]) -> Vec<Method> {
    let settings = evaluations
        .iter()
        .filter(|one| one.configuration.is_enabled)
        .map(|one| &one.configuration.settings);
    let allows = |settings: &serde_json::Value, key: &str| {
        settings.get(key).and_then(serde_json::Value::as_bool)
    };
    let all = [Method::Squash, Method::Merge, Method::Rebase];
    for settings in settings {
        let strategy = [
            (Method::Squash, allows(settings, "allowSquash")),
            (Method::Merge, allows(settings, "allowNoFastForward")),
            (Method::Rebase, allows(settings, "allowRebase")),
        ];
        if strategy.iter().any(|(_, allowed)| allowed.is_some())
            || allows(settings, "allowRebaseMerge").is_some()
        {
            return strategy
                .into_iter()
                .filter(|(_, allowed)| *allowed == Some(true))
                .map(|(method, _)| method)
                .collect();
        }
        // The older form of the rule.
        if allows(settings, "useSquashMerge") == Some(true) {
            return vec![Method::Squash];
        }
    }
    all.to_vec()
}

/// What one policy that is not met asks for.
fn unmet(evaluation: &Evaluation, open: usize) -> String {
    let name = evaluation.name();
    match evaluation.configuration.kind.display_name.as_str() {
        "Build" if evaluation.status == "running" => {
            format!("{name} is still running.")
        }
        "Build" => format!("{name} has not succeeded."),
        "Status" => format!("{name} has not succeeded."),
        "Minimum number of reviewers" => "It needs more approvals.".to_owned(),
        "Required reviewers" => "A required reviewer has not approved.".to_owned(),
        "Comment requirements" if open > 0 => {
            format!("{open} conversation(s) are not resolved.")
        }
        "Comment requirements" => "Some comments are not resolved.".to_owned(),
        "Work item linking" => "It has no linked work item.".to_owned(),
        _ => format!("The policy \u{201c}{name}\u{201d} is not met."),
    }
}

/// Why it cannot be completed now, what else is worth knowing, and whether
/// only policies are in the way.
fn standing(
    pull: &PullRequest,
    info: &Info,
    evaluations: &[Evaluation],
) -> (Vec<String>, Vec<String>, bool) {
    let (mut blockers, mut warnings) = (Vec::new(), Vec::new());
    match info.state() {
        State::Open => {}
        State::Merged => {
            return (vec!["It is already merged.".to_owned()], warnings, false)
        }
        State::Closed => return (vec!["It is abandoned.".to_owned()], warnings, false),
    }
    if info.is_draft {
        blockers.push("It is a draft.".to_owned());
    }
    match info.merge_status.as_deref() {
        Some("conflicts") => blockers.push(format!("It conflicts with {}.", pull.base)),
        Some("failure") => blockers
            .push("Azure DevOps could not prepare the merge (o shows why).".to_owned()),
        Some("queued") => warnings.push(
            "Azure DevOps is still checking for conflicts; R asks again.".to_owned(),
        ),
        _ => {}
    }
    for reviewer in info.reviewers.iter().filter(|one| !one.is_group()) {
        match reviewer.vote {
            ..=-10 => blockers.push(format!("{} rejected it.", reviewer.who())),
            -9..=-1 => blockers.push(format!("{} asked for changes.", reviewer.who())),
            _ => {}
        }
    }
    let fixed = !blockers.is_empty();
    let open = pull.open_conversations();
    for evaluation in evaluations {
        if !evaluation.configuration.is_enabled
            || matches!(evaluation.status.as_str(), "approved" | "notApplicable")
        {
            continue;
        }
        if evaluation.configuration.is_blocking {
            blockers.push(unmet(evaluation, open));
        } else if evaluation.status == "rejected" {
            warnings.push(format!(
                "{} failed, which does not stop it.",
                evaluation.name()
            ));
        }
    }
    let only_policies = !fixed && !blockers.is_empty();
    (blockers, warnings, only_policies)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Repository {
    default_branch: Option<String>,
}

/// Ask how `pull` can be completed and what stands in the way.
pub(super) fn gate(api: &dyn Api, pull: &PullRequest) -> Result<Gate, Error> {
    let info = load::info(api, &pull.repository, pull.number)?;
    let evaluations = ci::evaluations(
        api,
        &pull.repository,
        &info.repository.project.id,
        pull.number,
    )?;
    let repository: Repository = read(
        api,
        &repository_path(&pull.repository)?,
        &[],
        "the repository",
    )?;
    let (mut blockers, warnings, only_policies) = standing(pull, &info, &evaluations);
    let methods = methods(&evaluations);
    if methods.is_empty() {
        blockers.push("The way it must be merged is only on the web (o).".to_owned());
    }
    Ok(Gate {
        can_wait: only_policies
            && !methods.is_empty()
            && info.auto_complete_set_by.is_none(),
        methods,
        deletes_branch: false,
        can_delete: info.branch_here()
            && repository.default_branch.as_deref().map(load::branch)
                != Some(info.head()),
        blockers,
        warnings,
    })
}

fn strategy(method: Method) -> &'static str {
    match method {
        Method::Squash => "squash",
        Method::Merge => "noFastForward",
        Method::Rebase => "rebase",
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Options {
    merge_strategy: &'static str,
    delete_source_branch: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Commit<'a> {
    commit_id: &'a str,
}

#[derive(Serialize)]
struct By<'a> {
    id: &'a str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Update<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    status: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    last_merge_source_commit: Option<Commit<'a>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    auto_complete_set_by: Option<By<'a>>,
    completion_options: Options,
}

fn update(api: &dyn Api, pull: &PullRequest, change: &Update<'_>) -> Result<(), Error> {
    // What is completed has to be what was read.
    let info = load::info(api, &pull.repository, pull.number)?;
    if load::commit(&info)? != pull.commit {
        return Err(Error::Changed);
    }
    let body = serde_json::to_vec(change).map_err(|_| Error::Unreadable("the merge"))?;
    let path = pull_path(&pull.repository, pull.number)?;
    match api.send(Verb::Patch, &path, &[], Some(&body)) {
        Ok(_) => Ok(()),
        Err(Error::TooSlow) => Err(Error::Unconfirmed),
        Err(error) => Err(error),
    }
}

/// Wait for the completion that was asked for, which happens after the
/// answer.
fn completed(api: &dyn Api, pull: &PullRequest) -> Result<(), Error> {
    for _ in 0..LOOKS {
        let info = load::info(api, &pull.repository, pull.number)
            .map_err(|_| Error::Unconfirmed)?;
        if info.state() == State::Merged {
            return Ok(());
        }
        if let Some("conflicts" | "rejectedByPolicy" | "failure") =
            info.merge_status.as_deref()
        {
            return Err(Error::Refused(
                "Azure DevOps: it was not completed (o shows why).".to_owned(),
            ));
        }
        thread::sleep(BETWEEN);
    }
    Err(Error::Refused(
        "Azure DevOps: it is still completing. R shows how it went.".to_owned(),
    ))
}

/// Complete `pull` by `method`, only if `commit` is still its newest, and
/// delete its branch if asked.
pub(super) fn merge(
    api: &dyn Api,
    pull: &PullRequest,
    method: Method,
    delete_branch: bool,
) -> Result<Merged, Error> {
    let change = Update {
        status: Some("completed"),
        last_merge_source_commit: Some(Commit {
            commit_id: &pull.commit,
        }),
        auto_complete_set_by: None,
        completion_options: Options {
            merge_strategy: strategy(method),
            delete_source_branch: delete_branch && pull.branch_here,
        },
    };
    update(api, pull, &change)?;
    completed(api, pull).map(|()| Merged::Done)
}

/// Turn on auto-complete: Azure DevOps completes it once its policies pass.
pub(super) fn merge_when_ready(
    api: &dyn Api,
    me: &str,
    pull: &PullRequest,
    method: Method,
) -> Result<(), Error> {
    if !is_id(me) {
        return Err(Error::Unreadable("your account"));
    }
    let change = Update {
        status: None,
        last_merge_source_commit: None,
        auto_complete_set_by: Some(By { id: me }),
        completion_options: Options {
            merge_strategy: strategy(method),
            delete_source_branch: false,
        },
    };
    update(api, pull, &change)
}
