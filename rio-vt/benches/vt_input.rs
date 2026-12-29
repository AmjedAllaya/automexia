// VT input throughput: where the bytes go when a program floods the
// terminal. Separates the SIMD plain-text path from escape-dense input so
// regressions in either show up on their own.

use criterion::{criterion_group, criterion_main, Criterion, Throughput};

use rio_vt::ansi::CursorShape;
use rio_vt::crosswords::grid::row::Row;
use rio_vt::crosswords::grid::Scroll;
use rio_vt::crosswords::pos::{Column, Line, Pos, Side};
use rio_vt::crosswords::square::{Extras, Square};
use rio_vt::crosswords::style::Style;
use rio_vt::crosswords::{Crosswords, CrosswordsSize};
use rio_vt::event::{PasteRequest, TerminalDamage, VoidListener, WindowId};
use rio_vt::performer::handler::Processor;
use rio_vt::selection::{Anchor, Selection, SelectionMotion, SelectionType};

const COLS: usize = 120;
const ROWS: usize = 40;

fn term() -> Crosswords<VoidListener> {
    Crosswords::new(
        CrosswordsSize::new(COLS, ROWS),
        CursorShape::Block,
        VoidListener {},
        WindowId::from(0),
        0,
        2000,
    )
}

fn plain(total: usize) -> Vec<u8> {
    let line =
        "the quick brown fox jumps over the lazy dog 0123456789 lorem ipsum dolor sit amet\r\n";
    line.repeat(total / line.len() + 1).into_bytes()
}

/// The benchmark suite's ANSI mix: 256-color pairs, truecolor bold,
/// italic/underline toggles, resets between every word.
fn ansi_mixed(total: usize) -> Vec<u8> {
    let mut line = String::new();
    for i in 0..10 {
        line += &format!(
            "\x1b[38;5;{}m\x1b[48;5;{}mword{i}\x1b[0m ",
            (i * 37) % 256,
            (i * 53 + 8) % 256
        );
        line += &format!(
            "\x1b[1;38;2;{};{};{}mbold\x1b[0m ",
            (i * 31) % 256,
            (i * 67) % 256,
            (i * 13) % 256
        );
        line += if i % 2 == 1 {
            "\x1b[3mital\x1b[0m "
        } else {
            "\x1b[4munder\x1b[0m "
        };
    }
    line += "\r\n";
    line.repeat(total / line.len() + 1).into_bytes()
}

fn semantic_result_stream(commands: usize, verified_status: bool) -> Vec<u8> {
    let mut stream = String::with_capacity(commands.saturating_mul(96));
    for generation in 1..=commands {
        if verified_status {
            stream.push_str(&format!(
                "\x1b]133;A;aid={generation}\x07> \x1b]133;B\x07echo {generation}\r\n\
                 \x1b]133;C\x07result-{generation}\r\n\x1b]133;D;0\x07"
            ));
        } else {
            stream.push_str(&format!(
                "\x1b]133;A\x07> \x1b]133;B\x07dir\r\nresult-{generation}\r\n\x1b]133;D\x07"
            ));
        }
    }
    stream.into_bytes()
}

fn semantic_result_term() -> Crosswords<VoidListener> {
    Crosswords::new(
        CrosswordsSize::new(COLS, ROWS),
        CursorShape::Block,
        VoidListener {},
        WindowId::from(0),
        0,
        4_000,
    )
}

fn semantic_overflow_result_stream(output_rows: usize) -> Vec<u8> {
    let mut stream = String::with_capacity(output_rows.saturating_mul(24));
    stream.push_str("\x1b]133;A;aid=1\x07> \x1b]133;B\x07overflow\r\n\x1b]133;C\x07");
    for row in 0..output_rows {
        stream.push_str(&format!("overflow-result-{row}\r\n"));
    }
    stream.push_str("\x1b]133;D;0\x07\x1b]133;A;aid=2\x07> ");
    stream.into_bytes()
}

/// Same word rhythm, only two styles alternating: isolates SGR parse and
/// dispatch cost from style-table churn.
fn ansi_two_styles(total: usize) -> Vec<u8> {
    let mut line = String::new();
    for i in 0..30 {
        line += if i % 2 == 0 {
            "\x1b[31mword\x1b[0m "
        } else {
            "\x1b[44mword\x1b[0m "
        };
    }
    line += "\r\n";
    line.repeat(total / line.len() + 1).into_bytes()
}

/// Escape density without SGR payloads: bare reset sequences between
/// words, measuring the state-machine and dispatch floor.
fn ansi_bare_csi(total: usize) -> Vec<u8> {
    let mut line = String::new();
    for _ in 0..30 {
        line += "\x1b[mword ";
    }
    line += "\r\n";
    line.repeat(total / line.len() + 1).into_bytes()
}

/// A scrolling region edited the way full-screen programs edit one: lines
/// inserted, deleted and scrolled inside it, with the cursor moved by relative
/// and column-absolute moves between them. Measures the commands that end soft
/// wraps and stop at margins.
fn region_edit(total: usize) -> Vec<u8> {
    let unit = "\x1b[5;30r\x1b[10;1H\x1b[L\x1b[2M\x1b[3A\x1b[2B\x1b[5G\x1b[S\x1b[T\x1b[E\x1b[F\x1b[3e text\r\n";
    unit.repeat(total / unit.len() + 1).into_bytes()
}

/// A full-screen program's redraw: the cursor hidden while the rows are
/// painted, then shown again with the style the program wants. Measures the
/// cursor visibility and style changes, which damage the cursor row.
fn cursor_appearance(total: usize) -> Vec<u8> {
    let unit = "\x1b[?25l\x1b[3;1Hstatus line text\x1b[6 q\x1b[4;1Hmore text\x1b[?12l\x1b[?25h\x1b[2 q\x1b[?12h\r\n";
    unit.repeat(total / unit.len() + 1).into_bytes()
}

/// A scroll region moved down with reverse index, as pagers and editors do,
/// with text written into it.
fn region_reverse_index(total: usize) -> Vec<u8> {
    let unit = "\x1b[5;30r\x1b[5;1H\x1bM\x1bM\x1bM text in the region\x1b[20;1H\x1bM\r\n";
    unit.repeat(total / unit.len() + 1).into_bytes()
}

/// Stacked combining marks and tabs: the paths that write a cell's extras or a
/// tab character, with the cursor moving or standing still.
fn marks_and_tabs(total: usize) -> Vec<u8> {
    let unit =
        "e\u{301}\u{323}\u{302} a\u{301}\u{323} \tword\tmore\t\t\t\t\t\t\t\t\t\r\n";
    unit.repeat(total / unit.len() + 1).into_bytes()
}

/// Sink that counts instead of mutating a grid: parser cost in isolation.
#[derive(Default)]
struct NoopPerform {
    printed: u64,
    csis: u64,
}

impl rio_vt::performer::parser::Perform for NoopPerform {
    fn print_codepoints(&mut self, codepoints: &[u32]) {
        self.printed += codepoints.len() as u64;
    }
    fn csi_dispatch(
        &mut self,
        _params: &rio_vt::performer::parser::Params,
        _intermediates: &[u8],
        _ignore: bool,
        _action: char,
    ) {
        self.csis += 1;
    }
}

/// Character/control counts are an independent oracle for the benchmark
/// fixture. The production Processor still performs framing and dispatch.
#[derive(Default)]
struct FragmentedInputSink {
    printed: usize,
    checksum: u64,
    linefeeds: usize,
    carriage_returns: usize,
}

impl rio_vt::performer::handler::Handler for FragmentedInputSink {
    fn input(&mut self, character: char) {
        self.printed += 1;
        self.checksum += character as u64;
    }

    fn linefeed(&mut self) {
        self.linefeeds += 1;
    }

    fn carriage_return(&mut self) {
        self.carriage_returns += 1;
    }
}

fn clipboard_paste_preparation(c: &mut Criterion) {
    let ordinary = "echo ready".to_owned();
    let mixed_line = "\x1b\techo '日本語🦀'\r\n\rnext\x04\n";
    let expected_line = "\techo '日本語🦀'\n\nnext\n";
    let lf = expected_line.repeat(12);
    let near_limit_repeats = PasteRequest::MAX_BYTES / mixed_line.len();
    let cases = [
        ("single_line", ordinary.clone(), Some(ordinary)),
        ("multiline_lf", lf.clone(), Some(lf)),
        (
            "multiline_mixed_endings",
            mixed_line.repeat(12),
            Some(expected_line.repeat(12)),
        ),
        (
            "near_limit",
            mixed_line.repeat(near_limit_repeats),
            Some(expected_line.repeat(near_limit_repeats)),
        ),
        ("oversized", "x".repeat(PasteRequest::MAX_BYTES + 1), None),
    ];
    let mut group = c.benchmark_group("vt_input_clipboard_paste_preparation");
    for (name, input, expected) in &cases {
        let actual = PasteRequest::from_clipboard(input.clone());
        assert_eq!(actual.as_ref().map(PasteRequest::text), expected.as_deref());
        let batch_size = if input.len() >= PasteRequest::MAX_BYTES / 2 {
            criterion::BatchSize::NumIterations(4)
        } else {
            criterion::BatchSize::SmallInput
        };
        group.bench_function(*name, |b| {
            b.iter_batched(
                || input.clone(),
                |input| std::hint::black_box(PasteRequest::from_clipboard(input)),
                batch_size,
            );
        });
    }
    group.finish();
}

fn fragmented_utf8(c: &mut Criterion) {
    const REPETITIONS: usize = 4096;
    let bytes = "\x1b[31méあ🚀Z\x1b[0m\r\n".repeat(REPETITIONS).into_bytes();
    let run = |bytewise: bool| {
        let mut processor = Processor::default();
        let mut sink = FragmentedInputSink::default();
        if bytewise {
            for byte in &bytes {
                processor.advance(&mut sink, std::slice::from_ref(byte));
            }
        } else {
            processor.advance(&mut sink, &bytes);
        }
        sink
    };
    // All expected values come from the fixed fixture, not a parser baseline.
    for bytewise in [false, true] {
        let sink = run(bytewise);
        assert_eq!(sink.printed, 4 * REPETITIONS);
        assert_eq!(sink.checksum, 141_317 * REPETITIONS as u64);
        assert_eq!(sink.linefeeds, REPETITIONS);
        assert_eq!(sink.carriage_returns, REPETITIONS);
    }

    let mut group = c.benchmark_group("fragmented_utf8");
    group.sample_size(30);
    group.warm_up_time(std::time::Duration::from_secs(1));
    group.measurement_time(std::time::Duration::from_secs(2));
    group.throughput(Throughput::Bytes(bytes.len() as u64));
    for (name, bytewise) in [("processor_whole", false), ("processor_bytewise", true)] {
        group.bench_function(name, |b| {
            b.iter(|| std::hint::black_box(run(bytewise)));
        });
    }
    group.finish();
}

/// Counts what a DCS handler is given: the bytes of every string and how many
/// strings were opened and closed.
#[derive(Default)]
struct DcsCounter {
    hooks: u64,
    bytes: u64,
    unhooks: u64,
}

impl rio_vt::performer::parser::Perform for DcsCounter {
    fn hook(
        &mut self,
        _params: &rio_vt::performer::parser::Params,
        _intermediates: &[u8],
        _ignore: bool,
        _action: char,
    ) {
        self.hooks += 1;
    }

    fn put(&mut self, _byte: u8) {
        self.bytes += 1;
    }

    fn put_slice(&mut self, bytes: &[u8]) {
        self.bytes += bytes.len() as u64;
    }

    fn unhook(&mut self) {
        self.unhooks += 1;
    }
}

/// DCS strings in the two shapes programs send: sixel-like ASCII data, and the
/// same size of text with UTF-8 in it, as a tmux control-mode `%output` line
/// carries. The parser must hand every payload byte to the handler.
fn dcs_passthrough(c: &mut Criterion) {
    const STRINGS: usize = 1024;
    const PAYLOAD: usize = 4096;
    let build = |unit: &str| {
        let payload = unit.repeat(PAYLOAD / unit.len() + 1).into_bytes();
        let payload = &payload[..PAYLOAD];
        let mut bytes = Vec::with_capacity(STRINGS * (PAYLOAD + 16));
        for _ in 0..STRINGS {
            bytes.extend_from_slice(b"\x1bP0;1q");
            bytes.extend_from_slice(payload);
            bytes.extend_from_slice(b"\x1b\\");
        }
        bytes
    };
    let cases = [
        ("ascii", build("#0;2;0;0;0#1~~@@vv@@~~$#2??}}GG}}??-")),
        (
            "utf8",
            build("%output %1 caf\u{e9} \u{65e5}\u{672c}\u{8a9e} \u{2713}\\012\r\n"),
        ),
    ];

    let mut group = c.benchmark_group("dcs_passthrough");
    group.sample_size(30);
    for (name, bytes) in &cases {
        // The oracle is the fixture: every string opens once, closes once, and
        // delivers exactly its payload.
        let mut counter = DcsCounter::default();
        rio_vt::performer::parser::Parser::new().advance(&mut counter, bytes);
        assert_eq!(counter.hooks, STRINGS as u64, "{name}");
        assert_eq!(counter.unhooks, STRINGS as u64, "{name}");
        assert_eq!(counter.bytes, (STRINGS * PAYLOAD) as u64, "{name}");

        group.throughput(Throughput::Bytes(bytes.len() as u64));
        group.bench_function(*name, |b| {
            b.iter_batched(
                || {
                    (
                        rio_vt::performer::parser::Parser::new(),
                        DcsCounter::default(),
                    )
                },
                |(mut parser, mut sink)| {
                    parser.advance(&mut sink, bytes);
                    sink
                },
                criterion::BatchSize::LargeInput,
            );
        });
    }
    group.finish();
}

fn bench(c: &mut Criterion) {
    c.bench_function("processor_default_lazy_control_buffers", |b| {
        b.iter(Processor::default);
    });

    const BYTES: usize = 4 * 1024 * 1024;
    let cases: [(&str, Vec<u8>); 8] = [
        ("plain", plain(BYTES)),
        ("ansi_mixed", ansi_mixed(BYTES)),
        ("ansi_two_styles", ansi_two_styles(BYTES)),
        ("ansi_bare_csi", ansi_bare_csi(BYTES)),
        ("region_edit", region_edit(BYTES)),
        ("cursor_appearance", cursor_appearance(BYTES)),
        ("region_reverse_index", region_reverse_index(BYTES)),
        ("marks_and_tabs", marks_and_tabs(BYTES)),
    ];

    let mut group = c.benchmark_group("vt_input");
    group.sample_size(20);
    for (name, bytes) in &cases {
        group.throughput(Throughput::Bytes(bytes.len() as u64));
        group.bench_function(*name, |b| {
            b.iter_batched(
                || (term(), Processor::default()),
                |(mut crosswords, mut processor)| {
                    processor.advance(&mut crosswords, bytes);
                    crosswords
                },
                criterion::BatchSize::LargeInput,
            );
        });
        // Parser in isolation: the gap to the full path above is the
        // handler + grid cost.
        group.bench_function(format!("{name}_parser_only"), |b| {
            b.iter_batched(
                || {
                    (
                        rio_vt::performer::parser::Parser::new(),
                        NoopPerform::default(),
                    )
                },
                |(mut parser, mut sink)| {
                    parser.advance(&mut sink, bytes);
                    sink
                },
                criterion::BatchSize::LargeInput,
            );
        });
    }
    group.finish();

    // Common interactive fast path: local UI actions and cursor motion reuse
    // the already-materialized terminal snapshot when no grid row changed.
    let mut crosswords = term();
    let mut processor = Processor::default();
    processor.advance(&mut crosswords, &ansi_mixed(64 * 1024));
    let mut rows: Vec<Row<Square>> = Vec::new();
    let mut styles: Vec<Style> = Vec::new();
    let mut extras = rustc_hash::FxHashMap::<u16, Extras>::default();
    crosswords.snapshot_visible(
        &TerminalDamage::Full,
        COLS,
        &mut rows,
        &mut styles,
        &mut extras,
    );
    c.bench_function("snapshot_visible_noop", |b| {
        b.iter(|| {
            crosswords.snapshot_visible(
                &TerminalDamage::Noop,
                COLS,
                &mut rows,
                &mut styles,
                &mut extras,
            )
        });
    });

    c.bench_function("row_rebuild_full_snapshot", |b| {
        b.iter(|| {
            crosswords.snapshot_visible(
                &TerminalDamage::Full,
                COLS,
                &mut rows,
                &mut styles,
                &mut extras,
            )
        });
    });

    // Worst-case interactive word extension: a full 4K-cell identifier.
    // This stays allocation-free and bounds work to the terminal grid.
    const SELECTION_COLUMNS: usize = 4096;
    let mut selection_terminal = Crosswords::new(
        CrosswordsSize::new(SELECTION_COLUMNS, 1),
        CursorShape::Block,
        VoidListener {},
        WindowId::from(0),
        0,
        0,
    );
    for column in 0..SELECTION_COLUMNS {
        selection_terminal.grid[Line(0)][Column(column)].set_c('x');
    }
    let selection_start = Anchor::new(Pos::new(Line(0), Column(0)), Side::Left);
    c.bench_function("keyboard_selection_word_motion_4k", |b| {
        b.iter(|| {
            std::hint::black_box(
                selection_terminal
                    .selection_motion_target(selection_start, SelectionMotion::WordRight),
            )
        })
    });

    // Adversarial but realistic retained history: finding the previous word
    // through 1,000 blank 120-column rows remains allocation-free.
    const HISTORY_COLUMNS: usize = 120;
    const HISTORY_SCREEN_ROWS: usize = 40;
    const HISTORY_ROWS: usize = 1_000;
    let mut history_terminal = Crosswords::new(
        CrosswordsSize::new(HISTORY_COLUMNS, HISTORY_SCREEN_ROWS),
        CursorShape::Block,
        VoidListener {},
        WindowId::from(0),
        0,
        HISTORY_ROWS,
    );
    history_terminal
        .grid
        .scroll_up(&(Line(0)..Line(HISTORY_SCREEN_ROWS as i32)), HISTORY_ROWS);
    let history_end = Anchor::new(
        Pos::new(
            Line((HISTORY_SCREEN_ROWS - 1) as i32),
            Column(HISTORY_COLUMNS - 1),
        ),
        Side::Right,
    );
    c.bench_function("keyboard_selection_word_motion_120k_scrollback", |b| {
        b.iter(|| {
            std::hint::black_box(
                history_terminal
                    .selection_motion_target(history_end, SelectionMotion::WordLeft),
            )
        })
    });
    // Prompt/path layout is VT reflow, not renderer state. Alternate between
    // a narrow and a wide grid so the benchmark includes both wrap and unwrap
    // of the same semantic prompt without shell or GPU noise.
    let prompt_path =
        "/workspace/équipe-🚀/platform/kubernetes/production/automexia-terminal";
    let prompt_stream = format!(
        "\x1b]1337;SetUserVar=automexia_prompt_active=MQ==\x07\
         \x1b]133;A;aid=701\x07 \r\n\
         \x1b]133;P;k=c;aid=701\x07{prompt_path}\r\n\
         \x1b]133;P;k=c;aid=701\x07λ \x1b]133;B\x07cargo test"
    );
    let mut prompt_terminal = Crosswords::new(
        CrosswordsSize::new(160, 24),
        CursorShape::Block,
        VoidListener {},
        WindowId::from(0),
        0,
        20_000,
    );
    let mut prompt_processor = Processor::default();
    prompt_processor.advance(&mut prompt_terminal, prompt_stream.as_bytes());
    let mut narrow = true;
    c.bench_function("prompt_layout_resize_reflow", |b| {
        b.iter(|| {
            let columns = if narrow { 24 } else { 240 };
            narrow = !narrow;
            prompt_terminal.resize(CrosswordsSize::new(columns, 40));
            std::hint::black_box(&prompt_terminal);
        })
    });

    // Reflow of a deep scrollback of wrapped lines, with the cursor on a short
    // prompt row and blank rows under it: the shrink wraps every long line, the
    // grow joins them back, and the rows under the cursor take part of the wrap.
    let mut wrapped_terminal = Crosswords::new(
        CrosswordsSize::new(120, 30),
        CursorShape::Block,
        VoidListener {},
        WindowId::from(0),
        0,
        20_000,
    );
    let mut wrapped_processor = Processor::default();
    let wrapped_line = format!("{}\r\n", "wrapped output ".repeat(10));
    wrapped_processor
        .advance(&mut wrapped_terminal, wrapped_line.repeat(5_000).as_bytes());
    wrapped_processor.advance(&mut wrapped_terminal, b"$ \x1b[3A");
    let mut wrapped_narrow = true;
    c.bench_function("reflow_wrapped_scrollback_5000_lines", |b| {
        b.iter(|| {
            let columns = if wrapped_narrow { 80 } else { 120 };
            wrapped_narrow = !wrapped_narrow;
            wrapped_terminal.resize(CrosswordsSize::new(columns, 30));
            std::hint::black_box(&wrapped_terminal);
        })
    });

    // Shell history navigation is a clear-and-repaint workload. Keep a deep
    // scrollback behind the active semantic prompt so this benchmark catches
    // accidental O(scrollback) work in Up Arrow/Ctrl+R handling.
    let mut history_terminal = Crosswords::new(
        CrosswordsSize::new(COLS, ROWS),
        CursorShape::Block,
        VoidListener {},
        WindowId::from(0),
        0,
        20_000,
    );
    let mut history_processor = Processor::default();
    let history = "historical command output\r\n".repeat(15_000);
    history_processor.advance(&mut history_terminal, history.as_bytes());
    history_processor.advance(
        &mut history_terminal,
        b"\x1b]133;A;aid=501\x07 \r\n\x1b]133;P;k=c;aid=501\x07/workspace\r\n\x1b]133;P;k=c;aid=501\x07lambda \x1b]133;B\x07",
    );
    c.bench_function("history_navigation_repaint_deep_scrollback", |b| {
        b.iter(|| {
            history_processor.advance(
                &mut history_terminal,
                b"\r\x1b[2Klambda cargo test -p rio-vt",
            )
        });
    });

    // Command jumps are user-triggered and bounded by the configured
    // scrollback ring. Alternate between two distant OSC 133 prompt marks so
    // both directions exercise the worst retained-history scan without any
    // PTY, shell, renderer, or allocation work in the timed loop.
    let mut command_jump_terminal = Crosswords::new(
        CrosswordsSize::new(COLS, ROWS),
        CursorShape::Block,
        VoidListener {},
        WindowId::from(0),
        0,
        20_000,
    );
    let mut command_jump_processor = Processor::default();
    command_jump_processor.advance(
        &mut command_jump_terminal,
        b"\x1b]133;A;aid=1\x07> \x1b]133;B\x07old-command\r\n\x1b]133;C\x07",
    );
    let command_jump_history = "retained command output\r\n".repeat(15_000);
    command_jump_processor
        .advance(&mut command_jump_terminal, command_jump_history.as_bytes());
    command_jump_processor.advance(
        &mut command_jump_terminal,
        b"\x1b]133;D;0\x07\x1b]133;A;aid=2\x07> \x1b]133;B\x07current-command",
    );
    c.bench_function("command_prompt_jump_15000_rows", |b| {
        b.iter(|| {
            assert!(command_jump_terminal.scroll_to_prompt(false));
            assert!(command_jump_terminal.scroll_to_prompt(true));
            std::hint::black_box(command_jump_terminal.display_offset());
        })
    });
    // Completion decoration is fed by bounded OSC 133 row metadata. Measure
    // both the fully timed/status-bearing lifecycle and CMD's boundary-only
    // lifecycle so compatibility cannot make the PTY output path unbounded.
    const RESULT_COMMANDS: usize = 256;
    let verified_results = semantic_result_stream(RESULT_COMMANDS, true);
    let boundary_only_results = semantic_result_stream(RESULT_COMMANDS, false);
    let mut result_group = c.benchmark_group("command_result_lifecycle");
    result_group.sample_size(20);
    result_group.throughput(Throughput::Elements(RESULT_COMMANDS as u64));
    for (name, bytes) in [
        ("verified_status", &verified_results),
        ("boundary_only", &boundary_only_results),
    ] {
        result_group.bench_function(name, |b| {
            b.iter_batched(
                || (semantic_result_term(), Processor::default()),
                |(mut crosswords, mut processor)| {
                    processor.advance(&mut crosswords, bytes);
                    std::hint::black_box(crosswords)
                },
                criterion::BatchSize::SmallInput,
            )
        });
    }
    result_group.finish();

    let overflow_result = semantic_overflow_result_stream(512);
    let mut overflow_group = c.benchmark_group("command_result_viewport_overflow");
    overflow_group.sample_size(20);
    overflow_group.throughput(Throughput::Bytes(overflow_result.len() as u64));
    overflow_group.bench_function("512_output_rows", |b| {
        b.iter_batched(
            || (semantic_result_term(), Processor::default()),
            |(mut crosswords, mut processor)| {
                processor.advance(&mut crosswords, &overflow_result);
                std::hint::black_box(crosswords)
            },
            criterion::BatchSize::SmallInput,
        )
    });
    overflow_group.finish();

    // This interaction reproduces the state path behind completion badges
    // after a window resize: reflow retained command metadata, jump to a
    // neighbouring prompt in each direction, then publish the visible rows.
    // Keep the renderer out of the VT benchmark while still measuring every
    // terminal-owned operation that feeds its bounded projection.
    let mut resize_navigation_terminal = semantic_result_term();
    let mut resize_navigation_processor = Processor::default();
    resize_navigation_processor.advance(
        &mut resize_navigation_terminal,
        &semantic_result_stream(256, true),
    );
    let mut narrow = true;
    c.bench_function("command_result_resize_navigation_256", |b| {
        let mut visible_rows = Vec::new();
        let mut styles = Vec::new();
        let mut extras = rustc_hash::FxHashMap::default();
        b.iter(|| {
            let columns = if narrow { 23 } else { COLS };
            narrow = !narrow;
            resize_navigation_terminal.resize(CrosswordsSize::new(columns, ROWS));
            resize_navigation_terminal.scroll_display(Scroll::Bottom);
            assert!(resize_navigation_terminal.scroll_to_prompt(false));
            assert!(resize_navigation_terminal.scroll_to_prompt(true));
            resize_navigation_terminal.snapshot_visible(
                &TerminalDamage::Full,
                resize_navigation_terminal.columns(),
                &mut visible_rows,
                &mut styles,
                &mut extras,
            );
            std::hint::black_box(&visible_rows);
        })
    });

    // Measure reflow, retained selection serialization, scrolling and the
    // renderer-facing snapshot together. Setup is outside the timed path;
    // the history cap exceeds both layouts so eviction cannot hide work.
    let selected_text = "retained output with spaces and Unicode 界e\u{301}";
    for (label, selected, scrolled) in [
        ("unselected", false, false),
        ("selected", true, false),
        ("scrolled", false, true),
    ] {
        let mut terminal = Crosswords::new(
            CrosswordsSize::new(180, 40),
            CursorShape::Block,
            VoidListener {},
            WindowId::from(0),
            0,
            60_000,
        );
        let mut processor = Processor::default();
        let line = format!("{}\r\n", "bounded history ".repeat(9));
        for _ in 0..10_000 {
            processor.advance(&mut terminal, line.as_bytes());
        }
        let start = terminal.grid.cursor.pos;
        processor.advance(&mut terminal, selected_text.as_bytes());
        if selected {
            let mut selection = Selection::new(SelectionType::Simple, start, Side::Left);
            let end = Pos::new(
                terminal.grid.cursor.pos.row,
                terminal.grid.cursor.pos.col - 1,
            );
            selection.update(end, Side::Right);
            terminal.selection = Some(selection);
        }
        let mut narrow = true;
        if scrolled {
            terminal.scroll_display(Scroll::Delta(5_000));
        }
        let mut visible_rows = Vec::new();
        let mut styles = Vec::new();
        let mut extras = rustc_hash::FxHashMap::default();
        c.bench_function(
            &format!("selection_resize_copy_snapshot_10k_{label}"),
            |b| {
                b.iter(|| {
                    terminal
                        .resize(CrosswordsSize::new(if narrow { 40 } else { 180 }, 40));
                    narrow = !narrow;
                    if !scrolled {
                        terminal.scroll_display(Scroll::Top);
                        terminal.scroll_display(Scroll::Bottom);
                    }
                    assert_eq!(
                        terminal.selection_to_string().as_deref(),
                        selected.then_some(selected_text)
                    );
                    terminal.snapshot_visible(
                        &TerminalDamage::Full,
                        terminal.columns(),
                        &mut visible_rows,
                        &mut styles,
                        &mut extras,
                    );
                    std::hint::black_box(&visible_rows);
                });
            },
        );
    }
}

fn grid_resize(c: &mut Criterion) {
    // Reuse one bounded terminal across cycles so growing history or retaining
    // seam padding cannot hide behind fresh setup on every measured iteration.
    for policy in [
        rio_vt::crosswords::ResizePolicy::Reflow,
        rio_vt::crosswords::ResizePolicy::Conpty,
    ] {
        let mut terminal = term();
        terminal.set_resize_policy(policy);
        let mut parser = Processor::default();
        parser.advance(&mut terminal, &plain(16_384));
        let mut rows = Vec::new();
        let mut styles = Vec::new();
        let mut extras = rustc_hash::FxHashMap::default();
        let mut narrow = false;
        c.bench_function(&format!("grid_resize_snapshot_{policy:?}"), |b| {
            b.iter(|| {
                narrow = !narrow;
                let (cols, lines) = if narrow { (16, 10) } else { (146, 28) };
                terminal.resize(CrosswordsSize::new(cols, lines));
                terminal.snapshot_visible(
                    &TerminalDamage::Full,
                    cols,
                    &mut rows,
                    &mut styles,
                    &mut extras,
                );
                std::hint::black_box(&rows);
            })
        });
    }
}

fn unix_prompt_startup_resize(c: &mut Criterion) {
    use criterion::BatchSize;
    use rio_vt::crosswords::grid::row::SemanticPrompt;

    let coalesced = b"\x1b]133;A;aid=1\x07\x1b]133;P;k=c;aid=1\x07\
                      \x1b[2;1HC:\\fixture\r\n\x1b]133;P;k=c;aid=1\x07> \x1b]133;B\x07";
    let fish = b"\x1b]1337;SetUserVar=automexia_shell_name=ZmlzaA==\x07\
                 \x1b]133;A;aid=1\x07 \r\n\x1b]133;P;k=c;aid=1\x07\x1b]133;B\x07\
                 \x1b]133;A;click_events=1\x1b\\fixture> \x1b]133;B\x1b\\";
    for (name, stream, conpty) in [
        (
            "conpty_prompt_passthrough_snapshot",
            coalesced.as_slice(),
            true,
        ),
        (
            "fish_prompt_native_markers_snapshot",
            fish.as_slice(),
            false,
        ),
    ] {
        c.bench_function(name, |b| {
            b.iter_batched(
                || {
                    let mut terminal = term();
                    if conpty {
                        terminal
                            .set_resize_policy(rio_vt::crosswords::ResizePolicy::Conpty);
                    }
                    (terminal, Processor::default())
                },
                |(mut terminal, mut parser)| {
                    for fragment in stream.chunks(7) {
                        parser.advance(&mut terminal, fragment);
                    }
                    let mut rows = Vec::new();
                    let mut styles = Vec::new();
                    let mut extras = rustc_hash::FxHashMap::default();
                    terminal.snapshot_visible(
                        &TerminalDamage::Full,
                        COLS,
                        &mut rows,
                        &mut styles,
                        &mut extras,
                    );
                    assert_eq!(
                        rows.iter()
                            .filter(|row| row.semantic_prompt == SemanticPrompt::Prompt)
                            .count(),
                        1
                    );
                    std::hint::black_box(rows);
                },
                BatchSize::SmallInput,
            )
        });
    }
    let path = "/tmp/example/terminal/project/workspace";
    let prefix = format!(
        "\x1b[1m\x1b[7m%\x1b[0m{}\r \r\
         \x1b]7;file://localhost{path}\x07\x1b]133;A;aid=1\x07 \r\n\
         \x1b]133;P;k=c;aid=1\x07{path}\r",
        " ".repeat(COLS - 1)
    );
    let tail = "\n\x1b]133;P;k=c;aid=1\x07\r\x1b[Jλ \x1b]133;B\x07";
    c.bench_function("unix_prompt_startup_resize_snapshot", |b| {
        b.iter_batched(
            || {
                let mut terminal = term();
                let mut parser = Processor::default();
                parser.advance(&mut terminal, prefix.as_bytes());
                (terminal, parser)
            },
            |(mut terminal, mut parser)| {
                terminal.resize(CrosswordsSize::new(32, 18));
                parser.advance(&mut terminal, tail.as_bytes());
                let mut rows = Vec::new();
                let mut styles = Vec::new();
                let mut extras = rustc_hash::FxHashMap::default();
                terminal.snapshot_visible(
                    &TerminalDamage::Full,
                    32,
                    &mut rows,
                    &mut styles,
                    &mut extras,
                );
                assert_eq!(
                    rows.iter()
                        .filter(|row| row.semantic_prompt == SemanticPrompt::Prompt)
                        .count(),
                    1
                );
                let text: String = rows
                    .iter()
                    .flat_map(|row| row.inner.iter().map(|cell| cell.c()))
                    .collect();
                assert!(text.replace(' ', "").contains(path));
                std::hint::black_box(rows);
            },
            BatchSize::SmallInput,
        )
    });
}

fn table_resize_roundtrip(c: &mut Criterion) {
    use rio_vt::crosswords::grid::Dimensions;
    use std::time::{Duration, Instant};

    for policy in [
        rio_vt::crosswords::ResizePolicy::Reflow,
        rio_vt::crosswords::ResizePolicy::Conpty,
    ] {
        let mut terminal = term();
        terminal.resize(CrosswordsSize::new(100, 24));
        terminal.set_resize_policy(policy);
        let lines: Vec<_> = (1..=32).map(|index| format!(
            "ROW-{index:02}  -a---  2026-01-01 12:00:00  {index:04}  artifact-{index:02}-abcdefghijklmnopqrstuvwxyz0123456789.txt"
        )).collect();
        let expected = format!("{}\n\nlambda", lines.join("\n"));
        let stream = format!(
            "{}\r\n\r\nlambda",
            lines
                .iter()
                .map(|line| format!("{line:<100}"))
                .collect::<Vec<_>>()
                .join("\r\n")
        );
        let mut parser = Processor::default();
        parser.advance(&mut terminal, stream.as_bytes());
        let mut rows = Vec::new();
        let mut styles = Vec::new();
        let mut extras = rustc_hash::FxHashMap::default();
        c.bench_function(&format!("grid_table_roundtrip_checked_{policy:?}"), |b| {
            // Time the grid/snapshot work only. The independent input-text and
            // resource oracles run on every iteration, outside the timed region.
            b.iter_custom(|iterations| {
                let mut elapsed = Duration::ZERO;
                for _ in 0..iterations {
                    let start = Instant::now();
                    for (cols, height) in [(16, 10), (100, 24)] {
                        terminal.resize(CrosswordsSize::new(cols, height));
                        terminal.snapshot_visible(
                            &TerminalDamage::Full,
                            cols,
                            &mut rows,
                            &mut styles,
                            &mut extras,
                        );
                        std::hint::black_box(&rows);
                    }
                    elapsed += start.elapsed();
                    assert_eq!(rows.len(), 24);
                    assert!(rows.iter().all(|row| row.inner.len() == 100));
                    assert!(terminal.grid.history_size() < 600);
                    let mut selection = Selection::new(
                        SelectionType::Simple,
                        Pos::new(terminal.grid.topmost_line(), Column(0)),
                        Side::Left,
                    );
                    selection.update(
                        Pos::new(terminal.grid.bottommost_line(), Column(99)),
                        Side::Right,
                    );
                    terminal.selection = Some(selection);
                    assert_eq!(
                        terminal.selection_to_string().unwrap().trim_matches('\n'),
                        expected
                    );
                    terminal.selection = None;
                }
                elapsed
            });
        });
    }
}

fn native_seam_roundtrip(c: &mut Criterion) {
    use rio_vt::crosswords::grid::Dimensions;
    use std::time::{Duration, Instant};
    let mut terminal = Crosswords::new(
        CrosswordsSize::new(9, 8),
        CursorShape::Block,
        VoidListener {},
        WindowId::from(0),
        0,
        2_000,
    );
    terminal.set_resize_policy(rio_vt::crosswords::ResizePolicy::Conpty);
    let prefix = "xxxxxx   ".repeat(6);
    let expected = format!("{prefix}tail");
    Processor::default().advance(
        &mut terminal,
        format!("{prefix}tail\r\n{}", "\r\n".repeat(6)).as_bytes(),
    );
    let mut rows = Vec::new();
    let mut styles = Vec::new();
    let mut extras = rustc_hash::FxHashMap::default();
    c.bench_function("grid_seam_roundtrip_checked", |b| {
        b.iter_custom(|iterations| {
            let mut elapsed = Duration::ZERO;
            for _ in 0..iterations {
                let start = Instant::now();
                for columns in [100, 9] {
                    terminal.resize(CrosswordsSize::new(columns, 8));
                    terminal.snapshot_visible(
                        &TerminalDamage::Full,
                        columns,
                        &mut rows,
                        &mut styles,
                        &mut extras,
                    );
                    std::hint::black_box(&rows);
                }
                elapsed += start.elapsed();
                // Reject correctness or lifetime regressions outside the timed region.
                assert!(terminal.grid.history_size() < 64);
                assert_eq!(rows.len(), 8);
                assert!(rows.iter().all(|row| row.inner.len() == 9));
                let mut selection = Selection::new(
                    SelectionType::Simple,
                    Pos::new(terminal.grid.topmost_line(), Column(0)),
                    Side::Left,
                );
                selection.update(
                    Pos::new(terminal.grid.bottommost_line(), Column(8)),
                    Side::Right,
                );
                terminal.selection = Some(selection);
                assert_eq!(
                    terminal.selection_to_string().unwrap().trim_matches('\n'),
                    expected
                );
                terminal.selection = None;
            }
            elapsed
        })
    });
}

fn extreme_resize_roundtrip(c: &mut Criterion) {
    use rio_vt::crosswords::grid::Dimensions;
    use std::time::{Duration, Instant};
    // A one-cell viewport archives the prompt context. Keep that pure reflow
    // campaign separate from a native replay recorded while three rows remain
    // live; replaying that old frame after archival would fabricate output.
    for (name, sizes) in [
        (
            "grid_extreme_roundtrip_checked",
            &[(1, 1), (512, 96), (146, 16)][..],
        ),
        (
            "grid_extreme_replay_roundtrip_checked",
            &[(2, 24), (16, 3), (146, 16)][..],
        ),
    ] {
        let mut terminal = term();
        terminal.resize(CrosswordsSize::new(146, 16));
        terminal.set_resize_policy(rio_vt::crosswords::ResizePolicy::Conpty);
        let lines: Vec<_> = (1..=14).map(|index| format!(
        "ROW-{index:02}  folder-{index:02}                          document-{index:02}.txt"
    )).collect();
        let expected = format!("{}\n\n/example\nlambda", lines.join("\n"));
        let mut parser = Processor::default();
        parser.advance(
            &mut terminal,
            format!("{}\r\n\r\n/example\r\nlambda ", lines.join("\r\n")).as_bytes(),
        );
        let mut rows = Vec::new();
        let mut styles = Vec::new();
        let mut extras = rustc_hash::FxHashMap::default();
        c.bench_function(name, |b| {
            b.iter_custom(|iterations| {
                let mut elapsed = Duration::ZERO;
                for _ in 0..iterations {
                    let started = Instant::now();
                    for &(cols, height) in sizes {
                        terminal.resize(CrosswordsSize::new(cols, height));
                        if (cols, height) == (16, 3) {
                            parser.advance(
                            &mut terminal,
                            b"\x1b[H\x1b[K\r\n/example        \r\nlambda\x1b[K\x1b[1C",
                        );
                        }
                        terminal.snapshot_visible(
                            &TerminalDamage::Full,
                            cols,
                            &mut rows,
                            &mut styles,
                            &mut extras,
                        );
                        std::hint::black_box(&rows);
                    }
                    elapsed += started.elapsed();
                    // A fast corrupt round trip is a failed benchmark. Compare to
                    // the original input, not another use of the reflow algorithm.
                    assert!(terminal.grid.history_size() < 100);
                    assert_eq!(rows.len(), 16);
                    assert!(rows.iter().all(|row| row.inner.len() == 146));
                    let mut selection = Selection::new(
                        SelectionType::Simple,
                        Pos::new(terminal.grid.topmost_line(), Column(0)),
                        Side::Left,
                    );
                    selection.update(
                        Pos::new(terminal.grid.bottommost_line(), Column(145)),
                        Side::Right,
                    );
                    terminal.selection = Some(selection);
                    assert_eq!(
                        terminal.selection_to_string().unwrap().trim_matches('\n'),
                        expected
                    );
                    terminal.selection = None;
                }
                elapsed
            })
        });
    }
}

fn pane_close_repaint(c: &mut Criterion) {
    let mut terminal = Crosswords::new(
        CrosswordsSize::new(146, 28),
        CursorShape::Block,
        VoidListener {},
        WindowId::from(0),
        0,
        2_000,
    );
    terminal.set_resize_policy(rio_vt::crosswords::ResizePolicy::Conpty);
    let mut parser = Processor::default();
    parser.advance(&mut terminal, b"\x1b]133;A;aid=1\x07\r\n\x1b]133;P;k=c;aid=1\x07/example\r\n\x1b]133;P;k=c;aid=1\x07lambda \x1b]133;B\x07");
    let mut rows = Vec::new();
    let mut styles = Vec::new();
    let mut extras = rustc_hash::FxHashMap::default();
    c.bench_function("pane_close_prompt_repaint_snapshot", |b| {
        b.iter(|| {
            terminal.resize(CrosswordsSize::new(146, 12));
            terminal.resize(CrosswordsSize::new(146, 28));
            // Fragment the native erase exactly where prompt recovery previously
            // moved the cursor. Reuse one terminal to expose retained-state growth.
            parser.advance(&mut terminal, b"\x1b[2J");
            parser.advance(&mut terminal, b"\x1b[H\x1b[K\r\n/example\x1b[K\r\nlambda ");
            terminal.snapshot_visible(
                &TerminalDamage::Full,
                146,
                &mut rows,
                &mut styles,
                &mut extras,
            );
            assert_eq!(terminal.grid.cursor.pos, Pos::new(Line(2), Column(7)));
            std::hint::black_box(&rows);
        })
    });
}

fn wsl_setup_input_hint(c: &mut Criterion) {
    let mut group = c.benchmark_group("wsl_setup_input_hint");
    for (name, draft, expected) in [
        ("bare_wsl", b"wsl.exe\x1b[K".as_slice(), true),
        ("ordinary_command", b"docker ps", false),
    ] {
        let mut terminal = term();
        let mut parser = Processor::default();
        parser.advance(
            &mut terminal,
            b"\x1b]1337;SetUserVar=automexia_shell=MQ==\x07\
              \x1b]1337;SetUserVar=automexia_shell_name=UG93ZXJTaGVsbA==\x07\
              \x1b]1337;SetUserVar=automexia_prompt_active=MQ==\x07\
              \x1b]133;A;aid=1\x07> \x1b]133;B\x07",
        );
        parser.advance(&mut terminal, draft);
        assert_eq!(terminal.is_bare_wsl_prompt_input(), expected);
        group.bench_function(name, |b| {
            b.iter(|| {
                std::hint::black_box(
                    std::hint::black_box(&terminal).is_bare_wsl_prompt_input(),
                );
            })
        });
    }
    #[cfg(windows)]
    {
        let mut terminal = term();
        let mut parser = Processor::default();
        parser.advance(
            &mut terminal,
            b"\x1b]1337;SetUserVar=automexia_shell=MQ==\x07\
              \x1b]1337;SetUserVar=automexia_shell_name=UG93ZXJTaGVsbA==\x07\
              \x1b]1337;SetUserVar=automexia_prompt_active=MQ==\x07",
        );
        // Measure the capable prompt and accepted-command parser path. A
        // marker without a native Enter must remain advisory and inert.
        let marks =
            b"\r\x1b]133;A;aid=1\x07> \x1b]133;B;amx-wsl=1\x07\x1b]133;C;amx-wsl=1\x07";
        group.bench_function("powershell_accepted_marker", |b| {
            b.iter(|| parser.advance(&mut terminal, std::hint::black_box(marks)))
        });
    }
    group.finish();
}

fn native_untrusted_output(c: &mut Criterion) {
    use rio_vt::ansi::kitty_graphics_protocol::{parse, KittyGraphicsState};
    let mut group = c.benchmark_group("native_untrusted_output");
    group.bench_function("full_image_budget_rejection", |b| {
        b.iter_batched(
            || {
                let mut state = KittyGraphicsState::default();
                for id in 1..=8 {
                    let control = format!("a=t,m=1,i={id}");
                    assert!(
                        parse(&[b"G", control.as_bytes(), b"AAAA"], &mut state)
                            .unwrap()
                            .incomplete
                    );
                }
                state
            },
            |mut state| {
                let response =
                    parse(&[b"G", b"a=t,m=1,i=9", b"AAAA"], &mut state).unwrap();
                assert!(!response.incomplete);
                std::hint::black_box(response);
            },
            criterion::BatchSize::SmallInput,
        )
    });
    let mut terminal = term();
    let mut parser = Processor::default();
    group.bench_function("clipboard_request_denied", |b| {
        b.iter(|| {
            parser.advance(&mut terminal, std::hint::black_box(b"\x1b]52;c;?\x07"));
        })
    });
    group.finish();
}

/// Kitty Unicode placeholder images: the costs a program pays on the input
/// path (an image plugin transmitting a frame and placing it with `U=1`, then
/// re-placing it on a relayout) and the per-run lookup the renderer pays for a
/// placeholder cell that names no placement id.
fn kitty_unicode_placeholders(c: &mut Criterion) {
    let mut group = c.benchmark_group("kitty_unicode_placeholders");

    // A 24 x 24 RGBA image: 2,304 bytes, 3,072 base64 characters.
    let payload = "A".repeat(3072);
    let transmit = |id: u32| {
        format!("\x1b_Ga=t,q=2,f=32,s=24,v=24,i={id};{payload}\x1b\\").into_bytes()
    };
    let place =
        |id: u32| format!("\x1b_Ga=p,q=2,U=1,i={id},p=11,c=4,r=2\x1b\\").into_bytes();

    // One frame: retransmit an image that is already placed, then place it.
    let mut terminal = term();
    let mut parser = Processor::default();
    let frames: Vec<(Vec<u8>, Vec<u8>)> =
        (1..=4).map(|id| (transmit(id), place(id))).collect();
    for (transmit, place) in &frames {
        parser.advance(&mut terminal, transmit);
        parser.advance(&mut terminal, place);
    }
    let mut next = 0usize;
    group.bench_function("transmit_and_place_24px", |b| {
        b.iter(|| {
            let (transmit, place) = &frames[next % frames.len()];
            next += 1;
            parser.advance(&mut terminal, std::hint::black_box(transmit));
            parser.advance(&mut terminal, std::hint::black_box(place));
        })
    });

    // A relayout re-places the image it already sent.
    group.bench_function("replace_uploaded_image", |b| {
        let (_, place) = &frames[0];
        b.iter(|| parser.advance(&mut terminal, std::hint::black_box(place)))
    });
    group.finish();
}

/// The renderer resolves one placement per placeholder run. With a fully
/// populated table and a run that names no placement id, the lookup scans every
/// placement of the image; this is the worst case the table bound allows.
fn kitty_placeholder_resolve(c: &mut Criterion) {
    use rio_vt::ansi::graphics::{VirtualPlacement, MAX_VIRTUAL_PLACEMENTS};
    use rio_vt::ansi::kitty_virtual::resolve_virtual_placement;

    let mut group = c.benchmark_group("kitty_placeholder_resolve");
    let mut placements = rustc_hash::FxHashMap::default();
    for id in 1..=MAX_VIRTUAL_PLACEMENTS as u32 {
        placements.insert(
            (7, id),
            VirtualPlacement {
                image_id: 7,
                placement_id: id,
                columns: 4,
                rows: 2,
                x: 0,
                y: 0,
                width: 0,
                height: 0,
            },
        );
    }
    group.bench_function("exact_placement_id", |b| {
        b.iter(|| {
            std::hint::black_box(resolve_virtual_placement(
                &placements,
                std::hint::black_box(7),
                std::hint::black_box(512),
            ))
        })
    });
    group.bench_function("any_placement_full_table", |b| {
        b.iter(|| {
            std::hint::black_box(resolve_virtual_placement(
                &placements,
                std::hint::black_box(7),
                std::hint::black_box(0),
            ))
        })
    });
    group.finish();
}

/// Full-screen programs that redraw inside synchronized updates, delivered in
/// reads of the PTY worker's size, so frames start and end in the middle of a
/// read.
fn sync_frames(c: &mut Criterion) {
    const BYTES: usize = 4 * 1024 * 1024;
    const READ: usize = u16::MAX as usize;
    let mut frame = String::from("\x1b[?2026h");
    for row in 1..=ROWS {
        frame += &format!(
            "\x1b[{row};1H\x1b[38;5;{}mrow {row} status ok\x1b[0m\x1b[K",
            row % 200 + 16
        );
    }
    frame += "\x1b[?2026l";
    let bytes = frame.repeat(BYTES / frame.len() + 1).into_bytes();

    let mut group = c.benchmark_group("sync_frames");
    group.sample_size(20);
    group.throughput(Throughput::Bytes(bytes.len() as u64));
    group.bench_function("pty_reads", |b| {
        b.iter_batched(
            || (term(), Processor::default()),
            |(mut crosswords, mut processor)| {
                for read in bytes.chunks(READ) {
                    processor.advance(&mut crosswords, read);
                }
                crosswords
            },
            criterion::BatchSize::LargeInput,
        );
    });
    group.finish();
}

criterion_group!(
    benches,
    sync_frames,
    kitty_unicode_placeholders,
    kitty_placeholder_resolve,
    native_untrusted_output,
    wsl_setup_input_hint,
    color_setup,
    clipboard_paste_preparation,
    fragmented_utf8,
    dcs_passthrough,
    bench,
    grid_resize,
    unix_prompt_startup_resize,
    table_resize_roundtrip,
    native_seam_roundtrip,
    extreme_resize_roundtrip,
    pane_close_repaint,
    display_capture
);
criterion_main!(benches);

/// Session-recovery checkpoint costs for a full 10,000-line pane. The stamp
/// read is what an unchanged pane pays per cycle; the capture and archive steps
/// are what a changed pane pays under and outside the terminal lock.
fn display_capture(c: &mut Criterion) {
    use criterion::BatchSize;
    use rio_vt::crosswords::archive::{MAX_CELLS, MAX_LINES};
    use std::hint::black_box;
    let mut source = Crosswords::new(
        CrosswordsSize::new(COLS, ROWS),
        CursorShape::Block,
        VoidListener {},
        WindowId::from(0),
        0,
        MAX_LINES + ROWS,
    );
    let mut parser = Processor::default();
    for line in 0..(MAX_LINES + 200) {
        let text = format!(
            "\x1b[3{}mline-{line:05}\x1b[0m the quick brown fox jumps over the lazy dog 0123456789 \x1b[1;4{}mlorem ipsum\x1b[0m\r\n",
            line % 8,
            line % 7
        );
        parser.advance(&mut source, text.as_bytes());
    }
    let archive = source.archive_display(MAX_CELLS);
    assert_eq!(
        archive.rows.len(),
        MAX_LINES,
        "the fixture must fill the budget"
    );
    let mut group = c.benchmark_group("display_capture");
    group
        .sample_size(20)
        .warm_up_time(std::time::Duration::from_secs(1))
        .measurement_time(std::time::Duration::from_secs(3));
    group.bench_function("capture_under_lock_10k_rows", |b| {
        b.iter(|| {
            let capture = source.capture_display(black_box(MAX_CELLS));
            black_box(capture)
        })
    });
    // The capture this one replaced: a cloned row, so one allocation, per line.
    // Kept beside the current one so a single run shows the two on one machine.
    group.bench_function("capture_per_row_clones_baseline_10k_rows", |b| {
        use rio_vt::crosswords::grid::Dimensions;
        let end = source.grid.screen_lines() as i32;
        b.iter(|| {
            let rows: Vec<Row<Square>> = ((end - MAX_LINES as i32)..end)
                .map(|line| {
                    let mut row = source.grid[Line(line)].clone();
                    row.inner.truncate(COLS);
                    row
                })
                .collect();
            assert_eq!(rows.len(), MAX_LINES);
            black_box(rows)
        })
    });
    group.bench_function("into_archive_10k_rows", |b| {
        b.iter_batched(
            || source.capture_display(MAX_CELLS),
            |capture| {
                let archive = capture.into_archive();
                assert_eq!(archive.rows.len(), MAX_LINES);
                black_box(archive)
            },
            BatchSize::LargeInput,
        )
    });
    group.bench_function("content_stamp_idle_pane", |b| {
        let before = source.content_stamp();
        b.iter(|| {
            let stamp = black_box(&source).content_stamp();
            assert_eq!(stamp, before);
            black_box(stamp)
        })
    });
    group.finish();
}

fn color_setup(c: &mut Criterion) {
    use rio_vt::config::colors::{hex_to_color_arr, Colors};
    use std::hint::black_box;
    let mut group = c.benchmark_group("color_setup");
    group
        .sample_size(30)
        .warm_up_time(std::time::Duration::from_secs(1))
        .measurement_time(std::time::Duration::from_secs(2));
    group.bench_function("default_palette", |b| {
        b.iter(|| {
            let palette = Colors::default();
            assert_eq!(palette.foreground, [1.0; 4]);
            black_box(palette)
        })
    });
    group.bench_function("rgba_helper", |b| {
        b.iter(|| {
            let color = hex_to_color_arr(black_box("#12345678"));
            assert_eq!(
                color,
                [
                    (18.0 / 255.0) as f32,
                    (52.0 / 255.0) as f32,
                    (86.0 / 255.0) as f32,
                    (120.0 / 255.0) as f32
                ]
            );
            black_box(color)
        })
    });
    group.bench_function("serde_palette", |b| {
        b.iter(|| {
            let palette: Colors =
                serde_json::from_str(black_box(r##"{"cursor":"#12345678"}"##)).unwrap();
            assert_eq!(palette.cursor[0], (18.0 / 255.0) as f32);
            black_box(palette)
        })
    });
    group.finish();
}
