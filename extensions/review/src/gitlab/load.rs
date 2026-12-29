//! One merge request: what it is for, how it fares and what it changes.

use std::collections::BTreeMap;
use std::thread;

use automexia_git_screen::text::printable;
use serde::Deserialize;

use super::{ci, merge_request_path, name, project, read, Api, User, PAGE};
use crate::alerts::Alerts;
use crate::commits::{commit as commit_of, is_commit, Commit};
use crate::decision;
use crate::fix::{self, Suggested};
use crate::forge::{Error, Kind};
use crate::inbox::State;
use crate::markup::readable;
use crate::pull::{self, ChangedFile, Home, LineComment, PullRequest, Verdict};
use crate::reading;
use crate::stack;
use crate::threads::Thread;

#[derive(Deserialize)]
pub(super) struct MergeRequest {
    pub(super) title: String,
    pub(super) description: Option<String>,
    author: Option<User>,
    #[serde(default)]
    pub(super) draft: bool,
    pub(super) source_branch: String,
    pub(super) target_branch: String,
    /// The newest commit, empty while GitLab is still preparing.
    pub(super) sha: Option<String>,
    #[serde(default)]
    pub(super) state: String,
    pub(super) detailed_merge_status: Option<String>,
    pub(super) source_project_id: Option<u64>,
    pub(super) target_project_id: Option<u64>,
    pub(super) diff_refs: Option<DiffRefs>,
    pub(super) head_pipeline: Option<Pipeline>,
    /// Such as `3`, or `1000+`.
    changes_count: Option<String>,
    pub(super) force_remove_source_branch: Option<bool>,
}

/// The commits a change is between, which place a comment on its line.
#[derive(Clone, Deserialize)]
pub(super) struct DiffRefs {
    pub(super) base_sha: String,
    pub(super) head_sha: String,
    pub(super) start_sha: String,
}

#[derive(Deserialize)]
pub(super) struct Pipeline {
    pub(super) id: u64,
    /// For a copy of the repository, the pipeline is in the copy.
    pub(super) project_id: u64,
    #[serde(default)]
    pub(super) status: String,
}

#[derive(Deserialize)]
struct Diff {
    old_path: String,
    new_path: String,
    #[serde(default)]
    diff: String,
    #[serde(default)]
    new_file: bool,
    #[serde(default)]
    renamed_file: bool,
    #[serde(default)]
    deleted_file: bool,
}

#[derive(Deserialize)]
struct Discussion {
    id: String,
    #[serde(default)]
    notes: Vec<Note>,
}

#[derive(Deserialize)]
struct Note {
    id: u64,
    body: Option<String>,
    author: Option<User>,
    /// Written by GitLab about what happened, not by a person.
    #[serde(default)]
    system: bool,
    #[serde(default)]
    resolvable: bool,
    #[serde(default)]
    resolved: bool,
    position: Option<Position>,
}

#[derive(Deserialize)]
struct Position {
    /// The newest commit when the comment was written.
    head_sha: Option<String>,
    new_path: Option<String>,
    old_path: Option<String>,
    new_line: Option<u64>,
    old_line: Option<u64>,
}

#[derive(Default, Deserialize)]
pub(super) struct Approvals {
    #[serde(default)]
    approved_by: Vec<Approval>,
    #[serde(default)]
    pub(super) approvals_left: u64,
}

#[derive(Deserialize)]
struct Approval {
    user: Option<User>,
}

#[derive(Deserialize)]
pub(super) struct Reviewer {
    user: Option<User>,
    #[serde(default)]
    pub(super) state: String,
}

impl Reviewer {
    pub(super) fn is(&self, username: &str) -> bool {
        self.user
            .as_ref()
            .is_some_and(|user| user.username == username)
    }
}

pub(super) fn merge_request(
    api: &dyn Api,
    repository: &str,
    number: u64,
) -> Result<MergeRequest, Error> {
    let path = merge_request_path(repository, number)?;
    read(api, &path, &[], "the merge request")
}

/// The newest commit, checked to be one.
pub(super) fn commit(request: &MergeRequest) -> Result<&str, Error> {
    request
        .sha
        .as_deref()
        .filter(|sha| !sha.is_empty() && sha.bytes().all(|byte| byte.is_ascii_hexdigit()))
        .ok_or(Error::Unreadable("the merge request"))
}

fn changed_file(diff: Diff) -> ChangedFile {
    let count = |sign: char| {
        diff.diff
            .lines()
            .filter(|line| line.starts_with(sign))
            .count() as u64
    };
    ChangedFile {
        previous: diff
            .renamed_file
            .then(|| printable(diff.old_path.as_bytes())),
        path: printable(diff.new_path.as_bytes()),
        added: diff.new_file,
        removed: diff.deleted_file,
        additions: count('+'),
        deletions: count('-'),
        patch: (!diff.diff.is_empty()).then_some(diff.diff),
    }
}

/// What a discussion holds: conversations on lines, or words about the whole.
/// The change a note suggests for line `on` of the file. A conversation started
/// before the newest commit may count lines that have moved since, so it is
/// not `current`.
fn suggestion(
    body: Option<&str>,
    path: &str,
    on: Option<u64>,
    current: bool,
) -> Option<Suggested> {
    let body = readable(body.unwrap_or_default());
    let on = on.filter(|_| current).map(|line| (line, line));
    let found = fix::suggested(&body, path, on, true)?;
    Some(match found {
        Suggested::Unfit(fix::OUTDATED) if !current => Suggested::Unfit(fix::OLDER),
        found => found,
    })
}

#[derive(Default)]
struct Said {
    line_comments: Vec<LineComment>,
    threads: BTreeMap<u64, Thread>,
    conversation: Vec<(String, Vec<String>)>,
}

impl Said {
    fn add(&mut self, discussion: Discussion, commit: &str) {
        let notes: Vec<Note> = discussion
            .notes
            .into_iter()
            .filter(|note| !note.system)
            .collect();
        let Some(first) = notes.first() else {
            return;
        };
        let Some(position) = &first.position else {
            self.conversation.extend(
                notes
                    .into_iter()
                    .map(|note| (name(note.author), pull::lines(note.body.as_deref()))),
            );
            return;
        };
        let started = first.id;
        let old_side = position.new_line.is_none();
        let line = position.new_line.or(position.old_line);
        let path = if old_side {
            position.old_path.as_ref().or(position.new_path.as_ref())
        } else {
            position.new_path.as_ref()
        };
        let raw = path.cloned().unwrap_or_default();
        let path = printable(raw.as_bytes());
        let current = position.head_sha.as_deref() == Some(commit);
        let on = position.new_line;
        if notes.iter().any(|note| note.resolvable) {
            let resolved = notes
                .iter()
                .filter(|note| note.resolvable)
                .all(|note| note.resolved);
            let node = discussion.id;
            self.threads.insert(started, Thread { node, resolved });
        }
        self.line_comments
            .extend(notes.into_iter().map(|note| LineComment {
                suggested: suggestion(note.body.as_deref(), &raw, on, current),
                id: note.id,
                reply_to: (note.id != started).then_some(started),
                author: name(note.author),
                body: pull::lines(note.body.as_deref()),
                path: path.clone(),
                line,
                old_side,
            }));
    }
}

/// Each reviewer's decision.
fn verdicts(approvals: Approvals, reviewers: Vec<Reviewer>) -> BTreeMap<String, Verdict> {
    let mut decided: BTreeMap<String, Verdict> = approvals
        .approved_by
        .into_iter()
        .map(|approval| (name(approval.user), Verdict::Approved))
        .collect();
    for reviewer in reviewers {
        let verdict = match reviewer.state.as_str() {
            "requested_changes" => Verdict::ChangesRequested,
            "approved" => Verdict::Approved,
            "reviewed" => Verdict::Commented,
            _ => continue,
        };
        let who = name(reviewer.user);
        if verdict == Verdict::Commented {
            decided.entry(who).or_insert(verdict);
        } else {
            decided.insert(who, verdict);
        }
    }
    decided
}

/// Everything asked about a merge request besides itself.
struct Rest {
    diffs: Result<Vec<Diff>, Error>,
    discussions: Result<Vec<Discussion>, Error>,
    approvals: Result<Approvals, Error>,
    reviewers: Result<Vec<Reviewer>, Error>,
    jobs: Result<Vec<ci::Job>, Error>,
    bridges: Result<Vec<ci::Job>, Error>,
}

/// Pages of the decisions folder looked through.
const KEPT_PAGES: usize = 10;

fn joined<T>(asked: thread::ScopedJoinHandle<'_, Result<T, Error>>) -> Result<T, Error> {
    asked
        .join()
        .unwrap_or(Err(Error::Unreadable("the merge request")))
}

/// Asked at once, so that it takes as long as the slowest of them.
fn ask_rest(api: &dyn Api, path: &str, pipeline: Option<&Pipeline>) -> Rest {
    let page = [("per_page", PAGE)];
    let jobs = |kind: &str| -> Result<Vec<ci::Job>, Error> {
        let Some(pipeline) = pipeline else {
            return Ok(Vec::new());
        };
        let path = format!(
            "projects/{}/pipelines/{}/{kind}",
            pipeline.project_id, pipeline.id
        );
        read(api, &path, &page, "the checks")
    };
    let jobs = &jobs;
    let part = |name: &str| format!("{path}/{name}");
    let [diffs, discussions, approvals, reviewers] =
        ["diffs", "discussions", "approvals", "reviewers"].map(part);
    thread::scope(|scope| {
        let diffs = scope.spawn(|| read(api, &diffs, &page, "the files"));
        let discussions =
            scope.spawn(|| read(api, &discussions, &page, "the discussion"));
        let approvals = scope.spawn(|| read(api, &approvals, &[], "the approvals"));
        let reviewers = scope.spawn(|| read(api, &reviewers, &[], "the reviewers"));
        let pipeline_jobs = scope.spawn(move || jobs("jobs"));
        let bridges = scope.spawn(move || jobs("bridges"));
        Rest {
            diffs: joined(diffs),
            discussions: joined(discussions),
            approvals: joined(approvals),
            reviewers: joined(reviewers),
            jobs: joined(pipeline_jobs),
            bridges: joined(bridges),
        }
    })
}

/// Everything about one merge request.
pub(super) fn load(
    api: &dyn Api,
    repository: &str,
    number: u64,
) -> Result<PullRequest, Error> {
    project(repository)?;
    let request = merge_request(api, repository, number)?;
    let commit = commit(&request)?.to_owned();
    let path = merge_request_path(repository, number)?;
    let rest = ask_rest(api, &path, request.head_pipeline.as_ref());
    let mut files: Vec<ChangedFile> = rest.diffs?.into_iter().map(changed_file).collect();
    let changed = request
        .changes_count
        .as_deref()
        .and_then(|count| count.trim_end_matches('+').parse().ok())
        .unwrap_or(files.len() as u64);
    reading::order(&mut files);
    let mut said = Said::default();
    rest.discussions?
        .into_iter()
        .for_each(|discussion| said.add(discussion, &commit));
    // A pipeline whose jobs cannot be read still says how it went.
    let checks = ci::checks(
        rest.jobs.unwrap_or_default(),
        rest.bridges.unwrap_or_default(),
        request.head_pipeline.as_ref(),
    );
    // Without these everything still reads; only the reminders are missing.
    let (records, open) = thread::scope(|scope| {
        let open = scope.spawn(|| open_requests(api, repository));
        let records = records(api, repository, &request.target_branch);
        (records, joined(open))
    });
    let earlier = decision::matching(&records.unwrap_or_default(), &files);
    let stack = open.map_or_else(
        |_| Vec::new(),
        |(default, open)| {
            let this = stack::Open::new(
                number,
                &request.title,
                &request.source_branch,
                &request.target_branch,
                request.source_project_id == request.target_project_id,
            );
            stack::around(&open, &this, &default)
        },
    );
    Ok(PullRequest {
        alerts: Alerts::in_files(&files),
        earlier,
        stack,
        kind: Kind::GitLab,
        repository: repository.to_owned(),
        number,
        title: printable(request.title.as_bytes()),
        author: name(request.author),
        draft: request.draft,
        head: printable(request.source_branch.as_bytes()),
        base: printable(request.target_branch.as_bytes()),
        commit,
        state: match request.state.as_str() {
            "merged" => State::Merged,
            "closed" => State::Closed,
            _ => State::Open,
        },
        mergeable: printable(
            request.detailed_merge_status.unwrap_or_default().as_bytes(),
        ),
        branch_here: request.source_project_id == request.target_project_id,
        home: request.source_project_id.map(|project| Home {
            repository: project.to_string(),
            branch: request.source_branch.clone(),
        }),
        description: pull::lines(request.description.as_deref()),
        additions: files.iter().map(|file| file.additions).sum(),
        deletions: files.iter().map(|file| file.deletions).sum(),
        changed,
        files,
        checks,
        ci_project: request.head_pipeline.map(|pipeline| pipeline.project_id),
        // Without them everything still reads; only who decided is missing.
        verdicts: verdicts(
            rest.approvals.unwrap_or_default(),
            rest.reviewers.unwrap_or_default(),
        ),
        line_comments: said.line_comments,
        threads: said.threads,
        conversation: said.conversation,
    })
}

#[derive(Deserialize)]
struct Kept {
    name: String,
}

#[derive(Deserialize)]
struct Defaults {
    default_branch: Option<String>,
}

#[derive(Deserialize)]
struct Waiting {
    iid: u64,
    title: String,
    source_branch: String,
    target_branch: String,
    source_project_id: Option<u64>,
    target_project_id: u64,
}

/// The default branch and the open merge requests, newest changes first.
fn open_requests(
    api: &dyn Api,
    repository: &str,
) -> Result<(String, Vec<stack::Open>), Error> {
    let project = format!("projects/{}", project(repository)?);
    let what = "the open merge requests";
    let defaults: Defaults = read(api, &project, &[], what)?;
    let fields = [
        ("state", "opened"),
        ("order_by", "updated_at"),
        ("per_page", PAGE),
    ];
    let listed: Vec<Waiting> =
        read(api, &format!("{project}/merge_requests"), &fields, what)?;
    let open = listed.into_iter().map(|one| {
        stack::Open::new(
            one.iid,
            &one.title,
            &one.source_branch,
            &one.target_branch,
            one.source_project_id == Some(one.target_project_id),
        )
    });
    let default = defaults.default_branch.unwrap_or_default();
    Ok((printable(default.as_bytes()), open.collect()))
}

/// The newest decision records on `base`, as `(path, content)`.
fn records(
    api: &dyn Api,
    repository: &str,
    base: &str,
) -> Result<Vec<(String, String)>, Error> {
    let project = format!("projects/{}/repository", project(repository)?);
    let mut names = Vec::new();
    // Listed by name, so the newest are on the last page.
    for page in 1..=KEPT_PAGES {
        let page = page.to_string();
        let fields = [
            ("path", decision::FOLDER),
            ("ref", base),
            ("per_page", PAGE),
            ("page", page.as_str()),
        ];
        let listed: Vec<Kept> =
            read(api, &format!("{project}/tree"), &fields, "the decisions")?;
        let full = listed.len().to_string() == PAGE;
        names.extend(listed.into_iter().map(|kept| kept.name));
        if !full {
            break;
        }
    }
    let paths: Vec<String> = decision::newest(names)
        .into_iter()
        .map(|name| format!("{}/{name}", decision::FOLDER))
        .collect();
    Ok(thread::scope(|scope| {
        let asked: Vec<_> = paths
            .iter()
            .map(|path| {
                let file = fix::requested(path, false)
                    .map(|path| format!("{project}/files/{path}/raw"));
                scope.spawn(move || api.get(&file?, &[("ref", base)]).ok())
            })
            .collect();
        paths
            .iter()
            .zip(asked)
            .filter_map(|(path, asked)| {
                let content = asked.join().ok()??;
                Some((path.clone(), String::from_utf8_lossy(&content).into_owned()))
            })
            .collect()
    }))
}

#[derive(Deserialize)]
struct Listed {
    id: String,
    #[serde(default)]
    title: String,
    author_name: Option<String>,
    created_at: Option<String>,
}

/// The commits of `pull`, oldest first.
pub(super) fn commits(api: &dyn Api, pull: &PullRequest) -> Result<Vec<Commit>, Error> {
    let path = merge_request_path(&pull.repository, pull.number)?;
    let fields = [("per_page", PAGE)];
    let listed: Vec<Listed> =
        read(api, &format!("{path}/commits"), &fields, "the commits")?;
    // GitLab lists the newest first.
    let oldest_first = listed.into_iter().rev();
    Ok(oldest_first
        .filter_map(|one| {
            let author = one.author_name.unwrap_or_default();
            commit_of(one.id, &one.title, &author, one.created_at.as_deref())
        })
        .collect())
}

/// What commit `sha` of `pull` changed.
pub(super) fn commit_files(
    api: &dyn Api,
    pull: &PullRequest,
    sha: &str,
) -> Result<Vec<ChangedFile>, Error> {
    if !is_commit(sha) {
        return Err(Error::Unreadable("the commit"));
    }
    let path = format!(
        "projects/{}/repository/commits/{sha}/diff",
        project(&pull.repository)?
    );
    let diffs: Vec<Diff> = read(api, &path, &[("per_page", PAGE)], "the commit")?;
    Ok(diffs.into_iter().map(changed_file).collect())
}
