//! GitHub Actions runs that wait for the person to approve an environment.

use automexia_git_screen::text::printable;
use serde::Deserialize;

use crate::deployments::{Deployment, Handle, MAX_WAITING};
use crate::forge::{Error, Kind, Verb};
use crate::gh::Host;
use crate::inbox::{is_repository, login, seconds, Person};

#[derive(Deserialize)]
struct Runs {
    workflow_runs: Vec<Run>,
}

#[derive(Deserialize)]
struct Run {
    id: u64,
    #[serde(default)]
    display_title: String,
    #[serde(default)]
    name: Option<String>,
    head_branch: Option<String>,
    actor: Option<Person>,
    created_at: String,
}

#[derive(Deserialize)]
struct Pending {
    environment: Environment,
    #[serde(default)]
    current_user_can_approve: bool,
}

#[derive(Deserialize)]
struct Environment {
    id: u64,
    name: String,
}

fn checked(repository: &str) -> Result<(), Error> {
    is_repository(repository)
        .then_some(())
        .ok_or(Error::Unreadable("the repository"))
}

pub(crate) fn waiting(
    host: &dyn Host,
    repository: &str,
) -> Result<Vec<Deployment>, Error> {
    checked(repository)?;
    let unreadable = || Error::Unreadable("the deployments");
    let limit = MAX_WAITING.to_string();
    let fields = [("status", "waiting"), ("per_page", limit.as_str())];
    let runs = host.get(&format!("repos/{repository}/actions/runs"), &fields)?;
    let runs: Runs = serde_json::from_slice(&runs).map_err(|_| unreadable())?;
    let mut found = Vec::new();
    for run in runs.workflow_runs.into_iter().take(MAX_WAITING) {
        let path = format!(
            "repos/{repository}/actions/runs/{}/pending_deployments",
            run.id
        );
        let pending = host.get(&path, &[])?;
        let pending: Vec<Pending> =
            serde_json::from_slice(&pending).map_err(|_| unreadable())?;
        let workflow = run.name.unwrap_or_default();
        let what = match run.display_title.as_str() {
            "" => workflow,
            title if workflow.is_empty() || workflow == title => title.to_owned(),
            title => format!("{workflow}: {title}"),
        };
        let by = login(run.actor);
        let from = run.head_branch.unwrap_or_default();
        let mine = pending
            .into_iter()
            .filter(|one| one.current_user_can_approve);
        found.extend(mine.map(|one| Deployment {
            kind: Kind::GitHub,
            repository: repository.to_owned(),
            what: printable(what.as_bytes()),
            environment: printable(one.environment.name.as_bytes()),
            from: printable(from.as_bytes()),
            by: by.clone(),
            since: seconds(&run.created_at),
            handle: Handle::GitHub {
                run: run.id,
                environment: one.environment.id,
            },
            account: 0,
            label: String::new(),
        }));
    }
    Ok(found)
}

#[derive(Deserialize)]
struct Notification {
    reason: String,
    repository: Named,
}

#[derive(Deserialize)]
struct Named {
    full_name: String,
}

/// The repositories GitHub has asked the person to approve a deployment in,
/// from their unread notifications.
pub(crate) fn asked(host: &dyn Host) -> Result<Vec<String>, Error> {
    let answer = host.get("notifications", &[("per_page", "50")])?;
    let listed: Vec<Notification> = serde_json::from_slice(&answer)
        .map_err(|_| Error::Unreadable("your notifications"))?;
    Ok(listed
        .into_iter()
        .filter(|one| one.reason == "approval_requested")
        .map(|one| one.repository.full_name)
        .filter(|name| is_repository(name))
        .collect())
}

pub(crate) fn decide(
    host: &dyn Host,
    deployment: &Deployment,
    approve: bool,
) -> Result<(), Error> {
    checked(&deployment.repository)?;
    let Handle::GitHub { run, environment } = deployment.handle else {
        return Err(Error::Unreadable("the deployment"));
    };
    let state = if approve { "approved" } else { "rejected" };
    let body = serde_json::json!({
        "environment_ids": [environment],
        "state": state,
        "comment": "",
    });
    let path = format!(
        "repos/{}/actions/runs/{run}/pending_deployments",
        deployment.repository
    );
    let body = body.to_string();
    host.send(Verb::Post, &path, Some(body.as_bytes()))
        .map(|_| ())
}
