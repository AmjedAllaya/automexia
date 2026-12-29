use std::fs;

use automexia_command_productivity::actions::{
    ActionProvenance, ActionScope, ActionTemplate, ArgumentToken, ColumnBinding,
    ExecutionMode, Placeholder, QuickAction, QuickActionDocument, RiskClass, ShellKind,
    TableRowBinding, WorkingDirectoryPolicy, QUICK_ACTION_SCHEMA_VERSION,
};
use automexia_terminal::automexia::quick_actions::{
    apply_import, export_to_path, preview_import, QuickActionService, QuickActionStore,
    TransferError,
};

fn action(id: &str, working_directory_policy: WorkingDirectoryPolicy) -> QuickAction {
    QuickAction {
        id: id.into(),
        display_name: format!("Action {id}"),
        description: "Portable test action".into(),
        tags: vec!["test".into()],
        scope: ActionScope::GlobalUser,
        shells: vec![ShellKind::Bash, ShellKind::Powershell],
        template: ActionTemplate::TypedArgv {
            executable_id: "git".into(),
            arguments: vec![],
        },
        placeholders: vec![],
        working_directory_policy,
        risk: RiskClass::ReadOnly,
        execution: ExecutionMode::Insert,
        provenance: ActionProvenance::User,
        enabled: true,
        alias_projection: None,
        table_row: None,
    }
}

fn service(root: &std::path::Path) -> QuickActionService {
    let store = QuickActionStore::open_or_create(root.join("actions")).unwrap();
    QuickActionService::open(store).unwrap()
}

#[test]
fn portable_export_import_round_trips_with_digest_and_cas() {
    let source_root = tempfile::tempdir().unwrap();
    let source = service(source_root.path());
    source
        .replace(
            0,
            QuickActionDocument {
                schema_version: QUICK_ACTION_SCHEMA_VERSION,
                revision: 1,
                actions: vec![action("portable.action", WorkingDirectoryPolicy::Inherit)],
            },
        )
        .unwrap();
    let transfer = source_root.path().join("portable-actions.toml");
    let exported = export_to_path(&source.snapshot(), &transfer, false, false).unwrap();
    assert_eq!(exported.exported_actions, 1);
    assert_eq!(exported.source_digest.len(), 64);

    let target_root = tempfile::tempdir().unwrap();
    let target = service(target_root.path());
    let (_, preview) = preview_import(&target.snapshot(), &transfer, false).unwrap();
    assert!(preview.conflicts.is_empty());
    let (saved, applied) = apply_import(&target, &transfer, 0, false, false).unwrap();
    assert_eq!(saved.revision(), 1);
    assert_eq!(applied.imported_actions, 1);
    let imported = &saved.actions().document().actions[0];
    assert!(matches!(
        imported.provenance,
        ActionProvenance::Imported { .. }
    ));
}

#[test]
fn import_is_dry_run_until_apply_and_conflicts_fail_closed() {
    let root = tempfile::tempdir().unwrap();
    let source = service(root.path());
    source
        .create(0, action("same.action", WorkingDirectoryPolicy::Inherit))
        .unwrap();
    let transfer = root.path().join("export.toml");
    export_to_path(&source.snapshot(), &transfer, false, false).unwrap();

    let target_root = tempfile::tempdir().unwrap();
    let target = service(target_root.path());
    target
        .create(0, action("same.action", WorkingDirectoryPolicy::Inherit))
        .unwrap();
    let (_, preview) = preview_import(&target.snapshot(), &transfer, false).unwrap();
    assert_eq!(preview.conflicts, vec!["same.action"]);
    assert_eq!(target.snapshot().revision(), 1);
    assert_eq!(
        apply_import(&target, &transfer, 1, false, false).unwrap_err(),
        TransferError::Conflict
    );
    assert_eq!(target.snapshot().revision(), 1);
    let (saved, _) = apply_import(&target, &transfer, 1, false, true).unwrap();
    assert_eq!(saved.revision(), 2);
    assert_eq!(saved.actions().document().actions.len(), 1);
}

#[test]
fn digest_tampering_and_machine_paths_are_rejected() {
    let root = tempfile::tempdir().unwrap();
    let source_service = service(root.path());
    source_service
        .create(
            0,
            action(
                "path.action",
                WorkingDirectoryPolicy::Fixed {
                    path: "/private/machine".into(),
                },
            ),
        )
        .unwrap();
    let transfer = root.path().join("machine.toml");
    let preview =
        export_to_path(&source_service.snapshot(), &transfer, false, false).unwrap();
    assert_eq!(preview.exported_actions, 0);
    assert_eq!(preview.excluded_machine_paths, 1);

    export_to_path(&source_service.snapshot(), &transfer, true, true).unwrap();
    let target_root = tempfile::tempdir().unwrap();
    let target = service(target_root.path());
    assert_eq!(
        preview_import(&target.snapshot(), &transfer, false).unwrap_err(),
        TransferError::MachinePathDenied
    );

    let text = fs::read_to_string(&transfer)
        .unwrap()
        .replace("Action path.action", "Tampered action");
    fs::write(&transfer, text).unwrap();
    assert_eq!(
        preview_import(&target.snapshot(), &transfer, true).unwrap_err(),
        TransferError::DigestMismatch
    );
}

fn ssh_shortcut(id: &str, host: Option<&str>) -> QuickAction {
    QuickAction {
        template: ActionTemplate::SshHost {
            host: host.map(str::to_owned),
            remote_command: Some("uptime".into()),
        },
        shells: vec![ShellKind::Bash, ShellKind::Powershell],
        risk: RiskClass::Mutating,
        ..action(id, WorkingDirectoryPolicy::Inherit)
    }
}

/// A host is named by an identifier only this computer's SSH manager knows, so a
/// shortcut to one is not shared unless the person asks for machine-specific
/// actions. A shortcut that asks for its host each time works anywhere.
#[test]
fn shortcuts_to_a_saved_host_stay_here_and_shortcuts_that_ask_travel() {
    let root = tempfile::tempdir().unwrap();
    let source = service(root.path());
    source
        .replace(
            0,
            QuickActionDocument {
                schema_version: QUICK_ACTION_SCHEMA_VERSION,
                revision: 1,
                actions: vec![
                    ssh_shortcut("ssh.bound", Some("saved-profile-3f9a")),
                    ssh_shortcut("ssh.asks", None),
                ],
            },
        )
        .unwrap();
    let transfer = root.path().join("portable.toml");
    let preview = export_to_path(&source.snapshot(), &transfer, false, false).unwrap();
    assert_eq!(preview.exported_actions, 1);
    assert_eq!(preview.excluded_saved_hosts, 1);
    assert_eq!(preview.excluded_machine_paths, 0);
    let written = fs::read_to_string(&transfer).unwrap();
    assert!(written.contains("ssh.asks"));
    assert!(!written.contains("saved-profile-3f9a"), "{written}");

    // Asking for machine-specific actions brings the bound one along, and an
    // import refuses it unless the person allows machine-specific actions too.
    let everything = root.path().join("everything.toml");
    let preview = export_to_path(&source.snapshot(), &everything, true, true).unwrap();
    assert_eq!(preview.exported_actions, 2);
    assert_eq!(preview.excluded_saved_hosts, 0);
    let target_root = tempfile::tempdir().unwrap();
    let target = service(target_root.path());
    assert_eq!(
        preview_import(&target.snapshot(), &everything, false).unwrap_err(),
        TransferError::MachinePathDenied
    );
    let (_, preview) = preview_import(&target.snapshot(), &everything, true).unwrap();
    assert!(!preview.portable);
    let (_, preview) = preview_import(&target.snapshot(), &transfer, false).unwrap();
    assert!(preview.portable);
    assert_eq!(preview.imported_actions, 1);
}

#[test]
fn an_imported_shortcut_with_a_malformed_host_is_rejected() {
    let root = tempfile::tempdir().unwrap();
    let source = service(root.path());
    source
        .replace(
            0,
            QuickActionDocument {
                schema_version: QUICK_ACTION_SCHEMA_VERSION,
                revision: 1,
                actions: vec![ssh_shortcut("ssh.bound", Some("saved-profile-3f9a"))],
            },
        )
        .unwrap();
    let transfer = root.path().join("bound.toml");
    export_to_path(&source.snapshot(), &transfer, true, true).unwrap();
    // A file edited by hand to name something that is not a manager identifier
    // is refused before it reaches the saved actions.
    let text = fs::read_to_string(&transfer)
        .unwrap()
        .replace("saved-profile-3f9a", "-oProxyCommand=evil");
    fs::write(&transfer, text).unwrap();
    let target_root = tempfile::tempdir().unwrap();
    let target = service(target_root.path());
    assert!(preview_import(&target.snapshot(), &transfer, true).is_err());
}

#[test]
fn persistent_store_rejects_session_workspace_capsule_and_builtin_scopes() {
    for scope in [
        ActionScope::Session,
        ActionScope::Capsule,
        ActionScope::TrustedWorkspace,
        ActionScope::BuiltinDisabled,
    ] {
        let root = tempfile::tempdir().unwrap();
        let service = service(root.path());
        let mut candidate = action("wrong.scope", WorkingDirectoryPolicy::Inherit);
        candidate.scope = scope;
        let error = service.create(0, candidate).unwrap_err();
        assert_eq!(error.code().as_str(), "unsupported-persistent-scope");
    }
}

#[cfg(unix)]
#[test]
fn linked_import_file_is_rejected_without_following_it() {
    use std::os::unix::fs::symlink;
    let root = tempfile::tempdir().unwrap();
    let target = root.path().join("target.toml");
    fs::write(&target, "not a transfer").unwrap();
    let link = root.path().join("linked.toml");
    symlink(&target, &link).unwrap();
    let service_root = tempfile::tempdir().unwrap();
    let service = service(service_root.path());
    assert_eq!(
        preview_import(&service.snapshot(), &link, false).unwrap_err(),
        TransferError::LinkedOrSpecialFile
    );
}

#[test]
fn a_table_row_action_survives_export_import_and_a_reopened_store() {
    let mut row_action = action("pods.logs", WorkingDirectoryPolicy::Inherit);
    row_action.template = ActionTemplate::TypedArgv {
        executable_id: "kubectl".into(),
        arguments: vec![
            ArgumentToken::Literal {
                value: "logs".into(),
            },
            ArgumentToken::Placeholder { name: "pod".into() },
        ],
    };
    row_action.placeholders = vec![Placeholder {
        name: "pod".into(),
        prompt: "Pod".into(),
        sensitivity: Default::default(),
        required: true,
        default: None,
    }];
    row_action.table_row = Some(TableRowBinding {
        requires: vec!["Ready".into()],
        bindings: vec![ColumnBinding {
            placeholder: "pod".into(),
            column: "NAME".into(),
        }],
    });

    let source_root = tempfile::tempdir().unwrap();
    let source = service(source_root.path());
    source.create(0, row_action.clone()).unwrap();
    let transfer = source_root.path().join("row-actions.toml");
    let exported = export_to_path(&source.snapshot(), &transfer, false, false).unwrap();
    assert_eq!(exported.exported_actions, 1);
    assert!(fs::read_to_string(&transfer)
        .unwrap()
        .contains("[actions.table_row]"));

    let target_root = tempfile::tempdir().unwrap();
    {
        let target = service(target_root.path());
        let (saved, applied) = apply_import(&target, &transfer, 0, false, false).unwrap();
        assert_eq!(applied.imported_actions, 1);
        let imported = &saved.actions().document().actions[0];
        assert_eq!(imported.table_row, row_action.table_row);
        assert!(matches!(
            imported.provenance,
            ActionProvenance::Imported { .. }
        ));
    }
    // A new process reads the same binding back from disk.
    let reopened = service(target_root.path());
    let snapshot = reopened.snapshot();
    assert_eq!(
        snapshot.actions().document().actions[0].table_row,
        row_action.table_row
    );
}
