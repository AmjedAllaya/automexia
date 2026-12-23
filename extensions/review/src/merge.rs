//! Merging a pull request: how the repository allows it, what stands in the
//! way, and doing it.
//!
//! GitHub decides whether a merge is allowed. What is worked out here is only
//! the reason, so that it can be said before asking.

use serde::{Deserialize, Serialize};

use crate::forge::{Error, Verb};
use crate::gh::Host;
use crate::inbox::{is_repository, State};
use crate::pull::{Outcome, PullRequest, Verdict};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Method {
    Squash,
    Merge,
    Rebase,
}

impl Method {
    pub fn label(self) -> &'static str {
        match self {
            Self::Squash => "Squash and merge",
            Self::Merge => "Merge commit",
            Self::Rebase => "Rebase and merge",
        }
    }

    /// The API's word for it.
    pub fn word(self) -> &'static str {
        match self {
            Self::Squash => "squash",
            Self::Merge => "merge",
            Self::Rebase => "rebase",
        }
    }

    /// The CLI's flag for it.
    pub fn flag(self) -> &'static str {
        match self {
            Self::Squash => "--squash",
            Self::Merge => "--merge",
            Self::Rebase => "--rebase",
        }
    }
}

/// Whether and how a pull request can be merged now.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Gate {
    /// The ways this repository and branch allow.
    pub methods: Vec<Method>,
    /// Why it cannot be merged now.
    pub blockers: Vec<String>,
    /// What is worth knowing but does not stop it.
    pub warnings: Vec<String>,
    /// The service can be asked to merge it once its checks and rules allow.
    pub can_wait: bool,
    /// The repository deletes a merged branch by itself.
    pub deletes_branch: bool,
    /// The branch could be deleted after merging.
    pub can_delete: bool,
}

#[derive(Deserialize)]
struct Settings {
    #[serde(default)]
    allow_squash_merge: bool,
    #[serde(default)]
    allow_merge_commit: bool,
    #[serde(default)]
    allow_rebase_merge: bool,
    #[serde(default)]
    allow_auto_merge: bool,
    #[serde(default)]
    delete_branch_on_merge: bool,
    #[serde(default)]
    default_branch: String,
}

/// One rule in force on a branch.
#[derive(Deserialize)]
pub struct Rule {
    #[serde(rename = "type")]
    kind: String,
    parameters: Option<Parameters>,
}

#[derive(Default, Deserialize)]
struct Parameters {
    #[serde(default)]
    required_approving_review_count: u64,
    #[serde(default)]
    require_code_owner_review: bool,
    #[serde(default)]
    required_review_thread_resolution: bool,
    allowed_merge_methods: Option<Vec<String>>,
    #[serde(default)]
    required_status_checks: Vec<Required>,
}

#[derive(Deserialize)]
struct Required {
    context: String,
}

fn methods(settings: &Settings, rules: &[Rule]) -> Vec<Method> {
    let linear = rules
        .iter()
        .any(|rule| rule.kind == "required_linear_history");
    let allowed = |method: Method| {
        rules
            .iter()
            .filter_map(|rule| rule.parameters.as_ref()?.allowed_merge_methods.as_ref())
            .all(|words| words.iter().any(|word| word == method.word()))
    };
    [
        (Method::Squash, settings.allow_squash_merge),
        (Method::Merge, settings.allow_merge_commit && !linear),
        (Method::Rebase, settings.allow_rebase_merge),
    ]
    .into_iter()
    .filter(|(method, on)| *on && allowed(*method))
    .map(|(method, _)| method)
    .collect()
}

/// What the rules ask for that the pull request does not have yet.
fn unmet(pull: &PullRequest, rules: &[Rule]) -> Vec<String> {
    let approvals = pull
        .verdicts
        .values()
        .filter(|verdict| **verdict == Verdict::Approved)
        .count() as u64;
    let mut unmet: Vec<String> = pull
        .verdicts
        .iter()
        .filter(|(_, verdict)| **verdict == Verdict::ChangesRequested)
        .map(|(who, _)| format!("{who} asked for changes."))
        .collect();
    for parameters in rules.iter().filter_map(|rule| rule.parameters.as_ref()) {
        let needed = parameters.required_approving_review_count;
        if needed > approvals {
            unmet.push(format!(
                "It needs {needed} approval(s) and has {approvals}."
            ));
        }
        if parameters.require_code_owner_review && approvals == 0 {
            unmet.push("A code owner has to approve.".to_owned());
        }
        let open = pull.open_conversations();
        if parameters.required_review_thread_resolution && open > 0 {
            unmet.push(format!("{open} conversation(s) are not resolved."));
        }
        for required in &parameters.required_status_checks {
            let passed = pull.checks.iter().any(|check| {
                check.name == required.context
                    && matches!(check.outcome, Outcome::Passed | Outcome::Skipped)
            });
            if !passed {
                let name =
                    automexia_git_screen::text::printable(required.context.as_bytes());
                unmet.push(format!("Required check not passed: {name}."));
            }
        }
    }
    unmet
}

/// Why it cannot be merged now, and what else is worth knowing.
fn standing(pull: &PullRequest, rules: &[Rule]) -> (Vec<String>, Vec<String>) {
    let (mut blockers, mut warnings) = (Vec::new(), Vec::new());
    match pull.state {
        State::Open => {}
        State::Merged => return (vec!["It is already merged.".to_owned()], warnings),
        State::Closed => return (vec!["It is closed.".to_owned()], warnings),
    }
    if pull.draft {
        blockers.push("It is a draft.".to_owned());
    }
    match pull.mergeable.as_str() {
        "dirty" => blockers.push(format!("It conflicts with {}.", pull.base)),
        "behind" => blockers.push(format!(
            "{} has newer commits, and the rules want them in first.",
            pull.base
        )),
        "blocked" => {
            blockers.extend(unmet(pull, rules));
            if blockers.is_empty() {
                blockers
                    .push("The repository's rules block it (o shows which).".to_owned());
            }
        }
        "unstable" => warnings
            .push("Checks that are not required failed or are still running.".to_owned()),
        "clean" | "has_hooks" | "draft" => {}
        _ => warnings.push(
            "GitHub has not yet worked out whether it can be merged; R asks again."
                .to_owned(),
        ),
    }
    (blockers, warnings)
}

fn ask<T: for<'de> Deserialize<'de>>(
    host: &dyn Host,
    path: &str,
    what: &'static str,
) -> Result<T, Error> {
    serde_json::from_slice(&host.get(path, &[])?).map_err(|_| Error::Unreadable(what))
}

/// Ask how `pull` can be merged and what stands in the way.
pub fn gate(host: &dyn Host, pull: &PullRequest) -> Result<Gate, Error> {
    let repository = &pull.repository;
    if !is_repository(repository) {
        return Err(Error::Unreadable("the repository"));
    }
    let settings: Settings = ask(host, &format!("repos/{repository}"), "the repository")?;
    // Rules cannot be read on every plan; without them GitHub still enforces
    // them, and only the reason is missing.
    let branch = encoded(&pull.base);
    let rules: Vec<Rule> = ask(
        host,
        &format!("repos/{repository}/rules/branches/{branch}"),
        "the rules",
    )
    .unwrap_or_default();
    let (blockers, warnings) = standing(pull, &rules);
    let fixed = matches!(pull.mergeable.as_str(), "dirty") || pull.draft;
    Ok(Gate {
        methods: methods(&settings, &rules),
        can_wait: settings.allow_auto_merge
            && pull.state == State::Open
            && !fixed
            && !blockers.is_empty(),
        deletes_branch: settings.delete_branch_on_merge,
        can_delete: pull.branch_here && pull.head != settings.default_branch,
        blockers,
        warnings,
    })
}

/// `name` as part of a request path, with `/` kept.
fn encoded(name: &str) -> String {
    name.bytes()
        .map(|byte| {
            if byte.is_ascii_alphanumeric() || b"-_./".contains(&byte) {
                char::from(byte).to_string()
            } else {
                format!("%{byte:02X}")
            }
        })
        .collect()
}

#[derive(Serialize)]
struct Body<'a> {
    sha: &'a str,
    merge_method: &'static str,
}

/// What became of a merge.
#[derive(Debug, PartialEq, Eq)]
pub enum Merged {
    Done,
    /// It was merged, and its branch could not be deleted.
    BranchKept(String),
}

/// Merge `pull` by `method`, only if `commit` is still its newest, and delete
/// its branch if asked.
pub fn merge(
    host: &dyn Host,
    pull: &PullRequest,
    method: Method,
    delete_branch: bool,
) -> Result<Merged, Error> {
    let repository = &pull.repository;
    if !is_repository(repository) {
        return Err(Error::Unreadable("the repository"));
    }
    let body = serde_json::to_vec(&Body {
        sha: &pull.commit,
        merge_method: method.word(),
    })
    .map_err(|_| Error::Unreadable("the merge"))?;
    let path = format!("repos/{repository}/pulls/{}/merge", pull.number);
    match host.send(Verb::Put, &path, Some(&body)) {
        Ok(_) => {}
        Err(Error::TooSlow) => return Err(Error::Unconfirmed),
        Err(error) => return Err(error),
    }
    // A name with `..` cannot be a branch, so it is never put in a path.
    if delete_branch && pull.branch_here && !pull.head.contains("..") {
        let path = format!("repos/{repository}/git/refs/heads/{}", encoded(&pull.head));
        if let Err(error) = host.send(Verb::Delete, &path, None) {
            return Ok(Merged::BranchKept(error.to_string()));
        }
    }
    Ok(Merged::Done)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::Fake;
    use crate::pull;

    fn rules(json: &str) -> Vec<Rule> {
        serde_json::from_str(json).expect("rules")
    }

    #[test]
    fn only_the_ways_the_repository_and_branch_allow_are_offered() {
        let settings = Settings {
            allow_squash_merge: true,
            allow_merge_commit: true,
            allow_rebase_merge: true,
            allow_auto_merge: false,
            delete_branch_on_merge: false,
            default_branch: "main".to_owned(),
        };
        assert_eq!(
            methods(&settings, &[]),
            [Method::Squash, Method::Merge, Method::Rebase]
        );
        let linear = rules(r#"[{"type":"required_linear_history"}]"#);
        assert_eq!(
            methods(&settings, &linear),
            [Method::Squash, Method::Rebase]
        );
        let squash = rules(
            r#"[{"type":"pull_request",
                "parameters":{"allowed_merge_methods":["squash"]}}]"#,
        );
        assert_eq!(methods(&settings, &squash), [Method::Squash]);
    }

    #[test]
    fn a_blocked_merge_names_what_is_missing() {
        let mut pull = pull::load(&Fake::default(), "acme/web", 41).expect("read");
        pull.mergeable = "blocked".to_owned();
        let asked = rules(
            r#"[{"type":"pull_request","parameters":{
                    "required_approving_review_count":2}},
                {"type":"required_status_checks","parameters":{
                    "required_status_checks":[{"context":"build"},
                        {"context":"lint"},{"context":"gone"}]}}]"#,
        );
        assert_eq!(
            standing(&pull, &asked).0,
            [
                "It needs 2 approval(s) and has 1.",
                "Required check not passed: lint.",
                "Required check not passed: gone.",
            ]
        );
        assert_eq!(
            standing(&pull, &[]).0,
            ["The repository's rules block it (o shows which)."]
        );
        pull.mergeable = "unstable".to_owned();
        let (blockers, warnings) = standing(&pull, &asked);
        assert!(blockers.is_empty() && warnings.len() == 1);
    }

    #[test]
    fn a_branch_name_stays_one_path() {
        assert_eq!(encoded("feat/a b#c?%"), "feat/a%20b%23c%3F%25");
    }
}
