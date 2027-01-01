//! The palette's page for the values of an action: one field with rows below it.

use automexia_ui_model::action_values::{BLANK_PREFIX, SUGGESTION_PREFIX};
use automexia_ui_model::quick_actions::QuickActionControl;

use super::{CommandPalette, PaletteMode, MAX_VISIBLE_RESULTS};

/// What the keys do on the page that asks for an action's values. A key that would
/// do nothing there is left out.
pub(super) fn keys_hint(controls: &[QuickActionControl]) -> &'static str {
    let offers = |prefix: &str| controls.iter().any(|row| row.id.starts_with(prefix));
    match (offers(SUGGESTION_PREFIX), offers(BLANK_PREFIX)) {
        (true, true) => {
            "Enter: use | Arrows: choose | Right: change it | Tab: other value | Esc: back"
        }
        (true, false) => "Enter: use | Arrows: choose | Right: change it | Esc: back",
        (false, true) => "Enter: next | Tab: other value | Esc: back",
        (false, false) => "Enter: use | Esc: back",
    }
}
impl CommandPalette {
    /// Asks for one value. A value it already has is filled in and selected, so
    /// typing replaces it and Enter keeps it. The rows follow in
    /// [`Self::update_action_values`].
    pub fn enter_action_values(&mut self, prompt: String, value: String) {
        self.mode = PaletteMode::QuickActionValues {
            prompt,
            controls: Vec::new(),
        };
        // See `enter_action_page`: the row count of the last mode must not
        // leave this one scrolled past its first rows.
        self.visible_results = MAX_VISIBLE_RESULTS;
        let fills_in = !value.is_empty();
        self.set_query(value);
        self.query_selected = fills_in;
    }

    /// Replaces the rows under the field and highlights the one named `focus`.
    pub fn update_action_values(
        &mut self,
        rows: Vec<QuickActionControl>,
        focus: Option<&str>,
    ) {
        if let PaletteMode::QuickActionValues { controls, .. } = &mut self.mode {
            *controls = rows;
            self.focus_action_control(focus);
        }
    }

    pub fn is_action_values(&self) -> bool {
        matches!(self.mode, PaletteMode::QuickActionValues { .. })
    }

    /// Whether what is typed is a text of its own, not a search.
    pub fn takes_action_text(&self) -> bool {
        self.is_action_text() || self.is_action_values()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_values_page_keeps_its_rows_while_typing_and_says_which_keys_work() {
        let mut palette = CommandPalette::new();
        palette.set_enabled(true);
        palette.enter_action_values("Which pod? (required)".into(), "web-1".into());
        // A value it already has is replaced by typing and kept by Enter.
        assert!(palette.action_query_selected());
        assert_eq!(palette.action_query_prefix(), "");
        let suggestion = format!("{SUGGESTION_PREFIX}0");
        let blank = format!("{BLANK_PREFIX}1");
        let rows = vec![
            QuickActionControl::code("kubectl logs web-1"),
            QuickActionControl::new("accept-text", "Insert command", "Enter").primary(),
            QuickActionControl::new(suggestion.clone(), "web-2", "Default"),
            QuickActionControl::heading("Other values"),
            QuickActionControl::new(blank.clone(), "lines", "Needed"),
        ];
        palette.update_action_values(rows.clone(), Some(&suggestion));
        assert_eq!(palette.query, "web-1");
        assert_eq!(
            palette.selected_action_control().as_deref(),
            Some(&*suggestion)
        );
        palette.set_query("zzz".into());
        assert_eq!(palette.filtered_rows().len(), rows.len());
        assert_eq!(
            palette.selected_action_control().as_deref(),
            Some("accept-text")
        );
        palette.move_selection_down();
        palette.move_selection_down();
        assert_eq!(palette.selected_action_control().as_deref(), Some(&*blank));

        assert!(keys_hint(&rows).contains("Right"));
        assert!(keys_hint(&rows).contains("Tab"));
        assert!(!keys_hint(&rows[..3]).contains("Tab"));
        assert!(!keys_hint(&rows[..2]).contains("Right"));
        // Alt+Left and Backspace in the field are the screen's to handle.
        assert!(palette.takes_action_text());
        // Rows for a page that is gone change nothing.
        palette.enter_action_search(Vec::new(), String::new());
        palette.update_action_values(rows, None);
        assert!(palette.is_action_search());
    }
}
