//! Terminal compatibility for the explicit system-OpenSSH wrapper.
//!
//! A pane advertises Automexia's own terminfo name (`xterm-automexia`) as `TERM`
//! when that entry is installed locally. OpenSSH sends the `TERM` it inherits to
//! the remote host, which usually has no such entry, so `clear`, `less`, `htop`
//! and `vim` there fail with "unknown terminal type". This module decides which
//! `TERM` the ssh process inherits instead and which variables it forwards. It
//! performs no I/O of its own and never changes the user's SSH configuration or
//! the remote account. Another terminal's `TERM`, such as `tmux-256color`, is
//! the user's choice and is left alone.
use super::local_tools::ToolSession;
use rio_backend::config::product;
use std::{
    ffi::{OsStr, OsString},
    io,
    process::Command,
};

/// A terminal type that every remote system knows. The enhanced session uses
/// the same name.
pub(crate) const PORTABLE_TERM: &str = "xterm-256color";

/// Variables a remote program can use to recognize the terminal. A server only
/// accepts them when its `AcceptEnv` allows; otherwise it drops them silently.
const FORWARDED: [&str; 3] = ["COLORTERM", "TERM_PROGRAM", "TERM_PROGRAM_VERSION"];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Compat {
    forward_env: bool,
    /// The remote host knows Automexia's terminal type, so it can be sent as is.
    terminfo_ready: bool,
}

impl Compat {
    pub(crate) const fn new(forward_env: bool) -> Self {
        Self {
            forward_env,
            terminfo_ready: false,
        }
    }

    /// Records that the destination has Automexia's terminfo entry, so the
    /// terminal type is no longer replaced. Environment forwarding is unchanged.
    pub(crate) const fn with_terminfo(self, ready: bool) -> Self {
        Self {
            terminfo_ready: ready,
            ..self
        }
    }

    /// Whether the terminal type is sent unchanged because the destination has
    /// the matching terminfo entry.
    pub(crate) const fn terminfo_ready(self) -> bool {
        self.terminfo_ready
    }

    /// Whether the wrapper adjusts the terminal presented to the remote host.
    pub(crate) const fn enabled(self) -> bool {
        self.forward_env
    }

    /// `-o SendEnv=NAME` for each forwarded variable. OpenSSH accumulates
    /// `SendEnv` across the command line and the configuration files, so the
    /// user's own `SendEnv` lines keep working. Empty when disabled.
    pub(crate) fn environment_arguments(self) -> Vec<OsString> {
        if !self.forward_env {
            return Vec::new();
        }
        FORWARDED
            .iter()
            .flat_map(|name| {
                [
                    OsString::from("-o"),
                    OsString::from(format!("SendEnv={name}")),
                ]
            })
            .collect()
    }

    /// Native arguments with the forwarding options in front. They are only
    /// added when a remote terminal can be requested: a plain command, a tunnel
    /// or a script keeps its exact argument list.
    pub(crate) fn arguments(self, native: &[OsString], terminal: bool) -> Vec<OsString> {
        let mut arguments = if terminal {
            self.environment_arguments()
        } else {
            Vec::new()
        };
        arguments.extend(native.iter().cloned());
        arguments
    }

    /// The `TERM` the ssh process must inherit, when it differs from the
    /// current one. OpenSSH sends `TERM` on its own whenever it opens a remote
    /// terminal, so no `AcceptEnv` is needed. A WSL guest's environment is not
    /// this process's, so it is never rewritten from here.
    pub(crate) fn term(
        self,
        inherited: Option<&OsStr>,
        guest_session: bool,
    ) -> Option<&'static str> {
        (self.enabled()
            && !self.terminfo_ready
            && !guest_session
            && inherited.is_some_and(is_private_term))
        .then_some(PORTABLE_TERM)
    }

    /// The native client process with compatibility applied, executed by the
    /// caller exactly like a plain native invocation.
    pub(crate) fn native_command(
        self,
        session: &ToolSession,
        native: &[OsString],
        terminal: bool,
    ) -> io::Result<Command> {
        let arguments = self.arguments(native, terminal);
        let inherited = std::env::var_os("TERM");
        let term = self.term(inherited.as_deref(), session.has_guest_hints());
        let environment: Vec<(&str, &str)> =
            term.map(|value| ("TERM", value)).into_iter().collect();
        session.interactive_command_with_environment("ssh", &arguments, &environment)
    }
}

/// Terminal types only an Automexia installation provides.
fn is_private_term(term: &OsStr) -> bool {
    [product::TERMINFO_EXTENDED_NAME, product::TERMINFO_NAME]
        .iter()
        .any(|name| term == OsStr::new(name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn private_terminal_names_become_portable_and_foreign_ones_stay() {
        let on = Compat::new(true);
        for private in ["xterm-automexia", "automexia"] {
            assert_eq!(
                on.term(Some(OsStr::new(private)), false),
                Some(PORTABLE_TERM)
            );
        }
        for kept in [
            "xterm-256color",
            "tmux-256color",
            "screen",
            "xterm-kitty",
            "dumb",
            "",
            "Xterm-Automexia",
            "xterm-automexia2",
            "xterm-automexia\n",
        ] {
            assert_eq!(on.term(Some(OsStr::new(kept)), false), None, "{kept:?}");
        }
        assert_eq!(on.term(None, false), None);
    }

    #[test]
    fn disabled_compatibility_and_guest_sessions_never_rewrite_term() {
        assert_eq!(
            Compat::new(false).term(Some(OsStr::new("xterm-automexia")), false),
            None
        );
        assert_eq!(
            Compat::new(true).term(Some(OsStr::new("xterm-automexia")), true),
            None
        );
        assert!(!Compat::new(false).enabled());
        assert!(Compat::default() == Compat::new(false));
    }

    #[test]
    fn a_destination_with_the_terminfo_entry_receives_the_private_terminal_name() {
        let ready = Compat::new(true).with_terminfo(true);
        assert!(ready.terminfo_ready());
        assert_eq!(ready.term(Some(OsStr::new("xterm-automexia")), false), None);
        // Forwarding is independent of the terminal type.
        assert_eq!(
            ready.environment_arguments(),
            Compat::new(true).environment_arguments()
        );
        assert!(!Compat::new(true).terminfo_ready());
        assert_eq!(
            Compat::new(true).term(Some(OsStr::new("xterm-automexia")), false),
            Some(PORTABLE_TERM)
        );
    }

    #[test]
    fn forwarding_options_precede_native_arguments_only_for_terminal_sessions() {
        let native = ["-p", "2222", "fixture"].map(OsString::from);
        let on = Compat::new(true);
        let with_terminal = on.arguments(&native, true);
        assert_eq!(
            with_terminal[..6],
            [
                "-o",
                "SendEnv=COLORTERM",
                "-o",
                "SendEnv=TERM_PROGRAM",
                "-o",
                "SendEnv=TERM_PROGRAM_VERSION",
            ]
            .map(OsString::from)
        );
        assert_eq!(with_terminal[6..], native);
        assert_eq!(on.arguments(&native, false), native);
        assert_eq!(Compat::new(false).arguments(&native, true), native);
        assert!(Compat::new(false).environment_arguments().is_empty());
    }
}
