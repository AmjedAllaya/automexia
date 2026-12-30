use std::ffi::OsString;
use std::sync::{Arc, Mutex};

use automexia_extension_api::integration::{
    CommandProvider, CommandSurface, OwnedVariable, PaneContext, PaneEnvironment,
    PaneEnvironmentProvider, PaneVariable, WslForwarding,
};

use super::*;

static OWNED: [OwnedVariable; 4] = [
    OwnedVariable::assigned("AUTOMEXIA_TEST_SPOOL", WslForwarding::PathConverted),
    OwnedVariable::assigned("AUTOMEXIA_TEST_PANE", WslForwarding::Copied),
    OwnedVariable::assigned("AUTOMEXIA_TEST_LOCAL", WslForwarding::Local),
    OwnedVariable::user_switch("AUTOMEXIA_TEST_DEBUG", WslForwarding::Copied),
];

static OTHER_OWNED: [OwnedVariable; 1] = [OwnedVariable::assigned(
    "AUTOMEXIA_TEST_OTHER",
    WslForwarding::Copied,
)];

/// A provider that offers a fixed list, or nothing, and records the pane.
struct Offer {
    owned: &'static [OwnedVariable],
    variables: Option<Vec<(&'static str, &'static str)>>,
    panes: Arc<Mutex<Vec<usize>>>,
}

impl Offer {
    fn new(variables: Option<Vec<(&'static str, &'static str)>>) -> Self {
        Self {
            owned: &OWNED,
            variables,
            panes: Arc::default(),
        }
    }
}

impl PaneEnvironmentProvider for Offer {
    fn owned_variables(&self) -> &'static [OwnedVariable] {
        self.owned
    }

    fn pane_environment(&self, pane: PaneContext) -> Option<PaneEnvironment> {
        self.panes.lock().unwrap().push(pane.route_id);
        let variables = self.variables.as_ref()?;
        Some(
            PaneEnvironment::new(
                variables
                    .iter()
                    .map(|(name, value)| PaneVariable::new(*name, *value).unwrap())
                    .collect(),
            )
            .unwrap(),
        )
    }
}

struct Serves {
    name: &'static str,
    code: i32,
    seen: Arc<Mutex<Vec<Vec<OsString>>>>,
}

impl Serves {
    fn new(name: &'static str, code: i32) -> Self {
        Self {
            name,
            code,
            seen: Arc::default(),
        }
    }
}

impl CommandProvider for Serves {
    fn surface(&self) -> CommandSurface {
        CommandSurface {
            name: self.name,
            about: "Does something for a test.",
        }
    }

    fn run(&self, arguments: Vec<OsString>) -> i32 {
        self.seen.lock().unwrap().push(arguments);
        self.code
    }
}

fn host_with(provider: Offer) -> ExtensionHost {
    ExtensionHost::new(vec![Registration {
        extension_id: "example.one",
        environment: Some(Box::new(provider)),
        command: None,
        decisions: None,
    }])
    .unwrap()
}

fn lookup<'a>(environment: &'a [(String, String)], name: &str) -> Option<&'a str> {
    environment
        .iter()
        .find(|(key, _)| key == name)
        .map(|(_, value)| value.as_str())
}

fn count(environment: &[(String, String)], name: &str) -> usize {
    environment
        .iter()
        .filter(|(key, _)| key.eq_ignore_ascii_case(name))
        .count()
}

fn args(words: &[&str]) -> Vec<OsString> {
    words.iter().map(OsString::from).collect()
}

// ---------------------------------------------------------------------------
// Pane environment
// ---------------------------------------------------------------------------

#[test]
fn a_declared_variable_reaches_the_pane_and_the_pane_is_named_to_the_provider() {
    let provider = Offer::new(Some(vec![
        ("AUTOMEXIA_TEST_SPOOL", "/state/spool"),
        ("AUTOMEXIA_TEST_PANE", "a1-7"),
    ]));
    let panes = provider.panes.clone();
    let host = host_with(provider);
    let mut environment = vec![("TERM".to_owned(), "xterm".to_owned())];
    host.apply_pane_environment(7, &mut environment, None, false);
    assert_eq!(
        lookup(&environment, "AUTOMEXIA_TEST_SPOOL"),
        Some("/state/spool")
    );
    assert_eq!(lookup(&environment, "AUTOMEXIA_TEST_PANE"), Some("a1-7"));
    assert_eq!(lookup(&environment, "TERM"), Some("xterm"));
    assert_eq!(*panes.lock().unwrap(), vec![7]);
}

#[test]
fn nothing_offered_changes_nothing_even_on_windows() {
    let host = host_with(Offer::new(None));
    let mut environment = vec![("TERM".to_owned(), "xterm".to_owned())];
    host.apply_pane_environment(1, &mut environment, Some("A:B"), true);
    assert_eq!(environment, vec![("TERM".to_owned(), "xterm".to_owned())]);
}

#[test]
fn an_empty_offer_adds_no_wslenv() {
    let host = host_with(Offer::new(Some(Vec::new())));
    let mut environment = Vec::new();
    host.apply_pane_environment(1, &mut environment, Some("A"), true);
    assert!(environment.is_empty());
}

#[test]
fn an_undeclared_variable_is_ignored_and_cannot_reach_the_pane() {
    // `AUTOMEXIA_TEST_OTHER` is valid but belongs to nobody registered here.
    // `AUTOMEXIA_TEST_DEBUG` is declared, but as the person's own switch.
    let host = host_with(Offer::new(Some(vec![
        ("AUTOMEXIA_TEST_SPOOL", "/state/spool"),
        ("AUTOMEXIA_TEST_OTHER", "x"),
        ("AUTOMEXIA_TEST_DEBUG", "1"),
    ])));
    let mut environment = Vec::new();
    host.apply_pane_environment(1, &mut environment, None, false);
    assert_eq!(lookup(&environment, "AUTOMEXIA_TEST_OTHER"), None);
    assert_eq!(lookup(&environment, "AUTOMEXIA_TEST_DEBUG"), None);
    assert_eq!(
        lookup(&environment, "AUTOMEXIA_TEST_SPOOL"),
        Some("/state/spool")
    );
}

#[test]
fn only_undeclared_variables_means_nothing_is_forwarded_to_wsl() {
    let host = host_with(Offer::new(Some(vec![("AUTOMEXIA_TEST_OTHER", "x")])));
    let mut environment = Vec::new();
    host.apply_pane_environment(1, &mut environment, Some("A"), true);
    assert!(environment.is_empty());
}

#[test]
fn an_offer_replaces_an_earlier_value_instead_of_repeating_the_name() {
    let host = host_with(Offer::new(Some(vec![("AUTOMEXIA_TEST_PANE", "new")])));
    let mut environment = vec![("AUTOMEXIA_TEST_PANE".to_owned(), "old".to_owned())];
    host.apply_pane_environment(1, &mut environment, None, false);
    assert_eq!(count(&environment, "AUTOMEXIA_TEST_PANE"), 1);
    assert_eq!(lookup(&environment, "AUTOMEXIA_TEST_PANE"), Some("new"));
}

#[test]
fn off_windows_wslenv_is_never_touched_and_names_are_case_sensitive() {
    let host = host_with(Offer::new(Some(vec![("AUTOMEXIA_TEST_PANE", "new")])));
    let mut environment = vec![("automexia_test_pane".to_owned(), "other".to_owned())];
    host.apply_pane_environment(1, &mut environment, Some("A"), false);
    assert_eq!(lookup(&environment, "WSLENV"), None);
    assert_eq!(lookup(&environment, "automexia_test_pane"), Some("other"));
    assert_eq!(lookup(&environment, "AUTOMEXIA_TEST_PANE"), Some("new"));
}

#[test]
fn on_windows_names_are_case_insensitive() {
    let host = host_with(Offer::new(Some(vec![("AUTOMEXIA_TEST_PANE", "new")])));
    let mut environment = vec![("Automexia_Test_Pane".to_owned(), "old".to_owned())];
    host.apply_pane_environment(1, &mut environment, None, true);
    assert_eq!(count(&environment, "AUTOMEXIA_TEST_PANE"), 1);
    assert_eq!(lookup(&environment, "AUTOMEXIA_TEST_PANE"), Some("new"));
}

#[test]
fn on_windows_forwarded_names_join_wslenv_with_their_flags() {
    let host = host_with(Offer::new(Some(vec![
        ("AUTOMEXIA_TEST_SPOOL", "C:\\state\\spool"),
        ("AUTOMEXIA_TEST_PANE", "a1-7"),
    ])));
    let mut environment = Vec::new();
    host.apply_pane_environment(7, &mut environment, Some("KEEP/p:OTHER"), true);
    // Path-converted and copied names are forwarded, the user switch is copied
    // too, and a name declared `Local` is not listed.
    assert_eq!(
        lookup(&environment, "WSLENV"),
        Some(
            "KEEP/p:OTHER:AUTOMEXIA_TEST_SPOOL/p:AUTOMEXIA_TEST_PANE:AUTOMEXIA_TEST_DEBUG"
        )
    );
}

#[test]
fn the_launch_environments_wslenv_beats_the_process_one() {
    let host = host_with(Offer::new(Some(vec![("AUTOMEXIA_TEST_PANE", "x")])));
    let mut environment = vec![("WSLENV".to_owned(), "FROM_LAUNCH".to_owned())];
    host.apply_pane_environment(1, &mut environment, Some("FROM_PROCESS"), true);
    let wslenv = lookup(&environment, "WSLENV").unwrap();
    assert!(wslenv.starts_with("FROM_LAUNCH:"), "{wslenv}");
    assert!(!wslenv.contains("FROM_PROCESS"), "{wslenv}");
    assert_eq!(count(&environment, "WSLENV"), 1);
}

#[test]
fn repeated_calls_never_grow_wslenv() {
    let host = host_with(Offer::new(Some(vec![("AUTOMEXIA_TEST_PANE", "x")])));
    let mut environment = Vec::new();
    for pane in 0..5 {
        host.apply_pane_environment(pane, &mut environment, Some("A"), true);
    }
    let wslenv = lookup(&environment, "WSLENV").unwrap();
    assert_eq!(wslenv.matches("AUTOMEXIA_TEST_PANE").count(), 1, "{wslenv}");
    assert_eq!(
        wslenv.matches("AUTOMEXIA_TEST_SPOOL").count(),
        1,
        "{wslenv}"
    );
}

#[test]
fn merge_wslenv_replaces_a_name_whatever_its_flag_or_case() {
    let merged = merge_wslenv(
        "automexia_test_spool:KEEP:AUTOMEXIA_TEST_PANE/u",
        &[
            "AUTOMEXIA_TEST_SPOOL/p".to_owned(),
            "AUTOMEXIA_TEST_PANE".to_owned(),
        ],
    );
    assert_eq!(merged, "KEEP:AUTOMEXIA_TEST_SPOOL/p:AUTOMEXIA_TEST_PANE");
    assert_eq!(merge_wslenv("", &[]), "");
    assert_eq!(merge_wslenv("::A::", &[]), "A");
}

#[test]
fn two_extensions_each_contribute_and_share_one_wslenv() {
    let second = Offer {
        owned: &OTHER_OWNED,
        variables: Some(vec![("AUTOMEXIA_TEST_OTHER", "o")]),
        panes: Arc::default(),
    };
    let host = ExtensionHost::new(vec![
        Registration {
            extension_id: "example.one",
            environment: Some(Box::new(Offer::new(Some(vec![(
                "AUTOMEXIA_TEST_PANE",
                "p",
            )])))),
            command: None,
            decisions: None,
        },
        Registration {
            extension_id: "example.two",
            environment: Some(Box::new(second)),
            command: None,
            decisions: None,
        },
    ])
    .unwrap();
    let mut environment = Vec::new();
    host.apply_pane_environment(1, &mut environment, None, true);
    assert_eq!(lookup(&environment, "AUTOMEXIA_TEST_PANE"), Some("p"));
    assert_eq!(lookup(&environment, "AUTOMEXIA_TEST_OTHER"), Some("o"));
    let wslenv = lookup(&environment, "WSLENV").unwrap();
    assert!(wslenv.contains("AUTOMEXIA_TEST_PANE"), "{wslenv}");
    assert!(wslenv.contains("AUTOMEXIA_TEST_OTHER"), "{wslenv}");
}

#[test]
fn only_assigned_names_are_cleared_at_startup() {
    let host = host_with(Offer::new(None));
    let names: Vec<&str> = host.assigned_variable_names().collect();
    assert_eq!(
        names,
        vec![
            "AUTOMEXIA_TEST_SPOOL",
            "AUTOMEXIA_TEST_PANE",
            "AUTOMEXIA_TEST_LOCAL"
        ]
    );
}

#[test]
fn clearing_removes_inherited_assigned_variables_and_keeps_the_persons_switch() {
    // Names no other test reads, so setting them here cannot interfere.
    static CLEARED: [OwnedVariable; 2] = [
        OwnedVariable::assigned("AUTOMEXIA_TEST_CLEAR_ASSIGNED", WslForwarding::Local),
        OwnedVariable::user_switch("AUTOMEXIA_TEST_CLEAR_SWITCH", WslForwarding::Local),
    ];
    let host = ExtensionHost::new(vec![Registration {
        extension_id: "example.clear",
        environment: Some(Box::new(Offer {
            owned: &CLEARED,
            variables: None,
            panes: Arc::default(),
        })),
        command: None,
        decisions: None,
    }])
    .unwrap();
    std::env::set_var("AUTOMEXIA_TEST_CLEAR_ASSIGNED", "outer");
    std::env::set_var("AUTOMEXIA_TEST_CLEAR_SWITCH", "1");
    host.clear_inherited_environment();
    assert!(std::env::var_os("AUTOMEXIA_TEST_CLEAR_ASSIGNED").is_none());
    assert_eq!(
        std::env::var("AUTOMEXIA_TEST_CLEAR_SWITCH").as_deref(),
        Ok("1")
    );
    std::env::remove_var("AUTOMEXIA_TEST_CLEAR_SWITCH");
}

// ---------------------------------------------------------------------------
// Commands
// ---------------------------------------------------------------------------

fn command_host(commands: Vec<Serves>) -> ExtensionHost {
    ExtensionHost::new(
        commands
            .into_iter()
            .enumerate()
            .map(|(index, command)| Registration {
                extension_id: ["example.a", "example.b", "example.c"][index],
                environment: None,
                command: Some(Box::new(command)),
                decisions: None,
            })
            .collect(),
    )
    .unwrap()
}

#[test]
fn the_word_after_the_program_name_selects_the_command_and_the_rest_is_handed_over_whole()
{
    let serves = Serves::new("example", 3);
    let seen = serves.seen.clone();
    let host = command_host(vec![serves]);
    let code = host.dispatch_command(&args(&[
        "automexia",
        "example",
        "board",
        "--json",
        "-x",
        "--",
        "-e",
    ]));
    assert_eq!(code, Some(3));
    assert_eq!(
        *seen.lock().unwrap(),
        vec![args(&["board", "--json", "-x", "--", "-e"])]
    );
}

#[test]
fn a_word_no_extension_serves_falls_through_to_the_core_parser() {
    let serves = Serves::new("example", 0);
    let seen = serves.seen.clone();
    let host = command_host(vec![serves]);
    for words in [
        vec!["automexia"],
        vec!["automexia", "about"],
        vec!["automexia", "--example"],
        vec!["automexia", "Example"],
        vec!["automexia", "example2"],
        vec![],
    ] {
        assert_eq!(host.dispatch_command(&args(&words)), None, "{words:?}");
    }
    assert!(seen.lock().unwrap().is_empty());
}

#[test]
fn a_command_with_no_arguments_gets_an_empty_list() {
    let serves = Serves::new("example", 0);
    let seen = serves.seen.clone();
    let host = command_host(vec![serves]);
    assert_eq!(
        host.dispatch_command(&args(&["automexia", "example"])),
        Some(0)
    );
    assert_eq!(*seen.lock().unwrap(), vec![Vec::<OsString>::new()]);
}

#[cfg(unix)]
#[test]
fn arguments_that_are_not_utf8_are_passed_through_untouched() {
    use std::os::unix::ffi::OsStringExt;
    let serves = Serves::new("example", 0);
    let seen = serves.seen.clone();
    let host = command_host(vec![serves]);
    let raw = OsString::from_vec(vec![b'a', 0xff, b'b']);
    let arguments = vec![
        OsString::from("automexia"),
        OsString::from("example"),
        raw.clone(),
    ];
    assert_eq!(host.dispatch_command(&arguments), Some(0));
    assert_eq!(*seen.lock().unwrap(), vec![vec![raw]]);
}

#[cfg(unix)]
#[test]
fn a_command_word_that_is_not_utf8_is_not_an_extension_command() {
    use std::os::unix::ffi::OsStringExt;
    let host = command_host(vec![Serves::new("example", 0)]);
    let arguments = vec![
        OsString::from("automexia"),
        OsString::from_vec(vec![b'e', 0xff]),
    ];
    assert_eq!(host.dispatch_command(&arguments), None);
}

#[test]
fn the_right_extension_serves_when_there_are_several() {
    let first = Serves::new("first", 1);
    let second = Serves::new("second", 2);
    let (first_seen, second_seen) = (first.seen.clone(), second.seen.clone());
    let host = command_host(vec![first, second]);
    assert_eq!(
        host.dispatch_command(&args(&["automexia", "second", "x"])),
        Some(2)
    );
    assert!(first_seen.lock().unwrap().is_empty());
    assert_eq!(second_seen.lock().unwrap().len(), 1);
    let names: Vec<&str> = host.commands().map(|surface| surface.name).collect();
    assert_eq!(names, vec!["first", "second"]);
}

#[test]
fn a_name_a_core_command_uses_is_reported() {
    let host = command_host(vec![Serves::new("about", 0), Serves::new("agent", 0)]);
    assert_eq!(host.conflicts_with(["about", "logo"]), vec!["about"]);
    assert!(host.conflicts_with(["logo"]).is_empty());
}

#[test]
fn the_built_in_registry_never_shadows_a_core_command() {
    use clap::CommandFactory;
    let core = crate::cli::Cli::command();
    let reserved: Vec<&str> = core
        .get_subcommands()
        .flat_map(|command| {
            std::iter::once(command.get_name()).chain(command.get_all_aliases())
        })
        .chain(["help"])
        .collect();
    assert!(
        host().conflicts_with(reserved).is_empty(),
        "an extension command shares a name with a core command"
    );
}

// ---------------------------------------------------------------------------
// Registration
// ---------------------------------------------------------------------------

fn refused(registrations: Vec<Registration>) -> RegistrationError {
    ExtensionHost::new(registrations).err().expect("refused")
}

fn environment_only(id: &'static str, owned: &'static [OwnedVariable]) -> Registration {
    Registration {
        extension_id: id,
        environment: Some(Box::new(Offer {
            owned,
            variables: None,
            panes: Arc::default(),
        })),
        command: None,
        decisions: None,
    }
}

#[test]
fn an_empty_registry_is_valid() {
    let host = ExtensionHost::new(Vec::new()).unwrap();
    assert_eq!(host.commands().count(), 0);
    assert_eq!(host.assigned_variable_names().count(), 0);
    assert_eq!(
        host.dispatch_command(&args(&["automexia", "example"])),
        None
    );
    let mut environment = Vec::new();
    host.apply_pane_environment(1, &mut environment, None, true);
    assert!(environment.is_empty());
}

#[test]
fn a_registration_without_an_identity_is_refused() {
    assert_eq!(
        refused(vec![environment_only("", &OWNED)]),
        RegistrationError::EmptyIdentity
    );
}

#[test]
fn the_same_extension_cannot_register_twice() {
    assert_eq!(
        refused(vec![
            environment_only("example.one", &OWNED),
            environment_only("example.one", &OTHER_OWNED),
        ]),
        RegistrationError::DuplicateExtension("example.one")
    );
}

#[test]
fn two_extensions_cannot_own_the_same_variable() {
    assert_eq!(
        refused(vec![
            environment_only("example.one", &OWNED),
            environment_only("example.two", &OWNED),
        ]),
        RegistrationError::DuplicateVariable("AUTOMEXIA_TEST_SPOOL")
    );
}

#[test]
fn a_variable_outside_the_product_namespace_is_refused() {
    static OUTSIDE: [OwnedVariable; 1] =
        [OwnedVariable::assigned("PATH", WslForwarding::Local)];
    assert!(matches!(
        refused(vec![environment_only("example.one", &OUTSIDE)]),
        RegistrationError::Contract(_)
    ));
}

#[test]
fn two_extensions_cannot_serve_the_same_command() {
    let registrations = vec![
        Registration {
            extension_id: "example.one",
            environment: None,
            command: Some(Box::new(Serves::new("same", 0))),
            decisions: None,
        },
        Registration {
            extension_id: "example.two",
            environment: None,
            command: Some(Box::new(Serves::new("same", 0))),
            decisions: None,
        },
    ];
    assert_eq!(
        refused(registrations),
        RegistrationError::DuplicateCommand("same")
    );
}

#[test]
fn a_badly_named_command_is_refused() {
    for name in ["", "Agent", "has space", "+ssh", "-flag", "1st"] {
        let registrations = vec![Registration {
            extension_id: "example.one",
            environment: None,
            command: Some(Box::new(Serves::new(name, 0))),
            decisions: None,
        }];
        assert!(
            matches!(refused(registrations), RegistrationError::Contract(_)),
            "{name:?}"
        );
    }
}

#[test]
fn a_refusal_is_described_in_words() {
    assert_eq!(
        RegistrationError::DuplicateCommand("same").to_string(),
        "command same is served by two extensions"
    );
    assert_eq!(
        RegistrationError::DuplicateVariable("AUTOMEXIA_X").to_string(),
        "variable AUTOMEXIA_X is owned by two extensions"
    );
    assert_eq!(
        RegistrationError::DuplicateExtension("a.b").to_string(),
        "extension a.b is registered twice"
    );
    assert_eq!(
        RegistrationError::EmptyIdentity.to_string(),
        "an extension has no identity"
    );
}
