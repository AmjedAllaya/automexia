//! Past sessions and token use as plain text.
//!
//! Every string from a session file passes [`sanitize`] here.

use super::{Change, Progress, Session, Spending, Tokens};
use crate::agent::AgentKind;
use crate::board::sanitize;

const DAY_MS: u64 = 24 * 60 * 60 * 1000;
/// Characters of the end of a session id that the list shows.
const SHORT_ID: usize = 8;
/// Changed files and commands a session page shows.
const SHOWN_FILES: usize = 30;
const SHOWN_RUNS: usize = 20;

/// The end of an id, which is where ids differ.
pub fn short_id(id: &str) -> String {
    let skip = id.chars().count().saturating_sub(SHORT_ID);
    sanitize(&id.chars().skip(skip).collect::<String>(), SHORT_ID)
}

fn ago(then_ms: u64, now_ms: u64) -> String {
    let seconds = now_ms.saturating_sub(then_ms) / 1000;
    match seconds {
        0..=59 => "just now".to_owned(),
        60..=3599 => format!("{} min ago", seconds / 60),
        3600..=86_399 => format!("{} h ago", seconds / 3600),
        _ => format!("{} d ago", seconds / 86_400),
    }
}

fn until(then_ms: u64, now_ms: u64) -> String {
    let minutes = then_ms.saturating_sub(now_ms).div_ceil(60_000);
    match minutes {
        0..=59 => format!("{minutes} min"),
        60..=2879 => format!("{} h", minutes / 60),
        _ => format!("{} d", minutes / 1440),
    }
}

/// `950`, `2.6k`, `1.2M`.
pub fn count(tokens: u64) -> String {
    let scaled = |unit: u64, letter: char| {
        let tenths = tokens / (unit / 10);
        if tenths < 100 {
            format!("{}.{}{letter}", tenths / 10, tenths % 10)
        } else {
            format!("{}{letter}", tenths / 10)
        }
    };
    match tokens {
        0..=999 => tokens.to_string(),
        1_000..=999_999 => scaled(1_000, 'k'),
        1_000_000..=999_999_999 => scaled(1_000_000, 'M'),
        _ => scaled(1_000_000_000, 'B'),
    }
}

fn spent(tokens: Tokens) -> String {
    format!(
        "{} new, {} from cache, {} out",
        count(tokens.fresh),
        count(tokens.cached),
        count(tokens.output)
    )
}

/// The name of a folder's last part, whichever system wrote it.
fn leaf(folder: &str) -> &str {
    folder
        .rsplit(['/', '\\'])
        .find(|part| !part.is_empty())
        .unwrap_or(folder)
}

/// One line a session, newest first, fitted to `width` columns.
pub fn list(sessions: &[Session], now_ms: u64, width: usize) -> String {
    let mut out = format!(
        "{:8}  {:11}  {:11}  {:>6}  {:14}  Task\n",
        "Session", "Agent", "Last used", "Tokens", "Folder"
    );
    // The columns before the task, and the gaps.
    let taken = 8 + 11 + 11 + 6 + 14 + 10;
    let room = width.saturating_sub(taken).max(24);
    for session in sessions {
        out.push_str(&format!(
            "{:8}  {:11}  {:11}  {:>6}  {:14}  {}\n",
            short_id(&session.id),
            session.agent.display_name(),
            ago(session.modified_ms, now_ms),
            count(session.tokens().total()),
            sanitize(leaf(&session.folder), 13),
            sanitize(session.task.lines().next().unwrap_or_default(), room - 1),
        ));
    }
    out
}

/// Everything known about one session.
pub fn page(session: &Session, now_ms: u64, width: usize) -> String {
    let room = width.saturating_sub(10).max(30);
    let mut out = format!(
        "{} session {}, last used {}\n",
        session.agent.display_name(),
        short_id(&session.id),
        ago(session.modified_ms, now_ms)
    );
    let folder = sanitize(&session.folder, 200);
    if session.branch.is_empty() {
        out.push_str(&format!("Folder   {folder}\n"));
    } else {
        let branch = sanitize(&session.branch, 80);
        out.push_str(&format!("Folder   {folder} (branch {branch})\n"));
    }
    out.push_str(&format!("Task     {}\n", sanitize(&session.task, room * 3)));
    if !session.plan.is_empty() {
        out.push_str("\nPlan\n");
        for step in &session.plan {
            let mark = match step.progress {
                Progress::Done => '✓',
                Progress::Working => '●',
                Progress::Waiting => '○',
            };
            out.push_str(&format!("  {mark} {}\n", sanitize(&step.text, room)));
        }
    }
    if !session.files.is_empty() {
        out.push_str("\nChanged files\n");
        for (path, change) in session.files.iter().take(SHOWN_FILES) {
            let mark = match change {
                Change::Added => 'A',
                Change::Modified => 'M',
                Change::Deleted => 'D',
            };
            let path = inside(path, &session.folder);
            out.push_str(&format!("  {mark} {}\n", sanitize(path, room)));
        }
        more(&mut out, session.files.len(), SHOWN_FILES, "more files");
    }
    if !session.runs.is_empty() {
        out.push_str("\nCommands\n");
        let earlier =
            session.earlier_runs + session.runs.len().saturating_sub(SHOWN_RUNS);
        if earlier > 0 {
            out.push_str(&format!("  {earlier} earlier commands\n"));
        }
        let from = session.runs.len().saturating_sub(SHOWN_RUNS);
        for run in &session.runs[from..] {
            let mark = match run.ok {
                Some(true) => '✓',
                Some(false) => '✗',
                None => '·',
            };
            out.push_str(&format!("  {mark} {}\n", sanitize(&run.text, room)));
        }
    }
    if !session.last_said.is_empty() {
        out.push_str("\nLast message\n");
        for line in session.last_said.lines().take(6) {
            out.push_str(&format!("  {}\n", sanitize(line, room)));
        }
    }
    out.push_str(&format!("\nTokens   {}\n", spent(session.tokens())));
    let resume = match session.agent {
        AgentKind::ClaudeCode => Some("claude --resume"),
        AgentKind::Codex => Some("codex resume"),
        AgentKind::QwenCode | AgentKind::Copilot => None,
    };
    // An id is only offered for pasting when it cannot be anything else.
    let plain = session
        .id
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-');
    if let Some(resume) =
        resume.filter(|_| plain && !session.id.is_empty() && !session.helper)
    {
        out.push_str(&format!(
            "Continue it from that folder with: {resume} {}\n",
            session.id
        ));
    }
    out
}

fn more(out: &mut String, total: usize, shown: usize, what: &str) {
    if total > shown {
        out.push_str(&format!("  {} {what}\n", total - shown));
    }
}

/// `path` without the session's folder in front of it.
fn inside<'a>(path: &'a str, folder: &str) -> &'a str {
    path.strip_prefix(folder)
        .filter(|_| !folder.is_empty())
        .and_then(|rest| rest.strip_prefix(['/', '\\']))
        .unwrap_or(path)
}

fn window(minutes: u64) -> String {
    match minutes {
        0 => "Current window".to_owned(),
        10_080 => "Weekly window".to_owned(),
        _ if minutes.is_multiple_of(1440) => format!("{}-day window", minutes / 1440),
        _ if minutes.is_multiple_of(60) => format!("{}-hour window", minutes / 60),
        _ => format!("{minutes}-minute window"),
    }
}

/// Token use over the last day and week, and the limits agents recorded.
/// `agents` lists each agent asked about with its sessions of the last week.
pub fn usage(spending: &Spending, agents: &[(AgentKind, usize)], now_ms: u64) -> String {
    let mut out =
        "Tokens in the sessions saved on this computer (new + from cache + out)\n\n"
            .to_owned();
    out.push_str(&format!(
        "{:12}  {:>24}  {:>24}  Sessions\n",
        "", "Last 24 hours", "Last 7 days"
    ));
    let cell = |tokens: Tokens| {
        format!(
            "{} + {} + {}",
            count(tokens.fresh),
            count(tokens.cached),
            count(tokens.output)
        )
    };
    for &(agent, sessions) in agents {
        let day = spending.since(agent, now_ms.saturating_sub(DAY_MS));
        let week = spending.since(agent, now_ms.saturating_sub(7 * DAY_MS));
        out.push_str(&format!(
            "{:12}  {:>24}  {:>24}  {sessions}\n",
            agent.display_name(),
            cell(day),
            cell(week)
        ));
    }
    for &(agent, _) in agents {
        let name = agent.display_name();
        match spending.limits.get(&agent) {
            Some(limits) => {
                out.push_str(&format!(
                    "\n{name} limits, as recorded {}\n",
                    ago(limits.seen_ms, now_ms)
                ));
                for limit in &limits.windows {
                    let state = match limit.resets_ms {
                        Some(at) if at <= now_ms => "has started again since".to_owned(),
                        resets => {
                            let used = limit.used_percent.clamp(0.0, 100.0);
                            let resets = resets.map_or_else(String::new, |at| {
                                format!(", starts again in {}", until(at, now_ms))
                            });
                            format!("{used:.0}% used{resets}")
                        }
                    };
                    out.push_str(&format!(
                        "  {:16}  {state}\n",
                        window(limit.window_minutes)
                    ));
                }
            }
            None if agent == AgentKind::ClaudeCode => {
                out.push_str(&format!(
                    "\n{name} does not save its limits on this computer; type /usage in it.\n"
                ));
            }
            None => {
                out.push_str(&format!("\n{name} recorded no limits this week.\n"));
            }
        }
    }
    out
}
