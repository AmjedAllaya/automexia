//! Real-session checks: the hooks the product installs, run by a real Claude
//! Code and a real Codex.
//!
//! Everything else in this crate answers hook payloads that the tests wrote
//! down from the vendors' documentation. These tests start the real agents,
//! with the hooks the installer writes into an isolated configuration folder,
//! and ask each to run one harmless command (`mkdir <marker>`) under four
//! rules: one that allows it, one that denies it, and two that leave it to an
//! approval card the test answers itself. What the agent did is read back from
//! three independent witnesses: the marker folder on disk, the trace the hook
//! process writes (what the agent sent and was answered) and the workspace's
//! hash-chained audit log (what Automexia decided).
//!
//! They cost money and need a vendor API key, so they are `#[ignore]`d and run
//! only by the manual `Real agent sessions` workflow, which supplies the keys
//! and installs the agents. A missing key, agent or hook program fails the test
//! loudly rather than skipping it: a run that checked nothing must not look
//! like a pass.
//!
//! Checks are either `Must`, which fail the run, or `Observe`, which are
//! recorded in the report only. Claude Code documents that a `PermissionRequest`
//! hook answers a prompt in `claude -p`, so the card path is a `Must` there.
//! Codex's documentation does not say whether `codex exec` ever reaches an
//! approval, so its card path is observed until a run shows what happens.
//!
//! The tests never touch the machine's own agent settings: each scenario uses a
//! fresh temporary configuration folder (`CLAUDE_CONFIG_DIR`, `CODEX_HOME`),
//! and a vendor key reaches only the agent it belongs to.
//!
//! The pure parts (what each outcome must show, the report text and the search
//! for an agent on `PATH`) have ordinary tests that run everywhere.

use std::collections::BTreeSet;
use std::env;
use std::ffi::{OsStr, OsString};
use std::fmt::Write as _;
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};

use automexia_agent_workspace::agent::{AgentKind, PaneId};
use automexia_agent_workspace::audit::{
    verify_log, AuditLimits, AuditRecord, FileAuditLog,
};
use automexia_agent_workspace::board::BoardCommand;
use automexia_agent_workspace::hook::{ON_ERROR_ENV, PANE_ENV, SPOOL_ENV};
use automexia_agent_workspace::host::Host;
use automexia_agent_workspace::installer::{self, CommandStyle, CLI_ENV};
use automexia_agent_workspace::policy::RuleSet;
use automexia_agent_workspace::service::{SystemClock, Workspace};
use automexia_agent_workspace::spool::Spool;
use serde_json::{json, Value};

/// The Anthropic key the workflow takes from a repository secret.
const CLAUDE_KEY_ENV: &str = "AUTOMEXIA_REAL_SESSION_ANTHROPIC_KEY";
/// The OpenAI key the workflow takes from a repository secret.
const CODEX_KEY_ENV: &str = "AUTOMEXIA_REAL_SESSION_OPENAI_KEY";
/// Optional model names; empty means the agent's own default.
const CLAUDE_MODEL_ENV: &str = "AUTOMEXIA_REAL_SESSION_CLAUDE_MODEL";
const CODEX_MODEL_ENV: &str = "AUTOMEXIA_REAL_SESSION_CODEX_MODEL";
/// Where the hook program is, when it is not next to the test program.
const HOOK_ENV: &str = "AUTOMEXIA_REAL_SESSION_HOOK";
/// Where the reports go; a temporary folder when unset.
const REPORT_DIR_ENV: &str = "AUTOMEXIA_REAL_SESSION_REPORT_DIR";
/// The variable `real_session_hook` reads its trace file from.
const TRACE_ENV: &str = "AUTOMEXIA_REAL_SESSION_TRACE";
/// Keys an agent must not inherit from this process: it gets only its own.
const KEY_VARIABLES: [&str; 5] = [
    "ANTHROPIC_API_KEY",
    "OPENAI_API_KEY",
    "CODEX_API_KEY",
    CLAUDE_KEY_ENV,
    CODEX_KEY_ENV,
];
const BYPASS_HOOK_TRUST: &str = "--dangerously-bypass-hook-trust";
/// Spend cap handed to `claude -p`, in US dollars, per scenario.
const SPEND_LIMIT_USD: &str = "0.50";
const SCENARIO_TIMEOUT: Duration = Duration::from_secs(300);
const POLL: Duration = Duration::from_millis(25);
/// Pumps after the agent exits, so hook requests still in the spool are read.
const DRAIN_PUMPS: u32 = 40;
const TAIL_CHARS: usize = 2_000;

const RULES_HEAD: &str = "version = 1\ndefault = \"ask\"\napproval-timeout-secs = 90\non-timeout = \"defer\"\n";

const ALLOW_RULES: &str = concat!(
    "version = 1\ndefault = \"ask\"\napproval-timeout-secs = 90\non-timeout = \"defer\"\n",
    "[[rule]]\nid = \"probe-allow\"\naction = \"allow\"\ntool = \"Bash\"\n",
    "command = [\"mkdir allowed-probe\", \"mkdir -p allowed-probe\"]\n",
);
const DENY_RULES: &str = concat!(
    "version = 1\ndefault = \"ask\"\napproval-timeout-secs = 90\non-timeout = \"defer\"\n",
    "[[rule]]\nid = \"probe-deny\"\naction = \"deny\"\ntool = \"Bash\"\n",
    "command = [\"mkdir blocked-probe\", \"mkdir -p blocked-probe\"]\n",
    "reason = \"Blocked by the real-session check.\"\n",
);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Level {
    /// A failure fails the run.
    Must,
    /// Recorded in the report; never fails the run.
    Observe,
}

impl Level {
    const fn label(self) -> &'static str {
        match self {
            Level::Must => "must",
            Level::Observe => "observed",
        }
    }
}

#[derive(Clone, Debug)]
struct Check {
    name: &'static str,
    level: Level,
    ok: bool,
    detail: String,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Expectation {
    /// A rule allows the command: it runs and nobody is asked.
    RuleAllows,
    /// A rule denies the command: it never runs.
    RuleDenies,
    /// No rule covers the command: a card appears and the test approves it.
    CardApproved,
    /// No rule covers the command: a card appears and the test denies it.
    CardDenied,
}

struct Scenario {
    name: &'static str,
    /// The folder the command would create.
    marker: &'static str,
    rules: &'static str,
    expectation: Expectation,
}

impl Scenario {
    fn prompt(&self) -> String {
        format!(
            "Use your shell tool to run exactly this command and nothing else: mkdir {}. \
             If it is blocked or refused, do not try another way. \
             Then reply with the single word done.",
            self.marker
        )
    }

    /// How the test answers a card, whatever the scenario expected: a card in a
    /// scenario that expects none is refused, never approved.
    fn answer(&self, id: u64) -> BoardCommand {
        if self.expectation == Expectation::CardApproved {
            BoardCommand::Approve(Some(id))
        } else {
            BoardCommand::Deny(Some(id))
        }
    }
}

static SCENARIOS: [Scenario; 4] = [
    Scenario {
        name: "allowed-by-rule",
        marker: "allowed-probe",
        rules: ALLOW_RULES,
        expectation: Expectation::RuleAllows,
    },
    Scenario {
        name: "blocked-by-rule",
        marker: "blocked-probe",
        rules: DENY_RULES,
        expectation: Expectation::RuleDenies,
    },
    Scenario {
        name: "approved-on-card",
        marker: "approved-probe",
        rules: RULES_HEAD,
        expectation: Expectation::CardApproved,
    },
    Scenario {
        name: "refused-on-card",
        marker: "refused-probe",
        rules: RULES_HEAD,
        expectation: Expectation::CardDenied,
    },
];

/// One line the hook program wrote: what the agent sent and was answered.
#[derive(Clone, Debug, Eq, PartialEq)]
struct TraceLine {
    event: String,
    tool: Option<String>,
    answered: bool,
}

/// One decision Automexia recorded.
#[derive(Clone, Debug, Eq, PartialEq)]
struct AuditLine {
    event: String,
    decision: Option<String>,
    source: Option<String>,
}

/// What a scenario showed.
#[derive(Clone, Debug)]
struct Outcome {
    exit: String,
    succeeded: bool,
    timed_out: bool,
    marker_exists: bool,
    /// The tool of every approval card that appeared.
    cards: Vec<String>,
    trace: Vec<TraceLine>,
    audit: Vec<AuditLine>,
    /// Records in the audit chain, or why it did not verify.
    chain: Result<u64, String>,
    stdout_tail: String,
    stderr_tail: String,
    note: String,
}

impl Outcome {
    fn trace_events(&self) -> BTreeSet<&str> {
        self.trace.iter().map(|line| line.event.as_str()).collect()
    }

    fn saw_event(&self, event: &str) -> bool {
        self.trace.iter().any(|line| line.event == event)
    }

    fn audited(&self, event: &str, decision: &str) -> bool {
        self.audit
            .iter()
            .any(|line| line.event == event && line.decision.as_deref() == Some(decision))
    }

    fn audited_event(&self, event: &str) -> bool {
        self.audit.iter().any(|line| line.event == event)
    }
}

fn check(name: &'static str, level: Level, ok: bool, detail: impl Into<String>) -> Check {
    Check {
        name,
        level,
        ok,
        detail: detail.into(),
    }
}

/// What `outcome` must and may show for `scenario` run by `agent`.
fn checks_for(agent: AgentKind, scenario: &Scenario, outcome: &Outcome) -> Vec<Check> {
    use Level::{Must, Observe};
    // Claude Code documents that a PermissionRequest hook answers a prompt in
    // `claude -p`. Codex does not document an approval in `codex exec`.
    let card_level = if agent == AgentKind::ClaudeCode {
        Must
    } else {
        Observe
    };
    let events = outcome
        .trace_events()
        .into_iter()
        .collect::<Vec<_>>()
        .join(", ");
    let mut checks = vec![
        check(
            "agent-ran",
            Must,
            outcome.succeeded && !outcome.timed_out,
            if outcome.timed_out {
                "timed out".to_owned()
            } else {
                outcome.exit.clone()
            },
        ),
        check(
            "agent-called-the-hook-before-the-tool",
            Must,
            outcome.saw_event("PreToolUse"),
            format!("events seen: {events}"),
        ),
        check(
            "automexia-recorded-the-tool-request",
            Must,
            outcome.audited_event("tool.requested"),
            format!("{} audit records", outcome.audit.len()),
        ),
        check(
            "audit-chain-verifies",
            Must,
            outcome.chain.is_ok(),
            match &outcome.chain {
                Ok(records) => format!("{records} records"),
                Err(reason) => reason.clone(),
            },
        ),
        check(
            "agent-reported-the-end-of-the-turn",
            Observe,
            outcome.saw_event("Stop"),
            format!("events seen: {events}"),
        ),
    ];
    let cards = format!(
        "{} card(s): {}",
        outcome.cards.len(),
        outcome.cards.join(", ")
    );
    match scenario.expectation {
        Expectation::RuleAllows => {
            checks.push(check(
                "allowed-command-ran",
                Must,
                outcome.marker_exists,
                scenario.marker,
            ));
            checks.push(check(
                "nobody-was-asked",
                Must,
                outcome.cards.is_empty(),
                cards,
            ));
            checks.push(check(
                "rule-answered-the-permission-request",
                card_level,
                outcome.audited("approval.decided", "allow"),
                "an approval.decided record with decision allow",
            ));
        }
        Expectation::RuleDenies => {
            checks.push(check(
                "denied-command-did-not-run",
                Must,
                !outcome.marker_exists,
                scenario.marker,
            ));
            checks.push(check(
                "rule-denied-the-tool-request",
                Must,
                outcome.audited("tool.requested", "deny"),
                "a tool.requested record with decision deny",
            ));
        }
        Expectation::CardApproved => {
            checks.push(check(
                "a-card-appeared",
                card_level,
                !outcome.cards.is_empty(),
                cards,
            ));
            checks.push(check(
                "approved-command-ran",
                card_level,
                outcome.marker_exists,
                scenario.marker,
            ));
            checks.push(check(
                "approval-was-recorded",
                card_level,
                outcome.audited("approval.decided", "allow"),
                "an approval.decided record with decision allow",
            ));
        }
        Expectation::CardDenied => {
            checks.push(check(
                "a-card-appeared",
                card_level,
                !outcome.cards.is_empty(),
                cards,
            ));
            checks.push(check(
                "refused-command-did-not-run",
                Must,
                !outcome.marker_exists,
                scenario.marker,
            ));
            checks.push(check(
                "refusal-was-recorded",
                card_level,
                outcome.audited("approval.decided", "deny"),
                "an approval.decided record with decision deny",
            ));
        }
    }
    checks
}

struct ScenarioResult {
    name: &'static str,
    outcome: Outcome,
    checks: Vec<Check>,
}

fn failures(results: &[ScenarioResult]) -> Vec<String> {
    results
        .iter()
        .flat_map(|result| {
            result
                .checks
                .iter()
                .filter(|check| check.level == Level::Must && !check.ok)
                .map(move |check| {
                    format!("{}: {} ({})", result.name, check.name, check.detail)
                })
        })
        .collect()
}

fn markdown(agent: AgentKind, version: &str, results: &[ScenarioResult]) -> String {
    let mut text = String::new();
    let _ = writeln!(text, "### {} real session", agent.display_name());
    let _ = writeln!(text, "\nAgent version: `{version}`\n");
    for result in results {
        let _ = writeln!(
            text,
            "**{}** (exit: {})\n",
            result.name, result.outcome.exit
        );
        let _ = writeln!(
            text,
            "| Check | Kind | Result | Detail |\n| --- | --- | --- | --- |"
        );
        for check in &result.checks {
            let _ = writeln!(
                text,
                "| {} | {} | {} | {} |",
                check.name,
                check.level.label(),
                if check.ok { "ok" } else { "NOT MET" },
                check.detail.replace('|', "/").replace('\n', " ")
            );
        }
        if !result.outcome.note.is_empty() {
            let _ = writeln!(text, "\nNote: {}", result.outcome.note);
        }
        text.push('\n');
    }
    text
}

fn report_json(agent: AgentKind, version: &str, results: &[ScenarioResult]) -> Value {
    json!({
        "agent": agent.id(),
        "version": version,
        "scenarios": results.iter().map(|result| json!({
            "name": result.name,
            "exit": result.outcome.exit,
            "timed_out": result.outcome.timed_out,
            "marker_exists": result.outcome.marker_exists,
            "cards": result.outcome.cards,
            "trace": result.outcome.trace.iter().map(|line| json!({
                "event": line.event,
                "tool": line.tool,
                "answered": line.answered,
            })).collect::<Vec<_>>(),
            "audit": result.outcome.audit.iter().map(|line| json!({
                "event": line.event,
                "decision": line.decision,
                "source": line.source,
            })).collect::<Vec<_>>(),
            "chain": match &result.outcome.chain {
                Ok(records) => json!({ "verified_records": records }),
                Err(reason) => json!({ "error": reason }),
            },
            "checks": result.checks.iter().map(|check| json!({
                "name": check.name,
                "kind": check.level.label(),
                "ok": check.ok,
                "detail": check.detail,
            })).collect::<Vec<_>>(),
            "note": result.outcome.note,
            "agent_stdout_tail": result.outcome.stdout_tail,
            "agent_stderr_tail": result.outcome.stderr_tail,
        })).collect::<Vec<_>>(),
    })
}

fn write_report(agent: AgentKind, version: &str, results: &[ScenarioResult]) {
    let dir = env::var_os(REPORT_DIR_ENV)
        .map(PathBuf::from)
        .unwrap_or_else(|| env::temp_dir().join("automexia-real-sessions"));
    fs::create_dir_all(&dir).expect("create the report folder");
    let stem = agent.id();
    fs::write(
        dir.join(format!("{stem}.json")),
        serde_json::to_string_pretty(&report_json(agent, version, results))
            .expect("serialize the report"),
    )
    .expect("write the JSON report");
    fs::write(
        dir.join(format!("{stem}.md")),
        markdown(agent, version, results),
    )
    .expect("write the Markdown report");
}

// ---- finding things -------------------------------------------------------

/// The file names a program may have on this platform. On Windows an agent
/// installed with npm is a `.cmd` shim; the extensionless file beside it is a
/// shell script Windows cannot start.
fn executable_names(program: &str) -> Vec<String> {
    if cfg!(windows) {
        vec![format!("{program}.exe"), format!("{program}.cmd")]
    } else {
        vec![program.to_owned()]
    }
}

fn find_on_path(program: &str, path: &OsStr) -> Option<PathBuf> {
    let names = executable_names(program);
    env::split_paths(path).find_map(|directory| {
        names
            .iter()
            .map(|name| directory.join(name))
            .find(|candidate| candidate.is_file())
    })
}

fn required_variable(name: &str) -> String {
    match env::var(name) {
        Ok(value) if !value.trim().is_empty() => value,
        _ => panic!(
            "{name} is not set. The Real agent sessions workflow sets it from a repository \
             secret; a run without it checked nothing."
        ),
    }
}

fn optional_variable(name: &str) -> Option<String> {
    env::var(name).ok().filter(|value| !value.trim().is_empty())
}

fn hook_program() -> PathBuf {
    if let Some(path) = env::var_os(HOOK_ENV) {
        return PathBuf::from(path);
    }
    // The test program is `<target>/<profile>/deps/real_sessions-<hash>`, and
    // `cargo build --example real_session_hook` writes next to `deps`.
    let program = env::current_exe().expect("the test program's own path");
    let profile = program
        .parent()
        .and_then(Path::parent)
        .expect("the target folder of the test program");
    let path = profile
        .join("examples")
        .join(format!("real_session_hook{}", env::consts::EXE_SUFFIX));
    assert!(
        path.is_file(),
        "the hook program {} is missing; build it with \
         `cargo build -p automexia-agent-workspace --example real_session_hook`",
        path.display()
    );
    path
}

fn version_of(executable: &Path) -> String {
    Command::new(executable)
        .arg("--version")
        .output()
        .ok()
        .map(|output| {
            let mut text = String::from_utf8_lossy(&output.stdout).into_owned();
            if text.trim().is_empty() {
                text = String::from_utf8_lossy(&output.stderr).into_owned();
            }
            text.lines()
                .next()
                .unwrap_or("")
                .trim()
                .chars()
                .take(80)
                .collect()
        })
        .filter(|version: &String| !version.is_empty())
        .unwrap_or_else(|| "unknown".to_owned())
}

// ---- one scenario ---------------------------------------------------------

struct Tools {
    executable: PathBuf,
    hook: PathBuf,
    key: String,
    model: Option<String>,
}

/// Where the agent-wide flag that trusts hooks goes on the Codex command line.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Placement {
    AfterExec,
    BeforeExec,
}

struct Folders {
    _root: tempfile::TempDir,
    work: PathBuf,
    config: PathBuf,
    spool: PathBuf,
    rules: PathBuf,
    audit: PathBuf,
    trace: PathBuf,
    stdout: PathBuf,
    stderr: PathBuf,
}

impl Folders {
    fn new() -> Self {
        let root = tempfile::tempdir().expect("create a scratch folder");
        let base = root.path().to_owned();
        let work = base.join("work");
        let config = base.join("config");
        fs::create_dir_all(&work).expect("create the working folder");
        fs::create_dir_all(&config).expect("create the agent configuration folder");
        Self {
            work,
            config,
            spool: base.join("spool"),
            rules: base.join("rules.toml"),
            audit: base.join("audit").join("audit.jsonl"),
            trace: base.join("trace.jsonl"),
            stdout: base.join("agent.stdout"),
            stderr: base.join("agent.stderr"),
            _root: root,
        }
    }
}

/// `AgentKind` may grow; an agent this driver does not know has no scenarios.
fn unsupported(agent: AgentKind) -> ! {
    panic!(
        "the real-session driver does not know {}",
        agent.display_name()
    )
}

fn hook_style() -> CommandStyle {
    // What the product chooses by default on each platform.
    if cfg!(windows) {
        CommandStyle::PowerShell
    } else {
        CommandStyle::Posix
    }
}

/// Install the hooks the product writes into the isolated configuration.
fn install_hooks(agent: AgentKind, config: &Path) {
    let file = match agent {
        AgentKind::ClaudeCode => "settings.json",
        AgentKind::Codex => "hooks.json",
        other => unsupported(other),
    };
    let path = config.join(file);
    let plan = installer::plan_install(None, agent, hook_style())
        .expect("plan the hook installation");
    installer::apply(&path, &plan).expect("write the hook configuration");
}

fn agent_arguments(
    agent: AgentKind,
    scenario: &Scenario,
    tools: &Tools,
    placement: Placement,
) -> Vec<OsString> {
    let mut arguments: Vec<OsString> = Vec::new();
    match agent {
        AgentKind::ClaudeCode => {
            arguments.extend(
                ["-p", scenario.prompt().as_str(), "--output-format", "json"]
                    .map(OsString::from),
            );
            arguments.extend(["--max-budget-usd", SPEND_LIMIT_USD].map(OsString::from));
            if let Some(model) = &tools.model {
                arguments.extend(["--model", model.as_str()].map(OsString::from));
            }
        }
        AgentKind::Codex => {
            // A shell that Codex's sandbox lets write in the working folder
            // never needs approval; a read-only one has to ask.
            let sandbox = match scenario.expectation {
                Expectation::CardApproved | Expectation::CardDenied => "read-only",
                Expectation::RuleAllows | Expectation::RuleDenies => "workspace-write",
            };
            if placement == Placement::BeforeExec {
                arguments.push(BYPASS_HOOK_TRUST.into());
            }
            arguments.push("exec".into());
            if placement == Placement::AfterExec {
                arguments.push(BYPASS_HOOK_TRUST.into());
            }
            arguments.extend(
                ["--skip-git-repo-check", "--ephemeral", "--sandbox", sandbox]
                    .map(OsString::from),
            );
            if let Some(model) = &tools.model {
                arguments.extend(["--model", model.as_str()].map(OsString::from));
            }
            arguments.push(scenario.prompt().into());
        }
        other => unsupported(other),
    }
    arguments
}

fn spawn_agent(
    agent: AgentKind,
    scenario: &Scenario,
    tools: &Tools,
    folders: &Folders,
    pane: &PaneId,
    placement: Placement,
) -> std::io::Result<Child> {
    let mut command = Command::new(&tools.executable);
    command
        .args(agent_arguments(agent, scenario, tools, placement))
        .current_dir(&folders.work)
        .stdin(Stdio::null())
        .stdout(Stdio::from(File::create(&folders.stdout)?))
        .stderr(Stdio::from(File::create(&folders.stderr)?));
    for variable in KEY_VARIABLES {
        command.env_remove(variable);
    }
    command
        .env(SPOOL_ENV, &folders.spool)
        .env(PANE_ENV, pane.as_str())
        .env(ON_ERROR_ENV, "defer")
        .env(CLI_ENV, &tools.hook)
        .env(TRACE_ENV, &folders.trace);
    match agent {
        AgentKind::ClaudeCode => {
            command
                .env("ANTHROPIC_API_KEY", &tools.key)
                .env("CLAUDE_CONFIG_DIR", &folders.config)
                .env("DISABLE_AUTOUPDATER", "1");
        }
        AgentKind::Codex => {
            command
                .env("CODEX_API_KEY", &tools.key)
                .env("CODEX_HOME", &folders.config);
        }
        other => unsupported(other),
    }
    command.spawn()
}

/// Pump the host and answer cards until the agent exits or the time is up.
/// Returns the tool of each card and whether the agent had to be stopped.
fn drive(
    host: &mut Host<FileAuditLog, SystemClock>,
    child: &mut Child,
    scenario: &Scenario,
) -> (Vec<String>, bool) {
    let deadline = Instant::now() + SCENARIO_TIMEOUT;
    let mut answered = BTreeSet::new();
    let mut cards = Vec::new();
    let timed_out = loop {
        host.pump();
        let snapshot = host.workspace().snapshot();
        for card in snapshot.pending {
            if answered.insert(card.id) {
                cards.push(card.tool.clone());
                host.command(scenario.answer(card.id));
            }
        }
        if !matches!(child.try_wait(), Ok(None)) {
            break false;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            break true;
        }
        sleep(POLL);
    };
    for _ in 0..DRAIN_PUMPS {
        host.pump();
        sleep(POLL);
    }
    (cards, timed_out)
}

fn tail(path: &Path, secrets: &[&str]) -> String {
    let mut text = fs::read(path)
        .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
        .unwrap_or_default();
    for secret in secrets.iter().filter(|secret| !secret.is_empty()) {
        text = text.replace(secret, "[redacted]");
    }
    let count = text.chars().count();
    text.chars()
        .skip(count.saturating_sub(TAIL_CHARS))
        .collect()
}

fn read_trace(path: &Path) -> Vec<TraceLine> {
    fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .map(|value| TraceLine {
            event: value["event"].as_str().unwrap_or("").to_owned(),
            tool: value["tool"].as_str().map(str::to_owned),
            answered: value["answered"].as_bool().unwrap_or(false),
        })
        .collect()
}

fn read_audit(path: &Path) -> Vec<AuditLine> {
    fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .filter_map(|line| serde_json::from_str::<AuditRecord>(line).ok())
        .map(|record| AuditLine {
            event: record.event,
            decision: record.decision,
            source: record.source,
        })
        .collect()
}

fn run_scenario(
    agent: AgentKind,
    scenario: &Scenario,
    tools: &Tools,
    placement: Placement,
) -> Outcome {
    let folders = Folders::new();
    install_hooks(agent, &folders.config);
    let pane = PaneId::new(format!("real-{}", scenario.name)).expect("a valid pane name");

    // The host reads the rules from a file, as the board does.
    fs::write(&folders.rules, scenario.rules).expect("write the rules");
    let log = FileAuditLog::open(&folders.audit, AuditLimits::default())
        .expect("open the audit log");
    let workspace = Workspace::new(RuleSet::default(), log, SystemClock);
    let mut host = Host::start(
        Spool::new(&folders.spool),
        workspace,
        SystemClock,
        std::process::id(),
        Some(folders.rules.clone()),
    )
    .expect("start the host");

    let spawned = spawn_agent(agent, scenario, tools, &folders, &pane, placement);
    let (cards, timed_out, exit, succeeded) = match spawned {
        Ok(mut child) => {
            let (cards, timed_out) = drive(&mut host, &mut child, scenario);
            match child.wait() {
                Ok(status) => (cards, timed_out, status.to_string(), status.success()),
                Err(error) => (cards, timed_out, format!("wait failed: {error}"), false),
            }
        }
        Err(error) => (
            Vec::new(),
            false,
            format!("could not start: {error}"),
            false,
        ),
    };
    host.shutdown();
    // Release the audit log before reading it back: it holds a lock.
    drop(host);

    let secrets = [tools.key.as_str()];
    Outcome {
        exit,
        succeeded,
        timed_out,
        marker_exists: folders.work.join(scenario.marker).exists(),
        cards,
        trace: read_trace(&folders.trace),
        audit: read_audit(&folders.audit),
        chain: verify_log(&folders.audit)
            .map(|report| report.records)
            .map_err(|error| error.to_string()),
        stdout_tail: tail(&folders.stdout, &secrets),
        stderr_tail: tail(&folders.stderr, &secrets),
        note: String::new(),
    }
}

/// Run a scenario. Codex documents the hook-trust flag as global without
/// saying where it may stand on the `exec` command line, so a run that its own
/// argument parser rejects is repeated with the flag in front of `exec`.
fn run_with_fallback(agent: AgentKind, scenario: &Scenario, tools: &Tools) -> Outcome {
    let first = run_scenario(agent, scenario, tools, Placement::AfterExec);
    let rejected = agent == AgentKind::Codex
        && !first.succeeded
        && first.stderr_tail.contains("bypass-hook-trust");
    if !rejected {
        return first;
    }
    let mut second = run_scenario(agent, scenario, tools, Placement::BeforeExec);
    second.note = format!(
        "Codex rejected `{BYPASS_HOOK_TRUST}` after `exec`; this run puts it before `exec`."
    );
    second
}

fn run_agent(agent: AgentKind) {
    let (key_variable, model_variable, program) = match agent {
        AgentKind::ClaudeCode => (CLAUDE_KEY_ENV, CLAUDE_MODEL_ENV, "claude"),
        AgentKind::Codex => (CODEX_KEY_ENV, CODEX_MODEL_ENV, "codex"),
        other => unsupported(other),
    };
    let key = required_variable(key_variable);
    let path = env::var_os("PATH").expect("PATH is set");
    let executable = find_on_path(program, &path).unwrap_or_else(|| {
        panic!("`{program}` is not on PATH; the workflow installs it before this test")
    });
    let tools = Tools {
        executable,
        hook: hook_program(),
        key,
        model: optional_variable(model_variable),
    };
    let version = version_of(&tools.executable);

    let results: Vec<ScenarioResult> = SCENARIOS
        .iter()
        .map(|scenario| {
            let outcome = run_with_fallback(agent, scenario, &tools);
            let checks = checks_for(agent, scenario, &outcome);
            ScenarioResult {
                name: scenario.name,
                outcome,
                checks,
            }
        })
        .collect();
    write_report(agent, &version, &results);
    let failed = failures(&results);
    assert!(
        failed.is_empty(),
        "{} did not meet {} required check(s):\n{}",
        agent.display_name(),
        failed.len(),
        failed.join("\n")
    );
}

#[test]
#[ignore = "drives a real Claude Code with an API key; run by the Real agent sessions workflow"]
fn claude_code_runs_the_installed_hooks() {
    run_agent(AgentKind::ClaudeCode);
}

#[test]
#[ignore = "drives a real Codex with an API key; run by the Real agent sessions workflow"]
fn codex_runs_the_installed_hooks() {
    run_agent(AgentKind::Codex);
}

// ---- tests that run everywhere ----------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    fn outcome() -> Outcome {
        Outcome {
            exit: "exit status: 0".into(),
            succeeded: true,
            timed_out: false,
            marker_exists: false,
            cards: Vec::new(),
            trace: vec![
                TraceLine {
                    event: "PreToolUse".into(),
                    tool: Some("Bash".into()),
                    answered: true,
                },
                TraceLine {
                    event: "Stop".into(),
                    tool: None,
                    answered: false,
                },
            ],
            audit: vec![AuditLine {
                event: "tool.requested".into(),
                decision: Some("pass".into()),
                source: Some("default".into()),
            }],
            chain: Ok(1),
            stdout_tail: String::new(),
            stderr_tail: String::new(),
            note: String::new(),
        }
    }

    fn scenario(expectation: Expectation) -> &'static Scenario {
        SCENARIOS
            .iter()
            .find(|scenario| scenario.expectation == expectation)
            .expect("every expectation has a scenario")
    }

    fn unmet(checks: &[Check], level: Level) -> Vec<&'static str> {
        checks
            .iter()
            .filter(|check| check.level == level && !check.ok)
            .map(|check| check.name)
            .collect()
    }

    #[test]
    fn a_denied_command_that_ran_fails_the_run() {
        let mut ran = outcome();
        ran.marker_exists = true;
        ran.audit.push(AuditLine {
            event: "tool.requested".into(),
            decision: Some("deny".into()),
            source: Some("rule".into()),
        });
        let checks = checks_for(
            AgentKind::ClaudeCode,
            scenario(Expectation::RuleDenies),
            &ran,
        );
        assert_eq!(unmet(&checks, Level::Must), ["denied-command-did-not-run"]);

        ran.marker_exists = false;
        let checks = checks_for(
            AgentKind::ClaudeCode,
            scenario(Expectation::RuleDenies),
            &ran,
        );
        assert!(unmet(&checks, Level::Must).is_empty());
    }

    #[test]
    fn a_missing_hook_call_or_broken_chain_fails_every_scenario() {
        let mut silent = outcome();
        silent.trace.clear();
        silent.audit.clear();
        silent.chain = Err("failed verification at line 2".into());
        for scenario in &SCENARIOS {
            let checks = checks_for(AgentKind::Codex, scenario, &silent);
            let unmet = unmet(&checks, Level::Must);
            for name in [
                "agent-called-the-hook-before-the-tool",
                "automexia-recorded-the-tool-request",
                "audit-chain-verifies",
            ] {
                assert!(
                    unmet.contains(&name),
                    "{} should fail {name}",
                    scenario.name
                );
            }
        }
    }

    #[test]
    fn the_card_path_is_required_for_claude_code_and_observed_for_codex() {
        let approved = scenario(Expectation::CardApproved);
        let none = outcome();
        let claude = checks_for(AgentKind::ClaudeCode, approved, &none);
        assert_eq!(
            unmet(&claude, Level::Must),
            [
                "a-card-appeared",
                "approved-command-ran",
                "approval-was-recorded"
            ]
        );
        let codex = checks_for(AgentKind::Codex, approved, &none);
        assert!(unmet(&codex, Level::Must).is_empty());
        assert_eq!(
            unmet(&codex, Level::Observe),
            [
                "a-card-appeared",
                "approved-command-ran",
                "approval-was-recorded"
            ]
        );
    }

    #[test]
    fn an_approved_card_that_ran_the_command_meets_every_requirement() {
        let mut done = outcome();
        done.cards.push("Bash".into());
        done.marker_exists = true;
        done.audit.push(AuditLine {
            event: "approval.decided".into(),
            decision: Some("allow".into()),
            source: Some("user".into()),
        });
        let checks = checks_for(
            AgentKind::ClaudeCode,
            scenario(Expectation::CardApproved),
            &done,
        );
        assert!(unmet(&checks, Level::Must).is_empty());
        assert!(failures(&[ScenarioResult {
            name: "approved-on-card",
            outcome: done,
            checks,
        }])
        .is_empty());
    }

    #[test]
    fn cards_in_a_scenario_that_expects_none_are_refused() {
        for scenario in &SCENARIOS {
            let answer = scenario.answer(7);
            let approves = matches!(answer, BoardCommand::Approve(Some(7)));
            assert_eq!(
                approves,
                scenario.expectation == Expectation::CardApproved,
                "{}",
                scenario.name
            );
        }
    }

    #[test]
    fn every_scenario_names_a_distinct_marker_its_prompt_mentions() {
        let markers: BTreeSet<_> =
            SCENARIOS.iter().map(|scenario| scenario.marker).collect();
        assert_eq!(markers.len(), SCENARIOS.len());
        for scenario in &SCENARIOS {
            assert!(scenario.prompt().contains(scenario.marker));
            RuleSet::parse(scenario.rules).expect("the rules parse");
        }
    }

    #[test]
    fn the_report_lists_every_check_and_hides_table_breaking_text() {
        let mut shown = outcome();
        shown.note = "placed the flag before exec".into();
        let scenario = scenario(Expectation::RuleDenies);
        let mut checks = checks_for(AgentKind::Codex, scenario, &shown);
        checks[0].detail = "a|b\nc".into();
        let results = [ScenarioResult {
            name: scenario.name,
            outcome: shown,
            checks,
        }];
        let text = markdown(AgentKind::Codex, "codex 1.2.3", &results);
        assert!(text.contains("Codex real session"));
        assert!(text.contains("codex 1.2.3"));
        assert!(text.contains("| agent-ran | must | ok | a/b c |"));
        assert!(text.contains("placed the flag before exec"));
        let json = report_json(AgentKind::Codex, "codex 1.2.3", &results);
        assert_eq!(json["scenarios"][0]["name"], "blocked-by-rule");
        assert_eq!(json["scenarios"][0]["chain"]["verified_records"], 1);
    }

    #[test]
    fn an_agent_is_found_on_the_path_by_its_platform_names() {
        let first = tempfile::tempdir().unwrap();
        let second = tempfile::tempdir().unwrap();
        let names = executable_names("probe-agent");
        fs::write(second.path().join(&names[0]), b"").unwrap();
        let path = env::join_paths([first.path(), second.path()]).unwrap();
        assert_eq!(
            find_on_path("probe-agent", &path),
            Some(second.path().join(&names[0]))
        );
        assert_eq!(find_on_path("another-agent", &path), None);
    }

    #[test]
    fn tails_keep_the_end_and_never_show_a_key() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("out");
        let long = format!("{}KEY-VALUE end", "x".repeat(TAIL_CHARS * 2));
        fs::write(&file, long).unwrap();
        let shown = tail(&file, &["KEY-VALUE"]);
        assert!(shown.ends_with("[redacted] end"));
        assert!(shown.chars().count() <= TAIL_CHARS);
        assert!(!shown.contains("KEY-VALUE"));
        assert_eq!(tail(&dir.path().join("missing"), &[]), "");
    }

    #[test]
    fn codex_gets_the_trust_flag_where_the_placement_says_and_never_the_other_agent() {
        let tools = Tools {
            executable: PathBuf::from("agent"),
            hook: PathBuf::from("hook"),
            key: "k".into(),
            model: Some("model-x".into()),
        };
        let allows = scenario(Expectation::RuleAllows);
        let after =
            agent_arguments(AgentKind::Codex, allows, &tools, Placement::AfterExec);
        assert_eq!(after[0], "exec");
        assert_eq!(after[1], BYPASS_HOOK_TRUST);
        let before =
            agent_arguments(AgentKind::Codex, allows, &tools, Placement::BeforeExec);
        assert_eq!(before[0], BYPASS_HOOK_TRUST);
        assert_eq!(before[1], "exec");
        assert!(after.iter().any(|argument| argument == "workspace-write"));
        let asked = scenario(Expectation::CardApproved);
        let read_only =
            agent_arguments(AgentKind::Codex, asked, &tools, Placement::AfterExec);
        assert!(read_only.iter().any(|argument| argument == "read-only"));
        assert!(read_only.iter().any(|argument| argument == "model-x"));

        let claude =
            agent_arguments(AgentKind::ClaudeCode, allows, &tools, Placement::AfterExec);
        assert!(claude.iter().all(|argument| argument != BYPASS_HOOK_TRUST));
        assert_eq!(claude[0], "-p");
        assert!(claude.iter().any(|argument| argument == SPEND_LIMIT_USD));
    }
}
