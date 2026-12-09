//! Hand the audit log to other tools.
//!
//! Security and compliance teams keep evidence somewhere other than a laptop.
//! [`export`] streams the log, rotated files first, after checking that the
//! hash chain is intact, and writes it as the records themselves (JSON lines,
//! byte for byte, so the receiver can verify the chain again) or as CSV for a
//! spreadsheet.
//!
//! The export stops at the last record that was verified, so records appended
//! by a running board while the export runs cannot sneak in unchecked. A
//! filtered export is a subset: it cannot be re-verified as a chain, and the
//! [`ExportSummary`] says so.

use std::fmt;
use std::fs::File;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};

use crate::audit::{rotated_files, verify_log, AuditError, AuditRecord};

/// The longest log line the export reads, matching the log's own bound.
const MAX_LINE_BYTES: usize = 32 * 1024;

/// How records are written.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Format {
    /// The log's own lines. Lossless and verifiable.
    Jsonl,
    /// Flat columns for a spreadsheet. Cells that a spreadsheet could read as
    /// a formula get a leading apostrophe.
    Csv,
}

/// Which records to keep. Empty fields keep everything.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Filter {
    /// Keep records at or after this time, in unix milliseconds.
    pub since_ms: Option<u64>,
    /// Keep records before this time, in unix milliseconds.
    pub until_ms: Option<u64>,
    pub agent: Option<String>,
    pub decision: Option<String>,
    pub event: Option<String>,
    pub pane: Option<String>,
}

impl Filter {
    pub fn is_empty(&self) -> bool {
        *self == Filter::default()
    }

    pub fn matches(&self, record: &AuditRecord) -> bool {
        self.since_ms.is_none_or(|since| record.ts_ms >= since)
            && self.until_ms.is_none_or(|until| record.ts_ms < until)
            && self.agent.as_deref().is_none_or(|v| record.agent == v)
            && self
                .decision
                .as_deref()
                .is_none_or(|v| record.decision.as_deref() == Some(v))
            && self.event.as_deref().is_none_or(|v| record.event == v)
            && self
                .pane
                .as_deref()
                .is_none_or(|v| record.pane.as_deref() == Some(v))
    }
}

/// What an export wrote.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ExportSummary {
    /// Records read from the log.
    pub scanned: u64,
    /// Records written.
    pub exported: u64,
    pub first_ts_ms: Option<u64>,
    pub last_ts_ms: Option<u64>,
    /// The hash at which the verified chain ends, when the log was verified.
    pub chain_end: Option<String>,
    /// Whether the log was checked before it was exported.
    pub verified: bool,
    /// `true` when every record of the log was written, so the output is the
    /// chain itself and can be verified again.
    pub complete: bool,
}

#[derive(Debug)]
pub enum ExportError {
    /// The log failed verification. Nothing was written.
    Audit(AuditError),
    /// A line of the log could not be read as a record (only without
    /// verification, which would have reported it first).
    Corrupt {
        file: String,
        line: u64,
        reason: String,
    },
    /// The log could not be read.
    Read(io::Error),
    /// The destination refused the output.
    Write(io::Error),
}

impl fmt::Display for ExportError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ExportError::Audit(error) => write!(formatter, "{error}"),
            ExportError::Corrupt { file, line, reason } => {
                write!(formatter, "{file}, line {line}: {reason}")
            }
            ExportError::Read(error) => {
                write!(formatter, "cannot read the audit log: {error}")
            }
            ExportError::Write(error) => {
                write!(formatter, "cannot write the export: {error}")
            }
        }
    }
}

impl std::error::Error for ExportError {}

/// Every file of the log, oldest first.
fn log_files(path: &Path) -> Vec<PathBuf> {
    let mut files = rotated_files(path);
    if path.exists() {
        files.push(path.to_owned());
    }
    files
}

/// Read one line of at most [`MAX_LINE_BYTES`]. Returns `false` at the end.
fn read_line(reader: &mut impl BufRead, line: &mut Vec<u8>) -> io::Result<bool> {
    line.clear();
    let read = reader
        .by_ref()
        .take(MAX_LINE_BYTES as u64 + 1)
        .read_until(b'\n', line)?;
    if read == 0 {
        return Ok(false);
    }
    if line.len() > MAX_LINE_BYTES {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "line too long"));
    }
    if line.last() == Some(&b'\n') {
        line.pop();
        if line.last() == Some(&b'\r') {
            line.pop();
        }
    }
    Ok(true)
}

/// Write the log at `path` to `out`.
///
/// With `verify`, the whole chain is checked first and nothing is written if
/// it is broken. Without it the records are exported as found, which is for
/// examining a damaged log.
pub fn export(
    path: &Path,
    filter: &Filter,
    format: Format,
    verify: bool,
    out: &mut impl Write,
) -> Result<ExportSummary, ExportError> {
    let report = if verify {
        Some(verify_log(path).map_err(ExportError::Audit)?)
    } else {
        None
    };
    let stop_at = report
        .as_ref()
        .filter(|report| report.records > 0)
        .map(|report| report.last_hash.as_str());
    let mut summary = stream(path, filter, format, stop_at, out)?;
    summary.chain_end = report.as_ref().map(|report| report.last_hash.clone());
    summary.verified = verify;
    Ok(summary)
}

/// Write the records of the log, ending after the record whose hash is
/// `stop_at` when given.
fn stream(
    path: &Path,
    filter: &Filter,
    format: Format,
    stop_at: Option<&str>,
    out: &mut impl Write,
) -> Result<ExportSummary, ExportError> {
    let mut summary = ExportSummary {
        scanned: 0,
        exported: 0,
        first_ts_ms: None,
        last_ts_ms: None,
        chain_end: None,
        verified: false,
        complete: false,
    };
    let write = |result: io::Result<()>| result.map_err(ExportError::Write);
    if format == Format::Csv {
        write(out.write_all(CSV_HEADER.as_bytes()))?;
    }
    let mut line = Vec::new();
    'files: for file in log_files(path) {
        let name = file
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let mut reader = BufReader::new(File::open(&file).map_err(ExportError::Read)?);
        let mut number = 0u64;
        loop {
            number += 1;
            match read_line(&mut reader, &mut line) {
                Ok(true) => {}
                Ok(false) => break,
                Err(error) => {
                    return Err(ExportError::Corrupt {
                        file: name,
                        line: number,
                        reason: error.to_string(),
                    })
                }
            }
            if line.is_empty() {
                continue;
            }
            let record: AuditRecord =
                serde_json::from_slice(&line).map_err(|error| ExportError::Corrupt {
                    file: name.clone(),
                    line: number,
                    reason: error.to_string(),
                })?;
            summary.scanned += 1;
            if filter.matches(&record) {
                match format {
                    Format::Jsonl => {
                        write(out.write_all(&line))?;
                        write(out.write_all(b"\n"))?;
                    }
                    Format::Csv => write(out.write_all(csv_row(&record).as_bytes()))?,
                }
                summary.exported += 1;
                summary.first_ts_ms.get_or_insert(record.ts_ms);
                summary.last_ts_ms = Some(record.ts_ms);
            }
            if stop_at == Some(record.hash.as_str()) {
                break 'files;
            }
        }
    }
    write(out.flush())?;
    summary.complete = summary.exported == summary.scanned && filter.is_empty();
    Ok(summary)
}

// ---------------------------------------------------------------------------
// CSV
// ---------------------------------------------------------------------------

const CSV_HEADER: &str =
    "seq,ts_ms,time_utc,event,agent,pane,session,tool,decision,source,command,paths,hash\n";

fn csv_cell(text: &str) -> String {
    let mut value = text.to_owned();
    if value
        .chars()
        .next()
        .is_some_and(|first| matches!(first, '=' | '+' | '-' | '@' | '\t' | '\r'))
    {
        value.insert(0, '\'');
    }
    if value.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", value.replace('"', "\"\""))
    } else {
        value
    }
}

fn csv_row(record: &AuditRecord) -> String {
    let optional =
        |value: &Option<String>| value.as_deref().unwrap_or_default().to_owned();
    let cells = [
        record.seq.to_string(),
        record.ts_ms.to_string(),
        format_time(record.ts_ms),
        record.event.clone(),
        record.agent.clone(),
        optional(&record.pane),
        optional(&record.session),
        optional(&record.tool),
        optional(&record.decision),
        optional(&record.source),
        optional(&record.command),
        record.paths.join(" | "),
        record.hash.clone(),
    ];
    let mut row = cells
        .iter()
        .map(|c| csv_cell(c))
        .collect::<Vec<_>>()
        .join(",");
    row.push('\n');
    row
}

// ---------------------------------------------------------------------------
// Time
// ---------------------------------------------------------------------------

/// Days since 1970-01-01 of a civil date (proleptic Gregorian).
fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = if year >= 0 { year } else { year - 399 } / 400;
    let yoe = (year - era * 400) as u64;
    let shifted = if month > 2 { month - 3 } else { month + 9 } as u64;
    let doy = (153 * shifted + 2) / 5 + day as u64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe as i64 - 719_468
}

/// The civil date of a day count since 1970-01-01.
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let year = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if month <= 2 { year + 1 } else { year }, month, day)
}

fn days_in_month(year: i64, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        _ if (year % 4 == 0 && year % 100 != 0) || year % 400 == 0 => 29,
        _ => 28,
    }
}

/// `2026-12-08T10:30:00.123Z` for a unix time in milliseconds.
pub fn format_time(ms: u64) -> String {
    let seconds = (ms / 1000) as i64;
    let (year, month, day) = civil_from_days(seconds.div_euclid(86_400));
    let of_day = seconds.rem_euclid(86_400);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{:03}Z",
        of_day / 3600,
        of_day % 3600 / 60,
        of_day % 60,
        ms % 1000
    )
}

/// A time the person typed, as unix milliseconds.
///
/// Accepted: a whole number (unix milliseconds, as the log stores them),
/// `YYYY-MM-DD` (midnight UTC), and `YYYY-MM-DDTHH:MM[:SS[.fff]]` followed by
/// `Z` or an offset such as `+02:00`.
pub fn parse_time(text: &str) -> Result<u64, String> {
    let text = text.trim();
    let bad = || {
        format!(
            "`{text}` is not a time; use YYYY-MM-DD, YYYY-MM-DDTHH:MM:SSZ or unix milliseconds"
        )
    };
    if text.is_empty() || !text.is_ascii() {
        return Err(bad());
    }
    if text.bytes().all(|b| b.is_ascii_digit()) {
        return text.parse::<u64>().map_err(|_| bad());
    }
    let (date, rest) = match text.split_once(['T', 't', ' ']) {
        Some((date, rest)) => (date, Some(rest)),
        None => (text, None),
    };
    let mut parts = date.split('-');
    let number = |part: Option<&str>, digits: usize| -> Result<u32, String> {
        let part = part.ok_or_else(bad)?;
        if part.len() != digits || !part.bytes().all(|b| b.is_ascii_digit()) {
            return Err(bad());
        }
        part.parse().map_err(|_| bad())
    };
    let year = number(parts.next(), 4)? as i64;
    let month = number(parts.next(), 2)?;
    let day = number(parts.next(), 2)?;
    if parts.next().is_some()
        || !(1970..=9999).contains(&year)
        || !(1..=12).contains(&month)
        || day == 0
        || day > days_in_month(year, month)
    {
        return Err(bad());
    }
    let mut seconds = days_from_civil(year, month, day) * 86_400;
    let mut millis = 0i64;
    if let Some(rest) = rest {
        let (clock, offset) = match rest.find(['Z', 'z', '+', '-']) {
            Some(at) => (&rest[..at], &rest[at..]),
            None => (rest, "Z"),
        };
        let (clock, fraction) = match clock.split_once('.') {
            Some((clock, fraction)) => (clock, Some(fraction)),
            None => (clock, None),
        };
        let mut fields = clock.split(':');
        let hour = number(fields.next(), 2)?;
        let minute = number(fields.next(), 2)?;
        let second = match fields.next() {
            Some(field) => number(Some(field), 2)?,
            None => 0,
        };
        if fields.next().is_some() || hour > 23 || minute > 59 || second > 59 {
            return Err(bad());
        }
        if let Some(fraction) = fraction {
            if fraction.is_empty()
                || fraction.len() > 9
                || !fraction.bytes().all(|b| b.is_ascii_digit())
            {
                return Err(bad());
            }
            let padded = format!("{fraction:0<3}");
            millis = padded[..3].parse().map_err(|_| bad())?;
        }
        seconds += (hour * 3600 + minute * 60 + second) as i64;
        seconds -= match offset {
            "Z" | "z" => 0,
            signed => {
                let sign = if signed.starts_with('-') { -1 } else { 1 };
                let body = &signed[1..];
                let (hours, minutes) = body.split_once(':').ok_or_else(bad)?;
                let hours = number(Some(hours), 2)?;
                let minutes = number(Some(minutes), 2)?;
                if hours > 23 || minutes > 59 {
                    return Err(bad());
                }
                sign * (hours * 3600 + minutes * 60) as i64
            }
        };
    }
    let total = seconds
        .checked_mul(1000)
        .and_then(|ms| ms.checked_add(millis))
        .ok_or_else(bad)?;
    u64::try_from(total).map_err(|_| bad())
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use crate::audit::{AuditEntry, AuditLimits, AuditSink, FileAuditLog};

    fn entry(agent: &str, decision: &str, command: &str) -> AuditEntry {
        AuditEntry {
            event: "decision",
            pane: Some("p-1".into()),
            agent: agent.into(),
            session: Some("s1".into()),
            tool: Some("Bash".into()),
            command: Some(command.into()),
            paths: vec!["a/b".into()],
            decision: Some(decision.into()),
            source: Some("rule".into()),
        }
    }

    /// A log of `count` records across several files.
    fn log(dir: &Path, count: u64, max_file_bytes: u64) -> PathBuf {
        let path = dir.join("audit").join("audit.jsonl");
        let mut log = FileAuditLog::open(
            &path,
            AuditLimits {
                max_file_bytes,
                keep_rotated: 50,
            },
        )
        .unwrap();
        for index in 0..count {
            let agent = if index % 2 == 0 {
                "claude-code"
            } else {
                "codex"
            };
            let decision = if index % 3 == 0 { "deny" } else { "allow" };
            log.append(
                entry(agent, decision, &format!("make step-{index}")),
                1_000 + index * 1_000,
            )
            .unwrap();
        }
        path
    }

    fn run(
        path: &Path,
        filter: &Filter,
        format: Format,
        verify: bool,
    ) -> (Result<ExportSummary, ExportError>, String) {
        let mut out = Vec::new();
        let result = export(path, filter, format, verify, &mut out);
        (result, String::from_utf8(out).unwrap())
    }

    #[test]
    fn everything_is_exported_in_order_across_rotated_files() {
        let dir = tempfile::tempdir().unwrap();
        let path = log(dir.path(), 40, 2_000);
        assert!(!rotated_files(&path).is_empty());
        // Each rotation adds a `log.continued` record to the new file.
        let total = verify_log(&path).unwrap().records;
        assert!(total > 40);
        let (summary, text) = run(&path, &Filter::default(), Format::Jsonl, true);
        let summary = summary.unwrap();
        assert_eq!((summary.scanned, summary.exported), (total, total));
        assert!(summary.complete && summary.verified);
        let seqs: Vec<u64> = text
            .lines()
            .map(|l| serde_json::from_str::<AuditRecord>(l).unwrap().seq)
            .collect();
        assert_eq!(seqs, (1..=total).collect::<Vec<_>>());
    }

    #[test]
    fn the_export_is_the_log_byte_for_byte_and_verifies_again() {
        let dir = tempfile::tempdir().unwrap();
        let path = log(dir.path(), 25, 1_500);
        let (_, text) = run(&path, &Filter::default(), Format::Jsonl, true);
        let copy = dir.path().join("copy").join("audit.jsonl");
        fs_write(&copy, &text);
        let report = verify_log(&copy).unwrap();
        let original = verify_log(&path).unwrap();
        assert_eq!(report.records, original.records);
        assert_eq!(report.last_hash, original.last_hash);
    }

    fn fs_write(path: &Path, text: &str) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    #[test]
    fn filters_pick_records_and_say_the_result_is_a_subset() {
        let dir = tempfile::tempdir().unwrap();
        let path = log(dir.path(), 30, 100_000);
        let filter = Filter {
            agent: Some("codex".into()),
            decision: Some("deny".into()),
            ..Filter::default()
        };
        let (summary, text) = run(&path, &filter, Format::Jsonl, true);
        let summary = summary.unwrap();
        // Odd indexes are codex, multiples of three are deny: 3, 9, 15, 21, 27.
        assert_eq!(summary.exported, 5);
        assert!(!summary.complete);
        assert_eq!(text.lines().count(), 5);
        for line in text.lines() {
            let record: AuditRecord = serde_json::from_str(line).unwrap();
            assert_eq!(
                (record.agent.as_str(), record.decision.as_deref()),
                ("codex", Some("deny"))
            );
        }
    }

    #[test]
    fn time_windows_are_half_open() {
        let dir = tempfile::tempdir().unwrap();
        let path = log(dir.path(), 10, 100_000);
        // Records are at 1000, 2000, ... 10000 ms.
        let filter = Filter {
            since_ms: Some(3_000),
            until_ms: Some(6_000),
            ..Filter::default()
        };
        let (summary, _) = run(&path, &filter, Format::Jsonl, true);
        let summary = summary.unwrap();
        assert_eq!(summary.exported, 3);
        assert_eq!(
            (summary.first_ts_ms, summary.last_ts_ms),
            (Some(3_000), Some(5_000))
        );
    }

    #[test]
    fn a_tampered_log_is_not_exported() {
        let dir = tempfile::tempdir().unwrap();
        let path = log(dir.path(), 5, 100_000);
        let text = std::fs::read_to_string(&path).unwrap();
        std::fs::write(&path, text.replace("make step-2", "make step-9")).unwrap();
        let (result, output) = run(&path, &Filter::default(), Format::Jsonl, true);
        assert!(matches!(result, Err(ExportError::Audit(_))));
        assert!(output.is_empty());
    }

    #[test]
    fn a_damaged_log_can_still_be_read_without_verification() {
        let dir = tempfile::tempdir().unwrap();
        let path = log(dir.path(), 5, 100_000);
        let text = std::fs::read_to_string(&path).unwrap();
        std::fs::write(&path, text.replace("make step-2", "make step-9")).unwrap();
        let (summary, output) = run(&path, &Filter::default(), Format::Jsonl, false);
        let summary = summary.unwrap();
        assert!(!summary.verified && summary.chain_end.is_none());
        assert_eq!(output.lines().count(), 5);
        assert!(output.contains("make step-9"));
    }

    #[test]
    fn unreadable_lines_are_reported_with_their_place() {
        let dir = tempfile::tempdir().unwrap();
        let path = log(dir.path(), 2, 100_000);
        let mut text = std::fs::read_to_string(&path).unwrap();
        text.push_str("not json\n");
        std::fs::write(&path, text).unwrap();
        let (result, _) = run(&path, &Filter::default(), Format::Jsonl, false);
        match result {
            Err(ExportError::Corrupt { line, file, .. }) => {
                assert_eq!((line, file.as_str()), (3, "audit.jsonl"));
            }
            other => panic!("{other:?}"),
        }
        let giant = "x".repeat(MAX_LINE_BYTES + 10);
        std::fs::write(&path, format!("{giant}\n")).unwrap();
        let (result, _) = run(&path, &Filter::default(), Format::Jsonl, false);
        assert!(matches!(result, Err(ExportError::Corrupt { .. })));
    }

    #[test]
    fn a_missing_or_empty_log_exports_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("none").join("audit.jsonl");
        let (summary, text) = run(&path, &Filter::default(), Format::Jsonl, true);
        let summary = summary.unwrap();
        assert_eq!((summary.scanned, summary.exported), (0, 0));
        assert!(text.is_empty());
        let (_, csv) = run(&path, &Filter::default(), Format::Csv, true);
        assert_eq!(csv, CSV_HEADER);
    }

    #[test]
    fn records_appended_after_verification_are_left_out() {
        let dir = tempfile::tempdir().unwrap();
        let path = log(dir.path(), 6, 100_000);
        let verified = verify_log(&path).unwrap();
        let mut writer = FileAuditLog::open(&path, AuditLimits::default()).unwrap();
        writer
            .append(entry("codex", "allow", "late"), 99_000)
            .unwrap();
        drop(writer);
        // Streaming up to the earlier tail leaves the late record out.
        let mut out = Vec::new();
        let summary = stream(
            &path,
            &Filter::default(),
            Format::Jsonl,
            Some(&verified.last_hash),
            &mut out,
        )
        .unwrap();
        assert_eq!(summary.exported, verified.records);
        assert!(!String::from_utf8(out).unwrap().contains("late"));
        // A fresh export verifies again and includes it.
        let (summary, text) = run(&path, &Filter::default(), Format::Jsonl, true);
        assert_eq!(summary.unwrap().exported, verified.records + 1);
        assert!(text.contains("late"));
    }

    #[test]
    fn csv_has_a_header_flat_rows_and_safe_cells() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("audit.jsonl");
        let mut log = FileAuditLog::open(&path, AuditLimits::default()).unwrap();
        log.append(
            entry("codex", "deny", "=HYPERLINK(\"x\")"),
            1_700_000_000_123,
        )
        .unwrap();
        log.append(entry("codex", "allow", "echo a,b"), 1_700_000_001_000)
            .unwrap();
        drop(log);
        let (summary, csv) = run(&path, &Filter::default(), Format::Csv, true);
        summary.unwrap();
        let lines: Vec<&str> = csv.lines().collect();
        assert_eq!(lines[0], CSV_HEADER.trim_end());
        assert!(lines[1].contains("2023-11-14T22:13:20.123Z"));
        assert!(lines[1].contains("\"'=HYPERLINK(\"\"x\"\")\""));
        assert!(lines[2].contains("\"echo a,b\""));
    }

    #[test]
    fn csv_cells_neutralize_every_formula_prefix() {
        for first in ['=', '+', '-', '@', '\t', '\r'] {
            let cell = csv_cell(&format!("{first}cmd"));
            assert!(
                cell.starts_with('\'') || cell.starts_with("\"'"),
                "{first:?} -> {cell}"
            );
        }
        assert_eq!(csv_cell("plain"), "plain");
        assert_eq!(csv_cell(""), "");
        assert_eq!(csv_cell("a\"b"), "\"a\"\"b\"");
        assert_eq!(csv_cell("two\nlines"), "\"two\nlines\"");
    }

    #[test]
    fn times_are_formatted_and_parsed() {
        assert_eq!(format_time(0), "1970-01-01T00:00:00.000Z");
        assert_eq!(format_time(1_700_000_000_123), "2023-11-14T22:13:20.123Z");
        assert_eq!(parse_time("1970-01-01").unwrap(), 0);
        assert_eq!(
            parse_time("2023-11-14T22:13:20.123Z").unwrap(),
            1_700_000_000_123
        );
        assert_eq!(
            parse_time("2023-11-14T22:13:20Z").unwrap(),
            1_700_000_000_000
        );
        assert_eq!(parse_time("2023-11-14T22:13Z").unwrap(), 1_699_999_980_000);
        assert_eq!(
            parse_time("2023-11-15T00:13:20+02:00").unwrap(),
            1_700_000_000_000
        );
        assert_eq!(
            parse_time("2023-11-14T17:13:20-05:00").unwrap(),
            1_700_000_000_000
        );
        assert_eq!(
            parse_time("2023-11-14 22:13:20Z").unwrap(),
            1_700_000_000_000
        );
        assert_eq!(
            parse_time("2023-11-14T22:13:20").unwrap(),
            1_700_000_000_000
        );
        assert_eq!(parse_time("  1700000000000 ").unwrap(), 1_700_000_000_000);
        assert_eq!(parse_time("2024-02-29").unwrap(), 1_709_164_800_000);
    }

    #[test]
    fn bad_times_are_refused_with_a_hint() {
        for bad in [
            "",
            "yesterday",
            "2023-13-01",
            "2023-02-29",
            "2023-00-10",
            "2023-11-31",
            "2023-11-14T25:00:00Z",
            "2023-11-14T22:61:00Z",
            "2023-11-14T22:13:61Z",
            "2023-11-14T22:13:20.Z",
            "2023-11-14T22:13:20+2",
            "1969-12-31",
            "10000-01-01",
            "2023-11-14T22:13:20+24:00",
            "２０２３-11-14",
            "2023/11/14",
            "-5",
            "99999999999999999999999",
        ] {
            let error = parse_time(bad).unwrap_err();
            assert!(error.contains("YYYY-MM-DD"), "{bad}: {error}");
        }
    }

    proptest! {
        #[test]
        fn civil_dates_round_trip(days in -200_000i64..3_000_000) {
            let (y, m, d) = civil_from_days(days);
            prop_assert_eq!(days_from_civil(y, m, d), days);
            prop_assert!(d >= 1 && d <= days_in_month(y, m));
        }

        #[test]
        fn formatted_times_parse_back(ms in 0u64..253_402_300_799_999) {
            let text = format_time(ms);
            prop_assert_eq!(parse_time(&text).unwrap(), ms);
        }

        #[test]
        fn parse_time_never_panics(text in "\\PC{0,40}") {
            let _ = parse_time(&text);
        }

        #[test]
        fn csv_cells_never_start_with_a_formula_character(text in "\\PC{0,30}") {
            let cell = csv_cell(&text);
            let inner = cell.strip_prefix('"').unwrap_or(&cell);
            prop_assert!(!inner.starts_with(['=', '+', '-', '@']));
        }
    }
}
