//! GitLab's issues assigned to the person, and what is written on one.

use automexia_git_screen::text::printable;
use serde::Deserialize;

use super::{name, project, read, Api, User, PAGE};
use crate::forge::{Error, Kind};
use crate::inbox::{is_project, seconds};
use crate::issues::{Discussion, Issue, MAX_ISSUES};
use crate::pull::lines;

#[derive(Deserialize)]
struct Listed {
    iid: u64,
    title: String,
    updated_at: String,
    #[serde(default)]
    labels: Vec<String>,
    references: References,
}

#[derive(Deserialize)]
struct References {
    /// Such as `group/project#4`.
    full: String,
}

pub(super) fn assigned(api: &dyn Api) -> Result<(Vec<Issue>, bool), Error> {
    let limit = MAX_ISSUES.to_string();
    let fields = [
        ("scope", "assigned_to_me"),
        ("state", "opened"),
        ("order_by", "updated_at"),
        ("per_page", limit.as_str()),
    ];
    let listed: Vec<Listed> = read(api, "issues", &fields, "your issues")?;
    let more = listed.len() >= MAX_ISSUES;
    let issues = listed.into_iter().filter_map(|one| {
        let (repository, _) = one.references.full.rsplit_once('#')?;
        is_project(repository).then(|| Issue {
            kind: Kind::GitLab,
            repository: repository.to_owned(),
            number: one.iid,
            title: printable(one.title.as_bytes()),
            updated: seconds(&one.updated_at),
            labels: one
                .labels
                .iter()
                .take(5)
                .map(|label| printable(label.as_bytes()))
                .collect(),
            ..Issue::default()
        })
    });
    Ok((issues.collect(), more))
}

#[derive(Deserialize)]
struct Body {
    description: Option<String>,
}

#[derive(Deserialize)]
struct Note {
    author: Option<User>,
    body: Option<String>,
    /// Written by GitLab itself about a change, not by a person.
    #[serde(default)]
    system: bool,
}

pub(super) fn discussion(api: &dyn Api, issue: &Issue) -> Result<Discussion, Error> {
    let what = "the issue";
    let path = format!(
        "projects/{}/issues/{}",
        project(&issue.repository)?,
        issue.number
    );
    let body: Body = read(api, &path, &[], what)?;
    let fields = [
        ("sort", "asc"),
        ("order_by", "created_at"),
        ("per_page", PAGE),
    ];
    let notes: Vec<Note> = read(api, &format!("{path}/notes"), &fields, what)?;
    Ok(Discussion {
        description: lines(body.description.as_deref()),
        comments: notes
            .into_iter()
            .filter(|note| !note.system)
            .map(|note| (name(note.author), lines(note.body.as_deref())))
            .collect(),
    })
}
