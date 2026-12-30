use super::*;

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
fn every_marker_differs_by_shape_as_well_as_colour() {
    let glyphs = [
        Marker::Blocked,
        Marker::Failed,
        Marker::Working,
        Marker::Done,
    ]
    .map(Marker::glyph);
    for (index, glyph) in glyphs.iter().enumerate() {
        assert!(!glyphs[..index].contains(glyph), "{glyph:?} is used twice");
    }
}

#[test]
fn the_label_names_the_program_and_what_it_needs() {
    let mut blocked = status(ProgramState::Blocked);
    assert_eq!(label(&blocked), "Program is waiting for you");
    blocked.title = Some("Deploy".into());
    blocked.kind = Some(BlockedKind::Auth);
    assert_eq!(label(&blocked), "Deploy needs you to sign in");
    blocked.app = Some("codex".into());
    blocked.kind = Some(BlockedKind::Permission);
    assert_eq!(label(&blocked), "codex needs permission");
    blocked.kind = Some(BlockedKind::Question);
    assert_eq!(label(&blocked), "codex has a question");

    let mut working = status(ProgramState::Working);
    working.app = Some("codex".into());
    assert_eq!(label(&working), "codex is working");
    working.progress = Some(40);
    assert_eq!(label(&working), "codex is working · 40%");
    assert_eq!(label(&status(ProgramState::Done)), "Program finished");
    assert_eq!(label(&status(ProgramState::Error)), "Program failed");
    assert_eq!(label(&status(ProgramState::Idle)), "Program is idle");
}

#[test]
fn a_badge_stays_inside_its_pane() {
    for width in [0.0, 30.0, 80.0, 200.0, 259.0, 260.0, 600.0, 2400.0] {
        for text_width in [0.0, 90.0, 5000.0] {
            let pane = [100.0, 50.0, width, 200.0];
            let Some([x, y, badge_width, badge_height]) = badge_rect(pane, text_width)
            else {
                assert!(width < 60.0, "no badge in a {width} pane");
                continue;
            };
            assert!(x >= pane[0], "{width} {text_width}: starts at {x}");
            assert!(x + badge_width <= pane[0] + width);
            assert!(y >= pane[1] && y + badge_height <= pane[1] + pane[3]);
            let dot_only = MARKER_SIZE + BADGE_PADDING * 2.0;
            if width < BADGE_MIN_PANE_WIDTH || text_width == 0.0 {
                assert_eq!(badge_width, dot_only);
            } else {
                assert!(badge_width > dot_only);
            }
        }
    }
    assert_eq!(badge_rect([0.0, 0.0, 500.0, 10.0], 50.0), None);
    assert_eq!(badge_rect([0.0, 0.0, f32::NAN, 200.0], 50.0), None);
}

#[test]
fn work_in_progress_shows_no_words_over_the_output() {
    let working = status(ProgramState::Working);
    assert_eq!(badge_text(Marker::Working, &working), None);
    let blocked = status(ProgramState::Blocked);
    assert!(badge_text(Marker::Blocked, &blocked).is_some());
}
