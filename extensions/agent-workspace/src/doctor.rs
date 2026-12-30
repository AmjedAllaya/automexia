//! `automexia agent doctor`: why does it not work, and what do I do about it?
//!
//! The agent workspace has several moving parts that live in different places
//! (configuration, a board process, a spool folder, each agent's hook file, a
//! rule file, an audit log, an optional managed policy). When one is missing
//! the usual symptom is silence: the hook stays quiet by design and the agent
//! carries on. A person cannot tell "all is well" from "nothing is connected".
//!
//! The doctor separates the two jobs:
//!
//! * [`Facts`] is what was found. A few `gather_*` helpers collect facts from
//!   explicit paths; the application decides which paths.
//! * [`diagnose`] turns facts into a [`Report`]. It is pure, so every
//!   combination is tested without touching a disk.
//!
//! The doctor changes nothing except a short-lived probe file inside the
//! spool folder, and it treats every optional piece (an agent that is not
//! installed, no Git, no managed policy) as a note, not a failure.

use std::ffi::OsStr;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::agent::AgentKind;
use crate::audit::{verify_log, LogReport};
use crate::board::sanitize;
use crate::installer;
use crate::managed::{Managed, Protection};
use crate::policy::RuleSet;

/// Largest settings or rule file the doctor reads.
const MAX_READ_BYTES: u64 = 4 * 1024 * 1024;

/// How much a finding matters. Order matters: later is worse.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    /// Works as intended.
    Ok,
    /// Worth knowing; nothing to fix.
    Info,
    /// Probably not what you want.
    Warn,
    /// Broken.
    Fail,
}

impl Severity {
    pub const fn label(self) -> &'static str {
        match self {
            Severity::Ok => "ok",
            Severity::Info => "note",
            Severity::Warn => "warning",
            Severity::Fail => "FAILED",
        }
    }
}

/// One finding.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Check {
    /// Stable name, for scripts: `hooks.claude-code`, `rules`, `audit`.
    pub id: String,
    pub severity: Severity,
    pub title: String,
    pub detail: String,
    /// What to do about it, as a command or a setting.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fix: Option<String>,
}

/// Everything the doctor found.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize)]
pub struct Report {
    pub checks: Vec<Check>,
}

impl Report {
    pub fn worst(&self) -> Severity {
        self.checks
            .iter()
            .map(|check| check.severity)
            .max()
            .unwrap_or(Severity::Ok)
    }

    pub fn has_failures(&self) -> bool {
        self.worst() == Severity::Fail
    }

    pub fn count(&self, severity: Severity) -> usize {
        self.checks
            .iter()
            .filter(|c| c.severity == severity)
            .count()
    }

    /// Plain text, with each state spelled out in words.
    pub fn render(&self, width: usize) -> String {
        let width = width.clamp(40, 200);
        let mut text = String::new();
        for check in &self.checks {
            text.push_str(&format!(
                "[{}] {}\n",
                check.severity.label(),
                sanitize(&check.title, width)
            ));
            if !check.detail.is_empty() {
                for line in wrap(&sanitize(&check.detail, 600), width.saturating_sub(6)) {
                    text.push_str(&format!("      {line}\n"));
                }
            }
            if let Some(fix) = &check.fix {
                text.push_str(&format!("      To fix: {}\n", sanitize(fix, width)));
            }
        }
        text.push_str(&format!(
            "\n{} checks: {} ok, {} notes, {} warnings, {} failed.\n",
            self.checks.len(),
            self.count(Severity::Ok),
            self.count(Severity::Info),
            self.count(Severity::Warn),
            self.count(Severity::Fail),
        ));
        text
    }

    /// Machine-readable form of the report.
    pub fn to_json(&self) -> String {
        // A struct of strings and enums always serializes.
        serde_json::to_string_pretty(self).unwrap_or_default()
    }
}

fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut lines = Vec::new();
    let mut line = String::new();
    for word in text.split_whitespace() {
        if !line.is_empty() && line.chars().count() + 1 + word.chars().count() > width {
            lines.push(std::mem::take(&mut line));
        }
        if !line.is_empty() {
            line.push(' ');
        }
        line.push_str(word);
    }
    if !line.is_empty() {
        lines.push(line);
    }
    lines
}

// ---------------------------------------------------------------------------
// Facts
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum BoardFact {
    Running {
        pid: u32,
    },
    /// An Automexia window answers approvals.
    Window {
        pid: u32,
    },
    NotRunning,
    /// No folder for the spool could be chosen on this machine.
    NoStateDirectory,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SpoolFact {
    Writable,
    /// The folder does not exist yet; the board creates it.
    NotCreatedYet,
    NotWritable(String),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SettingsFact {
    /// The agent's settings location could not be worked out.
    NoPath,
    Missing,
    Unreadable(String),
    Text(String),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AgentFacts {
    pub kind: AgentKind,
    pub settings_path: Option<PathBuf>,
    pub settings: SettingsFact,
    /// Where the agent's program was found on the search path.
    pub executable: Option<PathBuf>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RulesFact {
    NoPath,
    Absent(PathBuf),
    Unreadable(String),
    Text { path: PathBuf, text: String },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum AuditFact {
    NoPath,
    /// No log yet: nothing has been recorded.
    Absent,
    Verified(LogReport),
    Broken(String),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum GitFact {
    Installed(String),
    Missing,
}

#[derive(Debug)]
pub struct ManagedFact {
    pub dir: PathBuf,
    pub managed: Managed,
}

/// What was found on this machine.
#[derive(Debug)]
pub struct Facts {
    /// Whether the workspace is on (the extension switch, else `[agents]
    /// enabled`), or `None` when the configuration could not be read.
    pub config_enabled: Option<bool>,
    /// Whether this terminal is a pane Automexia started for agents.
    pub in_agent_pane: bool,
    pub board: BoardFact,
    pub spool: SpoolFact,
    pub agents: Vec<AgentFacts>,
    pub rules: RulesFact,
    pub managed: Option<ManagedFact>,
    pub audit: AuditFact,
    pub git: GitFact,
}

// ---------------------------------------------------------------------------
// Gathering
// ---------------------------------------------------------------------------

/// Read a text file of bounded size. `Ok(None)` means it does not exist.
pub fn read_text(path: &Path) -> Result<Option<String>, String> {
    match fs::metadata(path) {
        Ok(meta) if !meta.is_file() => {
            Err(format!("{} is not a regular file", path.display()))
        }
        Ok(meta) if meta.len() > MAX_READ_BYTES => Err(format!(
            "{} is larger than {MAX_READ_BYTES} bytes",
            path.display()
        )),
        Ok(_) => fs::read_to_string(path)
            .map(Some)
            .map_err(|error| format!("cannot read {}: {error}", path.display())),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(format!("cannot read {}: {error}", path.display())),
    }
}

pub fn gather_settings(path: Option<&Path>) -> SettingsFact {
    let Some(path) = path else {
        return SettingsFact::NoPath;
    };
    match read_text(path) {
        Ok(None) => SettingsFact::Missing,
        Ok(Some(text)) => SettingsFact::Text(text),
        Err(why) => SettingsFact::Unreadable(why),
    }
}

pub fn gather_rules(path: Option<&Path>) -> RulesFact {
    let Some(path) = path else {
        return RulesFact::NoPath;
    };
    match read_text(path) {
        Ok(None) => RulesFact::Absent(path.to_owned()),
        Ok(Some(text)) => RulesFact::Text {
            path: path.to_owned(),
            text,
        },
        Err(why) => RulesFact::Unreadable(why),
    }
}

pub fn gather_audit(path: Option<&Path>) -> AuditFact {
    let Some(path) = path else {
        return AuditFact::NoPath;
    };
    match verify_log(path) {
        Ok(report) if report.records == 0 => AuditFact::Absent,
        Ok(report) => AuditFact::Verified(report),
        Err(error) => AuditFact::Broken(error.to_string()),
    }
}

/// Whether a file can be created in the spool folder.
pub fn gather_spool(dir: &Path) -> SpoolFact {
    if !dir.exists() {
        return SpoolFact::NotCreatedYet;
    }
    let probe = dir.join(format!(".doctor-probe-{}", std::process::id()));
    let result = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&probe)
        .and_then(|mut file| file.write_all(b"ok"));
    let _ = fs::remove_file(&probe);
    match result {
        Ok(()) => SpoolFact::Writable,
        Err(error) => SpoolFact::NotWritable(error.to_string()),
    }
}

/// The names to try for `program` in each folder. On Windows a program may
/// carry any of the `extensions` (`.EXE`, `.CMD`); elsewhere there are none.
fn candidate_names(program: &str, extensions: &[&str]) -> Vec<String> {
    let mut names = vec![program.to_owned()];
    if Path::new(program).extension().is_none() {
        names.extend(extensions.iter().map(|ext| {
            let ext = ext.trim();
            if ext.starts_with('.') {
                format!("{program}{ext}")
            } else {
                format!("{program}.{ext}")
            }
        }));
    }
    names
}

#[cfg(unix)]
fn is_runnable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    fs::metadata(path)
        .is_ok_and(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
}

#[cfg(not(unix))]
fn is_runnable(path: &Path) -> bool {
    fs::metadata(path).is_ok_and(|meta| meta.is_file())
}

/// Find a program the way a shell would, on an explicit search path.
pub fn find_executable(
    program: &str,
    search_path: &OsStr,
    extensions: &[&str],
) -> Option<PathBuf> {
    if program.is_empty() || program.contains(['/', '\\']) {
        return None;
    }
    let names = candidate_names(program, extensions);
    std::env::split_paths(search_path)
        .filter(|dir| !dir.as_os_str().is_empty())
        .flat_map(|dir| names.iter().map(move |name| dir.join(name)))
        .find(|candidate| is_runnable(candidate))
}

/// The program an agent is started with.
pub fn executable_name(kind: AgentKind) -> &'static str {
    match kind {
        AgentKind::ClaudeCode => "claude",
        AgentKind::Codex => "codex",
        AgentKind::QwenCode => "qwen",
        AgentKind::Copilot => "copilot",
    }
}

// ---------------------------------------------------------------------------
// Diagnosis
// ---------------------------------------------------------------------------

fn check(
    id: impl Into<String>,
    severity: Severity,
    title: impl Into<String>,
    detail: impl Into<String>,
    fix: Option<&str>,
) -> Check {
    Check {
        id: id.into(),
        severity,
        title: title.into(),
        detail: detail.into(),
        fix: fix.map(str::to_owned),
    }
}

/// Turn what was found into findings, most basic first.
pub fn diagnose(facts: &Facts) -> Report {
    let mut checks = Vec::new();
    let enabled = facts.config_enabled == Some(true);

    checks.push(match facts.config_enabled {
        Some(true) => check(
            "config",
            Severity::Ok,
            "The agent workspace is turned on.",
            "",
            None,
        ),
        Some(false) => check(
            "config",
            Severity::Info,
            "The agent workspace is turned off.",
            "Panes get no agent identity and hooks stay silent, so agents behave as they always did. This is the default.",
            Some("turn it on from Extensions in the command palette, or set `[agents] enabled = true` in your Automexia configuration, then open a new pane"),
        ),
        None => check(
            "config",
            Severity::Warn,
            "Your Automexia configuration could not be read.",
            "Whether the agent workspace is on is unknown. Other checks below still ran.",
            Some("run `automexia --help` to see where the configuration lives, and fix any error it reports"),
        ),
    });

    checks.push(match &facts.board {
        BoardFact::Running { pid } => check(
            "board",
            Severity::Ok,
            "A board is running.",
            format!("Process {pid} answers approvals."),
            None,
        ),
        BoardFact::Window { pid } => check(
            "board",
            Severity::Ok,
            "The Automexia window answers approvals.",
            format!("Process {pid} shows each request as a card."),
            None,
        ),
        BoardFact::NotRunning if enabled => check(
            "board",
            Severity::Warn,
            "No board is running.",
            "Without an Automexia window or a board, hooks stay silent, so agents ask in their own prompts and Automexia records nothing.",
            Some("open Automexia (keep `cards` on), or run `automexia agent board` in a pane of its own"),
        ),
        BoardFact::NotRunning => check(
            "board",
            Severity::Info,
            "No board is running.",
            "That is expected while the agent workspace is off.",
            Some("run `automexia agent board` once the workspace is on"),
        ),
        BoardFact::NoStateDirectory => check(
            "board",
            Severity::Warn,
            "This machine has no usable folder for Automexia's runtime state.",
            "The board and hooks need one to talk to each other.",
            Some("pass --spool to the board, or set AUTOMEXIA_CONFIG_HOME to a folder you own"),
        ),
    });

    checks.push(match &facts.spool {
        SpoolFact::Writable => check(
            "spool",
            Severity::Ok,
            "The folder hooks write to is writable.",
            "",
            None,
        ),
        SpoolFact::NotCreatedYet => check(
            "spool",
            Severity::Info,
            "The folder hooks write to does not exist yet.",
            "The board creates it when it starts.",
            None,
        ),
        SpoolFact::NotWritable(why) => check(
            "spool",
            Severity::Fail,
            "Hooks cannot write to their folder.",
            format!("Without it no approval can reach the board: {why}."),
            Some("check the permissions of the folder `automexia agent status` reports, or point the board at another one with --spool"),
        ),
    });

    if enabled {
        checks.push(if facts.in_agent_pane {
            check(
                "pane",
                Severity::Ok,
                "This terminal is an agent pane.",
                "Agents started here report to the board.",
                None,
            )
        } else {
            check(
                "pane",
                Severity::Info,
                "This terminal is not an agent pane.",
                "Agents started here stay unseen, because only panes Automexia opens with the workspace on carry the identity hooks need. Run the doctor from a new pane to check that one.",
                None,
            )
        });
    }

    for agent in &facts.agents {
        agent_checks(&mut checks, agent, enabled);
    }

    rules_checks(&mut checks, &facts.rules);

    if let Some(managed) = &facts.managed {
        managed_check(&mut checks, managed);
    }

    checks.push(match &facts.audit {
        AuditFact::NoPath => check(
            "audit",
            Severity::Warn,
            "No place for the audit log could be chosen.",
            "",
            Some("pass --audit-log to the board"),
        ),
        AuditFact::Absent => check(
            "audit",
            Severity::Info,
            "The audit log is empty.",
            "Nothing has been recorded yet.",
            None,
        ),
        AuditFact::Verified(report) => check(
            "audit",
            Severity::Ok,
            "The audit log verifies.",
            format!(
                "{} records in {} file(s); the chain has not been changed, reordered or cut.",
                report.records, report.files
            ),
            None,
        ),
        AuditFact::Broken(why) => check(
            "audit",
            Severity::Fail,
            "The audit log does not verify.",
            format!("{why}. Records may have been edited, removed or reordered."),
            Some("keep a copy of the folder as evidence; the board will not append to a broken log"),
        ),
    });

    checks.push(match &facts.git {
        GitFact::Installed(version) => check(
            "git",
            Severity::Ok,
            "Git is installed.",
            format!("{version}. `automexia agent worktree` can give each agent its own checkout."),
            None,
        ),
        GitFact::Missing => check(
            "git",
            Severity::Info,
            "Git was not found.",
            "Only `automexia agent worktree` needs it. Everything else works without Git.",
            None,
        ),
    });

    Report { checks }
}

fn agent_checks(checks: &mut Vec<Check>, agent: &AgentFacts, enabled: bool) {
    let id = agent.kind.id();
    let name = agent.kind.display_name();
    checks.push(match &agent.executable {
        Some(path) => check(
            format!("program.{id}"),
            Severity::Ok,
            format!("{name} is installed."),
            format!("Found at {}.", path.display()),
            None,
        ),
        None => check(
            format!("program.{id}"),
            Severity::Info,
            format!("{name} was not found on the search path."),
            "Ignore this if you do not use it, or if it is installed somewhere this shell does not look.",
            None,
        ),
    });

    let install = format!("run `automexia agent hooks install --agent {id}`");
    let wants_hooks = agent.executable.is_some() && enabled;
    let not_connected = |detail: &str| {
        check(
            format!("hooks.{id}"),
            if wants_hooks {
                Severity::Warn
            } else {
                Severity::Info
            },
            format!("{name} is not connected."),
            detail,
            Some(&install),
        )
    };
    checks.push(match &agent.settings {
        SettingsFact::NoPath => check(
            format!("hooks.{id}"),
            Severity::Warn,
            format!("Where {name} keeps its hooks could not be worked out."),
            "No home folder was found.",
            Some(&format!(
                "pass --settings-file to `automexia agent hooks install --agent {id}`"
            )),
        ),
        SettingsFact::Unreadable(why) => check(
            format!("hooks.{id}"),
            Severity::Warn,
            format!("{name}'s settings file could not be read."),
            why.clone(),
            None,
        ),
        SettingsFact::Missing => not_connected(&format!(
            "{name} has no settings file, so it has no Automexia hooks."
        )),
        SettingsFact::Text(text) => match installer::status(Some(text), agent.kind) {
            Err(error) => check(
                format!("hooks.{id}"),
                Severity::Fail,
                format!("{name}'s settings file cannot be edited safely."),
                format!("{error}. Automexia leaves such a file alone."),
                Some("fix the file by hand, then run the install command again"),
            ),
            Ok(events) => {
                let missing: Vec<&str> = events
                    .iter()
                    .filter(|(_, present)| !present)
                    .map(|(event, _)| *event)
                    .collect();
                if missing.len() == events.len() {
                    not_connected("The settings file has no Automexia hooks.")
                } else if missing.is_empty() {
                    check(
                        format!("hooks.{id}"),
                        Severity::Ok,
                        format!("{name} is connected."),
                        format!("All {} hooks are installed.", events.len()),
                        None,
                    )
                } else {
                    check(
                        format!("hooks.{id}"),
                        Severity::Warn,
                        format!("{name} is only partly connected."),
                        format!("Missing: {}.", missing.join(", ")),
                        Some(&install),
                    )
                }
            }
        },
    });
}

fn rules_checks(checks: &mut Vec<Check>, rules: &RulesFact) {
    match rules {
        RulesFact::NoPath => checks.push(check(
            "rules",
            Severity::Warn,
            "No place for the rule file could be chosen.",
            "",
            Some("pass --rules to the board"),
        )),
        RulesFact::Absent(path) => checks.push(check(
            "rules",
            Severity::Info,
            "There is no rule file.",
            format!(
                "Without {} every request becomes an approval card.",
                path.display()
            ),
            Some("run `automexia agent rules init` for a commented starting point"),
        )),
        RulesFact::Unreadable(why) => checks.push(check(
            "rules",
            Severity::Fail,
            "The rule file could not be read.",
            why.clone(),
            None,
        )),
        RulesFact::Text { path, text } => match RuleSet::parse(text) {
            Err(error) => checks.push(check(
                "rules",
                Severity::Fail,
                "The rule file is not valid.",
                format!(
                    "{}: {error}. A running board keeps its previous rules; a new board starts with none and asks about everything.",
                    path.display()
                ),
                Some("fix it, then run `automexia agent rules check`"),
            )),
            Ok(set) => {
                let summary = set.summary();
                checks.push(check(
                    "rules",
                    Severity::Ok,
                    "The rule file is valid.",
                    format!(
                        "{} rules ({} allow, {} ask, {} deny). When none applies: {}.",
                        summary.rules, summary.allow, summary.ask, summary.deny, summary.default
                    ),
                    None,
                ));
                for note in set.notes() {
                    checks.push(check(
                        match &note.rule {
                            Some(rule) => format!("rules.note.{rule}"),
                            None => "rules.note".to_owned(),
                        },
                        Severity::Warn,
                        match &note.rule {
                            Some(rule) => format!("Rule `{rule}` is broad."),
                            None => "The rule file has no deny rule.".to_owned(),
                        },
                        note.message,
                        None,
                    ));
                }
            }
        },
    }
}

fn managed_check(checks: &mut Vec<Check>, fact: &ManagedFact) {
    let folder = fact.dir.display();
    match &fact.managed {
        Managed::NotConfigured => {}
        Managed::Enforced(policy) => {
            let advisory = !matches!(policy.protection, Protection::Protected);
            checks.push(check(
                "managed",
                if matches!(policy.protection, Protection::Weak(_)) {
                    Severity::Warn
                } else {
                    Severity::Ok
                },
                "A managed policy is in force.",
                format!("{folder}: {}.", fact.managed.describe()),
                advisory.then_some(
                    "make the folder owned by an administrator and writable only by them",
                ),
            ));
        }
        Managed::Untrusted(why) => checks.push(check(
            "managed",
            Severity::Fail,
            "A managed policy is present but cannot be trusted.",
            format!(
                "{folder}: {why}. Until it is fixed every call asks, whatever your own rules allow."
            ),
            Some("ask the administrator to re-sign it with `automexia agent policy sign`"),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapter::adapter_for;
    use crate::installer::CommandStyle;

    fn healthy_settings(kind: AgentKind) -> String {
        installer::plan_install(None, kind, CommandStyle::Posix)
            .unwrap()
            .new_text
            .unwrap()
    }

    fn healthy() -> Facts {
        Facts {
            config_enabled: Some(true),
            in_agent_pane: true,
            board: BoardFact::Running { pid: 7 },
            spool: SpoolFact::Writable,
            agents: AgentKind::ALL
                .iter()
                .map(|kind| AgentFacts {
                    kind: *kind,
                    settings_path: Some(PathBuf::from("/h/settings.json")),
                    settings: SettingsFact::Text(healthy_settings(*kind)),
                    executable: Some(PathBuf::from("/usr/bin/agent")),
                })
                .collect(),
            rules: RulesFact::Text {
                path: PathBuf::from("/h/rules.toml"),
                text: "version = 1\n[[rule]]\naction = \"deny\"\ntool = \"Bash\"\ncommand = \"rm -rf\"\n".into(),
            },
            managed: None,
            audit: AuditFact::Verified(LogReport {
                files: 1,
                records: 5,
                last_hash: "x".into(),
            }),
            git: GitFact::Installed("git version 2.43.0".into()),
        }
    }

    fn find<'a>(report: &'a Report, id: &str) -> &'a Check {
        report
            .checks
            .iter()
            .find(|check| check.id == id)
            .unwrap_or_else(|| panic!("no check {id}: {:?}", report.checks))
    }

    #[test]
    fn a_healthy_setup_has_nothing_to_fix() {
        let report = diagnose(&healthy());
        assert_eq!(report.worst(), Severity::Ok, "{}", report.render(100));
        assert!(!report.has_failures());
        assert!(report.render(100).contains("0 warnings, 0 failed"));
    }

    #[test]
    fn a_disabled_workspace_is_a_note_not_a_problem() {
        let mut facts = healthy();
        facts.config_enabled = Some(false);
        facts.board = BoardFact::NotRunning;
        facts.in_agent_pane = false;
        let report = diagnose(&facts);
        assert_eq!(find(&report, "config").severity, Severity::Info);
        assert_eq!(find(&report, "board").severity, Severity::Info);
        assert!(report.checks.iter().all(|c| c.id != "pane"));
        assert!(find(&report, "config")
            .fix
            .as_deref()
            .unwrap()
            .contains("enabled = true"));
    }

    #[test]
    fn an_enabled_workspace_without_a_board_warns() {
        let mut facts = healthy();
        facts.board = BoardFact::NotRunning;
        let report = diagnose(&facts);
        let board = find(&report, "board");
        assert_eq!(board.severity, Severity::Warn);
        assert!(board.fix.as_deref().unwrap().contains("agent board"));
    }

    #[test]
    fn an_unreadable_config_is_a_warning() {
        let mut facts = healthy();
        facts.config_enabled = None;
        assert_eq!(find(&diagnose(&facts), "config").severity, Severity::Warn);
    }

    #[test]
    fn a_terminal_that_is_not_an_agent_pane_is_explained() {
        let mut facts = healthy();
        facts.in_agent_pane = false;
        let pane = diagnose(&facts);
        assert_eq!(find(&pane, "pane").severity, Severity::Info);
    }

    #[test]
    fn spool_problems_are_graded() {
        let mut facts = healthy();
        facts.spool = SpoolFact::NotCreatedYet;
        assert_eq!(find(&diagnose(&facts), "spool").severity, Severity::Info);
        facts.spool = SpoolFact::NotWritable("permission denied".into());
        let report = diagnose(&facts);
        assert_eq!(find(&report, "spool").severity, Severity::Fail);
        assert!(report.has_failures());
        facts.board = BoardFact::NoStateDirectory;
        assert_eq!(find(&diagnose(&facts), "board").severity, Severity::Warn);
    }

    #[test]
    fn an_installed_agent_with_no_hooks_warns_and_an_absent_agent_does_not() {
        let mut facts = healthy();
        facts.agents[0].settings = SettingsFact::Missing;
        let id = facts.agents[0].kind.id();
        let report = diagnose(&facts);
        let hooks = find(&report, &format!("hooks.{id}"));
        assert_eq!(hooks.severity, Severity::Warn);
        assert!(hooks
            .fix
            .as_deref()
            .unwrap()
            .contains(&format!("--agent {id}")));

        facts.agents[0].executable = None;
        let report = diagnose(&facts);
        assert_eq!(
            find(&report, &format!("hooks.{id}")).severity,
            Severity::Info
        );
        assert_eq!(
            find(&report, &format!("program.{id}")).severity,
            Severity::Info
        );
    }

    #[test]
    fn partly_installed_hooks_name_what_is_missing() {
        let mut facts = healthy();
        let kind = facts.agents[0].kind;
        let events = adapter_for(kind).registrations();
        assert!(
            events.len() > 1,
            "the test needs an agent with several hooks"
        );
        let full = healthy_settings(kind);
        // Remove one event's hook by dropping its key.
        let mut value: serde_json::Value = serde_json::from_str(&full).unwrap();
        value["hooks"]
            .as_object_mut()
            .unwrap()
            .remove(events[0].event);
        facts.agents[0].settings = SettingsFact::Text(value.to_string());
        let report = diagnose(&facts);
        let hooks = find(&report, &format!("hooks.{}", kind.id()));
        assert_eq!(hooks.severity, Severity::Warn);
        assert!(hooks.detail.contains(events[0].event));
    }

    #[test]
    fn a_settings_file_that_is_not_json_fails_and_is_left_alone() {
        let mut facts = healthy();
        facts.agents[0].settings = SettingsFact::Text("{ not json".into());
        let report = diagnose(&facts);
        let hooks = find(&report, &format!("hooks.{}", facts.agents[0].kind.id()));
        assert_eq!(hooks.severity, Severity::Fail);
        assert!(hooks.detail.contains("leaves such a file alone"));
    }

    #[test]
    fn settings_problems_other_than_content_warn() {
        let mut facts = healthy();
        facts.agents.truncate(2);
        facts.agents[0].settings = SettingsFact::NoPath;
        facts.agents[1].settings = SettingsFact::Unreadable("denied".into());
        let report = diagnose(&facts);
        for agent in &facts.agents {
            assert_eq!(
                find(&report, &format!("hooks.{}", agent.kind.id())).severity,
                Severity::Warn
            );
        }
    }

    #[test]
    fn rule_file_states_are_graded() {
        let mut facts = healthy();
        facts.rules = RulesFact::Absent(PathBuf::from("/h/rules.toml"));
        let report = diagnose(&facts);
        assert_eq!(find(&report, "rules").severity, Severity::Info);
        assert!(find(&report, "rules")
            .fix
            .as_deref()
            .unwrap()
            .contains("rules init"));

        facts.rules = RulesFact::Text {
            path: PathBuf::from("/h/rules.toml"),
            text: "version = 9\n".into(),
        };
        let report = diagnose(&facts);
        assert_eq!(find(&report, "rules").severity, Severity::Fail);
        assert!(find(&report, "rules")
            .detail
            .contains("keeps its previous rules"));

        facts.rules = RulesFact::Unreadable("denied".into());
        assert_eq!(find(&diagnose(&facts), "rules").severity, Severity::Fail);
        facts.rules = RulesFact::NoPath;
        assert_eq!(find(&diagnose(&facts), "rules").severity, Severity::Warn);
    }

    #[test]
    fn broad_rules_are_flagged() {
        let mut facts = healthy();
        facts.rules = RulesFact::Text {
            path: PathBuf::from("/h/rules.toml"),
            text: "version = 1\n[[rule]]\nid = \"all\"\naction = \"allow\"\ntool = \"Bash\"\n".into(),
        };
        let report = diagnose(&facts);
        assert_eq!(find(&report, "rules").severity, Severity::Ok);
        assert_eq!(find(&report, "rules.note.all").severity, Severity::Warn);
        assert_eq!(find(&report, "rules.note").severity, Severity::Warn);
    }

    #[test]
    fn audit_states_are_graded() {
        let mut facts = healthy();
        facts.audit = AuditFact::Absent;
        assert_eq!(find(&diagnose(&facts), "audit").severity, Severity::Info);
        facts.audit = AuditFact::Broken("line 3: hash mismatch".into());
        let report = diagnose(&facts);
        assert_eq!(find(&report, "audit").severity, Severity::Fail);
        assert!(find(&report, "audit").detail.contains("hash mismatch"));
        facts.audit = AuditFact::NoPath;
        assert_eq!(find(&diagnose(&facts), "audit").severity, Severity::Warn);
    }

    #[test]
    fn a_machine_without_git_loses_nothing_but_worktrees() {
        let mut facts = healthy();
        facts.git = GitFact::Missing;
        let report = diagnose(&facts);
        assert_eq!(find(&report, "git").severity, Severity::Info);
        assert_eq!(report.worst(), Severity::Info);
    }

    #[test]
    fn managed_policy_states_are_graded() {
        use crate::managed::{self, Enforced};
        use crate::policy::UserAllow;
        let mut facts = healthy();
        facts.managed = Some(ManagedFact {
            dir: PathBuf::from("/etc/automexia/agents"),
            managed: Managed::NotConfigured,
        });
        let report = diagnose(&facts);
        assert!(report.checks.iter().all(|c| c.id != "managed"));

        facts.managed = Some(ManagedFact {
            dir: PathBuf::from("/etc/automexia/agents"),
            managed: Managed::Untrusted("signature does not match".into()),
        });
        let report = diagnose(&facts);
        assert_eq!(find(&report, "managed").severity, Severity::Fail);
        assert!(find(&report, "managed").detail.contains("every call asks"));

        // A verified policy in a folder anyone can change is a warning.
        let key = ed25519_dalek::SigningKey::from_bytes(&[3; 32]);
        let policy = "version = 1\n";
        for (protection, expected) in [
            (Protection::Protected, Severity::Ok),
            (Protection::Weak("it is writable".into()), Severity::Warn),
            (Protection::Unchecked("not inspected"), Severity::Ok),
        ] {
            facts.managed = Some(ManagedFact {
                dir: PathBuf::from("/m"),
                managed: Managed::Enforced(Box::new(Enforced {
                    rules: RuleSet::parse(policy).unwrap(),
                    user_allow: UserAllow::Keep,
                    key_id: managed::key_id(&key.verifying_key()),
                    protection,
                })),
            });
            assert_eq!(find(&diagnose(&facts), "managed").severity, expected);
        }
    }

    #[test]
    fn the_report_renders_words_not_colours_and_stays_inside_the_width() {
        let mut facts = healthy();
        facts.board = BoardFact::NotRunning;
        facts.spool = SpoolFact::NotWritable("a\u{1b}[31m very long reason ".repeat(20));
        let text = diagnose(&facts).render(60);
        assert!(text.contains("[warning] No board is running."));
        assert!(text.contains("[FAILED]"));
        assert!(text.contains("To fix:"));
        assert!(!text.contains('\u{1b}'));
        for line in text
            .lines()
            .filter(|l| l.starts_with("      ") && !l.contains("To fix"))
        {
            assert!(line.chars().count() <= 60 + 2, "{line:?}");
        }
    }

    #[test]
    fn the_json_report_is_stable_for_scripts() {
        let mut facts = healthy();
        facts.audit = AuditFact::Broken("x".into());
        let json: serde_json::Value =
            serde_json::from_str(&diagnose(&facts).to_json()).unwrap();
        let audit = json["checks"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["id"] == "audit")
            .unwrap();
        assert_eq!(audit["severity"], "fail");
        assert!(audit["fix"].is_string());
        let ok = json["checks"][0].as_object().unwrap();
        assert!(!ok.contains_key("fix"));
    }

    #[test]
    fn severities_sort_from_best_to_worst() {
        assert!(Severity::Ok < Severity::Info);
        assert!(Severity::Info < Severity::Warn);
        assert!(Severity::Warn < Severity::Fail);
        assert_eq!(Report::default().worst(), Severity::Ok);
    }

    // -- gathering -----------------------------------------------------------

    #[test]
    fn files_are_read_with_bounds() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("s.json");
        assert_eq!(read_text(&file), Ok(None));
        fs::write(&file, "{}").unwrap();
        assert_eq!(read_text(&file), Ok(Some("{}".into())));
        assert!(read_text(dir.path()).is_err());
        assert_eq!(gather_settings(None), SettingsFact::NoPath);
        assert_eq!(
            gather_settings(Some(&file)),
            SettingsFact::Text("{}".into())
        );
        assert_eq!(
            gather_settings(Some(&dir.path().join("none"))),
            SettingsFact::Missing
        );
        assert!(matches!(
            gather_settings(Some(dir.path())),
            SettingsFact::Unreadable(_)
        ));
        assert_eq!(gather_rules(None), RulesFact::NoPath);
        assert!(matches!(
            gather_rules(Some(&dir.path().join("none"))),
            RulesFact::Absent(_)
        ));
        assert!(matches!(gather_rules(Some(&file)), RulesFact::Text { .. }));
    }

    #[test]
    fn the_spool_probe_leaves_nothing_behind() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            gather_spool(&dir.path().join("absent")),
            SpoolFact::NotCreatedYet
        );
        assert_eq!(gather_spool(dir.path()), SpoolFact::Writable);
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
        let file = dir.path().join("plain");
        fs::write(&file, "x").unwrap();
        assert!(matches!(gather_spool(&file), SpoolFact::NotWritable(_)));
    }

    #[test]
    fn the_audit_probe_reports_what_verification_found() {
        use crate::audit::{AuditEntry, AuditLimits, AuditSink, FileAuditLog};
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a").join("audit.jsonl");
        assert_eq!(gather_audit(None), AuditFact::NoPath);
        assert_eq!(gather_audit(Some(&path)), AuditFact::Absent);
        let mut log = FileAuditLog::open(&path, AuditLimits::default()).unwrap();
        log.append(
            AuditEntry {
                event: "decision",
                agent: "codex".into(),
                ..AuditEntry::default()
            },
            5,
        )
        .unwrap();
        drop(log);
        assert!(
            matches!(gather_audit(Some(&path)), AuditFact::Verified(r) if r.records == 1)
        );
        let text = fs::read_to_string(&path).unwrap();
        fs::write(&path, text.replace("codex", "other")).unwrap();
        assert!(matches!(gather_audit(Some(&path)), AuditFact::Broken(_)));
    }

    #[test]
    fn programs_are_found_on_an_explicit_search_path() {
        let dir = tempfile::tempdir().unwrap();
        let other = tempfile::tempdir().unwrap();
        let program = dir.path().join("claude");
        fs::write(&program, "#!/bin/sh\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
        }
        let search = std::env::join_paths([other.path(), dir.path()]).unwrap();
        assert_eq!(find_executable("claude", &search, &[]), Some(program));
        assert_eq!(find_executable("codex", &search, &[]), None);
        assert_eq!(find_executable("", &search, &[]), None);
        assert_eq!(find_executable("../claude", &search, &[]), None);
        assert_eq!(find_executable("claude", OsStr::new(""), &[]), None);
    }

    #[cfg(unix)]
    #[test]
    fn a_file_that_is_not_executable_is_not_a_program() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let program = dir.path().join("codex");
        fs::write(&program, "x").unwrap();
        fs::set_permissions(&program, fs::Permissions::from_mode(0o644)).unwrap();
        assert_eq!(find_executable("codex", dir.path().as_os_str(), &[]), None);
    }

    #[test]
    fn windows_extensions_are_tried_only_when_the_name_has_none() {
        assert_eq!(candidate_names("claude", &[]), ["claude"]);
        assert_eq!(
            candidate_names("claude", &[".EXE", "cmd"]),
            ["claude", "claude.EXE", "claude.cmd"]
        );
        assert_eq!(candidate_names("claude.exe", &[".EXE"]), ["claude.exe"]);
    }

    #[test]
    fn each_agent_has_a_program_name() {
        for kind in AgentKind::ALL {
            assert!(!executable_name(kind).is_empty());
        }
    }
}
