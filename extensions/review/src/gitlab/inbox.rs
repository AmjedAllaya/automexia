//! The merge requests that concern an account, and the search for others.

use std::thread;

use automexia_git_screen::text::printable;
use serde::Deserialize;

use super::{name, project, read, Api, User};
use crate::forge::{Error, Found, Kind};
use crate::inbox::{self, is_project, seconds, Group, Item, State, PER_GROUP};

#[derive(Deserialize)]
struct Listed {
    iid: u64,
    title: String,
    author: Option<User>,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    state: String,
    updated_at: String,
    references: References,
}

#[derive(Deserialize)]
struct References {
    /// Such as `group/project!12`.
    full: String,
}

/// One list to ask for.
struct Question {
    group: Group,
    path: String,
    fields: Vec<(&'static str, String)>,
}

impl Question {
    fn new(group: Group, fields: &[(&'static str, &str)]) -> Self {
        Self {
            group,
            path: "merge_requests".to_owned(),
            fields: fields
                .iter()
                .map(|&(field, value)| (field, value.to_owned()))
                .collect(),
        }
    }
}

fn item(listed: Listed, group: Group) -> Option<Item> {
    let (repository, _) = listed.references.full.rsplit_once('!')?;
    is_project(repository).then(|| Item {
        group,
        kind: Kind::GitLab,
        repository: repository.to_owned(),
        number: listed.iid,
        title: printable(listed.title.as_bytes()),
        author: name(listed.author),
        draft: listed.draft,
        state: match listed.state.as_str() {
            "merged" => State::Merged,
            "closed" => State::Closed,
            _ => State::Open,
        },
        updated: seconds(&listed.updated_at),
        account: 0,
        label: String::new(),
    })
}

/// One list, and whether there may be more than it holds.
fn ask(api: &dyn Api, question: &Question) -> Result<(Vec<Item>, bool), Error> {
    let mut fields: Vec<(&str, &str)> = question
        .fields
        .iter()
        .map(|(field, value)| (*field, value.as_str()))
        .collect();
    fields.extend([("per_page", PER_GROUP), ("order_by", "updated_at")]);
    let listed: Vec<Listed> = read(api, &question.path, &fields, "your merge requests")?;
    let more = PER_GROUP
        .parse()
        .is_ok_and(|most: usize| listed.len() >= most);
    let items = listed
        .into_iter()
        .filter_map(|listed| item(listed, question.group))
        .collect();
    Ok((items, more))
}

/// Ask every question, all at once. Nobody waits for their own review.
fn ask_all(api: &dyn Api, user: &str, questions: &[Question]) -> Result<Found, Error> {
    let answers = thread::scope(|scope| {
        let asked: Vec<_> = questions
            .iter()
            .map(|question| scope.spawn(move || ask(api, question)))
            .collect();
        asked
            .into_iter()
            .map(|question| {
                question
                    .join()
                    .unwrap_or(Err(Error::Unreadable("your merge requests")))
            })
            .collect::<Vec<_>>()
    });
    let mut found = inbox::gather(answers.into_iter())?;
    found
        .items
        .retain(|item| item.group != Group::ReviewRequested || item.author != user);
    Ok(found)
}

pub(super) fn inbox(api: &dyn Api, user: &str) -> Result<Found, Error> {
    let questions = [
        Question::new(
            Group::ReviewRequested,
            &[
                ("scope", "all"),
                ("state", "opened"),
                ("reviewer_username", user),
            ],
        ),
        Question::new(
            Group::Yours,
            &[("scope", "created_by_me"), ("state", "opened")],
        ),
        Question::new(
            Group::Involved,
            &[("scope", "assigned_to_me"), ("state", "opened")],
        ),
    ];
    ask_all(api, user, &questions)
}

/// What was typed, as GitLab can be asked for it.
#[derive(Debug, Default, PartialEq, Eq)]
struct Search {
    words: String,
    project: Option<String>,
    state: &'static str,
    author: Option<String>,
}

/// `repo:group/project`, `is:merged` and `author:name` are understood; the
/// other words are searched for in titles and descriptions.
fn parse(typed: &str, user: &str) -> Search {
    let mut search = Search {
        state: "all",
        ..Search::default()
    };
    let mut words = Vec::new();
    for word in typed.split_whitespace() {
        match word.split_once(':') {
            Some(("repo" | "project", path)) if is_project(path) => {
                search.project = Some(path.to_owned());
            }
            Some(("author", "@me")) => search.author = Some(user.to_owned()),
            Some(("author", name)) if !name.is_empty() => {
                search.author = Some(name.to_owned());
            }
            Some(("is", "open")) => search.state = "opened",
            Some(("is", "merged")) => search.state = "merged",
            Some(("is", "closed")) => search.state = "closed",
            Some(("is", "pr" | "mr")) => {}
            _ => words.push(word),
        }
    }
    search.words = words.join(" ");
    search
}

/// Without a project or an author, only what involves the person is searched.
fn questions(search: &Search, user: &str) -> Result<Vec<Question>, Error> {
    let mut asked = if search.project.is_some() || search.author.is_some() {
        vec![Question::new(Group::Found, &[("scope", "all")])]
    } else {
        vec![
            Question::new(
                Group::Found,
                &[("scope", "all"), ("reviewer_username", user)],
            ),
            Question::new(Group::Found, &[("scope", "created_by_me")]),
            Question::new(Group::Found, &[("scope", "assigned_to_me")]),
        ]
    };
    for question in &mut asked {
        if let Some(path) = &search.project {
            question.path = format!("projects/{}/merge_requests", project(path)?);
        }
        if let Some(author) = &search.author {
            question.fields.push(("author_username", author.clone()));
        }
        if !search.words.is_empty() {
            question.fields.push(("search", search.words.clone()));
        }
        question.fields.push(("state", search.state.to_owned()));
    }
    Ok(asked)
}

pub(super) fn search(api: &dyn Api, user: &str, typed: &str) -> Result<Found, Error> {
    let asked = questions(&parse(typed, user), user)?;
    ask_all(api, "", &asked)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_words_become_what_gitlab_understands() {
        assert_eq!(
            parse(
                "token refresh is:merged repo:acme/tools/web author:@me",
                "dana"
            ),
            Search {
                words: "token refresh".to_owned(),
                project: Some("acme/tools/web".to_owned()),
                state: "merged",
                author: Some("dana".to_owned()),
            }
        );
        // A name that could leave the path is only a word.
        let search = parse("repo:../x is:pr", "dana");
        assert_eq!((search.project, search.words.as_str()), (None, "repo:../x"));
        let near = questions(&parse("token", "dana"), "dana").expect("questions");
        assert_eq!(near.len(), 3);
        assert!(near
            .iter()
            .all(|one| one.fields.contains(&("search", "token".to_owned()))));
        let wide = questions(&parse("repo:a/b", "dana"), "dana").expect("questions");
        assert_eq!(wide.len(), 1);
        assert_eq!(wide[0].path, "projects/a%2Fb/merge_requests");
    }
}
