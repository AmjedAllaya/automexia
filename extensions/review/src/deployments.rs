//! Deployments that wait for the person's approval, and the decision.
//!
//! No service lists them across repositories, so the ones looked at are the
//! repository of the folder the screen was started in, those in the list of
//! pull requests, and those a service says it asked the person about.

use std::path::Path;
use std::thread;

use automexia_git_screen::git::Git;

use crate::forge::{Error, Kind, Source};
use crate::trial;

/// Most repositories of one account looked at.
pub const MAX_REPOSITORIES: usize = 10;
/// Most waiting deployments asked for in each.
pub const MAX_WAITING: usize = 10;

/// What a service needs to take a decision about one deployment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Handle {
    GitHub { run: u64, environment: u64 },
    GitLab { deployment: u64 },
    Azure { approval: String },
}

/// One deployment that waits.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Deployment {
    pub kind: Kind,
    /// Such as `owner/name`, or an Azure DevOps project.
    pub repository: String,
    /// What would be deployed: the run's title or the pipeline's name.
    pub what: String,
    pub environment: String,
    /// The branch or tag, when the service says.
    pub from: String,
    /// Who started it, when the service says.
    pub by: String,
    /// Seconds since 1970 of its start.
    pub since: u64,
    pub handle: Handle,
    /// Which of the accounts it was found with, and that account's name.
    pub account: usize,
    pub label: String,
}

impl Deployment {
    /// What the list and the question call it.
    pub fn name(&self) -> String {
        match (self.kind, self.environment.as_str()) {
            (_, "") => self.what.clone(),
            // Azure DevOps gives instructions in place of an environment.
            (Kind::AzureDevOps, asks) => format!("{}: {asks}", self.what),
            (_, environment) => format!("{} to {environment}", self.what),
        }
    }
}

/// What all the accounts have waiting, the longest waiting first.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Waiting {
    pub deployments: Vec<Deployment>,
    /// How many repositories or projects were looked at.
    pub looked: usize,
    /// What could not be asked, and why.
    pub problems: Vec<String>,
}

/// The repositories of one account to look at, `first` ones first.
fn chosen(source: &Source, first: Vec<String>, listed: Vec<String>) -> Vec<String> {
    let asked = source.forge.asked_to_deploy().unwrap_or_default();
    let mut all: Vec<String> = Vec::new();
    let listed = listed.into_iter().map(|name| source.forge.scope_of(&name));
    for one in first.into_iter().chain(asked).chain(listed) {
        let known = all.iter().any(|have| have.eq_ignore_ascii_case(&one));
        if !known && all.len() < MAX_REPOSITORIES {
            all.push(one);
        }
    }
    all
}

/// The repository, or Azure DevOps project, that a remote of the clone at
/// `here` is on `source`'s service.
fn of_this_folder(source: &Source, here: Option<&Path>) -> Vec<String> {
    let Some(git) = here.and_then(|here| Git::open(here).ok()) else {
        return Vec::new();
    };
    trial::remote_addresses(&git)
        .unwrap_or_default()
        .iter()
        .filter_map(|address| trial::on_host(address, source.forge.kind(), &source.host))
        .collect()
}

/// Ask every account at once about the repositories in `listed`, as pairs of
/// an account and a repository, and the one of the folder at `here`.
pub fn load(
    sources: &[Source],
    listed: &[(usize, String)],
    here: Option<&Path>,
) -> Result<Waiting, Error> {
    let answers = thread::scope(|scope| {
        let asked: Vec<_> = sources
            .iter()
            .enumerate()
            .map(|(account, source)| {
                scope.spawn(move || {
                    let mine = listed.iter().filter(|(of, _)| *of == account);
                    let listed = mine.map(|(_, name)| name.clone()).collect();
                    let first = of_this_folder(source, here);
                    let repositories = chosen(source, first, listed);
                    let found: Vec<_> = thread::scope(|scope| {
                        let asked: Vec<_> = repositories
                            .iter()
                            .map(|one| scope.spawn(|| source.forge.deployments(one)))
                            .collect();
                        asked.into_iter().map(|question| question.join()).collect()
                    });
                    let found = found.into_iter().map(|answer| {
                        answer.unwrap_or(Err(Error::Unreadable("the deployments")))
                    });
                    repositories.iter().cloned().zip(found).collect::<Vec<_>>()
                })
            })
            .collect();
        asked
            .into_iter()
            .map(|question| question.join().unwrap_or_default())
            .collect::<Vec<_>>()
    });
    collected(sources, answers)
}

type Answered = Vec<(String, Result<Vec<Deployment>, Error>)>;

/// One list of the answers. Only when nothing at all could be asked is it an
/// error.
fn collected(sources: &[Source], answers: Vec<Answered>) -> Result<Waiting, Error> {
    if sources.is_empty() {
        return Err(Error::Refused("Not signed in to any service.".to_owned()));
    }
    let mut all = Waiting::default();
    let mut first = None;
    let mut answered = false;
    for (account, (source, asked)) in sources.iter().zip(answers).enumerate() {
        all.looked += asked.len();
        for (repository, answer) in asked {
            match answer {
                Ok(found) => {
                    answered = true;
                    all.deployments
                        .extend(found.into_iter().map(|one| Deployment {
                            account,
                            label: source.label.clone(),
                            ..one
                        }));
                }
                Err(error) => {
                    all.problems.push(format!("{repository}: {error}"));
                    first.get_or_insert(error);
                }
            }
        }
    }
    match first {
        Some(error) if !answered => Err(error),
        _ => {
            all.deployments.sort_by_key(|one| one.since);
            Ok(all)
        }
    }
}
