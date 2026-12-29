//! What the screen asks of the place pull requests are on, whichever it is.

use std::fmt;
use std::io;

use crate::commits::Commit;
use crate::deployments::Deployment;
use crate::fix::Change;
use crate::inbox::Item;
use crate::issues::{Discussion, Issue};
use crate::merge::{Gate, Merged, Method};
use crate::pull::{ChangedFile, PullRequest};
use crate::submit::Review;

/// The service a pull request is on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    #[default]
    GitHub,
    GitLab,
    AzureDevOps,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Self::GitHub => "GitHub",
            Self::GitLab => "GitLab",
            Self::AzureDevOps => "Azure DevOps",
        }
    }

    /// What the service writes between a repository and a number.
    pub fn mark(self) -> char {
        match self {
            Self::GitHub => '#',
            Self::GitLab | Self::AzureDevOps => '!',
        }
    }

    /// `owner/name#12`, `group/project!12` for a merge request, or
    /// `project/repository!12` on Azure DevOps.
    pub fn reference(self, repository: &str, number: u64) -> String {
        format!("{repository}{}{number}", self.mark())
    }
}

/// Why a service could not be asked.
#[derive(Debug)]
pub enum Error {
    /// The service's program is not on `PATH`.
    Missing(Kind),
    SignedOut(Kind),
    /// The service or its program refused; the text says which and why.
    Refused(String),
    TooLarge,
    TooSlow,
    /// An answer that is not what was asked for.
    Unreadable(&'static str),
    /// Commits arrived after what was read, so nothing was sent.
    Moved,
    /// Commits arrived after what was read, so it is not offered for merging.
    Changed,
    /// Something was sent and no answer came.
    Unconfirmed,
    Io(io::Error),
}

impl fmt::Display for Error {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Missing(Kind::AzureDevOps) => formatter.write_str(
                "The Azure CLI was not found on PATH. Install it from \
                 https://aka.ms/installazurecli, run `az login`, then try again.",
            ),
            Self::SignedOut(Kind::AzureDevOps) => formatter.write_str(
                "The Azure CLI is not signed in. Run `az login`, then try again.",
            ),
            Self::Missing(Kind::GitHub) => formatter.write_str(
                "The GitHub CLI was not found on PATH. Install it from \
                 https://cli.github.com, run `gh auth login`, then try again.",
            ),
            Self::Missing(Kind::GitLab) => formatter.write_str(
                "The GitLab CLI was not found on PATH. Install it from \
                 https://gitlab.com/gitlab-org/cli, run `glab auth login`, then \
                 try again.",
            ),
            Self::SignedOut(Kind::GitHub) => formatter.write_str(
                "The GitHub CLI is not signed in. Run `gh auth login`, then try again.",
            ),
            Self::SignedOut(Kind::GitLab) => formatter.write_str(
                "The GitLab CLI is not signed in. Run `glab auth login`, then try \
                 again.",
            ),
            Self::Refused(message) => formatter.write_str(message),
            Self::TooLarge => formatter.write_str("The answer is too large to show."),
            Self::TooSlow => formatter.write_str("No answer within 30 seconds."),
            Self::Unreadable(what) => {
                write!(formatter, "The answer about {what} could not be read.")
            }
            // These fit one line of a narrow screen.
            Self::Unconfirmed => formatter.write_str(
                "No answer, so it may be sent. Check the web (o) before resending.",
            ),
            Self::Changed => formatter
                .write_str("New commits arrived since you read it. R reads them first."),
            Self::Moved => formatter.write_str(
                "Not sent: new commits arrived. R reads them; your words are kept.",
            ),
            Self::Io(error) => write!(formatter, "{error}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<io::Error> for Error {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

/// How something is changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verb {
    Post,
    Put,
    Patch,
    Delete,
}

impl Verb {
    pub fn name(self) -> &'static str {
        match self {
            Self::Post => "POST",
            Self::Put => "PUT",
            Self::Patch => "PATCH",
            Self::Delete => "DELETE",
        }
    }
}

/// Pull requests one account found.
#[derive(Debug, Default)]
pub struct Found {
    /// Without their account, which the asker fills in.
    pub items: Vec<Item>,
    /// There were more than are listed.
    pub more: bool,
    /// One of the questions failed, though another was answered.
    pub failed: Option<Error>,
}

/// One signed-in account on one service.
pub trait Forge: Send + Sync {
    fn kind(&self) -> Kind;

    /// Pull requests waiting for this account, its own and those it takes
    /// part in.
    fn inbox(&self) -> Result<Found, Error>;

    fn search(&self, typed: &str) -> Result<Found, Error>;

    /// Everything about one pull request.
    fn load(&self, repository: &str, number: u64) -> Result<PullRequest, Error>;

    /// Send `review`, unless commits have arrived since the one that was
    /// read. The text says what did not go as asked.
    fn review(
        &self,
        repository: &str,
        number: u64,
        review: &Review,
    ) -> Result<Option<String>, Error>;

    /// Answer the conversation that comment `started` began.
    fn reply(&self, pull: &PullRequest, started: u64, body: &str) -> Result<(), Error>;

    /// Resolve the conversation the service calls `thread`, or open it again.
    fn set_resolved(
        &self,
        pull: &PullRequest,
        thread: &str,
        resolved: bool,
    ) -> Result<(), Error>;

    /// Commit a suggested change to the file at `path` on the pull request's
    /// branch, unless commits have arrived since the one that was read.
    fn apply(
        &self,
        pull: &PullRequest,
        path: &str,
        change: &Change,
    ) -> Result<(), Error> {
        let _ = (pull, path, change);
        let why = format!("{} has no suggested changes.", self.kind().name());
        Err(Error::Refused(why))
    }

    /// Commit a new file at `path` to the pull request's branch, unless
    /// commits have arrived since the one that was read.
    fn create(
        &self,
        pull: &PullRequest,
        path: &str,
        content: &str,
        message: &str,
    ) -> Result<(), Error> {
        let _ = (pull, path, content, message);
        let why = format!("{} cannot commit from here.", self.kind().name());
        Err(Error::Refused(why))
    }

    /// The commits of `pull`, oldest first, as many as one page holds.
    fn commits(&self, pull: &PullRequest) -> Result<Vec<Commit>, Error> {
        let _ = pull;
        let why = format!("{} commits are read on the web (o).", self.kind().name());
        Err(Error::Refused(why))
    }

    /// What commit `sha` of `pull` changed.
    fn commit_files(
        &self,
        pull: &PullRequest,
        sha: &str,
    ) -> Result<Vec<ChangedFile>, Error> {
        let _ = (pull, sha);
        Err(Error::Unreadable("the commit"))
    }

    /// How `pull` can be merged and what stands in the way.
    fn gate(&self, pull: &PullRequest) -> Result<Gate, Error>;

    fn merge(
        &self,
        pull: &PullRequest,
        method: Method,
        delete_branch: bool,
    ) -> Result<Merged, Error>;

    /// Have the service merge it once its checks and rules allow.
    fn merge_when_ready(&self, pull: &PullRequest, method: Method) -> Result<(), Error>;

    /// The part of a job's log worth reading.
    fn log(&self, pull: &PullRequest, job: u64) -> Result<Vec<String>, Error>;

    /// Run the failed jobs of these runs again.
    fn rerun(&self, pull: &PullRequest, runs: &[u64]) -> Result<(), Error>;

    /// Show a pull request in the web browser.
    fn browse(&self, repository: &str, number: u64) -> Result<(), Error>;

    /// Open issues assigned to this account, without their account, and
    /// whether there were more than are listed.
    fn assigned(&self) -> Result<(Vec<Issue>, bool), Error> {
        let why = format!("{} issues are read on the web.", self.kind().name());
        Err(Error::Refused(why))
    }

    /// What has been written about one of them.
    fn discussion(&self, issue: &Issue) -> Result<Discussion, Error> {
        let _ = issue;
        Err(Error::Unreadable("the issue"))
    }

    /// The repositories the service has asked the person to approve a
    /// deployment in, when it says.
    fn asked_to_deploy(&self) -> Result<Vec<String>, Error> {
        Ok(Vec::new())
    }

    /// What `deployments` is asked about for a pull request's repository.
    fn scope_of(&self, repository: &str) -> String {
        repository.to_owned()
    }

    /// Deployments of one repository that wait for this person's approval,
    /// without their account.
    fn deployments(&self, repository: &str) -> Result<Vec<Deployment>, Error> {
        let _ = repository;
        Err(Error::Unreadable("the deployments"))
    }

    /// Approve or reject one that waits.
    fn decide_deployment(
        &self,
        deployment: &Deployment,
        approve: bool,
    ) -> Result<(), Error> {
        let _ = (deployment, approve);
        Err(Error::Unreadable("the deployment"))
    }

    /// Show an issue in the web browser.
    fn browse_issue(&self, issue: &Issue) -> Result<(), Error> {
        let _ = issue;
        Err(Error::Unreadable("the issue"))
    }
}

/// An account to ask.
pub struct Source {
    /// What tells this account from the others, empty when nothing has to.
    pub label: String,
    /// The server it is on, such as `github.com`.
    pub host: String,
    pub forge: Box<dyn Forge>,
}
