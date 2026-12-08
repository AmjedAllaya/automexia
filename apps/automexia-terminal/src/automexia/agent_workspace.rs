//! Application seam for the agent workspace.
//!
//! The `automexia-agent-workspace` crate owns the behavior: agent detection,
//! approval rules, the audit log and the board. This module owns what only the
//! application knows: where that state lives, the identity given to each
//! terminal pane, the environment a pane receives, and the `automexia agent`
//! command line.
//!
//! Nothing here runs on the input, PTY or renderer paths. A new pane receives a
//! handful of environment variables when it is created. Everything else happens
//! in separate processes (the hook an agent starts, the board a user opens)
//! that talk through the spool directory.

mod command;
mod tools;

pub use command::{execute, Command};
pub use tools::default_managed_dir;

use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::{SystemTime, UNIX_EPOCH};

use automexia_agent_workspace::installer::CLI_ENV;
use rio_backend::config::agents::{AgentErrorMode, Agents};
use rio_backend::config::product;

/// The spool directory a pane's hooks write requests to.
pub const SPOOL_ENV: &str = "AUTOMEXIA_AGENT_SPOOL";
/// The pane's identity: `<instance>-<route>`.
pub const PANE_ENV: &str = "AUTOMEXIA_AGENT_PANE";
/// `defer` or `deny`: what a hook does when Automexia cannot be asked.
pub const ON_ERROR_ENV: &str = "AUTOMEXIA_AGENT_ON_ERROR";
/// Set by the user to make hooks explain on stderr why they stayed silent.
pub const DEBUG_ENV: &str = "AUTOMEXIA_AGENT_DEBUG";

/// Variables Automexia sets itself. A copy inherited from an outer pane would
/// make an inner Automexia report to the wrong place, so startup clears them.
const OWNED_ENV: [&str; 4] = [SPOOL_ENV, PANE_ENV, ON_ERROR_ENV, CLI_ENV];

/// What the other side of WSL interop must receive, with the flags `WSLENV`
/// uses. `/p` converts a path between Windows and Linux form in both
/// directions; a plain name is copied as it is.
fn wslenv_entries() -> [String; 5] {
    [
        format!("{SPOOL_ENV}/p"),
        format!("{CLI_ENV}/p"),
        PANE_ENV.to_owned(),
        ON_ERROR_ENV.to_owned(),
        DEBUG_ENV.to_owned(),
    ]
}

// ---------------------------------------------------------------------------
// Where things live
// ---------------------------------------------------------------------------

/// The directory that holds the spool and the audit log.
///
/// A configuration home chosen with `AUTOMEXIA_CONFIG_HOME` keeps everything
/// together under it, which makes a portable or test installation
/// self-contained. Otherwise the state directory of the platform is used
/// (`XDG_STATE_HOME` on Linux), or the local data directory where the platform
/// has no state directory. On Linux this keeps logs and runtime files out of
/// `~/.config`, which dotfile managers often track.
pub fn resolve_state_root(
    config_home: Option<PathBuf>,
    state: Option<PathBuf>,
    data_local: Option<PathBuf>,
) -> Option<PathBuf> {
    if let Some(home) = config_home {
        return Some(home.join("agents"));
    }
    state
        .or(data_local)
        .map(|base| base.join(product_subdirectory()).join("agents"))
}

#[cfg(target_os = "windows")]
fn product_subdirectory() -> PathBuf {
    PathBuf::from("Automexia").join("Terminal")
}

#[cfg(target_os = "macos")]
fn product_subdirectory() -> PathBuf {
    PathBuf::from(product::APPLICATION_ID)
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
fn product_subdirectory() -> PathBuf {
    PathBuf::from(product::EXECUTABLE_NAME)
}

fn state_root() -> Option<PathBuf> {
    let config_home = std::env::var_os(product::CONFIG_HOME_ENV)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from);
    resolve_state_root(config_home, dirs::state_dir(), dirs::data_local_dir())
}

/// The directory hook processes and the board exchange files through.
pub fn spool_dir() -> Option<PathBuf> {
    state_root().map(|root| root.join("spool"))
}

/// The append-only audit log of what agents ran.
pub fn audit_path() -> Option<PathBuf> {
    state_root().map(|root| root.join("audit").join("audit.jsonl"))
}

/// The rule file the user edits, next to the rest of the configuration.
pub fn rules_path() -> Option<PathBuf> {
    product::try_config_dir_path().map(|dir| dir.join("agents").join("rules.toml"))
}

// ---------------------------------------------------------------------------
// Pane environment
// ---------------------------------------------------------------------------

/// The facts every pane of this running instance shares.
#[derive(Clone, Debug, Eq, PartialEq)]
struct InstanceEnvironment {
    /// Names this Automexia process, so panes of two instances never collide.
    instance: String,
    spool: String,
    /// The console entry point for hooks, when it differs from the desktop
    /// executable.
    cli: Option<String>,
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

fn instance_environment() -> Option<&'static InstanceEnvironment> {
    static INSTANCE: OnceLock<Option<InstanceEnvironment>> = OnceLock::new();
    INSTANCE
        .get_or_init(|| {
            let Some(spool) = spool_dir().and_then(|dir| dir.to_str().map(str::to_owned))
            else {
                tracing::warn!(
                    "agent workspace is enabled but has no usable state directory"
                );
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
        })
        .as_ref()
}

fn pane_variables(
    instance: &InstanceEnvironment,
    settings: &Agents,
    route_id: usize,
) -> Vec<(&'static str, String)> {
    let mut variables = vec![
        (SPOOL_ENV, instance.spool.clone()),
        (PANE_ENV, format!("{}-{route_id}", instance.instance)),
        (
            ON_ERROR_ENV,
            match settings.on_error {
                AgentErrorMode::Defer => "defer",
                AgentErrorMode::Deny => "deny",
            }
            .to_owned(),
        ),
    ];
    if let Some(cli) = &instance.cli {
        variables.push((CLI_ENV, cli.clone()));
    }
    variables
}

fn same_name(left: &str, right: &str, case_insensitive: bool) -> bool {
    if case_insensitive {
        left.eq_ignore_ascii_case(right)
    } else {
        left == right
    }
}

/// `WSLENV` with `entries` added and any earlier entry of the same name
/// replaced, so repeated calls never grow the list.
pub fn merge_wslenv(existing: &str, entries: &[String]) -> String {
    let name_of = |entry: &str| entry.split('/').next().unwrap_or_default().to_owned();
    let mut merged: Vec<String> = existing
        .split(':')
        .filter(|part| !part.is_empty())
        .filter(|part| {
            let name = name_of(part);
            !entries
                .iter()
                .any(|entry| name_of(entry).eq_ignore_ascii_case(&name))
        })
        .map(str::to_owned)
        .collect();
    merged.extend(entries.iter().cloned());
    merged.join(":")
}

/// Set `name` in a launch environment, replacing any earlier value.
fn set_variable(
    environment: &mut Vec<(String, String)>,
    name: &str,
    value: String,
    case_insensitive: bool,
) {
    environment.retain(|(existing, _)| !same_name(existing, name, case_insensitive));
    environment.push((name.to_owned(), value));
}

/// Add `variables` to a launch environment. On Windows the variables are also
/// listed in `WSLENV`, so a WSL distribution (and a Windows program that WSL
/// starts) receives them with the paths converted.
fn apply_variables(
    environment: &mut Vec<(String, String)>,
    variables: &[(&'static str, String)],
    process_wslenv: Option<&str>,
    windows: bool,
) {
    for (name, value) in variables {
        set_variable(environment, name, value.clone(), windows);
    }
    if windows {
        let base = environment
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case("WSLENV"))
            .map(|(_, value)| value.as_str())
            .or(process_wslenv)
            .unwrap_or_default();
        let merged = merge_wslenv(base, &wslenv_entries());
        set_variable(environment, "WSLENV", merged, true);
    }
}

/// Give a new pane what an agent's hook needs to find this Automexia.
///
/// Does nothing unless the user turned the workspace on, so a default
/// installation changes no pane. Called while a pane is created; it reads
/// cached values and touches no file.
pub fn prepare_pane_environment(
    settings: &Agents,
    route_id: usize,
    environment: &mut Vec<(String, String)>,
) {
    if !settings.enabled {
        return;
    }
    let Some(instance) = instance_environment() else {
        return;
    };
    let variables = pane_variables(instance, settings, route_id);
    apply_variables(
        environment,
        &variables,
        std::env::var("WSLENV").ok().as_deref(),
        cfg!(windows),
    );
}

/// Forget workspace variables inherited from an outer Automexia pane.
///
/// Called once at startup, before any other thread reads the environment.
pub fn clear_inherited_environment() {
    for name in OWNED_ENV {
        std::env::remove_var(name);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn instance() -> InstanceEnvironment {
        InstanceEnvironment {
            instance: "a1b2".to_owned(),
            spool: "/state/agents/spool".to_owned(),
            cli: None,
        }
    }

    fn lookup<'a>(environment: &'a [(String, String)], name: &str) -> Option<&'a str> {
        environment
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }

    #[test]
    fn a_configuration_home_keeps_all_state_inside_it() {
        let root = resolve_state_root(
            Some(PathBuf::from("/portable")),
            Some(PathBuf::from("/state")),
            Some(PathBuf::from("/data")),
        )
        .unwrap();
        assert_eq!(root, PathBuf::from("/portable").join("agents"));
    }

    #[test]
    fn the_platform_state_directory_is_preferred_over_local_data() {
        let state = resolve_state_root(
            None,
            Some(PathBuf::from("/state")),
            Some(PathBuf::from("/data")),
        )
        .unwrap();
        assert!(state.starts_with("/state") && state.ends_with("agents"));
        let data = resolve_state_root(None, None, Some(PathBuf::from("/data"))).unwrap();
        assert!(data.starts_with("/data") && data.ends_with("agents"));
    }

    #[test]
    fn a_machine_without_any_data_directory_has_no_state_root() {
        assert_eq!(resolve_state_root(None, None, None), None);
    }

    #[test]
    fn instance_ids_are_file_safe_and_differ_by_process_and_time() {
        let first = mint_instance_id(4242, 1_700_000_000_123_456_789);
        let second = mint_instance_id(4243, 1_700_000_000_123_456_789);
        let later = mint_instance_id(4242, 1_700_000_001_123_456_789);
        assert_ne!(first, second);
        assert_ne!(first, later);
        let pane = format!("{first}-17");
        assert!(automexia_agent_workspace::agent::PaneId::new(&pane).is_ok());
        assert_eq!(
            automexia_agent_workspace::agent::PaneId::new(pane)
                .unwrap()
                .instance(),
            first
        );
    }

    #[test]
    fn pane_variables_name_the_pane_and_the_error_mode() {
        let defer = pane_variables(&instance(), &Agents::default(), 7);
        assert!(defer.contains(&(PANE_ENV, "a1b2-7".to_owned())));
        assert!(defer.contains(&(ON_ERROR_ENV, "defer".to_owned())));
        assert!(defer.contains(&(SPOOL_ENV, "/state/agents/spool".to_owned())));
        assert!(!defer.iter().any(|(name, _)| *name == CLI_ENV));
        let deny = pane_variables(
            &instance(),
            &Agents {
                enabled: true,
                on_error: AgentErrorMode::Deny,
            },
            7,
        );
        assert!(deny.contains(&(ON_ERROR_ENV, "deny".to_owned())));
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
        assert!(pane_variables(&with_cli, &Agents::default(), 1)
            .contains(&(CLI_ENV, "C:\\Automexia\\amx.exe".to_owned())));
    }

    #[test]
    fn variables_replace_earlier_values_instead_of_duplicating_them() {
        let mut environment = vec![
            ("KEEP".to_owned(), "1".to_owned()),
            (PANE_ENV.to_owned(), "stale".to_owned()),
        ];
        let variables = pane_variables(&instance(), &Agents::default(), 3);
        apply_variables(&mut environment, &variables, None, false);
        apply_variables(&mut environment, &variables, None, false);
        assert_eq!(lookup(&environment, "KEEP"), Some("1"));
        assert_eq!(lookup(&environment, PANE_ENV), Some("a1b2-3"));
        assert_eq!(environment.iter().filter(|(k, _)| k == PANE_ENV).count(), 1);
        assert_eq!(
            lookup(&environment, "WSLENV"),
            None,
            "WSLENV is a Windows concern"
        );
    }

    #[test]
    fn names_match_without_regard_to_case_on_windows_only() {
        let mut windows = vec![("automexia_agent_pane".to_owned(), "old".to_owned())];
        set_variable(&mut windows, PANE_ENV, "new".to_owned(), true);
        assert_eq!(windows, vec![(PANE_ENV.to_owned(), "new".to_owned())]);
        let mut unix = vec![("automexia_agent_pane".to_owned(), "old".to_owned())];
        set_variable(&mut unix, PANE_ENV, "new".to_owned(), false);
        assert_eq!(unix.len(), 2);
    }

    #[test]
    fn wslenv_converts_the_spool_path_and_passes_the_rest() {
        let merged = merge_wslenv("", &wslenv_entries());
        let parts: Vec<_> = merged.split(':').collect();
        assert!(parts.contains(&"AUTOMEXIA_AGENT_SPOOL/p"));
        assert!(parts.contains(&"AUTOMEXIA_AGENT_CLI/p"));
        assert!(parts.contains(&"AUTOMEXIA_AGENT_PANE"));
        assert!(
            !parts.iter().any(|part| part.ends_with("/u")),
            "a /u flag would stop the variable reaching a Windows hook started from WSL"
        );
    }

    #[test]
    fn wslenv_keeps_what_the_user_set_and_never_grows_on_repeat() {
        let once = merge_wslenv("MYVAR/p:AUTOMEXIA_CLI/up", &wslenv_entries());
        assert!(once.starts_with("MYVAR/p:AUTOMEXIA_CLI/up:"));
        let twice = merge_wslenv(&once, &wslenv_entries());
        assert_eq!(once, twice);
        let replaced = merge_wslenv("automexia_agent_spool/l:X", &wslenv_entries());
        assert!(!replaced.contains("/l"));
        assert!(replaced.starts_with("X:"));
    }

    #[test]
    fn on_windows_the_pane_environment_also_carries_wslenv() {
        let variables = pane_variables(&instance(), &Agents::default(), 2);
        let mut inherited = Vec::new();
        apply_variables(&mut inherited, &variables, Some("EXISTING/p"), true);
        let wslenv = lookup(&inherited, "WSLENV").unwrap();
        assert!(wslenv.starts_with("EXISTING/p:"));
        assert!(wslenv.contains("AUTOMEXIA_AGENT_SPOOL/p"));
        // A value the user put in the configuration wins over the process one.
        let mut configured = vec![("WSLENV".to_owned(), "MINE".to_owned())];
        apply_variables(&mut configured, &variables, Some("EXISTING/p"), true);
        let wslenv = lookup(&configured, "WSLENV").unwrap();
        assert!(wslenv.starts_with("MINE:") && !wslenv.contains("EXISTING"));
    }

    #[test]
    fn a_disabled_workspace_changes_no_pane() {
        let mut environment = vec![("A".to_owned(), "1".to_owned())];
        prepare_pane_environment(&Agents::default(), 1, &mut environment);
        assert_eq!(environment, vec![("A".to_owned(), "1".to_owned())]);
    }
}
