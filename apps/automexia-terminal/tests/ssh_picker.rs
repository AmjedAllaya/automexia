//! Whole tasks in the SSH picker, from an empty start to a saved server, through
//! the same controller calls the window makes.
use std::{fs, path::Path, sync::mpsc, time::Duration};

use automexia_devops_ssh::{GrantKind, InventoryGrant};
use automexia_terminal::automexia::connections::{
    ConnectionHubController, ConnectionHubRuntime, HubControllerPresentation,
    ProfileAction, ProfileFocus, MAX_SIDE_BY_SIDE, TYPED_SERVER_ID,
};
use automexia_ui_model::connection_hub::{
    HubContentState, HubFocus, HubKey, HubRoute, HubVisualPreferences, Viewport,
};

const WAIT: Duration = Duration::from_secs(5);

fn picker(root: &Path) -> ConnectionHubController {
    let runtime = ConnectionHubRuntime::open_at_root(root);
    assert!(runtime.wait_for_settled(WAIT));
    let mut controller = ConnectionHubController::new(runtime);
    controller.open_ssh_picker("terminal-grid");
    controller
}

/// A picker that also lists two hosts from an OpenSSH file.
fn picker_with_hosts(root: &Path) -> ConnectionHubController {
    let config = root.join("config");
    fs::write(
        &config,
        "Host web-old\n  HostName old.example.test\nHost db\n  HostName db.example.test\n",
    )
    .unwrap();
    let controller = picker(root);
    let runtime = controller.runtime().clone();
    runtime.request_explicit_scan(vec![InventoryGrant::new(
        "test",
        root,
        [&config],
        GrantKind::User,
    )
    .unwrap()]);
    assert!(runtime.wait_for_settled(WAIT));
    let mut controller = controller;
    controller.sync();
    controller
}

fn view(controller: &ConnectionHubController) -> HubControllerPresentation {
    controller.presentation(
        Viewport::new(1280.0, 800.0, 1.0),
        HubVisualPreferences::default(),
    )
}

fn names(controller: &ConnectionHubController) -> Vec<String> {
    view(controller)
        .view
        .rows
        .iter()
        .map(|row| row.display_name.clone())
        .collect()
}

fn highlighted(controller: &ConnectionHubController) -> Option<String> {
    view(controller)
        .view
        .rows
        .iter()
        .find(|row| row.selected)
        .map(|row| row.display_name.clone())
}

fn act(controller: &mut ConnectionHubController, action: ProfileAction) {
    let (done, finished) = mpsc::channel();
    controller.profile_action(action, Box::new(move || done.send(()).unwrap_or(())));
    if controller
        .profile_editor()
        .is_some_and(|editor| editor.pending.is_some())
    {
        finished.recv_timeout(WAIT).unwrap();
        controller.sync();
    }
}

#[test]
fn an_address_works_with_nothing_saved_and_nothing_scanned() {
    let root = tempfile::tempdir().unwrap();
    let mut controller = picker(root.path());
    assert_eq!(controller.focus(), HubFocus::Search);
    assert!(controller.text_input_active());
    assert!(!controller.row_actions_available());
    assert!(view(&controller).view.search_visible);
    assert_eq!(controller.selected_openssh_command(), None);

    assert!(controller.commit_ime("ssh -p 2222 deploy@web.example.com\n"));
    let shown = view(&controller);
    assert_eq!(shown.view.content_state, HubContentState::Ready);
    assert_eq!(shown.view.rows.len(), 1);
    assert_eq!(shown.view.rows[0].id, TYPED_SERVER_ID);
    assert_eq!(
        shown.view.rows[0].display_name,
        "deploy@web.example.com:2222"
    );
    let command = controller.selected_openssh_command().unwrap();
    assert!(command.starts_with("ssh "), "{command}");
    assert!(command.ends_with("web.example.com"), "{command}");
    assert!(
        command.contains("2222") && command.contains("deploy"),
        "{command}"
    );

    // Its details are a review like any other, and Back returns to the field.
    controller.handle_key(HubKey::Enter, Box::new(|| {}));
    assert_eq!(controller.route(), HubRoute::Review);
    assert_eq!(
        controller
            .direct_openssh_preparation()
            .unwrap()
            .user_owned_command(),
        command
    );
    controller.handle_key(HubKey::Escape, Box::new(|| {}));
    assert_eq!(controller.route(), HubRoute::Results);
    assert_eq!(controller.focus(), HubFocus::Search);
    assert!(!controller.execution_requested());

    // Typed text never stays behind, and is never written.
    controller.close();
    controller.open_ssh_picker("terminal-grid");
    assert_eq!(controller.query(), "");
    assert!(names(&controller).is_empty());
    assert!(!root.path().join("connections/library.v1.json").exists());
}

#[test]
fn a_command_that_would_reach_another_machine_says_why() {
    let root = tempfile::tempdir().unwrap();
    let mut controller = picker(root.path());
    assert!(controller.commit_ime("ssh -W web:22 bastion"));
    let shown = view(&controller);
    assert!(shown.view.rows.is_empty());
    assert!(shown.typed_problem.unwrap().contains("proxy command"));
    assert_eq!(controller.selected_openssh_command(), None);

    // Two commands do not become one search.
    controller.clear_filters();
    assert!(!controller.commit_ime("ssh web\nssh db"));
    assert_eq!(controller.query(), "");
    assert_eq!(
        view(&controller).direct_openssh_diagnostic,
        Some("connection-search-refused")
    );
    assert!(controller.commit_ime("web"));
    assert_eq!(view(&controller).direct_openssh_diagnostic, None);
}

#[test]
fn a_search_comes_first_until_the_text_can_only_be_an_address() {
    let root = tempfile::tempdir().unwrap();
    let mut controller = picker_with_hosts(root.path());
    assert_eq!(names(&controller), ["db", "web-old"]);

    controller.set_search_text("we");
    assert_eq!(names(&controller), ["web-old"]);
    controller.set_search_text("old.example.tes");
    assert_eq!(names(&controller), ["web-old", "old.example.tes"]);
    assert_eq!(highlighted(&controller).as_deref(), Some("web-old"));
    // The whole address of a listed host is that host, not a second one.
    controller.set_search_text("old.example.test");
    assert_eq!(names(&controller), ["web-old"]);
    controller.set_search_text("ssh old.example.test");
    assert_eq!(names(&controller), ["web-old"]);
    // Another way there is another connection.
    for command in [
        "ssh -J edge old.example.test",
        "ssh -i ~/.ssh/old old.example.test",
    ] {
        controller.set_search_text(command);
        assert_eq!(names(&controller), ["old.example.test", "web-old"]);
        assert_eq!(
            highlighted(&controller).as_deref(),
            Some("old.example.test")
        );
    }
    controller.set_search_text("root@old.example.test");
    assert_eq!(names(&controller), ["root@old.example.test"]);
    controller.set_search_text("nothing-like-it");
    assert_eq!(names(&controller), ["nothing-like-it"]);

    // New text starts at the best match again, and the arrows leave the caret
    // in the field.
    controller.set_search_text("example");
    controller.handle_key(HubKey::Down, Box::new(|| {}));
    assert_eq!(highlighted(&controller).as_deref(), Some("web-old"));
    assert_eq!(controller.focus(), HubFocus::Search);
    controller.append_search_text(".");
    assert_eq!(highlighted(&controller).as_deref(), Some("db"));
}

#[test]
fn the_typed_row_keeps_every_other_row_on_its_own_connection() {
    let root = tempfile::tempdir().unwrap();
    let mut controller = picker_with_hosts(root.path());
    controller.set_search_text("old.example.tes");
    controller.select_projected_index(0);
    assert!(controller
        .selected_openssh_command()
        .unwrap()
        .contains("web-old"));
    controller.select_projected_index(1);
    assert!(controller
        .selected_openssh_command()
        .unwrap()
        .contains("old.example.tes"));
    controller.select_projected_index(2);
    assert_eq!(highlighted(&controller).as_deref(), Some("old.example.tes"));

    // A typed row before the matches shifts them by one.
    controller.set_search_text("ssh example");
    assert_eq!(names(&controller), ["example", "db", "web-old"]);
    controller.select_projected_index(2);
    assert!(controller
        .selected_openssh_command()
        .unwrap()
        .contains("web-old"));
    assert!(view(&controller)
        .selected_entry
        .is_some_and(|entry| entry.summary.display_name == "web-old"));
    controller.select_projected_index(0);
    assert!(view(&controller).selected_entry.is_none());
}

#[test]
fn a_typed_address_is_saved_in_one_step_and_then_highlighted() {
    let root = tempfile::tempdir().unwrap();
    let mut controller = picker(root.path());
    controller.commit_ime(
        "ssh -C -i key.pem -J bastion -L 8080:db:80 -p 2222 deploy@web.example.com",
    );
    assert!(controller.begin_new_server());
    let editor = controller.profile_editor().unwrap();
    let draft = editor.draft.as_ref().unwrap();
    assert_eq!(
        [&draft.name, &draft.host, &draft.user, &draft.port],
        ["web", "web.example.com", "deploy", "2222"]
    );
    assert_eq!(draft.forwards, "L8080:db:80");
    // A name without a folder is one of OpenSSH's own, and the form says so.
    assert_eq!(
        [&draft.jump, &draft.key_file],
        ["bastion", "~/.ssh/key.pem"]
    );
    assert!(editor.notice.unwrap().contains("does not keep"));
    assert!(editor.notice_is_problem());

    // The offered name is replaced by typing, and Enter saves.
    for letter in ["s", "h", "o", "p"] {
        act(&mut controller, ProfileAction::Append(letter.into()));
    }
    act(&mut controller, ProfileAction::Key(HubKey::Enter));
    assert!(controller.profile_editor().is_none());
    assert_eq!(controller.query(), "");
    assert_eq!(names(&controller), ["shop"]);
    assert_eq!(highlighted(&controller).as_deref(), Some("shop"));
    assert_eq!(controller.focus(), HubFocus::Search);
    assert_eq!(
        view(&controller).direct_openssh_diagnostic,
        Some("connection-saved")
    );
    assert!(controller.selected_openssh_command().is_some());

    // The saved one is what the same address means from now on.
    controller.commit_ime("deploy@web.example.com:2222");
    assert_eq!(names(&controller), ["shop"]);
}

#[test]
fn a_new_server_needs_only_its_address() {
    let root = tempfile::tempdir().unwrap();
    let mut controller = picker(root.path());
    assert!(controller.begin_new_server());
    assert_eq!(
        controller.profile_editor().unwrap().focus,
        ProfileFocus::Host
    );
    act(
        &mut controller,
        ProfileAction::Append("ssh -p 2222 deploy@web.example.com".into()),
    );
    act(&mut controller, ProfileAction::Key(HubKey::Enter));
    assert_eq!(names(&controller), ["web"]);
    // The next one on that name keeps them apart by its whole host.
    controller.begin_new_server();
    act(
        &mut controller,
        ProfileAction::Append("web.example.org".into()),
    );
    act(&mut controller, ProfileAction::Key(HubKey::Enter));
    assert_eq!(names(&controller), ["web", "web.example.org"]);

    // A search that found nothing becomes the name.
    controller.set_search_text("my server");
    assert!(controller.begin_new_server());
    let draft = controller.profile_editor().unwrap().draft.clone().unwrap();
    assert_eq!(
        (draft.name.as_str(), draft.host.as_str()),
        ("my server", "")
    );
    // Enter on an empty host says what is missing; Escape leaves the form.
    act(&mut controller, ProfileAction::Key(HubKey::Enter));
    assert!(controller.profile_editor().unwrap().notice_is_problem());
    act(&mut controller, ProfileAction::Key(HubKey::Escape));
    assert!(controller.profile_editor().is_none());
    assert_eq!(controller.query(), "my server");
}

#[test]
fn the_highlighted_saved_server_can_be_changed_in_place() {
    let root = tempfile::tempdir().unwrap();
    let mut controller = picker_with_hosts(root.path());
    assert!(!controller.begin_selected_server_edit());
    assert_eq!(
        view(&controller).direct_openssh_diagnostic,
        Some("connection-edit-configured")
    );

    controller.commit_ime("deploy@web.example.com");
    controller.begin_new_server();
    act(&mut controller, ProfileAction::Key(HubKey::Enter));
    assert_eq!(highlighted(&controller).as_deref(), Some("web"));
    assert!(controller.begin_selected_server_edit());
    act(&mut controller, ProfileAction::Focus(ProfileFocus::Name));
    act(&mut controller, ProfileAction::SelectAll);
    act(&mut controller, ProfileAction::Append("front".into()));
    act(&mut controller, ProfileAction::Key(HubKey::Enter));
    assert_eq!(names(&controller), ["db", "front", "web-old"]);
    assert_eq!(highlighted(&controller).as_deref(), Some("front"));
}

#[test]
fn use_puts_a_connection_first_and_a_better_name_still_wins() {
    let root = tempfile::tempdir().unwrap();
    let mut controller = picker_with_hosts(root.path());
    controller.select_projected_index(1);
    assert_eq!(highlighted(&controller).as_deref(), Some("web-old"));
    let (done, finished) = mpsc::channel();
    controller.record_selected_use(42, Box::new(move || done.send(()).unwrap()));
    finished.recv_timeout(WAIT).unwrap();
    controller.open_ssh_picker("terminal-grid");
    assert_eq!(names(&controller), ["web-old", "db"]);
    assert_eq!(
        view(&controller).selected_entry.unwrap().last_used_at_ms,
        Some(42)
    );
    // `d` is in both, and starts only one name.
    controller.set_search_text("d");
    assert_eq!(names(&controller), ["db", "web-old"]);
    assert!(!controller.execution_requested());
}

#[test]
fn a_production_server_shows_its_details_before_it_is_used() {
    let root = tempfile::tempdir().unwrap();
    let mut controller = picker_with_hosts(root.path());
    assert!(!controller.enter_shows_details());
    controller.begin_tag_editor_at(0);
    controller.append_tag_editor("production");
    controller.finish_tag_editor();
    let (done, finished) = mpsc::channel();
    controller.confirm_metadata_review(Box::new(move || done.send(()).unwrap()));
    finished.recv_timeout(WAIT).unwrap();
    controller.sync();
    assert_eq!(highlighted(&controller).as_deref(), Some("db"));
    assert!(controller.enter_shows_details());
    controller.select_projected_index(1);
    assert!(!controller.enter_shows_details());
    // An address nobody has classified is not production.
    controller.set_search_text("deploy@web.example.com");
    assert!(!controller.enter_shows_details());
}

#[test]
fn a_host_entered_field_by_field_never_marks_the_row_behind_it() {
    let root = tempfile::tempdir().unwrap();
    let mut controller = picker_with_hosts(root.path());
    assert!(controller.begin_literal_destination_entry());
    controller.append_literal_destination("web.example.com");
    controller.confirm_literal_destination();
    assert_eq!(controller.route(), HubRoute::Review);
    controller.record_selected_use(42, Box::new(|| {}));
    controller.record_selected_use(43, Box::new(|| {}));
    controller.runtime().shutdown();
    let store = automexia_devops_ssh::MetadataStore::new(
        root.path().join("extensions/devops-ssh"),
    )
    .unwrap();
    assert!(store.load().unwrap().connections.is_empty());
}

/// A picker that lists this many hosts from an OpenSSH file: host-00 and on.
fn picker_with_many(root: &Path, hosts: usize) -> ConnectionHubController {
    let config = root.join("config");
    let text: String = (0..hosts)
        .map(|n| format!("Host host-{n:02}\n  HostName host-{n:02}.example.test\n"))
        .collect();
    fs::write(&config, text).unwrap();
    let mut controller = picker(root);
    controller
        .runtime()
        .request_explicit_scan(vec![InventoryGrant::new(
            "test",
            root,
            [&config],
            GrantKind::User,
        )
        .unwrap()]);
    assert!(controller.runtime().wait_for_settled(WAIT));
    controller.sync();
    controller
}

fn marked(controller: &mut ConnectionHubController) -> Vec<String> {
    controller
        .marked_servers()
        .unwrap()
        .into_iter()
        .map(|server| server.name)
        .collect()
}

#[test]
fn servers_marked_in_several_searches_open_together() {
    let root = tempfile::tempdir().unwrap();
    let mut controller = picker_with_many(root.path(), 4);
    assert!(!controller.can_open_marked());

    // Shift+Down marks a row and moves on to the next.
    controller.mark_and_move(HubKey::Down);
    assert_eq!(highlighted(&controller).as_deref(), Some("host-01"));
    assert_eq!(controller.focus(), HubFocus::Search);
    // A mark outlives the search it was set in, also one that finds nothing.
    assert!(controller.set_search_text("host-03"));
    controller.mark_and_move(HubKey::Up);
    assert!(controller.set_search_text("nothing like it"));
    assert!(names(&controller).is_empty());
    assert!(!controller.can_mark());
    assert!(controller.can_open_marked());
    assert_eq!(view(&controller).marks.count(), 2);

    let servers = controller.marked_servers().unwrap();
    assert_eq!(servers[0].name, "host-00");
    assert_eq!(servers[1].name, "host-03");
    for server in &servers {
        // The same line that Enter would put at the prompt.
        assert!(server.command.starts_with("ssh "), "{}", server.command);
        assert!(server.command.ends_with(&server.name), "{}", server.command);
        assert!(!server.production);
    }

    // The same key takes a mark away, and Escape all of them before it closes.
    assert!(controller.set_search_text("host-03"));
    controller.mark_and_move(HubKey::Up);
    assert_eq!(marked(&mut controller), ["host-00"]);
    let _ = controller.handle_key(HubKey::Escape, Box::new(|| {}));
    assert!(controller.is_active());
    assert_eq!(view(&controller).marks.count(), 0);
    let _ = controller.handle_key(HubKey::Escape, Box::new(|| {}));
    assert!(!controller.is_active());
}

#[test]
fn every_listed_server_is_marked_at_once_up_to_the_most_that_open() {
    let root = tempfile::tempdir().unwrap();
    let mut controller = picker_with_many(root.path(), MAX_SIDE_BY_SIDE + 1);
    controller.toggle_listed_marks();
    assert_eq!(view(&controller).marks.count(), 0, "one too many");
    assert_eq!(
        view(&controller).direct_openssh_diagnostic,
        Some("connection-marks-full")
    );

    // Ten of them are host-00 to host-09.
    assert!(controller.set_search_text("host-0"));
    assert_eq!(names(&controller).len(), 10);
    controller.toggle_listed_marks();
    assert_eq!(view(&controller).marks.count(), 10);
    let tree = view(&controller).view.accessibility_tree;
    assert!(tree.iter().any(|node| node.name.ends_with(", marked")));
    controller.toggle_listed_marks();
    assert_eq!(view(&controller).marks.count(), 0);

    // The thirteenth server is refused; the twelve stay.
    assert!(controller.set_search_text(""));
    for _ in 0..MAX_SIDE_BY_SIDE {
        controller.mark_and_move(HubKey::Down);
    }
    controller.mark_and_move(HubKey::Down);
    assert_eq!(view(&controller).marks.count(), MAX_SIDE_BY_SIDE);
    assert_eq!(
        view(&controller).direct_openssh_diagnostic,
        Some("connection-marks-full")
    );
    // Closing forgets them.
    let _ = controller.close();
    controller.open_ssh_picker("terminal-grid");
    assert_eq!(view(&controller).marks.count(), 0);
}

#[test]
fn a_typed_address_is_not_marked_and_production_is_counted() {
    let root = tempfile::tempdir().unwrap();
    let mut controller = picker(root.path());
    assert!(controller.set_search_text("deploy@web.example.com"));
    controller.mark_and_move(HubKey::Down);
    assert_eq!(view(&controller).marks.count(), 0);
    assert_eq!(
        view(&controller).direct_openssh_diagnostic,
        Some("connection-mark-unsaved")
    );
    controller.toggle_listed_marks();
    assert_eq!(view(&controller).marks.count(), 0);

    let root = tempfile::tempdir().unwrap();
    let mut controller = picker_with_hosts(root.path());
    controller.begin_tag_editor_at(0);
    controller.append_tag_editor("production");
    controller.finish_tag_editor();
    let (done, finished) = mpsc::channel();
    controller.confirm_metadata_review(Box::new(move || done.send(()).unwrap()));
    finished.recv_timeout(WAIT).unwrap();
    controller.sync();
    controller.mark_and_move(HubKey::Down);
    controller.mark_and_move(HubKey::Down);
    assert_eq!(view(&controller).marks.count(), 2);
    assert_eq!(view(&controller).marks.production, 1);
    let servers = controller.marked_servers().unwrap();
    assert!(servers[0].production && !servers[1].production);
}
