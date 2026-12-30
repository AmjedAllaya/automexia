//! What agents did in earlier sessions, read from the files they save.
//!
//! Claude Code and Codex each keep one JSON-lines file per session. This module
//! reads those files and nothing else: it starts no process, writes nothing and
//! keeps nothing. The caller says which folder belongs to the agent.
//!
//! A session file is hostile input. Lines, files and folder walks are bounded,
//! and every string read here must go through [`crate::board::sanitize`] before
//! it reaches a terminal.

mod claude;
mod codex;
pub mod report;

use std::collections::{BTreeMap, HashMap};
use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use serde_json::Value;

use crate::agent::AgentKind;

/// Longest line read; a longer one is skipped.
const MAX_LINE_BYTES: usize = 4 * 1024 * 1024;
/// How much of one session file is read.
const MAX_FILE_BYTES: u64 = 256 * 1024 * 1024;
/// Folder entries looked at in one search.
const MAX_ENTRIES: usize = 100_000;
/// How deep below the agent's folder a session file may be.
const MAX_DEPTH: usize = 6;
/// Changed files and commands kept for one session.
const MAX_FILES: usize = 500;
const MAX_RUNS: usize = 200;
const MAX_STEPS: usize = 100;
/// Text kept from one prompt, command or message, in bytes.
const MAX_TEXT_BYTES: usize = 2 * 1024;

/// Tokens a model read and wrote.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Tokens {
    /// Read at full price.
    pub fresh: u64,
    /// Read again from the service's cache.
    pub cached: u64,
    pub output: u64,
}

impl Tokens {
    pub fn add(&mut self, other: Tokens) {
        self.fresh = self.fresh.saturating_add(other.fresh);
        self.cached = self.cached.saturating_add(other.cached);
        self.output = self.output.saturating_add(other.output);
    }

    pub fn total(self) -> u64 {
        self.fresh
            .saturating_add(self.cached)
            .saturating_add(self.output)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Change {
    Added,
    Modified,
    Deleted,
}

/// One command the agent ran.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Run {
    pub text: String,
    /// `None` when the file does not say how it ended.
    pub ok: Option<bool>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Progress {
    Waiting,
    Working,
    Done,
}

/// One step of the agent's plan.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Step {
    pub text: String,
    pub progress: Progress,
}

/// One usage limit of an account, as the agent last recorded it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Limit {
    pub used_percent: f64,
    pub window_minutes: u64,
    /// Unix time in milliseconds at which the window starts again.
    pub resets_ms: Option<u64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Limits {
    pub seen_ms: u64,
    pub windows: Vec<Limit>,
}

/// What one session file says.
#[derive(Clone, Debug)]
pub struct Session {
    pub agent: AgentKind,
    pub id: String,
    /// The folder the agent worked in.
    pub folder: String,
    pub branch: String,
    /// The first thing the person asked.
    pub task: String,
    /// The last thing the agent said.
    pub last_said: String,
    pub files: BTreeMap<String, Change>,
    /// The latest commands, oldest first.
    pub runs: Vec<Run>,
    /// Commands left out of [`Session::runs`].
    pub earlier_runs: usize,
    pub plan: Vec<Step>,
    pub limits: Option<Limits>,
    /// Tokens by message, with the time of each. A message an agent copied
    /// into a second file has the same key there.
    pub spent: HashMap<String, (u64, Tokens)>,
    pub modified_ms: u64,
    /// Started by another agent session, not by a person.
    pub helper: bool,
}

impl Session {
    fn new(agent: AgentKind) -> Self {
        Session {
            agent,
            id: String::new(),
            folder: String::new(),
            branch: String::new(),
            task: String::new(),
            last_said: String::new(),
            files: BTreeMap::new(),
            runs: Vec::new(),
            earlier_runs: 0,
            plan: Vec::new(),
            limits: None,
            spent: HashMap::new(),
            modified_ms: 0,
            helper: false,
        }
    }

    pub fn tokens(&self) -> Tokens {
        let mut total = Tokens::default();
        for (_, tokens) in self.spent.values() {
            total.add(*tokens);
        }
        total
    }

    /// Whether anything happened that is worth listing.
    pub fn is_empty(&self) -> bool {
        self.task.is_empty() && self.spent.is_empty() && self.runs.is_empty()
    }
}

/// How much of a file to read.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Want {
    /// Everything [`Session`] holds.
    All,
    /// Only tokens and limits, which skips most lines without parsing them.
    Spending,
}

/// A session file found on disk.
#[derive(Clone, Debug)]
pub struct Found {
    pub path: PathBuf,
    pub modified_ms: u64,
    /// Written for a helper the agent started, beside its parent's file.
    pub helper: bool,
}

/// Whether Automexia can read the sessions this agent saves. The others keep
/// their history in formats it does not know.
pub const fn reads(agent: AgentKind) -> bool {
    matches!(agent, AgentKind::ClaudeCode | AgentKind::Codex)
}

/// Every session file below the agent's own folder, newest first.
pub fn find(agent: AgentKind, home: &Path) -> Vec<Found> {
    let roots: &[&str] = match agent {
        AgentKind::ClaudeCode => &["projects"],
        AgentKind::Codex => &["sessions", "archived_sessions"],
        AgentKind::QwenCode | AgentKind::Copilot => &[],
    };
    let mut found = Vec::new();
    let mut seen = 0;
    for root in roots {
        walk(&home.join(root), 1, &mut seen, &mut |path, modified_ms| {
            let name = path.file_name().and_then(|name| name.to_str());
            let Some(name) = name.filter(|name| name.ends_with(".jsonl")) else {
                return;
            };
            let helper = agent == AgentKind::ClaudeCode
                && path
                    .parent()
                    .and_then(Path::file_name)
                    .is_some_and(|folder| folder == "subagents");
            if agent == AgentKind::Codex && !name.starts_with("rollout-") {
                return;
            }
            found.push(Found {
                path: path.to_owned(),
                modified_ms,
                helper,
            });
        });
    }
    found.sort_by(|a, b| {
        b.modified_ms
            .cmp(&a.modified_ms)
            .then_with(|| a.path.cmp(&b.path))
    });
    found
}

/// Visit the files below `folder`. Links are not followed.
fn walk(
    folder: &Path,
    depth: usize,
    seen: &mut usize,
    visit: &mut dyn FnMut(&Path, u64),
) {
    let Ok(entries) = fs::read_dir(folder) else {
        return;
    };
    for entry in entries.flatten() {
        *seen += 1;
        if *seen > MAX_ENTRIES {
            return;
        }
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_dir() && depth < MAX_DEPTH {
            walk(&entry.path(), depth + 1, seen, visit);
        } else if kind.is_file() {
            let modified = entry
                .metadata()
                .and_then(|metadata| metadata.modified())
                .ok()
                .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
                .map_or(0, |age| age.as_millis() as u64);
            visit(&entry.path(), modified);
        }
    }
}

/// Read one session file.
pub fn read(agent: AgentKind, found: &Found, want: Want) -> io::Result<Session> {
    let file = File::open(&found.path)?;
    let mut builder = Builder::new(agent, want);
    builder.session.modified_ms = found.modified_ms;
    builder.session.helper = found.helper;
    let stem = found.path.file_stem().and_then(|stem| stem.to_str());
    builder.session.id = stem.unwrap_or_default().to_owned();
    let reader = BufReader::new(file.take(MAX_FILE_BYTES));
    each_line(reader, |line| {
        if want == Want::Spending && !about_spending(agent, line) {
            return true;
        }
        if let Ok(value) = serde_json::from_slice::<Value>(line) {
            match agent {
                AgentKind::ClaudeCode => claude::line(&mut builder, &value),
                AgentKind::Codex => codex::line(&mut builder, &value),
                AgentKind::QwenCode | AgentKind::Copilot => {}
            }
        }
        true
    })?;
    Ok(builder.finish())
}

/// The folder a session worked in, read from its first lines only.
pub fn folder_of(agent: AgentKind, found: &Found) -> Option<String> {
    let reader = BufReader::new(File::open(&found.path).ok()?.take(MAX_FILE_BYTES));
    let mut folder = None;
    let mut lines = 0;
    each_line(reader, |line| {
        lines += 1;
        let value = serde_json::from_slice::<Value>(line).ok();
        folder = value.as_ref().and_then(|value| {
            let holder = match agent {
                AgentKind::Codex => &value["payload"],
                _ => value,
            };
            holder["cwd"].as_str().map(str::to_owned)
        });
        folder.is_none() && lines < 100
    })
    .ok()?;
    folder
}

fn about_spending(agent: AgentKind, line: &[u8]) -> bool {
    let Ok(line) = std::str::from_utf8(line) else {
        return false;
    };
    match agent {
        AgentKind::ClaudeCode => line.contains("\"usage\""),
        AgentKind::Codex => line.contains("token_count") || line.contains("session_meta"),
        AgentKind::QwenCode | AgentKind::Copilot => false,
    }
}

/// Call `each` with every line that is not too long, until it returns `false`.
fn each_line(
    mut reader: impl BufRead,
    mut each: impl FnMut(&[u8]) -> bool,
) -> io::Result<()> {
    let mut line = Vec::new();
    let mut too_long = false;
    loop {
        let buffer = reader.fill_buf()?;
        if buffer.is_empty() {
            break;
        }
        let end = buffer.iter().position(|byte| *byte == b'\n');
        let part = &buffer[..end.unwrap_or(buffer.len())];
        if !too_long && line.len() + part.len() <= MAX_LINE_BYTES {
            line.extend_from_slice(part);
        } else {
            too_long = true;
        }
        let used = part.len() + usize::from(end.is_some());
        reader.consume(used);
        if end.is_some() {
            if !too_long && !each(&line) {
                return Ok(());
            }
            line.clear();
            too_long = false;
        }
    }
    if !too_long && !line.is_empty() {
        each(&line);
    }
    Ok(())
}

/// The start of `text`, cut on a character boundary.
fn kept(text: &str) -> String {
    let mut end = text.len().min(MAX_TEXT_BYTES);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    text[..end].to_owned()
}

/// Unix milliseconds of a time such as `2026-12-23T18:54:51.334Z`.
fn time_of(value: &Value) -> Option<u64> {
    crate::export::parse_time(value.as_str()?).ok()
}

/// A change or command the file has asked for and not yet confirmed.
#[derive(Debug)]
enum Asked {
    Run(usize),
    Files(Vec<(String, Change)>),
    Step(String),
}

/// Collects one [`Session`] from its lines.
struct Builder {
    session: Session,
    want: Want,
    /// Calls waiting for their result, by the agent's id for them.
    asked: HashMap<String, Asked>,
    /// Plan steps by the agent's own id, for agents that update one at a time.
    step_ids: HashMap<String, usize>,
    /// Commands dropped from the front of the list.
    dropped: usize,
    /// The person named the session.
    named: bool,
    /// The line that describes the session has been read.
    met: bool,
    /// The running token total at the last count.
    counted: Tokens,
}

impl Builder {
    fn new(agent: AgentKind, want: Want) -> Self {
        Builder {
            session: Session::new(agent),
            want,
            asked: HashMap::new(),
            step_ids: HashMap::new(),
            dropped: 0,
            named: false,
            met: false,
            counted: Tokens::default(),
        }
    }

    fn task(&mut self, text: &str) {
        if !self.named && self.session.task.is_empty() {
            self.session.task = kept(text.trim());
        }
    }

    fn said(&mut self, text: &str) {
        if !text.trim().is_empty() {
            self.session.last_said = kept(text.trim());
        }
    }

    /// A command; `call` ties its result to it.
    fn run(&mut self, call: &str, text: &str, ok: Option<bool>) {
        if let Some(Asked::Run(at)) = self.asked.get(call) {
            let at = at.checked_sub(self.dropped);
            if let Some(run) = at.and_then(|at| self.session.runs.get_mut(at)) {
                run.text = kept(text);
                run.ok = ok.or(run.ok);
                return;
            }
        }
        if self.session.runs.len() == MAX_RUNS {
            self.session.runs.remove(0);
            self.dropped += 1;
        }
        self.asked.insert(
            call.to_owned(),
            Asked::Run(self.dropped + self.session.runs.len()),
        );
        self.session.runs.push(Run {
            text: kept(text),
            ok,
        });
    }

    /// A command that turned out to be something else.
    fn forget_run(&mut self, call: &str) {
        if let Some(Asked::Run(at)) = self.asked.remove(call) {
            if at >= self.dropped && at + 1 == self.dropped + self.session.runs.len() {
                self.session.runs.pop();
            }
        }
    }

    fn file(&mut self, path: &str, change: Change) {
        if path.is_empty() {
            return;
        }
        let path = kept(path);
        if let Some(known) = self.session.files.get_mut(&path) {
            // A file made in this session stays new however often it changes.
            if !(*known == Change::Added && change == Change::Modified) {
                *known = change;
            }
        } else if self.session.files.len() < MAX_FILES {
            self.session.files.insert(path, change);
        }
    }

    /// The result of `call` arrived; `ok` is `None` when it does not say.
    fn result(&mut self, call: &str, ok: Option<bool>) {
        match self.asked.remove(call) {
            Some(Asked::Run(at)) => {
                let at = at.checked_sub(self.dropped);
                if let Some(run) = at.and_then(|at| self.session.runs.get_mut(at)) {
                    run.ok = ok.or(run.ok);
                }
            }
            Some(Asked::Files(files)) if ok != Some(false) => {
                for (path, change) in files {
                    self.file(&path, change);
                }
            }
            _ => {}
        }
    }

    fn step(&mut self, text: &str, progress: Progress) {
        if self.session.plan.len() < MAX_STEPS && !text.is_empty() {
            self.session.plan.push(Step {
                text: kept(text),
                progress,
            });
        }
    }

    fn finish(self) -> Session {
        let mut session = self.session;
        session.earlier_runs = self.dropped;
        session.plan.retain(|step| !step.text.is_empty());
        session
    }
}

fn progress_of(status: &str) -> Progress {
    match status {
        "completed" => Progress::Done,
        "in_progress" | "inProgress" => Progress::Working,
        _ => Progress::Waiting,
    }
}

/// Tokens and the latest limits of many sessions.
#[derive(Clone, Debug, Default)]
pub struct Spending {
    spent: HashMap<String, (AgentKind, u64, Tokens)>,
    pub limits: BTreeMap<AgentKind, Limits>,
}

impl Spending {
    pub fn add(&mut self, session: &Session) {
        for (key, (at, tokens)) in &session.spent {
            self.spent
                .insert(key.clone(), (session.agent, *at, *tokens));
        }
        if let Some(limits) = &session.limits {
            let newer = self
                .limits
                .get(&session.agent)
                .is_none_or(|known| known.seen_ms < limits.seen_ms);
            if newer {
                self.limits.insert(session.agent, limits.clone());
            }
        }
    }

    /// What `agent` used at or after `since_ms`.
    pub fn since(&self, agent: AgentKind, since_ms: u64) -> Tokens {
        let mut total = Tokens::default();
        for (kind, at, tokens) in self.spent.values() {
            if *kind == agent && *at >= since_ms {
                total.add(*tokens);
            }
        }
        total
    }
}

#[cfg(test)]
mod tests;
