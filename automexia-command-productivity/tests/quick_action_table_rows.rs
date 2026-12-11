//! Table row actions: the optional `table_row` binding on a Quick Action.
//!
//! The binding scopes an action to tables with certain columns and names the
//! column that fills each placeholder. Cells are untrusted text, so the tests
//! cover what a hostile or odd cell can do after it reaches `expand_for_shell`.

use automexia_command_productivity::actions::{
    expand_for_shell, is_unset_cell, normalize_column_name, parse_quick_actions,
    validate_quick_actions, ActionIndex, ActionLayer, ActionProvenance, ActionScope,
    ActionTemplate, AliasProjection, ArgumentToken, ColumnBinding, ExecutionMode,
    ExpansionError, LayerIdentity, Placeholder, PlaceholderSensitivity, QuickAction,
    QuickActionDocument, RiskClass, RowBindError, SearchContext, ShellKind,
    TableRowBinding, WorkflowCompletion, WorkflowStep, MAX_SEARCH_RESULTS,
    MAX_TABLE_COLUMN_NAME_BYTES, MAX_TABLE_REQUIRED_COLUMNS, WORKFLOW_VERSION,
};
use proptest::prelude::*;

fn placeholder(name: &str, required: bool, default: Option<&str>) -> Placeholder {
    Placeholder {
        name: name.to_owned(),
        prompt: format!("Value for {name}"),
        sensitivity: PlaceholderSensitivity::Public,
        required,
        default: default.map(str::to_owned),
    }
}

fn column(placeholder: &str, column: &str) -> ColumnBinding {
    ColumnBinding {
        placeholder: placeholder.to_owned(),
        column: column.to_owned(),
    }
}

/// `kubectl logs <pod> -n <namespace>`, filled from the NAME and NAMESPACE
/// columns of a table that also has READY.
fn row_action() -> QuickAction {
    QuickAction {
        id: "pods.logs".to_owned(),
        display_name: "Logs for pod".to_owned(),
        description: String::new(),
        tags: Vec::new(),
        scope: ActionScope::GlobalUser,
        shells: vec![
            ShellKind::Bash,
            ShellKind::Zsh,
            ShellKind::Fish,
            ShellKind::Powershell,
            ShellKind::Cmd,
        ],
        template: ActionTemplate::TypedArgv {
            executable_id: "kubectl".to_owned(),
            arguments: vec![
                ArgumentToken::Literal {
                    value: "logs".to_owned(),
                },
                ArgumentToken::Placeholder {
                    name: "pod".to_owned(),
                },
                ArgumentToken::Literal {
                    value: "-n".to_owned(),
                },
                ArgumentToken::Placeholder {
                    name: "namespace".to_owned(),
                },
            ],
        },
        placeholders: vec![
            placeholder("pod", true, None),
            placeholder("namespace", false, Some("default")),
        ],
        working_directory_policy: Default::default(),
        risk: RiskClass::ReadOnly,
        execution: ExecutionMode::Insert,
        provenance: ActionProvenance::User,
        enabled: true,
        alias_projection: None,
        table_row: Some(TableRowBinding {
            requires: vec!["Ready".to_owned()],
            bindings: vec![column("pod", "NAME"), column("namespace", "NAMESPACE")],
        }),
    }
}

fn document(actions: Vec<QuickAction>) -> QuickActionDocument {
    QuickActionDocument {
        schema_version: 1,
        revision: 0,
        actions,
    }
}

fn assert_invalid(action: QuickAction, expected: &str) {
    let error = validate_quick_actions(document(vec![action]))
        .expect_err("a table row action that breaks the contract must be refused");
    assert_eq!(error.code(), expected, "{error}");
}

fn binding_of(action: &QuickAction) -> &TableRowBinding {
    action.table_row.as_ref().expect("fixture has a binding")
}

const HEADER: [&str; 4] = ["NAMESPACE", "NAME", "READY", "STATUS"];

// --- Schema and compatibility ----------------------------------------------

#[test]
fn a_table_row_action_round_trips_through_toml() {
    let validated = validate_quick_actions(document(vec![row_action()])).unwrap();
    let encoded = validated.to_toml().unwrap();
    assert!(encoded.contains("[actions.table_row]"), "{encoded}");
    let reparsed = parse_quick_actions(&encoded).unwrap();
    assert_eq!(reparsed, validated);
    assert_eq!(reparsed.document().actions[0], row_action());
}

#[test]
fn the_documented_authoring_format_parses_matches_and_expands() {
    let source = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../tests/fixtures/command-productivity/cp2-quick-actions/table-row-pod-logs.toml"),
    )
    .expect("fixture must be readable");
    let parsed =
        parse_quick_actions(&source).expect("documented example must stay valid");
    let action = &parsed.document().actions[0];
    let binding = binding_of(action);
    assert!(binding.matches_header(&HEADER));
    let bindings = binding
        .bind_row(&HEADER, &["prod", "web-7d9f", "1/1", "Running"])
        .unwrap();
    assert_eq!(
        expand_for_shell(action, ShellKind::Zsh, &bindings)
            .unwrap()
            .command,
        "kubectl 'logs' 'web-7d9f' '-n' 'prod'"
    );
    assert_eq!(
        parse_quick_actions(&parsed.to_toml().unwrap()).unwrap(),
        parsed
    );
}

#[test]
fn actions_without_a_binding_never_write_one() {
    let mut action = row_action();
    action.table_row = None;
    let encoded = validate_quick_actions(document(vec![action]))
        .unwrap()
        .to_toml()
        .unwrap();
    assert!(!encoded.contains("table_row"), "{encoded}");
}

#[test]
fn documents_written_before_the_field_existed_still_load_unchanged() {
    let source = r#"
schema_version = 1
revision = 3

[[actions]]
id = "legacy.list"
display_name = "List"
scope = "global-user"
shells = ["bash"]
risk = "read-only"

[actions.template]
kind = "typed-argv"
executable_id = "ls"
arguments = []
"#;
    let parsed = parse_quick_actions(source).unwrap();
    assert_eq!(parsed.document().actions[0].table_row, None);
    let reencoded = parsed.to_toml().unwrap();
    assert!(!reencoded.contains("table_row"));
    assert_eq!(parse_quick_actions(&reencoded).unwrap(), parsed);
}

#[test]
fn an_unknown_key_inside_the_binding_is_refused_not_ignored() {
    let encoded = validate_quick_actions(document(vec![row_action()]))
        .unwrap()
        .to_toml()
        .unwrap()
        .replace(
            "[actions.table_row]",
            "[actions.table_row]\nrun_immediately = true",
        );
    let error = parse_quick_actions(&encoded).expect_err("unknown keys must fail closed");
    assert_eq!(error.code(), "decode-error");
}

// --- Validation -------------------------------------------------------------

#[test]
fn imported_actions_may_carry_a_binding_but_other_provenance_may_not() {
    let mut imported = row_action();
    imported.provenance = ActionProvenance::Imported {
        source_digest: "sha256:0123".to_owned(),
    };
    validate_quick_actions(document(vec![imported])).expect("imports are user reviewed");

    let mut workspace = row_action();
    workspace.scope = ActionScope::TrustedWorkspace;
    workspace.provenance = ActionProvenance::WorkspaceTask {
        runner: automexia_command_productivity::actions::TaskRunner::Just,
        task_name: "logs".to_owned(),
        workspace_identity: "workspace-1".to_owned(),
    };
    assert_invalid(workspace, "table-row-denied");
}

#[test]
fn copy_is_allowed_and_nothing_that_runs_is() {
    let mut copy = row_action();
    copy.execution = ExecutionMode::Copy;
    validate_quick_actions(document(vec![copy])).expect("copy never reaches a shell");

    let mut launch = row_action();
    launch.execution = ExecutionMode::ExactLaunch;
    assert_invalid(launch, "table-row-denied");

    let mut raw = row_action();
    raw.template = ActionTemplate::RawInsertOnly {
        shell: ShellKind::Bash,
        text: "kubectl logs pod".to_owned(),
    };
    raw.shells = vec![ShellKind::Bash];
    raw.placeholders.clear();
    assert_invalid(raw, "table-row-denied");

    let mut workflow = row_action();
    workflow.template = ActionTemplate::Workflow {
        version: WORKFLOW_VERSION,
        steps: vec![WorkflowStep {
            command: "true".to_owned(),
            shell: ShellKind::Bash,
            completion: WorkflowCompletion::Success,
            timeout_seconds: 30,
        }],
    };
    workflow.shells = vec![ShellKind::Bash];
    workflow.execution = ExecutionMode::RunWorkflow;
    workflow.placeholders.clear();
    assert_invalid(workflow, "table-row-denied");
}

#[test]
fn a_binding_cannot_combine_with_an_alias() {
    let mut action = row_action();
    action.alias_projection = Some(AliasProjection {
        requested_name: "pod-logs".to_owned(),
        shells: vec![ShellKind::Bash],
        mode: Default::default(),
        argument_policy: Default::default(),
        completion: Default::default(),
        override_policy: Default::default(),
        mutating_acknowledged: false,
        enabled: true,
    });
    assert_invalid(action, "table-row-denied");
}

#[test]
fn a_secret_reference_cannot_be_filled_from_a_table() {
    let mut action = row_action();
    action.placeholders[0].sensitivity = PlaceholderSensitivity::SecretReference;
    assert_invalid(action, "table-row-denied");
}

#[test]
fn bindings_must_name_declared_placeholders_once_each() {
    let mut undeclared = row_action();
    undeclared.table_row.as_mut().unwrap().bindings[0].placeholder = "ghost".to_owned();
    assert_invalid(undeclared, "missing-placeholder");

    let mut twice = row_action();
    twice
        .table_row
        .as_mut()
        .unwrap()
        .bindings
        .push(column("pod", "STATUS"));
    assert_invalid(twice, "duplicate-placeholder");

    let mut none = row_action();
    none.table_row.as_mut().unwrap().bindings.clear();
    assert_invalid(none, "empty-text");
}

#[test]
fn one_column_may_fill_more_than_one_placeholder() {
    let mut action = row_action();
    action.placeholders.push(placeholder("label", false, None));
    action
        .table_row
        .as_mut()
        .unwrap()
        .bindings
        .push(column("label", "name"));
    validate_quick_actions(document(vec![action])).expect("sharing a column is harmless");
}

#[test]
fn column_names_are_bounded_and_free_of_control_and_direction_characters() {
    let too_long = "N".repeat(MAX_TABLE_COLUMN_NAME_BYTES + 1);
    for (name, expected) in [
        ("", "empty-text"),
        ("  \t ", "empty-text"),
        ("NA\nME", "unsafe-text"),
        ("NA\u{202e}ME", "unsafe-text"),
        (too_long.as_str(), "string-too-long"),
    ] {
        let mut bound = row_action();
        bound.table_row.as_mut().unwrap().bindings[0].column = name.to_owned();
        assert_invalid(bound, expected);

        let mut required = row_action();
        required.table_row.as_mut().unwrap().requires = vec![name.to_owned()];
        assert_invalid(required, expected);
    }
    let mut longest = row_action();
    longest.table_row.as_mut().unwrap().requires =
        vec!["N".repeat(MAX_TABLE_COLUMN_NAME_BYTES)];
    validate_quick_actions(document(vec![longest])).expect("the bound itself is allowed");
}

#[test]
fn required_columns_are_counted_and_unique() {
    let mut crowded = row_action();
    crowded.table_row.as_mut().unwrap().requires = (0..=MAX_TABLE_REQUIRED_COLUMNS)
        .map(|index| format!("COLUMN {index}"))
        .collect();
    assert_invalid(crowded, "too-many-table-columns");

    let mut full = row_action();
    full.table_row.as_mut().unwrap().requires = (0..MAX_TABLE_REQUIRED_COLUMNS)
        .map(|index| format!("COLUMN {index}"))
        .collect();
    validate_quick_actions(document(vec![full])).expect("the limit itself is allowed");

    let mut repeated = row_action();
    repeated.table_row.as_mut().unwrap().requires =
        vec!["Last Seen".to_owned(), "  LAST   seen ".to_owned()];
    assert_invalid(repeated, "duplicate-table-column");
}

// --- Matching and binding ---------------------------------------------------

#[test]
fn column_names_compare_without_case_or_spacing() {
    assert_eq!(
        normalize_column_name("  Nominated \t NODE "),
        "nominated node"
    );
    assert_eq!(normalize_column_name("ÉTAT"), normalize_column_name("état"));
    assert_eq!(normalize_column_name(" \t "), "");
}

#[test]
fn an_action_matches_only_headers_that_have_every_column_exactly_once() {
    let action = row_action();
    let binding = binding_of(&action);
    assert!(binding.matches_header(&HEADER));
    assert!(binding.matches_header(&["name", "  ready ", "namespace"]));
    // A column the action binds is missing.
    assert!(!binding.matches_header(&["NAME", "READY"]));
    // A required column is missing: this is a node table, not a pod table.
    assert!(!binding.matches_header(&["NAME", "NAMESPACE", "STATUS", "ROLES"]));
    // Two NAME columns: the action cannot tell which one the author meant.
    assert!(!binding.matches_header(&["NAME", "NAMESPACE", "READY", "name"]));
    assert!(!binding.matches_header::<&str>(&[]));
}

#[test]
fn requires_tells_tables_apart_that_share_the_bound_columns() {
    let pods = ["NAME", "NAMESPACE", "READY", "STATUS"];
    let services = ["NAME", "NAMESPACE", "TYPE", "CLUSTER-IP"];
    let binding = TableRowBinding {
        requires: vec!["ready".to_owned()],
        bindings: vec![column("pod", "NAME")],
    };
    assert!(binding.matches_header(&pods));
    assert!(!binding.matches_header(&services));
}

#[test]
fn bind_row_reads_trimmed_cells_by_header_name() {
    let action = row_action();
    let bindings = binding_of(&action)
        .bind_row(&HEADER, &["prod", "  web-7d9f  ", "1/1", "Running"])
        .unwrap();
    assert_eq!(bindings.get("pod"), Some("web-7d9f"));
    assert_eq!(bindings.get("namespace"), Some("prod"));
}

#[test]
fn unset_cells_and_short_rows_bind_nothing() {
    for marker in [
        "",
        "  ",
        "-",
        "--",
        "<none>",
        "<None>",
        "<unknown>",
        "<nil>",
        "n/a",
        "N/A",
    ] {
        assert!(is_unset_cell(marker), "{marker:?}");
    }
    for value in ["0", "none", "-1", "a-b", "<none> extra", "n/a-ish"] {
        assert!(!is_unset_cell(value), "{value:?}");
    }

    let action = row_action();
    let binding = binding_of(&action);
    let unset = binding
        .bind_row(&HEADER, &["<none>", "web", "1/1", "Running"])
        .unwrap();
    assert_eq!(unset.get("namespace"), None);
    assert_eq!(unset.get("pod"), Some("web"));

    // A row the table printed short has no NAMESPACE cell at all.
    let short = binding.bind_row(&HEADER, &["prod"]).unwrap();
    assert_eq!(short.get("namespace"), Some("prod"));
    assert_eq!(short.get("pod"), None);
}

#[test]
fn bind_row_names_the_column_that_broke_the_match() {
    let action = row_action();
    let binding = binding_of(&action);
    assert_eq!(
        binding.bind_row(&["NAME", "NAMESPACE"], &["a", "b"]),
        Err(RowBindError::MissingColumn("Ready".to_owned()))
    );
    assert_eq!(
        binding.bind_row(
            &["NAME", "name", "NAMESPACE", "READY"],
            &["a", "b", "c", "d"]
        ),
        Err(RowBindError::AmbiguousColumn("NAME".to_owned()))
    );
    assert_eq!(
        RowBindError::MissingColumn("NAME".to_owned()).to_string(),
        "the table has no \"NAME\" column"
    );
}

#[test]
fn owned_and_borrowed_headers_work_alike() {
    let action = row_action();
    let binding = binding_of(&action);
    let header: Vec<String> = HEADER.iter().map(|cell| (*cell).to_owned()).collect();
    let row: Vec<String> = ["prod", "web", "1/1", "Running"]
        .iter()
        .map(|cell| (*cell).to_owned())
        .collect();
    assert!(binding.matches_header(&header));
    assert_eq!(
        binding.bind_row(&header, &row).unwrap().get("pod"),
        Some("web")
    );
}

// --- Expansion: the cell stays one quoted argument --------------------------

fn expand(shell: ShellKind, row: &[&str]) -> Result<String, ExpansionError> {
    let action = row_action();
    let bindings = binding_of(&action).bind_row(&HEADER, row).unwrap();
    expand_for_shell(&action, shell, &bindings).map(|expanded| expanded.command)
}

#[test]
fn a_row_fills_the_command_with_each_cell_quoted_for_the_shell() {
    let row = ["prod", "web-7d9f", "1/1", "Running"];
    assert_eq!(
        expand(ShellKind::Bash, &row).unwrap(),
        "kubectl 'logs' 'web-7d9f' '-n' 'prod'"
    );
    assert_eq!(
        expand(ShellKind::Zsh, &row).unwrap(),
        "kubectl 'logs' 'web-7d9f' '-n' 'prod'"
    );
    assert_eq!(
        expand(ShellKind::Fish, &row).unwrap(),
        "kubectl 'logs' 'web-7d9f' '-n' 'prod'"
    );
    assert_eq!(
        expand(ShellKind::Powershell, &row).unwrap(),
        "kubectl 'logs' 'web-7d9f' '-n' 'prod'"
    );
    assert_eq!(
        expand(ShellKind::Cmd, &row).unwrap(),
        "kubectl \"logs\" \"web-7d9f\" \"-n\" \"prod\""
    );
}

#[test]
fn an_unset_cell_falls_back_to_the_default_or_the_required_error() {
    assert_eq!(
        expand(ShellKind::Bash, &["<none>", "web", "1/1", "Running"]).unwrap(),
        "kubectl 'logs' 'web' '-n' 'default'"
    );
    assert_eq!(
        expand(ShellKind::Bash, &["prod", "-", "1/1", "Running"]),
        Err(ExpansionError::MissingPlaceholder("pod".to_owned()))
    );
}

#[test]
fn shell_syntax_in_a_cell_stays_inside_one_argument() {
    let hostile = "x'; rm -rf ~ #$(id) `id` \"q\" \\ | & > <";
    assert_eq!(
        expand(ShellKind::Bash, &["prod", hostile, "1/1", "Running"]).unwrap(),
        "kubectl 'logs' 'x'\\''; rm -rf ~ #$(id) `id` \"q\" \\ | & > <' '-n' 'prod'"
    );
    assert_eq!(
        expand(ShellKind::Powershell, &["prod", hostile, "1/1", "Running"]).unwrap(),
        "kubectl 'logs' 'x''; rm -rf ~ #$(id) `id` \"q\" \\ | & > <' '-n' 'prod'"
    );
}

#[test]
fn cells_a_shell_cannot_carry_safely_are_refused_not_altered() {
    for cell in ["a\u{202e}b", "a\u{7}b", "a\u{9b}b", "a\u{2066}b"] {
        assert_eq!(
            expand(ShellKind::Bash, &["prod", cell, "1/1", "Running"]),
            Err(ExpansionError::UnsafeValue),
            "{cell:?}"
        );
    }
    assert_eq!(
        expand(ShellKind::Cmd, &["prod", "100%", "1/1", "Running"]),
        Err(ExpansionError::UnsafeValue)
    );
    assert_eq!(
        expand(
            ShellKind::Powershell,
            &["prod", "it\u{2019}s", "1/1", "Running"]
        ),
        Err(ExpansionError::UnsafeValue)
    );
    let huge = "n".repeat(4_097);
    assert_eq!(
        expand(ShellKind::Bash, &["prod", &huge, "1/1", "Running"]),
        Err(ExpansionError::UnsafeValue)
    );
}

#[test]
fn a_disabled_or_wrong_shell_action_does_not_expand_from_a_row() {
    let mut action = row_action();
    action.shells = vec![ShellKind::Zsh];
    let bindings = binding_of(&action)
        .bind_row(&HEADER, &["prod", "web", "1/1", "Running"])
        .unwrap();
    assert_eq!(
        expand_for_shell(&action, ShellKind::Bash, &bindings),
        Err(ExpansionError::UnsupportedShell)
    );
    action.shells = vec![ShellKind::Bash];
    action.enabled = false;
    assert_eq!(
        expand_for_shell(&action, ShellKind::Bash, &bindings),
        Err(ExpansionError::Disabled)
    );
}

/// Splits what `expand_for_shell` produced for Bash or Zsh the way the shell
/// would: single-quoted runs, `'\''` for a quote, spaces between words.
fn split_posix(command: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut current = String::new();
    let mut chars = command.chars().peekable();
    let mut quoted = false;
    while let Some(character) = chars.next() {
        match (quoted, character) {
            (false, ' ') => words.push(std::mem::take(&mut current)),
            (false, '\'') => quoted = true,
            (false, '\\') => current.push(chars.next().expect("escaped character")),
            (true, '\'') => quoted = false,
            (_, other) => current.push(other),
        }
    }
    words.push(current);
    words
}

fn split_powershell(command: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut current = String::new();
    let mut chars = command.chars().peekable();
    let mut quoted = false;
    while let Some(character) = chars.next() {
        match (quoted, character) {
            (false, ' ') => words.push(std::mem::take(&mut current)),
            (false, '\'') => quoted = true,
            (true, '\'') if chars.peek() == Some(&'\'') => {
                chars.next();
                current.push('\'');
            }
            (true, '\'') => quoted = false,
            (_, other) => current.push(other),
        }
    }
    words.push(current);
    words
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// Whatever a cell holds, a successful expansion is exactly four words
    /// after the program name, and the cell comes back byte for byte as one
    /// of them. A refusal is always a typed error, never a panic.
    #[test]
    fn a_cell_is_always_exactly_one_shell_word(cell in "\\PC{0,64}") {
        let row = ["prod", cell.as_str(), "1/1", "Running"];
        for shell in [ShellKind::Bash, ShellKind::Zsh, ShellKind::Powershell] {
            let Ok(command) = expand(shell, &row) else { continue };
            let words = if shell == ShellKind::Powershell {
                split_powershell(&command)
            } else {
                split_posix(&command)
            };
            prop_assert_eq!(words.len(), 5, "{}", command);
            prop_assert_eq!(&words[0], "kubectl");
            prop_assert_eq!(&words[1], "logs");
            prop_assert_eq!(words[2].as_str(), cell.trim());
            prop_assert_eq!(&words[3], "-n");
            prop_assert_eq!(&words[4], "prod");
        }
    }

    /// Matching never panics and never reads past a short row, for any header
    /// and row shapes, and it agrees with binding.
    #[test]
    fn matching_and_binding_agree_on_any_shape(
        header in proptest::collection::vec(
            prop::sample::select(vec!["NAME", "name", " Namespace ", "READY", "ready", "STATUS"])
                .prop_map(str::to_owned),
            0..8,
        ),
        row in proptest::collection::vec("[ -~]{0,12}", 0..8),
    ) {
        let action = row_action();
        let binding = binding_of(&action);
        let matched = binding.matches_header(&header);
        let bound = binding.bind_row(&header, &row);
        prop_assert_eq!(matched, bound.is_ok());
    }
}

// --- Searching an index for the actions of one table ------------------------

fn search_context() -> SearchContext {
    SearchContext {
        session_id: 1,
        capsule_revision: 1,
        workspace_identity: None,
        workspace_trusted: false,
        shell: ShellKind::Bash,
    }
}

fn global_index(actions: Vec<QuickAction>) -> ActionIndex {
    ActionIndex::build(vec![ActionLayer {
        identity: LayerIdentity::GlobalUser,
        revision: 1,
        actions,
    }])
    .expect("fixture actions are valid")
}

fn named(id: &str, binding: Option<TableRowBinding>) -> QuickAction {
    QuickAction {
        id: id.to_owned(),
        display_name: format!("Action {id}"),
        table_row: binding,
        ..row_action()
    }
}

fn ids(hits: &[automexia_command_productivity::actions::ActionSearchHit]) -> Vec<&str> {
    let mut ids: Vec<&str> = hits.iter().map(|hit| hit.action.id.as_str()).collect();
    ids.sort_unstable();
    ids
}

#[test]
fn a_table_search_keeps_only_actions_that_match_its_header() {
    let services = TableRowBinding {
        requires: vec!["TYPE".to_owned()],
        bindings: vec![column("pod", "NAME")],
    };
    let index = global_index(vec![
        named("pods", row_action().table_row),
        named("services", Some(services)),
        named("plain", None),
    ]);
    let context = search_context();

    let pods = index.search_for_table("", &context, &HEADER).unwrap();
    assert_eq!(ids(&pods), ["pods"]);

    let services = index
        .search_for_table("", &context, &["NAME", "TYPE", "CLUSTER-IP"])
        .unwrap();
    assert_eq!(ids(&services), ["services"]);

    assert!(index
        .search_for_table("", &context, &["ID", "IMAGE"])
        .unwrap()
        .is_empty());

    // The ordinary search is untouched: every action in scope, bound or not.
    let everything = index.search("", &context).unwrap();
    assert_eq!(ids(&everything), ["plain", "pods", "services"]);
}

#[test]
fn a_table_search_still_ranks_by_the_typed_query() {
    let index = global_index(vec![
        named("alpha", row_action().table_row),
        named("beta", row_action().table_row),
    ]);
    let hits = index
        .search_for_table("beta", &search_context(), &HEADER)
        .unwrap();
    assert_eq!(ids(&hits), ["beta"]);
}

#[test]
fn a_crowded_index_cannot_push_a_matching_action_out_of_the_list() {
    // More well ranked actions than a search returns, none of which applies to
    // this table, plus one that does: filtering must come before the bound.
    let mut actions: Vec<QuickAction> = (0..MAX_SEARCH_RESULTS + 40)
        .map(|index| named(&format!("aaa.{index:04}"), None))
        .collect();
    actions.push(named("zzz.pods", row_action().table_row));
    let index = global_index(actions);
    let context = search_context();

    let everything = index.search("", &context).unwrap();
    assert_eq!(everything.len(), MAX_SEARCH_RESULTS);
    assert!(everything.iter().all(|hit| hit.action.id != "zzz.pods"));

    let pods = index.search_for_table("", &context, &HEADER).unwrap();
    assert_eq!(ids(&pods), ["zzz.pods"]);
}

#[test]
fn a_shadowed_action_stays_shadowed_in_a_table_search() {
    // The session copy wins and has no binding; the global copy that has one
    // must not resurface just because the table matches it.
    let index = ActionIndex::build(vec![
        ActionLayer {
            identity: LayerIdentity::GlobalUser,
            revision: 1,
            actions: vec![named("shared", row_action().table_row)],
        },
        ActionLayer {
            identity: LayerIdentity::Session { session_id: 1 },
            revision: 1,
            actions: vec![QuickAction {
                scope: ActionScope::Session,
                ..named("shared", None)
            }],
        },
    ])
    .unwrap();
    assert!(index
        .search_for_table("", &search_context(), &HEADER)
        .unwrap()
        .is_empty());
}

#[test]
fn a_table_search_respects_shell_and_enabled_state_like_any_search() {
    let mut zsh_only = named("zsh-only", row_action().table_row);
    zsh_only.shells = vec![ShellKind::Zsh];
    let mut off = named("off", row_action().table_row);
    off.enabled = false;
    let index = global_index(vec![zsh_only, off]);
    assert!(index
        .search_for_table("", &search_context(), &HEADER)
        .unwrap()
        .is_empty());
}

#[test]
fn a_table_search_refuses_an_unsafe_query_like_any_search() {
    let index = global_index(vec![named("pods", row_action().table_row)]);
    assert!(index
        .search_for_table("pods\u{202e}", &search_context(), &HEADER)
        .is_err());
}
