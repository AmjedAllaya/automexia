//! Sending a review, and the conversations on lines.
//!
//! Comments on lines are written as GitLab's unsent comments and published
//! together, so that others get one notice and a failure sends none of them.
//! Approving is its own step, of the commit that was read.

use base64::Engine;
use serde::{Deserialize, Serialize};

use super::load::{self, DiffRefs, Reviewer};
use super::{merge_request_path, read, Api};
use crate::decision;
use crate::fix::{self, Change};
use crate::forge::{Error, Verb};
use crate::pull::{Home, PullRequest};
use crate::submit::{Decision, Remark, Review};

#[derive(Serialize)]
struct Note<'a> {
    note: &'a str,
    position: Position<'a>,
}

#[derive(Serialize)]
struct Position<'a> {
    base_sha: &'a str,
    start_sha: &'a str,
    head_sha: &'a str,
    position_type: &'static str,
    old_path: &'a str,
    new_path: &'a str,
    /// A removed line has only its old number, an added one only its new
    /// number, and an unchanged one both.
    #[serde(skip_serializing_if = "Option::is_none")]
    old_line: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    new_line: Option<u64>,
}

fn position<'a>(remark: &'a Remark, refs: &'a DiffRefs) -> Note<'a> {
    let on = &remark.on;
    Note {
        note: &remark.body,
        position: Position {
            base_sha: &refs.base_sha,
            start_sha: &refs.start_sha,
            head_sha: &refs.head_sha,
            position_type: "text",
            old_path: on.renamed_from.as_deref().unwrap_or(&on.path),
            new_path: &on.path,
            old_line: if on.old_side {
                Some(on.line)
            } else {
                on.old_line
            },
            new_line: (!on.old_side).then_some(on.line),
        },
    }
}

#[derive(Deserialize)]
struct Written {
    id: u64,
}

fn encoded(value: &impl Serialize) -> Result<Vec<u8>, Error> {
    serde_json::to_vec(value).map_err(|_| Error::Unreadable("the review"))
}

/// An answer that did not come may still have arrived.
fn sent(answer: Result<Vec<u8>, Error>) -> Result<Vec<u8>, Error> {
    answer.map_err(|error| match error {
        Error::TooSlow => Error::Unconfirmed,
        error => error,
    })
}

/// Write each comment, unsent. Publishing sends every unsent comment of the
/// account, so it stops if some were written elsewhere, and takes back its
/// own if one is refused.
fn write_comments(
    api: &dyn Api,
    path: &str,
    remarks: &[Remark],
    refs: &DiffRefs,
) -> Result<(), Error> {
    let drafts = format!("{path}/draft_notes");
    let waiting: Vec<Written> = read(api, &drafts, &[], "your unsent comments")?;
    if !waiting.is_empty() {
        return Err(Error::Refused(
            "GitLab: you have unsent comments from elsewhere. Send or delete \
             them on the web first (o)."
                .to_owned(),
        ));
    }
    let mut written: Vec<u64> = Vec::new();
    for remark in remarks {
        let answer = encoded(&position(remark, refs))
            .and_then(|body| api.send(Verb::Post, &drafts, Some(&body)))
            .and_then(|answer| {
                serde_json::from_slice::<Written>(&answer)
                    .map_err(|_| Error::Unreadable("the comment"))
            });
        match answer {
            Ok(draft) => written.push(draft.id),
            Err(error) => {
                for id in written {
                    // What cannot be taken back stops the next try, which
                    // says where to delete it.
                    let _ = api.send(Verb::Delete, &format!("{drafts}/{id}"), None);
                }
                return Err(error);
            }
        }
    }
    Ok(())
}

#[derive(Serialize)]
struct Publish<'a> {
    #[serde(skip_serializing_if = "str::is_empty")]
    note: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    reviewer_state: Option<&'static str>,
}

#[derive(Serialize)]
struct Words<'a> {
    body: &'a str,
}

/// Send the comments and the summary.
fn publish(api: &dyn Api, path: &str, review: &Review) -> Result<(), Error> {
    let summary = review.draft.summary.as_str();
    let state =
        (review.decision == Decision::RequestChanges).then_some("requested_changes");
    if review.draft.remarks.is_empty() && state.is_none() {
        if summary.is_empty() {
            return Ok(());
        }
        let body = encoded(&Words { body: summary })?;
        return sent(api.send(Verb::Post, &format!("{path}/notes"), Some(&body)))
            .map(|_| ());
    }
    let body = encoded(&Publish {
        note: summary,
        reviewer_state: state,
    })?;
    let publish = format!("{path}/draft_notes/bulk_publish");
    sent(api.send(Verb::Post, &publish, Some(&body))).map(|_| ())
}

#[derive(Serialize)]
struct Approval<'a> {
    sha: &'a str,
}

/// Approve `commit`, and no newer one.
fn approve(api: &dyn Api, path: &str, commit: &str) -> Result<(), Error> {
    let body = encoded(&Approval { sha: commit })?;
    sent(api.send(Verb::Post, &format!("{path}/approve"), Some(&body))).map(|_| ())
}

/// Older GitLabs publish the comments and leave the request for changes out.
fn asked_for_changes(api: &dyn Api, path: &str, user: &str) -> bool {
    let reviewers = format!("{path}/reviewers");
    read::<Vec<Reviewer>>(api, &reviewers, &[], "the reviewers").is_ok_and(|all| {
        all.iter()
            .any(|one| one.is(user) && one.state == "requested_changes")
    })
}

/// Send `review`, unless commits have arrived since the one that was read.
pub(super) fn review(
    api: &dyn Api,
    user: &str,
    repository: &str,
    number: u64,
    review: &Review,
) -> Result<Option<String>, Error> {
    let path = merge_request_path(repository, number)?;
    let request = load::merge_request(api, repository, number)?;
    if load::commit(&request)? != review.commit {
        return Err(Error::Moved);
    }
    if !review.draft.remarks.is_empty() {
        let refs = request
            .diff_refs
            .as_ref()
            .ok_or(Error::Unreadable("the change"))?;
        write_comments(api, &path, &review.draft.remarks, refs)?;
    }
    publish(api, &path, review)?;
    let had_words = !review.draft.is_empty();
    match review.decision {
        Decision::Comment => Ok(None),
        Decision::Approve => match approve(api, &path, &review.commit) {
            Ok(()) => Ok(None),
            // The words are out, so sending them again would repeat them.
            Err(error) if had_words => Ok(Some(format!(
                "Your comments were sent, but it was not approved ({error})"
            ))),
            Err(error) => Err(error),
        },
        Decision::RequestChanges => Ok((!asked_for_changes(api, &path, user))
            .then(|| "Sent, but GitLab did not record a request for changes".to_owned())),
    }
}

/// What GitLab calls a conversation, checked to be safe in a request path.
fn discussion(pull: &PullRequest, thread: &str) -> Result<String, Error> {
    if thread.is_empty() || !thread.bytes().all(|byte| byte.is_ascii_alphanumeric()) {
        return Err(Error::Unreadable("the conversation"));
    }
    let path = merge_request_path(&pull.repository, pull.number)?;
    Ok(format!("{path}/discussions/{thread}"))
}

/// Answer the conversation that comment `started` began.
pub(super) fn reply(
    api: &dyn Api,
    pull: &PullRequest,
    started: u64,
    body: &str,
) -> Result<(), Error> {
    let Some(thread) = pull.threads.get(&started) else {
        return Err(Error::Refused(
            "GitLab: this conversation cannot be answered here (o opens the web)."
                .to_owned(),
        ));
    };
    let path = format!("{}/notes", discussion(pull, &thread.node)?);
    let body = encoded(&Words { body })?;
    sent(api.send(Verb::Post, &path, Some(&body))).map(|_| ())
}

#[derive(Serialize)]
struct Resolved {
    resolved: bool,
}

/// Resolve the conversation `thread`, or open it again.
pub(super) fn set_resolved(
    api: &dyn Api,
    pull: &PullRequest,
    thread: &str,
    resolved: bool,
) -> Result<(), Error> {
    let body = encoded(&Resolved { resolved })?;
    api.send(Verb::Put, &discussion(pull, thread)?, Some(&body))
        .map(|_| ())
}

/// A file as GitLab keeps it, with the commit that last changed it.
#[derive(Deserialize)]
struct Kept {
    #[serde(default)]
    encoding: String,
    #[serde(default)]
    content: String,
    last_commit_id: String,
}

#[derive(Serialize)]
struct Commit<'a> {
    branch: &'a str,
    content: String,
    encoding: &'static str,
    commit_message: &'a str,
    /// GitLab refuses the change if the file moved on from this.
    #[serde(skip_serializing_if = "Option::is_none")]
    last_commit_id: Option<&'a str>,
}

/// Where the branch of `pull` lives, when the merge request is still open and
/// the commit that was read is still its newest.
fn unchanged<'a>(api: &dyn Api, pull: &'a PullRequest) -> Result<&'a Home, Error> {
    let gone = || Error::Refused("Its branch is gone.".to_owned());
    let home = pull.home.as_ref().ok_or_else(gone)?;
    let numbered = home.repository.bytes().all(|byte| byte.is_ascii_digit());
    if home.repository.is_empty() || !numbered {
        return Err(Error::Unreadable("the project"));
    }
    let request = load::merge_request(api, &pull.repository, pull.number)?;
    if matches!(request.state.as_str(), "merged" | "closed") {
        return Err(Error::Refused("It is no longer open.".to_owned()));
    }
    if load::commit(&request)? != pull.commit {
        return Err(Error::Changed);
    }
    Ok(home)
}

/// Commit `change` to the file at `path` on the branch of `pull`, only if the
/// commit that was read is still its newest.
pub(super) fn apply(
    api: &dyn Api,
    pull: &PullRequest,
    path: &str,
    change: &Change,
) -> Result<(), Error> {
    let home = unchanged(api, pull)?;
    let name = fix::requested(path, false).ok_or(Error::Unreadable("the file name"))?;
    let file = format!("projects/{}/repository/files/{name}", home.repository);
    let kept: Kept = read(api, &file, &[("ref", &pull.commit)], "the file")?;
    let engine = base64::engine::general_purpose::STANDARD;
    let content = engine
        .decode(kept.content.trim())
        .ok()
        .filter(|_| kept.encoding == "base64")
        .ok_or(Error::Unreadable("the file"))?;
    let made = fix::replaced(&content, change).ok_or_else(|| {
        Error::Refused("The file has no such lines to replace.".to_owned())
    })?;
    let body = encoded(&Commit {
        branch: &home.branch,
        content: engine.encode(made),
        encoding: "base64",
        commit_message: &format!("Apply a suggested change to {path}"),
        last_commit_id: Some(&kept.last_commit_id),
    })?;
    sent(api.send(Verb::Put, &file, Some(&body))).map(|_| ())
}

/// Commit a new file to the branch of `pull`, only if the commit that was read
/// is still its newest. GitLab refuses to replace a file that way.
pub(super) fn create(
    api: &dyn Api,
    pull: &PullRequest,
    path: &str,
    content: &str,
    message: &str,
) -> Result<(), Error> {
    let home = unchanged(api, pull)?;
    let name = fix::requested(path, false).ok_or(Error::Unreadable("the file name"))?;
    let file = format!("projects/{}/repository/files/{name}", home.repository);
    let body = encoded(&Commit {
        branch: &home.branch,
        content: base64::engine::general_purpose::STANDARD.encode(content),
        encoding: "base64",
        commit_message: message,
        last_commit_id: None,
    })?;
    match sent(api.send(Verb::Post, &file, Some(&body))) {
        Err(Error::Refused(why)) if why.contains("already exists") => {
            Err(Error::Refused(decision::THERE.to_owned()))
        }
        written => written.map(|_| ()),
    }
}
