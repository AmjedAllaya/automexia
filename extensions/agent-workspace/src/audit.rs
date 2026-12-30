//! An append-only, hash-chained record of what agents asked to do.
//!
//! Each record carries the SHA-256 of the record before it, so removing,
//! reordering or editing any line breaks every hash that follows. The chain
//! detects tampering after the fact; it does not prevent it, because a user who
//! can write the file can rewrite all of it. Copy the log to a place the agent
//! cannot write if that matters.
//!
//! Command text is redacted before it reaches this module. The log is opt-in
//! at the application level and holds nothing else about a session.

use std::fmt;
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// Record format version.
pub const AUDIT_VERSION: u32 = 1;
/// The `prev` of the first record of a log that has no predecessor.
pub const GENESIS: &str =
    "0000000000000000000000000000000000000000000000000000000000000000";
const MAX_LINE_BYTES: usize = 32 * 1024;

/// What a caller supplies. The sink adds sequence, time and hashes.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct AuditEntry {
    pub event: &'static str,
    pub pane: Option<String>,
    pub agent: String,
    pub session: Option<String>,
    pub tool: Option<String>,
    pub command: Option<String>,
    pub paths: Vec<String>,
    pub decision: Option<String>,
    pub source: Option<String>,
}

/// One line of the log.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AuditRecord {
    pub v: u32,
    pub seq: u64,
    pub ts_ms: u64,
    pub prev: String,
    pub event: String,
    pub pane: Option<String>,
    pub agent: String,
    pub session: Option<String>,
    pub tool: Option<String>,
    pub command: Option<String>,
    pub paths: Vec<String>,
    pub decision: Option<String>,
    pub source: Option<String>,
    pub hash: String,
}

impl AuditRecord {
    fn compute_hash(&self) -> String {
        // The record as it was sealed: every field in order with an empty
        // `hash`. Borrowing keeps verification from cloning each record.
        let unsealed = Unsealed {
            v: self.v,
            seq: self.seq,
            ts_ms: self.ts_ms,
            prev: &self.prev,
            event: &self.event,
            pane: self.pane.as_deref(),
            agent: &self.agent,
            session: self.session.as_deref(),
            tool: self.tool.as_deref(),
            command: self.command.as_deref(),
            paths: &self.paths,
            decision: self.decision.as_deref(),
            source: self.source.as_deref(),
            hash: "",
        };
        // Serialization of a struct of strings and integers cannot fail.
        let bytes = serde_json::to_vec(&unsealed).unwrap_or_default();
        hex(&Sha256::digest(bytes))
    }
}

/// [`AuditRecord`] with its hash cleared, borrowed. The fields and their order
/// must match the record exactly, because the bytes are what gets hashed.
#[derive(Serialize)]
struct Unsealed<'a> {
    v: u32,
    seq: u64,
    ts_ms: u64,
    prev: &'a str,
    event: &'a str,
    pane: Option<&'a str>,
    agent: &'a str,
    session: Option<&'a str>,
    tool: Option<&'a str>,
    command: Option<&'a str>,
    paths: &'a [String],
    decision: Option<&'a str>,
    source: Option<&'a str>,
    hash: &'a str,
}

fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut text = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        text.push(char::from(DIGITS[usize::from(byte >> 4)]));
        text.push(char::from(DIGITS[usize::from(byte & 0x0f)]));
    }
    text
}

/// The running state needed to seal the next record.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Chain {
    next_seq: u64,
    last_hash: String,
}

impl Chain {
    pub fn genesis() -> Self {
        Self {
            next_seq: 1,
            last_hash: GENESIS.to_owned(),
        }
    }

    pub fn continuing(last_seq: u64, last_hash: String) -> Self {
        Self {
            next_seq: last_seq + 1,
            last_hash,
        }
    }

    pub fn last_hash(&self) -> &str {
        &self.last_hash
    }

    pub fn next_seq(&self) -> u64 {
        self.next_seq
    }

    pub fn seal(&mut self, entry: AuditEntry, ts_ms: u64) -> AuditRecord {
        let mut record = AuditRecord {
            v: AUDIT_VERSION,
            seq: self.next_seq,
            ts_ms,
            prev: self.last_hash.clone(),
            event: entry.event.to_owned(),
            pane: entry.pane,
            agent: entry.agent,
            session: entry.session,
            tool: entry.tool,
            command: entry.command,
            paths: entry.paths,
            decision: entry.decision,
            source: entry.source,
            hash: String::new(),
        };
        record.hash = record.compute_hash();
        self.next_seq += 1;
        self.last_hash.clone_from(&record.hash);
        record
    }
}

/// A place records go. Failures are reported, never hidden.
pub trait AuditSink {
    fn append(&mut self, entry: AuditEntry, ts_ms: u64) -> Result<(), AuditError>;
}

#[derive(Debug)]
pub enum AuditError {
    Io(io::Error),
    /// Another process holds the log open for writing.
    Locked,
    /// The existing log does not verify, so appending would hide the damage.
    Corrupt {
        line: u64,
        reason: String,
    },
}

impl fmt::Display for AuditError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AuditError::Io(error) => write!(formatter, "audit log I/O error: {error}"),
            AuditError::Locked => {
                formatter.write_str("audit log is in use by another Automexia process")
            }
            AuditError::Corrupt { line, reason } => write!(
                formatter,
                "audit log failed verification at line {line}: {reason}"
            ),
        }
    }
}

impl std::error::Error for AuditError {}

impl From<io::Error> for AuditError {
    fn from(error: io::Error) -> Self {
        AuditError::Io(error)
    }
}

/// The result of verifying a log.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Verified {
    pub records: u64,
    pub first_prev: Option<String>,
    pub last_seq: u64,
    pub last_hash: String,
}

/// Check every line of a log: format, sequence, links and hashes.
///
/// The first record may continue an earlier file, so its `prev` is returned in
/// [`Verified::first_prev`] for the caller to compare with that file's tail.
pub fn verify(reader: impl BufRead) -> Result<Verified, AuditError> {
    verify_observed(reader, &mut |_, _| {})
}

/// [`verify`], calling `observe` with each record and the number of bytes read
/// through the end of its line, which lets a caller check where a record ends.
fn verify_observed(
    reader: impl BufRead,
    observe: &mut dyn FnMut(&AuditRecord, u64),
) -> Result<Verified, AuditError> {
    let mut expected: Option<(u64, String)> = None;
    let mut verified = Verified {
        records: 0,
        first_prev: None,
        last_seq: 0,
        last_hash: GENESIS.to_owned(),
    };
    let mut lines = reader.take_lines(MAX_LINE_BYTES);
    while let Some(line) = lines.next() {
        let line_no = verified.records + 1;
        let corrupt = |reason: &str| AuditError::Corrupt {
            line: line_no,
            reason: reason.to_owned(),
        };
        let line = line.map_err(|error| match error.kind() {
            io::ErrorKind::InvalidData => corrupt("line is too long or not text"),
            _ => AuditError::Io(error),
        })?;
        if line.trim().is_empty() {
            return Err(corrupt("empty line"));
        }
        let record: AuditRecord =
            serde_json::from_str(&line).map_err(|_| corrupt("not an audit record"))?;
        if record.v != AUDIT_VERSION {
            return Err(corrupt("unsupported record version"));
        }
        if let Some((seq, hash)) = &expected {
            if record.seq != *seq {
                return Err(corrupt("sequence number is not consecutive"));
            }
            if record.prev != *hash {
                return Err(corrupt("link to the previous record is broken"));
            }
        } else {
            verified.first_prev = Some(record.prev.clone());
        }
        if record.compute_hash() != record.hash {
            return Err(corrupt("record hash does not match its content"));
        }
        observe(&record, lines.consumed);
        expected = Some((record.seq + 1, record.hash.clone()));
        verified.records += 1;
        verified.last_seq = record.seq;
        verified.last_hash = record.hash;
    }
    Ok(verified)
}

/// A whole log verified: the rotated files and the active one, in order.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LogReport {
    pub files: usize,
    pub records: u64,
    pub last_hash: String,
}

/// Verify every file of the log at `path` and the links between them.
///
/// A missing active file is an empty log. The oldest file kept may start in the
/// middle of a chain, because older files can have been pruned.
pub fn verify_log(path: &Path) -> Result<LogReport, AuditError> {
    let mut files = rotated_files(path);
    if path.exists() {
        files.push(path.to_owned());
    }
    let mut report = LogReport {
        files: 0,
        records: 0,
        last_hash: GENESIS.to_owned(),
    };
    let mut previous_tail: Option<String> = None;
    for file in &files {
        let name = file
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let verified =
            verify(BufReader::new(File::open(file)?)).map_err(|error| match error {
                AuditError::Corrupt { line, reason } => AuditError::Corrupt {
                    line,
                    reason: format!("{name}: {reason}"),
                },
                other => other,
            })?;
        if verified.records == 0 {
            continue;
        }
        if let (Some(tail), Some(first)) = (&previous_tail, &verified.first_prev) {
            if tail != first {
                return Err(AuditError::Corrupt {
                    line: 1,
                    reason: format!("{name}: does not continue the previous file"),
                });
            }
        }
        previous_tail = Some(verified.last_hash.clone());
        report.files += 1;
        report.records += verified.records;
        report.last_hash = verified.last_hash;
    }
    Ok(report)
}

/// Lines no longer than a bound, without reading an unbounded line into memory.
trait TakeLines: BufRead + Sized {
    fn take_lines(self, max: usize) -> BoundedLines<Self> {
        BoundedLines {
            reader: self,
            max,
            consumed: 0,
        }
    }
}

impl<R: BufRead> TakeLines for R {}

struct BoundedLines<R> {
    reader: R,
    max: usize,
    /// Bytes read so far, line terminators included.
    consumed: u64,
}

impl<R: BufRead> Iterator for BoundedLines<R> {
    type Item = io::Result<String>;

    fn next(&mut self) -> Option<Self::Item> {
        let mut line = Vec::new();
        loop {
            let available = match self.reader.fill_buf() {
                Ok(buffer) => buffer,
                Err(error) => return Some(Err(error)),
            };
            if available.is_empty() {
                break;
            }
            let (take, found_newline) = match available.iter().position(|b| *b == b'\n') {
                Some(position) => (position + 1, true),
                None => (available.len(), false),
            };
            line.extend_from_slice(&available[..take]);
            self.reader.consume(take);
            if line.len() > self.max {
                return Some(Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "line too long",
                )));
            }
            if found_newline {
                break;
            }
        }
        if line.is_empty() {
            return None;
        }
        self.consumed += line.len() as u64;
        if line.last() == Some(&b'\n') {
            line.pop();
            if line.last() == Some(&b'\r') {
                line.pop();
            }
        }
        Some(
            String::from_utf8(line)
                .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "not utf-8")),
        )
    }
}

/// Records kept in memory, for tests and for hosts that do not log.
#[derive(Debug, Default)]
pub struct MemoryAuditLog {
    chain: Option<Chain>,
    pub records: Vec<AuditRecord>,
}

impl AuditSink for MemoryAuditLog {
    fn append(&mut self, entry: AuditEntry, ts_ms: u64) -> Result<(), AuditError> {
        let chain = self.chain.get_or_insert_with(Chain::genesis);
        self.records.push(chain.seal(entry, ts_ms));
        Ok(())
    }
}

/// Size limits of a [`FileAuditLog`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AuditLimits {
    /// Start a new file once the active one reaches this size.
    pub max_file_bytes: u64,
    /// Rotated files to keep; older ones are deleted.
    pub keep_rotated: usize,
}

impl Default for AuditLimits {
    fn default() -> Self {
        Self {
            max_file_bytes: 32 * 1024 * 1024,
            keep_rotated: 16,
        }
    }
}

/// A log file with one writer.
///
/// The file is opened for append and a lock is held beside it, so a second host
/// cannot fork the chain. When it grows past [`AuditLimits::max_file_bytes`] it moves to
/// `<name>.<first>-<last>.jsonl`, and the new file's first record links to the
/// last record of the old one.
#[derive(Debug)]
pub struct FileAuditLog {
    path: PathBuf,
    file: File,
    chain: Chain,
    bytes: u64,
    limits: AuditLimits,
    /// Released when the log is dropped, after its checkpoint is saved.
    _writer: File,
}

impl FileAuditLog {
    pub fn open(
        path: impl Into<PathBuf>,
        limits: AuditLimits,
    ) -> Result<Self, AuditError> {
        let path = path.into();
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        // Taken before anything is read or renamed, so two writers cannot
        // both recover the same rotation.
        let writer = lock_writer(&path)?;
        recover_interrupted_rotation(&path)?;
        let file = OpenOptions::new()
            .create(true)
            .append(true)
            .read(true)
            .open(&path)?;
        let metadata = file.metadata()?;
        let bytes = metadata.len();
        let checkpoint = read_checkpoint(&path);
        let chain = match checkpoint
            .as_ref()
            .and_then(|checkpoint| continue_from(&file, &metadata, checkpoint))
        {
            Some(chain) => chain,
            None => {
                #[cfg(test)]
                FULL_VERIFICATIONS.with(|count| count.set(count.get() + 1));
                (&file).seek(SeekFrom::Start(0))?;
                let verified = verify(BufReader::new(&file))?;
                if verified.records == 0 {
                    Chain::genesis()
                } else {
                    Chain::continuing(verified.last_seq, verified.last_hash)
                }
            }
        };
        let log = Self {
            path,
            file,
            chain,
            bytes,
            limits,
            _writer: writer,
        };
        log.save_checkpoint(checkpoint.as_ref());
        Ok(log)
    }

    /// Remember how far the log has been verified so the next open can skip
    /// the part that has not changed. Failing to write it only costs that
    /// open a full verification, so errors are ignored.
    fn save_checkpoint(&self, current: Option<&Checkpoint>) {
        let Ok(metadata) = self.file.metadata() else {
            return;
        };
        let Some(mtime_ns) = modified_ns(&metadata) else {
            return;
        };
        if self.chain.next_seq() < 2 {
            return;
        }
        let checkpoint = Checkpoint {
            v: CHECKPOINT_VERSION,
            len: metadata.len(),
            mtime_ns,
            last_seq: self.chain.next_seq() - 1,
            last_hash: self.chain.last_hash().to_owned(),
        };
        if current == Some(&checkpoint) {
            return;
        }
        let _ = write_checkpoint(&self.path, &checkpoint);
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    fn write_line(file: &mut File, record: &AuditRecord) -> Result<u64, AuditError> {
        let mut line =
            serde_json::to_vec(record).map_err(|error| AuditError::Io(error.into()))?;
        line.push(b'\n');
        file.write_all(&line)?;
        file.sync_data()?;
        Ok(line.len() as u64)
    }

    fn rotate(&mut self, ts_ms: u64) -> Result<(), AuditError> {
        let first_seq = self.first_seq_of_active()?;
        let last_seq = self.chain.next_seq() - 1;
        let next_path = sibling(&self.path, ".next");
        let mut next = OpenOptions::new()
            .create_new(true)
            .append(true)
            .open(&next_path)?;
        let mut chain = self.chain.clone();
        let marker = chain.seal(
            AuditEntry {
                event: "log.continued",
                agent: "automexia".into(),
                source: Some(format!("seq {first_seq}-{last_seq}")),
                ..AuditEntry::default()
            },
            ts_ms,
        );
        let marker_bytes = Self::write_line(&mut next, &marker)?;
        let archive = rotated_name(&self.path, first_seq, last_seq);
        // Old file first, so a crash leaves an unambiguous state to recover.
        fs::rename(&self.path, &archive)?;
        fs::rename(&next_path, &self.path)?;
        self.file = next;
        self.chain = chain;
        self.bytes = marker_bytes;
        prune_rotated(&self.path, self.limits.keep_rotated);
        Ok(())
    }

    fn first_seq_of_active(&self) -> Result<u64, AuditError> {
        let mut reader = BufReader::new(File::open(&self.path)?);
        let mut first = String::new();
        reader.read_line(&mut first)?;
        let record: AuditRecord =
            serde_json::from_str(first.trim_end()).map_err(|_| AuditError::Corrupt {
                line: 1,
                reason: "not an audit record".into(),
            })?;
        Ok(record.seq)
    }
}

impl Drop for FileAuditLog {
    fn drop(&mut self) {
        // A clean stop leaves the checkpoint at the final length, so the next
        // open verifies only the tail.
        self.save_checkpoint(None);
    }
}

#[cfg(test)]
thread_local! {
    /// Opens on this thread that had to verify the whole file.
    static FULL_VERIFICATIONS: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// How much of the end of the log is verified again on every open, however
/// far a checkpoint reaches.
const TAIL_WINDOW_BYTES: u64 = 256 * 1024;
const CHECKPOINT_SUFFIX: &str = ".checkpoint";
const LOCK_SUFFIX: &str = ".lock";
const CHECKPOINT_VERSION: u32 = 1;
const MAX_CHECKPOINT_BYTES: u64 = 4096;

/// What a verification of the active file proved, saved next to it.
///
/// It is a hint, never an authority: an open that finds it unusable verifies
/// the whole file as before, and the chain state always comes from the file's
/// own records. It holds no secret, so anyone who can edit it can edit the log.
#[derive(Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Checkpoint {
    v: u32,
    /// Length of the file when its last record was `last_seq`.
    len: u64,
    /// Modification time at that moment, in nanoseconds since the epoch.
    mtime_ns: u64,
    last_seq: u64,
    last_hash: String,
}

fn modified_ns(metadata: &fs::Metadata) -> Option<u64> {
    let since = metadata.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
    u64::try_from(since.as_nanos()).ok()
}

/// Claims the log for one writer. The lock is on a file of its own because
/// Windows lets no other handle read a locked file, which would stop rotation,
/// verification and export while the log is open.
fn lock_writer(log: &Path) -> Result<File, AuditError> {
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(sibling(log, LOCK_SUFFIX))?;
    lock.try_lock().map_err(|error| match error {
        fs::TryLockError::WouldBlock => AuditError::Locked,
        fs::TryLockError::Error(error) => AuditError::Io(error),
    })?;
    Ok(lock)
}

fn checkpoint_path(log: &Path) -> PathBuf {
    sibling(log, CHECKPOINT_SUFFIX)
}

fn read_checkpoint(log: &Path) -> Option<Checkpoint> {
    let mut bytes = Vec::new();
    File::open(checkpoint_path(log))
        .ok()?
        .take(MAX_CHECKPOINT_BYTES + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() as u64 > MAX_CHECKPOINT_BYTES {
        return None;
    }
    let checkpoint: Checkpoint = serde_json::from_slice(&bytes).ok()?;
    let sane_hash = checkpoint.last_hash.len() == 64
        && checkpoint
            .last_hash
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte));
    (checkpoint.v == CHECKPOINT_VERSION && checkpoint.last_seq > 0 && sane_hash)
        .then_some(checkpoint)
}

fn write_checkpoint(log: &Path, checkpoint: &Checkpoint) -> io::Result<()> {
    let target = checkpoint_path(log);
    let temporary = sibling(&target, ".tmp");
    // Exclusive creation never follows a link someone planted at the name.
    let _ = fs::remove_file(&temporary);
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temporary)?;
    file.write_all(&serde_json::to_vec(checkpoint).map_err(io::Error::other)?)?;
    drop(file);
    fs::rename(&temporary, &target).inspect_err(|_| {
        let _ = fs::remove_file(&temporary);
    })
}

/// The chain state of `file` when a checkpoint lets the middle of it go
/// unchecked, or `None` when the whole file must be verified.
///
/// The file is accepted only when nothing but appends can have happened since
/// the checkpoint: it is not shorter, it has the same modification time if it
/// has the same length, and the record the checkpoint names ends exactly at the
/// checkpointed length. Everything from a window before that point to the end
/// of the file is verified in full, so a torn write, an edit near the end or
/// anything appended since is still caught on open. Older records are covered
/// by `agent audit verify`.
fn continue_from(
    file: &File,
    metadata: &fs::Metadata,
    checkpoint: &Checkpoint,
) -> Option<Chain> {
    let len = metadata.len();
    if len == 0 || len < checkpoint.len {
        return None;
    }
    if len == checkpoint.len && modified_ns(metadata) != Some(checkpoint.mtime_ns) {
        return None;
    }
    let start =
        line_start_at_or_after(file, checkpoint.len.saturating_sub(TAIL_WINDOW_BYTES))?;
    let mut handle = file;
    handle.seek(SeekFrom::Start(start)).ok()?;
    let mut anchored = false;
    let verified = verify_observed(
        BufReader::new(handle.take(len - start)),
        &mut |record, end| {
            anchored |= record.seq == checkpoint.last_seq
                && record.hash == checkpoint.last_hash
                && start + end == checkpoint.len;
        },
    )
    .ok()?;
    (anchored && verified.records > 0)
        .then(|| Chain::continuing(verified.last_seq, verified.last_hash))
}

/// The offset of the first line that begins at or after `offset`.
fn line_start_at_or_after(file: &File, offset: u64) -> Option<u64> {
    if offset == 0 {
        return Some(0);
    }
    let mut handle = file;
    handle.seek(SeekFrom::Start(offset - 1)).ok()?;
    let mut bytes = Vec::new();
    handle
        .take(MAX_LINE_BYTES as u64 + 2)
        .read_to_end(&mut bytes)
        .ok()?;
    let newline = bytes.iter().position(|byte| *byte == b'\n')?;
    Some(offset - 1 + newline as u64 + 1)
}

impl AuditSink for FileAuditLog {
    fn append(&mut self, entry: AuditEntry, ts_ms: u64) -> Result<(), AuditError> {
        if self.bytes >= self.limits.max_file_bytes {
            self.rotate(ts_ms)?;
        }
        // Seal on a copy so a failed write does not advance the chain.
        let mut chain = self.chain.clone();
        let record = chain.seal(entry, ts_ms);
        let written = Self::write_line(&mut self.file, &record)?;
        self.chain = chain;
        self.bytes += written;
        Ok(())
    }
}

fn sibling(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path
        .file_name()
        .map(|n| n.to_os_string())
        .unwrap_or_default();
    name.push(suffix);
    path.with_file_name(name)
}

fn rotated_name(path: &Path, first: u64, last: u64) -> PathBuf {
    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let extension = path
        .extension()
        .map(|e| e.to_string_lossy().into_owned())
        .unwrap_or_else(|| "jsonl".into());
    path.with_file_name(format!("{stem}.{first:010}-{last:010}.{extension}"))
}

/// Rotated files of `path`, oldest first.
pub fn rotated_files(path: &Path) -> Vec<PathBuf> {
    let Some(dir) = path.parent() else {
        return Vec::new();
    };
    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let extension = path
        .extension()
        .map(|e| e.to_string_lossy().into_owned())
        .unwrap_or_default();
    let mut found: Vec<(u64, PathBuf)> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            let middle = name
                .strip_prefix(&format!("{stem}."))?
                .strip_suffix(&format!(".{extension}"))?;
            let (first, last) = middle.split_once('-')?;
            let first: u64 = first.parse().ok()?;
            last.parse::<u64>().ok()?;
            Some((first, entry.path()))
        })
        .collect();
    found.sort();
    found.into_iter().map(|(_, path)| path).collect()
}

fn prune_rotated(path: &Path, keep: usize) {
    let files = rotated_files(path);
    for old in files.iter().take(files.len().saturating_sub(keep)) {
        let _ = fs::remove_file(old);
    }
}

/// Finish or undo a rotation that a crash interrupted.
fn recover_interrupted_rotation(path: &Path) -> io::Result<()> {
    let next = sibling(path, ".next");
    if !next.exists() {
        return Ok(());
    }
    if path.exists() {
        // The old file is still active: the new one was never published.
        fs::remove_file(&next)
    } else {
        fs::rename(&next, path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(event: &'static str, command: &str) -> AuditEntry {
        AuditEntry {
            event,
            pane: Some("p-1".into()),
            agent: "codex".into(),
            command: Some(command.into()),
            decision: Some("allow".into()),
            source: Some("rule:git".into()),
            ..AuditEntry::default()
        }
    }

    fn lines(path: &Path) -> Vec<String> {
        fs::read_to_string(path)
            .unwrap()
            .lines()
            .map(str::to_owned)
            .collect()
    }

    #[test]
    fn records_are_chained_and_verify() {
        let mut log = MemoryAuditLog::default();
        for n in 0..5 {
            log.append(entry("tool.requested", &format!("cmd {n}")), n)
                .unwrap();
        }
        assert_eq!(log.records[0].prev, GENESIS);
        assert_eq!(log.records[1].prev, log.records[0].hash);
        let text: String = log
            .records
            .iter()
            .map(|r| serde_json::to_string(r).unwrap() + "\n")
            .collect();
        let verified = verify(text.as_bytes()).unwrap();
        assert_eq!((verified.records, verified.last_seq), (5, 5));
        assert_eq!(verified.first_prev.as_deref(), Some(GENESIS));
    }

    #[test]
    fn every_kind_of_tampering_is_detected() {
        let mut log = MemoryAuditLog::default();
        for n in 0..4 {
            log.append(entry("tool.requested", &format!("cmd {n}")), n)
                .unwrap();
        }
        let render = |records: &[AuditRecord]| -> String {
            records
                .iter()
                .map(|r| serde_json::to_string(r).unwrap() + "\n")
                .collect()
        };
        let mut edited = log.records.clone();
        edited[1].command = Some("something else".into());
        assert!(matches!(
            verify(render(&edited).as_bytes()),
            Err(AuditError::Corrupt { line: 2, .. })
        ));
        let mut removed = log.records.clone();
        removed.remove(1);
        assert!(matches!(
            verify(render(&removed).as_bytes()),
            Err(AuditError::Corrupt { line: 2, .. })
        ));
        let mut swapped = log.records.clone();
        swapped.swap(1, 2);
        assert!(verify(render(&swapped).as_bytes()).is_err());
        let mut forged = log.records.clone();
        forged[2].command = Some("forged".into());
        forged[2].hash = forged[2].compute_hash();
        // Re-sealing the edited record is not enough: the next record still links to the old hash.
        assert!(matches!(
            verify(render(&forged).as_bytes()),
            Err(AuditError::Corrupt { line: 4, .. })
        ));
        assert!(verify(&b"garbage\n"[..]).is_err());
        assert!(verify(&b"\n"[..]).is_err());
        assert!(verify(vec![b'x'; MAX_LINE_BYTES + 10].as_slice()).is_err());
    }

    #[test]
    fn a_file_log_survives_reopening_and_continues_the_chain() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sub").join("audit.jsonl");
        {
            let mut log = FileAuditLog::open(&path, AuditLimits::default()).unwrap();
            log.append(entry("tool.requested", "one"), 1).unwrap();
            log.append(entry("tool.requested", "two"), 2).unwrap();
        }
        {
            let mut log = FileAuditLog::open(&path, AuditLimits::default()).unwrap();
            log.append(entry("tool.requested", "three"), 3).unwrap();
        }
        let verified = verify(BufReader::new(File::open(&path).unwrap())).unwrap();
        assert_eq!((verified.records, verified.last_seq), (3, 3));
    }

    #[test]
    fn a_second_writer_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("audit.jsonl");
        let _first = FileAuditLog::open(&path, AuditLimits::default()).unwrap();
        assert!(matches!(
            FileAuditLog::open(&path, AuditLimits::default()),
            Err(AuditError::Locked)
        ));
    }

    #[test]
    fn a_log_that_is_being_written_can_still_be_read() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("audit.jsonl");
        let mut log = FileAuditLog::open(&path, AuditLimits::default()).unwrap();
        log.append(entry("one", "ls"), 1).unwrap();
        // Windows denies reads of a locked file, so the log itself is not.
        assert_eq!(verify_log(&path).unwrap().records, 1);
        assert_eq!(fs::read_to_string(&path).unwrap().lines().count(), 1);
        drop(log);
        FileAuditLog::open(&path, AuditLimits::default()).unwrap();
    }

    #[test]
    fn a_damaged_log_is_not_appended_to() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("audit.jsonl");
        {
            let mut log = FileAuditLog::open(&path, AuditLimits::default()).unwrap();
            log.append(entry("tool.requested", "one"), 1).unwrap();
            log.append(entry("tool.requested", "two"), 2).unwrap();
        }
        let tampered = fs::read_to_string(&path).unwrap().replacen("one", "ONE", 1);
        fs::write(&path, tampered).unwrap();
        assert!(matches!(
            FileAuditLog::open(&path, AuditLimits::default()),
            Err(AuditError::Corrupt { line: 1, .. })
        ));
    }

    #[test]
    fn rotation_keeps_one_unbroken_chain_across_files() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("audit.jsonl");
        let limits = AuditLimits {
            max_file_bytes: 600,
            keep_rotated: 100,
        };
        let mut log = FileAuditLog::open(&path, limits).unwrap();
        for n in 0..20 {
            log.append(entry("tool.requested", &format!("command number {n}")), n)
                .unwrap();
        }
        drop(log);
        let rotated = rotated_files(&path);
        assert!(rotated.len() >= 2, "expected rotation, found {rotated:?}");
        let mut previous_tail: Option<String> = None;
        for file in rotated.iter().chain(std::iter::once(&path)) {
            let verified = verify(BufReader::new(File::open(file).unwrap())).unwrap();
            if let Some(tail) = &previous_tail {
                assert_eq!(
                    verified.first_prev.as_ref(),
                    Some(tail),
                    "link between files"
                );
            }
            previous_tail = Some(verified.last_hash);
        }
        assert!(lines(&path)[0].contains("\"log.continued\""));
    }

    #[test]
    fn a_whole_rotated_log_verifies_and_a_swapped_file_is_caught() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("audit.jsonl");
        assert_eq!(
            verify_log(&path).unwrap().records,
            0,
            "a missing log is empty"
        );
        let mut log = FileAuditLog::open(
            &path,
            AuditLimits {
                max_file_bytes: 600,
                keep_rotated: 100,
            },
        )
        .unwrap();
        for n in 0..20 {
            log.append(entry("tool.requested", &format!("command number {n}")), n)
                .unwrap();
        }
        drop(log);
        let report = verify_log(&path).unwrap();
        assert!(report.files >= 3 && report.records >= 20, "{report:?}");
        let rotated = rotated_files(&path);
        assert!(rotated.len() >= 4, "{} rotated files", rotated.len());
        fs::remove_file(&rotated[0]).unwrap();
        assert!(
            verify_log(&path).is_ok(),
            "pruning the oldest file keeps the rest valid"
        );
        // A file removed from the middle leaves a gap the chain cannot bridge.
        fs::remove_file(&rotated[2]).unwrap();
        let error = verify_log(&path).unwrap_err().to_string();
        assert!(error.contains("does not continue"), "{error}");
    }

    #[test]
    fn old_rotated_files_are_pruned() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("audit.jsonl");
        let mut log = FileAuditLog::open(
            &path,
            AuditLimits {
                max_file_bytes: 400,
                keep_rotated: 2,
            },
        )
        .unwrap();
        for n in 0..40 {
            log.append(entry("tool.requested", &format!("command number {n}")), n)
                .unwrap();
        }
        assert_eq!(rotated_files(&path).len(), 2);
    }

    #[test]
    fn an_interrupted_rotation_is_recovered_on_open() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("audit.jsonl");
        {
            let mut log = FileAuditLog::open(&path, AuditLimits::default()).unwrap();
            log.append(entry("tool.requested", "one"), 1).unwrap();
        }
        // Crash before the old file moved: the leftover is discarded.
        fs::write(sibling(&path, ".next"), "partial").unwrap();
        assert!(FileAuditLog::open(&path, AuditLimits::default()).is_ok());
        assert!(!sibling(&path, ".next").exists());
        // Crash after the old file moved: the new one becomes active.
        let mut chain = Chain::genesis();
        let record = chain.seal(entry("log.continued", "x"), 1);
        fs::remove_file(&path).unwrap();
        fs::write(
            sibling(&path, ".next"),
            serde_json::to_string(&record).unwrap() + "\n",
        )
        .unwrap();
        let log = FileAuditLog::open(&path, AuditLimits::default()).unwrap();
        assert_eq!(log.chain.next_seq(), 2);
    }

    // -- checkpointed open ----------------------------------------------

    fn full_verifications() -> u32 {
        FULL_VERIFICATIONS.with(std::cell::Cell::get)
    }

    fn big_limits() -> AuditLimits {
        AuditLimits {
            max_file_bytes: u64::MAX,
            keep_rotated: 1,
        }
    }

    /// Open, append `count` records, close cleanly.
    fn session(path: &Path, first: u64, count: u64) {
        let mut log = FileAuditLog::open(path, big_limits()).unwrap();
        for n in first..first + count {
            log.append(entry("tool.requested", &format!("command number {n}")), n)
                .unwrap();
        }
    }

    /// Enough records that the early ones lie outside the verified tail.
    const LONG_RECORDS: u64 = 1_700;

    /// A log long enough that its middle lies outside the verified tail.
    fn long_log(path: &Path) -> u64 {
        session(path, 0, LONG_RECORDS);
        let len = fs::metadata(path).unwrap().len();
        assert!(len > 2 * TAIL_WINDOW_BYTES, "{len} bytes is too short");
        len
    }

    fn damage_early_record(path: &Path, keep_mtime: bool) {
        let before = fs::metadata(path).unwrap().modified().unwrap();
        let text = fs::read_to_string(path).unwrap();
        let damaged = text.replacen("command number 3\"", "command number 4\"", 1);
        assert_eq!(damaged.len(), text.len());
        assert_ne!(damaged, text);
        fs::write(path, damaged).unwrap();
        let mtime = if keep_mtime {
            before
        } else {
            before + std::time::Duration::from_secs(5)
        };
        File::options()
            .write(true)
            .open(path)
            .unwrap()
            .set_modified(mtime)
            .unwrap();
    }

    fn assert_chain_continues(path: &Path) {
        let mut log = FileAuditLog::open(path, big_limits()).unwrap();
        let next = log.chain.next_seq();
        log.append(entry("tool.requested", "after"), 9_999).unwrap();
        drop(log);
        let verified = verify(BufReader::new(File::open(path).unwrap())).unwrap();
        assert_eq!(
            verified.last_seq, next,
            "the chain continued where it ended"
        );
    }

    #[test]
    fn a_clean_close_lets_the_next_open_skip_the_full_verification() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("audit.jsonl");
        let len = long_log(&path);
        let checkpoint =
            read_checkpoint(&path).expect("a clean close saves a checkpoint");
        assert_eq!(checkpoint.len, len);
        assert_eq!(checkpoint.last_seq, LONG_RECORDS);
        let before = full_verifications();
        let log = FileAuditLog::open(&path, big_limits()).unwrap();
        assert_eq!(log.chain.next_seq(), LONG_RECORDS + 1);
        drop(log);
        assert_eq!(full_verifications(), before, "the checkpoint was used");
        assert_chain_continues(&path);
        assert_eq!(full_verifications(), before);
    }

    #[test]
    fn records_added_after_the_checkpoint_are_verified_and_never_skipped() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("audit.jsonl");
        long_log(&path);
        let stale = fs::read(checkpoint_path(&path)).unwrap();
        session(&path, LONG_RECORDS, 40);
        // A crash after the appends leaves the older checkpoint behind.
        fs::write(checkpoint_path(&path), &stale).unwrap();
        let before = full_verifications();
        let log = FileAuditLog::open(&path, big_limits()).unwrap();
        assert_eq!(log.chain.next_seq(), LONG_RECORDS + 41);
        drop(log);
        assert_eq!(
            full_verifications(),
            before,
            "only the new records were read"
        );
        assert_chain_continues(&path);
        // A damaged record among the new ones is caught, with its line number.
        let text = fs::read_to_string(&path).unwrap();
        fs::write(
            &path,
            text.replacen("command number 1720\"", "command number 1721\"", 1),
        )
        .unwrap();
        fs::write(checkpoint_path(&path), &stale).unwrap();
        match FileAuditLog::open(&path, big_limits()) {
            Err(AuditError::Corrupt { line, .. }) => assert_eq!(line, 1721),
            other => panic!("expected corruption, got {other:?}"),
        }
    }

    #[test]
    fn damage_near_the_end_is_always_caught_even_with_the_old_length_and_time() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("audit.jsonl");
        long_log(&path);
        let before = fs::metadata(&path).unwrap().modified().unwrap();
        let text = fs::read_to_string(&path).unwrap();
        let damaged = text.replacen("command number 1699\"", "command number 1698\"", 1);
        assert_ne!(damaged, text);
        fs::write(&path, damaged).unwrap();
        File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(before)
            .unwrap();
        match FileAuditLog::open(&path, big_limits()) {
            Err(AuditError::Corrupt { line, .. }) => assert_eq!(line, LONG_RECORDS),
            other => panic!("expected corruption, got {other:?}"),
        }
    }

    #[test]
    fn an_early_edit_that_changes_the_modification_time_is_caught_on_open() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("audit.jsonl");
        long_log(&path);
        damage_early_record(&path, false);
        let before = full_verifications();
        match FileAuditLog::open(&path, big_limits()) {
            Err(AuditError::Corrupt { line, .. }) => assert!((1..=10).contains(&line)),
            other => panic!("expected corruption, got {other:?}"),
        }
        assert_eq!(full_verifications(), before + 1, "the whole file was read");
    }

    #[test]
    fn the_documented_gap_is_closed_by_the_full_verification_command() {
        // An edit far from the end that keeps the length and the time is the
        // one case an open does not read; `verify_log` always does.
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("audit.jsonl");
        long_log(&path);
        damage_early_record(&path, true);
        assert!(FileAuditLog::open(&path, big_limits()).is_ok());
        let error = verify_log(&path).unwrap_err();
        assert!(matches!(error, AuditError::Corrupt { .. }), "{error}");
    }

    #[test]
    fn a_missing_or_unusable_checkpoint_falls_back_to_the_full_verification() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("audit.jsonl");
        long_log(&path);
        let good = fs::read_to_string(checkpoint_path(&path)).unwrap();
        let value: serde_json::Value = serde_json::from_str(&good).unwrap();
        let altered = |key: &str, new: serde_json::Value| {
            let mut copy = value.clone();
            copy[key] = new;
            copy.to_string()
        };
        let hostile = [
            String::new(),
            "not json".to_owned(),
            "[]".to_owned(),
            "x".repeat(MAX_CHECKPOINT_BYTES as usize + 10),
            good.replace('}', ",\"extra\":1}"),
            altered("v", 2.into()),
            altered("last_seq", 0.into()),
            altered("last_seq", (LONG_RECORDS - 1).into()),
            altered("len", (fs::metadata(&path).unwrap().len() - 1).into()),
            altered("len", (fs::metadata(&path).unwrap().len() + 7).into()),
            altered("last_hash", "ab".into()),
            altered("last_hash", "G".repeat(64).into()),
            altered("last_hash", GENESIS.into()),
        ];
        for (index, text) in hostile.iter().enumerate() {
            fs::write(checkpoint_path(&path), text).unwrap();
            let before = full_verifications();
            let log = FileAuditLog::open(&path, big_limits())
                .unwrap_or_else(|error| panic!("case {index}: {error}"));
            assert_eq!(log.chain.next_seq(), LONG_RECORDS + 1, "case {index}");
            drop(log);
            assert_eq!(full_verifications(), before + 1, "case {index} was trusted");
            assert!(
                read_checkpoint(&path).is_some(),
                "case {index} was repaired"
            );
        }
        fs::remove_file(checkpoint_path(&path)).unwrap();
        let before = full_verifications();
        drop(FileAuditLog::open(&path, big_limits()).unwrap());
        assert_eq!(full_verifications(), before + 1);
        // The checkpoint is a plain sibling that rotation and export ignore.
        assert!(rotated_files(&path).is_empty());
        assert!(!checkpoint_path(&path).as_os_str().is_empty());
    }

    #[test]
    fn a_truncated_log_is_read_in_full() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("audit.jsonl");
        long_log(&path);
        let text = fs::read_to_string(&path).unwrap();
        // Cut at a record boundary: still a valid, shorter chain.
        let kept: String = text
            .lines()
            .take(500)
            .map(|line| format!("{line}\n"))
            .collect();
        fs::write(&path, &kept).unwrap();
        let before = full_verifications();
        let log = FileAuditLog::open(&path, big_limits()).unwrap();
        assert_eq!(log.chain.next_seq(), 501);
        drop(log);
        assert_eq!(full_verifications(), before + 1);
        // Cut in the middle of a record: damaged, not appended to.
        fs::write(&path, &kept[..kept.len() - 30]).unwrap();
        assert!(matches!(
            FileAuditLog::open(&path, big_limits()),
            Err(AuditError::Corrupt { .. })
        ));
    }

    #[test]
    fn a_torn_final_record_is_never_trusted_through_a_checkpoint() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("audit.jsonl");
        long_log(&path);
        let mut file = OpenOptions::new().append(true).open(&path).unwrap();
        file.write_all(b"{\"v\":1,\"seq\":1701,\"ts_ms\":").unwrap();
        drop(file);
        assert!(matches!(
            FileAuditLog::open(&path, big_limits()),
            Err(AuditError::Corrupt { line, .. }) if line == LONG_RECORDS + 1
        ));
    }

    #[test]
    fn many_sessions_of_every_size_keep_the_chain_whole() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("audit.jsonl");
        let mut next = 0;
        let mut sizes = [0u64, 1, 2, 37, 1, 300, 5, 0, 450, 3, 1, 90]
            .into_iter()
            .cycle();
        for round in 0..24 {
            let count = sizes.next().unwrap();
            session(&path, next, count);
            next += count;
            if round % 5 == 4 {
                // Now and then the process died before it could save.
                let _ = fs::remove_file(checkpoint_path(&path));
            }
            let report = verify_log(&path).unwrap();
            assert_eq!(report.records, next, "round {round}");
        }
        let log = FileAuditLog::open(&path, big_limits()).unwrap();
        assert_eq!(log.chain.next_seq(), next + 1);
    }

    #[test]
    fn a_log_that_rotates_gets_a_checkpoint_for_the_new_active_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("audit.jsonl");
        let limits = AuditLimits {
            max_file_bytes: 2_000,
            keep_rotated: 100,
        };
        for round in 0..4 {
            let mut log = FileAuditLog::open(&path, limits).unwrap();
            for n in 0..30 {
                log.append(
                    entry("tool.requested", &format!("round {round} number {n}")),
                    n,
                )
                .unwrap();
            }
        }
        assert!(rotated_files(&path).len() >= 3);
        let report = verify_log(&path).unwrap();
        assert_eq!(report.records, 120 + rotated_files(&path).len() as u64);
        let checkpoint = read_checkpoint(&path).unwrap();
        assert_eq!(checkpoint.len, fs::metadata(&path).unwrap().len());
    }

    #[test]
    fn a_hash_is_the_same_as_hashing_the_cloned_record() {
        let mut log = MemoryAuditLog::default();
        let mut full =
            entry("tool.requested", "quote \" \\ and \u{1F600} and \n newline");
        full.session = Some("s".into());
        full.tool = Some("Bash".into());
        full.paths = vec!["a b".into(), "ü".into()];
        log.append(full, 7).unwrap();
        log.append(
            AuditEntry {
                event: "bare",
                agent: "x".into(),
                ..AuditEntry::default()
            },
            8,
        )
        .unwrap();
        for record in &log.records {
            let mut unsealed = record.clone();
            unsealed.hash.clear();
            let reference = hex(&Sha256::digest(serde_json::to_vec(&unsealed).unwrap()));
            assert_eq!(record.compute_hash(), reference);
            assert_eq!(record.hash, reference);
        }
        assert_eq!(hex(&[0x00, 0x0f, 0xa0, 0xff]), "000fa0ff");
        assert_eq!(hex(&[]), "");
    }
}
