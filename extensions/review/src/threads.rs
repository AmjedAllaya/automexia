//! Conversations on lines: whether each is resolved, replying to one, and
//! resolving it.
//!
//! GitHub only tells which conversations are resolved through its GraphQL
//! API, so that is used here and nowhere else.

use std::collections::BTreeMap;

use base64::Engine;
use serde::{Deserialize, Serialize};

use crate::decision;
use crate::fix::{self, Change};
use crate::forge::{Error, Verb};
use crate::gh::Host;
use crate::inbox::is_repository;
use crate::pull::{Home, PullRequest};

/// A conversation as GraphQL knows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Thread {
    /// What GraphQL calls it.
    pub node: String,
    pub resolved: bool,
}

const LIST: &str = "query($owner:String!,$name:String!,$number:Int!){\
repository(owner:$owner,name:$name){pullRequest(number:$number){\
reviewThreads(first:100){nodes{id isResolved comments(first:1){\
nodes{databaseId}}}}}}}";

const RESOLVE: &str = "mutation($id:ID!){resolveReviewThread(input:{threadId:$id}){\
thread{isResolved}}}";

const UNRESOLVE: &str = "mutation($id:ID!){unresolveReviewThread(input:{threadId:$id}){\
thread{isResolved}}}";

#[derive(Deserialize)]
struct Answer {
    data: Data,
}

#[derive(Deserialize)]
struct Data {
    repository: Repository,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Repository {
    pull_request: Pull,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Pull {
    review_threads: Nodes<Node>,
}

#[derive(Deserialize)]
struct Nodes<T> {
    nodes: Vec<T>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Node {
    id: String,
    is_resolved: bool,
    comments: Nodes<First>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct First {
    database_id: u64,
}

/// The conversations of a pull request, by the number of the comment that
/// started each.
pub fn list(
    host: &dyn Host,
    repository: &str,
    number: u64,
) -> Result<BTreeMap<u64, Thread>, Error> {
    let Some((owner, name)) = repository
        .split_once('/')
        .filter(|_| is_repository(repository))
    else {
        return Err(Error::Unreadable("the repository"));
    };
    let number = number.to_string();
    let answer = host.graphql(
        LIST,
        &[("owner", owner), ("name", name)],
        &[("number", &number)],
    )?;
    let answer: Answer = serde_json::from_slice(&answer)
        .map_err(|_| Error::Unreadable("the conversations"))?;
    Ok(answer
        .data
        .repository
        .pull_request
        .review_threads
        .nodes
        .into_iter()
        .filter_map(|node| {
            let started = node.comments.nodes.first()?.database_id;
            let thread = Thread {
                node: node.id,
                resolved: node.is_resolved,
            };
            Some((started, thread))
        })
        .collect())
}

/// Resolve the conversation GraphQL calls `node`, or open it again.
pub fn set_resolved(host: &dyn Host, node: &str, resolved: bool) -> Result<(), Error> {
    let query = if resolved { RESOLVE } else { UNRESOLVE };
    host.graphql(query, &[("id", node)], &[]).map(|_| ())
}

#[derive(Serialize)]
struct Reply<'a> {
    body: &'a str,
}

/// Answer the conversation that comment `started` began.
pub fn reply(
    host: &dyn Host,
    repository: &str,
    number: u64,
    started: u64,
    body: &str,
) -> Result<(), Error> {
    if !is_repository(repository) {
        return Err(Error::Unreadable("the repository"));
    }
    let path = format!("repos/{repository}/pulls/{number}/comments/{started}/replies");
    let body = serde_json::to_vec(&Reply { body })
        .map_err(|_| Error::Unreadable("the reply"))?;
    match host.send(Verb::Post, &path, Some(&body)) {
        Ok(_) => Ok(()),
        Err(Error::TooSlow) => Err(Error::Unconfirmed),
        Err(error) => Err(error),
    }
}

#[derive(Deserialize)]
struct Opened {
    #[serde(default)]
    state: String,
    head: Head,
}

#[derive(Deserialize)]
struct Head {
    sha: String,
}

/// A file as GitHub keeps it, with what names this version of it.
#[derive(Deserialize)]
struct Kept {
    sha: String,
    #[serde(default)]
    encoding: String,
    #[serde(default)]
    content: String,
}

#[derive(Serialize)]
struct Commit<'a> {
    message: &'a str,
    content: String,
    /// The version replaced; none makes a new file.
    #[serde(skip_serializing_if = "Option::is_none")]
    sha: Option<&'a str>,
    branch: &'a str,
}

/// Where the branch of `pull` lives, when the pull request is still open and
/// the commit that was read is still its newest.
fn unchanged<'a>(host: &dyn Host, pull: &'a PullRequest) -> Result<&'a Home, Error> {
    let gone = || Error::Refused("Its branch is gone.".to_owned());
    let home = pull.home.as_ref().ok_or_else(gone)?;
    if !is_repository(&pull.repository) || !is_repository(&home.repository) {
        return Err(Error::Unreadable("the repository"));
    }
    let asked = format!("repos/{}/pulls/{}", pull.repository, pull.number);
    let opened: Opened = serde_json::from_slice(&host.get(&asked, &[])?)
        .map_err(|_| Error::Unreadable("the pull request"))?;
    if opened.state == "closed" {
        return Err(Error::Refused("It is no longer open.".to_owned()));
    }
    if opened.head.sha != pull.commit {
        return Err(Error::Changed);
    }
    Ok(home)
}

/// Commit `change` to the file at `path` on the branch of `pull`, only if the
/// commit that was read is still its newest.
pub fn apply(
    host: &dyn Host,
    pull: &PullRequest,
    path: &str,
    change: &Change,
) -> Result<(), Error> {
    let home = unchanged(host, pull)?;
    let name = fix::requested(path, true).ok_or(Error::Unreadable("the file name"))?;
    let file = format!("repos/{}/contents/{name}", home.repository);
    let kept: Kept = serde_json::from_slice(&host.get(&file, &[("ref", &pull.commit)])?)
        .map_err(|_| Error::Unreadable("the file"))?;
    let engine = base64::engine::general_purpose::STANDARD;
    let text: String = kept.content.split_ascii_whitespace().collect();
    let content = engine
        .decode(text)
        .ok()
        .filter(|_| kept.encoding == "base64")
        .ok_or_else(|| {
            Error::Refused("The file is too large to change from here.".to_owned())
        })?;
    let made = fix::replaced(&content, change).ok_or_else(|| {
        Error::Refused("The file has no such lines to replace.".to_owned())
    })?;
    let message = format!("Apply a suggested change to {path}");
    write(host, &file, &message, &made, Some(&kept.sha), &home.branch)
}

/// Commit `content` to `file` on `branch`, replacing the version `sha` names
/// or making a new file.
fn write(
    host: &dyn Host,
    file: &str,
    message: &str,
    content: &[u8],
    sha: Option<&str>,
    branch: &str,
) -> Result<(), Error> {
    let body = serde_json::to_vec(&Commit {
        message,
        content: base64::engine::general_purpose::STANDARD.encode(content),
        sha,
        branch,
    })
    .map_err(|_| Error::Unreadable("the change"))?;
    match host.send(Verb::Put, file, Some(&body)) {
        Ok(_) => Ok(()),
        Err(Error::TooSlow) => Err(Error::Unconfirmed),
        Err(error) => Err(error),
    }
}

/// Commit a new file to the branch of `pull`, only if the commit that was read
/// is still its newest. GitHub refuses to replace a file that way.
pub fn create(
    host: &dyn Host,
    pull: &PullRequest,
    path: &str,
    content: &str,
    message: &str,
) -> Result<(), Error> {
    let home = unchanged(host, pull)?;
    let name = fix::requested(path, true).ok_or(Error::Unreadable("the file name"))?;
    let file = format!("repos/{}/contents/{name}", home.repository);
    let written = write(host, &file, message, content.as_bytes(), None, &home.branch);
    written.map_err(|error| match error {
        // How GitHub says that the file is there already.
        Error::Refused(why) if why.contains("wasn't supplied") => {
            Error::Refused(decision::THERE.to_owned())
        }
        other => other,
    })
}
