//! The work one gated tool call costs inside Automexia, without file or
//! process I/O: reading the hook payload, reading the command, deciding by the
//! rules, hiding secrets, and sealing the audit record.
//!
//! The hook process spawn and the spool round trip dominate a real call; these
//! numbers show that Automexia's own decision work stays a small fraction.

use automexia_agent_workspace::adapter::adapter_for;
use automexia_agent_workspace::agent::{AgentKind, PaneId};
use automexia_agent_workspace::audit::{AuditEntry, AuditError, AuditSink, Chain};
use automexia_agent_workspace::command;
use automexia_agent_workspace::policy::RuleSet;
use automexia_agent_workspace::protocol::HookRequest;
use automexia_agent_workspace::service::{Handled, SystemClock, Workspace};
use criterion::{criterion_group, criterion_main, Criterion};
use std::hint::black_box;

const PAYLOAD: &[u8] = br#"{"session_id":"s-1","cwd":"/work/app","hook_event_name":"PermissionRequest","tool_name":"Bash","tool_input":{"command":"cd src && cargo test --workspace 2>&1 | tail -n 40","description":"Run the tests"}}"#;
const PIPELINE: &str = "cd src && cargo test --workspace 2>&1 | tail -n 40";
// Short placeholder values: long realistic ones would trip secret scanners.
const REDACTION_INPUT: &str =
    "curl -H 'Authorization: Bearer abc123' https://u:pw@example.invalid/v1 --token=abc123";

struct NullAudit;

impl AuditSink for NullAudit {
    fn append(&mut self, _entry: AuditEntry, _ts_ms: u64) -> Result<(), AuditError> {
        Ok(())
    }
}

fn hook_path(criterion: &mut Criterion) {
    let adapter = adapter_for(AgentKind::ClaudeCode);
    criterion.bench_function("parse_permission_request", |bencher| {
        bencher.iter(|| adapter.parse(black_box(PAYLOAD)).unwrap())
    });

    criterion.bench_function("analyze_pipeline", |bencher| {
        bencher.iter(|| command::analyze(black_box(PIPELINE)))
    });

    criterion.bench_function("redact_secrets", |bencher| {
        bencher.iter(|| command::redact(black_box(REDACTION_INPUT)))
    });

    let rules = RuleSet::parse(RuleSet::starter_file()).unwrap();
    let event = adapter.parse(PAYLOAD).unwrap();
    let call = event.tool.clone().expect("a tool call");
    criterion.bench_function("evaluate_starter_rules", |bencher| {
        bencher.iter(|| rules.evaluate(black_box(&call)))
    });

    let mut chain = Chain::genesis();
    criterion.bench_function("seal_audit_record", |bencher| {
        bencher.iter(|| {
            chain.seal(
                AuditEntry {
                    event: "tool.requested",
                    agent: "claude-code".to_owned(),
                    tool: Some("Bash".to_owned()),
                    command: Some(PIPELINE.to_owned()),
                    ..AuditEntry::default()
                },
                black_box(1_700_000_000_000),
            )
        })
    });

    let pane = PaneId::new("bench-1").unwrap();
    criterion.bench_function("handle_request_end_to_end", |bencher| {
        let mut workspace = Workspace::new(
            RuleSet::parse(RuleSet::starter_file()).unwrap(),
            NullAudit,
            SystemClock,
        );
        bencher.iter(|| {
            let handled = workspace.handle(HookRequest::new(pane.clone(), event.clone()));
            // An unanswered card would grow the queue; answer it as a user would.
            if let Handled::Pending(id) = handled {
                workspace
                    .resolve(id, automexia_agent_workspace::approval::UserDecision::Deny);
            }
        })
    });
}

criterion_group!(benches, hook_path);
criterion_main!(benches);
