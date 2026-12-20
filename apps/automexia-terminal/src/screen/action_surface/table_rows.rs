//! The table row a Quick Action list was opened for.
//!
//! The table viewer hands over the header and the cells of the row under its
//! cursor and closes. The list then shows only the actions whose `table_row`
//! binding matches that header, and a chosen action starts its review with the
//! row's cells already filled in. The cells go through the same placeholder
//! expansion, shell quoting and review as a typed value, and nothing here runs
//! or inserts anything.

use std::sync::Arc;

use automexia_command_productivity::actions::{
    PlaceholderBindings, QuickAction, RowBindError,
};
use automexia_ui_model::tables::RowContext;

/// Shown when the table has no action to offer, which is how it starts out for
/// everyone who has not made one. Each line is one palette row, so none is cut,
/// and it names what a person sees in the editor rather than the file's fields.
pub(super) const NO_ACTIONS_NOTICE: &str = "No Quick Action fits this table yet.\nMake a command with blanks, like: kubectl logs {pod}\nThen pick Fill from a table to name the column for {pod}.";

pub(super) struct TableRow {
    /// Shared with the search request, which outlives a single call.
    pub(super) header: Arc<[String]>,
    cells: Vec<String>,
    /// The pane and shell scope the cells were read from. Cells from one pane
    /// are never offered to another.
    pub(super) scope: (usize, u64),
}

impl TableRow {
    pub(super) fn new(context: RowContext, scope: (usize, u64)) -> Self {
        Self {
            header: context.header.into(),
            cells: context.cells,
            scope,
        }
    }

    /// The placeholder values this row supplies for `action`. An action that
    /// names no columns takes none.
    pub(super) fn bindings_for(
        &self,
        action: &QuickAction,
    ) -> Result<PlaceholderBindings, RowBindError> {
        match &action.table_row {
            Some(binding) => binding.bind_row(&self.header, &self.cells),
            None => Ok(PlaceholderBindings::default()),
        }
    }
}

/// The first placeholder at or after `from` that has no value yet, so a value
/// the row already supplied is not asked for again.
pub(super) fn first_unfilled(
    action: &QuickAction,
    bindings: &PlaceholderBindings,
    from: usize,
) -> usize {
    let mut index = from;
    while action
        .placeholders
        .get(index)
        .is_some_and(|placeholder| bindings.get(&placeholder.name).is_some())
    {
        index += 1;
    }
    index
}

#[cfg(test)]
mod tests {
    use super::*;
    use automexia_command_productivity::actions::{
        ActionProvenance, ActionScope, ActionTemplate, ArgumentToken, ColumnBinding,
        ExecutionMode, Placeholder, RiskClass, ShellKind, TableRowBinding,
        WorkingDirectoryPolicy,
    };

    fn placeholder(name: &str) -> Placeholder {
        Placeholder {
            name: name.into(),
            prompt: name.into(),
            sensitivity: Default::default(),
            required: true,
            default: None,
        }
    }

    fn pod_action() -> QuickAction {
        QuickAction {
            id: "pods.logs".into(),
            display_name: "Logs for pod".into(),
            description: String::new(),
            tags: vec![],
            scope: ActionScope::GlobalUser,
            shells: vec![ShellKind::Bash],
            template: ActionTemplate::TypedArgv {
                executable_id: "kubectl".into(),
                arguments: vec![
                    ArgumentToken::Placeholder { name: "pod".into() },
                    ArgumentToken::Placeholder {
                        name: "container".into(),
                    },
                ],
            },
            placeholders: vec![placeholder("pod"), placeholder("container")],
            working_directory_policy: WorkingDirectoryPolicy::Inherit,
            risk: RiskClass::ReadOnly,
            execution: ExecutionMode::Insert,
            provenance: ActionProvenance::User,
            enabled: true,
            alias_projection: None,
            table_row: Some(TableRowBinding {
                requires: vec![],
                bindings: vec![ColumnBinding {
                    placeholder: "pod".into(),
                    column: "NAME".into(),
                }],
            }),
        }
    }

    fn row(cells: &[&str]) -> TableRow {
        TableRow::new(
            RowContext {
                header: vec!["NAME".into(), "READY".into()],
                cells: cells.iter().map(|cell| (*cell).to_owned()).collect(),
            },
            (3, 1),
        )
    }

    #[test]
    fn the_row_supplies_the_bound_columns_and_leaves_the_rest_to_ask_for() {
        let action = pod_action();
        let bindings = row(&["web-1", "1/1"]).bindings_for(&action).unwrap();
        assert_eq!(bindings.get("pod"), Some("web-1"));
        assert_eq!(bindings.get("container"), None);
        assert_eq!(first_unfilled(&action, &bindings, 0), 1);
    }

    #[test]
    fn an_unset_cell_is_asked_for_like_any_other_missing_value() {
        let action = pod_action();
        let bindings = row(&["<none>", "1/1"]).bindings_for(&action).unwrap();
        assert_eq!(bindings.get("pod"), None);
        assert_eq!(first_unfilled(&action, &bindings, 0), 0);
    }

    #[test]
    fn a_value_typed_earlier_is_never_asked_for_again() {
        let action = pod_action();
        let mut bindings = PlaceholderBindings::default();
        bindings.insert("pod", "typed");
        bindings.insert("container", "app");
        assert_eq!(first_unfilled(&action, &bindings, 0), 2);
        assert_eq!(first_unfilled(&action, &bindings, 2), 2);
        // Past the end is simply the end.
        assert_eq!(first_unfilled(&action, &bindings, 9), 9);
    }

    #[test]
    fn an_action_without_columns_takes_nothing_and_a_changed_header_is_refused() {
        let mut plain = pod_action();
        plain.table_row = None;
        let bindings = row(&["web-1", "1/1"]).bindings_for(&plain).unwrap();
        assert_eq!(bindings, PlaceholderBindings::default());

        let moved = TableRow::new(
            RowContext {
                header: vec!["ID".into(), "IMAGE".into()],
                cells: vec!["1".into(), "x".into()],
            },
            (3, 1),
        );
        assert_eq!(
            moved.bindings_for(&pod_action()),
            Err(RowBindError::MissingColumn("NAME".into()))
        );
    }
}
