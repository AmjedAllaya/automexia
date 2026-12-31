//! The environment a new pane receives.
//!
//! Nothing here runs on the input, PTY or renderer paths. A pane asks for its
//! variables once, while it is created, and the answer is built from values
//! discovered the first time any pane asked. Everything else happens in
//! separate processes (the hook an agent starts, the board a user opens) that
//! talk through the spool directory.

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use automexia_extension_api::integration::{
    OwnedVariable, PaneEnvironment, PaneVariable, WslForwarding,
};

use super::facts::HostFacts;
use super::settings::Settings;
use crate::agent::{AgentKind, PaneId};
use crate::spool::Spool;
// The names live in the library so the console launcher reads the same ones:
// the spool directory a pane's hooks write requests to, the pane's identity
// (`<instance>-<route>`), `defer` or `deny` for when Automexia cannot be asked,
// and the user's switch for hooks to explain on stderr why they stayed silent.
use crate::hook::{CHECKPOINTS_ENV, DEBUG_ENV, ON_ERROR_ENV, PANE_ENV, SPOOL_ENV};
use crate::installer::CLI_ENV;

/// Every variable the extension owns.
///
/// The assigned ones are set for each pane and cleared at startup, so a
/// copy inherited from an outer Automexia pane never makes an inner Automexia
/// report to the wrong place. `/p` converts a path between Windows and Linux
/// form in both directions across WSL interop; a plain name is copied as it is
/// (a `/u` flag would stop a variable reaching a Windows hook started from
/// WSL). The debug switch belongs to the user: it is forwarded into WSL, never
/// assigned and never cleared.
pub(super) const OWNED_VARIABLES: &[OwnedVariable] = &[
    OwnedVariable::assigned(SPOOL_ENV, WslForwarding::PathConverted),
    OwnedVariable::assigned(PANE_ENV, WslForwarding::Copied),
    OwnedVariable::assigned(ON_ERROR_ENV, WslForwarding::Copied),
    OwnedVariable::assigned(CHECKPOINTS_ENV, WslForwarding::Copied),
    OwnedVariable::assigned(CLI_ENV, WslForwarding::PathConverted),
    OwnedVariable::user_switch(DEBUG_ENV, WslForwarding::Copied),
];

/// The facts every pane of this running instance shares.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct InstanceEnvironment {
    /// Names this Automexia process, so panes of two instances never collide.
    instance: String,
    spool: String,
    /// The console entry point for hooks, when it differs from the desktop
    /// executable.
    cli: Option<String>,
}

impl InstanceEnvironment {
    pub(super) fn spool_dir(&self) -> &str {
        &self.spool
    }

    /// The part of a pane identifier that names this instance.
    pub(super) fn name(&self) -> &str {
        &self.instance
    }

    /// The agent that said it works in the pane `route_id` of this instance.
    pub(super) fn agent_in_pane(&self, route_id: usize) -> Option<AgentKind> {
        let pane = PaneId::new(format!("{}-{route_id}", self.instance)).ok()?;
        Spool::new(&self.spool).agent_in(&pane)
    }
}

/// An identifier that differs between two running instances on one machine.
fn mint_instance_id(pid: u32, nanos: u128) -> String {
    format!("{pid:x}{:08x}", (nanos & 0xffff_ffff) as u32)
}

/// On Windows the desktop executable uses the GUI subsystem, so a hook run
/// through it may not keep the pipes an agent hands over. The `amx` launcher
/// next to it uses the console subsystem and forwards the arguments and the
/// standard handles unchanged, so hooks prefer it when it is installed.
fn console_launcher(executable: &Path, windows: bool) -> Option<PathBuf> {
    if !windows {
        return None;
    }
    let launcher = executable.with_file_name("amx.exe");
    launcher.is_file().then_some(launcher)
}

/// Look the machine up once. `None` means there is no usable state directory,
/// so panes get nothing and the workspace stays out of the way.
pub(super) fn discover(facts: &HostFacts) -> Option<InstanceEnvironment> {
    let Some(spool) = facts
        .spool_dir()
        .and_then(|dir| dir.to_str().map(str::to_owned))
    else {
        tracing::warn!("agent workspace is enabled but has no usable state directory");
        return None;
    };
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_nanos());
    let cli = std::env::current_exe()
        .ok()
        .and_then(|exe| console_launcher(&exe, cfg!(windows)))
        .and_then(|path| path.to_str().map(str::to_owned));
    Some(InstanceEnvironment {
        instance: mint_instance_id(std::process::id(), nanos),
        spool,
        cli,
    })
}

/// The variables for one pane, or `None` if they cannot be expressed within the
/// host's limits (an unusually long state path, for example).
pub(super) fn pane_environment(
    instance: &InstanceEnvironment,
    settings: Settings,
    route_id: usize,
) -> Option<PaneEnvironment> {
    let mut variables = vec![
        (SPOOL_ENV, instance.spool.clone()),
        (PANE_ENV, format!("{}-{route_id}", instance.instance)),
        (ON_ERROR_ENV, settings.on_error.variable_value().to_owned()),
        (
            CHECKPOINTS_ENV,
            if settings.checkpoints { "on" } else { "off" }.to_owned(),
        ),
    ];
    if let Some(cli) = &instance.cli {
        variables.push((CLI_ENV, cli.clone()));
    }
    let variables: Result<Vec<_>, _> = variables
        .into_iter()
        .map(|(name, value)| PaneVariable::new(name, value))
        .collect();
    match variables.and_then(PaneEnvironment::new) {
        Ok(environment) => Some(environment),
        Err(error) => {
            tracing::warn!("agent workspace pane variables were refused: {error}");
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hook::ErrorMode;

    fn instance() -> InstanceEnvironment {
        InstanceEnvironment {
            instance: "a1b2".to_owned(),
            spool: "/state/agents/spool".to_owned(),
            cli: None,
        }
    }

    fn lookup<'a>(environment: &'a PaneEnvironment, name: &str) -> Option<&'a str> {
        environment
            .variables()
            .iter()
            .find(|variable| variable.name() == name)
            .map(PaneVariable::value)
    }

    #[test]
    fn instance_ids_are_file_safe_and_differ_by_process_and_time() {
        let first = mint_instance_id(4242, 1_700_000_000_123_456_789);
        let second = mint_instance_id(4243, 1_700_000_000_123_456_789);
        let later = mint_instance_id(4242, 1_700_000_001_123_456_789);
        assert_ne!(first, second);
        assert_ne!(first, later);
        let pane = format!("{first}-17");
        assert!(crate::agent::PaneId::new(&pane).is_ok());
        assert_eq!(crate::agent::PaneId::new(pane).unwrap().instance(), first);
    }

    #[test]
    fn pane_variables_name_the_pane_and_the_error_mode() {
        let defer =
            pane_environment(&instance(), Settings::default(), 7).expect("variables");
        assert_eq!(lookup(&defer, PANE_ENV), Some("a1b2-7"));
        assert_eq!(lookup(&defer, ON_ERROR_ENV), Some("defer"));
        assert_eq!(lookup(&defer, SPOOL_ENV), Some("/state/agents/spool"));
        assert_eq!(lookup(&defer, CLI_ENV), None);
        let deny = pane_environment(
            &instance(),
            Settings {
                enabled: true,
                on_error: ErrorMode::Deny,
                checkpoints: false,
                cards: false,
            },
            7,
        )
        .expect("variables");
        assert_eq!(lookup(&deny, ON_ERROR_ENV), Some("deny"));
        assert_eq!(lookup(&defer, CHECKPOINTS_ENV), Some("on"));
        assert_eq!(lookup(&deny, CHECKPOINTS_ENV), Some("off"));
    }

    #[test]
    fn a_pane_of_this_instance_names_its_agent() {
        let directory = tempfile::tempdir().unwrap();
        let mut here = instance();
        here.spool = directory.path().to_str().unwrap().to_owned();
        assert_eq!(here.agent_in_pane(7), None);
        Spool::new(directory.path())
            .note_agent(&PaneId::new("a1b2-7").unwrap(), AgentKind::Codex)
            .unwrap();
        assert_eq!(here.agent_in_pane(7), Some(AgentKind::Codex));
        assert_eq!(here.agent_in_pane(8), None);
    }

    #[test]
    fn the_console_launcher_is_used_only_on_windows_and_only_when_installed() {
        let directory = tempfile::tempdir().unwrap();
        let executable = directory.path().join("automexia.exe");
        assert_eq!(console_launcher(&executable, true), None, "not installed");
        std::fs::write(directory.path().join("amx.exe"), b"").unwrap();
        assert_eq!(
            console_launcher(&executable, true),
            Some(directory.path().join("amx.exe"))
        );
        assert_eq!(console_launcher(&executable, false), None, "not Windows");
        let mut with_cli = instance();
        with_cli.cli = Some("C:\\Automexia\\amx.exe".to_owned());
        let environment =
            pane_environment(&with_cli, Settings::default(), 1).expect("variables");
        assert_eq!(
            lookup(&environment, CLI_ENV),
            Some("C:\\Automexia\\amx.exe")
        );
    }

    #[test]
    fn a_state_path_the_host_cannot_carry_gives_the_pane_nothing() {
        let mut huge = instance();
        huge.spool = "x"
            .repeat(automexia_extension_api::integration::MAX_VARIABLE_VALUE_BYTES + 1);
        assert!(pane_environment(&huge, Settings::default(), 1).is_none());
    }

    #[test]
    fn the_declared_variables_are_valid_and_split_assigned_from_user_owned() {
        use automexia_extension_api::integration::{
            validate_owned_variables, VariableRole,
        };
        validate_owned_variables(OWNED_VARIABLES).expect("valid declaration");
        let assigned: Vec<_> = OWNED_VARIABLES
            .iter()
            .filter(|variable| variable.role() == VariableRole::Assigned)
            .map(OwnedVariable::name)
            .collect();
        assert_eq!(
            assigned,
            [SPOOL_ENV, PANE_ENV, ON_ERROR_ENV, CHECKPOINTS_ENV, CLI_ENV]
        );
        let switches: Vec<_> = OWNED_VARIABLES
            .iter()
            .filter(|variable| variable.role() == VariableRole::UserSwitch)
            .map(OwnedVariable::name)
            .collect();
        assert_eq!(switches, [DEBUG_ENV], "the debug switch is never cleared");
    }

    #[test]
    fn paths_are_converted_across_wsl_and_everything_else_is_copied() {
        let flag = |name: &str| {
            OWNED_VARIABLES
                .iter()
                .find(|variable| variable.name() == name)
                .and_then(|variable| variable.wsl().flag())
        };
        assert_eq!(flag(SPOOL_ENV), Some("/p"));
        assert_eq!(flag(CLI_ENV), Some("/p"));
        assert_eq!(flag(PANE_ENV), Some(""));
        assert_eq!(flag(ON_ERROR_ENV), Some(""));
        assert_eq!(flag(DEBUG_ENV), Some(""));
        for variable in OWNED_VARIABLES {
            assert!(
                !variable.wsl().flag().unwrap_or_default().ends_with("/u"),
                "a /u flag would stop {} reaching a Windows hook started from WSL",
                variable.name()
            );
        }
    }
}
