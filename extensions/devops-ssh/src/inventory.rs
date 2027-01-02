use std::{
    collections::{BTreeMap, BTreeSet},
    ffi::OsStr,
    fmt, fs, io,
    path::{Component, Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};

use glob::{glob_with, MatchOptions};

use crate::{ConnectionRecord, IdentityHint, InventorySnapshot, SourceKind};

pub const MAX_SOURCE_FILE_BYTES: usize = 1024 * 1024;
pub const MAX_SOURCE_BYTES: usize = 8 * 1024 * 1024;
pub const MAX_SOURCE_FILES: usize = 128;
pub const MAX_INCLUDE_DEPTH: usize = 8;
pub const MAX_ALIASES: usize = 10_000;
pub const MAX_VALUE_BYTES: usize = 4 * 1024;
pub const MAX_LINE_BYTES: usize = 16 * 1024;
const CANCELLATION_CHECK_LINES: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GrantKind {
    User,
    System,
}

impl GrantKind {
    fn source(self) -> SourceKind {
        match self {
            Self::User => SourceKind::OpenSshUser,
            Self::System => SourceKind::OpenSshSystem,
        }
    }
}

#[derive(Clone, Debug)]
pub struct InventoryGrant {
    label: String,
    root: PathBuf,
    entries: Vec<PathBuf>,
    kind: GrantKind,
}

impl InventoryGrant {
    pub fn new(
        label: impl Into<String>,
        root: impl AsRef<Path>,
        entries: impl IntoIterator<Item = impl AsRef<Path>>,
        kind: GrantKind,
    ) -> Result<Self, InventoryError> {
        let label = label.into();
        if label.trim().is_empty()
            || label.len() > 64
            || label.chars().any(char::is_control)
            || label.contains('/')
            || label.contains(char::from(92))
        {
            return Err(InventoryError::Grant(
                "grant label is empty, sensitive, or too long".into(),
            ));
        }
        let root = canonical_nonsymlink(root.as_ref(), "grant root")?;
        if !fs::metadata(&root)
            .map_err(|error| InventoryError::io("grant root", error))?
            .is_dir()
        {
            return Err(InventoryError::Grant(
                "grant root must be a directory".into(),
            ));
        }
        let mut canonical_entries = Vec::new();
        for entry in entries {
            if canonical_entries.len() >= MAX_SOURCE_FILES {
                return Err(InventoryError::Grant(
                    "grant contains too many exact entry files".into(),
                ));
            }
            let entry = entry.as_ref();
            reject_symlink(entry, "grant entry")?;
            let canonical = fs::canonicalize(entry)
                .map_err(|error| InventoryError::io("grant entry", error))?;
            require_inside(&root, &canonical)?;
            canonical_entries.push(canonical);
        }
        canonical_entries.sort();
        canonical_entries.dedup();
        if canonical_entries.is_empty() {
            return Err(InventoryError::Grant(
                "grant must contain at least one exact entry file".into(),
            ));
        }
        Ok(Self {
            label,
            root,
            entries: canonical_entries,
            kind,
        })
    }

    pub fn label(&self) -> &str {
        &self.label
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn entries(&self) -> &[PathBuf] {
        &self.entries
    }
}

#[derive(Clone, Copy, Debug)]
pub struct InventoryLimits {
    pub max_file_bytes: usize,
    pub max_total_bytes: usize,
    pub max_files: usize,
    pub max_include_depth: usize,
    pub max_aliases: usize,
    pub max_value_bytes: usize,
    pub max_line_bytes: usize,
}

impl Default for InventoryLimits {
    fn default() -> Self {
        Self {
            max_file_bytes: MAX_SOURCE_FILE_BYTES,
            max_total_bytes: MAX_SOURCE_BYTES,
            max_files: MAX_SOURCE_FILES,
            max_include_depth: MAX_INCLUDE_DEPTH,
            max_aliases: MAX_ALIASES,
            max_value_bytes: MAX_VALUE_BYTES,
            max_line_bytes: MAX_LINE_BYTES,
        }
    }
}

impl InventoryLimits {
    fn validate(self) -> Result<Self, InventoryError> {
        if self.max_file_bytes == 0
            || self.max_total_bytes < self.max_file_bytes
            || self.max_files == 0
            || self.max_include_depth == 0
            || self.max_aliases == 0
            || self.max_value_bytes == 0
            || self.max_line_bytes < self.max_value_bytes
            || self.max_file_bytes > MAX_SOURCE_FILE_BYTES
            || self.max_total_bytes > MAX_SOURCE_BYTES
            || self.max_files > MAX_SOURCE_FILES
            || self.max_include_depth > MAX_INCLUDE_DEPTH
            || self.max_aliases > MAX_ALIASES
            || self.max_value_bytes > MAX_VALUE_BYTES
            || self.max_line_bytes > MAX_LINE_BYTES
        {
            return Err(InventoryError::Limit(
                "inventory limits are zero, inconsistent, or exceed the security ceiling"
                    .into(),
            ));
        }
        Ok(self)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diagnostic {
    pub source: String,
    pub line: Option<usize>,
    pub message: String,
}

impl Diagnostic {
    /// Whether an included file was left unread, so its hosts are missing.
    pub fn is_unread_include(&self) -> bool {
        [
            SKIP_DYNAMIC,
            SKIP_TILDE,
            SKIP_OUTSIDE,
            SKIP_SYMLINK,
            SKIP_NOT_FILE,
            SKIP_DEVICE_PATH,
        ]
        .contains(&self.message.as_str())
    }
}

#[derive(Clone, Debug, Default)]
pub struct ScanOutcome {
    pub snapshot: InventorySnapshot,
    pub(crate) watched_files: Vec<PathBuf>,
    pub diagnostics: Vec<Diagnostic>,
}

#[derive(Clone, Debug, Default)]
pub struct ScanCancellation(Arc<AtomicBool>);

impl ScanCancellation {
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Release);
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
}

#[derive(Debug)]
pub enum InventoryError {
    Grant(String),
    Limit(String),
    Source {
        source: String,
        line: Option<usize>,
        message: String,
    },
    InvalidMetadata(String),
    Persistence(String),
    Watch(String),
    Cancelled,
}

impl InventoryError {
    fn io(context: &str, error: io::Error) -> Self {
        Self::Source {
            source: context.into(),
            line: None,
            message: format!("filesystem operation failed ({:?})", error.kind()),
        }
    }
}

impl fmt::Display for InventoryError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Grant(message)
            | Self::Limit(message)
            | Self::InvalidMetadata(message)
            | Self::Persistence(message)
            | Self::Watch(message) => formatter.write_str(message),
            Self::Cancelled => formatter.write_str("inventory refresh cancelled"),
            Self::Source {
                source,
                line,
                message,
            } => {
                write!(formatter, "{source}")?;
                if let Some(line) = line {
                    write!(formatter, ":{line}")?;
                }
                write!(formatter, ": {message}")
            }
        }
    }
}

impl std::error::Error for InventoryError {}

#[derive(Default)]
struct Draft {
    hostname: Option<String>,
    username: Option<String>,
    port: Option<u16>,
    proxy_jump: Option<Vec<String>>,
    identity_hint: IdentityHint,
    source: SourceKind,
}

struct ScanState {
    conditional_match: bool,
    limits: InventoryLimits,
    files: usize,
    bytes: usize,
    /// Files being parsed right now, outermost first. A file that includes one
    /// of them is a cycle; a file that was parsed earlier and is no longer open
    /// is parsed again, because each `Host` block that includes it needs its
    /// settings.
    stack: Vec<PathBuf>,
    watched: BTreeSet<PathBuf>,
    drafts: BTreeMap<String, Draft>,
    diagnostics: Vec<Diagnostic>,
    cancellation: Option<ScanCancellation>,
}

pub fn scan_inventory(
    grants: &[InventoryGrant],
    limits: InventoryLimits,
    generation: u64,
) -> Result<ScanOutcome, InventoryError> {
    scan_inventory_inner(grants, limits, generation, None)
}

pub fn scan_inventory_cancellable(
    grants: &[InventoryGrant],
    limits: InventoryLimits,
    generation: u64,
    cancellation: ScanCancellation,
) -> Result<ScanOutcome, InventoryError> {
    scan_inventory_inner(grants, limits, generation, Some(cancellation))
}

fn scan_inventory_inner(
    grants: &[InventoryGrant],
    limits: InventoryLimits,
    generation: u64,
    cancellation: Option<ScanCancellation>,
) -> Result<ScanOutcome, InventoryError> {
    let limits = limits.validate()?;
    let mut state = ScanState {
        conditional_match: false,
        limits,
        files: 0,
        bytes: 0,
        stack: Vec::new(),
        watched: BTreeSet::new(),
        drafts: BTreeMap::new(),
        diagnostics: Vec::new(),
        cancellation,
    };
    for grant in grants {
        for entry in &grant.entries {
            state.check_cancelled()?;
            state.conditional_match = false;
            // OpenSSH resolves a relative `Include` against the directory of the
            // configuration it was started with, whatever file the line is in.
            let base = entry.parent().unwrap_or(&grant.root).to_path_buf();
            state.parse_file(grant, entry, 0, Vec::new(), &base)?;
        }
    }
    let records = state
        .drafts
        .into_iter()
        .map(|(alias, draft)| ConnectionRecord {
            id: format!("openssh:{alias}"),
            alias,
            hostname: draft.hostname,
            username: draft.username,
            port: draft.port,
            proxy_jump_configured: draft
                .proxy_jump
                .as_ref()
                .is_some_and(|route| !route.is_empty()),
            proxy_jump: draft.proxy_jump.unwrap_or_default(),
            identity_hint: draft.identity_hint,
            source: draft.source,
        })
        .collect::<Vec<_>>();
    for record in &records {
        record.validate()?;
    }
    Ok(ScanOutcome {
        snapshot: InventorySnapshot {
            generation,
            records,
            observed_files: state.files,
            observed_bytes: state.bytes,
        },
        watched_files: state.watched.into_iter().collect(),
        diagnostics: state.diagnostics,
    })
}

impl ScanState {
    fn check_cancelled(&self) -> Result<(), InventoryError> {
        if self
            .cancellation
            .as_ref()
            .is_some_and(ScanCancellation::is_cancelled)
        {
            return Err(InventoryError::Cancelled);
        }
        Ok(())
    }

    /// Parses one file. `aliases` are the `Host` names in effect where the file
    /// is included, so its leading lines apply to them like in OpenSSH; whatever
    /// `Host` or `Match` line the file ends with never leaks back to its includer.
    fn parse_file(
        &mut self,
        grant: &InventoryGrant,
        path: &Path,
        depth: usize,
        mut aliases: Vec<String>,
        base: &Path,
    ) -> Result<(), InventoryError> {
        self.check_cancelled()?;
        if depth > self.limits.max_include_depth {
            return Err(source_error(grant, None, "include depth limit exceeded"));
        }
        reject_symlink(path, grant.label())?;
        let canonical =
            fs::canonicalize(path).map_err(|error| source_io(grant, None, error))?;
        require_inside(&grant.root, &canonical)?;
        validate_source_permissions(grant, &canonical)?;
        self.watched.insert(canonical.clone());
        if self.stack.contains(&canonical) {
            self.diagnostics.push(Diagnostic {
                source: grant.label.clone(),
                line: None,
                message: "include cycle skipped".into(),
            });
            return Ok(());
        }
        self.files = self
            .files
            .checked_add(1)
            .ok_or_else(|| source_error(grant, None, "file counter overflow"))?;
        if self.files > self.limits.max_files {
            return Err(source_error(grant, None, "included file limit exceeded"));
        }
        let bytes = crate::secure_fs::read_bounded_regular(
            &canonical,
            self.limits.max_file_bytes,
        )
        .map_err(|error| source_error(grant, None, &error.message()))?;
        self.bytes = self
            .bytes
            .checked_add(bytes.len())
            .ok_or_else(|| source_error(grant, None, "byte counter overflow"))?;
        if self.bytes > self.limits.max_total_bytes {
            return Err(source_error(grant, None, "aggregate byte limit exceeded"));
        }
        self.stack.push(canonical.clone());
        let text = std::str::from_utf8(&bytes)
            .map_err(|_| source_error(grant, None, "source is not valid UTF-8"))?;
        // Editors on Windows save a byte order mark; it is not part of a keyword.
        let text = text.strip_prefix('\u{feff}').unwrap_or(text);

        for (index, raw_line) in text.lines().enumerate() {
            if index % CANCELLATION_CHECK_LINES == 0 {
                self.check_cancelled()?;
            }
            let line_number = index + 1;
            if raw_line.len() > self.limits.max_line_bytes {
                return Err(source_error(
                    grant,
                    Some(line_number),
                    "line length limit exceeded",
                ));
            }
            let Some((keyword, values)) = split_line(raw_line)
                .map_err(|message| source_error(grant, Some(line_number), &message))?
            else {
                continue;
            };
            if values
                .iter()
                .any(|value| value.len() > self.limits.max_value_bytes)
            {
                return Err(source_error(
                    grant,
                    Some(line_number),
                    "display value limit exceeded",
                ));
            }
            match keyword.as_str() {
                "host" => {
                    self.conditional_match = false;
                    aliases = values
                        .iter()
                        .filter(|value| concrete_alias(value))
                        .cloned()
                        .collect();
                    for alias in &aliases {
                        if !self.drafts.contains_key(alias) {
                            if self.drafts.len() >= self.limits.max_aliases {
                                return Err(source_error(
                                    grant,
                                    Some(line_number),
                                    "concrete alias limit exceeded",
                                ));
                            }
                            self.drafts.insert(
                                alias.clone(),
                                Draft {
                                    source: grant.kind.source(),
                                    ..Draft::default()
                                },
                            );
                        }
                    }
                }
                "match" => {
                    self.conditional_match = true;
                    aliases.clear();
                    self.diagnostics.push(Diagnostic {
                        source: grant.label.clone(),
                        line: Some(line_number),
                        message: "conditional Match block excluded from static inventory"
                            .into(),
                    });
                }
                // Conditional values and paths are not an effective configuration.
                // Keep Match state through includes, until the next explicit Host.
                _ if self.conditional_match => continue,
                "include" => {
                    for value in values {
                        let expanded = expand_include(
                            grant,
                            base,
                            &value,
                            line_number,
                            self.limits.max_files.saturating_sub(self.files),
                        )?;
                        for reason in expanded.skipped {
                            self.diagnostics.push(Diagnostic {
                                source: grant.label.clone(),
                                line: Some(line_number),
                                message: reason.into(),
                            });
                        }
                        for include in expanded.files {
                            // OpenSSH restores the includer's `Host` and `Match`
                            // state after each included file.
                            let conditional = self.conditional_match;
                            self.parse_file(
                                grant,
                                &include,
                                depth + 1,
                                aliases.clone(),
                                base,
                            )?;
                            self.conditional_match = conditional;
                        }
                    }
                }
                "hostname" => set_first(
                    &mut self.drafts,
                    &aliases,
                    |draft| &mut draft.hostname,
                    values.first(),
                ),
                "user" => set_first(
                    &mut self.drafts,
                    &aliases,
                    |draft| &mut draft.username,
                    values.first(),
                ),
                "port" => {
                    if let Some(value) = values.first() {
                        let port = value.parse::<u16>().map_err(|_| {
                            source_error(grant, Some(line_number), "invalid static port")
                        })?;
                        if port == 0 {
                            return Err(source_error(
                                grant,
                                Some(line_number),
                                "invalid static port",
                            ));
                        }
                        for alias in &aliases {
                            if let Some(draft) = self.drafts.get_mut(alias) {
                                draft.port.get_or_insert(port);
                            }
                        }
                    }
                }
                "proxyjump" => {
                    if values.len() != 1 {
                        return Err(source_error(
                            grant,
                            Some(line_number),
                            "invalid static ProxyJump route",
                        ));
                    }
                    let route = crate::model::parse_proxy_jump_chain(&values[0])
                        .map_err(|_| {
                            source_error(
                                grant,
                                Some(line_number),
                                "invalid static ProxyJump route",
                            )
                        })?;
                    for alias in &aliases {
                        if let Some(draft) = self.drafts.get_mut(alias) {
                            if draft.proxy_jump.is_none() {
                                draft.proxy_jump = Some(route.clone());
                            }
                        }
                    }
                }
                "identityfile" => {
                    for alias in &aliases {
                        if let Some(draft) = self.drafts.get_mut(alias) {
                            draft.identity_hint = IdentityHint::FileReferencePresent;
                        }
                    }
                }
                "certificatefile" => {
                    for alias in &aliases {
                        if let Some(draft) = self.drafts.get_mut(alias) {
                            draft.identity_hint =
                                IdentityHint::CertificateReferencePresent;
                        }
                    }
                }
                "pkcs11provider" | "securitykeyprovider" => {
                    for alias in &aliases {
                        if let Some(draft) = self.drafts.get_mut(alias) {
                            draft.identity_hint =
                                IdentityHint::HardwareOrProviderReferencePresent;
                        }
                    }
                }
                "proxycommand" | "localcommand" | "remotecommand" => {
                    self.diagnostics.push(Diagnostic {
                        source: grant.label.clone(),
                        line: Some(line_number),
                        message: format!(
                            "{keyword} excluded; Automexia never evaluates executable SSH directives"
                        ),
                    });
                }
                _ => {}
            }
        }
        self.stack.pop();
        Ok(())
    }
}

fn set_first(
    drafts: &mut BTreeMap<String, Draft>,
    aliases: &[String],
    field: impl Fn(&mut Draft) -> &mut Option<String>,
    value: Option<&String>,
) {
    if let Some(value) = value {
        for alias in aliases {
            if let Some(draft) = drafts.get_mut(alias) {
                field(draft).get_or_insert_with(|| value.clone());
            }
        }
    }
}

/// Splits one configuration line like OpenSSH does: the keyword ends at white
/// space or at one `=`, which may have white space on either side (`Host=a`,
/// `HostName = a` and `HostName =a` are all valid), and the rest is the
/// argument list. Blank and comment lines yield `None`.
fn split_line(line: &str) -> Result<Option<(String, Vec<String>)>, String> {
    const SEPARATORS: [char; 4] = [' ', '\t', '\r', '\n'];
    let line = line.trim_start_matches(SEPARATORS);
    if line.is_empty() || line.starts_with('#') {
        return Ok(None);
    }
    let end = line
        .find([' ', '\t', '\r', '\n', '='])
        .unwrap_or(line.len());
    let (keyword, rest) = line.split_at(end);
    let rest = rest.trim_start_matches(SEPARATORS);
    let rest = rest.strip_prefix('=').unwrap_or(rest);
    let rest = rest.trim_start_matches(SEPARATORS);
    Ok(Some((keyword.to_ascii_lowercase(), tokenize(rest)?)))
}

/// Splits arguments the way OpenSSH's `argv_split` does: space and tab
/// separate, single or double quotes group, a `#` where an argument would begin
/// starts a comment, and a backslash only escapes a quote, another backslash or
/// (outside quotes) a space. Any other backslash is kept, so a Windows account
/// such as `User CORP\jdoe` or a path such as `D:\keys\work` stay intact.
fn tokenize(text: &str) -> Result<Vec<String>, String> {
    let mut tokens = Vec::new();
    let mut characters = text.chars().peekable();
    loop {
        while matches!(characters.peek(), Some(' ' | '\t')) {
            characters.next();
        }
        if matches!(characters.peek(), None | Some('#')) {
            break;
        }
        let mut token = String::new();
        let mut quote = None;
        while let Some(&character) = characters.peek() {
            characters.next();
            match character {
                '\\' => match characters.peek() {
                    Some(&next)
                        if matches!(next, '\'' | '"' | '\\')
                            || (quote.is_none() && next == ' ') =>
                    {
                        token.push(next);
                        characters.next();
                    }
                    _ => token.push('\\'),
                },
                ' ' | '\t' if quote.is_none() => break,
                '"' | '\'' if quote.is_none() => quote = Some(character),
                _ if quote == Some(character) => quote = None,
                _ => token.push(character),
            }
        }
        if quote.is_some() {
            return Err("unterminated quote".into());
        }
        if !token.is_empty() {
            tokens.push(token);
        }
    }
    Ok(tokens)
}

fn concrete_alias(value: &str) -> bool {
    !value.is_empty()
        && !value.starts_with('!')
        && !value.starts_with('-')
        && !value.contains(['*', '?', '[', ']'])
        && !value.contains(['$', '%'])
        && !value.as_bytes().contains(&0x60)
        && !value.chars().any(char::is_whitespace)
}

/// The files one `Include` argument names, and why part of it was not read.
/// Every reason is a fixed text: it never carries a path or a file name.
struct IncludeExpansion {
    files: Vec<PathBuf>,
    skipped: Vec<&'static str>,
}

const SKIP_DYNAMIC: &str =
    "include with a variable or token left unread; Automexia never expands them";
const SKIP_TILDE: &str =
    "include with a home-directory path left unread; only ~/ inside the reviewed .ssh folder is followed";
const SKIP_OUTSIDE: &str =
    "include outside the reviewed files' folder left unread; select that file to include it";
const SKIP_SYMLINK: &str = "include through a symbolic link left unread";
const SKIP_NOT_FILE: &str = "include that is not a regular file left unread";
const SKIP_DEVICE_PATH: &str = "include with a Windows device path left unread";

/// Resolves an `Include` argument against what the user reviewed. Anything that
/// cannot be followed without leaving the reviewed folder, expanding a variable
/// or trusting a link is reported and skipped instead of read, and never stops
/// the rest of the inventory: OpenSSH itself reads these, so a single include of
/// another tool's file (a container or VM manager, a VPN) must not hide every
/// host the user can see. Resource limits stay hard failures.
fn expand_include(
    grant: &InventoryGrant,
    base: &Path,
    value: &str,
    line: usize,
    remaining: usize,
) -> Result<IncludeExpansion, InventoryError> {
    let mut expansion = IncludeExpansion {
        files: Vec::new(),
        skipped: Vec::new(),
    };
    if value.contains(['$', '%']) || value.as_bytes().contains(&0x60) {
        expansion.skipped.push(SKIP_DYNAMIC);
        return Ok(expansion);
    }
    // The part of the pattern that is a literal directory is escaped, so a
    // folder named like `[work]` or `a*b` is not read as a glob.
    let escape = escaped_directory;
    let pattern = if let Some(rest) = value.strip_prefix('~') {
        // OpenSSH expands `~/` in a user configuration and refuses it in the
        // system one. The home directory is the parent of the `.ssh` folder the
        // user reviewed; no environment variable or account lookup is involved.
        let home = (grant.kind == GrantKind::User
            && grant.root.file_name() == Some(OsStr::new(".ssh")))
        .then(|| grant.root.parent())
        .flatten();
        match (home, rest.strip_prefix(['/', char::from(92)])) {
            (Some(home), Some(rest)) => join_pattern(escape(home), rest),
            _ => {
                expansion.skipped.push(SKIP_TILDE);
                return Ok(expansion);
            }
        }
    } else if Path::new(value).is_absolute() {
        value.to_owned()
    } else {
        join_pattern(escape(base), value)
    };
    let Some(pattern) = plain_windows_pattern(pattern) else {
        expansion.skipped.push(SKIP_DEVICE_PATH);
        return Ok(expansion);
    };
    let options = MatchOptions {
        case_sensitive: cfg!(not(windows)),
        require_literal_separator: true,
        require_literal_leading_dot: true,
    };
    let paths = glob_with(&pattern, options)
        .map_err(|_| source_error(grant, Some(line), "invalid include pattern"))?;
    for entry in paths {
        if expansion.files.len() >= remaining {
            return Err(source_error(
                grant,
                Some(line),
                "included file limit exceeded",
            ));
        }
        let entry = entry
            .map_err(|_| source_error(grant, Some(line), "include traversal failed"))?;
        let linked = fs::symlink_metadata(&entry)
            .map_err(|error| source_io(grant, Some(line), error))?
            .file_type()
            .is_symlink();
        if linked {
            expansion.skipped.push(SKIP_SYMLINK);
            continue;
        }
        let canonical = fs::canonicalize(&entry)
            .map_err(|error| source_io(grant, Some(line), error))?;
        if !canonical.starts_with(&grant.root) {
            expansion.skipped.push(SKIP_OUTSIDE);
            continue;
        }
        // OpenSSH reads a directory that a glob matched as an empty file.
        if !fs::metadata(&canonical).is_ok_and(|metadata| metadata.is_file()) {
            expansion.skipped.push(SKIP_NOT_FILE);
            continue;
        }
        expansion.files.push(canonical);
    }
    expansion.files.sort();
    expansion.files.dedup();
    expansion.skipped.dedup();
    Ok(expansion)
}

/// A directory as a glob pattern that matches only that directory. A Windows
/// prefix (`C:` or the `\\?\C:` that `canonicalize` returns) and the root stay
/// as they are, because the glob crate reads them as a path root and a `?` in a
/// verbatim prefix is not a wildcard there; only the named folders are escaped.
fn escaped_directory(directory: &Path) -> String {
    let separator = std::path::MAIN_SEPARATOR;
    let mut text = String::new();
    for component in directory.components() {
        match component {
            Component::Prefix(prefix) => {
                text.push_str(&prefix.as_os_str().to_string_lossy())
            }
            Component::RootDir => text.push(separator),
            other => {
                if !text.is_empty() && !text.ends_with(separator) {
                    text.push(separator);
                }
                text.push_str(&glob::Pattern::escape(
                    &other.as_os_str().to_string_lossy(),
                ));
            }
        }
    }
    text
}

/// The pattern without the `\\?\` form that `canonicalize` returns on Windows.
/// The glob crate panics on that form when the pattern also has `..`, and matches
/// nothing under `\\?\UNC\`. `None` when the path has no ordinary form. Other
/// systems never produce this form, so their patterns pass through unchanged.
fn plain_windows_pattern(pattern: String) -> Option<String> {
    let Some(rest) = pattern.strip_prefix(r"\\?\") else {
        return Some(pattern);
    };
    if let Some(share) = rest.strip_prefix(r"UNC\") {
        return Some(format!(r"\\{share}"));
    }
    (rest.as_bytes().get(1) == Some(&b':')).then(|| rest.to_owned())
}

fn join_pattern(mut directory: String, rest: &str) -> String {
    if !directory.ends_with(std::path::MAIN_SEPARATOR) {
        directory.push(std::path::MAIN_SEPARATOR);
    }
    directory.push_str(rest);
    directory
}

fn canonical_nonsymlink(path: &Path, label: &str) -> Result<PathBuf, InventoryError> {
    reject_symlink(path, label)?;
    fs::canonicalize(path).map_err(|error| InventoryError::io(label, error))
}

fn reject_symlink(path: &Path, label: &str) -> Result<(), InventoryError> {
    let metadata =
        fs::symlink_metadata(path).map_err(|error| InventoryError::io(label, error))?;
    if metadata.file_type().is_symlink() {
        return Err(InventoryError::Source {
            source: label.into(),
            line: None,
            message: "symbolic links are not accepted by the inventory boundary".into(),
        });
    }
    Ok(())
}

fn require_inside(root: &Path, path: &Path) -> Result<(), InventoryError> {
    if !path.starts_with(root) {
        return Err(InventoryError::Grant(
            "source resolves outside its exact filesystem grant".into(),
        ));
    }
    Ok(())
}

#[cfg(unix)]
fn validate_source_permissions(
    grant: &InventoryGrant,
    path: &Path,
) -> Result<(), InventoryError> {
    use std::os::unix::fs::MetadataExt;

    // SAFETY: geteuid has no preconditions and does not retain resources.
    let expected_uid = match grant.kind {
        GrantKind::User => unsafe { libc::geteuid() },
        GrantKind::System => 0,
    };
    let mut cursor = Some(path);
    while let Some(candidate) = cursor {
        reject_symlink(candidate, grant.label())?;
        let metadata =
            fs::metadata(candidate).map_err(|error| source_io(grant, None, error))?;
        if metadata.uid() != expected_uid || metadata.mode() & 0o022 != 0 {
            return Err(source_error(
                grant,
                None,
                "source ownership or writable permission is unsafe",
            ));
        }
        if candidate == grant.root {
            break;
        }
        cursor = candidate.parent();
    }
    Ok(())
}

#[cfg(not(unix))]
fn validate_source_permissions(
    _grant: &InventoryGrant,
    _path: &Path,
) -> Result<(), InventoryError> {
    Ok(())
}

fn source_error(
    grant: &InventoryGrant,
    line: Option<usize>,
    message: &str,
) -> InventoryError {
    InventoryError::Source {
        source: grant.label.clone(),
        line,
        message: message.into(),
    }
}

fn source_io(
    grant: &InventoryGrant,
    line: Option<usize>,
    error: io::Error,
) -> InventoryError {
    InventoryError::Source {
        source: grant.label.clone(),
        line,
        message: format!("filesystem operation failed ({:?})", error.kind()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    use std::{fs::File, io::Write};

    fn write(path: &Path, contents: &str) {
        let mut file = File::create(path).unwrap();
        file.write_all(contents.as_bytes()).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(path, fs::Permissions::from_mode(0o600)).unwrap();
        }
    }

    fn grant(root: &Path, entry: &Path) -> InventoryGrant {
        InventoryGrant::new("user-config", root, [entry], GrantKind::User).unwrap()
    }

    #[test]
    fn conditional_includes_do_not_read_files_or_invent_hosts() {
        let root = tempfile::tempdir().unwrap();
        let config = root.path().join("config");
        write(
            &root.path().join("hidden"),
            "Host conditional-only\n HostName hidden.example.invalid\n",
        );
        write(&config, "Host first\nMatch exec false\n Port %invalid-conditional\n ProxyJump %conditional\n Include hidden\n Include ../outside-not-authorized\nHost visible\n HostName visible.example.invalid\n");
        let outcome = scan_inventory(
            &[grant(root.path(), &config)],
            InventoryLimits::default(),
            1,
        )
        .unwrap();
        let aliases = outcome
            .snapshot
            .records
            .iter()
            .map(|r| r.alias.as_str())
            .collect::<Vec<_>>();
        assert_eq!(aliases, ["first", "visible"]);
        assert_eq!(outcome.snapshot.observed_files, 1);
        assert_eq!(outcome.watched_files.len(), 1);
    }

    #[test]
    fn host_and_match_state_from_an_include_does_not_leak_to_the_includer() {
        let root = tempfile::tempdir().unwrap();
        let config = root.path().join("config");
        write(&root.path().join("condition"), "Match exec false\n");
        write(
            &root.path().join("extra"),
            "Host inner\n HostName inner.example\n",
        );
        write(
            &config,
            "Host outer\n HostName outer.example\n Include extra\n Include condition\n User admin\nInclude extra\nHost visible\n",
        );
        let outcome = scan_inventory(
            &[grant(root.path(), &config)],
            InventoryLimits::default(),
            1,
        )
        .unwrap();
        let find = |alias: &str| {
            outcome
                .snapshot
                .records
                .iter()
                .find(|record| record.alias == alias)
                .unwrap()
        };
        // A `Match` in an included file does not hide what follows the include,
        // and the includer's lines keep applying to its own `Host` block.
        assert_eq!(find("outer").username.as_deref(), Some("admin"));
        assert_eq!(find("inner").username, None);
        assert_eq!(find("inner").hostname.as_deref(), Some("inner.example"));
        assert_eq!(outcome.snapshot.records.len(), 3);
    }

    #[test]
    fn a_file_included_by_several_host_blocks_applies_to_each_of_them() {
        let root = tempfile::tempdir().unwrap();
        let config = root.path().join("config");
        write(&root.path().join("common"), " User deploy\n Port 2200\n");
        write(
            &config,
            "Host a\n Include common\nHost b\n Include common\nHost c\n",
        );
        let outcome = scan_inventory(
            &[grant(root.path(), &config)],
            InventoryLimits::default(),
            1,
        )
        .unwrap();
        let facts = outcome
            .snapshot
            .records
            .iter()
            .map(|record| {
                (
                    record.alias.as_str(),
                    record.username.as_deref(),
                    record.port,
                )
            })
            .collect::<Vec<_>>();
        assert_eq!(
            facts,
            [
                ("a", Some("deploy"), Some(2200)),
                ("b", Some("deploy"), Some(2200)),
                ("c", None, None),
            ]
        );
        // Both reads count against the file and byte limits.
        assert_eq!(outcome.snapshot.observed_files, 3);
    }

    #[test]
    fn indexes_only_concrete_static_aliases_and_first_values() {
        let root = tempfile::tempdir().unwrap();
        let config = root.path().join("config");
        write(
            &config,
            r#"
Host prod *.dynamic !blocked
  HostName first.example
  HostName ignored.example
  User deploy
  Port 2222
  IdentityFile ~/.ssh/id_ed25519
  ProxyCommand dangerous %h
Match exec "touch /tmp/never"
  HostName never.example
Host staging
  HostName staging.example
"#,
        );
        let outcome = scan_inventory(
            &[grant(root.path(), &config)],
            InventoryLimits::default(),
            7,
        )
        .unwrap();
        assert_eq!(outcome.snapshot.generation, 7);
        assert_eq!(outcome.snapshot.records.len(), 2);
        let prod = outcome
            .snapshot
            .records
            .iter()
            .find(|record| record.alias == "prod")
            .unwrap();
        assert_eq!(prod.hostname.as_deref(), Some("first.example"));
        assert_eq!(prod.username.as_deref(), Some("deploy"));
        assert_eq!(prod.port, Some(2222));
        assert!(prod.proxy_jump.is_empty());
        assert_eq!(prod.identity_hint, IdentityHint::FileReferencePresent);
        assert!(outcome
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.message.contains("never evaluates")));
    }

    #[test]
    fn proxy_jump_is_a_bounded_canonical_first_value_chain() {
        let root = tempfile::tempdir().unwrap();
        let config = root.path().join("config");
        write(
            &config,
            "Host routed\n  ProxyJump edge,operator@bastion.example:2222\n  ProxyJump ignored\nHost direct\n  ProxyJump none\n",
        );

        let outcome = scan_inventory(
            &[grant(root.path(), &config)],
            InventoryLimits::default(),
            1,
        )
        .unwrap();
        let routed = outcome
            .snapshot
            .records
            .iter()
            .find(|record| record.alias == "routed")
            .unwrap();
        assert_eq!(routed.proxy_jump, ["edge", "operator@bastion.example:2222"]);
        assert!(routed.proxy_jump_configured);
        let direct = outcome
            .snapshot
            .records
            .iter()
            .find(|record| record.alias == "direct")
            .unwrap();
        assert!(direct.proxy_jump.is_empty());
        assert!(!direct.proxy_jump_configured);
    }

    #[test]
    fn proxy_jump_rejects_executable_ambiguous_and_excessive_routes() {
        let root = tempfile::tempdir().unwrap();
        let config = root.path().join("config");
        for route in [
            "-oProxyCommand=bad",
            "ssh://jump.example",
            "jump;whoami",
            "jump,$HOME",
            "jump,,other",
            "user@@jump",
            "jump:0",
            "jump:65536",
            "2001:db8::1",
        ] {
            write(&config, &format!("Host routed\n  ProxyJump {route}\n"));
            assert!(
                scan_inventory(
                    &[grant(root.path(), &config)],
                    InventoryLimits::default(),
                    1,
                )
                .is_err(),
                "hostile route unexpectedly passed"
            );
        }

        let excessive = (0..=8)
            .map(|index| format!("jump-{index}"))
            .collect::<Vec<_>>()
            .join(",");
        write(&config, &format!("Host routed\n  ProxyJump {excessive}\n"));
        assert!(scan_inventory(
            &[grant(root.path(), &config)],
            InventoryLimits::default(),
            1,
        )
        .is_err());
    }

    #[test]
    fn expands_bounded_includes_in_lexical_order() {
        let root = tempfile::tempdir().unwrap();
        let config = root.path().join("config");
        let fragments = root.path().join("conf.d");
        fs::create_dir(&fragments).unwrap();
        write(&config, "Include conf.d/*.conf\n");
        write(
            &fragments.join("20-second.conf"),
            "Host beta\n HostName beta\n",
        );
        write(
            &fragments.join("10-first.conf"),
            "Host alpha\n HostName alpha\n",
        );
        let outcome = scan_inventory(
            &[grant(root.path(), &config)],
            InventoryLimits::default(),
            1,
        )
        .unwrap();
        let aliases = outcome
            .snapshot
            .records
            .iter()
            .map(|record| record.alias.as_str())
            .collect::<Vec<_>>();
        assert_eq!(aliases, ["alpha", "beta"]);
        assert_eq!(outcome.snapshot.observed_files, 3);
        assert_eq!(outcome.watched_files.len(), 3);
    }

    #[test]
    fn dynamic_includes_are_skipped_and_oversize_sources_are_rejected() {
        let root = tempfile::tempdir().unwrap();
        let config = root.path().join("config");
        write(
            &config,
            "Include $HOME/.ssh/private\nInclude ~other/x\nInclude %d/x\nHost kept\n",
        );
        let outcome = scan_inventory(
            &[grant(root.path(), &config)],
            InventoryLimits::default(),
            1,
        )
        .unwrap();
        assert_eq!(outcome.snapshot.records.len(), 1);
        assert_eq!(outcome.snapshot.observed_files, 1);
        assert_eq!(outcome.diagnostics.len(), 3);
        for diagnostic in &outcome.diagnostics {
            assert!(!diagnostic.message.contains("private"));
            assert!(!diagnostic
                .message
                .contains(root.path().to_string_lossy().as_ref()));
        }

        write(&config, &"x".repeat(1025));
        let limits = InventoryLimits {
            max_file_bytes: 1024,
            max_total_bytes: 1024,
            ..InventoryLimits::default()
        };
        assert!(scan_inventory(&[grant(root.path(), &config)], limits, 1).is_err());
    }

    #[test]
    fn out_of_grant_includes_are_never_read_and_do_not_hide_the_rest() {
        let parent = tempfile::tempdir().unwrap();
        let root = parent.path().join("granted");
        fs::create_dir(&root).unwrap();
        let outside = parent.path().join("outside.conf");
        write(&outside, "Host outside\n");
        let config = root.join("config");
        write(
            &config,
            &format!(
                "Include {}\nInclude ../outside.conf\nHost inside\n",
                outside.to_string_lossy().replace(char::from(92), "/")
            ),
        );
        let outcome =
            scan_inventory(&[grant(&root, &config)], InventoryLimits::default(), 1)
                .unwrap();
        let aliases = outcome
            .snapshot
            .records
            .iter()
            .map(|record| record.alias.as_str())
            .collect::<Vec<_>>();
        assert_eq!(aliases, ["inside"]);
        assert_eq!(outcome.snapshot.observed_files, 1);
        assert!(!outcome
            .watched_files
            .iter()
            .any(|path| path.ends_with("outside.conf")));
        assert!(outcome
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.message.contains("outside")));
        for diagnostic in &outcome.diagnostics {
            assert!(!diagnostic
                .message
                .contains(parent.path().to_string_lossy().as_ref()));
        }
    }

    #[test]
    fn option_like_aliases_and_zero_ports_still_fail_closed() {
        let root = tempfile::tempdir().unwrap();
        let config = root.path().join("config");
        write(
            &config,
            "Host -oProxyCommand=bad\nHostName never\nHost safe\nPort 0\n",
        );
        assert!(scan_inventory(
            &[grant(root.path(), &config)],
            InventoryLimits::default(),
            1
        )
        .is_err());
    }

    #[test]
    fn alias_and_include_depth_limits_fail_closed() {
        let root = tempfile::tempdir().unwrap();
        let config = root.path().join("config");
        write(&config, "Host one two three\n");
        let limits = InventoryLimits {
            max_aliases: 2,
            ..InventoryLimits::default()
        };
        assert!(scan_inventory(&[grant(root.path(), &config)], limits, 1).is_err());

        for depth in 0..4 {
            let next = if depth == 3 {
                "Host final".to_string()
            } else {
                format!("Include {}\n", depth + 1)
            };
            write(&root.path().join(depth.to_string()), &next);
        }
        let limits = InventoryLimits {
            max_include_depth: 2,
            ..InventoryLimits::default()
        };
        assert!(
            scan_inventory(&[grant(root.path(), &root.path().join("0"))], limits, 1)
                .is_err()
        );
    }

    #[test]
    fn aggregate_file_count_line_and_value_limits_fail_closed() {
        let root = tempfile::tempdir().unwrap();
        let config = root.path().join("config");
        let first = root.path().join("first.conf");
        let second = root.path().join("second.conf");
        write(&config, "Include *.conf\n");
        write(&first, "Host first\n");
        write(&second, "Host second\n");
        let file_count = InventoryLimits {
            max_files: 2,
            ..InventoryLimits::default()
        };
        assert!(matches!(
            scan_inventory(&[grant(root.path(), &config)], file_count, 1),
            Err(InventoryError::Source { .. })
        ));

        let aggregate = InventoryLimits {
            max_file_bytes: 32,
            max_total_bytes: 32,
            ..InventoryLimits::default()
        };
        assert!(matches!(
            scan_inventory(&[grant(root.path(), &config)], aggregate, 1),
            Err(InventoryError::Source { .. })
        ));

        write(&config, "Host value-that-is-too-long\n");
        let value = InventoryLimits {
            max_value_bytes: 8,
            ..InventoryLimits::default()
        };
        assert!(matches!(
            scan_inventory(&[grant(root.path(), &config)], value, 1),
            Err(InventoryError::Source { .. })
        ));

        write(&config, "Host line-that-is-too-long\n");
        let line = InventoryLimits {
            max_value_bytes: 4,
            max_line_bytes: 8,
            ..InventoryLimits::default()
        };
        assert!(matches!(
            scan_inventory(&[grant(root.path(), &config)], line, 1),
            Err(InventoryError::Source { .. })
        ));
    }

    #[test]
    fn include_cycles_are_bounded_and_reported() {
        let root = tempfile::tempdir().unwrap();
        let first = root.path().join("first");
        let second = root.path().join("second");
        write(&first, "Include second\nHost first\n");
        write(&second, "Include first\nHost second\n");
        let outcome =
            scan_inventory(&[grant(root.path(), &first)], InventoryLimits::default(), 1)
                .unwrap();
        assert_eq!(outcome.snapshot.records.len(), 2);
        assert!(outcome
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.message.contains("cycle")));
    }

    #[test]
    fn limits_are_hard_ceilings_and_cancelled_scans_stop() {
        let excessive = InventoryLimits {
            max_file_bytes: MAX_SOURCE_FILE_BYTES + 1,
            ..InventoryLimits::default()
        };
        assert!(matches!(
            scan_inventory(&[], excessive, 1),
            Err(InventoryError::Limit(_))
        ));

        let root = tempfile::tempdir().unwrap();
        let config = root.path().join("config");
        write(&config, "Host prod\n HostName prod.example\n");
        let cancellation = ScanCancellation::default();
        cancellation.cancel();
        assert!(matches!(
            scan_inventory_cancellable(
                &[grant(root.path(), &config)],
                InventoryLimits::default(),
                1,
                cancellation,
            ),
            Err(InventoryError::Cancelled)
        ));
    }

    #[test]
    fn grants_require_a_directory_root_and_bound_exact_entries() {
        let root = tempfile::tempdir().unwrap();
        let file_root = root.path().join("not-a-root");
        write(&file_root, "Host prod\n");
        assert!(InventoryGrant::new(
            "invalid-root",
            &file_root,
            [&file_root],
            GrantKind::User,
        )
        .is_err());

        let entries = (0..=MAX_SOURCE_FILES)
            .map(|index| {
                let path = root.path().join(format!("entry-{index}"));
                write(&path, "Host bounded\n");
                path
            })
            .collect::<Vec<_>>();
        assert!(InventoryGrant::new(
            "too-many-entries",
            root.path(),
            &entries,
            GrantKind::User,
        )
        .is_err());
    }

    #[cfg(unix)]
    #[test]
    fn rejects_group_writable_sources() {
        use std::os::unix::fs::PermissionsExt;

        let root = tempfile::tempdir().unwrap();
        let config = root.path().join("config");
        write(&config, "Host prod\n");
        fs::set_permissions(&config, fs::Permissions::from_mode(0o620)).unwrap();
        assert!(scan_inventory(
            &[grant(root.path(), &config)],
            InventoryLimits::default(),
            1
        )
        .is_err());
    }

    fn scan_text(contents: &str) -> ScanOutcome {
        let root = tempfile::tempdir().unwrap();
        let config = root.path().join("config");
        write(&config, contents);
        scan_inventory(
            &[grant(root.path(), &config)],
            InventoryLimits::default(),
            1,
        )
        .unwrap()
    }

    fn record<'a>(outcome: &'a ScanOutcome, alias: &str) -> &'a ConnectionRecord {
        outcome
            .snapshot
            .records
            .iter()
            .find(|record| record.alias == alias)
            .unwrap_or_else(|| panic!("no record for {alias}"))
    }

    #[test]
    fn keywords_accept_every_openssh_separator_form() {
        let outcome = scan_text(
            "Host=eq\n  HostName=eq.example\n  User =alice\n  Port= 2200\nHost = spaced\n  HostName = spaced.example\n  User\t=\tbob\nHOST upper\n  hostname UPPER.example\n",
        );
        let aliases = outcome
            .snapshot
            .records
            .iter()
            .map(|record| record.alias.as_str())
            .collect::<Vec<_>>();
        assert_eq!(aliases, ["eq", "spaced", "upper"]);
        let eq = record(&outcome, "eq");
        assert_eq!(eq.hostname.as_deref(), Some("eq.example"));
        assert_eq!(eq.username.as_deref(), Some("alice"));
        assert_eq!(eq.port, Some(2200));
        let spaced = record(&outcome, "spaced");
        assert_eq!(spaced.hostname.as_deref(), Some("spaced.example"));
        assert_eq!(spaced.username.as_deref(), Some("bob"));
        assert_eq!(
            record(&outcome, "upper").hostname.as_deref(),
            Some("UPPER.example")
        );
    }

    #[test]
    fn only_quotes_backslashes_and_spaces_are_escapes_like_in_openssh() {
        let outcome = scan_text(
            "Host win\n  User CORP\\jdoe\nHost quoted\n  User \"two words\"\nHost single\n  User 'a#b'\nHost escaped\n  User a\\\"b\\\\c\\ d\nHost trailing\n  User tail\\\n",
        );
        assert_eq!(
            record(&outcome, "win").username.as_deref(),
            Some("CORP\\jdoe")
        );
        assert_eq!(
            record(&outcome, "quoted").username.as_deref(),
            Some("two words")
        );
        assert_eq!(record(&outcome, "single").username.as_deref(), Some("a#b"));
        assert_eq!(
            record(&outcome, "escaped").username.as_deref(),
            Some("a\"b\\c d")
        );
        assert_eq!(
            record(&outcome, "trailing").username.as_deref(),
            Some("tail\\")
        );
    }

    #[test]
    fn comments_start_where_an_argument_would_begin() {
        let outcome = scan_text(
            "# leading\n  # indented\nHost a # trailing comment\n  HostName a.example#kept # dropped\n  User \"x # y\"\n",
        );
        assert_eq!(outcome.snapshot.records.len(), 1);
        let a = record(&outcome, "a");
        assert_eq!(a.hostname.as_deref(), Some("a.example#kept"));
        assert_eq!(a.username.as_deref(), Some("x # y"));
    }

    #[test]
    fn unterminated_quotes_still_fail_the_source() {
        let root = tempfile::tempdir().unwrap();
        let config = root.path().join("config");
        for text in ["Host \"open\n", "Host 'open\n", "Host a\n User \"x\n"] {
            write(&config, text);
            assert!(scan_inventory(
                &[grant(root.path(), &config)],
                InventoryLimits::default(),
                1
            )
            .is_err());
        }
    }

    #[test]
    fn a_byte_order_mark_is_not_part_of_the_first_keyword() {
        let outcome = scan_text("\u{feff}Host first\n HostName first.example\n");
        assert_eq!(
            record(&outcome, "first").hostname.as_deref(),
            Some("first.example")
        );
    }

    #[test]
    fn tilde_includes_follow_the_reviewed_ssh_folder_and_nothing_else() {
        let home = tempfile::tempdir().unwrap();
        let ssh = home.path().join(".ssh");
        fs::create_dir_all(ssh.join("config.d")).unwrap();
        write(&ssh.join("config.d").join("work.conf"), "Host work\n");
        write(&home.path().join("elsewhere.conf"), "Host elsewhere\n");
        let config = ssh.join("config");
        write(
            &config,
            "Include ~/.ssh/config.d/*.conf\nInclude ~/elsewhere.conf\nHost main\n",
        );
        let outcome =
            scan_inventory(&[grant(&ssh, &config)], InventoryLimits::default(), 1)
                .unwrap();
        let aliases = outcome
            .snapshot
            .records
            .iter()
            .map(|record| record.alias.as_str())
            .collect::<Vec<_>>();
        // The first include is inside the reviewed folder; the second is not.
        assert_eq!(aliases, ["main", "work"]);
        assert_eq!(outcome.diagnostics.len(), 1);

        // A folder with another name has no home directory to expand `~/` from.
        let other = home.path().join("other");
        fs::create_dir(&other).unwrap();
        let config = other.join("config");
        write(&config, "Include ~/.ssh/config.d/*.conf\nHost main\n");
        let outcome =
            scan_inventory(&[grant(&other, &config)], InventoryLimits::default(), 1)
                .unwrap();
        assert_eq!(outcome.snapshot.records.len(), 1);
        assert_eq!(outcome.diagnostics.len(), 1);
    }

    #[test]
    fn relative_includes_resolve_against_the_configuration_folder_like_openssh() {
        let root = tempfile::tempdir().unwrap();
        let nested = root.path().join("config.d");
        fs::create_dir(&nested).unwrap();
        let config = root.path().join("config");
        write(&config, "Include config.d/first.conf\n");
        // Written relative to the configuration folder, not to this file's folder.
        write(
            &nested.join("first.conf"),
            "Host first\nInclude config.d/second.conf\n",
        );
        write(&nested.join("second.conf"), "Host second\n");
        write(&nested.join("config.d"), "");
        let outcome = scan_inventory(
            &[grant(root.path(), &config)],
            InventoryLimits::default(),
            1,
        )
        .unwrap();
        let aliases = outcome
            .snapshot
            .records
            .iter()
            .map(|record| record.alias.as_str())
            .collect::<Vec<_>>();
        assert_eq!(aliases, ["first", "second"]);
    }

    #[test]
    fn a_windows_verbatim_pattern_is_made_ordinary() {
        let plain = |pattern: &str| plain_windows_pattern(pattern.to_owned());
        assert_eq!(
            plain(r"\\?\C:\Users\me\.ssh\../x").as_deref(),
            Some(r"C:\Users\me\.ssh\../x")
        );
        assert_eq!(
            plain(r"\\?\UNC\server\share\conf.d\*").as_deref(),
            Some(r"\\server\share\conf.d\*")
        );
        for unchanged in ["/home/me/.ssh/../x", r"C:\x\*", r"\\server\share\x"] {
            assert_eq!(plain(unchanged).as_deref(), Some(unchanged));
        }
        assert_eq!(plain(r"\\?\Volume{0}\x"), None);
    }

    #[test]
    fn glob_characters_in_the_folder_name_are_not_patterns() {
        let parent = tempfile::tempdir().unwrap();
        // Windows does not allow `*` in a file name.
        let name = if cfg!(windows) {
            "[work] a b"
        } else {
            "[work] a*b"
        };
        let root = parent.path().join(name);
        fs::create_dir_all(root.join("conf.d")).unwrap();
        let config = root.join("config");
        write(&config, "Include conf.d/*.conf\n");
        write(&root.join("conf.d").join("one.conf"), "Host one\n");
        let outcome =
            scan_inventory(&[grant(&root, &config)], InventoryLimits::default(), 1)
                .unwrap();
        assert_eq!(outcome.snapshot.records.len(), 1);
        assert_eq!(outcome.snapshot.records[0].alias, "one");
    }

    #[cfg(unix)]
    #[test]
    fn a_directory_becomes_a_pattern_that_matches_only_itself() {
        assert_eq!(
            escaped_directory(Path::new("/home/[work]/a*b/c?d")),
            "/home/[[]work[]]/a[*]b/c[?]d"
        );
        assert_eq!(
            join_pattern(escaped_directory(Path::new("/")), "x/*"),
            "/x/*"
        );
        assert_eq!(
            join_pattern(escaped_directory(Path::new("/a")), "*.conf"),
            "/a/*.conf"
        );
    }

    #[cfg(windows)]
    #[test]
    fn a_windows_prefix_is_not_escaped_as_a_pattern() {
        assert_eq!(
            escaped_directory(Path::new(r"\\?\C:\Users\[work]")),
            r"\\?\C:\Users\[[]work[]]"
        );
    }

    #[test]
    fn directories_matched_by_a_glob_are_ignored_like_empty_files() {
        let root = tempfile::tempdir().unwrap();
        fs::create_dir_all(root.path().join("conf.d").join("old")).unwrap();
        let config = root.path().join("config");
        write(&config, "Include conf.d/*\n");
        write(&root.path().join("conf.d").join("one.conf"), "Host one\n");
        let outcome = scan_inventory(
            &[grant(root.path(), &config)],
            InventoryLimits::default(),
            1,
        )
        .unwrap();
        assert_eq!(outcome.snapshot.records.len(), 1);
        assert_eq!(outcome.snapshot.observed_files, 2);
    }

    #[cfg(unix)]
    #[test]
    fn symbolic_link_includes_are_skipped_without_hiding_other_hosts() {
        let root = tempfile::tempdir().unwrap();
        let target = root.path().join("real.conf");
        write(&target, "Host linked\n");
        std::os::unix::fs::symlink(&target, root.path().join("link.conf")).unwrap();
        let config = root.path().join("config");
        write(&config, "Include link.conf\nHost plain\n");
        let outcome = scan_inventory(
            &[grant(root.path(), &config)],
            InventoryLimits::default(),
            1,
        )
        .unwrap();
        assert_eq!(outcome.snapshot.records.len(), 1);
        assert_eq!(outcome.snapshot.records[0].alias, "plain");
        assert_eq!(outcome.snapshot.observed_files, 1);
        assert!(outcome
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.message.contains("symbolic link")));
    }

    proptest::proptest! {
        #[test]
        fn arbitrary_sources_never_panic(input in proptest::collection::vec(any::<u8>(), 0..32768)) {
            let root = tempfile::tempdir().unwrap();
            let config = root.path().join("config");
            fs::write(&config, input).unwrap();
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                fs::set_permissions(&config, fs::Permissions::from_mode(0o600)).unwrap();
            }
            let _ = scan_inventory(
                &[grant(root.path(), &config)],
                InventoryLimits::default(),
                1,
            );
        }
    }
}
