//! Application-owned registry of the hosting points extensions can use.
//!
//! The extension API (`automexia_extension_api::integration`) says what an
//! extension may offer. This module is the one place that accepts those offers:
//! it validates the declared names, calls a provider only where the application
//! decides to, checks what comes back, and applies it to the launch
//! environment or the command line. An extension never edits either itself.
//!
//! Nothing here runs on the input, PTY, resize or render paths. A pane asks
//! for its extension variables once, while it is created, from data already in
//! memory.
//!
//! The registry is fixed when the process starts. [`registrations`] lists the
//! first-party extensions that offer a hosting point; an extension that is
//! switched off answers "nothing to add" itself instead of being removed.
//!
//! [`registrations`]: super::builtins::registrations

use std::collections::BTreeSet;
use std::ffi::OsString;
use std::sync::OnceLock;

use automexia_extension_api::decision::DecisionProvider;
use automexia_extension_api::integration::{
    validate_owned_variables, CommandProvider, CommandSurface, PaneContext,
    PaneEnvironmentProvider, VariableRole,
};
use automexia_extension_api::ContractError;

/// What one extension offers the host.
pub struct Registration {
    pub extension_id: &'static str,
    pub environment: Option<Box<dyn PaneEnvironmentProvider>>,
    pub command: Option<Box<dyn CommandProvider>>,
    pub decisions: Option<Box<dyn DecisionProvider>>,
}

/// Why a registration was refused. The registry is built from first-party
/// code, so a refusal is a defect that tests catch rather than a runtime event.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RegistrationError {
    EmptyIdentity,
    DuplicateExtension(&'static str),
    DuplicateVariable(&'static str),
    DuplicateCommand(&'static str),
    Contract(ContractError),
}

impl From<ContractError> for RegistrationError {
    fn from(error: ContractError) -> Self {
        Self::Contract(error)
    }
}

impl std::fmt::Display for RegistrationError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::EmptyIdentity => write!(formatter, "an extension has no identity"),
            Self::DuplicateExtension(id) => {
                write!(formatter, "extension {id} is registered twice")
            }
            Self::DuplicateVariable(name) => {
                write!(formatter, "variable {name} is owned by two extensions")
            }
            Self::DuplicateCommand(name) => {
                write!(formatter, "command {name} is served by two extensions")
            }
            Self::Contract(error) => write!(formatter, "{error}"),
        }
    }
}

impl std::error::Error for RegistrationError {}

/// The validated registry.
pub struct ExtensionHost {
    entries: Vec<Registration>,
}

impl ExtensionHost {
    /// Validate and keep `registrations`. Names must be well formed and no
    /// variable or command may belong to two extensions.
    pub fn new(registrations: Vec<Registration>) -> Result<Self, RegistrationError> {
        let mut identities = BTreeSet::new();
        let mut variables = BTreeSet::new();
        let mut commands = BTreeSet::new();
        for registration in &registrations {
            if registration.extension_id.is_empty() {
                return Err(RegistrationError::EmptyIdentity);
            }
            if !identities.insert(registration.extension_id) {
                return Err(RegistrationError::DuplicateExtension(
                    registration.extension_id,
                ));
            }
            if let Some(environment) = &registration.environment {
                let owned = environment.owned_variables();
                validate_owned_variables(owned)?;
                for variable in owned {
                    if !variables.insert(variable.name()) {
                        return Err(RegistrationError::DuplicateVariable(
                            variable.name(),
                        ));
                    }
                }
            }
            if let Some(command) = &registration.command {
                let surface = command.surface();
                surface.validate()?;
                if !commands.insert(surface.name) {
                    return Err(RegistrationError::DuplicateCommand(surface.name));
                }
            }
        }
        Ok(Self {
            entries: registrations,
        })
    }

    /// The names of the variables the extensions set for each pane.
    pub fn assigned_variable_names(&self) -> impl Iterator<Item = &'static str> + '_ {
        self.entries
            .iter()
            .filter_map(|entry| entry.environment.as_deref())
            .flat_map(|provider| provider.owned_variables().iter())
            .filter(|variable| variable.role() == VariableRole::Assigned)
            .map(|variable| variable.name())
    }

    /// Forget variables inherited from an outer Automexia pane, so an inner
    /// instance never reports to the wrong place. Call once at startup, before
    /// any other thread reads the environment.
    pub fn clear_inherited_environment(&self) {
        for name in self.assigned_variable_names() {
            std::env::remove_var(name);
        }
    }

    /// The commands extensions serve, for help output.
    pub fn commands(&self) -> impl Iterator<Item = CommandSurface> + '_ {
        self.entries
            .iter()
            .filter_map(|entry| entry.command.as_deref())
            .map(|provider| provider.surface())
    }

    /// The extensions that ask the person questions, in registration order.
    /// The position of each is stable for the life of the process.
    pub fn decision_providers(&self) -> impl Iterator<Item = &dyn DecisionProvider> + '_ {
        self.entries
            .iter()
            .filter_map(|entry| entry.decisions.as_deref())
    }

    /// Commands whose name is also in `reserved`, normally the core command
    /// names. A registry must return none.
    pub fn conflicts_with<'a>(
        &self,
        reserved: impl IntoIterator<Item = &'a str>,
    ) -> Vec<&'static str> {
        let reserved: BTreeSet<&str> = reserved.into_iter().collect();
        self.commands()
            .map(|surface| surface.name)
            .filter(|name| reserved.contains(name))
            .collect()
    }

    /// Serve the command named by the first argument after the program name,
    /// before the core parser sees any option. `None` means no extension owns
    /// that word, and the caller carries on as usual.
    pub fn dispatch_command(&self, arguments: &[OsString]) -> Option<i32> {
        let name = arguments.get(1)?.to_str()?;
        let provider = self
            .entries
            .iter()
            .filter_map(|entry| entry.command.as_deref())
            .find(|provider| provider.surface().name == name)?;
        Some(provider.run(arguments[2..].to_vec()))
    }

    /// Add what each extension asks for to the environment of a new pane.
    ///
    /// Only variables the extension declared as assigned are accepted; anything
    /// else is ignored with a warning. On Windows the extension's forwarded
    /// names are also added to `WSLENV`, so a WSL distribution started from the
    /// pane receives them with paths converted.
    pub fn apply_pane_environment(
        &self,
        route_id: usize,
        environment: &mut Vec<(String, String)>,
        process_wslenv: Option<&str>,
        windows: bool,
    ) {
        for entry in &self.entries {
            let Some(provider) = entry.environment.as_deref() else {
                continue;
            };
            let Some(offer) = provider.pane_environment(PaneContext { route_id }) else {
                continue;
            };
            let owned = provider.owned_variables();
            let mut applied = false;
            for variable in offer.variables() {
                let declared = owned.iter().any(|owned| {
                    owned.role() == VariableRole::Assigned
                        && owned.name() == variable.name()
                });
                if !declared {
                    tracing::warn!(
                        extension = entry.extension_id,
                        "an extension offered a variable it did not declare; ignored"
                    );
                    continue;
                }
                set_variable(
                    environment,
                    variable.name(),
                    variable.value().to_owned(),
                    windows,
                );
                applied = true;
            }
            if applied && windows {
                let forwarded: Vec<String> = owned
                    .iter()
                    .filter_map(|owned| {
                        owned
                            .wsl()
                            .flag()
                            .map(|flag| format!("{}{flag}", owned.name()))
                    })
                    .collect();
                if !forwarded.is_empty() {
                    let base = environment
                        .iter()
                        .find(|(name, _)| name.eq_ignore_ascii_case("WSLENV"))
                        .map(|(_, value)| value.as_str())
                        .or(process_wslenv)
                        .unwrap_or_default();
                    let merged = merge_wslenv(base, &forwarded);
                    set_variable(environment, "WSLENV", merged, true);
                }
            }
        }
    }
}

fn same_name(left: &str, right: &str, case_insensitive: bool) -> bool {
    if case_insensitive {
        left.eq_ignore_ascii_case(right)
    } else {
        left == right
    }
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

/// The process-wide registry of first-party extensions.
pub fn host() -> &'static ExtensionHost {
    static HOST: OnceLock<ExtensionHost> = OnceLock::new();
    HOST.get_or_init(|| {
        ExtensionHost::new(super::builtins::registrations()).unwrap_or_else(|error| {
            // The registry is first-party code checked by tests. If it is ever
            // wrong, the terminal still starts without extension hosting.
            tracing::error!("extension hosting is unavailable: {error}");
            ExtensionHost {
                entries: Vec::new(),
            }
        })
    })
}

#[cfg(test)]
#[path = "extension_host_tests.rs"]
mod tests;
