//! Automexia's general output structure engine.
//!
//! Ordinary command output is plain text with no markup, yet nearly every tool
//! organises it the same few ways: headings, `Label: value` facts, indented
//! item lists, action lines (`Compiling serde v1.0`), log lines, diagnostics,
//! prompts, diffs and rules, with values of a small set of shapes (sizes,
//! durations, versions, paths, URLs, addresses, identifiers, counters).
//!
//! This module recognises those *shapes*, never a command: nothing here knows
//! `apt`, `git`, `docker`, `cargo`, `npm` or `kubectl`. It reads one logical
//! row at a time (plus indentation context across rows) and returns byte
//! ranges tagged with a [`FieldRole`]. A renderer maps roles to theme colors
//! and weights. The terminal text is never rewritten, so copy, search,
//! scrollback and piped data always see the original bytes.
//!
//! # Rule layers
//!
//! 1. **Eligibility** – a row over [`MAX_ROW_BYTES`] or containing a control
//!    character is left alone ([`LineKind::Opaque`]).
//! 2. **Lexing** – whitespace-separated words, quoted spans kept whole,
//!    wrapping punctuation trimmed ([`lexer`]).
//! 3. **Token shapes** – URL, path (`path:line:col`), flag, timestamp,
//!    duration, size, percent, counter, address, identifier, number, version,
//!    quoted text, platform name ([`shapes`]). Ordered; the first match wins.
//! 4. **Adjacency** – a word beside a version is the *subject*
//!    (`tar (1.35)`, `serde v1.0`, `lodash@4.17`); `key=value` yields a label.
//! 5. **Line shapes** – rule, diff, prompt, diagnostic gutter/caret,
//!    list marker, heading marker, `Label: value` facts (also comma lists),
//!    leading status verb, log level ([`lines`]).
//! 6. **Block context** – a trailing-colon line followed by deeper
//!    indentation is a heading and its plain tokens are items; a run of three
//!    or more rows with one shape shares a leading action word.
//!
//! Credential prompts (`[sudo] password for alice:`, `Enter passphrase for
//! key '…':`, `Verification code:`) are recognised from the *prompt label the
//! program printed*, in [`credentials`]. The engine never styles, stores or
//! reports anything that follows the label, because that is where a user's
//! answer appears whenever a program echoes it.
//!
//! Every layer is bounded (bytes, words, fields, rows) and allocation-free
//! once the [`Analyzer`] scratch buffers have grown.

mod credentials;
mod data;
mod diagnostics;
mod lexer;
mod lines;
mod listings;
mod network;
mod pipes;
mod plans;
mod progress;
mod prompts;
mod results;
mod shapes;
mod tables;
mod traces;
mod vcs;

use lexer::Word;

/// Shared row byte ceiling, equal to the semantic classifier's.
pub const MAX_ROW_BYTES: usize = 32 * 1024;
pub const MAX_WORDS_PER_ROW: usize = 192;
pub const MAX_FIELDS_PER_ROW: usize = 64;
pub const MAX_ROWS: usize = 1024;

/// What a span *is*. Roles are semantic; a renderer chooses colors and weights.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum FieldRole {
    /// Section title (`Summary:`, `==> Installing`, `# Notes`).
    Heading,
    /// Key of a `Label: value` fact or `key=value` pair.
    Label,
    /// Entry of a list under a heading.
    Item,
    /// Bullet, arrow, step marker or other glue between fields.
    Marker,
    /// Leading verb or status label of an action line (`Compiling`, `Get:1`).
    Phase,
    /// The thing acted on, found beside a version.
    Subject,
    Version,
    /// Detail text the legacy package recognizer reports.
    Detail,
    Counter,
    Number,
    /// A zero count, shown quietly.
    Zero,
    Size,
    Duration,
    Percent,
    Timestamp,
    Path,
    Url,
    Network,
    Identifier,
    Quoted,
    Flag,
    /// The `[Y/n]` choice group of a confirmation prompt.
    Prompt,
    Success,
    Warning,
    Error,
    Info,
    Debug,
    Added,
    Removed,
    Hunk,
    /// Secondary text: architecture names, separators, gutters, `...`.
    Muted,
    /// The secret a prompt asks for (`password`, `passphrase`, `PIN`, a
    /// verification code).
    Credential,
    /// The account a prompt asks for (`username`, `login`).
    Identity,
}

/// How the renderer groups roles behind the user's switches.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RoleGroup {
    /// Headings, labels, items, markers, action verbs, subjects, prompts.
    Structure,
    /// Numbers, sizes, durations, versions, paths, URLs, addresses, ids.
    Value,
    /// Level words and glyphs: error, warning, success, info, debug.
    Status,
    /// Added, removed and hunk lines of a unified diff.
    Diff,
}

impl FieldRole {
    pub const ALL: [FieldRole; 33] = [
        Self::Heading,
        Self::Label,
        Self::Item,
        Self::Marker,
        Self::Phase,
        Self::Subject,
        Self::Version,
        Self::Detail,
        Self::Counter,
        Self::Number,
        Self::Zero,
        Self::Size,
        Self::Duration,
        Self::Percent,
        Self::Timestamp,
        Self::Path,
        Self::Url,
        Self::Network,
        Self::Identifier,
        Self::Quoted,
        Self::Flag,
        Self::Prompt,
        Self::Success,
        Self::Warning,
        Self::Error,
        Self::Info,
        Self::Debug,
        Self::Added,
        Self::Removed,
        Self::Hunk,
        Self::Muted,
        Self::Credential,
        Self::Identity,
    ];

    /// Stable lowercase id used by documentation and fixtures.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Heading => "heading",
            Self::Label => "label",
            Self::Item => "item",
            Self::Marker => "marker",
            Self::Phase => "phase",
            Self::Subject => "subject",
            Self::Version => "version",
            Self::Detail => "detail",
            Self::Counter => "counter",
            Self::Number => "number",
            Self::Zero => "zero",
            Self::Size => "size",
            Self::Duration => "duration",
            Self::Percent => "percent",
            Self::Timestamp => "timestamp",
            Self::Path => "path",
            Self::Url => "url",
            Self::Network => "network",
            Self::Identifier => "identifier",
            Self::Quoted => "quoted",
            Self::Flag => "flag",
            Self::Prompt => "prompt",
            Self::Success => "success",
            Self::Warning => "warning",
            Self::Error => "error",
            Self::Info => "info",
            Self::Debug => "debug",
            Self::Added => "added",
            Self::Removed => "removed",
            Self::Hunk => "hunk",
            Self::Muted => "muted",
            Self::Credential => "credential",
            Self::Identity => "identity",
        }
    }

    pub const fn group(self) -> RoleGroup {
        match self {
            Self::Heading
            | Self::Label
            | Self::Item
            | Self::Marker
            | Self::Phase
            | Self::Subject
            | Self::Detail
            | Self::Prompt
            | Self::Muted
            | Self::Credential
            | Self::Identity => RoleGroup::Structure,
            Self::Version
            | Self::Counter
            | Self::Number
            | Self::Zero
            | Self::Size
            | Self::Duration
            | Self::Percent
            | Self::Timestamp
            | Self::Path
            | Self::Url
            | Self::Network
            | Self::Identifier
            | Self::Quoted
            | Self::Flag => RoleGroup::Value,
            Self::Success | Self::Warning | Self::Error | Self::Info | Self::Debug => {
                RoleGroup::Status
            }
            Self::Added | Self::Removed | Self::Hunk => RoleGroup::Diff,
        }
    }

    /// Roles that read better heavier. A renderer may ignore this.
    pub const fn emphasized(self) -> bool {
        matches!(
            self,
            Self::Heading
                | Self::Phase
                | Self::Prompt
                | Self::Credential
                | Self::Success
                | Self::Warning
                | Self::Error
        )
    }
}

/// What a credential prompt asks the user to type.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CredentialKind {
    /// A password, passphrase, PIN or token.
    Secret,
    /// A one-time, verification or multi-factor code.
    Code,
    /// A username or login name.
    Identity,
}

/// A recognised credential prompt. It carries no text, only what the prompt
/// is and whether a renderer should mark it with an icon.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CredentialPrompt {
    pub kind: CredentialKind,
    /// `true` for a prompt that is waiting for the user's answer or is plainly
    /// worded as a request, so a printed `Password: …` fact never gets an icon.
    pub icon: bool,
}

/// A tagged byte range of one logical row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Field {
    pub start: u32,
    pub end: u32,
    pub role: FieldRole,
}

/// How a whole logical row reads.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LineKind {
    #[default]
    Plain,
    Blank,
    /// Over budget or containing control characters; never styled.
    Opaque,
    Heading,
    /// `Label: value` facts, comma lists of them, or `key=value` pairs.
    KeyValue,
    /// Bullet or numbered entry.
    ListItem,
    /// Bare tokens listed under a heading.
    Items,
    /// An action line: leading verb plus its subject and values.
    Action,
    /// Leading timestamp and a level word.
    Log,
    Prompt,
    /// A prompt for a secret, a code or an account name. Only its label is
    /// ever styled.
    Credential,
    /// Diagnostic locator, gutter or caret line.
    Diagnostic,
    Diff,
    /// A line of `-`, `=`, `_`, `*`, `~` or box-drawing characters.
    Rule,
}

const FLAG_HEADING_CANDIDATE: u16 = 1;
const FLAG_ITEM_CANDIDATE: u16 = 2;
const FLAG_RULE_UNDERLINE: u16 = 4;
/// The row starts with a highlighted-entry marker; its alt fields are the menu
/// styling, used when neighbouring options confirm it.
const FLAG_MENU_SELECTED: u16 = 8;
/// The marker is also used for quoting (`>`), so it needs two options.
const FLAG_MENU_STRICT: u16 = 16;
/// The row could be the column titles of a table; `Row::cells` holds their
/// heading fields.
const FLAG_TABLE_HEADER: u16 = 32;
/// The row has two or more cells; `Row::cells` holds the state-word fields.
const FLAG_TABLE_DATA: u16 = 64;
/// The row is the dashed underline of column titles.
const FLAG_TABLE_RULE: u16 = 128;
/// The row has one or more separators (`|`); `Row::pipe_data` and
/// `Row::pipe_head` hold its cell fields.
const FLAG_PIPE_ROW: u16 = 256;
/// The row is a border made of dashes and junctions (`----+----`); its
/// `Row::pipe_data` field is the quiet border.
const FLAG_PIPE_RULE: u16 = 512;
/// The row could be the titles of a table whose columns line up by their ends
/// (`df`); `Row::cells` holds their heading fields.
const FLAG_DENSE_HEADER: u16 = 2048;
/// The row lines up under such titles; `Row::cells` holds what it adds (state
/// words, a usage percentage by its severity).
const FLAG_DENSE_DATA: u16 = 4096;
/// The row is a row of `tree` output; `Row::depth` is its connector's column and
/// `Row::pipe_head` holds the name's directory styling, used when the next row
/// is deeper.
const FLAG_TREE_ROW: u16 = 8192;
/// The row is a `key | value` row of expanded output; `Row::pipe_head` holds
/// the key and the separator.
const FLAG_PIPE_KEY: u16 = 1024;
/// Longest row that still reads as one option of a menu.
const MAX_OPTION_BYTES: u32 = 48;

#[derive(Clone, Copy, Debug)]
struct Row {
    kind: LineKind,
    indent: u16,
    flags: u16,
    base: (u32, u32),
    alt: (u32, u32),
    use_alt: bool,
    /// Byte range of a leading plain word that a repeated shape may promote.
    first_word: Option<(u32, u32)>,
    signature: u32,
    /// Trimmed text range of the row (first word start to last word end).
    text: (u32, u32),
    /// Number of rule characters when the row is a rule line.
    rule_len: u16,
    credential: Option<CredentialPrompt>,
    /// Character columns where a cell starts, for rows that look like table
    /// rows (see `tables`).
    cols: u128,
    /// Header cells or state words of a table row, in the alt pool.
    cells: (u32, u32),
    /// Separators in the row (see `pipes`).
    seps: u8,
    /// Character column of the connector of a tree row (see `listings`).
    depth: u8,
    /// Quiet separators and empty values of a table row, or the quiet border,
    /// in the alt pool.
    pipe_data: (u32, u32),
    /// Headings and quiet separators of a table row, or the key of an expanded
    /// record, in the alt pool.
    pipe_head: (u32, u32),
}

impl Row {
    fn blank(kind: LineKind) -> Self {
        Self {
            kind,
            indent: 0,
            flags: 0,
            base: (0, 0),
            alt: (0, 0),
            use_alt: false,
            first_word: None,
            signature: 0,
            text: (0, 0),
            rule_len: 0,
            credential: None,
            cols: 0,
            cells: (0, 0),
            seps: 0,
            depth: 0,
            pipe_data: (0, 0),
            pipe_head: (0, 0),
        }
    }
}

/// Reusable analysis state. Push every logical row of a screen in order, call
/// [`Analyzer::finish`], then read [`Analyzer::fields`].
#[derive(Default)]
pub struct Analyzer {
    rows: Vec<Row>,
    base: Vec<Field>,
    alt: Vec<Field>,
    words: Vec<Word>,
    toks: Vec<lines::Tok>,
    diff_active: bool,
    diag: Option<FieldRole>,
    /// The previous row began or continued a diagnostic gutter.
    gutter: bool,
    /// Where the rows being read sit in an infrastructure plan.
    plan: plans::Plan,
    /// The previous row was a border or a row of a table drawn with separators.
    pipe_table: bool,
    /// The previous row opened or continued a record of expanded output.
    record: bool,
    /// The titles that the rows being read may line up under by their ends.
    dense: Option<tables::Dense>,
    /// The previous row was a row of `tree` output, or one word that may be its
    /// root.
    tree: bool,
    scratch: Vec<Field>,
}

impl Analyzer {
    pub fn new() -> Self {
        Self::default()
    }

    /// Forget all rows but keep the allocations.
    pub fn clear(&mut self) {
        self.rows.clear();
        self.base.clear();
        self.alt.clear();
        self.diff_active = false;
        self.diag = None;
        self.gutter = false;
        self.plan = plans::Plan::None;
        self.pipe_table = false;
        self.record = false;
        self.dense = None;
        self.tree = false;
    }

    /// Reset cross-row state (a prompt or other hard boundary) without
    /// forgetting rows already pushed.
    pub fn boundary(&mut self) {
        self.diff_active = false;
        self.diag = None;
        self.gutter = false;
        self.plan = plans::Plan::None;
        self.pipe_table = false;
        self.record = false;
        self.dense = None;
        self.tree = false;
    }

    pub fn len(&self) -> usize {
        self.rows.len()
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// Analyze one logical row and return its index. Rows beyond
    /// [`MAX_ROWS`] are recorded as opaque so indices stay aligned.
    pub fn push_row(&mut self, text: &str) -> usize {
        let index = self.rows.len();
        if index >= MAX_ROWS {
            self.rows.push(Row::blank(LineKind::Opaque));
            return index;
        }
        let row = lines::analyze_row(self, text);
        self.rows.push(row);
        index
    }

    /// Record a row that another recognizer owns, or whose text is incomplete.
    /// It is never styled, but a table continues across it (see
    /// [`LineKind::Opaque`]); a blank row ends one.
    pub fn push_skipped(&mut self) -> usize {
        let index = self.rows.len();
        self.rows.push(Row::blank(LineKind::Opaque));
        index
    }

    /// Resolve block context: headings, item lists and repeated action lines.
    pub fn finish(&mut self) {
        self.promote_tables();
        self.promote_pipes();
        self.promote_dense_tables();
        self.promote_trees();
        self.promote_menus();
        self.promote_setext_headings();
        self.promote_indented_headings();
        self.promote_repeated_actions();
    }

    pub fn kind(&self, row: usize) -> LineKind {
        self.rows.get(row).map_or(LineKind::Opaque, |row| row.kind)
    }

    /// The credential prompt a row is, if it is one.
    pub fn credential(&self, row: usize) -> Option<CredentialPrompt> {
        self.rows.get(row).and_then(|row| row.credential)
    }

    /// Fields of a row, sorted by start and never overlapping.
    pub fn fields(&self, row: usize) -> &[Field] {
        let Some(row) = self.rows.get(row) else {
            return &[];
        };
        let (pool, (start, end)) = if row.use_alt {
            (&self.alt, row.alt)
        } else {
            (&self.base, row.base)
        };
        pool.get(start as usize..end as usize).unwrap_or(&[])
    }

    fn is_blank(&self, index: usize) -> bool {
        self.rows
            .get(index)
            .is_none_or(|row| matches!(row.kind, LineKind::Blank | LineKind::Opaque))
    }

    fn promote_setext_headings(&mut self) {
        for index in 0..self.rows.len().saturating_sub(1) {
            let next_underlines = self.rows[index + 1].flags & FLAG_RULE_UNDERLINE != 0;
            let rule_len = u32::from(self.rows[index + 1].rule_len);
            let row = self.rows[index];
            let text_len = row.text.1.saturating_sub(row.text.0);
            // An underline roughly as long as its title; a long rule under an
            // unrelated line is a separator, not a heading marker.
            let matches_title = rule_len + 3 >= text_len && rule_len <= text_len * 2 + 3;
            if next_underlines
                && matches_title
                && row.kind == LineKind::Plain
                && !row.use_alt
                && text_len > 0
            {
                let (start, end) = row.text;
                self.set_alt(
                    index,
                    &[Field {
                        start,
                        end,
                        role: FieldRole::Heading,
                    }],
                    LineKind::Heading,
                );
            }
        }
    }

    fn promote_indented_headings(&mut self) {
        let mut index = 0;
        while index < self.rows.len() {
            let row = self.rows[index];
            let candidate = row.flags & FLAG_HEADING_CANDIDATE != 0;
            let followed = self.rows.get(index + 1).is_some_and(|next| {
                !self.is_blank(index + 1) && next.indent > row.indent
            });
            if !(candidate && followed) {
                index += 1;
                continue;
            }
            let (start, end) = row.text;
            self.set_alt(
                index,
                &[Field {
                    start,
                    end,
                    role: FieldRole::Heading,
                }],
                LineKind::Heading,
            );
            // Items: the block of deeper rows directly beneath.
            let mut next = index + 1;
            while next < self.rows.len()
                && !self.is_blank(next)
                && self.rows[next].indent > row.indent
            {
                if self.rows[next].flags & FLAG_ITEM_CANDIDATE != 0 {
                    self.activate_items(next);
                }
                next += 1;
            }
            index = next;
        }
    }

    /// Three or more consecutive rows that share a field shape and start with
    /// an unstyled word share an action verb, whatever the word is.
    fn promote_repeated_actions(&mut self) {
        let mut index = 0;
        while index < self.rows.len() {
            let signature = self.rows[index].signature;
            if signature == 0
                || self.rows[index].first_word.is_none()
                || self.rows[index].use_alt
            {
                index += 1;
                continue;
            }
            let mut end = index + 1;
            while end < self.rows.len()
                && self.rows[end].signature == signature
                && self.rows[end].first_word.is_some()
                && !self.rows[end].use_alt
            {
                end += 1;
            }
            if end - index >= 3 {
                let mut scratch = std::mem::take(&mut self.scratch);
                for row in index..end {
                    let Some((start, word_end)) = self.rows[row].first_word else {
                        continue;
                    };
                    scratch.clear();
                    scratch.push(Field {
                        start,
                        end: word_end,
                        role: FieldRole::Phase,
                    });
                    scratch.extend_from_slice(self.fields(row));
                    self.set_alt(row, &scratch, LineKind::Action);
                }
                self.scratch = scratch;
            }
            index = end;
        }
    }

    /// A row that starts with a highlighted-entry marker is a menu when the
    /// rows beside it are its other options: the same words, one marker wide
    /// further in. A quoted line or a prompt glyph without options stays plain.
    fn promote_menus(&mut self) {
        for index in 0..self.rows.len() {
            let row = self.rows[index];
            if row.flags & FLAG_MENU_SELECTED == 0 || row.use_alt {
                continue;
            }
            let need = if row.flags & FLAG_MENU_STRICT != 0 {
                2
            } else {
                1
            };
            let option = |rows: &[Row], at: usize| {
                rows.get(at).is_some_and(|other| {
                    other.indent == row.indent + 2
                        && matches!(other.kind, LineKind::Plain | LineKind::Items)
                        // An option is a short name, not a wrapped sentence.
                        && other.text.1.saturating_sub(other.text.0) <= MAX_OPTION_BYTES
                })
            };
            let mut above = 0;
            while above < 24 && index > above && option(&self.rows, index - above - 1) {
                above += 1;
            }
            let mut below = 0;
            while below < 24 && option(&self.rows, index + below + 1) {
                below += 1;
            }
            if above + below < need {
                continue;
            }
            self.rows[index].use_alt = true;
            self.rows[index].kind = LineKind::Prompt;
            for other in index - above..=index + below {
                if other != index && self.rows[other].flags & FLAG_ITEM_CANDIDATE != 0 {
                    self.activate_items(other);
                }
            }
        }
    }

    /// A header row of column titles followed by rows whose cells start in at
    /// least two of the same columns is a table: its titles are headings and
    /// its state words take their colors.
    fn promote_tables(&mut self) {
        let mut index = 0;
        while index < self.rows.len() {
            let head = self.rows[index];
            if head.flags & FLAG_TABLE_HEADER == 0 || head.use_alt {
                index += 1;
                continue;
            }
            let mut end = index + 1;
            if self
                .rows
                .get(end)
                .is_some_and(|row| row.flags & FLAG_TABLE_RULE != 0)
            {
                end += 1;
            }
            let first = end;
            // The last row that lines up under the titles. Rows another
            // recognizer owns (`push_skipped`) do not end the table.
            let mut last = first;
            while let Some(row) = self.rows.get(end) {
                if row.kind == LineKind::Opaque {
                    end += 1;
                } else if row.flags & FLAG_TABLE_DATA != 0
                    && !row.use_alt
                    && (row.cols & head.cols).count_ones() >= 2
                {
                    end += 1;
                    last = end;
                } else {
                    break;
                }
            }
            let end = last;
            if end == first {
                index += 1;
                continue;
            }
            let mut scratch = std::mem::take(&mut self.scratch);
            scratch.clear();
            scratch.extend_from_slice(self.cell_fields(index));
            self.set_alt(index, &scratch, head.kind);
            for row in first..end {
                if self.rows[row].cells.0 == self.rows[row].cells.1 {
                    continue;
                }
                scratch.clear();
                merge_fields(self.fields(row), self.cell_fields(row), &mut scratch);
                let kind = self.rows[row].kind;
                self.set_alt(row, &scratch, kind);
            }
            self.scratch = scratch;
            index = end;
        }
    }

    /// Tables drawn with separators (see `pipes`). A header row followed by a
    /// border and by rows with as many separators is a table: its titles are
    /// headings, its separators and borders are quiet. The rows of expanded
    /// output were confirmed by the record line above them.
    fn promote_pipes(&mut self) {
        let count = self.rows.len();
        let is_rule = |rows: &[Row], at: usize| {
            rows.get(at)
                .is_some_and(|row| row.flags & FLAG_PIPE_RULE != 0)
        };
        let is_row = |rows: &[Row], at: usize| {
            rows.get(at)
                .is_some_and(|row| row.flags & FLAG_PIPE_ROW != 0 && !row.use_alt)
        };
        let mut scratch = std::mem::take(&mut self.scratch);
        let mut claimed = 0;
        let mut index = 0;
        while index < count {
            let row = self.rows[index];
            if row.flags & FLAG_PIPE_KEY != 0 && !row.use_alt {
                scratch.clear();
                merge_over(
                    self.fields(index),
                    self.pipe_fields(row.pipe_head),
                    &mut scratch,
                );
                self.set_alt(index, &scratch, row.kind);
            }
            if row.flags & FLAG_PIPE_RULE == 0 || index < claimed {
                index += 1;
                continue;
            }
            // The titles sit above a border (`psql`, Markdown) or between two
            // borders (MySQL, box drawing).
            let (header, mut next) =
                if index > 0 && index > claimed && is_row(&self.rows, index - 1) {
                    (index - 1, index + 1)
                } else if is_row(&self.rows, index + 1) && is_rule(&self.rows, index + 2)
                {
                    (index + 1, index + 3)
                } else {
                    index += 1;
                    continue;
                };
            let seps = self.rows[header].seps;
            let mut end = next;
            let mut data = 0;
            while let Some(row) = self.rows.get(next) {
                if row.kind == LineKind::Opaque {
                    next += 1;
                } else if row.flags & FLAG_PIPE_ROW != 0 && row.seps == seps {
                    data += 1;
                    next += 1;
                    end = next;
                } else if row.flags & FLAG_PIPE_RULE != 0 {
                    // A border between rows continues the table; the last
                    // one closes it.
                    next += 1;
                    if !is_row(&self.rows, next) {
                        end = next;
                        break;
                    }
                } else {
                    break;
                }
            }
            if data == 0 {
                index += 1;
                continue;
            }
            for at in header.min(index)..end {
                let row = self.rows[at];
                if row.use_alt || row.kind == LineKind::Opaque {
                    continue;
                }
                scratch.clear();
                if row.flags & FLAG_PIPE_RULE != 0 {
                    if row.kind != LineKind::Rule {
                        scratch.extend_from_slice(self.pipe_fields(row.pipe_data));
                        self.set_alt(at, &scratch, LineKind::Rule);
                    }
                } else if at == header {
                    scratch.extend_from_slice(self.pipe_fields(row.pipe_head));
                    self.set_alt(at, &scratch, LineKind::Heading);
                } else if row.flags & FLAG_PIPE_ROW != 0 && row.seps == seps {
                    merge_over(
                        self.fields(at),
                        self.pipe_fields(row.pipe_data),
                        &mut scratch,
                    );
                    self.set_alt(at, &scratch, LineKind::Plain);
                }
            }
            claimed = end;
            index = end.max(index + 1);
        }
        self.scratch = scratch;
    }

    /// Titles whose columns line up with the rows below by their ends, as in
    /// `df`: a header followed by at least one row that lines up is a table.
    /// The rows keep their fields; usage percentages and state words are
    /// restyled.
    fn promote_dense_tables(&mut self) {
        let mut scratch = std::mem::take(&mut self.scratch);
        let mut index = 0;
        while index < self.rows.len() {
            let head = self.rows[index];
            if head.flags & FLAG_DENSE_HEADER == 0 || head.use_alt {
                index += 1;
                continue;
            }
            let first = index + 1;
            let mut end = first;
            let mut last = first;
            while let Some(row) = self.rows.get(end) {
                if row.kind == LineKind::Opaque {
                    end += 1;
                } else if row.flags & FLAG_DENSE_DATA != 0 && !row.use_alt {
                    end += 1;
                    last = end;
                } else {
                    break;
                }
            }
            if last == first {
                index += 1;
                continue;
            }
            scratch.clear();
            scratch.extend_from_slice(self.cell_fields(index));
            self.set_alt(index, &scratch, head.kind);
            for row in first..last {
                if self.rows[row].cells.0 == self.rows[row].cells.1 {
                    continue;
                }
                scratch.clear();
                merge_over(self.fields(row), self.cell_fields(row), &mut scratch);
                let kind = self.rows[row].kind;
                self.set_alt(row, &scratch, kind);
            }
            index = last;
        }
        self.scratch = scratch;
    }

    /// A name in a tree is a directory when the next row sits deeper.
    fn promote_trees(&mut self) {
        let mut scratch = std::mem::take(&mut self.scratch);
        for index in 0..self.rows.len() {
            let row = self.rows[index];
            if row.flags & FLAG_TREE_ROW == 0
                || row.use_alt
                || row.pipe_head.0 == row.pipe_head.1
            {
                continue;
            }
            let deeper = self.rows[index + 1..]
                .iter()
                .find(|next| next.kind != LineKind::Opaque)
                .is_some_and(|next| {
                    next.flags & FLAG_TREE_ROW != 0 && next.depth > row.depth
                });
            if !deeper {
                continue;
            }
            scratch.clear();
            merge_over(
                self.fields(index),
                self.pipe_fields(row.pipe_head),
                &mut scratch,
            );
            self.set_alt(index, &scratch, row.kind);
        }
        self.scratch = scratch;
    }

    fn pipe_fields(&self, range: (u32, u32)) -> &[Field] {
        self.alt
            .get(range.0 as usize..range.1 as usize)
            .unwrap_or(&[])
    }

    fn cell_fields(&self, row: usize) -> &[Field] {
        let (start, end) = self.rows[row].cells;
        self.alt.get(start as usize..end as usize).unwrap_or(&[])
    }

    fn activate_items(&mut self, row: usize) {
        // Item fields were precomputed into the alt pool by `analyze_row`.
        if self.rows[row].alt.0 < self.rows[row].alt.1 {
            self.rows[row].use_alt = true;
            self.rows[row].kind = LineKind::Items;
        }
    }

    fn set_alt(&mut self, row: usize, fields: &[Field], kind: LineKind) {
        let start = self.alt.len() as u32;
        let take = fields.len().min(MAX_FIELDS_PER_ROW);
        self.alt.extend_from_slice(&fields[..take]);
        let entry = &mut self.rows[row];
        entry.alt = (start, self.alt.len() as u32);
        entry.use_alt = true;
        entry.kind = kind;
    }
}

/// Merge two sorted field lists into `out`, keeping every field of `base` and
/// only those of `extra` that overlap none of them.
fn merge_fields(base: &[Field], extra: &[Field], out: &mut Vec<Field>) {
    let (mut a, mut b) = (0, 0);
    while a < base.len() || b < extra.len() {
        let take_base =
            b >= extra.len() || (a < base.len() && base[a].start <= extra[b].start);
        if take_base {
            out.push(base[a]);
            a += 1;
        } else {
            let field = extra[b];
            b += 1;
            let last_end = out.last().map_or(0, |f| f.end);
            let next_start = base.get(a).map_or(u32::MAX, |f| f.start);
            if field.start >= last_end && field.end <= next_start {
                out.push(field);
            }
        }
    }
}

/// Merge two sorted field lists into `out`, keeping every field of `over` and
/// only those of `base` that overlap none of them.
fn merge_over(base: &[Field], over: &[Field], out: &mut Vec<Field>) {
    let (mut a, mut b) = (0, 0);
    while a < base.len() || b < over.len() {
        let take_over =
            a >= base.len() || (b < over.len() && over[b].start <= base[a].start);
        if take_over {
            out.push(over[b]);
            b += 1;
        } else {
            let field = base[a];
            a += 1;
            let last_end = out.last().map_or(0, |f| f.end);
            let next_start = over.get(b).map_or(u32::MAX, |f| f.start);
            if field.start >= last_end && field.end <= next_start {
                out.push(field);
            }
        }
    }
}

/// Render fields inline for tests, documentation and debugging:
/// `Summary:` becomes `[heading|Summary:]`. Not a stable format.
#[doc(hidden)]
pub fn annotate(text: &str, fields: &[Field]) -> String {
    let mut out = String::with_capacity(text.len() + fields.len() * 12);
    let mut at = 0usize;
    for field in fields {
        let (start, end) = (field.start as usize, field.end as usize);
        let (Some(before), Some(inner)) = (text.get(at..start), text.get(start..end))
        else {
            continue;
        };
        out.push_str(before);
        out.push('[');
        out.push_str(field.role.id());
        out.push('|');
        out.push_str(inner);
        out.push(']');
        at = end;
    }
    out.push_str(text.get(at..).unwrap_or(""));
    out
}
