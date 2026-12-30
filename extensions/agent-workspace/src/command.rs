//! Conservative reading of shell command text.
//!
//! Agents send a command as one string. Policy needs to know which simple
//! commands it contains and whether the text can be understood at all. This
//! module splits on control operators, removes quoting, and flags every
//! construct it will not interpret: command substitution, subshells, here
//! documents, redirection to a file, leading variable assignments and control
//! flow. Policy never auto-allows a flagged segment.
//!
//! This is a guardrail against mistakes, not a sandbox. A determined program
//! can obfuscate a command. The sandbox of the agent or the operating system
//! remains the security boundary.

use crate::MAX_COMMAND_BYTES;

const MAX_SEGMENTS: usize = 64;
const MAX_TOKENS_PER_SEGMENT: usize = 256;
const MAX_NESTED_SCRIPT_DEPTH: usize = 3;
const CONTROL_WORDS: [&str; 17] = [
    "if", "then", "else", "elif", "fi", "for", "while", "until", "do", "done", "case",
    "esac", "function", "select", "coproc", "{", "}",
];
const SHELLS: [&str; 9] = [
    "sh",
    "bash",
    "zsh",
    "dash",
    "ksh",
    "fish",
    "pwsh",
    "powershell",
    "cmd",
];

/// One simple command, or part of one, with quoting removed.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Segment {
    pub tokens: Vec<String>,
    /// The text holds a construct this module does not interpret.
    pub complex: bool,
}

/// The segments of a command line.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Analysis {
    pub segments: Vec<Segment>,
}

impl Analysis {
    /// True when any segment could not be fully understood.
    pub fn has_complex_segment(&self) -> bool {
        self.segments.iter().any(|segment| segment.complex)
    }
}

/// Split a command line into segments.
pub fn analyze(command: &str) -> Analysis {
    if command.len() > MAX_COMMAND_BYTES {
        // Too large to read faithfully: keep a bounded token view for deny and
        // ask rules, and mark it so that nothing auto-allows it.
        let tokens = command
            .split_whitespace()
            .take(MAX_TOKENS_PER_SEGMENT)
            .map(str::to_owned)
            .collect();
        return Analysis {
            segments: vec![Segment {
                tokens,
                complex: true,
            }],
        };
    }
    Scanner::new(command).run()
}

/// Segments that deny and ask rules must also inspect: the scripts handed to
/// a nested shell with `-c`, to any depth up to a small bound.
pub fn nested_segments(analysis: &Analysis) -> Vec<Segment> {
    let mut found = Vec::new();
    collect_nested(analysis, 0, &mut found);
    found
}

fn collect_nested(analysis: &Analysis, depth: usize, found: &mut Vec<Segment>) {
    if depth >= MAX_NESTED_SCRIPT_DEPTH {
        return;
    }
    for segment in &analysis.segments {
        let Some(program) = segment.tokens.iter().find(|token| !is_assignment(token))
        else {
            continue;
        };
        let name = crate::agent::executable_name(program);
        if !SHELLS.contains(&name.as_str()) {
            continue;
        }
        let script = segment
            .tokens
            .iter()
            .skip_while(|token| !is_script_flag(token))
            .nth(1);
        if let Some(script) = script {
            let inner = analyze(script);
            found.extend(inner.segments.iter().cloned());
            collect_nested(&inner, depth + 1, found);
        }
    }
}

fn is_script_flag(token: &str) -> bool {
    matches!(
        token,
        "-c" | "-lc" | "-ic" | "-Command" | "-command" | "/c" | "/C"
    )
}

/// True when `token` is `NAME=value` as a shell would read an assignment.
pub fn is_assignment(token: &str) -> bool {
    token.split_once('=').is_some_and(|(name, _)| {
        let mut chars = name.chars();
        chars
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
            && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
    })
}

struct Scanner<'a> {
    chars: std::iter::Peekable<std::str::Chars<'a>>,
    segments: Vec<Segment>,
    segment: Segment,
    token: String,
    in_token: bool,
    overflow: bool,
}

impl<'a> Scanner<'a> {
    fn new(command: &'a str) -> Self {
        Self {
            chars: command.chars().peekable(),
            segments: Vec::new(),
            segment: Segment::default(),
            token: String::new(),
            in_token: false,
            overflow: false,
        }
    }

    fn run(mut self) -> Analysis {
        while let Some(c) = self.chars.next() {
            match c {
                '\'' => self.single_quoted(),
                '"' => self.double_quoted(),
                '\\' => self.escape(),
                '#' if !self.in_token => self.comment(),
                ' ' | '\t' | '\r' => self.end_token(),
                '\n' | ';' => self.end_segment(),
                '&' => self.ampersand(),
                '|' => {
                    if matches!(self.chars.peek(), Some('|' | '&')) {
                        self.chars.next();
                    }
                    self.end_segment();
                }
                '<' | '>' => self.redirection(c),
                '(' | ')' => {
                    self.segment.complex = true;
                    self.push(c);
                }
                '`' => {
                    self.segment.complex = true;
                    self.push(c);
                }
                '$' => {
                    if self.chars.peek() == Some(&'(') {
                        self.segment.complex = true;
                    }
                    self.push(c);
                }
                other => self.push(other),
            }
            if self.overflow {
                break;
            }
        }
        self.end_segment();
        if self.overflow {
            if let Some(last) = self.segments.last_mut() {
                last.complex = true;
            }
        }
        Analysis {
            segments: self.segments,
        }
    }

    fn push(&mut self, c: char) {
        self.in_token = true;
        self.token.push(c);
    }

    fn end_token(&mut self) {
        if !self.in_token {
            return;
        }
        self.in_token = false;
        let token = std::mem::take(&mut self.token);
        if self.segment.tokens.len() >= MAX_TOKENS_PER_SEGMENT {
            self.overflow = true;
            return;
        }
        if self
            .segment
            .tokens
            .iter()
            .all(|existing| is_assignment(existing))
        {
            // Still in the leading-assignment area of the segment.
            if is_assignment(&token) || CONTROL_WORDS.contains(&token.as_str()) {
                self.segment.complex = true;
            }
        }
        self.segment.tokens.push(token);
    }

    fn end_segment(&mut self) {
        self.end_token();
        if self.segment.tokens.is_empty() && !self.segment.complex {
            return;
        }
        if self.segments.len() >= MAX_SEGMENTS {
            self.overflow = true;
            return;
        }
        let segment = std::mem::take(&mut self.segment);
        self.segments.push(segment);
    }

    fn single_quoted(&mut self) {
        self.in_token = true;
        loop {
            match self.chars.next() {
                Some('\'') => return,
                Some(c) => self.token.push(c),
                None => {
                    self.segment.complex = true;
                    return;
                }
            }
        }
    }

    fn double_quoted(&mut self) {
        self.in_token = true;
        loop {
            match self.chars.next() {
                Some('"') => return,
                Some('\\') => match self.chars.next() {
                    Some(c @ ('"' | '\\' | '$' | '`')) => self.token.push(c),
                    Some('\n') => {}
                    Some(c) => {
                        self.token.push('\\');
                        self.token.push(c);
                    }
                    None => {
                        self.segment.complex = true;
                        return;
                    }
                },
                Some('`') => {
                    self.segment.complex = true;
                    self.token.push('`');
                }
                Some('$') => {
                    if self.chars.peek() == Some(&'(') {
                        self.segment.complex = true;
                    }
                    self.token.push('$');
                }
                Some(c) => self.token.push(c),
                None => {
                    self.segment.complex = true;
                    return;
                }
            }
        }
    }

    fn escape(&mut self) {
        match self.chars.next() {
            Some('\n') => {}
            Some(c) => self.push(c),
            None => self.segment.complex = true,
        }
    }

    fn comment(&mut self) {
        for c in self.chars.by_ref() {
            if c == '\n' {
                break;
            }
        }
        self.end_segment();
    }

    fn ampersand(&mut self) {
        if self.chars.peek() == Some(&'>') {
            // `&>file` and `&>>file` redirect both output streams.
            self.chars.next();
            self.redirect_target(true);
            return;
        }
        if self.chars.peek() == Some(&'&') {
            self.chars.next();
        }
        self.end_segment();
    }

    fn redirection(&mut self, first: char) {
        // A leading file descriptor such as the 2 of `2>` is not an argument.
        if self.in_token
            && !self.token.is_empty()
            && self.token.bytes().all(|b| b.is_ascii_digit())
        {
            self.token.clear();
            self.in_token = false;
        } else {
            self.end_token();
        }
        match (first, self.chars.peek().copied()) {
            ('<', Some('<')) => {
                // Here documents and here strings carry text this module cannot bound.
                self.segment.complex = true;
                self.chars.next();
                if self.chars.peek() == Some(&'<') {
                    self.chars.next();
                }
            }
            ('<', Some('(')) | ('>', Some('(')) => {
                self.segment.complex = true;
                self.chars.next();
            }
            ('<', Some('&')) => {
                self.chars.next();
                self.skip_word();
            }
            ('<', _) => self.skip_word(),
            _ => {
                if self.chars.peek() == Some(&'>') {
                    self.chars.next();
                }
                self.redirect_target(false);
            }
        }
    }

    /// Read the destination of an output redirection.
    fn redirect_target(&mut self, after_ampersand: bool) {
        if after_ampersand && self.chars.peek() == Some(&'>') {
            self.chars.next();
        }
        let duplicate = self.chars.peek() == Some(&'&');
        if duplicate {
            self.chars.next();
        }
        while matches!(self.chars.peek(), Some(' ' | '\t')) {
            self.chars.next();
        }
        let target = self.read_word();
        let harmless = target == "/dev/null"
            || (duplicate
                && (target == "-"
                    || target.bytes().all(|b| b.is_ascii_digit()) && !target.is_empty()));
        if !harmless {
            self.segment.complex = true;
        }
    }

    fn skip_word(&mut self) {
        while matches!(self.chars.peek(), Some(' ' | '\t')) {
            self.chars.next();
        }
        let _ = self.read_word();
    }

    fn read_word(&mut self) -> String {
        let mut word = String::new();
        while let Some(&c) = self.chars.peek() {
            if matches!(
                c,
                ' ' | '\t' | '\r' | '\n' | ';' | '&' | '|' | '<' | '>' | '(' | ')'
            ) {
                break;
            }
            self.chars.next();
            match c {
                '\'' | '"' => {
                    // A quoted target is a real path unless it is exactly /dev/null.
                    for inner in self.chars.by_ref() {
                        if inner == c {
                            break;
                        }
                        word.push(inner);
                    }
                }
                '\\' => {
                    if let Some(escaped) = self.chars.next() {
                        word.push(escaped);
                    }
                }
                other => word.push(other),
            }
        }
        word
    }
}

/// Tokens of a rule prefix, read with the same quoting rules.
pub fn rule_tokens(text: &str) -> Vec<String> {
    analyze(text)
        .segments
        .into_iter()
        .next()
        .map(|s| s.tokens)
        .unwrap_or_default()
}

/// Remove secrets from command text before it is stored or shown elsewhere.
///
/// Redaction is token based, so the rest of the command stays readable.
pub fn redact(command: &str) -> String {
    redact_words(command, true)
}

/// Hide secrets in writing, where words such as "basic" and "token" are common:
/// only assigned values and passwords in addresses are hidden.
pub fn redact_prose(text: &str) -> String {
    redact_words(text, false)
}

fn redact_words(command: &str, shell: bool) -> String {
    let mut redactor = Redactor {
        shell,
        redact_next: false,
    };
    command
        .split_whitespace()
        .map(|word| redactor.word(word))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Like [`redact`], but with the command's own spaces and line breaks, for a
/// person who reads it before they approve it: two lines must not look like
/// one command.
pub fn redact_keeping_layout(command: &str) -> String {
    let mut redactor = Redactor {
        shell: true,
        redact_next: false,
    };
    let mut out = String::with_capacity(command.len());
    let mut rest = command;
    while let Some(first) = rest.chars().next() {
        let space = first.is_whitespace();
        let end = rest
            .find(|character: char| character.is_whitespace() != space)
            .unwrap_or(rest.len());
        let (run, next) = rest.split_at(end);
        if space {
            out.push_str(run);
        } else {
            out.push_str(&redactor.word(run));
        }
        rest = next;
    }
    out
}

/// Redaction of one word after another: a flag can make the next word secret.
struct Redactor {
    shell: bool,
    redact_next: bool,
}

impl Redactor {
    fn word(&mut self, word: &str) -> String {
        // A backslash that continues the line is not the value of a flag.
        if word == "\\" {
            return word.to_owned();
        }
        if self.redact_next {
            self.redact_next = false;
            return "[REDACTED]".to_owned();
        }
        let lower = word.to_ascii_lowercase();
        if let Some((name, _)) = word.split_once('=') {
            if secret_name(name) {
                return format!("{name}=[REDACTED]");
            }
        }
        if (self.shell && word.starts_with('-') && secret_name(word))
            || (self.shell && (lower == "bearer" || lower == "basic"))
        {
            self.redact_next = true;
            return word.to_owned();
        }
        redact_url_credentials(word)
    }
}

fn secret_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    [
        "password",
        "passwd",
        "secret",
        "token",
        "apikey",
        "api-key",
        "api_key",
        "credential",
        "authorization",
        "private-key",
        "private_key",
    ]
    .iter()
    .any(|marker| lower.contains(marker))
}

fn redact_url_credentials(word: &str) -> String {
    let Some(scheme_end) = word.find("://") else {
        return word.to_owned();
    };
    let rest = &word[scheme_end + 3..];
    let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    match rest[..authority_end].rfind('@') {
        Some(at) => format!("{}://[REDACTED]@{}", &word[..scheme_end], &rest[at + 1..]),
        None => word.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tokens(command: &str) -> Vec<Vec<String>> {
        analyze(command)
            .segments
            .into_iter()
            .map(|s| s.tokens)
            .collect()
    }

    fn only(command: &str) -> Segment {
        let mut analysis = analyze(command);
        assert_eq!(analysis.segments.len(), 1, "{command:?} -> {analysis:?}");
        analysis.segments.remove(0)
    }

    #[test]
    fn splits_control_operators_and_removes_quotes() {
        assert_eq!(
            tokens("git status && echo 'a b' | wc -l; ls"),
            vec![
                vec!["git", "status"],
                vec!["echo", "a b"],
                vec!["wc", "-l"],
                vec!["ls"]
            ]
        );
        assert_eq!(tokens(r#"git commit -m "fix \"x\"""#)[0][3], "fix \"x\"");
    }

    #[test]
    fn a_plain_command_is_not_complex() {
        assert!(!only("git log --oneline -n 5").complex);
        assert!(!only("cargo test 2>&1").complex);
        assert!(!only("ls > /dev/null 2>&1").complex);
    }

    #[test]
    fn constructs_that_are_not_interpreted_are_flagged() {
        for command in [
            "echo $(rm -rf /)",
            "echo `id`",
            "echo \"$(id)\"",
            "cat a > out.txt",
            "cat a >> out.txt",
            "cat a &> out.txt",
            "cat <<EOF",
            "diff <(a) b",
            "(cd x && ls)",
            "FOO=1 make",
            "for x in a; do rm $x; done",
            "echo 'unterminated",
            "echo trailing\\",
        ] {
            assert!(
                analyze(command).has_complex_segment(),
                "{command:?} must be flagged"
            );
        }
    }

    #[test]
    fn comments_and_line_continuations_are_handled() {
        assert_eq!(tokens("ls # rm -rf /"), vec![vec!["ls"]]);
        assert_eq!(tokens("ls \\\n-la"), vec![vec!["ls", "-la"]]);
        assert_eq!(tokens("a\nb"), vec![vec!["a"], vec!["b"]]);
    }

    #[test]
    fn nested_shell_scripts_are_exposed_to_rules() {
        let analysis = analyze("bash -c 'git status; sudo rm -rf /'");
        let nested = nested_segments(&analysis);
        assert!(nested
            .iter()
            .any(|s| s.tokens == ["sudo", "rm", "-rf", "/"]));
        let deep = analyze("sh -c \"bash -c 'rm -rf /'\"");
        assert!(nested_segments(&deep)
            .iter()
            .any(|s| s.tokens == ["rm", "-rf", "/"]));
        assert!(nested_segments(&analyze("echo -c hi")).is_empty());
    }

    #[test]
    fn oversized_commands_stay_bounded_and_unallowable() {
        let huge = format!("echo {}", "a ".repeat(MAX_COMMAND_BYTES));
        let analysis = analyze(&huge);
        assert_eq!(analysis.segments.len(), 1);
        assert!(analysis.segments[0].complex);
        assert!(analysis.segments[0].tokens.len() <= MAX_TOKENS_PER_SEGMENT);
        let many = "a;".repeat(MAX_SEGMENTS * 2);
        let analysis = analyze(&many);
        assert!(analysis.segments.len() <= MAX_SEGMENTS);
        assert!(analysis.has_complex_segment());
    }

    #[test]
    fn redaction_that_keeps_the_layout_hides_the_same_words() {
        let command = "cd build\n  curl -H 'Authorization: Bearer abc' \\\n    --token \\\n    s3cret https://me:pw@example.test/x";
        let shown = redact_keeping_layout(command);
        assert_eq!(
            shown,
            "cd build\n  curl -H 'Authorization: Bearer [REDACTED] \\\n    --token \\\n    [REDACTED] https://[REDACTED]@example.test/x"
        );
        assert_eq!(
            redact(command),
            shown.split_whitespace().collect::<Vec<_>>().join(" ")
        );
        assert_eq!(redact_keeping_layout(""), "");
    }

    #[test]
    fn redaction_keeps_the_command_readable() {
        assert_eq!(
            redact("curl -H 'Authorization: Bearer abc123' https://u:pw@example.com/x"),
            "curl -H 'Authorization: Bearer [REDACTED] https://[REDACTED]@example.com/x"
        );
        assert_eq!(
            redact("API_TOKEN=abc make deploy"),
            "API_TOKEN=[REDACTED] make deploy"
        );
        assert_eq!(
            redact("tool --password hunter2 --verbose"),
            "tool --password [REDACTED] --verbose"
        );
        assert_eq!(redact("tool --api-key=zzz"), "tool --api-key=[REDACTED]");
        assert_eq!(redact("git status"), "git status");
    }

    #[test]
    fn rule_tokens_use_the_same_reading() {
        assert_eq!(
            rule_tokens("git 'push' --force"),
            vec!["git", "push", "--force"]
        );
        assert!(rule_tokens("   ").is_empty());
    }

    proptest::proptest! {
        #[test]
        fn analysis_never_panics_and_stays_bounded(command in "\\PC{0,400}") {
            let analysis = analyze(&command);
            proptest::prop_assert!(analysis.segments.len() <= MAX_SEGMENTS);
            for segment in &analysis.segments {
                proptest::prop_assert!(segment.tokens.len() <= MAX_TOKENS_PER_SEGMENT);
            }
            let _ = nested_segments(&analysis);
            let _ = redact(&command);
        }
    }
}
