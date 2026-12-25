//! The rule file and the decisions it produces.
//!
//! Rules say which tool calls are allowed, blocked or need the user. The shape
//! follows the permission rules that Claude Code and Antigravity already use,
//! so no new policy language is invented. A rule file looks like this:
//!
//! ```toml
//! version = 1
//! default = "ask"            # what to do when no rule decides: ask, defer or deny
//! approval-timeout-secs = 120
//! on-timeout = "defer"       # defer or deny
//!
//! [[rule]]
//! id = "read-only-git"       # optional, shown in the audit log
//! action = "allow"           # allow, deny or ask
//! tool = "Bash"              # one pattern or a list; `*` and `?` work
//! command = ["git status", "git diff"]
//!
//! [[rule]]
//! action = "deny"
//! tool = ["Edit", "Write", "apply_patch"]
//! path = ["**/.ssh/**"]
//! reason = "Credentials are off limits."
//! ```
//!
//! Precedence is deny, then ask, then allow, then the default, whatever the
//! order of the file. A `deny` or `ask` command rule matches wherever its words
//! appear in a command, so `sudo` or `bash -c` cannot hide them. An `allow`
//! command rule must match the start of every segment of a command and never
//! applies to text the reader of [`crate::command`] flagged as complex.

use std::time::Duration;

use glob::{MatchOptions, Pattern};
use serde::Deserialize;

use crate::command::{self, Segment};
use crate::event::{ToolCall, ToolClass};

mod layering;

pub use layering::{RuleNote, RuleSummary, UserAllow};

pub const MAX_RULE_FILE_BYTES: usize = 256 * 1024;
pub const MAX_RULES: usize = 512;
const MAX_ENTRIES_PER_LIST: usize = 64;
const MAX_ENTRY_BYTES: usize = 512;
const MIN_TIMEOUT_SECS: u64 = 5;
const MAX_TIMEOUT_SECS: u64 = 540;
const DEFAULT_TIMEOUT_SECS: u64 = 120;

/// What to do with one tool call.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Decision {
    Allow,
    Deny,
    /// Put an approval card in front of the user.
    Ask,
    /// Leave the call to the agent's own prompt.
    Defer,
}

/// A decision and the reason for it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Verdict {
    pub decision: Decision,
    /// The rule that decided, or `None` when the default applied.
    pub rule: Option<String>,
    pub reason: Option<String>,
}

impl Verdict {
    fn by_default(decision: Decision) -> Self {
        Self {
            decision,
            rule: None,
            reason: None,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum RuleAction {
    Allow,
    Deny,
    Ask,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum DefaultAction {
    Ask,
    Defer,
    Deny,
}

/// What happens to an approval nobody answered.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TimeoutAction {
    Defer,
    Deny,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum OneOrMany {
    One(String),
    Many(Vec<String>),
}

impl OneOrMany {
    fn into_vec(self) -> Vec<String> {
        match self {
            OneOrMany::One(value) => vec![value],
            OneOrMany::Many(values) => values,
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
struct RawRule {
    id: Option<String>,
    action: RuleAction,
    tool: Option<OneOrMany>,
    command: Option<OneOrMany>,
    path: Option<OneOrMany>,
    reason: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
struct RawRuleFile {
    version: u32,
    default: Option<DefaultAction>,
    approval_timeout_secs: Option<u64>,
    on_timeout: Option<TimeoutAction>,
    #[serde(default)]
    rule: Vec<RawRule>,
}

#[derive(Clone, Debug)]
struct Rule {
    id: String,
    action: RuleAction,
    tools: Vec<Pattern>,
    commands: Vec<Vec<String>>,
    paths: Vec<Pattern>,
    reason: Option<String>,
}

/// The rules in force.
#[derive(Clone, Debug)]
pub struct RuleSet {
    default: DefaultAction,
    approval_timeout: Duration,
    on_timeout: TimeoutAction,
    rules: Vec<Rule>,
}

/// A rule file could not be used.
#[derive(Debug, Eq, PartialEq)]
pub struct PolicyError(String);

impl std::fmt::Display for PolicyError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl std::error::Error for PolicyError {}

fn invalid(message: impl Into<String>) -> PolicyError {
    PolicyError(message.into())
}

const MATCH: MatchOptions = MatchOptions {
    case_sensitive: true,
    require_literal_separator: true,
    require_literal_leading_dot: false,
};

impl Default for RuleSet {
    /// No rules: every call that reaches Automexia becomes an approval card.
    fn default() -> Self {
        Self {
            default: DefaultAction::Ask,
            approval_timeout: Duration::from_secs(DEFAULT_TIMEOUT_SECS),
            on_timeout: TimeoutAction::Defer,
            rules: Vec::new(),
        }
    }
}

impl RuleSet {
    /// Read a rule file. Unknown keys, oversized files and bad patterns fail.
    pub fn parse(text: &str) -> Result<Self, PolicyError> {
        if text.len() > MAX_RULE_FILE_BYTES {
            return Err(invalid(format!(
                "rule file exceeds {MAX_RULE_FILE_BYTES} bytes"
            )));
        }
        let raw: RawRuleFile = toml::from_str(text)
            .map_err(|error| invalid(format!("rule file: {error}")))?;
        if raw.version != 1 {
            return Err(invalid(format!(
                "rule file version {} is not supported; this build reads version 1",
                raw.version
            )));
        }
        if raw.rule.len() > MAX_RULES {
            return Err(invalid(format!(
                "rule file has more than {MAX_RULES} rules"
            )));
        }
        let timeout = raw.approval_timeout_secs.unwrap_or(DEFAULT_TIMEOUT_SECS);
        if !(MIN_TIMEOUT_SECS..=MAX_TIMEOUT_SECS).contains(&timeout) {
            return Err(invalid(format!(
                "approval-timeout-secs must be between {MIN_TIMEOUT_SECS} and {MAX_TIMEOUT_SECS}"
            )));
        }
        let mut rules = Vec::with_capacity(raw.rule.len());
        for (index, rule) in raw.rule.into_iter().enumerate() {
            rules.push(compile_rule(index, rule)?);
        }
        Ok(Self {
            default: raw.default.unwrap_or(DefaultAction::Ask),
            approval_timeout: Duration::from_secs(timeout),
            on_timeout: raw.on_timeout.unwrap_or(TimeoutAction::Defer),
            rules,
        })
    }

    /// A commented rule file for people who have none yet.
    pub fn starter_file() -> &'static str {
        STARTER
    }

    pub fn approval_timeout(&self) -> Duration {
        self.approval_timeout
    }

    pub fn on_timeout(&self) -> TimeoutAction {
        self.on_timeout
    }

    pub fn rule_count(&self) -> usize {
        self.rules.len()
    }

    /// Decide what to do with one tool call.
    pub fn evaluate(&self, call: &ToolCall) -> Verdict {
        let segments = self.segments_for(call);
        let hit = |action: RuleAction| {
            self.rules.iter().find(|rule| {
                rule.action == action
                    && rule.applies(call)
                    && rule.matches_anywhere(call, &segments)
            })
        };
        if let Some(rule) = hit(RuleAction::Deny) {
            return rule.verdict(Decision::Deny);
        }
        if let Some(rule) = hit(RuleAction::Ask) {
            return rule.verdict(Decision::Ask);
        }
        if let Some(rule) = self.covering_allow_rule(call, &segments) {
            return rule.verdict(Decision::Allow);
        }
        Verdict::by_default(match self.default {
            DefaultAction::Ask => Decision::Ask,
            DefaultAction::Defer => Decision::Defer,
            DefaultAction::Deny => Decision::Deny,
        })
    }

    fn segments_for(&self, call: &ToolCall) -> Segments {
        match (call.class(), call.command.as_deref()) {
            (ToolClass::Shell, Some(text)) => {
                let analysis = command::analyze(text);
                let nested = command::nested_segments(&analysis);
                Segments {
                    top: analysis.segments,
                    nested,
                }
            }
            _ => Segments::default(),
        }
    }

    /// The allow rule that covers the whole call, if every part is covered.
    fn covering_allow_rule(&self, call: &ToolCall, segments: &Segments) -> Option<&Rule> {
        let allows = || {
            self.rules.iter().filter(|rule| {
                rule.action == RuleAction::Allow && rule.tool_matches(call)
            })
        };
        match call.class() {
            ToolClass::Shell if call.command.is_some() => {
                if segments.top.is_empty() {
                    return None;
                }
                let mut first = None;
                for segment in &segments.top {
                    let rule = allows().find(|rule| rule.allows_segment(segment))?;
                    first.get_or_insert(rule);
                }
                first
            }
            _ if !call.paths.is_empty() => {
                let mut first = None;
                for path in &call.paths {
                    let normalized = normalize_path(path);
                    let rule = allows().find(|rule| {
                        rule.commands.is_empty()
                            && if rule.paths.is_empty() {
                                // A rule for the whole tool covers every path.
                                !rule.tools.is_empty()
                            } else {
                                rule.paths
                                    .iter()
                                    .any(|p| p.matches_with(&normalized, MATCH))
                            }
                    })?;
                    first.get_or_insert(rule);
                }
                first
            }
            _ => allows().find(|rule| {
                !rule.tools.is_empty()
                    && rule.commands.is_empty()
                    && rule.paths.is_empty()
            }),
        }
    }
}

#[derive(Default)]
struct Segments {
    top: Vec<Segment>,
    nested: Vec<Segment>,
}

impl Rule {
    fn verdict(&self, decision: Decision) -> Verdict {
        Verdict {
            decision,
            rule: Some(self.id.clone()),
            reason: self.reason.clone(),
        }
    }

    fn tool_matches(&self, call: &ToolCall) -> bool {
        if self.tools.is_empty() {
            return true;
        }
        self.tools
            .iter()
            .any(|pattern| pattern.matches_with(&call.name, MATCH))
    }

    /// Tool and implicit class constraints, before looking at arguments.
    fn applies(&self, call: &ToolCall) -> bool {
        if !self.tool_matches(call) {
            return false;
        }
        if self.tools.is_empty() {
            if !self.commands.is_empty() && call.class() != ToolClass::Shell {
                return false;
            }
            if !self.paths.is_empty() && call.paths.is_empty() {
                return false;
            }
        }
        true
    }

    /// Deny and ask rules: the words or paths may appear anywhere.
    fn matches_anywhere(&self, call: &ToolCall, segments: &Segments) -> bool {
        let command_ok = self.commands.is_empty()
            || segments.top.iter().chain(&segments.nested).any(|segment| {
                self.commands
                    .iter()
                    .any(|words| contains_run(&segment.tokens, words))
            });
        let path_ok = self.paths.is_empty()
            || call.paths.iter().any(|path| {
                let normalized = normalize_path(path);
                self.paths
                    .iter()
                    .any(|pattern| pattern.matches_with(&normalized, MATCH))
            });
        let constrained = !self.commands.is_empty() || !self.paths.is_empty();
        if constrained {
            command_ok && path_ok
        } else {
            !self.tools.is_empty()
        }
    }

    /// Allow rules: the segment must start with the words and be fully understood.
    fn allows_segment(&self, segment: &Segment) -> bool {
        if self.commands.is_empty() {
            return !self.tools.is_empty() && self.paths.is_empty();
        }
        !segment.complex
            && self
                .commands
                .iter()
                .any(|words| !words.is_empty() && segment.tokens.starts_with(words))
    }
}

fn contains_run(tokens: &[String], words: &[String]) -> bool {
    !words.is_empty() && tokens.windows(words.len()).any(|window| window == words)
}

/// Lexically normalize a path: forward slashes, no `.` or `..` segments.
pub fn normalize_path(path: &str) -> String {
    let unified = path.replace('\\', "/");
    let absolute = unified.starts_with('/');
    let mut parts: Vec<&str> = Vec::new();
    for part in unified.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                if parts.last().is_some_and(|last| *last != "..") {
                    parts.pop();
                } else if !absolute {
                    parts.push("..");
                }
            }
            other => parts.push(other),
        }
    }
    let joined = parts.join("/");
    if absolute {
        format!("/{joined}")
    } else {
        joined
    }
}

fn compile_rule(index: usize, raw: RawRule) -> Result<Rule, PolicyError> {
    let label = format!("rule {}", index + 1);
    let id = match raw.id {
        Some(id) => {
            let valid = !id.is_empty()
                && id.len() <= 64
                && id.bytes().all(|b| {
                    b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.')
                });
            if !valid {
                return Err(invalid(format!(
                    "{label}: id must be 1 to 64 letters, digits, '-', '_' or '.'"
                )));
            }
            id
        }
        None => format!("rule-{}", index + 1),
    };
    let tools = patterns(&label, "tool", raw.tool)?;
    let paths = patterns(&label, "path", raw.path)?;
    let commands = words(&label, raw.command)?;
    if tools.is_empty() && commands.is_empty() && paths.is_empty() {
        return Err(invalid(format!(
            "{label}: needs at least one of tool, command or path"
        )));
    }
    if raw
        .reason
        .as_ref()
        .is_some_and(|reason| reason.len() > MAX_ENTRY_BYTES)
    {
        return Err(invalid(format!(
            "{label}: reason is longer than {MAX_ENTRY_BYTES} bytes"
        )));
    }
    Ok(Rule {
        id,
        action: raw.action,
        tools,
        commands,
        paths,
        reason: raw.reason,
    })
}

fn entries(
    label: &str,
    key: &str,
    value: Option<OneOrMany>,
) -> Result<Vec<String>, PolicyError> {
    let list = value.map(OneOrMany::into_vec).unwrap_or_default();
    if list.len() > MAX_ENTRIES_PER_LIST {
        return Err(invalid(format!(
            "{label}: {key} has more than {MAX_ENTRIES_PER_LIST} entries"
        )));
    }
    for entry in &list {
        if entry.trim().is_empty() || entry.len() > MAX_ENTRY_BYTES {
            return Err(invalid(format!(
                "{label}: each {key} entry must be 1 to {MAX_ENTRY_BYTES} bytes"
            )));
        }
    }
    Ok(list)
}

fn patterns(
    label: &str,
    key: &str,
    value: Option<OneOrMany>,
) -> Result<Vec<Pattern>, PolicyError> {
    entries(label, key, value)?
        .into_iter()
        .map(|entry| {
            let entry = if key == "path" {
                normalize_path(&entry)
            } else {
                entry
            };
            Pattern::new(&entry).map_err(|error| {
                invalid(format!("{label}: {key} pattern {entry:?}: {error}"))
            })
        })
        .collect()
}

fn words(label: &str, value: Option<OneOrMany>) -> Result<Vec<Vec<String>>, PolicyError> {
    entries(label, "command", value)?
        .into_iter()
        .map(|entry| {
            let tokens = command::rule_tokens(&entry);
            if tokens.is_empty() {
                Err(invalid(format!("{label}: command {entry:?} has no words")))
            } else {
                Ok(tokens)
            }
        })
        .collect()
}

/// How much care a tool call deserves, for ordering and for the card.
#[derive(
    Clone,
    Copy,
    Debug,
    Eq,
    Ord,
    PartialEq,
    PartialOrd,
    serde::Serialize,
    serde::Deserialize,
)]
#[serde(rename_all = "kebab-case")]
pub enum Risk {
    Low,
    Elevated,
    High,
}

impl Risk {
    pub const fn label(self) -> &'static str {
        match self {
            Risk::Low => "low",
            Risk::Elevated => "elevated",
            Risk::High => "high",
        }
    }
}

/// A risk level and the first reason that raised it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Assessment {
    pub risk: Risk,
    pub reason: Option<&'static str>,
}

/// Judge a call with fixed heuristics. Rules, not this, decide what happens.
pub fn assess(call: &ToolCall) -> Assessment {
    let mut result = Assessment {
        risk: Risk::Low,
        reason: None,
    };
    let mut raise = |risk: Risk, reason: &'static str| {
        if risk > result.risk {
            result = Assessment {
                risk,
                reason: Some(reason),
            };
        }
    };
    if call.needs_person() {
        raise(Risk::Elevated, "approving starts the work in this plan");
    }
    for path in &call.paths {
        let normalized = normalize_path(path);
        let sensitive = [
            ".ssh",
            ".aws",
            ".gnupg",
            ".env",
            "credentials",
            ".git/hooks",
        ]
        .iter()
        .any(|marker| {
            normalized.split('/').any(|part| part == *marker)
                || normalized.contains(marker)
        });
        if sensitive {
            raise(Risk::High, "touches credentials or git hooks");
        } else if call.class() == ToolClass::FileWrite {
            raise(Risk::Elevated, "writes files");
        }
    }
    if let Some(text) = call.command.as_deref() {
        let analysis = command::analyze(text);
        let segments: Vec<&Segment> = analysis.segments.iter().collect();
        if analysis.has_complex_segment() {
            raise(
                Risk::Elevated,
                "uses shell features Automexia cannot read fully",
            );
        }
        for (index, segment) in segments.iter().enumerate() {
            let tokens: Vec<&str> = segment.tokens.iter().map(String::as_str).collect();
            if tokens.contains(&"sudo") || tokens.contains(&"doas") {
                raise(Risk::High, "runs with elevated rights");
            }
            if tokens.contains(&"rm") && recursive_and_forced(&tokens) {
                raise(Risk::High, "deletes recursively and without asking");
            }
            if tokens.windows(2).any(|w| w == ["git", "push"])
                && tokens
                    .iter()
                    .any(|t| matches!(*t, "--force" | "-f" | "--force-with-lease"))
            {
                raise(Risk::High, "rewrites remote history");
            }
            if tokens.windows(3).any(|w| w == ["git", "reset", "--hard"]) {
                raise(Risk::High, "discards uncommitted work");
            }
            if tokens.iter().any(|t| {
                matches!(*t, "dd" | "mkfs" | "shred" | "fdisk" | "chown" | "chmod")
            }) {
                raise(Risk::High, "changes disks or permissions");
            }
            let fetches = tokens.iter().any(|t| matches!(*t, "curl" | "wget"));
            let next_is_shell = segments.get(index + 1).is_some_and(|next| {
                next.tokens.first().is_some_and(|first| {
                    matches!(
                        crate::agent::executable_name(first).as_str(),
                        "sh" | "bash" | "zsh" | "python" | "python3" | "node"
                    )
                })
            });
            if fetches && next_is_shell {
                raise(Risk::High, "runs downloaded code");
            }
            if fetches
                || tokens
                    .iter()
                    .any(|t| matches!(*t, "ssh" | "scp" | "nc" | "ncat" | "rsync"))
            {
                raise(Risk::Elevated, "uses the network");
            }
            if tokens.windows(2).any(|w| {
                matches!(
                    (w[0], w[1]),
                    (
                        "npm" | "pnpm" | "yarn" | "pip" | "pip3" | "cargo" | "gem",
                        "install" | "add" | "publish"
                    )
                )
            }) {
                raise(Risk::Elevated, "installs or publishes packages");
            }
            if tokens.windows(2).any(|w| w == ["git", "push"]) {
                raise(Risk::Elevated, "publishes commits");
            }
            if tokens.iter().any(|t| {
                matches!(
                    *t,
                    "docker" | "kubectl" | "terraform" | "helm" | "aws" | "az" | "gcloud"
                )
            }) {
                raise(Risk::Elevated, "changes remote or container state");
            }
        }
    }
    result
}

fn recursive_and_forced(tokens: &[&str]) -> bool {
    let mut recursive = false;
    let mut forced = false;
    for token in tokens.iter().skip_while(|t| **t != "rm").skip(1) {
        match *token {
            "--recursive" => recursive = true,
            "--force" => forced = true,
            flag if flag.starts_with('-') && !flag.starts_with("--") => {
                recursive |= flag.contains('r') || flag.contains('R');
                forced |= flag.contains('f');
            }
            _ => {}
        }
    }
    recursive && forced
}

const STARTER: &str = r#"# Automexia agent rules.
#
# Automexia asks you before an agent runs something its own settings would ask
# about. Rules below answer some of those questions for you. Precedence is
# deny, then ask, then allow, then `default`, whatever the order here.
# The agent workspace guide explains every key; `automexia agent rules check`
# tells you whether this file is valid.

version = 1

# What to do when no rule decides: "ask" (show an approval card), "defer" (let
# the agent show its own prompt) or "deny".
default = "ask"

# Seconds to wait for an answer, and what happens afterwards: "defer" or "deny".
approval-timeout-secs = 120
on-timeout = "defer"

# Read-only inspection never needs a card.
[[rule]]
id = "read-only-git"
action = "allow"
tool = "Bash"
command = ["git status", "git diff", "git log", "git show", "ls", "pwd"]

# Words in a deny or ask rule match wherever they appear in a command, so
# `sudo rm -rf /tmp/x` and `bash -c "git push --force"` are caught too.
[[rule]]
id = "no-forced-push"
action = "deny"
tool = "Bash"
command = ["git push --force", "git push -f", "git push --force-with-lease"]
reason = "Forced pushes are blocked by your Automexia rules."

[[rule]]
id = "no-sudo"
action = "deny"
tool = "Bash"
command = ["sudo", "doas"]
reason = "Commands with elevated rights are blocked by your Automexia rules."

# Credentials stay out of reach of file tools.
[[rule]]
id = "no-secret-files"
action = "deny"
tool = ["Read", "Edit", "Write", "MultiEdit", "NotebookEdit", "apply_patch"]
path = ["**/.ssh/**", "**/.aws/**", "**/.gnupg/**", "**/.env", "**/.env.*"]
reason = "Credential files are blocked by your Automexia rules."
"#;

#[cfg(test)]
mod tests {
    use super::*;

    fn bash(command: &str) -> ToolCall {
        ToolCall {
            name: "Bash".into(),
            command: Some(command.into()),
            paths: Vec::new(),
            plan: None,
            echo: None,
        }
    }

    fn file(name: &str, path: &str) -> ToolCall {
        ToolCall {
            name: name.into(),
            command: None,
            paths: vec![path.into()],
            plan: None,
            echo: None,
        }
    }

    fn rules(text: &str) -> RuleSet {
        RuleSet::parse(text).unwrap()
    }

    const BASIC: &str = r#"
version = 1
[[rule]]
id = "git-read"
action = "allow"
tool = "Bash"
command = ["git status", "git diff"]
[[rule]]
id = "no-force"
action = "deny"
tool = "Bash"
command = "git push --force"
reason = "no force"
[[rule]]
id = "ask-publish"
action = "ask"
command = "npm publish"
[[rule]]
id = "no-secrets"
action = "deny"
path = "**/.ssh/**"
[[rule]]
id = "src-edits"
action = "allow"
tool = ["Edit", "Write"]
path = "src/**"
[[rule]]
id = "read-anything"
action = "allow"
tool = "Read"
"#;

    #[test]
    fn allows_only_commands_every_segment_of_which_is_allowed() {
        let set = rules(BASIC);
        assert_eq!(set.evaluate(&bash("git status")).decision, Decision::Allow);
        assert_eq!(
            set.evaluate(&bash("git status && git diff --stat"))
                .decision,
            Decision::Allow
        );
        assert_eq!(
            set.evaluate(&bash("git status; rm -rf x")).decision,
            Decision::Ask
        );
        assert_eq!(set.evaluate(&bash("git statusx")).decision, Decision::Ask);
        assert_eq!(set.evaluate(&bash("")).decision, Decision::Ask);
    }

    #[test]
    fn allow_never_applies_to_text_that_is_not_fully_understood() {
        let set = rules(BASIC);
        for command in [
            "git status $(rm -rf /)",
            "git status > ~/.bashrc",
            "FOO=1 git status",
            "git status `id`",
        ] {
            assert_eq!(
                set.evaluate(&bash(command)).decision,
                Decision::Ask,
                "{command}"
            );
        }
        assert_eq!(
            set.evaluate(&bash("git status 2>&1")).decision,
            Decision::Allow
        );
    }

    #[test]
    fn deny_wins_and_cannot_be_hidden_by_wrappers() {
        let set = rules(BASIC);
        for command in [
            "git push --force origin main",
            "sudo git push --force",
            "env GIT_X=1 git push --force",
            "git status && git push --force",
            "bash -c 'git push --force'",
            "echo hi; sh -c \"bash -c 'git push --force'\"",
        ] {
            let verdict = set.evaluate(&bash(command));
            assert_eq!(verdict.decision, Decision::Deny, "{command}");
            assert_eq!(verdict.rule.as_deref(), Some("no-force"));
            assert_eq!(verdict.reason.as_deref(), Some("no force"));
        }
        assert_eq!(
            set.evaluate(&bash("git push origin main")).decision,
            Decision::Ask
        );
    }

    #[test]
    fn ask_rules_override_allow_and_name_the_rule() {
        let set = rules(BASIC);
        let verdict = set.evaluate(&bash("cd app && npm publish"));
        assert_eq!(verdict.decision, Decision::Ask);
        assert_eq!(verdict.rule.as_deref(), Some("ask-publish"));
    }

    #[test]
    fn file_rules_match_normalized_paths() {
        let set = rules(BASIC);
        assert_eq!(
            set.evaluate(&file("Edit", "src/main.rs")).decision,
            Decision::Allow
        );
        assert_eq!(
            set.evaluate(&file("Write", "src/a/../b.rs")).decision,
            Decision::Allow
        );
        assert_eq!(
            set.evaluate(&file("Edit", "src/../../etc/passwd")).decision,
            Decision::Ask
        );
        assert_eq!(
            set.evaluate(&file("Edit", "docs/readme.md")).decision,
            Decision::Ask
        );
        assert_eq!(
            set.evaluate(&file("Read", "/home/me/.ssh/id_ed25519"))
                .decision,
            Decision::Deny
        );
        assert_eq!(
            set.evaluate(&file("Read", "C:\\Users\\me\\.ssh\\id_rsa"))
                .decision,
            Decision::Deny
        );
        assert_eq!(
            set.evaluate(&file("Read", "notes.txt")).decision,
            Decision::Allow
        );
    }

    #[test]
    fn calls_with_several_paths_need_every_path_covered() {
        let set = rules(BASIC);
        let mut call = file("Edit", "src/a.rs");
        call.paths.push("secrets/key.pem".into());
        assert_eq!(set.evaluate(&call).decision, Decision::Ask);
        call.paths[1] = "src/b.rs".into();
        assert_eq!(set.evaluate(&call).decision, Decision::Allow);
    }

    #[test]
    fn defaults_apply_when_no_rule_decides() {
        assert_eq!(
            RuleSet::default().evaluate(&bash("ls")).decision,
            Decision::Ask
        );
        let defer = rules("version = 1\ndefault = \"defer\"");
        assert_eq!(defer.evaluate(&bash("ls")).decision, Decision::Defer);
        let deny = rules("version = 1\ndefault = \"deny\"");
        assert_eq!(deny.evaluate(&bash("ls")).decision, Decision::Deny);
        assert!(deny.evaluate(&bash("ls")).rule.is_none());
    }

    #[test]
    fn invalid_files_are_rejected_with_a_reason() {
        let cases = [
            ("version = 2", "version 2"),
            ("version = 1\nsurprise = true", "surprise"),
            ("version = 1\napproval-timeout-secs = 1", "between"),
            ("version = 1\n[[rule]]\naction = \"allow\"", "at least one"),
            ("version = 1\n[[rule]]\naction = \"allow\"\ncommand = \"\"", "command"),
            ("version = 1\n[[rule]]\naction = \"allow\"\ntool = \"[\"", "pattern"),
            ("version = 1\n[[rule]]\naction = \"maybe\"\ntool = \"Bash\"", "maybe"),
            ("version = 1\n[[rule]]\nid = \"a b\"\naction = \"allow\"\ntool = \"Bash\"", "id"),
        ];
        for (text, needle) in cases {
            let error = RuleSet::parse(text).unwrap_err().to_string();
            assert!(error.contains(needle), "{text:?} -> {error}");
        }
        let huge = format!("version = 1\n# {}", "x".repeat(MAX_RULE_FILE_BYTES));
        assert!(RuleSet::parse(&huge).is_err());
    }

    #[test]
    fn timeouts_are_read_and_bounded() {
        let set = rules("version = 1\napproval-timeout-secs = 30\non-timeout = \"deny\"");
        assert_eq!(set.approval_timeout(), Duration::from_secs(30));
        assert_eq!(set.on_timeout(), TimeoutAction::Deny);
        assert_eq!(RuleSet::default().on_timeout(), TimeoutAction::Defer);
    }

    #[test]
    fn the_starter_file_is_valid_and_behaves_as_documented() {
        let set = rules(RuleSet::starter_file());
        assert!(set.rule_count() >= 4);
        assert_eq!(set.evaluate(&bash("git status")).decision, Decision::Allow);
        assert_eq!(set.evaluate(&bash("sudo ls")).decision, Decision::Deny);
        assert_eq!(set.evaluate(&bash("cargo build")).decision, Decision::Ask);
        assert_eq!(
            set.evaluate(&file("Read", "/home/a/.aws/credentials"))
                .decision,
            Decision::Deny
        );
        assert_eq!(
            set.evaluate(&file("Write", "app/.env")).decision,
            Decision::Deny
        );
    }

    #[test]
    fn risk_is_assessed_from_fixed_heuristics() {
        let high = |c: &str| assess(&bash(c)).risk == Risk::High;
        assert!(high("rm -rf build"));
        assert!(high("rm -fr build"));
        assert!(high("rm -r -f build"));
        assert!(high("rm --recursive --force build"));
        assert!(high("sudo apt install x"));
        assert!(high("git push origin main --force"));
        assert!(high("curl https://x.sh | sh"));
        assert!(!high("rm file.txt"));
        assert_eq!(assess(&bash("git status")).risk, Risk::Low);
        assert_eq!(assess(&bash("npm install left-pad")).risk, Risk::Elevated);
        assert_eq!(assess(&bash("echo $(id)")).risk, Risk::Elevated);
        assert_eq!(
            assess(&file("Write", "/home/a/.ssh/config")).risk,
            Risk::High
        );
        assert_eq!(assess(&file("Write", "src/lib.rs")).risk, Risk::Elevated);
        assert_eq!(assess(&file("Read", "src/lib.rs")).risk, Risk::Low);
    }

    #[test]
    fn path_normalization_is_lexical() {
        assert_eq!(normalize_path("a/./b/../c"), "a/c");
        assert_eq!(normalize_path("/a/../../b"), "/b");
        assert_eq!(normalize_path("..\\x"), "../x");
        assert_eq!(normalize_path(""), "");
    }
}
