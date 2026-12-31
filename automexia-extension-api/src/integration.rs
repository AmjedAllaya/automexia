//! Hosting points the application offers to a first-party extension.
//!
//! An extension implements one of these traits to *offer* data or an entry
//! point. The application owns every hot path, validates what it receives,
//! applies it and decides when to call: the extension never edits a launch
//! environment, a window or the command line itself. Nothing here names a
//! particular extension, and nothing here grants authority; a manifest and the
//! application's broker do that.
//!
//! Three points exist today:
//!
//! * [`PaneEnvironmentProvider`] lets an extension add a few environment
//!   variables to a new pane so a program started there can find the
//!   extension. The names are declared up front with [`OwnedVariable`].
//! * [`CommandProvider`] lets an extension serve one top-level command of the
//!   `automexia` executable, such as `automexia <name> ...`.
//! * [`DecisionProvider`](crate::decision::DecisionProvider) lets an extension
//!   ask the person a question that the application shows as a card with an
//!   Allow and a Deny button.
//!
//! Every value is bounded where it is constructed.

use std::collections::BTreeSet;
use std::ffi::OsString;

use crate::ContractError;

/// Environment variables an extension may own must start with this prefix, so
/// an extension can never set `PATH`, `LD_PRELOAD`, `SHELL` or similar.
pub const VARIABLE_NAMESPACE: &str = "AUTOMEXIA_";
/// Most variables one extension may declare or contribute to a pane.
pub const MAX_OWNED_VARIABLES: usize = 16;
/// Longest variable name, in bytes.
pub const MAX_VARIABLE_NAME_BYTES: usize = 64;
/// Longest variable value, in bytes.
pub const MAX_VARIABLE_VALUE_BYTES: usize = 4 * 1024;
/// Longest command name, in bytes.
pub const MAX_COMMAND_NAME_BYTES: usize = 32;
/// Longest one-line description of a command, in characters.
pub const MAX_COMMAND_ABOUT_CHARS: usize = 120;

/// What happens to a variable when a pane's shell is a Windows program that
/// starts a WSL distribution. It maps to the flags of the `WSLENV` variable.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WslForwarding {
    /// Not forwarded.
    Local,
    /// Copied unchanged.
    Copied,
    /// Copied with a path converted between Windows and Linux form.
    PathConverted,
}

impl WslForwarding {
    /// The `WSLENV` flag suffix for this mode, empty for a plain copy.
    pub const fn flag(self) -> Option<&'static str> {
        match self {
            Self::Local => None,
            Self::Copied => Some(""),
            Self::PathConverted => Some("/p"),
        }
    }
}

/// How the application treats a declared variable.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VariableRole {
    /// Set by the extension for each pane. A copy inherited from an outer
    /// Automexia is cleared at startup, so an inner one never reports to the
    /// wrong place.
    Assigned,
    /// Set by the person using the terminal. The application only forwards it
    /// into WSL and never clears or sets it.
    UserSwitch,
}

/// One environment variable an extension owns.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OwnedVariable {
    name: &'static str,
    role: VariableRole,
    wsl: WslForwarding,
}

impl OwnedVariable {
    /// A variable the extension sets for each pane.
    pub const fn assigned(name: &'static str, wsl: WslForwarding) -> Self {
        Self {
            name,
            role: VariableRole::Assigned,
            wsl,
        }
    }

    /// A variable the person sets, which the application only forwards.
    pub const fn user_switch(name: &'static str, wsl: WslForwarding) -> Self {
        Self {
            name,
            role: VariableRole::UserSwitch,
            wsl,
        }
    }

    pub const fn name(&self) -> &'static str {
        self.name
    }

    pub const fn role(&self) -> VariableRole {
        self.role
    }

    pub const fn wsl(&self) -> WslForwarding {
        self.wsl
    }

    /// Check the name against the shared rules. The application calls this when
    /// an extension is registered.
    pub fn validate(&self) -> Result<(), ContractError> {
        validate_variable_name(self.name)
    }
}

/// Check that `name` may be owned by an extension: upper-case ASCII letters,
/// digits and underscores, in the [`VARIABLE_NAMESPACE`], and bounded.
pub fn validate_variable_name(name: &str) -> Result<(), ContractError> {
    if name.is_empty() {
        return Err(ContractError::Empty("variable name"));
    }
    if name.len() > MAX_VARIABLE_NAME_BYTES {
        return Err(ContractError::TooLong {
            field: "variable name",
            maximum: MAX_VARIABLE_NAME_BYTES,
        });
    }
    let well_formed = name
        .bytes()
        .all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit() || byte == b'_');
    if !well_formed {
        return Err(ContractError::InvalidCharacter("variable name"));
    }
    if !name.starts_with(VARIABLE_NAMESPACE) || name.len() == VARIABLE_NAMESPACE.len() {
        return Err(ContractError::InvalidValue("variable name namespace"));
    }
    Ok(())
}

/// Check that a declared set of variables is bounded and has no repeats.
pub fn validate_owned_variables(
    variables: &[OwnedVariable],
) -> Result<(), ContractError> {
    if variables.len() > MAX_OWNED_VARIABLES {
        return Err(ContractError::TooMany {
            field: "owned variables",
            maximum: MAX_OWNED_VARIABLES,
        });
    }
    let mut seen = BTreeSet::new();
    for variable in variables {
        variable.validate()?;
        if !seen.insert(variable.name()) {
            return Err(ContractError::InvalidValue("duplicate owned variable"));
        }
    }
    Ok(())
}

/// One variable for one pane.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PaneVariable {
    name: String,
    value: String,
}

impl PaneVariable {
    pub fn new(
        name: impl Into<String>,
        value: impl Into<String>,
    ) -> Result<Self, ContractError> {
        let name = name.into();
        let value = value.into();
        validate_variable_name(&name)?;
        if value.is_empty() {
            return Err(ContractError::Empty("variable value"));
        }
        if value.len() > MAX_VARIABLE_VALUE_BYTES {
            return Err(ContractError::TooLong {
                field: "variable value",
                maximum: MAX_VARIABLE_VALUE_BYTES,
            });
        }
        if value.contains('\0') {
            return Err(ContractError::InvalidCharacter("variable value"));
        }
        Ok(Self { name, value })
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn value(&self) -> &str {
        &self.value
    }
}

/// The variables an extension asks for on one new pane.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PaneEnvironment {
    variables: Vec<PaneVariable>,
}

impl PaneEnvironment {
    /// Bounded, with each name at most once.
    pub fn new(variables: Vec<PaneVariable>) -> Result<Self, ContractError> {
        if variables.len() > MAX_OWNED_VARIABLES {
            return Err(ContractError::TooMany {
                field: "pane variables",
                maximum: MAX_OWNED_VARIABLES,
            });
        }
        let mut seen = BTreeSet::new();
        for variable in &variables {
            if !seen.insert(variable.name()) {
                return Err(ContractError::InvalidValue("duplicate pane variable"));
            }
        }
        Ok(Self { variables })
    }

    pub fn variables(&self) -> &[PaneVariable] {
        &self.variables
    }

    pub fn is_empty(&self) -> bool {
        self.variables.is_empty()
    }
}

/// What the application tells a provider about the pane being created.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PaneContext {
    /// The application's identifier for the pane's route. It is unique within
    /// one running instance and is not a process or window identifier.
    pub route_id: usize,
}

/// An extension that lets programs started in a pane find it.
///
/// `pane_environment` runs while a pane is being created. It must return
/// quickly from data already in memory: no file, network, process or lock that
/// another thread can hold for long. Return `None` to add nothing, for example
/// when the extension is turned off.
pub trait PaneEnvironmentProvider: Send + Sync {
    /// Every variable the extension owns, whether or not it sets it now. The
    /// application accepts only the `Assigned` names from
    /// [`pane_environment`](Self::pane_environment) and forwards the ones that
    /// ask for it into WSL.
    fn owned_variables(&self) -> &'static [OwnedVariable];

    /// Variables for the pane described by `pane`.
    fn pane_environment(&self, pane: PaneContext) -> Option<PaneEnvironment>;
}

/// The name and one-line description of an extension's command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CommandSurface {
    pub name: &'static str,
    pub about: &'static str,
}

impl CommandSurface {
    /// Lower-case ASCII letters, digits and hyphens, starting with a letter,
    /// and a single-line description. The application also rejects a name that
    /// a core command already uses.
    pub fn validate(&self) -> Result<(), ContractError> {
        if self.name.is_empty() {
            return Err(ContractError::Empty("command name"));
        }
        if self.name.len() > MAX_COMMAND_NAME_BYTES {
            return Err(ContractError::TooLong {
                field: "command name",
                maximum: MAX_COMMAND_NAME_BYTES,
            });
        }
        let mut bytes = self.name.bytes();
        let starts_with_letter =
            bytes.next().is_some_and(|byte| byte.is_ascii_lowercase());
        let rest_is_valid = bytes.all(|byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-'
        });
        if !starts_with_letter || !rest_is_valid {
            return Err(ContractError::InvalidCharacter("command name"));
        }
        if self.about.is_empty() {
            return Err(ContractError::Empty("command description"));
        }
        if self.about.chars().count() > MAX_COMMAND_ABOUT_CHARS {
            return Err(ContractError::TooLong {
                field: "command description",
                maximum: MAX_COMMAND_ABOUT_CHARS,
            });
        }
        if self.about.chars().any(char::is_control) {
            return Err(ContractError::InvalidCharacter("command description"));
        }
        Ok(())
    }
}

/// An extension that serves one top-level command of the executable.
///
/// The application hands over everything after the command name, untouched,
/// before it parses any option of its own, so the extension owns the grammar,
/// its help and its error messages. It returns the process exit code.
pub trait CommandProvider: Send + Sync {
    fn surface(&self) -> CommandSurface;

    fn run(&self, arguments: Vec<OsString>) -> i32;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn long(prefix: &str, extra: usize) -> String {
        format!("{prefix}{}", "A".repeat(extra))
    }

    #[test]
    fn variable_names_must_stay_in_the_product_namespace() {
        assert!(validate_variable_name("AUTOMEXIA_EXAMPLE_SPOOL").is_ok());
        assert!(validate_variable_name("AUTOMEXIA_X1").is_ok());
        for rejected in [
            "",
            "PATH",
            "LD_PRELOAD",
            "WSLENV",
            "AUTOMEXIA_",
            "automexia_lower",
            "AUTOMEXIA_HAS-HYPHEN",
            "AUTOMEXIA_HAS SPACE",
            "AUTOMEXIA_ÉCOLE",
            "AUTOMEXIA_NUL\0",
            "XAUTOMEXIA_EXAMPLE",
        ] {
            assert!(
                validate_variable_name(rejected).is_err(),
                "{rejected:?} must be rejected"
            );
        }
    }

    #[test]
    fn variable_names_are_bounded() {
        let at_limit = long(
            VARIABLE_NAMESPACE,
            MAX_VARIABLE_NAME_BYTES - VARIABLE_NAMESPACE.len(),
        );
        assert_eq!(at_limit.len(), MAX_VARIABLE_NAME_BYTES);
        assert!(validate_variable_name(&at_limit).is_ok());
        let over = format!("{at_limit}A");
        assert_eq!(
            validate_variable_name(&over),
            Err(ContractError::TooLong {
                field: "variable name",
                maximum: MAX_VARIABLE_NAME_BYTES
            })
        );
    }

    #[test]
    fn pane_variable_values_are_non_empty_bounded_and_free_of_nul() {
        assert!(PaneVariable::new("AUTOMEXIA_EXAMPLE", "value").is_ok());
        assert_eq!(
            PaneVariable::new("AUTOMEXIA_EXAMPLE", ""),
            Err(ContractError::Empty("variable value"))
        );
        assert_eq!(
            PaneVariable::new("AUTOMEXIA_EXAMPLE", "a\0b"),
            Err(ContractError::InvalidCharacter("variable value"))
        );
        assert!(PaneVariable::new(
            "AUTOMEXIA_EXAMPLE",
            "v".repeat(MAX_VARIABLE_VALUE_BYTES)
        )
        .is_ok());
        assert!(matches!(
            PaneVariable::new(
                "AUTOMEXIA_EXAMPLE",
                "v".repeat(MAX_VARIABLE_VALUE_BYTES + 1)
            ),
            Err(ContractError::TooLong { .. })
        ));
        assert!(PaneVariable::new("PATH", "/usr/bin").is_err());
    }

    #[test]
    fn a_pane_environment_is_bounded_and_has_no_repeated_name() {
        let variable = |name: &str| PaneVariable::new(name, "v").unwrap();
        assert!(PaneEnvironment::new(Vec::new()).unwrap().is_empty());
        let duplicated = vec![variable("AUTOMEXIA_A"), variable("AUTOMEXIA_A")];
        assert_eq!(
            PaneEnvironment::new(duplicated),
            Err(ContractError::InvalidValue("duplicate pane variable"))
        );
        let many = (0..=MAX_OWNED_VARIABLES)
            .map(|index| variable(&format!("AUTOMEXIA_V{index}")))
            .collect::<Vec<_>>();
        assert_eq!(
            PaneEnvironment::new(many),
            Err(ContractError::TooMany {
                field: "pane variables",
                maximum: MAX_OWNED_VARIABLES
            })
        );
        let exact = (0..MAX_OWNED_VARIABLES)
            .map(|index| variable(&format!("AUTOMEXIA_V{index}")))
            .collect::<Vec<_>>();
        assert_eq!(
            PaneEnvironment::new(exact).unwrap().variables().len(),
            MAX_OWNED_VARIABLES
        );
    }

    #[test]
    fn declared_variables_are_validated_as_a_set() {
        let good = [
            OwnedVariable::assigned("AUTOMEXIA_A", WslForwarding::PathConverted),
            OwnedVariable::user_switch("AUTOMEXIA_B", WslForwarding::Copied),
        ];
        assert!(validate_owned_variables(&good).is_ok());
        let repeated = [
            OwnedVariable::assigned("AUTOMEXIA_A", WslForwarding::Local),
            OwnedVariable::user_switch("AUTOMEXIA_A", WslForwarding::Local),
        ];
        assert_eq!(
            validate_owned_variables(&repeated),
            Err(ContractError::InvalidValue("duplicate owned variable"))
        );
        let outside = [OwnedVariable::assigned("HOME", WslForwarding::Local)];
        assert!(validate_owned_variables(&outside).is_err());
    }

    #[test]
    fn declared_variables_are_bounded() {
        let names: Vec<&'static str> = (0..=MAX_OWNED_VARIABLES)
            .map(|index| &*Box::leak(format!("AUTOMEXIA_V{index}").into_boxed_str()))
            .collect();
        let variables: Vec<OwnedVariable> = names
            .iter()
            .map(|name| OwnedVariable::assigned(name, WslForwarding::Local))
            .collect();
        assert_eq!(
            validate_owned_variables(&variables),
            Err(ContractError::TooMany {
                field: "owned variables",
                maximum: MAX_OWNED_VARIABLES
            })
        );
        assert!(validate_owned_variables(&variables[..MAX_OWNED_VARIABLES]).is_ok());
    }

    #[test]
    fn wsl_forwarding_maps_to_wslenv_flags() {
        assert_eq!(WslForwarding::Local.flag(), None);
        assert_eq!(WslForwarding::Copied.flag(), Some(""));
        assert_eq!(WslForwarding::PathConverted.flag(), Some("/p"));
    }

    #[test]
    fn command_names_are_plain_lower_case_words() {
        let surface = |name: &'static str| CommandSurface {
            name,
            about: "Does something.",
        };
        for accepted in ["agent", "a", "ab-12", "x1"] {
            assert!(surface(accepted).validate().is_ok(), "{accepted}");
        }
        for rejected in [
            "", "Agent", "1agent", "-agent", "a b", "a_b", "a.b", "agent\n", "+ssh", "é",
        ] {
            assert!(surface(rejected).validate().is_err(), "{rejected:?}");
        }
        let too_long: &'static str =
            Box::leak("a".repeat(MAX_COMMAND_NAME_BYTES + 1).into_boxed_str());
        assert!(surface(too_long).validate().is_err());
    }

    #[test]
    fn command_descriptions_are_one_bounded_line() {
        let with = |about: &'static str| CommandSurface { name: "x", about };
        assert!(with("Fine.").validate().is_ok());
        assert_eq!(
            with("").validate(),
            Err(ContractError::Empty("command description"))
        );
        assert!(with("two\nlines").validate().is_err());
        let long: &'static str =
            Box::leak("a".repeat(MAX_COMMAND_ABOUT_CHARS + 1).into_boxed_str());
        assert!(with(long).validate().is_err());
        let exact: &'static str =
            Box::leak("é".repeat(MAX_COMMAND_ABOUT_CHARS).into_boxed_str());
        assert!(with(exact).validate().is_ok());
    }
}
