//! Cost of building the Quick Actions manager pages at the most actions that
//! can be saved. Each page is rebuilt from the saved actions on every
//! interaction, so these run on a person's key press.
use automexia_command_productivity::actions::{
    ActionProvenance, ActionScope, ActionTemplate, ExecutionMode, QuickAction, RiskClass,
    ShellKind, WorkingDirectoryPolicy, MAX_ACTIONS,
};
use automexia_ui_model::quick_action_manager::{
    manager_bulk, manager_detail, manager_list, plan_delete, plan_enabled, ManagerCounts,
    ManagerFilter, ManagerListInput,
};
use automexia_ui_model::quick_actions::{
    ssh_host_editor_controls, ssh_host_use_controls, SshHostChoice, SshHostSelection,
};
use criterion::{criterion_group, criterion_main, Criterion};
use std::hint::black_box;

fn saved_actions(count: usize) -> Vec<QuickAction> {
    (0..count)
        .map(|index| QuickAction {
            id: format!("benchmark.{index:04}"),
            display_name: format!("Benchmark action {}", (count - index) % 97),
            description: String::new(),
            tags: Vec::new(),
            scope: ActionScope::GlobalUser,
            shells: vec![if index % 5 == 0 {
                ShellKind::Fish
            } else {
                ShellKind::Bash
            }],
            template: ActionTemplate::RawInsertOnly {
                shell: ShellKind::Bash,
                text: format!("echo benchmark {index}"),
            },
            placeholders: Vec::new(),
            working_directory_policy: WorkingDirectoryPolicy::Inherit,
            risk: RiskClass::Mutating,
            execution: ExecutionMode::Insert,
            provenance: if index % 3 == 0 {
                ActionProvenance::BuiltIn {
                    pack_id: "git".to_owned(),
                    version: "1".to_owned(),
                }
            } else {
                ActionProvenance::User
            },
            enabled: index % 7 != 0,
            alias_projection: None,
            table_row: None,
        })
        .collect()
}

fn quick_action_manager(criterion: &mut Criterion) {
    let actions = saved_actions(MAX_ACTIONS);
    let ids: Vec<String> = actions.iter().map(|action| action.id.clone()).collect();
    let input = |filter| ManagerListInput {
        actions: &actions,
        filter,
        current_shell: ShellKind::Bash,
        notice: "",
        undo: None,
    };
    criterion.bench_function("quick_action_manager_list_1024", |bencher| {
        bencher.iter(|| black_box(manager_list(&input(ManagerFilter::All))));
    });
    criterion.bench_function("quick_action_manager_list_1024_starters", |bencher| {
        bencher.iter(|| black_box(manager_list(&input(ManagerFilter::Starters))));
    });
    criterion.bench_function("quick_action_manager_counts_1024", |bencher| {
        bencher.iter(|| black_box(ManagerCounts::of(&actions, ShellKind::Bash)));
    });
    criterion.bench_function("quick_action_manager_detail_1024", |bencher| {
        bencher.iter(|| {
            black_box(manager_detail(
                &actions[500],
                &actions,
                ShellKind::Bash,
                "",
                None,
                None,
                false,
            ))
        });
    });
    criterion.bench_function("quick_action_manager_bulk_page_1024", |bencher| {
        bencher.iter(|| {
            black_box(manager_bulk(&actions, ManagerFilter::All, ShellKind::Bash))
        });
    });
    criterion.bench_function("quick_action_manager_plan_off_1024", |bencher| {
        bencher.iter(|| black_box(plan_enabled(&actions, &ids, false)));
    });
    criterion.bench_function("quick_action_manager_plan_delete_1024", |bencher| {
        bencher.iter(|| black_box(plan_delete(&actions, &ids)));
    });
}

/// The page that picks a saved host, built for far more hosts than a person
/// keeps, so the cost on a key press is bounded by the page, not by the library.
fn quick_action_ssh_host_pages(criterion: &mut Criterion) {
    let hosts: Vec<SshHostChoice> = (0..1_000)
        .map(|index| SshHostChoice {
            id: format!("saved-profile-{index:04x}"),
            name: format!("host-{index}"),
            target: format!("deploy@host-{index}.example.test:22"),
            favorite: index % 11 == 0,
            production: index % 13 == 0,
        })
        .collect();
    criterion.bench_function("quick_action_ssh_host_editor_page_1000", |bencher| {
        bencher.iter(|| {
            black_box(ssh_host_editor_controls(
                black_box(&hosts),
                SshHostSelection::Host("saved-profile-0123"),
            ))
        });
    });
    criterion.bench_function("quick_action_ssh_host_use_page_1000", |bencher| {
        bencher.iter(|| black_box(ssh_host_use_controls(black_box(&hosts))));
    });
}

criterion_group!(benches, quick_action_manager, quick_action_ssh_host_pages);
criterion_main!(benches);
