//! Reading one pull request. Azure DevOps lists the files that changed and
//! gives each version of a file, so the changes are worked out here.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use std::thread;

use automexia_git_screen::text::printable;
use serde::Deserialize;

use super::diff::{self, Patch};
use super::{ci, list, name, pull_path, read, repository_path, Api, Identity};
use crate::alerts::Alerts;
use crate::forge::{Error, Kind};
use crate::inbox::State;
use crate::pull::{self, ChangedFile, LineComment, PullRequest, Verdict};
use crate::reading;
use crate::stack;
use crate::threads::Thread;

/// Most files whose changes are read.
const MAX_FILES: usize = 100;
/// Most versions of files asked for at once.
const AT_ONCE: usize = 8;
/// What tells a comment's thread from its number in the thread, in the one
/// number the screen knows it by.
pub(super) const IN_THREAD: u64 = 1_000_000;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Info {
    #[serde(default)]
    title: String,
    description: Option<String>,
    created_by: Option<Identity>,
    #[serde(default)]
    pub(super) is_draft: bool,
    #[serde(default)]
    pub(super) status: String,
    #[serde(default)]
    source_ref_name: String,
    #[serde(default)]
    target_ref_name: String,
    pub(super) merge_status: Option<String>,
    last_merge_source_commit: Option<CommitRef>,
    last_merge_target_commit: Option<CommitRef>,
    #[serde(default)]
    pub(super) reviewers: Vec<Reviewer>,
    pub(super) repository: RepositoryRef,
    fork_source: Option<serde_json::Value>,
    pub(super) auto_complete_set_by: Option<Identity>,
}

#[derive(Deserialize)]
pub(super) struct RepositoryRef {
    #[serde(default)]
    pub(super) project: ProjectRef,
}

#[derive(Default, Deserialize)]
pub(super) struct ProjectRef {
    #[serde(default)]
    pub(super) id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Reviewer {
    display_name: Option<String>,
    #[serde(default)]
    pub(super) vote: i64,
    #[serde(default)]
    is_container: bool,
}

impl Reviewer {
    /// A group, whose members' votes are listed by themselves.
    pub(super) fn is_group(&self) -> bool {
        self.is_container
    }

    pub(super) fn who(&self) -> String {
        printable(self.display_name.as_deref().unwrap_or("ghost").as_bytes())
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CommitRef {
    commit_id: Option<String>,
}

fn commit_of(reference: Option<&CommitRef>) -> Option<&str> {
    reference?
        .commit_id
        .as_deref()
        .filter(|id| !id.is_empty() && id.bytes().all(|byte| byte.is_ascii_hexdigit()))
}

pub(super) fn info(api: &dyn Api, repository: &str, number: u64) -> Result<Info, Error> {
    let path = pull_path(repository, number)?;
    read(api, &path, &[], "the pull request")
}

/// The newest commit, checked to be one.
pub(super) fn commit(info: &Info) -> Result<&str, Error> {
    commit_of(info.last_merge_source_commit.as_ref())
        .ok_or(Error::Unreadable("the pull request"))
}

/// The branch a reference such as `refs/heads/main` names.
pub(super) fn branch(reference: &str) -> &str {
    reference.strip_prefix("refs/heads/").unwrap_or(reference)
}

impl Info {
    pub(super) fn head(&self) -> &str {
        branch(&self.source_ref_name)
    }

    /// Its branch is in the repository itself, not in someone's fork.
    pub(super) fn branch_here(&self) -> bool {
        self.fork_source.is_none()
    }

    pub(super) fn state(&self) -> State {
        match self.status.as_str() {
            "completed" => State::Merged,
            "abandoned" => State::Closed,
            _ => State::Open,
        }
    }
}

/// One push to the pull request.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Iteration {
    id: u64,
    common_ref_commit: Option<CommitRef>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Change {
    #[serde(default)]
    pub(super) change_tracking_id: u64,
    #[serde(default)]
    change_type: String,
    original_path: Option<String>,
    item: Changed,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Changed {
    path: Option<String>,
    #[serde(default)]
    is_folder: bool,
    git_object_type: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Changes {
    #[serde(default)]
    change_entries: Vec<Change>,
}

impl Change {
    fn is(&self, what: &str) -> bool {
        self.change_type.split(',').any(|one| one.trim() == what)
    }

    /// Where the file is now, or was, without the leading slash.
    pub(super) fn path(&self) -> &str {
        self.item
            .path
            .as_deref()
            .or(self.original_path.as_deref())
            .unwrap_or_default()
            .trim_start_matches('/')
    }

    /// Its name before, when it was renamed.
    fn renamed_from(&self) -> Option<&str> {
        self.original_path
            .as_deref()
            .map(|path| path.trim_start_matches('/'))
            .filter(|path| !path.is_empty() && *path != self.path())
    }

    fn is_file(&self) -> bool {
        !self.item.is_folder
            && self.item.git_object_type.as_deref() != Some("tree")
            && !self.path().is_empty()
    }
}

/// The newest push, and the files the pull request changes as of it.
pub(super) struct Latest {
    pub(super) iteration: u64,
    /// The commit the changes are against.
    base: Option<String>,
    pub(super) changes: Vec<Change>,
}

pub(super) fn latest(
    api: &dyn Api,
    repository: &str,
    number: u64,
) -> Result<Latest, Error> {
    let path = pull_path(repository, number)?;
    let iterations: Vec<Iteration> =
        list(api, &format!("{path}/iterations"), &[], "the pull request")?;
    let newest = iterations
        .into_iter()
        .max_by_key(|iteration| iteration.id)
        .ok_or(Error::Unreadable("the pull request"))?;
    let changes: Changes = read(
        api,
        &format!("{path}/iterations/{}/changes", newest.id),
        &[("$top", "1000")],
        "the files",
    )?;
    Ok(Latest {
        iteration: newest.id,
        base: commit_of(newest.common_ref_commit.as_ref()).map(str::to_owned),
        changes: changes
            .change_entries
            .into_iter()
            .filter(Change::is_file)
            .collect(),
    })
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Content {
    content: Option<String>,
    content_metadata: Option<Metadata>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Metadata {
    #[serde(default)]
    is_binary: bool,
}

/// The file at `path` as of `commit`, or `None` when it is binary or too
/// large to compare.
fn version(
    api: &dyn Api,
    repository: &str,
    path: &str,
    commit: &str,
) -> Result<Option<String>, Error> {
    let items = format!("{}/items", repository_path(repository)?);
    let path = format!("/{path}");
    let query = [
        ("path", path.as_str()),
        ("versionDescriptor.version", commit),
        ("versionDescriptor.versionType", "commit"),
        ("includeContent", "true"),
        ("includeContentMetadata", "true"),
        ("$format", "json"),
    ];
    let item: Content = match read(api, &items, &query, "a changed file") {
        Ok(item) => item,
        Err(Error::TooLarge) => return Ok(None),
        Err(error) => return Err(error),
    };
    if item.content_metadata.is_some_and(|data| data.is_binary) {
        return Ok(None);
    }
    // An empty file has no content.
    Ok(Some(item.content.unwrap_or_default()))
}

/// What one file's change came to, from both of its versions.
fn compare(
    api: &dyn Api,
    repository: &str,
    change: &Change,
    base: &str,
    commit: &str,
) -> Result<Patch, Error> {
    // A submodule is another repository's commit, not a file.
    if change.item.git_object_type.as_deref() == Some("commit") {
        return Ok(Patch::default());
    }
    let old = if change.is("add") {
        Some(String::new())
    } else {
        let before = change.renamed_from().unwrap_or(change.path());
        version(api, repository, before, base)?
    };
    let new = if change.is("delete") {
        Some(String::new())
    } else {
        version(api, repository, change.path(), commit)?
    };
    Ok(match (old, new) {
        (Some(old), Some(new)) => diff::patch(&old, &new),
        _ => Patch::default(),
    })
}

/// The changed files with their hunks, several asked for at once.
fn files(
    api: &dyn Api,
    repository: &str,
    latest: &Latest,
    commit: &str,
) -> Result<Vec<ChangedFile>, Error> {
    let base = latest
        .base
        .as_deref()
        .ok_or(Error::Unreadable("the change"))?;
    let changes = latest.changes.get(..MAX_FILES).unwrap_or(&latest.changes);
    let next = AtomicUsize::new(0);
    let done: Mutex<BTreeMap<usize, Result<Patch, Error>>> = Mutex::default();
    thread::scope(|scope| {
        for _ in 0..changes.len().min(AT_ONCE) {
            scope.spawn(|| loop {
                let at = next.fetch_add(1, Ordering::Relaxed);
                let Some(change) = changes.get(at) else {
                    break;
                };
                let patch = compare(api, repository, change, base, commit);
                let failed = patch.is_err();
                if let Ok(mut done) = done.lock() {
                    done.insert(at, patch);
                }
                if failed {
                    // The rest would fail the same way, so they are not asked.
                    next.store(changes.len(), Ordering::Relaxed);
                }
            });
        }
    });
    let mut done = done
        .into_inner()
        .map_err(|_| Error::Unreadable("the files"))?;
    if let Some(at) = done
        .iter()
        .find(|(_, patch)| patch.is_err())
        .map(|(at, _)| *at)
    {
        if let Some(Err(error)) = done.remove(&at) {
            return Err(error);
        }
    }
    changes
        .iter()
        .enumerate()
        .map(|(at, change)| {
            let patch = done.remove(&at).ok_or(Error::Unreadable("the files"))??;
            Ok(ChangedFile {
                path: printable(change.path().as_bytes()),
                previous: change.renamed_from().map(|path| printable(path.as_bytes())),
                added: change.is("add"),
                removed: change.is("delete"),
                additions: patch.additions,
                deletions: patch.deletions,
                patch: patch.text,
            })
        })
        .collect()
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Conversation {
    id: u64,
    status: Option<String>,
    thread_context: Option<Context>,
    #[serde(default)]
    comments: Vec<Comment>,
    #[serde(default)]
    is_deleted: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Context {
    #[serde(default)]
    file_path: String,
    left_file_start: Option<Position>,
    right_file_start: Option<Position>,
}

#[derive(Deserialize)]
struct Position {
    line: u64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Comment {
    id: u64,
    author: Option<Identity>,
    content: Option<String>,
    comment_type: Option<String>,
    #[serde(default)]
    is_deleted: bool,
}

/// What the threads hold: conversations on lines, or words about the whole.
#[derive(Default)]
struct Said {
    line_comments: Vec<LineComment>,
    threads: BTreeMap<u64, Thread>,
    conversation: Vec<(String, Vec<String>)>,
}

impl Said {
    fn add(&mut self, thread: Conversation) {
        if thread.is_deleted {
            return;
        }
        // What the service writes about votes and pushes is not a comment.
        let comments: Vec<Comment> = thread
            .comments
            .into_iter()
            .filter(|comment| {
                !comment.is_deleted
                    && comment.comment_type.as_deref() != Some("system")
                    && comment.id < IN_THREAD
            })
            .collect();
        let Some(first) = comments.first() else {
            return;
        };
        let context = thread
            .thread_context
            .filter(|context| !context.file_path.is_empty());
        let Some(context) = context else {
            self.conversation
                .extend(comments.into_iter().map(|comment| {
                    (
                        name(comment.author.as_ref()),
                        pull::lines(comment.content.as_deref()),
                    )
                }));
            return;
        };
        // A number too large to hold with its comments' is not one.
        let Some(number) = thread
            .id
            .checked_mul(IN_THREAD)
            .filter(|number| number.checked_add(IN_THREAD).is_some())
        else {
            return;
        };
        let started = number + first.id;
        let new_line = context.right_file_start.map(|position| position.line);
        let old_line = context.left_file_start.map(|position| position.line);
        let old_side = new_line.is_none() && old_line.is_some();
        let path = printable(context.file_path.trim_start_matches('/').as_bytes());
        let resolved = matches!(
            thread.status.as_deref(),
            Some("fixed" | "wontFix" | "closed" | "byDesign")
        );
        let node = thread.id.to_string();
        self.threads.insert(started, Thread { node, resolved });
        self.line_comments
            .extend(comments.into_iter().map(|comment| LineComment {
                // Azure DevOps has no suggested changes.
                suggested: None,
                id: number + comment.id,
                reply_to: (number + comment.id != started).then_some(started),
                author: name(comment.author.as_ref()),
                body: pull::lines(comment.content.as_deref()),
                path: path.clone(),
                line: new_line.or(old_line),
                old_side,
            }));
    }
}

/// Each reviewer's vote.
fn verdicts(reviewers: &[Reviewer]) -> BTreeMap<String, Verdict> {
    reviewers
        .iter()
        .filter(|one| !one.is_group())
        .filter_map(|one| {
            let verdict = match one.vote {
                1.. => Verdict::Approved,
                ..=-1 => Verdict::ChangesRequested,
                0 => return None,
            };
            Some((one.who(), verdict))
        })
        .collect()
}

fn joined<T>(asked: thread::ScopedJoinHandle<'_, Result<T, Error>>) -> Result<T, Error> {
    asked
        .join()
        .unwrap_or(Err(Error::Unreadable("the pull request")))
}

/// Everything about one pull request.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Defaults {
    default_branch: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Waiting {
    pull_request_id: u64,
    title: String,
    source_ref_name: String,
    target_ref_name: String,
    /// Present when its branch is in someone's copy.
    fork_source: Option<serde::de::IgnoredAny>,
}

/// The default branch and the open pull requests of a repository.
fn open_requests(
    api: &dyn Api,
    repository: &str,
) -> Result<(String, Vec<stack::Open>), Error> {
    let path = repository_path(repository)?;
    let what = "the open pull requests";
    let defaults: Defaults = read(api, &path, &[], what)?;
    let query = [("searchCriteria.status", "active"), ("$top", "100")];
    let listed: Vec<Waiting> = list(api, &format!("{path}/pullrequests"), &query, what)?;
    let open = listed.into_iter().map(|one| {
        stack::Open::new(
            one.pull_request_id,
            &one.title,
            branch(&one.source_ref_name),
            branch(&one.target_ref_name),
            one.fork_source.is_none(),
        )
    });
    let default = defaults.default_branch.unwrap_or_default();
    Ok((printable(branch(&default).as_bytes()), open.collect()))
}

pub(super) fn load(
    api: &dyn Api,
    repository: &str,
    number: u64,
) -> Result<PullRequest, Error> {
    let info = info(api, repository, number)?;
    let commit = commit(&info)?.to_owned();
    let mut latest = latest(api, repository, number)?;
    // An older answer may not name it; the target's commit is then close.
    latest.base = latest
        .base
        .or_else(|| commit_of(info.last_merge_target_commit.as_ref()).map(str::to_owned));
    let threads = format!("{}/threads", pull_path(repository, number)?);
    let iteration = latest.iteration.to_string();
    let (files, threads, evaluations, statuses, open) = thread::scope(|scope| {
        let open = scope.spawn(|| open_requests(api, repository));
        let threads = scope.spawn(|| {
            // Comments are placed where they are in the newest push.
            let query = [("$iteration", iteration.as_str())];
            list::<Conversation>(api, &threads, &query, "the discussion")
        });
        let evaluations = scope.spawn(|| {
            ci::evaluations(api, repository, &info.repository.project.id, number)
        });
        let statuses = scope.spawn(|| ci::statuses(api, repository, number));
        let files = files(api, repository, &latest, &commit);
        (
            files,
            joined(threads),
            joined(evaluations),
            joined(statuses),
            joined(open),
        )
    });
    let mut files = files?;
    reading::order(&mut files);
    let mut said = Said::default();
    threads?.into_iter().for_each(|thread| said.add(thread));
    // Without it everything still reads; only the stack is missing.
    let stack = open.map_or_else(
        |_| Vec::new(),
        |(default, open)| {
            let this = stack::Open::new(
                number,
                &info.title,
                info.head(),
                branch(&info.target_ref_name),
                info.branch_here(),
            );
            stack::around(&open, &this, &default)
        },
    );
    Ok(PullRequest {
        stack,
        kind: Kind::AzureDevOps,
        repository: repository.to_owned(),
        number,
        title: printable(info.title.as_bytes()),
        author: name(info.created_by.as_ref()),
        draft: info.is_draft,
        head: printable(info.head().as_bytes()),
        base: printable(branch(&info.target_ref_name).as_bytes()),
        commit,
        state: info.state(),
        mergeable: printable(info.merge_status.as_deref().unwrap_or_default().as_bytes()),
        branch_here: info.branch_here(),
        home: None,
        description: pull::lines(info.description.as_deref()),
        additions: files.iter().map(|file| file.additions).sum(),
        deletions: files.iter().map(|file| file.deletions).sum(),
        changed: latest.changes.len() as u64,
        alerts: Alerts::in_files(&files),
        files,
        // Without them everything still reads; only the checks are missing.
        checks: ci::checks(
            evaluations.unwrap_or_default(),
            statuses.unwrap_or_default(),
        ),
        ci_project: None,
        earlier: Vec::new(),
        verdicts: verdicts(&info.reviewers),
        line_comments: said.line_comments,
        threads: said.threads,
        conversation: said.conversation,
    })
}
