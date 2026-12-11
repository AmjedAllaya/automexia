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
    let s = screen(&["Total: 0", "Total: 7", "0 failed, 3 passed"]);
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
