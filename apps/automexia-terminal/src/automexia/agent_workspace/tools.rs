//! The operator commands of `automexia agent`: `doctor`, `worktree`, `policy`
//! and `audit export`.
//!
//! Each command is a thin seam. The library owns the decisions (what is wrong,
//! what a policy means, what a worktree is); this file finds the files and
//! folders on this machine, reads the few environment variables that matter,
//! and prints the result.

use std::error::Error;
use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufWriter, Write};
use std::path::{Path, PathBuf};

use automexia_agent_workspace::agent::AgentKind;
use automexia_agent_workspace::board::sanitize;
use automexia_agent_workspace::doctor::{
    diagnose, executable_name, find_executable, gather_audit, gather_rules,
    gather_settings, gather_spool, AgentFacts, BoardFact, Facts, GitFact, ManagedFact,
    Severity,
};
use automexia_agent_workspace::export::{
    self, export as export_log, parse_time, ExportError, ExportSummary, Filter, Format,
};
use automexia_agent_workspace::managed::{
    self, key_id, load as load_managed, publish, secret_key_hex, sign,
    signing_key_from_hex, signing_key_from_seed, trusted_key_entry, Managed, TrustedKeys,
    TRUSTED_KEYS_FILE,
};
use automexia_agent_workspace::policy::{UserAllow, MAX_RULE_FILE_BYTES};
use automexia_agent_workspace::spool::{Spool, HOST_STALE_AFTER};
use automexia_agent_workspace::worktree::{
    self, is_managed, AddRequest, Created, Entry, Git, ListRequest, Name, RemoveRequest,
    Removed, SystemGit, DEFAULT_BRANCH_PREFIX,
};
use clap::{Args, Subcommand, ValueEnum, ValueHint};
use serde::Serialize;

use super::command::{
    default_settings_path, no_state_directory, non_empty_env, AgentArg,
};
use super::SPOOL_ENV;

// ---------------------------------------------------------------------------
// Shared helpers
// ---------------------------------------------------------------------------

/// The folder a managed policy is read from unless a command says otherwise.
/// Administrators put policy here; a person's own configuration never does.
pub fn default_managed_dir() -> Option<PathBuf> {
    let os = if cfg!(windows) {
        ManagedOs::Windows
    } else if cfg!(target_os = "macos") {
        ManagedOs::MacOs
    } else {
        ManagedOs::Other
    };
    managed_dir_for(os, std::env::var_os("ProgramData").map(PathBuf::from))
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ManagedOs {
    Windows,
    MacOs,
    Other,
}

fn managed_dir_for(os: ManagedOs, program_data: Option<PathBuf>) -> Option<PathBuf> {
    use rio_backend::config::product;
    match os {
        ManagedOs::Windows => program_data
            .map(|base| base.join("Automexia").join("Terminal").join("agents")),
        ManagedOs::MacOs => Some(
            PathBuf::from("/Library/Application Support")
                .join(product::APPLICATION_ID)
                .join("agents"),
        ),
        ManagedOs::Other => Some(
            PathBuf::from("/etc")
                .join(product::EXECUTABLE_NAME)
                .join("agents"),
        ),
    }
}

/// A private file: readable and writable by its owner only where the platform
/// has such a notion. Refuses to replace an existing file unless `force`.
fn create_private_file(path: &Path, force: bool) -> io::Result<File> {
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(parent)?;
    }
    if force {
        match fs::remove_file(path) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
    }
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path).map_err(|error| {
        if error.kind() == io::ErrorKind::AlreadyExists {
            io::Error::new(
                io::ErrorKind::AlreadyExists,
                format!(
                    "{} already exists; use --force to replace it",
                    path.display()
                ),
            )
        } else {
            error
        }
    })
}

fn current_dir() -> PathBuf {
    std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
}

fn quoted(path: &Path) -> String {
    let text = sanitize(&path.display().to_string(), 400);
    if text.contains(char::is_whitespace) {
        format!("\"{text}\"")
    } else {
        text
    }
}

// ---------------------------------------------------------------------------
// doctor
// ---------------------------------------------------------------------------

#[derive(Args, Debug)]
pub struct DoctorArgs {
    /// Spool directory to check; defaults to this machine's Automexia state.
    #[arg(long, value_hint = ValueHint::DirPath)]
    pub spool: Option<PathBuf>,
    /// Rule file to check; defaults to `agents/rules.toml` in the configuration.
    #[arg(long, value_hint = ValueHint::FilePath)]
    pub rules: Option<PathBuf>,
    /// Audit log to verify; defaults to this machine's Automexia state.
    #[arg(long, value_hint = ValueHint::FilePath)]
    pub audit_log: Option<PathBuf>,
    /// Folder that holds a managed policy; defaults to the system-wide one.
    #[arg(long, value_hint = ValueHint::DirPath)]
    pub managed_dir: Option<PathBuf>,
    /// Check only these agents; by default every supported agent is checked.
    #[arg(long, value_enum)]
    pub agent: Vec<AgentArg>,
    /// Print the report as JSON.
    #[arg(long)]
    pub json: bool,
}

fn configuration_enabled() -> Option<bool> {
    // Loading the configuration assumes a configuration directory exists.
    rio_backend::config::product::try_config_dir_path()
        .and_then(|_| rio_backend::config::Config::try_load().ok())
        .map(|config| config.agents.enabled)
}

fn path_extensions() -> Vec<String> {
    if !cfg!(windows) {
        return Vec::new();
    }
    std::env::var("PATHEXT")
        .unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".to_owned())
        .split(';')
        .filter(|ext| !ext.is_empty())
        .map(str::to_owned)
        .collect()
}

fn agent_facts(
    kind: AgentKind,
    settings_path: Option<PathBuf>,
    search_path: Option<&OsString>,
    extensions: &[String],
) -> AgentFacts {
    let extensions: Vec<&str> = extensions.iter().map(String::as_str).collect();
    AgentFacts {
        kind,
        settings: gather_settings(settings_path.as_deref()),
        settings_path,
        executable: search_path.and_then(|search| {
            find_executable(executable_name(kind), search, &extensions)
        }),
    }
}

fn git_fact(git: &impl Git, directory: &Path) -> GitFact {
    match git.run(directory, &["--version"]) {
        Ok(output) if output.success => {
            let line = output.stdout.lines().next().unwrap_or("git").trim();
            GitFact::Installed(sanitize(line, 80))
        }
        _ => GitFact::Missing,
    }
}

fn collect_facts(args: &DoctorArgs) -> Facts {
    let spool_dir = args.spool.clone().or_else(super::spool_dir);
    let (board, spool) = match &spool_dir {
        Some(dir) => (
            match Spool::new(dir).host(HOST_STALE_AFTER) {
                Some(info) => BoardFact::Running { pid: info.pid },
                None => BoardFact::NotRunning,
            },
            gather_spool(dir),
        ),
        None => (
            BoardFact::NoStateDirectory,
            automexia_agent_workspace::doctor::SpoolFact::NotCreatedYet,
        ),
    };
    let wanted: Vec<AgentKind> = if args.agent.is_empty() {
        AgentKind::ALL.to_vec()
    } else {
        let mut kinds: Vec<AgentKind> = Vec::new();
        for arg in &args.agent {
            let kind: AgentKind = (*arg).into();
            if !kinds.contains(&kind) {
                kinds.push(kind);
            }
        }
        kinds
    };
    let search_path = std::env::var_os("PATH");
    let extensions = path_extensions();
    let agents = wanted
        .into_iter()
        .map(|kind| {
            agent_facts(
                kind,
                default_settings_path(kind),
                search_path.as_ref(),
                &extensions,
            )
        })
        .collect();
    let managed = args
        .managed_dir
        .clone()
        .or_else(default_managed_dir)
        .map(|dir| ManagedFact {
            managed: load_managed(&dir),
            dir,
        });
    Facts {
        config_enabled: configuration_enabled(),
        in_agent_pane: non_empty_env(SPOOL_ENV).is_some(),
        board,
        spool,
        agents,
        rules: gather_rules(args.rules.clone().or_else(super::rules_path).as_deref()),
        managed,
        audit: gather_audit(args.audit_log.clone().or_else(super::audit_path).as_deref()),
        git: git_fact(&SystemGit::new(), &current_dir()),
    }
}

pub(super) fn run_doctor(args: &DoctorArgs) -> Result<(), Box<dyn Error>> {
    let report = diagnose(&collect_facts(args));
    if args.json {
        println!("{}", report.to_json());
    } else {
        print!("{}", report.render(crate::cli::terminal_width()));
    }
    if report.has_failures() {
        return Err(format!("{} check(s) failed", report.count(Severity::Fail)).into());
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// worktree
// ---------------------------------------------------------------------------

#[derive(Args, Debug)]
pub struct WorktreeCommand {
    #[command(subcommand)]
    pub action: WorktreeAction,
}

#[derive(Args, Debug)]
pub struct WorktreeCommon {
    /// Repository to work in; defaults to the current folder.
    #[arg(long, value_hint = ValueHint::DirPath)]
    pub repo: Option<PathBuf>,
    /// Prefix of the branch names Automexia creates.
    #[arg(long, default_value = DEFAULT_BRANCH_PREFIX)]
    pub branch_prefix: String,
}

#[derive(Subcommand, Debug)]
pub enum WorktreeAction {
    /// Give a task its own folder and branch, so agents do not share a checkout.
    Add {
        /// A short name: letters, digits, '.', '_' and '-'.
        name: String,
        #[command(flatten)]
        common: WorktreeCommon,
        /// Branch, tag or commit to start from; defaults to the current commit.
        #[arg(long)]
        base: Option<String>,
        /// Folder to create; defaults to `<repository>.worktrees/<name>`.
        #[arg(long, value_hint = ValueHint::DirPath)]
        path: Option<PathBuf>,
        /// Check out the branch if it already exists.
        #[arg(long)]
        reuse_branch: bool,
        /// Print machine-readable JSON.
        #[arg(long)]
        json: bool,
    },
    /// List the worktrees Automexia made.
    List {
        #[command(flatten)]
        common: WorktreeCommon,
        /// Also list the main checkout and worktrees made some other way.
        #[arg(long)]
        all: bool,
        /// Check each folder for uncommitted changes.
        #[arg(long)]
        status: bool,
        /// Print machine-readable JSON.
        #[arg(long)]
        json: bool,
    },
    /// Remove a worktree. Uncommitted work is kept unless you pass --force.
    Remove {
        name: String,
        #[command(flatten)]
        common: WorktreeCommon,
        /// Discard uncommitted changes, and delete an unmerged branch.
        #[arg(long)]
        force: bool,
        /// Also delete the branch.
        #[arg(long)]
        delete_branch: bool,
    },
}

#[derive(Serialize)]
struct CreatedView {
    name: String,
    branch: String,
    path: String,
    head: Option<String>,
    reused_branch: bool,
}

#[derive(Serialize)]
struct EntryView {
    name: Option<String>,
    branch: Option<String>,
    path: String,
    head: Option<String>,
    managed: bool,
    dirty: Option<bool>,
    locked: bool,
    prunable: bool,
    detached: bool,
    bare: bool,
}

fn entry_view(entry: &Entry, prefix: &str) -> EntryView {
    let managed = is_managed(entry, prefix);
    EntryView {
        name: entry
            .branch
            .as_deref()
            .filter(|_| managed)
            .and_then(|branch| branch.strip_prefix(prefix))
            .map(str::to_owned),
        branch: entry.branch.clone(),
        path: entry.path.to_string_lossy().into_owned(),
        head: entry
            .head
            .as_ref()
            .map(|head| head.chars().take(7).collect()),
        managed,
        dirty: entry.dirty,
        locked: entry.locked,
        prunable: entry.prunable,
        detached: entry.detached,
        bare: entry.bare,
    }
}

fn describe_created(created: &Created) -> String {
    let mut text = format!(
        "Created worktree `{}` on branch {} at {}",
        created.name,
        created.branch,
        quoted(&created.path)
    );
    if let Some(head) = &created.head {
        text.push_str(&format!(" ({head})"));
    }
    text.push_str(".\n");
    if created.reused_branch {
        text.push_str("The branch already existed and was checked out.\n");
    }
    text.push_str(&format!(
        "Open a pane in that folder and start your agent there. When it is done:\n  automexia agent worktree remove {}\n",
        created.name
    ));
    text
}

fn describe_list(entries: &[Entry], prefix: &str, width: usize) -> String {
    if entries.is_empty() {
        return "No Automexia worktrees. Make one with `automexia agent worktree add <name>`.\n"
            .to_owned();
    }
    let rows: Vec<(String, String, String)> = entries
        .iter()
        .map(|entry| {
            let view = entry_view(entry, prefix);
            let name = view.name.or(view.branch).unwrap_or_else(|| {
                if entry.bare { "(bare)" } else { "(detached)" }.into()
            });
            let state = if entry.prunable {
                "missing"
            } else if entry.locked {
                "locked"
            } else {
                match entry.dirty {
                    Some(true) => "changes",
                    Some(false) => "clean",
                    None => "-",
                }
            };
            (
                sanitize(&name, 48),
                state.to_owned(),
                sanitize(&entry.path.display().to_string(), width.max(40)),
            )
        })
        .collect();
    let name_width = rows
        .iter()
        .map(|r| r.0.chars().count())
        .max()
        .unwrap_or(4)
        .max(4);
    let mut text = format!("{:<name_width$}  {:<7}  PATH\n", "NAME", "STATE");
    for (name, state, path) in rows {
        text.push_str(&format!("{name:<name_width$}  {state:<7}  {path}\n"));
    }
    text
}

fn describe_removed(removed: &Removed) -> String {
    format!(
        "Removed the worktree at {}{}.\n",
        quoted(&removed.path),
        if removed.branch_deleted {
            format!(" and the branch {}", removed.branch)
        } else {
            format!(". The branch {} is kept.", removed.branch)
        }
    )
}

pub(super) fn run_worktree(command: &WorktreeCommand) -> Result<(), Box<dyn Error>> {
    run_worktree_with(&SystemGit::new(), command, &current_dir())
}

fn run_worktree_with(
    git: &impl Git,
    command: &WorktreeCommand,
    cwd: &Path,
) -> Result<(), Box<dyn Error>> {
    let repo =
        |common: &WorktreeCommon| common.repo.clone().unwrap_or_else(|| cwd.to_owned());
    match &command.action {
        WorktreeAction::Add {
            name,
            common,
            base,
            path,
            reuse_branch,
            json,
        } => {
            let created = worktree::add(
                git,
                &AddRequest {
                    repo: repo(common),
                    name: Name::new(name)?,
                    base: base.clone(),
                    // Git runs inside the repository, so a relative folder
                    // must be fixed against where the person ran this.
                    path: path.as_ref().map(|path| cwd.join(path)),
                    branch_prefix: common.branch_prefix.clone(),
                    reuse_branch: *reuse_branch,
                },
            )?;
            if *json {
                let view = CreatedView {
                    name: created.name.clone(),
                    branch: created.branch.clone(),
                    path: created.path.to_string_lossy().into_owned(),
                    head: created.head.clone(),
                    reused_branch: created.reused_branch,
                };
                println!("{}", serde_json::to_string_pretty(&view)?);
            } else {
                print!("{}", describe_created(&created));
            }
        }
        WorktreeAction::List {
            common,
            all,
            status,
            json,
        } => {
            let entries = worktree::list(
                git,
                &ListRequest {
                    repo: repo(common),
                    branch_prefix: common.branch_prefix.clone(),
                    all: *all,
                    check_dirty: *status,
                },
            )?;
            if *json {
                let views: Vec<EntryView> = entries
                    .iter()
                    .map(|entry| entry_view(entry, &common.branch_prefix))
                    .collect();
                println!("{}", serde_json::to_string_pretty(&views)?);
            } else {
                print!(
                    "{}",
                    describe_list(
                        &entries,
                        &common.branch_prefix,
                        crate::cli::terminal_width()
                    )
                );
            }
        }
        WorktreeAction::Remove {
            name,
            common,
            force,
            delete_branch,
        } => {
            let removed = worktree::remove(
                git,
                &RemoveRequest {
                    repo: repo(common),
                    name: Name::new(name)?,
                    branch_prefix: common.branch_prefix.clone(),
                    force: *force,
                    delete_branch: *delete_branch,
                },
            )?;
            print!("{}", describe_removed(&removed));
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// policy
// ---------------------------------------------------------------------------

#[derive(Args, Debug)]
pub struct PolicyCommand {
    #[command(subcommand)]
    pub action: PolicyAction,
}

/// Whether a person's own `allow` rules still count under a managed policy.
#[derive(Clone, Copy, Debug, Eq, PartialEq, ValueEnum)]
pub enum UserAllowArg {
    /// Both layers may allow; deny and ask from either layer still win.
    Keep,
    /// Only the managed policy may allow.
    Ignore,
}

impl From<UserAllowArg> for UserAllow {
    fn from(value: UserAllowArg) -> Self {
        match value {
            UserAllowArg::Keep => UserAllow::Keep,
            UserAllowArg::Ignore => UserAllow::Ignore,
        }
    }
}

#[derive(Subcommand, Debug)]
pub enum PolicyAction {
    /// Make a signing key for managed policies. Keep the secret file safe.
    Keygen {
        /// Folder to write the key files to.
        #[arg(long, value_hint = ValueHint::DirPath)]
        out_dir: PathBuf,
        /// File name stem for the key files.
        #[arg(long, default_value = "automexia-policy")]
        name: String,
        /// Replace key files that already exist.
        #[arg(long)]
        force: bool,
    },
    /// Sign a rule file and write the folder to deploy to machines.
    Sign {
        /// The rule file to distribute, as `automexia agent rules check` reads it.
        #[arg(long, value_hint = ValueHint::FilePath)]
        policy: PathBuf,
        /// The secret key file `keygen` wrote.
        #[arg(long, value_hint = ValueHint::FilePath)]
        key: PathBuf,
        /// Folder to write `policy.toml`, `manifest.json` and `trusted-keys.toml` to.
        #[arg(long, value_hint = ValueHint::DirPath)]
        out_dir: PathBuf,
        /// Whether people's own allow rules still count.
        #[arg(long, value_enum, default_value = "keep")]
        user_allow_rules: UserAllowArg,
    },
    /// Check the managed policy in a folder, as the board would.
    Verify {
        /// Folder to check; defaults to the system-wide managed folder.
        #[arg(long, value_hint = ValueHint::DirPath)]
        managed_dir: Option<PathBuf>,
    },
    /// Print the system-wide managed folder.
    Path,
}

/// What `keygen` made.
#[derive(Debug)]
struct Keys {
    secret: PathBuf,
    trust: PathBuf,
    public_hex: String,
    id: String,
}

fn keygen(
    out_dir: &Path,
    name: &str,
    force: bool,
    seed: [u8; 32],
) -> Result<Keys, Box<dyn Error>> {
    let valid = !name.is_empty()
        && name.len() <= 64
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
        && !name.starts_with('.');
    if !valid {
        return Err("the key name may use letters, digits, '.', '_' and '-' only".into());
    }
    let key = signing_key_from_seed(seed);
    let secret = out_dir.join(format!("{name}.key"));
    let trust = out_dir.join(format!("{name}.trusted-keys.toml"));
    // Check both files before writing either, so a refusal leaves no half-made pair.
    for path in [&secret, &trust] {
        if !force && path.exists() {
            return Err(format!(
                "{} already exists; use --force to replace it",
                path.display()
            )
            .into());
        }
    }
    let mut file = create_private_file(&secret, force)?;
    writeln!(file, "{}", secret_key_hex(&key))?;
    file.sync_all()?;
    let entry = trusted_key_entry(&key.verifying_key(), name);
    let mut trust_file = create_private_file(&trust, force)?;
    write!(trust_file, "version = 1\n\n{entry}")?;
    trust_file.sync_all()?;
    Ok(Keys {
        secret,
        trust,
        public_hex: managed::public_key_hex(&key),
        id: key_id(&key.verifying_key()),
    })
}

fn read_limited(path: &Path, limit: u64) -> Result<Vec<u8>, Box<dyn Error>> {
    let meta = fs::metadata(path)
        .map_err(|error| format!("cannot read {}: {error}", path.display()))?;
    if !meta.is_file() || meta.len() > limit {
        return Err(format!(
            "{} is not a regular file of at most {limit} bytes",
            path.display()
        )
        .into());
    }
    Ok(fs::read(path)?)
}

/// Sign `policy_path` with the key in `key_path` and write the deployable
/// folder. Returns the lines to show.
fn sign_policy(
    policy_path: &Path,
    key_path: &Path,
    out_dir: &Path,
    user_allow: UserAllow,
) -> Result<Vec<String>, Box<dyn Error>> {
    let policy = read_limited(policy_path, MAX_RULE_FILE_BYTES as u64)?;
    let key_text = String::from_utf8(read_limited(key_path, 1024)?)
        .map_err(|_| "the key file is not a signing key")?;
    let key = signing_key_from_hex(&key_text)?;
    let manifest = sign(&policy, &key, user_allow)
        .map_err(|error| format!("{}: {error}", policy_path.display()))?;
    let id = key_id(&key.verifying_key());
    let mut lines = Vec::new();

    // The folder must also say which keys to trust. Write it for a first
    // signing; for later ones, refuse to disagree with what is there.
    let trusted_path = out_dir.join(TRUSTED_KEYS_FILE);
    let entry = trusted_key_entry(&key.verifying_key(), "managed policy signer");
    let mut write_trusted = None;
    match fs::read_to_string(&trusted_path) {
        Ok(existing) => {
            let known = TrustedKeys::parse(&existing)
                .map_err(|error| format!("{}: {error}", trusted_path.display()))?;
            if !known.contains(&id) {
                return Err(format!(
                    "{} does not list this signing key ({id}). Add this entry to it, then sign again:\n\n{entry}",
                    trusted_path.display()
                )
                .into());
            }
            lines.push(format!(
                "{} already trusts key {id} ({} key(s) listed).",
                trusted_path.display(),
                known.len()
            ));
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            write_trusted = Some(format!("version = 1\n\n{entry}"));
        }
        Err(error) => {
            return Err(format!("cannot read {}: {error}", trusted_path.display()).into())
        }
    }
    publish(out_dir, &policy, &manifest)?;
    if let Some(text) = write_trusted {
        fs::write(&trusted_path, text)?;
        lines.push(format!(
            "Wrote {} trusting key {id}.",
            trusted_path.display()
        ));
    }
    lines.push(format!(
        "Signed {} with key {id}; user allow rules: {}.",
        policy_path.display(),
        user_allow.as_str()
    ));
    lines.push(format!(
        "Deploy the contents of {} to the managed folder on each machine (`automexia agent policy path`), owned by an administrator and writable only by them.",
        out_dir.display()
    ));
    Ok(lines)
}

pub(super) fn run_policy(command: &PolicyCommand) -> Result<(), Box<dyn Error>> {
    match &command.action {
        PolicyAction::Keygen {
            out_dir,
            name,
            force,
        } => {
            let mut seed = [0u8; 32];
            getrandom::fill(&mut seed)
                .map_err(|error| format!("could not get random bytes: {error}"))?;
            let keys = keygen(out_dir, name, *force, seed)?;
            println!("Wrote the secret signing key to {}.", keys.secret.display());
            println!("Keep it private and out of source control: anyone who has it can sign policies.");
            println!(
                "Wrote the public key (id {}) to {}.",
                keys.id,
                keys.trust.display()
            );
            println!("Public key: {}", keys.public_hex);
        }
        PolicyAction::Sign {
            policy,
            key,
            out_dir,
            user_allow_rules,
        } => {
            for line in sign_policy(policy, key, out_dir, (*user_allow_rules).into())? {
                println!("{line}");
            }
        }
        PolicyAction::Verify { managed_dir } => {
            let dir = managed_dir
                .clone()
                .or_else(default_managed_dir)
                .ok_or("this machine has no system-wide folder; pass --managed-dir")?;
            let managed = load_managed(&dir);
            match &managed {
                Managed::NotConfigured => {
                    println!("{}: no managed policy here.", dir.display());
                }
                Managed::Enforced(_) => {
                    println!("{}: {}.", dir.display(), managed.describe());
                }
                Managed::Untrusted(_) => {
                    return Err(
                        format!("{}: {}.", dir.display(), managed.describe()).into()
                    );
                }
            }
        }
        PolicyAction::Path => {
            let dir = default_managed_dir().ok_or(
                "this machine has no system-wide managed folder; pass --managed-dir",
            )?;
            println!("{}", dir.display());
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// audit export
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, Eq, PartialEq, ValueEnum)]
pub enum ExportFormatArg {
    /// The log's own lines: lossless, and verifiable again by the receiver.
    Jsonl,
    /// Flat columns for a spreadsheet.
    Csv,
}

fn time_arg(text: &str) -> Result<u64, String> {
    parse_time(text)
}

#[derive(Args, Debug)]
pub struct ExportArgs {
    /// Audit log to read instead of the default.
    #[arg(long, value_hint = ValueHint::FilePath)]
    pub path: Option<PathBuf>,
    /// Write to this file instead of standard output.
    #[arg(long, value_hint = ValueHint::FilePath)]
    pub out: Option<PathBuf>,
    /// Replace the output file if it exists.
    #[arg(long, requires = "out")]
    pub force: bool,
    #[arg(long, value_enum, default_value = "jsonl")]
    pub format: ExportFormatArg,
    /// Only records at or after this time: YYYY-MM-DD, an RFC 3339 time, or unix milliseconds.
    #[arg(long, value_parser = time_arg)]
    pub since: Option<u64>,
    /// Only records before this time, in the same forms.
    #[arg(long, value_parser = time_arg)]
    pub until: Option<u64>,
    /// Only records of this agent, such as `claude-code` or `codex`.
    #[arg(long)]
    pub agent: Option<String>,
    /// Only records with this decision, such as `deny`.
    #[arg(long)]
    pub decision: Option<String>,
    /// Only records of this kind of event.
    #[arg(long)]
    pub event: Option<String>,
    /// Only records of this pane.
    #[arg(long)]
    pub pane: Option<String>,
    /// Skip the integrity check. For examining a log that no longer verifies.
    #[arg(long)]
    pub no_verify: bool,
}

impl ExportArgs {
    fn filter(&self) -> Filter {
        Filter {
            since_ms: self.since,
            until_ms: self.until,
            agent: self.agent.clone(),
            decision: self.decision.clone(),
            event: self.event.clone(),
            pane: self.pane.clone(),
        }
    }

    fn format(&self) -> Format {
        match self.format {
            ExportFormatArg::Jsonl => Format::Jsonl,
            ExportFormatArg::Csv => Format::Csv,
        }
    }
}

fn describe_export(summary: &ExportSummary, destination: &str) -> String {
    let mut text = format!(
        "Exported {} of {} records to {destination}.",
        summary.exported, summary.scanned
    );
    match (&summary.chain_end, summary.complete) {
        (Some(hash), true) => text.push_str(&format!(
            " The log verified; the chain ends at {hash}, and the JSON lines can be verified again."
        )),
        (Some(hash), false) => text.push_str(&format!(
            " The log verified (the chain ends at {hash}), but this is a selection, so the output is not a chain on its own."
        )),
        (None, _) => text.push_str(" The log was NOT verified."),
    }
    if let (Some(first), Some(last)) = (summary.first_ts_ms, summary.last_ts_ms) {
        text.push_str(&format!(
            " From {} to {}.",
            export::format_time(first),
            export::format_time(last)
        ));
    }
    text
}

/// Write to `path` through a temporary file so a failed export leaves nothing.
fn export_to_file(
    path: &Path,
    force: bool,
    log: &Path,
    filter: &Filter,
    format: Format,
    verify: bool,
) -> Result<ExportSummary, Box<dyn Error>> {
    if path.exists() && !force {
        return Err(format!(
            "{} already exists; use --force to replace it",
            path.display()
        )
        .into());
    }
    let mut name = path
        .file_name()
        .map(|n| n.to_os_string())
        .unwrap_or_default();
    name.push(".automexia-tmp");
    let temporary = path.with_file_name(name);
    let file = create_private_file(&temporary, true)?;
    let mut writer = BufWriter::new(file);
    let outcome = export_log(log, filter, format, verify, &mut writer)
        .map_err(|error| Box::new(error) as Box<dyn Error>)
        .and_then(|summary| {
            writer.flush()?;
            writer.get_ref().sync_all()?;
            Ok(summary)
        });
    drop(writer);
    match outcome {
        Ok(summary) => {
            if let Err(error) = fs::rename(&temporary, path) {
                let _ = fs::remove_file(&temporary);
                return Err(error.into());
            }
            Ok(summary)
        }
        Err(error) => {
            let _ = fs::remove_file(&temporary);
            Err(error)
        }
    }
}

pub(super) fn run_export(args: &ExportArgs) -> Result<(), Box<dyn Error>> {
    let log = args
        .path
        .clone()
        .or_else(super::audit_path)
        .ok_or_else(no_state_directory)?;
    let filter = args.filter();
    let verify = !args.no_verify;
    let (summary, destination) = match &args.out {
        Some(out) => (
            export_to_file(out, args.force, &log, &filter, args.format(), verify)?,
            out.display().to_string(),
        ),
        None => {
            let stdout = io::stdout();
            let mut writer = BufWriter::new(stdout.lock());
            match export_log(&log, &filter, args.format(), verify, &mut writer) {
                Ok(summary) => (summary, "standard output".to_owned()),
                // The reader of a pipe went away (`| head`): nothing to report.
                Err(ExportError::Write(error))
                    if error.kind() == io::ErrorKind::BrokenPipe =>
                {
                    return Ok(())
                }
                Err(error) => return Err(error.into()),
            }
        }
    };
    eprintln!("{}", describe_export(&summary, &destination));
    Ok(())
}

#[cfg(test)]
mod tests {
    use automexia_agent_workspace::audit::{
        AuditEntry, AuditLimits, AuditSink, FileAuditLog,
    };
    use automexia_agent_workspace::worktree::GitOutput;

    use super::*;

    #[test]
    fn the_managed_folder_follows_each_platforms_convention() {
        assert_eq!(
            managed_dir_for(ManagedOs::Other, None),
            Some(PathBuf::from("/etc/automexia/agents"))
        );
        assert_eq!(
            managed_dir_for(ManagedOs::MacOs, None),
            Some(
                PathBuf::from("/Library/Application Support")
                    .join("io.github.AmjedAllaya.AutomexiaTerminal")
                    .join("agents")
            )
        );
        assert_eq!(
            managed_dir_for(ManagedOs::Windows, Some(PathBuf::from("C:\\ProgramData"))),
            Some(
                PathBuf::from("C:\\ProgramData")
                    .join("Automexia")
                    .join("Terminal")
                    .join("agents")
            )
        );
        // A Windows machine without ProgramData has no system-wide folder.
        assert_eq!(managed_dir_for(ManagedOs::Windows, None), None);
    }

    // -- doctor --------------------------------------------------------------

    struct FakeGit(Result<GitOutput, automexia_agent_workspace::worktree::GitFailure>);

    impl Git for FakeGit {
        fn run(
            &self,
            _directory: &Path,
            _args: &[&str],
        ) -> Result<GitOutput, automexia_agent_workspace::worktree::GitFailure> {
            match &self.0 {
                Ok(output) => Ok(output.clone()),
                Err(automexia_agent_workspace::worktree::GitFailure::NotInstalled) => {
                    Err(automexia_agent_workspace::worktree::GitFailure::NotInstalled)
                }
                Err(_) => Err(automexia_agent_workspace::worktree::GitFailure::Timeout),
            }
        }
    }

    #[test]
    fn git_is_detected_by_its_version_line() {
        let found = FakeGit(Ok(GitOutput {
            success: true,
            stdout: "git version 2.43.0\n".into(),
            stderr: String::new(),
        }));
        assert_eq!(
            git_fact(&found, Path::new(".")),
            GitFact::Installed("git version 2.43.0".into())
        );
        let missing = FakeGit(Err(
            automexia_agent_workspace::worktree::GitFailure::NotInstalled,
        ));
        assert_eq!(git_fact(&missing, Path::new(".")), GitFact::Missing);
        let broken = FakeGit(Ok(GitOutput::default()));
        assert_eq!(git_fact(&broken, Path::new(".")), GitFact::Missing);
    }

    #[test]
    fn agent_facts_combine_settings_and_the_program_search() {
        let dir = tempfile::tempdir().unwrap();
        let settings = dir.path().join("settings.json");
        fs::write(&settings, "{}").unwrap();
        let bin = dir.path().join("bin");
        fs::create_dir(&bin).unwrap();
        let program = bin.join(executable_name(AgentKind::ClaudeCode));
        fs::write(&program, "#!/bin/sh\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
        }
        let search = std::env::join_paths([&bin]).unwrap();
        let facts =
            agent_facts(AgentKind::ClaudeCode, Some(settings), Some(&search), &[]);
        assert_eq!(facts.executable, Some(program));
        assert!(matches!(
            facts.settings,
            automexia_agent_workspace::doctor::SettingsFact::Text(_)
        ));
        // No search path and no settings location: both are simply unknown.
        let none = agent_facts(AgentKind::Codex, None, None, &[]);
        assert!(none.executable.is_none());
        assert_eq!(
            none.settings,
            automexia_agent_workspace::doctor::SettingsFact::NoPath
        );
    }

    #[test]
    fn collecting_facts_never_panics_on_an_empty_machine() {
        let dir = tempfile::tempdir().unwrap();
        let args = DoctorArgs {
            spool: Some(dir.path().join("spool")),
            rules: Some(dir.path().join("rules.toml")),
            audit_log: Some(dir.path().join("audit.jsonl")),
            managed_dir: Some(dir.path().join("managed")),
            agent: vec![AgentArg::Codex],
            json: true,
        };
        let facts = collect_facts(&args);
        assert_eq!(facts.agents.len(), 1);
        assert_eq!(facts.board, BoardFact::NotRunning);
        let report = diagnose(&facts);
        assert!(!report.checks.is_empty());
        assert!(report.checks.iter().any(|c| c.id == "audit"));
    }

    // -- worktree views -------------------------------------------------------

    fn entry(branch: Option<&str>, dirty: Option<bool>) -> Entry {
        Entry {
            path: PathBuf::from("/w/shop.worktrees/task-1"),
            head: Some("abcdef1234567890".into()),
            branch: branch.map(str::to_owned),
            dirty,
            ..Entry::default()
        }
    }

    #[test]
    fn the_list_is_a_table_with_words_for_states() {
        let entries = vec![
            entry(Some("automexia/task-1"), Some(true)),
            Entry {
                locked: true,
                ..entry(Some("automexia/task-2"), None)
            },
            Entry {
                prunable: true,
                ..entry(Some("automexia/task-3"), None)
            },
            entry(Some("main"), Some(false)),
        ];
        let text = describe_list(&entries, DEFAULT_BRANCH_PREFIX, 100);
        let lines: Vec<&str> = text.lines().collect();
        assert!(lines[0].starts_with("NAME"));
        assert!(lines[1].starts_with("task-1") && lines[1].contains("changes"));
        assert!(lines[2].contains("locked"));
        assert!(lines[3].contains("missing"));
        assert!(lines[4].starts_with("main") && lines[4].contains("clean"));
        assert!(describe_list(&[], DEFAULT_BRANCH_PREFIX, 100)
            .contains("No Automexia worktrees"));
    }

    #[test]
    fn list_json_names_managed_worktrees_by_their_short_name() {
        let view = entry_view(
            &entry(Some("automexia/task-1"), Some(false)),
            DEFAULT_BRANCH_PREFIX,
        );
        assert_eq!(view.name.as_deref(), Some("task-1"));
        assert!(view.managed);
        assert_eq!(view.head.as_deref(), Some("abcdef1"));
        let other = entry_view(&entry(Some("main"), None), DEFAULT_BRANCH_PREFIX);
        assert!(other.name.is_none() && !other.managed);
    }

    #[test]
    fn creation_and_removal_tell_the_person_what_happened() {
        let text = describe_created(&Created {
            name: "task-1".into(),
            branch: "automexia/task-1".into(),
            path: PathBuf::from("/w/my shop.worktrees/task-1"),
            head: Some("abc1234".into()),
            reused_branch: true,
        });
        assert!(text.contains("\"/w/my shop.worktrees/task-1\""));
        assert!(text.contains("already existed"));
        assert!(text.contains("worktree remove task-1"));
        let kept = describe_removed(&Removed {
            path: PathBuf::from("/w/x"),
            branch: "automexia/x".into(),
            branch_deleted: false,
        });
        assert!(kept.contains("is kept"));
        let gone = describe_removed(&Removed {
            path: PathBuf::from("/w/x"),
            branch: "automexia/x".into(),
            branch_deleted: true,
        });
        assert!(gone.contains("and the branch automexia/x"));
    }

    // -- policy ----------------------------------------------------------------

    const POLICY: &str = "version = 1\n[[rule]]\nid = \"no-rm\"\naction = \"deny\"\ntool = \"Bash\"\ncommand = [\"rm -rf\"]\n";

    #[test]
    fn keygen_writes_a_private_key_and_a_trust_file() {
        let dir = tempfile::tempdir().unwrap();
        let keys = keygen(dir.path(), "acme", false, [5; 32]).unwrap();
        assert_eq!(keys.secret, dir.path().join("acme.key"));
        let secret = fs::read_to_string(&keys.secret).unwrap();
        assert_eq!(secret.trim().len(), 64);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&keys.secret).unwrap().permissions().mode();
            assert_eq!(mode & 0o077, 0, "the secret key must be private");
        }
        let trust = fs::read_to_string(&keys.trust).unwrap();
        assert!(trust.contains(&keys.public_hex));
        assert!(TrustedKeys::parse(&trust).is_ok());
        // It will not overwrite a key without --force.
        let again = keygen(dir.path(), "acme", false, [6; 32]).unwrap_err();
        assert!(again.to_string().contains("--force"));
        assert_eq!(fs::read_to_string(&keys.secret).unwrap(), secret);
        let forced = keygen(dir.path(), "acme", true, [6; 32]).unwrap();
        assert_ne!(forced.id, keys.id);
    }

    #[test]
    fn keygen_never_leaves_half_a_pair_or_overwrites_a_trust_file() {
        let dir = tempfile::tempdir().unwrap();
        // A trust file in the way stops the whole command before a key is written.
        let trust = dir.path().join("acme.trusted-keys.toml");
        fs::write(&trust, "mine").unwrap();
        let error = keygen(dir.path(), "acme", false, [5; 32]).unwrap_err();
        assert!(error.to_string().contains("--force"));
        assert!(!dir.path().join("acme.key").exists());
        assert_eq!(fs::read_to_string(&trust).unwrap(), "mine");
    }

    #[test]
    fn a_comment_that_mentions_a_key_does_not_make_it_trusted() {
        let dir = tempfile::tempdir().unwrap();
        let (policy, key) = make_policy_files(dir.path());
        let out = dir.path().join("dist");
        fs::create_dir_all(&out).unwrap();
        let signer = signing_key_from_hex(&fs::read_to_string(&key).unwrap()).unwrap();
        // The key appears in the file, but only in a comment.
        fs::write(
            out.join(TRUSTED_KEYS_FILE),
            format!("version = 1\n# {}\n", managed::public_key_hex(&signer)),
        )
        .unwrap();
        let error = sign_policy(&policy, &key, &out, UserAllow::Keep).unwrap_err();
        assert!(error.to_string().contains("does not list this signing key"));
        assert!(!out.join("manifest.json").exists());
    }

    #[test]
    fn repeated_agent_flags_are_checked_once() {
        let dir = tempfile::tempdir().unwrap();
        let facts = collect_facts(&DoctorArgs {
            spool: Some(dir.path().join("spool")),
            rules: Some(dir.path().join("rules.toml")),
            audit_log: Some(dir.path().join("audit.jsonl")),
            managed_dir: Some(dir.path().join("managed")),
            agent: vec![AgentArg::Codex, AgentArg::ClaudeCode, AgentArg::Codex],
            json: false,
        });
        assert_eq!(facts.agents.len(), 2);
    }

    #[test]
    fn a_relative_worktree_folder_is_fixed_against_where_the_person_is() {
        if !git_installed() {
            eprintln!("git is not installed; skipping");
            return;
        }
        let base = tempfile::tempdir().unwrap();
        let git = isolated_git(base.path());
        let repo = repository(base.path(), &git);
        let elsewhere = base.path().join("elsewhere");
        fs::create_dir(&elsewhere).unwrap();
        run_worktree_with(
            &git,
            &WorktreeCommand {
                action: WorktreeAction::Add {
                    name: "rel".into(),
                    common: common(&repo),
                    base: None,
                    path: Some(PathBuf::from("made-here")),
                    reuse_branch: false,
                    json: false,
                },
            },
            &elsewhere,
        )
        .unwrap();
        assert!(elsewhere.join("made-here").join("readme.txt").is_file());
        assert!(!repo.join("made-here").exists());
    }

    #[test]
    fn key_names_cannot_escape_the_folder() {
        let dir = tempfile::tempdir().unwrap();
        for bad in ["", "../x", "a/b", "a\\b", ".hidden", "a b", &"x".repeat(65)] {
            assert!(keygen(dir.path(), bad, false, [1; 32]).is_err(), "{bad:?}");
        }
    }

    fn make_policy_files(dir: &Path) -> (PathBuf, PathBuf) {
        let policy = dir.join("rules.toml");
        fs::write(&policy, POLICY).unwrap();
        let keys = keygen(dir, "k", false, [9; 32]).unwrap();
        (policy, keys.secret)
    }

    #[test]
    fn a_signed_folder_verifies_the_way_the_board_reads_it() {
        let dir = tempfile::tempdir().unwrap();
        let (policy, key) = make_policy_files(dir.path());
        let out = dir.path().join("dist");
        let lines = sign_policy(&policy, &key, &out, UserAllow::Ignore).unwrap();
        assert!(lines
            .iter()
            .any(|l| l.contains("Wrote") && l.contains("trusting")));
        assert!(lines.iter().any(|l| l.contains("user allow rules: ignore")));
        match load_managed(&out) {
            Managed::Enforced(enforced) => {
                assert_eq!(enforced.user_allow, UserAllow::Ignore);
                assert_eq!(enforced.rules.rule_count(), 1);
            }
            other => panic!("{other:?}"),
        }
        // Signing again with the same key keeps the trust file.
        let lines = sign_policy(&policy, &key, &out, UserAllow::Keep).unwrap();
        assert!(lines.iter().any(|l| l.contains("already trusts")));
        assert!(matches!(load_managed(&out), Managed::Enforced(_)));
    }

    #[test]
    fn a_different_key_is_refused_with_the_entry_to_add() {
        let dir = tempfile::tempdir().unwrap();
        let (policy, key) = make_policy_files(dir.path());
        let out = dir.path().join("dist");
        sign_policy(&policy, &key, &out, UserAllow::Keep).unwrap();
        let other = keygen(dir.path(), "other", false, [10; 32]).unwrap();
        let error =
            sign_policy(&policy, &other.secret, &out, UserAllow::Keep).unwrap_err();
        let text = error.to_string();
        assert!(text.contains("does not list this signing key"));
        assert!(text.contains("[[key]]"));
    }

    #[test]
    fn a_broken_policy_or_key_is_never_signed() {
        let dir = tempfile::tempdir().unwrap();
        let (policy, key) = make_policy_files(dir.path());
        let out = dir.path().join("dist");
        fs::write(&policy, "version = 2\n").unwrap();
        assert!(sign_policy(&policy, &key, &out, UserAllow::Keep).is_err());
        assert!(!out.join("manifest.json").exists());
        fs::write(&policy, POLICY).unwrap();
        fs::write(&key, "not a key").unwrap();
        assert!(sign_policy(&policy, &key, &out, UserAllow::Keep).is_err());
        assert!(
            sign_policy(&dir.path().join("none"), &key, &out, UserAllow::Keep).is_err()
        );
    }

    // -- audit export -----------------------------------------------------------

    fn sample_log(dir: &Path) -> PathBuf {
        let path = dir.join("audit.jsonl");
        let mut log = FileAuditLog::open(&path, AuditLimits::default()).unwrap();
        for index in 0..4u64 {
            log.append(
                AuditEntry {
                    event: "decision",
                    agent: if index % 2 == 0 {
                        "codex"
                    } else {
                        "claude-code"
                    }
                    .into(),
                    decision: Some("deny".into()),
                    ..AuditEntry::default()
                },
                1_000 * (index + 1),
            )
            .unwrap();
        }
        path
    }

    #[test]
    fn exporting_to_a_file_is_atomic_private_and_refuses_to_overwrite() {
        let dir = tempfile::tempdir().unwrap();
        let log = sample_log(dir.path());
        let out = dir.path().join("export.jsonl");
        let filter = Filter {
            agent: Some("codex".into()),
            ..Filter::default()
        };
        let summary =
            export_to_file(&out, false, &log, &filter, Format::Jsonl, true).unwrap();
        assert_eq!(summary.exported, 2);
        assert_eq!(fs::read_to_string(&out).unwrap().lines().count(), 2);
        assert!(!dir.path().join("export.jsonl.automexia-tmp").exists());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(fs::metadata(&out).unwrap().permissions().mode() & 0o077, 0);
        }
        let refused =
            export_to_file(&out, false, &log, &Filter::default(), Format::Csv, true)
                .unwrap_err();
        assert!(refused.to_string().contains("--force"));
        export_to_file(&out, true, &log, &Filter::default(), Format::Csv, true).unwrap();
        assert!(fs::read_to_string(&out).unwrap().starts_with("seq,ts_ms"));
    }

    #[test]
    fn a_failed_export_leaves_no_file_behind() {
        let dir = tempfile::tempdir().unwrap();
        let log = sample_log(dir.path());
        let text = fs::read_to_string(&log).unwrap();
        fs::write(&log, text.replacen("codex", "other", 1)).unwrap();
        let out = dir.path().join("export.jsonl");
        let error =
            export_to_file(&out, false, &log, &Filter::default(), Format::Jsonl, true)
                .unwrap_err();
        assert!(!error.to_string().is_empty());
        assert!(!out.exists());
        assert!(!dir.path().join("export.jsonl.automexia-tmp").exists());
    }

    #[test]
    fn the_export_summary_is_honest_about_verification_and_selection() {
        let mut summary = ExportSummary {
            scanned: 4,
            exported: 4,
            first_ts_ms: Some(1_000),
            last_ts_ms: Some(4_000),
            chain_end: Some("abc".into()),
            verified: true,
            complete: true,
        };
        assert!(describe_export(&summary, "a file").contains("can be verified again"));
        summary.complete = false;
        summary.exported = 2;
        assert!(describe_export(&summary, "a file").contains("selection"));
        summary.chain_end = None;
        summary.verified = false;
        assert!(describe_export(&summary, "a file").contains("NOT verified"));
    }

    #[test]
    fn bad_times_on_the_command_line_are_rejected_by_the_parser() {
        use clap::Parser;
        #[derive(Parser)]
        struct Wrapper {
            #[command(flatten)]
            args: ExportArgs,
        }
        let ok = Wrapper::try_parse_from([
            "x",
            "--since",
            "2026-12-01",
            "--until",
            "1800000000000",
        ])
        .unwrap();
        assert_eq!(ok.args.until, Some(1_800_000_000_000));
        assert!(ok.args.since.is_some());
        assert!(Wrapper::try_parse_from(["x", "--since", "yesterday"]).is_err());
        assert!(Wrapper::try_parse_from(["x", "--force"]).is_err());
    }

    // -- the runners, end to end ---------------------------------------------------

    fn git_installed() -> bool {
        std::process::Command::new("git")
            .arg("--version")
            .output()
            .is_ok_and(|output| output.status.success())
    }

    fn isolated_git(home: &Path) -> SystemGit {
        let config = home.join("gitconfig");
        fs::write(&config, "").unwrap();
        SystemGit::new()
            .with_env("GIT_CONFIG_GLOBAL", &config)
            .with_env("GIT_CONFIG_NOSYSTEM", "1")
            .with_env("GIT_AUTHOR_NAME", "Test")
            .with_env("GIT_AUTHOR_EMAIL", "test@example.invalid")
            .with_env("GIT_COMMITTER_NAME", "Test")
            .with_env("GIT_COMMITTER_EMAIL", "test@example.invalid")
    }

    fn repository(base: &Path, git: &SystemGit) -> PathBuf {
        let repo = base.join("shop");
        fs::create_dir_all(&repo).unwrap();
        for args in [
            &["init", "--quiet"][..],
            &["symbolic-ref", "HEAD", "refs/heads/main"][..],
        ] {
            assert!(git.run(&repo, args).unwrap().success);
        }
        fs::write(repo.join("readme.txt"), "hello\n").unwrap();
        for args in [
            &["add", "readme.txt"][..],
            &["commit", "--quiet", "-m", "first"][..],
        ] {
            assert!(git.run(&repo, args).unwrap().success);
        }
        fs::canonicalize(&repo).unwrap()
    }

    fn common(repo: &Path) -> WorktreeCommon {
        WorktreeCommon {
            repo: Some(repo.to_owned()),
            branch_prefix: DEFAULT_BRANCH_PREFIX.to_owned(),
        }
    }

    #[test]
    fn the_worktree_commands_run_end_to_end() {
        if !git_installed() {
            eprintln!("git is not installed; skipping");
            return;
        }
        let base = tempfile::tempdir().unwrap();
        let git = isolated_git(base.path());
        let repo = repository(base.path(), &git);
        let run =
            |action| run_worktree_with(&git, &WorktreeCommand { action }, base.path());
        run(WorktreeAction::Add {
            name: "fix-login".into(),
            common: common(&repo),
            base: Some("main".into()),
            path: None,
            reuse_branch: false,
            json: false,
        })
        .unwrap();
        run(WorktreeAction::Add {
            name: "second".into(),
            common: common(&repo),
            base: None,
            path: None,
            reuse_branch: false,
            json: true,
        })
        .unwrap();
        let first = base.path().join("shop.worktrees").join("fix-login");
        assert!(first.join("readme.txt").is_file());
        for (all, status, json) in [(false, true, false), (true, false, true)] {
            run(WorktreeAction::List {
                common: common(&repo),
                all,
                status,
                json,
            })
            .unwrap();
        }
        // A bad name is refused before Git is involved.
        assert!(run(WorktreeAction::Add {
            name: "bad name".into(),
            common: common(&repo),
            base: None,
            path: None,
            reuse_branch: false,
            json: false,
        })
        .is_err());
        run(WorktreeAction::Remove {
            name: "fix-login".into(),
            common: common(&repo),
            force: false,
            delete_branch: true,
        })
        .unwrap();
        assert!(!first.exists());
        assert!(run(WorktreeAction::Remove {
            name: "fix-login".into(),
            common: common(&repo),
            force: false,
            delete_branch: false,
        })
        .is_err());
    }

    #[test]
    fn the_worktree_commands_explain_a_missing_git() {
        let base = tempfile::tempdir().unwrap();
        let missing = SystemGit::new().with_program("automexia-no-such-git-program");
        let error = run_worktree_with(
            &missing,
            &WorktreeCommand {
                action: WorktreeAction::List {
                    common: common(base.path()),
                    all: false,
                    status: false,
                    json: false,
                },
            },
            base.path(),
        )
        .unwrap_err();
        assert!(error.to_string().contains("git was not found"));
    }

    #[test]
    fn the_policy_commands_run_end_to_end() {
        let dir = tempfile::tempdir().unwrap();
        let run = |action| run_policy(&PolicyCommand { action });
        run(PolicyAction::Keygen {
            out_dir: dir.path().join("keys"),
            name: "acme".into(),
            force: false,
        })
        .unwrap();
        assert!(dir.path().join("keys").join("acme.key").is_file());
        let policy = dir.path().join("rules.toml");
        fs::write(&policy, POLICY).unwrap();
        let out = dir.path().join("dist");
        run(PolicyAction::Sign {
            policy: policy.clone(),
            key: dir.path().join("keys").join("acme.key"),
            out_dir: out.clone(),
            user_allow_rules: UserAllowArg::Keep,
        })
        .unwrap();
        run(PolicyAction::Verify {
            managed_dir: Some(out.clone()),
        })
        .unwrap();
        // An empty folder is simply "no managed policy".
        run(PolicyAction::Verify {
            managed_dir: Some(dir.path().join("empty")),
        })
        .unwrap();
        // Editing the signed file makes verification fail.
        fs::write(out.join("policy.toml"), "version = 1\n").unwrap();
        let error = run(PolicyAction::Verify {
            managed_dir: Some(out),
        })
        .unwrap_err();
        assert!(error.to_string().contains("not trusted"));
        // A system-wide folder exists on every platform that has one.
        let _ = run(PolicyAction::Path);
    }

    #[test]
    fn the_export_command_runs_end_to_end() {
        let dir = tempfile::tempdir().unwrap();
        let log = sample_log(dir.path());
        let args = |out: Option<PathBuf>, format| ExportArgs {
            path: Some(log.clone()),
            out,
            force: false,
            format,
            since: Some(1_000),
            until: None,
            agent: Some("codex".into()),
            decision: None,
            event: None,
            pane: None,
            no_verify: false,
        };
        let out = dir.path().join("evidence.csv");
        run_export(&args(Some(out.clone()), ExportFormatArg::Csv)).unwrap();
        assert_eq!(fs::read_to_string(&out).unwrap().lines().count(), 3);
        // Writing to standard output works too, and a missing log is an empty export.
        run_export(&args(None, ExportFormatArg::Jsonl)).unwrap();
        let missing = ExportArgs {
            path: Some(dir.path().join("none.jsonl")),
            ..args(None, ExportFormatArg::Jsonl)
        };
        run_export(&missing).unwrap();
    }

    #[test]
    fn the_doctor_command_runs_without_a_configured_machine() {
        let dir = tempfile::tempdir().unwrap();
        for json in [false, true] {
            let result = run_doctor(&DoctorArgs {
                spool: Some(dir.path().join("spool")),
                rules: Some(dir.path().join("rules.toml")),
                audit_log: Some(dir.path().join("audit.jsonl")),
                managed_dir: Some(dir.path().join("managed")),
                agent: Vec::new(),
                json,
            });
            // Notes and warnings pass; only a broken piece (for example an
            // unreadable settings file in this user's home) may fail.
            if let Err(error) = result {
                assert!(error.to_string().contains("check(s) failed"), "{error}");
            }
        }
    }

    #[test]
    fn a_broken_audit_log_fails_the_doctor() {
        let dir = tempfile::tempdir().unwrap();
        let log = sample_log(dir.path());
        let text = fs::read_to_string(&log).unwrap();
        fs::write(&log, text.replacen("codex", "other", 1)).unwrap();
        let error = run_doctor(&DoctorArgs {
            spool: Some(dir.path().join("spool")),
            rules: Some(dir.path().join("rules.toml")),
            audit_log: Some(log),
            managed_dir: Some(dir.path().join("managed")),
            agent: vec![AgentArg::Codex],
            json: true,
        })
        .unwrap_err();
        assert!(error.to_string().contains("check(s) failed"));
    }
}
