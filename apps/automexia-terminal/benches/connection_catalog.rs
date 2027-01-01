use std::hint::black_box;

use automexia_connectivity::connections::{AuthState, EnvironmentRisk, ProviderKind};
use automexia_terminal::automexia::connections::{
    find, saved_servers, NameMatch, ProviderProductSnapshot,
};
use automexia_ui_model::connection_hub::{
    project_connection_catalog, project_provider_catalog, project_ssh_connection_picker,
    ConnectionCatalogEntry, ConnectionCatalogQuery, ConnectionSummary,
    HubCatalogGrouping, HubCatalogSource, Viewport,
};
use criterion::{criterion_group, criterion_main, Criterion};

#[path = "../tests/support/connection_library_document.rs"]
mod connection_library_document;

fn catalog_entry(index: usize) -> ConnectionCatalogEntry {
    ConnectionCatalogEntry {
        summary: ConnectionSummary {
            id: format!("openssh:node-{index:05}"),
            display_name: format!("Node {index:05}"),
            provider: ProviderKind::Ssh,
            target: format!("node-{index:05}.example.invalid"),
            identity: "OpenSSH public identity reference".into(),
            environment: if index.is_multiple_of(5) {
                "Production".into()
            } else {
                "Development".into()
            },
            risk: if index.is_multiple_of(5) {
                EnvironmentRisk::Production
            } else {
                EnvironmentRisk::Development
            },
            auth_state: AuthState::Unknown,
            favorite: index.is_multiple_of(11),
        },
        tags: if index.is_multiple_of(3) {
            vec!["team-red".into(), "linux".into()]
        } else {
            vec!["team-blue".into()]
        },
        source: if index.is_multiple_of(2) {
            HubCatalogSource::OpenSshUser
        } else {
            HubCatalogSource::OpenSshSystem
        },
        source_revision: 42,
        last_used_at_ms: index.is_multiple_of(7).then_some(index as u64 + 1),
    }
}

fn connection_catalog_10_000_rapid_filters(criterion: &mut Criterion) {
    let entries = (0..10_000).map(catalog_entry).collect::<Vec<_>>();
    let terms = ["node-000", "production", "team-red", "no-match"];
    let mut iteration = 0_usize;

    criterion.bench_function("connection_catalog_10000_rapid_filters", |bencher| {
        bencher.iter(|| {
            let query = ConnectionCatalogQuery {
                text: terms[iteration % terms.len()].into(),
                favorites_only: iteration.is_multiple_of(2),
                recent_only: iteration.is_multiple_of(3),
                tag: iteration.is_multiple_of(5).then(|| "team-red".into()),
                source: None,
                grouping: HubCatalogGrouping::Environment,
            };
            iteration = iteration.wrapping_add(1);
            black_box(project_connection_catalog(black_box(&entries), &query).unwrap())
        });
    });
}

fn ssh_picker_10_000_recent_first(criterion: &mut Criterion) {
    let entries = (0..10_000).map(catalog_entry).collect::<Vec<_>>();
    let query = ConnectionCatalogQuery::default();
    criterion.bench_function("ssh_picker_10000_recent_first", |bencher| {
        bencher.iter(|| {
            black_box(
                project_ssh_connection_picker(black_box(&entries), black_box(&query))
                    .unwrap(),
            )
        });
    });
}

/// One keystroke in the picker's search field: every word is looked for in every
/// connection, and the matches are ranked by name.
fn ssh_picker_10_000_typed_search(criterion: &mut Criterion) {
    let entries = (0..10_000).map(catalog_entry).collect::<Vec<_>>();
    for (name, text) in [
        ("ssh_picker_10000_one_word", "1"),
        ("ssh_picker_10000_two_words", "1 2"),
    ] {
        let query = ConnectionCatalogQuery {
            text: text.into(),
            ..ConnectionCatalogQuery::default()
        };
        criterion.bench_function(name, |bencher| {
            bencher.iter(|| {
                black_box(
                    project_ssh_connection_picker(black_box(&entries), black_box(&query))
                        .unwrap(),
                )
            });
        });
    }
}

fn provider_catalog_cached_projection(criterion: &mut Criterion) {
    let snapshot = ProviderProductSnapshot::default();
    criterion.bench_function("provider_catalog_6_cached_projection", |bencher| {
        bencher.iter(|| {
            black_box(project_provider_catalog(
                black_box(&snapshot.catalog),
                black_box(3),
                black_box(Viewport::new(1920.0, 1080.0, 1.0)),
            ))
        });
    });
}

/// `amx connect <start of a name>` with the largest library: list every saved
/// server and settle on one.
fn saved_server_by_short_name_10_000(criterion: &mut Criterion) {
    let mut library = connection_library_document::document();
    let template = library.profiles.profiles[0].clone();
    library.profiles.profiles = (0..10_000)
        .map(|index| {
            let mut profile = template.clone();
            profile.id = format!("saved-{index}");
            profile.display_name = format!("node-{index:05}");
            profile
        })
        .collect();
    let metadata = automexia_devops_ssh::MetadataDocument::default();
    criterion.bench_function("saved_server_by_short_name_10000", |bencher| {
        bencher.iter(|| {
            let servers = saved_servers(black_box(&library), &metadata);
            assert!(matches!(find(&servers, "node-0777"), NameMatch::Several(_)));
            matches!(find(&servers, "07777"), NameMatch::Partial(_))
        });
    });
}

criterion_group!(
    benches,
    saved_server_by_short_name_10_000,
    connection_catalog_10_000_rapid_filters,
    provider_catalog_cached_projection,
    ssh_picker_10_000_recent_first,
    ssh_picker_10_000_typed_search
);
criterion_main!(benches);
