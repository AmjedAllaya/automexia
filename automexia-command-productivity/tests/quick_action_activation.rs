use automexia_command_productivity::actions::{
    check_value_for_shell, expand_for_shell, merge_action_search_hits, preview_for_shell,
    ActionIndex, ActionLayer, ActionProvenance, ActionScope, ActionSearchHit,
    ActionTemplate, ActionUsage, ArgumentToken, ExecutionMode, ExpansionError,
    LayerIdentity, Placeholder, PlaceholderBindings, PlaceholderSensitivity, QuickAction,
    RiskClass, SearchContext, ShellKind, UsageChange, WorkingDirectoryPolicy,
    MAX_EXPANDED_COMMAND_BYTES, MAX_SEARCH_RESULTS,
};
use std::sync::Arc;

mod search_allocations {
    use std::{
        alloc::{GlobalAlloc, Layout, System},
        cell::Cell,
    };
    pub struct Allocator;
    thread_local! {
        static ENABLED: Cell<bool> = const { Cell::new(false) };
        static LARGEST: Cell<usize> = const { Cell::new(0) };
    }
    fn record(bytes: usize) {
        if ENABLED.try_with(Cell::get).unwrap_or(false) {
            let _ = LARGEST.try_with(|size| size.set(size.get().max(bytes)));
        }
    }
    pub struct Window;
    impl Window {
        pub fn start() -> Self {
            LARGEST.set(0);
            ENABLED.set(true);
            Self
        }
    }
    impl Drop for Window {
        fn drop(&mut self) {
            ENABLED.set(false);
        }
    }
    pub fn largest() -> usize {
        LARGEST.get()
    }
    pub fn enabled() -> bool {
        ENABLED.get()
    }
    // SAFETY: Test-only accounting neither allocates nor changes System's
    // pointer/layout contract. Thread-local windows exclude parallel tests.
    unsafe impl GlobalAlloc for Allocator {
        unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
            record(layout.size());
            unsafe { System.alloc(layout) }
        }
        unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
            record(layout.size());
            unsafe { System.alloc_zeroed(layout) }
        }
        unsafe fn realloc(
            &self,
            pointer: *mut u8,
            layout: Layout,
            size: usize,
        ) -> *mut u8 {
            record(size);
            unsafe { System.realloc(pointer, layout, size) }
        }
        unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
            unsafe { System.dealloc(pointer, layout) }
        }
    }
}

#[global_allocator]
static SEARCH_ALLOCATOR: search_allocations::Allocator = search_allocations::Allocator;

fn action(id: &str, scope: ActionScope, shell: ShellKind) -> QuickAction {
    QuickAction {
        id: id.into(),
        display_name: format!("Action {id}"),
        description: "inspect a target safely".into(),
        tags: vec!["devops".into()],
        scope,
        shells: vec![shell],
        template: ActionTemplate::TypedArgv {
            executable_id: "printf".into(),
            arguments: vec![ArgumentToken::Placeholder {
                name: "target".into(),
            }],
        },
        placeholders: vec![Placeholder {
            name: "target".into(),
            prompt: "Target".into(),
            sensitivity: PlaceholderSensitivity::Public,
            required: true,
            default: None,
        }],
        working_directory_policy: WorkingDirectoryPolicy::Inherit,
        risk: RiskClass::ReadOnly,
        execution: ExecutionMode::Insert,
        provenance: ActionProvenance::User,
        enabled: true,
        alias_projection: None,
        table_row: None,
    }
}

fn context(shell: ShellKind) -> SearchContext {
    SearchContext {
        session_id: 7,
        capsule_revision: 3,
        workspace_identity: Some("workspace-a".into()),
        workspace_trusted: true,
        shell,
    }
}

#[test]
fn layered_search_is_deterministic_and_higher_scope_shadows_lower_scope() {
    let index = ActionIndex::build(vec![
        ActionLayer {
            identity: LayerIdentity::GlobalUser,
            revision: 4,
            actions: vec![action(
                "shared.action",
                ActionScope::GlobalUser,
                ShellKind::Bash,
            )],
        },
        ActionLayer {
            identity: LayerIdentity::Session { session_id: 7 },
            revision: 1,
            actions: vec![action(
                "shared.action",
                ActionScope::Session,
                ShellKind::Bash,
            )],
        },
        ActionLayer {
            identity: LayerIdentity::TrustedWorkspace {
                identity: "workspace-a".into(),
            },
            revision: 2,
            actions: vec![action(
                "workspace.action",
                ActionScope::TrustedWorkspace,
                ShellKind::Bash,
            )],
        },
    ])
    .unwrap();

    let hits = index.search("action", &context(ShellKind::Bash)).unwrap();
    assert_eq!(hits.len(), 2);
    let shared = hits
        .iter()
        .find(|hit| hit.action.id == "shared.action")
        .unwrap();
    assert_eq!(shared.source, "Session");
    assert_eq!(shared.shadowed_count, 1);
    assert_eq!(index.conflicts(&context(ShellKind::Bash)).len(), 1);

    let mut untrusted = context(ShellKind::Bash);
    untrusted.workspace_trusted = false;
    assert!(index.search("workspace", &untrusted).unwrap().is_empty());
}

#[test]
fn global_user_layer_rejects_session_or_workspace_scopes() {
    let error = ActionIndex::build(vec![ActionLayer {
        identity: LayerIdentity::GlobalUser,
        revision: 1,
        actions: vec![action("wrong.scope", ActionScope::Session, ShellKind::Bash)],
    }])
    .unwrap_err();
    assert!(error.to_string().contains("incompatible"));
}

#[test]
fn typed_arguments_use_separate_shell_quoting_and_never_append_enter() {
    let value = "space ' quote/\u{9879}\u{76ee}";
    let mut bindings = PlaceholderBindings::default();
    bindings.insert("target", value);

    let bash = expand_for_shell(
        &action("quote.bash", ActionScope::GlobalUser, ShellKind::Bash),
        ShellKind::Bash,
        &bindings,
    )
    .unwrap();
    assert_eq!(bash.command, "printf 'space '\\'' quote/\u{9879}\u{76ee}'");
    assert!(!bash.command.contains(['\r', '\n']));

    let powershell = expand_for_shell(
        &action("quote.ps", ActionScope::GlobalUser, ShellKind::Powershell),
        ShellKind::Powershell,
        &bindings,
    )
    .unwrap();
    assert_eq!(
        powershell.command,
        "printf 'space '' quote/\u{9879}\u{76ee}'"
    );

    let fish = expand_for_shell(
        &action("quote.fish", ActionScope::GlobalUser, ShellKind::Fish),
        ShellKind::Fish,
        &bindings,
    )
    .unwrap();
    assert_eq!(fish.command, "printf 'space \\' quote/\u{9879}\u{76ee}'");
}

#[test]
fn cmd_accepts_unicode_and_spaces_but_rejects_expansion_metacharacters() {
    let action = action("quote.cmd", ActionScope::GlobalUser, ShellKind::Cmd);
    let mut bindings = PlaceholderBindings::default();
    bindings.insert("target", "folder name \u{9879}\u{76ee}");
    assert_eq!(
        expand_for_shell(&action, ShellKind::Cmd, &bindings)
            .unwrap()
            .command,
        "printf \"folder name \u{9879}\u{76ee}\""
    );
    bindings.insert("target", "%PATH% & whoami");
    assert_eq!(
        expand_for_shell(&action, ShellKind::Cmd, &bindings).unwrap_err(),
        ExpansionError::UnsafeValue
    );
}

#[test]
fn exact_launch_controls_and_secret_references_fail_closed() {
    let mut exact = action("exact.action", ActionScope::GlobalUser, ShellKind::Bash);
    exact.execution = ExecutionMode::ExactLaunch;
    assert_eq!(
        expand_for_shell(&exact, ShellKind::Bash, &PlaceholderBindings::default())
            .unwrap_err(),
        ExpansionError::ExactLaunchDisabled
    );

    let mut secret = action("secret.action", ActionScope::GlobalUser, ShellKind::Bash);
    secret.placeholders[0].sensitivity = PlaceholderSensitivity::SecretReference;
    let error =
        expand_for_shell(&secret, ShellKind::Bash, &PlaceholderBindings::default())
            .unwrap_err();
    assert!(matches!(
        error,
        ExpansionError::SecretReferenceUnavailable(_)
    ));

    let mut bindings = PlaceholderBindings::default();
    bindings.insert("target", "hello\nworld");
    assert_eq!(
        expand_for_shell(
            &action("control.action", ActionScope::GlobalUser, ShellKind::Bash),
            ShellKind::Bash,
            &bindings
        )
        .unwrap_err(),
        ExpansionError::UnsafeValue
    );
}

#[test]
fn search_rejects_controls_and_obeys_shell_and_enabled_filters() {
    let mut disabled =
        action("disabled.action", ActionScope::GlobalUser, ShellKind::Bash);
    disabled.enabled = false;
    let index = ActionIndex::build(vec![ActionLayer {
        identity: LayerIdentity::GlobalUser,
        revision: 1,
        actions: vec![
            disabled,
            action("visible.action", ActionScope::GlobalUser, ShellKind::Bash),
        ],
    }])
    .unwrap();
    assert_eq!(
        index
            .search("visible", &context(ShellKind::Bash))
            .unwrap()
            .len(),
        1
    );
    assert!(index
        .search("visible", &context(ShellKind::Zsh))
        .unwrap()
        .is_empty());
    assert!(index
        .search("bad\u{1b}", &context(ShellKind::Bash))
        .is_err());
}

#[test]
fn shell_user_precedence_is_distinct_from_global_user() {
    let index = ActionIndex::build(vec![
        ActionLayer {
            identity: LayerIdentity::GlobalUser,
            revision: 4,
            actions: vec![action(
                "shared.user-action",
                ActionScope::GlobalUser,
                ShellKind::Bash,
            )],
        },
        ActionLayer {
            identity: LayerIdentity::ShellUser,
            revision: 7,
            actions: vec![action(
                "shared.user-action",
                ActionScope::ShellUser,
                ShellKind::Bash,
            )],
        },
    ])
    .unwrap();

    let hits = index.search("shared", &context(ShellKind::Bash)).unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].source, "Shell user");
    assert_eq!(hits[0].source_revision, 7);
    assert_eq!(hits[0].shadowed_count, 1);

    let zsh_hits = index.search("shared", &context(ShellKind::Zsh)).unwrap();
    assert!(zsh_hits.is_empty(), "shell filters remain authoritative");
}

#[test]
fn activation_index_rejects_unvalidated_action_text() {
    let mut invalid = action("invalid.action", ActionScope::GlobalUser, ShellKind::Bash);
    invalid.display_name = "hidden\u{202e}name".into();
    let error = ActionIndex::build(vec![ActionLayer {
        identity: LayerIdentity::GlobalUser,
        revision: 1,
        actions: vec![invalid],
    }])
    .unwrap_err();
    assert!(matches!(
        error,
        automexia_command_productivity::actions::IndexError::InvalidAction { .. }
    ));
}

#[test]
fn optional_empty_values_are_quoted_and_required_empty_values_fail_closed() {
    let mut optional =
        action("optional.action", ActionScope::GlobalUser, ShellKind::Bash);
    optional.placeholders[0].required = false;
    let expanded =
        expand_for_shell(&optional, ShellKind::Bash, &PlaceholderBindings::default())
            .unwrap();
    assert_eq!(expanded.command, "printf ''");

    let required = action("required.action", ActionScope::GlobalUser, ShellKind::Bash);
    let mut bindings = PlaceholderBindings::default();
    bindings.insert("target", "");
    assert_eq!(
        expand_for_shell(&required, ShellKind::Bash, &bindings).unwrap_err(),
        ExpansionError::MissingPlaceholder("target".into())
    );
}

#[test]
fn a_preview_reads_like_the_command_and_names_what_is_missing() {
    let mut action = action("preview.action", ActionScope::GlobalUser, ShellKind::Bash);
    let mut second = action.placeholders[0].clone();
    second.name = "count".into();
    action.placeholders.push(second);
    action.template = ActionTemplate::TypedArgv {
        executable_id: "tool".into(),
        arguments: vec![
            ArgumentToken::Literal {
                value: "two words".into(),
            },
            ArgumentToken::Placeholder {
                name: "target".into(),
            },
            ArgumentToken::Placeholder {
                name: "count".into(),
            },
        ],
    };
    let mut bindings = PlaceholderBindings::default();
    let preview = |action: &QuickAction, bindings: &PlaceholderBindings| {
        preview_for_shell(action, ShellKind::Bash, bindings)
    };
    assert_eq!(
        preview(&action, &bindings),
        "tool 'two words' {target} {count}"
    );
    // A value that cannot be written, and an empty one that is needed, stay open.
    bindings.insert("target", "bell\u{7}");
    bindings.insert("count", "");
    assert_eq!(
        preview(&action, &bindings),
        "tool 'two words' {target} {count}"
    );
    bindings.insert("target", "a; rm -rf b");
    action.placeholders[1].default = Some("20".into());
    assert_eq!(
        preview(&action, &bindings),
        "tool 'two words' 'a; rm -rf b' 20"
    );
    bindings.insert("count", "5");
    let expanded = expand_for_shell(&action, ShellKind::Bash, &bindings).unwrap();
    assert_eq!(preview(&action, &bindings), expanded.command);

    // However long the values are, the preview stays within one command's size.
    action.template = ActionTemplate::TypedArgv {
        executable_id: "tool".into(),
        arguments: vec![
            ArgumentToken::Placeholder {
                name: "target".into()
            };
            64
        ],
    };
    bindings.insert("target", "x".repeat(4096));
    let long = preview(&action, &bindings);
    assert!(long.ends_with(" …"));
    assert!(long.len() <= MAX_EXPANDED_COMMAND_BYTES + 4);
}

#[test]
fn cached_provider_hits_take_precedence_without_duplicate_rows() {
    let mut provider_action = action(
        "shared.provider-action",
        ActionScope::Session,
        ShellKind::Bash,
    );
    provider_action.description = "provider-bound".into();
    let mut persisted_action = provider_action.clone();
    persisted_action.description = "persisted".into();

    let merged = merge_action_search_hits(
        vec![ActionSearchHit {
            action: Arc::new(provider_action),
            provider: None,
            source: "Provider capsule",
            source_revision: 9,
            score: 200,
            shadowed_count: 1,
            standing: Default::default(),
        }],
        vec![ActionSearchHit {
            action: Arc::new(persisted_action),
            provider: None,
            source: "Global user",
            source_revision: 4,
            score: 900,
            shadowed_count: 2,
            standing: Default::default(),
        }],
    );

    assert_eq!(merged.len(), 1);
    assert_eq!(merged[0].action.description, "provider-bound");
    assert_eq!(merged[0].source, "Provider capsule");
    assert_eq!(merged[0].source_revision, 9);
    assert_eq!(merged[0].shadowed_count, 4);
}

fn user_index(ids: &[&str]) -> ActionIndex {
    ActionIndex::build(vec![ActionLayer {
        identity: LayerIdentity::GlobalUser,
        revision: 1,
        actions: ids
            .iter()
            .map(|id| action(id, ActionScope::GlobalUser, ShellKind::Bash))
            .collect(),
    }])
    .unwrap()
}

fn ranked(
    index: &ActionIndex,
    query: &str,
    usage: &ActionUsage,
    now: u64,
) -> Vec<String> {
    index
        .search_ranked(query, &context(ShellKind::Bash), None::<&[&str]>, |id| {
            usage.standing(id, now)
        })
        .unwrap()
        .iter()
        .map(|hit| hit.action.id.clone())
        .collect()
}

#[test]
fn pinned_actions_come_first_then_the_most_used_then_the_rest_by_name() {
    let index = user_index(&["alpha", "bravo", "charlie", "delta", "echo"]);
    let mut usage = ActionUsage::default();
    for (id, times) in [("echo", 3), ("charlie", 1)] {
        for _ in 0..times {
            usage.apply(&UsageChange::Used {
                id: id.into(),
                at_ms: 1_000,
            });
        }
    }
    usage.apply(&UsageChange::Pinned {
        id: "delta".into(),
        pinned: true,
    });
    assert_eq!(
        ranked(&index, "", &usage, 1_000),
        ["delta", "echo", "charlie", "alpha", "bravo"]
    );
    // Nothing known yet: by name, as it always was.
    assert_eq!(
        ranked(&index, "", &ActionUsage::default(), 1_000),
        ["alpha", "bravo", "charlie", "delta", "echo"]
    );
}

#[test]
fn a_search_puts_the_used_one_first_among_similar_matches_only() {
    // Two have the word "logs"; only the length of their names differs.
    let index = user_index(&["logs-of-one-pod", "logs-pod", "blogs-mix"]);
    let mut usage = ActionUsage::default();
    assert_eq!(ranked(&index, "logs", &usage, 0)[0], "logs-pod");
    for _ in 0..3 {
        for id in ["logs-of-one-pod", "blogs-mix"] {
            usage.apply(&UsageChange::Used {
                id: id.into(),
                at_ms: 0,
            });
        }
    }
    // The middle of a word does not win from its start by being used.
    assert_eq!(
        ranked(&index, "logs", &usage, 0),
        ["logs-of-one-pod", "logs-pod", "blogs-mix"]
    );
}

#[test]
fn a_pinned_action_is_listed_however_many_others_there_are() {
    let ids: Vec<String> = (0..MAX_SEARCH_RESULTS + 40)
        .map(|index| format!("crowd-{index:04}"))
        .collect();
    let mut all: Vec<&str> = ids.iter().map(String::as_str).collect();
    all.push("zulu");
    let index = user_index(&all);
    let mut usage = ActionUsage::default();
    assert!(!ranked(&index, "", &usage, 0).contains(&"zulu".to_owned()));
    usage.apply(&UsageChange::Pinned {
        id: "zulu".into(),
        pinned: true,
    });
    let found = ranked(&index, "", &usage, 0);
    assert_eq!(found[0], "zulu");
    assert_eq!(found.len(), MAX_SEARCH_RESULTS);
}

fn score_fixture(label: &str) -> (ActionIndex, QuickAction) {
    let mut candidate =
        action("search.fixture", ActionScope::GlobalUser, ShellKind::Bash);
    candidate.display_name = label.into();
    candidate.description.clear();
    candidate.tags.clear();
    let index = ActionIndex::build(vec![ActionLayer {
        identity: LayerIdentity::GlobalUser,
        revision: 1,
        actions: vec![candidate.clone()],
    }])
    .unwrap();
    (index, candidate)
}

// Deliberately indexed scalar oracle, independent of the streaming matcher. Only
// the name and the identifier of the fixture can match a word here.
fn reference_search_score(query: &str, action: &QuickAction) -> Option<i32> {
    let fold = |text: &str| -> Vec<char> {
        let lower = text.to_lowercase();
        lower
            .chars()
            .map(|c| if c == 'ς' { 'σ' } else { c })
            .collect()
    };
    let (name, id) = (fold(&action.display_name), fold(&action.id));
    let starts = |text: &[char], at: usize| at == 0 || !text[at - 1].is_alphanumeric();
    let in_a_row = |word: &[char], text: &[char]| {
        (0..text.len())
            .filter(|&at| text[at..].starts_with(word))
            .map(|at| {
                let end = at + word.len();
                let ends = end == text.len() || !text[end].is_alphanumeric();
                match (starts(text, at), ends) {
                    (true, true) => 1_050,
                    (true, false) => 1_000,
                    (false, _) => 800,
                }
            })
            .max()
    };
    let scattered = |word: &[char]| {
        let (mut start, mut score) = (0, 0);
        for needle in word {
            let found = (start..name.len()).find(|&at| name[at] == *needle)?;
            score += 100 - (found - start).min(90) as i32;
            score += if starts(&name, found) { 30 } else { 0 };
            start = found + 1;
        }
        Some(score / word.len() as i32 * 500 / 130)
    };
    let name_cost = name.len().min(100) as i32;
    let folded = fold(query);
    let words: Vec<&[char]> = folded
        .split(|c| c.is_whitespace())
        .filter(|word| !word.is_empty())
        .collect();
    let mut total = 0;
    for word in &words {
        let best = in_a_row(word, &name).map(|score| score - name_cost);
        total += best
            .max(in_a_row(word, &id).map(|score| score - 60))
            .or_else(|| scattered(word).map(|score| score - name_cost))?;
    }
    let phrase = words.join(&' ');
    let together = words.len() > 1 && in_a_row(&phrase, &name).is_some();
    Some(total + if together { 200 } else { 0 })
}

#[test]
fn search_scores_whole_words_then_starts_then_insides_then_scattered_letters() {
    for (label, query, expected) in [
        ("ab", "ab", Some(1_048)),
        ("abc", "ab", Some(997)),
        ("cab", "ab", Some(797)),
        ("a b", "ab", Some(493)),
        ("a🐈b", "ab", Some(493)),
        ("ab", "ba", None),
        // Greek: the same word found whole, and by its start.
        ("ΟΔΟΣ", "οδός", None),
        ("ΟΔΟΣ", "οδος", Some(1_046)),
        ("ΟΣΑ", "ΟΣ", Some(997)),
        ("ab", "  ", Some(0)),
        // Every word, in any order, and a little more for the same order.
        ("ab cd", "cd ab", Some(2_090)),
        ("ab cd", "ab cd", Some(2_290)),
        ("ab cd", "ab ef", None),
    ] {
        let (index, _) = score_fixture(label);
        let hits = index.search(query, &context(ShellKind::Bash)).unwrap();
        let found = hits.first().map(|hit| hit.score);
        assert_eq!(found, expected, "{query:?} in {label:?}");
    }
}

fn saved(id: &str, name: &str, command: &str) -> QuickAction {
    let mut saved = action(id, ActionScope::GlobalUser, ShellKind::Bash);
    saved.display_name = name.into();
    saved.description.clear();
    saved.tags.clear();
    saved.placeholders.clear();
    saved.template = ActionTemplate::RawInsertOnly {
        shell: ShellKind::Bash,
        text: command.into(),
    };
    saved
}

fn found(actions: &[QuickAction], query: &str) -> Vec<String> {
    ActionIndex::build(vec![ActionLayer {
        identity: LayerIdentity::GlobalUser,
        revision: 1,
        actions: actions.to_vec(),
    }])
    .unwrap()
    .search(query, &context(ShellKind::Bash))
    .unwrap()
    .iter()
    .map(|hit| hit.action.display_name.clone())
    .collect()
}

#[test]
fn an_action_is_found_by_any_word_of_its_command_in_any_order() {
    let mut actions = vec![
        saved(
            "web.restart",
            "Restart the site",
            "kubectl rollout restart deployment/web",
        ),
        saved(
            "web.logs",
            "Web logs",
            "kubectl logs deployment/web --tail 50",
        ),
        saved("disk", "Disk space", "df -h"),
    ];
    assert_eq!(found(&actions, "rollout"), ["Restart the site"]);
    assert_eq!(found(&actions, "web rollout kubectl"), ["Restart the site"]);
    assert_eq!(found(&actions, "--tail"), ["Web logs"]);
    // A name is what a person gave it, so it comes before a command.
    assert_eq!(found(&actions, "web"), ["Web logs", "Restart the site"]);
    assert!(found(&actions, "kubectl disk").is_empty());

    // The steps of a workflow and the blanks of a command are words too.
    actions.push(action("blank", ActionScope::GlobalUser, ShellKind::Bash));
    assert_eq!(found(&actions, "printf target"), ["Action blank"]);
}

#[test]
fn letters_in_a_row_come_before_scattered_ones_and_ids_nobody_chose_do_not_match() {
    let actions = vec![
        saved("action-1a2d28afa7c-1", "Long goodbye sale", "true"),
        saved("action-1a2d28afa7c-2", "Show the logs", "true"),
        saved("git.status", "What changed", "true"),
    ];
    assert_eq!(
        found(&actions, "logs"),
        ["Show the logs", "Long goodbye sale"]
    );
    assert_eq!(found(&actions, "git"), ["What changed"]);
    assert!(found(&actions, "action").is_empty());
    assert!(found(&actions, "afa7c").is_empty());
}

#[test]
fn maximum_length_search_avoids_character_tables() {
    use automexia_command_productivity::actions::MAX_STRING_BYTES;
    for label in [
        "a".repeat(MAX_STRING_BYTES),
        "猫".repeat(MAX_STRING_BYTES / 3),
    ] {
        let (index, _) = score_fixture(&label);
        let query: String = label.chars().take(2).collect();
        let context = context(ShellKind::Bash);
        let measured = search_allocations::Window::start();
        for _ in 0..32 {
            for query in [&query, &label] {
                let hits = index.search(std::hint::black_box(query), &context).unwrap();
                assert_eq!(hits.len(), 1);
                // The start of the word, or all of it, in a name past the length
                // that still counts against it.
                let whole = query.len() == label.len();
                assert_eq!(hits[0].score, if whole { 950 } else { 900 });
                std::hint::black_box(hits);
            }
        }
        drop(measured);
        // Lowercase strings and small result structures fit this ceiling;
        // materializing 4,096 byte-offset/character pairs does not.
        assert!(
            search_allocations::largest() <= MAX_STRING_BYTES * 2,
            "largest search allocation: {}",
            search_allocations::largest()
        );
        println!(
            "maximum-input search: largest_allocation_bytes={}",
            search_allocations::largest()
        );
    }
}

#[test]
fn search_allocation_guard_detects_temporary_tables_and_resets() {
    let measured = search_allocations::Window::start();
    std::hint::black_box(vec![0_u8; std::hint::black_box(16_384)]);
    drop(measured);
    assert!(search_allocations::largest() >= 16_384);
    let failure = std::panic::catch_unwind(|| {
        let _measured = search_allocations::Window::start();
        panic!("fictional measurement failure");
    });
    assert!(failure.is_err());
    assert!(!search_allocations::enabled());
    let measured = search_allocations::Window::start();
    drop(measured);
    assert_eq!(search_allocations::largest(), 0);
}

#[test]
fn empty_search_preserves_deterministic_ties_and_result_ceiling() {
    let actions = (0..256)
        .rev()
        .map(|number| {
            let mut value = action(
                &format!("sort.{number:03}"),
                ActionScope::GlobalUser,
                ShellKind::Bash,
            );
            value.display_name = "Same label".into();
            value
        })
        .collect();
    let index = ActionIndex::build(vec![ActionLayer {
        identity: LayerIdentity::GlobalUser,
        revision: 1,
        actions,
    }])
    .unwrap();
    let hits = index.search("", &context(ShellKind::Bash)).unwrap();
    assert_eq!(hits.len(), 128);
    for (number, hit) in hits.iter().enumerate() {
        assert_eq!(hit.action.id, format!("sort.{number:03}"));
        assert_eq!(hit.score, 0);
    }
}

proptest::proptest! {
    #![proptest_config(proptest::test_runner::Config {
        cases: 128,
        rng_seed: proptest::test_runner::RngSeed::Fixed(0x0053_434f_5245),
        failure_persistence: Some(Box::new(proptest::test_runner::FileFailurePersistence::Direct(
            "tests/proptest-regressions/search_scores.txt",
        ))),
        ..proptest::test_runner::Config::default()
    })]
    #[test]
    fn public_search_matches_independent_scalar_oracle(
        label in "[abAB ./_éΣΟςσ猫́-]{0,64}",
        query in "[abAB ./_éΣΟςσ猫́-]{0,8}",
    ) {
        let (index, action) = score_fixture(&format!("Name {label}"));
        let expected = reference_search_score(&query, &action);
        let hits = index.search(&query, &context(ShellKind::Bash)).unwrap();
        proptest::prop_assert_eq!(hits.first().map(|hit| hit.score), expected);
        proptest::prop_assert_eq!(hits.len(), usize::from(expected.is_some()));
    }
}

#[test]
fn one_typed_value_is_checked_for_a_shell_as_the_full_expansion_would() {
    // Whatever a full expansion refuses for a value, the per-value check refuses
    // too, so a person is told when they type it instead of after every blank.
    let hostile = [
        ("bell\u{7}", ShellKind::Bash),
        ("line\nbreak", ShellKind::Zsh),
        ("bidi\u{202e}override", ShellKind::Fish),
        ("smart \u{2019}quote", ShellKind::Powershell),
        ("50% off", ShellKind::Cmd),
        ("a & b", ShellKind::Cmd),
        ("say \"hi\"", ShellKind::Cmd),
    ];
    for (value, shell) in hostile {
        assert_eq!(
            check_value_for_shell(shell, value),
            Err(ExpansionError::UnsafeValue),
            "{value:?} in {shell:?}"
        );
    }
    // Ordinary text, spaces, quotes and Unicode are fine where the shell can
    // quote them, and the same value is checked per shell.
    for (value, shell) in [
        ("web 01", ShellKind::Bash),
        ("it's", ShellKind::Bash),
        ("naïve café", ShellKind::Fish),
        ("with \"quotes\"", ShellKind::Zsh),
        ("it's", ShellKind::Powershell),
        ("C:\\Program Files", ShellKind::Cmd),
        ("", ShellKind::Bash),
    ] {
        assert_eq!(check_value_for_shell(shell, value), Ok(()), "{value:?}");
    }
    assert_eq!(
        check_value_for_shell(ShellKind::Bash, &"x".repeat(1 << 20)),
        Err(ExpansionError::UnsafeValue)
    );
}
