use automexia_extension_api::SemanticSeverity;

mod kubernetes_tables;
mod operational;
mod workloads;
pub use kubernetes_tables::RowClassifier;
#[doc(hidden)]
pub use operational::operational_progress;

/// Shared byte ceiling for library classification and desktop snapshot capture.
pub const MAX_ROW_BYTES: usize = 32 * 1024;

#[doc(hidden)]
pub const MAX_OPERATIONAL_SPANS: usize = 5;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OutputDomain {
    General,
    Kubernetes,
    /// Snapshot provenance or budget is incomplete. Optional paint must not
    /// guess a status or tint the row as ordinary successful command output.
    Uncertain,
}

/// Domain ownership is retained even when a status is unknown or its colors
/// are disabled. Other optional decoration must not reinterpret those rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OutputClassification {
    pub domain: OutputDomain,
    pub severity: Option<SemanticSeverity>,
}

#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OperationalPart {
    Phase,
    Subject,
    Measurement,
    Version,
    Detail,
}

/// Half-open byte range in the original logical row.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OperationalSpan {
    pub start: usize,
    pub end: usize,
    pub role: OperationalPart,
}

#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OperationalRow {
    pub severity: SemanticSeverity,
    pub spans: [Option<OperationalSpan>; MAX_OPERATIONAL_SPANS],
}

impl OperationalRow {
    pub fn classification(&self) -> OutputClassification {
        OutputClassification {
            domain: OutputDomain::General,
            severity: Some(self.severity),
        }
    }
}

/// Kubernetes and incomplete provenance always own their rows. General log
/// colors own theirs only while enabled; otherwise the command result may tint
/// the background without altering source text or its ANSI foreground.
pub fn protects_command_background(
    classification: Option<OutputClassification>,
    logs_enabled: bool,
) -> bool {
    classification.is_some_and(|value| match value.domain {
        OutputDomain::General => logs_enabled,
        OutputDomain::Kubernetes | OutputDomain::Uncertain => true,
    })
}

pub fn appearance_for(
    presentation: &rio_backend::config::presentation::Presentation,
    classification: OutputClassification,
) -> Option<&rio_backend::config::presentation::HighlightAppearance> {
    match classification.domain {
        OutputDomain::General => presentation
            .output_highlighting
            .then_some(&presentation.highlight),
        OutputDomain::Kubernetes => presentation
            .kubernetes_highlighting
            .then_some(&presentation.kubernetes),
        OutputDomain::Uncertain => None,
    }
}

pub fn classify_row(text: &str) -> Option<OutputClassification> {
    operational_progress(text)
        .map(|row| row.classification())
        .or_else(|| classify_row_without_operational(text))
}

fn classify_row_without_operational(text: &str) -> Option<OutputClassification> {
    if text.len() > MAX_ROW_BYTES {
        return None;
    }
    let text = text.trim_matches('\0').trim();
    if text.is_empty() {
        return None;
    }
    // Plain shells often emit these without ANSI. They carry information, not
    // resource health, and therefore use the same user-selected log palette.
    // Recognize paths before keyword scanning so an "error" directory is not
    // painted as a failure. Path-prefixed diagnostics are excluded below.
    if is_plain_path(text) || is_plain_notice(text) {
        return Some(OutputClassification {
            domain: OutputDomain::General,
            severity: Some(SemanticSeverity::Info),
        });
    }
    if let Some(classification) = kubernetes_tables::named_resource(text) {
        return Some(classification);
    }
    if starts_ascii_case_insensitive(text, "error from server")
        || starts_ascii_case_insensitive(
            text,
            "error: the server doesn't have a resource type",
        )
    {
        return Some(OutputClassification {
            // A CLI diagnostic describes the failed command, not a resource
            // status. It follows ordinary error colours even when Kubernetes
            // status decoration is disabled. Resource rows retain their domain.
            domain: OutputDomain::General,
            severity: Some(SemanticSeverity::Error),
        });
    }
    if let Some(severity) = workloads::classify_kubernetes(text) {
        return Some(OutputClassification {
            domain: OutputDomain::Kubernetes,
            severity,
        });
    }
    if let Some(severity) = workloads::classify_general(text) {
        return Some(OutputClassification {
            domain: OutputDomain::General,
            severity,
        });
    }
    classify_general_text(text).map(|severity| OutputClassification {
        domain: OutputDomain::General,
        severity: Some(severity),
    })
}

#[cfg(test)]
mod kubernetes_table_tests;
#[cfg(test)]
#[path = "output_semantics_tests.rs"]
mod status_tests;

/// Classify one visible terminal row without allocating and without mutating
/// terminal bytes. Explicit application ANSI colors still win in grid_emit.
pub fn classify_row_text(text: &str) -> Option<SemanticSeverity> {
    classify_row(text).and_then(|classification| classification.severity)
}

fn classify_general_text(text: &str) -> Option<SemanticSeverity> {
    if let Some(level) = structured_log_level(text) {
        return Some(level);
    }

    if has_failure_count_or_word(text) {
        return Some(SemanticSeverity::Error);
    }

    const ERROR_TERMS: &[&str] = &[
        // Shell / process failures.
        "command not found",
        "unknown command",
        "is not recognized as an internal or external command",
        "is not recognized as the name of a cmdlet",
        "is not recognized as a name of a cmdlet",
        "cannot find path",
        "cannot find the path",
        "the system cannot find the file specified",
        "no such file or directory",
        "permission denied",
        "access denied",
        "operation not permitted",
        "fatal:",
        "panic:",
        "exception",
        "traceback (most recent call last)",
        // Connectivity / auth / TLS.
        "error from server",
        "error response from daemon",
        "unable to connect",
        "connection refused",
        "connection reset",
        "could not resolve host",
        "no such host",
        "forbidden",
        "unauthorized",
        "authentication failed",
        "timed out",
        "timeout",
        "certificate error",
        "certificate has expired",
        "x509",
        // Kubernetes/container failure states carried over from Automexia kgp.
        "crashloopbackoff",
        "imagepullbackoff",
        "errimagepull",
        "errimageneverpull",
        "createcontainerconfigerror",
        "createcontainererror",
        "runcontainererror",
        "containercannotrun",
        "invalidimagename",
        "oomkilled",
        "outofmemory",
        "outofcpu",
        "deadlineexceeded",
        "unexpectedadmissionerror",
        "starterror",
        "prestart",
        "poststart",
        "unhealthy",
        "evicted",
        "nodelost",
        "back-off restarting failed container",
        "insufficient cpu",
        "insufficient memory",
        "no space left on device",
        "diskpressure",
        "networkunavailable",
        "dns lookup failed",
        // Git/build/general hard failure vocabulary.
        "merge conflict",
        "conflict (content)",
        "npm err!",
        "npm error",
        "fullyqualifiederrorid",
        "categoryinfo",
        "error[",
        "rejected]",
        "build failed",
        "test failed",
        "tests failed",
        " failure",
        "unsuccessful",
        "unsuccessfully",
        "not successful",
        "not completed",
    ];
    if ERROR_TERMS
        .iter()
        .any(|term| contains_phrase(text, term.trim()))
    {
        return Some(SemanticSeverity::Error);
    }

    const WARNING_TERMS: &[&str] = &[
        "warning:",
        "warn:",
        "deprecated",
        "deprecation",
        " pending",
        "pending ",
        "containercreating",
        "podinitializing",
        "terminating",
        " waiting",
        "waiting ",
        "notready",
        "not ready",
        "schedulinggated",
        "init:",
        "degraded",
        "backoff",
        "back-off",
        "retrying",
        "progressing",
        "rate limit",
        "throttle",
        "throttled",
        "throttling",
        "unknown",
    ];
    if WARNING_TERMS.iter().any(|term| {
        let term = term.trim();
        contains_phrase(text, term)
            && !(matches!(term, "waiting" | "pending") && says_none(text))
    }) {
        return Some(SemanticSeverity::Warning);
    }

    const SUCCESS_TERMS: &[&str] = &[
        "tests completed",
        "test completed",
        " status: healthy",
        "status=healthy",
        " successfully",
        "successfully ",
        " success",
        "ready true",
        "available true",
        "apply complete!",
        "build succeeded",
        "tests passed",
        "test result: ok",
        "finished `dev` profile",
        "finished `release` profile",
        "finished `test` profile",
    ];
    if SUCCESS_TERMS
        .iter()
        .any(|term| contains_phrase(text, term.trim()))
    {
        return Some(SemanticSeverity::Success);
    }

    // A wrapped status can lose its READY column. Completion alone still does
    // not prove readiness; explicit successful command summaries above do.
    if contains_phrase(text, "Completed")
        || contains_phrase(text, "Succeeded")
        || is_operational_table_header(text)
        || is_progress_message(text)
    {
        return Some(SemanticSeverity::Info);
    }

    None
}

fn is_plain_path(text: &str) -> bool {
    // Inspect syntax only, independently of the host OS. No path resolution,
    // filesystem probing or remote access belongs in output classification.
    let tail = if text.as_bytes().first().is_some_and(u8::is_ascii_alphabetic)
        && (text.get(1..3) == Some(":\\") || text.get(1..3) == Some(":/"))
    {
        &text[3..]
    } else if let Some(tail) = text.strip_prefix("\\\\") {
        if !tail.contains('\\') {
            return false;
        }
        tail
    } else if let Some(tail) = text
        .strip_prefix("~/")
        .or_else(|| text.strip_prefix("./"))
        .or_else(|| text.strip_prefix("../"))
        .or_else(|| text.strip_prefix('/'))
    {
        tail
    } else {
        return false;
    };
    // A path has single spaces at most; two together separate the columns of a
    // listing (`/dev/sda1   50G   30G   63%   /`), which is not a lone path.
    !tail.starts_with(char::is_whitespace)
        && !tail.starts_with("/ ")
        && !tail.contains("  ")
        && !tail
            .chars()
            .any(|c| c.is_control() || matches!(c, ':' | '|' | '<' | '>'))
}

fn is_plain_notice(text: &str) -> bool {
    if matches!(
        text,
        "logout" | "exit" | "No resources found" | "No resources found."
    ) {
        return true;
    }
    text.strip_prefix("No resources found in ")
        .and_then(|value| value.strip_suffix(" namespace."))
        .is_some_and(|namespace| {
            !namespace.is_empty()
                && namespace
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"-_.".contains(&c))
        })
}

fn structured_log_level(text: &str) -> Option<SemanticSeverity> {
    // Common human and structured logger formats: ERROR:, [WARN],
    // `2026-... INFO ...`, `level=error`, and JSON `"level":"debug"`.
    for token in text.split_whitespace().take(4) {
        let token = token.trim_matches(|c: char| {
            matches!(
                c,
                '[' | ']' | '(' | ')' | '{' | '}' | ':' | ',' | '"' | '\''
            )
        });
        if token.eq_ignore_ascii_case("error")
            || token.eq_ignore_ascii_case("err")
            || token.eq_ignore_ascii_case("err!")
            || token.eq_ignore_ascii_case("fatal")
            || token.eq_ignore_ascii_case("critical")
            || token.eq_ignore_ascii_case("crit")
            || starts_ascii_case_insensitive(token, "error[")
        {
            return Some(SemanticSeverity::Error);
        }
        if token.eq_ignore_ascii_case("warn")
            || token.eq_ignore_ascii_case("warning")
            || token.eq_ignore_ascii_case("wrn")
        {
            return Some(SemanticSeverity::Warning);
        }
        if token.eq_ignore_ascii_case("info")
            || token.eq_ignore_ascii_case("inf")
            || token.eq_ignore_ascii_case("notice")
            || token.eq_ignore_ascii_case("message")
        {
            return Some(SemanticSeverity::Info);
        }
        if token.eq_ignore_ascii_case("debug")
            || token.eq_ignore_ascii_case("dbg")
            || token.eq_ignore_ascii_case("trace")
            || token.eq_ignore_ascii_case("trc")
        {
            return Some(SemanticSeverity::Debug);
        }
        // Only a leading level or a level following timestamp fields is a
        // declaration. Ordinary prose containing "info" is not a log prefix.
        if !token.bytes().any(|byte| byte.is_ascii_digit())
            || !token.bytes().any(|byte| b"-:./+TZtz".contains(&byte))
            || !token
                .bytes()
                .all(|byte| byte.is_ascii_digit() || b"-:./+TZtz".contains(&byte))
        {
            break;
        }
    }

    for (needle, severity) in [
        ("level=error", SemanticSeverity::Error),
        ("level=err", SemanticSeverity::Error),
        ("lvl=error", SemanticSeverity::Error),
        ("level=fatal", SemanticSeverity::Error),
        ("severity=error", SemanticSeverity::Error),
        ("\"level\":\"error\"", SemanticSeverity::Error),
        ("\"level\": \"error\"", SemanticSeverity::Error),
        ("level=warn", SemanticSeverity::Warning),
        ("level=wrn", SemanticSeverity::Warning),
        ("lvl=warn", SemanticSeverity::Warning),
        ("level=warning", SemanticSeverity::Warning),
        ("severity=warning", SemanticSeverity::Warning),
        ("\"level\":\"warn\"", SemanticSeverity::Warning),
        ("\"level\": \"warn\"", SemanticSeverity::Warning),
        ("level=info", SemanticSeverity::Info),
        ("level=inf", SemanticSeverity::Info),
        ("lvl=info", SemanticSeverity::Info),
        ("severity=info", SemanticSeverity::Info),
        ("\"level\":\"info\"", SemanticSeverity::Info),
        ("\"level\": \"info\"", SemanticSeverity::Info),
        ("level=debug", SemanticSeverity::Debug),
        ("level=dbg", SemanticSeverity::Debug),
        ("lvl=debug", SemanticSeverity::Debug),
        ("level=trace", SemanticSeverity::Debug),
        ("\"level\":\"debug\"", SemanticSeverity::Debug),
        ("\"level\": \"debug\"", SemanticSeverity::Debug),
    ] {
        if contains_phrase(text, needle) {
            return Some(severity);
        }
    }
    None
}

fn is_operational_table_header(text: &str) -> bool {
    (contains_ascii_word(text, "NAME")
        && contains_ascii_word(text, "READY")
        && contains_ascii_word(text, "STATUS"))
        || (contains_ascii_case_insensitive(text, "CONTAINER ID")
            && contains_ascii_word(text, "IMAGE")
            && contains_ascii_word(text, "STATUS"))
}

fn is_progress_message(text: &str) -> bool {
    const PREFIXES: &[&str] = &[
        "Compiling ",
        "Checking ",
        "Building ",
        "Downloading ",
        "Downloaded ",
        "Updating ",
        "Pulling ",
        "Pushing ",
        "Creating ",
        "Planning ",
        "Plan: ",
        "Terraform will perform ",
    ];
    PREFIXES
        .iter()
        .any(|prefix| starts_ascii_case_insensitive(text, prefix))
}

fn has_failure_count_or_word(text: &str) -> bool {
    let mut tokens = text
        .split(|c: char| {
            c.is_whitespace() || matches!(c, ',' | ';' | ':' | '=' | '(' | ')')
        })
        .filter(|token| !token.is_empty())
        .peekable();
    let mut previous = "";
    while let Some(token) = tokens.next() {
        if ["failed", "error", "errors", "failures"]
            .iter()
            .any(|word| token.eq_ignore_ascii_case(word))
        {
            // In `10 failed, 0 errors`, the following zero belongs to errors.
            // Prefer an immediately preceding count; overflowing counts cannot
            // turn into zero through a failed integer conversion.
            let numeric_zero = |value: &str| {
                (!value.is_empty() && value.bytes().all(|byte| byte.is_ascii_digit()))
                    .then(|| value.bytes().all(|byte| byte == b'0'))
            };
            let is_zero = numeric_zero(previous)
                .or_else(|| tokens.peek().and_then(|next| numeric_zero(next)));
            if is_zero != Some(true) {
                return true;
            }
        }
        previous = token;
    }
    false
}

/// "0 waiting for you" and "No approvals waiting." report that nothing is held up.
fn says_none(text: &str) -> bool {
    let words = text.split_whitespace();
    words.clone().next().is_some_and(|first| {
        first.eq_ignore_ascii_case("no") || first.eq_ignore_ascii_case("nothing")
    }) || words.clone().zip(words.skip(1)).any(|(count, word)| {
        count == "0"
            && (starts_ascii_case_insensitive(word, "waiting")
                || starts_ascii_case_insensitive(word, "pending"))
    })
}

fn contains_phrase(text: &str, phrase: &str) -> bool {
    let word = |byte: u8| {
        !byte.is_ascii() || byte.is_ascii_alphanumeric() || b"_-/".contains(&byte)
    };
    let bytes = text.as_bytes();
    bytes
        .windows(phrase.len())
        .enumerate()
        .any(|(start, part)| {
            // Reject interior bytes before comparing the phrase. Long ordinary
            // words otherwise pay for every vocabulary comparison at every byte.
            (start == 0 || !word(bytes[start - 1]))
                && part.eq_ignore_ascii_case(phrase.as_bytes())
                && (start + part.len() == bytes.len() || !word(bytes[start + part.len()]))
        })
}

fn starts_ascii_case_insensitive(haystack: &str, needle: &str) -> bool {
    haystack
        .get(..needle.len())
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case(needle))
}

fn contains_ascii_word(haystack: &str, needle: &str) -> bool {
    haystack.split_whitespace().any(|token| {
        token
            .trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '_')
            .eq_ignore_ascii_case(needle)
    })
}

fn find_ascii_case_insensitive(haystack: &str, needle: &str) -> Option<usize> {
    if needle.is_empty() {
        return Some(0);
    }
    let needle = needle.as_bytes();
    haystack
        .as_bytes()
        .windows(needle.len())
        .position(|window| window.eq_ignore_ascii_case(needle))
}

fn contains_ascii_case_insensitive(haystack: &str, needle: &str) -> bool {
    find_ascii_case_insensitive(haystack, needle).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn screenshot_command_not_found_is_error() {
        assert_eq!(
            classify_row_text("version: command not found"),
            Some(SemanticSeverity::Error)
        );
        assert_eq!(
            classify_row_text(
                "'version' is not recognized as an internal or external command"
            ),
            Some(SemanticSeverity::Error)
        );
    }

    #[test]
    fn structured_logs_use_their_declared_level() {
        assert_eq!(
            classify_row_text("[ERROR] request failed"),
            Some(SemanticSeverity::Error)
        );
        assert_eq!(
            classify_row_text("2026-08-10 INFO service started"),
            Some(SemanticSeverity::Info)
        );
        assert_eq!(
            classify_row_text("level=warn retry scheduled"),
            Some(SemanticSeverity::Warning)
        );
        assert_eq!(
            classify_row_text(r#"{"level":"debug","msg":"poll"}"#),
            Some(SemanticSeverity::Debug)
        );
        assert_eq!(
            classify_row_text("[INF] service started"),
            Some(SemanticSeverity::Info)
        );
        assert_eq!(
            classify_row_text("[WRN] retry scheduled"),
            Some(SemanticSeverity::Warning)
        );
        assert_eq!(
            classify_row_text("[DBG] cache miss"),
            Some(SemanticSeverity::Debug)
        );
    }

    #[test]
    fn a_line_saying_nothing_waits_is_not_a_warning() {
        for quiet in [
            "No approvals waiting.",
            "nothing is pending",
            "Automexia agents · 0 panes · 0 waiting for you",
        ] {
            assert_eq!(classify_row_text(quiet), None, "{quiet}");
        }
        for held in [
            "1 pane · 1 waiting for you",
            "10 pending",
            "web 0/1 Pending",
        ] {
            assert_eq!(
                classify_row_text(held),
                Some(SemanticSeverity::Warning),
                "{held}"
            );
        }
    }

    #[test]
    fn common_developer_failures_are_errors() {
        assert_eq!(
            classify_row_text("error[E0599]: no method named `foo` found"),
            Some(SemanticSeverity::Error)
        );
        assert_eq!(
            classify_row_text("npm ERR! code ELIFECYCLE"),
            Some(SemanticSeverity::Error)
        );
        assert_eq!(
            classify_row_text("FullyQualifiedErrorId : CommandNotFoundException"),
            Some(SemanticSeverity::Error)
        );
        assert_eq!(
            classify_row_text("Error response from daemon: pull access denied"),
            Some(SemanticSeverity::Error)
        );
    }

    #[test]
    fn semantic_classifier_preserves_zero_failure_summaries() {
        assert_ne!(
            classify_row_text("tests completed: 42 passed, 0 failed"),
            Some(SemanticSeverity::Error)
        );
        assert_eq!(
            classify_row_text("Error from server: Forbidden"),
            Some(SemanticSeverity::Error)
        );
        assert_eq!(
            classify_row_text("deployment progressing"),
            Some(SemanticSeverity::Warning)
        );
        assert_eq!(
            classify_row_text("apply completed successfully"),
            Some(SemanticSeverity::Success)
        );
    }

    #[test]
    fn kubernetes_running_readiness_controls_severity() {
        assert_eq!(
            classify_row_text("api 2/2 Running"),
            Some(SemanticSeverity::Success)
        );
        assert_eq!(
            classify_row_text("api 1/2 Running"),
            Some(SemanticSeverity::Warning)
        );
        assert_eq!(
            classify_row_text("NAME READY STATUS RESTARTS AGE"),
            Some(SemanticSeverity::Info)
        );
    }

    #[test]
    fn docker_statuses_are_semantic() {
        assert_eq!(
            classify_row_text("web Up 2 minutes (healthy)"),
            Some(SemanticSeverity::Success)
        );
        assert_eq!(
            classify_row_text("api Exited (1) 3 seconds ago"),
            Some(SemanticSeverity::Error)
        );
        assert_eq!(
            classify_row_text("worker Restarting (1)"),
            Some(SemanticSeverity::Warning)
        );
    }

    #[test]
    fn cargo_progress_and_finish_are_semantic() {
        assert_eq!(
            classify_row_text("Compiling sugarloaf v0.5.20"),
            Some(SemanticSeverity::Info)
        );
        assert_eq!(
            classify_row_text(
                "Finished `release` profile [optimized] target(s) in 2m 41s"
            ),
            Some(SemanticSeverity::Success)
        );
    }

    #[test]
    fn readiness_ratio_ignores_invalid_tokens() {
        assert_eq!(classify_row_text("x/y 3/3"), None);
        assert_eq!(classify_row_text("0/0"), None);
        assert_eq!(classify_row_text("no ratio"), None);
    }
}
