//! SSH shortcuts: the `ssh_host` template of a Quick Action.
//!
//! A shortcut names a host saved in the SSH manager by an opaque identifier and
//! may carry one command to run there. It never stores a host name, address,
//! user, port or key; the command that opens the host is prepared by the manager
//! when the shortcut is used. The remote command is typed text that reaches a
//! local shell and then a remote one, so these tests cover what a hostile or
//! odd command can do after it reaches `expand_ssh_host`.

use automexia_command_productivity::actions::{
    expand_for_shell, expand_ssh_host, is_ssh_host_id, parse_quick_actions,
    starts_like_ssh_option, validate_quick_actions, ActionIndex, ActionLayer,
    ActionProvenance, ActionScope, ActionTemplate, AliasProjection, ColumnBinding,
    ExecutionMode, ExpansionError, LayerIdentity, Placeholder, PlaceholderBindings,
    PlaceholderSensitivity, QuickAction, QuickActionDocument, ResolvedSshHost, RiskClass,
    SearchContext, ShellKind, TableRowBinding, TaskRunner, WorkingDirectoryPolicy,
    MAX_SSH_HOST_ID_BYTES, MAX_STRING_BYTES,
};
use proptest::prelude::*;

const ALL_SHELLS: [ShellKind; 5] = [
    ShellKind::Bash,
    ShellKind::Zsh,
    ShellKind::Fish,
    ShellKind::Powershell,
    ShellKind::Cmd,
];

/// The manager's identifier for a saved host, in the shape it gives them.
const HOST_ID: &str = "saved-profile-3f9a6c0be0a1d5c4";

/// What the manager prepares for a host: `ssh`, its reviewed options, and the
/// destination last.
fn prepared() -> ResolvedSshHost {
    ResolvedSshHost {
        display_name: "web-01".to_owned(),
        command: "ssh \"-oIgnoreUnknown=UseKeychain\" -oStrictHostKeyChecking=ask -l deploy web-01.example.test"
            .to_owned(),
    }
}

fn shortcut(host: Option<&str>, remote_command: Option<&str>) -> QuickAction {
    QuickAction {
        id: "ssh.web-01".to_owned(),
        display_name: "Connect to web-01".to_owned(),
        description: String::new(),
        tags: Vec::new(),
        scope: ActionScope::GlobalUser,
        shells: ALL_SHELLS.to_vec(),
        template: ActionTemplate::SshHost {
            host: host.map(str::to_owned),
            remote_command: remote_command.map(str::to_owned),
        },
        placeholders: Vec::new(),
        working_directory_policy: WorkingDirectoryPolicy::Inherit,
        risk: RiskClass::Mutating,
        execution: ExecutionMode::Insert,
        provenance: ActionProvenance::User,
        enabled: true,
        alias_projection: None,
        table_row: None,
    }
}

fn document(actions: Vec<QuickAction>) -> QuickActionDocument {
    QuickActionDocument {
        schema_version: 1,
        revision: 0,
        actions,
    }
}

fn assert_invalid(action: QuickAction, expected: &str) {
    let error = validate_quick_actions(document(vec![action]))
        .expect_err("an SSH shortcut that breaks the contract must be refused");
    assert_eq!(error.code(), expected, "{error}");
}

fn expand(
    shell: ShellKind,
    remote_command: Option<&str>,
) -> Result<String, ExpansionError> {
    expand_ssh_host(&shortcut(Some(HOST_ID), remote_command), shell, &prepared())
        .map(|expanded| expanded.command)
}

// --- Schema and compatibility ----------------------------------------------

#[test]
fn a_shortcut_round_trips_through_toml_and_keeps_only_an_identifier() {
    let action = shortcut(Some(HOST_ID), Some("sudo systemctl status nginx"));
    let validated = validate_quick_actions(document(vec![action.clone()])).unwrap();
    let encoded = validated.to_toml().unwrap();
    assert!(encoded.contains("kind = \"ssh-host\""), "{encoded}");
    assert!(encoded.contains(HOST_ID), "{encoded}");
    // The file holds the identifier and the command, and nothing that names a
    // machine, an account or a key.
    for forbidden in [
        "example.test",
        "deploy",
        "-l ",
        "IdentityFile",
        "web-01.example",
    ] {
        assert!(
            !encoded.contains(forbidden),
            "{forbidden} must not be saved: {encoded}"
        );
    }
    let reparsed = parse_quick_actions(&encoded).unwrap();
    assert_eq!(reparsed.document().actions[0], action);
}

#[test]
fn absent_fields_are_not_written_and_read_back_as_absent() {
    let action = shortcut(None, None);
    let validated = validate_quick_actions(document(vec![action.clone()])).unwrap();
    let encoded = validated.to_toml().unwrap();
    assert!(!encoded.contains("host ="), "{encoded}");
    assert!(!encoded.contains("remote_command"), "{encoded}");
    let reparsed = parse_quick_actions(&encoded).unwrap();
    assert_eq!(reparsed.document().actions[0], action);
}

#[test]
fn an_unknown_key_inside_the_template_is_refused_not_ignored() {
    let source = r#"
schema_version = 1
revision = 0

[[actions]]
id = "ssh.web-01"
display_name = "Connect to web-01"
description = ""
tags = []
scope = "global-user"
shells = ["bash"]
placeholders = []
risk = "mutating"
execution = "insert"
enabled = true

[actions.template]
kind = "ssh-host"
host = "saved-profile-3f9a6c0be0a1d5c4"
address = "web-01.example.test"

[actions.working_directory_policy]
kind = "inherit"

[actions.provenance]
kind = "user"
"#;
    let error = parse_quick_actions(source).unwrap_err().to_string();
    assert!(
        error.contains("address"),
        "refused for the wrong reason: {error}"
    );
    // The same file without the extra key is accepted, so the refusal above is
    // about that key alone.
    let without = source.replace("address = \"web-01.example.test\"\n", "");
    parse_quick_actions(&without).unwrap();
}

// --- What a shortcut may be ------------------------------------------------

#[test]
fn a_shortcut_may_insert_or_copy_and_nothing_that_runs() {
    for mode in [ExecutionMode::Insert, ExecutionMode::Copy] {
        let mut action = shortcut(Some(HOST_ID), None);
        action.execution = mode;
        validate_quick_actions(document(vec![action])).unwrap();
    }
    for mode in [ExecutionMode::ExactLaunch, ExecutionMode::RunWorkflow] {
        let mut action = shortcut(Some(HOST_ID), None);
        action.execution = mode;
        assert!(
            validate_quick_actions(document(vec![action])).is_err(),
            "{mode:?} must be refused"
        );
    }
}

#[test]
fn a_shortcut_asking_for_its_host_is_valid() {
    validate_quick_actions(document(vec![shortcut(None, None)])).unwrap();
    validate_quick_actions(document(vec![shortcut(None, Some("uptime"))])).unwrap();
}

#[test]
fn a_shortcut_holds_no_blanks_alias_table_row_or_folder() {
    let mut blanks = shortcut(Some(HOST_ID), None);
    blanks.placeholders.push(Placeholder {
        name: "service".to_owned(),
        prompt: "Which service?".to_owned(),
        sensitivity: PlaceholderSensitivity::Public,
        required: true,
        default: None,
    });
    assert_invalid(blanks, "ssh-host-denied");

    let mut aliased = shortcut(Some(HOST_ID), None);
    aliased.alias_projection = Some(AliasProjection {
        requested_name: "web".to_owned(),
        shells: vec![ShellKind::Bash],
        mode: Default::default(),
        argument_policy: Default::default(),
        completion: Default::default(),
        override_policy: Default::default(),
        mutating_acknowledged: false,
        enabled: true,
    });
    assert_invalid(aliased, "ssh-host-denied");

    let mut table = shortcut(Some(HOST_ID), None);
    table.table_row = Some(TableRowBinding {
        requires: Vec::new(),
        bindings: vec![ColumnBinding {
            placeholder: "host".to_owned(),
            column: "NAME".to_owned(),
        }],
    });
    assert_invalid(table, "ssh-host-denied");

    let mut folder = shortcut(Some(HOST_ID), None);
    folder.working_directory_policy = WorkingDirectoryPolicy::Fixed {
        path: "/srv/www".to_owned(),
    };
    assert_invalid(folder, "ssh-host-denied");
}

#[test]
fn only_the_persons_own_global_or_shell_shortcuts_are_valid() {
    let mut starter = shortcut(Some(HOST_ID), None);
    starter.provenance = ActionProvenance::BuiltIn {
        pack_id: "pack".to_owned(),
        version: "1".to_owned(),
    };
    // A built-in action must match its reviewed manifest, which no shortcut does.
    assert!(validate_quick_actions(document(vec![starter])).is_err());

    let mut task = shortcut(Some(HOST_ID), None);
    task.provenance = ActionProvenance::WorkspaceTask {
        runner: TaskRunner::Just,
        task_name: "deploy".to_owned(),
        workspace_identity: "workspace".to_owned(),
    };
    task.scope = ActionScope::TrustedWorkspace;
    assert_invalid(task, "ssh-host-denied");

    let mut session = shortcut(Some(HOST_ID), None);
    session.scope = ActionScope::Session;
    assert_invalid(session, "ssh-host-denied");

    let mut shell_scoped = shortcut(Some(HOST_ID), None);
    shell_scoped.scope = ActionScope::ShellUser;
    validate_quick_actions(document(vec![shell_scoped])).unwrap();

    let mut imported = shortcut(Some(HOST_ID), None);
    imported.provenance = ActionProvenance::Imported {
        source_digest: "0".repeat(64),
    };
    validate_quick_actions(document(vec![imported])).unwrap();
}

// --- The host identifier ---------------------------------------------------

#[test]
fn a_host_identifier_is_one_plain_word() {
    for good in [
        HOST_ID,
        "a",
        "9",
        "prod.eu_1:main-2",
        &"a".repeat(MAX_SSH_HOST_ID_BYTES),
    ] {
        assert!(is_ssh_host_id(good), "{good}");
        validate_quick_actions(document(vec![shortcut(Some(good), None)])).unwrap();
    }
    for bad in [
        "",
        " ",
        "web 01",
        "web-01 ",
        "-oProxyCommand=evil",
        ".hidden",
        "_x",
        "../etc",
        "web/01",
        "web\\01",
        "a;b",
        "a$(b)",
        "a`b`",
        "a'b",
        "a\"b",
        "a\nb",
        "a\tb",
        "a\u{0}b",
        "a\u{202e}b",
        "wëb",
        "ホスト",
        &"a".repeat(MAX_SSH_HOST_ID_BYTES + 1),
    ] {
        assert!(!is_ssh_host_id(bad), "{bad:?}");
        assert_invalid(shortcut(Some(bad), None), "invalid-ssh-host-id");
    }
}

// --- The command on the host -----------------------------------------------

#[test]
fn a_command_on_the_host_is_one_plain_line() {
    for bad in [
        "",
        "   ",
        "uptime\nrm -rf /",
        "uptime\r",
        "a\u{0}b",
        "a\u{1b}[31m",
        "a\u{202e}b",
    ] {
        let action = shortcut(Some(HOST_ID), Some(bad));
        assert!(
            validate_quick_actions(document(vec![action])).is_err(),
            "{bad:?}"
        );
    }
    let long = "x".repeat(MAX_STRING_BYTES + 1);
    assert!(
        validate_quick_actions(document(vec![shortcut(Some(HOST_ID), Some(&long))]))
            .is_err()
    );
    validate_quick_actions(document(vec![shortcut(
        Some(HOST_ID),
        Some("cd /var/log && tail -n 50 syslog | grep -i 'error' ; echo \"$HOME\""),
    )]))
    .unwrap();
}

/// `ssh` keeps reading options after the destination, so a command on the host
/// that starts with `-` would be one of ssh's own options, run on this computer.
/// Quoting cannot help: ssh sees the argument after the shell removed the quotes.
#[test]
fn a_command_on_the_host_cannot_be_read_as_an_ssh_option() {
    for bad in [
        "-oProxyCommand=touch /tmp/x",
        "-o ProxyCommand=touch /tmp/x",
        "-F /tmp/config",
        "-L 8080:db.internal:5432",
        "-V",
        "-",
        "--",
    ] {
        let error =
            validate_quick_actions(document(vec![shortcut(Some(HOST_ID), Some(bad))]))
                .unwrap_err();
        let problem = format!("{error:?}");
        assert!(problem.contains("remote_command"), "{bad:?}: {problem}");
        assert!(problem.contains("dash"), "{bad:?}: {problem}");
        // Building the command refuses it too, for a shortcut that never went
        // through validation.
        for shell in ALL_SHELLS {
            assert_eq!(
                expand(shell, Some(bad)),
                Err(ExpansionError::UnsafeValue),
                "{shell:?} {bad:?}"
            );
        }
    }
    // A dash anywhere else, or after a blank, is an ordinary command.
    for fine in ["ls -la", "echo -n hi", " -n", "tail -n 50 -- file"] {
        validate_quick_actions(document(vec![shortcut(Some(HOST_ID), Some(fine))]))
            .unwrap_or_else(|error| panic!("{fine:?}: {error:?}"));
    }
    assert!(starts_like_ssh_option("-x"));
    assert!(!starts_like_ssh_option("x-"));
}

// --- Building the command --------------------------------------------------

#[test]
fn logging_in_inserts_exactly_the_prepared_command() {
    for shell in ALL_SHELLS {
        let command = expand(shell, None).unwrap();
        assert_eq!(command, prepared().command, "{shell:?}");
    }
}

#[test]
fn a_command_on_the_host_is_one_quoted_word_after_the_destination() {
    let host = prepared().command;
    assert_eq!(
        expand(ShellKind::Bash, Some("uptime")).unwrap(),
        format!("{host} 'uptime'")
    );
    assert_eq!(
        expand(ShellKind::Zsh, Some("systemctl status nginx")).unwrap(),
        format!("{host} 'systemctl status nginx'")
    );
    assert_eq!(
        expand(ShellKind::Powershell, Some("echo 'hi'")).unwrap(),
        format!("{host} 'echo ''hi'''")
    );
    assert_eq!(
        expand(ShellKind::Bash, Some("echo 'hi'")).unwrap(),
        format!("{host} 'echo '\\''hi'\\'''")
    );
}

#[test]
fn local_shell_syntax_in_the_command_cannot_run_on_this_machine() {
    // Whatever the command holds is a single word to the local shell, so the
    // local shell expands nothing in it; the host's shell reads it as written.
    for payload in [
        "$(touch /tmp/owned)",
        "`touch /tmp/owned`",
        "x; touch /tmp/owned",
        "x && touch /tmp/owned",
        "x | tee /tmp/owned",
        "x > /tmp/owned",
        "${IFS}",
        "*",
        "~",
        "!!",
    ] {
        for shell in [ShellKind::Bash, ShellKind::Zsh, ShellKind::Powershell] {
            let command = expand(shell, Some(payload)).unwrap();
            let host = prepared().command;
            let tail = command.strip_prefix(&host).unwrap();
            assert!(
                tail.starts_with(" '") && tail.ends_with('\''),
                "{shell:?} {tail}"
            );
        }
    }
    // Fish escapes inside single quotes the same way for the characters that
    // matter, so a backslash and a quote cannot end the word early.
    let command = expand(ShellKind::Fish, Some(r"a\'b")).unwrap();
    assert!(command.ends_with(r" 'a\\\'b'"), "{command}");
}

#[test]
fn the_command_prompt_refuses_what_it_cannot_quote_safely() {
    assert!(expand(ShellKind::Cmd, Some("uptime")).is_ok());
    for payload in ["a & b", "a | b", "a > b", "%PATH%", "a^b", "a\"b"] {
        assert_eq!(
            expand(ShellKind::Cmd, Some(payload)),
            Err(ExpansionError::UnsafeValue),
            "{payload}"
        );
    }
}

#[test]
fn a_shell_that_cannot_quote_the_command_refuses_instead_of_guessing() {
    assert_eq!(
        expand(ShellKind::Powershell, Some("echo \u{2018}hi\u{2019}")),
        Err(ExpansionError::UnsafeValue)
    );
}

#[test]
fn the_prepared_command_must_look_like_ssh_and_hold_no_control_characters() {
    let action = shortcut(Some(HOST_ID), None);
    for command in [
        "scp file host:",
        "ssh",
        "ssh\n-l root host",
        "ssh host\u{0}",
        "ssh host\u{202e}",
        " ssh host",
        "",
    ] {
        let host = ResolvedSshHost {
            display_name: "web-01".to_owned(),
            command: command.to_owned(),
        };
        assert_eq!(
            expand_ssh_host(&action, ShellKind::Bash, &host).unwrap_err(),
            ExpansionError::UnsafeValue,
            "{command:?}"
        );
    }
}

#[test]
fn the_expanded_command_is_bounded() {
    let action = shortcut(Some(HOST_ID), Some(&"x".repeat(MAX_STRING_BYTES - 1)));
    let host = ResolvedSshHost {
        display_name: "web-01".to_owned(),
        command: format!("ssh {}", "h".repeat(MAX_STRING_BYTES - 8)),
    };
    // Whether it fits or not, it never exceeds the cap the other actions obey.
    match expand_ssh_host(&action, ShellKind::Bash, &host) {
        Ok(expanded) => assert!(expanded.command.len() <= 8 * 1024),
        Err(error) => assert_eq!(error, ExpansionError::CommandTooLarge),
    }
}

#[test]
fn a_disabled_shortcut_or_another_shell_or_another_template_is_refused() {
    let mut off = shortcut(Some(HOST_ID), None);
    off.enabled = false;
    assert_eq!(
        expand_ssh_host(&off, ShellKind::Bash, &prepared()).unwrap_err(),
        ExpansionError::Disabled
    );

    let mut bash_only = shortcut(Some(HOST_ID), None);
    bash_only.shells = vec![ShellKind::Bash];
    assert_eq!(
        expand_ssh_host(&bash_only, ShellKind::Fish, &prepared()).unwrap_err(),
        ExpansionError::UnsupportedShell
    );

    let mut other = shortcut(Some(HOST_ID), None);
    other.template = ActionTemplate::RawInsertOnly {
        shell: ShellKind::Bash,
        text: "ls".to_owned(),
    };
    assert_eq!(
        expand_ssh_host(&other, ShellKind::Bash, &prepared()).unwrap_err(),
        ExpansionError::NotAnSshShortcut
    );
}

#[test]
fn the_ordinary_expansion_never_builds_a_shortcut_without_its_host() {
    assert_eq!(
        expand_for_shell(
            &shortcut(Some(HOST_ID), None),
            ShellKind::Bash,
            &PlaceholderBindings::default()
        )
        .unwrap_err(),
        ExpansionError::HostNeedsResolution
    );
}

#[test]
fn the_risk_of_the_shortcut_is_kept() {
    for risk in [
        RiskClass::ReadOnly,
        RiskClass::Mutating,
        RiskClass::Destructive,
        RiskClass::Privileged,
    ] {
        let mut action = shortcut(Some(HOST_ID), None);
        action.risk = risk;
        let expanded = expand_ssh_host(&action, ShellKind::Bash, &prepared()).unwrap();
        assert_eq!(expanded.risk, risk);
        assert_eq!(expanded.mode, ExecutionMode::Insert);
        assert_eq!(expanded.display_name, "Connect to web-01");
    }
}

// --- Finding a shortcut ----------------------------------------------------

#[test]
fn a_shortcut_is_found_by_its_name_like_any_other_action() {
    let layer = ActionLayer {
        identity: LayerIdentity::GlobalUser,
        revision: 1,
        actions: vec![shortcut(Some(HOST_ID), None), {
            let mut other = shortcut(None, Some("df -h"));
            other.id = "ssh.disk".to_owned();
            other.display_name = "Disk space on a host".to_owned();
            other
        }],
    };
    let index = ActionIndex::build(vec![layer]).unwrap();
    let context = SearchContext {
        session_id: 1,
        capsule_revision: 1,
        workspace_identity: None,
        workspace_trusted: false,
        shell: ShellKind::Bash,
    };
    let hits = index.search("web", &context).unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].action.id, "ssh.web-01");
    let hits = index.search("disk", &context).unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].action.id, "ssh.disk");
}

proptest! {
    /// Whatever the command on the host holds, an accepted expansion is the
    /// prepared command, one space, and exactly one quoted word, with no line
    /// break anywhere.
    #[test]
    fn any_accepted_command_stays_one_word_on_one_line(remote in "\\PC{1,80}") {
        for shell in ALL_SHELLS {
            if let Ok(command) = expand(shell, Some(&remote)) {
                let host = prepared().command;
                prop_assert!(command.starts_with(&host));
                prop_assert!(!command.chars().any(char::is_control));
                let tail = &command[host.len()..];
                prop_assert!(tail.starts_with(' '));
            }
        }
    }

    /// A host identifier that is accepted has only the allowed characters.
    #[test]
    fn an_accepted_host_identifier_has_only_plain_characters(id in "\\PC{0,40}") {
        if is_ssh_host_id(&id) {
            prop_assert!(id.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | ':' | '-')));
            prop_assert!(id.chars().next().is_some_and(|c| c.is_ascii_alphanumeric()));
        }
    }
}
