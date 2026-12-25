//! Sending a review, and the conversations on lines.
//!
//! Azure DevOps has no unsent comments, so each comment is a thread of its
//! own, posted one after the other. If one is refused, those already posted
//! are deleted, so that the review can be sent again whole. The vote comes
//! last.

use serde::{Deserialize, Serialize};

use super::load::{self, Latest, IN_THREAD};
use super::{is_id, pull_path, Api};
use crate::forge::{Error, Verb};
use crate::pull::PullRequest;
use crate::submit::{Decision, Remark, Review};

/// A comment that is words, not something the service wrote.
const TEXT: u8 = 1;
/// The states a thread is given.
const ACTIVE: u8 = 1;
const FIXED: u8 = 2;
const CLOSED: u8 = 4;
/// The votes a review casts.
const APPROVED: i8 = 10;
const WAITING_FOR_AUTHOR: i8 = -5;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Comment<'a> {
    parent_comment_id: u64,
    content: &'a str,
    comment_type: u8,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Opened<'a> {
    comments: [Comment<'a>; 1],
    status: u8,
    #[serde(skip_serializing_if = "Option::is_none")]
    thread_context: Option<Context>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pull_request_thread_context: Option<Tracking>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Context {
    file_path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    left_file_start: Option<Position>,
    #[serde(skip_serializing_if = "Option::is_none")]
    left_file_end: Option<Position>,
    #[serde(skip_serializing_if = "Option::is_none")]
    right_file_start: Option<Position>,
    #[serde(skip_serializing_if = "Option::is_none")]
    right_file_end: Option<Position>,
}

#[derive(Clone, Copy, Serialize)]
struct Position {
    line: u64,
    offset: usize,
}

/// What lets the service follow a comment through later pushes.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Tracking {
    change_tracking_id: u64,
    iteration_context: Iterations,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Iterations {
    first_comparing_iteration: u64,
    second_comparing_iteration: u64,
}

fn words(content: &str, parent: u64) -> Comment<'_> {
    Comment {
        parent_comment_id: parent,
        content,
        comment_type: TEXT,
    }
}

/// A thread on the whole line that `remark` was written on.
fn on_line<'a>(remark: &'a Remark, latest: &Latest) -> Opened<'a> {
    let on = &remark.on;
    let start = Position {
        line: on.line,
        offset: 1,
    };
    // The line without its sign, in the units the service counts, from one.
    let end = Position {
        line: on.line,
        offset: on.text.encode_utf16().count().max(1),
    };
    let side = |wanted: bool, position: Position| wanted.then_some(position);
    Opened {
        comments: [words(&remark.body, 0)],
        status: ACTIVE,
        thread_context: Some(Context {
            file_path: format!("/{}", on.path),
            left_file_start: side(on.old_side, start),
            left_file_end: side(on.old_side, end),
            right_file_start: side(!on.old_side, start),
            right_file_end: side(!on.old_side, end),
        }),
        pull_request_thread_context: latest
            .changes
            .iter()
            .find(|change| change.path() == on.path)
            .map(|change| Tracking {
                change_tracking_id: change.change_tracking_id,
                iteration_context: Iterations {
                    first_comparing_iteration: latest.iteration,
                    second_comparing_iteration: latest.iteration,
                },
            }),
    }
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

#[derive(Deserialize)]
struct Posted {
    id: u64,
}

fn open(api: &dyn Api, threads: &str, thread: &Opened<'_>) -> Result<u64, Error> {
    let answer = sent(api.send(Verb::Post, threads, &[], Some(&encoded(thread)?)))?;
    serde_json::from_slice::<Posted>(&answer)
        .map(|posted| posted.id)
        .map_err(|_| Error::Unconfirmed)
}

/// Delete the first comment of each of these threads. What cannot be deleted
/// stays, and the error that follows is the one that is told.
fn take_back(api: &dyn Api, threads: &str, opened: &[u64]) {
    for thread in opened {
        let comment = format!("{threads}/{thread}/comments/1");
        let _ = api.send(Verb::Delete, &comment, &[], None);
    }
}

/// Post every comment and the summary, or none.
fn post(
    api: &dyn Api,
    repository: &str,
    number: u64,
    review: &Review,
) -> Result<(), Error> {
    let threads = format!("{}/threads", pull_path(repository, number)?);
    let latest = if review.draft.remarks.is_empty() {
        None
    } else {
        Some(load::latest(api, repository, number)?)
    };
    let summary = review.draft.summary.as_str();
    let lines = latest
        .iter()
        .flat_map(|latest| review.draft.remarks.iter().map(|one| on_line(one, latest)));
    // Words that come with an approval ask for nothing, so they are not left
    // open where a rule about open comments would hold the merge.
    let about_all = (!summary.is_empty()).then(|| Opened {
        comments: [words(summary, 0)],
        status: if review.decision == Decision::Approve {
            CLOSED
        } else {
            ACTIVE
        },
        thread_context: None,
        pull_request_thread_context: None,
    });
    let mut opened = Vec::new();
    for thread in lines.chain(about_all) {
        match open(api, &threads, &thread) {
            Ok(id) => opened.push(id),
            Err(error) => {
                take_back(api, &threads, &opened);
                return Err(error);
            }
        }
    }
    Ok(())
}

#[derive(Serialize)]
struct Vote<'a> {
    id: &'a str,
    vote: i8,
}

/// Send `review`, unless commits have arrived since the one that was read.
pub(super) fn review(
    api: &dyn Api,
    me: &str,
    repository: &str,
    number: u64,
    review: &Review,
) -> Result<Option<String>, Error> {
    let info = load::info(api, repository, number)?;
    if load::commit(&info)? != review.commit {
        return Err(Error::Moved);
    }
    post(api, repository, number, review)?;
    let vote = match review.decision {
        Decision::Comment => return Ok(None),
        Decision::Approve => APPROVED,
        Decision::RequestChanges => WAITING_FOR_AUTHOR,
    };
    if !is_id(me) {
        return Err(Error::Unreadable("your account"));
    }
    let path = format!("{}/reviewers/{me}", pull_path(repository, number)?);
    let body = encoded(&Vote { id: me, vote })?;
    match sent(api.send(Verb::Put, &path, &[], Some(&body))) {
        Ok(_) => Ok(None),
        // The words are out, so sending them again would repeat them.
        Err(error) if !review.draft.is_empty() => Ok(Some(format!(
            "Your comments were sent, but your vote was not ({error})"
        ))),
        Err(error) => Err(error),
    }
}

/// The number of a thread, checked to be one.
fn numbered(thread: &str) -> Result<u64, Error> {
    thread
        .parse()
        .map_err(|_| Error::Unreadable("the conversation"))
}

/// Answer the conversation that comment `started` began.
pub(super) fn reply(
    api: &dyn Api,
    pull: &PullRequest,
    started: u64,
    body: &str,
) -> Result<(), Error> {
    let thread = started / IN_THREAD;
    let path = format!(
        "{}/threads/{thread}/comments",
        pull_path(&pull.repository, pull.number)?
    );
    let body = encoded(&words(body, started % IN_THREAD))?;
    sent(api.send(Verb::Post, &path, &[], Some(&body))).map(|_| ())
}

#[derive(Serialize)]
struct Standing {
    status: u8,
}

/// Resolve the conversation `thread`, or open it again.
pub(super) fn set_resolved(
    api: &dyn Api,
    pull: &PullRequest,
    thread: &str,
    resolved: bool,
) -> Result<(), Error> {
    let path = format!(
        "{}/threads/{}",
        pull_path(&pull.repository, pull.number)?,
        numbered(thread)?
    );
    let body = encoded(&Standing {
        status: if resolved { FIXED } else { ACTIVE },
    })?;
    api.send(Verb::Patch, &path, &[], Some(&body)).map(|_| ())
}
