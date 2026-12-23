use serde::{Deserialize, Serialize};

/// Default alphabet for hint labels
pub const DEFAULT_HINTS_ALPHABET: &str = "jfkdls;ahgurieowpq";

/// Default URL/path regex pattern.
///
/// Derived from ghostty's `src/config/url.zig` (MIT, Copyright (c) 2024
/// Mitchell Hashimoto, Ghostty contributors), last synchronised with upstream
/// as of Ghostty `2f1c682` (2026-12-09). Requires a regex engine with
/// lookbehind support: Automexia uses Oniguruma through the `onig` crate.
/// Three alternations:
///
/// 1. **Schemed URLs**: `http://`, `https://`, `mailto:`, `file:`, `ssh:`,
///    `magnet:`, `ipfs://`, `gemini://`, etc. IPv6 literals supported.
///    Trailing `.` / `,` and unbalanced parens are excluded via lookbehind.
/// 2. **Rooted or explicitly-relative paths**: `/abs`, `./rel`, `../rel`,
///    `~/x`, `.hidden/x`, `$VAR/x`. Each prefix is guarded by lookbehinds
///    so the `~/` inside `foo~/bar` and the `/` inside `foo/bar` aren't
///    mis-matched. Paths with internal spaces are supported when they
///    contain a dotted filename segment.
/// 3. **Bare relative paths**: `word/.../name.ext`. A dotted segment is
///    required (a trailing dot does not count), and lookbehinds prevent
///    matching mid-word starts.
/// 4. **Bare file names with a position** (Automexia's addition): `main.c:12`,
///    `main_test.go:12:5`, or `Program.cs(14,9):` as printed by compilers, test
///    runners and `grep -n`, and build files such as `Makefile:3`. Without a
///    position a bare name is ordinary text, and `host.com:443` is not a file.
///
/// Branches 2 and 3 also take an adjacent `(line)` or `(line,column)`, the form
/// MSVC and TypeScript print.
///
/// A path never ends in sentence punctuation (`:` `.` `;` `!` `?`), so
/// `See /etc/hosts.` matches `/etc/hosts`. The dots of a final `.` or `..`
/// segment are kept (`cd ../..`). A path also never includes trailing spaces,
/// which full-screen programs often leave behind as blank cells.
pub const DEFAULT_URL_REGEX: &str = concat!(
 // schemed URLs
    "(?:https?://|mailto:|ftp://|file:|ssh:|git://|ssh://|tel:|magnet:|ipfs://|ipns://|gemini://|gopher://|news:)",
    "(?:",
 // IPv6 literal. One `+` only: a nested quantifier over the same class makes
 // Oniguruma backtrack quadratically on an unclosed `[` followed by hex.
        r"(?:\[[:0-9a-fA-F]+\](?::[0-9]+)?)",
        "|",
        r"[\w\-.~:/?#@!$&*+,;=%]+(?:[\(\[]\w*[\)\]])?",
    ")+",
    r"(?<![,.])",
    "|",
 // rooted or explicitly-relative paths
    r"(?:\.\./|\./|(?<!\w)~/|(?:[\w][\w\-.]*/)*(?<!\w)\$[A-Za-z_]\w*/|\.[\w][\w\-.]*/|(?<![\w~/])/(?!/))",
    "(?:",
 // Dotted: file-like, allows internal spaces around dotted segments.
        r"(?=[\w\-.~:/?#@!$&*+;=%]*\.)",
        r"[\w\-.~:/?#@!$&*+;=%]+",
        r"(?:(?<![:;!?]) (?!\w+://)(?!\.{0,2}/)(?!~/)[\w\-.~:/?#@!$&*+;=%]*[/.])*",
        r"(?:(?<![:.;!?])|(?<=/\.)(?!\.)|(?<=/\.\.)(?!\.))",
        "|",
 // Non-dotted: directory-like, broader.
        r"(?![\w\-.~:/?#@!$&*+;=%]*\.)",
        r"[\w\-.~:/?#@!$&*+;=%]+",
        r"(?:(?<![:;!?]) (?!\w+://)(?!\.{0,2}/)(?!~/)[\w\-.~:/?#@!$&*+;=%]+)*",
        r"(?:(?<![:.;!?])|(?<=/\.)(?!\.)|(?<=/\.\.)(?!\.))",
    ")",
    r"(?:\(\d+(?:,\d+)?\))?",
    "|",
 // bare relative paths (word/foo.ext). A dot that ends the path does not make
 // it dotted, so `see foo/bar.` is not a file path.
    r"(?=[\w\-.~:/?#@!$&*+;=%]*\.[\w\-.~:/?#@!$&*+;=%])",
    r"(?<!\$\d*)(?<!\w)[\w][\w\-.]*/",
    r"[\w\-.~:/?#@!$&*+;=%]+",
    r"(?:(?<![:.;!?])|(?<=/\.)(?!\.)|(?<=/\.\.)(?!\.))",
    r"(?:\(\d+(?:,\d+)?\))?",
    "|",
 // bare file name followed by its position
    r"(?<![\w\-.~/\\:?#@!$&*+;=%])",
    "(?:",
        r"[\w][\w\-]*(?:\.[\w\-]+)*\.[A-Za-z]\w*",
        r"(?<!\.com)(?<!\.net)",
        "|",
 // build files without an extension; `file:` inside them is not a URL
        r"(?:[A-Z][A-Za-z]*file|makefile|justfile)",
    ")",
    "(?:",
        r"(?::\d+){1,2}(?![\w/])",
        "|",
 // `name(12):` only, so that code such as `console.log(1)` is not a file.
        r"\(\d+(?:,\d+)?\)(?= ?: \S)",
    ")",
);

/// Hints configuration
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Hints {
    /// Characters used for hint labels
    #[serde(default = "default_hints_alphabet")]
    pub alphabet: String,

    /// List of hint rules
    #[serde(default = "default_hints_enabled")]
    pub rules: Vec<Hint>,

    /// Editor that the `Open` action uses for `file:line` links. When unset
    /// they open in the editor `amx edit` uses (`editor` in `amx.toml`).
    #[serde(default, rename = "open-file", skip_serializing_if = "Option::is_none")]
    pub open_file: Option<FileEditor>,
}

/// A user's own editor. It is started with exactly these arguments, never
/// through a shell.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FileEditor {
    /// A program name found on `PATH`, or a full path.
    pub program: String,

    /// `{file}`, `{line}` and `{column}` are replaced in each argument. The file
    /// is added as the last argument when none names `{file}`.
    #[serde(default)]
    pub args: Vec<String>,

    /// Set for an editor that runs in a terminal (vim, helix, nano): it then
    /// opens in a new split.
    #[serde(default)]
    pub terminal: bool,
}

impl Default for Hints {
    fn default() -> Self {
        Self {
            alphabet: default_hints_alphabet(),
            rules: default_hints_enabled(),
            open_file: None,
        }
    }
}

/// Individual hint configuration
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hint {
    /// Regex pattern to match
    #[serde(default)]
    pub regex: Option<String>,

    /// Whether to include OSC 8 hyperlinks
    #[serde(default = "default_bool_false")]
    pub hyperlinks: bool,

    /// Whether to apply post-processing to matches
    #[serde(default = "default_bool_true", rename = "post-processing")]
    pub post_processing: bool,

    /// Whether hints persist after selection
    #[serde(default = "default_bool_false")]
    pub persist: bool,

    /// Action to perform when hint is activated
    #[serde(flatten)]
    pub action: HintAction,

    /// Mouse configuration for this hint
    #[serde(default)]
    pub mouse: HintMouse,

    /// Keyboard binding to activate hint mode
    #[serde(default)]
    pub binding: Option<HintBinding>,
}

/// Actions that can be performed with hints
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum HintAction {
    /// Built-in action
    Action { action: HintInternalAction },
    /// Custom command
    Command { command: HintCommand },
}

/// Accepted TOML shapes for a rule's action, all of which resolve to
/// [`HintAction`]:
///
/// ```toml
/// action = "Copy"                                  # inline built-in
/// command = "open"                                 # inline command
/// command = { program = "open", args = ["-R"] }    # command with args
/// [hints.rules.action]                             # nested table, both
/// action = "Copy"                                  # keys accepted here
/// [hints.rules.command]
/// command = "open"
/// ```
///
/// The nested `[hints.rules.action] command = ...` form is what the
/// docs always showed; the serde derive only ever accepted the
/// double-nested spellings, so everything else failed with
/// "missing field action" (#1407).
impl<'de> Deserialize<'de> for HintAction {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum ActionValue {
            Inline(HintInternalAction),
            Nested { action: HintInternalAction },
            NestedCommand { command: HintCommand },
        }

        #[derive(Deserialize)]
        #[serde(untagged)]
        enum CommandValue {
            Inline(HintCommand),
            Nested { command: HintCommand },
        }

        #[derive(Deserialize)]
        struct Raw {
            #[serde(default)]
            action: Option<ActionValue>,
            #[serde(default)]
            command: Option<CommandValue>,
        }

        let raw = Raw::deserialize(deserializer)?;
        match (raw.action, raw.command) {
            (Some(ActionValue::Inline(action)), None)
            | (Some(ActionValue::Nested { action }), None) => {
                Ok(HintAction::Action { action })
            }
            (Some(ActionValue::NestedCommand { command }), None)
            | (None, Some(CommandValue::Inline(command)))
            | (None, Some(CommandValue::Nested { command })) => {
                Ok(HintAction::Command { command })
            }
            (Some(_), Some(_)) => Err(serde::de::Error::custom(
                "hint rule has both `action` and `command`; use one",
            )),
            (None, None) => Err(serde::de::Error::custom(
                "hint rule needs an `action` (e.g. \"Copy\") or a `command`",
            )),
        }
    }
}

/// Built-in hint actions
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub enum HintInternalAction {
    /// Copy the hint text to clipboard
    Copy,
    /// Paste the hint text
    Paste,
    /// Select the hint text
    Select,
    /// Move vi mode cursor to hint
    MoveViModeCursor,
    /// Hand the hint text to the platform's default handler.
    ///
    /// Preferred over naming an opener as a command, because the match
    /// comes from terminal output and is therefore attacker-controlled:
    /// the launcher must not be anything that parses metacharacters.
    Open,
}

/// Custom command configuration
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum HintCommand {
    /// Simple command string
    Simple(String),
    /// Command with arguments
    WithArgs {
        program: String,
        #[serde(default)]
        args: Vec<String>,
    },
}

/// Mouse configuration for hints
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HintMouse {
    /// Whether mouse highlighting is enabled
    #[serde(default = "default_bool_true")]
    pub enabled: bool,

    /// Required modifiers for mouse highlighting
    #[serde(default)]
    pub mods: Vec<String>,
}

impl Default for HintMouse {
    fn default() -> Self {
        #[cfg(target_os = "macos")]
        let default_mods = vec!["Super".to_string()];

        #[cfg(not(target_os = "macos"))]
        let default_mods = vec!["Alt".to_string()];

        Self {
            enabled: true,
            mods: default_mods,
        }
    }
}

/// Keyboard binding for hint activation
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HintBinding {
    /// Key to press
    pub key: String,

    /// Required modifiers
    #[serde(default)]
    pub mods: Vec<String>,

    /// Terminal mode requirements
    #[serde(default)]
    pub mode: Vec<String>,
}

// Default functions
fn default_hints_alphabet() -> String {
    DEFAULT_HINTS_ALPHABET.to_string()
}

fn default_hints_enabled() -> Vec<Hint> {
    vec![Hint {
        regex: Some(DEFAULT_URL_REGEX.to_string()),
        hyperlinks: true,
        post_processing: true,
        persist: false,
        action: HintAction::Action {
            action: HintInternalAction::Open,
        },
        mouse: HintMouse::default(),
        binding: Some(HintBinding {
            key: "O".to_string(),
            mods: vec!["Control".to_string(), "Alt".to_string()],
            mode: Vec::new(),
        }),
    }]
}

fn default_bool_true() -> bool {
    true
}

fn default_bool_false() -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_hints_default() {
        let hints = Hints::default();
        assert_eq!(hints.alphabet, DEFAULT_HINTS_ALPHABET);
        assert_eq!(hints.rules.len(), 1);

        let default_hint = &hints.rules[0];
        assert!(default_hint.regex.is_some());
        assert!(default_hint.hyperlinks);
        assert!(default_hint.post_processing);
        assert!(!default_hint.persist);
    }

    /// The default hint must not launch anything through a shell. Hint text
    /// comes from terminal output, so it is attacker-controlled, and a
    /// `cmd /c start` default made `&` in a URL a command separator.
    #[test]
    fn test_default_hint_does_not_go_through_a_shell() {
        let hints = Hints::default();
        assert_eq!(
            hints.rules[0].action,
            HintAction::Action {
                action: HintInternalAction::Open
            },
        );

        let serialized = toml::to_string(&hints).unwrap();
        assert!(
            !serialized.contains("program") && !serialized.contains("cmd"),
            "defaults must name no launcher program: {serialized}"
        );
    }

    /// `Open` has to survive a config write/read cycle, so that writing the
    /// default config back out cannot produce something unparseable.
    #[test]
    fn test_open_action_roundtrips_through_toml() {
        let hint = Hint {
            regex: None,
            hyperlinks: true,
            post_processing: true,
            persist: false,
            action: HintAction::Action {
                action: HintInternalAction::Open,
            },
            mouse: HintMouse::default(),
            binding: None,
        };

        let serialized = toml::to_string(&hint).unwrap();
        let deserialized: Hint = toml::from_str(&serialized).unwrap();
        assert_eq!(hint, deserialized);
    }

    #[test]
    fn test_hint_serialization() {
        let hint = Hint {
            regex: Some("test.*pattern".to_string()),
            hyperlinks: false,
            post_processing: true,
            persist: false,
            action: HintAction::Action {
                action: HintInternalAction::Copy,
            },
            mouse: HintMouse::default(),
            binding: None,
        };

        let serialized = toml::to_string(&hint).unwrap();
        let deserialized: Hint = toml::from_str(&serialized).unwrap();
        assert_eq!(hint, deserialized);
    }

    #[test]
    fn test_default_regex_compiles() {
        onig::Regex::new(DEFAULT_URL_REGEX).expect("default regex must compile");
    }

    /// Given input text, return every leftmost non-overlapping match produced
    /// by `DEFAULT_URL_REGEX`. Used to verify the path branches.
    fn find_all(input: &str) -> Vec<&str> {
        let re = onig::Regex::new(DEFAULT_URL_REGEX).unwrap();
        re.find_iter(input).map(|(s, e)| &input[s..e]).collect()
    }

    #[test]
    fn test_default_regex_matches_schemed_urls() {
        assert_eq!(
            find_all("visit https://rioterm.com here"),
            vec!["https://rioterm.com"]
        );
        assert_eq!(find_all("file://foo"), vec!["file://foo"]);
    }

    #[test]
    fn test_default_regex_matches_rooted_paths() {
        // Dotted paths (file-like): match stops at the next non-dotted token.
        assert_eq!(find_all("open ~/notes.md please"), vec!["~/notes.md"],);
        assert_eq!(find_all("see ./script.sh"), vec!["./script.sh"]);
        assert_eq!(
            find_all("check ../parent/file.txt"),
            vec!["../parent/file.txt"],
        );

        // Non-dotted (directory-like): absorbs trailing spaces+words because
        // the path could be a directory whose name contains spaces (e.g.
        // `~/Desktop please/...`). This matches ghostty's behavior.
        assert_eq!(find_all("open ~/Desktop please"), vec!["~/Desktop please"]);
        assert_eq!(find_all("cd /tmp/foo"), vec!["/tmp/foo"]);
        assert_eq!(find_all("logs at $HOME/logs"), vec!["$HOME/logs"]);
    }

    #[test]
    fn test_default_regex_matches_bare_relative_paths_with_extension() {
        assert_eq!(find_all("edit src/main.rs now"), vec!["src/main.rs"]);
        assert_eq!(
            find_all("see apps/automexia-terminal/src/hints.rs"),
            vec!["apps/automexia-terminal/src/hints.rs"]
        );
    }

    #[test]
    fn test_default_regex_rejects_midword_slash() {
        // Lookbehind `(?<![\w~/])/` keeps the `/` inside `foo/bar` from
        // anchoring the rooted-path branch. Branch 3 also fails (no dot).
        assert!(find_all("foo/bar").is_empty());
    }

    #[test]
    fn test_default_regex_rejects_midword_tilde() {
        // Lookbehind `(?<!\w)~/` rejects the `~/bar` inside `foo~/bar`.
        assert!(find_all("foo~/bar").is_empty());
    }

    #[test]
    fn test_default_regex_strips_trailing_punctuation_on_urls() {
        // `(?<![,.])` excludes the trailing period.
        assert_eq!(
            find_all("see https://example.com."),
            vec!["https://example.com"],
        );
    }

    #[test]
    fn test_default_regex_matches_dot_prefixed_paths() {
        // `.config/foo.txt` matches the `.word/` branch (hidden dirs).
        assert_eq!(
            find_all(".config/rio/config.toml"),
            vec![".config/rio/config.toml"]
        );
    }

    #[test]
    fn test_default_regex_prefers_bare_relative_over_embedded_slash() {
        // `Compiling src/config/url.zig` — the bare-relative branch anchors
        // at `src/...` and wins over the rooted `/config/url.zig` because
        // it starts earlier in the text.
        assert_eq!(
            find_all("Compiling src/config/url.zig"),
            vec!["src/config/url.zig"],
        );
    }

    /// First match of `DEFAULT_URL_REGEX` in `input`.
    fn first_match(input: &str) -> Option<&str> {
        let re = onig::Regex::new(DEFAULT_URL_REGEX).unwrap();
        re.find(input).map(|(s, e)| &input[s..e])
    }

    /// Upstream's own case table for `src/config/url.zig` (MIT, Copyright (c)
    /// 2024 Mitchell Hashimoto, Ghostty contributors), as of Ghostty
    /// `2f1c682`. Each pair is the input and the text of its first match.
    /// Keeping the table identical makes the next synchronisation a diff; the
    /// one deliberate difference is a placeholder home directory name.
    #[test]
    fn test_default_regex_matches_ghostty_cases() {
        let cases: &[(&str, &str)] = &[
        ("hello https://example.com world", "https://example.com"),
        ("https://example.com/foo(bar) more", "https://example.com/foo(bar)"),
        ("https://example.com/foo(bar)baz more", "https://example.com/foo(bar)baz"),
        ("Link inside (https://example.com) parens", "https://example.com"),
        ("Link period https://example.com. More text.", "https://example.com"),
        ("Link trailing comma https://example.com, more text.", "https://example.com"),
        ("Link in double quotes \"https://example.com\" and more", "https://example.com"),
        ("Link in single quotes 'https://example.com' and more", "https://example.com"),
        ("some file with https://google.com https://duckduckgo.com links.", "https://google.com"),
        ("and links in it. links https://yahoo.com mailto:test@example.com ssh://1.2.3.4", "https://yahoo.com"),
        ("also match http://example.com non-secure links", "http://example.com"),
        ("match tel://+12123456789 phone numbers", "tel://+12123456789"),
        ("match with query url https://example.com?query=1&other=2 and more text.", "https://example.com?query=1&other=2"),
        ("url with dashes [mode 2027](https://github.com/contour-terminal/terminal-unicode-core) for better unicode support", "https://github.com/contour-terminal/terminal-unicode-core"),
        ("dot.http://example.com", "http://example.com"),
        // weird characters in URL
        ("weird characters https://example.com/~user/?query=1&other=2#hash and more", "https://example.com/~user/?query=1&other=2#hash"),
        // square brackets in URL
        ("square brackets https://example.com/[foo] and more", "https://example.com/[foo]"),
        // square bracket following url
        ("[13]:TooManyStatements: TempFile#assign_temp_file_to_entity has approx 7 statements [https://example.com/docs/Too-Many-Statements.md]", "https://example.com/docs/Too-Many-Statements.md"),
        // remaining URL schemes tests
        ("match ftp://example.com ftp links", "ftp://example.com"),
        ("match file://example.com file links", "file://example.com"),
        ("match ssh://example.com ssh links", "ssh://example.com"),
        ("match git://example.com git links", "git://example.com"),
        ("/tmp/test.txt http://www.google.com", "/tmp/test.txt"),
        ("match tel:+18005551234 tel links", "tel:+18005551234"),
        ("match magnet:?xt=urn:btih:1234567890 magnet links", "magnet:?xt=urn:btih:1234567890"),
        ("match ipfs://QmSomeHashValue ipfs links", "ipfs://QmSomeHashValue"),
        ("match ipns://QmSomeHashValue ipns links", "ipns://QmSomeHashValue"),
        ("match gemini://example.com gemini links", "gemini://example.com"),
        ("match gopher://example.com gopher links", "gopher://example.com"),
        ("match news:comp.infosystems.www.servers.unix news links", "news:comp.infosystems.www.servers.unix"),
        ("/Users/ghostty.user/code/example.py", "/Users/ghostty.user/code/example.py"),
        ("/Users/ghostty.user/code/../example.py", "/Users/ghostty.user/code/../example.py"),
        ("/Users/ghostty.user/code/../example.py hello world", "/Users/ghostty.user/code/../example.py"),
        ("../example.py", "../example.py"),
        ("../example.py ", "../example.py"),
        ("first time ../example.py contributor ", "../example.py"),
        ("[link](/home/someone/ghostty.user/example)", "/home/someone/ghostty.user/example"),
        // IPv6 URL tests - Basic tests
        ("Serving HTTP on :: port 8000 (http://[::]:8000/)", "http://[::]:8000/"),
        ("IPv6 address https://[2001:db8::1]:8080/path", "https://[2001:db8::1]:8080/path"),
        ("IPv6 localhost http://[::1]:3000", "http://[::1]:3000"),
        ("Complex IPv6 https://[2001:db8:85a3:8d3:1319:8a2e:370:7348]:443/", "https://[2001:db8:85a3:8d3:1319:8a2e:370:7348]:443/"),
        // IPv6 URL tests - URLs with paths and query parameters
        ("IPv6 with path https://[2001:db8::1]/path/to/resource", "https://[2001:db8::1]/path/to/resource"),
        ("IPv6 with query https://[2001:db8::1]:8080/api?param=value&other=123", "https://[2001:db8::1]:8080/api?param=value&other=123"),
        // IPv6 URL tests - Compressed forms
        ("IPv6 compressed http://[2001:db8::]:80/", "http://[2001:db8::]:80/"),
        ("IPv6 multiple zeros http://[2001:0:0:0:0:0:0:1]", "http://[2001:0:0:0:0:0:0:1]"),
        // IPv6 URL tests - Special cases
        ("IPv6 link-local https://[fe80::1234:5678:9abc]", "https://[fe80::1234:5678:9abc]"),
        ("IPv6 multicast http://[ff02::1]/stream", "http://[ff02::1]/stream"),
        // IPv6 URL tests - Mixed scenarios
        ("IPv6 in markdown [link](http://[2001:db8::1]/docs)", "http://[2001:db8::1]/docs"),
        // Trailing whitespace isn't part of a detected file path.
        ("./spaces-end.   ", "./spaces-end"),
        // File paths with internal spaces
        ("./space middle", "./space middle"),
        ("../test folder/file.txt", "../test folder/file.txt"),
        ("/tmp/test folder/file.txt", "/tmp/test folder/file.txt"),
        ("/tmp/test  folder/file.txt", "/tmp/test"),
        // unified diff lines
        ("diff --git a/src/font/shaper/harfbuzz.zig b/src/font/shaper/harfbuzz.zig", "a/src/font/shaper/harfbuzz.zig"),
        // Two space-separated absolute paths should match only the first
        ("/tmp/foo /tmp/bar", "/tmp/foo"),
        ("/tmp/foo.txt /tmp/bar.txt", "/tmp/foo.txt"),
        // Bare relative file paths (no ./ or ../ prefix)
        ("src/config/url.zig", "src/config/url.zig"),
        ("app/folder/file.rb:1", "app/folder/file.rb:1"),
        ("modified:   src/config/url.zig", "src/config/url.zig"),
        ("lib/ghostty/terminal.zig:42:10", "lib/ghostty/terminal.zig:42:10"),
        ("some-pkg/src/file.txt more text", "some-pkg/src/file.txt"),
        // comma should match substrings
        ("src/foo.c,baz.txt", "src/foo.c"),
        ("~/foo/bar.txt", "~/foo/bar.txt"),
        ("open ~/Documents/notes.md please", "~/Documents/notes.md"),
        ("~/.config/ghostty/config", "~/.config/ghostty/config"),
        ("directory: ~/src/ghostty-org/ghostty", "~/src/ghostty-org/ghostty"),
        ("$HOME/src/config/url.zig", "$HOME/src/config/url.zig"),
        ("project dir: $PWD/src/ghostty/main.zig", "$PWD/src/ghostty/main.zig"),
        // $VAR mid-path should match fully, not partially from the $
        ("foo/$BAR/baz", "foo/$BAR/baz"),
        (".foo/bar/$VAR", ".foo/bar/$VAR"),
        (".config/ghostty/config", ".config/ghostty/config"),
        ("loaded from .local/share/ghostty/state.db now", ".local/share/ghostty/state.db"),
        ("../some/where", "../some/where"),
        // comma-separated file paths
        ("  - shared/src/foo/SomeItem.m:12, shared/src/", "shared/src/foo/SomeItem.m:12"),
        // mid-string dot should not partially match but fully
        ("foo.local/share", "foo.local/share"),
        // numeric directory should match fully
        ("2024/report.txt", "2024/report.txt"),
        // comma should stop matching in spaced path segments
        ("./foo bar,baz", "./foo bar"),
        ("/tmp/foo bar,baz", "/tmp/foo bar"),
        // trailing colon should not be part of the path
        ("./.config/ghostty: Needs upstream (main)", "./.config/ghostty"),
        ("./Downloads: Operation not permitted", "./Downloads"),
        // trailing period should not be part of the path
        ("See /etc/hosts.", "/etc/hosts"),
        ("Wrote ./out/report.pdf.", "./out/report.pdf"),
        ("Edit src/config/url.zig.", "src/config/url.zig"),
        ("Loading /usr/share/foo...", "/usr/share/foo"),
        ("Shift+Cmd+click ~/.config/ghostty/config again.", "~/.config/ghostty/config"),
        // other trailing sentence punctuation should not be part of the path
        ("Is it in /etc/hosts?", "/etc/hosts"),
        ("Did you edit src/main.zig?", "src/main.zig"),
        ("Edit ./config.toml!", "./config.toml"),
        ("see /etc/hosts; then reload", "/etc/hosts"),
        ("./foo bar! wow", "./foo bar"),
        // . and .. segments keep their dots
        ("cd ../..", "../.."),
        ("cd ../../..", "../../.."),
        ("ls /tmp/..", "/tmp/.."),
        ("ls ~/.", "~/."),
        ];
        for (input, expect) in cases {
            assert_eq!(first_match(input), Some(*expect), "input: {input:?}");
        }
    }

    #[test]
    fn test_default_regex_rejects_ghostty_non_matches() {
        let inputs: &[&str] = &[
            // bare relative paths without any dot should not match as file paths
            "input/output",
            "foo/bar",
            // $-numeric character should not match
            "$10/bar",
            "$10/$20",
            "$10/bar.txt",
            // comma should not let dot detection look past it
            "foo/bar,baz.txt",
            // $VAR should not match mid-word
            "foo$BAR/baz.txt",
            // ~ should not match mid-word
            "foo~/bar.txt",
            // double-slash comments are not paths
            "// foo bar",
            "//foo",
            // a trailing period does not make a bare path dotted
            "see foo/bar.",
            // unclosed IPv6 bracket is not a URL
            "http://[aaaaaaaaaaaaaaaaaaaaaaaaaaaa",
        ];
        for input in inputs {
            assert_eq!(first_match(input), None, "input: {input:?}");
        }
    }

    #[test]
    fn test_default_regex_excludes_trailing_sentence_punctuation_from_paths() {
        // Every sentence punctuation mark is dropped from the end of a path,
        // for rooted, dot-relative and bare relative paths alike.
        for (input, expect) in [
            ("See /etc/hosts.", "/etc/hosts"),
            ("Is it in /etc/hosts?", "/etc/hosts"),
            ("Edit ./config.toml!", "./config.toml"),
            ("see /etc/hosts; then reload", "/etc/hosts"),
            ("Did you edit src/main.rs?", "src/main.rs"),
            ("Wrote ./out/report.pdf.", "./out/report.pdf"),
            ("Loading /usr/share/foo...", "/usr/share/foo"),
            ("./Downloads: Operation not permitted", "./Downloads"),
        ] {
            assert_eq!(first_match(input), Some(expect), "input: {input:?}");
        }
    }

    #[test]
    fn test_default_regex_keeps_dot_segments_at_path_end() {
        // The dots of a final `.` or `..` segment are part of the path.
        for (input, expect) in [
            ("cd ../..", "../.."),
            ("cd ../../..", "../../.."),
            ("ls /tmp/..", "/tmp/.."),
            ("ls ~/.", "~/."),
        ] {
            assert_eq!(first_match(input), Some(expect), "input: {input:?}");
        }
    }

    #[test]
    fn test_default_regex_does_not_continue_a_path_across_a_space_after_punctuation() {
        // `foo bar` is one spaced path; `:` `;` `!` `?` before a space end it.
        assert_eq!(first_match("./foo bar! wow"), Some("./foo bar"));
        assert_eq!(first_match("./foo; bar"), Some("./foo"));
        assert_eq!(first_match("./foo? bar"), Some("./foo"));
        assert_eq!(first_match("./foo! bar"), Some("./foo"));
        assert_eq!(first_match("./foo: bar"), Some("./foo"));
        // A dot is the exception: a dotted segment may continue after `. `.
        assert_eq!(first_match("./a. b/"), Some("./a. b/"));
    }

    #[test]
    fn test_default_regex_excludes_trailing_spaces_from_paths() {
        // Programs that redraw a line leave blank cells after the path. They
        // must not become part of the path that gets opened.
        for (input, expect) in [
            ("./spaces-end.   ", "./spaces-end"),
            ("../example.py ", "../example.py"),
            ("/tmp/some dir/file.txt   ", "/tmp/some dir/file.txt"),
            ("src/lib.rs      ", "src/lib.rs"),
            ("/var/log      ", "/var/log"),
        ] {
            assert_eq!(first_match(input), Some(expect), "input: {input:?}");
        }
    }

    #[test]
    fn test_default_regex_ipv6_branch_has_no_nested_quantifier() {
        // `[:0-9a-fA-F]+` followed by `(?:[:0-9a-fA-F]*)+` matches nothing the
        // single `+` does not, but backtracks quadratically on an unclosed
        // `[` followed by a long hexadecimal run. Pin the linear form.
        assert!(!DEFAULT_URL_REGEX.contains("(?:[:0-9a-fA-F]*)+"));
        let long_hex = format!("http://[{}", "a".repeat(4096));
        assert_eq!(first_match(&long_hex), None);
        assert_eq!(
            first_match("see https://[2001:db8::1]:8080/path ok"),
            Some("https://[2001:db8::1]:8080/path")
        );
    }

    #[test]
    fn test_open_file_editor_is_optional_and_keeps_the_default_rule() {
        assert_eq!(Hints::default().open_file, None);
        let config: crate::config::Config = toml::from_str(
            "[hints]\nopen-file = { program = \"zed\", args = [\"{file}:{line}\"] }\n",
        )
        .unwrap();
        assert_eq!(config.hints.rules, Hints::default().rules);
        assert_eq!(
            config.hints.open_file,
            Some(FileEditor {
                program: "zed".into(),
                args: vec!["{file}:{line}".into()],
                terminal: false,
            })
        );
        assert!(toml::from_str::<crate::config::Config>(
            "[hints]\nopen-file = { program = \"vim\", shell = true }\n",
        )
        .is_err());
    }

    #[test]
    fn test_default_regex_matches_file_positions() {
        for (input, expect) in [
            ("main.c:12:5: error: expected", "main.c:12:5"),
            ("    main_test.go:12: got 1", "main_test.go:12"),
            ("src/app.ts(3,9): error TS2304", "src/app.ts(3,9)"),
            ("Program.cs(14): warning", "Program.cs(14)"),
            ("Makefile:3: *** missing separator.", "Makefile:3"),
            ("Dockerfile:12", "Dockerfile:12"),
        ] {
            assert_eq!(first_match(input), Some(expect), "input: {input:?}");
        }
        for input in [
            "connect to example.com:443",
            "listening on localhost:8080",
            "see printf(3)",
        ] {
            assert_eq!(first_match(input), None, "input: {input:?}");
        }
    }

    #[test]
    fn test_config_with_hints() {
        use crate::config::Config;

        let config_toml = r#"
[hints]
alphabet = "abcdef"

[[hints.rules]]
regex = "test.*pattern"
hyperlinks = false
post-processing = true
persist = false

[hints.rules.action]
action = "Copy"

[hints.rules.binding]
key = "T"
mods = ["Control"]
"#;

        let config: Config = toml::from_str(config_toml).unwrap();
        assert_eq!(config.hints.alphabet, "abcdef");
        assert_eq!(config.hints.rules.len(), 1);

        let hint = &config.hints.rules[0];
        assert_eq!(hint.regex, Some("test.*pattern".to_string()));
        assert!(!hint.hyperlinks);
        assert!(hint.post_processing);
        assert!(!hint.persist);
    }

    #[test]
    fn default_hint_binding_does_not_collide_with_ghostty_split_right() {
        let hints = default_hints_enabled();
        let binding = hints[0]
            .binding
            .as_ref()
            .expect("default URL hint must remain keyboard-accessible");
        assert_eq!(binding.key, "O");
        assert_eq!(binding.mods, ["Control", "Alt"]);
    }

    fn parse_rule(rule_body: &str) -> Result<crate::config::Config, toml::de::Error> {
        toml::from_str(&format!("[[hints.rules]]\nregex = \"x\"\n{rule_body}"))
    }

    #[test]
    fn test_hint_action_inline_action() {
        let config = parse_rule("action = \"Copy\"").unwrap();
        assert_eq!(
            config.hints.rules[0].action,
            HintAction::Action {
                action: HintInternalAction::Copy
            }
        );
    }

    #[test]
    fn test_hint_action_inline_command() {
        let config = parse_rule("command = \"open\"").unwrap();
        assert_eq!(
            config.hints.rules[0].action,
            HintAction::Command {
                command: HintCommand::Simple("open".to_string())
            }
        );
    }

    #[test]
    fn test_hint_action_inline_command_with_args() {
        let config =
            parse_rule("command = { program = \"open\", args = [\"-R\"] }").unwrap();
        assert_eq!(
            config.hints.rules[0].action,
            HintAction::Command {
                command: HintCommand::WithArgs {
                    program: "open".to_string(),
                    args: vec!["-R".to_string()],
                }
            }
        );
    }

    #[test]
    fn test_hint_action_documented_nested_command() {
        // The shape the docs always showed: a command inside the
        // `action` table. Regression test for #1407.
        let config = parse_rule("[hints.rules.action]\ncommand = \"open\"").unwrap();
        assert_eq!(
            config.hints.rules[0].action,
            HintAction::Command {
                command: HintCommand::Simple("open".to_string())
            }
        );
    }

    #[test]
    fn test_hint_action_legacy_nested_action() {
        let config = parse_rule("[hints.rules.action]\naction = \"Paste\"").unwrap();
        assert_eq!(
            config.hints.rules[0].action,
            HintAction::Action {
                action: HintInternalAction::Paste
            }
        );
    }

    #[test]
    fn test_hint_action_legacy_nested_command() {
        let config = parse_rule("[hints.rules.command]\ncommand = \"open\"").unwrap();
        assert_eq!(
            config.hints.rules[0].action,
            HintAction::Command {
                command: HintCommand::Simple("open".to_string())
            }
        );
    }

    #[test]
    fn test_hint_action_missing_errors() {
        let err = parse_rule("").unwrap_err().to_string();
        assert!(err.contains("action"), "unhelpful error: {err}");
    }

    #[test]
    fn test_hint_action_both_keys_error() {
        let err = parse_rule("action = \"Copy\"\ncommand = \"open\"")
            .unwrap_err()
            .to_string();
        assert!(err.contains("both"), "unhelpful error: {err}");
    }

    #[test]
    fn test_hint_action_serialize_roundtrip() {
        let action = HintAction::Command {
            command: HintCommand::Simple("open".to_string()),
        };
        let hint = Hint {
            regex: Some("x".to_string()),
            hyperlinks: false,
            post_processing: true,
            persist: false,
            action,
            mouse: HintMouse {
                enabled: true,
                mods: Vec::new(),
            },
            binding: None,
        };
        let serialized = toml::to_string(&hint).unwrap();
        let parsed: Hint = toml::from_str(&serialized).unwrap();
        assert_eq!(parsed.action, hint.action);
    }
}
