//! A filesystem mailbox between hook processes and the host.
//!
//! The hook process of an agent and the host that shows approvals are
//! separate processes, sometimes on different operating systems: an agent in
//! WSL talks to Automexia on Windows. A directory both can open is the one
//! channel that needs no socket, no named pipe and no network, so it works the
//! same everywhere and can be inspected with a file manager.
//!
//! ```text
//! <dir>/host.json     written by the host every few seconds; its age says the host is alive
//! <dir>/req/<id>.json one request, written by a hook process, removed by the host
//! <dir>/res/<id>.json the answer, written by the host, removed by the hook process
//! <dir>/state.json    the latest snapshot for viewers
//! <dir>/window-host   the process id of a host that is an Automexia window
//! <dir>/takeover      `agent board` asks that window to let it host instead
//! ```
//!
//! Files appear atomically (write to `.tmp`, then rename). Identifiers are
//! 32 hexadecimal digits, so a name can never leave the directory. Only the
//! same user may use it: the directory is created private on Unix, and on
//! Windows it inherits the access of the profile folder it is created in.

use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use serde::{Deserialize, Serialize};

use crate::agent::{AgentKind, PaneId};
use crate::protocol::{
    self, DecodeError, HookRequest, HookResponse, RequestId, PROTOCOL_VERSION,
};
use crate::service::StateSnapshot;
use crate::MAX_MESSAGE_BYTES;

const REQUESTS: &str = "req";
const RESPONSES: &str = "res";
const HOST: &str = "host.json";
const STATE: &str = "state.json";
const WINDOW_HOST: &str = "window-host";
const TAKEOVER: &str = "takeover";
/// A takeover request older than this was left by a board that never started.
const TAKEOVER_STALE_AFTER: Duration = Duration::from_secs(10);
const PANES: &str = "panes";
/// A note about an agent that ended without saying so is swept after this.
const STALE_NOTE: Duration = Duration::from_secs(14 * 24 * 60 * 60);
/// The longest a pane note can be.
const MAX_NOTE_BYTES: u64 = 32;
/// A host that has not refreshed `host.json` for this long is treated as gone.
pub const HOST_STALE_AFTER: Duration = Duration::from_secs(10);
/// How often a running host should call [`Spool::heartbeat`].
pub const HEARTBEAT_EVERY: Duration = Duration::from_secs(2);
/// Shortest pause between two looks for an answer.
pub const MIN_POLL: Duration = Duration::from_millis(1);

/// How long to sleep before looking for an answer again. An answer usually
/// arrives within a few milliseconds when the user's rules decide it, and
/// within minutes when a person must, so the pause grows with the time already
/// waited: a quarter of it, never below [`MIN_POLL`] and never above
/// `ceiling`. A fast answer is noticed within a millisecond or two; a long
/// wait costs the same few file lookups per second as before.
pub fn next_poll(waited: Duration, ceiling: Duration) -> Duration {
    (waited / 4).max(MIN_POLL).min(ceiling)
}

/// Facts a hook process needs about the host.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HostInfo {
    pub v: u32,
    pub pid: u32,
    pub started_ms: u64,
    /// How long the host waits for the user, so hook processes can outwait it.
    pub approval_timeout_secs: u64,
}

/// One item taken from the request directory.
#[derive(Debug, Eq, PartialEq)]
pub enum Drained {
    Request(Box<HookRequest>),
    /// A file that was not a valid request. It has been deleted.
    Rejected {
        file: String,
        reason: String,
    },
}

/// Why waiting for an answer ended without one.
#[derive(Debug)]
pub enum AwaitError {
    Timeout,
    HostGone,
    Invalid(DecodeError),
    Io(io::Error),
}

impl std::fmt::Display for AwaitError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            AwaitError::Timeout => formatter.write_str("no answer arrived in time"),
            AwaitError::HostGone => {
                formatter.write_str("the Automexia host stopped answering")
            }
            AwaitError::Invalid(error) => write!(formatter, "invalid answer: {error}"),
            AwaitError::Io(error) => write!(formatter, "spool I/O error: {error}"),
        }
    }
}

impl std::error::Error for AwaitError {}

#[derive(Clone, Debug)]
pub struct Spool {
    dir: PathBuf,
}

impl Spool {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    // ---- pane notes ------------------------------------------------------

    /// Note which agent works in `pane`, so Automexia can hand it things. No
    /// host has to run.
    pub fn note_agent(&self, pane: &PaneId, agent: AgentKind) -> io::Result<()> {
        let folder = self.dir.join(PANES);
        create_private_dir(&folder)?;
        for entry in fs::read_dir(&folder)?.flatten() {
            let old = entry
                .metadata()
                .and_then(|found| found.modified())
                .is_ok_and(|time| time.elapsed().is_ok_and(|age| age > STALE_NOTE));
            if old {
                let _ = fs::remove_file(entry.path());
            }
        }
        fs::write(folder.join(pane.as_str()), agent.id())
    }

    /// The agent in `pane` ended.
    pub fn forget_agent(&self, pane: &PaneId) {
        let _ = fs::remove_file(self.dir.join(PANES).join(pane.as_str()));
    }

    /// The agent that last said it works in `pane`.
    pub fn agent_in(&self, pane: &PaneId) -> Option<AgentKind> {
        let mut text = String::new();
        File::open(self.dir.join(PANES).join(pane.as_str()))
            .ok()?
            .take(MAX_NOTE_BYTES)
            .read_to_string(&mut text)
            .ok()?;
        AgentKind::from_id(&text)
    }

    // ---- host side -------------------------------------------------------

    /// Create the directories. Safe to call repeatedly.
    pub fn prepare(&self) -> io::Result<()> {
        for sub in [REQUESTS, RESPONSES] {
            create_private_dir(&self.dir.join(sub))?;
        }
        Ok(())
    }

    /// Announce that a host is alive and say how patient it is.
    pub fn heartbeat(&self, info: &HostInfo) -> io::Result<()> {
        let bytes = serde_json::to_vec(info).map_err(io::Error::other)?;
        let mut file = File::create(self.dir.join(HOST))?;
        file.write_all(&bytes)
    }

    /// Remove the host announcement so hook processes stop waiting at once.
    pub fn retire(&self) {
        let _ = fs::remove_file(self.dir.join(HOST));
    }

    /// Say that the host with process id `pid` is an Automexia window, which
    /// steps back when `agent board` asks to host.
    pub fn mark_window_host(&self, pid: u32) -> io::Result<()> {
        write_atomic(&self.dir, WINDOW_HOST, pid.to_string().as_bytes())
    }

    /// Whether the host with process id `pid` is an Automexia window.
    pub fn is_window_host(&self, pid: u32) -> bool {
        let mut text = String::new();
        File::open(self.dir.join(WINDOW_HOST))
            .and_then(|file| file.take(MAX_NOTE_BYTES).read_to_string(&mut text))
            .is_ok()
            && text.trim().parse() == Ok(pid)
    }

    pub fn clear_window_host(&self) {
        let _ = fs::remove_file(self.dir.join(WINDOW_HOST));
    }

    /// Ask the window that hosts to step back.
    pub fn request_takeover(&self) -> io::Result<()> {
        write_atomic(&self.dir, TAKEOVER, b"board")
    }

    /// Whether a board asked to host and is still likely to be waiting.
    pub fn takeover_requested(&self) -> bool {
        fs::metadata(self.dir.join(TAKEOVER))
            .and_then(|found| found.modified())
            .is_ok_and(|time| {
                time.elapsed()
                    .map_or(true, |age| age < TAKEOVER_STALE_AFTER)
            })
    }

    pub fn clear_takeover(&self) {
        let _ = fs::remove_file(self.dir.join(TAKEOVER));
    }

    /// Take up to `limit` requests, oldest first, deleting each file.
    pub fn drain_requests(&self, limit: usize) -> Vec<Drained> {
        let mut candidates: Vec<(SystemTime, String)> =
            fs::read_dir(self.dir.join(REQUESTS))
                .into_iter()
                .flatten()
                .flatten()
                .filter_map(|entry| {
                    let name = entry.file_name().to_string_lossy().into_owned();
                    let stem = name.strip_suffix(".json")?;
                    RequestId::new(stem).ok()?;
                    let modified = entry
                        .metadata()
                        .ok()?
                        .modified()
                        .unwrap_or(SystemTime::UNIX_EPOCH);
                    Some((modified, name))
                })
                .collect();
        candidates.sort();
        candidates
            .into_iter()
            .take(limit)
            .map(|(_, name)| {
                let path = self.dir.join(REQUESTS).join(&name);
                let result = read_bounded(&path).and_then(|bytes| {
                    protocol::decode_request(&bytes).map_err(|error| error.to_string())
                });
                let _ = fs::remove_file(&path);
                match result {
                    Ok(request) if format!("{}.json", request.id) == name => {
                        Drained::Request(Box::new(request))
                    }
                    Ok(_) => Drained::Rejected {
                        file: name,
                        reason: "file name does not match the request id".into(),
                    },
                    Err(reason) => Drained::Rejected { file: name, reason },
                }
            })
            .collect()
    }

    pub fn respond(&self, response: &HookResponse) -> io::Result<()> {
        let bytes = serde_json::to_vec(response).map_err(io::Error::other)?;
        write_atomic(
            &self.dir.join(RESPONSES),
            &format!("{}.json", response.id),
            &bytes,
        )
    }

    pub fn publish_state(&self, snapshot: &StateSnapshot) -> io::Result<()> {
        let bytes = serde_json::to_vec_pretty(snapshot).map_err(io::Error::other)?;
        write_atomic(&self.dir, STATE, &bytes)
    }

    /// Delete request and answer files older than `max_age`. Returns how many.
    pub fn sweep(&self, max_age: Duration) -> usize {
        let now = SystemTime::now();
        let mut removed = 0;
        for sub in [REQUESTS, RESPONSES] {
            for entry in fs::read_dir(self.dir.join(sub))
                .into_iter()
                .flatten()
                .flatten()
            {
                let old = entry
                    .metadata()
                    .and_then(|m| m.modified())
                    .ok()
                    .and_then(|modified| now.duration_since(modified).ok())
                    .is_some_and(|age| age > max_age);
                if old && fs::remove_file(entry.path()).is_ok() {
                    removed += 1;
                }
            }
        }
        removed
    }

    // ---- hook-process side ----------------------------------------------

    /// Facts about the host, or `None` when no live host is announced.
    pub fn host(&self, max_age: Duration) -> Option<HostInfo> {
        let path = self.dir.join(HOST);
        let age = fs::metadata(&path)
            .ok()?
            .modified()
            .ok()
            .and_then(|m| SystemTime::now().duration_since(m).ok())?;
        if age > max_age {
            return None;
        }
        let bytes = read_bounded(&path).ok()?;
        let info: HostInfo = serde_json::from_slice(&bytes).ok()?;
        (info.v == PROTOCOL_VERSION).then_some(info)
    }

    pub fn submit(&self, request: &HookRequest) -> io::Result<()> {
        let bytes = serde_json::to_vec(request).map_err(io::Error::other)?;
        if bytes.len() > MAX_MESSAGE_BYTES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "request is too large",
            ));
        }
        write_atomic(
            &self.dir.join(REQUESTS),
            &format!("{}.json", request.id),
            &bytes,
        )
    }

    /// Wait for the answer to `id`, giving up early if the host goes away.
    /// `poll` is the longest pause between looks; see [`next_poll`].
    pub fn await_response(
        &self,
        id: &RequestId,
        timeout: Duration,
        poll: Duration,
    ) -> Result<HookResponse, AwaitError> {
        let path = self.dir.join(RESPONSES).join(format!("{id}.json"));
        let started = std::time::Instant::now();
        let mut last_check = started;
        loop {
            // Decide "not there yet" from the open itself. Asking the file
            // system again after a failed read races the host's rename: the
            // answer lands in between and a perfectly good response would be
            // reported as unreadable, which a short poll makes likely.
            match read_if_present(&path) {
                Ok(Some(bytes)) => {
                    let _ = fs::remove_file(&path);
                    return protocol::decode_response(&bytes)
                        .map_err(AwaitError::Invalid);
                }
                Ok(None) => {}
                Err(reason) => {
                    return Err(AwaitError::Invalid(DecodeError::Malformed(reason)));
                }
            }
            if started.elapsed() >= timeout {
                return Err(AwaitError::Timeout);
            }
            if last_check.elapsed() >= Duration::from_secs(1) {
                last_check = std::time::Instant::now();
                if self.host(HOST_STALE_AFTER).is_none() {
                    return Err(AwaitError::HostGone);
                }
            }
            let waited = started.elapsed();
            std::thread::sleep(
                next_poll(waited, poll).min(timeout.saturating_sub(waited)),
            );
        }
    }

    /// Withdraw a request the host has not taken yet.
    pub fn withdraw(&self, id: &RequestId) {
        let _ = fs::remove_file(self.dir.join(REQUESTS).join(format!("{id}.json")));
    }

    pub fn read_state(&self) -> io::Result<StateSnapshot> {
        let bytes = read_bounded(&self.dir.join(STATE)).map_err(io::Error::other)?;
        serde_json::from_slice(&bytes).map_err(io::Error::other)
    }
}

/// Read a whole file, refusing anything over the message limit.
fn read_bounded(path: &Path) -> Result<Vec<u8>, String> {
    let file = File::open(path).map_err(|error| error.to_string())?;
    read_limited(file)
}

/// Like [`read_bounded`], but a file that does not exist yet is `Ok(None)`.
fn read_if_present(path: &Path) -> Result<Option<Vec<u8>>, String> {
    match File::open(path) {
        Ok(file) => read_limited(file).map(Some),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.to_string()),
    }
}

fn read_limited(file: File) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    file.take(MAX_MESSAGE_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| error.to_string())?;
    if bytes.len() > MAX_MESSAGE_BYTES {
        return Err(DecodeError::TooLarge.to_string());
    }
    Ok(bytes)
}

fn write_atomic(dir: &Path, name: &str, bytes: &[u8]) -> io::Result<()> {
    let temporary = dir.join(format!("{name}.tmp"));
    let mut file = File::create(&temporary)?;
    file.write_all(bytes)?;
    file.sync_data()?;
    drop(file);
    fs::rename(&temporary, dir.join(name))
}

#[cfg(unix)]
fn create_private_dir(path: &Path) -> io::Result<()> {
    use std::os::unix::fs::DirBuilderExt;
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(path)
}

#[cfg(not(unix))]
fn create_private_dir(path: &Path) -> io::Result<()> {
    fs::create_dir_all(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event::{EventKind, HookEvent, Outcome};

    fn spool() -> (tempfile::TempDir, Spool) {
        let dir = tempfile::tempdir().unwrap();
        let spool = Spool::new(dir.path().join("agents"));
        spool.prepare().unwrap();
        (dir, spool)
    }

    fn request() -> HookRequest {
        HookRequest::new(
            PaneId::new("inst-1").unwrap(),
            HookEvent {
                agent: AgentKind::Codex,
                kind: EventKind::PermissionRequest,
                session_id: None,
                cwd: None,
                tool: None,
            },
        )
    }

    fn host_info() -> HostInfo {
        HostInfo {
            v: PROTOCOL_VERSION,
            pid: 1,
            started_ms: 0,
            approval_timeout_secs: 120,
        }
    }

    #[test]
    fn a_pane_note_names_its_agent_until_the_session_ends() {
        let (_dir, spool) = spool();
        let pane = PaneId::new("inst-1").unwrap();
        assert_eq!(spool.agent_in(&pane), None);
        spool.note_agent(&pane, AgentKind::Codex).unwrap();
        assert_eq!(spool.agent_in(&pane), Some(AgentKind::Codex));
        spool.note_agent(&pane, AgentKind::ClaudeCode).unwrap();
        assert_eq!(spool.agent_in(&pane), Some(AgentKind::ClaudeCode));
        spool.forget_agent(&pane);
        assert_eq!(spool.agent_in(&pane), None);
    }

    #[test]
    fn a_request_travels_to_the_host_and_an_answer_comes_back() {
        let (_dir, spool) = spool();
        let request = request();
        spool.submit(&request).unwrap();
        let drained = spool.drain_requests(10);
        assert_eq!(drained, vec![Drained::Request(Box::new(request.clone()))]);
        assert!(
            spool.drain_requests(10).is_empty(),
            "a request is taken once"
        );
        spool
            .respond(&HookResponse::new(request.id.clone(), Outcome::Allow))
            .unwrap();
        let response = spool
            .await_response(
                &request.id,
                Duration::from_secs(2),
                Duration::from_millis(5),
            )
            .unwrap();
        assert_eq!(response.outcome, Outcome::Allow);
        assert!(
            spool
                .await_response(
                    &request.id,
                    Duration::from_millis(30),
                    Duration::from_millis(5)
                )
                .is_err(),
            "an answer is read once"
        );
    }

    #[test]
    fn requests_are_taken_oldest_first_and_limited() {
        let (_dir, spool) = spool();
        let mut ids = Vec::new();
        for n in 0..5 {
            let request = request();
            spool.submit(&request).unwrap();
            let path = spool
                .dir()
                .join(REQUESTS)
                .join(format!("{}.json", request.id));
            File::options()
                .write(true)
                .open(&path)
                .unwrap()
                .set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(100 - n))
                .unwrap();
            ids.push(request.id);
        }
        let first_two: Vec<_> = spool
            .drain_requests(2)
            .into_iter()
            .map(|d| match d {
                Drained::Request(r) => r.id,
                other => panic!("{other:?}"),
            })
            .collect();
        assert_eq!(first_two, vec![ids[4].clone(), ids[3].clone()]);
        assert_eq!(spool.drain_requests(10).len(), 3);
    }

    #[test]
    fn hostile_files_are_rejected_and_removed() {
        let (_dir, spool) = spool();
        let req = spool.dir().join(REQUESTS);
        let good_name = format!("{}.json", RequestId::generate());
        fs::write(req.join(&good_name), b"not json").unwrap();
        let other = RequestId::generate();
        let mismatched = request();
        fs::write(
            req.join(format!("{other}.json")),
            serde_json::to_vec(&mismatched).unwrap(),
        )
        .unwrap();
        let oversized = format!("{}.json", RequestId::generate());
        fs::write(req.join(&oversized), vec![b' '; MAX_MESSAGE_BYTES + 1]).unwrap();
        fs::write(req.join("../escape.json"), b"{}").ok();
        fs::write(req.join("notes.txt"), b"ignored").unwrap();
        let drained = spool.drain_requests(10);
        assert_eq!(drained.len(), 3);
        assert!(drained
            .iter()
            .all(|d| matches!(d, Drained::Rejected { .. })));
        assert_eq!(
            fs::read_dir(&req).unwrap().count(),
            1,
            "only the unrelated file remains"
        );
    }

    #[test]
    fn the_host_is_alive_only_while_its_heartbeat_is_fresh() {
        let (_dir, spool) = spool();
        assert!(spool.host(HOST_STALE_AFTER).is_none());
        spool.heartbeat(&host_info()).unwrap();
        assert_eq!(spool.host(HOST_STALE_AFTER), Some(host_info()));
        let path = spool.dir().join(HOST);
        File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(SystemTime::now() - Duration::from_secs(60))
            .unwrap();
        assert!(spool.host(HOST_STALE_AFTER).is_none());
        spool.heartbeat(&host_info()).unwrap();
        spool.retire();
        assert!(spool.host(HOST_STALE_AFTER).is_none());
    }

    #[test]
    fn polling_starts_fast_and_grows_to_the_ceiling() {
        let ceiling = Duration::from_millis(40);
        assert_eq!(next_poll(Duration::ZERO, ceiling), MIN_POLL);
        assert_eq!(next_poll(Duration::from_millis(3), ceiling), MIN_POLL);
        assert_eq!(
            next_poll(Duration::from_millis(20), ceiling),
            Duration::from_millis(5)
        );
        assert_eq!(
            next_poll(Duration::from_millis(100), ceiling),
            Duration::from_millis(25)
        );
        assert_eq!(next_poll(Duration::from_secs(1), ceiling), ceiling);
        assert_eq!(next_poll(Duration::from_secs(600), ceiling), ceiling);
        // A ceiling below the floor wins, so a caller can always slow it down.
        assert_eq!(
            next_poll(Duration::from_secs(1), Duration::from_micros(200)),
            Duration::from_micros(200)
        );
        let mut waited = Duration::ZERO;
        let mut looks = 0;
        while waited < Duration::from_secs(2) {
            waited += next_poll(waited, ceiling);
            looks += 1;
        }
        assert!(looks < 80, "a two second wait took {looks} looks");
    }

    #[test]
    fn a_missing_answer_is_not_yet_and_an_unreadable_one_is_an_error() {
        let (dir, _spool) = spool();
        assert_eq!(read_if_present(&dir.path().join("absent.json")), Ok(None));
        // Something is there but cannot be read as a message: that is an
        // answer to report, never one to keep waiting for.
        assert!(read_if_present(dir.path()).is_err());
        let big = dir.path().join("big.json");
        std::fs::write(&big, vec![b' '; MAX_MESSAGE_BYTES + 1]).unwrap();
        assert!(read_if_present(&big).is_err());
        let small = dir.path().join("small.json");
        std::fs::write(&small, b"{}").unwrap();
        assert_eq!(read_if_present(&small), Ok(Some(b"{}".to_vec())));
    }

    #[test]
    fn answers_racing_a_short_poll_are_never_reported_as_unreadable() {
        let (_dir, spool) = spool();
        spool.heartbeat(&host_info()).unwrap();
        for round in 0..300u64 {
            let request = request();
            let responder = {
                let spool = spool.clone();
                let id = request.id.clone();
                std::thread::spawn(move || {
                    // Land the answer at every offset around the poll steps.
                    std::thread::sleep(Duration::from_micros(round * 13 % 3000));
                    spool
                        .respond(&HookResponse::new(id, Outcome::Allow))
                        .unwrap();
                })
            };
            let response = spool.await_response(
                &request.id,
                Duration::from_secs(5),
                Duration::from_millis(40),
            );
            responder.join().unwrap();
            assert_eq!(
                response.expect("the answer arrives intact").outcome,
                Outcome::Allow,
                "round {round}"
            );
        }
    }

    #[test]
    fn a_late_answer_is_never_missed() {
        let (_dir, spool) = spool();
        spool.heartbeat(&host_info()).unwrap();
        let request = request();
        let responder = {
            let spool = spool.clone();
            let id = request.id.clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(60));
                spool
                    .respond(&HookResponse::new(id, Outcome::Allow))
                    .unwrap();
            })
        };
        let started = std::time::Instant::now();
        let response = spool
            .await_response(
                &request.id,
                Duration::from_secs(5),
                Duration::from_millis(40),
            )
            .unwrap();
        let waited = started.elapsed();
        responder.join().unwrap();
        assert_eq!(response.outcome, Outcome::Allow);
        assert!(waited >= Duration::from_millis(60));
        assert!(
            waited < Duration::from_secs(2),
            "an answer must never be missed: {waited:?}"
        );
    }

    #[test]
    fn waiting_stops_early_when_the_host_disappears() {
        let (_dir, spool) = spool();
        let started = std::time::Instant::now();
        let error = spool
            .await_response(
                &RequestId::generate(),
                Duration::from_secs(30),
                Duration::from_millis(20),
            )
            .unwrap_err();
        assert!(matches!(error, AwaitError::HostGone), "{error}");
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn waiting_times_out_while_the_host_is_alive() {
        let (_dir, spool) = spool();
        spool.heartbeat(&host_info()).unwrap();
        let error = spool
            .await_response(
                &RequestId::generate(),
                Duration::from_millis(100),
                Duration::from_millis(10),
            )
            .unwrap_err();
        assert!(matches!(error, AwaitError::Timeout));
    }

    #[test]
    fn withdrawn_requests_are_never_seen_by_the_host() {
        let (_dir, spool) = spool();
        let request = request();
        spool.submit(&request).unwrap();
        spool.withdraw(&request.id);
        assert!(spool.drain_requests(10).is_empty());
    }

    #[test]
    fn stale_files_are_swept_and_fresh_ones_kept() {
        let (_dir, spool) = spool();
        let old = request();
        let fresh = request();
        spool.submit(&old).unwrap();
        spool.submit(&fresh).unwrap();
        let path = spool.dir().join(REQUESTS).join(format!("{}.json", old.id));
        File::options()
            .write(true)
            .open(path)
            .unwrap()
            .set_modified(SystemTime::now() - Duration::from_secs(3600))
            .unwrap();
        assert_eq!(spool.sweep(Duration::from_secs(600)), 1);
        assert_eq!(spool.drain_requests(10).len(), 1);
    }

    #[test]
    fn state_snapshots_are_published_and_read_back() {
        let (_dir, spool) = spool();
        let snapshot = StateSnapshot {
            v: PROTOCOL_VERSION,
            updated_ms: 5,
            panes: vec![],
            pending: vec![],
            overlaps: vec![],
            audit_errors: 0,
            last_audit_error: None,
        };
        spool.publish_state(&snapshot).unwrap();
        assert_eq!(spool.read_state().unwrap(), snapshot);
    }

    #[cfg(unix)]
    #[test]
    fn the_directories_are_private_on_unix() {
        use std::os::unix::fs::PermissionsExt;
        let (_dir, spool) = spool();
        let mode = fs::metadata(spool.dir().join(REQUESTS))
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o700);
    }

    #[test]
    fn a_missing_spool_directory_is_a_plain_error_for_the_hook_process() {
        let dir = tempfile::tempdir().unwrap();
        let spool = Spool::new(dir.path().join("never-created"));
        assert!(spool.submit(&request()).is_err());
    }
}
