//! GitLab merge requests, through GitLab's REST API as the GitLab CLI reaches
//! it.
//!
//! A merge request is read into the same shape as a GitHub pull request, so
//! that one screen serves both. Where the two differ:
//!
//! * A review is written as GitLab's unsent comments and published together.
//! * Approving is its own step, of the commit that was read.
//! * Checks are the jobs of the newest pipeline.

mod ci;
pub mod cli;
mod deployments;
mod inbox;
mod issues;
mod load;
mod merge;
mod write;

#[cfg(test)]
pub(crate) mod fixtures;
#[cfg(test)]
mod tests;

use automexia_git_screen::text::printable;
use serde::de::DeserializeOwned;
use serde::Deserialize;

use crate::commits::Commit;
use crate::deployments::Deployment;
use crate::fix::Change;
use crate::forge::{Error, Forge, Found, Kind, Verb};
use crate::inbox::is_project;
use crate::issues::{Discussion, Issue};
use crate::merge::{Gate, Merged, Method};
use crate::pull::{ChangedFile, PullRequest};
use crate::submit::Review;

/// Most of each list asked for, which is one page.
const PAGE: &str = "100";

/// Where the screen's questions go, so that tests can answer them.
pub trait Api: Send + Sync {
    /// The answer at `path` under the API, with `fields` as query parameters.
    fn get(&self, path: &str, fields: &[(&str, &str)]) -> Result<Vec<u8>, Error>;
    /// Change something on GitLab at `path`, with `body` as JSON when there
    /// is one.
    fn send(&self, verb: Verb, path: &str, body: Option<&[u8]>)
        -> Result<Vec<u8>, Error>;
    /// Show a merge request in the web browser.
    fn browse(&self, repository: &str, number: u64) -> Result<(), Error>;
    /// Show an issue in the web browser.
    fn browse_issue(&self, repository: &str, number: u64) -> Result<(), Error>;
}

/// An account in one of GitLab's answers.
#[derive(Deserialize)]
struct User {
    username: String,
}

/// The name of an account, or what GitLab shows for a removed one.
fn name(user: Option<User>) -> String {
    user.map_or_else(
        || "ghost".to_owned(),
        |user| printable(user.username.as_bytes()),
    )
}

/// `group/project` as one part of a request path.
fn project(repository: &str) -> Result<String, Error> {
    if !is_project(repository) {
        return Err(Error::Unreadable("the project"));
    }
    Ok(repository.replace('/', "%2F"))
}

/// The request path of a merge request.
fn merge_request_path(repository: &str, number: u64) -> Result<String, Error> {
    Ok(format!(
        "projects/{}/merge_requests/{number}",
        project(repository)?
    ))
}

fn read<T: DeserializeOwned>(
    api: &dyn Api,
    path: &str,
    fields: &[(&str, &str)],
    what: &'static str,
) -> Result<T, Error> {
    let answer = api.get(path, fields)?;
    serde_json::from_slice(&answer).map_err(|_| Error::Unreadable(what))
}

/// One account's view of a GitLab.
pub struct GitLab {
    pub api: Box<dyn Api>,
    /// Whose merge requests are listed.
    pub user: String,
}

impl Forge for GitLab {
    fn kind(&self) -> Kind {
        Kind::GitLab
    }

    fn inbox(&self) -> Result<Found, Error> {
        inbox::inbox(self.api.as_ref(), &self.user)
    }

    fn search(&self, typed: &str) -> Result<Found, Error> {
        inbox::search(self.api.as_ref(), &self.user, typed)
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
        write::review(self.api.as_ref(), &self.user, repository, number, review)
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

    fn apply(
        &self,
        pull: &PullRequest,
        path: &str,
        change: &Change,
    ) -> Result<(), Error> {
        write::apply(self.api.as_ref(), pull, path, change)
    }

    fn create(
        &self,
        pull: &PullRequest,
        path: &str,
        content: &str,
        message: &str,
    ) -> Result<(), Error> {
        write::create(self.api.as_ref(), pull, path, content, message)
    }

    fn commits(&self, pull: &PullRequest) -> Result<Vec<Commit>, Error> {
        load::commits(self.api.as_ref(), pull)
    }

    fn commit_files(
        &self,
        pull: &PullRequest,
        sha: &str,
    ) -> Result<Vec<ChangedFile>, Error> {
        load::commit_files(self.api.as_ref(), pull, sha)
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
        merge::merge_when_ready(self.api.as_ref(), pull, method)
    }

    fn log(&self, pull: &PullRequest, job: u64) -> Result<Vec<String>, Error> {
        ci::log(self.api.as_ref(), pull, job)
    }

    fn rerun(&self, pull: &PullRequest, runs: &[u64]) -> Result<(), Error> {
        ci::rerun(self.api.as_ref(), pull, runs)
    }

    fn browse(&self, repository: &str, number: u64) -> Result<(), Error> {
        self.api.browse(repository, number)
    }

    fn deployments(&self, repository: &str) -> Result<Vec<Deployment>, Error> {
        deployments::waiting(self.api.as_ref(), repository)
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
        self.api.browse_issue(&issue.repository, issue.number)
    }
}
