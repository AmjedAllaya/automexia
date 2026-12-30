//! How the extension connects to the application that hosts it.
//!
//! The library modules of this crate decide things (what an agent asked for,
//! what a rule means, whether a log is intact) and never look at the machine.
//! This module is the one layer that does, and it does so through
//! [`HostFacts`], so the extension names no other part of Automexia.
//!
//! It offers the application three things through the extension API:
//!
//! * a [`PaneEnvironmentProvider`]: a new pane receives a handful of
//!   `AUTOMEXIA_AGENT_*` variables when the user has turned the workspace on,
//!   so an agent started there can find this Automexia;
//! * a [`CommandProvider`]: the `automexia agent` command line, with its own
//!   parsing, help and exit codes;
//! * a [`DecisionProvider`]: waiting approvals as cards the window shows, so
//!   they can be answered without a board.
//!
//! Nothing here runs on the input, PTY or renderer paths. The hook an agent
//! starts and the board a user opens are separate processes that talk through
//! the spool directory; the window looks at it from a worker thread.
//!
//! The application publishes the user's [`Settings`] into a [`SettingsHandle`]
//! and the extension reads the latest value from memory.
//!
//! [`PaneEnvironmentProvider`]: automexia_extension_api::integration::PaneEnvironmentProvider
//! [`CommandProvider`]: automexia_extension_api::integration::CommandProvider
//! [`DecisionProvider`]: automexia_extension_api::decision::DecisionProvider

mod cards;
mod checkpoints;
mod command;
mod configuration;
mod console;
mod environment;
mod facts;
mod past;
mod settings;
mod setup;
mod tools;

use std::ffi::OsString;
use std::sync::{Arc, OnceLock};

use automexia_extension_api::decision::DecisionProvider;
use automexia_extension_api::integration::{
    CommandProvider, CommandSurface, OwnedVariable, PaneContext, PaneEnvironment,
    PaneEnvironmentProvider,
};

pub use crate::hook::ErrorMode;
pub use configuration::{
    settings_from_table, settings_to_table, ConfigurationError, TABLE,
};
pub use console::serve_hook;
pub use facts::HostFacts;
pub use settings::{Settings, SettingsHandle};

use environment::InstanceEnvironment;

use crate::agent::AgentKind;

/// The extension as the application holds it.
///
/// Both providers share one state, so the machine is looked up once, by
/// whichever pane asks first.
#[derive(Clone)]
pub struct Integration {
    shared: Arc<Shared>,
}

struct Shared {
    facts: HostFacts,
    settings: SettingsHandle,
    instance: OnceLock<Option<InstanceEnvironment>>,
}

impl Integration {
    pub fn new(facts: HostFacts, settings: SettingsHandle) -> Self {
        Self {
            shared: Arc::new(Shared {
                facts,
                settings,
                instance: OnceLock::new(),
            }),
        }
    }

    /// The pane environment this extension offers.
    pub fn environment_provider(&self) -> Box<dyn PaneEnvironmentProvider> {
        Box::new(Environment(Arc::clone(&self.shared)))
    }

    /// The approvals this extension asks the window to show.
    pub fn decision_provider(&self) -> Box<dyn DecisionProvider> {
        Box::new(cards::Provider(Arc::clone(&self.shared)))
    }

    /// The `automexia agent` command this extension serves.
    pub fn command_provider(&self) -> Box<dyn CommandProvider> {
        Box::new(Commands(Arc::clone(&self.shared)))
    }

    /// The agent that said it works in the pane `route_id`, if any. Reads one
    /// small file, so it belongs to an explicit action, not to a frame.
    pub fn agent_in_pane(&self, route_id: usize) -> Option<AgentKind> {
        self.shared
            .instance
            .get()?
            .as_ref()?
            .agent_in_pane(route_id)
    }
}

struct Environment(Arc<Shared>);

impl PaneEnvironmentProvider for Environment {
    fn owned_variables(&self) -> &'static [OwnedVariable] {
        environment::OWNED_VARIABLES
    }

    /// Does nothing unless the user turned the workspace on, so a default
    /// installation changes no pane.
    fn pane_environment(&self, pane: PaneContext) -> Option<PaneEnvironment> {
        let settings = self.0.settings.get();
        if !settings.enabled {
            return None;
        }
        let instance = self
            .0
            .instance
            .get_or_init(|| environment::discover(&self.0.facts))
            .as_ref()?;
        environment::pane_environment(instance, settings, pane.route_id)
    }
}

struct Commands(Arc<Shared>);

impl CommandProvider for Commands {
    fn surface(&self) -> CommandSurface {
        CommandSurface {
            name: command::NAME,
            about: command::ABOUT,
        }
    }

    fn run(&self, arguments: Vec<OsString>) -> i32 {
        command::serve(&self.0.facts, arguments)
    }
}

#[cfg(test)]
mod tests {
    use super::facts::test_support::facts;
    use super::*;
    use automexia_extension_api::integration::{validate_owned_variables, VariableRole};

    fn pane(route_id: usize) -> PaneContext {
        PaneContext { route_id }
    }

    fn value(environment: &PaneEnvironment, name: &str) -> Option<String> {
        environment
            .variables()
            .iter()
            .find(|variable| variable.name() == name)
            .map(|variable| variable.value().to_owned())
    }

    #[test]
    fn a_default_installation_changes_no_pane() {
        let integration =
            Integration::new(facts(), SettingsHandle::new(Settings::default()));
        let provider = integration.environment_provider();
        assert!(provider.pane_environment(pane(1)).is_none());
    }

    #[test]
    fn turning_the_workspace_on_is_seen_by_the_next_pane_without_a_restart() {
        let settings = SettingsHandle::default();
        let integration = Integration::new(facts(), settings.clone());
        let provider = integration.environment_provider();
        assert!(provider.pane_environment(pane(1)).is_none());
        settings.publish(Settings {
            enabled: true,
            on_error: ErrorMode::Deny,
            ..Settings::default()
        });
        let environment = provider
            .pane_environment(pane(2))
            .expect("a pane after the switch");
        assert_eq!(
            value(&environment, "AUTOMEXIA_AGENT_ON_ERROR").as_deref(),
            Some("deny")
        );
        assert!(value(&environment, "AUTOMEXIA_AGENT_SPOOL").is_some());
        settings.publish(Settings::default());
        assert!(provider.pane_environment(pane(3)).is_none());
    }

    #[test]
    fn panes_of_one_instance_share_an_identity_and_differ_by_route() {
        let integration = Integration::new(
            facts(),
            SettingsHandle::new(Settings {
                enabled: true,
                on_error: ErrorMode::Defer,
                ..Settings::default()
            }),
        );
        let provider = integration.environment_provider();
        let first = provider.pane_environment(pane(1)).unwrap();
        let second = provider.pane_environment(pane(2)).unwrap();
        let first_pane = value(&first, "AUTOMEXIA_AGENT_PANE").unwrap();
        let second_pane = value(&second, "AUTOMEXIA_AGENT_PANE").unwrap();
        let (first_instance, first_route) = first_pane.rsplit_once('-').unwrap();
        let (second_instance, second_route) = second_pane.rsplit_once('-').unwrap();
        assert_eq!(first_instance, second_instance);
        assert_eq!((first_route, second_route), ("1", "2"));
        // A second handle on the same extension is the same instance.
        let again = integration
            .environment_provider()
            .pane_environment(pane(1))
            .unwrap();
        assert_eq!(value(&again, "AUTOMEXIA_AGENT_PANE").unwrap(), first_pane);
    }

    #[test]
    fn an_assigned_variable_is_never_the_users_switch() {
        let integration = Integration::new(facts(), SettingsHandle::default());
        let provider = integration.environment_provider();
        validate_owned_variables(provider.owned_variables()).unwrap();
        let offered = Integration::new(
            facts(),
            SettingsHandle::new(Settings {
                enabled: true,
                on_error: ErrorMode::Defer,
                ..Settings::default()
            }),
        )
        .environment_provider()
        .pane_environment(pane(1))
        .unwrap();
        for variable in offered.variables() {
            let declared = provider
                .owned_variables()
                .iter()
                .find(|owned| owned.name() == variable.name())
                .expect("every offered variable is declared");
            assert_eq!(declared.role(), VariableRole::Assigned);
        }
    }

    #[test]
    fn the_command_is_offered_under_its_own_name_with_a_description() {
        let integration = Integration::new(facts(), SettingsHandle::default());
        let surface = integration.command_provider().surface();
        assert_eq!(surface.name, "agent");
        assert!(surface.validate().is_ok());
        assert!(surface.about.contains("agents"));
    }
}
