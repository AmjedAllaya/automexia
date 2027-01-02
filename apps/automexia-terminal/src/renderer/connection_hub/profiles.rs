use super::*;
use crate::automexia::connections::{
    ProfileAction as Action, ProfileEditor, ProfileFocus as Focus,
};
use unicode_segmentation::UnicodeSegmentation;

struct Control {
    rect: Rect,
    label: String,
    /// The text of a form field, drawn after `label` so a long entry can keep
    /// its end in view while it is being typed.
    value: Option<String>,
    /// Muted text shown in an empty field that is not being edited.
    placeholder: &'static str,
    /// The last save was refused because of this field.
    problem: bool,
    /// The second line of a saved-connection row.
    detail: Option<String>,
    /// The action the screen is for, drawn so it stands out.
    primary: bool,
    action: Action,
    focus: Focus,
    selected: bool,
}
struct ProfileLayout {
    card: Rect,
    controls: Vec<Control>,
    note_y: f32,
    bottom: f32,
}

/// What the longest hint takes at the form's full width.
const NOTE_LINES: f32 = 3.0;
const NOTE_LINE_HEIGHT: f32 = 17.0;

fn layout(editor: &ProfileEditor, dimensions: (f32, f32, f32)) -> ProfileLayout {
    let viewport = Viewport::from_physical(dimensions.0, dimensions.1, dimensions.2);
    let width = (viewport.width - 24.0).clamp(1.0, 780.0);
    let preferred_height = if editor.draft.is_some() {
        676.0
    } else if editor.confirming_remove {
        240.0
    } else {
        (220.0 + editor.library.profiles.profiles.len().min(8) as f32 * 48.0).min(620.0)
    };
    let height = (viewport.height - 24.0).clamp(1.0, preferred_height);
    let card = Rect {
        x: (viewport.width - width) * 0.5,
        y: (viewport.height - height) * 0.5,
        width,
        height,
    };
    let left = card.x + 16.0;
    let inner_width = (width - 32.0).max(1.0);
    let mut controls = Vec::new();
    let close = Rect {
        x: card.x + width - 112.0,
        y: card.y + 12.0,
        width: 96.0,
        height: 32.0,
    };
    controls.push(Control {
        rect: bounded_to(close, card),
        label: "Back".into(),
        value: None,
        placeholder: "",
        problem: false,
        detail: None,
        primary: false,
        action: Action::Key(automexia_ui_model::connection_hub::HubKey::Escape),
        focus: Focus::Close,
        selected: false,
    });
    let footer_y = (card.y + height - 76.0).max(card.y + 48.0);
    let footer = |index: usize, count: usize| {
        bounded_to(
            Rect {
                x: left + (inner_width + 8.0) * index as f32 / count as f32,
                y: footer_y,
                width: ((inner_width - 8.0 * (count - 1) as f32) / count as f32).max(1.0),
                height: 34.0,
            },
            card,
        )
    };
    let mut note_y = card.y + 62.0;
    if editor.confirming_remove {
        controls.push(Control {
            rect: footer(0, 2),
            label: "Cancel".into(),
            value: None,
            placeholder: "",
            problem: false,
            detail: None,
            primary: false,
            action: Action::Cancel,
            focus: Focus::Cancel,
            selected: false,
        });
        controls.push(Control {
            rect: footer(1, 2),
            label: "Remove connection".into(),
            value: None,
            placeholder: "",
            problem: false,
            detail: None,
            primary: false,
            action: Action::ConfirmRemove,
            focus: Focus::Remove,
            selected: false,
        });
    } else if let Some(draft) = &editor.draft {
        let available = (footer_y - card.y - 78.0).max(1.0);
        // A hint or a refusal needs its lines more than the form needs to show
        // every field at once; the focused field is always in view.
        let notes = NOTE_LINES * NOTE_LINE_HEIGHT;
        let available = if available >= notes + 4.0 * 32.0 {
            available - notes
        } else {
            available
        };
        let count = ((available / 32.0).floor() as usize).clamp(1, Focus::TEXT.len() + 1);
        let focused = Focus::TEXT
            .iter()
            .position(|focus| *focus == editor.focus)
            .unwrap_or(Focus::TEXT.len());
        let start = focused.saturating_sub(count - 1);
        let row_height = (available / count as f32).min(58.0);
        for (index, (label, value, placeholder, focus, action)) in [
            (
                "Name",
                draft.name.clone(),
                "For example: Staging database",
                Focus::Name,
                Action::Focus(Focus::Name),
            ),
            (
                "Host",
                draft.host.clone(),
                "Host, ssh alias, or user@host:port",
                Focus::Host,
                Action::Focus(Focus::Host),
            ),
            (
                "User (optional)",
                draft.user.clone(),
                "Optional: ssh chooses when empty",
                Focus::User,
                Action::Focus(Focus::User),
            ),
            (
                "Port (optional)",
                draft.port.clone(),
                "Optional: usually 22",
                Focus::Port,
                Action::Focus(Focus::Port),
            ),
            (
                "Jump host (optional)",
                draft.jump.clone(),
                "Optional: a saved connection's name or user@host:port",
                Focus::Jump,
                Action::Focus(Focus::Jump),
            ),
            (
                "Key file (optional)",
                draft.key_file.clone(),
                "Optional: ~/.ssh/id_web",
                Focus::KeyFile,
                Action::Focus(Focus::KeyFile),
            ),
            (
                "Port forwards (optional)",
                draft.forwards.clone(),
                "Optional: L8080:db.internal:5432 D1080",
                Focus::Forwards,
                Action::Focus(Focus::Forwards),
            ),
            (
                "Credential source",
                format!("< {} >", editor.source_label()),
                "",
                Focus::Source,
                Action::CycleSource(true),
            ),
        ]
        .into_iter()
        .enumerate()
        .skip(start)
        .take(count)
        {
            controls.push(Control {
                rect: bounded_to(
                    Rect {
                        x: left,
                        y: card.y + 62.0 + row_height * (index - start) as f32,
                        width: inner_width,
                        height: row_height - 6.0,
                    },
                    card,
                ),
                label: label.into(),
                value: Some(value),
                placeholder,
                problem: editor.problem_field == Some(focus),
                detail: None,
                primary: false,
                action,
                focus,
                selected: false,
            });
        }
        note_y = card.y + 64.0 + row_height * count as f32;
        controls.push(Control {
            rect: footer(0, 2),
            label: "Save".into(),
            value: None,
            placeholder: "",
            problem: false,
            detail: None,
            primary: true,
            action: Action::Save,
            focus: Focus::Save,
            selected: false,
        });
        controls.push(Control {
            rect: footer(1, 2),
            label: "Cancel".into(),
            value: None,
            placeholder: "",
            problem: false,
            detail: None,
            primary: false,
            action: Action::Cancel,
            focus: Focus::Cancel,
            selected: false,
        });
    } else {
        let count = ((footer_y - card.y - 112.0) / 48.0).floor().max(1.0) as usize;
        let start = editor.selected.saturating_sub(count.saturating_sub(1));
        for (index, source) in editor
            .library
            .profiles
            .profiles
            .iter()
            .enumerate()
            .skip(start)
            .take(count)
        {
            controls.push(Control {
                rect: bounded_to(
                    Rect {
                        x: left,
                        y: card.y + 64.0 + (index - start) as f32 * 48.0,
                        width: inner_width,
                        height: 42.0,
                    },
                    card,
                ),
                label: source.display_name.clone(),
                value: None,
                placeholder: "",
                problem: false,
                detail: Some(format!(
                    "{}{}",
                    source.public_target,
                    match source.tunnels.len() {
                        0 => String::new(),
                        1 => "  ·  1 forward".to_owned(),
                        count => format!("  ·  {count} forwards"),
                    }
                )),
                primary: false,
                action: Action::Select(index),
                focus: Focus::List,
                selected: editor.selected == index,
            });
        }
        note_y = card.y
            + 66.0
            + editor.library.profiles.profiles.len().min(count) as f32 * 48.0;
        for (index, (label, action, focus)) in [
            ("Add", Action::Add, Focus::Add),
            ("Edit", Action::Edit, Focus::Edit),
            ("Duplicate", Action::Duplicate, Focus::Duplicate),
            ("Remove", Action::Remove, Focus::Remove),
        ]
        .into_iter()
        .enumerate()
        {
            controls.push(Control {
                rect: footer(index, 4),
                label: label.into(),
                value: None,
                placeholder: "",
                problem: false,
                detail: None,
                primary: false,
                action,
                focus,
                selected: false,
            });
        }
    }
    ProfileLayout {
        card,
        controls,
        note_y,
        bottom: footer_y - 8.0,
    }
}

pub(super) fn hit_test(
    editor: &ProfileEditor,
    x: f32,
    y: f32,
    dimensions: (f32, f32, f32),
) -> ConnectionHubHit {
    layout(editor, dimensions)
        .controls
        .into_iter()
        .filter(|control| editor.pending.is_none() || control.focus == Focus::Close)
        .find(|control| control.rect.contains(x, y))
        .map_or(ConnectionHubHit::Inert, |control| {
            ConnectionHubHit::Profile(control.action)
        })
}

/// One sentence under the form about the field that has focus.
fn field_hint(focus: Focus) -> &'static str {
    match focus {
        Focus::Name => "A label for the list, such as Staging database. Leave it empty to use the start of the host name.",
        Focus::Host => {
            "A host name, an alias from your ssh config, an IP address, or a whole ssh command, pasted."
        }
        Focus::User => "Leave empty to let ssh choose the user.",
        Focus::Port => "Leave empty to let ssh choose the port, usually 22.",
        Focus::Jump => {
            "The server to go through first. Separate several with commas. ssh signs in to it with your agent's keys or your ssh config."
        }
        Focus::KeyFile => {
            "Only the path is saved, never the key. A name without a folder means ~/.ssh. Leave it empty to use your agent's keys and ssh's own."
        }
        Focus::Forwards => {
            "L8080:db.internal:5432 reaches a host through the server. R9000:localhost:3000 shares a local port with the server. D1080 starts a SOCKS proxy. Listeners stay on loopback. A connection with forwards ignores your ssh config file."
        }
        Focus::Source => {
            "Left and Right pick where keys come from. Passwords and private keys stay in your external agent."
        }
        _ => {
            "Save connection details only. Add agent sources in Vaults. Managed connection launching is unavailable in this build."
        }
    }
}

pub(super) fn render(
    editor: &ProfileEditor,
    preedit: Option<&str>,
    sugarloaf: &mut Sugarloaf,
    dimensions: (f32, f32, f32),
    theme: &UiTheme,
) {
    let layout = layout(editor, dimensions);
    sugarloaf.begin_modal_layer();
    rounded(sugarloaf, layout.card, theme.border, CARD_RADIUS);
    rounded(
        sugarloaf,
        inset(layout.card, 1.0),
        theme.background,
        CARD_RADIUS,
    );
    let title = text(18.0, color_u8(theme.text), true);
    let body = text(13.0, color_u8(theme.text), false);
    let muted = text(12.0, color_u8(theme.muted_text), false);
    let caption = text(11.0, color_u8(theme.muted_text), false);
    let problem_caption = text(11.0, color_u8(theme.danger), false);
    let problem_note = text(12.0, color_u8(theme.danger), false);
    let primary = text(13.0, color_u8(theme.accent), true);
    sugarloaf.text_mut().draw(
        layout.card.x + 16.0,
        layout.card.y + 18.0,
        "Saved connections",
        &title,
    );
    for control in &layout.controls {
        let focused = editor.focus == control.focus
            && (control.focus != Focus::List || control.selected);
        rounded(
            sugarloaf,
            control.rect,
            if control.problem {
                theme.danger
            } else if focused || control.primary {
                theme.accent
            } else {
                theme.border
            },
            7.0,
        );
        rounded(
            sugarloaf,
            inset(control.rect, 1.0),
            if control.selected {
                theme.raised
            } else {
                theme.surface
            },
            6.0,
        );
        let maximum = ((control.rect.width - 20.0) / 7.5).max(1.0) as usize;
        let editing = focused && editor.text_focused();
        match &control.value {
            // A field with room shows its name above what is typed, so the
            // name never competes with the text for width.
            Some(value) if control.rect.height >= 42.0 => {
                sugarloaf.text_mut().draw(
                    control.rect.x + 10.0,
                    control.rect.y + 7.0,
                    &truncated(&control.label, maximum),
                    if control.problem {
                        &problem_caption
                    } else {
                        &caption
                    },
                );
                let (shown, options) = if editing {
                    // Keep the end of a long entry in view while it is typed.
                    let entry = format!("{value}{}|", preedit.unwrap_or_default());
                    (tail_truncated(&entry, maximum), &body)
                } else if value.is_empty() && !control.placeholder.is_empty() {
                    (truncated(control.placeholder, maximum), &muted)
                } else {
                    (truncated(value, maximum), &body)
                };
                sugarloaf.text_mut().draw(
                    control.rect.x + 10.0,
                    control.rect.y + 24.0,
                    &shown,
                    options,
                );
            }
            Some(value) => {
                let prefix = format!("{}: ", control.label);
                let budget = maximum
                    .saturating_sub(prefix.graphemes(true).count())
                    .max(1);
                let shown = if editing {
                    let entry = format!("{value}{}|", preedit.unwrap_or_default());
                    format!("{prefix}{}", tail_truncated(&entry, budget))
                } else {
                    format!("{prefix}{}", truncated(value, budget))
                };
                sugarloaf.text_mut().draw(
                    control.rect.x + 8.0,
                    control.rect.y + (control.rect.height - 13.0) * 0.5,
                    &shown,
                    &body,
                );
            }
            None => match &control.detail {
                Some(detail) if control.rect.height >= 38.0 => {
                    sugarloaf.text_mut().draw(
                        control.rect.x + 10.0,
                        control.rect.y + 6.0,
                        &truncated(&control.label, maximum),
                        &body,
                    );
                    sugarloaf.text_mut().draw(
                        control.rect.x + 10.0,
                        control.rect.y + 23.0,
                        &truncated(detail, maximum),
                        &caption,
                    );
                }
                Some(detail) => {
                    let line = format!("{}  ·  {detail}", control.label);
                    sugarloaf.text_mut().draw(
                        control.rect.x + 8.0,
                        control.rect.y + (control.rect.height - 13.0) * 0.5,
                        &truncated(&line, maximum),
                        &body,
                    );
                }
                None => {
                    let shown = truncated(&control.label, maximum);
                    let options = if control.primary { &primary } else { &body };
                    let width = sugarloaf.text_mut().measure(&shown, options);
                    sugarloaf.text_mut().draw(
                        control.rect.x + ((control.rect.width - width) * 0.5).max(8.0),
                        control.rect.y + (control.rect.height - 13.0) * 0.5,
                        &shown,
                        options,
                    );
                }
            },
        }
    }
    let message = if editor.confirming_remove {
        "Remove this saved connection? Connections used by a workspace or another connection cannot be removed."
    } else if editor.draft.is_some() {
        field_hint(editor.focus)
    } else if editor.library.profiles.profiles.is_empty() {
        "No saved connections yet. Hosts found in your ssh config show up under Connections without saving."
    } else {
        "Passwords and private keys stay in your external agent."
    };
    let problem = editor.notice_is_problem();
    let message = editor.notice.unwrap_or(message);
    let line_count = ((layout.bottom - layout.note_y) / NOTE_LINE_HEIGHT)
        .floor()
        .max(0.0) as usize;
    for (index, line) in wrap_without_truncation(
        message,
        ((layout.card.width - 32.0) / 7.0).max(1.0) as usize,
    )
    .iter()
    .take(line_count)
    .enumerate()
    {
        sugarloaf.text_mut().draw(
            layout.card.x + 16.0,
            layout.note_y + index as f32 * NOTE_LINE_HEIGHT,
            line,
            if problem { &problem_note } else { &muted },
        );
    }
    crate::renderer::ui_theme::draw_shortcut_hint(
        sugarloaf.text_mut(),
        [
            layout.card.x + 16.0,
            layout.card.y + layout.card.height - 38.0,
            (layout.card.width - 32.0).max(0.0),
            32.0,
        ],
        if editor.text_focused() {
            "Tab: next | Enter: save | Esc: back"
        } else if editor.draft.is_some() || editor.confirming_remove {
            "Tab: next | Enter: select | Esc: back"
        } else {
            "N: add | Enter: edit | D: duplicate | Del: remove | Esc: back"
        },
        10.0,
        *theme,
    );
    sugarloaf.end_modal_layer();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::automexia::connections::HubLibrarySnapshot;
    #[test]
    fn profile_focus_scrolls_small_form_without_overlapping_pointer_targets() {
        let mut editor = ProfileEditor::new(&HubLibrarySnapshot::default());
        editor.apply(Action::Add);
        for dimensions in [
            (320.0, 240.0, 1.0),
            (640.0, 480.0, 2.0),
            (1600.0, 950.0, 1.0),
        ] {
            for focus in [
                Focus::Name,
                Focus::Host,
                Focus::User,
                Focus::Port,
                Focus::Jump,
                Focus::KeyFile,
                Focus::Forwards,
                Focus::Source,
                Focus::Save,
                Focus::Cancel,
            ] {
                editor.apply(Action::Focus(focus));
                let layout = layout(&editor, dimensions);
                let mut presentation = super::super::tests::presentation();
                presentation.profile_editor = Some(editor.clone());
                let mut hub = ConnectionHub::default();
                hub.set_presentation(Some(presentation));
                assert!(layout.controls.iter().any(|c| c.focus == focus));
                for (index, control) in layout.controls.iter().enumerate() {
                    let r = control.rect;
                    assert!(r.x >= layout.card.x && r.y >= layout.card.y);
                    assert!(r.x + r.width <= layout.card.x + layout.card.width);
                    assert!(r.y + r.height <= layout.card.y + layout.card.height);
                    assert_eq!(
                        hit_test(
                            &editor,
                            r.x + r.width / 2.0,
                            r.y + r.height / 2.0,
                            dimensions
                        ),
                        ConnectionHubHit::Profile(control.action.clone())
                    );
                    assert_eq!(
                        hub.hit_test(
                            r.x + r.width / 2.0,
                            r.y + r.height / 2.0,
                            dimensions
                        ),
                        Some(ConnectionHubHit::Profile(control.action.clone()))
                    );
                    for other in &layout.controls[index + 1..] {
                        let b = other.rect;
                        assert!(
                            r.x + r.width <= b.x
                                || b.x + b.width <= r.x
                                || r.y + r.height <= b.y
                                || b.y + b.height <= r.y,
                            "controls overlap"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn a_long_entry_keeps_its_end_in_view_while_it_is_typed() {
        assert_eq!(tail_truncated("short", 10), "short");
        assert_eq!(tail_truncated("abcdefghij", 10), "abcdefghij");
        assert_eq!(tail_truncated("abcdefghijk", 10), "…cdefghijk");
        assert_eq!(tail_truncated("abcdef", 1), "…f");
        // Whole graphemes, never half of a cluster.
        assert_eq!(tail_truncated("ab👨‍👩‍👧cd", 4), "…👨‍👩‍👧cd");
        assert_eq!(tail_truncated("", 4), "");
    }

    #[test]
    fn saved_list_buttons_stay_in_the_card_and_each_reaches_its_own_action() {
        use crate::automexia::connections::{ConnectionHubRuntime, ProfileEffect};
        use std::time::Duration;
        let temporary = tempfile::tempdir().unwrap();
        let runtime = ConnectionHubRuntime::open_at_root(temporary.path());
        assert!(runtime.wait_for_settled(Duration::from_secs(5)));
        let mut editor = ProfileEditor::new(&runtime.snapshot().library);
        for name in ["One", "Two", "Three"] {
            editor.apply(Action::Add);
            for (focus, value) in
                [(Focus::Name, name), (Focus::Host, "shell.example.test")]
            {
                editor.apply(Action::Focus(focus));
                editor.apply(Action::SelectAll);
                editor.apply(Action::Append(value.into()));
            }
            let ProfileEffect::Save { revision, edit } = editor.apply(Action::Save)
            else {
                panic!("the draft did not produce a save");
            };
            editor.pending = Some(
                runtime
                    .apply_library_edit(revision, edit, Box::new(|| {}))
                    .unwrap(),
            );
            assert!(runtime.wait_for_settled(Duration::from_secs(5)));
            let snapshot = runtime.snapshot();
            editor.sync(&snapshot.library, &snapshot.library_change);
            assert!(editor.pending.is_none());
        }
        assert_eq!(editor.library.profiles.profiles.len(), 3);
        for dimensions in [
            (320.0, 240.0, 1.0),
            (640.0, 480.0, 2.0),
            (1600.0, 950.0, 1.0),
        ] {
            let layout = layout(&editor, dimensions);
            let mut actions = Vec::new();
            for (index, control) in layout.controls.iter().enumerate() {
                let r = control.rect;
                assert!(r.x >= layout.card.x && r.y >= layout.card.y);
                assert!(r.x + r.width <= layout.card.x + layout.card.width);
                assert!(r.y + r.height <= layout.card.y + layout.card.height);
                assert_eq!(
                    hit_test(
                        &editor,
                        r.x + r.width / 2.0,
                        r.y + r.height / 2.0,
                        dimensions
                    ),
                    ConnectionHubHit::Profile(control.action.clone())
                );
                for other in &layout.controls[index + 1..] {
                    let b = other.rect;
                    assert!(
                        r.x + r.width <= b.x
                            || b.x + b.width <= r.x
                            || r.y + r.height <= b.y
                            || b.y + b.height <= r.y,
                        "controls overlap at {dimensions:?}"
                    );
                }
                actions.push(control.action.clone());
            }
            for expected in [Action::Add, Action::Edit, Action::Duplicate, Action::Remove]
            {
                assert!(
                    actions.contains(&expected),
                    "{expected:?} at {dimensions:?}"
                );
            }
        }
    }

    #[test]
    fn the_form_has_room_for_a_label_over_each_value_and_marks_the_refused_field() {
        let mut editor = ProfileEditor::new(&HubLibrarySnapshot::default());
        editor.apply(Action::Add);
        editor.apply(Action::Focus(Focus::Save));
        editor.apply(Action::Save);
        let layout = layout(&editor, (1600.0, 950.0, 1.0));
        let fields = layout
            .controls
            .iter()
            .filter(|control| control.value.is_some())
            .collect::<Vec<_>>();
        assert_eq!(fields.len(), 8);
        assert!(fields.iter().all(|control| control.rect.height >= 42.0));
        assert!(fields[..7]
            .iter()
            .all(|control| !control.placeholder.is_empty()));
        // Only the host is needed, so only the host field is marked.
        assert_eq!(fields.iter().filter(|control| control.problem).count(), 1);
        assert!(fields[1].problem);
        // There is room below the form for the three lines of the longest hint.
        let notes = NOTE_LINES * NOTE_LINE_HEIGHT;
        assert!(layout.note_y + notes <= layout.bottom);
        // A window of 800 by 600 shows fewer fields, and still the whole notice.
        let small = super::layout(&editor, (800.0, 600.0, 1.0));
        assert!(small.note_y + notes <= small.bottom);
        assert!(small.controls.iter().filter(|c| c.value.is_some()).count() >= 7);
    }
}
