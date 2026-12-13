//! Explicit rule behaviour, including regressions found while tuning the
//! engine against real-shaped corpora.

use automexia_ui_model::output_structure::{
    Analyzer, CredentialKind, FieldRole, LineKind,
};

struct Screen {
    rows: Vec<String>,
    analyzer: Analyzer,
}

fn screen(rows: &[&str]) -> Screen {
    let mut analyzer = Analyzer::new();
    for row in rows {
        analyzer.push_row(row);
    }
    analyzer.finish();
    Screen {
        rows: rows.iter().map(|row| (*row).to_owned()).collect(),
        analyzer,
    }
}

impl Screen {
    fn kind(&self, row: usize) -> LineKind {
        self.analyzer.kind(row)
    }

    fn fields(&self, row: usize) -> Vec<(&str, FieldRole)> {
        self.analyzer
            .fields(row)
            .iter()
            .map(|field| {
                (
                    &self.rows[row][field.start as usize..field.end as usize],
                    field.role,
                )
            })
            .collect()
    }

    fn has(&self, row: usize, text: &str, role: FieldRole) -> bool {
        self.fields(row).contains(&(text, role))
    }

    fn role_of(&self, row: usize, text: &str) -> Option<FieldRole> {
        self.fields(row)
            .into_iter()
            .find_map(|(field, role)| (field == text).then_some(role))
    }
}

#[test]
fn a_progress_line_over_a_long_rule_is_not_a_setext_heading() {
    let s = screen(&["[ 45%] Building object", &"-".repeat(60)]);
    assert_ne!(s.kind(0), LineKind::Heading);
    assert_eq!(s.kind(1), LineKind::Rule);
}

#[test]
fn a_title_with_a_matching_underline_is_a_heading() {
    let s = screen(&["Section Title", "-------------", "body text here"]);
    assert_eq!(s.kind(0), LineKind::Heading);
    assert!(s.has(0, "Section Title", FieldRole::Heading));
    let s = screen(&["Title", "=====", "body"]);
    assert_eq!(s.kind(0), LineKind::Heading);
}

#[test]
fn table_headers_and_ready_columns_are_not_statuses() {
    let s = screen(&["NAME   READY   STATUS   AGE"]);
    assert!(s.fields(0).is_empty());
}

#[test]
fn file_permissions_are_not_flags() {
    let s = screen(&["-rw-r--r-- 1 user user 4096 notes.txt"]);
    assert!(s.fields(0).iter().all(|(_, role)| *role != FieldRole::Flag));
    assert!(s.has(0, "4096", FieldRole::Number));
}

#[test]
fn logfmt_level_values_keep_their_status_role() {
    let s = screen(&["level=warn msg=\"slow\" took=2s", "lvl=error code=500"]);
    assert!(s.has(0, "level", FieldRole::Label));
    assert!(s.has(0, "warn", FieldRole::Warning));
    assert!(s.has(0, "2s", FieldRole::Duration));
    assert!(s.has(1, "error", FieldRole::Error));
    assert!(s.has(1, "500", FieldRole::Number));
}

#[test]
fn headings_keep_urls_and_paths_as_their_own_values() {
    let s = screen(&["==> Downloading https://example.invalid/pkg-1.0.tar.gz"]);
    assert_eq!(s.kind(0), LineKind::Heading);
    assert!(s.has(0, "Downloading", FieldRole::Heading));
    assert!(s.has(0, "https://example.invalid/pkg-1.0.tar.gz", FieldRole::Url));
}

#[test]
fn markdown_table_rows_are_not_diagnostic_gutters() {
    let s = screen(&["| Name | Size |", "|------|------|", "| a    | 12   |"]);
    for row in 0..3 {
        assert_ne!(s.kind(row), LineKind::Diagnostic, "row {row}");
    }
}

#[test]
fn a_gutter_only_continues_a_numbered_diagnostic() {
    let s = screen(&[
        " --> src/lib.rs:3:1",
        "  |",
        "3 | let x = 1;",
        "  |     ^ here",
    ]);
    for row in 0..4 {
        assert_eq!(s.kind(row), LineKind::Diagnostic, "row {row}");
    }
    assert!(s.has(0, "src/lib.rs", FieldRole::Path));
    assert!(s.fields(3).iter().any(|(text, _)| text.starts_with('^')));
}

#[test]
fn capitalized_command_descriptions_are_not_item_lists() {
    let s = screen(&[
        "Commands:",
        "  build       Build the project",
        "  help        Help about any command",
    ]);
    assert_eq!(s.kind(0), LineKind::Heading);
    assert_ne!(s.kind(1), LineKind::Items);
    assert_ne!(s.kind(2), LineKind::Items);
}

#[test]
fn bare_tokens_under_a_heading_are_items() {
    let s = screen(&["Installing:", "  alpha beta gamma", "", "Done"]);
    assert_eq!(s.kind(0), LineKind::Heading);
    assert_eq!(s.kind(1), LineKind::Items);
    assert!(s.has(1, "alpha", FieldRole::Item));
    assert!(s.has(1, "gamma", FieldRole::Item));
    // Indentation alone, without a heading, promotes nothing.
    let s = screen(&["Some text", "  alpha beta gamma"]);
    assert_ne!(s.kind(1), LineKind::Items);
}

#[test]
fn three_rows_with_one_shape_share_a_leading_action() {
    let s = screen(&[
        "Frobbing alpha 1.0",
        "Frobbing beta 2.0",
        "Frobbing gamma 3.0",
    ]);
    for row in 0..3 {
        assert!(s.has(row, "Frobbing", FieldRole::Phase), "row {row}");
        assert_eq!(s.kind(row), LineKind::Action);
    }
    // Two rows are a coincidence, not a pattern, and plain verbs stay plain.
    let s = screen(&["Frobbing alpha", "Frobbing beta"]);
    assert!(!s.has(0, "Frobbing", FieldRole::Phase));
}

#[test]
fn subject_sits_beside_its_version_even_past_an_architecture() {
    let s = screen(&[
        "Get:1 http://repo.invalid/ stable/main amd64 widget amd64 2.4.1-3 [12 kB]",
    ]);
    assert!(s.has(0, "widget", FieldRole::Subject));
    assert!(s.has(0, "2.4.1-3", FieldRole::Version));
    assert_eq!(s.role_of(0, "amd64"), Some(FieldRole::Muted));
    let s = screen(&["lodash@4.17.21 and name==1.2.3 and tool-1.0.2"]);
    assert!(s.has(0, "lodash", FieldRole::Subject));
    assert!(s.has(0, "4.17.21", FieldRole::Version));
    assert!(s.has(0, "name", FieldRole::Subject));
    assert!(s.has(0, "1.2.3", FieldRole::Version));
}

#[test]
fn zero_counts_are_quiet_and_other_counts_are_numbers() {
    let s = screen(&["Total: 0", "Total: 7", "0 files, 3 files"]);
    assert!(s.has(0, "0", FieldRole::Zero));
    assert!(s.has(1, "7", FieldRole::Number));
    assert!(s.has(2, "0", FieldRole::Zero));
    assert!(s.has(2, "3", FieldRole::Number));
}

#[test]
fn diffs_color_only_inside_a_diff() {
    let s = screen(&[
        "-removed outside a diff",
        "+added outside a diff",
        "diff --git a/f b/f",
        "@@ -1 +1 @@",
        "-old",
        "+new",
        " context",
    ]);
    assert!(s
        .fields(0)
        .iter()
        .all(|(_, role)| *role != FieldRole::Removed));
    assert!(s
        .fields(1)
        .iter()
        .all(|(_, role)| *role != FieldRole::Added));
    assert!(s.has(4, "-old", FieldRole::Removed));
    assert!(s.has(5, "+new", FieldRole::Added));
    assert!(s.has(3, "@@ -1 +1 @@", FieldRole::Hunk));
    assert_eq!(s.kind(6), LineKind::Diff);
    assert!(s.fields(6).is_empty());
}

#[test]
fn confirmation_prompts_mark_their_choice_group() {
    for prompt in [
        "Continue? [Y/n]",
        "Proceed (y/n)?",
        "Overwrite file? [y/N] ",
    ] {
        let s = screen(&[prompt]);
        assert_eq!(s.kind(0), LineKind::Prompt, "{prompt}");
        assert!(
            s.fields(0)
                .iter()
                .any(|(_, role)| *role == FieldRole::Prompt),
            "{prompt}"
        );
    }
    // A path-like fragment is not a choice group.
    let s = screen(&["copy and/or move the files"]);
    assert_ne!(s.kind(0), LineKind::Prompt);
}

#[test]
fn level_words_need_context_so_prose_is_not_recolored() {
    let s = screen(&[
        "ERROR connection refused",
        "an error occurred while reading",
        "error: could not compile",
        "The OK button is below",
    ]);
    assert!(s.has(0, "ERROR", FieldRole::Error));
    assert!(s
        .fields(1)
        .iter()
        .all(|(_, role)| *role != FieldRole::Error));
    assert!(s.has(2, "error:", FieldRole::Error));
}

#[test]
fn timestamps_and_levels_make_a_log_line() {
    let s = screen(&["2026-12-10 09:36:35 WARN disk at 91%"]);
    assert_eq!(s.kind(0), LineKind::Log);
    assert!(s.has(0, "2026-12-10 09:36:35", FieldRole::Timestamp));
    assert!(s.has(0, "WARN", FieldRole::Warning));
    assert!(s.has(0, "91%", FieldRole::Percent));
}

#[test]
fn paths_split_their_line_and_column_suffix() {
    let s =
        screen(&["see ./src/main.rs:12:5 and C:\\Users\\dev\\notes.txt and /etc/hosts"]);
    assert!(s.has(0, "./src/main.rs", FieldRole::Path));
    assert!(s.has(0, "12", FieldRole::Number));
    assert!(s.has(0, "5", FieldRole::Number));
    assert!(s.has(0, "C:\\Users\\dev\\notes.txt", FieldRole::Path));
    assert!(s.has(0, "/etc/hosts", FieldRole::Path));
}

#[test]
fn network_values_are_recognized() {
    let s = screen(&[
        "listen 10.0.0.5:5432 via fe80::1 on aa:bb:cc:dd:ee:ff net 192.168.1.0/24",
    ]);
    for value in [
        "10.0.0.5:5432",
        "fe80::1",
        "aa:bb:cc:dd:ee:ff",
        "192.168.1.0/24",
    ] {
        assert!(s.has(0, value, FieldRole::Network), "{value}");
    }
}

#[test]
fn credential_prompts_style_the_secret_word_and_the_account_it_is_for() {
    let s = screen(&[
        "[sudo] password for alice:",
        "Enter passphrase for key '/home/alice/.ssh/id_ed25519':",
        "Username for 'https://git.example.invalid':",
        "alice@build-01's password:",
        "Verification code:",
        "[sudo: authenticate] Password:",
    ]);
    for row in 0..6 {
        assert_eq!(s.kind(row), LineKind::Credential, "{}", s.rows[row]);
    }
    assert!(s.has(0, "[sudo]", FieldRole::Muted));
    assert!(s.has(0, "password", FieldRole::Credential));
    assert!(s.has(0, "alice", FieldRole::Subject));
    assert!(s.has(1, "passphrase", FieldRole::Credential));
    assert!(s.has(1, "'/home/alice/.ssh/id_ed25519'", FieldRole::Path));
    assert!(s.has(2, "Username", FieldRole::Identity));
    assert!(s.has(3, "alice@build-01", FieldRole::Subject));
    assert!(s.has(3, "password", FieldRole::Credential));
    assert!(s.has(4, "Verification code", FieldRole::Credential));
    assert!(s.has(5, "[sudo: authenticate]", FieldRole::Muted));
    assert_eq!(
        s.analyzer.credential(0).map(|prompt| prompt.kind),
        Some(CredentialKind::Secret)
    );
    assert_eq!(
        s.analyzer.credential(2).map(|prompt| prompt.kind),
        Some(CredentialKind::Identity)
    );
    assert_eq!(
        s.analyzer.credential(4).map(|prompt| prompt.kind),
        Some(CredentialKind::Code)
    );
}

#[test]
fn whatever_follows_a_credential_label_is_never_styled_or_reported() {
    // A program that echoes the answer puts it right after the label. The
    // answer can look like any value the engine recognises.
    let answers = [
        "hunter2",
        "123456",
        "12.5",
        "https://example.invalid/x?token=abc",
        "1.2.3",
        "10.0.0.1:22",
        "2026-12-10",
        "[Y/n]",
        "error: nope",
        "/etc/passwd",
        "5s",
        "40%",
        "--flag",
        // Assembled in pieces so secret scanners never see a token-shaped literal.
        concat!("gh", "p_", "0123456789abcdef0123456789abcdef0123"),
        "a, b, c",
        "'quoted answer'",
        "\u{4e2d}\u{6587}",
    ];
    for label in [
        "Password:",
        "[sudo] password for alice:",
        "Enter passphrase for key '/home/alice/.ssh/id_ed25519':",
        "Verification code:",
        "Username for 'https://git.example.invalid':",
    ] {
        let bare = screen(&[label]);
        assert_eq!(bare.kind(0), LineKind::Credential, "{label}");
        for answer in answers {
            let row = format!("{label} {answer}");
            let s = screen(&[row.as_str()]);
            assert_eq!(s.kind(0), LineKind::Credential, "{row}");
            assert_eq!(s.fields(0), bare.fields(0), "{row}");
            for field in s.analyzer.fields(0) {
                assert!(
                    (field.end as usize) <= label.len(),
                    "styled the answer in {row:?}"
                );
            }
        }
    }
}

#[test]
fn only_a_prompt_that_asks_gets_an_icon() {
    let s = screen(&[
        "[sudo] password for alice:",
        "Password:",
        "Password: hunter2",
        "Username for 'https://git.example.invalid': alice",
        "Token: 512",
        "Enter token: abc",
    ]);
    let icon = |row| s.analyzer.credential(row).map(|prompt| prompt.icon);
    assert_eq!(icon(0), Some(true));
    assert_eq!(icon(1), Some(true));
    assert_eq!(icon(2), Some(false), "a printed fact is not asking");
    assert_eq!(icon(3), Some(true), "worded as a request, answer echoed");
    assert_eq!(icon(4), Some(false));
    assert_eq!(icon(5), Some(true));
}

#[test]
fn reports_messages_and_prose_about_credentials_are_not_prompts() {
    for row in [
        "Password policy: at least 12 characters",
        "Password changed: yes",
        "Password hash: $6$abc",
        "Using password: YES",
        "passwd: password updated successfully",
        "password: forgot",
        "The password is wrong:",
        "Password authentication failed for user postgres:",
        "Note: your password: stays secret",
        "Tip: use a strong password.",
        "Tokens: 512",
        "Total tokens used: 512",
        "Token expires: 10m",
        "Forgot your password?",
        "Reset password:",
        "Enter 6-digit code:",
        "User:",
        "  --password <PASSWORD>  Password:",
        "--password: option",
        "Changing password for alice.",
    ] {
        let s = screen(&[row]);
        assert_ne!(s.kind(0), LineKind::Credential, "{row}");
        assert!(s.analyzer.credential(0).is_none(), "{row}");
        assert!(
            s.fields(0).iter().all(|(_, role)| !matches!(
                role,
                FieldRole::Credential | FieldRole::Identity
            )),
            "{row}"
        );
    }
}

#[test]
fn a_credential_prompt_ends_diagnostic_and_diff_context() {
    let mut analyzer = Analyzer::new();
    analyzer.push_row("error: could not authenticate");
    analyzer.push_row("[sudo] password for alice:");
    analyzer.push_row("  | continues");
    analyzer.finish();
    assert_eq!(analyzer.kind(1), LineKind::Credential);
    assert_ne!(analyzer.kind(2), LineKind::Diagnostic);
}

#[test]
fn the_ssh_host_key_question_is_a_confirmation_prompt() {
    let s =
        screen(&["Are you sure you want to continue connecting (yes/no/[fingerprint])?"]);
    assert_eq!(s.kind(0), LineKind::Prompt);
    assert!(s.has(0, "(yes/no/[fingerprint])", FieldRole::Prompt));
}

#[test]
fn a_choice_group_is_any_short_answer_list_that_offers_yes_and_no() {
    for group in [
        "[Y/n]",
        "(y/N)",
        "[yes/no]",
        "[y/d/N]",
        "(y/n/a/q)",
        "[Yes/no/all]",
        "[y,n,q,a,d,j,J,g,/,e,?]",
        "(yes/no/[fingerprint])",
    ] {
        let row = format!("Apply the change? {group}");
        let s = screen(&[row.as_str()]);
        assert_eq!(s.kind(0), LineKind::Prompt, "{row}");
        assert_eq!(s.role_of(0, group), Some(FieldRole::Prompt), "{row}");
        assert_eq!(
            s.role_of(0, "Apply the change?"),
            Some(FieldRole::Phase),
            "{row}"
        );
    }
    // Lists that are not a yes/no question stay plain.
    for group in [
        "[a/b]",
        "[1/2]",
        "[y]",
        "[yes]",
        "[n/no]",
        "[y/n/maybe-so-much]",
    ] {
        let row = format!("Apply the change? {group}");
        let s = screen(&[row.as_str()]);
        assert_ne!(s.kind(0), LineKind::Prompt, "{row}");
    }
}

#[test]
fn a_request_prompt_styles_its_verb_its_answers_and_its_hint() {
    let s = screen(&[
        "Enter a value (default: 8080):",
        "Select an option [1-4]:",
        "Type 'yes' to confirm:",
        "Please enter a project name:",
        "Choose a color?",
    ]);
    for row in 0..5 {
        assert_eq!(s.kind(row), LineKind::Prompt, "{}", s.rows[row]);
    }
    assert!(s.has(0, "Enter", FieldRole::Phase));
    assert!(s.has(0, "(default: 8080)", FieldRole::Muted));
    assert!(s.has(1, "[1-4]", FieldRole::Prompt));
    assert!(s.has(2, "'yes'", FieldRole::Prompt));
    assert!(s.has(3, "Please enter", FieldRole::Phase));
    assert!(s.has(4, "Choose", FieldRole::Phase));
}

#[test]
fn a_request_verb_is_only_a_prompt_when_the_row_asks_for_something() {
    let s = screen(&[
        "Enter the matrix.",
        "Enter your name",
        "Type checking passed.",
        "Type mismatch: expected int",
        "Select: failed",
        "Enter: foo",
        "enter a value:",
        "Select",
    ]);
    for row in [0, 1, 2, 7] {
        assert_eq!(s.kind(row), LineKind::Plain, "{}", s.rows[row]);
    }
    // A label with a value is a fact, not a prompt.
    for row in [3, 4, 5] {
        assert_eq!(s.kind(row), LineKind::KeyValue, "{}", s.rows[row]);
    }
    assert_ne!(s.kind(6), LineKind::Prompt);
}

#[test]
fn a_press_key_prompt_names_its_keys() {
    let s = screen(&[
        "Press any key to continue...",
        "Press Enter to continue or Ctrl-C to abort.",
        "Press <Enter> to accept the default, or ^C to cancel",
        "Press Ctrl+Alt+Del to restart",
        "Press q to quit",
    ]);
    for row in 0..5 {
        assert_eq!(s.kind(row), LineKind::Prompt, "{}", s.rows[row]);
        assert!(s.has(row, "Press", FieldRole::Phase), "{}", s.rows[row]);
    }
    assert!(s.has(0, "any key", FieldRole::Prompt));
    assert!(s.has(1, "Enter", FieldRole::Prompt));
    assert!(s.has(1, "Ctrl-C", FieldRole::Prompt));
    assert!(s.has(2, "<Enter>", FieldRole::Prompt));
    assert!(s.has(2, "^C", FieldRole::Prompt));
    assert!(s.has(3, "Ctrl+Alt+Del", FieldRole::Prompt));
    assert!(s.has(4, "q", FieldRole::Prompt));
}

#[test]
fn press_is_only_a_prompt_when_a_key_is_named() {
    let s = screen(&[
        "Press release notes are published on Monday.",
        "Press the button on the left to start.",
        "Press ENTER or type command to continue",
        "Press to continue",
        "Press the to continue",
    ]);
    for row in 0..5 {
        assert_eq!(s.kind(row), LineKind::Plain, "{}", s.rows[row]);
    }
}

#[test]
fn a_question_that_asks_whether_to_go_on_is_a_prompt() {
    let s = screen(&[
        "Do you want to continue?",
        "Would you like to install the plugin?",
        "Are you sure?",
        "Should I proceed?",
        "Continue anyway?",
        "Proceed?",
        "OK to proceed?",
    ]);
    for row in 0..7 {
        assert_eq!(s.kind(row), LineKind::Prompt, "{}", s.rows[row]);
        let whole = s.rows[row].clone();
        assert_eq!(s.fields(row), vec![(whole.as_str(), FieldRole::Phase)]);
    }
}

#[test]
fn an_ordinary_question_is_not_a_prompt() {
    let s = screen(&[
        "Why does this happen?",
        "What is a terminal?",
        "Do you have any questions?",
        "Are you coming to the meeting?",
        "Is this the real life?",
        "Can I help you with something?",
        "Should we split the module? Maybe not.",
        "Hit the road, Jack?",
    ]);
    for row in 0..8 {
        assert_eq!(s.kind(row), LineKind::Plain, "{}", s.rows[row]);
    }
}

#[test]
fn a_question_list_entry_gets_a_marker_a_question_and_a_muted_hint() {
    let s = screen(&[
        "? What is your project name? (my-app)",
        "? Choose a template: (Use arrow keys)",
        "? What is your name? Bob",
        "? src/main.rs",
        "? Select a thing",
    ]);
    for row in 0..3 {
        assert_eq!(s.kind(row), LineKind::Prompt, "{}", s.rows[row]);
        assert!(s.has(row, "?", FieldRole::Prompt));
    }
    assert!(s.has(0, "What is your project name?", FieldRole::Phase));
    assert!(s.has(0, "(my-app)", FieldRole::Muted));
    assert!(s.has(1, "Choose a template:", FieldRole::Phase));
    assert!(s.has(1, "(Use arrow keys)", FieldRole::Muted));
    // An answer already given is left as printed.
    assert!(s.has(2, "What is your name?", FieldRole::Phase));
    assert_eq!(s.role_of(2, "Bob"), None);
    // A path after a bare `?` (VCS status) or a phrase without a question is plain.
    assert_ne!(s.kind(3), LineKind::Prompt);
    assert_eq!(s.kind(4), LineKind::Plain);
}

#[test]
fn checkboxes_are_green_when_ticked_and_quiet_when_not() {
    let s = screen(&[
        "[x] build step",
        "[ ] deploy step",
        "- [x] write the parser",
        "- [ ] write the docs",
        " (*) Linting",
        " ( ) Testing",
        "\u{25c9} checked",
        "\u{25ef} unchecked",
    ]);
    for row in 0..8 {
        assert_eq!(s.kind(row), LineKind::ListItem, "{}", s.rows[row]);
    }
    assert!(s.has(0, "[x]", FieldRole::Success));
    assert!(s.has(1, "[ ]", FieldRole::Muted));
    assert!(s.has(2, "-", FieldRole::Marker));
    assert!(s.has(2, "[x]", FieldRole::Success));
    assert!(s.has(3, "[ ]", FieldRole::Muted));
    assert!(s.has(4, "(*)", FieldRole::Success));
    assert!(s.has(5, "( )", FieldRole::Muted));
    assert!(s.has(6, "\u{25c9}", FieldRole::Success));
    assert!(s.has(7, "\u{25ef}", FieldRole::Muted));
}

#[test]
fn a_box_without_a_label_or_inside_a_sentence_is_not_a_checkbox() {
    let s = screen(&["[ ]", "(*) ", "config [x] set", "[x]=1", "[ ]x"]);
    for row in 0..5 {
        assert_ne!(s.kind(row), LineKind::ListItem, "{}", s.rows[row]);
        assert!(
            s.fields(row)
                .iter()
                .all(|(_, role)| *role != FieldRole::Success),
            "{}",
            s.rows[row]
        );
    }
}

#[test]
fn a_highlighted_menu_entry_needs_the_options_beside_it() {
    let menu = screen(&["\u{276f} npm", "  yarn", "  pnpm"]);
    assert_eq!(menu.kind(0), LineKind::Prompt);
    assert!(menu.has(0, "\u{276f}", FieldRole::Prompt));
    assert!(menu.has(0, "npm", FieldRole::Prompt));
    assert_eq!(menu.kind(1), LineKind::Items);
    assert!(menu.has(2, "pnpm", FieldRole::Item));

    // The highlighted entry may sit anywhere in the list.
    let middle = screen(&["  React", "\u{276f} Vue", "  Svelte"]);
    assert_eq!(middle.kind(1), LineKind::Prompt);
    assert_eq!(middle.kind(0), LineKind::Items);
    assert_eq!(middle.kind(2), LineKind::Items);

    // A marker alone is plain.
    let alone = screen(&["\u{276f} cargo build"]);
    assert_eq!(alone.kind(0), LineKind::Plain);
}

#[test]
fn a_quote_marker_needs_two_options_to_be_a_menu() {
    // `>` also quotes text, so one indented continuation line is not enough.
    let quote = screen(&["> quoted line", "  with a continuation"]);
    assert_ne!(quote.kind(0), LineKind::Prompt);
    assert_ne!(quote.kind(1), LineKind::Items);
    let menu = screen(&["> React", "  Vue", "  Svelte"]);
    assert_eq!(menu.kind(0), LineKind::Prompt);
    assert_eq!(menu.kind(2), LineKind::Items);
    // Wrapped sentences under a quote are not options.
    let wrapped = screen(&[
        "> Note that the quoted text wraps",
        "  onto a second line that keeps going on and on and on",
        "  and then a third line that does the same thing again",
    ]);
    assert_ne!(wrapped.kind(0), LineKind::Prompt);
    // Rows at other indents are not options.
    let far = screen(&["\u{276f} npm", "      yarn", "      pnpm"]);
    assert_ne!(far.kind(0), LineKind::Prompt);
}

#[test]
fn a_progress_bar_marks_its_fill_and_mutes_the_rest() {
    let s = screen(&[
        "Downloading  [=========>          ] 45% 3.2MB/s",
        "45%|\u{2588}\u{2588}\u{2588}\u{2588}\u{258c}     | 450/1000 [00:12<00:14, 38.2it/s]",
        "\u{2588}\u{2588}\u{2588}\u{2588}\u{2588}\u{2588}\u{2591}\u{2591}\u{2591}\u{2591} 60%",
        "[#####     ] 50%",
        "[----->    ] 33%",
    ]);
    assert!(s.has(0, "=========>", FieldRole::Percent));
    assert!(s.has(0, "[", FieldRole::Muted));
    assert!(s.has(0, "]", FieldRole::Muted));
    assert!(s.has(0, "45%", FieldRole::Percent));
    assert!(s.has(0, "3.2MB/s", FieldRole::Size));
    assert!(s.has(1, "45%", FieldRole::Percent));
    assert!(s.has(
        1,
        "\u{2588}\u{2588}\u{2588}\u{2588}\u{258c}",
        FieldRole::Percent
    ));
    assert!(s.has(1, "450/1000", FieldRole::Counter));
    assert!(s.has(1, "00:12<00:14", FieldRole::Duration));
    assert!(s.has(1, "38.2it/s", FieldRole::Number));
    assert!(s.has(
        2,
        "\u{2588}\u{2588}\u{2588}\u{2588}\u{2588}\u{2588}",
        FieldRole::Percent
    ));
    assert!(s.has(2, "\u{2591}\u{2591}\u{2591}\u{2591}", FieldRole::Muted));
    assert!(s.has(3, "#####", FieldRole::Percent));
    assert!(s.has(4, "----->", FieldRole::Percent));
}

#[test]
fn a_bracketed_word_is_a_bar_only_when_it_is_filled_like_one() {
    let s = screen(&[
        "[INFO] starting",
        "[x] shipped",
        "[ ] pending",
        "|------|------|",
        "|======|======|",
        "[***] hidden",
        "[==] short",
        "[=====> never closed",
        "| name | size |",
        "[ 45%] Building object",
    ]);
    for row in 0..10 {
        assert!(
            s.fields(row)
                .iter()
                .all(|(_, role)| !matches!(role, FieldRole::Percent)
                    || s.rows[row].contains('%')),
            "{}",
            s.rows[row]
        );
    }
    assert_eq!(s.role_of(3, "|------|------|"), None);
    assert_eq!(s.role_of(4, "|======|======|"), None);
    assert_eq!(s.role_of(5, "***"), None);
    assert_eq!(s.role_of(6, "=="), None);
    assert_eq!(s.role_of(7, "=====>"), None);
}

#[test]
fn a_spinner_glyph_marks_work_in_progress_and_its_action() {
    let s = screen(&[
        "\u{280b} Installing dependencies...",
        "\u{25d0} Fetching metadata",
        "\u{280b}",
    ]);
    assert_eq!(s.kind(0), LineKind::Action);
    assert!(s.has(0, "\u{280b}", FieldRole::Info));
    assert!(s.has(0, "Installing", FieldRole::Phase));
    assert!(s.has(1, "\u{25d0}", FieldRole::Info));
    assert!(s.has(1, "Fetching", FieldRole::Phase));
    assert_ne!(s.kind(2), LineKind::Action);
}

#[test]
fn a_step_prefix_names_the_action_that_follows() {
    let s = screen(&[
        "[1/4] Resolving packages...",
        "(2/3) Installing widget (1.2.3-1)",
        "[ 45%] Building CXX object src/main.o",
        "#5 [2/4] RUN apt-get update",
        "#5 CACHED",
        "Resolving packages...",
        "3/8 Resolving packages",
    ]);
    for (row, word) in [
        (0, "Resolving"),
        (1, "Installing"),
        (2, "Building"),
        (3, "RUN"),
        (4, "CACHED"),
    ] {
        assert_eq!(s.kind(row), LineKind::Action, "{}", s.rows[row]);
        assert!(s.has(row, word, FieldRole::Phase), "{}", s.rows[row]);
    }
    // Without a prefix a bare verb is still left alone.
    assert_eq!(s.role_of(5, "Resolving"), None);
    assert_eq!(s.role_of(6, "Resolving"), None);
}

#[test]
fn a_step_word_with_a_counter_is_the_phase() {
    let s = screen(&[
        "Step 3/9 : RUN apt-get update",
        "Attempt 2/5",
        "Step one is to wait.",
        "Step 3",
        " ---> Running in 4f2a9c1b7d3e",
    ]);
    assert!(s.has(0, "Step", FieldRole::Phase));
    assert!(s.has(1, "Attempt", FieldRole::Phase));
    assert_eq!(s.role_of(2, "Step"), None);
    assert_eq!(s.role_of(3, "Step"), None);
    assert!(s.has(4, "--->", FieldRole::Marker));
}

#[test]
fn rates_and_size_ratios_are_values_and_paths_stay_paths() {
    let s = screen(&[
        "Speed 3.2MB/s 38.2it/s 12.3MB/45.6MB 00:12<00:14 450/1000",
        "Speed 2000 req/s and 1.5 GiB/s",
        "See src/main.rs and docs/a/b and 2026/12/10",
    ]);
    assert!(s.has(0, "3.2MB/s", FieldRole::Size));
    assert!(s.has(0, "38.2it/s", FieldRole::Number));
    assert!(s.has(0, "12.3MB/45.6MB", FieldRole::Size));
    assert!(s.has(0, "00:12<00:14", FieldRole::Duration));
    assert!(s.has(0, "450/1000", FieldRole::Counter));
    assert!(s.has(1, "2000 req/s", FieldRole::Number));
    assert!(s.has(1, "1.5 GiB/s", FieldRole::Size));
    assert!(s.has(2, "src/main.rs", FieldRole::Path));
    assert!(s.has(2, "docs/a/b", FieldRole::Path));
    assert_ne!(s.role_of(2, "2026/12/10"), Some(FieldRole::Size));
}

#[test]
fn completion_words_are_success_only_where_they_report_an_end() {
    let s = screen(&[
        "Done in 3.4s.",
        "All done!",
        "Pull complete",
        "Installation complete",
        "transferring context: 2B done",
        "a1b2c3d4e5f6: Pull complete",
        "Complete the following steps:",
        "Please complete the form below.",
        "I am done.",
        "Done with that, thanks",
    ]);
    assert!(s.has(0, "Done", FieldRole::Success));
    assert!(s.has(1, "done", FieldRole::Success));
    assert!(s.has(2, "complete", FieldRole::Success));
    assert!(s.has(3, "complete", FieldRole::Success));
    assert!(s.has(4, "done", FieldRole::Success));
    assert!(s.has(5, "complete", FieldRole::Success));
    for row in 6..10 {
        assert!(
            s.fields(row)
                .iter()
                .all(|(_, role)| *role != FieldRole::Success),
            "{}",
            s.rows[row]
        );
    }
}

#[test]
fn a_python_frame_names_its_file_line_and_function() {
    let s = screen(&[
        "  File \"/srv/app/main.py\", line 7, in main",
        "  File \"app.py\", line 12, in <module>",
        "  File \"app.py\", line 12",
    ]);
    for row in 0..3 {
        assert_eq!(s.kind(row), LineKind::Diagnostic, "{}", s.rows[row]);
        assert!(s.has(row, "File", FieldRole::Muted));
        assert!(s.has(row, "line", FieldRole::Muted));
    }
    assert!(s.has(0, "/srv/app/main.py", FieldRole::Path));
    assert!(s.has(0, "7", FieldRole::Number));
    assert!(s.has(0, "main", FieldRole::Subject));
    assert!(s.has(1, "<module>", FieldRole::Subject));
    assert_eq!(s.role_of(2, "in"), None);
}

#[test]
fn a_python_frame_function_never_starts_or_ends_on_whitespace() {
    // Found by the property test: extra spaces before the function name.
    let s = screen(&["  File \"x.py\", line 3, in  2707 "]);
    assert!(s.has(0, "2707", FieldRole::Subject));
    for (text, _) in s.fields(0) {
        assert_eq!(text, text.trim());
    }
}

#[test]
fn an_at_frame_names_its_callee_and_its_place() {
    let s = screen(&[
        "\tat com.example.Main.run(Main.java:42)",
        "    at handler (/srv/app/index.js:14:22)",
        "    at Layer.handle [as handle_request] (/srv/app/layer.js:95:5)",
        "    at new Promise (<anonymous>)",
        "\tat jdk.internal.Native.invoke0(Native Method)",
        "    at /srv/app/server.js:3:1",
        "   at App.Program.Main(String[] args) in /srv/app/Program.cs:line 14",
        "             at ./src/main.rs:12:5",
    ]);
    for row in 0..8 {
        assert_eq!(s.kind(row), LineKind::Diagnostic, "{}", s.rows[row]);
        assert!(s.has(row, "at", FieldRole::Muted), "{}", s.rows[row]);
    }
    assert!(s.has(0, "com.example.Main.run", FieldRole::Subject));
    assert!(s.has(0, "Main.java", FieldRole::Path));
    assert!(s.has(0, "42", FieldRole::Number));
    assert!(s.has(1, "handler", FieldRole::Subject));
    assert!(s.has(1, "/srv/app/index.js", FieldRole::Path));
    assert!(s.has(1, "14", FieldRole::Number));
    assert!(s.has(1, "22", FieldRole::Number));
    assert!(s.has(2, "Layer.handle [as handle_request]", FieldRole::Subject));
    assert!(s.has(3, "<anonymous>", FieldRole::Muted));
    assert!(s.has(4, "Native Method", FieldRole::Muted));
    assert!(s.has(5, "/srv/app/server.js", FieldRole::Path));
    assert!(s.has(6, "App.Program.Main(String[] args)", FieldRole::Subject));
    assert!(s.has(6, "/srv/app/Program.cs", FieldRole::Path));
    assert!(s.has(6, "14", FieldRole::Number));
    assert!(s.has(7, "./src/main.rs", FieldRole::Path));
}

#[test]
fn at_is_only_a_frame_marker_when_a_place_follows() {
    let s = screen(&[
        "at the end of the day we ship",
        "at least 3 files changed",
        "at foo (bar:1)",
        "at",
    ]);
    for row in 0..4 {
        assert_ne!(s.kind(row), LineKind::Diagnostic, "{}", s.rows[row]);
        assert_eq!(s.role_of(row, "at"), None, "{}", s.rows[row]);
    }
}

#[test]
fn an_error_type_that_opens_a_report_is_an_error() {
    let s = screen(&[
        "ValueError: bad input",
        "Caused by: java.io.IOException: disk full",
        "Unhandled exception. System.NullReferenceException: boom",
        "FAILED tests/test_api.py::test_login - AssertionError: 401 != 200",
        "DeprecationWarning: the imp module is deprecated",
        "Error: plain",
    ]);
    assert!(s.has(0, "ValueError:", FieldRole::Error));
    assert!(s.has(1, "java.io.IOException:", FieldRole::Error));
    assert!(s.has(2, "System.NullReferenceException:", FieldRole::Error));
    assert!(s.has(3, "AssertionError:", FieldRole::Error));
    assert!(s.has(4, "DeprecationWarning:", FieldRole::Warning));
    assert!(s.has(5, "Error:", FieldRole::Error));
}

#[test]
fn a_word_that_only_ends_like_an_error_type_is_not_one() {
    let s = screen(&[
        "Error: plain",
        "error: lower",
        "Errors: 3",
        "Terror: scary movie",
        "NoError: fine",
        "Failure: unclear",
        "myerror: lowercase name",
    ]);
    // `Terror:` and `Failure:` are ordinary labels; only a name that is an
    // error type (capitalised, longer than its suffix) takes the role.
    assert_ne!(s.role_of(3, "Terror:"), Some(FieldRole::Error));
    assert_ne!(s.role_of(5, "Failure:"), Some(FieldRole::Error));
    assert_ne!(s.role_of(6, "myerror:"), Some(FieldRole::Error));
    assert_ne!(s.role_of(2, "Errors:"), Some(FieldRole::Error));
}

#[test]
fn exit_codes_are_green_at_zero_and_red_otherwise() {
    let s = screen(&[
        "exit status 2",
        "Process exited with code 1",
        "Command failed with exit code 127",
        "Process completed with exit code 0",
        "exit code: 3",
        "The exit status is documented",
        "exit status",
        "status code 404",
    ]);
    assert!(s.has(0, "2", FieldRole::Error));
    assert!(s.has(1, "1", FieldRole::Error));
    assert!(s.has(2, "127", FieldRole::Error));
    assert!(s.has(3, "0", FieldRole::Success));
    assert!(s.has(4, "3", FieldRole::Error));
    for row in [5, 6, 7] {
        assert!(
            s.fields(row)
                .iter()
                .all(|(_, role)| !matches!(role, FieldRole::Error | FieldRole::Success)),
            "{}",
            s.rows[row]
        );
    }
}

#[test]
fn how_a_program_was_stopped_is_styled_when_it_is_the_whole_row() {
    let s = screen(&[
        "Segmentation fault (core dumped)",
        "Aborted (core dumped)",
        "Killed",
        "Terminated",
        "Cancelled by user",
        "Killed the process after 5s",
        "Aborted merge, nothing changed",
        "Terminated: 3 workers",
    ]);
    assert!(s.has(0, "Segmentation fault", FieldRole::Error));
    assert!(s.has(0, "(core dumped)", FieldRole::Muted));
    assert!(s.has(1, "Aborted", FieldRole::Error));
    assert!(s.has(2, "Killed", FieldRole::Error));
    assert!(s.has(3, "Terminated", FieldRole::Error));
    assert!(s.has(4, "Cancelled", FieldRole::Warning));
    for row in [5, 6, 7] {
        assert_ne!(s.kind(row), LineKind::Diagnostic, "{}", s.rows[row]);
    }
}

#[test]
fn a_make_failure_and_a_rust_panic_are_errors_and_masks_are_not() {
    let s = screen(&[
        "make: *** [Makefile:12: all] Error 2",
        "thread 'main' panicked at src/main.rs:12:5:",
        "[***] masked value",
        "Error 2 occurred in the second pass",
        "the panicked parrot",
    ]);
    assert!(s.has(0, "***", FieldRole::Error));
    assert!(s.has(0, "Error 2", FieldRole::Error));
    assert!(s.has(1, "panicked", FieldRole::Error));
    assert_eq!(s.role_of(2, "***"), None);
    assert_eq!(s.role_of(3, "Error 2"), None);
    assert_eq!(s.role_of(4, "panicked"), None);
}

#[test]
fn a_goroutine_header_and_a_backtrace_index_open_a_frame() {
    let s = screen(&[
        "goroutine 1 [running]:",
        "   2: app::main",
        "   0: rust_begin_unwind",
    ]);
    assert_eq!(s.kind(0), LineKind::Heading);
    assert!(s.has(0, "goroutine 1 [running]:", FieldRole::Heading));
    assert!(s.has(1, "2:", FieldRole::Muted));
    assert!(s.has(1, "app::main", FieldRole::Subject));
    // Without a `::` symbol it is an ordinary numbered fact.
    assert_ne!(s.kind(2), LineKind::Diagnostic);
}

#[test]
fn a_count_beside_a_result_word_is_colored_by_what_it_counts() {
    let s = screen(&[
        "5 passed, 1 failed, 2 skipped in 0.42s",
        "  12 passing (34ms)",
        "3 examples, 1 failure, 1 pending",
        "1 error generated.",
        "2 Warning(s)",
        "0 failed, 0 errors",
    ]);
    assert!(s.has(0, "5 passed", FieldRole::Success));
    assert!(s.has(0, "1 failed", FieldRole::Error));
    assert!(s.has(0, "2 skipped", FieldRole::Warning));
    assert!(s.has(1, "12 passing", FieldRole::Success));
    assert!(s.has(2, "1 failure", FieldRole::Error));
    assert!(s.has(2, "1 pending", FieldRole::Warning));
    assert!(s.has(3, "1 error", FieldRole::Error));
    assert!(s.has(4, "2 Warning(s)", FieldRole::Warning));
    // Nothing happened: dim, not red.
    assert!(s.has(5, "0 failed", FieldRole::Zero));
    assert!(s.has(5, "0 errors", FieldRole::Zero));
}

#[test]
fn a_count_pair_is_not_made_across_a_comma_a_colon_or_a_decimal() {
    let s = screen(&[
        "Tests run: 5, Failures: 1, Errors: 0",
        "1.5 failed",
        "3 failed: see the log",
        "Error 3 happened",
    ]);
    // `5, Failures` is two labels: the number stays a number.
    assert_eq!(s.role_of(0, "5"), Some(FieldRole::Number));
    assert!(s.fields(0).iter().all(|(text, _)| !text.contains(',')));
    assert_eq!(s.role_of(1, "1.5 failed"), None);
    assert_eq!(s.role_of(2, "3 failed"), None);
    assert_eq!(s.role_of(3, "Error 3"), None);
}

#[test]
fn a_counted_label_takes_the_color_of_its_outcome() {
    let s = screen(&[
        "Tests run: 5, Failures: 1, Errors: 0, Skipped: 0",
        "[WARNING] Tests run: 5, Failures: 0, Errors: 0, Skipped: 2",
        "FAILED (errors=1, failures=2)",
        "OK (skipped=3)",
    ]);
    assert_eq!(s.role_of(0, "1"), Some(FieldRole::Error));
    assert_eq!(s.role_of(0, "0"), Some(FieldRole::Zero));
    assert_eq!(s.role_of(1, "2"), Some(FieldRole::Warning));
    assert_eq!(s.role_of(2, "1"), Some(FieldRole::Error));
    assert_eq!(s.role_of(2, "2"), Some(FieldRole::Error));
    assert_eq!(s.role_of(3, "3"), Some(FieldRole::Warning));
}

#[test]
fn a_summary_banner_keeps_its_counts_in_their_own_colors() {
    let s = screen(&[
        "=================== 1 failed, 10 passed in 0.52s ===================",
        "=================== no tests ran ===================",
    ]);
    assert_eq!(s.kind(0), LineKind::Heading);
    assert!(s.has(0, "1 failed", FieldRole::Error));
    assert!(s.has(0, "10 passed", FieldRole::Success));
    assert!(s.has(0, "0.52s", FieldRole::Duration));
    // The separators between the counts stay the heading's, trimmed.
    assert!(s.has(0, ",", FieldRole::Heading));
    // Without counts the whole banner text is the heading, as before.
    assert!(s.has(1, "no tests ran", FieldRole::Heading));
}

#[test]
fn a_run_of_test_progress_is_colored_one_outcome_at_a_time() {
    let s = screen(&[
        "tests/test_app.py ..F.s...x...   [100%]",
        "....F..E.....",
        ".F.",
    ]);
    assert!(s.has(0, "..", FieldRole::Success));
    assert!(s.has(0, "F", FieldRole::Error));
    assert!(s.has(0, "s", FieldRole::Warning));
    assert!(s.has(0, "x", FieldRole::Warning));
    assert!(s.has(1, "E", FieldRole::Error));
    assert!(s.has(2, "F", FieldRole::Error));
    // The text itself is untouched: the fields only add color.
    assert_eq!(s.rows[0], "tests/test_app.py ..F.s...x...   [100%]");
}

#[test]
fn text_that_only_looks_like_test_progress_is_left_alone() {
    let s = screen(&[
        "x.x.x",
        "S.S. Minnow",
        "s.s.s.s",
        "....",
        "Wait...",
        "E.g. this",
    ]);
    for row in 0..6 {
        assert!(
            s.fields(row).iter().all(|(_, role)| !matches!(
                role,
                FieldRole::Success | FieldRole::Error | FieldRole::Warning
            )),
            "row {row}: {:?}",
            s.fields(row)
        );
    }
}

#[test]
fn a_very_long_progress_word_never_overspends_the_field_budget() {
    let long = ".F".repeat(150);
    let row = format!("tests/test_app.py {long} [100%]");
    let s = screen(&[row.as_str()]);
    assert!(
        s.fields(0).len() <= automexia_ui_model::output_structure::MAX_FIELDS_PER_ROW
    );
    assert!(s.has(0, "F", FieldRole::Error));
}

#[test]
fn a_test_row_says_how_it_ended() {
    let s = screen(&[
        "test tests::it_works ... ok",
        "test tests::slow ... ignored",
        "test result: ok. 12 passed; 0 failed",
        "ok 1 - adds two numbers",
        "not ok 2 - subtracts",
        "ok  \texample.invalid/app\t0.004s",
        "ok  \texample.invalid/cache\t(cached)",
        "?   \texample.invalid/cmd\t[no test files]",
    ]);
    assert!(s.has(0, "ok", FieldRole::Success));
    assert!(s.has(1, "ignored", FieldRole::Warning));
    assert!(s.has(2, "ok", FieldRole::Success));
    assert!(s.has(3, "ok", FieldRole::Success));
    assert!(s.has(4, "not ok", FieldRole::Error));
    assert!(s.has(5, "ok", FieldRole::Success));
    assert!(s.has(6, "ok", FieldRole::Success));
    assert!(s.has(7, "?", FieldRole::Muted));
    assert!(s.has(7, "no test files", FieldRole::Muted));
}

#[test]
fn ok_is_only_a_result_where_the_shape_says_so() {
    let s = screen(&[
        "ok then",
        "ok 1 second later",
        "not ok at all",
        "test result is fine",
        "the check was ok",
        "Loading ... done",
    ]);
    for row in 0..6 {
        assert!(
            s.fields(row)
                .iter()
                .all(|(_, role)| !matches!(role, FieldRole::Success | FieldRole::Error)),
            "row {row}: {:?}",
            s.fields(row)
        );
    }
}

#[test]
fn start_and_outcome_markers_keep_their_names_readable() {
    let s = screen(&[
        "=== RUN   TestAdd",
        "=== PAUSE TestAdd",
        "--- PASS: TestAdd (0.00s)",
        "--- SKIP: TestSub (0.00s)",
        "--- FAIL: TestMul (0.00s)",
        "--- text that is not an outcome",
    ]);
    assert!(s.has(0, "===", FieldRole::Muted));
    assert!(s.has(0, "RUN", FieldRole::Phase));
    assert!(s.has(1, "PAUSE", FieldRole::Phase));
    assert!(s.has(2, "---", FieldRole::Muted));
    assert!(s.has(2, "PASS:", FieldRole::Success));
    assert!(s.has(3, "SKIP:", FieldRole::Warning));
    assert!(s.has(4, "FAIL:", FieldRole::Error));
    assert_eq!(s.role_of(5, "---"), None);
}

#[test]
fn result_words_in_capitals_are_levels() {
    let s = screen(&[
        "tests/test_a.py::test_two SKIPPED (not on this platform)",
        "tests/test_a.py::test_three XFAIL",
        "BUILD SUCCESSFUL in 3s",
        "[ERROR] BUILD FAILURE",
        "FAILURE: Build failed with an exception.",
    ]);
    assert!(s.has(0, "SKIPPED", FieldRole::Warning));
    assert!(s.has(1, "XFAIL", FieldRole::Warning));
    assert!(s.has(2, "SUCCESSFUL", FieldRole::Success));
    assert!(s.has(3, "FAILURE", FieldRole::Error));
    assert!(s.has(4, "FAILURE:", FieldRole::Error));
}

#[test]
fn a_quoted_key_before_a_colon_is_a_label_and_its_value_is_not() {
    let s = screen(&[
        "{",
        "  \"name\": \"widget\",",
        "  \"count\": 42,",
        "  \"nested\": { \"ok\": true, \"ratio\": 0.75 }",
        "{'a': 1, 'b': 2}",
        "{\"level\":\"info\",\"port\":8080}",
    ]);
    assert!(s.has(1, "\"name\"", FieldRole::Label));
    assert!(s.has(1, "\"widget\"", FieldRole::Quoted));
    assert!(s.has(2, "\"count\"", FieldRole::Label));
    assert!(s.has(2, "42", FieldRole::Number));
    assert!(s.has(3, "\"nested\"", FieldRole::Label));
    assert!(s.has(3, "\"ok\"", FieldRole::Label));
    assert!(s.has(3, "true", FieldRole::Info));
    assert!(s.has(4, "'a'", FieldRole::Label));
    assert!(s.has(4, "'b'", FieldRole::Label));
    assert!(s.has(5, "\"level\"", FieldRole::Label));
    assert!(s.has(5, "\"port\"", FieldRole::Label));
    // The text is never changed.
    assert_eq!(s.rows[1], "  \"name\": \"widget\",");
}

#[test]
fn a_quoted_word_in_a_sentence_is_not_a_key() {
    let s = screen(&[
        "cat: '/etc/example.conf': Permission denied",
        "ls: cannot access 'missing': No such file or directory",
        "error: \"name\": is not allowed here",
        "Username for 'host':",
        "\"name\":",
    ]);
    assert!(s.has(0, "'/etc/example.conf'", FieldRole::Path));
    for (row, quoted) in [
        (1, "'missing'"),
        (2, "\"name\""),
        (3, "'host'"),
        (4, "\"name\""),
    ] {
        assert_ne!(s.role_of(row, quoted), Some(FieldRole::Label), "row {row}");
    }
}

#[test]
fn true_false_and_null_are_values_only_where_a_value_goes() {
    let s = screen(&[
        "enabled: true",
        "parent: null",
        "\"flags\": [true, false, null],",
        "verbose = false",
        "it is true that nothing is null",
        "the answer is false.",
        "Set the flag to true, then retry",
        "True and None are Python spellings",
    ]);
    assert!(s.has(0, "true", FieldRole::Info));
    assert!(s.has(1, "null", FieldRole::Muted));
    assert!(s.has(2, "true", FieldRole::Info));
    assert!(s.has(2, "false", FieldRole::Info));
    assert!(s.has(2, "null", FieldRole::Muted));
    assert!(s.has(3, "false", FieldRole::Info));
    for row in 4..8 {
        assert!(
            s.fields(row)
                .iter()
                .all(|(_, role)| !matches!(role, FieldRole::Info | FieldRole::Muted)),
            "row {row}: {:?}",
            s.fields(row)
        );
    }
}

#[test]
fn a_key_equals_value_row_is_a_pair() {
    let s = screen(&[
        "host = \"0.0.0.0\"",
        "port = 8080",
        "retries = 3",
        "x == y",
        "a = b = c",
        "= leading",
        "1 = one",
    ]);
    assert_eq!(s.kind(0), LineKind::KeyValue);
    assert!(s.has(0, "host", FieldRole::Label));
    assert!(s.has(0, "=", FieldRole::Muted));
    assert!(s.has(0, "\"0.0.0.0\"", FieldRole::Quoted));
    assert!(s.has(1, "8080", FieldRole::Number));
    assert!(s.has(2, "retries", FieldRole::Label));
    // `==` is a comparison; a number or a bare `=` does not start a pair.
    assert_eq!(s.role_of(3, "x"), None);
    assert!(s
        .fields(5)
        .iter()
        .all(|(_, role)| *role != FieldRole::Label));
    assert_eq!(s.role_of(6, "1"), Some(FieldRole::Number));
}

#[test]
fn a_changed_file_label_takes_the_color_of_what_happened() {
    let s = screen(&[
        "\tnew file:   docs/new.md",
        "\tmodified:   src/main.rs",
        "\tdeleted:    old.txt",
        "\trenamed:    old.rs -> src/new.rs",
        "\tboth modified:   src/lib.rs",
        "\tdeleted by us:   gone.txt",
    ]);
    assert!(s.has(0, "new file:", FieldRole::Success));
    assert!(s.has(1, "modified:", FieldRole::Warning));
    assert!(s.has(2, "deleted:", FieldRole::Error));
    assert!(s.has(2, "old.txt", FieldRole::Path));
    assert!(s.has(3, "renamed:", FieldRole::Info));
    assert!(s.has(3, "old.rs", FieldRole::Path));
    assert!(s.has(3, "src/new.rs", FieldRole::Path));
    assert!(s.has(4, "both modified:", FieldRole::Error));
    assert!(s.has(5, "deleted by us:", FieldRole::Error));
    for row in 0..6 {
        assert_eq!(s.kind(row), LineKind::KeyValue);
    }
}

#[test]
fn a_changed_file_label_needs_an_indent_and_one_file() {
    let s = screen(&[
        "Modified: yesterday",
        "  modified: nothing at all here",
        "modified: src/main.rs",
        "  touched: src/main.rs",
    ]);
    for row in 0..4 {
        assert!(
            s.fields(row).iter().all(|(_, role)| !matches!(
                role,
                FieldRole::Warning | FieldRole::Success | FieldRole::Info
            )),
            "row {row}: {:?}",
            s.fields(row)
        );
    }
}

#[test]
fn a_short_status_code_colors_each_letter() {
    let s = screen(&[
        " M src/main.rs",
        "M  src/staged.rs",
        "A  src/added.rs",
        "MM src/both.rs",
        "D  gone.rs",
        "R  old.rs -> new.rs",
        "UU src/conflict.rs",
        "?? notes.md",
        "!! target/",
    ]);
    assert!(s.has(0, "M", FieldRole::Warning));
    assert!(s.has(0, "src/main.rs", FieldRole::Path));
    assert!(s.has(2, "A", FieldRole::Success));
    assert!(s.has(3, "src/both.rs", FieldRole::Path));
    assert!(s.has(4, "D", FieldRole::Error));
    assert!(s.has(5, "R", FieldRole::Info));
    assert!(s.has(6, "U", FieldRole::Error));
    assert!(s.has(7, "?", FieldRole::Muted));
    assert!(s.has(8, "!", FieldRole::Muted));
    assert_eq!(s.rows[0], " M src/main.rs");
}

#[test]
fn a_letter_in_a_sentence_is_not_a_status_code() {
    let s = screen(&[
        "A README.md",
        "M and N are letters",
        "D notes",
        "A new file.txt appeared in the listing today",
        "? what",
    ]);
    for row in 0..5 {
        assert!(
            s.fields(row).iter().all(|(_, role)| !matches!(
                role,
                FieldRole::Warning
                    | FieldRole::Success
                    | FieldRole::Error
                    | FieldRole::Info
            )),
            "row {row}: {:?}",
            s.fields(row)
        );
    }
}

#[test]
fn a_push_or_fetch_row_says_what_happened_to_each_ref() {
    let s = screen(&[
        "   1a2b3c4..5d6e7f8  main -> main",
        " ! [rejected]        main -> main (non-fast-forward)",
        " * [new branch]      feature -> origin/feature",
        " - [deleted]         (none) -> old",
        " = [up to date]      dev -> origin/dev",
        " + 1a2b3c4...5d6e7f8 topic -> topic (forced update)",
        "CONFLICT (content): Merge conflict in src/main.rs",
    ]);
    assert!(s.has(0, "1a2b3c4..5d6e7f8", FieldRole::Identifier));
    assert!(s.has(1, "rejected", FieldRole::Error));
    assert!(s.has(1, "!", FieldRole::Error));
    assert!(s.has(2, "new branch", FieldRole::Success));
    assert!(s.has(3, "deleted", FieldRole::Error));
    assert!(s.has(4, "up to date", FieldRole::Muted));
    assert!(s.has(5, "1a2b3c4...5d6e7f8", FieldRole::Identifier));
    assert!(s.has(6, "CONFLICT", FieldRole::Error));
}

#[test]
fn a_bracketed_word_is_a_ref_result_only_from_the_known_list() {
    let s = screen(&[
        " ! [shrugged] main -> main",
        "[rejected]",
        "see [rejected] later on",
    ]);
    assert_eq!(s.role_of(0, "shrugged"), None);
    assert_eq!(s.role_of(2, "rejected"), None);
}

#[test]
fn a_diffstat_colors_its_bar_and_its_summary() {
    let s = screen(&[
        " src/main.rs | 12 ++++++++----",
        " docs/new.md |  4 ++++",
        " src/old.rs  |  3 ---",
        " 3 files changed, 12 insertions(+), 4 deletions(-)",
        " 1 file changed, 1 insertion(+)",
        "a | b ++",
        "x | 5 plus ++",
    ]);
    assert!(s.has(0, "++++++++", FieldRole::Added));
    assert!(s.has(0, "----", FieldRole::Removed));
    assert!(s.has(1, "++++", FieldRole::Added));
    assert!(s.has(2, "---", FieldRole::Removed));
    assert!(s.has(3, "12 insertions(+)", FieldRole::Added));
    assert!(s.has(3, "4 deletions(-)", FieldRole::Removed));
    assert!(s.has(4, "1 insertion(+)", FieldRole::Added));
    // Without a count after a `|` it is not a bar.
    assert_eq!(s.role_of(5, "++"), None);
    assert_eq!(s.role_of(6, "++"), None);
}

#[test]
fn column_titles_over_aligned_rows_are_headings() {
    let s = screen(&[
        "NAME          READY   STATUS             RESTARTS   AGE",
        "web-0         1/1     Running            0          3d",
        "web-1         0/1     CrashLoopBackOff   12         3d",
    ]);
    for title in ["NAME", "READY", "STATUS", "RESTARTS", "AGE"] {
        assert!(s.has(0, title, FieldRole::Heading), "{title}");
    }
    assert!(s.has(1, "Running", FieldRole::Success));
    assert!(s.has(2, "CrashLoopBackOff", FieldRole::Error));
    // The values keep their shapes.
    assert!(s.has(1, "1/1", FieldRole::Counter));
    assert!(s.has(1, "3d", FieldRole::Duration));
    assert_eq!(
        s.rows[1],
        "web-0         1/1     Running            0          3d"
    );
}

#[test]
fn a_title_cell_may_hold_a_few_words() {
    let s = screen(&[
        "CONTAINER ID   IMAGE     COMMAND   CREATED       STATUS         PORTS   NAMES",
        "4f2a9c1b7d3e   nginx     \"nginx\"   2 hours ago   Up 2 hours             web",
        "9a8b7c6d5e4f   redis     \"redis\"   3 days ago    Exited (1) 3 days ago  cache",
    ]);
    assert!(s.has(0, "CONTAINER ID", FieldRole::Heading));
    assert!(s.has(1, "Up", FieldRole::Success));
    assert!(s.has(2, "Exited", FieldRole::Error));
}

#[test]
fn a_dashed_underline_makes_title_case_titles_a_table() {
    let s = screen(&[
        "  Type     Reason     Age   From     Message",
        "  ----     ------     ----  ----     -------",
        "  Warning  BackOff    2m    kubelet  Back-off restarting failed container",
    ]);
    assert!(s.has(0, "Type", FieldRole::Heading));
    assert!(s.has(0, "Message", FieldRole::Heading));
    assert!(s.has(1, "----", FieldRole::Muted));
    assert!(s.has(1, "-------", FieldRole::Muted));
    assert_ne!(s.kind(1), LineKind::Heading);
    assert!(s.has(2, "BackOff", FieldRole::Error));
}

#[test]
fn state_words_are_only_colored_inside_a_table() {
    let s = screen(&[
        "The pod is Running and the node is NotReady",
        "web-0   Running   3d",
        "Status   Running   Pending",
    ]);
    for row in 0..3 {
        assert!(
            s.fields(row).iter().all(|(_, role)| !matches!(
                role,
                FieldRole::Success | FieldRole::Warning | FieldRole::Error
            )),
            "row {row}: {:?}",
            s.fields(row)
        );
    }
}

#[test]
fn rows_that_only_look_like_a_table_are_left_alone() {
    let s = screen(&[
        "Alice  Bob  Carol",
        "Dave   Eve  Frank",
        "Name  Value",
        "Alpha  1",
        "This is   not a table   at all",
        "Some prose with  a double space  here",
    ]);
    for row in 0..6 {
        assert!(
            s.fields(row)
                .iter()
                .all(|(_, role)| *role != FieldRole::Heading),
            "row {row}: {:?}",
            s.fields(row)
        );
    }
}

#[test]
fn a_header_without_rows_under_it_is_not_a_table() {
    let s = screen(&["NAME   READY   STATUS", "", "NAME   READY   STATUS"]);
    assert!(s
        .fields(0)
        .iter()
        .all(|(_, role)| *role != FieldRole::Heading));
    // Rows that do not line up with the titles end the table.
    let s = screen(&[
        "NAME   READY   STATUS",
        "web-0   Running",
        "          other   columns   entirely",
    ]);
    assert!(s
        .fields(0)
        .iter()
        .all(|(_, role)| *role != FieldRole::Heading));
}

#[test]
fn a_table_continues_across_rows_another_recognizer_owns() {
    let rows = [
        "NAME      NAMESPACE   REVISION   STATUS",
        "api       prod        4          deployed",
        "",
        "batch     prod        2          failed",
    ];
    // Row 2 is owned by another recognizer: skipped, not blank.
    let mut analyzer = Analyzer::new();
    analyzer.push_row(rows[0]);
    analyzer.push_row(rows[1]);
    analyzer.push_skipped();
    analyzer.push_row(rows[3]);
    analyzer.finish();
    let has = |row: usize, text: &str, role: FieldRole| {
        analyzer.fields(row).iter().any(|field| {
            &rows[row][field.start as usize..field.end as usize] == text
                && field.role == role
        })
    };
    assert!(has(0, "NAME", FieldRole::Heading));
    assert!(has(1, "deployed", FieldRole::Success));
    assert!(has(3, "failed", FieldRole::Error));
    assert!(analyzer.fields(2).is_empty());

    // A blank row is a real break.
    let blank = screen(&rows);
    assert!(blank.has(0, "NAME", FieldRole::Heading));
    assert!(blank.has(1, "deployed", FieldRole::Success));
    assert_eq!(blank.role_of(3, "failed"), None);
}

#[test]
fn a_count_and_a_result_word_a_column_apart_are_two_cells() {
    let s = screen(&[
        "batch     prod        2          failed",
        "2 failed",
        "2  failed",
    ]);
    assert_eq!(s.role_of(0, "2          failed"), None);
    assert!(s.has(1, "2 failed", FieldRole::Error));
    assert_eq!(s.role_of(2, "2  failed"), None);
}

#[test]
fn a_banner_never_carries_whitespace_inside_its_heading_fields() {
    let s = screen(&[
        "--- 2707 3 Error === ",
        "=================== 1 failed, 10 passed in 0.52s ===================",
    ]);
    for row in 0..2 {
        for (text, _) in s.fields(row) {
            assert_eq!(text.trim(), text, "row {row}: {text:?}");
        }
    }
    // The text between the counts is still the heading's.
    assert!(s.has(1, "in", FieldRole::Heading));
}

#[test]
fn a_bare_source_file_is_a_path_only_with_a_line() {
    let s = screen(&[
        "main.c:12:5: error: 'foo' undeclared",
        "Widget.java:30: error: cannot find symbol",
        "In file included from util.h:3,",
        "                 from main.c:1:",
        "see main.c for details",
        "example.com:443 is open",
        "notes.xyz:12: not a source file",
    ]);
    assert!(s.has(0, "main.c", FieldRole::Path));
    assert!(s.has(0, "12", FieldRole::Number));
    assert!(s.has(0, "5", FieldRole::Number));
    assert!(s.has(0, "error:", FieldRole::Error));
    assert!(s.has(1, "Widget.java", FieldRole::Path));
    assert!(s.has(2, "util.h", FieldRole::Path));
    assert!(s.has(3, "main.c", FieldRole::Path));
    // No line, no location; a host and port is a network address.
    assert_eq!(s.role_of(4, "main.c"), None);
    assert!(s.has(5, "example.com:443", FieldRole::Network));
    assert_eq!(s.role_of(6, "notes.xyz"), None);
}

#[test]
fn a_location_in_parentheses_is_a_path_with_numbers() {
    let s = screen(&[
        "src/app.ts(12,5): error TS2322: Type 'string' is not assignable",
        "Widget.cs(30): warning CS0168: unused [/work/demo/demo.csproj]",
        "f(3,4): not a file",
        "log.txt(2)",
    ]);
    assert!(s.has(0, "src/app.ts", FieldRole::Path));
    assert!(s.has(0, "12", FieldRole::Number));
    assert!(s.has(0, "5", FieldRole::Number));
    assert!(s.has(0, "error", FieldRole::Error));
    assert!(s.has(0, "TS2322", FieldRole::Identifier));
    assert!(s.has(1, "Widget.cs", FieldRole::Path));
    assert!(s.has(1, "30", FieldRole::Number));
    assert!(s.has(1, "warning", FieldRole::Warning));
    assert!(s.has(1, "CS0168", FieldRole::Identifier));
    // A call-looking word is not a location, and `.txt` is not source.
    assert_eq!(s.role_of(2, "f"), None);
    assert_eq!(s.role_of(3, "log.txt"), None);
}

#[test]
fn a_lower_case_severity_needs_a_code_after_a_location() {
    let s = screen(&[
        "src/app.ts(1,1): error something went wrong",
        "src/app.ts(1,1): error TS1005: ';' expected.",
        "demo.py:3:0: C0114: Missing module docstring",
        "demo.py:1:1: F401 'os' imported but unused",
        "demo.py:1:1: plain words here",
    ]);
    assert_eq!(s.role_of(0, "error"), None);
    assert!(s.has(1, "error", FieldRole::Error));
    assert!(s.has(2, "C0114", FieldRole::Identifier));
    assert!(s.has(3, "F401", FieldRole::Identifier));
    assert_eq!(s.role_of(4, "plain"), None);
}

#[test]
fn caret_rows_take_the_severity_of_the_message_above() {
    let s = screen(&[
        "main.c:12:5: warning: unused variable 'x'",
        "   12 |   int x;",
        "      |       ^",
        "other.c:3:1: error: expected ';'",
        "    3 |   foo()",
        "      |        ^",
    ]);
    assert!(s.has(2, "^", FieldRole::Warning));
    assert!(s.has(5, "^", FieldRole::Error));
    assert!(s.has(1, "12 |", FieldRole::Muted));
}

#[test]
fn underline_rows_color_the_problem_and_the_related_code() {
    let s = screen(&[
        "error[E0308]: mismatched types",
        "  --> src/main.rs:4:18",
        "   |",
        " 4 |     let x: u32 = \"a\";",
        "   |            ---   ^^^ expected `u32`, found `&str`",
        "   |            |",
        "   |            expected due to this",
    ]);
    assert!(s.has(4, "---", FieldRole::Info));
    assert!(s.has(4, "^^^", FieldRole::Error));
    // The label after the runs is plain text, and so is a source line.
    assert_eq!(s.role_of(4, "expected"), None);
    assert!(!s.fields(3).iter().any(|(text, _)| text.contains("let")));
    // A dash run inside a message is not an underline.
    let s = screen(&["   |      ^^^ a -- b ---"]);
    assert!(s.fields(0).iter().all(|(text, _)| *text != "---"));
}

#[test]
fn stylish_linter_rows_quiet_the_position_and_color_the_severity() {
    let s = screen(&[
        "/work/demo/src/a.js",
        "  12:5  error    'x' is not defined            no-undef",
        "  14:1  warning  Unexpected console statement  no-console",
        "  16:2  error    Parsing error: Unexpected token",
        "  12:5 error only one space",
        "12:5  error  not indented enough  rule",
        "  12:5  maybe  an unknown word  rule",
    ]);
    assert!(s.has(1, "12:5", FieldRole::Muted));
    assert!(s.has(1, "error", FieldRole::Error));
    assert!(s.has(1, "no-undef", FieldRole::Muted));
    assert!(s.has(2, "warning", FieldRole::Warning));
    assert!(s.has(2, "no-console", FieldRole::Muted));
    assert!(s.has(3, "error", FieldRole::Error));
    // A row without a rule cell keeps its last word plain.
    assert_eq!(s.role_of(3, "token"), None);
    assert_eq!(s.role_of(4, "error"), None);
    assert_eq!(s.role_of(5, "error"), None);
    assert_eq!(s.role_of(6, "maybe"), None);
}

#[test]
fn a_plan_comment_colors_what_will_happen() {
    let s = screen(&[
        "  # aws_instance.web will be created",
        "  # aws_instance.db will be updated in-place",
        "  # aws_s3_bucket.logs will be destroyed",
        "  # aws_instance.cache must be replaced",
        "  # data.aws_ami.base will be read during apply",
        "  # (3 unchanged attributes hidden)",
        "  # a comment that will be created later",
        "# will be created",
    ]);
    assert!(s.has(0, "will be created", FieldRole::Success));
    assert!(s.has(0, "aws_instance.web", FieldRole::Heading));
    assert!(s.has(1, "will be updated in-place", FieldRole::Warning));
    assert!(s.has(2, "will be destroyed", FieldRole::Error));
    assert!(s.has(3, "must be replaced", FieldRole::Error));
    assert!(s.has(4, "will be read during apply", FieldRole::Info));
    assert!(s.has(5, "3 unchanged attributes hidden", FieldRole::Muted));
    // The phrase must end the comment and have an address before it.
    assert!(!s.has(6, "will be created", FieldRole::Success));
    assert!(!s.has(7, "will be created", FieldRole::Success));
}

#[test]
fn plan_symbols_are_read_only_inside_a_plan() {
    let s = screen(&[
        "- an ordinary bullet",
        "+ an ordinary plus row",
        "  # aws_instance.web will be created",
        "  + resource \"aws_instance\" \"web\" {",
        "      + ami = \"ami-123456\"",
        "      ~ size = \"a\" -> \"b\"",
        "      - gone = \"x\" -> null",
        "    }",
        "  - an indented bullet after the plan",
    ]);
    assert_eq!(s.role_of(0, "-"), Some(FieldRole::Marker));
    assert_eq!(s.role_of(1, "+"), Some(FieldRole::Marker));
    assert!(s.has(3, "+", FieldRole::Added));
    assert!(s.has(4, "+", FieldRole::Added));
    assert!(s.has(5, "~", FieldRole::Warning));
    assert!(s.has(6, "-", FieldRole::Removed));
    // The closing brace ends the block.
    assert_eq!(s.role_of(8, "-"), Some(FieldRole::Marker));
}

#[test]
fn replacement_symbols_and_legends_follow_their_introduction() {
    let s = screen(&[
        "Resource actions are indicated with the following symbols:",
        "  + create",
        "  ~ update in-place",
        "-/+ destroy and then create replacement",
        "Something else follows",
        "  + not a legend entry",
        "Changes to Outputs:",
        "  + address = (known after apply)",
    ]);
    assert!(s.has(1, "+", FieldRole::Added));
    assert!(s.has(2, "~", FieldRole::Warning));
    assert!(s.has(3, "-/+", FieldRole::Error));
    assert_eq!(s.role_of(5, "+"), Some(FieldRole::Marker));
    assert!(s.has(7, "+", FieldRole::Added));
    assert!(s.has(7, "(known after apply)", FieldRole::Muted));
}

#[test]
fn planned_and_applied_counts_are_colored_by_what_happened() {
    let s = screen(&[
        "Plan: 2 to add, 1 to change, 2 to destroy.",
        "Plan: 0 to add, 0 to change, 0 to destroy.",
        "Apply complete! Resources: 2 added, 1 changed, 2 destroyed.",
        "    + 3 created",
        "    - 1 deleted",
        "    5 unchanged",
        "3 added to the list",
        "I removed 2 files and 4 destroyed it",
    ]);
    assert!(s.has(0, "2 to add", FieldRole::Success));
    assert!(s.has(0, "1 to change", FieldRole::Warning));
    assert!(s.has(0, "2 to destroy", FieldRole::Error));
    assert!(s.has(1, "0 to add", FieldRole::Zero));
    assert!(s.has(2, "2 added", FieldRole::Success));
    assert!(s.has(2, "1 changed", FieldRole::Warning));
    assert!(s.has(2, "2 destroyed", FieldRole::Error));
    assert!(s.has(3, "3 created", FieldRole::Success));
    assert!(s.has(3, "+", FieldRole::Added));
    assert!(s.has(4, "1 deleted", FieldRole::Error));
    assert!(s.has(5, "5 unchanged", FieldRole::Muted));
    // One pair in a sentence is a sentence.
    assert_eq!(s.role_of(6, "3 added"), None);
    assert_eq!(s.role_of(7, "4 destroyed"), None);
}

#[test]
fn apply_progress_names_the_phase_and_the_completion() {
    let s = screen(&[
        "aws_instance.web: Creating...",
        "aws_instance.web: Still creating... [10s elapsed]",
        "aws_instance.web: Creation complete after 12s [id=i-0abc]",
        "aws_instance.web: Destruction complete after 1s",
        "Creating... is what it said",
        "The migration complete after lunch",
    ]);
    assert!(s.has(0, "Creating...", FieldRole::Phase));
    assert!(s.has(1, "Still creating...", FieldRole::Phase));
    assert!(s.has(2, "Creation complete", FieldRole::Success));
    assert!(s.has(3, "Destruction complete", FieldRole::Success));
    // Only after a label, and only a capitalised word before `complete`.
    assert_eq!(s.role_of(4, "Creating..."), None);
    assert_eq!(s.role_of(5, "migration complete"), None);
}

#[test]
fn a_status_line_colors_the_code_and_reason_by_class() {
    let s = screen(&[
        "HTTP/1.1 200 OK",
        "< HTTP/2 404",
        "HTTP/1.1 301 Moved Permanently",
        "< HTTP/1.1 503 Service Unavailable",
        "HTTP/1.1 100 Continue",
        "HTTP/1.1 999 Nope",
        "Status 404 means not found",
    ]);
    assert!(s.has(0, "HTTP/1.1", FieldRole::Version));
    assert!(s.has(0, "200", FieldRole::Success));
    assert!(s.has(0, "OK", FieldRole::Success));
    assert!(s.has(1, "404", FieldRole::Warning));
    assert!(s.has(2, "301 Moved Permanently", FieldRole::Info));
    assert!(s.has(3, "503 Service Unavailable", FieldRole::Error));
    assert!(s.has(4, "100 Continue", FieldRole::Info));
    // Not a status class, and a number in a sentence is a number.
    assert_eq!(s.role_of(5, "999 Nope"), None);
    assert_eq!(s.role_of(6, "404"), Some(FieldRole::Number));
}

#[test]
fn a_request_line_names_the_method_and_keeps_the_version_off_the_path_color() {
    let s = screen(&["> GET /api/v1/users HTTP/1.1", "", "POST /submit HTTP/2"]);
    assert!(s.has(0, "GET", FieldRole::Phase));
    assert!(s.has(0, "/api/v1/users", FieldRole::Path));
    assert!(s.has(0, "HTTP/1.1", FieldRole::Version));
    assert!(s.has(2, "POST", FieldRole::Phase));
    // Exactly method, target and version make a request line.
    for (index, row) in [
        "GET /x HTTP/1.1 and more",
        "The GET /x HTTP/1.1 request",
        "FETCH /x HTTP/1.1",
    ]
    .into_iter()
    .enumerate()
    {
        let s = screen(&[row]);
        let word = row
            .split(' ')
            .find(|w| w.chars().all(|c| c.is_ascii_uppercase()));
        assert_eq!(
            s.role_of(0, word.unwrap_or("")),
            None,
            "negative {index}: {row}"
        );
    }
}

#[test]
fn an_access_log_status_takes_its_class_color() {
    let s = screen(&[
        "192.0.2.7 - - [11/Dec/2026:10:00:00 +0000] \"GET /a HTTP/1.1\" 200 1234",
        "192.0.2.7 - - [11/Dec/2026:10:00:01 +0000] \"POST /b HTTP/1.1\" 502 0",
        "192.0.2.8 - - [11/Dec/2026:10:00:02 +0000] \"GET /c HTTP/2.0\" 404 153",
        "192.0.2.8 \"just a quote\" 404 153",
    ]);
    assert!(s.has(0, "200", FieldRole::Success));
    assert!(s.has(1, "502", FieldRole::Error));
    assert!(s.has(2, "404", FieldRole::Warning));
    // Only a quoted request is followed by a status.
    assert_eq!(s.role_of(3, "404"), Some(FieldRole::Number));
}

#[test]
fn ping_statistics_are_durations_not_paths() {
    let s = screen(&[
        "rtt min/avg/max/mdev = 12.1/12.4/12.8/0.3 ms",
        "round-trip min/avg/max = 12.1/12.4/12.8 ms",
        "3 packets transmitted, 3 received, 0% packet loss, time 2003ms",
        "3 packets transmitted, 2 received, 33.3% packet loss, time 2003ms",
        "3 packets transmitted, 0 received, 100% packet loss, time 2003ms",
        "50% of the packet loss was ignored",
    ]);
    assert!(s.has(0, "min/avg/max/mdev", FieldRole::Muted));
    assert!(s.has(0, "12.1/12.4/12.8/0.3 ms", FieldRole::Duration));
    assert!(s.has(1, "12.1/12.4/12.8 ms", FieldRole::Duration));
    assert!(s.has(2, "0% packet loss", FieldRole::Success));
    assert!(s.has(3, "33.3% packet loss", FieldRole::Warning));
    assert!(s.has(4, "100% packet loss", FieldRole::Error));
    assert_eq!(s.role_of(5, "50% of"), None);
}

#[test]
fn connection_states_are_colored_inside_a_table_only() {
    let s = screen(&[
        "State      Recv-Q  Send-Q  Local Address:Port",
        "ESTAB      0       0       10.0.0.2:22",
        "LISTEN     0       4096    127.0.0.1:5432",
        "TIME-WAIT  0       0       10.0.0.2:80",
        "",
        "ESTAB is a state and LISTEN is another",
    ]);
    assert!(s.has(1, "ESTAB", FieldRole::Success));
    assert!(s.has(2, "LISTEN", FieldRole::Muted));
    assert!(s.has(3, "TIME-WAIT", FieldRole::Warning));
    assert_eq!(s.role_of(5, "ESTAB"), None);
}

#[test]
fn a_psql_table_has_headings_quiet_borders_and_data_rows() {
    let s = screen(&[
        " id |  name  | active",
        "----+--------+--------",
        "  1 | alice  | t",
        " 10 | carol  | NULL",
        "(2 rows)",
    ]);
    assert!(s.has(0, "id", FieldRole::Heading));
    assert!(s.has(0, "name", FieldRole::Heading));
    assert!(s.has(0, "active", FieldRole::Heading));
    assert_eq!(s.kind(1), LineKind::Rule);
    assert!(s.has(1, "----+--------+--------", FieldRole::Muted));
    // A row that starts with a number is a data row, not a code gutter.
    assert_eq!(s.kind(2), LineKind::Plain);
    assert!(s.has(2, "1", FieldRole::Number));
    assert!(s.has(2, "|", FieldRole::Muted));
    assert!(s.has(3, "NULL", FieldRole::Muted));
    assert!(s.has(4, "2", FieldRole::Number));
}

#[test]
fn a_bordered_table_has_headings_between_its_borders() {
    let s = screen(&[
        "+----+-------+",
        "| id | name  |",
        "+----+-------+",
        "|  1 | alice |",
        "|  2 | NULL  |",
        "+----+-------+",
        "2 rows in set (0.00 sec)",
    ]);
    for row in [0, 2, 5] {
        assert_eq!(s.kind(row), LineKind::Rule, "row {row}");
        assert!(s.has(row, "+----+-------+", FieldRole::Muted), "row {row}");
    }
    assert!(s.has(1, "id", FieldRole::Heading));
    assert!(s.has(1, "name", FieldRole::Heading));
    // The leading bar is a separator, not a bullet.
    assert_eq!(s.role_of(3, "|"), Some(FieldRole::Muted));
    assert!(s.has(3, "1", FieldRole::Number));
    assert!(s.has(4, "NULL", FieldRole::Muted));
}

#[test]
fn markdown_and_box_drawing_tables_read_like_the_others() {
    let s = screen(&[
        "| Name  | Count |",
        "|:------|------:|",
        "| alice |    12 |",
        "",
        "\u{250c}\u{2500}\u{2500}\u{252c}\u{2500}\u{2500}\u{2510}",
        "\u{2502} a \u{2502} b \u{2502}",
        "\u{251c}\u{2500}\u{2500}\u{253c}\u{2500}\u{2500}\u{2524}",
        "\u{2502} 1 \u{2502} 2 \u{2502}",
        "\u{251c}\u{2500}\u{2500}\u{253c}\u{2500}\u{2500}\u{2524}",
        "\u{2502} 3 \u{2502} 4 \u{2502}",
        "\u{2514}\u{2500}\u{2500}\u{2534}\u{2500}\u{2500}\u{2518}",
    ]);
    assert!(s.has(0, "Name", FieldRole::Heading));
    assert!(s.has(0, "Count", FieldRole::Heading));
    assert!(s.has(1, "|:------|------:|", FieldRole::Muted));
    assert!(s.has(2, "12", FieldRole::Number));
    assert!(s.has(5, "a", FieldRole::Heading));
    assert!(s.has(5, "b", FieldRole::Heading));
    // A border between rows continues the table; only the first row is titles.
    assert!(!s.has(7, "1", FieldRole::Heading));
    assert!(!s.has(9, "3", FieldRole::Heading));
    assert_eq!(s.role_of(9, "\u{2502}"), Some(FieldRole::Muted));
}

#[test]
fn expanded_psql_records_have_labels_for_their_keys() {
    let s = screen(&[
        "-[ RECORD 1 ]--+------",
        "id             | 1",
        "name           | alice",
        "deleted_at     | NULL",
        "-[ RECORD 2 ]--+------",
        "id             | 2",
        "",
        "id             | 3",
    ]);
    assert_eq!(s.kind(0), LineKind::Heading);
    assert!(s.has(0, "RECORD 1", FieldRole::Heading));
    assert!(s.has(1, "id", FieldRole::Label));
    assert!(s.has(1, "|", FieldRole::Muted));
    assert!(s.has(2, "name", FieldRole::Label));
    assert!(s.has(3, "NULL", FieldRole::Muted));
    assert!(s.has(4, "RECORD 2", FieldRole::Heading));
    assert!(s.has(5, "id", FieldRole::Label));
    // A blank row ends the record.
    assert_ne!(s.role_of(7, "id"), Some(FieldRole::Label));
}

#[test]
fn separators_outside_a_table_are_left_alone() {
    let s = screen(&[
        "cat users.txt | grep alice | wc -l",
        "use a | b to pick one of two",
        " id | name",
        "no border and no rows",
        "+----+-------+",
        "| 1 | alice |",
        "| a | b || c |",
    ]);
    for row in [0, 1, 2, 3] {
        assert_ne!(s.kind(row), LineKind::Heading, "row {row}");
        assert_eq!(s.role_of(row, "id"), None);
    }
    // A header needs a border and rows with as many separators under it.
    assert!(!s.has(2, "id", FieldRole::Heading));
    assert!(!s.has(5, "1", FieldRole::Heading));
    assert!(!s.has(6, "a", FieldRole::Heading));
}

#[test]
fn a_code_gutter_after_a_locator_is_still_a_gutter() {
    // A numbered row is a data row only inside a table.
    let s = screen(&[
        "  --> src/lib.rs:3:5",
        "   |",
        " 3 | let x = 1 | 2;",
        "   |             ^",
    ]);
    for row in 0..4 {
        assert_eq!(s.kind(row), LineKind::Diagnostic, "row {row}");
    }
}

#[test]
fn an_assignment_has_a_label_and_a_path_value() {
    let s = screen(&[
        "HOME=/home/user",
        "export FOO=/tmp/foo",
        "PATH=/usr/local/bin:/usr/bin:/bin",
        "-v /srv/data:/data",
        "--out-dir=/tmp/out",
        "year=2024/month=01/part-0.csv",
    ]);
    assert!(s.has(0, "HOME", FieldRole::Label));
    assert!(s.has(0, "/home/user", FieldRole::Path));
    assert!(s.has(1, "FOO", FieldRole::Label));
    assert!(s.has(1, "/tmp/foo", FieldRole::Path));
    // Colon-joined rooted paths are one value.
    assert!(s.has(2, "PATH", FieldRole::Label));
    assert!(s.has(2, "/usr/local/bin:/usr/bin:/bin", FieldRole::Path));
    assert!(s.has(3, "/srv/data:/data", FieldRole::Path));
    // A flag with a value stays one flag.
    assert!(s.has(4, "--out-dir=/tmp/out", FieldRole::Flag));
    assert!(s.has(5, "year", FieldRole::Label));
}

#[test]
fn colon_joined_words_are_paths_only_when_every_part_is_rooted() {
    let s = screen(&[
        "/usr/bin:relative/dir",
        "/a:b",
        "//x:/y",
        "see /a:/b:",
        "/:/",
    ]);
    assert_ne!(s.role_of(0, "/usr/bin:relative/dir"), Some(FieldRole::Path));
    assert_ne!(s.role_of(1, "/a:b"), Some(FieldRole::Path));
    assert_ne!(s.role_of(2, "//x:/y"), Some(FieldRole::Path));
}

#[test]
fn a_table_with_right_aligned_numbers_has_headings_and_usage_severity() {
    let s = screen(&[
        "Filesystem      Size  Used Avail Use% Mounted on",
        "/dev/sda1        50G   30G   18G  63% /",
        "/dev/sdb1       100G   80G   20G  80% /srv",
        "/dev/sdc1       100G   95G  5.0G  95% /data",
        "tmpfs           3.9G     0  3.9G   0% /dev/shm",
    ]);
    assert!(s.has(0, "Filesystem", FieldRole::Heading));
    assert!(s.has(0, "Size", FieldRole::Heading));
    assert!(s.has(0, "Used Avail Use% Mounted on", FieldRole::Heading));
    // Under the usage title only: below 75% stays a percentage.
    assert_eq!(s.role_of(1, "63%"), Some(FieldRole::Percent));
    assert_eq!(s.role_of(2, "80%"), Some(FieldRole::Warning));
    assert_eq!(s.role_of(3, "95%"), Some(FieldRole::Error));
    assert_eq!(s.role_of(4, "0%"), Some(FieldRole::Percent));
    assert_eq!(s.role_of(3, "100G"), Some(FieldRole::Size));
}

#[test]
fn a_percentage_outside_the_usage_column_keeps_its_color() {
    let s = screen(&[
        "Filesystem      Size  Used Avail Use% Mounted on",
        "/dev/sda1        50G   30G   18G  63% /",
        "/dev/sdb1       100G   80G   20G  96% /srv",
        "Coverage 95% 80% 75% 90%",
    ]);
    assert_eq!(s.role_of(2, "96%"), Some(FieldRole::Error));
    assert_eq!(s.role_of(3, "95%"), Some(FieldRole::Percent));
}

#[test]
fn socket_states_are_colored_under_dense_titles() {
    let s = screen(&[
        "Proto Recv-Q Send-Q Local Address           Foreign Address         State       PID/Program name",
        "tcp        0      0 0.0.0.0:22              0.0.0.0:*               LISTEN      1234/sshd",
        "tcp        0      0 10.0.0.2:22             10.0.0.9:51234          ESTABLISHED 1300/sshd",
        "tcp        0      0 10.0.0.2:80             10.0.0.9:51235          TIME_WAIT   -",
    ]);
    assert!(s.has(0, "State", FieldRole::Heading));
    assert_eq!(s.role_of(1, "LISTEN"), Some(FieldRole::Muted));
    assert_eq!(s.role_of(2, "ESTABLISHED"), Some(FieldRole::Success));
    assert_eq!(s.role_of(3, "TIME_WAIT"), Some(FieldRole::Warning));
}

#[test]
fn title_case_prose_is_not_a_dense_table() {
    let s = screen(&[
        "Hello World From Rust",
        "This line is prose and should not match anything at all",
        "Plain Title Case Words Only",
        "Another Title Case Words Row",
        "Name Size Used Avail",
        "a b c d",
        "Total Used Free Shared",
    ]);
    for row in 0..7 {
        assert!(
            s.fields(row)
                .iter()
                .all(|(_, role)| *role != FieldRole::Heading),
            "row {row}: {:?}",
            s.fields(row)
        );
    }
}

#[test]
fn a_table_after_many_other_cells_still_has_its_headings() {
    // Every state word of a row is a field in a shared pool; a long screen of
    // them must not leave later tables without headings.
    let mut rows: Vec<String> = (0..80)
        .map(|i| format!("pod-{i}   1/1   Running"))
        .collect();
    rows.push(String::new());
    rows.push("NAME    READY   STATUS".to_owned());
    rows.push("web-0   1/1     Running".to_owned());
    rows.push("web-1   1/1     Failed".to_owned());
    let refs: Vec<&str> = rows.iter().map(String::as_str).collect();
    let s = screen(&refs);
    let header = 81;
    assert!(s.has(header, "NAME", FieldRole::Heading));
    assert!(s.has(header + 2, "Failed", FieldRole::Error));
}

#[test]
fn a_long_listing_names_what_each_entry_is() {
    let s = screen(&[
        "total 48",
        "drwxr-xr-x  5 user user 4096 Dec 10 09:12 src",
        "-rw-r--r--  1 user user  220 Dec 10 09:12 .bashrc",
        "lrwxrwxrwx  1 user user   11 Dec 10 09:12 link -> target",
        "-rwxr-xr-x  1 user user 8120 Dec 10 09:12 run.sh",
        "drwxr-xr-x. 2 user user 4096 Dec 10 09:12 selinux dir",
        "-rw-r--r--  1 user user 4096 Dec 10 09:12 2024",
        "-rw-r--r--  1 user user 4096 Dec 10 09:12 v1.2.3.tar.gz",
    ]);
    assert!(s.has(0, "total", FieldRole::Muted));
    assert!(s.has(1, "drwxr-xr-x", FieldRole::Info));
    assert!(s.has(1, "src", FieldRole::Heading));
    assert!(s.has(2, "-rw-r--r--", FieldRole::Muted));
    assert_eq!(s.role_of(2, ".bashrc"), None);
    assert!(s.has(3, "lrwxrwxrwx", FieldRole::Identifier));
    assert!(s.has(3, "link", FieldRole::Identifier));
    assert!(s.has(3, "->", FieldRole::Muted));
    assert!(s.has(3, "target", FieldRole::Path));
    assert!(s.has(4, "-rwxr-xr-x", FieldRole::Muted));
    assert!(s.has(4, "run.sh", FieldRole::Success));
    assert!(s.has(5, "drwxr-xr-x", FieldRole::Info));
    assert!(s.has(5, "selinux", FieldRole::Heading));
    assert!(s.has(5, "dir", FieldRole::Heading));
    // A name is never a number or a version, whatever it looks like.
    assert_eq!(s.role_of(6, "2024"), None);
    assert_eq!(s.role_of(7, "v1.2.3.tar.gz"), None);
    assert!(s.has(7, "4096", FieldRole::Number));
}

#[test]
fn permission_words_outside_a_listing_row_are_left_alone() {
    let s = screen(&[
        "drwxr-xr-x is how a directory looks",
        "The mode -rw-r--r-- means read and write",
        "-rw-r--r-- 1 user user",
        "total 48 files were counted",
        "total",
    ]);
    for row in 0..5 {
        assert!(
            s.fields(row).iter().all(|(_, role)| !matches!(
                role,
                FieldRole::Info | FieldRole::Muted | FieldRole::Identifier
            )),
            "row {row}: {:?}",
            s.fields(row)
        );
    }
}

#[test]
fn tree_connectors_are_quiet_and_directories_have_children() {
    let s = screen(&[
        ".",
        "├── src",
        "│   ├── main.rs",
        "│   └── lib.rs",
        "├── docs",
        "│   └── link -> ../README.md",
        "├── empty",
        "└── Cargo.toml",
        "",
        "2 directories, 4 files",
    ]);
    assert_eq!(s.kind(1), LineKind::ListItem);
    assert!(s.has(1, "├──", FieldRole::Muted));
    assert!(s.has(1, "src", FieldRole::Heading));
    assert!(s.has(2, "│   ├──", FieldRole::Muted));
    assert_eq!(s.role_of(2, "main.rs"), None);
    assert!(s.has(4, "docs", FieldRole::Heading));
    assert!(s.has(5, "link", FieldRole::Identifier));
    assert!(s.has(5, "../README.md", FieldRole::Path));
    // Nothing is deeper below an empty directory or a file.
    assert_eq!(s.role_of(6, "empty"), None);
    assert_eq!(s.role_of(7, "Cargo.toml"), None);
    assert!(s.has(9, "2", FieldRole::Number));
}

#[test]
fn ascii_tree_connectors_are_only_read_inside_a_tree() {
    let s = screen(&[
        ".",
        "|-- src",
        "|   `-- main.rs",
        "`-- Cargo.toml",
        "",
        "see below for details",
        "|-- a row that is not part of any tree",
        "`-- neither is this one",
    ]);
    assert!(s.has(1, "|--", FieldRole::Muted));
    assert!(s.has(1, "src", FieldRole::Heading));
    assert!(s.has(2, "|   `--", FieldRole::Muted));
    assert!(s.has(3, "`--", FieldRole::Muted));
    for row in [6, 7] {
        assert_ne!(s.kind(row), LineKind::ListItem, "row {row}");
        assert!(s
            .fields(row)
            .iter()
            .all(|(_, role)| *role != FieldRole::Heading));
    }
}
