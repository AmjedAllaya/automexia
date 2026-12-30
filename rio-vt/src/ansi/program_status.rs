//! OSC 7501, the program status protocol.
//!
//! A program says whether it is idle, working, waiting for the user, finished
//! or failed, and the host shows it. Specification:
//! <https://www.superlogical.com/rex/docs/build/program-status>
//!
//! Reports are untrusted terminal output. Every field is bounded, a report that
//! breaks a limit is discarded whole, and the only bytes written back are the
//! fixed answer to the support query.

/// The answer to `OSC 7501 ; ?`, without the introducer and the terminator.
pub const SUPPORT_REPLY: &str =
    "7501;?:states=idle,working,done,blocked,error:kinds=permission,question,auth";

/// The longest accepted sequence, introducer and terminator included.
pub const MAX_SEQUENCE_BYTES: usize = 4096;
/// The most records one terminal keeps; the least recently updated goes first.
pub const MAX_RECORDS: usize = 64;

/// `ESC ]`, `7501;` and a two-byte string terminator.
const FRAMING_BYTES: usize = 9;
const MAX_KEY_BYTES: usize = 16;
const MAX_MESSAGE_ENCODED_BYTES: usize = 2732;
const MAX_MESSAGE_BYTES: usize = 2048;
const MAX_TITLE_ENCODED_BYTES: usize = 256;
const MAX_TITLE_BYTES: usize = 192;
const MAX_APP_BYTES: usize = 32;
const MAX_ID_BYTES: usize = 128;
const MAX_ID_SEGMENT_BYTES: usize = 32;
const MAX_ID_DEPTH: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProgramState {
    Idle,
    Working,
    Done,
    Blocked,
    Error,
}

/// What a blocked program waits for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlockedKind {
    Permission,
    Question,
    Auth,
}

/// One accepted report. It replaces the record with the same `id` whole.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProgramReport {
    /// Path of the record; empty for the root record.
    pub id: String,
    pub state: ProgramState,
    pub kind: Option<BlockedKind>,
    /// Percentage, only for working and blocked records.
    pub progress: Option<u8>,
    pub app: Option<String>,
    pub title: Option<String>,
    pub message: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProgramStatusRequest {
    /// Does the terminal support the protocol?
    Query,
    /// Remove the record `id` and everything below it; every record when empty.
    Clear {
        id: String,
    },
    Report(ProgramReport),
}

/// What one terminal shows for the programs that reported to it: the record
/// that matters most, with the `app` it inherits.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProgramStatus {
    pub state: ProgramState,
    pub kind: Option<BlockedKind>,
    pub progress: Option<u8>,
    pub app: Option<String>,
    pub title: Option<String>,
    pub message: Option<String>,
    /// The user has looked at this finished or failed record. Always false for
    /// the other states.
    pub seen: bool,
    /// Grows each time a record changes, so a host can tell a new result from
    /// one it already announced.
    pub revision: u64,
}

/// Blocked, then an unnoticed failure, then working, then an unnoticed result.
/// What the user has already seen comes after.
fn urgency(state: ProgramState, seen: bool) -> u8 {
    match state {
        ProgramState::Blocked => 5,
        ProgramState::Error if !seen => 4,
        ProgramState::Working => 3,
        ProgramState::Done if !seen => 2,
        ProgramState::Error | ProgramState::Done => 1,
        ProgramState::Idle => 0,
    }
}

impl ProgramStatus {
    /// Orders statuses when several share one place, such as a tab of panes.
    pub fn urgency(&self) -> u8 {
        urgency(self.state, self.seen)
    }

    /// The program cannot go on without the user, or failed unnoticed.
    pub fn needs_user(&self) -> bool {
        match self.state {
            ProgramState::Blocked => true,
            ProgramState::Error => !self.seen,
            _ => false,
        }
    }
}

/// Parse the parameters of `OSC 7501`, split at `;` with the number first.
pub fn parse(params: &[&[u8]]) -> Option<ProgramStatusRequest> {
    let parts = params.get(1..).filter(|parts| !parts.is_empty())?;
    // `;` is not part of the protocol, so a pair that holds one is malformed;
    // joining keeps the pairs around it.
    let length = parts.iter().map(|part| part.len() + 1).sum::<usize>() - 1;
    if length + FRAMING_BYTES > MAX_SEQUENCE_BYTES {
        return None;
    }
    let payload = parts.join(&b';');
    if payload.as_slice() == b"?" {
        return Some(ProgramStatusRequest::Query);
    }
    parse_pairs(&payload)
}

#[derive(Default)]
struct Pairs<'a> {
    state: Option<&'a str>,
    id: Option<&'a str>,
    kind: Option<&'a str>,
    progress: Option<&'a str>,
    app: Option<&'a str>,
    title: Option<&'a str>,
    message: Option<&'a str>,
}

/// Collect the known keys. A repeated key keeps its last value, a malformed
/// pair is skipped, and an unknown key is ignored.
fn split_pairs(payload: &[u8]) -> Option<Pairs<'_>> {
    let mut pairs = Pairs::default();
    for pair in payload.split(|byte| *byte == b':') {
        let Some(equals) = pair.iter().position(|byte| *byte == b'=') else {
            continue;
        };
        let key = pair[..equals].trim_ascii();
        let value = pair[equals + 1..].trim_ascii();
        if key.len() > MAX_KEY_BYTES {
            return None;
        }
        if key.is_empty()
            || !key.iter().all(u8::is_ascii_lowercase)
            || !value.iter().all(|byte| is_value_byte(*byte))
        {
            continue;
        }
        let Ok(value) = std::str::from_utf8(value) else {
            continue;
        };
        match key {
            b"state" => pairs.state = Some(value),
            b"id" => pairs.id = Some(value),
            b"kind" => pairs.kind = Some(value),
            b"progress" => pairs.progress = Some(value),
            b"app" => pairs.app = Some(value),
            b"title" => pairs.title = Some(value),
            b"msg" => pairs.message = Some(value),
            _ => {}
        }
    }
    Some(pairs)
}

fn is_value_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || b"_.,+/=-".contains(&byte)
}

fn is_id_segment(segment: &str) -> bool {
    !segment.is_empty()
        && segment.len() <= MAX_ID_SEGMENT_BYTES
        && segment
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"_.+-".contains(&byte))
}

fn is_id(id: &str) -> bool {
    id.len() <= MAX_ID_BYTES
        && id.split('/').count() <= MAX_ID_DEPTH
        && id.split('/').all(is_id_segment)
}

fn parse_pairs(payload: &[u8]) -> Option<ProgramStatusRequest> {
    let pairs = split_pairs(payload)?;
    let state = pairs.state?;
    let id = match pairs.id {
        // A bad id must not fall back to the root record.
        Some(id) if !is_id(id) => return None,
        id => id.unwrap_or_default().to_owned(),
    };
    let state = match state {
        "clear" => return Some(ProgramStatusRequest::Clear { id }),
        "idle" => ProgramState::Idle,
        "working" => ProgramState::Working,
        "done" => ProgramState::Done,
        "blocked" => ProgramState::Blocked,
        "error" => ProgramState::Error,
        _ => return None,
    };
    let kind = match pairs.kind.filter(|_| state == ProgramState::Blocked) {
        Some("permission") => Some(BlockedKind::Permission),
        Some("question") => Some(BlockedKind::Question),
        Some("auth") => Some(BlockedKind::Auth),
        _ => None,
    };
    let progress = pairs
        .progress
        .filter(|_| matches!(state, ProgramState::Working | ProgramState::Blocked))
        .filter(|value| value.bytes().all(|byte| byte.is_ascii_digit()))
        .and_then(|value| value.parse::<u8>().ok())
        .filter(|value| *value <= 100);
    let app = match pairs.app {
        Some(app) if app.len() > MAX_APP_BYTES => return None,
        app => app.filter(|app| is_id_segment(app)).map(str::to_owned),
    };
    let title = match pairs.title {
        Some(text) => decode_text(text, MAX_TITLE_ENCODED_BYTES, MAX_TITLE_BYTES)?,
        None => None,
    };
    let message = match pairs.message {
        Some(text) => decode_text(text, MAX_MESSAGE_ENCODED_BYTES, MAX_MESSAGE_BYTES)?,
        None => None,
    };
    Some(ProgramStatusRequest::Report(ProgramReport {
        id,
        state,
        kind,
        progress,
        app,
        title,
        message,
    }))
}

/// Base64 UTF-8 without control characters. The outer `None` discards the
/// report; the inner one is an empty text.
fn decode_text(
    encoded: &str,
    max_encoded: usize,
    max_decoded: usize,
) -> Option<Option<String>> {
    // Checked before decoding, so the program does not choose the allocation.
    if encoded.len() > max_encoded {
        return None;
    }
    let decoded = crate::simd_base64::decode(encoded.as_bytes())?;
    if decoded.len() > max_decoded {
        return None;
    }
    let text = String::from_utf8(decoded).ok()?;
    if text.chars().any(char::is_control) {
        return None;
    }
    Some((!text.is_empty()).then_some(text))
}

#[derive(Debug)]
struct Record {
    report: ProgramReport,
    revision: u64,
    seen: bool,
}

/// The status records of one terminal, least recently updated first.
#[derive(Debug, Default)]
pub struct ProgramStatusRecords {
    records: Vec<Record>,
    revision: u64,
}

/// Whether `id` is `parent` or lies below it.
fn is_within(id: &str, parent: &str) -> bool {
    id.strip_prefix(parent)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

impl ProgramStatusRecords {
    pub fn is_empty(&self) -> bool {
        self.records.is_empty()
    }

    /// Apply a report or a clear. True when what is shown may have changed.
    pub fn apply(&mut self, request: ProgramStatusRequest) -> bool {
        match request {
            ProgramStatusRequest::Query => false,
            ProgramStatusRequest::Clear { id } => {
                self.retain(|record| !id.is_empty() && !is_within(&record.report.id, &id))
            }
            ProgramStatusRequest::Report(report) => self.report(report),
        }
    }

    fn report(&mut self, report: ProgramReport) -> bool {
        let position = self
            .records
            .iter()
            .position(|record| record.report.id == report.id);
        let mut record = match position {
            Some(position) => self.records.remove(position),
            None => {
                if self.records.len() >= MAX_RECORDS {
                    self.records.remove(0);
                }
                Record {
                    report: report.clone(),
                    revision: 0,
                    seen: false,
                }
            }
        };
        // Repeating a report is not news: it keeps its revision and seen mark,
        // but it is now the most recent record.
        let changed = record.revision == 0 || record.report != report;
        if changed {
            self.revision += 1;
            record.report = report;
            record.revision = self.revision;
            record.seen = false;
        }
        self.records.push(record);
        changed || position.is_some_and(|position| position + 1 != self.records.len())
    }

    fn retain(&mut self, keep: impl Fn(&Record) -> bool) -> bool {
        let before = self.records.len();
        self.records.retain(|record| keep(record));
        self.records.len() != before
    }

    /// The reporting program is gone (a new shell prompt, or its process
    /// ended): only results stay.
    pub fn end_program(&mut self) -> bool {
        self.retain(|record| {
            matches!(
                record.report.state,
                ProgramState::Done | ProgramState::Error
            )
        })
    }

    /// A new command starts: results the user has seen are history.
    pub fn start_command(&mut self) -> bool {
        self.retain(|record| !record.seen)
    }

    /// Forget everything (a full terminal reset).
    pub fn reset(&mut self) -> bool {
        self.retain(|_| false)
    }

    /// The user is looking at the terminal.
    pub fn mark_seen(&mut self) -> bool {
        let mut changed = false;
        for record in &mut self.records {
            let result = matches!(
                record.report.state,
                ProgramState::Done | ProgramState::Error
            );
            if result && !record.seen {
                record.seen = true;
                changed = true;
            }
        }
        changed
    }

    /// The `app` of a record, or of its nearest ancestor that names one.
    fn app_of(&self, id: &str) -> Option<String> {
        let mut id = id;
        loop {
            if let Some(app) = self
                .records
                .iter()
                .find(|record| record.report.id == id)
                .and_then(|record| record.report.app.clone())
            {
                return Some(app);
            }
            if id.is_empty() {
                return None;
            }
            id = id.rsplit_once('/').map_or("", |(parent, _)| parent);
        }
    }

    /// The record that matters most; among equals, the most recent.
    pub fn summary(&self) -> Option<ProgramStatus> {
        let record = self
            .records
            .iter()
            .max_by_key(|record| urgency(record.report.state, record.seen))?;
        let report = &record.report;
        Some(ProgramStatus {
            state: report.state,
            kind: report.kind,
            progress: report.progress,
            app: self.app_of(&report.id),
            title: report.title.clone(),
            message: report.message.clone(),
            seen: record.seen,
            revision: record.revision,
        })
    }
}

#[cfg(test)]
#[path = "program_status_tests.rs"]
mod tests;
