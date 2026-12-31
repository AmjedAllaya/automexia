use super::*;

const AREA: [f32; 4] = [0.0, 40.0, WIDTH, 400.0];

fn tab(current: bool, panes: &[usize]) -> TabEntry {
    TabEntry {
        title: "shell".into(),
        color: None,
        marker: None,
        current,
        panes: panes
            .iter()
            .map(|&route_id| PaneEntry {
                route_id,
                label: "codex is working".into(),
                marker: Some(Marker::Working),
                focused: false,
            })
            .collect(),
    }
}

fn arranged(tabs: &[TabEntry]) -> TabSidebar {
    let mut sidebar = TabSidebar::default();
    sidebar.arrange(tabs, AREA);
    sidebar
}

#[test]
fn only_a_wide_window_moves_the_tabs_to_the_side() {
    assert_eq!(width(false, 2000.0), 0.0);
    assert_eq!(width(true, 639.0), 0.0);
    assert_eq!(width(true, 640.0), WIDTH);

    let mut navigation = Navigation {
        vertical_tabs: true,
        ..Default::default()
    };
    assert_eq!(width_for(&navigation, 1600.0, 2.0), WIDTH);
    // The same physical width is a narrow window on a denser screen.
    assert_eq!(width_for(&navigation, 1200.0, 2.0), 0.0);
    navigation.mode = rio_backend::config::navigation::NavigationMode::Plain;
    assert_eq!(width_for(&navigation, 1600.0, 1.0), 0.0);
}

#[test]
fn a_click_finds_the_tab_its_close_button_or_a_pane() {
    let sidebar = arranged(&[tab(true, &[7]), tab(false, &[])]);
    let first = sidebar.tab_row(0).unwrap();
    let second = sidebar.tab_row(1).unwrap();
    let pane_y = first[1] + TAB_HEIGHT + ROW_GAP + 1.0;

    assert_eq!(first, [PADDING, 40.0 + PADDING, WIDTH - 16.0, TAB_HEIGHT]);
    assert_eq!(second[1], pane_y - 1.0 + PANE_HEIGHT + ROW_GAP + TAB_GAP);
    assert_eq!(
        sidebar.target_at(40.0, first[1] + 1.0),
        Some(Target::Tab(0))
    );
    assert_eq!(
        sidebar.target_at(first[0] + first[2] - 2.0, second[1] + 1.0),
        Some(Target::CloseTab(1))
    );
    assert_eq!(sidebar.target_at(60.0, pane_y), Some(Target::Pane(7)));
    // Between rows, below the list and beside it there is nothing to do.
    assert_eq!(sidebar.target_at(60.0, pane_y - 2.0), None);
    assert_eq!(sidebar.target_at(60.0, 430.0), None);
    assert_eq!(sidebar.target_at(WIDTH + 1.0, first[1] + 1.0), None);
    assert!(sidebar.contains(60.0, 430.0));
    assert!(!sidebar.contains(WIDTH + 1.0, 430.0));
    assert!(!sidebar.contains(60.0, 39.0));
}

#[test]
fn a_lone_tab_has_no_close_button() {
    let sidebar = arranged(&[tab(true, &[])]);
    let row = sidebar.tab_row(0).unwrap();
    assert_eq!(
        sidebar.target_at(row[0] + row[2] - 2.0, row[1] + 1.0),
        Some(Target::Tab(0))
    );
}

#[test]
fn a_long_list_scrolls_and_shows_the_current_tab() {
    let mut tabs: Vec<TabEntry> = (0..30).map(|_| tab(false, &[])).collect();
    tabs[20].current = true;
    let mut sidebar = arranged(&tabs);
    let row = sidebar.tab_row(20).expect("the current tab is in view");
    assert!(row[1] >= 40.0 && row[1] + row[3] <= 440.0);
    assert_eq!(sidebar.tab_row(0), None, "scrolled out of view");

    // The wheel moves the list and arranging again keeps the user's place.
    assert!(sidebar.scroll_by(10_000.0));
    assert!(!sidebar.scroll_by(10_000.0));
    assert!(!sidebar.scroll_by(f32::NAN));
    sidebar.arrange(&tabs, AREA);
    assert_eq!(sidebar.tab_row(0).map(|row| row[1]), Some(40.0 + PADDING));

    // Switching tabs brings the new one into view.
    tabs[20].current = false;
    tabs[29].current = true;
    sidebar.arrange(&tabs, AREA);
    assert!(sidebar.tab_row(29).is_some());
}

#[test]
fn hover_follows_the_pointer_and_hiding_forgets_it() {
    let mut sidebar = arranged(&[tab(true, &[]), tab(false, &[])]);
    let row = sidebar.tab_row(1).unwrap();
    assert!(sidebar.set_hover(Some((40.0, row[1] + 1.0))));
    assert!(!sidebar.set_hover(Some((41.0, row[1] + 1.0))));
    assert!(sidebar.set_hover(None));

    sidebar.hide();
    assert!(!sidebar.contains(40.0, row[1] + 1.0));
    assert_eq!(sidebar.tab_row(0), None);
    assert_eq!(sidebar.target_at(40.0, row[1] + 1.0), None);
}
