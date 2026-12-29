//! The `automexia agent` command line is served by the agent workspace
//! extension, not by the application's own parser. These tests run the real
//! desktop executable to prove the command still behaves as users and the
//! hooks already installed in agent settings expect: it is listed in help,
//! parses its own grammar, finds its files through the configuration home, and
//! reports usage mistakes and failures with the usual exit codes.

use std::path::Path;
use std::process::{Command, Output, Stdio};

fn automexia(config_home: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_automexia"))
        .args(args)
        .env("AUTOMEXIA_CONFIG_HOME", config_home)
        .env_remove("AUTOMEXIA_AGENT_SPOOL")
        .env_remove("AUTOMEXIA_AGENT_PANE")
        .env_remove("AUTOMEXIA_AGENT_ON_ERROR")
        .env_remove("AUTOMEXIA_AGENT_CHECKPOINTS")
        .env_remove("AUTOMEXIA_AGENT_CLI")
        .env_remove("AUTOMEXIA_AGENT_DEBUG")
        .env("NO_COLOR", "1")
        .stdin(Stdio::null())
        .output()
        .expect("start the desktop executable")
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

#[test]
fn the_root_help_lists_the_command_with_its_description() {
    let home = tempfile::tempdir().unwrap();
    let output = automexia(home.path(), &["--help"]);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let help = text(&output.stdout);
    let line = help
        .lines()
        .find(|line| line.trim_start().starts_with("agent"))
        .unwrap_or_else(|| panic!("no agent line in:\n{help}"));
    assert!(
        line.contains("Watch AI coding agents in your panes and answer their approvals."),
        "{line}"
    );
}

#[test]
fn the_command_help_names_the_whole_command_and_every_action() {
    let home = tempfile::tempdir().unwrap();
    let output = automexia(home.path(), &["agent", "--help"]);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let help = text(&output.stdout);
    assert!(help.contains("Usage: automexia agent"), "{help}");
    for action in [
        "hook", "board", "status", "hooks", "rules", "audit", "doctor", "worktree",
        "policy",
    ] {
        assert!(
            help.lines()
                .any(|line| line.trim_start().starts_with(action)),
            "{action} is not listed in:\n{help}"
        );
    }
    let nested = automexia(home.path(), &["agent", "hooks", "preview", "--help"]);
    assert_eq!(nested.status.code(), Some(0), "{nested:?}");
    assert!(
        text(&nested.stdout).contains("Usage: automexia agent hooks preview"),
        "{nested:?}"
    );
}

#[test]
fn usage_mistakes_exit_with_clap_codes_and_explain_themselves() {
    let home = tempfile::tempdir().unwrap();
    for args in [
        &["agent"][..],
        &["agent", "no-such-action"][..],
        &["agent", "hook"][..],
        &["agent", "hook", "--agent", "no-such-agent"][..],
        &["agent", "board", "--no-such-flag"][..],
    ] {
        let output = automexia(home.path(), args);
        assert_eq!(output.status.code(), Some(2), "{args:?}: {output:?}");
        assert!(
            !output.stderr.is_empty() || !output.stdout.is_empty(),
            "{args:?} explained nothing"
        );
    }
}

#[test]
fn state_and_rules_live_under_the_configuration_home() {
    let home = tempfile::tempdir().unwrap();
    let rules = automexia(home.path(), &["agent", "rules", "path"]);
    assert_eq!(rules.status.code(), Some(0), "{rules:?}");
    assert_eq!(
        text(&rules.stdout).trim_end(),
        home.path()
            .join("agents")
            .join("rules.toml")
            .display()
            .to_string()
    );
    let audit = automexia(home.path(), &["agent", "audit", "path"]);
    assert_eq!(audit.status.code(), Some(0), "{audit:?}");
    assert_eq!(
        text(&audit.stdout).trim_end(),
        home.path()
            .join("agents")
            .join("audit")
            .join("audit.jsonl")
            .display()
            .to_string()
    );
}

#[test]
fn a_starter_rule_file_can_be_written_and_checked() {
    let home = tempfile::tempdir().unwrap();
    let init = automexia(home.path(), &["agent", "rules", "init"]);
    assert_eq!(init.status.code(), Some(0), "{init:?}");
    let file = home.path().join("agents").join("rules.toml");
    assert!(file.is_file(), "the starter file was not written");
    let check = automexia(home.path(), &["agent", "rules", "check"]);
    assert_eq!(check.status.code(), Some(0), "{check:?}");
    assert!(text(&check.stdout).contains("rules."), "{check:?}");
    // A second init refuses to overwrite and fails like any other command.
    let again = automexia(home.path(), &["agent", "rules", "init"]);
    assert_eq!(again.status.code(), Some(1), "{again:?}");
    assert!(text(&again.stderr).starts_with("Error: "), "{again:?}");
}

#[test]
fn a_failing_command_reports_one_error_line_and_exits_with_one() {
    let home = tempfile::tempdir().unwrap();
    let missing = home.path().join("missing.toml");
    let output = automexia(
        home.path(),
        &[
            "agent",
            "rules",
            "check",
            "--path",
            missing.to_str().unwrap(),
        ],
    );
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let error = text(&output.stderr);
    assert!(error.starts_with("Error: "), "{error}");
    assert_eq!(error.trim_end().lines().count(), 1, "{error}");
    assert!(output.stdout.is_empty(), "{output:?}");
}

#[test]
fn a_hook_with_no_host_defers_and_says_nothing_when_the_desktop_executable_serves_it() {
    let home = tempfile::tempdir().unwrap();
    let spool = tempfile::tempdir().unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_automexia"))
        .args(["agent", "hook", "--agent", "codex"])
        .env("AUTOMEXIA_CONFIG_HOME", home.path())
        .env("AUTOMEXIA_AGENT_SPOOL", spool.path())
        .env("AUTOMEXIA_AGENT_PANE", "test-1")
        .env("AUTOMEXIA_AGENT_ON_ERROR", "defer")
        .env_remove("AUTOMEXIA_AGENT_CHECKPOINTS")
        .env_remove("AUTOMEXIA_AGENT_DEBUG")
        .stdin(Stdio::null())
        .output()
        .expect("start the desktop executable");
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert!(output.stdout.is_empty(), "{output:?}");
}

fn status_json(home: &Path) -> serde_json::Value {
    let spool = tempfile::tempdir().unwrap();
    let output = automexia(
        home,
        &[
            "agent",
            "status",
            "--json",
            "--spool",
            spool.path().to_str().unwrap(),
        ],
    );
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    serde_json::from_slice(&output.stdout).expect("a JSON status report")
}

#[test]
fn the_agents_table_of_the_configuration_is_read_by_the_extension() {
    let home = tempfile::tempdir().unwrap();
    std::fs::write(
        home.path().join("config.toml"),
        "[agents]\nenabled = true\non-error = \"deny\"\n",
    )
    .unwrap();
    let report = status_json(home.path());
    assert_eq!(report["enabled"], true, "{report}");
    assert!(report.get("configuration_error").is_none(), "{report}");
}

/// What choosing the extension in the extension list leaves on disk.
fn choose(home: &Path, marker: &str) {
    let directory = home.join("extensions").join("automexia.agent-workspace");
    std::fs::create_dir_all(&directory).unwrap();
    std::fs::write(directory.join(marker), "enabled=true\n").unwrap();
}

#[test]
fn a_machine_with_no_configuration_file_has_the_workspace_off_without_an_error() {
    let home = tempfile::tempdir().unwrap();
    let report = status_json(home.path());
    assert_eq!(report["enabled"], false, "{report}");
    assert!(report.get("configuration_error").is_none(), "{report}");
}

#[test]
fn turning_the_extension_on_in_the_list_needs_no_configuration_edit() {
    let home = tempfile::tempdir().unwrap();
    choose(home.path(), "installed");
    let report = status_json(home.path());
    assert_eq!(report["enabled"], true, "{report}");
    let spool = tempfile::tempdir().unwrap();
    let plain = automexia(
        home.path(),
        &["agent", "status", "--spool", spool.path().to_str().unwrap()],
    );
    assert_eq!(plain.status.code(), Some(0), "{plain:?}");
    assert!(
        text(&plain.stdout).contains("Agent workspace: on."),
        "{plain:?}"
    );
}

#[test]
fn turning_the_extension_off_in_the_list_beats_enabled_in_the_configuration() {
    let home = tempfile::tempdir().unwrap();
    std::fs::write(
        home.path().join("config.toml"),
        "[agents]\nenabled = true\n",
    )
    .unwrap();
    assert_eq!(status_json(home.path())["enabled"], true, "the file alone");
    choose(home.path(), "disabled");
    assert_eq!(status_json(home.path())["enabled"], false);
}

#[test]
fn a_table_that_does_not_fit_is_reported_even_when_the_list_says_on() {
    let home = tempfile::tempdir().unwrap();
    std::fs::write(home.path().join("config.toml"), "[agents]\nsurprise = 1\n").unwrap();
    choose(home.path(), "installed");
    let report = status_json(home.path());
    assert!(report["enabled"].is_null(), "{report}");
    assert!(report["configuration_error"].is_string(), "{report}");
}

#[test]
fn an_absent_agents_table_means_the_workspace_is_off() {
    let home = tempfile::tempdir().unwrap();
    std::fs::write(home.path().join("config.toml"), "[window]\n").unwrap();
    assert_eq!(status_json(home.path())["enabled"], false);
}

#[test]
fn a_malformed_agents_table_is_explained_and_does_not_break_the_command() {
    let home = tempfile::tempdir().unwrap();
    std::fs::write(home.path().join("config.toml"), "[agents]\nsurprise = 1\n").unwrap();
    let report = status_json(home.path());
    assert!(report["enabled"].is_null(), "{report}");
    let reason = report["configuration_error"].as_str().unwrap_or_default();
    assert!(
        reason.contains("[agents]") && reason.contains("surprise"),
        "{report}"
    );
    // The plain-text form says the same in words.
    let spool = tempfile::tempdir().unwrap();
    let plain = automexia(
        home.path(),
        &["agent", "status", "--spool", spool.path().to_str().unwrap()],
    );
    assert_eq!(plain.status.code(), Some(0), "{plain:?}");
    assert!(
        text(&plain.stdout).contains("the configuration could not be read"),
        "{plain:?}"
    );
}
