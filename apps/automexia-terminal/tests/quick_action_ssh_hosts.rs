#![cfg(not(target_arch = "wasm32"))]
//! SSH shortcuts against the real SSH manager runtime.
//!
//! The manager owns every saved host. A Quick Action keeps only its identifier
//! and asks the manager for the command each time, so these tests save hosts the
//! way the manager does, open the runtime that reads them, and check what a
//! shortcut sees and builds. Nothing here connects to anything.

use std::time::Duration;

use automexia_command_productivity::actions::{
    expand_ssh_host, ActionProvenance, ActionScope, ActionTemplate, ExecutionMode,
    QuickAction, RiskClass, ShellKind, WorkingDirectoryPolicy,
};
use automexia_connectivity::connections::*;
use automexia_devops_ssh::{GrantKind, InventoryGrant};
use automexia_terminal::automexia::connections::{
    preview_library_edit, ConnectionHubRuntime, ConnectionLibraryDocument,
    ConnectionLibraryStore, LibraryEdit,
};
use automexia_terminal::automexia::quick_actions::{HostLookup, HostStanding, SshHosts};

fn profile(id: &str, name: &str, host: &str, favorite: bool) -> ConnectionProfileV1 {
    ConnectionProfileV1 {
        schema_version: 1,
        id: id.into(),
        revision: 1,
        display_name: name.into(),
        description: String::new(),
        tags: Vec::new(),
        favorite,
        environment: EnvironmentClassification {
            kind: EnvironmentKind::Development,
            label: "Development".into(),
            risk: EnvironmentRisk::Development,
        },
        provider: ProviderKind::Ssh,
        transport: TransportDescriptor::OpenSshExplicit {
            host: host.into(),
            port: Some(2222),
            user: Some("operator".into()),
            proxy_jump: Vec::new(),
        },
        public_target: format!("operator@{host}:2222"),
        jump_profile_references: Vec::new(),
        identity: IdentityReference {
            kind: IdentityKind::Agent,
            reference: OpaqueReference::new("external-agent"),
            public_label: "External SSH agent".into(),
            owner: "open-ssh".into(),
        },
        capsule: EnvironmentCapsuleTemplate {
            revision: 1,
            public_environment: Vec::new(),
            context_references: Vec::new(),
            provider_contexts: Vec::new(),
        },
        recipe_references: Vec::new(),
        tunnels: Vec::new(),
        destination_preference: DestinationSurface::PaneTab,
        source: ConnectionSource {
            kind: SourceKind::User,
            reference: OpaqueReference::new("user-library"),
            revision: "1".into(),
        },
        approval_fingerprint: None,
        created_at_ms: 1,
        updated_at_ms: 1,
        last_used_at_ms: None,
    }
}

fn save(root: &std::path::Path, profiles: Vec<ConnectionProfileV1>) {
    let store = ConnectionLibraryStore::open(root.join("connections")).unwrap();
    let mut document = ConnectionLibraryDocument::default();
    for profile in profiles {
        let preview =
            preview_library_edit(&document, LibraryEdit::put_profile(None, profile))
                .unwrap();
        document = store.commit_edit(&preview).unwrap();
    }
}

fn open(root: &std::path::Path) -> ConnectionHubRuntime {
    let runtime = ConnectionHubRuntime::open_at_root(root);
    assert!(runtime.wait_for_settled(Duration::from_secs(5)));
    runtime
}

fn shortcut(host: Option<&str>, remote_command: Option<&str>) -> QuickAction {
    QuickAction {
        id: "ssh.shortcut".into(),
        display_name: "Connect".into(),
        description: String::new(),
        tags: Vec::new(),
        scope: ActionScope::GlobalUser,
        shells: vec![ShellKind::Bash, ShellKind::Powershell],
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

fn id_named(runtime: &ConnectionHubRuntime, name: &str) -> String {
    runtime
        .catalog()
        .iter()
        .find(|entry| entry.summary.display_name == name)
        .unwrap_or_else(|| panic!("no saved host named {name}"))
        .summary
        .id
        .clone()
}

#[test]
fn saved_hosts_are_listed_favorites_first_then_by_name() {
    let temporary = tempfile::tempdir().unwrap();
    save(
        temporary.path(),
        vec![
            profile("zulu", "Zulu", "zulu.example.test", false),
            profile("alpha", "Alpha", "alpha.example.test", false),
            profile("mid", "Middle", "mid.example.test", true),
        ],
    );
    let hosts = SshHosts::new(open(temporary.path()));
    let listed = hosts.hosts();
    let names: Vec<&str> = listed.iter().map(|host| host.name.as_str()).collect();
    assert_eq!(names, ["Middle", "Alpha", "Zulu"]);
    assert!(listed[0].favorite);
    assert!(listed.iter().all(|host| !host.production));
    assert!(listed
        .iter()
        .all(|host| host.id.starts_with("saved-profile-")));
    // What a person sees to tell hosts apart is the manager's own public target.
    assert_eq!(listed[0].target, "operator@mid.example.test:2222");
}

#[test]
fn an_unknown_host_is_missing_and_never_unavailable_once_the_manager_has_loaded() {
    let temporary = tempfile::tempdir().unwrap();
    save(
        temporary.path(),
        vec![profile("one", "One", "one.example.test", false)],
    );
    let hosts = SshHosts::new(open(temporary.path()));
    assert_eq!(hosts.lookup("saved-profile-nope"), HostLookup::Missing);
    assert_eq!(hosts.standing("saved-profile-nope"), HostStanding::NotSaved);
    assert_eq!(hosts.name_of("saved-profile-nope"), None);
}

#[test]
fn a_shortcut_inserts_the_managers_own_command_and_nothing_more() {
    let temporary = tempfile::tempdir().unwrap();
    save(
        temporary.path(),
        vec![profile("one", "One", "one.example.test", false)],
    );
    let runtime = open(temporary.path());
    let id = id_named(&runtime, "One");
    let hosts = SshHosts::new(runtime.clone());

    let HostLookup::Ready(ready) = hosts.lookup(&id) else {
        panic!("a saved host with a plain login must be ready");
    };
    assert_eq!(ready.host.display_name, "One");
    assert!(!ready.production);
    let managers_command = runtime
        .prepare_direct_openssh(&id)
        .unwrap()
        .user_owned_command();
    assert_eq!(ready.host.command, managers_command);
    assert!(ready.host.command.starts_with("ssh "));
    assert!(ready
        .host
        .command
        .ends_with(" -l operator -p 2222 one.example.test"));

    // Logging in inserts the manager's command exactly.
    let login = expand_ssh_host(&shortcut(Some(&id), None), ShellKind::Bash, &ready.host)
        .unwrap();
    assert_eq!(login.command, managers_command);

    // A command on the host follows the destination as one quoted word.
    let remote = expand_ssh_host(
        &shortcut(Some(&id), Some("sudo systemctl status nginx")),
        ShellKind::Bash,
        &ready.host,
    )
    .unwrap();
    assert_eq!(
        remote.command,
        format!("{managers_command} 'sudo systemctl status nginx'")
    );
    let powershell = expand_ssh_host(
        &shortcut(Some(&id), Some("echo 'hi'")),
        ShellKind::Powershell,
        &ready.host,
    )
    .unwrap();
    assert_eq!(
        powershell.command,
        format!("{managers_command} 'echo ''hi'''")
    );
}

#[test]
fn a_host_changed_in_the_manager_changes_every_shortcut_that_names_it() {
    let temporary = tempfile::tempdir().unwrap();
    save(
        temporary.path(),
        vec![profile("one", "One", "old.example.test", false)],
    );
    let id = id_named(&open(temporary.path()), "One");
    let action = shortcut(Some(&id), None);

    let before = {
        let hosts = SshHosts::new(open(temporary.path()));
        let HostLookup::Ready(ready) = hosts.lookup(&id) else {
            panic!("ready")
        };
        expand_ssh_host(&action, ShellKind::Bash, &ready.host)
            .unwrap()
            .command
    };
    assert!(before.ends_with("old.example.test"), "{before}");

    // The person edits the host in the manager: a new name and a new address,
    // the same host. The shortcut is not touched.
    let store =
        ConnectionLibraryStore::open(temporary.path().join("connections")).unwrap();
    let current = store.load().unwrap().document;
    let mut edited = profile("one", "One (moved)", "new.example.test", false);
    edited.revision = 2;
    let preview =
        preview_library_edit(&current, LibraryEdit::put_profile(Some(1), edited))
            .unwrap();
    store.commit_edit(&preview).unwrap();

    let runtime = open(temporary.path());
    let hosts = SshHosts::new(runtime);
    assert_eq!(
        hosts.standing(&id),
        HostStanding::Saved("One (moved)".to_owned())
    );
    let HostLookup::Ready(ready) = hosts.lookup(&id) else {
        panic!("the same identifier must still find the host after an edit")
    };
    let after = expand_ssh_host(&action, ShellKind::Bash, &ready.host)
        .unwrap()
        .command;
    assert!(after.ends_with("new.example.test"), "{after}");
    assert!(!after.contains("old.example.test"));
}

#[test]
fn a_host_with_saved_port_forwards_keeps_them_before_the_destination() {
    let temporary = tempfile::tempdir().unwrap();
    let mut forwarding = profile("fwd", "Forwarding", "fwd.example.test", false);
    forwarding.tunnels = vec![
        TunnelDefinitionV1::local_loopback("l", 8080, "db.internal", 5432),
        TunnelDefinitionV1::dynamic_loopback("d", 1080),
    ];
    save(temporary.path(), vec![forwarding]);
    let runtime = open(temporary.path());
    let id = id_named(&runtime, "Forwarding");
    let hosts = SshHosts::new(runtime.clone());

    let HostLookup::Ready(ready) = hosts.lookup(&id) else {
        panic!("a saved host with port forwards must be ready");
    };
    let managers_command = runtime
        .prepare_direct_openssh(&id)
        .unwrap()
        .user_owned_command();
    assert_eq!(ready.host.command, managers_command);
    assert!(managers_command.contains("8080:db.internal:5432"));
    assert!(managers_command.contains("1080"));

    // The shortcut adds nothing of its own: the command on the host is one
    // quoted word after the destination, past every forward.
    let remote = expand_ssh_host(
        &shortcut(Some(&id), Some("uptime")),
        ShellKind::Bash,
        &ready.host,
    )
    .unwrap();
    assert_eq!(remote.command, format!("{managers_command} 'uptime'"));
    let destination = remote.command.find("fwd.example.test").unwrap();
    assert!(remote.command.find("8080:db.internal:5432").unwrap() < destination);
    assert!(remote.command.find("1080").unwrap() < destination);
    assert!(remote.command.find("'uptime'").unwrap() > destination);
}

#[test]
fn a_production_host_is_marked_so_the_review_can_ask_twice() {
    let temporary = tempfile::tempdir().unwrap();
    save(
        temporary.path(),
        vec![profile("one", "One", "one.example.test", false)],
    );
    let runtime = open(temporary.path());
    let id = id_named(&runtime, "One");
    let review = runtime
        .review_metadata_change(&id, None, Some(vec!["production".into()]))
        .unwrap();
    runtime
        .apply_metadata_change(review, Box::new(|| {}))
        .unwrap();
    assert!(runtime.wait_for_settled(Duration::from_secs(5)));

    let hosts = SshHosts::new(runtime);
    assert!(hosts.hosts()[0].production);
    let HostLookup::Ready(ready) = hosts.lookup(&id) else {
        panic!("ready")
    };
    assert!(ready.production);
}

#[test]
fn a_host_that_signs_in_through_a_vault_cannot_be_turned_into_a_command() {
    let temporary = tempfile::tempdir().unwrap();
    let store =
        ConnectionLibraryStore::open(temporary.path().join("connections")).unwrap();
    let preview = preview_library_edit(
        &ConnectionLibraryDocument::default(),
        LibraryEdit::PutCredentialSource {
            expected_entity_revision: None,
            source: CredentialSourceV1 {
                schema_version: 1,
                id: "team-vault".into(),
                revision: 1,
                display_name: "Team vault".into(),
                provider: CredentialProvider::OnePassword,
                endpoint: SshAgentEndpoint::System,
            },
        },
    )
    .unwrap();
    let document = store.commit_edit(&preview).unwrap();
    let mut bound = profile("vaulted", "Vaulted", "vault.example.test", false);
    bound.identity.owner = "credential-source".into();
    bound.identity.reference = OpaqueReference::new("team-vault");
    let preview =
        preview_library_edit(&document, LibraryEdit::put_profile(None, bound)).unwrap();
    store.commit_edit(&preview).unwrap();

    let runtime = open(temporary.path());
    let id = id_named(&runtime, "Vaulted");
    let hosts = SshHosts::new(runtime);
    // It is still a saved host, so it is listed and named, but it has no command
    // to show, and a shortcut says so instead of guessing one.
    assert_eq!(
        hosts.standing(&id),
        HostStanding::Saved("Vaulted".to_owned())
    );
    assert_eq!(hosts.lookup(&id), HostLookup::Unsupported);
}

#[test]
fn hosts_read_from_ssh_files_are_not_offered_because_they_exist_only_for_the_session() {
    let temporary = tempfile::tempdir().unwrap();
    save(
        temporary.path(),
        vec![profile("one", "One", "one.example.test", false)],
    );
    let runtime = open(temporary.path());
    let config = temporary.path().join("config");
    std::fs::write(&config, "Host scanned\n  HostName scanned.example.test\n").unwrap();
    let grant =
        InventoryGrant::new("fixture", temporary.path(), [&config], GrantKind::User)
            .unwrap();
    runtime.request_explicit_scan(vec![grant]);
    assert!(runtime.wait_for_settled(Duration::from_secs(5)));
    assert_eq!(
        runtime.catalog().len(),
        2,
        "the scan must have added a host"
    );

    let hosts = SshHosts::new(runtime.clone());
    let names: Vec<String> = hosts.hosts().into_iter().map(|host| host.name).collect();
    assert_eq!(names, ["One"]);
    let scanned = runtime
        .catalog()
        .iter()
        .find(|entry| entry.summary.display_name != "One")
        .unwrap()
        .summary
        .id
        .clone();
    assert_eq!(hosts.lookup(&scanned), HostLookup::Missing);
    assert_eq!(hosts.name_of(&scanned), None);
}

#[test]
fn reading_hosts_changes_nothing_in_the_manager() {
    let temporary = tempfile::tempdir().unwrap();
    save(
        temporary.path(),
        vec![profile("one", "One", "one.example.test", false)],
    );
    let runtime = open(temporary.path());
    let before = runtime.catalog();
    let library = std::fs::read(
        temporary
            .path()
            .join("connections")
            .read_dir()
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path(),
    )
    .unwrap();
    let hosts = SshHosts::new(runtime.clone());
    for _ in 0..20 {
        let _ = hosts.hosts();
        let id = before[0].summary.id.clone();
        let _ = hosts.lookup(&id);
        let _ = hosts.standing(&id);
        let _ = hosts.name_of(&id);
    }
    assert_eq!(runtime.catalog(), before);
    let after = std::fs::read(
        temporary
            .path()
            .join("connections")
            .read_dir()
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path(),
    )
    .unwrap();
    assert_eq!(library, after);
}

#[test]
fn a_saved_shortcut_survives_a_restart_and_holds_only_the_identifier() {
    use automexia_terminal::automexia::quick_actions::{
        QuickActionService, QuickActionStore,
    };
    let root = tempfile::tempdir().unwrap();
    let action = shortcut(Some("saved-profile-3f9a6c0be0a1d5c4"), Some("uptime"));
    {
        let store =
            QuickActionStore::open_or_create(root.path().join("actions")).unwrap();
        let service = QuickActionService::open(store).unwrap();
        service.create(0, action.clone()).unwrap();
    }
    let store = QuickActionStore::open_or_create(root.path().join("actions")).unwrap();
    let service = QuickActionService::open(store).unwrap();
    let snapshot = service.snapshot();
    assert_eq!(snapshot.actions().document().actions, [action]);
    // The file on disk names the host by identifier and holds nothing that
    // names a machine, an account or a key.
    let mut found = false;
    for entry in walk(&root.path().join("actions")) {
        let text = std::fs::read_to_string(&entry).unwrap_or_default();
        if text.contains("ssh-host") {
            found = true;
            assert!(text.contains("saved-profile-3f9a6c0be0a1d5c4"));
            for forbidden in ["operator", "example.test", "2222", "IdentityFile"] {
                assert!(!text.contains(forbidden), "{forbidden} in {text}");
            }
        }
    }
    assert!(found, "the saved shortcut must be in the actions folder");
}

fn walk(directory: &std::path::Path) -> Vec<std::path::PathBuf> {
    let mut files = Vec::new();
    for entry in std::fs::read_dir(directory).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            files.extend(walk(&path));
        } else {
            files.push(path);
        }
    }
    files
}
