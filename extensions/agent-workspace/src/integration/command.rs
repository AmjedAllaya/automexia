//! The `automexia agent` command line.
//!
//! `hook` is what an agent runs. The rest is for people: `board` answers
//! approvals, `hooks` connects an agent to Automexia, `rules` and `audit`
//! manage the two files the user owns, and `status` shows what is happening.
//!
//! The application hands this module every argument after the command word and
//! takes back an exit code. Parsing, help and error text all belong here, so
//! the application's own command line knows nothing about this one.

use std::error::Error;
use std::ffi::OsString;
use std::fs;
use std::io::{self, BufRead, IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use crate::adapter::{adapter_for, SettingsLocation};
use crate::agent::AgentKind;
use crate::alert::{Alerter, Waiting};
use crate::audit::{
    verify_log, AuditEntry, AuditError, AuditLimits, AuditSink, FileAuditLog,
};
use crate::board::{self, BoardCommand};
use crate::cadence::PumpCadence;
use crate::hook;
use crate::host::Host;
use crate::installer::{self, CommandStyle};
use crate::policy::{RuleSet, TimeoutAction, MAX_RULE_FILE_BYTES};
use crate::service::Workspace;
use crate::service::{Clock, StateSnapshot, SystemClock};
use crate::spool::{Spool, HOST_STALE_AFTER};
use clap::error::ErrorKind;
use clap::{Args, Parser, Subcommand, ValueEnum, ValueHint};
use serde::Serialize;

use super::checkpoints::{run_checkpoint, CheckpointCommand};
use super::facts::HostFacts;
use super::past::{run_history, run_usage, HistoryArgs, UsageArgs};
use super::setup::{run_setup, SetupArgs};
use super::tools::{
    run_doctor, run_export, run_policy, run_worktree, DoctorArgs, ExportArgs,
    PolicyCommand, WorktreeCommand,
};

const MAX_SETTINGS_BYTES: u64 = 4 * 1024 * 1024;
const MAX_BOARD_INPUT_LINE: usize = 1024;
const BOARD_REDRAW_EVERY: Duration = Duration::from_secs(1);
const CLEAR_SCREEN: &str = "\x1b[2J\x1b[H";

/// The command word the application routes to this module.
pub(super) const NAME: &str = "agent";

/// The one-line description of the command, as the application's help lists it.
pub(super) const ABOUT: &str =
    "Watch AI coding agents in your panes and answer their approvals.";

#[derive(Parser, Debug)]
#[command(name = NAME, bin_name = "automexia agent", about = ABOUT)]
pub struct Command {
    #[command(subcommand)]
    pub action: Action,
}

#[derive(Subcommand, Debug)]
pub enum Action {
    /// Run as an agent's hook. Agents call this; a person has no reason to.
    Hook(HookArgs),
    /// Show agent panes and approvals, and answer approvals here.
    Board(BoardArgs),
    /// Print what the running board shows, once.
    Status(StatusArgs),
    /// Connect the agents on this machine in one guided step.
    Setup(SetupArgs),
    /// Connect an agent to Automexia by adding or removing its hooks.
    Hooks(HooksCommand),
    /// Create, check or locate the rule file that answers approvals.
    Rules(RulesCommand),
    /// Verify, export or locate the audit log of what agents ran.
    Audit(AuditCommand),
    /// Find out why agents are not connected, and what to do about it.
    Doctor(DoctorArgs),
    /// Give each agent task its own Git worktree and branch.
    Worktree(WorktreeCommand),
    /// See and restore the copies of a project saved before each prompt.
    Checkpoint(CheckpointCommand),
    /// Read what agents did in earlier sessions.
    History(HistoryArgs),
    /// Show the tokens agents used, and the limits they recorded.
    Usage(UsageArgs),
    /// Sign and check a managed policy that people cannot edit.
    Policy(PolicyCommand),
}

/// An agent Automexia can work with.
#[derive(Clone, Copy, Debug, Eq, PartialEq, ValueEnum)]
pub enum AgentArg {
    ClaudeCode,
    Codex,
    QwenCode,
    Copilot,
}

impl From<AgentArg> for AgentKind {
    fn from(value: AgentArg) -> Self {
        match value {
            AgentArg::ClaudeCode => AgentKind::ClaudeCode,
            AgentArg::Codex => AgentKind::Codex,
            AgentArg::QwenCode => AgentKind::QwenCode,
            AgentArg::Copilot => AgentKind::Copilot,
        }
    }
}

/// The shell a hook command is written for.
#[derive(Clone, Copy, Debug, Eq, PartialEq, ValueEnum)]
pub enum ShellArg {
    Posix,
    Powershell,
}

impl From<ShellArg> for CommandStyle {
    fn from(value: ShellArg) -> Self {
        match value {
            ShellArg::Posix => CommandStyle::Posix,
            ShellArg::Powershell => CommandStyle::PowerShell,
        }
    }
}

#[derive(Args, Debug)]
pub struct HookArgs {
    /// The agent that is calling.
    #[arg(long, value_enum)]
    pub agent: AgentArg,
}

#[derive(Args, Debug)]
pub struct BoardArgs {
    /// Spool directory to serve; defaults to this machine's Automexia state.
    #[arg(long, value_hint = ValueHint::DirPath)]
    pub spool: Option<PathBuf>,
    /// Rule file to follow; defaults to `agents/rules.toml` in the configuration.
    #[arg(long, value_hint = ValueHint::FilePath)]
    pub rules: Option<PathBuf>,
    /// Audit log to append to; defaults to this machine's Automexia state.
    #[arg(long, value_hint = ValueHint::FilePath, conflicts_with = "no_audit")]
    pub audit_log: Option<PathBuf>,
    /// Do not write an audit log for this session.
    #[arg(long)]
    pub no_audit: bool,
    /// Folder with a signed managed policy; defaults to the system-wide one.
    #[arg(long, value_hint = ValueHint::DirPath)]
    pub managed_dir: Option<PathBuf>,
    /// Do not set the window title, ring the bell or ask for a desktop
    /// notification when an approval starts to wait.
    #[arg(long)]
    pub no_alerts: bool,
}

#[derive(Args, Debug)]
pub struct StatusArgs {
    /// Spool directory to read; defaults to this machine's Automexia state.
    #[arg(long, value_hint = ValueHint::DirPath)]
    pub spool: Option<PathBuf>,
    /// Print machine-readable JSON.
    #[arg(long)]
    pub json: bool,
}

#[derive(Args, Debug)]
pub struct HooksCommand {
    #[command(subcommand)]
    pub action: HooksAction,
}

#[derive(Subcommand, Debug)]
pub enum HooksAction {
    /// Show what install would write, without changing anything.
    Preview(HooksArgs),
    /// Add Automexia's hooks to the agent's settings, keeping a backup.
    Install(HooksArgs),
    /// Remove exactly the hooks Automexia added.
    Uninstall(HooksArgs),
    /// Show which of the hooks are present.
    Status(HooksArgs),
}

#[derive(Args, Debug)]
pub struct HooksArgs {
    /// The agent whose settings to read or change.
    #[arg(long, value_enum)]
    pub agent: AgentArg,
    /// Settings file to use instead of the agent's user-level file.
    #[arg(long, value_hint = ValueHint::FilePath)]
    pub settings_file: Option<PathBuf>,
    /// Shell the hook command is written for; defaults to this system's.
    #[arg(long, value_enum)]
    pub shell: Option<ShellArg>,
}

#[derive(Args, Debug)]
pub struct RulesCommand {
    #[command(subcommand)]
    pub action: RulesAction,
}

#[derive(Subcommand, Debug)]
pub enum RulesAction {
    /// Write a commented starter rule file.
    Init {
        /// Replace an existing file, keeping a backup copy.
        #[arg(long)]
        force: bool,
        /// Rule file to write instead of the default.
        #[arg(long, value_hint = ValueHint::FilePath)]
        path: Option<PathBuf>,
    },
    /// Check a rule file and report what it contains.
    Check {
        /// Rule file to read instead of the default.
        #[arg(long, value_hint = ValueHint::FilePath)]
        path: Option<PathBuf>,
    },
    /// Print where the rule file lives.
    Path,
}

#[derive(Args, Debug)]
pub struct AuditCommand {
    #[command(subcommand)]
    pub action: AuditAction,
}

#[derive(Subcommand, Debug)]
pub enum AuditAction {
    /// Check that the log has not been changed, reordered or cut.
    Verify {
        /// Audit log to read instead of the default.
        #[arg(long, value_hint = ValueHint::FilePath)]
        path: Option<PathBuf>,
    },
    /// Write the log for another tool: JSON lines or CSV, with filters.
    Export(ExportArgs),
    /// Print where the audit log lives.
    Path,
}

/// Run `automexia agent` with the arguments after the command word and return
/// the process exit code.
///
/// A usage mistake is explained by clap and exits with its usual code. A
/// failure is reported the way the application reports any failed command: one
/// `Error:` line on standard error and exit code 1.
pub(super) fn serve(host: &HostFacts, arguments: Vec<OsString>) -> i32 {
    let command = match Command::try_parse_from(
        std::iter::once(OsString::from(NAME)).chain(arguments),
    ) {
        Ok(command) => command,
        Err(error) => return report_usage(host, &error),
    };
    match execute(host, &command) {
        Ok(()) => 0,
        Err(error) => {
            eprintln!("Error: {error:?}");
            1
        }
    }
}

/// Show what clap has to say. Help goes to standard output at the width of the
/// destination terminal; everything else follows clap's own rules.
fn report_usage(host: &HostFacts, error: &clap::Error) -> i32 {
    if error.kind() == ErrorKind::DisplayHelp {
        let help = (host.present_help)(&error.to_string());
        let mut stdout = io::stdout().lock();
        // A closed pipe (`| head`) is the reader's choice, not a failure.
        let _ = stdout.write_all(help.as_bytes());
        return 0;
    }
    let _ = error.print();
    error.exit_code()
}

fn execute(host: &HostFacts, command: &Command) -> Result<(), Box<dyn Error>> {
    // Plain messages: a failure is reported as text, not as an error's debug form.
    run(host, command).map_err(|error| error.to_string().into())
}

fn run(host: &HostFacts, command: &Command) -> Result<(), Box<dyn Error>> {
    match &command.action {
        Action::Hook(args) => {
            run_agent_hook(args);
            Ok(())
        }
        Action::Board(args) => run_board(host, args),
        Action::Status(args) => run_status(host, args),
        Action::Setup(args) => run_setup(host, args),
        Action::Hooks(command) => run_hooks(command),
        Action::Rules(command) => run_rules(host, command),
        Action::Audit(command) => run_audit(host, command),
        Action::Doctor(args) => run_doctor(host, args),
        Action::Worktree(command) => run_worktree(host, command),
        Action::Checkpoint(command) => run_checkpoint(command),
        Action::History(args) => run_history(host, args),
        Action::Usage(args) => run_usage(args),
        Action::Policy(command) => run_policy(host, command),
    }
}

pub(super) fn no_state_directory() -> Box<dyn Error> {
    "this machine has no usable data directory for Automexia; pass the path explicitly"
        .into()
}

// ---------------------------------------------------------------------------
// hook
// ---------------------------------------------------------------------------

pub(super) fn non_empty_env(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|value| !value.is_empty())
}

/// The hook never fails: an error would be read by the agent as a verdict, and
/// "no opinion" is always safe, because the agent then asks in its own prompt.
/// The work lives in the library so the console launcher can serve a hook
/// without loading this application.
fn run_agent_hook(args: &HookArgs) {
    let stdin = io::stdin();
    let is_terminal = stdin.is_terminal();
    hook::serve(
        args.agent.into(),
        stdin.lock(),
        is_terminal,
        io::stdout().lock(),
        io::stderr(),
        &non_empty_env,
    );
}

// ---------------------------------------------------------------------------
// board
// ---------------------------------------------------------------------------

/// An audit sink that may be switched off for a session.
struct BoardAudit(Option<FileAuditLog>);

impl AuditSink for BoardAudit {
    fn append(&mut self, entry: AuditEntry, ts_ms: u64) -> Result<(), AuditError> {
        match &mut self.0 {
            Some(log) => log.append(entry, ts_ms),
            None => Ok(()),
        }
    }
}

enum Input {
    Line(String),
    Closed,
}

/// One line of input, at most `max` bytes long; the rest of a longer line is
/// discarded. `None` at the end of the input.
pub(super) fn read_bounded_line(
    reader: &mut impl BufRead,
    max: usize,
) -> io::Result<Option<String>> {
    let mut line = Vec::new();
    let mut saw_input = false;
    loop {
        let buffer = reader.fill_buf()?;
        if buffer.is_empty() {
            break;
        }
        saw_input = true;
        let newline = buffer.iter().position(|byte| *byte == b'\n');
        let chunk = &buffer[..newline.unwrap_or(buffer.len())];
        let room = max.saturating_sub(line.len());
        line.extend_from_slice(&chunk[..chunk.len().min(room)]);
        let consumed = chunk.len() + usize::from(newline.is_some());
        reader.consume(consumed);
        if newline.is_some() {
            break;
        }
    }
    Ok(saw_input.then(|| String::from_utf8_lossy(&line).into_owned()))
}

fn spawn_input_reader() -> mpsc::Receiver<Input> {
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        let mut reader = io::BufReader::new(io::stdin());
        loop {
            match read_bounded_line(&mut reader, MAX_BOARD_INPUT_LINE) {
                Ok(Some(line)) => {
                    if sender.send(Input::Line(line)).is_err() {
                        return;
                    }
                }
                Ok(None) | Err(_) => {
                    let _ = sender.send(Input::Closed);
                    return;
                }
            }
        }
    });
    receiver
}

fn open_audit(host: &HostFacts, args: &BoardArgs) -> Result<BoardAudit, Box<dyn Error>> {
    if args.no_audit {
        return Ok(BoardAudit(None));
    }
    let path = args
        .audit_log
        .clone()
        .or_else(|| host.audit_path())
        .ok_or_else(no_state_directory)?;
    let log = FileAuditLog::open(&path, AuditLimits::default()).map_err(|error| {
        format!(
            "the audit log {} cannot be opened: {error}. Fix or move it aside, or start the board with --no-audit.",
            path.display()
        )
    })?;
    Ok(BoardAudit(Some(log)))
}

/// Tell the person about cards that started to wait, and keep the title's
/// count right. A write that fails is not worth stopping the board for; the
/// next draw reports a closed terminal.
fn raise_alerts<A: AuditSink, C: Clock + Clone>(
    alerter: &mut Alerter,
    session: &Host<A, C>,
    out: &mut impl Write,
) {
    let pending = session.workspace().pending();
    let waiting: Vec<Waiting<'_>> = pending
        .iter()
        .map(|approval| Waiting {
            id: approval.id.0,
            agent: approval.fields.agent,
            tool: &approval.fields.tool,
        })
        .collect();
    let bytes = alerter.update(&waiting);
    if !bytes.is_empty() {
        let _ = out.write_all(&bytes).and_then(|()| out.flush());
    }
}

fn draw(
    out: &mut impl Write,
    frame: &str,
    feedback: Option<&str>,
    clear: bool,
) -> io::Result<()> {
    let mut text = String::new();
    if clear {
        text.push_str(CLEAR_SCREEN);
    }
    text.push_str(frame);
    if let Some(message) = feedback {
        text.push_str(&board::sanitize(message, 600));
        text.push('\n');
    }
    text.push_str("> ");
    out.write_all(text.as_bytes())?;
    out.flush()
}

/// How long a board waits for an Automexia window to stop hosting.
const TAKE_OVER_WAIT: Duration = Duration::from_secs(5);

/// Ask the Automexia window that hosts to step back, and wait until it has.
fn take_over(spool: &Spool, wait: Duration) -> Result<(), Box<dyn Error>> {
    spool.request_takeover()?;
    let started = Instant::now();
    while spool.host(HOST_STALE_AFTER).is_some() {
        if started.elapsed() >= wait {
            spool.clear_takeover();
            return Err("the Automexia window that answers approvals did not step back. Close it, or set `cards = false` under `[agents]`, and try again.".into());
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    Ok(())
}

/// Open the audit log; after a takeover, give the window a moment to let it go.
fn open_audit_after(
    host: &HostFacts,
    args: &BoardArgs,
    taken_over: bool,
) -> Result<BoardAudit, Box<dyn Error>> {
    let mut tries = if taken_over { 20 } else { 0 };
    loop {
        match open_audit(host, args) {
            Ok(audit) => return Ok(audit),
            Err(error) if tries == 0 => return Err(error),
            Err(_) => {
                tries -= 1;
                std::thread::sleep(Duration::from_millis(100));
            }
        }
    }
}

fn run_board(host: &HostFacts, args: &BoardArgs) -> Result<(), Box<dyn Error>> {
    let spool_dir = args
        .spool
        .clone()
        .or_else(|| host.spool_dir())
        .ok_or_else(no_state_directory)?;
    let spool = Spool::new(&spool_dir);
    let mut taken_over = false;
    if let Some(running) = spool.host(HOST_STALE_AFTER) {
        if !spool.is_window_host(running.pid) {
            return Err(format!(
                "another board is already running (process {}). Close it first; if it just stopped, try again in ten seconds.",
                running.pid
            )
            .into());
        }
        take_over(&spool, TAKE_OVER_WAIT)?;
        taken_over = true;
    }
    let audit = open_audit_after(host, args, taken_over)?;
    let rules_path = args.rules.clone().or_else(|| host.rules_path());
    let workspace = Workspace::new(RuleSet::default(), audit, SystemClock);
    let managed_dir = args
        .managed_dir
        .clone()
        .or_else(|| host.default_managed_dir());
    let session_spool = spool.clone();
    let mut session = Host::start_managed(
        spool,
        workspace,
        SystemClock,
        std::process::id(),
        rules_path,
        managed_dir,
    )?;
    // The window stays back while this board's heartbeat is fresh.
    session_spool.clear_window_host();
    session_spool.clear_takeover();

    let interactive = io::stdout().is_terminal();
    let input = spawn_input_reader();
    let mut out = io::stdout();
    let mut feedback: Option<String> = None;
    let mut last_draw = Instant::now();
    let mut needs_draw = true;
    let mut cadence = PumpCadence::default();
    let mut active = false;
    // Alerts are terminal control sequences, so they only make sense when the
    // board draws to a terminal; piped output stays plain text.
    let mut alerter = Alerter::new(interactive && !args.no_alerts);
    loop {
        if session.pump() {
            // A plan being read is not redrawn for news from elsewhere.
            needs_draw |= !session.holds_still();
            active = true;
        }
        raise_alerts(&mut alerter, &session, &mut out);
        let ticking = interactive && !session.holds_still();
        if needs_draw || (ticking && last_draw.elapsed() >= BOARD_REDRAW_EVERY) {
            let frame = session.render((host.terminal_width)());
            if draw(&mut out, &frame, feedback.take().as_deref(), interactive).is_err() {
                break;
            }
            last_draw = Instant::now();
            needs_draw = false;
        }
        // Hooks wait on this loop, so its pace is a floor under every gated
        // tool call: quick while requests flow, relaxed when the board is idle.
        match input
            .recv_timeout(cadence.next(std::mem::take(&mut active), Instant::now()))
        {
            Ok(Input::Line(line)) => match board::parse_command(&line) {
                BoardCommand::Quit => break,
                command => {
                    feedback = session.command(command);
                    raise_alerts(&mut alerter, &session, &mut out);
                    needs_draw = true;
                    active = true;
                }
            },
            Ok(Input::Closed) | Err(mpsc::RecvTimeoutError::Disconnected) => break,
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
    }
    session.shutdown();
    Ok(())
}

// ---------------------------------------------------------------------------
// status
// ---------------------------------------------------------------------------

#[derive(Serialize)]
struct StatusReport {
    /// `None` when the configuration could not be read; the reason is in
    /// `configuration_error`.
    enabled: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    configuration_error: Option<String>,
    board_running: bool,
    board_pid: Option<u32>,
    /// The running host is an Automexia window, not `agent board`.
    window: bool,
    state: Option<StateSnapshot>,
}

fn run_status(host: &HostFacts, args: &StatusArgs) -> Result<(), Box<dyn Error>> {
    let spool_dir = args
        .spool
        .clone()
        .or_else(|| host.spool_dir())
        .ok_or_else(no_state_directory)?;
    let spool = Spool::new(spool_dir);
    let running = spool.host(HOST_STALE_AFTER);
    let state = running.as_ref().and_then(|_| spool.read_state().ok());
    let configured = host.effective_settings();
    let window_answers = configured
        .as_ref()
        .is_ok_and(|settings| settings.enabled && settings.cards);
    let report = StatusReport {
        enabled: configured.as_ref().ok().map(|settings| settings.enabled),
        configuration_error: configured.err(),
        board_running: running.is_some(),
        board_pid: running.as_ref().map(|info| info.pid),
        window: running
            .as_ref()
            .is_some_and(|info| spool.is_window_host(info.pid)),
        state,
    };
    if args.json {
        println!("{}", serde_json::to_string_pretty(&report)?);
        return Ok(());
    }
    println!(
        "{}",
        match report.enabled {
            Some(true) => "Agent workspace: on.".to_owned(),
            Some(false) =>
                "Agent workspace: off. Turn it on from Extensions in the command palette, or set `enabled = true` under `[agents]` in the configuration, to let new panes report to it."
                    .to_owned(),
            None => format!(
                "Agent workspace: the configuration could not be read: {}",
                report.configuration_error.as_deref().unwrap_or("unknown reason")
            )
            + ".",
        }
    );
    let host_name = if report.window {
        "Automexia window"
    } else {
        "Board"
    };
    match (&report.board_pid, &report.state) {
        (None, _) => {
            let next = if window_answers {
                "An open Automexia window answers approvals."
            } else {
                "Start it with `automexia agent board`."
            };
            println!("Board: not running. {next}")
        }
        (Some(pid), None) => {
            println!("{host_name}: running (process {pid}); no state published yet.")
        }
        (Some(pid), Some(state)) => {
            println!("{host_name}: running (process {pid}).\n");
            print!(
                "{}",
                board::render(state, SystemClock.now_ms(), (host.terminal_width)())
            );
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// hooks
// ---------------------------------------------------------------------------

/// The user-level hook file of an agent. `config_dir` is the agent's own
/// override of its directory (`CLAUDE_CONFIG_DIR`, `CODEX_HOME`).
fn settings_path(
    location: SettingsLocation,
    config_dir: Option<PathBuf>,
    home: Option<PathBuf>,
) -> Option<PathBuf> {
    let directory =
        config_dir.or_else(|| home.map(|home| home.join(location.home_directory)))?;
    Some(directory.join(location.file))
}

pub(super) fn default_settings_path(agent: AgentKind) -> Option<PathBuf> {
    let location = adapter_for(agent).settings_location();
    settings_path(
        location,
        non_empty_env(location.directory_env).map(PathBuf::from),
        dirs::home_dir(),
    )
}

pub(super) fn default_style() -> CommandStyle {
    if cfg!(windows) {
        CommandStyle::PowerShell
    } else {
        CommandStyle::Posix
    }
}

/// The file to read: absent is fine (nothing installed yet), anything that is
/// not a reasonably small regular file is refused.
pub(super) fn read_settings(path: &Path) -> io::Result<Option<String>> {
    match fs::metadata(path) {
        Ok(metadata) if !metadata.is_file() => Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("{} is not a regular file", path.display()),
        )),
        Ok(metadata) if metadata.len() > MAX_SETTINGS_BYTES => Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "{} is larger than {MAX_SETTINGS_BYTES} bytes",
                path.display()
            ),
        )),
        Ok(_) => fs::read_to_string(path).map(Some),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

/// Where a write must land. A settings file that is a link (many people keep
/// theirs in a dotfile repository) is edited in place and stays a link.
pub(super) fn write_target(path: &Path) -> PathBuf {
    // `dunce` leaves off the `\\?\` prefix that Windows adds, which people
    // cannot read where the path is printed.
    dunce::canonicalize(path).unwrap_or_else(|_| path.to_owned())
}

fn run_hooks(command: &HooksCommand) -> Result<(), Box<dyn Error>> {
    let args = match &command.action {
        HooksAction::Preview(args)
        | HooksAction::Install(args)
        | HooksAction::Uninstall(args)
        | HooksAction::Status(args) => args,
    };
    let agent: AgentKind = args.agent.into();
    let path = args
        .settings_file
        .clone()
        .or_else(|| default_settings_path(agent))
        .ok_or("could not find your home directory; pass --settings-file")?;
    let existing = read_settings(&path)?;
    let style = args.shell.map_or_else(default_style, CommandStyle::from);

    match &command.action {
        HooksAction::Status(_) => {
            println!("{} hooks in {}", agent.display_name(), path.display());
            for (event, present) in installer::status(existing.as_deref(), agent)? {
                println!(
                    "  {event:<18} {}",
                    if present { "installed" } else { "missing" }
                );
            }
        }
        HooksAction::Preview(_) => {
            let plan = installer::plan_install(existing.as_deref(), agent, style)?;
            match &plan.new_text {
                None => println!("Nothing to change in {}.", path.display()),
                Some(text) => {
                    println!(
                        "Would update {} ({} hooks). Nothing was written.\n",
                        path.display(),
                        plan.added.len()
                    );
                    println!("{text}");
                }
            }
        }
        HooksAction::Install(_) => {
            let plan = installer::plan_install(existing.as_deref(), agent, style)?;
            if plan.is_noop() {
                println!(
                    "{} hooks are already installed in {}.",
                    agent.display_name(),
                    path.display()
                );
            } else {
                let target = write_target(&path);
                let backup = installer::apply(&target, &plan)?;
                println!(
                    "Installed {} hooks ({}) in {}.",
                    agent.display_name(),
                    plan.added.join(", "),
                    target.display()
                );
                if let Some(backup) = backup {
                    println!("Your original file is kept at {}.", backup.display());
                }
            }
            println!("{}", after_install_note(agent));
        }
        HooksAction::Uninstall(_) => {
            let plan = installer::plan_uninstall(existing.as_deref())?;
            if plan.is_noop() {
                println!("No Automexia hooks are present in {}.", path.display());
            } else {
                let target = write_target(&path);
                let backup = installer::apply(&target, &plan)?;
                println!(
                    "Removed {} Automexia hooks from {}.",
                    plan.removed.len(),
                    target.display()
                );
                if let Some(backup) = backup {
                    println!(
                        "The file before this change is kept at {}.",
                        backup.display()
                    );
                }
            }
        }
    }
    Ok(())
}

/// Say what is still needed before the agent uses the hooks.
pub(super) fn after_install_note(agent: AgentKind) -> String {
    format!(
        "{} They report to Automexia only in panes that Automexia started with the agent workspace turned on (Extensions in the command palette, or [agents] enabled = true).",
        adapter_for(agent).activation_note()
    )
}

// ---------------------------------------------------------------------------
// rules
// ---------------------------------------------------------------------------

fn read_rules(path: &Path) -> Result<String, Box<dyn Error>> {
    let metadata = fs::metadata(path)
        .map_err(|error| format!("cannot read {}: {error}", path.display()))?;
    if !metadata.is_file() || metadata.len() > MAX_RULE_FILE_BYTES as u64 {
        return Err(format!(
            "{} is not a regular file of at most {MAX_RULE_FILE_BYTES} bytes",
            path.display()
        )
        .into());
    }
    Ok(fs::read_to_string(path)?)
}

/// Write `text` to `path` without ever leaving a half-written file. An
/// existing file is kept, once, as `<name>.automexia-backup`.
pub(super) fn write_rules(path: &Path, text: &str, force: bool) -> io::Result<()> {
    if let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        fs::create_dir_all(parent)?;
    }
    if path.exists() {
        if !force {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                format!(
                    "{} already exists; use --force to replace it",
                    path.display()
                ),
            ));
        }
        let mut name = path
            .file_name()
            .map(|n| n.to_os_string())
            .unwrap_or_default();
        name.push(".automexia-backup");
        let backup = path.with_file_name(name);
        if !backup.exists() {
            fs::copy(path, backup)?;
        }
    }
    let mut name = path
        .file_name()
        .map(|n| n.to_os_string())
        .unwrap_or_default();
    name.push(".automexia-tmp");
    let temporary = path.with_file_name(name);
    let mut file = fs::File::create(&temporary)?;
    file.write_all(text.as_bytes())?;
    file.sync_all()?;
    drop(file);
    fs::rename(&temporary, path)
}

fn run_rules(host: &HostFacts, command: &RulesCommand) -> Result<(), Box<dyn Error>> {
    let default_path = || {
        host.rules_path()
            .ok_or("this machine has no usable configuration directory; pass --path")
    };
    match &command.action {
        RulesAction::Path => {
            println!("{}", default_path()?.display());
        }
        RulesAction::Init { force, path } => {
            let path = match path {
                Some(path) => path.clone(),
                None => default_path()?,
            };
            write_rules(&path, RuleSet::starter_file(), *force)?;
            println!(
                "Wrote {}. Review it, then run `automexia agent board`; edits apply while the board runs.",
                path.display()
            );
        }
        RulesAction::Check { path } => {
            let path = match path {
                Some(path) => path.clone(),
                None => default_path()?,
            };
            let rules = RuleSet::parse(&read_rules(&path)?)
                .map_err(|error| format!("{}: {error}", path.display()))?;
            println!(
                "{}: {} rules. Approvals wait {} seconds, then {}.",
                path.display(),
                rules.rule_count(),
                rules.approval_timeout().as_secs(),
                match rules.on_timeout() {
                    TimeoutAction::Defer => "the agent asks in its own prompt",
                    TimeoutAction::Deny => "the call is denied",
                }
            );
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// audit
// ---------------------------------------------------------------------------

fn run_audit(host: &HostFacts, command: &AuditCommand) -> Result<(), Box<dyn Error>> {
    let default_path = || host.audit_path().ok_or_else(no_state_directory);
    match &command.action {
        AuditAction::Export(args) => run_export(host, args)?,
        AuditAction::Path => println!("{}", default_path()?.display()),
        AuditAction::Verify { path } => {
            let path = match path {
                Some(path) => path.clone(),
                None => default_path()?,
            };
            let report = verify_log(&path)?;
            println!(
                "{}: {} records in {} file(s) verify; the chain ends at {}.",
                path.display(),
                report.records,
                report.files,
                report.last_hash
            );
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn parse(arguments: &[&str]) -> Result<Command, clap::Error> {
        Command::try_parse_from([NAME].into_iter().chain(arguments.iter().copied()))
    }

    fn action(arguments: &[&str]) -> Action {
        parse(arguments).unwrap().action
    }

    #[test]
    fn a_board_takes_over_from_a_window_that_steps_back() {
        let dir = tempfile::tempdir().unwrap();
        let spool = Spool::new(dir.path().join("spool"));
        spool.prepare().unwrap();
        let window = crate::spool::HostInfo {
            v: crate::protocol::PROTOCOL_VERSION,
            pid: 41,
            started_ms: 0,
            approval_timeout_secs: 120,
        };
        spool.heartbeat(&window).unwrap();
        spool.mark_window_host(41).unwrap();
        assert!(spool.is_window_host(41) && !spool.is_window_host(42));

        let stepping_back = {
            let spool = spool.clone();
            std::thread::spawn(move || {
                while !spool.takeover_requested() {
                    std::thread::sleep(Duration::from_millis(5));
                }
                spool.retire();
            })
        };
        take_over(&spool, Duration::from_secs(10)).unwrap();
        stepping_back.join().unwrap();

        // A window that does not answer leaves no request behind.
        spool.clear_takeover();
        spool.heartbeat(&window).unwrap();
        let refused = take_over(&spool, Duration::from_millis(20)).unwrap_err();
        assert!(
            refused.to_string().contains("did not step back"),
            "{refused}"
        );
        assert!(!spool.takeover_requested());
    }

    #[test]
    fn the_whole_command_line_is_well_formed() {
        use clap::CommandFactory;
        Command::command().debug_assert();
    }

    #[test]
    fn the_command_is_named_and_described_for_the_application() {
        use clap::CommandFactory;
        assert_eq!(NAME, "agent");
        let command = Command::command();
        assert_eq!(command.get_name(), NAME);
        assert_eq!(
            command.get_about().map(ToString::to_string).as_deref(),
            Some(ABOUT)
        );
    }

    #[test]
    fn usage_names_the_whole_command_not_just_its_word() {
        use clap::CommandFactory;
        let usage = Command::command().render_usage().to_string();
        assert!(usage.contains("automexia agent"), "{usage}");
    }

    #[test]
    fn a_usage_mistake_exits_with_clap_codes_and_help_exits_cleanly() {
        let host = super::super::facts::test_support::facts();
        let help = serve(&host, vec![OsString::from("--help")]);
        assert_eq!(help, 0);
        let unknown = serve(&host, vec![OsString::from("no-such-action")]);
        assert_eq!(unknown, 2);
        let missing = serve(&host, Vec::new());
        assert_eq!(missing, 2, "a bare `agent` asks for a subcommand");
    }

    #[test]
    fn every_documented_command_parses() {
        assert!(matches!(
            action(&["hook", "--agent", "claude-code"]),
            Action::Hook(HookArgs {
                agent: AgentArg::ClaudeCode
            })
        ));
        assert!(matches!(
            action(&["hook", "--agent", "codex"]),
            Action::Hook(HookArgs {
                agent: AgentArg::Codex
            })
        ));
        assert!(matches!(
            action(&["board", "--no-audit", "--rules", "r.toml", "--spool", "s"]),
            Action::Board(BoardArgs { no_audit: true, .. })
        ));
        assert!(matches!(
            action(&["status", "--json"]),
            Action::Status(StatusArgs { json: true, .. })
        ));
        for verb in ["preview", "install", "uninstall", "status"] {
            assert!(
                matches!(
                    action(&[
                        "hooks",
                        verb,
                        "--agent",
                        "codex",
                        "--shell",
                        "powershell",
                        "--settings-file",
                        "h.json"
                    ]),
                    Action::Hooks(_)
                ),
                "{verb}"
            );
        }
        assert!(matches!(
            action(&["rules", "init", "--force"]),
            Action::Rules(_)
        ));
        assert!(matches!(
            action(&["rules", "check", "--path", "r.toml"]),
            Action::Rules(_)
        ));
        assert!(matches!(action(&["rules", "path"]), Action::Rules(_)));
        assert!(matches!(action(&["audit", "verify"]), Action::Audit(_)));
        assert!(matches!(action(&["audit", "path"]), Action::Audit(_)));
    }

    #[test]
    fn the_operator_commands_parse() {
        assert!(matches!(
            action(&[
                "doctor",
                "--json",
                "--agent",
                "codex",
                "--agent",
                "claude-code"
            ]),
            Action::Doctor(_)
        ));
        assert!(matches!(
            action(&[
                "worktree",
                "add",
                "fix-login",
                "--base",
                "main",
                "--reuse-branch",
                "--json"
            ]),
            Action::Worktree(_)
        ));
        assert!(matches!(
            action(&["worktree", "list", "--all", "--status"]),
            Action::Worktree(_)
        ));
        assert!(matches!(
            action(&["checkpoint", "restore", "2", "--yes", "--repo", "app"]),
            Action::Checkpoint(_)
        ));
        assert!(matches!(
            action(&["worktree", "remove", "x", "--force", "--delete-branch"]),
            Action::Worktree(_)
        ));
        assert!(matches!(
            action(&["policy", "keygen", "--out-dir", "k"]),
            Action::Policy(_)
        ));
        assert!(matches!(
            action(&[
                "policy",
                "sign",
                "--policy",
                "p.toml",
                "--key",
                "k",
                "--out-dir",
                "d",
                "--user-allow-rules",
                "ignore"
            ]),
            Action::Policy(_)
        ));
        assert!(matches!(action(&["policy", "verify"]), Action::Policy(_)));
        assert!(matches!(action(&["policy", "path"]), Action::Policy(_)));
        assert!(matches!(
            action(&[
                "audit",
                "export",
                "--format",
                "csv",
                "--since",
                "2026-12-01"
            ]),
            Action::Audit(_)
        ));
        assert!(matches!(
            action(&["board", "--managed-dir", "m"]),
            Action::Board(BoardArgs {
                managed_dir: Some(_),
                ..
            })
        ));
    }

    #[test]
    fn operator_command_mistakes_are_rejected() {
        assert!(parse(&["worktree", "add"]).is_err(), "a name is required");
        assert!(parse(&["worktree", "remove"]).is_err());
        assert!(parse(&["policy", "sign", "--policy", "p"]).is_err());
        assert!(parse(&["policy", "keygen"]).is_err());
        assert!(parse(&["audit", "export", "--format", "xml"]).is_err());
        assert!(parse(&["audit", "export", "--since", "yesterday"]).is_err());
        assert!(parse(&["doctor", "--agent", "gemini"]).is_err());
    }

    #[test]
    fn mistakes_are_rejected_instead_of_guessed() {
        assert!(parse(&["hook"]).is_err(), "the agent must be named");
        assert!(parse(&["hook", "--agent", "gemini"]).is_err());
        assert!(parse(&["hooks", "install"]).is_err());
        assert!(parse(&["board", "--audit-log", "a", "--no-audit"]).is_err());
        assert!(parse(&["rules", "frobnicate"]).is_err());
    }

    #[test]
    fn a_frame_clears_the_screen_only_on_a_terminal_and_ends_with_a_prompt() {
        let mut plain = Vec::new();
        draw(&mut plain, "frame\n", Some("Approved #1."), false).unwrap();
        assert_eq!(
            String::from_utf8(plain).unwrap(),
            "frame\nApproved #1.\n> ",
            "the help line belongs to the frame and is not repeated"
        );
        let mut terminal = Vec::new();
        draw(&mut terminal, "frame\n", None, true).unwrap();
        assert!(String::from_utf8(terminal)
            .unwrap()
            .starts_with(CLEAR_SCREEN));
        let mut hostile = Vec::new();
        draw(&mut hostile, "", Some("a\x1b[2Jb"), false).unwrap();
        assert!(!String::from_utf8(hostile).unwrap().contains('\x1b'));
    }

    #[test]
    fn typed_lines_are_bounded_and_the_excess_is_discarded() {
        let mut input = Cursor::new(b"a 7\nq\r\n".to_vec());
        assert_eq!(
            read_bounded_line(&mut input, 16).unwrap().as_deref(),
            Some("a 7")
        );
        assert_eq!(
            read_bounded_line(&mut input, 16).unwrap().as_deref(),
            Some("q\r")
        );
        assert_eq!(read_bounded_line(&mut input, 16).unwrap(), None);

        let mut long = Cursor::new([vec![b'z'; 5000], b"\nok\n".to_vec()].concat());
        assert_eq!(read_bounded_line(&mut long, 8).unwrap().unwrap().len(), 8);
        assert_eq!(
            read_bounded_line(&mut long, 8).unwrap().as_deref(),
            Some("ok"),
            "the next line is not lost"
        );
        let mut unfinished = Cursor::new(b"no newline".to_vec());
        assert_eq!(
            read_bounded_line(&mut unfinished, 64).unwrap().as_deref(),
            Some("no newline")
        );
        let mut binary = Cursor::new(vec![0xff, 0xfe, b'\n']);
        assert!(read_bounded_line(&mut binary, 8).unwrap().is_some());
    }

    #[test]
    fn each_agent_has_its_own_user_level_settings_file() {
        let home = Some(PathBuf::from("/home/u"));
        let claude = adapter_for(AgentKind::ClaudeCode).settings_location();
        let codex = adapter_for(AgentKind::Codex).settings_location();
        assert_eq!(
            settings_path(claude, None, home.clone()),
            Some(PathBuf::from("/home/u/.claude/settings.json"))
        );
        assert_eq!(
            settings_path(codex, None, home.clone()),
            Some(PathBuf::from("/home/u/.codex/hooks.json"))
        );
        assert_eq!(
            settings_path(codex, Some(PathBuf::from("/custom")), home),
            Some(PathBuf::from("/custom/hooks.json")),
            "the agent's own directory override wins"
        );
        assert_eq!(settings_path(claude, None, None), None);
        assert_eq!(claude.directory_env, "CLAUDE_CONFIG_DIR");
        assert_eq!(codex.directory_env, "CODEX_HOME");
    }

    #[test]
    fn the_activation_note_names_the_step_the_agent_needs() {
        assert!(after_install_note(AgentKind::Codex).contains("/hooks"));
        assert!(after_install_note(AgentKind::ClaudeCode).contains("Restart"));
        for agent in AgentKind::ALL {
            assert!(after_install_note(agent).contains("[agents] enabled = true"));
        }
    }

    #[test]
    fn settings_files_must_be_small_regular_files_and_may_be_absent() {
        let directory = tempfile::tempdir().unwrap();
        assert_eq!(
            read_settings(&directory.path().join("none.json")).unwrap(),
            None
        );
        let file = directory.path().join("settings.json");
        fs::write(&file, "{}").unwrap();
        assert_eq!(read_settings(&file).unwrap().as_deref(), Some("{}"));
        assert!(
            read_settings(directory.path()).is_err(),
            "a directory is refused"
        );
        let big = directory.path().join("big.json");
        fs::write(&big, vec![b' '; MAX_SETTINGS_BYTES as usize + 1]).unwrap();
        assert!(read_settings(&big).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn a_linked_settings_file_is_edited_in_place_and_stays_a_link() {
        let directory = tempfile::tempdir().unwrap();
        let real = directory.path().join("dotfiles.json");
        let link = directory.path().join("settings.json");
        fs::write(&real, r#"{"keep":true}"#).unwrap();
        std::os::unix::fs::symlink(&real, &link).unwrap();
        let existing = read_settings(&link).unwrap();
        let plan = installer::plan_install(
            existing.as_deref(),
            AgentKind::ClaudeCode,
            CommandStyle::Posix,
        )
        .unwrap();
        installer::apply(&write_target(&link), &plan).unwrap();
        assert!(fs::symlink_metadata(&link)
            .unwrap()
            .file_type()
            .is_symlink());
        let written = fs::read_to_string(&real).unwrap();
        assert!(
            written.contains("\"keep\": true") && written.contains("PermissionRequest")
        );
    }

    #[test]
    fn the_starter_rules_are_written_once_and_replaced_only_on_request() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("nested").join("rules.toml");
        write_rules(&path, RuleSet::starter_file(), false).unwrap();
        RuleSet::parse(&fs::read_to_string(&path).unwrap())
            .expect("the starter file is valid");
        let refused = write_rules(&path, "changed", false).unwrap_err();
        assert_eq!(refused.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read_to_string(&path).unwrap(), RuleSet::starter_file());
        fs::write(&path, "my edits").unwrap();
        write_rules(&path, RuleSet::starter_file(), true).unwrap();
        let backup = directory
            .path()
            .join("nested")
            .join("rules.toml.automexia-backup");
        assert_eq!(fs::read_to_string(backup).unwrap(), "my edits");
    }

    #[test]
    fn oversized_or_missing_rule_files_are_reported_not_parsed() {
        let directory = tempfile::tempdir().unwrap();
        assert!(read_rules(&directory.path().join("missing.toml")).is_err());
        let big = directory.path().join("big.toml");
        fs::write(&big, vec![b'#'; MAX_RULE_FILE_BYTES + 1]).unwrap();
        assert!(read_rules(&big).is_err());
    }

    #[test]
    fn the_board_alerts_once_when_a_card_starts_to_wait() {
        use crate::agent::PaneId;
        use crate::audit::MemoryAuditLog;
        use crate::event::{EventKind, HookEvent, ToolCall};
        use crate::protocol::HookRequest;

        let directory = tempfile::tempdir().unwrap();
        let spool = Spool::new(directory.path().join("spool"));
        let workspace =
            Workspace::new(RuleSet::default(), MemoryAuditLog::default(), SystemClock);
        let mut host =
            Host::start(spool.clone(), workspace, SystemClock, 1, None).unwrap();
        let mut alerter = Alerter::new(true);
        let mut out = Vec::new();

        raise_alerts(&mut alerter, &host, &mut out);
        assert!(out.is_empty(), "nothing waits yet");

        let request = HookRequest::new(
            PaneId::new("inst-1").unwrap(),
            HookEvent {
                agent: AgentKind::Codex,
                kind: EventKind::PermissionRequest,
                session_id: None,
                cwd: Some("/work/secret-project".into()),
                tool: Some(ToolCall {
                    name: "Bash".into(),
                    command: Some("deploy --to production".into()),
                    paths: vec![],
                    plan: None,
                    echo: None,
                }),
            },
        );
        spool.submit(&request).unwrap();
        host.pump();
        raise_alerts(&mut alerter, &host, &mut out);
        let told = String::from_utf8(std::mem::take(&mut out)).unwrap();
        assert!(told.contains("● 1 waiting") && told.contains("Codex asks to run Bash"));
        assert!(
            !told.contains("deploy") && !told.contains("secret-project"),
            "a notification carries no command or directory: {told:?}"
        );

        raise_alerts(&mut alerter, &host, &mut out);
        assert!(out.is_empty(), "a card is announced once");

        host.command(BoardCommand::Approve(None));
        raise_alerts(&mut alerter, &host, &mut out);
        assert_eq!(out, b"\x1b]2;Automexia agents\x07");
    }

    #[test]
    fn alerts_can_be_switched_off_on_the_board() {
        assert!(matches!(
            action(&["board", "--no-alerts"]),
            Action::Board(BoardArgs {
                no_alerts: true,
                ..
            })
        ));
        assert!(matches!(
            action(&["board"]),
            Action::Board(BoardArgs {
                no_alerts: false,
                ..
            })
        ));
    }

    #[test]
    fn the_board_audit_can_be_switched_off_without_failing() {
        let mut off = BoardAudit(None);
        let entry = AuditEntry {
            event: "session.started",
            ..AuditEntry::default()
        };
        assert!(off.append(entry, 1).is_ok());
    }
}
