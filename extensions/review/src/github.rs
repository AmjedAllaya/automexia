//! GitHub pull requests: the service behind each account of the GitHub CLI.

use std::thread;

use serde::Deserialize;

use crate::commits::{self, Commit};
use crate::deployments::Deployment;
use crate::fix::Change;
use crate::forge::{Error, Forge, Found, Kind};
use crate::gh::Host;
use crate::inbox::{
    self, is_repository, login, seconds, Group, Item, Person, State, PER_GROUP,
};
use crate::issues::{Discussion, Issue};
use crate::merge::{self, Gate, Merged, Method};
use crate::pull::{self, ChangedFile, PullRequest};
use crate::submit::{self, Review};
use crate::{checks, github_deployments, github_issues, threads};

/// What the inbox asks of each account.
const GROUPS: [(Group, &str); 3] = [
    (
        Group::ReviewRequested,
        "is:pr is:open archived:false review-requested:@me",
    ),
    (Group::Yours, "is:pr is:open archived:false author:@me"),
    (
        Group::Involved,
        "is:pr is:open archived:false involves:@me -author:@me -review-requested:@me",
    ),
];

#[derive(Deserialize)]
struct SearchAnswer {
    total_count: u64,
    items: Vec<SearchItem>,
}

#[derive(Deserialize)]
struct SearchItem {
    number: u64,
    title: String,
    user: Option<Person>,
    repository_url: String,
    updated_at: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    state: String,
    pull_request: Option<Merge>,
}

#[derive(Deserialize)]
struct Merge {
    merged_at: Option<String>,
}

/// One question: the pull requests, and whether there are more than were
/// answered.
fn ask(host: &dyn Host, query: &str) -> Result<(Vec<SearchItem>, bool), Error> {
    let answer = host.get("search/issues", &[("q", query), ("per_page", PER_GROUP)])?;
    let found: SearchAnswer = serde_json::from_slice(&answer)
        .map_err(|_| Error::Unreadable("your pull requests"))?;
    let more = found.total_count > found.items.len() as u64;
    Ok((found.items, more))
}

fn item(found: SearchItem, group: Group) -> Option<Item> {
    let repository = found.repository_url.split_once("/repos/")?.1.to_owned();
    let merged = found
        .pull_request
        .is_some_and(|merge| merge.merged_at.is_some());
    is_repository(&repository).then(|| Item {
        group,
        kind: Kind::GitHub,
        repository,
        number: found.number,
        title: automexia_git_screen::text::printable(found.title.as_bytes()),
        author: login(found.user),
        draft: found.draft,
        state: match (merged, found.state.as_str()) {
            (true, _) => State::Merged,
            (false, "closed") => State::Closed,
            _ => State::Open,
        },
        updated: seconds(&found.updated_at),
        account: 0,
        label: String::new(),
    })
}

/// Ask every query, all at once.
fn ask_all(host: &dyn Host, queries: &[(Group, &str)]) -> Result<Found, Error> {
    let answers = thread::scope(|scope| {
        let asked: Vec<_> = queries
            .iter()
            .map(|&(group, query)| (group, scope.spawn(move || ask(host, query))))
            .collect();
        asked
            .into_iter()
            .map(|(group, question)| {
                let answer = question
                    .join()
                    .unwrap_or(Err(Error::Unreadable("your pull requests")));
                (group, answer)
            })
            .collect::<Vec<_>>()
    });
    inbox::gather(answers.into_iter().map(|(group, answer)| {
        answer.map(|(found, more)| {
            let items = found.into_iter().filter_map(|found| item(found, group));
            (items.collect(), more)
        })
    }))
}

/// One account's view of GitHub.
pub struct GitHub(pub Box<dyn Host>);

impl Forge for GitHub {
    fn kind(&self) -> Kind {
        Kind::GitHub
    }

    fn inbox(&self) -> Result<Found, Error> {
        ask_all(self.0.as_ref(), &GROUPS)
    }

    /// Pull requests matching `typed`, in GitHub's search words. Unless it
    /// says where to look, only those that involve the person.
    fn search(&self, typed: &str) -> Result<Found, Error> {
        let scope = if inbox::is_scoped(typed) {
            ""
        } else {
            "involves:@me "
        };
        let query = format!("is:pr {scope}{typed}");
        ask_all(self.0.as_ref(), &[(Group::Found, &query)])
    }

    fn load(&self, repository: &str, number: u64) -> Result<PullRequest, Error> {
        pull::load(self.0.as_ref(), repository, number)
    }

    fn review(
        &self,
        repository: &str,
        number: u64,
        review: &Review,
    ) -> Result<Option<String>, Error> {
        submit::send(self.0.as_ref(), repository, number, review).map(|()| None)
    }

    fn reply(&self, pull: &PullRequest, started: u64, body: &str) -> Result<(), Error> {
        threads::reply(
            self.0.as_ref(),
            &pull.repository,
            pull.number,
            started,
            body,
        )
    }

    fn set_resolved(
        &self,
        _pull: &PullRequest,
        thread: &str,
        resolved: bool,
    ) -> Result<(), Error> {
        threads::set_resolved(self.0.as_ref(), thread, resolved)
    }

    fn apply(
        &self,
        pull: &PullRequest,
        path: &str,
        change: &Change,
    ) -> Result<(), Error> {
        threads::apply(self.0.as_ref(), pull, path, change)
    }

    fn create(
        &self,
        pull: &PullRequest,
        path: &str,
        content: &str,
        message: &str,
    ) -> Result<(), Error> {
        threads::create(self.0.as_ref(), pull, path, content, message)
    }

    fn commits(&self, pull: &PullRequest) -> Result<Vec<Commit>, Error> {
        commits::list(self.0.as_ref(), pull)
    }

    fn commit_files(
        &self,
        pull: &PullRequest,
        sha: &str,
    ) -> Result<Vec<ChangedFile>, Error> {
        commits::files(self.0.as_ref(), pull, sha)
    }

    fn gate(&self, pull: &PullRequest) -> Result<Gate, Error> {
        merge::gate(self.0.as_ref(), pull)
    }

    fn merge(
        &self,
        pull: &PullRequest,
        method: Method,
        delete_branch: bool,
    ) -> Result<Merged, Error> {
        merge::merge(self.0.as_ref(), pull, method, delete_branch)
    }

    fn merge_when_ready(&self, pull: &PullRequest, method: Method) -> Result<(), Error> {
        self.0.merge_when_ready(
            &pull.repository,
            pull.number,
            method.flag(),
            &pull.commit,
        )
    }

    fn log(&self, pull: &PullRequest, job: u64) -> Result<Vec<String>, Error> {
        checks::log(self.0.as_ref(), &pull.repository, job)
    }

    fn rerun(&self, pull: &PullRequest, runs: &[u64]) -> Result<(), Error> {
        checks::rerun(self.0.as_ref(), &pull.repository, runs)
    }

    fn browse(&self, repository: &str, number: u64) -> Result<(), Error> {
        self.0.browse(repository, number)
    }

    fn asked_to_deploy(&self) -> Result<Vec<String>, Error> {
        github_deployments::asked(self.0.as_ref())
    }

    fn deployments(&self, repository: &str) -> Result<Vec<Deployment>, Error> {
        github_deployments::waiting(self.0.as_ref(), repository)
    }

    fn decide_deployment(
        &self,
        deployment: &Deployment,
        approve: bool,
    ) -> Result<(), Error> {
        github_deployments::decide(self.0.as_ref(), deployment, approve)
    }

    fn assigned(&self) -> Result<(Vec<Issue>, bool), Error> {
        github_issues::assigned(self.0.as_ref())
    }

    fn discussion(&self, issue: &Issue) -> Result<Discussion, Error> {
        github_issues::discussion(self.0.as_ref(), issue)
    }

    fn browse_issue(&self, issue: &Issue) -> Result<(), Error> {
        if !inbox::is_repository(&issue.repository) {
            return Err(Error::Unreadable("the issue"));
        }
        self.0.browse_issue(&issue.repository, issue.number)
    }
}
