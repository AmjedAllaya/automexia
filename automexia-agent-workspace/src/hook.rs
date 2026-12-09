//! What a hook process does, from the payload on standard input to the bytes
//! for standard output.
//!
//! The function takes everything it needs as arguments (the environment is
//! read by the caller), so it is testable against a fake host and never
//! surprises a caller with hidden I/O. Its guiding rule: when in doubt, say
//! nothing. An empty answer makes the agent continue with its own prompts, so
//! a missing host, an unknown payload or a full disk can never block work
//! unless the user chose [`ErrorMode::Deny`].

use std::path::PathBuf;
use std::time::Duration;

use crate::adapter::adapter_for;
use crate::agent::{AgentKind, PaneId};
use crate::event::Outcome;
use crate::protocol::HookRequest;
use crate::spool::{AwaitError, Spool, HOST_STALE_AFTER};

/// Extra time to wait beyond the host's own approval timeout.
const GRACE: Duration = Duration::from_secs(5);
const POLL: Duration = Duration::from_millis(40);

/// What to do when Automexia cannot be asked about a gating event.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ErrorMode {
    /// Say nothing; the agent shows its own prompt. The safe default.
    #[default]
    Defer,
    /// Block the call. Every gated tool call then needs a running host.
    Deny,
}

#[derive(Clone, Debug)]
pub struct HookConfig {
    /// The pane this agent runs in, from the pane's environment.
    pub pane: Option<PaneId>,
    /// The spool directory, from the pane's environment.
    pub spool_dir: Option<PathBuf>,
    pub on_error: ErrorMode,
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

/// Run one hook for `agent` with `payload` as its standard input.
pub fn run_hook(agent: AgentKind, payload: &[u8], config: &HookConfig) -> HookRun {
    let (Some(pane), Some(dir)) = (&config.pane, &config.spool_dir) else {
        // Not started by Automexia: stay out of the way.
        return HookRun::silent(None);
    };
    let adapter = adapter_for(agent);
    let event = match adapter.parse(payload) {
        Ok(event) => event,
        Err(error) => return HookRun::silent(format!("ignored hook payload: {error}")),
    };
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
    fn outside_automexia_the_hook_is_invisible() {
        let none = HookConfig {
            pane: None,
            spool_dir: None,
            on_error: ErrorMode::Deny,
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
