//! What a hook process does, from the payload on standard input to the bytes
//! for standard output.
//!
//! The function takes everything it needs as arguments (the environment is
//! read by the caller), so it is testable against a fake host and never
//! surprises a caller with hidden I/O. Its guiding rule: when in doubt, say
//! nothing. An empty answer makes the agent continue with its own prompts, so
//! a missing host, an unknown payload or a full disk can never block work
//! unless the user chose [`ErrorMode::Deny`].

use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::adapter::adapter_for;
use crate::agent::{AgentKind, PaneId};
use crate::checkpoint;
use crate::event::{EventKind, Outcome};
use crate::protocol::HookRequest;
use crate::spool::{AwaitError, Spool, HOST_STALE_AFTER};
use crate::worktree::SystemGit;
use crate::MAX_MESSAGE_BYTES;

/// Extra time to wait beyond the host's own approval timeout.
const GRACE: Duration = Duration::from_secs(5);
/// Longest pause between looks for an answer; the wait starts at one
/// millisecond and grows towards this (see [`crate::spool::next_poll`]).
const POLL: Duration = Duration::from_millis(40);
/// Longest a hook waits for an answer. Agents give a hook ten minutes by
/// default, and the longest approval timeout a rule file may ask for is nine.
pub const MAX_HOOK_WAIT: Duration = Duration::from_secs(570);
/// What is read and thrown away after an oversized payload so the agent never
/// meets a closed pipe.
const DRAIN_LIMIT: u64 = 16 * 1024 * 1024;

/// The variables an Automexia pane sets so an agent's hook can find the host.
pub const SPOOL_ENV: &str = "AUTOMEXIA_AGENT_SPOOL";
/// Identifies the pane an agent runs in.
pub const PANE_ENV: &str = "AUTOMEXIA_AGENT_PANE";
/// `deny` blocks gated calls when the host cannot answer; anything else defers.
pub const ON_ERROR_ENV: &str = "AUTOMEXIA_AGENT_ON_ERROR";
/// `on` saves a checkpoint of the project before each prompt.
pub const CHECKPOINTS_ENV: &str = "AUTOMEXIA_AGENT_CHECKPOINTS";
/// Any non-empty value prints a diagnostic note when a hook says nothing.
pub const DEBUG_ENV: &str = "AUTOMEXIA_AGENT_DEBUG";

/// What to do when Automexia cannot be asked about a gating event.
#[derive(
    Clone, Copy, Debug, Default, Eq, PartialEq, serde::Deserialize, serde::Serialize,
)]
#[serde(rename_all = "kebab-case")]
pub enum ErrorMode {
    /// Say nothing; the agent shows its own prompt. The safe default.
    #[default]
    Defer,
    /// Block the call. Every gated tool call then needs a running host.
    Deny,
}

impl ErrorMode {
    /// The value a pane carries in [`ON_ERROR_ENV`]; [`config_from_env`] reads
    /// it back.
    pub const fn variable_value(self) -> &'static str {
        match self {
            Self::Defer => "defer",
            Self::Deny => "deny",
        }
    }
}

#[derive(Clone, Debug)]
pub struct HookConfig {
    /// The pane this agent runs in, from the pane's environment.
    pub pane: Option<PaneId>,
    /// The spool directory, from the pane's environment.
    pub spool_dir: Option<PathBuf>,
    pub on_error: ErrorMode,
    /// Save a copy of the project's files before each prompt.
    pub checkpoints: bool,
    /// Longest wait for an answer, whatever the host announces.
    pub max_wait: Duration,
}

/// The result of one hook run.
#[derive(Debug, Eq, PartialEq)]
pub struct HookRun {
    /// Bytes for standard output. Empty means no opinion.
    pub stdout: Vec<u8>,
    /// A short reason for a diagnostic, shown only when the user asks.
    pub note: Option<String>,
}

impl HookRun {
    fn silent(note: impl Into<Option<String>>) -> Self {
        Self {
            stdout: Vec::new(),
            note: note.into(),
        }
    }
}

/// The hook configuration an Automexia pane describes through `env`, which
/// returns a variable's value. Empty values count as unset.
pub fn config_from_env(env: &dyn Fn(&str) -> Option<String>) -> HookConfig {
    let get = |name: &str| env(name).filter(|value| !value.is_empty());
    HookConfig {
        pane: get(PANE_ENV).and_then(|value| PaneId::new(&value).ok()),
        spool_dir: get(SPOOL_ENV).map(PathBuf::from),
        on_error: match get(ON_ERROR_ENV).as_deref() {
            Some("deny") => ErrorMode::Deny,
            _ => ErrorMode::Defer,
        },
        checkpoints: get(CHECKPOINTS_ENV).as_deref() == Some("on"),
        max_wait: MAX_HOOK_WAIT,
    }
}

/// Read at most `limit` bytes, then discard the rest of an oversized payload.
pub fn read_payload(mut reader: impl Read, limit: usize) -> io::Result<Vec<u8>> {
    let mut payload = Vec::new();
    reader
        .by_ref()
        .take(limit as u64 + 1)
        .read_to_end(&mut payload)?;
    if payload.len() > limit {
        io::copy(&mut reader.by_ref().take(DRAIN_LIMIT), &mut io::sink())?;
    }
    Ok(payload)
}

/// Everything a hook process does, given its streams and environment.
///
/// The hook never fails: an error would be read by the agent as a verdict,
/// and "no opinion" is always safe, because the agent then asks in its own
/// prompt. Both the full application and the small console launcher call this,
/// so a hook behaves identically whichever executable the agent starts.
pub fn serve(
    agent: AgentKind,
    stdin: impl Read,
    stdin_is_terminal: bool,
    mut stdout: impl Write,
    mut stderr: impl Write,
    env: &dyn Fn(&str) -> Option<String>,
) {
    let debug = env(DEBUG_ENV).is_some_and(|value| !value.is_empty());
    if stdin_is_terminal {
        let _ = writeln!(
            stderr,
            "`automexia agent hook` is run by an agent and reads its event from standard input."
        );
        return;
    }
    let config = config_from_env(env);
    let payload = read_payload(stdin, MAX_MESSAGE_BYTES).unwrap_or_default();
    let run = run_hook(agent, &payload, &config);
    if !run.stdout.is_empty() {
        // A closed pipe means the agent stopped waiting; there is nobody to tell.
        let _ = stdout.write_all(&run.stdout).and_then(|()| stdout.flush());
    }
    if debug {
        if let Some(note) = run.note {
            let _ = writeln!(stderr, "automexia agent hook: {note}");
        }
    }
}

/// Run one hook for `agent` with `payload` as its standard input.
pub fn run_hook(agent: AgentKind, payload: &[u8], config: &HookConfig) -> HookRun {
    let (Some(pane), Some(dir)) = (&config.pane, &config.spool_dir) else {
        // Not started by Automexia: stay out of the way.
        return HookRun::silent(None);
    };
    // Saved before the board is told anything: a checkpoint needs no board.
    let missed = config
        .checkpoints
        .then(|| std::env::current_dir().ok())
        .flatten()
        .and_then(|folder| {
            checkpoint::on_prompt(SystemGit::new(), agent, payload, &folder)
        });
    let mut run = report(agent, payload, config, pane, dir);
    run.note = run.note.or(missed);
    run
}

/// Keep the note of which agent works in this pane up to date.
fn note_pane(spool: &Spool, pane: &PaneId, agent: AgentKind, event: EventKind) {
    match event {
        EventKind::SessionStart | EventKind::UserPrompt => {
            let _ = spool.note_agent(pane, agent);
        }
        EventKind::SessionEnd => spool.forget_agent(pane),
        _ => {}
    }
}

/// Tell the board about one event and wait for its answer where one is due.
fn report(
    agent: AgentKind,
    payload: &[u8],
    config: &HookConfig,
    pane: &PaneId,
    dir: &Path,
) -> HookRun {
    let adapter = adapter_for(agent);
    let event = match adapter.parse(payload) {
        Ok(event) => event,
        Err(error) => return HookRun::silent(format!("ignored hook payload: {error}")),
    };
    note_pane(&Spool::new(dir), pane, agent, event.kind);
    let denied = |reason: &str| HookRun {
        stdout: adapter.encode(
            &event,
            &Outcome::Deny {
                reason: reason.into(),
            },
        ),
        note: Some(reason.to_owned()),
    };
    let expects_answer = event.kind.expects_decision();
    let spool = Spool::new(dir);
    let Some(host) = spool.host(HOST_STALE_AFTER) else {
        return if expects_answer && config.on_error == ErrorMode::Deny {
            denied("Automexia is not running to answer, and your rules say to block.")
        } else {
            HookRun::silent("no Automexia host is running".to_owned())
        };
    };
    let request = HookRequest::new(pane.clone(), event.clone());
    if let Err(error) = spool.submit(&request) {
        return if expects_answer && config.on_error == ErrorMode::Deny {
            denied("Automexia could not be reached, and your rules say to block.")
        } else {
            HookRun::silent(format!("could not reach Automexia: {error}"))
        };
    }
    if !expects_answer {
        return HookRun::silent(None);
    }
    let wait = Duration::from_secs(host.approval_timeout_secs)
        .saturating_add(GRACE)
        .min(config.max_wait);
    match spool.await_response(&request.id, wait, POLL) {
        Ok(response) => HookRun {
            stdout: adapter.encode(&event, &response.outcome),
            note: None,
        },
        Err(error) => {
            spool.withdraw(&request.id);
            if config.on_error == ErrorMode::Deny
                && !matches!(error, AwaitError::Invalid(_))
            {
                denied("Automexia did not answer, and your rules say to block.")
            } else {
                HookRun::silent(error.to_string())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;

    use super::*;
    use crate::protocol::{HookResponse, PROTOCOL_VERSION};
    use crate::spool::{Drained, HostInfo};

    const PERMISSION: &[u8] = br#"{"session_id":"s","cwd":"/w","hook_event_name":"PermissionRequest","tool_name":"Bash","tool_input":{"command":"make"}}"#;
    const STOP: &[u8] = br#"{"session_id":"s","hook_event_name":"Stop"}"#;

    fn config(dir: &std::path::Path, on_error: ErrorMode) -> HookConfig {
        HookConfig {
            pane: Some(PaneId::new("inst-1").unwrap()),
            spool_dir: Some(dir.to_path_buf()),
            on_error,
            checkpoints: false,
            max_wait: Duration::from_secs(3),
        }
    }

    fn live_host(spool: &Spool) {
        spool.prepare().unwrap();
        spool
            .heartbeat(&HostInfo {
                v: PROTOCOL_VERSION,
                pid: 1,
                started_ms: 0,
                approval_timeout_secs: 1,
            })
            .unwrap();
    }

    /// A host that answers every request with `outcome` until told to stop.
    fn answering_host(
        spool: Spool,
        outcome: Outcome,
    ) -> (Arc<AtomicBool>, std::thread::JoinHandle<usize>) {
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let handle = std::thread::spawn(move || {
            let mut seen = 0;
            while !flag.load(Ordering::Relaxed) {
                for item in spool.drain_requests(8) {
                    if let Drained::Request(request) = item {
                        seen += 1;
                        if request.event.kind.expects_decision() {
                            spool
                                .respond(&HookResponse::new(request.id, outcome.clone()))
                                .unwrap();
                        }
                    }
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            seen
        });
        (stop, handle)
    }

    #[test]
    fn the_pane_is_noted_even_without_a_board_and_forgotten_at_the_end() {
        let dir = tempfile::tempdir().unwrap();
        let cfg = config(dir.path(), ErrorMode::Defer);
        let pane = cfg.pane.clone().unwrap();
        let spool = Spool::new(dir.path());
        let start = br#"{"session_id":"s","cwd":"/w","hook_event_name":"SessionStart"}"#;
        run_hook(AgentKind::Codex, start, &cfg);
        assert_eq!(spool.agent_in(&pane), Some(AgentKind::Codex));
        let end = br#"{"session_id":"s","hook_event_name":"SessionEnd"}"#;
        run_hook(AgentKind::Codex, end, &cfg);
        assert_eq!(spool.agent_in(&pane), None);
    }

    #[test]
    fn outside_automexia_the_hook_is_invisible() {
        let none = HookConfig {
            pane: None,
            spool_dir: None,
            on_error: ErrorMode::Deny,
            checkpoints: true,
            max_wait: Duration::from_secs(1),
        };
        assert_eq!(
            run_hook(AgentKind::ClaudeCode, PERMISSION, &none),
            HookRun {
                stdout: vec![],
                note: None
            }
        );
    }

    fn env_of(
        dir: &std::path::Path,
        extra: &'static [(&'static str, &'static str)],
    ) -> impl Fn(&str) -> Option<String> {
        let dir = dir.to_string_lossy().into_owned();
        move |name| match name {
            SPOOL_ENV => Some(dir.clone()),
            PANE_ENV => Some("inst-1".to_owned()),
            other => extra
                .iter()
                .find(|(key, _)| *key == other)
                .map(|(_, value)| (*value).to_owned()),
        }
    }

    #[test]
    fn what_a_pane_carries_is_what_the_hook_reads_back() {
        let dir = tempfile::tempdir().unwrap();
        for (mode, text) in [(ErrorMode::Defer, "defer"), (ErrorMode::Deny, "deny")] {
            assert_eq!(mode.variable_value(), text);
            let spool = dir.path().to_string_lossy().into_owned();
            let env = move |name: &str| match name {
                ON_ERROR_ENV => Some(mode.variable_value().to_owned()),
                SPOOL_ENV => Some(spool.clone()),
                _ => None,
            };
            assert_eq!(config_from_env(&env).on_error, mode);
        }
        let on = |name: &str| (name == CHECKPOINTS_ENV).then(|| "on".to_owned());
        assert!(config_from_env(&on).checkpoints);
        assert!(!config_from_env(&|_| None).checkpoints, "only when asked");
    }

    #[test]
    fn configuration_comes_only_from_the_pane_environment() {
        let dir = tempfile::tempdir().unwrap();
        let env = env_of(dir.path(), &[(ON_ERROR_ENV, "deny")]);
        let config = config_from_env(&env);
        assert_eq!(config.pane, PaneId::new("inst-1").ok());
        assert_eq!(config.spool_dir.as_deref(), Some(dir.path()));
        assert_eq!(config.on_error, ErrorMode::Deny);
        assert_eq!(config.max_wait, MAX_HOOK_WAIT);
        // Empty, missing and unknown values are never an opinion.
        let blank = config_from_env(&|name| {
            (name == ON_ERROR_ENV || name == SPOOL_ENV || name == PANE_ENV)
                .then(String::new)
        });
        assert_eq!(blank.pane, None);
        assert_eq!(blank.spool_dir, None);
        assert_eq!(blank.on_error, ErrorMode::Defer);
        assert_eq!(config_from_env(&|_| None).on_error, ErrorMode::Defer);
        let unknown =
            config_from_env(&|name| (name == ON_ERROR_ENV).then(|| "block".to_owned()));
        assert_eq!(unknown.on_error, ErrorMode::Defer);
        let unsafe_pane =
            config_from_env(&|name| (name == PANE_ENV).then(|| "../escape".to_owned()));
        assert!(unsafe_pane.pane.is_none(), "an unsafe pane id is dropped");
        assert!(MAX_HOOK_WAIT < Duration::from_secs(600));
    }

    #[test]
    fn serving_a_hook_writes_the_hosts_decision_to_standard_output() {
        let dir = tempfile::tempdir().unwrap();
        let spool = Spool::new(dir.path());
        live_host(&spool);
        let (stop, host) = answering_host(spool.clone(), Outcome::Allow);
        let (mut out, mut err) = (Vec::new(), Vec::new());
        serve(
            AgentKind::Codex,
            PERMISSION,
            false,
            &mut out,
            &mut err,
            &env_of(dir.path(), &[]),
        );
        stop.store(true, Ordering::Relaxed);
        host.join().unwrap();
        let answer: serde_json::Value = serde_json::from_slice(&out).unwrap();
        assert_eq!(
            answer["hookSpecificOutput"]["decision"]["behavior"],
            "allow"
        );
        assert!(err.is_empty(), "no diagnostics without the debug variable");
    }

    #[test]
    fn serving_a_hook_stays_silent_unless_asked_and_never_reads_a_terminal() {
        let dir = tempfile::tempdir().unwrap();
        let (mut out, mut err) = (Vec::new(), Vec::new());
        // No host: no opinion, and the reason appears only with the debug flag.
        serve(
            AgentKind::Codex,
            PERMISSION,
            false,
            &mut out,
            &mut err,
            &env_of(dir.path(), &[]),
        );
        assert!(out.is_empty() && err.is_empty());
        serve(
            AgentKind::Codex,
            PERMISSION,
            false,
            &mut out,
            &mut err,
            &env_of(dir.path(), &[(DEBUG_ENV, "1")]),
        );
        assert!(out.is_empty());
        assert!(String::from_utf8(err.clone())
            .unwrap()
            .contains("no Automexia host"));
        // A person typing the command gets a hint instead of a blocked read.
        let mut hint = Vec::new();
        serve(
            AgentKind::Codex,
            std::io::empty(),
            true,
            &mut out,
            &mut hint,
            &env_of(dir.path(), &[]),
        );
        assert!(out.is_empty());
        assert!(String::from_utf8(hint).unwrap().contains("run by an agent"));
    }

    #[test]
    fn oversized_payloads_are_bounded_and_drained() {
        let payload =
            read_payload(std::io::Cursor::new(b"{\"a\":1}".to_vec()), 64).unwrap();
        assert_eq!(payload, b"{\"a\":1}");
        let mut source = std::io::Cursor::new(vec![b'x'; 300]);
        let payload = read_payload(&mut source, 100).unwrap();
        assert_eq!(
            payload.len(),
            101,
            "one byte over the limit proves it is over"
        );
        assert_eq!(
            source.position(),
            300,
            "the rest is consumed so the agent never meets a closed pipe"
        );
    }

    #[test]
    fn garbage_and_missing_hosts_defer_by_default() {
        let dir = tempfile::tempdir().unwrap();
        let cfg = config(dir.path(), ErrorMode::Defer);
        assert!(run_hook(AgentKind::Codex, b"{", &cfg).stdout.is_empty());
        let run = run_hook(AgentKind::Codex, PERMISSION, &cfg);
        assert!(run.stdout.is_empty());
        assert!(run.note.unwrap().contains("no Automexia host"));
    }

    #[test]
    fn fail_closed_blocks_only_gating_events() {
        let dir = tempfile::tempdir().unwrap();
        let cfg = config(dir.path(), ErrorMode::Deny);
        let blocked: serde_json::Value = serde_json::from_slice(
            &run_hook(AgentKind::ClaudeCode, PERMISSION, &cfg).stdout,
        )
        .unwrap();
        assert_eq!(
            blocked["hookSpecificOutput"]["decision"]["behavior"],
            "deny"
        );
        assert!(run_hook(AgentKind::ClaudeCode, STOP, &cfg)
            .stdout
            .is_empty());
    }

    #[test]
    fn a_decision_from_the_host_reaches_the_agent() {
        let dir = tempfile::tempdir().unwrap();
        let spool = Spool::new(dir.path());
        live_host(&spool);
        let (stop, host) = answering_host(spool.clone(), Outcome::Allow);
        let run = run_hook(
            AgentKind::Codex,
            PERMISSION,
            &config(dir.path(), ErrorMode::Defer),
        );
        stop.store(true, Ordering::Relaxed);
        host.join().unwrap();
        let answer: serde_json::Value = serde_json::from_slice(&run.stdout).unwrap();
        assert_eq!(
            answer["hookSpecificOutput"]["decision"]["behavior"],
            "allow"
        );
    }

    #[test]
    fn state_events_are_delivered_without_waiting() {
        let dir = tempfile::tempdir().unwrap();
        let spool = Spool::new(dir.path());
        live_host(&spool);
        let started = std::time::Instant::now();
        let run = run_hook(
            AgentKind::ClaudeCode,
            STOP,
            &config(dir.path(), ErrorMode::Defer),
        );
        assert!(run.stdout.is_empty() && started.elapsed() < Duration::from_secs(1));
        assert_eq!(spool.drain_requests(10).len(), 1);
    }

    #[test]
    fn an_unresponsive_host_ends_the_wait_and_withdraws_the_request() {
        let dir = tempfile::tempdir().unwrap();
        let spool = Spool::new(dir.path());
        live_host(&spool);
        let mut cfg = config(dir.path(), ErrorMode::Defer);
        cfg.max_wait = Duration::from_millis(150);
        let run = run_hook(AgentKind::ClaudeCode, PERMISSION, &cfg);
        assert!(run.stdout.is_empty());
        assert!(run.note.unwrap().contains("no answer"));
        assert!(
            spool.drain_requests(10).is_empty(),
            "the abandoned request is withdrawn"
        );
    }
}
