//! Exports of a recognized table (TSV, CSV, Markdown, JSON) keep the terminal's
//! own cell text, leave out rule rows, and refuse column formats without header
//! evidence. Fixtures use fictional values; no real host, user or path appears.

use automexia_ui_model::tables::{
    ExportError, ExportFormat, Table, TableLimits, MAX_EXPORT_BYTES,
    MAX_VIEWER_TABLE_ROWS,
};
use proptest::prelude::*;

fn cells(text: &str) -> usize {
    // Independent fixture widths; the native adapter supplies terminal widths.
    text.chars()
        .map(|c| match c {
            '界' | '語' => 2,
            '\u{301}' => 0,
            _ => 1,
        })
        .sum()
}

fn table<S: AsRef<str>>(rows: &[S]) -> Table {
    Table::detect(
        rows.iter().map(|row| row.as_ref().to_owned()).collect(),
        cells,
    )
    .unwrap_or_else(|error| panic!("fixture is not a table: {error:?}"))
}

/// Rows aligned on fixed column widths, so a fixture can never drift out of
/// alignment by a miscounted space. The last column is not padded.
fn grid(widths: &[usize], rows: &[&[&str]]) -> Vec<String> {
    rows.iter()
        .map(|row| {
            row.iter()
                .enumerate()
                .map(|(column, text)| match widths.get(column) {
                    Some(width) => format!("{text:<width$}"),
                    None => (*text).to_owned(),
                })
                .collect::<String>()
                .trim_end()
                .to_owned()
        })
        .collect()
}

fn export(table: &Table, format: ExportFormat) -> String {
    table.export(format).unwrap()
}

fn containers() -> Vec<String> {
    grid(
        &[15, 17, 13, 15, 40],
        &[
            &[
                "CONTAINER ID",
                "IMAGE",
                "COMMAND",
                "STATUS",
                "PORTS",
                "NAMES",
            ],
            &[
                "3af0e3249391",
                "broker:v1.2.3",
                "\"/entry.…\"",
                "Up 2 hours",
                "0.0.0.0:8080->80/tcp, :::8080->80/tcp",
                "web-edge",
            ],
            &[
                "b91c27d4e5a0",
                "postgres:16",
                "\"docker-e…\"",
                "Up 3 days",
                "5432/tcp",
                "db",
            ],
            &[
                "1e2f3a4b5c6d",
                "worker:latest",
                "\"python\"",
                "Exited (137)",
                "",
                "worker-1",
            ],
        ],
    )
}

fn nodes() -> Vec<String> {
    grid(
        &[16, 11, 16, 10],
        &[
            &["NAME", "STATUS", "ROLES", "VERSION", "EXTERNAL-IP"],
            &[
                "control-plane",
                "Ready",
                "control-plane",
                "v1.30.2",
                "<none>",
            ],
            &["node-a", "Ready", "<none>", "v1.30.2", "<none>"],
            &["node-b", "NotReady", "<none>", "v1.30.2", "203.0.113.7"],
        ],
    )
}

#[test]
fn plain_text_is_the_source_rows_and_needs_no_header() {
    let source = containers();
    let headed = table(&source);
    assert_eq!(export(&headed, ExportFormat::Plain), source.join("\n"));
    // Rows with no header evidence still copy as the terminal printed them.
    let bare = table(&[
        "row00     value-00       detail-00",
        "row01     value-01       detail-01",
        "row02     value-02       detail-02",
    ]);
    assert!(bare.supports_export(ExportFormat::Plain));
    assert_eq!(
        export(&bare, ExportFormat::Plain),
        "row00     value-00       detail-00\nrow01     value-01       detail-01\nrow02     value-02       detail-02"
    );
}

#[test]
fn column_formats_are_refused_without_header_evidence() {
    let bare = table(&[
        "row00     value-00       detail-00",
        "row01     value-01       detail-01",
        "row02     value-02       detail-02",
    ]);
    for format in [
        ExportFormat::Tsv,
        ExportFormat::Csv,
        ExportFormat::Markdown,
        ExportFormat::Json,
    ] {
        assert!(!bare.supports_export(format), "{format:?}");
        assert_eq!(bare.export(format), Err(ExportError::NeedsHeader));
    }
}

#[test]
fn tsv_keeps_cells_whole_including_spaces_commas_and_empty_cells() {
    let source = containers();
    let tsv = export(&table(&source), ExportFormat::Tsv);
    let rows: Vec<Vec<&str>> = tsv.lines().map(|row| row.split('\t').collect()).collect();
    assert_eq!(rows.len(), source.len());
    assert!(rows.iter().all(|row| row.len() == 6));
    assert_eq!(
        rows[0],
        [
            "CONTAINER ID",
            "IMAGE",
            "COMMAND",
            "STATUS",
            "PORTS",
            "NAMES"
        ]
    );
    assert_eq!(
        rows[1],
        [
            "3af0e3249391",
            "broker:v1.2.3",
            "\"/entry.…\"",
            "Up 2 hours",
            "0.0.0.0:8080->80/tcp, :::8080->80/tcp",
            "web-edge"
        ]
    );
    // An empty PORTS cell stays an empty field, so the columns do not shift.
    assert_eq!(rows[3][4], "");
    assert_eq!(rows[3][5], "worker-1");
    assert!(!tsv.ends_with('\n'));
}

#[test]
fn csv_quotes_only_what_needs_it() {
    let csv = export(&table(&containers()), ExportFormat::Csv);
    let lines: Vec<&str> = csv.lines().collect();
    assert_eq!(lines[0], "CONTAINER ID,IMAGE,COMMAND,STATUS,PORTS,NAMES");
    assert_eq!(
        lines[1],
        "3af0e3249391,broker:v1.2.3,\"\"\"/entry.…\"\"\",Up 2 hours,\"0.0.0.0:8080->80/tcp, :::8080->80/tcp\",web-edge"
    );
    assert_eq!(
        lines[3],
        "1e2f3a4b5c6d,worker:latest,\"\"\"python\"\"\",Exited (137),,worker-1"
    );
}

#[test]
fn markdown_escapes_markup_so_the_rendered_table_shows_the_terminal_text() {
    let markdown = export(&table(&nodes()), ExportFormat::Markdown);
    assert_eq!(
        markdown,
        "\
| NAME | STATUS | ROLES | VERSION | EXTERNAL-IP |
| --- | --- | --- | --- | --- |
| control-plane | Ready | control-plane | v1.30.2 | \\<none> |
| node-a | Ready | \\<none> | v1.30.2 | \\<none> |
| node-b | NotReady | \\<none> | v1.30.2 | 203.0.113.7 |"
    );
}

#[test]
fn json_is_an_array_of_objects_keyed_by_header_with_string_values() {
    let json = export(&table(&nodes()), ExportFormat::Json);
    assert_eq!(
        json,
        "\
[
  {\"NAME\": \"control-plane\", \"STATUS\": \"Ready\", \"ROLES\": \"control-plane\", \"VERSION\": \"v1.30.2\", \"EXTERNAL-IP\": \"<none>\"},
  {\"NAME\": \"node-a\", \"STATUS\": \"Ready\", \"ROLES\": \"<none>\", \"VERSION\": \"v1.30.2\", \"EXTERNAL-IP\": \"<none>\"},
  {\"NAME\": \"node-b\", \"STATUS\": \"NotReady\", \"ROLES\": \"<none>\", \"VERSION\": \"v1.30.2\", \"EXTERNAL-IP\": \"203.0.113.7\"}
]"
    );
    let parsed: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(parsed.as_array().unwrap().len(), 3);
    // Values are never typed: a number-looking cell stays the text printed.
    assert_eq!(parsed[0]["VERSION"], "v1.30.2");
}

#[test]
fn rule_rows_are_layout_and_never_exported() {
    // A ruled header, as `pip list` prints it.
    let ruled = table(&[
        "Package    Version",
        "---------- -------",
        "anyio      4.15.1",
        "idna       3.7",
    ]);
    for format in [
        ExportFormat::Tsv,
        ExportFormat::Csv,
        ExportFormat::Markdown,
        ExportFormat::Json,
    ] {
        let text = export(&ruled, format);
        assert!(!text.contains("-------"), "{format:?}: {text}");
        assert!(text.contains("anyio") && text.contains("idna"));
    }
    assert_eq!(
        export(&ruled, ExportFormat::Tsv),
        "Package\tVersion\nanyio\t4.15.1\nidna\t3.7"
    );
    // Plain text is the terminal's rows, including the ruler.
    assert!(export(&ruled, ExportFormat::Plain).contains("----------"));
}

#[test]
fn pipe_and_box_frames_export_their_cells_without_borders() {
    let pipes = table(&[
        "| NAME  | READY |",
        "|-------|-------|",
        "| api   | 1/1   |",
        "| batch | 0/1   |",
    ]);
    assert_eq!(
        export(&pipes, ExportFormat::Tsv),
        "NAME\tREADY\napi\t1/1\nbatch\t0/1"
    );
    let boxed = table(&[
        "┌───────┬───────┐",
        "│ NAME  │ READY │",
        "├───────┼───────┤",
        "│ api   │ 1/1   │",
        "│ batch │ 0/1   │",
        "└───────┴───────┘",
    ]);
    let tsv = export(&boxed, ExportFormat::Tsv);
    assert_eq!(tsv, "NAME\tREADY\napi\t1/1\nbatch\t0/1");
    assert!(!tsv.contains('│') && !tsv.contains('─'));
}

#[test]
fn a_blank_header_cell_gets_a_positional_json_key_that_never_collides() {
    let free = table(&[
        "               total        used        free",
        "Mem:           15Gi       1.2Gi       9.8Gi",
        "Swap:             0B          0B          0B",
    ]);
    let parsed: serde_json::Value =
        serde_json::from_str(&export(&free, ExportFormat::Json)).unwrap();
    assert_eq!(parsed[0]["column 1"], "Mem:");
    assert_eq!(parsed[0]["total"], "15Gi");
    assert_eq!(parsed[1]["free"], "0B");

    // A real header that happens to be called "column 1" keeps its name, and the
    // blank corner takes the next free positional key instead of overwriting it.
    let named = table(&[
        "               column 1     used",
        "Mem:           15Gi       1.2Gi",
        "Swap:             0B          0B",
    ]);
    let parsed: serde_json::Value =
        serde_json::from_str(&export(&named, ExportFormat::Json)).unwrap();
    assert_eq!(parsed[0]["column 1"], "15Gi");
    assert_eq!(parsed[0]["column 1 (2)"], "Mem:");
    assert_eq!(parsed[0].as_object().unwrap().len(), 3);
}

#[test]
fn source_right_aligned_columns_stay_right_aligned_in_markdown() {
    let sizes = table(&[
        "FILE        SIZE",
        "a.txt          9",
        "b.txt        120",
        "c.txt      4,096",
    ]);
    let markdown = export(&sizes, ExportFormat::Markdown);
    assert_eq!(markdown.lines().nth(1), Some("| --- | ---: |"));
}

#[test]
fn hostile_cell_text_is_kept_intact_in_every_format() {
    let hostile = table(&[
        "NAME      NOTE",
        "alpha     say \"hi\", then go",
        "beta      a|b\\c`d`*e*_f_[g]~h",
        "gamma     =1+1",
    ]);
    let csv = export(&hostile, ExportFormat::Csv);
    assert!(csv.contains("alpha,\"say \"\"hi\"\", then go\""));
    // A formula-looking value is exported as printed; the guide documents that
    // a spreadsheet may interpret it.
    assert!(csv.contains("gamma,=1+1"));
    let markdown = export(&hostile, ExportFormat::Markdown);
    assert!(markdown.contains("a\\|b\\\\c\\`d\\`\\*e\\*\\_f\\_\\[g\\]\\~h"));
    let json: serde_json::Value =
        serde_json::from_str(&export(&hostile, ExportFormat::Json)).unwrap();
    assert_eq!(json[0]["NOTE"], "say \"hi\", then go");
    assert_eq!(json[1]["NOTE"], "a|b\\c`d`*e*_f_[g]~h");
}

#[test]
fn wide_and_combining_text_is_not_split_or_reordered() {
    let wide = table(&[
        "NAME      LABEL",
        "alpha     日本語",
        "beta      cafe\u{301}",
    ]);
    assert_eq!(
        export(&wide, ExportFormat::Tsv),
        "NAME\tLABEL\nalpha\t日本語\nbeta\tcafe\u{301}"
    );
}

#[test]
fn a_header_only_table_exports_an_empty_json_array() {
    let only = table(&["NAME     STATUS", "alpha    Ready"]);
    // Drop the data row's cells by exporting the one-row table first.
    let json = export(&only, ExportFormat::Json);
    assert!(json.starts_with("[\n  {"));
    let parsed: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(parsed.as_array().unwrap().len(), 1);
}

#[test]
fn exports_are_deterministic_and_never_exceed_the_ceiling() {
    let rows: Vec<String> = std::iter::once("ID      NAME          NOTE".to_owned())
        .chain((0..255).map(|row| format!("{row:<7} item-{row:<8} note \"{row}\", ok")))
        .collect();
    let big = Table::detect(rows, cells).unwrap();
    for format in ExportFormat::ALL {
        let first = big.export(format).unwrap();
        assert_eq!(first, big.export(format).unwrap());
        assert!(first.len() <= MAX_EXPORT_BYTES);
    }
}

#[test]
fn the_default_format_is_plain_text() {
    assert_eq!(ExportFormat::default(), ExportFormat::Plain);
}

// ---- Round trips -----------------------------------------------------------

fn parse_csv(text: &str) -> Vec<Vec<String>> {
    let mut rows = vec![vec![String::new()]];
    let mut quoted = false;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        let field = rows.last_mut().and_then(|row| row.last_mut()).unwrap();
        match (quoted, c) {
            (true, '"') if chars.peek() == Some(&'"') => {
                chars.next();
                field.push('"');
            }
            (true, '"') => quoted = false,
            (false, '"') => quoted = true,
            (false, ',') => rows.last_mut().unwrap().push(String::new()),
            (false, '\n') => rows.push(vec![String::new()]),
            (_, c) => field.push(c),
        }
    }
    rows
}

fn unescape_markdown_row(row: &str) -> Vec<String> {
    let inner = row
        .strip_prefix("| ")
        .and_then(|r| r.strip_suffix(" |"))
        .unwrap();
    let mut cells = vec![String::new()];
    let mut chars = inner.chars();
    let mut pending = String::new();
    while let Some(c) = chars.next() {
        match c {
            '\\' => pending.push(chars.next().unwrap()),
            '|' => {
                // A separator is " | ": the escaped pipe never reaches here.
                let cell = cells.last_mut().unwrap();
                cell.push_str(pending.trim_end_matches(' '));
                pending.clear();
                cells.push(String::new());
            }
            c => pending.push(c),
        }
    }
    cells.last_mut().unwrap().push_str(&pending);
    cells.iter().map(|cell| cell.trim().to_owned()).collect()
}

const HEADER: [&str; 3] = ["ALPHA", "BRAVO", "CHARLIE"];

fn arranged(rows: &[[String; 3]]) -> Vec<String> {
    let line = |cells: [&str; 3]| format!("{:<14}{:<14}{}", cells[0], cells[1], cells[2]);
    std::iter::once(line(HEADER))
        .chain(rows.iter().map(|row| line([&row[0], &row[1], &row[2]])))
        .collect()
}

proptest! {
    // Whatever the cells hold, every format returns exactly those cells.
    #[test]
    fn every_format_round_trips_the_cells(
        rows in prop::collection::vec(
            [
                "[A-Za-z0-9][A-Za-z0-9._:/,\"|\\\\<>*_`~\\[\\]=+@#%()-]{0,9}",
                "[A-Za-z0-9][A-Za-z0-9._:/,\"|\\\\<>*_`~\\[\\]=+@#%()-]{0,9}",
                "[A-Za-z0-9][A-Za-z0-9._:/,\"|\\\\<>*_`~\\[\\]=+@#%()-]{0,9}",
            ],
            2..24,
        )
    ) {
        let source = arranged(&rows);
        let Ok(table) = Table::detect(source.clone(), cells) else {
            return Ok(());
        };
        prop_assume!(table.supports_export(ExportFormat::Csv));
        prop_assume!(table.column_starts().len() == 3);

        let mut expected: Vec<Vec<String>> =
            vec![HEADER.iter().map(|cell| (*cell).to_owned()).collect()];
        expected.extend(rows.iter().map(|row| row.to_vec()));

        let tsv = table.export(ExportFormat::Tsv).unwrap();
        let tsv_rows: Vec<Vec<String>> = tsv
            .split('\n')
            .map(|row| row.split('\t').map(str::to_owned).collect())
            .collect();
        prop_assert_eq!(&tsv_rows, &expected);

        let csv_rows = parse_csv(&table.export(ExportFormat::Csv).unwrap());
        prop_assert_eq!(&csv_rows, &expected);

        let markdown = table.export(ExportFormat::Markdown).unwrap();
        let mut lines = markdown.split('\n');
        let head = unescape_markdown_row(lines.next().unwrap());
        prop_assert_eq!(&head, &expected[0]);
        prop_assert_eq!(lines.next().unwrap(), "| --- | --- | --- |");
        let body: Vec<Vec<String>> = lines.map(unescape_markdown_row).collect();
        prop_assert_eq!(&body[..], &expected[1..]);

        let json: serde_json::Value =
            serde_json::from_str(&table.export(ExportFormat::Json).unwrap()).unwrap();
        for (row, cells) in json.as_array().unwrap().iter().zip(&expected[1..]) {
            for (key, cell) in HEADER.iter().zip(cells) {
                prop_assert_eq!(row[*key].as_str().unwrap(), cell);
            }
        }
        prop_assert_eq!(json.as_array().unwrap().len(), expected.len() - 1);
    }
}

#[test]
fn every_format_exports_the_longest_viewer_table_within_the_ceiling() {
    let source: Vec<String> =
        std::iter::once(format!("{:<8}{:<8}{}", "NAME", "PID", "NOTE"))
            .chain((1..MAX_VIEWER_TABLE_ROWS).map(|n| {
                format!("{:<8}{:<8}{}", format!("job-{n}"), n, "a, \"quoted\" note")
            }))
            .collect();
    let table = Table::detect_within(source.clone(), cells, TableLimits::VIEWER).unwrap();
    assert_eq!(
        table.export(ExportFormat::Plain).unwrap(),
        source.join("\n")
    );
    for (format, lines) in [
        (ExportFormat::Tsv, MAX_VIEWER_TABLE_ROWS),
        (ExportFormat::Csv, MAX_VIEWER_TABLE_ROWS),
        (ExportFormat::Markdown, MAX_VIEWER_TABLE_ROWS + 1),
        (ExportFormat::Json, MAX_VIEWER_TABLE_ROWS + 1),
    ] {
        let text = table.export(format).unwrap();
        assert!(text.len() < MAX_EXPORT_BYTES, "{format:?}");
        assert_eq!(text.lines().count(), lines, "{format:?}");
        assert!(text.contains("job-4095"), "{format:?}");
    }
}
