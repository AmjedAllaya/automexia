//! The one page that asks for every value of a Quick Action.
//!
//! The field takes the value of one blank. Below it are the command as it stands,
//! the values that can be picked instead of typed, and the other blanks. Nothing
//! here reads a terminal, puts anything on the prompt or keeps a value.

use automexia_command_productivity::actions::{
    check_value_for_shell, Placeholder, PlaceholderBindings, ShellKind, MAX_STRING_BYTES,
};

use crate::quick_actions::{
    command_display_rows, shell_name, value_prompt, QuickActionControl,
};
use crate::quick_save::ACCEPT_TEXT_CONTROL_ID;

/// Control that uses a suggested value; its position follows.
pub const SUGGESTION_PREFIX: &str = "value-use-";
/// Control that goes to another blank; its position follows.
pub const BLANK_PREFIX: &str = "value-blank-";

/// Most rows of the command shown above the choices.
const COMMAND_ROWS: usize = 3;

/// Said when a value is needed and nothing was typed.
const NEEDED_NOTE: &str = "A value is needed";

/// One blank and what it holds so far.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Field {
    blank: Placeholder,
    /// What was chosen for it. Empty means its default, or nothing for a blank
    /// that may be left out.
    value: Option<String>,
}

/// Where a value that was just given leads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ValueStep {
    /// To the next blank that has no value, or to the finished command.
    On,
    /// To the blank after this one, whether or not it has a value.
    Next,
    /// To the blank before this one.
    Previous,
    /// To one blank.
    Blank(usize),
}

/// What happened to a value that was given.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ValueOutcome {
    /// Another blank is being asked for.
    Asks,
    /// Every blank has a value, so the command is ready.
    Ready,
    /// The value cannot be used, and why.
    Refused(String),
}

/// The values of one use of an action.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ValueForm {
    fields: Vec<Field>,
    current: usize,
    shell: ShellKind,
}

impl ValueForm {
    /// Starts at the first of `blanks` that `filled` has no value for.
    pub fn new(
        blanks: &[Placeholder],
        filled: &PlaceholderBindings,
        shell: ShellKind,
    ) -> Self {
        let fields: Vec<Field> = blanks
            .iter()
            .map(|blank| Field {
                blank: blank.clone(),
                value: filled.get(&blank.name).map(str::to_owned),
            })
            .collect();
        let mut form = Self {
            fields,
            current: 0,
            shell,
        };
        form.current = form.open_after(None).unwrap_or(0);
        form
    }

    /// Whether every blank has a value, so nothing has to be asked.
    pub fn is_complete(&self) -> bool {
        self.fields.iter().all(|field| field.value.is_some())
    }

    /// What the field asks for.
    pub fn prompt(&self) -> String {
        self.fields
            .get(self.current)
            .map(|field| value_prompt(&field.blank))
            .unwrap_or_default()
    }

    /// The shell the values are written for.
    pub fn shell(&self) -> ShellKind {
        self.shell
    }

    /// Whether the action asks for anything.
    pub fn has_blanks(&self) -> bool {
        !self.fields.is_empty()
    }

    /// Whether there is another blank to go to.
    pub fn has_others(&self) -> bool {
        self.fields.len() > 1
    }

    /// The value the blank in the field already has.
    pub fn text(&self) -> String {
        self.fields
            .get(self.current)
            .and_then(|field| field.value.clone())
            .unwrap_or_default()
    }

    /// The values chosen so far.
    pub fn bindings(&self) -> PlaceholderBindings {
        let mut bindings = PlaceholderBindings::default();
        for field in &self.fields {
            if let Some(value) = &field.value {
                bind(&mut bindings, &field.blank, value);
            }
        }
        bindings
    }

    /// [`Self::bindings`] with what the page shows for the blank in the field.
    pub fn bindings_with(
        &self,
        typed: &str,
        highlighted: Option<&str>,
    ) -> PlaceholderBindings {
        let mut bindings = self.bindings();
        if let Some(field) = self.fields.get(self.current) {
            let value = self.chosen(typed, highlighted);
            bindings.insert(field.blank.name.clone(), value);
        }
        bindings
    }

    /// The value Enter would use: the highlighted suggestion, or what was typed.
    pub fn chosen(&self, typed: &str, highlighted: Option<&str>) -> String {
        highlighted
            .and_then(|id| id.strip_prefix(SUGGESTION_PREFIX))
            .and_then(|index| index.parse::<usize>().ok())
            .and_then(|index| self.suggestions().into_iter().nth(index))
            .map_or_else(|| typed.to_owned(), |(value, _)| value)
    }

    /// Values that can be picked for the blank in the field, and where each is from.
    fn suggestions(&self) -> Vec<(String, &'static str)> {
        self.fields
            .get(self.current)
            .and_then(|field| field.blank.default.clone())
            .filter(|value| !value.is_empty())
            .map(|value| (value, "Default"))
            .into_iter()
            .collect()
    }

    /// The choice highlighted for `typed`: what Enter does without moving.
    pub fn first_choice(&self, typed: &str) -> Option<String> {
        self.choices(typed, "")
            .first()
            .map(|control| control.id.clone())
    }

    /// The rows under the field. `command` is the command as it stands, `done` says
    /// what happens once the last value is given, and `note` what was wrong with
    /// the value that is still in the field.
    pub fn controls(
        &self,
        typed: &str,
        command: &str,
        done: &str,
        note: Option<&str>,
    ) -> Vec<QuickActionControl> {
        let mut lines = command_display_rows(command);
        if lines.len() > COMMAND_ROWS {
            lines.truncate(COMMAND_ROWS);
            if let Some(last) = lines.last_mut() {
                last.pop();
                last.push('…');
            }
        }
        let mut rows: Vec<_> = lines.into_iter().map(QuickActionControl::code).collect();
        rows.extend(note.map(|note| QuickActionControl::new("", note, "")));
        rows.extend(self.choices(typed, done));
        if self.fields.len() > 1 {
            rows.push(QuickActionControl::heading("Other values"));
            rows.extend(
                self.fields
                    .iter()
                    .enumerate()
                    .filter(|(index, _)| *index != self.current)
                    .map(|(index, field)| {
                        QuickActionControl::new(
                            format!("{BLANK_PREFIX}{index}"),
                            field.blank.name.clone(),
                            field.standing(),
                        )
                    }),
            );
        }
        rows
    }

    /// The choices for the blank in the field, the one Enter takes first.
    fn choices(&self, typed: &str, done: &str) -> Vec<QuickActionControl> {
        let leads_to = self
            .open_after(Some(self.current))
            .and_then(|index| self.fields.get(index))
            .map_or_else(
                || done.to_owned(),
                |field| format!("Next: {}", field.blank.name),
            );
        let accept =
            QuickActionControl::new(ACCEPT_TEXT_CONTROL_ID, leads_to, "Enter").primary();
        let wanted = typed.trim().to_lowercase();
        let suggestions: Vec<_> = self
            .suggestions()
            .into_iter()
            .enumerate()
            .filter(|(_, (value, _))| {
                value != typed && value.to_lowercase().contains(&wanted)
            })
            .map(|(index, (value, source))| {
                QuickActionControl::new(
                    format!("{SUGGESTION_PREFIX}{index}"),
                    value,
                    source,
                )
            })
            .collect();
        if typed.is_empty() && !suggestions.is_empty() {
            // Nothing was typed, so there is nothing else to accept.
            return suggestions;
        }
        std::iter::once(accept).chain(suggestions).collect()
    }

    /// Keeps `value` for the blank in the field and goes where `step` says. A
    /// value that cannot be used stays in the field. Only Enter insists on one.
    pub fn give(&mut self, value: String, step: ValueStep) -> ValueOutcome {
        let shell = self.shell;
        let Some(field) = self.fields.get_mut(self.current) else {
            return ValueOutcome::Ready;
        };
        let missing =
            value.is_empty() && field.blank.required && field.blank.default.is_none();
        if let Some(problem) = problem_with(&value, shell) {
            return ValueOutcome::Refused(problem);
        }
        match step {
            ValueStep::On if missing => {
                return ValueOutcome::Refused(NEEDED_NOTE.to_owned())
            }
            ValueStep::On => field.value = Some(value),
            // Passing by an empty blank leaves it to be asked for later.
            _ => field.value = (!value.is_empty()).then_some(value),
        }
        let count = self.fields.len();
        match step {
            ValueStep::On => match self.open_after(Some(self.current)) {
                Some(index) => self.current = index,
                None => return ValueOutcome::Ready,
            },
            ValueStep::Next => self.current = (self.current + 1) % count,
            ValueStep::Previous => self.current = (self.current + count - 1) % count,
            ValueStep::Blank(index) => self.current = index.min(count - 1),
        }
        ValueOutcome::Asks
    }

    /// The next blank without a value after `from`, going round to the start, or
    /// the first one. `from` itself is not one of them.
    fn open_after(&self, from: Option<usize>) -> Option<usize> {
        let start = from.map_or(0, |from| from + 1);
        (start..self.fields.len())
            .chain(0..from.unwrap_or(0))
            .find(|index| {
                self.fields
                    .get(*index)
                    .is_some_and(|field| field.value.is_none())
            })
    }
}

impl Field {
    /// What the list of other blanks says about this one.
    fn standing(&self) -> String {
        match (&self.value, &self.blank.default) {
            (Some(value), _) if !value.is_empty() => value.clone(),
            (_, Some(default)) if !default.is_empty() => default.clone(),
            (Some(_), _) => "Left empty".into(),
            (None, _) if !self.blank.required => "Optional".into(),
            (None, _) => "Needed".into(),
        }
    }
}

/// An empty value stands for the default, so it is bound only when a blank without
/// one may be left empty.
fn bind(bindings: &mut PlaceholderBindings, blank: &Placeholder, value: &str) {
    if !value.is_empty() || (!blank.required && blank.default.is_none()) {
        bindings.insert(blank.name.clone(), value);
    }
}

/// Why `value` cannot be used in `shell`, if it cannot.
fn problem_with(value: &str, shell: ShellKind) -> Option<String> {
    if value.len() > MAX_STRING_BYTES || value.chars().any(char::is_control) {
        Some("Too long, or has hidden characters".to_owned())
    } else if !value.is_empty() && check_value_for_shell(shell, value).is_err() {
        Some(format!("Not usable in {}", shell_name(shell)))
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use automexia_command_productivity::actions::PlaceholderSensitivity;

    fn blank(name: &str) -> Placeholder {
        Placeholder {
            name: name.into(),
            prompt: format!("Which {name}?"),
            sensitivity: PlaceholderSensitivity::Public,
            required: true,
            default: None,
        }
    }

    fn form(blanks: &[Placeholder]) -> ValueForm {
        ValueForm::new(blanks, &PlaceholderBindings::default(), ShellKind::Bash)
    }

    fn rows(form: &ValueForm, typed: &str) -> Vec<(String, String)> {
        form.controls(typed, "tool", "Insert command", None)
            .into_iter()
            .map(|row| (row.label, row.detail))
            .collect()
    }

    fn pair(label: &str, detail: &str) -> (String, String) {
        (label.into(), detail.into())
    }

    #[test]
    fn enter_goes_through_every_blank_and_then_to_the_command() {
        let mut form = form(&[blank("pod"), blank("lines")]);
        assert_eq!(form.prompt(), "Which pod? (required)");
        assert_eq!(
            rows(&form, ""),
            [
                pair("tool", ""),
                pair("Next: lines", "Enter"),
                pair("Other values", ""),
                pair("lines", "Needed"),
            ]
        );
        assert_eq!(
            form.give(String::new(), ValueStep::On),
            ValueOutcome::Refused("A value is needed".into())
        );
        assert_eq!(form.give("web-1".into(), ValueStep::On), ValueOutcome::Asks);
        assert_eq!(form.prompt(), "Which lines? (required)");
        assert_eq!(rows(&form, "20")[1], pair("Insert command", "Enter"));
        assert_eq!(rows(&form, "20")[3], pair("pod", "web-1"));
        assert!(!form.is_complete());
        assert_eq!(form.give("20".into(), ValueStep::On), ValueOutcome::Ready);
        assert!(form.is_complete());
        let bindings = form.bindings();
        assert_eq!(bindings.get("pod"), Some("web-1"));
        assert_eq!(bindings.get("lines"), Some("20"));
    }

    #[test]
    fn a_blank_can_be_passed_by_and_is_asked_for_again() {
        let mut form = form(&[blank("a"), blank("b"), blank("c")]);
        assert_eq!(
            form.give(String::new(), ValueStep::Next),
            ValueOutcome::Asks
        );
        assert_eq!(form.give("2".into(), ValueStep::Next), ValueOutcome::Asks);
        assert_eq!(form.give("3".into(), ValueStep::On), ValueOutcome::Asks);
        assert_eq!(form.prompt(), "Which a? (required)");
        // Going back shows what was given, and it can be changed or taken away.
        form.give(String::new(), ValueStep::Previous);
        assert_eq!(form.text(), "3");
        form.give(String::new(), ValueStep::Blank(1));
        assert_eq!(form.text(), "2");
        form.give("two".into(), ValueStep::Blank(99));
        assert_eq!(form.text(), "");
        assert_eq!(form.bindings().get("b"), Some("two"));
        assert_eq!(form.bindings().get("c"), None);
    }

    #[test]
    fn a_default_is_offered_first_and_is_what_enter_uses() {
        let mut with_default = blank("branch");
        with_default.default = Some("main".into());
        let mut form = form(&[with_default]);
        let first = form.first_choice("").unwrap();
        assert_eq!(rows(&form, ""), [pair("tool", ""), pair("main", "Default")]);
        assert_eq!(form.chosen("", Some(&first)), "main");
        assert_eq!(
            form.bindings_with("", Some(&first)).get("branch"),
            Some("main")
        );
        // Something typed comes first, and the default stays one key away while it
        // still fits what was typed.
        assert_eq!(
            rows(&form, "ma"),
            [
                pair("tool", ""),
                pair("Insert command", "Enter"),
                pair("main", "Default")
            ]
        );
        assert_eq!(form.first_choice("ma").unwrap(), ACCEPT_TEXT_CONTROL_ID);
        assert_eq!(form.chosen("ma", Some(ACCEPT_TEXT_CONTROL_ID)), "ma");
        assert_eq!(rows(&form, "main").len(), 2);
        assert_eq!(rows(&form, "x").len(), 2);
        assert_eq!(form.give("main".into(), ValueStep::On), ValueOutcome::Ready);
    }

    #[test]
    fn values_filled_in_from_a_table_are_not_asked_for() {
        let mut filled = PlaceholderBindings::default();
        filled.insert("pod", "web-1");
        let blanks = [blank("pod"), blank("container")];
        let form = ValueForm::new(&blanks, &filled, ShellKind::Zsh);
        assert_eq!(form.prompt(), "Which container? (required)");
        filled.insert("container", "app");
        assert!(ValueForm::new(&blanks, &filled, ShellKind::Zsh).is_complete());
        assert!(ValueForm::new(&[], &filled, ShellKind::Zsh).is_complete());
    }

    #[test]
    fn a_blank_that_may_be_left_out_says_so() {
        let mut optional = blank("flag");
        optional.required = false;
        let mut form = form(&[blank("pod"), optional]);
        assert_eq!(rows(&form, "")[3], pair("flag", "Optional"));
        form.give("web".into(), ValueStep::On);
        assert_eq!(form.give(String::new(), ValueStep::On), ValueOutcome::Ready);
        assert_eq!(form.bindings().get("flag"), Some(""));
    }

    #[test]
    fn a_value_the_shell_cannot_take_stays_in_the_field_with_the_reason() {
        let mut form = ValueForm::new(
            &[blank("text"), blank("other")],
            &PlaceholderBindings::default(),
            ShellKind::Cmd,
        );
        for step in [ValueStep::On, ValueStep::Next, ValueStep::Blank(1)] {
            assert_eq!(
                form.give("a\u{7}".into(), step),
                ValueOutcome::Refused("Too long, or has hidden characters".into())
            );
            assert_eq!(
                form.give("x".repeat(MAX_STRING_BYTES + 1), step),
                ValueOutcome::Refused("Too long, or has hidden characters".into())
            );
            assert_eq!(
                form.give("%PATH%".into(), step),
                ValueOutcome::Refused("Not usable in CMD".into())
            );
        }
        assert_eq!(form.prompt(), "Which text? (required)");
        let rows = form.controls("%PATH%", "tool", "Insert command", Some("Not usable"));
        assert_eq!(rows[1].label, "Not usable");
        assert!(!rows[1].is_interactive());
    }

    #[test]
    fn a_long_command_keeps_the_choices_in_view() {
        let form = form(&[blank("pod")]);
        let rows = form.controls("", &"x".repeat(4000), "Insert command", None);
        assert_eq!(rows.len(), COMMAND_ROWS + 1);
        assert!(rows[COMMAND_ROWS - 1].label.ends_with('…'));
        assert_eq!(rows[COMMAND_ROWS].id, ACCEPT_TEXT_CONTROL_ID);
    }

    #[test]
    fn an_unknown_choice_means_what_was_typed() {
        let form = form(&[blank("pod")]);
        for id in [
            "value-use-0",
            "value-use-x",
            "value-blank-0",
            "",
            "accept-text",
        ] {
            assert_eq!(form.chosen("typed", Some(id)), "typed");
        }
        assert_eq!(form.chosen("typed", None), "typed");
    }
}
