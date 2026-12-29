//! Merging a merge request: how the project allows it, what stands in the
//! way, and doing it.
//!
//! GitLab decides whether a merge is allowed, and says what it is waiting for
//! in one word, which is said here in full.

use serde::{Deserialize, Serialize};

use super::load::{self, Approvals, MergeRequest};
use super::{merge_request_path, project, read, Api};
use crate::forge::{Error, Verb};
use crate::inbox::State;
use crate::merge::{Gate, Merged, Method};
use crate::pull::PullRequest;

#[derive(Default, Deserialize)]
struct Project {
    #[serde(default)]
    squash_option: String,
    default_branch: Option<String>,
}

/// The ways the project allows, the one it prefers first.
fn methods(squash_option: &str) -> Vec<Method> {
    match squash_option {
        "never" => vec![Method::Merge],
        "always" => vec![Method::Squash],
        "default_on" => vec![Method::Squash, Method::Merge],
        _ => vec![Method::Merge, Method::Squash],
    }
}

/// Why it cannot be merged now, and what else is worth knowing.
fn standing(pull: &PullRequest, approvals_left: u64) -> (Vec<String>, Vec<String>) {
    let (mut blockers, mut warnings) = (Vec::new(), Vec::new());
    match pull.state {
        State::Open => {}
        State::Merged => return (vec!["It is already merged.".to_owned()], warnings),
        State::Closed => return (vec!["It is closed.".to_owned()], warnings),
    }
    let open = pull.open_conversations();
    let why = match pull.mergeable.as_str() {
        "mergeable" => None,
        "conflict" | "broken_status" => Some(format!("It conflicts with {}.", pull.base)),
        "need_rebase" => Some(format!("It has to be rebased onto {} first.", pull.base)),
        "not_approved" => Some(match approvals_left {
            0 => "It needs more approvals.".to_owned(),
            left => format!("It needs {left} more approval(s)."),
        }),
        "ci_must_pass" => Some("Its pipeline has to succeed first.".to_owned()),
        "ci_still_running" => Some("Its pipeline is still running.".to_owned()),
        "discussions_not_resolved" => {
            Some(format!("{open} conversation(s) are not resolved."))
        }
        "draft_status" => Some("It is a draft.".to_owned()),
        "requested_changes" => Some("A reviewer asked for changes.".to_owned()),
        "merge_request_blocked" | "blocked_status" => {
            Some("Another merge request blocks it.".to_owned())
        }
        "checking" | "unchecked" | "preparing" | "approvals_syncing" => {
            warnings.push(
                "GitLab is still working out whether it can be merged; R asks \
                 again."
                    .to_owned(),
            );
            None
        }
        _ => Some("GitLab's rules block it (o shows which).".to_owned()),
    };
    blockers.extend(why);
    (blockers, warnings)
}

/// Whether the newest pipeline has not ended.
fn running(request: &MergeRequest) -> bool {
    request.head_pipeline.as_ref().is_some_and(|pipeline| {
        matches!(
            pipeline.status.as_str(),
            "created"
                | "waiting_for_resource"
                | "preparing"
                | "pending"
                | "running"
                | "scheduled"
        )
    })
}

/// Ask how `pull` can be merged and what stands in the way.
pub(super) fn gate(api: &dyn Api, pull: &PullRequest) -> Result<Gate, Error> {
    let request = load::merge_request(api, &pull.repository, pull.number)?;
    let settings: Project = read(
        api,
        &format!("projects/{}", project(&pull.repository)?),
        &[],
        "the project",
    )?;
    let path = merge_request_path(&pull.repository, pull.number)?;
    // Only for how many are missing; without it GitLab still says some are.
    let approvals: Approvals =
        read(api, &format!("{path}/approvals"), &[], "the approvals").unwrap_or_default();
    let (blockers, warnings) = standing(pull, approvals.approvals_left);
    let fixed = matches!(pull.mergeable.as_str(), "conflict" | "need_rebase")
        || pull.draft
        || pull.state != State::Open;
    Ok(Gate {
        methods: methods(&settings.squash_option),
        can_wait: !fixed && !blockers.is_empty() && running(&request),
        deletes_branch: request.force_remove_source_branch == Some(true),
        can_delete: pull.branch_here
            && settings.default_branch.as_deref() != Some(pull.head.as_str()),
        blockers,
        warnings,
    })
}

#[derive(Serialize)]
struct Body<'a> {
    sha: &'a str,
    squash: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    should_remove_source_branch: Option<bool>,
    /// Older GitLabs know the second name of it.
    #[serde(skip_serializing_if = "Option::is_none")]
    auto_merge: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    merge_when_pipeline_succeeds: Option<bool>,
}

fn accept(
    api: &dyn Api,
    pull: &PullRequest,
    method: Method,
    delete_branch: bool,
    wait: bool,
) -> Result<(), Error> {
    let path = merge_request_path(&pull.repository, pull.number)?;
    let body = serde_json::to_vec(&Body {
        sha: &pull.commit,
        squash: method == Method::Squash,
        should_remove_source_branch: (delete_branch && pull.branch_here).then_some(true),
        auto_merge: wait.then_some(true),
        merge_when_pipeline_succeeds: wait.then_some(true),
    })
    .map_err(|_| Error::Unreadable("the merge"))?;
    match api.send(Verb::Put, &format!("{path}/merge"), Some(&body)) {
        Ok(_) => Ok(()),
        Err(Error::TooSlow) => Err(Error::Unconfirmed),
        // What GitLab says when the branch has moved on.
        Err(Error::Refused(why)) if why.contains("SHA does not match") => {
            Err(Error::Changed)
        }
        Err(Error::Refused(why)) if why.contains("405") => Err(Error::Refused(
            "GitLab: it cannot be merged now (o shows why).".to_owned(),
        )),
        Err(error) => Err(error),
    }
}

/// Merge `pull` by `method`, only if `commit` is still its newest, and delete
/// its branch if asked.
pub(super) fn merge(
    api: &dyn Api,
    pull: &PullRequest,
    method: Method,
    delete_branch: bool,
) -> Result<Merged, Error> {
    accept(api, pull, method, delete_branch, false).map(|()| Merged::Done)
}

/// Have GitLab merge it once its pipeline succeeds.
pub(super) fn merge_when_ready(
    api: &dyn Api,
    pull: &PullRequest,
    method: Method,
) -> Result<(), Error> {
    accept(api, pull, method, false, true)
}
