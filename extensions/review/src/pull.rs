//! One pull request: what it is for, how it fares and what it changes.

use std::collections::BTreeMap;
use std::thread;

use automexia_git_screen::text::printable;
use serde::de::DeserializeOwned;
use serde::Deserialize;

use crate::alerts::{self, Alerts};
use crate::decision::{self, Earlier};
use crate::fix::{self, Suggested};
use crate::forge::{Error, Kind};
use crate::gh::Host;
use crate::inbox::{is_repository, login, seconds, Person, State};
use crate::markup::readable;
use crate::reading;
use crate::stack;
use crate::threads::{self, Thread};

/// Most of each list asked for, which is one page.
const PAGE: &str = "100";

/// What a check or status came to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Outcome {
    Failed,
    Running,
    Passed,
    Skipped,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Check {
    pub name: String,
    pub outcome: Outcome,
    /// How long it ran, once it has ended.
    pub seconds: Option<u64>,
    /// For a job whose log can be read: its GitHub workflow run or GitLab
    /// pipeline, and itself.
    pub job: Option<(u64, u64)>,
}

/// What a reviewer last decided.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Approved,
    ChangesRequested,
    Commented,
}

/// A remark on a line of a file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LineComment {
    pub id: u64,
    /// The comment it replies to, which started the conversation.
    pub reply_to: Option<u64>,
    pub author: String,
    pub body: Vec<String>,
    pub path: String,
    /// The line it is on, or `None` once the line is gone.
    pub line: Option<u64>,
    /// The line is numbered in the old file.
    pub old_side: bool,
    /// The change it suggests, if it suggests one.
    pub suggested: Option<Suggested>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChangedFile {
    pub path: String,
    pub previous: Option<String>,
    pub added: bool,
    pub removed: bool,
    pub additions: u64,
    pub deletions: u64,
    /// Its hunks, or `None` for a binary or very large change.
    pub patch: Option<String>,
}

/// The repository and branch a pull request comes from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Home {
    /// `owner/name` on GitHub, or a GitLab project's number.
    pub repository: String,
    /// The branch as the service names it.
    pub branch: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PullRequest {
    pub kind: Kind,
    pub repository: String,
    pub number: u64,
    pub title: String,
    pub author: String,
    pub draft: bool,
    pub head: String,
    pub base: String,
    /// The newest commit, which is the one being read.
    pub commit: String,
    pub state: State,
    /// What the service says stands between it and its base, such as GitHub's
    /// `blocked` or GitLab's `not_approved`.
    pub mergeable: String,
    /// Its branch is in the repository itself, not in someone's copy.
    pub branch_here: bool,
    /// Where its branch lives, when a change can be committed to it.
    pub home: Option<Home>,
    pub description: Vec<String>,
    pub additions: u64,
    pub deletions: u64,
    /// Files changed, which may be more than are listed.
    pub changed: u64,
    /// In the order to read them.
    pub files: Vec<ChangedFile>,
    pub checks: Vec<Check>,
    /// Keys, tokens and known flaws the change brings.
    pub alerts: Alerts,
    /// Decisions recorded on the base branch about files changed here.
    pub earlier: Vec<Earlier>,
    /// The stack it is part of, lowest first; empty when it stands alone.
    pub stack: Vec<stack::Layer>,
    /// The GitLab project the checks ran in, which for a copy of the
    /// repository is not this one.
    pub ci_project: Option<u64>,
    pub verdicts: BTreeMap<String, Verdict>,
    pub line_comments: Vec<LineComment>,
    /// The conversations on lines, by the comment that started each. Empty
    /// when GitHub could not say.
    pub threads: BTreeMap<u64, Thread>,
    pub conversation: Vec<(String, Vec<String>)>,
}

impl PullRequest {
    /// The open request this one is stacked directly on.
    pub fn below(&self) -> Option<&stack::Layer> {
        let level = self.stack.iter().find(|layer| layer.current)?.level;
        let under = level.checked_sub(1)?;
        // Only the requests under this one are listed before it.
        self.stack
            .iter()
            .take_while(|layer| !layer.current)
            .find(|layer| layer.level == under)
    }

    /// Such as `acme/web#41` or `acme/web!41`.
    pub fn reference(&self) -> String {
        self.kind.reference(&self.repository, self.number)
    }

    /// The comment each conversation on the lines started with.
    pub fn conversation_starts(&self) -> impl Iterator<Item = &LineComment> {
        self.line_comments.iter().filter(|comment| {
            comment.reply_to.is_none_or(|started| {
                !self.line_comments.iter().any(|other| other.id == started)
            })
        })
    }

    pub fn is_resolved(&self, started: u64) -> bool {
        self.threads
            .get(&started)
            .is_some_and(|thread| thread.resolved)
    }

    /// Conversations not resolved, counting as open what GitHub did not say.
    pub fn open_conversations(&self) -> usize {
        self.conversation_starts()
            .filter(|comment| !self.is_resolved(comment.id))
            .count()
    }
}

#[derive(Deserialize)]
struct Pull {
    title: String,
    body: Option<String>,
    user: Option<Person>,
    #[serde(default)]
    draft: bool,
    head: Side,
    base: Side,
    additions: u64,
    deletions: u64,
    changed_files: u64,
    mergeable_state: Option<String>,
    #[serde(default)]
    state: String,
    #[serde(default)]
    merged: bool,
}

#[derive(Deserialize)]
struct Side {
    #[serde(rename = "ref")]
    name: String,
    sha: String,
    repo: Option<Repository>,
}

#[derive(Deserialize)]
struct Repository {
    full_name: String,
}

#[derive(Deserialize)]
pub(crate) struct File {
    filename: String,
    previous_filename: Option<String>,
    status: String,
    additions: u64,
    deletions: u64,
    patch: Option<String>,
}

#[derive(Deserialize)]
struct CheckRuns {
    check_runs: Vec<CheckRun>,
}

#[derive(Deserialize)]
struct CheckRun {
    name: String,
    status: String,
    conclusion: Option<String>,
    #[serde(default)]
    id: u64,
    details_url: Option<String>,
    app: Option<App>,
    started_at: Option<String>,
    completed_at: Option<String>,
}

#[derive(Deserialize)]
struct App {
    slug: Option<String>,
}

#[derive(Deserialize)]
struct Combined {
    statuses: Vec<CommitStatus>,
}

#[derive(Deserialize)]
struct CommitStatus {
    context: String,
    state: String,
}

#[derive(Deserialize)]
struct Review {
    user: Option<Person>,
    state: String,
}

#[derive(Deserialize)]
struct Comment {
    #[serde(default)]
    id: u64,
    in_reply_to_id: Option<u64>,
    user: Option<Person>,
    body: Option<String>,
    #[serde(default)]
    path: String,
    line: Option<u64>,
    original_line: Option<u64>,
    side: Option<String>,
    start_line: Option<u64>,
    start_side: Option<String>,
}

/// The lines of a text written by someone, each made safe to show.
pub(crate) fn lines(text: Option<&str>) -> Vec<String> {
    readable(text.unwrap_or_default())
        .lines()
        .map(|line| printable(line.trim_end().as_bytes()))
        .collect()
}

fn ask<T: DeserializeOwned>(
    host: &dyn Host,
    path: &str,
    what: &'static str,
) -> Result<T, Error> {
    let answer = host.get(path, &[("per_page", PAGE)])?;
    serde_json::from_slice(&answer).map_err(|_| Error::Unreadable(what))
}

fn check_outcome(status: &str, conclusion: Option<&str>) -> Outcome {
    if status != "completed" {
        return Outcome::Running;
    }
    match conclusion {
        Some("success" | "neutral") => Outcome::Passed,
        Some("skipped") => Outcome::Skipped,
        _ => Outcome::Failed,
    }
}

/// The workflow run and job of a GitHub Actions check, from its address
/// `…/actions/runs/<run>/job/<job>`. The job is also the check's number.
fn actions_job(run: &CheckRun) -> Option<(u64, u64)> {
    let slug = run.app.as_ref()?.slug.as_deref()?;
    if slug != "github-actions" {
        return None;
    }
    let after = run.details_url.as_deref()?.split_once("/actions/runs/")?.1;
    let workflow = after.split('/').next()?.parse().ok()?;
    Some((workflow, run.id))
}

fn lasted(from: Option<&str>, to: Option<&str>) -> Option<u64> {
    let (from, to) = (seconds(from?), seconds(to?));
    (from > 0 && to >= from).then(|| to - from)
}

/// Check runs and commit statuses in one list, failures first.
fn checks(runs: CheckRuns, combined: Combined) -> Vec<Check> {
    let runs = runs.check_runs.into_iter().map(|run| Check {
        outcome: check_outcome(&run.status, run.conclusion.as_deref()),
        seconds: lasted(run.started_at.as_deref(), run.completed_at.as_deref()),
        job: actions_job(&run),
        name: printable(run.name.as_bytes()),
    });
    let statuses = combined.statuses.into_iter().map(|status| Check {
        name: printable(status.context.as_bytes()),
        outcome: match status.state.as_str() {
            "success" => Outcome::Passed,
            "pending" => Outcome::Running,
            _ => Outcome::Failed,
        },
        seconds: None,
        job: None,
    });
    let mut checks: Vec<Check> = runs.chain(statuses).collect();
    checks.sort_by_key(|check| check.outcome);
    checks
}

/// Each reviewer's last decision. A later comment does not take one back.
fn verdicts(reviews: Vec<Review>) -> BTreeMap<String, Verdict> {
    let mut decided = BTreeMap::new();
    for review in reviews {
        let author = login(review.user);
        match review.state.as_str() {
            "APPROVED" => {
                decided.insert(author, Verdict::Approved);
            }
            "CHANGES_REQUESTED" => {
                decided.insert(author, Verdict::ChangesRequested);
            }
            "COMMENTED" => {
                decided.entry(author).or_insert(Verdict::Commented);
            }
            "DISMISSED" => {
                decided.remove(&author);
            }
            // A review still being written is not one yet.
            _ => {}
        }
    }
    decided
}

/// The change a comment suggests for the lines it is on, as they are now.
fn suggestion(comment: &Comment) -> Option<Suggested> {
    let body = readable(comment.body.as_deref().unwrap_or_default());
    let new_lines = |side: &Option<String>| side.as_deref() != Some("LEFT");
    let on = comment
        .line
        .filter(|_| new_lines(&comment.side) && new_lines(&comment.start_side))
        .map(|last| (comment.start_line.unwrap_or(last), last));
    fix::suggested(&body, &comment.path, on, false)
}

fn line_comment(comment: Comment) -> LineComment {
    let old_side = comment.side.as_deref() == Some("LEFT");
    LineComment {
        suggested: suggestion(&comment),
        id: comment.id,
        reply_to: comment.in_reply_to_id,
        author: login(comment.user),
        body: lines(comment.body.as_deref()),
        path: printable(comment.path.as_bytes()),
        line: comment.line.or(comment.original_line.filter(|_| old_side)),
        old_side,
    }
}

pub(crate) fn changed_file(file: File) -> ChangedFile {
    ChangedFile {
        path: printable(file.filename.as_bytes()),
        previous: file
            .previous_filename
            .map(|name| printable(name.as_bytes())),
        added: file.status == "added",
        removed: file.status == "removed",
        additions: file.additions,
        deletions: file.deletions,
        patch: file.patch,
    }
}

/// Everything about one pull request.
pub fn load(
    host: &dyn Host,
    repository: &str,
    number: u64,
) -> Result<PullRequest, Error> {
    if !is_repository(repository) {
        return Err(Error::Unreadable("the repository"));
    }
    let base = format!("repos/{repository}");
    let pull: Pull = ask(host, &format!("{base}/pulls/{number}"), "the pull request")?;
    let commit = pull.head.sha.clone();
    if commit.is_empty() || !commit.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(Error::Unreadable("the pull request"));
    }
    let paths = paths(&base, number, &commit);
    let [files, runs, combined, reviews, comments, conversation] = &paths;
    // Asked at once, so that it takes as long as the slowest of them.
    let shas = (pull.base.sha.as_str(), commit.as_str());
    let (files, runs, combined, reviews, comments, conversation, threads, more) =
        thread::scope(|scope| {
            let files = scope.spawn(|| ask::<Vec<File>>(host, files, "the files"));
            let runs = scope.spawn(|| ask::<CheckRuns>(host, runs, "the checks"));
            let combined = scope.spawn(|| ask::<Combined>(host, combined, "the checks"));
            let reviews =
                scope.spawn(|| ask::<Vec<Review>>(host, reviews, "the reviews"));
            let comments =
                scope.spawn(|| ask::<Vec<Comment>>(host, comments, "the comments"));
            let conversation =
                scope.spawn(|| ask::<Vec<Comment>>(host, conversation, "the discussion"));
            let threads = scope.spawn(|| threads::list(host, repository, number));
            let base = &pull.base.name;
            let records =
                scope.spawn(move || decision::on_github(host, repository, base));
            let open = scope.spawn(|| stack::on_github(host, repository));
            let flaws =
                scope.spawn(|| alerts::ask_github(host, repository, number, shas));
            (
                joined(files),
                joined(runs),
                joined(combined),
                joined(reviews),
                joined(comments),
                joined(conversation),
                joined(threads),
                (joined(records), joined(open), joined(flaws)),
            )
        });
    let (records, open, flaws) = more;
    let mut files: Vec<ChangedFile> = files?.into_iter().map(changed_file).collect();
    reading::order(&mut files);
    // Without them everything still reads; only the reminder is missing.
    let earlier = decision::matching(&records.unwrap_or_default(), &files);
    let branch_here = branch_here(&pull, repository);
    let stack = stack_of(&pull, number, branch_here, open);
    let alerts = alerts::from_github(flaws, &files);
    Ok(PullRequest {
        alerts,
        earlier,
        stack,
        kind: Kind::GitHub,
        repository: repository.to_owned(),
        number,
        title: printable(pull.title.as_bytes()),
        author: login(pull.user),
        draft: pull.draft,
        head: printable(pull.head.name.as_bytes()),
        base: printable(pull.base.name.as_bytes()),
        commit,
        state: match (pull.merged, pull.state.as_str()) {
            (true, _) => State::Merged,
            (false, "closed") => State::Closed,
            _ => State::Open,
        },
        mergeable: printable(pull.mergeable_state.unwrap_or_default().as_bytes()),
        home: pull.head.repo.as_ref().map(|repo| Home {
            repository: repo.full_name.clone(),
            branch: pull.head.name.clone(),
        }),
        branch_here,
        description: lines(pull.body.as_deref()),
        additions: pull.additions,
        deletions: pull.deletions,
        changed: pull.changed_files,
        files,
        checks: checks(runs?, combined?),
        ci_project: None,
        verdicts: verdicts(reviews?),
        line_comments: comments?.into_iter().map(line_comment).collect(),
        // Without them everything still reads; only resolving is missing.
        threads: threads.unwrap_or_default(),
        conversation: conversation?
            .into_iter()
            .map(|comment| (login(comment.user), lines(comment.body.as_deref())))
            .collect(),
    })
}

/// Where the files, both kinds of checks, the reviews and both kinds of
/// comments of a pull request are.
fn paths(base: &str, number: u64, commit: &str) -> [String; 6] {
    [
        format!("{base}/pulls/{number}/files"),
        format!("{base}/commits/{commit}/check-runs"),
        format!("{base}/commits/{commit}/status"),
        format!("{base}/pulls/{number}/reviews"),
        format!("{base}/pulls/{number}/comments"),
        format!("{base}/issues/{number}/comments"),
    ]
}

/// Its branch is in the repository itself, not in someone's copy.
fn branch_here(pull: &Pull, repository: &str) -> bool {
    let head = pull.head.repo.as_ref();
    head.is_some_and(|repo| repo.full_name.eq_ignore_ascii_case(repository))
}

/// The stack `pull` is part of. Nothing when the open requests cannot be
/// listed, which hides only the stack.
fn stack_of(
    pull: &Pull,
    number: u64,
    branch_here: bool,
    open: Result<(String, Vec<stack::Open>), Error>,
) -> Vec<stack::Layer> {
    let Ok((default, open)) = open else {
        return Vec::new();
    };
    let (title, head, base) = (&pull.title, &pull.head.name, &pull.base.name);
    let this = stack::Open::new(number, title, head, base, branch_here);
    stack::around(&open, &this, &default)
}

fn joined<T>(asked: thread::ScopedJoinHandle<'_, Result<T, Error>>) -> Result<T, Error> {
    asked
        .join()
        .unwrap_or(Err(Error::Unreadable("the pull request")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::Fake;

    #[test]
    fn a_pull_request_is_read_with_its_checks_and_discussion() {
        let pull = load(&Fake::default(), "acme/web", 41).expect("read");
        assert_eq!(pull.title, "Fix token refresh");
        assert_eq!(pull.author, "dana");
        assert_eq!(
            (pull.head.as_str(), pull.base.as_str()),
            ("fix-token", "main")
        );
        assert_eq!(pull.mergeable, "clean");
        let checks: Vec<_> = pull
            .checks
            .iter()
            .map(|check| (check.name.as_str(), check.outcome))
            .collect();
        assert_eq!(
            checks,
            [
                ("e2e", Outcome::Failed),
                ("lint", Outcome::Failed),
                ("tests", Outcome::Running),
                ("build", Outcome::Passed),
            ]
        );
        // Approving and then commenting stays an approval.
        assert_eq!(pull.verdicts.get("sam"), Some(&Verdict::Approved));
        assert_eq!(pull.line_comments.len(), 2);
        assert_eq!(pull.conversation_starts().count(), 1);
        assert_eq!(pull.open_conversations(), 1);
        assert_eq!(pull.threads[&900].node, "T1");
        assert_eq!(pull.conversation[0].0, "sam");
        assert_eq!(pull.description[0], "Stops the random logouts.");
    }

    #[test]
    fn a_name_that_could_leave_the_repository_is_never_asked_for() {
        let host = Fake::default();
        assert!(load(&host, "acme/web/../..", 1).is_err());
        assert!(host.asked().is_empty());
    }
}
