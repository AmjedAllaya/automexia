//! Explicit system-OpenSSH CLI adapter. The terminal keeps its existing PTY;
//! OpenSSH owns authentication, trust, configuration, proxies and networking.
use super::{cli_process, local_tools::ToolSession, ssh_terminal::Compat, ssh_terminfo};
use automexia_ssh_integration::{
    self as integration, Invocation, InvocationClass, PassReason,
};
use clap::{Args, ValueEnum};
use std::{
    ffi::OsString,
    io::{self, IsTerminal},
    path::PathBuf,
    process::{Command as ProcessCommand, ExitStatus},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

#[derive(Args)]
#[command(
    after_help = "Examples:\n  automexia +ssh -- host\n  automexia +ssh --shell bash -- host\n  automexia +ssh --integration off -- -p 2222 host\n\nAuto preserves native SSH when the remote shell is unknown and isolates its display metadata from local paths. Terminal keeps native SSH and only makes the terminal work on the remote host: it never probes the configuration, never refuses to connect and never injects a remote shell adapter. Unless --integration is off, a terminal type only Automexia knows (xterm-automexia) is replaced by xterm-256color for the remote session and COLORTERM, TERM_PROGRAM and TERM_PROGRAM_VERSION are offered with SendEnv; --forward-env=false turns that off. If OpenSSH configuration cannot be classified, Auto stops before connecting; choose --integration off for exact native passthrough. Select --shell only when you know the account shell. Required checks local integration prerequisites; it cannot guarantee remote shell startup. Integration uses temporary session files and never edits your remote profile. Native SSH options and commands follow --.\n\nOn Windows, use amx +ssh so the console launcher preserves input and waits for completion. For WSL, use the native Linux Automexia CLI for keyboard signals and window resizing. --force-tty enables integration through bridged streams, but does not repair their local terminal behavior."
)]
pub struct Command {
    /// Known remote account shell. Auto preserves native startup without guessing.
    #[arg(long, value_enum, default_value = "auto")]
    pub shell: Shell,
    /// Auto classifies safe native fallbacks; terminal keeps native SSH with terminal compatibility only; off preserves native behavior; required checks local prerequisites.
    #[arg(long, value_enum, default_value = "auto")]
    pub integration: Integration,
    /// Keep the terminal usable on the remote host: use xterm-256color instead of Automexia's own terminal type and offer COLORTERM, TERM_PROGRAM and TERM_PROGRAM_VERSION with SendEnv. Defaults to true unless --integration is off.
    #[arg(
        long,
        value_name = "BOOL",
        num_args = 0..=1,
        require_equals = true,
        default_missing_value = "true"
    )]
    pub forward_env: Option<bool>,
    /// Install Automexia's terminal definition in the remote account's ~/.terminfo so the host receives xterm-automexia unchanged. Opt in, off by default; AUTOMEXIA_SSH_TERMINFO=1 does the same.
    #[arg(
        long,
        value_name = "BOOL",
        num_args = 0..=1,
        require_equals = true,
        default_missing_value = "true",
        long_help = "Compile Automexia's terminal definition into the remote account's own ~/.terminfo with tic, over one separate SSH connection that has no terminal, forwarding or local command, and send the host the terminal type xterm-automexia unchanged instead of replacing it with xterm-256color. Applies only to a plain interactive login whose TERM is Automexia's own, and needs sh and tic on the host. The result is remembered per user@host[:port] in a private file under the product's state directory (installed hosts for 30 days, hosts that cannot take it for a day). It may ask you to authenticate twice, unless your configuration already multiplexes connections. A failure never stops the connection: xterm-256color is used instead. Off by default; AUTOMEXIA_SSH_TERMINFO=1 turns it on, and the flag overrides the variable. Requires terminal compatibility (see --forward-env); ignored with --helper-upload."
    )]
    pub terminfo: Option<bool>,
    /// Request a remote TTY for integration, like OpenSSH -tt; bridged signals and resizing remain limited.
    #[arg(long)]
    pub force_tty: bool,
    /// Upload this compatible Automexia helper for this session using two SSH invocations (120-second staging deadline).
    #[arg(
        long,
        value_name = "PATH",
        long_help = "Upload a compatible Automexia helper for this session. Supports Bash/Zsh on Unix and PowerShell/pwsh on Windows; Fish helper upload is unavailable. Requires integration auto or required. Uses two SSH invocations and may authenticate twice, with a 120-second staging deadline. The file must be a nonempty regular file at most 64 MiB. No download or persistent installation. Interrupted setup, disconnect or forced termination can leave temporary files on the remote host."
    )]
    pub helper_upload: Option<PathBuf>,
    /// Exact OpenSSH arguments, including the destination, after --.
    #[arg(last = true)]
    pub arguments: Vec<OsString>,
}

impl std::fmt::Debug for Command {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SshWrapperCommand")
            .field("shell", &self.shell)
            .field("integration", &self.integration)
            .field("forward_env", &self.forward_env)
            .field("terminfo", &self.terminfo)
            .field("force_tty", &self.force_tty)
            .field("helper_upload", &self.helper_upload.is_some())
            .field("argument_count", &self.arguments.len())
            .finish()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum Shell {
    Auto,
    Bash,
    Zsh,
    Fish,
    #[value(name = "powershell")]
    PowerShell,
    Pwsh,
}

impl Shell {
    fn remote(self) -> integration::RemoteShell {
        match self {
            Self::Auto => integration::RemoteShell::Unknown,
            Self::Bash => integration::RemoteShell::Bash,
            Self::Zsh => integration::RemoteShell::Zsh,
            Self::Fish => integration::RemoteShell::Fish,
            Self::PowerShell => integration::RemoteShell::PowerShell,
            Self::Pwsh => integration::RemoteShell::Pwsh,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum Integration {
    Auto,
    Off,
    Required,
    /// Native SSH plus terminal compatibility. Used by the `ssh` shell function.
    Terminal,
}

impl Command {
    /// Terminal compatibility is part of every mode except an explicit native
    /// passthrough, which stays byte-exact unless it is requested.
    fn compat(&self) -> Compat {
        Compat::new(
            self.forward_env
                .unwrap_or(self.integration != Integration::Off),
        )
    }
}

/// Whether this launch installs the terminal definition before connecting: it
/// was requested, compatibility would otherwise replace Automexia's terminal
/// type, and OpenSSH is about to open a remote terminal for a plain login.
fn wants_terminfo(command: &Command, session: &ToolSession, interactive: bool) -> bool {
    interactive
        && command.helper_upload.is_none()
        && ssh_terminfo::requested(
            command.terminfo,
            std::env::var_os(ssh_terminfo::ENVIRONMENT).as_deref(),
        )
        && command
            .compat()
            .term(
                std::env::var_os("TERM").as_deref(),
                session.has_guest_hints(),
            )
            .is_some()
}

/// Terminal compatibility for a session that is about to start: the command's
/// settings plus the outcome of the opt-in terminfo install. A cancellation is
/// the only error; the caller that owns it restores signal semantics.
fn session_compat(
    command: &Command,
    session: &ToolSession,
    invocation: &Invocation,
    interactive: bool,
    cancellation: &cli_process::Cancellation,
) -> io::Result<Compat> {
    let compat = command.compat();
    if !wants_terminfo(command, session, interactive) {
        return Ok(compat);
    }
    Ok(compat.with_terminfo(ssh_terminfo::ensure(session, invocation, cancellation)?))
}

/// The same for a route that owns no cancellation yet.
fn standalone_compat(
    command: &Command,
    session: &ToolSession,
    invocation: &Invocation,
    interactive: bool,
) -> io::Result<Compat> {
    if !wants_terminfo(command, session, interactive) {
        return Ok(command.compat());
    }
    let cancellation = cli_process::Cancellation::install()?;
    let compat = session_compat(command, session, invocation, interactive, &cancellation);
    if compat.is_err() {
        propagate_cancellation(cancellation);
    }
    compat
}

fn unavailable(reason: &str) -> io::Error {
    io::Error::new(io::ErrorKind::Unsupported,
        format!("required SSH integration is unavailable: {reason}; check --shell and interactive SSH options, or choose --integration off"))
}

fn native_or_required(
    command: &Command,
    session: &ToolSession,
    invocation: &Invocation,
    interactive: bool,
    terminal: bool,
    reason: &str,
) -> io::Result<ExitStatus> {
    if command.helper_upload.is_some() {
        return Err(upload_unavailable(reason));
    }
    if command.integration == Integration::Required {
        return Err(unavailable(reason));
    }
    let compat = standalone_compat(command, session, invocation, interactive)?;
    run_native(compat.native_command(session, &command.arguments, terminal)?)
}

/// Whether OpenSSH may open a remote terminal for these arguments: an
/// interactive session, or a command that explicitly asks for one (`-t`).
/// Tunnels, scripts and plain commands keep their exact argument list.
fn may_open_terminal(invocation: &Invocation, class: InvocationClass) -> bool {
    match class {
        InvocationClass::Interactive { .. } => true,
        InvocationClass::Passthrough(PassReason::ExplicitCommand) => {
            invocation.requests_terminal()
        }
        InvocationClass::Passthrough(_) => false,
    }
}

fn upload_unavailable(reason: &str) -> io::Error {
    io::Error::new(io::ErrorKind::Unsupported,
        format!("SSH helper upload is unavailable: {reason}; remove --helper-upload to use native SSH"))
}

fn run_native(command: ProcessCommand) -> io::Result<ExitStatus> {
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        let mut command = command;
        // Replacement preserves native signal, foreground-job and exit behavior.
        let _ = command.exec();
        Err(io::Error::new(
            io::ErrorKind::NotFound,
            "system OpenSSH could not be started; install the native SSH client",
        ))
    }
    #[cfg(not(unix))]
    {
        // Native -f/control operations may intentionally retain a background
        // client. Preserve the original terminal's process ownership here.
        let mut command = command;
        command.status().map_err(|_| {
            io::Error::new(
                io::ErrorKind::NotFound,
                "system OpenSSH could not be started; install the native SSH client",
            )
        })
    }
}

fn invocation_key() -> io::Result<integration::GenerationKey> {
    let generation = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| io::Error::other("SSH invocation clock is unavailable"))?
        .as_nanos();
    // Advisory replay separation only. Neither PID nor time grants authority.
    let generation = (generation as u64).max(1);
    integration::GenerationKey::new(u64::from(std::process::id()).max(1), generation)
        .map_err(io::Error::other)
}

pub fn execute(command: &Command, session: &ToolSession) -> io::Result<ExitStatus> {
    if command.helper_upload.is_some() && command.shell == Shell::Fish {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "Fish helper upload is unavailable; omit --helper-upload to use ordinary Fish shell integration",
        ));
    }
    if command.helper_upload.is_some()
        && (matches!(
            command.integration,
            Integration::Off | Integration::Terminal
        ) || command.shell == Shell::Auto)
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "helper upload requires a known --shell and integration auto or required",
        ));
    }
    let invocation =
        Invocation::new(command.arguments.clone()).map_err(io::Error::other)?;
    let interactive = invocation.classify_for_wrapper(
        command.force_tty || io::stdin().is_terminal(),
        command.force_tty || (io::stdout().is_terminal() && io::stderr().is_terminal()),
    );
    let terminal = may_open_terminal(&invocation, interactive);
    let plain_login = matches!(interactive, InvocationClass::Interactive { .. });
    if matches!(
        command.integration,
        Integration::Off | Integration::Terminal
    ) {
        return native_or_required(
            command,
            session,
            &invocation,
            plain_login,
            terminal,
            "integration is disabled",
        );
    }
    if !matches!(interactive, InvocationClass::Interactive { .. }) {
        let reason = if !command.force_tty
            && (!io::stdin().is_terminal()
                || !io::stdout().is_terminal()
                || !io::stderr().is_terminal())
        {
            "the client does not own an interactive terminal"
        } else {
            "this OpenSSH invocation requires native behavior"
        };
        return native_or_required(
            command,
            session,
            &invocation,
            false,
            terminal,
            reason,
        );
    }

    // This explicit user command alone evaluates config. The bounded observation
    // is never performed by a renderer, startup hook or passive inventory.
    let cancellation = cli_process::Cancellation::install()?;
    let mut inspect_arguments = Vec::with_capacity(command.arguments.len() + 1);
    inspect_arguments.push(OsString::from("-G"));
    inspect_arguments.extend(command.arguments.iter().cloned());
    let observed = cli_process::capture(
        session.interactive_command("ssh", &inspect_arguments)?,
        cli_process::Limits {
            timeout: Duration::from_secs(10),
            stdout: integration::MAX_EFFECTIVE_CONFIG_BYTES,
            stderr: 4096,
        },
        || cancellation.cancelled(),
    );
    if let Err(error) = &observed {
        if cli_process::retirement_incomplete(error)
            && cli_process::retry_retirement(error).is_err()
        {
            // Preserve the exact cleanup owner through the CLI failure path.
            // Do not discard it while translating config errors or launch SSH.
            return observed.map(|output| output.status);
        }
    }
    if cancellation.cancelled() {
        propagate_cancellation(cancellation);
        return Err(io::Error::new(
            io::ErrorKind::Interrupted,
            "SSH configuration inspection cancelled",
        ));
    }
    let configuration = match observed {
        Err(_) => Err("OpenSSH configuration inspection could not complete"),
        Ok(result) if !result.status.success() => {
            Err("OpenSSH configuration inspection failed")
        }
        Ok(result) => match integration::EffectiveConfig::parse(&result.stdout) {
            Err(_) => Err("OpenSSH configuration evidence is incomplete or unsupported"),
            Ok(config) => Ok(config),
        },
    };
    let configuration = configuration.map_err(|reason| {
        if command.helper_upload.is_some() {
            upload_unavailable(reason)
        } else if command.integration == Integration::Required {
            unavailable(reason)
        } else {
            io::Error::new(io::ErrorKind::Unsupported,
                "unable to determine safe interactive SSH mode; use --integration off for native passthrough")
        }
    })?;
    if command.shell == Shell::Auto || configuration.passthrough_reason().is_some() {
        let reason = if command.shell == Shell::Auto {
            "select the remote account shell with --shell"
        } else {
            "OpenSSH configuration requires native behavior"
        };
        return native_from_config(
            command,
            session,
            &invocation,
            cancellation,
            configuration.native_interactive_eligible(),
            reason,
        );
    }

    let key = invocation_key()?;
    if let Some(path) = command.helper_upload.as_deref() {
        let snapshot = super::ssh_upload::Snapshot::read(path)?;
        return run_in_scope(key, command.shell.remote(), cancellation, |cancellation| {
            super::ssh_upload::run(
                snapshot,
                &invocation,
                session,
                super::ssh_upload::Launch {
                    shell: command.shell.remote(),
                    key,
                    force_tty: command.force_tty,
                    compat: command.compat(),
                },
                cancellation,
            )
        });
    }
    let prepared = prepare_arguments(command, key);
    let prepared = match prepared {
        Ok(prepared) => prepared,
        Err(_) => {
            return native_from_config(
                command,
                session,
                &invocation,
                cancellation,
                configuration.native_interactive_eligible(),
                "the remote shell adapter exceeds its supported limits",
            );
        }
    };
    let compat = match session_compat(command, session, &invocation, true, &cancellation)
    {
        Ok(compat) => compat,
        Err(error) => {
            propagate_cancellation(cancellation);
            return Err(error);
        }
    };
    // xterm-256color is the portable fallback unless the host was given the
    // terminal definition on request; no remote profile edit either way.
    let environment: &[(&str, &str)] = if compat.terminfo_ready() {
        &[]
    } else {
        &[("TERM", super::ssh_terminal::PORTABLE_TERM)]
    };
    let process = session.interactive_command_with_environment(
        "ssh",
        prepared.arguments(),
        environment,
    )?;
    run_scoped(process, key, command.shell.remote(), cancellation, false)
}

fn native_from_config(
    command: &Command,
    session: &ToolSession,
    invocation: &Invocation,
    cancellation: cli_process::Cancellation,
    native_interactive: bool,
    reason: &str,
) -> io::Result<ExitStatus> {
    if command.helper_upload.is_some() {
        return Err(upload_unavailable(reason));
    }
    if command.integration == Integration::Required {
        return Err(unavailable(reason));
    }
    let compat = match session_compat(
        command,
        session,
        invocation,
        native_interactive,
        &cancellation,
    ) {
        Ok(compat) => compat,
        Err(error) => {
            propagate_cancellation(cancellation);
            return Err(error);
        }
    };
    let process =
        compat.native_command(session, &command.arguments, native_interactive)?;
    if native_interactive {
        run_scoped(
            process,
            invocation_key()?,
            integration::RemoteShell::Unknown,
            cancellation,
            true,
        )
    } else {
        drop(cancellation);
        run_native(process)
    }
}

fn run_scoped(
    process: ProcessCommand,
    key: integration::GenerationKey,
    shell: integration::RemoteShell,
    cancellation: cli_process::Cancellation,
    native_child: bool,
) -> io::Result<ExitStatus> {
    run_in_scope(key, shell, cancellation, |cancellation| {
        if native_child {
            cli_process::interactive_native(process, || cancellation.cancelled())
        } else {
            cli_process::interactive(process, || cancellation.cancelled())
        }
    })
}

fn run_in_scope(
    key: integration::GenerationKey,
    shell: integration::RemoteShell,
    cancellation: cli_process::Cancellation,
    work: impl FnOnce(&cli_process::Cancellation) -> io::Result<ExitStatus>,
) -> io::Result<ExitStatus> {
    let mut scope = super::ssh_scope::ScopeGuard::enter(key, shell)?;
    let result = work(&cancellation);
    if result.as_ref().is_err_and(|error| {
        cli_process::retirement_incomplete(error)
            && cli_process::retry_retirement(error).is_err()
    }) {
        // A child whose retirement is unconfirmed may still emit remote bytes.
        // Never publish the secret that restores the pane's local authority.
        scope.abandon();
    }
    let finish = scope.finish();
    // Drop retries a failed end write before signal propagation. A failed
    // display channel must not rewrite an already observed OpenSSH status.
    drop(scope);
    if finish.is_err() {
        use std::io::Write;
        let _ = writeln!(
            io::stderr().lock(),
            "Automexia: SSH closed; terminal scope restoration could not be displayed."
        );
    }
    propagate_cancellation(cancellation);
    result
}

/// End the way the signal would have ended this process without a handler.
pub(crate) fn propagate_cancellation(cancellation: cli_process::Cancellation) {
    #[cfg(unix)]
    {
        let signal = cancellation.signal();
        drop(cancellation);
        if let Some(signal) = signal {
            let _ = signal_hook::low_level::emulate_default_handler(signal);
            std::process::exit(128 + signal);
        }
    }
    #[cfg(not(unix))]
    drop(cancellation);
}

fn prepare_arguments(
    command: &Command,
    key: integration::GenerationKey,
) -> Result<Invocation, integration::Error> {
    let source =
        integration::bootstrap::interactive_candidate(command.shell.remote(), key)?;
    let mut arguments = command.compat().environment_arguments();
    arguments.reserve(command.arguments.len() + 2);
    arguments.push(OsString::from(if command.force_tty { "-tt" } else { "-t" }));
    arguments.extend(command.arguments.iter().cloned());
    arguments.push(OsString::from(source));
    Invocation::new(arguments)
}

/// Preserve the system client's status, including Unix signal termination.
pub fn exit_with_status(status: ExitStatus) -> ! {
    if let Some(code) = status.code() {
        std::process::exit(code);
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        if let Some(signal) = status.signal() {
            let _ = signal_hook::low_level::emulate_default_handler(signal);
            std::process::exit(128 + signal);
        }
    }
    std::process::exit(1);
}
