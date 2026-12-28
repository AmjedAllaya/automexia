//! Azure DevOps' work items assigned to the person, and what is written on one.

use std::collections::BTreeMap;

use automexia_git_screen::text::printable;
use serde::Deserialize;

use super::{encode, name, read, Api, Identity};
use crate::forge::{Error, Kind, Verb};
use crate::inbox::{is_azure_name, seconds};
use crate::issues::{Discussion, Issue, MAX_COMMENTS, MAX_ISSUES};
use crate::pull::lines;

/// Work that is still to be done, in any of the process templates.
const ASSIGNED: &str = "SELECT [System.Id] FROM WorkItems \
WHERE [System.AssignedTo] = @Me \
AND [System.State] NOT IN ('Closed', 'Done', 'Removed') \
ORDER BY [System.ChangedDate] DESC";

const FIELDS: &str = "System.TeamProject,System.Title,System.ChangedDate,System.Tags";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Found {
    work_items: Vec<Reference>,
}

#[derive(Deserialize)]
struct Reference {
    id: u64,
}

#[derive(Deserialize)]
struct Items {
    value: Vec<Item>,
}

#[derive(Deserialize)]
struct Item {
    id: u64,
    #[serde(default)]
    fields: BTreeMap<String, serde_json::Value>,
}

impl Item {
    fn text(&self, field: &str) -> &str {
        let value = self.fields.get(field);
        value
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default()
    }
}

pub(super) fn assigned(api: &dyn Api) -> Result<(Vec<Issue>, bool), Error> {
    let unreadable = || Error::Unreadable("your work items");
    let body = serde_json::json!({ "query": ASSIGNED }).to_string();
    // One more than is listed tells that there were more.
    let top = (MAX_ISSUES + 1).to_string();
    let answer = api.send(
        Verb::Post,
        "_apis/wit/wiql",
        &[("$top", &top)],
        Some(body.as_bytes()),
    )?;
    let found: Found = serde_json::from_slice(&answer).map_err(|_| unreadable())?;
    let more = found.work_items.len() > MAX_ISSUES;
    let ids: Vec<String> = found
        .work_items
        .iter()
        .take(MAX_ISSUES)
        .map(|item| item.id.to_string())
        .collect();
    if ids.is_empty() {
        return Ok((Vec::new(), more));
    }
    let ids = ids.join(",");
    let query = [("ids", ids.as_str()), ("fields", FIELDS)];
    let items: Items = read(api, "_apis/wit/workitems", &query, "your work items")?;
    let issues = items.value.into_iter().filter_map(|item| {
        let project = item.text("System.TeamProject");
        is_azure_name(project).then(|| Issue {
            kind: Kind::AzureDevOps,
            repository: project.to_owned(),
            number: item.id,
            title: printable(item.text("System.Title").as_bytes()),
            updated: seconds(item.text("System.ChangedDate")),
            labels: item
                .text("System.Tags")
                .split(';')
                .map(str::trim)
                .filter(|tag| !tag.is_empty())
                .take(5)
                .map(|tag| printable(tag.as_bytes()))
                .collect(),
            ..Issue::default()
        })
    });
    Ok((issues.collect(), more))
}

/// Rich text, with a line for each block so that paragraphs stay apart.
fn text(html: &str) -> Vec<String> {
    let mut broken = html.to_owned();
    for end in ["</div>", "</p>", "</li>", "<br>", "<br/>", "<br />"] {
        broken = broken.replace(end, &format!("{end}\n"));
    }
    lines(Some(&broken))
}

#[derive(Deserialize)]
struct Comments {
    comments: Vec<Comment>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Comment {
    text: Option<String>,
    created_by: Option<Identity>,
}

pub(super) fn discussion(api: &dyn Api, issue: &Issue) -> Result<Discussion, Error> {
    if !is_azure_name(&issue.repository) {
        return Err(Error::Unreadable("the work item"));
    }
    let path = format!("_apis/wit/workitems/{}", issue.number);
    let query = [("fields", "System.Description")];
    let item: Item = read(api, &path, &query, "the work item")?;
    let path = format!(
        "{}/_apis/wit/workItems/{}/comments",
        encode(&issue.repository),
        issue.number
    );
    let limit = MAX_COMMENTS.to_string();
    let query = [
        ("$top", limit.as_str()),
        ("order", "asc"),
        ("api-version", "7.1-preview.4"),
    ];
    let listed: Comments = read(api, &path, &query, "the comments")?;
    Ok(Discussion {
        description: text(item.text("System.Description")),
        comments: listed
            .comments
            .into_iter()
            .map(|one| {
                let who = name(one.created_by.as_ref());
                (who, text(one.text.as_deref().unwrap_or_default()))
            })
            .collect(),
    })
}
