//! Property tests: whatever the terminal prints, the engine returns bounded,
//! well-formed, deterministic fields and never panics.

use automexia_ui_model::output_structure::{
    Analyzer, Field, LineKind, MAX_FIELDS_PER_ROW, MAX_ROWS, MAX_ROW_BYTES,
};
use proptest::prelude::*;

const SOUP: &[&str] = &[
    "2707",
    "kB",
    "MB",
    "/usr/local/bin",
    "./relative/path.rs:12:5",
    "C:\\Users\\x\\f.txt",
    "https://example.invalid/a?b=c",
    "--flag",
    "-v",
    "1.2.3",
    "v1.0.0",
    "2:24.1.10-1ubuntu0.1",
    "ERROR",
    "WARN",
    "warning:",
    "error:",
    "note:",
    "[Y/n]",
    "(y/n)",
    "Get:1",
    "12:30:45",
    "2026-12-10",
    "2026-12-10T09:36:35Z",
    "10.0.0.1:80",
    "fe80::1",
    "key=value",
    "level=warn",
    "Label:",
    "\"quoted text\"",
    "'single'",
    "`code`",
    "(1.2)",
    "[241 kB]",
    "->",
    "==>",
    "#",
    "...",
    "\u{2026}",
    "中文",
    "caf\u{e9}",
    "0",
    "3.5s",
    "40%",
    "1/5",
    "@@",
    "+",
    "-",
    "|",
    "^",
    "=",
    "*",
    "main.c:12:5:",
    "app.ts(12,5):",
    "Widget.cs(30)",
    "TS2322:",
    "F401",
    "^^^",
    "---",
    "#",
    "will",
    "created",
    "(known",
    "apply)",
    "~",
    "-/+",
    "<=",
    "Creating...",
    "complete",
    "after",
    "added",
    "HTTP/1.1",
    "404",
    "packet",
    "loss",
    "0%",
    "GET",
    "rtt",
    "drwxr-xr-x",
    "-rw-r--r--",
    "->",
    "\u{251c}\u{2500}\u{2500}",
    "\u{2514}\u{2500}\u{2500}",
    "`--",
    "|--",
    "total",
    "Filesystem",
    "Use%",
    "Capacity",
    "95%",
    "Mounted",
    "on",
    "LISTEN",
    "HOME=/home/user",
    "/usr/bin:/bin",
    "year=2024/month=01",
    "|",
    "\u{2502}",
    "+----+----+",
    "----+----",
    "|---|---|",
    "NULL",
    "-[",
    "RECORD",
    "]---+---",
    "12:5",
    "no-undef",
    "error",
    "x",
    "the",
    "and",
    "Compiling",
    "Downloading",
    "tar",
    "amd64",
    "3af0e3249391",
    "0xdeadbeef",
    "user@host",
    "a/b",
    "---",
    "====",
    "\u{2713}",
    "\u{2717}",
    "[",
    "]",
    "(",
    ")",
    "Press",
    "Enter",
    "Select",
    "Type",
    "any",
    "key",
    "Ctrl-C",
    "^C",
    "<Enter>",
    "to",
    "or",
    "?",
    "Continue?",
    "Do",
    "you",
    "want",
    "continue?",
    "(default:",
    "8080):",
    "[1-4]:",
    "[y,n,q,/,?]",
    "[y/d/N]",
    "[x]",
    "(*)",
    "\u{25ef}",
    "\u{276f}",
    ">",
    "'yes'",
    "confirm:",
    "(Use",
    "keys)",
    "[=====>",
    "]",
    "45%|\u{2588}\u{2588}\u{258c}",
    "|",
    "\u{2588}\u{2588}\u{2588}\u{2591}\u{2591}",
    "[#####]",
    "\u{280b}",
    "3.2MB/s",
    "38.2it/s",
    "12.3MB/45.6MB",
    "00:12<00:14",
    "req/s",
    "Step",
    "3/9",
    "[1/4]",
    "(2/3)",
    "#5",
    "RUN",
    "--->",
    "Done",
    "complete",
    "at",
    "File",
    "\"app.py\",",
    "line",
    "(Main.java:42)",
    "(/srv/app/index.js:14:22)",
    "ValueError:",
    "exit",
    "status",
    "code",
    "Killed",
    "(core",
    "dumped)",
    "***",
    "Error",
    "panicked",
    "goroutine",
    "[running]:",
    "passed,",
    "failed;",
    "3",
    "..F.s...x..",
    "ok",
    "not",
    "...",
    "===",
    "---",
    "RUN",
    "PASS:",
    "SKIPPED",
    "Failures:",
    "errors=1,",
    "(cached)",
    "[no",
    "test",
    "files]",
    "result:",
    "?",
    "Warning(s)",
    "\"name\":",
    "\"ok\":",
    "{",
    "true,",
    "false]",
    "null",
    "=",
    "'a':",
    "modified:",
    "deleted",
    "M",
    "??",
    "[rejected]",
    "1a2b3c4..5d6e7f8",
    "->",
    "|",
    "++++----",
    "insertions(+),",
    "deletions(-)",
    "CONFLICT",
    "   ",
    "\t",
    "NAME",
    "STATUS",
    "Running",
    "CrashLoopBackOff",
    "----",
    "<none>",
    "Init:Error",
];

fn soup() -> impl Strategy<Value = String> {
    (
        0usize..6,
        prop::collection::vec((prop::sample::select(SOUP), 1usize..4), 0..28),
    )
        .prop_map(|(indent, words)| {
            let mut row = " ".repeat(indent);
            for (word, gap) in words {
                row.push_str(word);
                row.push_str(&" ".repeat(gap));
            }
            row
        })
}

fn any_row() -> impl Strategy<Value = String> {
    prop_oneof![
        3 => soup(),
        2 => "[ -~\t]{0,160}",
        2 => "\\PC{0,80}",
        1 => any::<String>(),
    ]
}

const TABLE_CELLS: &[&str] = &[
    "NAME",
    "READY",
    "STATUS",
    "AGE",
    "CONTAINER ID",
    "Type",
    "Running",
    "Pending",
    "CrashLoopBackOff",
    "Init:Error",
    "<none>",
    "Up 2 hours",
    "Exited (1) 3 days ago",
    "3d",
    "1/1",
    "web-0",
    "----",
    "------",
    "\u{4e2d}\u{6587}",
    "x y z w",
    "-",
];

/// Rows of cells padded to a common width, the shape of `kubectl get` output.
fn table_screen() -> impl Strategy<Value = Vec<String>> {
    (
        prop::collection::vec(
            prop::collection::vec(prop::sample::select(TABLE_CELLS), 2..7),
            2..9,
        ),
        14usize..26,
        0usize..4,
    )
        .prop_map(|(rows, width, indent)| {
            rows.iter()
                .map(|cells| {
                    let mut row = " ".repeat(indent);
                    for cell in cells {
                        row.push_str(cell);
                        let used = cell.chars().count();
                        row.push_str(&" ".repeat(width.saturating_sub(used).max(2)));
                    }
                    row.trim_end().to_owned()
                })
                .collect()
        })
}

fn check(text: &str, fields: &[Field]) -> Result<(), TestCaseError> {
    prop_assert!(fields.len() <= MAX_FIELDS_PER_ROW);
    let mut previous_end = 0usize;
    for field in fields {
        let (start, end) = (field.start as usize, field.end as usize);
        prop_assert!(start < end, "empty field {:?} in {:?}", field, text);
        prop_assert!(start >= previous_end, "overlap in {:?}", text);
        prop_assert!(end <= text.len(), "bounds in {:?}", text);
        prop_assert!(
            text.is_char_boundary(start) && text.is_char_boundary(end),
            "char boundary in {:?}",
            text
        );
        // Fields never swallow surrounding whitespace.
        let inner = &text[start..end];
        prop_assert!(
            !inner.starts_with(char::is_whitespace),
            "{:?} in {:?}",
            inner,
            text
        );
        prop_assert!(
            !inner.ends_with(char::is_whitespace),
            "{:?} in {:?}",
            inner,
            text
        );
        previous_end = end;
    }
    Ok(())
}

/// Prompt labels whose recognition does not depend on what follows them.
const CREDENTIAL_LABELS: &[&str] = &[
    "Password:",
    "[sudo] password for alice:",
    "Enter passphrase for key '/home/alice/.ssh/id_ed25519':",
    "Enter passphrase (empty for no passphrase):",
    "Username for 'https://git.example.invalid':",
    "Verification code:",
    "Enter MFA code for arn:aws:iam::123456789012:mfa/alice:",
    "alice@build-01's password:",
    "(current) UNIX password:",
    "Enter PIN:",
];

/// Words that open the prompt rules, so random rows reach them often.
const PROMPT_OPENERS: &[&str] = &[
    "Press",
    "Hit",
    "Enter",
    "Select",
    "Type",
    "Please",
    "Do you want",
    "Are you",
    "Continue",
    "?",
    "[x]",
    "- [ ]",
    "( )",
    "\u{276f}",
    ">",
    "  \u{25ef}",
    "\tat",
    "  File \"x.py\", line 3, in",
    "goroutine 1",
    "exit status",
    "make: ***",
    "Segmentation fault",
    "Caused by:",
    "ok",
    "not ok",
    "=== RUN",
    "--- PASS:",
    "test result:",
    "?   ",
    "..F.",
    "  \"key\":",
    "{ \"k\": true,",
    "retries =",
    "\tmodified:",
    " M",
    " ! [rejected]",
    " src/main.rs | 12",
    "NAME    READY   STATUS",
    "----    -----   ------",
    "main.c:12:5: error:",
    "src/app.ts(12,5): error TS2322:",
    "  12:5  error  message  no-undef",
    "   |   ---   ^^^ label",
    "  # aws_instance.web will be created",
    "  + resource \"a\" \"b\" {",
    "      + id = (known after apply)",
    "Plan: 1 to add, 0 to change, 1 to destroy.",
    "x: Creation complete after 3s",
    "> GET /x HTTP/1.1",
    "< HTTP/1.1 404 Not Found",
    "rtt min/avg/max/mdev = 1.0/2.0/3.0/0.1 ms",
    "3 packets transmitted, 0 received, 100% packet loss",
    "ESTAB      0       0       10.0.0.2:22",
    " 4 |   let x = 1;",
    "Filesystem      Size  Used Avail Use% Mounted on",
    "/dev/sda1        50G   30G   18G  95% /",
    "Proto Recv-Q Send-Q Local Address   State",
    "tcp        0      0 10.0.0.2:22     LISTEN",
    "drwxr-xr-x  5 user user 4096 Dec 10 09:12 src",
    "lrwxrwxrwx  1 user user   11 Dec 10 09:12 link -> target",
    "\u{251c}\u{2500}\u{2500} src",
    "\u{2502}   \u{2514}\u{2500}\u{2500} link -> x",
    "|-- src",
    "total 48",
    " id | name",
    "----+------",
    "  1 | alice",
    "+----+-------+",
    "| id | name  |",
    "| 1  | NULL  |",
    "\u{2502} a \u{2502} b \u{2502}",
    "-[ RECORD 1 ]--+-----",
    "id             | 1",
];

proptest! {
    #[test]
    fn prompt_rules_return_well_formed_fields_for_any_continuation(
        opener in prop::sample::select(PROMPT_OPENERS),
        tail in prop_oneof![soup(), "[ -~]{0,60}", "\\PC{0,30}"],
        next in prop::collection::vec(soup(), 0..4),
    ) {
        let row = format!("{opener} {tail}");
        let mut analyzer = Analyzer::new();
        analyzer.push_row(&row);
        for other in &next {
            analyzer.push_row(other);
        }
        analyzer.finish();
        check(&row, analyzer.fields(0))?;
        for (index, other) in next.iter().enumerate() {
            check(other, analyzer.fields(index + 1))?;
        }
    }

    #[test]
    fn a_highlighted_entry_with_no_option_rows_is_never_promoted(
        marker in prop::sample::select(vec!["\u{276f}", ">", "\u{25b8}", "\u{203a}"]),
        label in "[A-Za-z][A-Za-z ]{0,20}",
        gap in 1usize..3,
        after in prop_oneof![Just(String::new()), Just("x".to_owned())],
    ) {
        // Nothing indented follows, so there are no options to choose from.
        let row = format!("{marker}{}{label}", " ".repeat(gap));
        let mut analyzer = Analyzer::new();
        analyzer.push_row(&row);
        analyzer.push_row(&after);
        analyzer.finish();
        prop_assert_ne!(analyzer.kind(0), LineKind::Prompt, "{:?}", row);
    }

    #[test]
    fn nothing_typed_after_a_credential_label_is_ever_styled(
        label in prop::sample::select(CREDENTIAL_LABELS),
        gap in 1usize..4,
        answer in prop_oneof![soup(), "[ -~]{0,80}", "\\PC{0,40}"],
    ) {
        let bare = {
            let mut analyzer = Analyzer::new();
            analyzer.push_row(label);
            analyzer.finish();
            analyzer
        };
        prop_assert_eq!(bare.kind(0), LineKind::Credential);
        let row = format!("{label}{}{answer}", " ".repeat(gap));
        let mut analyzer = Analyzer::new();
        analyzer.push_row(&row);
        analyzer.finish();
        // The answer cannot change what the label looks like, and the engine
        // never reports a byte of it.
        prop_assert_eq!(analyzer.kind(0), LineKind::Credential, "{:?}", row);
        prop_assert_eq!(analyzer.fields(0), bare.fields(0), "{:?}", row);
        prop_assert!(analyzer
            .fields(0)
            .iter()
            .all(|field| (field.end as usize) <= label.len()));
    }

    #[test]
    fn fields_are_sorted_disjoint_bounded_and_on_character_boundaries(
        rows in prop::collection::vec(any_row(), 1..40),
    ) {
        let mut analyzer = Analyzer::new();
        for row in &rows {
            analyzer.push_row(row);
        }
        analyzer.finish();
        for (index, row) in rows.iter().enumerate() {
            check(row, analyzer.fields(index))?;
        }
    }

    #[test]
    fn aligned_columns_never_break_the_field_rules(rows in table_screen()) {
        let mut analyzer = Analyzer::new();
        for row in &rows {
            analyzer.push_row(row);
        }
        analyzer.finish();
        for (index, row) in rows.iter().enumerate() {
            check(row, analyzer.fields(index))?;
        }
        // Table analysis is part of the screen, not of the clock: running it
        // twice gives the same fields.
        analyzer.finish();
        for (index, row) in rows.iter().enumerate() {
            check(row, analyzer.fields(index))?;
        }
    }

    #[test]
    fn analysis_is_deterministic_and_reusable(
        rows in prop::collection::vec(any_row(), 1..30),
    ) {
        let run = |analyzer: &mut Analyzer| {
            analyzer.clear();
            for row in &rows {
                analyzer.push_row(row);
            }
            analyzer.finish();
            (0..rows.len())
                .map(|index| (analyzer.kind(index), analyzer.fields(index).to_vec()))
                .collect::<Vec<_>>()
        };
        let mut reused = Analyzer::new();
        let first = run(&mut reused);
        let second = run(&mut reused);
        let fresh = run(&mut Analyzer::new());
        prop_assert_eq!(&first, &second);
        prop_assert_eq!(&first, &fresh);
    }

    #[test]
    fn terminal_padding_never_changes_the_analysis(
        rows in prop::collection::vec(soup(), 1..20),
        padding in 1usize..300,
    ) {
        let padded: Vec<String> = rows
            .iter()
            .map(|row| format!("{row}{}", " ".repeat(padding)))
            .collect();
        let mut plain = Analyzer::new();
        let mut wide = Analyzer::new();
        for (row, padded) in rows.iter().zip(&padded) {
            plain.push_row(row);
            wide.push_row(padded);
        }
        plain.finish();
        wide.finish();
        for (index, row) in rows.iter().enumerate() {
            prop_assert_eq!(plain.fields(index), wide.fields(index), "{:?}", row);
            prop_assert_eq!(plain.kind(index), wide.kind(index));
        }
    }

    #[test]
    fn control_characters_make_a_row_opaque(
        prefix in soup(),
        control in prop::sample::select(vec!['\u{1b}', '\u{7}', '\u{8}', '\u{0}', '\u{7f}', '\r']),
        suffix in soup(),
    ) {
        let row = format!("{prefix}{control}{suffix}");
        let mut analyzer = Analyzer::new();
        analyzer.push_row(&row);
        analyzer.finish();
        prop_assert!(analyzer.fields(0).is_empty(), "{:?}", row);
        prop_assert!(matches!(analyzer.kind(0), LineKind::Opaque | LineKind::Blank));
    }

    #[test]
    fn rows_are_independent_of_unrelated_rows_that_follow(
        head in soup(),
        tail in prop::collection::vec(soup(), 0..10),
    ) {
        // Token-level facts about a row never depend on later output, except
        // the documented block promotions, which only add fields to the row
        // *before* deeper-indented text or an underline. A row followed by a
        // blank line is therefore stable.
        let mut alone = Analyzer::new();
        alone.push_row(&head);
        alone.push_row("");
        alone.finish();
        let mut followed = Analyzer::new();
        followed.push_row(&head);
        followed.push_row("");
        for row in &tail {
            followed.push_row(row);
        }
        followed.finish();
        prop_assert_eq!(alone.fields(0), followed.fields(0), "{:?}", head);
    }
}

#[test]
fn oversized_rows_are_never_analyzed() {
    let mut analyzer = Analyzer::new();
    let huge = format!("{} 2707 kB", "x".repeat(MAX_ROW_BYTES + 1));
    analyzer.push_row(&huge);
    analyzer.push_row("Download size: 2707 kB");
    analyzer.finish();
    assert!(analyzer.fields(0).is_empty());
    assert_eq!(analyzer.kind(0), LineKind::Opaque);
    assert!(!analyzer.fields(1).is_empty());
}

#[test]
fn row_count_is_bounded_but_indices_stay_aligned() {
    let mut analyzer = Analyzer::new();
    for index in 0..MAX_ROWS + 50 {
        assert_eq!(analyzer.push_row("Total: 3 kB"), index);
    }
    analyzer.finish();
    assert!(!analyzer.fields(MAX_ROWS - 1).is_empty());
    assert!(analyzer.fields(MAX_ROWS).is_empty());
    assert_eq!(analyzer.kind(MAX_ROWS + 49), LineKind::Opaque);
    // Out-of-range reads are safe.
    assert!(analyzer.fields(usize::MAX).is_empty());
    assert_eq!(analyzer.kind(usize::MAX), LineKind::Opaque);
}

#[test]
fn a_boundary_stops_diff_and_diagnostic_state() {
    let mut analyzer = Analyzer::new();
    analyzer.push_row("diff --git a/x b/x");
    analyzer.push_row("@@ -1,2 +1,2 @@");
    analyzer.boundary();
    analyzer.push_row("-not a removal any more");
    analyzer.finish();
    assert_eq!(analyzer.kind(0), LineKind::Diff);
    assert_ne!(analyzer.kind(2), LineKind::Diff);
}

#[test]
fn every_field_budget_holds_for_pathological_rows() {
    let numbers = (0..2000)
        .map(|n| n.to_string())
        .collect::<Vec<_>>()
        .join(" ");
    let mut analyzer = Analyzer::new();
    analyzer.push_row(&numbers);
    analyzer.finish();
    assert!(analyzer.fields(0).len() <= MAX_FIELDS_PER_ROW);
}
