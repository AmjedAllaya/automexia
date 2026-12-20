use std::{fs, time::Duration};

use automexia_devops_ssh::{GrantKind, InventoryGrant, MetadataStore};
use automexia_terminal::automexia::connections::{
    ConnectionHubController, ConnectionHubRuntime, GrantReviewState, HubControllerEffect,
    HubRuntimeErrorCode, HubRuntimeState,
};
use automexia_ui_model::connection_hub::{
    HubCatalogGrouping, HubCatalogSource, HubFocus, HubKey, HubVisualPreferences,
    InteractionEffect, Viewport,
};

fn grant(root: &std::path::Path) -> InventoryGrant {
    let config = root.join("config");
    fs::write(
        &config,
        "Host alpha\n  HostName alpha.example.test\nHost beta\n  HostName beta.example.test\n",
    )
    .unwrap();
    InventoryGrant::new("test", root, [&config], GrantKind::User).unwrap()
}

#[test]
fn tag_draft_cannot_cross_sections_or_change_its_connection() {
    let temporary = tempfile::tempdir().unwrap();
    let runtime = ConnectionHubRuntime::open_at_root(temporary.path());
    assert!(runtime.wait_for_settled(Duration::from_secs(5)));
    runtime.request_explicit_scan(vec![grant(temporary.path())]);
    assert!(runtime.wait_for_settled(Duration::from_secs(5)));
    let mut controller = ConnectionHubController::new(runtime);
    controller.open("terminal-grid");
    controller.begin_tag_editor_at(1);
    assert!(controller.append_tag_editor("work"));
    assert!(!controller.open_workspaces());
    assert!(!controller.open_providers());
    assert!(!controller.open_connections());
    controller.select_projected_index(0);
    assert!(matches!(
        controller.finish_tag_editor(),
        HubControllerEffect::MetadataReviewReady
    ));
    let view = controller.presentation(
        Viewport::new(1280.0, 800.0, 1.0),
        HubVisualPreferences::default(),
    );
    assert_eq!(view.metadata_review.unwrap().connection_id, "openssh:beta");
}

#[test]
fn reopening_discards_unconfirmed_drafts_and_composition() {
    let temporary = tempfile::tempdir().unwrap();
    let runtime = ConnectionHubRuntime::open_at_root(temporary.path());
    assert!(runtime.wait_for_settled(Duration::from_secs(5)));
    runtime.request_explicit_scan(vec![grant(temporary.path())]);
    assert!(runtime.wait_for_settled(Duration::from_secs(5)));
    let mut controller = ConnectionHubController::new(runtime);
    controller.open("terminal-grid");
    controller.begin_tag_editor_at(0);
    controller.append_tag_editor("draft");
    controller.set_ime_preedit(Some("pending"));
    controller.open("new-opener");
    let view = controller.presentation(
        Viewport::new(1280.0, 800.0, 1.0),
        HubVisualPreferences::default(),
    );
    assert!(view.tag_editor.is_none());
    assert!(view.ime_preedit.is_none());
    assert!(view.metadata_review.is_none());
    assert_eq!(view.view.restore_focus_to, "new-opener");
}

#[test]
fn text_paste_is_atomic_bounded_and_confined_to_the_active_field() {
    let temporary = tempfile::tempdir().unwrap();
    let runtime = ConnectionHubRuntime::open_at_root(temporary.path());
    assert!(runtime.wait_for_settled(Duration::from_secs(5)));
    let mut controller = ConnectionHubController::new(runtime);
    controller.open("terminal-grid");
    assert!(controller.begin_literal_destination_entry());
    assert!(controller.text_input_active());
    assert!(controller.commit_ime("example.test"));
    assert!(!controller.commit_ime("\r\nssh another.example.test"));
    assert!(!controller.commit_ime(&"x".repeat(65_536)));
    assert_eq!(controller.literal_destination(), Some("example.test"));
    controller.cycle_literal_destination_focus(false);
    assert!(controller.commit_ime("operator"));
    controller.cycle_literal_destination_focus(false);
    assert!(controller.commit_ime("2222"));
    controller.cycle_literal_destination_focus(false);
    assert!(!controller.text_input_active());
    assert!(!controller.commit_ime("unexpected"));
    controller.close();
    assert!(!controller.text_input_active());
    assert!(!controller.commit_ime("unexpected"));
    assert!(!controller.execution_requested());
}

#[test]
fn draft_cannot_overwrite_a_change_before_the_next_controller_sync() {
    let temporary = tempfile::tempdir().unwrap();
    let runtime = ConnectionHubRuntime::open_at_root(temporary.path());
    assert!(runtime.wait_for_settled(Duration::from_secs(5)));
    runtime.request_explicit_scan(vec![grant(temporary.path())]);
    assert!(runtime.wait_for_settled(Duration::from_secs(5)));
    let mut controller = ConnectionHubController::new(runtime.clone());
    controller.open("terminal-grid");
    controller.begin_tag_editor_at(0);
    controller.append_tag_editor("draft");
    let other = runtime
        .review_metadata_change("openssh:alpha", None, Some(vec!["saved".into()]))
        .unwrap();
    runtime
        .apply_metadata_change(other, Box::new(|| {}))
        .unwrap();
    assert!(runtime.wait_for_settled(Duration::from_secs(5)));
    assert_eq!(
        controller.finish_tag_editor(),
        HubControllerEffect::Error(HubRuntimeErrorCode::StaleMetadata)
    );
    assert!(controller.tag_editor_is_active());
    assert!(!controller.metadata_review_is_pending());
    assert_eq!(runtime.catalog()[0].tags, vec!["saved"]);
    let view = controller.presentation(
        Viewport::new(1280.0, 800.0, 1.0),
        HubVisualPreferences::default(),
    );
    assert_eq!(
        view.view.live_announcement.as_deref(),
        Some("Tags changed elsewhere; Esc cancels this draft so you can reopen it")
    );
}

#[test]
fn opening_the_controller_is_read_only_modal_and_preserves_terminal_authority() {
    let temporary = tempfile::tempdir().unwrap();
    let runtime = ConnectionHubRuntime::open_at_root(temporary.path());
    assert!(runtime.wait_for_settled(Duration::from_secs(5)));
    let mut controller = ConnectionHubController::new(runtime.clone());

    controller.open("terminal-grid");
    controller.sync();
    let presentation = controller.presentation(
        Viewport::new(1280.0, 800.0, 1.0),
        HubVisualPreferences::default(),
    );

    assert!(controller.is_active());
    assert!(presentation.view.modal);
    assert!(presentation.view.background_inert);
    assert!(presentation.view.focus_trapped);
    assert_eq!(presentation.view.restore_focus_to, "terminal-grid");
    assert!(!presentation.view.execution_enabled);
    assert!(!presentation.view.pty_resize_requested);
    assert!(presentation
        .disabled_actions
        .iter()
        .all(|action| action.disabled));
    assert_eq!(runtime.state(), HubRuntimeState::InitialSetup);
    assert!(runtime.catalog().is_empty());
}

#[test]
fn controller_filters_navigates_and_restores_focus_without_requesting_execution() {
    let temporary = tempfile::tempdir().unwrap();
    let runtime =
        ConnectionHubRuntime::open(MetadataStore::new(temporary.path()).unwrap())
            .unwrap();
    let ssh = temporary.path().join("ssh");
    fs::create_dir(&ssh).unwrap();
    runtime.request_explicit_scan(vec![grant(&ssh)]);
    assert!(runtime.wait_for_settled(Duration::from_secs(5)));
    let mut controller = ConnectionHubController::new(runtime);
    controller.open("terminal-grid");
    controller.sync();

    assert!(controller.set_search_text("beta"));
    controller.sync();
    let presentation = controller.presentation(
        Viewport::new(900.0, 600.0, 1.0),
        HubVisualPreferences::default(),
    );
    assert_eq!(presentation.view.rows.len(), 1);
    assert_eq!(presentation.view.rows[0].display_name, "beta");

    assert_eq!(
        controller.handle_key(HubKey::Enter, Box::new(|| {})),
        HubControllerEffect::Interaction(InteractionEffect::OpenReview {
            selected_index: 0
        })
    );
    assert_eq!(controller.focus(), HubFocus::Review);
    assert!(!controller.execution_requested());
    assert_eq!(
        controller.handle_key(HubKey::Escape, Box::new(|| {})),
        HubControllerEffect::Interaction(InteractionEffect::BackToResults)
    );
    assert_eq!(
        controller.handle_key(HubKey::Escape, Box::new(|| {})),
        HubControllerEffect::Closed {
            restore_focus_to: "terminal-grid".into()
        }
    );
    assert!(!controller.is_active());
}

#[test]
fn controller_rejects_hostile_or_oversized_search_and_keeps_last_good_query() {
    let temporary = tempfile::tempdir().unwrap();
    let runtime = ConnectionHubRuntime::open_at_root(temporary.path());
    assert!(runtime.wait_for_settled(Duration::from_secs(5)));
    let mut controller = ConnectionHubController::new(runtime);
    controller.open("terminal-grid");

    assert!(controller.set_search_text("safe query"));
    assert!(!controller.set_search_text("spoof\u{2066}query"));
    assert_eq!(controller.query(), "safe query");
    assert!(!controller.set_search_text(&"x".repeat(513)));
    assert_eq!(controller.query(), "safe query");
}

#[test]
fn favorite_key_uses_reviewed_metadata_cas_and_never_connects() {
    let temporary = tempfile::tempdir().unwrap();
    let runtime =
        ConnectionHubRuntime::open(MetadataStore::new(temporary.path()).unwrap())
            .unwrap();
    let ssh = temporary.path().join("ssh");
    fs::create_dir(&ssh).unwrap();
    runtime.request_explicit_scan(vec![grant(&ssh)]);
    assert!(runtime.wait_for_settled(Duration::from_secs(5)));
    let mut controller = ConnectionHubController::new(runtime.clone());
    controller.open("terminal-grid");
    controller.sync();

    assert_eq!(
        controller.handle_key(HubKey::Space, Box::new(|| {})),
        HubControllerEffect::MetadataReviewReady
    );
    let review = controller
        .presentation(
            Viewport::new(1200.0, 720.0, 1.0),
            HubVisualPreferences::default(),
        )
        .metadata_review
        .expect("favorite change must be reviewed before persistence");
    assert!(!review.before.favorite);
    assert!(review.after.favorite);
    assert!(!runtime.catalog()[0].summary.favorite);

    let (sender, receiver) = std::sync::mpsc::channel();
    assert!(matches!(
        controller.handle_key(
            HubKey::Enter,
            Box::new(move || {
                let _ = sender.send(());
            }),
        ),
        HubControllerEffect::MetadataSubmitted { .. }
    ));
    receiver.recv_timeout(Duration::from_secs(5)).unwrap();
    controller.sync();
    let presentation = controller.presentation(
        Viewport::new(1200.0, 720.0, 1.0),
        HubVisualPreferences::default(),
    );
    assert!(presentation.view.rows[0].favorite);
    assert!(presentation.metadata_review.is_none());
    assert!(!controller.execution_requested());
}
#[test]
fn controller_exposes_bounded_filter_and_group_controls() {
    let temporary = tempfile::tempdir().unwrap();
    let runtime = ConnectionHubRuntime::open_at_root(temporary.path());
    assert!(runtime.wait_for_settled(Duration::from_secs(5)));
    let mut controller = ConnectionHubController::new(runtime);
    controller.open("terminal-grid");
    controller.sync();

    assert!(controller.set_search_text("alpha"));
    controller.toggle_favorites_filter();
    controller.toggle_recent_filter();
    controller.cycle_source_filter();
    controller.cycle_grouping();

    let query = controller.catalog_query();
    assert!(query.favorites_only);
    assert!(query.recent_only);
    assert_eq!(query.source, Some(HubCatalogSource::OpenSshUser));
    assert_eq!(query.grouping, HubCatalogGrouping::Source);

    controller.clear_filters();
    assert!(controller.query().is_empty());
    let query = controller.catalog_query();
    assert!(!query.favorites_only);
    assert!(!query.recent_only);
    assert!(query.source.is_none() && query.tag.is_none());
    assert_eq!(query.grouping, HubCatalogGrouping::Source);
}

#[test]
fn tag_editor_rejects_hostile_text_and_requires_review_before_persistence() {
    let temporary = tempfile::tempdir().unwrap();
    let runtime =
        ConnectionHubRuntime::open(MetadataStore::new(temporary.path()).unwrap())
            .unwrap();
    let ssh = temporary.path().join("ssh");
    fs::create_dir(&ssh).unwrap();
    runtime.request_explicit_scan(vec![grant(&ssh)]);
    assert!(runtime.wait_for_settled(Duration::from_secs(5)));
    let mut controller = ConnectionHubController::new(runtime.clone());
    controller.open("terminal-grid");
    controller.sync();

    assert_eq!(
        controller.begin_selected_tag_editor(),
        HubControllerEffect::None
    );
    assert!(controller.append_tag_editor("prod, team-a, PROD"));
    assert!(!controller.append_tag_editor("\u{202e}spoof"));
    assert_eq!(
        controller.finish_tag_editor(),
        HubControllerEffect::MetadataReviewReady
    );
    let review = controller
        .presentation(
            Viewport::new(1200.0, 720.0, 1.0),
            HubVisualPreferences::default(),
        )
        .metadata_review
        .expect("tag changes must be reviewed");
    assert!(review.before.tags.is_empty());
    assert_eq!(review.after.tags, ["prod", "team-a"]);
    assert!(runtime.catalog()[0].tags.is_empty());

    let (sender, receiver) = std::sync::mpsc::channel();
    assert!(matches!(
        controller.handle_key(
            HubKey::Enter,
            Box::new(move || {
                let _ = sender.send(());
            }),
        ),
        HubControllerEffect::MetadataSubmitted { .. }
    ));
    receiver.recv_timeout(Duration::from_secs(5)).unwrap();
    controller.sync();
    assert_eq!(runtime.catalog()[0].tags, ["prod", "team-a"]);
    assert!(!controller.execution_requested());
}

#[test]
fn ime_composition_targets_the_active_search_or_tag_editor() {
    let temporary = tempfile::tempdir().unwrap();
    let runtime =
        ConnectionHubRuntime::open(MetadataStore::new(temporary.path()).unwrap())
            .unwrap();
    let ssh = temporary.path().join("ssh");
    fs::create_dir(&ssh).unwrap();
    runtime.request_explicit_scan(vec![grant(&ssh)]);
    assert!(runtime.wait_for_settled(Duration::from_secs(5)));
    let mut controller = ConnectionHubController::new(runtime);
    controller.open("terminal-grid");
    controller.sync();
    assert!(controller.catalog_controls_visible());
    controller.focus_search();

    assert!(controller.set_ime_preedit(Some("a")));
    assert_eq!(
        controller
            .presentation(
                Viewport::new(1200.0, 720.0, 1.0),
                HubVisualPreferences::default(),
            )
            .ime_preedit
            .as_deref(),
        Some("a")
    );
    assert!(controller.commit_ime("a"));
    assert_eq!(controller.query(), "a");
    assert!(controller.set_search_text(""));
    controller.sync();

    assert_eq!(
        controller.begin_selected_tag_editor(),
        HubControllerEffect::None
    );
    assert!(controller.set_ime_preedit(Some("チーム")));
    assert!(!controller.set_ime_preedit(Some("\u{202e}spoof")));
    assert!(controller.commit_ime("チーム"));
    let presentation = controller.presentation(
        Viewport::new(1200.0, 720.0, 1.0),
        HubVisualPreferences::default(),
    );
    assert_eq!(presentation.tag_editor.as_deref(), Some("チーム"));
    assert!(presentation.ime_preedit.is_none());
    assert_eq!(controller.query(), "");
}

fn open_controller_without_inventory(root: &std::path::Path) -> ConnectionHubController {
    let runtime = ConnectionHubRuntime::open_at_root(root);
    assert!(runtime.wait_for_settled(Duration::from_secs(5)));
    let mut controller = ConnectionHubController::new(runtime);
    controller.open("terminal-grid");
    assert!(controller.begin_literal_destination_entry());
    controller
}

#[test]
fn literal_host_accepts_typed_ipv6_and_prepares_an_unambiguous_command() {
    let temporary = tempfile::tempdir().unwrap();
    let mut controller = open_controller_without_inventory(temporary.path());

    // Typed one character at a time, the colons stay part of the host.
    for character in "2001:db8:".chars() {
        assert!(controller.append_literal_field(&character.to_string()));
    }
    assert_eq!(controller.literal_destination(), Some("2001:db8:"));
    // An incomplete address cannot be confirmed.
    assert!(!controller.literal_destination_is_valid());
    assert_eq!(
        controller.confirm_literal_destination(),
        HubControllerEffect::None
    );
    assert!(controller.literal_destination_diagnostic().is_some());
    assert!(controller.literal_destination_entry_is_active());

    assert!(controller.append_literal_field(":1"));
    assert!(controller.literal_destination_is_valid());
    controller.focus_literal_user();
    assert!(controller.append_literal_field("operator"));
    controller.focus_literal_port();
    assert!(controller.append_literal_field("2222"));
    assert_eq!(
        controller.confirm_literal_destination(),
        HubControllerEffect::LiteralReviewReady
    );
    let preparation = controller.direct_openssh_preparation().unwrap();
    assert_eq!(
        preparation.profile().public_target,
        "operator@[2001:db8::1]:2222"
    );
    assert!(preparation
        .user_owned_command()
        .ends_with(" -l operator -p 2222 2001:db8::1"));
}

#[test]
fn pasted_destination_fills_host_user_and_port_but_never_widens_validation() {
    let temporary = tempfile::tempdir().unwrap();
    let mut controller = open_controller_without_inventory(temporary.path());

    assert!(controller.commit_ime("operator@[2001:db8::1]:2222"));
    assert_eq!(controller.literal_destination(), Some("2001:db8::1"));
    assert_eq!(controller.literal_user(), Some("operator"));
    assert_eq!(controller.literal_port(), Some("2222"));
    assert!(controller.literal_destination_is_valid());
    assert_eq!(controller.focus(), HubFocus::LiteralDestination);

    // Only an empty host field takes a structured paste.
    assert!(!controller.commit_ime("a@b:22"));
    assert_eq!(controller.literal_destination(), Some("2001:db8::1"));
    assert_eq!(controller.literal_user(), Some("operator"));
    assert_eq!(controller.literal_port(), Some("2222"));

    for hostile in [
        "operator@host@evil",
        "-oProxyCommand=x@host",
        "operator@host:99999",
        "host:22:33",
        "operator@h\u{00f4}st",
        "operator@host name",
    ] {
        controller.cancel_literal_destination_entry();
        assert!(controller.begin_literal_destination_entry());
        assert!(!controller.commit_ime(hostile), "{hostile:?}");
        assert_eq!(controller.literal_destination(), Some(""), "{hostile:?}");
        assert_eq!(controller.literal_user(), Some(""), "{hostile:?}");
        assert_eq!(controller.literal_port(), Some(""), "{hostile:?}");
        assert!(controller.literal_destination_diagnostic().is_some());
    }

    // Typing '@' or ':' into the host field is still refused, so plain typing
    // never reinterprets what the user sees in the host field.
    controller.cancel_literal_destination_entry();
    assert!(controller.begin_literal_destination_entry());
    for character in "host".chars() {
        assert!(controller.append_literal_field(&character.to_string()));
    }
    assert!(!controller.append_literal_field("@"));
    assert!(!controller.append_literal_field(":"));
    assert_eq!(controller.literal_destination(), Some("host"));
}

#[test]
fn backspace_removes_one_visible_character_from_search_and_tag_editor() {
    let temporary = tempfile::tempdir().unwrap();
    let runtime =
        ConnectionHubRuntime::open(MetadataStore::new(temporary.path()).unwrap())
            .unwrap();
    let ssh = temporary.path().join("ssh");
    fs::create_dir(&ssh).unwrap();
    runtime.request_explicit_scan(vec![grant(&ssh)]);
    assert!(runtime.wait_for_settled(Duration::from_secs(5)));
    let mut controller = ConnectionHubController::new(runtime);
    controller.open("terminal-grid");
    controller.sync();
    assert!(controller.catalog_controls_visible());
    controller.focus_search();

    // A decomposed accent, a flag, an emoji with a skin-tone modifier and plain
    // text: one Backspace removes exactly one visible character in each case.
    for (typed, remaining) in [
        ("e\u{301}", ""),
        ("\u{1f1eb}\u{1f1f7}", ""),
        ("\u{1f44d}\u{1f3fd}", ""),
        ("ab\u{301}", "a"),
        ("host", "hos"),
    ] {
        assert!(controller.set_search_text(""));
        assert!(controller.append_search_text(typed));
        controller.backspace_search();
        assert_eq!(controller.query(), remaining, "search text {typed:?}");
    }
    assert!(controller.set_search_text(""));
    controller.backspace_search();
    assert_eq!(
        controller.query(),
        "",
        "Backspace on empty search is a no-op"
    );

    controller.sync();
    assert_eq!(
        controller.begin_selected_tag_editor(),
        HubControllerEffect::None
    );
    for (typed, remaining) in [
        ("e\u{301}", ""),
        ("\u{1f1eb}\u{1f1f7}", ""),
        ("\u{1f44d}\u{1f3fd}", ""),
        ("prod,db\u{301}", "prod,d"),
    ] {
        controller.cancel_tag_editor();
        assert_eq!(
            controller.begin_selected_tag_editor(),
            HubControllerEffect::None
        );
        assert!(controller.append_tag_editor(typed));
        controller.backspace_tag_editor();
        let presentation = controller.presentation(
            Viewport::new(1200.0, 720.0, 1.0),
            HubVisualPreferences::default(),
        );
        assert_eq!(
            presentation.tag_editor.as_deref(),
            Some(remaining),
            "tag text {typed:?}"
        );
    }
}

#[test]
fn exact_file_review_is_visible_and_revocable_only_by_its_owning_controller() {
    let temporary = tempfile::tempdir().unwrap();
    let runtime = ConnectionHubRuntime::open_at_root(temporary.path());
    assert!(runtime.wait_for_settled(Duration::from_secs(5)));
    let source = temporary.path().join("config");
    fs::write(&source, "Host isolated\n  HostName isolated.example.test\n").unwrap();

    let mut owner = ConnectionHubController::new(runtime.clone());
    let mut other = ConnectionHubController::new(runtime.clone());
    owner.open("owner-terminal-grid");
    other.open("other-terminal-grid");
    let review = owner
        .review_exact_files(vec![source], GrantKind::User, Box::new(|| {}))
        .unwrap();
    assert!(runtime.wait_for_settled(Duration::from_secs(5)));
    owner.sync();
    other.sync();

    assert_eq!(owner.pending_grant_review_request(), Some(review));
    assert!(matches!(
        owner
            .presentation(
                Viewport::new(1_200.0, 720.0, 1.0),
                HubVisualPreferences::default(),
            )
            .grant_review,
        GrantReviewState::Ready { request, .. } if request == review
    ));
    assert_eq!(other.pending_grant_review_request(), None);
    assert_eq!(
        other
            .presentation(
                Viewport::new(1_200.0, 720.0, 1.0),
                HubVisualPreferences::default(),
            )
            .grant_review,
        GrantReviewState::None
    );
    assert_eq!(
        other.confirm_reviewed_scan(review, Box::new(|| {})),
        Err(HubRuntimeErrorCode::StaleReview)
    );

    other.cancel_grant_review();
    let _ = other.close();
    owner.sync();
    assert_eq!(owner.pending_grant_review_request(), Some(review));

    owner.cancel_grant_review();
    assert_eq!(runtime.snapshot().grant_review, GrantReviewState::None);
}

#[test]
fn ssh_picker_opens_with_clean_search_and_restores_hub_filters() {
    let temporary = tempfile::tempdir().unwrap();
    let runtime = ConnectionHubRuntime::open_at_root(temporary.path());
    assert!(runtime.wait_for_settled(Duration::from_secs(5)));
    runtime.request_explicit_scan(vec![grant(temporary.path())]);
    assert!(runtime.wait_for_settled(Duration::from_secs(5)));
    let mut controller = ConnectionHubController::new(runtime);
    controller.open("hub");
    controller.set_search_text("beta");
    controller.toggle_favorites_filter();
    let original = controller.catalog_query().clone();
    controller.open_ssh_picker("picker");
    assert!(controller.is_ssh_picker());
    assert_eq!(controller.query(), "");
    let view = controller.presentation(
        Viewport::new(1280.0, 800.0, 1.0),
        HubVisualPreferences::default(),
    );
    assert_eq!(view.view.rows.len(), 2);
    assert!(view
        .view
        .accessibility_tree
        .iter()
        .any(|node| node.description.contains("Uses system OpenSSH")));
    assert!(!controller.open_workspaces());
    assert!(!controller.open_providers());
    controller.handle_key(HubKey::Escape, Box::new(|| {}));
    assert!(!controller.is_active());
    controller.open("hub");
    assert!(!controller.is_ssh_picker());
    assert_eq!(controller.catalog_query(), &original);
}

#[test]
fn removed_review_target_cannot_silently_become_another_host() {
    for stale_inventory in [false, true] {
        let temporary = tempfile::tempdir().unwrap();
        let runtime = ConnectionHubRuntime::open_at_root(temporary.path());
        assert!(runtime.wait_for_settled(Duration::from_secs(5)));
        let scan = grant(temporary.path());
        runtime.request_explicit_scan(vec![scan.clone()]);
        assert!(runtime.wait_for_settled(Duration::from_secs(5)));
        if stale_inventory {
            fs::write(
                temporary.path().join("config"),
                "Host beta\n Port invalid\n",
            )
            .unwrap();
            runtime.request_explicit_scan(vec![scan.clone()]);
            assert!(runtime.wait_for_settled(Duration::from_secs(5)));
            assert!(matches!(runtime.state(), HubRuntimeState::Stale { .. }));
        }
        let mut controller = ConnectionHubController::new(runtime.clone());
        controller.open("hub");
        controller.select_projected_index(1);
        controller.handle_key(HubKey::Enter, Box::new(|| {}));
        assert_eq!(
            controller.direct_openssh_preparation().is_some(),
            !stale_inventory
        );
        fs::write(
            temporary.path().join("config"),
            "Host alpha\n HostName alpha.example.test\n",
        )
        .unwrap();
        runtime.request_explicit_scan(vec![scan]);
        assert!(runtime.wait_for_settled(Duration::from_secs(5)));
        controller.sync();
        assert_eq!(
            controller.route(),
            automexia_ui_model::connection_hub::HubRoute::Results
        );
        assert!(controller.direct_openssh_preparation().is_none());
        assert!(!controller.execution_requested());
    }
}

#[test]
fn reopening_hub_keeps_painted_selection_equal_to_keyboard_review() {
    let temporary = tempfile::tempdir().unwrap();
    let runtime = ConnectionHubRuntime::open_at_root(temporary.path());
    assert!(runtime.wait_for_settled(Duration::from_secs(5)));
    runtime.request_explicit_scan(vec![grant(temporary.path())]);
    assert!(runtime.wait_for_settled(Duration::from_secs(5)));
    let mut controller = ConnectionHubController::new(runtime);
    controller.open("first");
    controller.select_projected_index(1);
    controller.close();
    controller.open("second");
    let view = controller.presentation(
        Viewport::new(1280.0, 800.0, 1.0),
        HubVisualPreferences::default(),
    );
    let painted = view
        .view
        .rows
        .iter()
        .find(|r| r.selected)
        .unwrap()
        .id
        .clone();
    assert_eq!(painted, view.selected_entry.unwrap().summary.id);
    controller.handle_key(HubKey::Enter, Box::new(|| {}));
    let review = controller.presentation(
        Viewport::new(1280.0, 800.0, 1.0),
        HubVisualPreferences::default(),
    );
    assert_eq!(painted, review.selected_entry.unwrap().summary.id);
}

#[test]
fn ssh_picker_favorite_review_preserves_recent_metadata_and_selected_identity() {
    use automexia_devops_ssh::{ConnectionMetadata, MetadataDocument};
    let temporary = tempfile::tempdir().unwrap();
    let store = MetadataStore::new(temporary.path().join("state")).unwrap();
    store
        .save(&MetadataDocument {
            schema: 1,
            revision: 1,
            connections: vec![
                ConnectionMetadata {
                    connection_id: "openssh:alpha".into(),
                    display_name: None,
                    tags: vec![],
                    favorite: true,
                    last_used_at_ms: None,
                },
                ConnectionMetadata {
                    connection_id: "openssh:beta".into(),
                    display_name: None,
                    tags: vec![],
                    favorite: false,
                    last_used_at_ms: Some(42),
                },
            ],
        })
        .unwrap();
    let runtime = ConnectionHubRuntime::open(store.clone()).unwrap();
    let scan_root = temporary.path().join("ssh");
    fs::create_dir(&scan_root).unwrap();
    runtime.request_explicit_scan(vec![grant(&scan_root)]);
    assert!(runtime.wait_for_settled(Duration::from_secs(5)));
    let mut controller = ConnectionHubController::new(runtime.clone());
    controller.open_ssh_picker("picker");
    let view = controller.presentation(
        Viewport::new(1280.0, 800.0, 1.0),
        HubVisualPreferences::default(),
    );
    assert_eq!(view.view.rows[0].id, "openssh:beta");
    assert_eq!(controller.focus(), HubFocus::Search);
    controller.handle_key(HubKey::Enter, Box::new(|| {}));
    controller.handle_key(HubKey::Escape, Box::new(|| {}));
    assert_eq!(
        controller.handle_key(HubKey::Space, Box::new(|| {})),
        HubControllerEffect::MetadataReviewReady
    );
    let (send, receive) = std::sync::mpsc::channel();
    controller.handle_key(
        HubKey::Enter,
        Box::new(move || {
            let _ = send.send(());
        }),
    );
    receive.recv_timeout(Duration::from_secs(5)).unwrap();
    controller.sync();
    let view = controller.presentation(
        Viewport::new(1280.0, 800.0, 1.0),
        HubVisualPreferences::default(),
    );
    assert_eq!(view.selected_entry.unwrap().summary.id, "openssh:beta");
    let saved = store.load().unwrap();
    let beta = saved
        .connections
        .iter()
        .find(|r| r.connection_id == "openssh:beta")
        .unwrap();
    assert!(beta.favorite);
    assert_eq!(
        beta.last_used_at_ms,
        Some(42),
        "preview and favorite changes must not fabricate a successful connection"
    );
    assert!(!controller.execution_requested());
}

fn wheel_controller(
    count: usize,
) -> (
    tempfile::TempDir,
    ConnectionHubRuntime,
    ConnectionHubController,
) {
    let temporary = tempfile::tempdir().unwrap();
    let runtime = ConnectionHubRuntime::open_at_root(temporary.path());
    assert!(runtime.wait_for_settled(Duration::from_secs(5)));
    let config = temporary.path().join("config");
    let body = (0..count)
        .map(|index| {
            format!("Host wheel-{index:02}\n  HostName wheel-{index:02}.example.test\n")
        })
        .collect::<String>();
    fs::write(&config, body).unwrap();
    runtime.request_explicit_scan(vec![InventoryGrant::new(
        "wheel",
        temporary.path(),
        [&config],
        GrantKind::User,
    )
    .unwrap()]);
    assert!(runtime.wait_for_settled(Duration::from_secs(5)));
    let mut controller = ConnectionHubController::new(runtime.clone());
    controller.open("terminal-grid");
    controller.sync();
    (temporary, runtime, controller)
}

fn selected_name(controller: &mut ConnectionHubController) -> String {
    controller
        .presentation(
            Viewport::new(1280.0, 800.0, 1.0),
            HubVisualPreferences::default(),
        )
        .selected_entry
        .map(|entry| entry.summary.display_name)
        .unwrap_or_default()
}

#[test]
fn wheel_moves_the_connection_selection_exactly_like_the_arrow_keys() {
    let (_directory, _runtime, mut controller) = wheel_controller(6);
    assert_eq!(selected_name(&mut controller), "wheel-00");

    // Winit reports wheel-down as a negative line delta.
    assert!(controller.scroll_lines(-1.0));
    assert_eq!(selected_name(&mut controller), "wheel-01");
    assert!(controller.scroll_lines(-2.0));
    assert_eq!(selected_name(&mut controller), "wheel-03");
    assert!(controller.scroll_lines(1.0));
    assert_eq!(selected_name(&mut controller), "wheel-02");

    // The keyboard continues from where the wheel left the selection.
    controller.handle_key(HubKey::Down, Box::new(|| {}));
    assert_eq!(selected_name(&mut controller), "wheel-03");

    // Both ends clamp and report that nothing moved, so the app does not redraw.
    assert!(controller.scroll_lines(-50.0));
    assert_eq!(selected_name(&mut controller), "wheel-05");
    assert!(!controller.scroll_lines(-1.0));
    assert!(controller.scroll_lines(50.0));
    assert_eq!(selected_name(&mut controller), "wheel-00");
    assert!(!controller.scroll_lines(1.0));
    assert!(!controller.execution_requested());
}

#[test]
fn trackpad_pixels_accumulate_into_whole_rows_and_reverse_cleanly() {
    let (_directory, _runtime, mut controller) = wheel_controller(5);
    assert!(!controller.scroll_pixels(-20.0));
    assert_eq!(selected_name(&mut controller), "wheel-00");
    assert!(controller.scroll_pixels(-30.0));
    assert_eq!(selected_name(&mut controller), "wheel-01");
    // A leftover partial row is dropped when the direction reverses.
    assert!(!controller.scroll_pixels(-20.0));
    assert!(!controller.scroll_pixels(10.0));
    assert!(controller.scroll_pixels(40.0));
    assert_eq!(selected_name(&mut controller), "wheel-00");
    controller.reset_scroll_gesture();
    assert!(!controller.scroll_pixels(f64::NAN));
    assert!(!controller.scroll_pixels(f64::INFINITY));
}

#[test]
fn wheel_does_not_pull_focus_out_of_the_search_field() {
    let (_directory, _runtime, mut controller) = wheel_controller(4);
    controller.focus_search();
    assert_eq!(controller.focus(), HubFocus::Search);
    assert!(controller.scroll_lines(-1.0));
    assert_eq!(selected_name(&mut controller), "wheel-01");
    assert_eq!(controller.focus(), HubFocus::Search);
    assert!(controller.append_search_text("wheel-03"));
    assert_eq!(selected_name(&mut controller), "wheel-03");
}

#[test]
fn wheel_is_inert_while_an_editor_or_a_pending_change_owns_input() {
    let (_directory, _runtime, mut controller) = wheel_controller(4);

    assert!(controller.begin_literal_destination_entry());
    assert!(!controller.scroll_lines(-1.0));
    controller.cancel_literal_destination_entry();

    controller.begin_tag_editor_at(0);
    assert!(controller.tag_editor_is_active());
    assert!(!controller.scroll_lines(-1.0));
    controller.cancel_tag_editor();

    assert!(matches!(
        controller.toggle_favorite_at(0),
        HubControllerEffect::MetadataReviewReady
    ));
    assert!(controller.metadata_review_is_pending());
    assert!(!controller.scroll_lines(-1.0));
    assert!(!controller.scroll_pixels(-400.0));

    // Nothing moved behind the review, and it still targets the same host.
    let presentation = controller.presentation(
        Viewport::new(1280.0, 800.0, 1.0),
        HubVisualPreferences::default(),
    );
    assert_eq!(
        presentation.metadata_review.unwrap().connection_id,
        "openssh:wheel-00"
    );
    assert_eq!(selected_name(&mut controller), "wheel-00");

    assert!(!controller.open_workspaces());
    controller.close();
    assert!(!controller.scroll_lines(-1.0), "a closed Hub never scrolls");
}

#[test]
fn wheel_scrolls_the_provider_list_and_stays_out_of_review_routes() {
    let (_directory, _runtime, mut controller) = wheel_controller(3);
    assert!(controller.open_providers());
    let selected = |controller: &mut ConnectionHubController| {
        controller
            .presentation(
                Viewport::new(1280.0, 800.0, 1.0),
                HubVisualPreferences::default(),
            )
            .provider_catalog
            .map(|catalog| {
                catalog
                    .rows
                    .iter()
                    .position(|row| row.selected)
                    .unwrap_or(usize::MAX)
            })
    };
    assert_eq!(selected(&mut controller), Some(0));
    assert!(controller.scroll_lines(-1.0));
    assert_eq!(selected(&mut controller), Some(1));
    assert!(controller.scroll_lines(1.0));
    assert_eq!(selected(&mut controller), Some(0));
    assert!(!controller.scroll_lines(1.0));

    assert!(controller.review_selected_provider());
    assert!(
        !controller.scroll_lines(-1.0),
        "review screens do not scroll lists"
    );
    assert_eq!(selected(&mut controller), None);
}

#[test]
fn wheel_scrolls_the_reviewed_file_list_without_touching_the_catalog() {
    let (directory, runtime, mut controller) = wheel_controller(3);
    let files = (0..4)
        .map(|index| {
            let path = directory.path().join(format!("extra-{index}"));
            fs::write(&path, format!("Host extra-{index}\n")).unwrap();
            path
        })
        .collect::<Vec<_>>();
    let review = controller
        .review_exact_files(files, GrantKind::User, Box::new(|| {}))
        .unwrap();
    assert!(runtime.wait_for_settled(Duration::from_secs(5)));
    controller.sync();
    assert_eq!(controller.pending_grant_review_request(), Some(review));

    let offset = |controller: &mut ConnectionHubController| {
        controller
            .presentation(
                Viewport::new(1280.0, 800.0, 1.0),
                HubVisualPreferences::default(),
            )
            .grant_review_offset
    };
    assert_eq!(offset(&mut controller), 0);
    assert!(controller.scroll_lines(-2.0));
    assert_eq!(offset(&mut controller), 2);
    assert!(controller.scroll_lines(1.0));
    assert_eq!(offset(&mut controller), 1);
    assert!(controller.scroll_lines(-50.0));
    assert_eq!(offset(&mut controller), 3);
    assert!(!controller.scroll_lines(-1.0));
    assert_eq!(selected_name(&mut controller), "wheel-00");
    controller.cancel_grant_review();
}

#[test]
fn reviewed_command_is_a_single_line_the_prompt_insertion_accepts_without_enter() {
    use rio_backend::event::PasteRequest;

    let temporary = tempfile::tempdir().unwrap();
    let runtime = ConnectionHubRuntime::open_at_root(temporary.path());
    assert!(runtime.wait_for_settled(Duration::from_secs(5)));
    runtime.request_explicit_scan(vec![grant(temporary.path())]);
    assert!(runtime.wait_for_settled(Duration::from_secs(5)));
    let mut controller = ConnectionHubController::new(runtime);
    controller.open("terminal-grid");
    controller.sync();
    controller.select_projected_index(1);
    controller.handle_key(HubKey::Enter, Box::new(|| {}));
    let command = controller
        .direct_openssh_preparation()
        .expect("a scanned host prepares a review")
        .user_owned_command();

    // The exact hardened command the review shows, as one bounded line that
    // ends with the reviewed destination.
    assert!(command.starts_with("ssh \"-oIgnoreUnknown="), "{command}");
    assert!(command.ends_with(" beta"), "{command}");
    assert!(command.contains("-oProxyCommand=none"), "{command}");
    let insert = PasteRequest::reviewed_action_insert(&command)
        .expect("a reviewed command is accepted for prompt insertion");
    assert_eq!(insert.text(), command);
    assert!(insert.is_bracketed_request());
    assert!(!insert.text().contains(['\n', '\r']));
    assert!(!controller.execution_requested());

    // Insertion refuses anything that could submit or reorder text.
    for hostile in [
        "ssh host\n",
        "ssh host\r",
        "ssh \u{202e}host",
        "ssh host\u{7}",
    ] {
        assert!(PasteRequest::reviewed_action_insert(hostile).is_none());
    }
}

fn open_at(root: &std::path::Path) -> (ConnectionHubRuntime, ConnectionHubController) {
    let runtime = ConnectionHubRuntime::open_at_root(root);
    assert!(runtime.wait_for_settled(Duration::from_secs(5)));
    let mut controller = ConnectionHubController::new(runtime.clone());
    controller.open("terminal-grid");
    controller.sync();
    (runtime, controller)
}

#[test]
fn hub_view_is_remembered_across_launches_but_search_text_is_not() {
    let temporary = tempfile::tempdir().unwrap();
    {
        let (runtime, mut controller) = open_at(temporary.path());
        assert_eq!(runtime.snapshot().library.revision, 0);
        controller.toggle_favorites_filter();
        controller.toggle_recent_filter();
        controller.cycle_grouping();
        controller.cycle_source_filter();
        controller.set_search_text("never remembered");
        let chosen = controller.catalog_query().clone();
        assert!(chosen.favorites_only && chosen.recent_only);
        controller.close();
        assert!(runtime.wait_for_settled(Duration::from_secs(5)));
        let library = runtime.snapshot().library;
        assert_eq!(library.revision, 1);
        assert_eq!(library.preferences.grouping, chosen.grouping);
        assert_eq!(library.preferences.source, chosen.source);
        assert!(library.preferences.favorites_only && library.preferences.recent_only);
    }
    // A new launch reads the same library from disk.
    let (_runtime, controller) = open_at(temporary.path());
    let restored = controller.catalog_query();
    assert!(restored.favorites_only);
    assert!(restored.recent_only);
    assert_ne!(restored.grouping, HubCatalogGrouping::None);
    assert!(restored.source.is_some());
    assert_eq!(restored.text, "");
}

#[test]
fn unchanged_views_the_picker_and_early_closes_never_write_the_library() {
    let temporary = tempfile::tempdir().unwrap();
    let (runtime, mut controller) = open_at(temporary.path());

    // Opening and closing without a change writes nothing.
    controller.close();
    assert!(runtime.wait_for_settled(Duration::from_secs(5)));
    assert_eq!(runtime.snapshot().library.revision, 0);

    // The picker works on its own clean query and restores the Hub's, so
    // searching in it cannot become the remembered view.
    controller.open("hub");
    controller.sync();
    controller.toggle_favorites_filter();
    controller.open_ssh_picker("picker");
    assert!(controller.set_search_text("picker only"));
    controller.close();
    assert!(runtime.wait_for_settled(Duration::from_secs(5)));
    let library = runtime.snapshot().library;
    // The Hub's own favorites filter is what was remembered, not the picker's.
    assert_eq!(library.revision, 1);
    assert!(library.preferences.favorites_only);
    assert_eq!(library.preferences.grouping, HubCatalogGrouping::None);

    // Closing before the saved view was ever read must not replace it with the
    // defaults.
    let runtime = ConnectionHubRuntime::open_at_root(temporary.path());
    let mut early = ConnectionHubController::new(runtime.clone());
    early.open("hub");
    early.close();
    assert!(runtime.wait_for_settled(Duration::from_secs(5)));
    assert!(runtime.snapshot().library.preferences.favorites_only);
    assert_eq!(runtime.snapshot().library.revision, 1);
}

#[test]
fn editors_opened_after_a_remembered_view_start_from_the_saved_revision() {
    let temporary = tempfile::tempdir().unwrap();
    {
        let (runtime, mut controller) = open_at(temporary.path());
        controller.toggle_recent_filter();
        controller.close();
        assert!(runtime.wait_for_settled(Duration::from_secs(5)));
        assert_eq!(runtime.snapshot().library.revision, 1);
    }
    let (runtime, mut controller) = open_at(temporary.path());
    assert!(controller.catalog_query().recent_only);
    // A saved-connection edit is guarded by the library revision, so it must
    // start from the revision the view save produced, not the one before.
    assert!(controller.open_profiles());
    let editor = controller.profile_editor().expect("the editor opens");
    assert_eq!(editor.library.revision, runtime.snapshot().library.revision);
    assert_eq!(editor.library.revision, 1);
    assert!(editor.library.preferences.recent_only);
}

fn open_and_scan(
    root: &std::path::Path,
    files: Vec<std::path::PathBuf>,
) -> (ConnectionHubRuntime, ConnectionHubController) {
    let runtime = ConnectionHubRuntime::open_at_root(root);
    assert!(runtime.wait_for_settled(Duration::from_secs(5)));
    let mut controller = ConnectionHubController::new(runtime.clone());
    controller.open("hub");
    let review = controller
        .review_exact_files(files, GrantKind::User, Box::new(|| {}))
        .unwrap();
    assert!(runtime.wait_for_settled(Duration::from_secs(5)));
    controller.sync();
    controller
        .confirm_reviewed_scan(review, Box::new(|| {}))
        .unwrap();
    assert!(runtime.wait_for_settled(Duration::from_secs(5)));
    controller.sync();
    (runtime, controller)
}

fn names(controller: &ConnectionHubController) -> Vec<String> {
    controller
        .presentation(
            Viewport::new(1280.0, 800.0, 1.0),
            HubVisualPreferences::default(),
        )
        .view
        .rows
        .iter()
        .map(|row| row.display_name.clone())
        .collect()
}

#[test]
fn scan_again_is_offered_only_after_a_confirmed_scan_and_picks_up_edits() {
    let temporary = tempfile::tempdir().unwrap();
    let config = temporary.path().join("config");
    fs::write(&config, "Host alpha\n  HostName alpha.example.test\n").unwrap();

    // Nothing confirmed yet: no action, no way to call it.
    let runtime = ConnectionHubRuntime::open_at_root(temporary.path());
    assert!(runtime.wait_for_settled(Duration::from_secs(5)));
    let mut idle = ConnectionHubController::new(runtime);
    idle.open("hub");
    assert!(!idle.can_rescan());
    assert_eq!(
        idle.rescan_reviewed_files(Box::new(|| {})),
        Err(HubRuntimeErrorCode::NoReviewedFiles)
    );
    drop(idle);

    let (runtime, mut controller) = open_and_scan(temporary.path(), vec![config.clone()]);
    assert!(controller.can_rescan());
    let view = controller.presentation(
        Viewport::new(1280.0, 800.0, 1.0),
        HubVisualPreferences::default(),
    );
    assert_eq!(view.rescan_file_count, 1);
    assert_eq!(names(&controller), ["alpha"]);

    fs::write(
        &config,
        "Host alpha\n  HostName alpha.example.test\nHost gamma\n  HostName gamma.example.test\n",
    )
    .unwrap();
    controller
        .rescan_reviewed_files(Box::new(|| {}))
        .expect("the confirmed file can be scanned again");
    assert!(runtime.wait_for_settled(Duration::from_secs(5)));
    controller.sync();
    assert_eq!(names(&controller), ["alpha", "gamma"]);
    assert!(controller.can_rescan());
}

#[test]
fn scan_again_is_inert_while_anything_else_owns_the_hub() {
    let temporary = tempfile::tempdir().unwrap();
    let config = temporary.path().join("config");
    fs::write(&config, "Host alpha\n  HostName alpha.example.test\n").unwrap();
    let (runtime, mut controller) = open_and_scan(temporary.path(), vec![config.clone()]);
    let offered = |controller: &ConnectionHubController| {
        controller
            .presentation(
                Viewport::new(1280.0, 800.0, 1.0),
                HubVisualPreferences::default(),
            )
            .rescan_file_count
    };
    assert!(controller.can_rescan());
    assert_eq!(offered(&controller), 1);

    // A typed host, a tag edit and a pending metadata change each own the
    // screen, so the action is neither offered nor accepted.
    assert!(controller.begin_literal_destination_entry());
    assert!(!controller.can_rescan());
    assert_eq!(offered(&controller), 0);
    assert_eq!(
        controller.rescan_reviewed_files(Box::new(|| {})),
        Err(HubRuntimeErrorCode::NoReviewedFiles)
    );
    controller.cancel_literal_destination_entry();

    controller.begin_tag_editor_at(0);
    assert!(!controller.can_rescan());
    assert_eq!(offered(&controller), 0);
    controller.cancel_tag_editor();
    assert!(controller.can_rescan());

    // Choosing files again hides it until that review is answered.
    let review = controller
        .review_exact_files(vec![config.clone()], GrantKind::User, Box::new(|| {}))
        .unwrap();
    assert!(runtime.wait_for_settled(Duration::from_secs(5)));
    controller.sync();
    assert!(matches!(
        controller
            .presentation(
                Viewport::new(1280.0, 800.0, 1.0),
                HubVisualPreferences::default(),
            )
            .grant_review,
        GrantReviewState::Ready { .. }
    ));
    assert!(!controller.can_rescan());
    assert_eq!(offered(&controller), 0);
    controller.cancel_grant_review();
    assert!(runtime.wait_for_settled(Duration::from_secs(5)));
    controller.sync();
    assert!(controller.can_rescan());
    let _ = review;

    // Other sections and the SSH picker never scan.
    assert!(controller.open_workspaces());
    assert!(!controller.can_rescan());
    assert!(controller.open_connections());
    assert!(controller.can_rescan());
    controller.open_ssh_picker("picker");
    assert!(!controller.can_rescan());
    assert_eq!(offered(&controller), 0);
    controller.close();
    assert!(!controller.can_rescan());
    assert_eq!(
        controller.rescan_reviewed_files(Box::new(|| {})),
        Err(HubRuntimeErrorCode::NoReviewedFiles)
    );
}

const NOISY_CONFIG: &str = "Host alpha\n  HostName alpha.example.test\n  ProxyCommand nc %h %p\nHost beta\n  HostName beta.example.test\nMatch host other\n  User nobody\n";

fn selected(controller: &ConnectionHubController) -> Option<String> {
    view(controller)
        .view
        .rows
        .iter()
        .find(|row| row.selected)
        .map(|row| row.id.clone())
}

fn view(
    controller: &ConnectionHubController,
) -> automexia_terminal::automexia::connections::HubControllerPresentation {
    controller.presentation(
        Viewport::new(1280.0, 800.0, 1.0),
        HubVisualPreferences::default(),
    )
}

#[test]
fn scan_notes_explain_what_the_scan_skipped_and_follow_the_next_scan() {
    let temporary = tempfile::tempdir().unwrap();
    let config = temporary.path().join("config");
    fs::write(&config, NOISY_CONFIG).unwrap();

    // Before any scan there is nothing to explain.
    let runtime = ConnectionHubRuntime::open_at_root(temporary.path());
    assert!(runtime.wait_for_settled(Duration::from_secs(5)));
    let mut idle = ConnectionHubController::new(runtime);
    idle.open("hub");
    assert!(!idle.can_open_scan_notes());
    assert!(!idle.open_scan_notes());
    assert_eq!(view(&idle).scan_note_count, 0);
    drop(idle);

    let (runtime, mut controller) = open_and_scan(temporary.path(), vec![config.clone()]);
    assert!(controller.can_open_scan_notes());
    let offered = view(&controller);
    assert_eq!(offered.scan_note_count, 2);
    assert!(offered.scan_notes.is_none(), "closed until it is asked for");

    // Opening it is read only, hides the rescan action, and shows the notes.
    assert!(controller.open_scan_notes());
    assert!(controller.scan_notes_are_open());
    assert!(!controller.can_rescan());
    let open = view(&controller);
    assert_eq!(open.rescan_file_count, 0);
    let notes = open.scan_notes.expect("the notes are shown");
    assert_eq!(notes.total, 2);
    assert!(notes
        .notes
        .iter()
        .any(|note| note.message.starts_with("proxycommand excluded")));
    assert!(notes
        .notes
        .iter()
        .any(|note| note.message.starts_with("conditional Match block excluded")));
    // The panel owns the wheel and the arrows: they walk its notes and never
    // the connection list behind it.
    assert_eq!(names(&controller).len(), 2);
    let before = selected(&controller);
    assert!(before.is_some());
    assert_eq!(open.scan_notes_cursor, 0);
    assert!(controller.scroll_lines(-3.0));
    assert_eq!(view(&controller).scan_notes_cursor, 1);
    assert_eq!(selected(&controller), before);
    assert!(!controller.scroll_lines(-3.0), "stops at the last note");
    assert!(controller.move_scan_notes_cursor(-5));
    assert_eq!(view(&controller).scan_notes_cursor, 0);
    assert!(!controller.move_scan_notes_cursor(-1));
    controller.scan_notes_cursor_to_end();
    assert_eq!(view(&controller).scan_notes_cursor, 1);
    controller.scan_notes_cursor_to_start();
    assert_eq!(view(&controller).scan_notes_cursor, 0);
    assert!(view(&controller)
        .view
        .accessibility_tree
        .iter()
        .any(|node| node.id == "scan-notes" && node.modal));
    assert_eq!(selected(&controller), before);
    controller.close_scan_notes();
    assert!(!controller.scan_notes_are_open());
    assert!(controller.can_rescan());

    // A scan of a cleaned file removes the notes, and an open panel with it.
    assert!(controller.open_scan_notes());
    fs::write(&config, "Host alpha\n  HostName alpha.example.test\n").unwrap();
    runtime.rescan_reviewed_files(Box::new(|| {})).unwrap();
    assert!(runtime.wait_for_settled(Duration::from_secs(5)));
    controller.sync();
    assert!(!controller.scan_notes_are_open());
    assert!(!controller.can_open_scan_notes());
    assert_eq!(view(&controller).scan_note_count, 0);
}

#[test]
fn scan_notes_are_inert_while_anything_else_owns_the_hub() {
    let temporary = tempfile::tempdir().unwrap();
    let config = temporary.path().join("config");
    fs::write(&config, NOISY_CONFIG).unwrap();
    let (runtime, mut controller) = open_and_scan(temporary.path(), vec![config.clone()]);
    assert!(controller.can_open_scan_notes());

    assert!(controller.begin_literal_destination_entry());
    assert!(!controller.can_open_scan_notes());
    assert!(!controller.open_scan_notes());
    assert_eq!(view(&controller).scan_note_count, 0);
    controller.cancel_literal_destination_entry();

    controller.begin_tag_editor_at(0);
    assert!(!controller.can_open_scan_notes());
    controller.cancel_tag_editor();

    let review = controller
        .review_exact_files(vec![config.clone()], GrantKind::User, Box::new(|| {}))
        .unwrap();
    assert!(runtime.wait_for_settled(Duration::from_secs(5)));
    controller.sync();
    assert!(!controller.can_open_scan_notes());
    controller.cancel_grant_review();
    assert!(runtime.wait_for_settled(Duration::from_secs(5)));
    controller.sync();
    let _ = review;
    assert!(controller.can_open_scan_notes());

    assert!(controller.open_workspaces());
    assert!(!controller.can_open_scan_notes());
    assert!(controller.open_connections());
    controller.open_ssh_picker("picker");
    assert!(!controller.can_open_scan_notes());
    assert_eq!(view(&controller).scan_note_count, 0);

    // Closing the Hub drops an open panel; reopening starts without it.
    controller.open("hub");
    controller.sync();
    assert!(controller.open_scan_notes());
    controller.close();
    controller.open("hub");
    controller.sync();
    assert!(!controller.scan_notes_are_open());
}
