//! Pull requests built on one another: the open ones a change rests on, and
//! the open ones that rest on it. It is worked out from branch names alone, so
//! it is the same on every service and needs no tool that made the stack.

use std::collections::BTreeSet;

use automexia_git_screen::text::printable;
use serde::Deserialize;

use crate::forge::Error;
use crate::gh::Host;
use crate::inbox::is_repository;

/// Most requests shown below the one being read, and most above it.
const MAX_LAYERS: usize = 20;

/// An open pull request, as far as stacking goes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Open {
    pub number: u64,
    pub title: String,
    /// The branch it brings, and the branch it brings it to.
    pub head: String,
    pub base: String,
    /// Its branch is in the repository itself, not in someone's copy.
    pub here: bool,
}

impl Open {
    pub(crate) fn new(
        number: u64,
        title: &str,
        head: &str,
        base: &str,
        here: bool,
    ) -> Self {
        Self {
            number,
            title: printable(title.as_bytes()),
            head: printable(head.as_bytes()),
            base: printable(base.as_bytes()),
            here,
        }
    }
}

/// One request of a stack.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Layer {
    pub number: u64,
    pub title: String,
    /// How many requests of the stack are below it.
    pub level: usize,
    /// The one being read.
    pub current: bool,
}

fn layer(open: &Open, level: usize, current: bool) -> Layer {
    Layer {
        number: open.number,
        title: open.title.clone(),
        level,
        current,
    }
}

/// The stack around `current`, lowest first, or nothing when it stands alone.
/// Nothing rests on the repository's `default` branch in this sense: a request
/// that releases it elsewhere is not below every other one.
pub fn around(open: &[Open], current: &Open, default: &str) -> Vec<Layer> {
    let mut seen = BTreeSet::from([current.number]);
    let mut below = Vec::new();
    let mut base = current.base.as_str();
    while base != default && below.len() < MAX_LAYERS {
        let parent = open
            .iter()
            .find(|one| one.here && one.head == base && !seen.contains(&one.number));
        let Some(parent) = parent else {
            break;
        };
        seen.insert(parent.number);
        below.push(parent);
        base = &parent.base;
    }
    let mut layers: Vec<Layer> = below
        .into_iter()
        .rev()
        .enumerate()
        .map(|(level, one)| layer(one, level, false))
        .collect();
    let level = layers.len();
    layers.push(layer(current, level, true));
    // Depth first, so that each one follows the one it rests on.
    let mut waiting = vec![(current, level)];
    let mut above = 0;
    while let Some((one, level)) = waiting.pop() {
        if one.number != current.number {
            layers.push(layer(one, level, false));
        }
        if !one.here || one.head == default {
            continue;
        }
        let mut children: Vec<&Open> = open
            .iter()
            .filter(|other| other.base == one.head && !seen.contains(&other.number))
            .collect();
        children.sort_by_key(|child| std::cmp::Reverse(child.number));
        for child in children {
            if above < MAX_LAYERS {
                above += 1;
                seen.insert(child.number);
                waiting.push((child, level + 1));
            }
        }
    }
    if layers.len() == 1 {
        layers.clear();
    }
    layers
}

const QUERY: &str = "query($owner:String!,$name:String!){\
repository(owner:$owner,name:$name){defaultBranchRef{name} \
pullRequests(states:OPEN,first:100,orderBy:{field:UPDATED_AT,direction:DESC}){\
nodes{number title headRefName baseRefName isCrossRepository}}}}";

#[derive(Deserialize)]
struct Answer {
    data: Data,
}

#[derive(Deserialize)]
struct Data {
    repository: Repository,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Repository {
    default_branch_ref: Option<Named>,
    pull_requests: Nodes,
}

#[derive(Default, Deserialize)]
struct Named {
    name: String,
}

#[derive(Deserialize)]
struct Nodes {
    nodes: Vec<Node>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Node {
    number: u64,
    title: String,
    head_ref_name: String,
    base_ref_name: String,
    is_cross_repository: bool,
}

/// The default branch and the open pull requests of a GitHub repository,
/// newest changes first.
pub(crate) fn on_github(
    host: &dyn Host,
    repository: &str,
) -> Result<(String, Vec<Open>), Error> {
    let unreadable = || Error::Unreadable("the open pull requests");
    let (owner, name) = repository
        .split_once('/')
        .filter(|_| is_repository(repository))
        .ok_or_else(unreadable)?;
    let answer = host.graphql(QUERY, &[("owner", owner), ("name", name)], &[])?;
    let answer: Answer = serde_json::from_slice(&answer).map_err(|_| unreadable())?;
    let repository = answer.data.repository;
    let default = repository.default_branch_ref.unwrap_or_default().name;
    let open = repository.pull_requests.nodes.into_iter().map(|node| {
        Open::new(
            node.number,
            &node.title,
            &node.head_ref_name,
            &node.base_ref_name,
            !node.is_cross_repository,
        )
    });
    Ok((printable(default.as_bytes()), open.collect()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn open(number: u64, head: &str, base: &str) -> Open {
        Open::new(number, "A change", head, base, true)
    }

    fn shape(layers: &[Layer]) -> Vec<(u64, usize, bool)> {
        layers
            .iter()
            .map(|one| (one.number, one.level, one.current))
            .collect()
    }

    #[test]
    fn a_stack_is_listed_from_the_bottom_with_each_on_what_it_rests_on() {
        let list = [
            open(1, "model", "main"),
            open(2, "screen", "model"),
            open(3, "docs", "screen"),
            open(4, "tests", "screen"),
            open(5, "more-docs", "docs"),
            open(6, "other", "main"),
        ];
        assert_eq!(
            shape(&around(&list, &list[1], "main")),
            [
                (1, 0, false),
                (2, 1, true),
                (3, 2, false),
                (5, 3, false),
                (4, 2, false),
            ]
        );
        // Alone, it says nothing.
        assert!(around(&list, &list[5], "main").is_empty());
    }

    #[test]
    fn the_default_branch_copies_and_loops_make_no_stack() {
        // A release of the default branch does not sit under every change.
        let list = [open(1, "main", "stable"), open(2, "fix", "main")];
        assert!(around(&list, &list[1], "main").is_empty());

        // A branch of the same name in someone's copy is another branch.
        let mut theirs = open(1, "model", "main");
        theirs.here = false;
        let list = [theirs, open(2, "screen", "model")];
        assert!(around(&list, &list[1], "main").is_empty());
        assert!(around(&list, &list[0], "main").is_empty());

        // Two requests into each other end.
        let list = [open(1, "a", "b"), open(2, "b", "a")];
        assert_eq!(
            shape(&around(&list, &list[0], "main")),
            [(2, 0, false), (1, 1, true)]
        );
    }

    #[test]
    fn a_tall_stack_is_bounded_and_names_are_made_safe_to_show() {
        let list: Vec<Open> = (1..=100)
            .map(|at| open(at, &format!("b{at}"), &format!("b{}", at - 1)))
            .collect();
        let layers = around(&list, &list[49], "main");
        assert_eq!(layers.len(), 2 * MAX_LAYERS + 1);
        assert_eq!(layers.first().map(|one| one.number), Some(30));
        assert_eq!(layers.last().map(|one| one.number), Some(70));

        let hostile = Open::new(1, "a\x1b[2J", "h\u{202e}", "b\n", true);
        for text in [&hostile.title, &hostile.head, &hostile.base] {
            assert!(!text.chars().any(char::is_control), "{text:?}");
            assert!(!text.contains('\u{202e}'), "{text:?}");
        }
    }
}
