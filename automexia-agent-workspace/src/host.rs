//! The host: the long-running side that turns spool requests into answers and
//! approval cards.
//!
//! [`Host`] has no loop of its own. A caller (a terminal command today, a
//! window tomorrow) calls [`Host::pump`] regularly and feeds it what the user
//! typed, so the whole behavior is testable without threads or sleeping.

use std::fs;
use std::io;
use std::path::PathBuf;
use std::time::{Duration, SystemTime};

use crate::approval::{ApprovalId, UserDecision};
use crate::audit::AuditSink;
use crate::board::{self, BoardCommand};
use crate::policy::RuleSet;
use crate::protocol::{HookResponse, PROTOCOL_VERSION};
use crate::service::{Clock, Handled, Workspace};
use crate::spool::{HostInfo, Spool, HEARTBEAT_EVERY};

const MAX_REQUESTS_PER_PUMP: usize = 64;
const SWEEP_EVERY_MS: u64 = 60_000;
const STALE_FILE_AGE: Duration = Duration::from_secs(15 * 60);
const RULES_CHECK_EVERY_MS: u64 = 2_000;

/// Where the rules came from, shown at the foot of the board.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RulesStatus {
    /// No rule file: every unknown request becomes a card.
    Absent,
    Loaded {
        rules: usize,
    },
    /// The file is invalid; the previous rules stay in force.
    Invalid(String),
}

pub struct Host<A: AuditSink, C: Clock + Clone> {
    spool: Spool,
    workspace: Workspace<A, C>,
    clock: C,
    pid: u32,
    started_ms: u64,
    last_heartbeat_ms: Option<u64>,
    last_sweep_ms: u64,
    rules_path: Option<PathBuf>,
    rules_stamp: Option<(SystemTime, u64)>,
    last_rules_check_ms: Option<u64>,
    rules_status: RulesStatus,
    rejected: u64,
    io_errors: u64,
    last_io_error: Option<String>,
    dirty: bool,
}

impl<A: AuditSink, C: Clock + Clone> Host<A, C> {
    /// Prepare the spool and announce the host.
    pub fn start(
        spool: Spool,
        workspace: Workspace<A, C>,
        clock: C,
        pid: u32,
        rules_path: Option<PathBuf>,
    ) -> io::Result<Self> {
        spool.prepare()?;
        let now = clock.now_ms();
        let mut host = Self {
            spool,
            workspace,
            clock,
            pid,
            started_ms: now,
            last_heartbeat_ms: None,
            last_sweep_ms: now,
            rules_path,
            rules_stamp: None,
            last_rules_check_ms: None,
            rules_status: RulesStatus::Absent,
            rejected: 0,
            io_errors: 0,
            last_io_error: None,
            dirty: true,
        };
        host.refresh_rules(true);
        host.spool.sweep(STALE_FILE_AGE);
        host.heartbeat();
        host.publish();
        Ok(host)
    }

    pub fn workspace(&self) -> &Workspace<A, C> {
        &self.workspace
    }

    pub fn rules_status(&self) -> &RulesStatus {
        &self.rules_status
    }

    /// Requests dropped because they were not valid.
    pub fn rejected_requests(&self) -> u64 {
        self.rejected
    }

    /// Take new requests, expire old approvals and keep the host announced.
    /// Returns `true` when what the user sees has changed.
    pub fn pump(&mut self) -> bool {
        let now = self.clock.now_ms();
        self.refresh_rules(false);
        for item in self.spool.drain_requests(MAX_REQUESTS_PER_PUMP) {
            self.dirty = true;
            match item {
                crate::spool::Drained::Request(request) => {
                    match self.workspace.handle(*request) {
                        Handled::Reply(response) => self.send(&response),
                        Handled::Pending(_) | Handled::Silent => {}
                    }
                }
                crate::spool::Drained::Rejected { .. } => self.rejected += 1,
            }
        }
        for response in self.workspace.tick() {
            self.dirty = true;
            self.send(&response);
        }
        if self.last_heartbeat_ms.is_none_or(|last| {
            now.saturating_sub(last) >= HEARTBEAT_EVERY.as_millis() as u64
        }) {
            self.heartbeat();
        }
        if now.saturating_sub(self.last_sweep_ms) >= SWEEP_EVERY_MS {
            self.last_sweep_ms = now;
            self.spool.sweep(STALE_FILE_AGE);
        }
        let changed = self.dirty;
        if changed {
            self.publish();
        }
        changed
    }

    /// Apply something the user typed. Returns a line to show, if any.
    /// `Quit` is left to the caller, which owns the loop.
    pub fn command(&mut self, command: BoardCommand) -> Option<String> {
        let feedback = self.apply(command);
        if self.dirty {
            self.publish();
        }
        feedback
    }

    fn apply(&mut self, command: BoardCommand) -> Option<String> {
        match command {
            BoardCommand::Approve(id) => Some(self.answer(UserDecision::Approve, id)),
            BoardCommand::Deny(id) => Some(self.answer(UserDecision::Deny, id)),
            BoardCommand::Help => Some(board::HELP_LONG.to_owned()),
            BoardCommand::Unknown(text) => {
                Some(format!("Not understood: {text}. Type ? for help."))
            }
            BoardCommand::Refresh | BoardCommand::Quit => None,
        }
    }

    fn answer(&mut self, decision: UserDecision, id: Option<u64>) -> String {
        let target = match id {
            Some(number) => ApprovalId(number),
            None => match self.workspace.sole_pending() {
                Some(only) => only,
                None if self.workspace.pending().is_empty() => return "Nothing is waiting for an answer.".to_owned(),
                None => return "Several approvals are waiting. Say which one, for example `a 7`.".to_owned(),
            },
        };
        match self.workspace.resolve(target, decision) {
            Some(response) => {
                self.send(&response);
                self.dirty = true;
                let verb = if decision == UserDecision::Approve {
                    "Approved"
                } else {
                    "Denied"
                };
                format!("{verb} {target}.")
            }
            None => format!(
                "No approval {target} is waiting (it may have been answered or expired)."
            ),
        }
    }

    /// Draw the board and the status footer.
    pub fn render(&self, width: usize) -> String {
        let mut text =
            board::render(&self.workspace.snapshot(), self.clock.now_ms(), width);
        text.push_str(&match &self.rules_status {
            RulesStatus::Absent => "Rules: none found, so every unknown request asks you. Create them with `automexia agent rules init`.\n".to_owned(),
            RulesStatus::Loaded { rules } => format!("Rules: {rules} loaded.\n"),
            RulesStatus::Invalid(error) => format!("Rules: {} Previous rules stay in force.\n", board::sanitize(error, 160)),
        });
        if self.io_errors > 0 {
            text.push_str(&format!(
                "Warning: {} answer(s) could not be delivered ({}).\n",
                self.io_errors,
                self.last_io_error
                    .as_deref()
                    .map(|e| board::sanitize(e, 80))
                    .unwrap_or_default()
            ));
        }
        text
    }

    /// Hand waiting approvals back to their agents and withdraw the host.
    pub fn shutdown(&mut self) {
        for response in self.workspace.cancel_all() {
            self.send(&response);
        }
        self.publish();
        self.spool.retire();
    }

    fn send(&mut self, response: &HookResponse) {
        if let Err(error) = self.spool.respond(response) {
            self.io_errors += 1;
            self.last_io_error = Some(error.to_string());
        }
    }

    fn heartbeat(&mut self) {
        let info = HostInfo {
            v: PROTOCOL_VERSION,
            pid: self.pid,
            started_ms: self.started_ms,
            approval_timeout_secs: self.workspace.policy().approval_timeout().as_secs(),
        };
        if let Err(error) = self.spool.heartbeat(&info) {
            self.io_errors += 1;
            self.last_io_error = Some(error.to_string());
        }
        self.last_heartbeat_ms = Some(self.clock.now_ms());
    }

    fn publish(&mut self) {
        self.dirty = false;
        if let Err(error) = self.spool.publish_state(&self.workspace.snapshot()) {
            self.io_errors += 1;
            self.last_io_error = Some(error.to_string());
        }
    }

    /// Re-read the rule file when it changed. A bad file never replaces good rules.
    fn refresh_rules(&mut self, force: bool) {
        let now = self.clock.now_ms();
        if !force
            && self
                .last_rules_check_ms
                .is_some_and(|last| now.saturating_sub(last) < RULES_CHECK_EVERY_MS)
        {
            return;
        }
        self.last_rules_check_ms = Some(now);
        let Some(path) = self.rules_path.clone() else {
            return;
        };
        let stamp = fs::metadata(&path)
            .ok()
            .and_then(|m| Some((m.modified().ok()?, m.len())));
        if stamp == self.rules_stamp && !force {
            return;
        }
        self.rules_stamp = stamp;
        let status = match fs::read_to_string(&path) {
            Ok(text) => match RuleSet::parse(&text) {
                Ok(rules) => {
                    let count = rules.rule_count();
                    self.workspace.set_policy(rules);
                    RulesStatus::Loaded { rules: count }
                }
                Err(error) => RulesStatus::Invalid(error.to_string()),
            },
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                self.workspace.set_policy(RuleSet::default());
                RulesStatus::Absent
            }
            Err(error) => {
                RulesStatus::Invalid(format!("cannot read the rule file: {error}."))
            }
        };
        self.rules_status = status;
        self.dirty = true;
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;

    use super::*;
    use crate::agent::{AgentKind, AgentState, PaneId};
    use crate::audit::MemoryAuditLog;
    use crate::event::{EventKind, HookEvent, Outcome, ToolCall};
    use crate::protocol::HookRequest;

    #[derive(Clone)]
    struct TestClock(Rc<Cell<u64>>);

    impl Clock for TestClock {
        fn now_ms(&self) -> u64 {
            self.0.get()
        }
    }

    struct Fixture {
        _dir: tempfile::TempDir,
        spool: Spool,
        host: Host<MemoryAuditLog, TestClock>,
        time: Rc<Cell<u64>>,
        rules: PathBuf,
    }

    fn fixture(rules: Option<&str>) -> Fixture {
        let dir = tempfile::tempdir().unwrap();
        let rules_path = dir.path().join("rules.toml");
        if let Some(text) = rules {
            fs::write(&rules_path, text).unwrap();
        }
        let spool = Spool::new(dir.path().join("spool"));
        let time = Rc::new(Cell::new(10_000));
        let clock = TestClock(time.clone());
        let workspace =
            Workspace::new(RuleSet::default(), MemoryAuditLog::default(), clock.clone());
        let host = Host::start(
            spool.clone(),
            workspace,
            clock,
            42,
            Some(rules_path.clone()),
        )
        .unwrap();
        Fixture {
            _dir: dir,
            spool,
            host,
            time,
            rules: rules_path,
        }
    }

    fn bash_request(kind: EventKind, command: &str) -> HookRequest {
        HookRequest::new(
            PaneId::new("inst-1").unwrap(),
            HookEvent {
                agent: AgentKind::Codex,
                kind,
                session_id: None,
                cwd: None,
                tool: Some(ToolCall {
                    name: "Bash".into(),
                    command: Some(command.into()),
                    paths: vec![],
                }),
            },
        )
    }

    fn answer(spool: &Spool, request: &HookRequest) -> Outcome {
        spool
            .await_response(
                &request.id,
                Duration::from_secs(1),
                Duration::from_millis(5),
            )
            .unwrap()
            .outcome
    }

    #[test]
    fn starting_announces_the_host_and_publishes_state() {
        let f = fixture(None);
        let info = f.spool.host(crate::spool::HOST_STALE_AFTER).unwrap();
        assert_eq!((info.pid, info.approval_timeout_secs), (42, 120));
        assert!(f.spool.read_state().unwrap().panes.is_empty());
    }

    #[test]
    fn a_request_becomes_a_card_and_the_user_answers_it() {
        let mut f = fixture(None);
        let request = bash_request(EventKind::PermissionRequest, "make deploy");
        f.spool.submit(&request).unwrap();
        assert!(f.host.pump());
        assert!(f.host.render(100).contains("$ make deploy"));
        assert_eq!(
            f.host.command(BoardCommand::Approve(None)).as_deref(),
            Some("Approved #1.")
        );
        assert_eq!(answer(&f.spool, &request), Outcome::Allow);
        assert!(f.host.render(100).contains("No approvals waiting"));
        assert_eq!(f.spool.read_state().unwrap().pending.len(), 0);
    }

    #[test]
    fn a_bare_answer_is_refused_when_it_would_be_ambiguous() {
        let mut f = fixture(None);
        for command in ["make a", "make b"] {
            f.spool
                .submit(&bash_request(EventKind::PermissionRequest, command))
                .unwrap();
        }
        f.host.pump();
        assert!(f
            .host
            .command(BoardCommand::Deny(None))
            .unwrap()
            .contains("Several approvals"));
        assert_eq!(f.host.workspace().pending().len(), 2);
        assert!(f
            .host
            .command(BoardCommand::Deny(Some(99)))
            .unwrap()
            .contains("No approval #99"));
        assert!(f
            .host
            .command(BoardCommand::Deny(Some(1)))
            .unwrap()
            .starts_with("Denied"));
        let mut empty = fixture(None);
        assert!(empty
            .host
            .command(BoardCommand::Approve(None))
            .unwrap()
            .contains("Nothing is waiting"));
    }

    #[test]
    fn unanswered_cards_expire_and_the_agent_is_told() {
        let mut f = fixture(None);
        let request = bash_request(EventKind::PermissionRequest, "make");
        f.spool.submit(&request).unwrap();
        f.host.pump();
        f.time.set(10_000 + 120_000);
        assert!(f.host.pump());
        assert_eq!(answer(&f.spool, &request), Outcome::Defer);
    }

    #[test]
    fn the_heartbeat_is_refreshed_on_schedule() {
        let mut f = fixture(None);
        let before = f.host.last_heartbeat_ms;
        f.time.set(10_500);
        f.host.pump();
        assert_eq!(f.host.last_heartbeat_ms, before);
        f.time.set(12_100);
        f.host.pump();
        assert_eq!(f.host.last_heartbeat_ms, Some(12_100));
    }

    #[test]
    fn invalid_requests_are_counted_not_trusted() {
        let mut f = fixture(None);
        let id = crate::protocol::RequestId::generate();
        fs::write(
            f.spool.dir().join("req").join(format!("{id}.json")),
            b"{\"v\":1}",
        )
        .unwrap();
        f.host.pump();
        assert_eq!(f.host.rejected_requests(), 1);
        assert!(f.host.workspace().panes().is_empty());
    }

    #[test]
    fn rules_are_loaded_reloaded_and_a_bad_edit_keeps_the_old_rules() {
        let good = "version = 1\n[[rule]]\naction = \"allow\"\ntool = \"Bash\"\ncommand = \"make\"\n";
        let mut f = fixture(Some(good));
        assert_eq!(f.host.rules_status(), &RulesStatus::Loaded { rules: 1 });
        let request = bash_request(EventKind::PermissionRequest, "make");
        f.spool.submit(&request).unwrap();
        f.host.pump();
        assert_eq!(answer(&f.spool, &request), Outcome::Allow);

        fs::write(&f.rules, "version = 1\nnonsense = true").unwrap();
        f.time.set(20_000);
        f.host.pump();
        assert!(matches!(f.host.rules_status(), RulesStatus::Invalid(_)));
        assert_eq!(f.host.workspace().policy().rule_count(), 1);
        assert!(f.host.render(100).contains("Previous rules stay in force"));

        fs::remove_file(&f.rules).unwrap();
        f.time.set(30_000);
        f.host.pump();
        assert_eq!(f.host.rules_status(), &RulesStatus::Absent);
        assert_eq!(f.host.workspace().policy().rule_count(), 0);
    }

    #[test]
    fn shutting_down_hands_cards_back_and_withdraws_the_host() {
        let mut f = fixture(None);
        let request = bash_request(EventKind::PermissionRequest, "make");
        f.spool.submit(&request).unwrap();
        f.host.pump();
        f.host.shutdown();
        assert_eq!(answer(&f.spool, &request), Outcome::Defer);
        assert!(f.spool.host(crate::spool::HOST_STALE_AFTER).is_none());
    }

    #[test]
    fn panes_appear_with_their_state() {
        let mut f = fixture(None);
        f.spool
            .submit(&bash_request(EventKind::UserPrompt, ""))
            .unwrap();
        f.host.pump();
        let panes = f.host.workspace().panes();
        assert_eq!((panes.len(), panes[0].state), (1, AgentState::Working));
        assert!(f.host.render(100).contains("working"));
    }
}
