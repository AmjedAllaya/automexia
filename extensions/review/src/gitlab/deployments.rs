//! GitLab deployments that are blocked until someone approves them.

use automexia_git_screen::text::printable;
use serde::Deserialize;

use super::{name, project, read, Api, User};
use crate::deployments::{Deployment, Handle, MAX_WAITING};
use crate::forge::{Error, Kind, Verb};
use crate::inbox::seconds;

#[derive(Deserialize)]
struct Blocked {
    id: u64,
    #[serde(default)]
    r#ref: String,
    created_at: String,
    environment: Environment,
    user: Option<User>,
    deployable: Option<Job>,
}

#[derive(Deserialize)]
struct Environment {
    name: String,
}

#[derive(Deserialize)]
struct Job {
    name: String,
}

pub(super) fn waiting(api: &dyn Api, repository: &str) -> Result<Vec<Deployment>, Error> {
    let limit = MAX_WAITING.to_string();
    let fields = [
        ("status", "blocked"),
        ("order_by", "id"),
        ("sort", "desc"),
        ("per_page", limit.as_str()),
    ];
    let path = format!("projects/{}/deployments", project(repository)?);
    let blocked: Vec<Blocked> = read(api, &path, &fields, "the deployments")?;
    Ok(blocked
        .into_iter()
        .take(MAX_WAITING)
        .map(|one| {
            let job = one.deployable.map_or_else(String::new, |job| job.name);
            let what = if job.is_empty() { "a deployment" } else { &job };
            Deployment {
                kind: Kind::GitLab,
                repository: repository.to_owned(),
                what: printable(what.as_bytes()),
                environment: printable(one.environment.name.as_bytes()),
                from: printable(one.r#ref.as_bytes()),
                by: name(one.user),
                since: seconds(&one.created_at),
                handle: Handle::GitLab { deployment: one.id },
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
    let Handle::GitLab { deployment: id } = deployment.handle else {
        return Err(Error::Unreadable("the deployment"));
    };
    let path = format!(
        "projects/{}/deployments/{id}/approval",
        project(&deployment.repository)?
    );
    let status = if approve { "approved" } else { "rejected" };
    let body = serde_json::json!({ "status": status }).to_string();
    api.send(Verb::Post, &path, Some(body.as_bytes()))
        .map(|_| ())
}
