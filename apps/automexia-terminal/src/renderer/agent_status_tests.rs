use super::*;

#[test]
fn every_marker_differs_by_shape_as_well_as_colour() {
    let shapes = [
        Marker::Blocked,
        Marker::Failed,
        Marker::Working,
        Marker::Done,
        Marker::Bell,
    ]
    .map(Marker::shape);
    for (index, shape) in shapes.iter().enumerate() {
        assert!(!shapes[..index].contains(shape), "{shape:?} is used twice");
    }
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
    let label = || Some(Cow::Borrowed("codex is working"));
    assert_eq!(badge_text(Marker::Working, label()), None);
    assert_eq!(badge_text(Marker::Blocked, label()), label());
}
