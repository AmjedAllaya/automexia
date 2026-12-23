//! GitHub's issues assigned to the person, and what is written on one.

use automexia_git_screen::text::printable;
use serde::Deserialize;

use crate::forge::{Error, Kind};
use crate::gh::Host;
use crate::inbox::{is_repository, login, seconds, Person};
use crate::issues::{Discussion, Issue, MAX_COMMENTS};
use crate::pull::lines;

const QUERY: &str = "query($search:String!){\
search(query:$search,type:ISSUE,first:50){pageInfo{hasNextPage}\
nodes{... on Issue{number title updatedAt repository{nameWithOwner} \
labels(first:5){nodes{name}}}}}}";

const ASSIGNED: &str = "is:issue is:open assignee:@me sort:updated-desc";

#[derive(Deserialize)]
struct Answer {
    data: Data,
}

#[derive(Deserialize)]
struct Data {
    search: Search,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Search {
    page_info: Page,
    nodes: Vec<Node>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Page {
    has_next_page: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Node {
    number: u64,
    title: String,
    updated_at: String,
    repository: Repository,
    labels: Option<Labels>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Repository {
    name_with_owner: String,
}

#[derive(Deserialize)]
struct Labels {
    nodes: Vec<Label>,
}

#[derive(Deserialize)]
struct Label {
    name: String,
}

pub(crate) fn assigned(host: &dyn Host) -> Result<(Vec<Issue>, bool), Error> {
    let answer = host.graphql(QUERY, &[("search", ASSIGNED)], &[])?;
    let answer: Answer =
        serde_json::from_slice(&answer).map_err(|_| Error::Unreadable("your issues"))?;
    let search = answer.data.search;
    let issues = search
        .nodes
        .into_iter()
        .filter(|node| is_repository(&node.repository.name_with_owner))
        .map(|node| Issue {
            kind: Kind::GitHub,
            repository: node.repository.name_with_owner,
            number: node.number,
            title: printable(node.title.as_bytes()),
            updated: seconds(&node.updated_at),
            labels: node
                .labels
                .into_iter()
                .flat_map(|labels| labels.nodes)
                .map(|label| printable(label.name.as_bytes()))
                .collect(),
            ..Issue::default()
        });
    Ok((issues.collect(), search.page_info.has_next_page))
}

#[derive(Deserialize)]
struct Body {
    body: Option<String>,
}

#[derive(Deserialize)]
struct Comment {
    user: Option<Person>,
    body: Option<String>,
}

pub(crate) fn discussion(host: &dyn Host, issue: &Issue) -> Result<Discussion, Error> {
    let unreadable = || Error::Unreadable("the issue");
    if !is_repository(&issue.repository) {
        return Err(unreadable());
    }
    let path = format!("repos/{}/issues/{}", issue.repository, issue.number);
    let body = host.get(&path, &[])?;
    let body: Body = serde_json::from_slice(&body).map_err(|_| unreadable())?;
    let limit = MAX_COMMENTS.to_string();
    let comments = host.get(&format!("{path}/comments"), &[("per_page", &limit)])?;
    let comments: Vec<Comment> =
        serde_json::from_slice(&comments).map_err(|_| unreadable())?;
    Ok(Discussion {
        description: lines(body.body.as_deref()),
        comments: comments
            .into_iter()
            .map(|one| (login(one.user), lines(one.body.as_deref())))
            .collect(),
    })
}
