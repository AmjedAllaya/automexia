//! `automexia agent setup`: connect the agents on this machine in one guided
//! step.
//!
//! The pieces already exist as separate commands: `hooks install`, `rules init`
//! and `doctor`. Setup runs them in order and shows exactly what it would
//! change before it changes anything. It goes no further than they do: an
//! agent's hook file is edited the same way `hooks install` edits it (same
//! backup, nothing else touched), and a starter rule file is written only where
//! none exists. It asks before writing, and a person who prefers the separate
//! commands can keep using them.
//!
//! What this machine offers (which agents are on the `PATH`, where their
//! settings live) is passed in as [`Machine`], so the whole flow is tested
//! against a described machine, without touching the real one.

use std::error::Error;
use std::ffi::OsString;
use std::io::{self, BufRead, IsTerminal, Write};
use std::path::PathBuf;

use clap::{Args, ValueHint};

use crate::adapter::adapter_for;
use crate::agent::AgentKind;
use crate::board::sanitize;
use crate::doctor::{executable_name, find_executable};
use crate::installer::{self, CommandStyle, Plan};
use crate::policy::RuleSet;

use super::command::{
    default_settings_path, default_style, read_bounded_line, read_settings, write_rules,
    write_target, AgentArg, ShellArg,
};
use super::facts::HostFacts;
use super::tools::path_extensions;

/// An answer to the question is a word or two; anything longer is not a yes.
const MAX_ANSWER_BYTES: usize = 64;

#[derive(Args, Debug)]
pub struct SetupArgs {
    /// Connect only these agents, whether or not they are found on this
    /// machine. By default every agent found on the PATH is connected.
    #[arg(long, value_enum)]
    pub agent: Vec<AgentArg>,
    /// Settings file of the one agent named with --agent, for an agent whose
    /// files live somewhere else, such as inside WSL.
    #[arg(long, value_hint = ValueHint::FilePath)]
    pub settings_file: Option<PathBuf>,
    /// Shell the hook command is written for; defaults to this system's.
    #[arg(long, value_enum)]
    pub shell: Option<ShellArg>,
    /// Rule file to create when none exists; defaults to `agents/rules.toml` in
    /// the configuration.
    #[arg(long, value_hint = ValueHint::FilePath, conflicts_with = "no_rules")]
    pub rules: Option<PathBuf>,
    /// Do not write a starter rule file.
    #[arg(long)]
    pub no_rules: bool,
    /// Show what would change, then stop.
    #[arg(long, conflicts_with = "yes")]
    pub dry_run: bool,
    /// Apply the changes without asking first.
    #[arg(long)]
    pub yes: bool,
}

/// What this machine offers setup.
pub(super) struct Machine<'a> {
    /// Where to look for the agents' programs; `None` when the machine has no
    /// search path at all.
    pub search_path: Option<OsString>,
    pub path_extensions: Vec<String>,
    /// The agent's user-level hook file.
    pub settings_path: &'a dyn Fn(AgentKind) -> Option<PathBuf>,
    /// Whether a person can be asked a question.
    pub interactive: bool,
}

/// One agent to connect.
#[derive(Debug)]
struct AgentStep {
    agent: AgentKind,
    /// Where its program was found, if it was.
    program: Option<PathBuf>,
    path: PathBuf,
    /// What installing would do, or why the settings file cannot be edited.
    change: Result<Plan, String>,
}

/// An agent setup leaves alone, and why.
#[derive(Debug)]
struct Skipped {
    agent: AgentKind,
    reason: String,
}

#[derive(Debug)]
enum RulesStep {
    /// No rule file exists: write the starter.
    Write(PathBuf),
    /// A rule file exists and stays as it is.
    Keep(PathBuf),
    /// The person asked for none.
    Off,
    /// This machine has no configuration directory to put it in.
    NoDirectory,
}

#[derive(Debug)]
struct SetupPlan {
    steps: Vec<AgentStep>,
    skipped: Vec<Skipped>,
    rules: RulesStep,
}

impl SetupPlan {
    fn has_changes(&self) -> bool {
        self.steps
            .iter()
            .any(|step| matches!(&step.change, Ok(plan) if !plan.is_noop()))
            || matches!(self.rules, RulesStep::Write(_))
    }

    fn problems(&self) -> usize {
        self.steps
            .iter()
            .filter(|step| step.change.is_err())
            .count()
    }
}

pub(super) fn run_setup(
    host: &HostFacts,
    args: &SetupArgs,
) -> Result<(), Box<dyn Error>> {
    let lookup = default_settings_path;
    let machine = Machine {
        search_path: std::env::var_os("PATH"),
        path_extensions: path_extensions(),
        settings_path: &lookup,
        interactive: io::stdin().is_terminal(),
    };
    let stdin = io::stdin();
    run_with(
        host.effective_settings().map(|settings| settings.enabled),
        host.rules_path(),
        args,
        &machine,
        &mut stdin.lock(),
        &mut io::stdout(),
    )
}

/// The whole flow against a described machine, a person's input and an output.
fn run_with(
    enabled: Result<bool, String>,
    rules_path: Option<PathBuf>,
    args: &SetupArgs,
    machine: &Machine<'_>,
    input: &mut impl BufRead,
    out: &mut impl Write,
) -> Result<(), Box<dyn Error>> {
    let style = args.shell.map_or_else(default_style, CommandStyle::from);
    let plan = plan(args, rules_path, style, machine)?;
    write!(out, "{}", render(&plan, &enabled))?;

    if plan.steps.is_empty() {
        if !args.agent.is_empty() {
            return Err("none of the agents you named could be set up; the messages above say why".into());
        }
        writeln!(
            out,
            "\nNo supported agent was found on this machine. Install Claude Code or Codex, or name one with `--agent claude-code` or `--agent codex` to connect it anyway."
        )?;
        return Ok(());
    }
    let problems = plan.problems();
    if plan.has_changes() {
        if args.dry_run {
            writeln!(out, "\nNothing was written (--dry-run).")?;
            return fail_if(problems, 0);
        }
        if !args.yes {
            if !machine.interactive {
                return Err("setup changes files, so it needs an answer: run it in a terminal, pass --yes to apply without asking, or --dry-run to only look".into());
            }
            if !confirm(input, out)? {
                writeln!(out, "Nothing was changed.")?;
                return Ok(());
            }
        }
        writeln!(out)?;
        let failures = apply(&plan, out)?;
        next_steps(&plan, &enabled, out)?;
        return fail_if(problems, failures);
    }
    writeln!(out, "\nEverything is already set up.")?;
    next_steps(&plan, &enabled, out)?;
    fail_if(problems, 0)
}

fn fail_if(problems: usize, failures: usize) -> Result<(), Box<dyn Error>> {
    match problems + failures {
        0 => Ok(()),
        count => Err(format!(
            "{count} step(s) could not be completed; the messages above say which and why"
        )
        .into()),
    }
}

fn plan(
    args: &SetupArgs,
    rules_path: Option<PathBuf>,
    style: CommandStyle,
    machine: &Machine<'_>,
) -> Result<SetupPlan, String> {
    if args.settings_file.is_some() && args.agent.len() != 1 {
        return Err(
            "--settings-file belongs to one agent; name it with a single --agent"
                .to_owned(),
        );
    }
    let explicit = !args.agent.is_empty();
    let mut wanted: Vec<AgentKind> = Vec::new();
    for arg in &args.agent {
        let kind = AgentKind::from(*arg);
        if !wanted.contains(&kind) {
            wanted.push(kind);
        }
    }
    if wanted.is_empty() {
        wanted = AgentKind::ALL.to_vec();
    }
    let extensions: Vec<&str> =
        machine.path_extensions.iter().map(String::as_str).collect();
    let mut steps = Vec::new();
    let mut skipped = Vec::new();
    for agent in wanted {
        let program = machine.search_path.as_deref().and_then(|search| {
            find_executable(executable_name(agent), search, &extensions)
        });
        if program.is_none() && !explicit {
            skipped.push(Skipped {
                agent,
                reason: format!(
                    "`{}` was not found on your PATH",
                    executable_name(agent)
                ),
            });
            continue;
        }
        let Some(path) = args
            .settings_file
            .clone()
            .or_else(|| (machine.settings_path)(agent))
        else {
            skipped.push(Skipped {
                agent,
                reason: "your home directory could not be found; pass --settings-file"
                    .to_owned(),
            });
            continue;
        };
        let change = read_settings(&path)
            .map_err(|error| format!("cannot read {}: {error}", path.display()))
            .and_then(|existing| {
                installer::plan_install(existing.as_deref(), agent, style)
                    .map_err(|error| error.to_string())
            });
        steps.push(AgentStep {
            agent,
            program,
            path,
            change,
        });
    }
    let rules = if args.no_rules {
        RulesStep::Off
    } else {
        match args.rules.clone().or(rules_path) {
            None => RulesStep::NoDirectory,
            Some(path) if path.exists() => RulesStep::Keep(path),
            Some(path) => RulesStep::Write(path),
        }
    };
    Ok(SetupPlan {
        steps,
        skipped,
        rules,
    })
}

fn render(plan: &SetupPlan, enabled: &Result<bool, String>) -> String {
    let mut text = String::from("Automexia agent setup\n\n");
    text.push_str(&match enabled {
        Ok(true) => "Agent workspace: on.\n".to_owned(),
        Ok(false) => "Agent workspace: off. Hooks can be installed now; turn the workspace on from Extensions in the command palette, or set `[agents] enabled = true`, for them to report.\n".to_owned(),
        Err(error) => format!(
            "Agent workspace: off, because the [agents] table cannot be read ({}). Hooks can be installed now.\n",
            sanitize(error, 200)
        ),
    });
    text.push_str("\nThis would:\n");
    for step in &plan.steps {
        let name = step.agent.display_name();
        let line = match &step.change {
            Ok(change) if change.is_noop() => {
                format!("hooks are already installed in {}", step.path.display())
            }
            Ok(change) => format!(
                "install {} hooks in {}{}; your original file is kept as a backup",
                change.added.len(),
                step.path.display(),
                if step.program.is_none() {
                    " (its program was not found on your PATH, connecting it because you asked)"
                } else {
                    ""
                },
            ),
            Err(error) => format!("cannot be set up: {}", sanitize(error, 300)),
        };
        text.push_str(&format!("  {name}: {line}\n"));
    }
    for skipped in &plan.skipped {
        text.push_str(&format!(
            "  {}: skipped, {}. Use `--agent {}` to connect it anyway.\n",
            skipped.agent.display_name(),
            skipped.reason,
            skipped.agent.id()
        ));
    }
    match &plan.rules {
        RulesStep::Write(path) => text.push_str(&format!(
            "  Rules: write a starter rule file to {} (it only allows read-only commands and blocks forced pushes, sudo and credential files).\n",
            path.display()
        )),
        RulesStep::Keep(path) => {
            text.push_str(&format!("  Rules: keep {}.\n", path.display()));
        }
        RulesStep::Off => {}
        RulesStep::NoDirectory => text.push_str(
            "  Rules: this machine has no configuration directory, so no starter file is written; `automexia agent rules init --path <FILE>` writes one elsewhere.\n",
        ),
    }
    text
}

fn confirm(input: &mut impl BufRead, out: &mut impl Write) -> io::Result<bool> {
    write!(out, "\nApply these changes? [y/N] ")?;
    out.flush()?;
    let answer = read_bounded_line(input, MAX_ANSWER_BYTES)?.unwrap_or_default();
    Ok(matches!(answer.trim().to_lowercase().as_str(), "y" | "yes"))
}

/// Make the changes. A file that cannot be written is reported and counted;
/// the others still go ahead.
fn apply(plan: &SetupPlan, out: &mut impl Write) -> io::Result<usize> {
    let mut failures = 0;
    for step in &plan.steps {
        let Ok(change) = &step.change else { continue };
        if change.is_noop() {
            continue;
        }
        let target = write_target(&step.path);
        match installer::apply(&target, change) {
            Ok(backup) => {
                writeln!(
                    out,
                    "Installed {} hooks in {}.",
                    step.agent.display_name(),
                    target.display()
                )?;
                if let Some(backup) = backup {
                    writeln!(
                        out,
                        "  Your original file is kept at {}.",
                        backup.display()
                    )?;
                }
            }
            Err(error) => {
                failures += 1;
                writeln!(
                    out,
                    "Could not write {}: {error}. Nothing else in that file was changed.",
                    target.display()
                )?;
            }
        }
    }
    if let RulesStep::Write(path) = &plan.rules {
        match write_rules(path, RuleSet::starter_file(), false) {
            Ok(()) => writeln!(out, "Wrote the starter rule file {}.", path.display())?,
            Err(error) => {
                failures += 1;
                writeln!(out, "Could not write {}: {error}.", path.display())?;
            }
        }
    }
    Ok(failures)
}

fn next_steps(
    plan: &SetupPlan,
    enabled: &Result<bool, String>,
    out: &mut impl Write,
) -> io::Result<()> {
    writeln!(out, "\nNext:")?;
    let mut number = 0;
    let mut line = |out: &mut dyn Write, text: &str| -> io::Result<()> {
        number += 1;
        writeln!(out, "  {number}. {text}")
    };
    if !matches!(enabled, Ok(true)) {
        line(
            out,
            "Turn the agent workspace on: Extensions in the command palette, or `[agents] enabled = true`.",
        )?;
    }
    for step in plan.steps.iter().filter(|step| step.change.is_ok()) {
        line(out, adapter_for(step.agent).activation_note())?;
    }
    line(
        out,
        "Open the board in a split pane and leave it running: `automexia agent board`. It shows approvals, and tells you in the window title and with a notification when one waits.",
    )?;
    line(
        out,
        "Start the agent in a pane Automexia opened after that. `automexia agent doctor` explains anything that does not connect.",
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::io::Cursor;
    use std::path::Path;

    use clap::Parser;

    use super::super::command::{Action, Command};
    use super::*;

    fn args(list: &[&str]) -> SetupArgs {
        let parsed = Command::try_parse_from(
            ["agent", "setup"].into_iter().chain(list.iter().copied()),
        )
        .unwrap();
        match parsed.action {
            Action::Setup(args) => args,
            other => panic!("expected setup, got {other:?}"),
        }
    }

    /// A machine with a program for each agent in `present`, and settings
    /// files under `home`.
    struct Fixture {
        dir: tempfile::TempDir,
    }

    impl Fixture {
        fn new(present: &[AgentKind]) -> Self {
            let dir = tempfile::tempdir().unwrap();
            fs::create_dir_all(dir.path().join("bin")).unwrap();
            for kind in present {
                let program = dir.path().join("bin").join(executable_name(*kind));
                fs::write(&program, "#!/bin/sh\n").unwrap();
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    fs::set_permissions(&program, fs::Permissions::from_mode(0o755))
                        .unwrap();
                }
            }
            Self { dir }
        }

        fn settings(&self, kind: AgentKind) -> PathBuf {
            self.dir.path().join(kind.id()).join("settings.json")
        }

        fn rules(&self) -> PathBuf {
            self.dir.path().join("agents").join("rules.toml")
        }

        fn run(
            &self,
            list: &[&str],
            interactive: bool,
            answer: &str,
            enabled: Result<bool, String>,
        ) -> (Result<(), String>, String) {
            let lookup = |kind: AgentKind| Some(self.settings(kind));
            let machine = Machine {
                search_path: Some(
                    std::env::join_paths([self.dir.path().join("bin")]).unwrap(),
                ),
                path_extensions: Vec::new(),
                settings_path: &lookup,
                interactive,
            };
            let mut input = Cursor::new(answer.as_bytes().to_vec());
            let mut out = Vec::new();
            let result = run_with(
                enabled,
                Some(self.rules()),
                &args(list),
                &machine,
                &mut input,
                &mut out,
            );
            (
                result.map_err(|error| error.to_string()),
                String::from_utf8(out).unwrap(),
            )
        }
    }

    fn on() -> Result<bool, String> {
        Ok(true)
    }

    fn text_of(path: &Path) -> String {
        fs::read_to_string(path).unwrap()
    }

    #[test]
    fn a_dry_run_names_the_agents_it_found_and_writes_nothing() {
        let machine = Fixture::new(&[AgentKind::ClaudeCode]);
        let (result, shown) = machine.run(&["--dry-run"], true, "", on());
        assert!(result.is_ok(), "{shown}");
        let hooks = adapter_for(AgentKind::ClaudeCode).registrations().len();
        assert!(
            shown.contains(&format!("Claude Code: install {hooks} hooks")),
            "{shown}"
        );
        assert!(
            shown.contains("Codex: skipped, `codex` was not found on your PATH"),
            "{shown}"
        );
        assert!(shown.contains("Nothing was written"), "{shown}");
        assert!(!machine.settings(AgentKind::ClaudeCode).exists());
        assert!(!machine.rules().exists());
    }

    #[test]
    fn yes_installs_hooks_keeps_other_settings_and_a_backup_then_is_idempotent() {
        let machine = Fixture::new(&AgentKind::ALL);
        let claude = machine.settings(AgentKind::ClaudeCode);
        fs::create_dir_all(claude.parent().unwrap()).unwrap();
        fs::write(&claude, "{\"theme\":\"dark\"}\n").unwrap();

        let (result, shown) = machine.run(&["--yes"], false, "", on());
        assert!(result.is_ok(), "{shown}");
        assert!(shown.contains("Installed Claude Code hooks"), "{shown}");
        assert!(shown.contains("Installed Codex hooks"), "{shown}");
        assert!(shown.contains("Wrote the starter rule file"), "{shown}");
        let written: serde_json::Value = serde_json::from_str(&text_of(&claude)).unwrap();
        assert_eq!(written["theme"], "dark");
        assert!(written["hooks"]["PermissionRequest"].is_array());
        let backup = claude.with_file_name("settings.json.automexia-backup");
        assert_eq!(text_of(&backup), "{\"theme\":\"dark\"}\n");
        assert!(text_of(&machine.rules()).contains("version = 1"));
        assert!(
            shown.contains("Restart running Claude Code sessions"),
            "{shown}"
        );
        assert!(shown.contains("/hooks"), "{shown}");
        assert!(shown.contains("automexia agent board"), "{shown}");

        let before = text_of(&claude);
        let (result, shown) = machine.run(&["--yes"], false, "", on());
        assert!(result.is_ok(), "{shown}");
        assert!(shown.contains("Everything is already set up"), "{shown}");
        assert!(shown.contains("Rules: keep"), "{shown}");
        assert_eq!(text_of(&claude), before, "a second run changes nothing");
    }

    #[test]
    fn it_asks_first_and_a_no_changes_nothing() {
        let machine = Fixture::new(&[AgentKind::Codex]);
        let (result, shown) = machine.run(&[], true, "n\n", on());
        assert!(result.is_ok(), "{shown}");
        assert!(shown.contains("Apply these changes? [y/N]"), "{shown}");
        assert!(shown.contains("Nothing was changed."), "{shown}");
        assert!(!machine.settings(AgentKind::Codex).exists());
        // Nothing typed at all is also a no.
        let (_, shown) = machine.run(&[], true, "", on());
        assert!(shown.contains("Nothing was changed."), "{shown}");
        assert!(!machine.settings(AgentKind::Codex).exists());

        let (result, shown) = machine.run(&[], true, "yes\n", on());
        assert!(result.is_ok(), "{shown}");
        assert!(machine.settings(AgentKind::Codex).exists());
    }

    #[test]
    fn without_a_terminal_or_an_answer_nothing_is_written() {
        let machine = Fixture::new(&[AgentKind::Codex]);
        let (result, _) = machine.run(&[], false, "y\n", on());
        let error = result.unwrap_err();
        assert!(
            error.contains("--yes") && error.contains("--dry-run"),
            "{error}"
        );
        assert!(!machine.settings(AgentKind::Codex).exists());
        assert!(!machine.rules().exists());
    }

    #[test]
    fn a_settings_file_that_cannot_be_edited_is_left_alone_and_reported() {
        let machine = Fixture::new(&AgentKind::ALL);
        let claude = machine.settings(AgentKind::ClaudeCode);
        fs::create_dir_all(claude.parent().unwrap()).unwrap();
        fs::write(&claude, "{ not json").unwrap();

        let (result, shown) = machine.run(&["--yes"], false, "", on());
        let error = result.unwrap_err();
        assert!(error.contains("1 step(s)"), "{error}");
        assert!(shown.contains("Claude Code: cannot be set up"), "{shown}");
        assert_eq!(
            text_of(&claude),
            "{ not json",
            "the broken file is untouched"
        );
        // The healthy agent is still connected.
        assert!(machine.settings(AgentKind::Codex).exists());
    }

    #[test]
    fn an_agent_can_be_named_even_when_it_is_not_found_here() {
        let machine = Fixture::new(&[]);
        let (result, shown) = machine.run(&[], true, "", on());
        assert!(result.is_ok(), "{shown}");
        assert!(shown.contains("No supported agent was found"), "{shown}");

        let elsewhere = machine.dir.path().join("wsl").join("settings.json");
        let (result, shown) = machine.run(
            &[
                "--agent",
                "claude-code",
                "--settings-file",
                elsewhere.to_str().unwrap(),
                "--shell",
                "posix",
                "--yes",
            ],
            false,
            "",
            on(),
        );
        assert!(result.is_ok(), "{shown}");
        assert!(shown.contains("connecting it because you asked"), "{shown}");
        let written: serde_json::Value =
            serde_json::from_str(&text_of(&elsewhere)).unwrap();
        assert!(written["hooks"]["Stop"][0]["hooks"][0]["command"]
            .as_str()
            .unwrap()
            .contains("|| exit 0"));
        assert!(!machine.settings(AgentKind::ClaudeCode).exists());
    }

    #[test]
    fn a_settings_file_needs_exactly_one_agent() {
        let machine = Fixture::new(&AgentKind::ALL);
        for list in [
            &["--settings-file", "x.json"][..],
            &[
                "--settings-file",
                "x.json",
                "--agent",
                "codex",
                "--agent",
                "claude-code",
            ][..],
        ] {
            let (result, _) = machine.run(list, false, "", on());
            assert!(result.unwrap_err().contains("single --agent"));
        }
    }

    #[test]
    fn an_existing_rule_file_is_never_replaced_and_rules_can_be_declined() {
        let machine = Fixture::new(&[AgentKind::Codex]);
        fs::create_dir_all(machine.rules().parent().unwrap()).unwrap();
        fs::write(machine.rules(), "version = 1\n# mine\n").unwrap();
        let (result, shown) = machine.run(&["--yes"], false, "", on());
        assert!(result.is_ok(), "{shown}");
        assert_eq!(text_of(&machine.rules()), "version = 1\n# mine\n");

        let other = Fixture::new(&[AgentKind::Codex]);
        let (result, shown) = other.run(&["--yes", "--no-rules"], false, "", on());
        assert!(result.is_ok(), "{shown}");
        assert!(!other.rules().exists());
        assert!(!shown.contains("Rules:"), "{shown}");
    }

    #[test]
    fn a_workspace_that_is_off_is_said_and_setup_still_connects_the_agent() {
        let machine = Fixture::new(&[AgentKind::Codex]);
        let (result, shown) = machine.run(&["--yes"], false, "", Ok(false));
        assert!(result.is_ok(), "{shown}");
        assert!(shown.contains("Agent workspace: off"), "{shown}");
        assert!(shown.contains("1. Turn the agent workspace on"), "{shown}");
        assert!(machine.settings(AgentKind::Codex).exists());

        let (_, shown) = machine.run(
            &["--dry-run"],
            true,
            "",
            Err("unknown key `bogus`\u{1b}[31m".to_owned()),
        );
        assert!(shown.contains("cannot be read (unknown key"), "{shown}");
        assert!(!shown.contains('\u{1b}'), "{shown:?}");
    }

    #[test]
    fn the_flags_that_cannot_go_together_are_refused_by_the_parser() {
        for list in [
            &["--dry-run", "--yes"][..],
            &["--rules", "r.toml", "--no-rules"][..],
        ] {
            assert!(Command::try_parse_from(
                ["agent", "setup"].into_iter().chain(list.iter().copied())
            )
            .is_err());
        }
    }
}
