//! Conversations on lines: whether each is resolved, replying to one, and
//! resolving it.
//!
//! GitHub only tells which conversations are resolved through its GraphQL
//! API, so that is used here and nowhere else.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::forge::{Error, Verb};
use crate::gh::Host;
use crate::inbox::is_repository;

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
