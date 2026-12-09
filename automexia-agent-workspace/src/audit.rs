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
use std::io::{self, BufRead, BufReader, Write};
use std::path::{Path, PathBuf};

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
        let mut unsealed = self.clone();
        unsealed.hash.clear();
        // Serialization of a struct of strings and integers cannot fail.
        let bytes = serde_json::to_vec(&unsealed).unwrap_or_default();
        hex(&Sha256::digest(bytes))
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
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
    let mut expected: Option<(u64, String)> = None;
    let mut verified = Verified {
        records: 0,
        first_prev: None,
        last_seq: 0,
        last_hash: GENESIS.to_owned(),
    };
    for (index, line) in reader.take_lines(MAX_LINE_BYTES).enumerate() {
        let line_no = index as u64 + 1;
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
        BoundedLines { reader: self, max }
    }
}

impl<R: BufRead> TakeLines for R {}

struct BoundedLines<R> {
    reader: R,
    max: usize,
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
/// The file is opened for append and locked, so a second host cannot fork the
/// chain. When it grows past [`AuditLimits::max_file_bytes`] it moves to
/// `<name>.<first>-<last>.jsonl`, and the new file's first record links to the
/// last record of the old one.
#[derive(Debug)]
pub struct FileAuditLog {
    path: PathBuf,
    file: File,
    chain: Chain,
    bytes: u64,
    limits: AuditLimits,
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
        recover_interrupted_rotation(&path)?;
        let file = OpenOptions::new()
            .create(true)
            .append(true)
            .read(true)
            .open(&path)?;
        file.try_lock().map_err(|error| match error {
            fs::TryLockError::WouldBlock => AuditError::Locked,
            fs::TryLockError::Error(error) => AuditError::Io(error),
        })?;
        let bytes = file.metadata()?.len();
        let verified = verify(BufReader::new(&file))?;
        let chain = if verified.records == 0 {
            Chain::genesis()
        } else {
            Chain::continuing(verified.last_seq, verified.last_hash)
        };
        Ok(Self {
            path,
            file,
            chain,
            bytes,
            limits,
        })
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
        next.try_lock().map_err(|_| AuditError::Locked)?;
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
        self.file.unlock().ok();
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
}
