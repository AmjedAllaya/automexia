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
