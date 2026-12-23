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
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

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

criterion_group!(benches, hook_path, hook_round_trip);
criterion_main!(benches);

const ALLOWED: &[u8] = br#"{"session_id":"s-1","cwd":"/work/app","hook_event_name":"PermissionRequest","tool_name":"Bash","tool_input":{"command":"git status"}}"#;

/// How the host paces its loop in a round-trip measurement.
#[derive(Clone, Copy)]
enum Pace {
    /// What the board did before: a fixed 100 ms between looks.
    Fixed(Duration),
    /// The shipped adaptive pace.
    Adaptive,
}

/// A running host on its own thread, serving a private spool directory.
struct BenchHost {
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
    _directory: tempfile::TempDir,
    config: automexia_agent_workspace::hook::HookConfig,
}

impl BenchHost {
    fn start(pace: Pace) -> Self {
        use automexia_agent_workspace::cadence::PumpCadence;
        use automexia_agent_workspace::hook::{ErrorMode, HookConfig, MAX_HOOK_WAIT};
        use automexia_agent_workspace::host::Host;
        use automexia_agent_workspace::spool::Spool;
        let directory = tempfile::tempdir().unwrap();
        let spool_dir = directory.path().join("spool");
        let workspace = Workspace::new(
            RuleSet::parse(RuleSet::starter_file()).unwrap(),
            NullAudit,
            SystemClock,
        );
        let mut host = Host::start(
            Spool::new(&spool_dir),
            workspace,
            SystemClock,
            std::process::id(),
            None,
        )
        .unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let thread = std::thread::spawn(move || {
            let mut cadence = PumpCadence::default();
            while !flag.load(Ordering::Relaxed) {
                let active = host.pump();
                std::thread::sleep(match pace {
                    Pace::Fixed(pause) => pause,
                    Pace::Adaptive => cadence.next(active, Instant::now()),
                });
            }
            host.shutdown();
        });
        Self {
            stop,
            thread: Some(thread),
            _directory: directory,
            config: HookConfig {
                pane: Some(PaneId::new("bench-1").unwrap()),
                spool_dir: Some(spool_dir),
                on_error: ErrorMode::Defer,
                checkpoints: false,
                max_wait: MAX_HOOK_WAIT,
            },
        }
    }

    fn call(&self) -> Duration {
        let started = Instant::now();
        let run = automexia_agent_workspace::hook::run_hook(
            AgentKind::ClaudeCode,
            black_box(ALLOWED),
            &self.config,
        );
        let elapsed = started.elapsed();
        assert!(
            String::from_utf8_lossy(&run.stdout).contains("allow"),
            "the host must answer: {:?}",
            run.note
        );
        elapsed
    }
}

impl Drop for BenchHost {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// One gated tool call from the hook process to a real host and back through
/// the spool: request file, decision, audit seal, response file. A burst is
/// the second and later calls of a working agent; a first call finds an idle
/// host. The fixed series is the board's previous pace, kept as the baseline.
fn hook_round_trip(criterion: &mut Criterion) {
    let mut group = criterion.benchmark_group("hook_round_trip");
    group
        .sample_size(20)
        .warm_up_time(Duration::from_secs(1))
        .measurement_time(Duration::from_secs(5));
    for (name, pace) in [
        (
            "burst_fixed_100ms_baseline",
            Pace::Fixed(Duration::from_millis(100)),
        ),
        ("burst_adaptive", Pace::Adaptive),
    ] {
        let host = BenchHost::start(pace);
        host.call();
        group.bench_function(name, |bencher| bencher.iter(|| host.call()));
    }
    for (name, pace) in [
        (
            "first_call_fixed_100ms_baseline",
            Pace::Fixed(Duration::from_millis(100)),
        ),
        ("first_call_adaptive", Pace::Adaptive),
    ] {
        let host = BenchHost::start(pace);
        // The pause is jittered by a fixed generator. A constant pause locks
        // the call to one phase of the host's loop and reports the worst case
        // (or the best) every time, not the average a real agent sees.
        let mut jitter = 0x9E37_79B9_7F4A_7C15_u64;
        group.bench_function(name, |bencher| {
            bencher.iter_custom(|iterations| {
                let mut total = Duration::ZERO;
                for _ in 0..iterations {
                    jitter ^= jitter << 13;
                    jitter ^= jitter >> 7;
                    jitter ^= jitter << 17;
                    // Let the host settle into its idle pace; a call after a
                    // quiet period is what starts every burst.
                    std::thread::sleep(
                        automexia_agent_workspace::cadence::ACTIVE_WINDOW
                            + Duration::from_millis(20 + jitter % 130),
                    );
                    total += host.call();
                }
                total
            })
        });
    }
    group.finish();
}
