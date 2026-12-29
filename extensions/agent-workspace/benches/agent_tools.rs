//! The cost of the operator tools: layering a managed policy, signing and
//! verifying it, reading its folder, exporting an audit log, reading a list of
//! worktrees, running the doctor and saving a checkpoint.
//!
//! None of this runs per tool call except `evaluate_*`, which shows what a
//! layered rule set adds to the decision a hook waits for. A checkpoint is
//! saved once per prompt. The rest runs when a person asks, or when a board
//! notices that a file changed.

use std::fmt::Write as _;
use std::path::PathBuf;

use automexia_agent_workspace::agent::AgentKind;
use automexia_agent_workspace::audit::{
    verify_log, AuditEntry, AuditLimits, AuditSink, FileAuditLog, LogReport,
};
use automexia_agent_workspace::checkpoint::{Place, Repository};
use automexia_agent_workspace::doctor::{
    diagnose, AgentFacts, AuditFact, BoardFact, Facts, GitFact, RulesFact, SettingsFact,
    SpoolFact,
};
use automexia_agent_workspace::event::ToolCall;
use automexia_agent_workspace::export::{export, parse_time, Filter, Format};
use automexia_agent_workspace::hook::MAX_HOOK_WAIT;
use automexia_agent_workspace::installer::{plan_install, CommandStyle};
use automexia_agent_workspace::managed::{
    load, publish, sign, signing_key_from_seed, trusted_key_entry, verify, Manifest,
    TrustedKeys, POLICY_FILE, TRUSTED_KEYS_FILE,
};
use automexia_agent_workspace::past::{self, report, Found, Want};
use automexia_agent_workspace::policy::{RuleSet, UserAllow};
use automexia_agent_workspace::worktree::{parse_porcelain, Git, SystemGit};
use criterion::{criterion_group, criterion_main, Criterion};
use std::hint::black_box;

/// A rule file with `count` rules that do not match the benchmark's call, plus
/// one deny rule that does, so evaluation has to walk the whole list.
fn rule_file(prefix: &str, count: usize) -> String {
    let mut text = String::from("version = 1\ndefault = \"ask\"\n");
    for index in 0..count {
        let _ = write!(
            text,
            "\n[[rule]]\nid = \"{prefix}-{index}\"\naction = \"{}\"\ntool = \"Bash\"\ncommand = [\"tool-{prefix}-{index} --flag\"]\n",
            if index % 3 == 0 { "ask" } else { "allow" }
        );
    }
    let _ = write!(
        text,
        "\n[[rule]]\nid = \"{prefix}-last\"\naction = \"deny\"\ntool = \"Bash\"\ncommand = [\"rm -rf\"]\n"
    );
    text
}

fn bash(command: &str) -> ToolCall {
    ToolCall {
        name: "Bash".into(),
        command: Some(command.into()),
        paths: Vec::new(),
        plan: None,
        echo: None,
    }
}

fn layering(criterion: &mut Criterion) {
    let managed = RuleSet::parse(&rule_file("m", 200)).unwrap();
    let user = RuleSet::parse(&rule_file("u", 200)).unwrap();
    let layered = RuleSet::layered(&managed, &user, UserAllow::Keep);
    let call = bash("cargo test --workspace");
    let denied = bash("rm -rf target");

    criterion.bench_function("evaluate_200_rules", |bencher| {
        bencher.iter(|| user.evaluate(black_box(&call)))
    });
    criterion.bench_function("evaluate_200_plus_200_layered_rules", |bencher| {
        bencher.iter(|| layered.evaluate(black_box(&call)))
    });
    criterion.bench_function("evaluate_layered_deny_hit", |bencher| {
        bencher.iter(|| layered.evaluate(black_box(&denied)))
    });
    criterion.bench_function("layer_200_plus_200_rules", |bencher| {
        bencher.iter(|| {
            RuleSet::layered(black_box(&managed), black_box(&user), UserAllow::Keep)
        })
    });
    criterion.bench_function("tighten_200_rules", |bencher| {
        bencher.iter(|| black_box(&user).tightened())
    });
}

fn signing(criterion: &mut Criterion) {
    let key = signing_key_from_seed([42; 32]);
    let policy = rule_file("m", 200);
    let manifest = sign(policy.as_bytes(), &key, UserAllow::Keep).unwrap();
    let trusted = TrustedKeys::parse(&format!(
        "version = 1\n{}",
        trusted_key_entry(&key.verifying_key(), "bench")
    ))
    .unwrap();

    criterion.bench_function("sign_policy_200_rules", |bencher| {
        bencher
            .iter(|| sign(black_box(policy.as_bytes()), &key, UserAllow::Keep).unwrap())
    });
    criterion.bench_function("verify_policy_200_rules", |bencher| {
        bencher.iter(|| {
            verify(black_box(policy.as_bytes()), black_box(&manifest), &trusted).unwrap()
        })
    });
    criterion.bench_function("parse_manifest", |bencher| {
        let json = manifest.to_json();
        bencher.iter(|| Manifest::parse(black_box(json.as_bytes())).unwrap())
    });

    // The whole reload a board performs when the folder changes: three file
    // reads, a parse, a hash and a signature check.
    let dir = tempfile::tempdir().unwrap();
    publish(dir.path(), policy.as_bytes(), &manifest).unwrap();
    std::fs::write(
        dir.path().join(TRUSTED_KEYS_FILE),
        format!(
            "version = 1\n{}",
            trusted_key_entry(&key.verifying_key(), "bench")
        ),
    )
    .unwrap();
    assert!(dir.path().join(POLICY_FILE).is_file());
    criterion.bench_function("load_managed_folder", |bencher| {
        bencher.iter(|| load(black_box(dir.path())))
    });
}

fn audit_log(count: u64) -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("audit.jsonl");
    let mut log = FileAuditLog::open(
        &path,
        AuditLimits {
            max_file_bytes: u64::MAX,
            keep_rotated: 1,
        },
    )
    .unwrap();
    for index in 0..count {
        log.append(
            AuditEntry {
                event: "decision",
                pane: Some("bench-1".into()),
                agent: if index % 2 == 0 {
                    "claude-code"
                } else {
                    "codex"
                }
                .into(),
                session: Some("s-1".into()),
                tool: Some("Bash".into()),
                command: Some(format!("cargo test --package crate-{index}")),
                paths: vec!["src/lib.rs".into()],
                decision: Some(if index % 5 == 0 { "deny" } else { "allow" }.into()),
                source: Some("rule".into()),
            },
            1_700_000_000_000 + index,
        )
        .unwrap();
    }
    (dir, path)
}

fn exporting(criterion: &mut Criterion) {
    let (_dir, path) = audit_log(10_000);
    let mut group = criterion.benchmark_group("audit_export_10k_records");
    group.sample_size(20);
    group.bench_function("jsonl_verified", |bencher| {
        bencher.iter(|| {
            let mut sink = std::io::sink();
            export(&path, &Filter::default(), Format::Jsonl, true, &mut sink).unwrap()
        })
    });
    group.bench_function("jsonl_unverified", |bencher| {
        bencher.iter(|| {
            let mut sink = std::io::sink();
            export(&path, &Filter::default(), Format::Jsonl, false, &mut sink).unwrap()
        })
    });
    group.bench_function("csv_filtered_to_denials", |bencher| {
        let filter = Filter {
            decision: Some("deny".into()),
            ..Filter::default()
        };
        bencher.iter(|| {
            let mut sink = std::io::sink();
            export(&path, &filter, Format::Csv, false, &mut sink).unwrap()
        })
    });
    group.finish();

    criterion.bench_function("parse_time_rfc3339", |bencher| {
        bencher.iter(|| parse_time(black_box("2026-12-08T10:30:00.123+02:00")).unwrap())
    });
}

/// What a board pays to start: open the active log, then close it. `full` is
/// every open verifying the whole file, which is what a log without a usable
/// checkpoint costs (after a crash, or from an older version); `checkpointed`
/// is the usual open after a clean stop. The sizes bracket a month of use and
/// the 32 MiB rotation limit.
fn auditing(criterion: &mut Criterion) {
    for records in [10_000_u64, 80_000] {
        let (dir, path) = audit_log(records);
        let checkpoint = {
            let mut name = path.file_name().unwrap().to_os_string();
            name.push(".checkpoint");
            path.with_file_name(name)
        };
        let limits = AuditLimits {
            max_file_bytes: u64::MAX,
            keep_rotated: 1,
        };
        let mut group =
            criterion.benchmark_group(format!("audit_open_{records}_records"));
        group.sample_size(if records > 20_000 { 10 } else { 30 });
        group.bench_function("full_verification", |bencher| {
            bencher.iter_batched(
                || {
                    let _ = std::fs::remove_file(&checkpoint);
                },
                |()| FileAuditLog::open(black_box(&path), limits).unwrap(),
                criterion::BatchSize::PerIteration,
            )
        });
        group.bench_function("checkpointed", |bencher| {
            drop(FileAuditLog::open(&path, limits).unwrap());
            bencher.iter(|| FileAuditLog::open(black_box(&path), limits).unwrap())
        });
        group.bench_function("agent_audit_verify_command", |bencher| {
            bencher.iter(|| verify_log(black_box(&path)).unwrap())
        });
        group.finish();
        drop(dir);
    }
}

fn worktrees(criterion: &mut Criterion) {
    let mut text = String::new();
    for index in 0..1_000 {
        let _ = write!(
            text,
            "worktree /work/shop.worktrees/task-{index}\nHEAD 0123456789abcdef0123456789abcdef01234567\nbranch refs/heads/automexia/task-{index}\n\n"
        );
    }
    criterion.bench_function("parse_1000_worktrees", |bencher| {
        bencher.iter(|| parse_porcelain(black_box(&text)))
    });
}

/// What the agent waits for before it works on a prompt, when nothing changed
/// since the last one and when one file did. Skipped where Git is missing.
fn checkpoints(criterion: &mut Criterion) {
    let folder = tempfile::tempdir().unwrap();
    let top = folder.path().to_owned();
    let git = SystemGit::new()
        .with_env("GIT_CONFIG_NOSYSTEM", "1")
        .with_env("GIT_CONFIG_GLOBAL", top.join("no-such-file"));
    if !git.run(&top, &["init", "-q"]).is_ok_and(|run| run.success) {
        return;
    }
    for index in 0..2_000 {
        let directory = top.join(format!("src/{}", index / 100));
        std::fs::create_dir_all(&directory).unwrap();
        std::fs::write(directory.join(format!("{index}.rs")), "fn f() {}\n").unwrap();
    }
    git.run(&top, &["add", "-A"]).unwrap();
    let save = || {
        Repository::open(git.clone(), Place::Here(top.clone()), MAX_HOOK_WAIT)
            .and_then(|repository| repository.save("bench: prompt"))
            .unwrap()
    };
    save();
    let mut group = criterion.benchmark_group("checkpoint_2000_files");
    group.sample_size(10);
    group.bench_function("unchanged", |bencher| bencher.iter(save));
    let mut round = 0_u64;
    group.bench_function("one_file_changed", |bencher| {
        bencher.iter(|| {
            round += 1;
            std::fs::write(top.join("src/0/0.rs"), format!("// {round}\n")).unwrap();
            save()
        })
    });
    group.finish();
}

fn doctor(criterion: &mut Criterion) {
    let facts = || Facts {
        config_enabled: Some(true),
        in_agent_pane: true,
        board: BoardFact::Running { pid: 1 },
        spool: SpoolFact::Writable,
        agents: AgentKind::ALL
            .iter()
            .map(|kind| AgentFacts {
                kind: *kind,
                settings_path: None,
                settings: SettingsFact::Text(
                    plan_install(None, *kind, CommandStyle::Posix)
                        .unwrap()
                        .new_text
                        .unwrap(),
                ),
                executable: None,
            })
            .collect(),
        rules: RulesFact::Text {
            path: PathBuf::from("rules.toml"),
            text: rule_file("u", 200),
        },
        managed: None,
        audit: AuditFact::Verified(LogReport {
            files: 1,
            records: 1,
            last_hash: String::new(),
        }),
        git: GitFact::Missing,
    };
    let facts = facts();
    criterion.bench_function("diagnose_with_200_rules", |bencher| {
        bencher.iter(|| diagnose(black_box(&facts)).render(100))
    });
}

/// A session file of `turns` turns, each a command, its result and a long line
/// that only the whole read has to parse.
fn session_file(turns: usize) -> (tempfile::TempDir, Found) {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("session.jsonl");
    let mut text = String::new();
    let output = "line of output\n".repeat(200);
    for turn in 0..turns {
        let _ = writeln!(
            text,
            "{}",
            serde_json::json!({"type": "assistant", "cwd": "/work/app",
                "timestamp": "2026-12-23T12:00:00Z", "message": {"id": format!("m{turn}"),
                "content": [{"type": "tool_use", "id": format!("t{turn}"), "name": "Bash",
                             "input": {"command": "cargo test"}}],
                "usage": {"input_tokens": 100, "output_tokens": 10}}})
        );
        let _ = writeln!(
            text,
            "{}",
            serde_json::json!({"type": "user", "message": {"content": [
                {"type": "tool_result", "tool_use_id": format!("t{turn}"),
                 "content": output}]}})
        );
    }
    std::fs::write(&path, text).unwrap();
    let found = Found {
        path,
        modified_ms: 0,
        helper: false,
    };
    (root, found)
}

fn history(criterion: &mut Criterion) {
    // About 3.4 MB, a long day's session.
    let (_root, found) = session_file(1_000);
    let read = |want| past::read(AgentKind::ClaudeCode, &found, want).unwrap();
    let mut group = criterion.benchmark_group("past_session_1000_turns");
    group.bench_function("whole", |bencher| bencher.iter(|| read(Want::All)));
    group.bench_function("spending", |bencher| bencher.iter(|| read(Want::Spending)));
    let session = read(Want::All);
    group.bench_function("page", |bencher| {
        bencher.iter(|| report::page(black_box(&session), 1_000, 100))
    });
    group.finish();
}

criterion_group!(
    benches,
    history,
    layering,
    signing,
    exporting,
    auditing,
    worktrees,
    doctor,
    checkpoints
);
criterion_main!(benches);
