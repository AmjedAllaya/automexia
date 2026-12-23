//! The pull requests that concern you, in the order to deal with them.

use std::collections::BTreeSet;
use std::thread;

use automexia_git_screen::text::printable;
use serde::Deserialize;

use crate::gh::{Error, Host};

/// Most pull requests listed in one group.
const PER_GROUP: &str = "50";

/// Why a pull request is listed, most pressing first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    ReviewRequested,
    Yours,
    Involved,
}

impl Group {
    pub fn title(self) -> &'static str {
        match self {
            Self::ReviewRequested => "Waiting for your review",
            Self::Yours => "Yours",
            Self::Involved => "You take part in",
        }
    }

    fn query(self) -> &'static str {
        match self {
            Self::ReviewRequested => "is:pr is:open archived:false review-requested:@me",
            Self::Yours => "is:pr is:open archived:false author:@me",
            Self::Involved => {
                "is:pr is:open archived:false involves:@me -author:@me \
                 -review-requested:@me"
            }
        }
    }
}

/// One pull request in the list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub group: Group,
    /// `owner/name`, checked to be safe in a request path.
    pub repository: String,
    pub number: u64,
    pub title: String,
    pub author: String,
    pub draft: bool,
    /// Seconds since 1970 of its last change.
    pub updated: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Inbox {
    pub items: Vec<Item>,
    /// A group had more than are listed.
    pub more: bool,
}

#[derive(Deserialize)]
struct Found {
    total_count: u64,
    items: Vec<FoundItem>,
}

#[derive(Deserialize)]
struct FoundItem {
    number: u64,
    title: String,
    user: Option<Person>,
    repository_url: String,
    updated_at: String,
    #[serde(default)]
    draft: bool,
}

/// An account in one of GitHub's answers.
#[derive(Deserialize)]
pub(crate) struct Person {
    pub(crate) login: String,
}

/// The login of an account, or what GitHub shows for a removed one.
pub(crate) fn login(person: Option<Person>) -> String {
    person.map_or_else(
        || "ghost".to_owned(),
        |person| printable(person.login.as_bytes()),
    )
}

/// Whether `repository` is an owner and a name that are safe in a request path.
pub fn is_repository(repository: &str) -> bool {
    let safe = |part: &str| {
        !part.is_empty()
            && part != "."
            && part != ".."
            && part
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"-_.".contains(&byte))
    };
    repository
        .split_once('/')
        .is_some_and(|(owner, name)| safe(owner) && safe(name))
}

/// Seconds since 1970 of a time such as `2026-12-22T10:11:12Z`.
pub(crate) fn seconds(time: &str) -> u64 {
    let number =
        |from: usize, to: usize| -> Option<i64> { time.get(from..to)?.parse().ok() };
    let parsed = || -> Option<i64> {
        let (year, month, day) = (number(0, 4)?, number(5, 7)?, number(8, 10)?);
        let (hour, minute, second) = (number(11, 13)?, number(14, 16)?, number(17, 19)?);
        // Days since 1970 of a civil date, counting years from March.
        let year = if month <= 2 { year - 1 } else { year };
        let era = year.div_euclid(400);
        let of_era = year.rem_euclid(400);
        let month = (month + 9) % 12;
        let of_year = (153 * month + 2) / 5 + day - 1;
        let days =
            era * 146_097 + of_era * 365 + of_era / 4 - of_era / 100 + of_year - 719_468;
        Some(days * 86_400 + hour * 3_600 + minute * 60 + second)
    };
    parsed()
        .and_then(|seconds| u64::try_from(seconds).ok())
        .unwrap_or(0)
}

fn search(host: &dyn Host, group: Group) -> Result<(Vec<Item>, bool), Error> {
    let answer = host.get(
        "search/issues",
        &[("q", group.query()), ("per_page", PER_GROUP)],
    )?;
    let found: Found = serde_json::from_slice(&answer)
        .map_err(|_| Error::Unreadable("your pull requests"))?;
    let more = found.total_count > found.items.len() as u64;
    let mut items: Vec<Item> = found
        .items
        .into_iter()
        .filter_map(|item| {
            let repository = item.repository_url.split_once("/repos/")?.1.to_owned();
            is_repository(&repository).then(|| Item {
                group,
                repository,
                number: item.number,
                title: printable(item.title.as_bytes()),
                author: login(item.user),
                draft: item.draft,
                updated: seconds(&item.updated_at),
            })
        })
        .collect();
    // Who has waited longest for you comes first; elsewhere the newest.
    match group {
        Group::ReviewRequested => items.sort_by_key(|item| item.updated),
        _ => items.sort_by_key(|item| std::cmp::Reverse(item.updated)),
    }
    Ok((items, more))
}

/// Ask GitHub for the three groups at once.
pub fn load(host: &dyn Host) -> Result<Inbox, Error> {
    let groups = [Group::ReviewRequested, Group::Yours, Group::Involved];
    let answers = thread::scope(|scope| {
        let asked: Vec<_> = groups
            .iter()
            .map(|group| scope.spawn(|| search(host, *group)))
            .collect();
        asked
            .into_iter()
            .map(|one| {
                one.join()
                    .unwrap_or(Err(Error::Unreadable("your pull requests")))
            })
            .collect::<Vec<_>>()
    });
    let mut inbox = Inbox::default();
    let mut seen = BTreeSet::new();
    for answer in answers {
        let (items, more) = answer?;
        inbox.more |= more;
        inbox.items.extend(
            items
                .into_iter()
                .filter(|item| seen.insert((item.repository.clone(), item.number))),
        );
    }
    Ok(inbox)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_are_read() {
        assert_eq!(seconds("1970-01-01T00:00:00Z"), 0);
        assert_eq!(seconds("2000-03-01T00:00:01Z"), 951_868_801);
        assert_eq!(seconds("2026-12-23T08:53:00Z"), 1_798_015_980);
        assert_eq!(seconds("yesterday"), 0);
    }

    #[test]
    fn only_plain_repository_names_reach_a_request() {
        assert!(is_repository("acme/web-app_2.0"));
        for bad in ["acme", "acme/..", "../x", "a/b/c", "a/b?x=1", "a/ b", "/b"] {
            assert!(!is_repository(bad), "{bad}");
        }
    }
}
