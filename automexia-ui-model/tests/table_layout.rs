//! Inline table layout: full values that break at natural separators, height
//! aware column widths, the opt-in one-line clipping with an ellipsis, column
//! priority and typographic roles. Every oracle below is computed from the
//! source rows, not from the layout under test.

use automexia_ui_model::tables::{
    classify_cell, CellRole, ColumnPriority, LayoutOptions, OverflowPolicy, Table,
    TableRowKind, WrapError, WrappedCell, WrappedTable, MAX_CELL_LINES,
};
use proptest::prelude::*;

/// Terminal width of the test alphabet: CJK ideographs take two cells.
fn cells(text: &str) -> usize {
    text.chars()
        .map(|c| {
            if ('\u{4e00}'..='\u{9fff}').contains(&c) {
                2
            } else {
                1
            }
        })
        .sum()
}

fn pad(text: &str, width: usize) -> String {
    format!("{text}{}", " ".repeat(width.saturating_sub(cells(text))))
}

/// Render rows as a whitespace table with a three-cell gutter.
fn render(rows: &[Vec<String>]) -> Vec<String> {
    let columns = rows[0].len();
    let widths: Vec<usize> = (0..columns)
        .map(|c| rows.iter().map(|row| cells(&row[c])).max().unwrap())
        .collect();
    rows.iter()
        .map(|row| {
            let mut line = String::new();
            for (c, value) in row.iter().enumerate() {
                line.push_str(&pad(
                    value,
                    widths[c] + if c + 1 < columns { 3 } else { 0 },
                ));
            }
            line.trim_end().to_string()
        })
        .collect()
}

fn rows(raw: &[&[&str]]) -> Vec<Vec<String>> {
    raw.iter()
        .map(|row| row.iter().map(|value| value.to_string()).collect())
        .collect()
}

/// A container listing with an image name that never breaks, a long port list
/// and a multiword status, in the shape of common `ps`-style tools.
fn containers() -> Vec<String> {
    render(&rows(&[
        &[
            "CONTAINER ID",
            "IMAGE",
            "COMMAND",
            "CREATED",
            "STATUS",
            "PORTS",
            "NAMES",
        ],
        &[
            "3af0e3249391",
            "web-frontend",
            "\"nginx -g 'daemon of…\"",
            "2 weeks ago",
            "Up 2 hours",
            "127.0.0.1:5173->80/tcp",
            "web-frontend-1",
        ],
        &[
            "1ae832a28c42",
            "api-backend",
            "\"uvicorn main:app --…\"",
            "2 weeks ago",
            "Up 2 hours (healthy)",
            "127.0.0.1:8000->8000/tcp",
            "api-backend-1",
        ],
        &[
            "697d11505c61",
            "postgres:16-bookworm",
            "\"docker-entrypoint.s…\"",
            "5 weeks ago",
            "Up 2 hours (healthy)",
            "127.0.0.1:5432->5432/tcp",
            "postgres-1",
        ],
        &[
            "5e6c86424e21",
            "registry.example.com/team/broker/broker:v1.2.3",
            "\"/entrypoint.sh redp…\"",
            "5 weeks ago",
            "Up 2 hours (healthy)",
            "8081-8082/tcp, 127.0.0.1:9644->9644/tcp, 9092/tcp, 127.0.0.1:19092->19092/tcp",
            "broker-1",
        ],
    ]))
}

fn detect(source: &[String]) -> Table {
    Table::detect(source.to_vec(), cells).expect("fixture is a header table")
}

fn natural_width(table: &Table) -> usize {
    table.wrap(10_000, cells).unwrap().width
}

fn text<'a>(source: &'a [String], row: usize, cell: &WrappedCell) -> &'a str {
    &source[row][cell.source_bytes.clone()]
}

fn fragment_text(
    source: &[String],
    row: usize,
    fragment_bytes: std::ops::Range<usize>,
) -> &str {
    &source[row][fragment_bytes]
}

/// Structural invariants that hold for every layout, whatever the policy.
fn assert_geometry(layout: &WrappedTable, width: usize, table: &Table) {
    assert!(
        layout.width <= width,
        "layout {} exceeds pane {width}",
        layout.width
    );
    let mut x = 0;
    for column in &layout.columns {
        assert_eq!(column.x, x);
        assert_eq!(column.content_x, column.x + 1);
        assert_eq!(column.width, column.content_width + 2);
        assert!(column.content_width >= 1);
        x += column.width;
    }
    assert_eq!(layout.width, x);
    assert_eq!(layout.rows.len(), table.source().len());
}

/// Fragment integrity independent of the layout: ordered, inside the cell,
/// measured exactly, and within the column (leaving room for an ellipsis).
fn assert_fragments(layout: &WrappedTable, source: &[String]) {
    for (r, row) in layout.rows.iter().enumerate() {
        for (c, cell) in row.cells.iter().enumerate() {
            let content = layout.columns[c].content_width;
            let mut previous_end = cell.source_bytes.start;
            for (index, fragment) in cell.fragments.iter().enumerate() {
                assert!(fragment.bytes.start >= previous_end, "row {r} cell {c}");
                assert!(fragment.bytes.end <= cell.source_bytes.end);
                assert!(source[r].is_char_boundary(fragment.bytes.start));
                assert!(source[r].is_char_boundary(fragment.bytes.end));
                let measured = cells(fragment_text(source, r, fragment.bytes.clone()));
                assert_eq!(
                    measured,
                    fragment.source_cells.end - fragment.source_cells.start,
                    "fragment cells must describe the source bytes"
                );
                let last = index + 1 == cell.fragments.len();
                let room = if cell.ellipsis && last {
                    content - 1
                } else {
                    content
                };
                assert!(
                    measured <= room,
                    "row {r} cell {c} fragment overflows its column"
                );
                previous_end = fragment.bytes.end;
            }
            assert!(row.height >= cell.fragments.len());
        }
    }
}

fn word_boundary_before(source: &str, cell_start: usize, byte: usize) -> bool {
    byte == cell_start || source[..byte].ends_with(' ')
}
fn word_boundary_after(source: &str, cell_end: usize, byte: usize) -> bool {
    byte == cell_end || source[byte..].starts_with(' ')
}

/// Smart layouts keep tokens whole: every break is at a space, except that the
/// final clipped line may end inside the first token that cannot fit.
fn assert_whole_tokens(layout: &WrappedTable, source: &[String]) {
    for (r, row) in layout.rows.iter().enumerate() {
        for cell in &row.cells {
            let start = cell.source_bytes.start;
            let end = cell.source_bytes.end;
            let count = cell.fragments.len();
            for (index, fragment) in cell.fragments.iter().enumerate() {
                assert!(
                    word_boundary_before(&source[r], start, fragment.bytes.start),
                    "row {r}: fragment begins inside a token"
                );
                let clipped_last = cell.ellipsis && index + 1 == count;
                if !clipped_last {
                    assert!(
                        word_boundary_after(&source[r], end, fragment.bytes.end),
                        "row {r}: fragment ends inside a token"
                    );
                }
            }
            if !cell.ellipsis {
                let shown: String = cell
                    .fragments
                    .iter()
                    .flat_map(|f| source[r][f.bytes.clone()].chars())
                    .filter(|c| *c != ' ')
                    .collect();
                let expected: String = source[r][cell.source_bytes.clone()]
                    .chars()
                    .filter(|c| *c != ' ')
                    .collect();
                assert_eq!(
                    shown, expected,
                    "an unclipped cell must show every character"
                );
            }
        }
    }
}

/// The characters of a cell, as laid out: every fragment in order, without the
/// spaces a break may consume. Equal to the source value for a full layout.
fn shown(source: &[String], row: usize, cell: &WrappedCell) -> String {
    cell.fragments
        .iter()
        .flat_map(|f| source[row][f.bytes.clone()].chars())
        .filter(|c| *c != ' ')
        .collect()
}

/// The weakest completeness every non-clipping layout owes, including the
/// classic wrap: no ellipsis and every character shown once and in order.
fn assert_shows_every_character(layout: &WrappedTable, source: &[String]) {
    for (r, row) in layout.rows.iter().enumerate() {
        for (c, cell) in row.cells.iter().enumerate() {
            assert!(!cell.ellipsis, "row {r} cell {c}");
            let expected: String = source[r][cell.source_bytes.clone()]
                .chars()
                .filter(|c| *c != ' ')
                .collect();
            assert_eq!(shown(source, r, cell), expected, "row {r} cell {c}");
        }
    }
}

/// A full-value layout hides nothing: no ellipsis, every character of every
/// cell shown once and in order, and each break falls at a space, after a
/// separator, or (only for a word wider than its column) between graphemes.
fn assert_complete(layout: &WrappedTable, source: &[String]) {
    for (r, row) in layout.rows.iter().enumerate() {
        for (c, cell) in row.cells.iter().enumerate() {
            assert!(
                !cell.ellipsis,
                "row {r} cell {c}: a full layout never clips"
            );
            let expected: String = source[r][cell.source_bytes.clone()]
                .chars()
                .filter(|c| *c != ' ')
                .collect();
            assert_eq!(shown(source, r, cell), expected, "row {r} cell {c}");
            let content = layout.columns[c].content_width;
            let value = &source[r][cell.source_bytes.clone()];
            for fragment in &cell.fragments {
                let before = &source[r][..fragment.bytes.start];
                let begins_word = fragment.bytes.start == cell.source_bytes.start
                    || before.ends_with(' ')
                    || before.ends_with(is_separator);
                let begins_inside_word = !begins_word;
                if begins_inside_word {
                    // A grapheme cut: only a word wider than the column may be
                    // cut, so the word it belongs to must exceed the column.
                    let word_start = before.rfind(' ').map_or(0, |i| i + 1);
                    let word_end = source[r][fragment.bytes.start..]
                        .find(' ')
                        .map_or(source[r].len(), |i| fragment.bytes.start + i)
                        .min(cell.source_bytes.end);
                    let word =
                        &source[r][word_start.max(cell.source_bytes.start)..word_end];
                    assert!(
                        cells(word) > content,
                        "row {r} cell {c}: {word:?} fits {content} cells but was cut"
                    );
                }
            }
            assert!(!value.is_empty() || cell.fragments.is_empty());
        }
    }
}

fn is_separator(c: char) -> bool {
    "/\\,;|&?#@>:=.-_+~%\u{2192}".contains(c)
}

#[test]
fn smart_layout_shows_every_value_at_every_width() {
    let source = containers();
    let table = detect(&source);
    let natural = natural_width(&table);
    let mut smart_shapes = 0;
    for width in 40..=natural + 20 {
        let Ok(layout) = table.layout(width, LayoutOptions::default(), cells) else {
            continue;
        };
        assert_geometry(&layout, width, &table);
        assert_fragments(&layout, &source);
        let classic = table.wrap(width, cells);
        if classic.as_ref().is_ok_and(|classic| *classic == layout) {
            // Either the table fits naturally or the pane is too narrow for a
            // readable arrangement and the classic layout was kept; it never
            // clips either.
            assert_shows_every_character(&layout, &source);
            continue;
        }
        assert_complete(&layout, &source);
        smart_shapes += 1;
        // Header labels up to twelve cells stay on one line while others give.
        assert_eq!(layout.rows[0].height, 1, "width {width}");
    }
    assert!(smart_shapes > 30, "the sweep must exercise the smart path");
}

#[test]
fn natural_width_panes_keep_the_classic_layout_exactly() {
    let source = containers();
    let table = detect(&source);
    let natural = natural_width(&table);
    for width in [natural, natural + 1, natural + 50, 2_000] {
        assert_eq!(
            table
                .layout(width, LayoutOptions::default(), cells)
                .unwrap(),
            table.wrap(width, cells).unwrap(),
            "width {width}"
        );
    }
}

#[test]
fn wrap_policy_is_the_classic_layout_and_too_narrow_panes_fall_back_to_it() {
    let source = containers();
    let table = detect(&source);
    for width in [24, 40, 60, 90, 135] {
        assert_eq!(
            table.layout(width, LayoutOptions::CLASSIC, cells),
            table.wrap(width, cells),
            "classic width {width}"
        );
    }
    // Below the smart floors the classic grapheme wrap keeps the table visible.
    let narrow = table.wrap(0, cells).unwrap_err();
    let WrapError::TooNarrow { minimum_width } = narrow else {
        panic!("a zero-width pane cannot hold a table: {narrow:?}");
    };
    assert_eq!(
        table.layout(minimum_width, LayoutOptions::default(), cells),
        table.wrap(minimum_width, cells)
    );
    assert_eq!(
        table.layout(minimum_width - 1, LayoutOptions::default(), cells),
        Err(WrapError::TooNarrow { minimum_width })
    );
}

#[test]
fn a_135_cell_pane_shows_the_registry_path_in_full_broken_at_its_separators() {
    let source = containers();
    let table = detect(&source);
    let layout = table.layout(135, LayoutOptions::default(), cells).unwrap();
    assert_geometry(&layout, 135, &table);
    assert_fragments(&layout, &source);
    assert_complete(&layout, &source);
    // Column order: ID, IMAGE, COMMAND, CREATED, STATUS, PORTS, NAMES.
    let image = &layout.rows[4].cells[1];
    assert!(!image.ellipsis);
    let pieces: Vec<_> = image
        .fragments
        .iter()
        .map(|f| fragment_text(&source, 4, f.bytes.clone()))
        .collect();
    assert_eq!(
        pieces.concat(),
        "registry.example.com/team/broker/broker:v1.2.3",
        "{pieces:?}"
    );
    if pieces.len() > 1 {
        for piece in &pieces[..pieces.len() - 1] {
            assert!(
                piece.ends_with(['/', ':', '.', '-', '_']),
                "{piece:?} must end at a separator"
            );
        }
    }
    for row in 1..=4 {
        let id = &layout.rows[row].cells[0];
        let name = &layout.rows[row].cells[6];
        assert_eq!(id.fragments.len(), 1, "identifiers stay on one line");
        assert_eq!(name.fragments.len(), 1, "names stay on one line");
    }
    // A multiword status wraps at its space instead of inside a word.
    let status: Vec<_> = layout.rows[2].cells[4]
        .fragments
        .iter()
        .map(|f| fragment_text(&source, 2, f.bytes.clone()))
        .collect();
    assert!(
        status == ["Up 2 hours (healthy)"] || status == ["Up 2 hours", "(healthy)"],
        "{status:?}"
    );
}

/// A busy container list: seven published ports make the last column far wider
/// than the pane, the case a clipped layout used to cut short.
fn busy_containers() -> Vec<String> {
    render(&rows(&[
        &[
            "CONTAINER ID",
            "IMAGE",
            "COMMAND",
            "CREATED",
            "STATUS",
            "PORTS",
            "NAMES",
        ],
        &[
            "3af0e3249391",
            "shop-frontend",
            "\"nginx -g 'daemon of…\"",
            "2 weeks ago",
            "Up 30 minutes",
            "127.0.0.1:5173->80/tcp",
            "shop-frontend-1",
        ],
        &[
            "1ae832a28c42",
            "shop-backend",
            "\"uvicorn main:app --…\"",
            "2 weeks ago",
            "Up 30 minutes (healthy)",
            "127.0.0.1:8000->8000/tcp",
            "shop-backend-1",
        ],
        &[
            "5e6c86424e21",
            "registry.example.com/team/broker/broker:v25.2.3",
            "\"/entrypoint.sh redp…\"",
            "5 weeks ago",
            "Up 30 minutes (healthy)",
            "8081-8082/tcp, 127.0.0.1:9644->9644/tcp, 9092/tcp, 127.0.0.1:18081->18081/tcp, \
             127.0.0.1:18082->18082/tcp, 127.0.0.1:19092->19092/tcp, 127.0.0.1:19644->19644/tcp",
            "shop-broker-1",
        ],
    ]))
}

fn total_lines(layout: &WrappedTable) -> usize {
    layout.rows.iter().map(|row| row.height).sum()
}

#[test]
fn long_values_get_the_room_and_only_the_busiest_row_grows() {
    let source = busy_containers();
    let table = detect(&source);
    let layout = table.layout(190, LayoutOptions::default(), cells).unwrap();
    assert_geometry(&layout, 190, &table);
    assert_complete(&layout, &source);
    // The short rows stay on one line; the registry row absorbs the wrapping.
    for row in 0..3 {
        assert_eq!(layout.rows[row].height, 1, "row {row}");
    }
    assert!(layout.rows[3].height <= 3, "{}", layout.rows[3].height);
    // Short, important columns keep their natural width.
    let natural = table.wrap(10_000, cells).unwrap();
    for column in [0, 3, 6] {
        assert_eq!(
            layout.columns[column].content_width, natural.columns[column].content_width,
            "column {column}"
        );
    }
    // Ports wrap at the separators between mappings, so a whole mapping is
    // never cut when the line has room for it.
    let ports = &layout.rows[3].cells[5];
    let last = ports.fragments.len() - 1;
    for fragment in &ports.fragments[..last] {
        let line = fragment_text(&source, 3, fragment.bytes.clone());
        assert!(line.ends_with(','), "{line:?} should end after a mapping");
    }
}

#[test]
fn a_mid_width_pane_wraps_the_port_list_not_every_age_and_status() {
    let source = busy_containers();
    let table = detect(&source);
    let layout = table.layout(150, LayoutOptions::default(), cells).unwrap();
    assert_geometry(&layout, 150, &table);
    assert_complete(&layout, &source);
    // The age and the command are short and keep a line each in every row;
    // narrowing them one cell at a time would cost a line per row.
    for (row, line) in layout.rows.iter().enumerate() {
        for column in [0, 2, 3] {
            assert_eq!(line.cells[column].fragments.len(), 1, "row {row} {column}");
        }
    }
    // The long port list takes the shortage, and the table ends up shorter
    // than breaking every cell anywhere.
    let ports = &layout.rows[3].cells[5];
    assert!(ports.fragments.len() >= 3, "{}", ports.fragments.len());
    let classic = table.wrap(150, cells).unwrap();
    assert!(total_lines(&layout) < total_lines(&classic));
    assert!(total_lines(&layout) <= 10, "{}", total_lines(&layout));
}

#[test]
fn the_allocation_keeps_the_table_about_as_short_as_the_classic_wrap_or_shorter() {
    let source = busy_containers();
    let table = detect(&source);
    let (mut smart_total, mut classic_total, mut compared) = (0, 0, 0);
    for width in 100..=natural_width(&table) {
        let (Ok(smart), Ok(classic)) = (
            table.layout(width, LayoutOptions::default(), cells),
            table.wrap(width, cells),
        ) else {
            continue;
        };
        assert_complete(&smart, &source);
        // Whole words and tidy breaks may cost a line now and then; they must
        // never make the table meaningfully taller than breaking anywhere.
        assert!(
            total_lines(&smart) <= total_lines(&classic) + 2,
            "width {width}: {} lines against the classic {}",
            total_lines(&smart),
            total_lines(&classic)
        );
        smart_total += total_lines(&smart);
        classic_total += total_lines(&classic);
        compared += 1;
    }
    assert!(compared > 50);
    assert!(
        smart_total < classic_total,
        "{smart_total} lines in all, against the classic {classic_total}"
    );
}

#[test]
fn a_pane_too_narrow_for_any_break_falls_back_to_the_classic_wrap_and_still_shows_everything(
) {
    let source = busy_containers();
    let table = detect(&source);
    let WrapError::TooNarrow { minimum_width } = table.wrap(0, cells).unwrap_err() else {
        panic!("a zero-width pane cannot hold a table");
    };
    for width in minimum_width..minimum_width + 30 {
        let layout = table
            .layout(width, LayoutOptions::default(), cells)
            .unwrap();
        assert_geometry(&layout, width, &table);
        assert_fragments(&layout, &source);
        for (r, row) in layout.rows.iter().enumerate() {
            for cell in &row.cells {
                assert!(!cell.ellipsis);
                assert_eq!(
                    shown(&source, r, cell),
                    source[r][cell.source_bytes.clone()].replace(' ', ""),
                    "width {width}"
                );
            }
        }
    }
}

#[test]
fn column_priority_follows_the_values_not_the_header_names() {
    let source = containers();
    let table = detect(&source);
    assert_eq!(
        table.column_priorities(cells),
        [
            ColumnPriority::High,
            ColumnPriority::Low,
            ColumnPriority::Normal,
            ColumnPriority::High,
            ColumnPriority::Normal,
            ColumnPriority::Low,
            ColumnPriority::High,
        ]
    );
    // Renaming every header changes nothing: priority is derived from values.
    let renamed: Vec<String> = source
        .iter()
        .enumerate()
        .map(|(row, line)| {
            if row == 0 {
                line.replace("IMAGE", "ALPHA").replace("PORTS", "OMEGA")
            } else {
                line.clone()
            }
        })
        .collect();
    assert_eq!(
        detect(&renamed).column_priorities(cells),
        table.column_priorities(cells)
    );
}

#[test]
fn the_least_important_columns_give_up_width_first() {
    let source = containers();
    let table = detect(&source);
    let natural = table.wrap(10_000, cells).unwrap();
    let narrow = table.layout(150, LayoutOptions::default(), cells).unwrap();
    let shrink: Vec<usize> = natural
        .columns
        .iter()
        .zip(&narrow.columns)
        .map(|(a, b)| a.content_width - b.content_width)
        .collect();
    // IDs and names are untouched; free-form columns absorb the shortage.
    assert_eq!(shrink[0], 0);
    assert_eq!(shrink[6], 0);
    assert!(shrink[1] + shrink[5] >= shrink[2] + shrink[4]);
    assert!(shrink.iter().sum::<usize>() > 0);
}

#[test]
fn truncate_policy_uses_one_line_and_marks_every_clipped_value() {
    let source = containers();
    let table = detect(&source);
    let options = LayoutOptions {
        overflow: OverflowPolicy::Truncate,
        max_cell_lines: 6,
    };
    let natural = natural_width(&table);
    let mut clipped = 0;
    for width in 60..natural {
        let Ok(layout) = table.layout(width, options, cells) else {
            continue;
        };
        assert_geometry(&layout, width, &table);
        assert_fragments(&layout, &source);
        if layout == table.wrap(width, cells).unwrap() {
            continue;
        }
        assert_whole_tokens(&layout, &source);
        for row in &layout.rows {
            assert_eq!(row.height, 1, "width {width}");
            for cell in &row.cells {
                assert!(cell.fragments.len() <= 1);
                clipped += usize::from(cell.ellipsis);
            }
        }
    }
    assert!(clipped > 0);
}

#[test]
fn breaking_and_clipping_never_split_a_wide_glyph_and_measure_complete_graphemes() {
    let ruled = render(&rows(&[
        &["NAME", "TEXT", "STATE"],
        &[
            "服务甲",
            "这是一个很长的说明文字用来测试截断是否按完整字符进行",
            "运行中",
        ],
        &[
            "服务乙",
            "另一个同样很长的说明文字也需要被截断显示出来才行",
            "已停止",
        ],
    ]));
    let table = Table::detect(ruled.clone(), cells).expect("CJK table");
    let truncate = LayoutOptions {
        overflow: OverflowPolicy::Truncate,
        max_cell_lines: 1,
    };
    for width in 24..90 {
        for options in [LayoutOptions::default(), truncate] {
            let Ok(layout) = table.layout(width, options, cells) else {
                continue;
            };
            assert_geometry(&layout, width, &table);
            assert_fragments(&layout, &ruled);
            if options.overflow == OverflowPolicy::Smart {
                assert_complete(&layout, &ruled);
            }
            for (r, row) in layout.rows.iter().enumerate() {
                if row.kind == TableRowKind::Rule {
                    continue;
                }
                for cell in &row.cells {
                    for fragment in &cell.fragments {
                        assert!(ruled[r].is_char_boundary(fragment.bytes.start));
                        assert!(ruled[r].is_char_boundary(fragment.bytes.end));
                    }
                }
            }
        }
    }
}

#[test]
fn right_aligned_numbers_stay_aligned_and_whole_in_a_narrow_pane() {
    let source = render(&rows(&[
        &["Filesystem", "Size", "Used", "Avail", "Use%", "Mounted on"],
        &[
            "/dev/example-disk-with-a-long-name",
            "1007G",
            "108G",
            "849G",
            "12%",
            "/",
        ],
        &[
            "tmpfs",
            "5.9G",
            "1024M",
            "4.9G",
            "17%",
            "/mnt/archive volume",
        ],
        &["snapfuse", "128K", "128K", "0", "100%", "/snap/example/5"],
    ]));
    // Pad the numeric columns on the left so their right edges align.
    let aligned: Vec<String> = source
        .iter()
        .map(|line| {
            let mut fields: Vec<String> = Vec::new();
            let mut rest = line.as_str();
            for _ in 0..5 {
                let (head, tail) = rest.split_once("   ").unwrap_or((rest, ""));
                fields.push(head.trim().to_string());
                rest = tail.trim_start();
            }
            fields.push(rest.to_string());
            format!(
                "{:<36}{:>6}{:>7}{:>7}{:>6}  {}",
                fields[0], fields[1], fields[2], fields[3], fields[4], fields[5]
            )
        })
        .collect();
    let table = Table::detect(aligned.clone(), cells).expect("disk usage table");
    for width in 50..120 {
        let Ok(layout) = table.layout(width, LayoutOptions::default(), cells) else {
            continue;
        };
        assert_geometry(&layout, width, &table);
        assert_fragments(&layout, &aligned);
        for (r, row) in layout.rows.iter().enumerate().skip(1) {
            for c in 1..=4 {
                let cell = &row.cells[c];
                assert!(!cell.ellipsis, "width {width}: numbers are never clipped");
                assert_eq!(cell.fragments.len(), 1);
                let value = text(&aligned, r, cell);
                let content = layout.columns[c].content_width;
                assert_eq!(cell.leading_cells + cells(value), content, "width {width}");
            }
        }
    }
}

#[test]
fn cell_roles_describe_value_shapes_without_inferring_health() {
    for (value, role) in [
        ("3af0e3249391", CellRole::Id),
        ("a1b2c3d", CellRole::Id),
        ("0fdb4e2b-9b4c-4d7a-8f3e-7a1c2b3d4e5f", CellRole::Id),
        ("deadbeefcafe0123", CellRole::Id),
        ("123456789012", CellRole::Number),
        ("decade", CellRole::Plain),
        ("1007G", CellRole::Number),
        ("5.9G", CellRole::Number),
        ("1,234", CellRole::Number),
        ("12%", CellRole::Number),
        ("1/1", CellRole::Number),
        ("0", CellRole::Number),
        ("-3", CellRole::Number),
        ("128 KiB", CellRole::Number),
        ("1.2.3", CellRole::Plain),
        ("v1.2.3", CellRole::Plain),
        ("2 weeks ago", CellRole::Time),
        ("About an hour ago", CellRole::Time),
        ("Less than a second ago", CellRole::Time),
        ("5d3h", CellRole::Time),
        ("10m", CellRole::Time),
        ("250ms", CellRole::Time),
        ("12:30:05", CellRole::Time),
        ("2026-12-09", CellRole::Time),
        ("2026-12-09T17:23:07Z", CellRole::Time),
        ("2026-12-09 17:23", CellRole::Time),
        ("80:80", CellRole::Plain),
        ("127.0.0.1:5173->80/tcp", CellRole::Network),
        (":::8080->80/tcp, 0.0.0.0:8080->80/tcp", CellRole::Network),
        ("8081-8082/tcp, 9092/tcp", CellRole::Network),
        ("10.0.0.1", CellRole::Network),
        ("10.0.0.0/24", CellRole::Network),
        ("[::1]:8080", CellRole::Network),
        ("localhost:5173", CellRole::Network),
        ("https://example.org/path", CellRole::Network),
        ("postgres:16", CellRole::Plain),
        ("redis:7.4-alpine", CellRole::Plain),
        ("registry.example.com/team/app:v1", CellRole::Plain),
        ("Up 2 hours", CellRole::Plain),
        ("Running", CellRole::Plain),
        ("Exited (1) 3 days ago", CellRole::Plain),
        ("/", CellRole::Path),
        ("/boot/efi", CellRole::Path),
        ("/srv/app/releases/current", CellRole::Path),
        ("./build/output.log", CellRole::Path),
        ("../shared/config.toml", CellRole::Path),
        ("~/projects/demo", CellRole::Path),
        ("C:\\Projects\\Demo", CellRole::Path),
        ("D:/data/archive", CellRole::Path),
        ("\\\\fileserver\\share", CellRole::Path),
        ("//fileserver/share", CellRole::Path),
        ("a/b", CellRole::Plain),
        ("grafana/grafana:10.4.2", CellRole::Plain),
        ("/path with a space", CellRole::Plain),
        ("./", CellRole::Plain),
        ("~/", CellRole::Plain),
        ("/usr/bin|/usr/sbin", CellRole::Plain),
        ("", CellRole::Plain),
    ] {
        assert_eq!(classify_cell(value), role, "{value:?}");
    }
    assert_eq!(
        classify_cell(&"9".repeat(4096)),
        CellRole::Plain,
        "long input is bounded"
    );
}

#[test]
fn layout_roles_are_attached_to_cells_in_every_policy() {
    let source = containers();
    let table = detect(&source);
    for options in [
        LayoutOptions::default(),
        LayoutOptions::CLASSIC,
        LayoutOptions {
            overflow: OverflowPolicy::Truncate,
            max_cell_lines: 1,
        },
    ] {
        let layout = table.layout(135, options, cells).unwrap();
        let row = &layout.rows[1];
        assert_eq!(row.cells[0].role, CellRole::Id);
        assert_eq!(row.cells[3].role, CellRole::Time);
        assert_eq!(row.cells[5].role, CellRole::Network);
        assert_eq!(row.cells[6].role, CellRole::Plain);
    }
}

#[test]
fn line_target_is_clamped_and_hostile_options_cannot_expand_a_cell() {
    let source = containers();
    let table = detect(&source);
    for max_cell_lines in [0, 1, 2, MAX_CELL_LINES, MAX_CELL_LINES + 1, usize::MAX] {
        // The full layout treats the value as a target and never clips.
        let smart = LayoutOptions {
            overflow: OverflowPolicy::Smart,
            max_cell_lines,
        };
        let layout = table.layout(120, smart, cells).unwrap();
        assert_fragments(&layout, &source);
        assert_complete(&layout, &source);
        for row in &layout.rows {
            assert!(row.height <= MAX_CELL_LINES);
        }
        // The compact layout is always one line, whatever is asked.
        let truncate = LayoutOptions {
            overflow: OverflowPolicy::Truncate,
            max_cell_lines,
        };
        let layout = table.layout(120, truncate, cells).unwrap();
        assert_fragments(&layout, &source);
        for row in &layout.rows {
            assert_eq!(row.height, 1);
        }
    }
}

#[test]
fn source_rows_are_unchanged_by_layout() {
    let source = containers();
    let table = detect(&source);
    for width in [60, 100, 135, 400] {
        let _ = table.layout(width, LayoutOptions::default(), cells);
        assert_eq!(table.source(), source.as_slice());
    }
}

fn word() -> impl Strategy<Value = String> {
    prop_oneof![
        "[a-z0-9]{1,14}",
        "[a-z0-9./:_-]{1,40}",
        "[\u{4e00}-\u{4e2f}]{1,8}",
    ]
}

fn cell_text() -> impl Strategy<Value = String> {
    prop::collection::vec(word(), 1..5).prop_map(|words| words.join(" "))
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 96, ..ProptestConfig::default() })]

    #[test]
    fn arbitrary_tables_hold_every_layout_invariant(
        body in prop::collection::vec(prop::collection::vec(cell_text(), 3..6), 2..8),
        width in 20usize..260,
        lines in 1usize..6,
    ) {
        let columns = body[0].len();
        let mut grid: Vec<Vec<String>> = vec![(0..columns)
            .map(|c| format!("COLUMN{c}"))
            .collect()];
        for row in body {
            let mut row = row;
            row.resize(columns, "x".to_string());
            row.truncate(columns);
            grid.push(row);
        }
        let source = render(&grid);
        let Ok(table) = Table::detect(source.clone(), cells) else {
            return Ok(());
        };
        for overflow in [OverflowPolicy::Smart, OverflowPolicy::Truncate, OverflowPolicy::Wrap] {
            let options = LayoutOptions { overflow, max_cell_lines: lines };
            let Ok(layout) = table.layout(width, options, cells) else { continue };
            assert_geometry(&layout, width, &table);
            if overflow == OverflowPolicy::Wrap {
                prop_assert_eq!(&layout, &table.wrap(width, cells).unwrap());
                continue;
            }
            let classic = table.wrap(width, cells).unwrap();
            if layout == classic {
                continue;
            }
            assert_fragments(&layout, &source);
            if overflow == OverflowPolicy::Truncate {
                assert_whole_tokens(&layout, &source);
                for row in &layout.rows {
                    prop_assert_eq!(row.height, 1);
                }
            } else {
                assert_complete(&layout, &source);
                for row in &layout.rows {
                    prop_assert!(row.height <= MAX_CELL_LINES);
                }
            }
        }
        prop_assert_eq!(table.source(), source.as_slice());
    }
}
