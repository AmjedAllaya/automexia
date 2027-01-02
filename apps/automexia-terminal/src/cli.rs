// cli.rs was retired originally from https://github.com/alacritty/alacritty/blob/e35e5ad14fce8456afdd89f2b392b9924bb27471/alacritty/src/cli.rs
// which is licensed under Apache 2.0 license.

use clap::{
    Args, CommandFactory, FromArgMatches, Parser, Subcommand, ValueEnum, ValueHint,
};
use rio_backend::config::Shell;
use serde::{Deserialize, Serialize};
use std::io::{self, IsTerminal, Write};
use std::path::PathBuf;

mod branding;

/// Present Clap's own help at the destination width without rebuilding its command definitions.
pub fn write_display_help(error: &clap::Error) -> io::Result<()> {
    let help = branding::wrap_help(&error.to_string(), branding::help_width());
    let mut stdout = io::stdout().lock();
    match stdout.write_all(help.as_bytes()) {
        Err(error) if error.kind() == io::ErrorKind::BrokenPipe => Ok(()),
        result => result,
    }
}

/// The destination terminal's width in columns, bounded for readable output.
pub fn terminal_width() -> usize {
    branding::help_width()
}

/// Clap's own help text, wrapped for the destination terminal. Commands served
/// by extensions use it so their help reads like the rest of the application's.
pub fn present_help(help: &str) -> String {
    branding::wrap_help(help, branding::help_width())
}

pub fn write_about() -> io::Result<()> {
    branding::write_about(&mut io::stdout().lock(), io::stdout().is_terminal())
}

pub fn write_logo() -> io::Result<()> {
    branding::write_logo(&mut io::stdout().lock(), io::stdout().is_terminal())
}

#[derive(Parser, Default, Debug)]
#[clap(
    name = "automexia",
    bin_name = "automexia",
    author,
    about = "Automexia Terminal",
    version,
    after_help = "Examples:\n  automexia google --print-url rust\n  automexia open --preview ."
)]
pub struct Cli {
    /// Explicit maintenance commands that do not open a terminal window.
    #[clap(subcommand)]
    pub command: Option<CliCommand>,

    #[clap(flatten)]
    pub tool_session: crate::automexia::local_tools::ToolSession,

    /// List typed compatibility actions without starting the GUI.
    #[clap(long, conflicts_with = "list_keybinds")]
    pub list_actions: bool,

    /// List effective compatibility keybindings without starting the GUI.
    #[clap(long, conflicts_with = "list_actions")]
    pub list_keybinds: bool,

    /// Profile used by keybinding list/explain output.
    #[clap(long, value_enum)]
    pub profile: Option<KeybindingProfile>,

    /// Synthetic platform table used by keybinding list/explain output.
    #[clap(long, value_enum)]
    pub platform: Option<KeybindingPlatform>,

    /// Filter keybinding output by origin.
    #[clap(long, value_enum)]
    pub origin: Option<KeybindingOrigin>,

    /// Include action aliases and unavailable/deprecated schemas.
    #[clap(long)]
    pub aliases: bool,

    /// Include compiler collision/shadowing diagnostics.
    #[clap(long)]
    pub shadowing: bool,

    /// Include unavailable or deprecated actions in list output.
    #[clap(long)]
    pub unavailable: bool,

    /// Show only effective compiled bindings.
    #[clap(long)]
    pub effective: bool,

    /// Explain one trigger or stable action ID.
    #[clap(long)]
    pub explain: Option<String>,

    /// Emit stable JSON for compatibility list/explain output.
    #[clap(long)]
    pub json: bool,

    /// Options which can be passed via IPC.
    #[clap(flatten)]
    pub window_options: WindowOptions,
}

impl Cli {
    fn command_for_display(interactive: bool) -> clap::Command {
        let command = Self::command();
        // Commands served by extensions are parsed by the extension before this
        // parser runs. They are listed here only so root help shows them.
        #[cfg(not(target_arch = "wasm32"))]
        let command = command.subcommands(
            crate::automexia::extension_host::host()
                .commands()
                .map(|surface| clap::Command::new(surface.name).about(surface.about)),
        );
        if interactive {
            command.before_help(branding::compact_wordmark())
        } else {
            command
        }
    }

    /// Parse through Clap's command tree so only root help receives the interactive mark.
    pub fn try_parse() -> Result<Self, clap::Error> {
        let mut matches =
            Self::command_for_display(io::stdout().is_terminal()).try_get_matches()?;
        Self::from_arg_matches_mut(&mut matches)
            .map_err(|error| error.format(&mut Self::command()))
    }
}

#[derive(Subcommand, Debug)]
pub enum CliCommand {
    /// Show the Automexia artwork when space allows, with version information.
    About,
    /// Print the Automexia artwork, or a compact mark in a small terminal.
    Logo,
    /// Open a Google search in the default browser (also available as amx google).
    Google(GoogleCommand),
    /// Search the web, repositories or videos in the default browser.
    #[clap(after_help = crate::automexia::browser_search::provider_help())]
    Search(SearchCommand),
    /// Search a tool's official documentation in the browser using Google.
    #[clap(after_help = crate::automexia::browser_search::docs_help())]
    Docs(SearchCommand),
    /// Search the current project subtree using installed ripgrep (no downloads).
    Find(FindCommand),
    /// Show offline usage examples from installed tealdeer; never execute them.
    Explain(ExplainCommand),
    /// Go to a named place such as home, desktop or downloads (also available as amx cd).
    Cd(CdCommand),
    /// Open an existing directory in the desktop file manager, never execute a file.
    Open(OpenCommand),
    /// Open an existing file in the configured desktop editor (default: VS Code).
    Edit(EditCommand),
    /// Open the current repository or its issues using local Git metadata.
    Repo(RepoCommand),
    /// Inspect, install, or remove persistent shell integration.
    ShellIntegration(ShellIntegrationCommand),
    /// Inspect non-executing SSH integration plans; does not enable managed SSH.
    SshIntegration(crate::automexia::ssh_integration::Command),
    /// Open a saved server by name, or save one from an address or an ssh command (also available as amx connect).
    Connect(ConnectCommand),
    /// Connect using system OpenSSH, with optional session-only remote integration.
    #[command(name = "+ssh", visible_alias = "ssh")]
    Ssh(crate::automexia::ssh_wrapper::Command),
    /// List or forget the destinations whose remote terminal definition `+ssh --terminfo` checked.
    #[command(name = "+ssh-cache")]
    SshCache(crate::automexia::ssh_cache::Command),
    /// Search and manage typed Quick Actions without opening a window.
    Actions(ActionsCommand),
    /// Preview, publish, reload, diagnose, or roll back opt-in aliases.
    Aliases(AliasesCommand),
    /// Inspect and explicitly enable reviewed DevOps Quick Action packs.
    Packs(PacksCommand),
    /// Preview or explicitly apply a bounded compatibility migration.
    Migrate(MigrationCommand),
    /// Inspect and manage declarative multi-environment workspaces.
    Workspaces(WorkspacesCommand),
    /// Check a configuration file without opening a window or changing anything.
    Config(ConfigCommand),
    /// See whether a newer Automexia release is published.
    Update(UpdateCommand),
    /// Make Automexia your computer's default terminal, or undo that.
    DefaultTerminal(DefaultTerminalCommand),
}

#[derive(Args)]
#[command(
    args_conflicts_with_subcommands = true,
    after_help = "Examples:\n  automexia connect web-01                          # open a saved server\n  automexia connect web                             # the start of a name is enough\n  automexia connect                                 # choose from a list\n  automexia connect deploy@web.example.com:2222     # open without saving\n  automexia connect web-01 uptime                   # run one command there\n  automexia connect web-01,web-02 uptime            # or on several servers at once\n  automexia connect tag:web df -h                   # or on every server with a tag\n  automexia connect add web-01 deploy@web.example.com\n  automexia connect add ssh -p 2222 deploy@web.example.com\n\nThe hosts in your ~/.ssh/config are in the list too, and open with everything set for them. Any other name is given to ssh as typed. Saved servers are the ones in the Connection Hub."
)]
pub struct ConnectCommand {
    #[clap(subcommand)]
    pub action: Option<ConnectAction>,
    /// Saved server, host from your OpenSSH configuration, or user@host:port. For several, separate them with commas; tag:NAME or @NAME stands for every server with that tag.
    pub server: Option<String>,
    #[clap(flatten)]
    pub how: ConnectHow,
}

/// What to do on the server. Names, addresses and commands are private, so the
/// debug form of these types leaves them out.
#[derive(Args, Default)]
pub struct ConnectHow {
    /// Print the ssh command instead of running it.
    #[clap(long, conflicts_with_all = ["command", "tty"])]
    pub print: bool,
    /// Give the command a terminal, which full-screen programs need.
    #[clap(long, short = 't')]
    pub tty: bool,
    /// Do not ask before using a server marked production.
    #[clap(long, short = 'y')]
    pub yes: bool,
    /// How many servers to run the command on at once [default: 16].
    #[clap(long, value_name = "COUNT", value_parser = clap::value_parser!(u8).range(1..=64))]
    pub parallel: Option<u8>,
    /// Show each server's output as a whole at the end, and equal outputs once.
    #[clap(long)]
    pub group: bool,
    /// Start no further server once the command failed on one.
    #[clap(long)]
    pub stop_on_failure: bool,
    /// Command to run on the server instead of opening a shell, as ssh takes it.
    #[clap(trailing_var_arg = true)]
    pub command: Vec<std::ffi::OsString>,
}

impl std::fmt::Debug for ConnectHow {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ConnectHow")
            .field("print", &self.print)
            .field("tty", &self.tty)
            .field("command_words", &self.command.len())
            .finish()
    }
}

impl std::fmt::Debug for ConnectCommand {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ConnectCommand")
            .field("action", &self.action.as_ref().map(ConnectAction::name))
            .field("server", &self.server.is_some())
            .field("how", &self.how)
            .finish()
    }
}

#[derive(Args)]
pub struct ConnectOpen {
    /// Saved server, host from your OpenSSH configuration, or user@host:port.
    pub server: String,
    #[clap(flatten)]
    pub how: ConnectHow,
}

#[derive(Subcommand)]
pub enum ConnectAction {
    /// Open a server whose name is also a word of this command.
    Open(ConnectOpen),
    /// Save a server from an address or from a whole ssh command.
    #[command(
        override_usage = "automexia connect add [OPTIONS] [NAME] <ADDRESS>\n       automexia connect add [OPTIONS] [NAME] ssh <SSH OPTIONS AND HOST>",
        after_help = "Examples:\n  automexia connect add web-01 deploy@web.example.com:2222\n  automexia connect add ssh -p 2222 deploy@web.example.com\n  automexia connect add db ssh -L 8080:db.internal:5432 ops@db.example.com\n  automexia connect add app -J bastion deploy@app.example.com\n  automexia connect add shop ssh -i key.pem ec2-user@shop.example.com\n  automexia connect add --tag production shop admin@shop.example.com\n\nWithout a name, the first part of the host name is used. Ports, users, jump hosts, a key file and port forwards are kept. A jump host can be the full name of a saved server. Only the path of a key file is saved, never the key. Passwords are never asked for or stored. Options a saved server does not hold are named, not silently dropped; a line with a proxy command is refused."
    )]
    Add {
        /// Change the address of a server that is already saved.
        #[clap(long, conflicts_with = "tags")]
        replace: bool,
        /// Tag for grouping and filtering; repeat for more. The tag production makes opening ask first.
        #[clap(long = "tag", value_name = "TAG")]
        tags: Vec<String>,
        /// Open the server after saving it.
        #[clap(long)]
        open: bool,
        /// Optional name, then an address or an ssh command.
        #[clap(required = true, trailing_var_arg = true, allow_hyphen_values = true)]
        server: Vec<String>,
    },
    /// Save the servers of a cloud, or of a list, in one step. It shows them and asks first.
    #[command(
        after_help = "Examples:\n  automexia connect import aws --user ec2-user --key ~/.ssh/prod.pem\n  automexia connect import aws -- --profile prod --region eu-west-1\n  automexia connect import gcloud --tag staging -- --project shop\n  automexia connect import azure --private --jump bastion\n  hcloud server list -o noheader -o columns=name,ipv4 | automexia connect import - --tag hetzner --yes\n\nA cloud is asked with its own command (aws, gcloud or az), so you sign in there and Automexia never sees a credential. Each server gets the tag aws, gcloud or azure, and the tag production when the cloud says so. Import again to pick up new servers and changed addresses: names, tags and everything else you changed stay. A list has a server on each line: a name and an address, or a whole ssh command."
    )]
    Import(ConnectImport),
    /// List the servers, the last used first.
    List {
        /// Print stable JSON.
        #[clap(long)]
        json: bool,
        /// Print only the names, one per line, for scripts and fuzzy finders.
        #[clap(long, conflicts_with = "json")]
        names: bool,
        /// Only the servers with this tag; repeat to keep only those that have every one.
        #[clap(long = "tag", value_name = "TAG")]
        tags: Vec<String>,
        /// Leave out the hosts of your SSH settings.
        #[clap(long)]
        saved: bool,
        /// What the last of these words, typed after connect, can become. For the Tab
        /// key in the shells, which put an equals sign in front of each word.
        #[clap(long, hide = true, num_args = 1.., value_name = "=WORD")]
        complete: Option<Vec<String>>,
    },
    /// Remove a saved server. Nothing on the server changes.
    Remove {
        /// Full name of the saved server.
        server: String,
        /// Do not ask first.
        #[clap(long, short = 'y')]
        yes: bool,
    },
}

/// Where `connect import` takes servers from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum)]
pub enum ImportSource {
    /// Amazon EC2, asked with aws.
    Aws,
    /// Google Compute Engine, asked with gcloud.
    #[value(alias = "gcp")]
    Gcloud,
    /// Azure virtual machines, asked with az.
    #[value(alias = "az")]
    Azure,
    /// A list on the standard input.
    #[value(name = "-")]
    List,
}

/// Addresses, paths and the words for a cloud command are private, so the debug
/// form leaves them out.
#[derive(Args)]
pub struct ConnectImport {
    /// Where the servers are.
    #[clap(value_enum)]
    pub source: ImportSource,
    /// User to sign in as.
    #[clap(long, short = 'l')]
    pub user: Option<String>,
    /// Key file to sign in with. Only its path is saved.
    #[clap(long, short = 'i', value_name = "PATH")]
    pub key: Option<String>,
    /// Jump host in front of them: a saved server, an address or an OpenSSH alias.
    #[clap(long, short = 'J', value_name = "HOST")]
    pub jump: Option<String>,
    /// Use private addresses, such as behind a jump host or a VPN.
    #[clap(long)]
    pub private: bool,
    /// Tag for the new servers; repeat for more.
    #[clap(long = "tag", value_name = "TAG")]
    pub tags: Vec<String>,
    /// Save them without asking.
    #[clap(long, short = 'y')]
    pub yes: bool,
    /// After --, options for the cloud's own command, such as a profile, a region or a filter.
    #[clap(last = true, value_name = "CLOUD OPTIONS")]
    pub cloud_options: Vec<std::ffi::OsString>,
}

impl std::fmt::Debug for ConnectImport {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ConnectImport")
            .field("source", &self.source)
            .field("private", &self.private)
            .field("yes", &self.yes)
            .field("cloud_options", &self.cloud_options.len())
            .finish_non_exhaustive()
    }
}

impl ConnectAction {
    fn name(&self) -> &'static str {
        match self {
            Self::Open(_) => "open",
            Self::Add { .. } => "add",
            Self::Import(_) => "import",
            Self::List { .. } => "list",
            Self::Remove { .. } => "remove",
        }
    }
}

#[derive(Args, Debug)]
pub struct DefaultTerminalCommand {
    #[clap(subcommand)]
    pub action: DefaultTerminalAction,
}

#[derive(Subcommand, Clone, Copy, Debug, PartialEq, Eq)]
pub enum DefaultTerminalAction {
    /// Make Automexia the default terminal.
    Enable,
    /// Put the earlier default terminal back.
    Disable,
    /// Say whether Automexia is the default terminal.
    Status,
}

#[derive(Args, Debug)]
pub struct UpdateCommand {
    #[clap(subcommand)]
    pub action: UpdateAction,
}

#[derive(Subcommand, Debug)]
pub enum UpdateAction {
    /// Ask GitHub for a newer release and verify its signature. Installs nothing.
    Check,
    /// Download the newest release, verify it and install it over this one.
    Install,
    /// Go back to the version the last install replaced.
    Rollback,
}

#[derive(Args, Debug)]
pub struct ConfigCommand {
    #[clap(subcommand)]
    pub action: ConfigAction,
}

#[derive(Subcommand)]
pub enum ConfigAction {
    /// Report whether a configuration file loads and which settings are ignored.
    Check {
        /// File to check instead of the one Automexia loads.
        #[clap(value_hint = ValueHint::FilePath)]
        file: Option<PathBuf>,
        /// Also fail when the file holds settings that nothing reads.
        #[clap(long)]
        strict: bool,
    },
}

impl std::fmt::Debug for ConfigAction {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let Self::Check { strict, .. } = self;
        f.debug_struct("Check")
            .field("strict", strict)
            .finish_non_exhaustive()
    }
}

#[derive(Args)]
pub struct FindCommand {
    #[clap(value_enum)]
    pub kind: FindKind,
    /// Literal file/path fragment or literal text; quote spaces and shell symbols.
    pub query: String,
    /// Show exact arguments without searching or launching a tool.
    #[clap(long)]
    pub preview: bool,
}

#[derive(Args)]
pub struct CdCommand {
    /// Place such as home, desktop, documents, downloads, pictures, music or videos,
    /// or one you named in amx.toml, optionally followed by a subfolder
    /// (desktop/projects). A unique prefix works. Lists the places when omitted.
    #[clap(value_hint = ValueHint::Other)]
    pub place: Option<String>,
    /// Print the folder instead of changing to it; integrated shells use this.
    #[clap(long)]
    pub print: bool,
}

#[derive(Args)]
pub struct OpenCommand {
    /// Directory to open; defaults to the current directory. Quote spaces.
    #[clap(default_value = ".", value_hint = ValueHint::DirPath)]
    pub directory: String,
    /// Resolve and show the destination without launching the file manager.
    #[clap(long)]
    pub preview: bool,
}

#[derive(Args)]
pub struct EditCommand {
    /// Existing file to edit. Use -- before a filename starting with a minus.
    #[clap(value_hint = ValueHint::FilePath)]
    pub file: String,
    /// One-based line; the editor clamps positions beyond the end of a file.
    #[clap(long, default_value_t = 1, value_parser = clap::value_parser!(u32).range(1..=2147483647))]
    pub line: u32,
    /// One-based editor column (not a terminal display-cell offset).
    #[clap(long, default_value_t = 1, value_parser = clap::value_parser!(u32).range(1..=2147483647))]
    pub column: u32,
    /// Select a supported editor for this invocation, unless editing is disabled.
    #[clap(long, value_enum)]
    pub editor: Option<crate::automexia::editor::Editor>,
    /// Print the exact destination without launching the editor or writing settings.
    #[clap(long)]
    pub preview: bool,
}

#[derive(Args)]
pub struct RepoCommand {
    #[clap(value_enum, default_value = "root")]
    pub page: RepoPage,
    /// Read this configured fetch remote; no fallback to another remote.
    #[clap(long, default_value = "origin")]
    pub remote: String,
    /// Resolve and print the destination without browser, network or authentication.
    #[clap(long)]
    pub preview: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum RepoPage {
    Root,
    Issues,
}

impl std::fmt::Debug for RepoCommand {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RepoCommand")
            .field("page", &self.page)
            .field("preview", &self.preview)
            .finish_non_exhaustive()
    }
}

impl std::fmt::Debug for EditCommand {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EditCommand")
            .field("editor", &self.editor)
            .field("preview", &self.preview)
            .finish_non_exhaustive()
    }
}

impl std::fmt::Debug for CdCommand {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CdCommand")
            .field("print", &self.print)
            .finish_non_exhaustive()
    }
}

impl std::fmt::Debug for OpenCommand {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OpenCommand")
            .field("preview", &self.preview)
            .finish_non_exhaustive()
    }
}

#[derive(Clone, Copy, Debug, ValueEnum)]
pub enum FindKind {
    File,
    Text,
}

impl std::fmt::Debug for FindCommand {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FindCommand")
            .field("kind", &self.kind)
            .field("preview", &self.preview)
            .finish_non_exhaustive()
    }
}

#[derive(Args)]
pub struct ExplainCommand {
    /// Command name and optional subcommands, such as tar or git log.
    #[clap(required = true, num_args = 1..)]
    pub command: Vec<String>,
    /// Show exact arguments without consulting the offline cache or client.
    #[clap(long)]
    pub preview: bool,
}

impl std::fmt::Debug for ExplainCommand {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ExplainCommand")
            .field("preview", &self.preview)
            .finish_non_exhaustive()
    }
}

#[derive(Args)]
pub struct SearchCommand {
    /// Named search source or documentation tool; see the list below.
    pub source: String,
    #[clap(flatten)]
    pub search: GoogleCommand,
}

impl std::fmt::Debug for SearchCommand {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SearchCommand")
            .field("search", &self.search)
            .finish_non_exhaustive()
    }
}

#[derive(Args)]
pub struct GoogleCommand {
    /// Print the encoded URL without opening a browser. Put this before the query.
    #[clap(long)]
    pub print_url: bool,
    /// Search terms; quote shell metacharacters. Use -- before a leading minus.
    #[clap(trailing_var_arg = true, allow_hyphen_values = true)]
    pub query: Vec<String>,
}

impl std::fmt::Debug for GoogleCommand {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GoogleCommand")
            .field("print_url", &self.print_url)
            .field("query_arguments", &self.query.len())
            .finish_non_exhaustive()
    }
}

#[derive(Args, Debug)]
pub struct WorkspacesCommand {
    #[clap(subcommand)]
    pub action: WorkspacesAction,
}

#[derive(Subcommand, Debug)]
pub enum WorkspacesAction {
    /// List saved workspace metadata without starting a terminal session.
    List {
        #[clap(long)]
        json: bool,
    },
    /// Show one declarative workspace, including topology and public bindings.
    Show {
        id: String,
        #[clap(long)]
        json: bool,
    },
    /// Preview or save one strict workspace JSON document.
    Put {
        #[clap(value_hint = ValueHint::FilePath)]
        input: PathBuf,
        /// Apply the reviewed edit. Without this flag no state changes.
        #[clap(long, requires_all = ["expected_revision", "expected_entity_revision"])]
        apply: bool,
        /// Current Connection Library revision required for compare-and-swap.
        #[clap(long, requires = "apply")]
        expected_revision: Option<u64>,
        /// Current workspace revision, or 0 when creating a new workspace.
        #[clap(long, requires = "apply")]
        expected_entity_revision: Option<u64>,
        #[clap(long)]
        json: bool,
    },
    /// Preview or remove one workspace by exact ID and entity revision.
    Remove {
        id: String,
        #[clap(long)]
        entity_revision: u64,
        #[clap(long, requires = "expected_revision")]
        apply: bool,
        #[clap(long, requires = "apply")]
        expected_revision: Option<u64>,
        #[clap(long)]
        json: bool,
    },
    /// Review a fresh restore plan; no session, PTY, or process is started.
    Restore {
        id: String,
        #[clap(long)]
        generation: u64,
        #[clap(long)]
        json: bool,
    },
    /// Review the selected profile's ordered recipe plan.
    RecipePlan {
        #[clap(long)]
        profile: String,
        #[clap(long)]
        generation: u64,
        /// Omit all recipe-origin hooks and retain only planner-owned steps.
        #[clap(long)]
        no_hooks: bool,
        /// Optional strict public planner context JSON document.
        #[clap(long, value_hint = ValueHint::FilePath)]
        context: Option<PathBuf>,
        #[clap(long)]
        json: bool,
    },
    /// Review one exact command for all connections saved in a workspace.
    Broadcast {
        id: String,
        /// UTF-8 file containing the exact single-line command to review.
        #[clap(long, value_hint = ValueHint::FilePath)]
        command_file: PathBuf,
        /// Bounded review-arm duration; execution remains unavailable.
        #[clap(long, default_value_t = 10_000)]
        arm_duration_ms: u64,
        #[clap(long)]
        json: bool,
    },
    /// Preview or persist an in-memory schema migration with compare-and-swap.
    Migrate {
        #[clap(long, requires = "expected_revision")]
        apply: bool,
        #[clap(long, requires = "apply")]
        expected_revision: Option<u64>,
        #[clap(long)]
        json: bool,
    },
    /// Preview recovery state or restore the private previous generation.
    Recover {
        /// Exact previous revision selected for recovery.
        previous_revision: u64,
        #[clap(long)]
        apply: bool,
        #[clap(long)]
        json: bool,
    },
    /// Report library health and the exact remaining activation gates.
    Doctor {
        #[clap(long)]
        json: bool,
    },
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, ValueEnum)]
#[clap(rename_all = "kebab-case")]
pub enum KeybindingProfile {
    #[default]
    Automexia,
    Ghostty,
    #[value(name = "ghostty-1.3", alias = "ghostty13")]
    Ghostty13,
}

impl From<KeybindingProfile> for automexia_keybindings::ProfileId {
    fn from(value: KeybindingProfile) -> Self {
        match value {
            KeybindingProfile::Automexia => Self::Automexia,
            KeybindingProfile::Ghostty => Self::Ghostty,
            KeybindingProfile::Ghostty13 => Self::Ghostty13,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, ValueEnum)]
#[clap(rename_all = "kebab-case")]
pub enum KeybindingPlatform {
    LinuxBsd,
    Macos,
    Windows,
}

impl From<KeybindingPlatform> for automexia_keybindings::PlatformFamily {
    fn from(value: KeybindingPlatform) -> Self {
        match value {
            KeybindingPlatform::LinuxBsd => Self::LinuxBsd,
            KeybindingPlatform::Macos => Self::Macos,
            KeybindingPlatform::Windows => Self::Windows,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, ValueEnum)]
#[clap(rename_all = "kebab-case")]
pub enum KeybindingOrigin {
    BuiltIn,
    Profile,
    WindowsAdaptation,
    Imported,
    LegacyUser,
    User,
}

impl From<KeybindingOrigin> for automexia_keybindings::BindingOrigin {
    fn from(value: KeybindingOrigin) -> Self {
        match value {
            KeybindingOrigin::BuiltIn => Self::BuiltIn,
            KeybindingOrigin::Profile => Self::Profile,
            KeybindingOrigin::WindowsAdaptation => Self::WindowsAdaptation,
            KeybindingOrigin::Imported => Self::Imported,
            KeybindingOrigin::LegacyUser => Self::LegacyUser,
            KeybindingOrigin::User => Self::User,
        }
    }
}

#[derive(Args, Debug)]
pub struct MigrationCommand {
    #[clap(subcommand)]
    pub source: MigrationSource,
}

#[derive(Subcommand, Debug)]
pub enum MigrationSource {
    /// Import only Ghostty keybindings; every other option is ignored.
    Ghostty {
        /// Exact root Ghostty configuration. Auto-detected when omitted.
        #[clap(long, value_hint = ValueHint::FilePath)]
        input: Option<PathBuf>,
        /// Automexia configuration to update. Defaults to the active path.
        #[clap(long, value_hint = ValueHint::FilePath)]
        output: Option<PathBuf>,
        /// Preview only. This is the default and never writes.
        #[clap(long, conflicts_with = "apply")]
        dry_run: bool,
        /// Apply the reviewed migration atomically.
        #[clap(long, requires = "confirm", conflicts_with = "dry_run")]
        apply: bool,
        /// Confirm that the dry-run report was reviewed.
        #[clap(long, requires = "apply")]
        confirm: bool,
        /// Emit the report as stable JSON.
        #[clap(long)]
        json: bool,
    },
}

#[derive(Args, Debug)]
pub struct PacksCommand {
    #[clap(subcommand)]
    pub action: PacksAction,
}

#[derive(Subcommand, Debug)]
pub enum PacksAction {
    /// List immutable built-in packs without probing provider tools.
    List {
        #[clap(long)]
        json: bool,
    },
    /// Show one immutable pack manifest and its reviewed actions.
    Show {
        id: String,
        #[clap(long)]
        json: bool,
    },
    /// Evaluate a caller-supplied provider observation without starting it.
    Doctor {
        /// Pack ID. Omit to validate the static registry only.
        id: Option<String>,
        /// Bounded output previously obtained from the provider's version command.
        #[clap(long, conflicts_with = "missing")]
        tool_version: Option<String>,
        /// Report that the caller could not find the provider executable.
        #[clap(long)]
        missing: bool,
        /// Native completion shells observed by the caller.
        #[clap(long, value_enum, requires = "tool_version")]
        completion_shell: Vec<AliasShell>,
        #[clap(long)]
        json: bool,
    },
    /// Preview or create one reviewed action. Aliases remain disabled.
    Enable {
        pack: String,
        action: String,
        /// Persist the selected action. Without this flag no state changes.
        #[clap(long, requires = "expected_revision")]
        apply: bool,
        /// Required compare-and-swap revision when applying.
        #[clap(long, requires = "apply")]
        expected_revision: Option<u64>,
        #[clap(long)]
        json: bool,
    },
}

#[derive(Args, Debug)]
pub struct ActionsCommand {
    #[clap(subcommand)]
    pub action: ActionsAction,
}

#[derive(Subcommand, Debug)]
pub enum ActionsAction {
    /// List action metadata. Command templates are intentionally omitted.
    List {
        /// Emit stable JSON for scripts and documentation tooling.
        #[clap(long)]
        json: bool,
    },
    /// Show one action, including its reviewed command template.
    Show {
        /// Stable Quick Action identifier.
        id: String,
        /// Emit stable JSON instead of TOML.
        #[clap(long)]
        json: bool,
    },
    /// Validate one action document, then create or update it explicitly.
    Put {
        /// TOML document containing exactly one Quick Action.
        #[clap(value_hint = ValueHint::FilePath)]
        input: PathBuf,
        /// Apply the reviewed change. Without this flag no state changes.
        #[clap(long, requires = "expected_revision")]
        apply: bool,
        /// Required compare-and-swap revision when applying.
        #[clap(long, requires = "apply")]
        expected_revision: Option<u64>,
        /// Replace an existing action with the same stable ID.
        #[clap(long, requires = "apply")]
        replace: bool,
    },
    /// Preview or apply a bounded portable action transfer.
    Import {
        #[clap(value_hint = ValueHint::FilePath)]
        input: PathBuf,
        /// Apply the reviewed import. Without this flag no state changes.
        #[clap(long, requires = "expected_revision")]
        apply: bool,
        /// Required compare-and-swap revision when applying.
        #[clap(long, requires = "apply")]
        expected_revision: Option<u64>,
        /// Replace reviewed conflicting IDs instead of rejecting the import.
        #[clap(long, requires = "apply")]
        replace_conflicts: bool,
        /// Permit explicitly reviewed machine-specific working directories.
        #[clap(long)]
        allow_machine_paths: bool,
        /// Emit stable JSON.
        #[clap(long)]
        json: bool,
    },
    /// Preview or import explicitly selected, simple native aliases.
    ImportAliases {
        #[clap(long, value_enum)]
        source: NativeAliasKind,
        #[clap(long, value_hint = ValueHint::FilePath)]
        input: PathBuf,
        /// Native alias name to import. Repeat to select multiple aliases.
        #[clap(long, required = true)]
        name: Vec<String>,
        /// Optional `native-name=stable-action-id` mapping.
        #[clap(long)]
        action_id: Vec<String>,
        #[clap(long, requires = "expected_revision")]
        apply: bool,
        #[clap(long, requires = "apply")]
        expected_revision: Option<u64>,
        #[clap(long, requires = "apply")]
        replace_conflicts: bool,
        #[clap(long)]
        json: bool,
    },
    /// Export a portable, checksummed transfer document.
    Export {
        #[clap(value_hint = ValueHint::FilePath)]
        output: PathBuf,
        /// Replace an existing regular destination file.
        #[clap(long)]
        overwrite: bool,
        /// Include explicitly reviewed machine-specific working directories.
        #[clap(long)]
        include_machine_paths: bool,
        /// Emit stable JSON summary.
        #[clap(long)]
        json: bool,
    },
    /// Preview or remove one action by stable ID.
    Remove {
        id: String,
        /// Apply the reviewed removal. Without this flag no state changes.
        #[clap(long, requires = "expected_revision")]
        apply: bool,
        /// Required compare-and-swap revision when applying.
        #[clap(long, requires = "apply")]
        expected_revision: Option<u64>,
    },
    /// Preview or restore the private previous generation.
    Recover {
        /// Revision of the previous generation selected for recovery.
        previous_revision: u64,
        /// Apply recovery. Without this flag no state changes.
        #[clap(long)]
        apply: bool,
    },
    /// Preview or save one explicit workspace task bridge without discovery.
    TaskPut {
        #[clap(long, value_hint = ValueHint::DirPath)]
        workspace: PathBuf,
        #[clap(long, value_enum)]
        runner: TaskRunnerKind,
        #[clap(long)]
        task: String,
        #[clap(long)]
        id: String,
        #[clap(long)]
        display_name: String,
        #[clap(long, default_value = "Explicit workspace task bridge")]
        description: String,
        #[clap(long, value_enum, required = true)]
        shell: Vec<AliasShell>,
        #[clap(long, value_enum, default_value = "mutating")]
        risk: TaskRisk,
        #[clap(long, requires = "expected_revision")]
        apply: bool,
        #[clap(long, requires = "apply")]
        expected_revision: Option<u64>,
        #[clap(long, requires = "apply")]
        replace: bool,
        #[clap(long)]
        json: bool,
    },
    /// Preview or remove one workspace task bridge by stable ID.
    TaskRemove {
        #[clap(long, value_hint = ValueHint::DirPath)]
        workspace: PathBuf,
        #[clap(long)]
        id: String,
        #[clap(long, requires = "expected_revision")]
        apply: bool,
        #[clap(long, requires = "apply")]
        expected_revision: Option<u64>,
        #[clap(long)]
        json: bool,
    },
    /// Preview or trust the exact current workspace action source.
    WorkspaceTrust {
        #[clap(long, value_hint = ValueHint::DirPath)]
        workspace: PathBuf,
        #[clap(long, requires = "expected_trust_revision")]
        apply: bool,
        #[clap(long, requires = "apply")]
        expected_trust_revision: Option<u64>,
        #[clap(long)]
        json: bool,
    },
    /// Preview or revoke workspace action trust immediately.
    WorkspaceRevoke {
        #[clap(long, value_hint = ValueHint::DirPath)]
        workspace: PathBuf,
        #[clap(long, requires = "expected_trust_revision")]
        apply: bool,
        #[clap(long, requires = "apply")]
        expected_trust_revision: Option<u64>,
        #[clap(long)]
        json: bool,
    },
    /// Report workspace source and exact trust status without mutation.
    WorkspaceDoctor {
        #[clap(long, value_hint = ValueHint::DirPath)]
        workspace: PathBuf,
        #[clap(long)]
        json: bool,
    },
    /// Report store health, revision, action count, and redacted status.
    Doctor {
        /// Emit stable JSON.
        #[clap(long)]
        json: bool,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, ValueEnum)]
#[clap(rename_all = "kebab-case")]
pub enum NativeAliasKind {
    Powershell,
    Bash,
    Zsh,
    Fish,
    Cmd,
    Git,
}

impl From<NativeAliasKind>
    for automexia_command_productivity::actions::NativeAliasSource
{
    fn from(value: NativeAliasKind) -> Self {
        match value {
            NativeAliasKind::Powershell => Self::Powershell,
            NativeAliasKind::Bash => Self::Bash,
            NativeAliasKind::Zsh => Self::Zsh,
            NativeAliasKind::Fish => Self::Fish,
            NativeAliasKind::Cmd => Self::Cmd,
            NativeAliasKind::Git => Self::Git,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, ValueEnum)]
#[clap(rename_all = "kebab-case")]
pub enum TaskRunnerKind {
    Just,
    Task,
    Mise,
}

impl From<TaskRunnerKind> for automexia_command_productivity::actions::TaskRunner {
    fn from(value: TaskRunnerKind) -> Self {
        match value {
            TaskRunnerKind::Just => Self::Just,
            TaskRunnerKind::Task => Self::Task,
            TaskRunnerKind::Mise => Self::Mise,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, ValueEnum)]
#[clap(rename_all = "kebab-case")]
pub enum TaskRisk {
    Mutating,
    Destructive,
    Privileged,
}

impl From<TaskRisk> for automexia_command_productivity::actions::RiskClass {
    fn from(value: TaskRisk) -> Self {
        match value {
            TaskRisk::Mutating => Self::Mutating,
            TaskRisk::Destructive => Self::Destructive,
            TaskRisk::Privileged => Self::Privileged,
        }
    }
}

#[derive(Args, Debug)]
pub struct AliasesCommand {
    #[clap(subcommand)]
    pub action: AliasesAction,
}

#[derive(Subcommand, Debug)]
pub enum AliasesAction {
    /// List saved alias projections and their activation state.
    List {
        #[clap(long, value_enum)]
        shell: Option<AliasShell>,
        #[clap(long)]
        json: bool,
    },
    /// Compile all shells without writing generated or canonical state.
    Preview {
        /// Limit detailed output to one shell.
        #[clap(long, value_enum)]
        shell: Option<AliasShell>,
        /// Include the exact generated shell source in reviewed output.
        #[clap(long)]
        show_source: bool,
        #[clap(long)]
        json: bool,
    },
    /// Verify compiler invariants and installed native shell parsers.
    Test {
        /// Limit validation to one shell.
        #[clap(long, value_enum)]
        shell: Option<AliasShell>,
        #[clap(long)]
        json: bool,
    },
    /// Add or enable one reviewed alias projection, then publish all shells.
    Enable {
        id: String,
        #[clap(long)]
        name: String,
        #[clap(long, value_enum, required = true)]
        shell: Vec<AliasShell>,
        #[clap(long, value_enum, default_value = "forward-all")]
        argument_policy: AliasArgumentPolicy,
        #[clap(long, value_enum, default_value = "best-effort")]
        completion: AliasCompletion,
        #[clap(long)]
        mutating_acknowledged: bool,
        /// Consent to overriding only the observed owner with this exact digest.
        #[clap(long)]
        override_owner_fingerprint: Option<String>,
        /// Apply the reviewed source and generation transaction.
        #[clap(long, requires_all = ["expected_revision", "expected_generation"])]
        apply: bool,
        #[clap(long, requires = "apply")]
        expected_revision: Option<u64>,
        /// Current generation digest, `empty`, or `disabled`.
        #[clap(long, requires = "apply")]
        expected_generation: Option<String>,
        #[clap(long)]
        json: bool,
    },
    /// Disable one projection (or one shell) and republish all shells.
    Disable {
        id: String,
        #[clap(long, value_enum)]
        shell: Option<AliasShell>,
        #[clap(long, requires_all = ["expected_revision", "expected_generation"])]
        apply: bool,
        #[clap(long, requires = "apply")]
        expected_revision: Option<u64>,
        #[clap(long, requires = "apply")]
        expected_generation: Option<String>,
        #[clap(long)]
        json: bool,
    },
    /// Rename one alias and republish all shells.
    Rename {
        id: String,
        name: String,
        #[clap(long, requires_all = ["expected_revision", "expected_generation"])]
        apply: bool,
        #[clap(long, requires = "apply")]
        expected_revision: Option<u64>,
        #[clap(long, requires = "apply")]
        expected_generation: Option<String>,
        #[clap(long)]
        json: bool,
    },
    /// Recompile the saved source and atomically publish one generation.
    Regenerate {
        #[clap(long, requires = "expected_generation")]
        apply: bool,
        #[clap(long, requires = "apply")]
        expected_generation: Option<String>,
        #[clap(long)]
        json: bool,
    },
    /// Disable all generated aliases without deleting saved actions.
    DisableAll {
        #[clap(long, requires = "expected_generation")]
        apply: bool,
        #[clap(long, requires = "apply")]
        expected_generation: Option<String>,
    },
    /// Swap the current and one retained previous generation.
    Rollback {
        current_generation: String,
        #[clap(long)]
        apply: bool,
        #[clap(long)]
        json: bool,
    },
    /// Report source, generation, integrity, and reload health without repairs.
    Doctor {
        #[clap(long)]
        json: bool,
    },
    /// Explain the explicit shell-native reload command for the current shell.
    Reload {
        #[clap(long, value_enum)]
        shell: AliasShell,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, ValueEnum)]
#[clap(rename_all = "kebab-case")]
pub enum AliasShell {
    Powershell,
    Bash,
    Zsh,
    Fish,
    Cmd,
}

impl From<AliasShell> for automexia_command_productivity::actions::ShellKind {
    fn from(value: AliasShell) -> Self {
        match value {
            AliasShell::Powershell => Self::Powershell,
            AliasShell::Bash => Self::Bash,
            AliasShell::Zsh => Self::Zsh,
            AliasShell::Fish => Self::Fish,
            AliasShell::Cmd => Self::Cmd,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, ValueEnum)]
#[clap(rename_all = "kebab-case")]
pub enum AliasArgumentPolicy {
    None,
    ForwardAll,
    TypedBindings,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, ValueEnum)]
#[clap(rename_all = "kebab-case")]
pub enum AliasCompletion {
    Required,
    BestEffort,
    Disabled,
}

#[derive(Args, Debug)]
pub struct ShellIntegrationCommand {
    #[clap(subcommand)]
    pub action: ShellIntegrationAction,
}

#[derive(Subcommand, Debug)]
pub enum ShellIntegrationAction {
    /// Report session resources and persistent-install state without changes.
    Doctor {
        /// Check WSL prerequisites in the selected distro or the default distro.
        #[clap(long, value_name = "DISTRO", num_args = 0..=1, default_missing_value = "")]
        wsl: Option<String>,
        /// Show the WSL setup report and offer to install a supported missing package.
        #[clap(long, requires = "wsl")]
        offer_install: bool,
        /// Time a WSL launch and show where its startup time goes. Runs the
        /// distribution's login shell up to three times.
        #[clap(long, requires = "wsl", conflicts_with = "offer_install")]
        startup: bool,
    },
    /// Explicitly install profile integration for shells outside Automexia.
    Install {
        /// Reinstall even when the current fingerprint is already installed.
        #[clap(long)]
        force: bool,
        /// Suppress informational installer output.
        #[clap(long)]
        quiet: bool,
    },
    /// Remove only Automexia-owned persistent profile blocks and resources.
    Uninstall {
        /// Suppress informational uninstaller output.
        #[clap(long)]
        quiet: bool,
    },
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::{error::ErrorKind, CommandFactory};

    #[test]
    fn interactive_help_uses_clap_context_for_root_mark() {
        for (arguments, root_help) in [
            (vec!["automexia", "--help"], true),
            (vec!["automexia", "-h"], true),
            (vec!["automexia", "help"], true),
            (
                vec!["automexia", "--title-placeholder", "search", "--help"],
                true,
            ),
            (vec!["automexia", "--title-placeholder=docs", "-h"], true),
            (vec!["automexia", "search", "--help"], false),
            (vec!["automexia", "help", "search"], false),
        ] {
            let error = Cli::command_for_display(true)
                .try_get_matches_from(arguments.clone())
                .expect_err("help must exit before command execution");
            assert_eq!(error.kind(), ErrorKind::DisplayHelp, "{arguments:?}");
            assert_eq!(
                error
                    .to_string()
                    .matches(branding::compact_wordmark())
                    .count(),
                usize::from(root_help),
                "{arguments:?}"
            );
        }

        let redirected = Cli::command_for_display(false)
            .try_get_matches_from([
                "automexia",
                "--title-placeholder",
                "search",
                "--help",
            ])
            .expect_err("help must exit before command execution");
        assert_eq!(redirected.kind(), ErrorKind::DisplayHelp);
        assert!(!redirected
            .to_string()
            .contains(branding::compact_wordmark()));
    }

    #[test]
    fn help_wraps_at_narrow_widths_without_losing_sections() {
        for width in [40, 80, 120, 160] {
            for arguments in [
                vec!["automexia", "--help"],
                vec!["automexia", "search", "--help"],
                vec!["automexia", "docs", "--help"],
                vec!["automexia", "edit", "--help"],
                vec!["automexia", "actions", "--help"],
                vec!["automexia", "workspaces", "put", "--help"],
                vec!["automexia", "config", "check", "--help"],
                vec!["automexia", "update", "check", "--help"],
            ] {
                let error = Cli::command()
                    .term_width(width)
                    .try_get_matches_from(arguments.clone())
                    .expect_err("help must exit before command execution");
                assert_eq!(error.kind(), ErrorKind::DisplayHelp);
                let help = branding::wrap_help(&error.to_string(), width);
                assert!(help.contains("Usage:"), "missing usage: {arguments:?}");
                assert!(help.contains("Options:"), "missing options: {arguments:?}");
                for line in help.lines() {
                    assert!(
                        line.chars().count() <= width,
                        "{arguments:?} at {width} columns overflowed: {line:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn google_command_accepts_query_and_offline_preview_before_gui_startup() {
        for arguments in [
            vec!["automexia", "google", "kubernetes", "ingress", "examples"],
            vec!["automexia", "google", "--print-url", "café & rust"],
            vec!["automexia", "google", "--", "-deprecated", "--literal"],
        ] {
            assert!(
                Cli::try_parse_from(arguments).is_ok(),
                "Google command is unavailable"
            );
        }
        let preview =
            Cli::try_parse_from(["automexia", "google", "--print-url", "fixture"])
                .unwrap();
        let Some(CliCommand::Google(preview)) = preview.command else {
            panic!("wrong command");
        };
        assert!(preview.print_url);
        assert_eq!(preview.query, ["fixture"]);
    }

    #[test]
    fn command_identity_matches_the_installed_executable() {
        let command = Cli::command();
        assert_eq!(command.get_name(), "automexia");
        assert_eq!(command.get_bin_name(), Some("automexia"));
        assert_eq!(command.get_version(), Some(env!("CARGO_PKG_VERSION")));
    }

    #[test]
    fn compatibility_listing_and_migration_mutation_are_explicit() {
        let listing = Cli::try_parse_from([
            "automexia",
            "--list-keybinds",
            "--profile",
            "ghostty-1.3",
            "--platform",
            "windows",
            "--json",
        ])
        .unwrap();
        assert!(listing.list_keybinds);
        assert_eq!(listing.profile, Some(KeybindingProfile::Ghostty13));

        let preview = Cli::try_parse_from([
            "automexia",
            "migrate",
            "ghostty",
            "--input",
            "ghostty.conf",
        ])
        .unwrap();
        assert!(matches!(
            preview.command,
            Some(CliCommand::Migrate(MigrationCommand {
                source: MigrationSource::Ghostty { apply: false, .. }
            }))
        ));
        assert!(Cli::try_parse_from([
            "automexia",
            "migrate",
            "ghostty",
            "--input",
            "ghostty.conf",
            "--apply",
        ])
        .is_err());
        assert!(Cli::try_parse_from([
            "automexia",
            "migrate",
            "ghostty",
            "--input",
            "ghostty.conf",
            "--apply",
            "--confirm",
        ])
        .is_ok());
    }

    #[test]
    fn persistent_shell_changes_require_an_explicit_subcommand() {
        let parsed = Cli::try_parse_from([
            "automexia",
            "shell-integration",
            "install",
            "--force",
            "--quiet",
        ])
        .unwrap();
        assert!(matches!(
            parsed.command,
            Some(CliCommand::ShellIntegration(ShellIntegrationCommand {
                action: ShellIntegrationAction::Install {
                    force: true,
                    quiet: true
                }
            }))
        ));

        let normal = Cli::try_parse_from(["automexia"]).unwrap();
        assert!(normal.command.is_none());
    }

    #[test]
    fn wsl_setup_offering_install_requires_an_explicit_wsl_check() {
        assert!(Cli::try_parse_from([
            "automexia",
            "shell-integration",
            "doctor",
            "--offer-install",
        ])
        .is_err());
        for (token, expected) in [(None, ""), (Some("Ubuntu-24.04"), "Ubuntu-24.04")] {
            let mut args = vec!["automexia", "shell-integration", "doctor", "--wsl"];
            args.extend(token);
            args.push("--offer-install");
            let parsed = Cli::try_parse_from(args).unwrap();
            assert!(matches!(parsed.command,
                Some(CliCommand::ShellIntegration(ShellIntegrationCommand {
                    action: ShellIntegrationAction::Doctor {
                        wsl: Some(distro),
                        offer_install: true,
                        startup: false,
                    }
                })) if distro == expected));
        }
    }

    #[test]
    fn wsl_startup_timing_requires_a_wsl_check_and_excludes_installs() {
        let doctor = |extra: &[&'static str]| {
            let mut args = vec!["automexia", "shell-integration", "doctor"];
            args.extend_from_slice(extra);
            Cli::try_parse_from(args)
        };
        assert!(doctor(&["--startup"]).is_err());
        assert!(doctor(&["--wsl", "--startup", "--offer-install"]).is_err());
        for (extra, expected) in [
            (&["--wsl", "--startup"][..], ""),
            (&["--wsl", "Ubuntu-24.04", "--startup"][..], "Ubuntu-24.04"),
            (&["--startup", "--wsl=Ubuntu-24.04"][..], "Ubuntu-24.04"),
        ] {
            let parsed = doctor(extra).unwrap();
            assert!(
                matches!(parsed.command,
                Some(CliCommand::ShellIntegration(ShellIntegrationCommand {
                    action: ShellIntegrationAction::Doctor {
                        wsl: Some(distro),
                        offer_install: false,
                        startup: true,
                    }
                })) if distro == expected),
                "{extra:?}"
            );
        }
    }

    #[test]
    fn quick_action_mutations_are_dry_run_unless_apply_is_explicit() {
        let preview = Cli::try_parse_from([
            "automexia",
            "actions",
            "import",
            "portable-actions.toml",
        ])
        .unwrap();
        assert!(matches!(
            preview.command,
            Some(CliCommand::Actions(ActionsCommand {
                action: ActionsAction::Import { apply: false, .. }
            }))
        ));

        assert!(Cli::try_parse_from([
            "automexia",
            "actions",
            "import",
            "portable-actions.toml",
            "--apply",
        ])
        .is_err());

        let apply = Cli::try_parse_from([
            "automexia",
            "actions",
            "remove",
            "git.status",
            "--apply",
            "--expected-revision",
            "7",
        ])
        .unwrap();
        assert!(matches!(
            apply.command,
            Some(CliCommand::Actions(ActionsCommand {
                action: ActionsAction::Remove {
                    apply: true,
                    expected_revision: Some(7),
                    ..
                }
            }))
        ));
    }

    #[test]
    fn cp33_native_import_and_workspace_mutations_are_explicit_and_cas_guarded() {
        let import = Cli::try_parse_from([
            "automexia",
            "actions",
            "import-aliases",
            "--source",
            "bash",
            "--input",
            "aliases.txt",
            "--name",
            "gst",
            "--action-id",
            "gst=team.git-status",
        ])
        .unwrap();
        assert!(matches!(
            import.command,
            Some(CliCommand::Actions(ActionsCommand {
                action: ActionsAction::ImportAliases { apply: false, .. }
            }))
        ));
        assert!(Cli::try_parse_from([
            "automexia",
            "actions",
            "import-aliases",
            "--source",
            "bash",
            "--input",
            "aliases.txt",
            "--name",
            "gst",
            "--apply",
        ])
        .is_err());

        let task = Cli::try_parse_from([
            "automexia",
            "actions",
            "task-put",
            "--workspace",
            ".",
            "--runner",
            "mise",
            "--task",
            "ci:test",
            "--id",
            "workspace.ci-test",
            "--display-name",
            "Run CI tests",
            "--shell",
            "bash",
        ])
        .unwrap();
        assert!(matches!(
            task.command,
            Some(CliCommand::Actions(ActionsCommand {
                action: ActionsAction::TaskPut { apply: false, .. }
            }))
        ));
        assert!(Cli::try_parse_from([
            "automexia",
            "actions",
            "workspace-trust",
            "--workspace",
            ".",
            "--apply",
        ])
        .is_err());
        let trust = Cli::try_parse_from([
            "automexia",
            "actions",
            "workspace-trust",
            "--workspace",
            ".",
            "--apply",
            "--expected-trust-revision",
            "3",
        ])
        .unwrap();
        assert!(matches!(
            trust.command,
            Some(CliCommand::Actions(ActionsCommand {
                action: ActionsAction::WorkspaceTrust {
                    apply: true,
                    expected_trust_revision: Some(3),
                    ..
                }
            }))
        ));
    }

    #[test]
    fn alias_mutations_are_dry_run_and_apply_requires_both_cas_values() {
        let preview = Cli::try_parse_from([
            "automexia",
            "aliases",
            "enable",
            "git.status",
            "--name",
            "gst",
            "--shell",
            "bash",
        ])
        .unwrap();
        assert!(matches!(
            preview.command,
            Some(CliCommand::Aliases(AliasesCommand {
                action: AliasesAction::Enable { apply: false, .. }
            }))
        ));

        assert!(Cli::try_parse_from([
            "automexia",
            "aliases",
            "enable",
            "git.status",
            "--name",
            "gst",
            "--shell",
            "bash",
            "--apply",
            "--expected-revision",
            "7",
        ])
        .is_err());

        let apply = Cli::try_parse_from([
            "automexia",
            "aliases",
            "enable",
            "git.status",
            "--name",
            "gst",
            "--shell",
            "bash",
            "--apply",
            "--expected-revision",
            "7",
            "--expected-generation",
            "empty",
        ])
        .unwrap();
        assert!(matches!(
            apply.command,
            Some(CliCommand::Aliases(AliasesCommand {
                action: AliasesAction::Enable {
                    apply: true,
                    expected_revision: Some(7),
                    ..
                }
            }))
        ));
    }

    #[test]
    fn alias_preview_and_fixture_test_are_explicit_and_non_mutating() {
        let preview = Cli::try_parse_from([
            "automexia",
            "aliases",
            "preview",
            "--shell",
            "zsh",
            "--show-source",
            "--json",
        ])
        .unwrap();
        assert!(matches!(
            preview.command,
            Some(CliCommand::Aliases(AliasesCommand {
                action: AliasesAction::Preview {
                    shell: Some(AliasShell::Zsh),
                    show_source: true,
                    json: true,
                }
            }))
        ));

        let fixture_test = Cli::try_parse_from([
            "automexia",
            "aliases",
            "test",
            "--shell",
            "powershell",
            "--json",
        ])
        .unwrap();
        assert!(matches!(
            fixture_test.command,
            Some(CliCommand::Aliases(AliasesCommand {
                action: AliasesAction::Test {
                    shell: Some(AliasShell::Powershell),
                    json: true,
                }
            }))
        ));
    }

    #[test]
    fn pack_enable_is_dry_run_and_apply_requires_a_revision() {
        let preview = Cli::try_parse_from([
            "automexia",
            "packs",
            "enable",
            "git",
            "git.status",
            "--json",
        ])
        .unwrap();
        assert!(matches!(
            preview.command,
            Some(CliCommand::Packs(PacksCommand {
                action: PacksAction::Enable {
                    apply: false,
                    expected_revision: None,
                    json: true,
                    ..
                }
            }))
        ));

        assert!(Cli::try_parse_from([
            "automexia",
            "packs",
            "enable",
            "git",
            "git.status",
            "--apply",
        ])
        .is_err());

        let apply = Cli::try_parse_from([
            "automexia",
            "packs",
            "enable",
            "git",
            "git.status",
            "--apply",
            "--expected-revision",
            "4",
        ])
        .unwrap();
        assert!(matches!(
            apply.command,
            Some(CliCommand::Packs(PacksCommand {
                action: PacksAction::Enable {
                    apply: true,
                    expected_revision: Some(4),
                    ..
                }
            }))
        ));
    }

    #[test]
    fn pack_doctor_observations_are_explicit_and_conflict_checked() {
        let doctor = Cli::try_parse_from([
            "automexia",
            "packs",
            "doctor",
            "kubernetes",
            "--tool-version",
            "Client Version: v1.30.1",
            "--completion-shell",
            "bash",
        ])
        .unwrap();
        assert!(
            matches!(doctor.command, Some(CliCommand::Packs(PacksCommand {
            action: PacksAction::Doctor { id: Some(ref id), tool_version: Some(_), missing: false, .. }
        })) if id == "kubernetes")
        );

        assert!(Cli::try_parse_from([
            "automexia",
            "packs",
            "doctor",
            "kubernetes",
            "--completion-shell",
            "bash",
        ])
        .is_err());
        assert!(Cli::try_parse_from([
            "automexia",
            "packs",
            "doctor",
            "git",
            "--tool-version",
            "2.45.0",
            "--missing",
        ])
        .is_err());
    }
}

#[derive(Serialize, Deserialize, Args, Default, Clone, Debug, PartialEq, Eq)]
pub struct WindowOptions {
    /// Terminal options which can be passed via IPC.
    #[clap(flatten)]
    pub terminal_options: TerminalOptions,
}

#[derive(Serialize, Deserialize, Args, Default, Debug, Clone, PartialEq, Eq)]
pub struct TerminalOptions {
    /// Command and args to execute (must be last argument).
    #[clap(short = 'e', long, allow_hyphen_values = true, num_args = 1..)]
    pub command: Vec<String>,

    /// The program of a window that Automexia opens for itself, such as an
    /// administrator window. Unlike `-e`, no argument of it can be read as an
    /// option of Automexia.
    #[clap(long, hide = true, value_name = "PROGRAM", conflicts_with = "command")]
    pub shell_program: Option<String>,

    /// One argument of `--shell-program`; repeat it for each argument.
    #[clap(
        long,
        hide = true,
        value_name = "ARG",
        allow_hyphen_values = true,
        requires = "shell_program"
    )]
    pub shell_arg: Vec<String>,

    /// Start the shell in the specified working directory.
    #[clap(short, long, value_hint = ValueHint::FilePath)]
    pub working_dir: Option<String>,

    /// Writes the config to a given path or the default location.
    #[clap(long, value_name = "PATH", value_hint = ValueHint::FilePath)]
    pub write_config: Option<Option<PathBuf>>,

    /// Writes the logs to a file inside the config directory.
    #[clap(long)]
    pub enable_log_file: bool,

    /// Start window with specified title
    #[clap(long, name = "title-placeholder")]
    pub title_placeholder: Option<String>,

    /// Set the Wayland app_id or X11 WM_CLASS (Linux/BSD only)
    #[clap(long)]
    pub app_id: Option<String>,
}

impl TerminalOptions {
    /// Shell override passed through the CLI.
    pub fn command(&self) -> Option<Shell> {
        let (program, args) = match &self.shell_program {
            Some(program) => (program, self.shell_arg.as_slice()),
            None => self.command.split_first()?,
        };
        if program.is_empty() {
            return None;
        }

        Some(Shell {
            program: Some(program.clone()),
            args: args.to_vec(),
        })
    }

    // pub fn override_pty_config(&self, pty_config: &mut PtyConfig) {
    //     if let Some(working_directory) = &self.working_directory {
    //         if working_directory.is_dir() {
    //             pty_config.working_directory = Some(working_directory.to_owned());
    //         } else {
    //             error!("Invalid working directory: {:?}", working_directory);
    //         }
    //     }

    //     if let Some(command) = self.command() {
    //         pty_config.shell = Some(command);
    //     }

    //     pty_config.hold |= self.hold;
    // }
}
