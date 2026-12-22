//! The hook command a real agent runs during a real-session check.
//!
//! `tests/real_sessions.rs` installs the hooks the product writes and lets a real
//! Claude Code or Codex run them, with `AUTOMEXIA_AGENT_CLI` pointing here. The
//! console launcher `amx` serves exactly this argument shape with the same
//! function ([`automexia_agent_workspace::hook::serve`]), so what the agent
//! sends and what it is answered is the same, without building the whole
//! application on each runner. The launcher's own wiring has its own test,
//! `amx_agent_hook`.
//!
//! The one addition is a trace: when `AUTOMEXIA_REAL_SESSION_TRACE` names a
//! file, each run appends one line saying which event the agent sent, for which
//! tool, and whether and how it was answered. The trace records what the agent
//! side saw, which the host's audit log cannot show. It never holds a command,
//! a path or a prompt.

use std::env;
use std::fs::OpenOptions;
use std::io::{self, Cursor, Write};

use automexia_agent_workspace::agent::AgentKind;
use automexia_agent_workspace::hook;
use automexia_agent_workspace::MAX_MESSAGE_BYTES;
use serde_json::{json, Value};

/// The file each run appends its trace line to.
const TRACE_ENV: &str = "AUTOMEXIA_REAL_SESSION_TRACE";
/// Longest answer text kept in the trace.
const ANSWER_CHARS: usize = 300;

fn main() {
    let arguments: Vec<String> = env::args().skip(1).collect();
    let words: Vec<&str> = arguments.iter().map(String::as_str).collect();
    let agent = match words.as_slice() {
        ["agent", "hook", "--agent", id] => {
            AgentKind::ALL.into_iter().find(|kind| kind.id() == *id)
        }
        _ => None,
    };
    let Some(agent) = agent else {
        // Like the product's hook, never fail: the agent reads an exit code as
        // a verdict.
        eprintln!("real_session_hook: expected `agent hook --agent <id>`");
        return;
    };
    let payload =
        hook::read_payload(io::stdin().lock(), MAX_MESSAGE_BYTES).unwrap_or_default();
    let mut answer = Vec::new();
    hook::serve(
        agent,
        Cursor::new(&payload),
        false,
        &mut answer,
        io::stderr(),
        &|name| env::var(name).ok(),
    );
    trace(agent, &payload, &answer);
    let mut stdout = io::stdout();
    let _ = stdout.write_all(&answer).and_then(|()| stdout.flush());
}

fn trace(agent: AgentKind, payload: &[u8], answer: &[u8]) {
    let Some(path) = env::var_os(TRACE_ENV) else {
        return;
    };
    let value: Value = serde_json::from_slice(payload).unwrap_or(Value::Null);
    let text = |key: &str| value.get(key).and_then(Value::as_str).map(str::to_owned);
    let line = json!({
        "agent": agent.id(),
        "event": text("hook_event_name"),
        "tool": text("tool_name"),
        "answered": !answer.is_empty(),
        "answer": String::from_utf8_lossy(answer)
            .chars()
            .take(ANSWER_CHARS)
            .collect::<String>(),
    });
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(file, "{line}");
    }
}
