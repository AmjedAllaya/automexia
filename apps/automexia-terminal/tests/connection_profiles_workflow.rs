use automexia_connectivity::connections::*;
use automexia_terminal::automexia::connections::*;
use automexia_ui_model::connection_hub::HubKey;
use std::time::Duration;

fn settle(runtime: &ConnectionHubRuntime) {
    assert!(runtime.wait_for_settled(Duration::from_secs(5)));
}
fn enter(editor: &mut ProfileEditor, focus: ProfileFocus, value: &str) {
    editor.apply(ProfileAction::Focus(focus));
    editor.apply(ProfileAction::SelectAll);
    editor.apply(ProfileAction::Append(value.into()));
}
fn new_draft(editor: &mut ProfileEditor) {
    editor.apply(ProfileAction::Add);
    enter(editor, ProfileFocus::Name, "Team shell");
    enter(editor, ProfileFocus::Host, "shell.example.test");
    enter(editor, ProfileFocus::User, "operator");
    enter(editor, ProfileFocus::Port, "2222");
}
fn save(
    runtime: &ConnectionHubRuntime,
    editor: &mut ProfileEditor,
    action: ProfileAction,
) {
    let ProfileEffect::Save { revision, edit } = editor.apply(action) else {
        panic!("missing reviewed save intent: {:?}", editor.notice);
    };
    editor.pending = Some(
        runtime
            .apply_library_edit(revision, edit, Box::new(|| {}))
            .unwrap(),
    );
    settle(runtime);
    let snapshot = runtime.snapshot();
    editor.sync(&snapshot.library, &snapshot.library_change);
    assert!(editor.pending.is_none());
    assert!(matches!(
        snapshot.library_change,
        HubMetadataChangeState::Applied { .. }
    ));
}

#[test]
fn saved_connection_create_edit_reopen_and_confirmed_remove_use_one_library() {
    let temporary = tempfile::tempdir().unwrap();
    let runtime = ConnectionHubRuntime::open_at_root(temporary.path());
    settle(&runtime);
    let mut editor = ProfileEditor::new(&runtime.snapshot().library);
    new_draft(&mut editor);
    save(&runtime, &mut editor, ProfileAction::Save);
    assert_eq!(runtime.catalog().len(), 1);
    let id = runtime.catalog()[0].summary.id.clone();
    let prepared = runtime.prepare_direct_openssh(&id).unwrap();
    assert_eq!(
        prepared.profile().public_target,
        "operator@shell.example.test:2222"
    );
    editor.apply(ProfileAction::Edit);
    enter(&mut editor, ProfileFocus::Name, "Renamed shell");
    save(&runtime, &mut editor, ProfileAction::Save);
    assert_eq!(runtime.catalog()[0].summary.id, id);
    assert_eq!(runtime.catalog()[0].summary.display_name, "Renamed shell");
    drop(runtime);
    let runtime = ConnectionHubRuntime::open_at_root(temporary.path());
    settle(&runtime);
    let mut editor = ProfileEditor::new(&runtime.snapshot().library);
    assert_eq!(editor.library.profiles.profiles.len(), 1);
    editor.apply(ProfileAction::Remove);
    assert_eq!(editor.focus, ProfileFocus::Cancel);
    editor.apply(ProfileAction::Key(HubKey::Enter));
    assert!(!editor.confirming_remove);
    editor.apply(ProfileAction::Remove);
    editor.apply(ProfileAction::Key(HubKey::Tab));
    save(&runtime, &mut editor, ProfileAction::Key(HubKey::Enter));
    assert!(runtime.catalog().is_empty());
}

#[test]
fn saved_connection_takes_ipv6_and_a_pasted_destination_in_one_step() {
    let temporary = tempfile::tempdir().unwrap();
    let runtime = ConnectionHubRuntime::open_at_root(temporary.path());
    settle(&runtime);
    let mut editor = ProfileEditor::new(&runtime.snapshot().library);
    editor.apply(ProfileAction::Add);
    enter(&mut editor, ProfileFocus::Name, "Lab IPv6");
    enter(
        &mut editor,
        ProfileFocus::Host,
        "operator@[2001:db8::1]:2222",
    );
    let draft = editor.draft.as_ref().unwrap();
    assert_eq!(draft.host, "2001:db8::1");
    assert_eq!(draft.user, "operator");
    assert_eq!(draft.port, "2222");
    save(&runtime, &mut editor, ProfileAction::Save);

    let id = runtime.catalog()[0].summary.id.clone();
    let prepared = runtime.prepare_direct_openssh(&id).unwrap();
    assert_eq!(
        prepared.profile().public_target,
        "operator@[2001:db8::1]:2222"
    );
    assert!(prepared
        .user_owned_command()
        .ends_with(" -l operator -p 2222 2001:db8::1"));

    // The saved address reopens as the same exact host, and a paste appended to
    // an existing host is plain text that the strict save check still refuses.
    editor.apply(ProfileAction::Edit);
    assert_eq!(editor.draft.as_ref().unwrap().host, "2001:db8::1");
    editor.apply(ProfileAction::Focus(ProfileFocus::Host));
    editor.apply(ProfileAction::Append("@evil".into()));
    assert_eq!(editor.draft.as_ref().unwrap().host, "2001:db8::1@evil");
    assert!(matches!(
        editor.apply(ProfileAction::Save),
        ProfileEffect::None
    ));
    assert!(editor.notice.is_some());
}

#[test]
fn saved_connection_binding_stays_external_and_never_falls_back_to_another_identity() {
    let temporary = tempfile::tempdir().unwrap();
    let runtime = ConnectionHubRuntime::open_at_root(temporary.path());
    settle(&runtime);
    runtime
        .apply_library_edit(
            0,
            LibraryEdit::PutCredentialSource {
                expected_entity_revision: None,
                source: CredentialSourceV1 {
                    schema_version: 1,
                    id: "team-agent".into(),
                    revision: 1,
                    display_name: "Team vault".into(),
                    provider: CredentialProvider::OnePassword,
                    endpoint: SshAgentEndpoint::System,
                },
            },
            Box::new(|| {}),
        )
        .unwrap();
    settle(&runtime);
    let mut editor = ProfileEditor::new(&runtime.snapshot().library);
    new_draft(&mut editor);
    editor.apply(ProfileAction::CycleSource(true));
    assert_eq!(editor.source_label(), "Team vault");
    // A connection has one answer to how it signs in.
    enter(&mut editor, ProfileFocus::KeyFile, "~/.ssh/id_team");
    assert!(matches!(
        editor.apply(ProfileAction::Save),
        ProfileEffect::None
    ));
    assert_eq!(editor.problem_field, Some(ProfileFocus::KeyFile));
    editor.apply(ProfileAction::SelectAll);
    editor.apply(ProfileAction::Backspace);
    save(&runtime, &mut editor, ProfileAction::Save);
    assert_eq!(
        editor.library.profiles.profiles[0]
            .identity
            .reference
            .as_str(),
        "team-agent"
    );
    assert!(editor.library.profiles.profiles[0]
        .approval_fingerprint
        .is_none());
    assert!(runtime
        .prepare_direct_openssh(&runtime.catalog()[0].summary.id)
        .is_err());
    runtime
        .apply_library_edit(
            editor.library.revision,
            LibraryEdit::RemoveCredentialSource {
                expected_entity_revision: 1,
                source_id: "team-agent".into(),
            },
            Box::new(|| {}),
        )
        .unwrap();
    settle(&runtime);
    assert!(matches!(
        runtime.snapshot().library_change,
        HubMetadataChangeState::Error { .. }
    ));
    assert_eq!(
        runtime
            .snapshot()
            .library
            .document
            .credential_sources
            .sources
            .len(),
        1
    );
}

#[test]
fn saved_connection_editor_traps_focus_rejects_commands_and_preserves_cancelled_draft_data(
) {
    let mut editor = ProfileEditor::new(&HubLibrarySnapshot::default());
    new_draft(&mut editor);
    editor.apply(ProfileAction::Focus(ProfileFocus::Name));
    // Ten stops (seven text fields, source, Save, Cancel) walked twice come
    // back to the start without ever leaving the form.
    for _ in 0..2 * (ProfileFocus::TEXT.len() + 3) {
        editor.apply(ProfileAction::Key(HubKey::Tab));
        assert!(!matches!(
            editor.focus,
            ProfileFocus::List | ProfileFocus::Add | ProfileFocus::Close
        ));
    }
    assert_eq!(editor.focus, ProfileFocus::Name);
    enter(&mut editor, ProfileFocus::Host, "server;touch marker");
    assert!(matches!(
        editor.apply(ProfileAction::Save),
        ProfileEffect::None
    ));
    assert!(editor.notice.is_some());
    enter(&mut editor, ProfileFocus::Host, "server\nwhoami");
    assert_eq!(editor.draft.as_ref().unwrap().host, "server;touch marker");
    editor.apply(ProfileAction::Key(HubKey::Escape));
    assert!(editor.draft.is_none());
    assert!(editor.library.profiles.profiles.is_empty());
    assert!(matches!(
        editor.apply(ProfileAction::Key(HubKey::Escape)),
        ProfileEffect::Close
    ));
}

#[test]
fn saved_connection_stale_draft_and_unrelated_completion_cannot_overwrite_current_library(
) {
    let temporary = tempfile::tempdir().unwrap();
    let runtime = ConnectionHubRuntime::open_at_root(temporary.path());
    settle(&runtime);
    let mut stale = ProfileEditor::new(&runtime.snapshot().library);
    new_draft(&mut stale);
    let mut first = ProfileEditor::new(&runtime.snapshot().library);
    new_draft(&mut first);
    save(&runtime, &mut first, ProfileAction::Save);
    stale.sync(
        &runtime.snapshot().library,
        &runtime.snapshot().library_change,
    );
    let ProfileEffect::Save { revision, edit } = stale.apply(ProfileAction::Save) else {
        panic!("missing save");
    };
    assert_eq!(
        runtime.apply_library_edit(revision, edit, Box::new(|| {})),
        Err(HubRuntimeErrorCode::StaleReview)
    );
    stale.pending = Some(999);
    stale.sync(
        &runtime.snapshot().library,
        &runtime.snapshot().library_change,
    );
    assert_eq!(stale.pending, Some(999));
    assert!(stale.draft.is_some());
    assert!(matches!(
        stale.apply(ProfileAction::Key(HubKey::Escape)),
        ProfileEffect::Close
    ));
    assert_eq!(stale.pending, Some(999));
    stale.sync(
        &runtime.snapshot().library,
        &HubMetadataChangeState::Applied {
            request: 1000,
            revision: 2,
        },
    );
    assert!(stale.pending.is_none());
    assert!(stale.draft.is_some());
    assert!(stale.notice.unwrap().contains("verify"));
    assert_eq!(runtime.catalog().len(), 1);
}

#[test]
fn saved_connections_overlay_owns_text_input_and_blocks_outer_sections() {
    let temporary = tempfile::tempdir().unwrap();
    let runtime = ConnectionHubRuntime::open_at_root(temporary.path());
    settle(&runtime);
    let mut controller = ConnectionHubController::new(runtime);
    controller.open("fixture");
    assert!(controller.open_profiles());
    controller.profile_action(ProfileAction::Add, Box::new(|| {}));
    assert!(!controller.open_connections());
    assert!(!controller.open_credentials());
    assert!(!controller.can_begin_literal_destination_entry());
    assert!(controller.text_input_active());
    assert!(controller.commit_ime("漢字"));
    assert_eq!(
        controller
            .profile_editor()
            .unwrap()
            .draft
            .as_ref()
            .unwrap()
            .name,
        "漢字"
    );
    controller.profile_action(ProfileAction::Key(HubKey::Escape), Box::new(|| {}));
    assert!(controller.profile_editor().is_some());
    controller.profile_action(ProfileAction::Key(HubKey::Escape), Box::new(|| {}));
    assert!(controller.profile_editor().is_none());
    assert!(controller.open_credentials());
}

#[test]
fn text_a_field_refuses_is_reported_instead_of_silently_dropped() {
    let mut editor = ProfileEditor::new(&HubLibrarySnapshot::default());
    editor.apply(ProfileAction::Add);
    enter(&mut editor, ProfileFocus::Name, "Team shell");
    assert!(editor.notice.is_none());

    // A paste that does not fit changes nothing and says so, to the eye and to
    // a screen reader.
    editor.apply(ProfileAction::Append("x".repeat(300)));
    assert_eq!(editor.draft.as_ref().unwrap().name, "Team shell");
    assert!(editor
        .notice
        .is_some_and(|notice| notice.contains("longer")));
    assert!(editor
        .accessibility_tree()
        .iter()
        .any(|node| node.id == "saved-connection-notice" && node.live));

    // The next accepted edit clears the refusal.
    editor.apply(ProfileAction::Append(" 2".into()));
    assert_eq!(editor.draft.as_ref().unwrap().name, "Team shell 2");
    assert!(editor.notice.is_none());

    // Control and bidirectional characters are refused with their own reason.
    for hostile in ["\u{202e}", "\n", "\u{061c}"] {
        editor.apply(ProfileAction::Append(hostile.into()));
        assert_eq!(editor.draft.as_ref().unwrap().name, "Team shell 2");
        assert!(
            editor
                .notice
                .is_some_and(|notice| notice.contains("characters")),
            "{hostile:?}"
        );
        // Deleting is an accepted edit too, so it clears the refusal; put the
        // character back so every round starts from the same text.
        editor.apply(ProfileAction::Backspace);
        assert!(editor.notice.is_none());
        editor.apply(ProfileAction::Append("2".into()));
    }

    // A field with a short limit refuses the same way, and a refused paste is
    // a refusal only: it never stores part of the text.
    editor.apply(ProfileAction::Focus(ProfileFocus::Port));
    editor.apply(ProfileAction::SelectAll);
    editor.apply(ProfileAction::Append("2222".into()));
    editor.apply(ProfileAction::Append("22".into()));
    assert_eq!(editor.draft.as_ref().unwrap().port, "2222");
    assert!(editor
        .notice
        .is_some_and(|notice| notice.contains("longer")));
    editor.apply(ProfileAction::Append("2".into()));
    assert_eq!(editor.draft.as_ref().unwrap().port, "22222");
    assert!(editor.notice.is_none());
}

#[test]
fn saved_connection_keeps_port_forwards_through_save_review_edit_and_clear() {
    let temporary = tempfile::tempdir().unwrap();
    let runtime = ConnectionHubRuntime::open_at_root(temporary.path());
    settle(&runtime);
    let mut editor = ProfileEditor::new(&runtime.snapshot().library);
    new_draft(&mut editor);
    enter(
        &mut editor,
        ProfileFocus::Forwards,
        "L8080:db.internal:5432 R9000:localhost:3000 D1080",
    );
    save(&runtime, &mut editor, ProfileAction::Save);

    // The reviewed command carries exactly the typed forwards, every listener on
    // loopback, and the review plan lists each one.
    let id = runtime.catalog()[0].summary.id.clone();
    let prepared = runtime.prepare_direct_openssh(&id).unwrap();
    assert_eq!(prepared.tunnel_plan().descriptors().len(), 3);
    let command = prepared.user_owned_command();
    for expected in [
        " -L 127.0.0.1:8080:db.internal:5432",
        " -R 127.0.0.1:9000:localhost:3000",
        " -D 127.0.0.1:1080",
        " -l operator -p 2222",
    ] {
        assert!(command.contains(expected), "{expected}: {command}");
    }
    assert!(command.ends_with(" shell.example.test"), "{command}");
    assert!(!command.contains('\n'));

    // Reopening shows the same notation, and saving without touching it keeps
    // the stored definitions as they were.
    editor.apply(ProfileAction::Edit);
    assert_eq!(
        editor.draft.as_ref().unwrap().forwards,
        "L8080:db.internal:5432 R9000:localhost:3000 D1080"
    );
    let stored = editor.library.profiles.profiles[0].tunnels.clone();
    enter(&mut editor, ProfileFocus::Name, "Renamed shell");
    save(&runtime, &mut editor, ProfileAction::Save);
    assert_eq!(
        runtime.snapshot().library.document.profiles.profiles[0].tunnels,
        stored
    );

    // Changing one entry rewrites the list; clearing the field removes it all.
    editor.apply(ProfileAction::Edit);
    enter(
        &mut editor,
        ProfileFocus::Forwards,
        "L8081:db.internal:5432",
    );
    save(&runtime, &mut editor, ProfileAction::Save);
    let prepared = runtime.prepare_direct_openssh(&id).unwrap();
    assert_eq!(prepared.tunnel_plan().descriptors().len(), 1);
    assert!(prepared
        .user_owned_command()
        .contains(" -L 127.0.0.1:8081:db.internal:5432"));

    editor.apply(ProfileAction::Edit);
    enter(&mut editor, ProfileFocus::Forwards, "");
    save(&runtime, &mut editor, ProfileAction::Save);
    let prepared = runtime.prepare_direct_openssh(&id).unwrap();
    assert!(prepared.tunnel_plan().is_empty());
    assert!(!prepared.user_owned_command().contains(" -L "));
}

#[test]
fn saved_connection_refuses_unusable_forwards_with_a_reason_and_keeps_the_draft() {
    let temporary = tempfile::tempdir().unwrap();
    let runtime = ConnectionHubRuntime::open_at_root(temporary.path());
    settle(&runtime);
    let mut editor = ProfileEditor::new(&runtime.snapshot().library);
    new_draft(&mut editor);
    for (text, reason) in [
        ("L0:db:22", "1 to 65535"),
        ("X8080:db:22", "L (local)"),
        ("L8080:db", "PORT:HOST:PORT"),
        ("L8080:db:22 L8080:other:23", "same port"),
        ("L8080:a b:22", "PORT:HOST:PORT"),
        ("L8080:-oProxyCommand=x:22", "name or IP"),
        ("L127.0.0.1:8080:db:22", "no bind address"),
    ] {
        enter(&mut editor, ProfileFocus::Forwards, text);
        editor.apply(ProfileAction::Focus(ProfileFocus::Save));
        assert!(
            matches!(editor.apply(ProfileAction::Save), ProfileEffect::None),
            "{text}"
        );
        assert!(
            editor.notice.is_some_and(|notice| notice.contains(reason)),
            "{text}: {:?}",
            editor.notice
        );
        // The field that needs a change takes focus, and nothing typed is lost.
        assert_eq!(editor.focus, ProfileFocus::Forwards, "{text}");
        assert_eq!(editor.draft.as_ref().unwrap().forwards, text);
        assert_eq!(editor.draft.as_ref().unwrap().name, "Team shell");
    }
    assert!(runtime.catalog().is_empty());

    // A paste with a line break is refused whole, like every other field.
    enter(&mut editor, ProfileFocus::Forwards, "D1080");
    editor.apply(ProfileAction::Append("\nD1081".into()));
    assert_eq!(editor.draft.as_ref().unwrap().forwards, "D1080");
    assert!(editor
        .notice
        .is_some_and(|notice| notice.contains("characters")));
}

fn put_profile_directly(
    runtime: &ConnectionHubRuntime,
    change: impl FnOnce(&mut ConnectionProfileV1),
) {
    let mut profile = runtime.snapshot().library.document.profiles.profiles[0].clone();
    let expected = profile.revision;
    change(&mut profile);
    profile.revision = expected + 1;
    let revision = runtime.snapshot().library.revision;
    runtime
        .apply_library_edit(
            revision,
            LibraryEdit::put_profile(Some(expected), profile),
            Box::new(|| {}),
        )
        .unwrap();
    settle(runtime);
}

#[test]
fn saved_connection_forwards_written_elsewhere_keep_their_ids_or_stay_out_of_the_editor()
{
    let temporary = tempfile::tempdir().unwrap();
    let runtime = ConnectionHubRuntime::open_at_root(temporary.path());
    settle(&runtime);
    let mut editor = ProfileEditor::new(&runtime.snapshot().library);
    new_draft(&mut editor);
    enter(&mut editor, ProfileFocus::Forwards, "L8080:db:22");
    save(&runtime, &mut editor, ProfileAction::Save);

    // A loopback forward with an id of its own opens in the editor, and saving
    // another field keeps that id.
    put_profile_directly(&runtime, |profile| {
        profile.tunnels[0].id = "database".into();
    });
    let mut editor = ProfileEditor::new(&runtime.snapshot().library);
    editor.apply(ProfileAction::Edit);
    assert_eq!(editor.draft.as_ref().unwrap().forwards, "L8080:db:22");
    enter(&mut editor, ProfileFocus::Name, "Renamed shell");
    save(&runtime, &mut editor, ProfileAction::Save);
    let profiles = runtime.snapshot().library.document.profiles.clone();
    assert_eq!(profiles.profiles[0].display_name, "Renamed shell");
    assert_eq!(profiles.profiles[0].tunnels[0].id, "database");

    // A definition with a wider listener is not rewritten by the editor: it
    // refuses to open and says why.
    put_profile_directly(&runtime, |profile| {
        profile.tunnels[0].bind_address = "0.0.0.0".into();
    });
    let mut editor = ProfileEditor::new(&runtime.snapshot().library);
    editor.apply(ProfileAction::Edit);
    assert!(editor.draft.is_none());
    assert!(editor
        .notice
        .is_some_and(|notice| notice.contains("advanced settings")));
}

#[test]
fn duplicating_a_saved_connection_creates_a_new_one_and_leaves_the_original_alone() {
    let temporary = tempfile::tempdir().unwrap();
    let runtime = ConnectionHubRuntime::open_at_root(temporary.path());
    settle(&runtime);
    let mut editor = ProfileEditor::new(&runtime.snapshot().library);
    new_draft(&mut editor);
    enter(
        &mut editor,
        ProfileFocus::Forwards,
        "L8080:db.internal:5432 D1080",
    );
    save(&runtime, &mut editor, ProfileAction::Save);
    let original = runtime.snapshot().library.document.profiles.profiles[0].clone();

    // The copy opens as a new draft with every detail of the original and a
    // name that says it is a copy; nothing is saved until Save.
    editor.apply(ProfileAction::Duplicate);
    let draft = editor.draft.as_ref().unwrap();
    assert_eq!(draft.name, "Team shell copy");
    assert_eq!(draft.host, "shell.example.test");
    assert_eq!(draft.user, "operator");
    assert_eq!(draft.port, "2222");
    assert_eq!(draft.forwards, "L8080:db.internal:5432 D1080");
    assert_eq!(editor.focus, ProfileFocus::Name);
    assert_eq!(runtime.catalog().len(), 1);
    save(&runtime, &mut editor, ProfileAction::Save);

    let profiles = runtime
        .snapshot()
        .library
        .document
        .profiles
        .profiles
        .clone();
    assert_eq!(profiles.len(), 2);
    assert_eq!(profiles[0], original, "the original is untouched");
    let copy = &profiles[1];
    assert_ne!(copy.id, original.id);
    assert_eq!(copy.display_name, "Team shell copy");
    assert_eq!(copy.transport, original.transport);
    assert_eq!(copy.tunnels, original.tunnels);
    assert_eq!(copy.identity, original.identity);
    assert_eq!(runtime.catalog().len(), 2);
    for entry in runtime.catalog().iter() {
        let prepared = runtime.prepare_direct_openssh(&entry.summary.id).unwrap();
        assert!(prepared
            .user_owned_command()
            .contains(" -L 127.0.0.1:8080:db.internal:5432"));
    }

    // A second copy of the same connection is numbered, and a copy can be
    // renamed while it is still a draft.
    editor.apply(ProfileAction::Select(0));
    editor.apply(ProfileAction::Duplicate);
    assert_eq!(editor.draft.as_ref().unwrap().name, "Team shell copy 2");
    enter(&mut editor, ProfileFocus::Name, "Team shell staging");
    save(&runtime, &mut editor, ProfileAction::Save);
    let names = runtime
        .snapshot()
        .library
        .document
        .profiles
        .profiles
        .iter()
        .map(|p| p.display_name.clone())
        .collect::<Vec<_>>();
    assert_eq!(
        names,
        ["Team shell", "Team shell copy", "Team shell staging"]
    );

    // Cancelling a copy saves nothing.
    editor.apply(ProfileAction::Duplicate);
    assert!(editor.draft.is_some());
    editor.apply(ProfileAction::Cancel);
    assert!(editor.draft.is_none());
    assert_eq!(runtime.catalog().len(), 3);
}

#[test]
fn duplicating_refuses_an_empty_list_and_a_profile_with_advanced_settings() {
    let temporary = tempfile::tempdir().unwrap();
    let runtime = ConnectionHubRuntime::open_at_root(temporary.path());
    settle(&runtime);

    // Nothing to copy from an empty list.
    let mut editor = ProfileEditor::new(&runtime.snapshot().library);
    editor.apply(ProfileAction::Duplicate);
    assert!(editor.draft.is_none());

    new_draft(&mut editor);
    save(&runtime, &mut editor, ProfileAction::Save);

    // A profile with an environment stays in its library definition, so it
    // cannot be copied through the form either.
    put_profile_directly(&runtime, |profile| {
        profile.capsule.public_environment = vec![PublicEnvironmentBinding {
            name: "REGION".into(),
            value: "example".into(),
        }];
    });
    let mut editor = ProfileEditor::new(&runtime.snapshot().library);
    editor.apply(ProfileAction::Duplicate);
    assert!(editor.draft.is_none());
    assert!(editor
        .notice
        .is_some_and(|notice| notice.contains("advanced settings")));
}

#[test]
fn duplicate_is_part_of_the_list_focus_order_and_the_accessibility_tree() {
    let mut editor = ProfileEditor::new(&HubLibrarySnapshot::default());
    let mut seen = Vec::new();
    for _ in 0..6 {
        editor.apply(ProfileAction::Key(HubKey::Tab));
        seen.push(editor.focus);
    }
    assert_eq!(
        seen,
        [
            ProfileFocus::Add,
            ProfileFocus::Edit,
            ProfileFocus::Duplicate,
            ProfileFocus::Remove,
            ProfileFocus::Close,
            ProfileFocus::List,
        ]
    );
    editor.apply(ProfileAction::Focus(ProfileFocus::Duplicate));
    assert!(matches!(
        editor.apply(ProfileAction::Key(HubKey::Enter)),
        ProfileEffect::None
    ));
    let tree = editor.accessibility_tree();
    let node = tree
        .iter()
        .find(|node| node.id == "saved-connection-duplicate")
        .unwrap();
    assert_eq!(node.name, "Duplicate connection");
    assert!(node.selected && node.focusable);
}

#[test]
fn a_refused_save_marks_the_field_to_change_and_editing_it_settles_the_refusal() {
    let temporary = tempfile::tempdir().unwrap();
    let runtime = ConnectionHubRuntime::open_at_root(temporary.path());
    settle(&runtime);
    let mut editor = ProfileEditor::new(&runtime.snapshot().library);
    editor.apply(ProfileAction::Add);
    assert!(editor.problem_field.is_none());
    assert!(!editor.notice_is_problem());

    // Each refusal names its own field, moves the cursor there and keeps
    // everything else as typed.
    for (name, host, user, port, field) in [
        ("", "", "", "", ProfileFocus::Host),
        ("Team shell", "", "", "", ProfileFocus::Host),
        ("Team shell", "bad host;rm", "", "", ProfileFocus::Host),
        (
            "Team shell",
            "shell.example.test",
            "bad user",
            "",
            ProfileFocus::User,
        ),
        (
            "Team shell",
            "shell.example.test",
            "",
            "70000",
            ProfileFocus::Port,
        ),
    ] {
        enter(&mut editor, ProfileFocus::Name, name);
        enter(&mut editor, ProfileFocus::Host, host);
        enter(&mut editor, ProfileFocus::User, user);
        enter(&mut editor, ProfileFocus::Port, port);
        editor.apply(ProfileAction::Focus(ProfileFocus::Save));
        assert!(matches!(
            editor.apply(ProfileAction::Save),
            ProfileEffect::None
        ));
        assert_eq!(
            editor.problem_field,
            Some(field),
            "{name}/{host}/{user}/{port}"
        );
        assert_eq!(editor.focus, field);
        assert!(editor.notice_is_problem());
        let draft = editor.draft.as_ref().unwrap();
        assert_eq!(
            (
                &draft.name[..],
                &draft.host[..],
                &draft.user[..],
                &draft.port[..]
            ),
            (name, host, user, port)
        );

        // Typing in another field leaves the mark; typing in this one settles it.
        editor.apply(ProfileAction::Focus(ProfileFocus::Name));
        editor.apply(ProfileAction::Append("x".into()));
        editor.apply(ProfileAction::Backspace);
        assert_eq!(editor.problem_field, Some(field));
        editor.apply(ProfileAction::Focus(field));
        editor.apply(ProfileAction::Backspace);
        assert_eq!(editor.problem_field, None);
        assert!(editor.notice.is_none());
    }

    // A completed save is not drawn as a problem, and leaves nothing marked.
    new_draft(&mut editor);
    save(&runtime, &mut editor, ProfileAction::Save);
    assert!(editor.notice.is_some());
    assert!(!editor.notice_is_problem());
    assert!(editor.problem_field.is_none());

    // Leaving the form drops a mark with it.
    editor.apply(ProfileAction::Add);
    editor.apply(ProfileAction::Focus(ProfileFocus::Save));
    editor.apply(ProfileAction::Save);
    assert!(editor.problem_field.is_some());
    editor.apply(ProfileAction::Cancel);
    assert!(editor.problem_field.is_none());
}

/// The end of the command a saved connection opens with, from the user on.
fn command_end(runtime: &ConnectionHubRuntime, name: &str) -> String {
    let catalog = runtime.catalog();
    let entry = catalog
        .iter()
        .find(|entry| entry.summary.display_name == name)
        .unwrap();
    let command = runtime
        .prepare_direct_openssh(&entry.summary.id)
        .unwrap()
        .user_owned_command();
    command.split_once("-oTunnel=no ").unwrap().1.to_owned()
}

#[test]
fn a_saved_connection_keeps_its_jump_host_and_key_file() {
    let temporary = tempfile::tempdir().unwrap();
    let runtime = ConnectionHubRuntime::open_at_root(temporary.path());
    settle(&runtime);
    let mut editor = ProfileEditor::new(&runtime.snapshot().library);
    editor.apply(ProfileAction::Add);
    enter(&mut editor, ProfileFocus::Name, "Bastion");
    enter(
        &mut editor,
        ProfileFocus::Host,
        "admin@bastion.example.test:2200",
    );
    save(&runtime, &mut editor, ProfileAction::Save);

    new_draft(&mut editor);
    enter(&mut editor, ProfileFocus::Jump, "bastion");
    enter(&mut editor, ProfileFocus::KeyFile, "id_team");
    save(&runtime, &mut editor, ProfileAction::Save);
    let expected = "-l operator -p 2222 -J admin@bastion.example.test:2200 \
                    -oIdentitiesOnly=yes -i ~/.ssh/id_team shell.example.test";
    assert_eq!(command_end(&runtime, "Team shell"), expected);
    let shown = runtime.catalog();
    let team = shown
        .iter()
        .find(|entry| entry.summary.display_name == "Team shell")
        .unwrap();
    assert_eq!(team.summary.identity, "~/.ssh/id_team");

    // It is the same after a restart, and the form shows what is stored.
    drop(runtime);
    let runtime = ConnectionHubRuntime::open_at_root(temporary.path());
    settle(&runtime);
    assert_eq!(command_end(&runtime, "Team shell"), expected);
    let mut editor = ProfileEditor::new(&runtime.snapshot().library);
    let team = editor
        .library
        .profiles
        .profiles
        .iter()
        .position(|profile| profile.display_name == "Team shell")
        .unwrap();
    editor.apply(ProfileAction::Select(team));
    editor.apply(ProfileAction::Edit);
    let draft = editor.draft.as_ref().unwrap();
    assert_eq!(draft.jump, "admin@bastion.example.test:2200");
    assert_eq!(draft.key_file, "~/.ssh/id_team");
    assert!(editor
        .accessibility_tree()
        .iter()
        .any(|node| node.name == "key file: ~/.ssh/id_team"));

    // Empty fields go back to a direct connection and OpenSSH's own keys.
    for field in [ProfileFocus::Jump, ProfileFocus::KeyFile] {
        editor.apply(ProfileAction::Focus(field));
        editor.apply(ProfileAction::SelectAll);
        editor.apply(ProfileAction::Backspace);
    }
    save(&runtime, &mut editor, ProfileAction::Save);
    assert_eq!(
        command_end(&runtime, "Team shell"),
        "-l operator -p 2222 shell.example.test"
    );
}

#[test]
fn a_jump_host_or_key_file_that_cannot_be_used_marks_its_field() {
    let mut editor = ProfileEditor::new(&HubLibrarySnapshot::default());
    new_draft(&mut editor);
    for (field, value, reason) in [
        (ProfileFocus::Jump, "-oProxyCommand=id", "jump host"),
        (ProfileFocus::Jump, "a b c d e f g h i", "at most 8"),
        (ProfileFocus::KeyFile, "~/$KEY", "no quotes"),
        (ProfileFocus::KeyFile, "keys/web.pem", "whole path"),
    ] {
        enter(&mut editor, field, value);
        assert!(matches!(
            editor.apply(ProfileAction::Save),
            ProfileEffect::None
        ));
        assert_eq!(editor.problem_field, Some(field), "{value}");
        assert_eq!(editor.focus, field, "{value}");
        assert!(editor.notice.unwrap().contains(reason), "{value}");
        editor.apply(ProfileAction::SelectAll);
        editor.apply(ProfileAction::Backspace);
        assert_eq!(editor.problem_field, None);
    }
    assert!(matches!(
        editor.apply(ProfileAction::Save),
        ProfileEffect::Save { .. }
    ));
}
