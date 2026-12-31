use super::*;
use crate::context::{create_mock_context, ContextDimension};
use crate::event::VoidListener;
use rio_backend::event::WindowId;
use rio_backend::performer::handler::Processor;

type Manager = ContextManager<VoidListener>;

fn manager() -> Manager {
    Manager::start_with_capacity(8, VoidListener {}, WindowId::from(73))
        .expect("dead context manager")
}

/// Print `payload` as an OSC 7501 report in the pane, then deliver its event.
fn report(manager: &mut Manager, route_id: usize, payload: &str) {
    let context = manager.get_by_route_id(route_id).expect("open pane");
    Processor::default().advance(
        &mut *context.terminal.lock(),
        format!("\x1b]7501;{payload}\x1b\\").as_bytes(),
    );
    manager.refresh_program_status(route_id);
}

/// Three tabs with the first one in front, and their routes.
fn three_tabs() -> (Manager, [usize; 3]) {
    let mut manager = manager();
    manager.add_context(false, 1);
    manager.add_context(false, 2);
    let routes = [0, 1, 2].map(|tab| {
        manager.set_current(tab);
        manager.current_route()
    });
    manager.set_current(0);
    manager.sync_terminal_focus(true);
    (manager, routes)
}

fn look_at(manager: &mut Manager, tab: usize) {
    manager.set_current(tab);
    manager.sync_terminal_focus(true);
}

fn status(state: ProgramState) -> ProgramStatus {
    ProgramStatus {
        state,
        kind: None,
        progress: None,
        app: None,
        title: None,
        message: None,
        seen: false,
        revision: 1,
    }
}

#[test]
fn only_states_with_news_get_a_marker() {
    for (state, seen, marker) in [
        (ProgramState::Blocked, false, Some(Marker::Blocked)),
        (ProgramState::Working, false, Some(Marker::Working)),
        (ProgramState::Error, false, Some(Marker::Failed)),
        (ProgramState::Done, false, Some(Marker::Done)),
        (ProgramState::Error, true, None),
        (ProgramState::Done, true, None),
        (ProgramState::Idle, false, None),
    ] {
        let status = ProgramStatus {
            seen,
            ..status(state)
        };
        assert_eq!(Marker::of(&status), marker, "{state:?} seen={seen}");
    }
}

#[test]
fn the_label_names_the_program_and_what_it_needs() {
    let mut blocked = status(ProgramState::Blocked);
    assert_eq!(status_label(&blocked), "Program is waiting for you");
    blocked.title = Some("Deploy".into());
    blocked.kind = Some(BlockedKind::Auth);
    assert_eq!(status_label(&blocked), "Deploy needs you to sign in");
    blocked.app = Some("codex".into());
    blocked.kind = Some(BlockedKind::Permission);
    assert_eq!(status_label(&blocked), "codex needs permission");
    blocked.kind = Some(BlockedKind::Question);
    assert_eq!(status_label(&blocked), "codex has a question");

    let mut working = status(ProgramState::Working);
    working.app = Some("codex".into());
    assert_eq!(status_label(&working), "codex is working");
    working.progress = Some(40);
    assert_eq!(status_label(&working), "codex is working · 40%");
    for (state, label) in [
        (ProgramState::Done, "Program finished"),
        (ProgramState::Error, "Program failed"),
        (ProgramState::Idle, "Program is idle"),
    ] {
        assert_eq!(status_label(&status(state)), label);
    }
}

#[test]
fn a_tab_shows_the_most_pressing_of_its_panes_and_local_tabs() {
    let mut manager = manager();
    let first = manager.current_route();
    let pane = |rich_text_id| {
        create_mock_context(
            VoidListener {},
            WindowId::from(73),
            rich_text_id,
            ContextDimension::default(),
        )
    };
    let (split, local) = (pane(1), pane(2));
    let (split_route, local_route) = (split.route_id, local.route_id);
    assert!(manager.current_grid_mut().split_right_core(split));
    manager
        .current_grid_mut()
        .current_item_mut()
        .expect("focused pane")
        .push_tab_core(local);
    manager.select_route_from_current_grid();

    report(&mut manager, first, "state=working");
    assert_eq!(manager.tab_marker(0), Some(Marker::Working));
    report(&mut manager, split_route, "state=blocked");
    report(&mut manager, local_route, "state=idle");
    assert_eq!(manager.tab_marker(0), Some(Marker::Blocked));
    report(&mut manager, split_route, "state=clear");
    assert_eq!(manager.tab_marker(0), Some(Marker::Working));
    assert_eq!(manager.tab_marker(1), None);
}

#[test]
fn a_bell_or_command_is_remembered_until_the_pane_is_looked_at() {
    let (mut manager, routes) = three_tabs();
    assert!(!manager.note_unseen(routes[0], Unseen::Bell), "in front");
    assert_eq!(manager.tab_marker(0), None);

    assert!(manager.note_unseen(routes[1], Unseen::Bell));
    assert!(manager.note_unseen(routes[1], Unseen::CommandFailed));
    // A later, less pressing event does not hide the failure.
    assert!(manager.note_unseen(routes[1], Unseen::CommandDone));
    assert_eq!(manager.tab_marker(1), Some(Marker::Failed));
    let label = |manager: &mut Manager| {
        manager
            .get_by_route_id(routes[1])
            .and_then(|context| context.marker_label())
    };
    assert_eq!(label(&mut manager).as_deref(), Some("Command failed"));
    // What the program itself says wins when it is more pressing.
    report(&mut manager, routes[1], "state=blocked:app=codex");
    assert_eq!(manager.tab_marker(1), Some(Marker::Blocked));
    assert_eq!(
        label(&mut manager).as_deref(),
        Some("codex is waiting for you")
    );

    look_at(&mut manager, 1);
    assert_eq!(manager.tab_marker(1), Some(Marker::Blocked), "still asks");
    report(&mut manager, routes[1], "state=clear");
    assert_eq!(manager.tab_marker(1), None, "the failure was seen");

    // Nothing is in front while the window is not.
    manager.sync_terminal_focus(false);
    assert!(manager.note_unseen(routes[1], Unseen::Bell));
    assert_eq!(manager.tab_marker(1), Some(Marker::Bell));
    manager.sync_terminal_focus(true);
    assert_eq!(manager.tab_marker(1), None);
    assert!(!manager.note_unseen(usize::MAX, Unseen::Bell));
}

#[test]
fn a_program_report_is_announced_once_and_only_when_it_is_news() {
    let (mut manager, [_, route, _]) = three_tabs();
    report(&mut manager, route, "state=working");
    assert_eq!(manager.take_program_announcement(route), None);

    // `msg` is `Run it?`.
    report(
        &mut manager,
        route,
        "state=blocked:app=codex:msg=UnVuIGl0Pw==",
    );
    let asked = ("codex is waiting for you".into(), "Run it?".into());
    assert_eq!(manager.take_program_announcement(route), Some(asked));
    assert_eq!(manager.take_program_announcement(route), None);
    report(
        &mut manager,
        route,
        "state=blocked:app=codex:msg=UnVuIGl0Pw==",
    );
    assert_eq!(manager.take_program_announcement(route), None, "repeated");

    // Work under another record, then its end, brings back nothing old.
    report(&mut manager, route, "state=done");
    assert!(manager.take_program_announcement(route).is_some());
    report(&mut manager, route, "state=working:id=next");
    assert_eq!(manager.take_program_announcement(route), None);
    report(&mut manager, route, "state=clear:id=next");
    assert_eq!(manager.take_program_announcement(route), None);
}

#[test]
fn a_finished_command_is_described_without_its_text() {
    for (elapsed_ms, exit_code, unseen, title, body) in [
        (
            45_900,
            Some(0),
            Unseen::CommandDone,
            "Command finished",
            "After 45 s",
        ),
        (
            125_000,
            None,
            Unseen::CommandDone,
            "Command finished",
            "After 2 min 5 s",
        ),
        (
            3_780_000,
            Some(2),
            Unseen::CommandFailed,
            "Command failed",
            "Exit code 2 after 1 h 3 min",
        ),
    ] {
        assert_eq!(
            command_announcement(elapsed_ms, exit_code),
            (unseen, title.to_owned(), body.to_owned())
        );
    }
}

#[test]
fn the_jump_takes_the_most_pressing_pane_and_cycles_among_equals() {
    let panes = [
        (10, None),
        (11, Some(Marker::Done)),
        (12, Some(Marker::Blocked)),
        (13, None),
        (14, Some(Marker::Blocked)),
    ];
    // The most pressing one after the pane in front, wrapping around.
    assert_eq!(next_after(&panes, 10), Some(12));
    assert_eq!(next_after(&panes, 12), Some(14));
    assert_eq!(next_after(&panes, 14), Some(12));
    // A pane that no longer exists starts from the beginning.
    assert_eq!(next_after(&panes, 99), Some(12));
    // Never the pane in front, even when it is the only one that waits.
    assert_eq!(
        next_after(&[(1, Some(Marker::Blocked)), (2, None)], 1),
        None
    );
    assert_eq!(next_after(&[], 1), None);
}

#[test]
fn the_jump_visits_waiting_panes_first_and_forgets_results_once_seen() {
    let (mut manager, routes) = three_tabs();
    assert_eq!(manager.next_pane_wanting_a_look(), None);

    // Work in progress is not a reason to go anywhere.
    report(&mut manager, routes[1], "state=working");
    assert_eq!(manager.next_pane_wanting_a_look(), None);

    report(&mut manager, routes[1], "state=done");
    report(&mut manager, routes[2], "state=blocked");
    assert_eq!(manager.next_pane_wanting_a_look(), Some(routes[2]));

    look_at(&mut manager, 2);
    assert_eq!(manager.next_pane_wanting_a_look(), Some(routes[1]));

    // Looking at the result settles it; the question is still open.
    look_at(&mut manager, 1);
    assert_eq!(manager.next_pane_wanting_a_look(), Some(routes[2]));
    look_at(&mut manager, 2);
    assert_eq!(manager.next_pane_wanting_a_look(), None);
}
