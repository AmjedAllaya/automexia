//! The hook fast path of the console launcher.
//!
//! Every installed agent hook runs `automexia agent hook --agent <id>` once per
//! gated tool call. The console launcher (`amx`) next to the desktop executable
//! serves exactly that shape itself instead of loading the whole desktop image
//! only to read a file and wait for an answer. The work is the same library
//! entry point the desktop executable uses, so a hook behaves identically
//! whichever executable the agent starts.

use std::ffi::OsString;
use std::io::{self, IsTerminal};

use crate::agent::AgentKind;
use crate::hook;

use super::command::NAME;

/// The agent named by `agent hook --agent <id>`, and nothing else.
///
/// Any other shape, including an unknown agent, is not served here, so the
/// desktop executable reports it as before.
fn hook_request(arguments: &[OsString]) -> Option<AgentKind> {
    let [command, subcommand, flag, id] = arguments else {
        return None;
    };
    if command != NAME || subcommand != "hook" || flag != "--agent" {
        return None;
    }
    let id = id.to_str()?;
    AgentKind::ALL.into_iter().find(|kind| kind.id() == id)
}

/// Serve the hook in this process when `arguments` (everything after the
/// program name) ask for exactly that, and return the exit code. `None` means
/// the caller should forward the arguments unchanged.
pub fn serve_hook(arguments: &[OsString]) -> Option<i32> {
    let agent = hook_request(arguments)?;
    let stdin = io::stdin();
    let is_terminal = stdin.is_terminal();
    hook::serve(
        agent,
        stdin.lock(),
        is_terminal,
        io::stdout().lock(),
        io::stderr(),
        &|name| std::env::var(name).ok(),
    );
    Some(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn arguments(words: &[&str]) -> Vec<OsString> {
        words.iter().map(OsString::from).collect()
    }

    #[test]
    fn every_supported_agent_is_served_in_process() {
        for kind in AgentKind::ALL {
            assert_eq!(
                hook_request(&arguments(&["agent", "hook", "--agent", kind.id()])),
                Some(kind)
            );
        }
    }

    #[test]
    fn any_other_shape_is_left_to_the_desktop_executable() {
        for words in [
            &[][..],
            &["agent"],
            &["agent", "hook"],
            &["agent", "hook", "--agent"],
            &["agent", "hook", "--agent", "no-such-agent"],
            &["agent", "hook", "--agent", "codex", "--extra"],
            &["agent", "board", "--agent", "codex"],
            &["agent", "hook", "--agent=codex"],
            &["hook", "agent", "--agent", "codex"],
            &["--version"],
        ] {
            assert_eq!(hook_request(&arguments(words)), None, "{words:?}");
        }
    }

    #[test]
    fn an_unreadable_agent_name_is_not_served() {
        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStringExt;
            let mut words = arguments(&["agent", "hook", "--agent"]);
            words.push(OsString::from_vec(vec![0xff, 0xfe]));
            assert_eq!(hook_request(&words), None);
        }
    }
}
