//! Azure Pipelines approvals that wait for the person.

use automexia_git_screen::text::printable;
use serde::Deserialize;

use super::{encode, read, Api};
use crate::deployments::{Deployment, Handle, MAX_WAITING};
use crate::forge::{Error, Kind, Verb};
use crate::inbox::{is_azure_name, seconds};

#[derive(Deserialize)]
struct Listing {
    value: Vec<Approval>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Approval {
    id: String,
    status: String,
    created_on: String,
    instructions: Option<String>,
    pipeline: Option<Pipeline>,
}

#[derive(Deserialize)]
struct Pipeline {
    name: String,
    owner: Option<Owner>,
}

/// The run of the pipeline.
#[derive(Deserialize)]
struct Owner {
    name: String,
}

/// Approval ids are GUIDs.
fn is_guid(id: &str) -> bool {
    !id.is_empty()
        && id
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit() || byte == b'-')
}

fn path(project: &str) -> Result<String, Error> {
    is_azure_name(project)
        .then(|| format!("{}/_apis/pipelines/approvals", encode(project)))
        .ok_or(Error::Unreadable("the project"))
}

pub(super) fn waiting(
    api: &dyn Api,
    project: &str,
    me: &str,
) -> Result<Vec<Deployment>, Error> {
    let limit = MAX_WAITING.to_string();
    let query = [
        ("userIds", me),
        ("state", "pending"),
        ("$expand", "steps"),
        ("top", limit.as_str()),
    ];
    let listed: Listing = read(api, &path(project)?, &query, "the approvals")?;
    Ok(listed
        .value
        .into_iter()
        .filter(|one| one.status == "pending" && is_guid(&one.id))
        .take(MAX_WAITING)
        .map(|one| {
            let (name, run) = one.pipeline.map_or_else(Default::default, |pipeline| {
                let run = pipeline.owner.map(|owner| owner.name);
                (pipeline.name, run.unwrap_or_default())
            });
            let what = match (name.as_str(), run.as_str()) {
                ("", _) => "a pipeline".to_owned(),
                (name, "") => name.to_owned(),
                (name, run) => format!("{name} {run}"),
            };
            // Azure DevOps names no environment here; its instructions say
            // what is being approved.
            let asks = one.instructions.unwrap_or_default();
            let asks = asks.lines().next().unwrap_or_default();
            Deployment {
                kind: Kind::AzureDevOps,
                repository: project.to_owned(),
                what: printable(what.as_bytes()),
                environment: printable(asks.as_bytes()),
                from: String::new(),
                by: String::new(),
                since: seconds(&one.created_on),
                handle: Handle::Azure { approval: one.id },
                account: 0,
                label: String::new(),
            }
        })
        .collect())
}

pub(super) fn decide(
    api: &dyn Api,
    deployment: &Deployment,
    approve: bool,
) -> Result<(), Error> {
    let Handle::Azure { approval } = &deployment.handle else {
        return Err(Error::Unreadable("the deployment"));
    };
    if !is_guid(approval) {
        return Err(Error::Unreadable("the deployment"));
    }
    let status = if approve { "approved" } else { "rejected" };
    let body = serde_json::json!([{"approvalId": approval, "status": status}]);
    let body = body.to_string();
    let path = path(&deployment.repository)?;
    api.send(Verb::Patch, &path, &[], Some(body.as_bytes()))
        .map(|_| ())
}
