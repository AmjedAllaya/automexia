//! The pull requests of an organization that concern you, and the search for
//! others.

use std::collections::BTreeSet;
use std::thread;

use automexia_git_screen::text::printable;
use serde::Deserialize;

use super::{encode, list, name, repository_path, Api, Identity};
use crate::forge::{Error, Found, Kind};
use crate::inbox::{gather, is_azure_repository, seconds, Group, Item, State, PER_GROUP};

/// Most pull requests looked through for a search.
const SEARCHED: &str = "200";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Listed {
    pull_request_id: u64,
    #[serde(default)]
    title: String,
    #[serde(default)]
    is_draft: bool,
    #[serde(default)]
    status: String,
    creation_date: Option<String>,
    closed_date: Option<String>,
    created_by: Option<Identity>,
    repository: Repository,
    #[serde(default)]
    reviewers: Vec<Vote>,
}

#[derive(Deserialize)]
struct Repository {
    name: String,
    project: Project,
}

#[derive(Deserialize)]
struct Project {
    name: String,
}

#[derive(Deserialize)]
struct Vote {
    id: Option<String>,
    #[serde(default)]
    vote: i64,
}

fn state(status: &str) -> State {
    match status {
        "completed" => State::Merged,
        "abandoned" => State::Closed,
        _ => State::Open,
    }
}

/// The pull request as listed, or nothing when its names could not be used in
/// a request.
fn item(listed: Listed, group: Group) -> Option<Item> {
    let repository = format!(
        "{}/{}",
        listed.repository.project.name, listed.repository.name
    );
    is_azure_repository(&repository).then(|| Item {
        group,
        kind: Kind::AzureDevOps,
        repository,
        number: listed.pull_request_id,
        title: printable(listed.title.as_bytes()),
        author: name(listed.created_by.as_ref()),
        draft: listed.is_draft,
        state: state(&listed.status),
        updated: listed
            .closed_date
            .or(listed.creation_date)
            .as_deref()
            .map_or(0, seconds),
        account: 0,
        label: String::new(),
    })
}

/// Ask for one list, and say whether there was more than a group shows.
fn ask(
    api: &dyn Api,
    path: &str,
    criteria: &[(&str, &str)],
) -> Result<(Vec<Listed>, bool), Error> {
    // One more than is shown tells whether there are more.
    let most: usize = PER_GROUP.parse().unwrap_or(50);
    let one_more = (most + 1).to_string();
    let mut query = criteria.to_vec();
    query.push(("$top", &one_more));
    let mut listed: Vec<Listed> = list(api, path, &query, "your pull requests")?;
    let more = listed.len() > most;
    listed.truncate(most);
    Ok((listed, more))
}

const EVERYWHERE: &str = "_apis/git/pullrequests";

/// The pull requests that ask for `me`, and the ones `me` opened.
fn mine(
    api: &dyn Api,
    me: &str,
    status: &str,
) -> [Result<(Vec<Listed>, bool), Error>; 2] {
    let status = ("searchCriteria.status", status);
    thread::scope(|scope| {
        let asked = scope.spawn(|| {
            ask(
                api,
                EVERYWHERE,
                &[("searchCriteria.reviewerId", me), status],
            )
        });
        let opened = ask(api, EVERYWHERE, &[("searchCriteria.creatorId", me), status]);
        let asked = asked
            .join()
            .unwrap_or(Err(Error::Unreadable("your pull requests")));
        [asked, opened]
    })
}

fn by(listed: &Listed, me: &str) -> bool {
    listed
        .created_by
        .as_ref()
        .and_then(|author| author.id.as_deref())
        .is_some_and(|author| author.eq_ignore_ascii_case(me))
}

/// Whether `me` has yet to vote on it.
fn waits_for(listed: &Listed, me: &str) -> bool {
    listed.reviewers.iter().any(|one| {
        one.vote == 0
            && one
                .id
                .as_deref()
                .is_some_and(|id| id.eq_ignore_ascii_case(me))
    })
}

/// The three groups.
pub(super) fn inbox(api: &dyn Api, me: &str) -> Result<Found, Error> {
    let [asked, opened] = mine(api, me, "active");
    let asked = asked.map(|(listed, more)| {
        let items = listed
            .into_iter()
            // Its own are listed as its own.
            .filter(|one| !by(one, me))
            .filter_map(|one| {
                let group = if waits_for(&one, me) {
                    Group::ReviewRequested
                } else {
                    Group::Involved
                };
                item(one, group)
            })
            .collect();
        (items, more)
    });
    let opened = opened.map(|(listed, more)| {
        let items = listed
            .into_iter()
            .filter_map(|one| item(one, Group::Yours))
            .collect();
        (items, more)
    });
    gather([asked, opened].into_iter())
}

/// What was typed, taken apart.
#[derive(Default)]
struct Search {
    path: Option<String>,
    mine: bool,
    status: &'static str,
    words: Vec<String>,
}

fn understand(typed: &str) -> Result<Search, Error> {
    let mut search = Search {
        status: "active",
        ..Search::default()
    };
    for word in typed.split_whitespace() {
        match word.split_once(':') {
            Some(("repo", repository)) => {
                search.path =
                    Some(format!("{}/pullrequests", repository_path(repository)?));
            }
            Some(("project", project)) => {
                // Checked as the first half of a repository's name is.
                if !is_azure_repository(&format!("{project}/_")) {
                    return Err(Error::Unreadable("the project"));
                }
                search.path = Some(format!("{}/{EVERYWHERE}", encode(project)));
            }
            Some(("author", "@me")) => search.mine = true,
            Some(("is", "open")) => search.status = "active",
            Some(("is", "merged")) => search.status = "completed",
            Some(("is", "closed")) => search.status = "abandoned",
            _ => search.words.push(word.to_lowercase()),
        }
    }
    Ok(search)
}

/// Pull requests whose titles hold every word typed: in the repository or
/// project named, or else among those that involve `me`.
pub(super) fn search(api: &dyn Api, me: &str, typed: &str) -> Result<Found, Error> {
    let search = understand(typed)?;
    let answers: Vec<Result<(Vec<Listed>, bool), Error>> =
        if search.path.is_none() && !search.mine {
            mine(api, me, search.status).into()
        } else {
            let path = search.path.as_deref().unwrap_or(EVERYWHERE);
            let mut query =
                vec![("searchCriteria.status", search.status), ("$top", SEARCHED)];
            if search.mine {
                query.push(("searchCriteria.creatorId", me));
            }
            vec![list(api, path, &query, "the search").map(|listed| (listed, false))]
        };
    let mut seen = BTreeSet::new();
    let found = gather(answers.into_iter().map(|answer| {
        answer.map(|(listed, more)| {
            let items = listed
                .into_iter()
                .filter(|one| {
                    let title = one.title.to_lowercase();
                    search.words.iter().all(|word| title.contains(word))
                })
                .filter_map(|one| item(one, Group::Found))
                .filter(|one| seen.insert((one.repository.clone(), one.number)))
                .collect();
            (items, more)
        })
    }))?;
    Ok(found)
}
