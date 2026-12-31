use std::hint::black_box;

use automexia_terminal::automexia::api::{
    ContextContribution, ExtensionId, Freshness, IconKind, SegmentRole, SessionFacts,
    SessionId, StatusSegment,
};
use automexia_terminal::automexia::preferences::{PreferenceWriter, UserPreferences};
use automexia_terminal::automexia::runtime;
use automexia_ui_model::{layout_segments, project_status};
use criterion::{criterion_group, criterion_main, Criterion};

fn services(c: &mut Criterion) {
    #[cfg(windows)]
    c.bench_function("wsl_setup_prerequisites", |b| {
        use automexia_terminal::automexia::wsl::setup::SetupReport;

        let response =
            b"amx-wsl-setup-v2\nUbuntu-24.04\nbash\nmissing\nmissing\napt\n1000\n";
        b.iter(|| {
            let report = SetupReport::from_probe(black_box(response)).unwrap();
            black_box(report.summary());
        });
    });

    #[cfg(windows)]
    {
        use automexia_terminal::automexia::wsl::setup::SetupOffer;

        let mut group = c.benchmark_group("wsl_setup_automatic_offer");
        let target = "Fixture";
        for (case, response, shown) in [
            (
                "missing",
                b"amx-wsl-setup-v2\nFixture\nbash\nmissing\nmissing\napt\n1000\n"
                    .as_slice(),
                true,
            ),
            (
                "eza_present_bash_missing",
                b"amx-wsl-setup-v2\nFixture\nbash\nmissing\npresent\napt\n1000\n",
                true,
            ),
            (
                "healthy",
                b"amx-wsl-setup-v2\nFixture\nbash\nmanaged\npresent\napt\n1000\n",
                false,
            ),
        ] {
            assert_eq!(
                SetupOffer::from_probe(response, target).unwrap().is_some(),
                shown
            );
            group.bench_function(case, |b| {
                b.iter(|| {
                    let offer =
                        SetupOffer::from_probe(black_box(response), target).unwrap();
                    black_box(offer.map(|offer| {
                        (
                            offer.summary(),
                            offer.install_arguments(),
                            offer.bash_install(),
                        )
                    }));
                });
            });
        }
        group.finish();
    }

    let session = SessionFacts {
        session_id: usize::MAX - 17,
        cwd: None,
        title: "automexia-benchmark".to_owned(),
        distro: None,
        os_name: None,
        os_version: None,
        shell_name: Some("benchmark".to_owned()),
        shell_user: Some("benchmark".to_owned()),
        shell_path: None,
        shell_integration: true,
        shell_pid: 0,
        environment: Default::default(),
    };

    let contribution = ContextContribution::new(
        ExtensionId::new("automexia.devops").unwrap(),
        SessionId::new(session.session_id as u64),
        1,
        1,
        Freshness::Current,
        vec![
            StatusSegment::new(
                "docker",
                "desktop-linux",
                "Docker context desktop-linux",
                SegmentRole::Docker,
                IconKind::Docker,
                60,
                Freshness::Current,
            )
            .unwrap(),
            StatusSegment::new(
                "user",
                "benchmark",
                "User benchmark",
                SegmentRole::User,
                IconKind::User,
                90,
                Freshness::Current,
            )
            .unwrap(),
        ],
    )
    .unwrap();
    let projected = project_status(&session, &contribution);

    runtime::ensure_background_services();

    c.bench_function("generic_context_projection", |b| {
        b.iter(|| {
            black_box(project_status(
                black_box(&session),
                black_box(&contribution),
            ))
        })
    });
    c.bench_function("generic_context_responsive_layout", |b| {
        b.iter(|| {
            black_box(layout_segments(
                black_box(&projected),
                black_box(120),
                black_box(2),
                black_box(1),
            ))
        })
    });
    c.bench_function("extension_cache_access", |b| {
        b.iter(|| black_box(runtime::context_contribution(black_box(session.session_id))))
    });
    c.bench_function("extension_worker_submission_nonblocking", |b| {
        b.iter(|| black_box(runtime::request_devops_refresh(black_box(&session), None)))
    });

    let preference_root = tempfile::tempdir().expect("preference benchmark root");
    let mut preference_writer =
        PreferenceWriter::new(preference_root.path().to_path_buf());
    c.bench_function("preference_worker_submission_nonblocking", |b| {
        b.iter(|| {
            preference_writer.submit(black_box(UserPreferences {
                font_size: Some(18.0),
                appearance_theme: None,
                ..UserPreferences::default()
            }));
        })
    });
    assert!(preference_writer.flush(std::time::Duration::from_secs(5)));
    assert!(preference_writer.shutdown(std::time::Duration::from_secs(5)));

    runtime::shutdown_background_services();
}

fn semantic_statuses(c: &mut Criterion) {
    use automexia_terminal::automexia::output_semantics::operational_progress;

    let facts = SessionFacts {
        session_id: 17,
        cwd: None,
        title: String::new(),
        distro: Some("Fixture-Distro".into()),
        os_name: None,
        os_version: None,
        shell_name: Some("bash".into()),
        shell_user: Some("alice".into()),
        shell_path: Some("/bin/bash".into()),
        shell_integration: true,
        shell_pid: 1,
        environment: Default::default(),
    };
    let initial = automexia_ui_model::immediate_session_segments(&facts);
    assert_eq!(initial.len(), 2);
    assert_eq!(initial[1].value, "alice");
    c.bench_function("prompt_identity_before_discovery", |b| {
        b.iter(|| {
            black_box(automexia_ui_model::immediate_session_segments(black_box(
                &facts,
            )))
        })
    });
    let mut group = c.benchmark_group("semantic_statuses");
    group
        .sample_size(30)
        .warm_up_time(std::time::Duration::from_secs(1))
        .measurement_time(std::time::Duration::from_secs(2));
    for (name, row) in [
        ("completed", "batch 0/1 Completed 0 4h".to_owned()),
        ("ready", "example api 2/2 Running 0 4h".to_owned()),
        ("failed", "api 0/1 CrashLoopBackOff 2 1m".to_owned()),
        ("container", "web Up 2 minutes (healthy)".to_owned()),
        (
            "ordinary",
            "ordinary terminal text without operational state".to_owned(),
        ),
        ("wide", "x".repeat(8192)),
        ("over_limit", "x".repeat(32769)),
    ] {
        group.bench_function(name, |b| {
            b.iter(|| {
                black_box(
                    automexia_terminal::automexia::output_semantics::classify_row_text(
                        black_box(&row),
                    ),
                )
            })
        });
    }
    for (name, row, field_count) in [
        (
            "apt_download",
            "Get:1 https://repo.invalid stable/main amd64 demo amd64 1.2.3 [241 kB]",
            5,
        ),
        (
            "dpkg_upgrade",
            "Unpacking demo:amd64 (5:29.10.1-1~stable+1) over (5:29.10.0-1~stable) ...",
            4,
        ),
        (
            "tzdata_clock",
            "Universal Time is now: Mon Jan 5 08:00:00 UTC 2026.",
            2,
        ),
    ] {
        let result = operational_progress(row).expect("recognized package output");
        assert_eq!(result.spans.iter().flatten().count(), field_count);
        group.bench_function(name, |b| {
            b.iter(|| black_box(operational_progress(black_box(row))))
        });
    }
    group.finish();
}

fn semantic_surface_admission(c: &mut Criterion) {
    use automexia_extension_api::{
        surface::*, BoundedText, Capability, CapabilityDecision, CapabilityRequest,
        Decision, OperationId, ResourceScope,
    };
    use automexia_terminal::automexia::semantic_surfaces::{
        AdmissionError, SemanticSurfaceSlot,
    };
    let binding = SurfaceBinding {
        extension: ExtensionId::new("example.inventory").unwrap(),
        session: SessionId::new(4),
        capsule_revision: 2,
        operation: OperationId::new(3),
    };
    let request = CapabilityRequest::new(
        binding.operation,
        binding.extension.clone(),
        binding.session,
        binding.capsule_revision,
        Capability::UiOverlay,
        ResourceScope::Session,
        BoundedText::new("Show reviewed inventory").unwrap(),
    )
    .unwrap();
    let grant =
        CapabilityDecision::for_request(&request, Decision::AllowSession, 100, 200)
            .unwrap();
    let mut slot = SemanticSurfaceSlot::new(
        binding.clone(),
        SemanticSurfaceId::new(1).unwrap(),
        7,
        Some(&grant),
        100,
    )
    .unwrap();
    let oversized = vec![b' '; 8 * 1024 * 1024 + 1];
    assert_eq!(
        slot.accept_frame(&oversized, 100),
        Err(AdmissionError::FrameTooLarge)
    );
    c.bench_function("semantic_surface_host/reject_oversized_frame", |b| {
        b.iter(|| {
            assert_eq!(
                slot.accept_frame(black_box(&oversized), 100),
                Err(AdmissionError::FrameTooLarge)
            );
        })
    });
    c.bench_function("semantic_surface_host/reject_absent_grant", |b| {
        b.iter(|| {
            assert!(SemanticSurfaceSlot::new(
                black_box(binding.clone()),
                SemanticSurfaceId::new(1).unwrap(),
                7,
                None,
                100
            )
            .is_err());
        })
    });
}

criterion_group!(
    benches,
    ssh_integration,
    palette_setup,
    services,
    semantic_statuses,
    semantic_surface_admission,
    core_table_view,
    core_table_mode,
    inline_pipeline,
    session_recovery_checkpoint,
    output_structure,
    extension_host,
    configuration_file,
    command_information
);
criterion_main!(benches);

/// Reading a configuration file that sets everything: the decoding every start
/// and reload does, and what `automexia config check` adds on top of it.
fn configuration_file(c: &mut Criterion) {
    const MAXIMAL: &str =
        include_str!("../../../tests/fixtures/config-roundtrip/maximal.toml");
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("config.toml");
    std::fs::write(&path, MAXIMAL).unwrap();
    let themes = directory.path().join("themes");
    let mut group = c.benchmark_group("configuration_file");
    group.bench_function("decode_maximal", |b| {
        b.iter(|| {
            black_box(
                toml::from_str::<rio_backend::config::Config>(black_box(MAXIMAL))
                    .unwrap(),
            )
        })
    });
    group.bench_function("check_maximal", |b| {
        b.iter(|| {
            black_box(rio_backend::config::check::check(
                black_box(&path),
                &themes,
                &["agents"],
            ))
        })
    });
    group.finish();
}

/// What a new pane pays for extension hosting while it is created: nothing
/// registered (the default for most installations), one extension that adds
/// variables, and the same with the WSL forwarding list merged.
fn extension_host(c: &mut Criterion) {
    use automexia_extension_api::integration::{
        OwnedVariable, PaneContext, PaneEnvironment, PaneEnvironmentProvider,
        PaneVariable, WslForwarding,
    };
    use automexia_terminal::automexia::extension_host::{ExtensionHost, Registration};

    static OWNED: [OwnedVariable; 4] = [
        OwnedVariable::assigned("AUTOMEXIA_BENCH_SPOOL", WslForwarding::PathConverted),
        OwnedVariable::assigned("AUTOMEXIA_BENCH_PANE", WslForwarding::Copied),
        OwnedVariable::assigned("AUTOMEXIA_BENCH_MODE", WslForwarding::Copied),
        OwnedVariable::user_switch("AUTOMEXIA_BENCH_DEBUG", WslForwarding::Copied),
    ];

    struct Provider;
    impl PaneEnvironmentProvider for Provider {
        fn owned_variables(&self) -> &'static [OwnedVariable] {
            &OWNED
        }
        fn pane_environment(&self, pane: PaneContext) -> Option<PaneEnvironment> {
            let variables = vec![
                PaneVariable::new("AUTOMEXIA_BENCH_SPOOL", "/state/example/spool")
                    .ok()?,
                PaneVariable::new(
                    "AUTOMEXIA_BENCH_PANE",
                    format!("a1b2-{}", pane.route_id),
                )
                .ok()?,
                PaneVariable::new("AUTOMEXIA_BENCH_MODE", "defer").ok()?,
            ];
            PaneEnvironment::new(variables).ok()
        }
    }

    let empty = ExtensionHost::new(Vec::new()).unwrap();
    let one = ExtensionHost::new(vec![Registration {
        extension_id: "example.bench",
        environment: Some(Box::new(Provider)),
        command: None,
        decisions: None,
    }])
    .unwrap();
    let base: Vec<(String, String)> = (0..40)
        .map(|index| (format!("EXAMPLE_VARIABLE_{index}"), "value".to_owned()))
        .collect();

    let mut group = c.benchmark_group("extension_host");
    group.bench_function("pane_environment/none_registered", |b| {
        b.iter(|| {
            let mut environment = black_box(base.clone());
            empty.apply_pane_environment(black_box(7), &mut environment, None, false);
            black_box(environment)
        })
    });
    group.bench_function("pane_environment/one_extension", |b| {
        b.iter(|| {
            let mut environment = black_box(base.clone());
            one.apply_pane_environment(black_box(7), &mut environment, None, false);
            black_box(environment)
        })
    });
    group.bench_function("pane_environment/one_extension_windows_wslenv", |b| {
        b.iter(|| {
            let mut environment = black_box(base.clone());
            one.apply_pane_environment(
                black_box(7),
                &mut environment,
                Some("EXAMPLE_ONE/p:EXAMPLE_TWO:EXAMPLE_THREE/u"),
                true,
            );
            black_box(environment)
        })
    });
    // The real extension, as the application registers it. The first pane of an
    // enabled workspace also discovers the machine once; the benchmark primes
    // that before measuring, because later panes are what a user feels.
    let real = ExtensionHost::new(vec![
        automexia_terminal::automexia::builtins::agent_workspace::registration(),
    ])
    .unwrap();
    let publish = |enabled: bool| {
        let config: rio_backend::config::Config = toml::from_str(if enabled {
            "[agents]\nenabled = true\n"
        } else {
            ""
        })
        .unwrap();
        automexia_terminal::automexia::builtins::agent_workspace::publish_settings(
            &config,
        )
    };
    group.bench_function("pane_environment/agent_workspace_disabled", |b| {
        publish(false);
        b.iter(|| {
            let mut environment = black_box(base.clone());
            real.apply_pane_environment(black_box(7), &mut environment, None, false);
            black_box(environment)
        })
    });
    group.bench_function("pane_environment/agent_workspace_enabled", |b| {
        publish(true);
        let mut primed = base.clone();
        real.apply_pane_environment(1, &mut primed, None, false);
        b.iter(|| {
            let mut environment = black_box(base.clone());
            real.apply_pane_environment(black_box(7), &mut environment, None, false);
            black_box(environment)
        })
    });
    group.bench_function(
        "pane_environment/agent_workspace_enabled_windows_wslenv",
        |b| {
            publish(true);
            b.iter(|| {
                let mut environment = black_box(base.clone());
                real.apply_pane_environment(
                    black_box(7),
                    &mut environment,
                    Some("EXAMPLE_ONE/p:EXAMPLE_TWO:EXAMPLE_THREE/u"),
                    true,
                );
                black_box(environment)
            })
        },
    );
    publish(false);
    group.bench_function("command_dispatch/no_match", |b| {
        let arguments: Vec<std::ffi::OsString> =
            ["automexia", "about"].iter().map(Into::into).collect();
        b.iter(|| black_box(one.dispatch_command(black_box(&arguments))))
    });
    group.finish();
}

/// What one press of the table mode shortcut costs: find the table behind
/// later output, then build the cursor state and lay it out for the pane.
/// Nothing on this path runs before the press.
fn core_table_mode(c: &mut Criterion) {
    use automexia_terminal::automexia::table_output::{cell_width, locate};
    use automexia_ui_model::tables::{Explorer, LayoutOptions};
    use rio_backend::{
        ansi::CursorShape,
        crosswords::{Crosswords, CrosswordsSize},
        event::{VoidListener, WindowId},
        performer::handler::Processor,
    };
    let mut group = c.benchmark_group("core_table_mode");
    group
        .sample_size(20)
        .warm_up_time(std::time::Duration::from_secs(1))
        .measurement_time(std::time::Duration::from_secs(2));
    for rows in [256usize, 4096] {
        let mut terminal = Crosswords::new(
            CrosswordsSize::new(120, 40),
            CursorShape::Block,
            VoidListener {},
            WindowId::from(0),
            0,
            20_000,
        );
        let mut output = format!("{:<8}{:<8}{}\r\n", "USER", "PID", "COMMAND");
        for row in 1..rows {
            output.push_str(&format!("{:<8}{:<8}job-{row}\r\n", "svc", row));
        }
        output.push_str("\r\n$ ");
        Processor::default().advance(&mut terminal, output.as_bytes());
        group.bench_function(format!("open_{rows}_rows"), |b| {
            b.iter(|| {
                let (scan, located) = locate(black_box(&terminal), None).unwrap();
                let explorer = Explorer::new(&located.table).unwrap();
                let laid =
                    located
                        .table
                        .layout(120, LayoutOptions::default(), cell_width);
                assert_eq!(explorer.total(), rows - 1);
                black_box((scan, explorer, laid))
            })
        });
    }
    group.finish();
}

fn core_table_view(c: &mut Criterion) {
    use automexia_terminal::automexia::table_output::cell_width;
    use automexia_ui_model::tables::{Table, TableViewport};
    let source: Vec<_> = (0..256)
        .map(|row| format!("row{row:03}     value-{row:03}       detail-{row:03}"))
        .collect();
    let mut group = c.benchmark_group("core_table_view");
    group
        .sample_size(20)
        .warm_up_time(std::time::Duration::from_secs(1))
        .measurement_time(std::time::Duration::from_secs(2));
    group.bench_function("bounded_capture_checked", |b| {
        b.iter(|| {
            let table = Table::detect(black_box(source.clone()), cell_width).unwrap();
            assert_eq!(table.source(), &source);
            assert_eq!(table.column_starts(), &[0, 11, 27]);
            black_box(table);
        })
    });
    let table = Table::detect(source.clone(), cell_width).unwrap();
    group.bench_function("resize_scroll_checked", |b| {
        b.iter(|| {
            let mut viewport = TableViewport::default();
            for width in [1, 8, 80, 1024] {
                viewport.fit(table.width(), 256, width, 24);
                viewport.scroll(isize::MAX, isize::MAX);
                for row in viewport.row()..256 {
                    if let Some(range) =
                        table.visible_range(row, viewport.column(), width, cell_width)
                    {
                        assert!(
                            cell_width(&table.source()[row][range.bytes])
                                + range.leading_cells
                                <= width
                        );
                    }
                }
            }
            assert_eq!(table.source(), &source);
            black_box(viewport);
        })
    });
    let mut headed = source.clone();
    headed[0] = format!("{:<11}{:<16}{}", "NAME", "VALUE", "DETAIL");
    let headed = Table::detect(headed, cell_width).unwrap();
    // Copy as TSV, CSV, Markdown or JSON: one pass over a 256-row table.
    for (format, lines) in [
        (automexia_ui_model::tables::ExportFormat::Tsv, 256),
        (automexia_ui_model::tables::ExportFormat::Csv, 256),
        (automexia_ui_model::tables::ExportFormat::Markdown, 257),
        (automexia_ui_model::tables::ExportFormat::Json, 257),
    ] {
        group.bench_function(
            format!("export_checked_{}", format.label().to_lowercase()),
            |b| {
                b.iter(|| {
                    let text = headed.export(black_box(format)).unwrap();
                    assert_eq!(text.lines().count(), lines);
                    assert!(text.contains("row255"));
                    black_box(text)
                })
            },
        );
    }
    // The viewer explorer: build, sort and filter over a 256-row table. Sorting
    // classifies the column from its values, so the numeric table exercises the
    // value parsers as well as the comparison.
    let metrics_rows: Vec<String> =
        std::iter::once(format!("{:<10}{:<9}{:<9}{}", "NAME", "CPU", "SIZE", "AGE"))
            .chain((0..255).map(|row| {
                let name = format!("pod-{row}");
                let cpu = format!("{}.{}%", (row * 37) % 100, row % 10);
                let size = format!("{}.{}Mi", (row * 53) % 900, row % 10);
                let age = format!("{}h{}m", (row * 7) % 48, (row * 11) % 60);
                format!("{name:<10}{cpu:<9}{size:<9}{age}")
            }))
            .collect();
    let metrics = Table::detect(metrics_rows, cell_width).unwrap();
    group.bench_function("explore_open_checked", |b| {
        b.iter(|| {
            let explorer =
                automexia_ui_model::tables::Explorer::new(black_box(&metrics)).unwrap();
            assert_eq!(explorer.shown().len(), 255);
            black_box(explorer)
        })
    });
    for (name, column) in [
        ("explore_sort_text_checked", 0),
        ("explore_sort_percent_checked", 1),
        ("explore_sort_size_checked", 2),
        ("explore_sort_duration_checked", 3),
    ] {
        group.bench_function(name, |b| {
            let mut explorer =
                automexia_ui_model::tables::Explorer::new(&metrics).unwrap();
            b.iter(|| {
                // Ascending then back to the printed order, so every iteration
                // starts from the same state.
                explorer.toggle_sort(black_box(&metrics), column);
                assert_eq!(explorer.shown().len(), 255);
                assert!(explorer.sort().is_some());
                explorer.toggle_sort(&metrics, column);
                explorer.toggle_sort(&metrics, column);
                assert_eq!(explorer.sort(), None);
            })
        });
    }
    group.bench_function("explore_filter_checked", |b| {
        let mut explorer = automexia_ui_model::tables::Explorer::new(&metrics).unwrap();
        b.iter(|| {
            explorer.set_filter(black_box(&metrics), "pod-2 mi");
            assert!(!explorer.shown().is_empty());
            explorer.set_filter(&metrics, "!pod-2");
            assert!(explorer.shown().len() < 255);
            explorer.set_filter(&metrics, "");
            assert_eq!(explorer.shown().len(), 255);
        })
    });
    group.bench_function("explore_row_context_checked", |b| {
        // What Enter copies out of a 256-row table for a Quick Action list.
        let explorer = automexia_ui_model::tables::Explorer::new(&metrics).unwrap();
        b.iter(|| {
            let context = explorer
                .row_context(black_box(&metrics))
                .expect("a header and a row");
            assert_eq!(context.header.len(), context.cells.len());
            assert!(context.header.len() > 1);
            black_box(context)
        })
    });
    // The viewer's own, longer limit: 4,096 rows. Detection, explorer open,
    // sort and filter, and the whole capture from a VT grid, each with the
    // result asserted while it is timed.
    {
        use automexia_terminal::automexia::table_output::capture;
        use automexia_ui_model::tables::{Explorer, TableLimits};
        use rio_backend::{
            ansi::CursorShape,
            crosswords::{Crosswords, CrosswordsSize},
            event::{VoidListener, WindowId},
            performer::handler::Processor,
        };
        let long_rows: Vec<String> =
            std::iter::once(format!("{:<10}{:<9}{:<9}{}", "NAME", "CPU", "SIZE", "AGE"))
                .chain((1..4096).map(|row| {
                    let name = format!("pod-{row}");
                    let cpu = format!("{}.{}%", (row * 37) % 100, row % 10);
                    let size = format!("{}.{}Mi", (row * 53) % 900, row % 10);
                    let age = format!("{}h{}m", (row * 7) % 48, (row * 11) % 60);
                    format!("{name:<10}{cpu:<9}{size:<9}{age}")
                }))
                .collect();
        group.bench_function("viewer_detect_4096_checked", |b| {
            b.iter(|| {
                let table = Table::detect_within(
                    black_box(long_rows.clone()),
                    cell_width,
                    TableLimits::VIEWER,
                )
                .unwrap();
                assert_eq!(table.source().len(), 4096);
                assert_eq!(table.column_starts(), &[0, 10, 19, 28]);
                black_box(table)
            })
        });
        let long =
            Table::detect_within(long_rows.clone(), cell_width, TableLimits::VIEWER)
                .unwrap();
        group.bench_function("explore_open_4096_checked", |b| {
            b.iter(|| {
                let explorer = Explorer::new(black_box(&long)).unwrap();
                assert_eq!(explorer.shown().len(), 4095);
                black_box(explorer)
            })
        });
        for (name, column) in [
            ("explore_sort_text_4096_checked", 0),
            ("explore_sort_percent_4096_checked", 1),
            ("explore_sort_size_4096_checked", 2),
            ("explore_sort_duration_4096_checked", 3),
        ] {
            group.bench_function(name, |b| {
                let mut explorer = Explorer::new(&long).unwrap();
                b.iter(|| {
                    explorer.toggle_sort(black_box(&long), column);
                    assert_eq!(explorer.shown().len(), 4095);
                    assert!(explorer.sort().is_some());
                    explorer.toggle_sort(&long, column);
                    explorer.toggle_sort(&long, column);
                    assert_eq!(explorer.sort(), None);
                })
            });
        }
        group.bench_function("explore_filter_4096_checked", |b| {
            let mut explorer = Explorer::new(&long).unwrap();
            b.iter(|| {
                explorer.set_filter(black_box(&long), "pod-2 mi");
                assert!(!explorer.shown().is_empty());
                explorer.set_filter(&long, "!pod-2");
                assert!(explorer.shown().len() < 4095);
                explorer.set_filter(&long, "");
                assert_eq!(explorer.shown().len(), 4095);
            })
        });
        let mut terminal = Crosswords::new(
            CrosswordsSize::new(80, 24),
            CursorShape::Block,
            VoidListener {},
            WindowId::from(0),
            0,
            6000,
        );
        let output = format!("{}\r\n\r\nprompt ", long_rows.join("\r\n"));
        let mut parser = Processor::default();
        for chunk in output.as_bytes().chunks(4096) {
            parser.advance(&mut terminal, chunk);
        }
        group.bench_function("viewer_capture_4096_checked", |b| {
            b.iter(|| {
                let table = capture(black_box(&terminal)).unwrap();
                assert_eq!(table.source().len(), 4096);
                assert_eq!(table.source()[4095], long_rows[4095]);
                black_box(table)
            })
        });
    }
    group.bench_function("inline_wrap_checked", |b| {
        b.iter(|| {
            for width in [9, 37, 80, 256] {
                let wrapped = headed.wrap(black_box(width), cell_width).unwrap();
                assert_eq!(wrapped.rows.len(), 256);
                assert!(wrapped.width <= width);
                assert!(wrapped.rows.iter().map(|row| row.height).sum::<usize>() <= 4096);
                for (column, expected) in ["row001", "value-001", "detail-001"]
                    .into_iter()
                    .enumerate()
                {
                    let actual: String = wrapped.rows[1].cells[column]
                        .fragments
                        .iter()
                        .map(|fragment| &headed.source()[1][fragment.bytes.clone()])
                        .collect();
                    assert_eq!(actual, expected);
                }
                black_box(wrapped);
            }
            assert_eq!(headed.source()[1], source[1]);
        })
    });
    mod compact_fixture {
        include!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../automexia-ui-model/tests/support/compact_table_fixture.rs"
        ));
    }
    for count in [3, 256] {
        let source: Vec<String> = std::iter::once("        Total Used".to_owned())
            .chain(
                ["Memory  12    3", "Swap    8     2"]
                    .into_iter()
                    .cycle()
                    .take(count - 1)
                    .map(str::to_owned),
            )
            .collect();
        group.bench_function(format!("blank_corner_checked_{count}"), |b| {
            b.iter(|| {
                let table = Table::detect(black_box(source.clone()), cell_width).unwrap();
                let wrapped = table.wrap(80, cell_width).unwrap();
                assert_eq!(wrapped.columns.len(), 3);
                assert_eq!(wrapped.rows.len(), count);
                assert!(wrapped.rows[0].cells[0].source_bytes.is_empty());
                assert_eq!(table.source(), source);
                black_box(wrapped);
            })
        });
    }
    let compact = compact_fixture::disk_rows();
    for count in [6, 256] {
        let source: Vec<_> = std::iter::once(compact[0].clone())
            .chain(compact[1..].iter().cycle().take(count - 1).cloned())
            .collect();
        group.bench_function(format!("compact_numeric_checked_{count}"), |b| {
            b.iter(|| {
                let table = Table::detect(black_box(source.clone()), cell_width).unwrap();
                assert_eq!(table.source(), source);
                assert!(matches!(
                    table.wrap(24, cell_width),
                    Err(automexia_ui_model::tables::WrapError::TooNarrow {
                        minimum_width: 32
                    })
                ));
                for width in [40, 80, 160] {
                    let wrapped = table.wrap(black_box(width), cell_width).unwrap();
                    assert_eq!(wrapped.columns.len(), 6);
                    assert_eq!(wrapped.rows.len(), count);
                    assert!(wrapped.width <= width);
                    let last = &wrapped.rows[count - 1].cells[5];
                    let value: String = last
                        .fragments
                        .iter()
                        .map(|fragment| &source[count - 1][fragment.bytes.clone()])
                        .collect();
                    assert_eq!(value, "/snap/example/5");
                    for row in &wrapped.rows {
                        for (column, cell) in wrapped.columns.iter().zip(&row.cells) {
                            assert!(cell
                                .fragments
                                .iter()
                                .all(|fragment| cell.leading_cells
                                    + fragment.source_cells.len()
                                    <= column.content_width));
                        }
                    }
                    black_box(wrapped);
                }
            });
        });
    }
    // Full-value layout: column priority, natural breaks and height-aware widths
    // must stay within one pane for tables of the same bounded sizes as the
    // classic wrap, and must never clip a value.
    for count in [6, 256] {
        use automexia_ui_model::tables::LayoutOptions;
        let line = |id: &str, image: &str, status: &str, ports: &str, name: &str| {
            format!("{id:<15}{image:<46}{status:<24}{ports:<52}{name}")
        };
        let source: Vec<String> =
            std::iter::once(line("ID", "IMAGE", "STATUS", "PORTS", "NAMES"))
                .chain((1..count).map(|row| {
                    line(
                        &format!("{:012x}", 0x3af0_e324_9391u64 + row as u64),
                        "registry.example.com/team/service/api:v1.2.3",
                        "Up 2 hours (healthy)",
                        "8081-8082/tcp, 127.0.0.1:9644->9644/tcp, 9092/tcp",
                        &format!("api-{row}"),
                    )
                }))
                .collect();
        group.bench_function(format!("smart_layout_checked_{count}"), |b| {
            b.iter(|| {
                let table = Table::detect(black_box(source.clone()), cell_width).unwrap();
                assert_eq!(table.source(), source);
                for width in [100, 135, 240] {
                    let layout = table
                        .layout(black_box(width), LayoutOptions::default(), cell_width)
                        .unwrap();
                    assert_eq!(layout.columns.len(), 5);
                    assert_eq!(layout.rows.len(), count);
                    assert!(layout.width <= width);
                    for row in &layout.rows {
                        assert!(
                            row.height <= automexia_ui_model::tables::MAX_CELL_LINES,
                            "width {width}"
                        );
                        for (column, cell) in layout.columns.iter().zip(&row.cells) {
                            assert!(!cell.ellipsis, "width {width}");
                            assert!(cell.fragments.iter().all(|fragment| {
                                cell.leading_cells + fragment.source_cells.len()
                                    <= column.content_width
                            }));
                        }
                    }
                    black_box(layout);
                }
            });
        });
    }
    // The same, for the case the allocation exists for: seven columns whose last
    // one is a long port list, in panes far narrower than the table.
    for count in [6, 256] {
        use automexia_ui_model::tables::LayoutOptions;
        let widths = [14, 50, 24, 13, 25, 130, 17];
        let line = |cells: [&str; 7]| {
            cells
                .iter()
                .zip(widths)
                .map(|(cell, width)| format!("{cell:<width$}"))
                .collect::<String>()
                .trim_end()
                .to_string()
        };
        let source: Vec<String> = std::iter::once(line([
            "CONTAINER ID",
            "IMAGE",
            "COMMAND",
            "CREATED",
            "STATUS",
            "PORTS",
            "NAMES",
        ]))
        .chain((1..count).map(|row| {
            line([
                &format!("{:012x}", 0x3af0_e324_9391u64 + row as u64),
                "registry.example.com/team/service/api:v1.2.3",
                "\"/entrypoint.sh redp…\"",
                "5 weeks ago",
                "Up 30 minutes (healthy)",
                "8081-8082/tcp, 127.0.0.1:9644->9644/tcp, 9092/tcp, 127.0.0.1:18081->18081/tcp, 127.0.0.1:19092->19092/tcp",
                &format!("shop-api-{row}"),
            ])
        }))
        .collect();
        group.bench_function(format!("full_layout_checked_busy_{count}"), |b| {
            b.iter(|| {
                let table = Table::detect(black_box(source.clone()), cell_width).unwrap();
                assert_eq!(table.source(), source);
                for width in [110, 150, 190] {
                    let layout = table
                        .layout(black_box(width), LayoutOptions::default(), cell_width)
                        .unwrap();
                    assert_eq!(layout.columns.len(), 7);
                    assert_eq!(layout.rows.len(), count);
                    assert!(layout.width <= width);
                    for row in &layout.rows {
                        for cell in &row.cells {
                            assert!(!cell.ellipsis, "width {width}");
                        }
                    }
                    black_box(layout);
                }
            });
        });
    }
    group.finish();
}

fn command_information(c: &mut Criterion) {
    use automexia_terminal::automexia::ui::command_info::{pack, Label, RowProjection};
    use rio_backend::sugarloaf::font::{
        constants, FontData, FontLibrary, FontLibraryData,
    };
    use rio_backend::sugarloaf::text::{DrawOpts, Text};
    use std::sync::Arc;

    let mut data = FontLibraryData::default();
    data.insert(FontData::from_static_slice(constants::FONT_CASCADIA_CODE_NF).unwrap());
    let fonts = FontLibrary {
        inner: Arc::new(parking_lot::RwLock::new(data)),
    };
    let mut text = Text::new(&fonts);
    let values = [
        "Ubuntu",
        "topic/example",
        "example-space",
        "alice",
        "ok 21ms 2026-01-01 12:00:00",
    ];
    let labels: Vec<_> = values
        .iter()
        .enumerate()
        .map(|(index, value)| Label {
            text: value,
            leading: if index == 4 { 0.0 } else { 18.0 },
            padding: 4.0,
            align_end: index == 4,
        })
        .collect();
    let options = DrawOpts {
        font_size: 14.0,
        ..DrawOpts::default()
    };
    let mut projection = RowProjection::default();
    let mut group = c.benchmark_group("command_information");
    group
        .sample_size(30)
        .warm_up_time(std::time::Duration::from_secs(1))
        .measurement_time(std::time::Duration::from_secs(2));
    for width in [120.0, 240.0, 800.0] {
        group.bench_with_input(
            criterion::BenchmarkId::new("measured_wrap_checked", width),
            &width,
            |b, &width| {
                b.iter(|| {
                    let band = pack(&labels, black_box(width), 4.0, |_, value| {
                        text.measure(value, &options)
                    })
                    .unwrap();
                    let mut ends = [0; 5];
                    for fragment in &band.fragments {
                        assert_eq!(fragment.bytes.start, ends[fragment.item]);
                        ends[fragment.item] = fragment.bytes.end;
                        assert!(fragment.x + fragment.width <= width + 0.001);
                    }
                    assert_eq!(ends, values.map(str::len));
                    projection.rebuild(24, &[(0, band.rows)]);
                    assert_eq!(projection.origin(1), band.rows);
                    black_box(band)
                })
            },
        );
    }
    let mut plain = RowProjection::default();
    plain.rebuild(48, &[]);
    group.bench_function("identity_projection_checked", |b| {
        b.iter(|| {
            assert!(!plain.rebuild(black_box(48), &[]));
            assert_eq!(plain.source_row(47), Some(47));
            black_box(&plain);
        })
    });
    group.finish();
}

fn palette_setup(c: &mut Criterion) {
    let mut group = c.benchmark_group("color_setup");
    group
        .sample_size(30)
        .warm_up_time(std::time::Duration::from_secs(1))
        .measurement_time(std::time::Duration::from_secs(2));
    group.bench_function("effective_app_palette", |b| {
        b.iter(|| {
            let colors = automexia_terminal::automexia::theme::effective_colors(
                rio_backend::config::defaults::unified_colors(),
            );
            assert_eq!(
                colors.foreground,
                [216.0 / 255.0, 222.0 / 255.0, 233.0 / 255.0, 1.0]
            );
            assert_eq!(
                colors.background.0,
                [2.0 / 255.0, 11.0 / 255.0, 22.0 / 255.0, 1.0]
            );
            black_box(colors)
        })
    });
    group.finish();
}

// AUTOMEXIA_INLINE_PIPELINE_V1
// Added to the existing benchmark target; no new benchmark binary or dependency.
fn inline_pipeline(c: &mut Criterion) {
    use automexia_terminal::automexia::inline_tables::{InlineTables, Snapshot};
    use rio_backend::{
        ansi::CursorShape,
        crosswords::{Crosswords, CrosswordsSize},
        event::{VoidListener, WindowId},
        performer::handler::Processor,
    };
    mod fixture {
        include!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../automexia-ui-model/tests/support/inline_pipeline_fixture.rs"
        ));
    }
    let output = format!("{}\r\n\r\nprompt ", fixture::pipeline_rows().join("\r\n"));
    let mut group = c.benchmark_group("inline_pipeline");
    group
        .sample_size(20)
        .warm_up_time(std::time::Duration::from_secs(1))
        .measurement_time(std::time::Duration::from_secs(2));
    for columns in [31, 80, 320] {
        let mut terminal = Crosswords::new(
            CrosswordsSize::new(columns, 64),
            CursorShape::Block,
            VoidListener {},
            WindowId::from(0),
            0,
            2000,
        );
        Processor::default().advance(&mut terminal, output.as_bytes());
        let mut ready = InlineTables::default();
        ready.refresh(Snapshot::capture(&terminal));
        assert_eq!(ready.surfaces.len(), 1);
        assert_eq!(
            ready.surfaces[0].table.column_starts(),
            fixture::PIPELINE_STARTS
        );
        group.bench_function(format!("capture/{columns}"), |b| {
            b.iter(|| black_box(Snapshot::capture(black_box(&terminal))))
        });
        group.bench_function(format!("prepare/{columns}"), |b| {
            b.iter_batched(
                || Snapshot::capture(&terminal),
                |snapshot| {
                    let mut state = InlineTables::default();
                    state.refresh(snapshot);
                    black_box(state)
                },
                criterion::BatchSize::SmallInput,
            )
        });
        group.bench_function(format!("unchanged/{columns}"), |b| {
            b.iter_batched(
                || Snapshot::capture(&terminal),
                |snapshot| black_box(ready.refresh(snapshot)),
                criterion::BatchSize::SmallInput,
            )
        });
        group.bench_function(format!("disabled/{columns}"), |b| {
            b.iter(|| black_box(Snapshot::capture_for(black_box(&terminal), false)))
        });
    }
    group.finish();
}

// Pure SSH preparation only: these benchmarks never connect to a server.
fn ssh_integration(c: &mut Criterion) {
    use automexia_ssh_integration::{self as ssh, session::RemoteDirectoryUpdate, *};
    let key = GenerationKey::new(3, 7).unwrap();
    let invocation =
        Invocation::new(vec!["-p".into(), "2222".into(), "fixture.invalid".into()])
            .unwrap();
    let mut group = c.benchmark_group("ssh_integration");
    group
        .sample_size(20)
        .warm_up_time(std::time::Duration::from_secs(1))
        .measurement_time(std::time::Duration::from_secs(2));
    group.bench_function("classify_native_arguments", |b| {
        b.iter(|| {
            let decision = black_box(&invocation).classify(true, true);
            assert!(matches!(
                decision,
                InvocationClass::Interactive {
                    destination_index: 2
                }
            ));
            black_box(decision)
        })
    });
    group.bench_function("disabled_passthrough", |b| {
        b.iter(|| {
            let mut options = Options::conservative(key);
            options.mode = Mode::Off;
            let result = plan(invocation.clone(), options).unwrap();
            assert!(matches!(&result, Decision::Passthrough { .. }));
            black_box(result)
        })
    });
    group.bench_function("denied_no_bootstrap", |b| {
        b.iter(|| {
            let mut options = Options::conservative(key);
            options.policy_denied = true;
            assert!(matches!(
                black_box(plan(invocation.clone(), options).unwrap()),
                Decision::Denied
            ));
        })
    });
    group.bench_function("bounded_bootstrap", |b| {
        b.iter(|| {
            let source =
                ssh::bootstrap::bash_interactive_candidate(black_box(key)).unwrap();
            assert!(source.len() <= MAX_BOOTSTRAP_BYTES);
            assert!(!source.contains("@@"));
            black_box(source)
        })
    });
    for (label, frame) in [
        ("accept_scoped_receipt", b"AMXSSH1|3|7|1|3".as_slice()),
        ("reject_wrong_pane", b"AMXSSH1|4|7|1|3".as_slice()),
        (
            "reject_unimplemented_capability",
            // Bit 4 now reports command status; bit 8 is still unsupported.
            b"AMXSSH1|3|7|1|8".as_slice(),
        ),
    ] {
        group.bench_function(label, |b| {
            b.iter(|| {
                let mut state = Negotiation::new(key, 0, 1000).unwrap();
                let result = state.receive(black_box(frame), 1);
                if label == "accept_scoped_receipt" {
                    assert!(matches!(result, Ok(true)));
                    assert_eq!(state.capabilities().bits(), 3);
                } else {
                    if label == "reject_unimplemented_capability" {
                        assert!(result.is_err());
                    } else {
                        assert!(matches!(result, Ok(false)));
                    }
                    assert_eq!(state.capabilities().bits(), 0);
                }
                black_box((result, state))
            })
        });
    }
    let path = format!("AMXSSHCWD1|3|7|/{}", "x".repeat(3999));
    group.bench_function("maximum_remote_path", |b| {
        b.iter(|| {
            let result = RemoteDirectoryUpdate::decode(key, black_box(&path))
                .unwrap()
                .unwrap();
            assert_eq!(result.path.as_ref().unwrap().remote_text().len(), 4000);
            black_box(result)
        })
    });
    group.bench_function("reconnect_and_close", |b| {
        b.iter(|| {
            let mut state = Negotiation::new(key, 0, 1000).unwrap();
            state.receive(b"AMXSSH1|3|7|1|3", 1).unwrap();
            state
                .reconnect(GenerationKey::new(3, 8).unwrap(), 2, 1000)
                .unwrap();
            state.close();
            assert_eq!(state.capabilities().bits(), 0);
            black_box(state)
        })
    });
    group.finish();
}

/// Periodic workspace checkpoint costs. The comparison is what every idle cycle
/// pays; the encode is what a changed pane adds on the recovery worker.
fn session_recovery_checkpoint(c: &mut Criterion) {
    use automexia_terminal::automexia::session_recovery::{
        Checkpoint, HistorySource, Node, Profile, Session, Snapshot, Tab, Window,
    };
    use rio_backend::{
        ansi::CursorShape,
        crosswords::{
            archive::{MAX_CELLS, MAX_LINES},
            Crosswords, CrosswordsSize,
        },
        event::{sync::FairMutex, VoidListener, WindowId},
        performer::handler::Processor,
    };
    use std::sync::Arc;

    const PANES: usize = 4;
    let terminals: Vec<_> = (0..PANES)
        .map(|pane| {
            let mut terminal = Crosswords::new(
                CrosswordsSize::new(120, 40),
                CursorShape::Block,
                VoidListener {},
                WindowId::from(0),
                0,
                MAX_LINES + 40,
            );
            let mut parser = Processor::default();
            for line in 0..(MAX_LINES + 100) {
                let text = format!(
                    "\x1b[3{}mpane-{pane}-line-{line:05}\x1b[0m the quick brown fox jumps over the lazy dog\r\n",
                    line % 8
                );
                parser.advance(&mut terminal, text.as_bytes());
            }
            Arc::new(FairMutex::new(terminal))
        })
        .collect();
    // Built exactly as the application builds one: a fresh source per pane,
    // stamped while the terminal lock is held.
    let checkpoint = |resolve: bool| {
        let sessions: Vec<_> = terminals
            .iter()
            .map(|terminal| {
                let guard = terminal.lock();
                let history =
                    resolve.then(|| Arc::new(guard.archive_display(MAX_CELLS / PANES)));
                let source = (!resolve)
                    .then(|| HistorySource::new(terminal.clone(), guard.content_stamp()));
                Session {
                    history,
                    source,
                    profile: Profile::Configured,
                    cwd: None,
                    disconnected: false,
                }
            })
            .collect();
        Checkpoint::from(Snapshot {
            version: 1,
            windows: vec![Window {
                width: 1000,
                height: 700,
                position: None,
                active: 0,
                tabs: vec![Tab {
                    title: None,
                    color: None,
                    root: 0,
                    focused: 0,
                    nodes: vec![Node::Pane {
                        sessions,
                        active: 0,
                    }],
                }],
            }],
        })
    };
    let mut group = c.benchmark_group("session_recovery_checkpoint");
    group
        .sample_size(20)
        .warm_up_time(std::time::Duration::from_secs(1))
        .measurement_time(std::time::Duration::from_secs(3));
    let last = checkpoint(false);
    group.bench_function("idle_cycle_four_full_panes_unchanged_check", |b| {
        b.iter(|| {
            let next = checkpoint(false);
            assert!(next == last, "an idle workspace must compare equal");
            black_box(next)
        })
    });
    let resolved = checkpoint(true);
    group.bench_function("encode_four_full_panes", |b| {
        b.iter(|| {
            let bytes = resolved.encode().unwrap();
            assert!(bytes.len() > 1_000_000);
            black_box(bytes)
        })
    });
    group.finish();
}

/// General output structure engine over a screen of logical rows, padded to the
/// terminal width exactly as the classification pass hands them over.
fn output_structure(c: &mut Criterion) {
    use automexia_ui_model::output_structure::{
        Analyzer, FieldRole, MAX_FIELDS_PER_ROW, MAX_ROWS,
    };

    const FIXTURES: &str = "../../automexia-ui-model/tests/fixtures/output_structure";
    macro_rules! corpus {
        ($name:literal) => {
            include_str!(concat!(
                "../../../automexia-ui-model/tests/fixtures/output_structure/",
                $name,
                ".txt"
            ))
        };
    }
    let _ = FIXTURES;
    let screen = |sources: &[&str], rows: usize, columns: usize| -> Vec<String> {
        sources
            .iter()
            .flat_map(|source| source.lines())
            .cycle()
            .take(rows)
            .map(|line| {
                let mut row = line.to_owned();
                let width = row.chars().count();
                row.push_str(&" ".repeat(columns.saturating_sub(width)));
                row
            })
            .collect()
    };
    let analyze = |analyzer: &mut Analyzer, rows: &[String]| {
        analyzer.clear();
        for row in rows {
            analyzer.push_row(black_box(row));
        }
        analyzer.finish();
        (0..rows.len())
            .map(|index| analyzer.fields(index).len())
            .sum::<usize>()
    };

    let mut group = c.benchmark_group("output_structure");
    let corpora: [(&str, Vec<String>, bool); 18] = [
        ("package_manager", screen(&[corpus!("apt")], 50, 120), true),
        ("logs", screen(&[corpus!("logs")], 50, 120), true),
        ("prose", screen(&[corpus!("prose")], 50, 120), false),
        ("data_formats", screen(&[corpus!("data")], 50, 120), true),
        ("vcs_status", screen(&[corpus!("vcs")], 50, 120), true),
        ("tables", screen(&[corpus!("tables")], 50, 120), true),
        (
            "diagnostics",
            screen(&[corpus!("diagnostics")], 50, 120),
            true,
        ),
        ("plans", screen(&[corpus!("plans")], 50, 120), true),
        ("http_network", screen(&[corpus!("http")], 50, 120), true),
        ("sql_tables", screen(&[corpus!("sql")], 50, 120), true),
        ("system_tables", screen(&[corpus!("system")], 50, 120), true),
        ("listings", screen(&[corpus!("listings")], 50, 120), true),
        (
            "test_build_results",
            screen(&[corpus!("results")], 50, 120),
            true,
        ),
        (
            "traces_exit_states",
            screen(&[corpus!("traces")], 50, 120),
            true,
        ),
        (
            "progress_status",
            screen(&[corpus!("progress")], 50, 120),
            true,
        ),
        (
            "interactive_prompts",
            screen(&[corpus!("prompts"), corpus!("credentials")], 50, 120),
            true,
        ),
        (
            "mixed",
            screen(
                &[
                    corpus!("apt"),
                    corpus!("cargo"),
                    corpus!("docker"),
                    corpus!("git"),
                    corpus!("git_diff"),
                    corpus!("logs"),
                    corpus!("help"),
                ],
                50,
                120,
            ),
            true,
        ),
        (
            "mixed_maximum_viewport",
            screen(
                &[corpus!("apt"), corpus!("cargo"), corpus!("logs")],
                MAX_ROWS,
                200,
            ),
            true,
        ),
    ];
    for (name, rows, expects_fields) in &corpora {
        let mut analyzer = Analyzer::new();
        // Correctness first: a fast path that finds nothing is not a result.
        let found = analyze(&mut analyzer, rows);
        assert_eq!(found > 0, *expects_fields, "{name}: {found} fields");
        group.bench_function(format!("analyze_screen/{name}"), |b| {
            b.iter(|| black_box(analyze(&mut analyzer, rows)))
        });
    }

    // Hostile rows stay inside their budgets whatever they contain.
    let numbers = (0..4000)
        .map(|n| n.to_string())
        .collect::<Vec<_>>()
        .join(" ");
    let oversized = format!("{} 2707 kB", "x".repeat(40 * 1024));
    let control = format!("{}\x1b[31m 2707 kB", "word ".repeat(200));
    let pathological = [numbers, oversized, control];
    let mut analyzer = Analyzer::new();
    for row in &pathological {
        analyzer.clear();
        analyzer.push_row(row);
        analyzer.finish();
        assert!(analyzer.fields(0).len() <= MAX_FIELDS_PER_ROW);
    }
    group.bench_function("analyze_row/hostile_bounded", |b| {
        b.iter(|| {
            let mut fields = 0;
            for row in &pathological {
                analyzer.clear();
                analyzer.push_row(black_box(row));
                analyzer.finish();
                fields += analyzer.fields(0).len();
            }
            black_box(fields)
        })
    });
    // The common idle case: a screen of blank rows.
    let blank = vec![" ".repeat(200); 50];
    group.bench_function("analyze_screen/blank_rows", |b| {
        b.iter(|| black_box(analyze(&mut analyzer, &blank)))
    });
    assert_eq!(analyze(&mut analyzer, &blank), 0);
    let _ = FieldRole::Muted;
    group.finish();
}
