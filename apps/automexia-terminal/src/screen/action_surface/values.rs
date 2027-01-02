//! The page that asks for an action's values.
//!
//! It shows the command as it will be inserted while a value is typed. The form and
//! its rows are in `automexia_ui_model::action_values`; this connects them to the
//! palette. Nothing is inserted here: once every blank has a value, the action goes
//! on exactly as one without blanks does.

use automexia_command_productivity::actions::{
    preview_for_shell, ExecutionMode, PlaceholderBindings,
};
use automexia_ui_model::action_values::{
    ValueForm, ValueOutcome, ValueStep, BLANK_PREFIX,
};
use automexia_ui_model::quick_use::{review_reason, ActionUse};

use super::Screen;

/// The values of the action being used, and what the page shows of them.
#[derive(Default)]
pub(super) struct Values {
    form: Option<ValueForm>,
    /// What was wrong with the value in the field.
    note: Option<String>,
    /// What was typed and what was highlighted when the rows were last made.
    shown: Option<(String, Option<String>)>,
}

impl Values {
    /// Forgets the values, for the next use of an action.
    pub(super) fn clear(&mut self) {
        *self = Self::default();
    }

    /// The values, once every blank has one.
    pub(super) fn complete(&self) -> Option<PlaceholderBindings> {
        self.form
            .as_ref()
            .filter(|form| form.is_complete())
            .map(ValueForm::bindings)
    }
}

impl Screen<'_> {
    /// The values of the selected action when it has all of them. Otherwise it
    /// asks for the ones that `filled` does not have.
    pub(super) fn values_or_ask(
        &mut self,
        filled: &PlaceholderBindings,
    ) -> Option<PlaceholderBindings> {
        let shell = self.current_action_context().shell;
        let state = &mut self.action_surface.state;
        if state.values.form.is_none() {
            let action = state.selected.as_ref()?;
            state.values.form = Some(ValueForm::new(&action.placeholders, filled, shell));
        }
        let complete = state.values.complete();
        if complete.is_none() {
            self.show_action_values();
        }
        complete
    }

    /// Shows the field for the current blank.
    fn show_action_values(&mut self) {
        let values = &mut self.action_surface.state.values;
        values.note = None;
        values.shown = None;
        let Some(form) = values.form.as_ref() else {
            return;
        };
        let (prompt, text) = (form.prompt(), form.text());
        self.renderer
            .command_palette
            .enter_action_values(prompt, text);
        self.sync_action_values();
    }

    /// From the review of a command back to its values, to change one. An action
    /// without blanks has nothing to go back to.
    pub(super) fn return_to_values(&mut self) -> bool {
        let asked = self.renderer.command_palette.is_action_review()
            && self
                .action_surface
                .state
                .values
                .form
                .as_ref()
                .is_some_and(ValueForm::has_blanks);
        if asked {
            self.action_surface.state.expanded = None;
            self.action_surface.state.confirmation_armed = false;
            self.show_action_values();
        }
        asked
    }

    /// Makes the rows again when what is typed or highlighted changed. It is called
    /// before drawing and before a choice is used, so the command on the page is
    /// always the one Enter stands for.
    pub(crate) fn sync_action_values(&mut self) {
        let palette = &self.renderer.command_palette;
        if !palette.is_action_values() {
            return;
        }
        let typed = palette.query.clone();
        let mut highlighted = palette.selected_action_control();
        let values = &self.action_surface.state.values;
        let (Some(form), Some(action)) = (
            values.form.as_ref(),
            self.action_surface.state.selected.as_ref(),
        ) else {
            return;
        };
        let same_text = match values.shown.as_ref() {
            Some((text, focus)) if *text == typed => {
                if *focus == highlighted {
                    return;
                }
                true
            }
            _ => false,
        };
        if !same_text {
            highlighted = form.first_choice(&typed);
        }
        let note = values.note.clone().filter(|_| same_text);
        let command = preview_for_shell(
            action,
            form.shell(),
            &form.bindings_with(&typed, highlighted.as_deref()),
        );
        let controls =
            form.controls(&typed, &command, self.done_label(), note.as_deref());
        self.renderer
            .command_palette
            .update_action_values(controls, highlighted.as_deref());
        let values = &mut self.action_surface.state.values;
        values.note = note;
        values.shown = Some((typed, highlighted));
    }

    /// What happens once the last value is given.
    fn done_label(&self) -> &'static str {
        let state = &self.action_surface.state;
        let copies = state.wanted == ActionUse::Copy
            || state
                .selected
                .as_ref()
                .is_some_and(|action| action.execution == ExecutionMode::Copy);
        if state.wanted == ActionUse::Review
            || review_reason(state.wanted, self.use_facts()).is_some()
        {
            "Check the command"
        } else if copies {
            "Copy command"
        } else {
            "Insert command"
        }
    }

    /// Chooses the highlighted row of the page: what Enter and a click do.
    pub(crate) fn choose_action_value(&mut self) {
        self.sync_action_values();
        let blank = self
            .renderer
            .command_palette
            .selected_action_control()
            .and_then(|id| id.strip_prefix(BLANK_PREFIX)?.parse().ok());
        self.give_action_value(blank.map_or(ValueStep::On, ValueStep::Blank));
    }

    /// Goes to the next or the previous blank with what the page shows for this one.
    /// `false` when there is no other blank.
    pub(super) fn step_action_value(&mut self, step: ValueStep) -> bool {
        let others = self
            .action_surface
            .state
            .values
            .form
            .as_ref()
            .is_some_and(ValueForm::has_others);
        if others {
            self.sync_action_values();
            self.give_action_value(step);
        }
        others
    }

    /// Puts the highlighted value into the field, to change it before using it.
    pub(super) fn edit_suggested_value(&mut self) {
        self.sync_action_values();
        let palette = &self.renderer.command_palette;
        let (typed, highlighted) =
            (palette.query.clone(), palette.selected_action_control());
        if let Some(form) = self.action_surface.state.values.form.as_ref() {
            let value = form.chosen(&typed, highlighted.as_deref());
            self.renderer.command_palette.set_query(value);
        }
    }

    fn give_action_value(&mut self, step: ValueStep) {
        let palette = &self.renderer.command_palette;
        let (typed, highlighted) =
            (palette.query.clone(), palette.selected_action_control());
        let Some(form) = self.action_surface.state.values.form.as_mut() else {
            return;
        };
        let value = form.chosen(&typed, highlighted.as_deref());
        match form.give(value, step) {
            ValueOutcome::Asks => self.show_action_values(),
            ValueOutcome::Ready => self.continue_action_review(),
            ValueOutcome::Refused(problem) => {
                // The text stays in the field, so it can be put right.
                let values = &mut self.action_surface.state.values;
                values.note = Some(problem);
                values.shown = Some((typed, None));
                self.sync_action_values();
            }
        }
    }
}
