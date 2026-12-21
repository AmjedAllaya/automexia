//! What the extension needs to know about the application that hosts it, and
//! where its files live as a result.
//!
//! The library layers of this crate never look at the machine. This layer does,
//! but only through the facts the application hands over, so the extension
//! names no other part of Automexia and a test can supply any machine it likes.

use std::path::PathBuf;

use super::configuration::{settings_from_table, TABLE};
use super::settings::Settings;

/// Facts about the host application and its configuration.
///
/// The functions are called from the command line and, for
/// [`config_dir`](Self::config_dir), at most once per command. None of them is
/// called while a pane is being created.
#[derive(Clone, Copy, Debug)]
pub struct HostFacts {
    /// The environment variable that moves the whole configuration home, which
    /// makes a portable or test installation self-contained.
    pub config_home_env: &'static str,
    /// The reverse-DNS application identity (the macOS folder name).
    pub application_id: &'static str,
    /// The command name of the application (the Linux folder name).
    pub executable_name: &'static str,
    /// The directory the application keeps its configuration in, if the
    /// machine has one.
    pub config_dir: fn() -> Option<PathBuf>,
    /// The width of the destination terminal in columns, for readable output.
    pub terminal_width: fn() -> usize,
    /// The table of the configuration file called `name`: `Ok(None)` when the
    /// file has no such table or there is no file, and an explanation when the
    /// configuration exists but cannot be read. The extension validates the table itself.
    pub configuration_table: fn(&str) -> Result<Option<toml::Table>, String>,
    /// The person's explicit choice to turn the extension on (`Some(true)`) or
    /// off (`Some(false)`) from the host's extension list, or `None` when they
    /// never made one. It is read from the host's own extension state and
    /// never changes how a pane is created.
    pub extension_switch: fn() -> Option<bool>,
    /// Wrap the help text clap produced for the destination terminal.
    pub present_help: fn(&str) -> String,
}

impl HostFacts {
    /// The directory that holds the spool and the audit log.
    ///
    /// A configuration home chosen with the host's configuration-home variable
    /// keeps everything together under it. Otherwise the state directory of the
    /// platform is used (`XDG_STATE_HOME` on Linux), or the local data
    /// directory where the platform has no state directory. On Linux this keeps
    /// logs and runtime files out of `~/.config`, which dotfile managers often
    /// track.
    pub fn state_root(&self) -> Option<PathBuf> {
        let config_home = std::env::var_os(self.config_home_env)
            .filter(|value| !value.is_empty())
            .map(PathBuf::from);
        resolve_state_root(
            config_home,
            dirs::state_dir(),
            dirs::data_local_dir(),
            &product_subdirectory(self.application_id, self.executable_name),
        )
    }

    /// What the configuration file says about the workspace. The host only
    /// supplies the table; the extension's own schema decides what it means,
    /// and a table that does not fit is reported with the reason.
    pub fn configured_settings(&self) -> Result<Settings, String> {
        let table = (self.configuration_table)(TABLE)?;
        settings_from_table(table.as_ref()).map_err(|error| error.to_string())
    }

    /// The settings the workspace runs with: what the configuration says, with
    /// the person's explicit extension switch applied. A table that cannot be
    /// read is reported and leaves the workspace off, whatever the switch says.
    pub fn effective_settings(&self) -> Result<Settings, String> {
        self.configured_settings()
            .map(|settings| settings.with_switch((self.extension_switch)()))
    }

    /// The directory hook processes and the board exchange files through.
    pub fn spool_dir(&self) -> Option<PathBuf> {
        self.state_root().map(|root| root.join("spool"))
    }

    /// The append-only audit log of what agents ran.
    pub fn audit_path(&self) -> Option<PathBuf> {
        self.state_root()
            .map(|root| root.join("audit").join("audit.jsonl"))
    }

    /// The rule file the user edits, next to the rest of the configuration.
    pub fn rules_path(&self) -> Option<PathBuf> {
        (self.config_dir)().map(|dir| dir.join("agents").join("rules.toml"))
    }

    /// The folder a managed policy is read from unless a command says
    /// otherwise. Administrators put policy here; a person's own configuration
    /// never does.
    pub fn default_managed_dir(&self) -> Option<PathBuf> {
        let os = if cfg!(windows) {
            ManagedOs::Windows
        } else if cfg!(target_os = "macos") {
            ManagedOs::MacOs
        } else {
            ManagedOs::Other
        };
        managed_dir_for(
            os,
            std::env::var_os("ProgramData").map(PathBuf::from),
            self.application_id,
            self.executable_name,
        )
    }
}

/// The state root for the given directories.
pub(super) fn resolve_state_root(
    config_home: Option<PathBuf>,
    state: Option<PathBuf>,
    data_local: Option<PathBuf>,
    product_subdirectory: &std::path::Path,
) -> Option<PathBuf> {
    if let Some(home) = config_home {
        return Some(home.join("agents"));
    }
    state
        .or(data_local)
        .map(|base| base.join(product_subdirectory).join("agents"))
}

fn product_subdirectory(application_id: &str, executable_name: &str) -> PathBuf {
    if cfg!(target_os = "windows") {
        PathBuf::from("Automexia").join("Terminal")
    } else if cfg!(target_os = "macos") {
        PathBuf::from(application_id)
    } else {
        PathBuf::from(executable_name)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum ManagedOs {
    Windows,
    MacOs,
    Other,
}

pub(super) fn managed_dir_for(
    os: ManagedOs,
    program_data: Option<PathBuf>,
    application_id: &str,
    executable_name: &str,
) -> Option<PathBuf> {
    match os {
        ManagedOs::Windows => program_data
            .map(|base| base.join("Automexia").join("Terminal").join("agents")),
        ManagedOs::MacOs => Some(
            PathBuf::from("/Library/Application Support")
                .join(application_id)
                .join("agents"),
        ),
        ManagedOs::Other => {
            Some(PathBuf::from("/etc").join(executable_name).join("agents"))
        }
    }
}

#[cfg(test)]
pub(super) mod test_support {
    use super::*;

    /// A host that names itself and has no configuration.
    pub(crate) fn facts() -> HostFacts {
        HostFacts {
            config_home_env: "AUTOMEXIA_TEST_CONFIG_HOME_UNSET",
            application_id: "example.TestTerminal",
            executable_name: "testterm",
            config_dir: || None,
            terminal_width: || 80,
            configuration_table: |_| Ok(None),
            extension_switch: || None,
            present_help: |text| text.to_owned(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn a_configuration_home_keeps_all_state_inside_it() {
        let root = resolve_state_root(
            Some(PathBuf::from("/portable")),
            Some(PathBuf::from("/state")),
            Some(PathBuf::from("/data")),
            Path::new("product"),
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
            Path::new("product"),
        )
        .unwrap();
        assert_eq!(state, PathBuf::from("/state/product/agents"));
        let data = resolve_state_root(
            None,
            None,
            Some(PathBuf::from("/data")),
            Path::new("product"),
        )
        .unwrap();
        assert_eq!(data, PathBuf::from("/data/product/agents"));
    }

    #[test]
    fn a_machine_without_any_data_directory_has_no_state_root() {
        assert_eq!(
            resolve_state_root(None, None, None, Path::new("product")),
            None
        );
    }

    #[test]
    fn the_product_folder_comes_from_the_host_not_from_this_crate() {
        let folder = product_subdirectory("example.TestTerminal", "testterm");
        if cfg!(target_os = "windows") {
            assert_eq!(folder, PathBuf::from("Automexia").join("Terminal"));
        } else if cfg!(target_os = "macos") {
            assert_eq!(folder, PathBuf::from("example.TestTerminal"));
        } else {
            assert_eq!(folder, PathBuf::from("testterm"));
        }
    }

    #[test]
    fn an_explicit_switch_beats_the_configuration_but_not_an_unreadable_table() {
        let mut facts = test_support::facts();
        facts.configuration_table =
            |_| Ok(Some(toml::from_str("enabled = true").unwrap()));
        assert!(
            facts.effective_settings().unwrap().enabled,
            "with no switch the configuration decides"
        );
        facts.extension_switch = || Some(false);
        assert!(!facts.effective_settings().unwrap().enabled);
        assert!(
            facts.configured_settings().unwrap().enabled,
            "the table itself is unchanged by the switch"
        );
        facts.configuration_table = |_| Ok(Some(toml::from_str("surprise = 1").unwrap()));
        facts.extension_switch = || Some(true);
        assert!(
            facts.effective_settings().is_err(),
            "a table that does not fit is reported, not overridden"
        );
    }

    #[test]
    fn the_rule_file_sits_in_the_hosts_configuration_directory() {
        let mut facts = test_support::facts();
        assert_eq!(facts.rules_path(), None, "no configuration directory");
        facts.config_dir = || Some(PathBuf::from("/config"));
        assert_eq!(
            facts.rules_path(),
            Some(PathBuf::from("/config/agents/rules.toml"))
        );
    }

    #[test]
    fn the_managed_folder_follows_each_platforms_convention() {
        assert_eq!(
            managed_dir_for(
                ManagedOs::Windows,
                Some(PathBuf::from("C:\\ProgramData")),
                "app.id",
                "tool"
            ),
            Some(
                PathBuf::from("C:\\ProgramData")
                    .join("Automexia")
                    .join("Terminal")
                    .join("agents")
            )
        );
        assert_eq!(
            managed_dir_for(ManagedOs::Windows, None, "app.id", "tool"),
            None,
            "Windows without ProgramData has no system-wide folder"
        );
        assert_eq!(
            managed_dir_for(ManagedOs::MacOs, None, "app.id", "tool"),
            Some(PathBuf::from("/Library/Application Support/app.id/agents"))
        );
        assert_eq!(
            managed_dir_for(ManagedOs::Other, None, "app.id", "tool"),
            Some(PathBuf::from("/etc/tool/agents"))
        );
    }
}
