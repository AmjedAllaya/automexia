//! Azure DevOps pull requests, through its REST API as the Azure CLI reaches
//! it.
//!
//! A pull request is read into the same shape as a GitHub one, so that one
//! screen serves both. Where Azure DevOps differs:
//!
//! * A repository is named `project/repository`, inside an organization.
//! * It gives no diff, so the two versions of each changed file are fetched
//!   and compared here.
//! * A review is a thread for each comment, and then a vote.
//! * Checks are the build policies and the statuses others posted.

mod ci;
pub mod cli;
mod deployments;
mod diff;
mod inbox;
mod issues;
mod load;
mod merge;
mod write;

#[cfg(test)]
pub(crate) mod fixtures;
#[cfg(test)]
mod tests;

use std::io;
use std::sync::OnceLock;

use automexia_git_screen::text::printable;
use serde::de::DeserializeOwned;
use serde::Deserialize;

use crate::deployments::Deployment;
use crate::forge::{Error, Forge, Found, Kind, Verb};
use crate::inbox::{is_azure_name, is_azure_repository};
use crate::issues::{Discussion, Issue};
use crate::merge::{Gate, Merged, Method};
use crate::pull::PullRequest;
use crate::submit::Review;

/// The version of the API asked for, unless a request names another.
const API_VERSION: &str = "7.1";

/// Where the screen's questions go, so that tests can answer them. Paths are
/// under the organization, and `query` is added to them.
pub trait Api: Send + Sync {
    fn get(&self, path: &str, query: &[(&str, &str)]) -> Result<Vec<u8>, Error>;
    /// Change something at `path`, with `body` as JSON when there is one.
    fn send(
        &self,
        verb: Verb,
        path: &str,
        query: &[(&str, &str)],
        body: Option<&[u8]>,
    ) -> Result<Vec<u8>, Error>;
}

/// An account in one of Azure DevOps' answers.
#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Identity {
    id: Option<String>,
    display_name: Option<String>,
}

/// The name of an account, or what is shown for one that is gone.
fn name(identity: Option<&Identity>) -> String {
    identity
        .and_then(|identity| identity.display_name.as_deref())
        .map_or_else(|| "ghost".to_owned(), |name| printable(name.as_bytes()))
}

/// One part of an address, with everything but plain characters encoded.
fn encode(part: &str) -> String {
    let mut encoded = String::with_capacity(part.len());
    for byte in part.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.~".contains(&byte) {
            encoded.push(char::from(byte));
        } else {
            encoded.push_str(&format!("%{byte:02X}"));
        }
    }
    encoded
}

/// The project and the repository of `project/repository`, each encoded.
fn names(repository: &str) -> Result<(String, String), Error> {
    repository
        .split_once('/')
        .filter(|_| is_azure_repository(repository))
        .map(|(project, name)| (encode(project), encode(name)))
        .ok_or(Error::Unreadable("the repository"))
}

fn repository_path(repository: &str) -> Result<String, Error> {
    let (project, name) = names(repository)?;
    Ok(format!("{project}/_apis/git/repositories/{name}"))
}

fn pull_path(repository: &str, number: u64) -> Result<String, Error> {
    Ok(format!(
        "{}/pullRequests/{number}",
        repository_path(repository)?
    ))
}

/// What an answer holds. A page in place of an answer is how Azure DevOps
/// turns away a sign-in it does not take.
fn parse<T: DeserializeOwned>(answer: &[u8], what: &'static str) -> Result<T, Error> {
    serde_json::from_slice(answer).map_err(|_| {
        if answer.trim_ascii_start().starts_with(b"<") {
            Error::SignedOut(Kind::AzureDevOps)
        } else {
            Error::Unreadable(what)
        }
    })
}

fn read<T: DeserializeOwned>(
    api: &dyn Api,
    path: &str,
    query: &[(&str, &str)],
    what: &'static str,
) -> Result<T, Error> {
    parse(&api.get(path, query)?, what)
}

#[derive(Deserialize)]
struct Listing<T> {
    value: Vec<T>,
}

fn list<T: DeserializeOwned>(
    api: &dyn Api,
    path: &str,
    query: &[(&str, &str)],
    what: &'static str,
) -> Result<Vec<T>, Error> {
    read::<Listing<T>>(api, path, query, what).map(|listing| listing.value)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Connection {
    authenticated_user: Identity,
}

/// One account's view of an organization.
pub struct AzureDevOps {
    api: Box<dyn Api>,
    organization: String,
    /// Opens an address in the web browser.
    open: fn(&str) -> io::Result<()>,
    /// Who the organization says is signed in, asked once.
    me: OnceLock<String>,
}

impl AzureDevOps {
    pub fn new(
        api: Box<dyn Api>,
        organization: String,
        open: fn(&str) -> io::Result<()>,
    ) -> Self {
        Self {
            api,
            organization,
            open,
            me: OnceLock::new(),
        }
    }

    fn me(&self) -> Result<&str, Error> {
        if let Some(me) = self.me.get() {
            return Ok(me);
        }
        let connection: Connection = read(
            self.api.as_ref(),
            "_apis/connectionData",
            &[("api-version", "7.1-preview")],
            "your account",
        )?;
        let id = connection
            .authenticated_user
            .id
            .filter(|id| is_id(id))
            .ok_or(Error::Unreadable("your account"))?;
        Ok(self.me.get_or_init(|| id))
    }

    fn view_on_the_web(&self, address: &str) -> Result<(), Error> {
        (self.open)(address).map_err(|_| {
            Error::Refused(format!("Azure DevOps: no browser opened. See {address}"))
        })
    }

    /// The address of a pull request on the web.
    fn address(&self, repository: &str, number: u64) -> Result<String, Error> {
        let (project, name) = names(repository)?;
        Ok(format!(
            "https://dev.azure.com/{}/{project}/_git/{name}/pullrequest/{number}",
            encode(&self.organization)
        ))
    }
}

/// Whether `id` is one of the service's identifiers, which are GUIDs.
fn is_id(id: &str) -> bool {
    !id.is_empty()
        && id
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit() || byte == b'-')
}

impl Forge for AzureDevOps {
    fn kind(&self) -> Kind {
        Kind::AzureDevOps
    }

    fn inbox(&self) -> Result<Found, Error> {
        inbox::inbox(self.api.as_ref(), self.me()?)
    }

    fn search(&self, typed: &str) -> Result<Found, Error> {
        inbox::search(self.api.as_ref(), self.me()?, typed)
    }

    fn load(&self, repository: &str, number: u64) -> Result<PullRequest, Error> {
        load::load(self.api.as_ref(), repository, number)
    }

    fn review(
        &self,
        repository: &str,
        number: u64,
        review: &Review,
    ) -> Result<Option<String>, Error> {
        write::review(self.api.as_ref(), self.me()?, repository, number, review)
    }

    fn reply(&self, pull: &PullRequest, started: u64, body: &str) -> Result<(), Error> {
        write::reply(self.api.as_ref(), pull, started, body)
    }

    fn set_resolved(
        &self,
        pull: &PullRequest,
        thread: &str,
        resolved: bool,
    ) -> Result<(), Error> {
        write::set_resolved(self.api.as_ref(), pull, thread, resolved)
    }

    fn gate(&self, pull: &PullRequest) -> Result<Gate, Error> {
        merge::gate(self.api.as_ref(), pull)
    }

    fn merge(
        &self,
        pull: &PullRequest,
        method: Method,
        delete_branch: bool,
    ) -> Result<Merged, Error> {
        merge::merge(self.api.as_ref(), pull, method, delete_branch)
    }

    fn merge_when_ready(&self, pull: &PullRequest, method: Method) -> Result<(), Error> {
        merge::merge_when_ready(self.api.as_ref(), self.me()?, pull, method)
    }

    fn log(&self, pull: &PullRequest, job: u64) -> Result<Vec<String>, Error> {
        ci::log(self.api.as_ref(), pull, job)
    }

    fn rerun(&self, pull: &PullRequest, runs: &[u64]) -> Result<(), Error> {
        ci::rerun(self.api.as_ref(), pull, runs)
    }

    fn browse(&self, repository: &str, number: u64) -> Result<(), Error> {
        self.view_on_the_web(&self.address(repository, number)?)
    }

    /// Approvals belong to a project, not to one of its repositories.
    fn scope_of(&self, repository: &str) -> String {
        let project = repository.split_once('/').map(|(project, _)| project);
        project.unwrap_or(repository).to_owned()
    }

    fn deployments(&self, project: &str) -> Result<Vec<Deployment>, Error> {
        deployments::waiting(self.api.as_ref(), project, self.me()?)
    }

    fn decide_deployment(
        &self,
        deployment: &Deployment,
        approve: bool,
    ) -> Result<(), Error> {
        deployments::decide(self.api.as_ref(), deployment, approve)
    }

    fn assigned(&self) -> Result<(Vec<Issue>, bool), Error> {
        issues::assigned(self.api.as_ref())
    }

    fn discussion(&self, issue: &Issue) -> Result<Discussion, Error> {
        issues::discussion(self.api.as_ref(), issue)
    }

    fn browse_issue(&self, issue: &Issue) -> Result<(), Error> {
        if !is_azure_name(&issue.repository) {
            return Err(Error::Unreadable("the work item"));
        }
        self.view_on_the_web(&format!(
            "https://dev.azure.com/{}/{}/_workitems/edit/{}",
            encode(&self.organization),
            encode(&issue.repository),
            issue.number
        ))
    }
}
