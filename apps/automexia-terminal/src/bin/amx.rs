//! Console-subsystem entry point for synchronous shell commands.
//!
//! The desktop executable uses the Windows GUI subsystem. PowerShell otherwise
//! needs to pipe it to wait for completion, which erases the distinction between
//! an interactive console and redirected output. This launcher preserves the
//! shell's original standard handles and forwards each argument unchanged.

use std::env;
use std::ffi::OsString;
use std::io::{self, IsTerminal};
use std::process::{self, Command, ExitStatus};

use automexia_agent_workspace::agent::AgentKind;
use automexia_agent_workspace::hook;

fn exit_code(status: ExitStatus) -> i32 {
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        status
            .code()
            .or_else(|| status.signal().map(|signal| 128 + signal))
            .unwrap_or(1)
    }
    #[cfg(not(unix))]
    {
        status.code().unwrap_or(1)
    }
}

/// Serve `agent hook --agent <id>` in this process.
///
/// Every installed agent hook runs that exact command once per gated tool
/// call. Forwarding it would create a second process and load the whole
/// desktop image only to read a file and wait for an answer, so the small
/// launcher does the work itself through the same library entry point the
/// desktop executable uses. Any other shape, including an unknown agent, is
/// forwarded unchanged so the desktop executable reports it as before.
fn serve_agent_hook(args: &[OsString]) -> Option<i32> {
    let [agent, subcommand, flag, id] = args else {
        return None;
    };
    if agent != "agent" || subcommand != "hook" || flag != "--agent" {
        return None;
    }
    let id = id.to_str()?;
    let agent = AgentKind::ALL.into_iter().find(|kind| kind.id() == id)?;
    let stdin = io::stdin();
    let is_terminal = stdin.is_terminal();
    hook::serve(
        agent,
        stdin.lock(),
        is_terminal,
        io::stdout().lock(),
        io::stderr(),
        &|name| env::var(name).ok(),
    );
    Some(0)
}

fn main() {
    // Serve the bounded prompt protocol without loading the desktop image.
    #[cfg(windows)]
    if let Some(code) = automexia_devops::prompt_helper::dispatch_helper() {
        process::exit(code);
    }

    let forwarded: Vec<OsString> = env::args_os().skip(1).collect();
    if let Some(code) = serve_agent_hook(&forwarded) {
        process::exit(code);
    }

    let Some(executable) = env::current_exe().ok().map(|path| {
        path.with_file_name(if cfg!(windows) {
            "automexia.exe"
        } else {
            "automexia"
        })
    }) else {
        eprintln!("amx: bundled Automexia executable is unavailable");
        process::exit(127);
    };

    match Command::new(executable).args(&forwarded).status() {
        Ok(status) => process::exit(exit_code(status)),
        Err(_) => {
            eprintln!("amx: bundled Automexia executable could not start");
            process::exit(127);
        }
    }
}
