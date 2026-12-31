use super::super::{create_mock_context, ContextDimension, ContextManager};
use crate::event::VoidListener;
use rio_backend::ansi::program_status::ProgramState;
use rio_backend::event::WindowId;
use rio_backend::performer::handler::Processor;

type Manager = ContextManager<VoidListener>;

fn manager() -> Manager {
    Manager::start_with_capacity(8, VoidListener {}, WindowId::from(72))
        .expect("dead context manager")
}

/// Print `payload` as an OSC 7501 report in the pane, then deliver its event.
fn report(manager: &mut Manager, route_id: usize, payload: &str) -> bool {
    let context = manager.get_by_route_id(route_id).expect("open pane");
    Processor::default().advance(
        &mut *context.terminal.lock(),
        format!("\x1b]7501;{payload}\x1b\\").as_bytes(),
    );
    manager.refresh_program_status(route_id)
}

fn shown(manager: &Manager, tab: usize) -> Option<(ProgramState, bool)> {
    manager
        .tab_program_status(tab)
        .map(|status| (status.state, status.seen))
}

#[test]
fn text_from_a_program_loses_what_could_hide_or_reorder_it() {
    let mut manager = manager();
    let route = manager.current_route();
    // `approve`, a right-to-left override, `gpj`; then only invisible marks.
    assert!(report(
        &mut manager,
        route,
        "state=blocked:msg=YXBwcm92ZeKArmdwag==:title=4oCu4oGmICA="
    ));
    let status = manager.tab_program_status(0).unwrap();
    assert_eq!(status.message.as_deref(), Some("approvegpj"));
    assert_eq!(status.title, None);
    assert!(
        !manager.refresh_program_status(route),
        "nothing new to draw"
    );
}

#[test]
fn a_result_in_the_background_stays_until_its_tab_is_looked_at() {
    let mut manager = manager();
    manager.add_context(false, 1);
    manager.set_current(0);
    manager.sync_terminal_focus(true);
    let first = manager.current_route();
    manager.set_current(1);
    let second = manager.current_route();
    manager.set_current(0);

    assert!(report(&mut manager, first, "state=done"));
    assert_eq!(shown(&manager, 0), Some((ProgramState::Done, true)));
    assert!(report(&mut manager, second, "state=done"));
    assert_eq!(shown(&manager, 1), Some((ProgramState::Done, false)));

    manager.set_current(1);
    manager.sync_terminal_focus(true);
    assert_eq!(shown(&manager, 1), Some((ProgramState::Done, true)));
}

#[test]
fn a_window_without_focus_sees_nothing_until_it_is_focused_again() {
    let mut manager = manager();
    let route = manager.current_route();
    manager.sync_terminal_focus(false);
    assert!(report(&mut manager, route, "state=error"));
    assert_eq!(shown(&manager, 0), Some((ProgramState::Error, false)));
    manager.sync_terminal_focus(true);
    assert_eq!(shown(&manager, 0), Some((ProgramState::Error, true)));
}

#[test]
fn a_tab_shows_the_most_urgent_of_its_panes_and_local_tabs() {
    let mut manager = manager();
    let first = manager.current_route();
    let pane = |rich_text_id| {
        create_mock_context(
            VoidListener {},
            WindowId::from(72),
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

    assert!(report(&mut manager, first, "state=working"));
    assert_eq!(shown(&manager, 0), Some((ProgramState::Working, false)));
    assert!(report(&mut manager, split_route, "state=blocked"));
    assert!(report(&mut manager, local_route, "state=idle"));
    assert_eq!(shown(&manager, 0), Some((ProgramState::Blocked, false)));
    assert!(report(&mut manager, split_route, "state=clear"));
    assert_eq!(shown(&manager, 0), Some((ProgramState::Working, false)));
}

#[test]
fn an_ended_process_and_a_restored_tab_show_the_truth() {
    let mut manager = manager();
    manager.add_context(false, 1);
    manager.set_current(1);
    manager.sync_terminal_focus(true);
    let closed = manager.current_route();
    assert!(report(&mut manager, closed, "state=working"));

    assert!(manager.test_park_current_topology());
    manager.sync_terminal_focus(true);
    // The program finishes while its tab is closed and nobody is told.
    let parked = manager
        .parked_topologies
        .iter_mut()
        .find_map(|entry| entry.grid.get_by_route_id(closed))
        .expect("parked pane");
    Processor::default()
        .advance(&mut *parked.terminal.lock(), b"\x1b]7501;state=done\x1b\\");
    assert!(manager.test_undo_topology());
    assert_eq!(shown(&manager, 1), Some((ProgramState::Done, false)));
    manager.sync_terminal_focus(true);
    assert_eq!(shown(&manager, 1), Some((ProgramState::Done, true)));

    assert!(report(&mut manager, closed, "state=blocked:id=next"));
    assert!(manager.end_program_status(closed));
    assert_eq!(shown(&manager, 1), Some((ProgramState::Done, true)));
}

#[test]
fn the_jump_takes_the_most_pressing_pane_and_cycles_among_equals() {
    let panes = [
        (10, None),
        (11, Some(2)),
        (12, Some(5)),
        (13, None),
        (14, Some(5)),
    ];
    // The most pressing one after the pane in front, wrapping around.
    assert_eq!(super::next_after(&panes, 10), Some(12));
    assert_eq!(super::next_after(&panes, 12), Some(14));
    assert_eq!(super::next_after(&panes, 14), Some(12));
    // A pane that no longer exists starts from the beginning.
    assert_eq!(super::next_after(&panes, 99), Some(12));
    // Never the pane in front, even when it is the only one that waits.
    assert_eq!(super::next_after(&[(1, Some(5)), (2, None)], 1), None);
    assert_eq!(super::next_after(&[], 1), None);
}

#[test]
fn the_jump_visits_waiting_panes_first_and_forgets_results_once_seen() {
    let mut manager = manager();
    manager.add_context(false, 1);
    manager.add_context(false, 2);
    let routes: Vec<usize> = (0..3)
        .map(|tab| {
            manager.set_current(tab);
            manager.current_route()
        })
        .collect();
    manager.set_current(0);
    manager.sync_terminal_focus(true);
    assert_eq!(manager.next_pane_wanting_a_look(), None);

    // Work in progress is not a reason to go anywhere.
    assert!(report(&mut manager, routes[1], "state=working"));
    assert_eq!(manager.next_pane_wanting_a_look(), None);

    assert!(report(&mut manager, routes[1], "state=done"));
    assert!(report(&mut manager, routes[2], "state=blocked"));
    assert_eq!(manager.next_pane_wanting_a_look(), Some(routes[2]));

    manager.set_current(2);
    manager.sync_terminal_focus(true);
    assert_eq!(manager.next_pane_wanting_a_look(), Some(routes[1]));

    // Looking at the result settles it; the question is still open.
    manager.set_current(1);
    manager.sync_terminal_focus(true);
    assert_eq!(manager.next_pane_wanting_a_look(), Some(routes[2]));
    manager.set_current(2);
    manager.sync_terminal_focus(true);
    assert_eq!(manager.next_pane_wanting_a_look(), None);
}
