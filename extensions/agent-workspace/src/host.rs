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

use crate::approval::{ApprovalId, PendingApproval, UserDecision};
use crate::audit::AuditSink;
use crate::board::{self, BoardCommand};
use crate::managed::{self, Managed};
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
    /// The person's rules as last read. The policy in force is these, layered
    /// under the managed policy when there is one.
    user_rules: RuleSet,
    managed_dir: Option<PathBuf>,
    managed_stamp: Option<managed::Stamp>,
    managed: Managed,
    /// The card whose whole plan is on screen.
    viewing: Option<ApprovalId>,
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
        Self::start_managed(spool, workspace, clock, pid, rules_path, None)
    }

    /// Like [`Host::start`], with a folder that may hold a signed managed
    /// policy (see [`crate::managed`]). A folder that is absent or empty
    /// changes nothing; one that cannot be trusted tightens the rules.
    pub fn start_managed(
        spool: Spool,
        workspace: Workspace<A, C>,
        clock: C,
        pid: u32,
        rules_path: Option<PathBuf>,
        managed_dir: Option<PathBuf>,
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
            user_rules: RuleSet::default(),
            managed_dir,
            managed_stamp: None,
            managed: Managed::NotConfigured,
            viewing: None,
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

    /// What the managed folder amounts to right now.
    pub fn managed(&self) -> &Managed {
        &self.managed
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
            BoardCommand::Approve(id) => {
                Some(self.answer(UserDecision::Approve, id, None))
            }
            BoardCommand::Deny(id) => Some(self.answer(UserDecision::Deny, id, None)),
            BoardCommand::DenyWith(id, note) => {
                Some(self.answer(UserDecision::Deny, id, Some(&note)))
            }
            BoardCommand::View(id) => self.view(id),
            BoardCommand::Help => Some(board::HELP_LONG.to_owned()),
            BoardCommand::Unknown(text) => {
                Some(format!("Not understood: {text}. Type ? for help."))
            }
            BoardCommand::Refresh | BoardCommand::Quit => None,
        }
    }

    /// The card whose plan is on screen, while it still waits.
    fn viewed(&self) -> Option<&PendingApproval> {
        let pending = self.workspace.pending();
        pending
            .into_iter()
            .find(|approval| Some(approval.id) == self.viewing)
    }

    /// Whether the screen is being read and should not be redrawn under it.
    pub fn holds_still(&self) -> bool {
        self.viewed().is_some()
    }

    /// Show the whole plan of a card, or go back to the board.
    fn view(&mut self, id: Option<u64>) -> Option<String> {
        if self.viewed().is_some() && id.is_none() {
            self.viewing = None;
            return None;
        }
        let plans: Vec<ApprovalId> = self
            .workspace
            .pending()
            .iter()
            .filter(|approval| approval.fields.plan.is_some())
            .map(|approval| approval.id)
            .collect();
        let target = match (id, plans.as_slice()) {
            (Some(number), _) => {
                Some(ApprovalId(number)).filter(|wanted| plans.contains(wanted))
            }
            (None, [only]) => Some(*only),
            (None, _) => None,
        };
        match target {
            Some(card) => {
                self.viewing = Some(card);
                None
            }
            None if plans.is_empty() => Some("No card has a plan to show.".to_owned()),
            None => Some("Say which plan, for example `v 3`.".to_owned()),
        }
    }

    fn answer(
        &mut self,
        decision: UserDecision,
        id: Option<u64>,
        note: Option<&str>,
    ) -> String {
        let target = match id {
            Some(number) => ApprovalId(number),
            None => match self.workspace.sole_pending() {
                Some(only) => only,
                None if self.workspace.pending().is_empty() => return "Nothing is waiting for an answer.".to_owned(),
                None => return "Several approvals are waiting. Say which one, for example `a 7`.".to_owned(),
            },
        };
        let response = match note {
            Some(note) => self.workspace.deny_with_note(target, note),
            None => self.workspace.resolve(target, decision),
        };
        match response {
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
        if let Some(approval) = self.viewed() {
            return board::render_plan(&approval.into(), self.clock.now_ms(), width);
        }
        let mut text =
            board::render(&self.workspace.snapshot(), self.clock.now_ms(), width);
        text.push_str(&match &self.rules_status {
            RulesStatus::Absent => "Rules: none found, so every unknown request asks you. Create them with `automexia agent rules init`.\n".to_owned(),
            RulesStatus::Loaded { rules } => format!("Rules: {rules} loaded.\n"),
            RulesStatus::Invalid(error) => format!("Rules: {} Previous rules stay in force.\n", board::sanitize(error, 160)),
        });
        if !matches!(self.managed, Managed::NotConfigured) {
            text.push_str(&format!(
                "Managed policy: {}.\n",
                board::sanitize(&self.managed.describe(), 240)
            ));
        }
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

    /// Re-read the rule file and the managed folder when they changed. A bad
    /// rule file never replaces good rules, and a managed folder that cannot be
    /// trusted only ever makes the rules stricter.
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
        let user_changed = self.refresh_user_rules(force);
        let managed_changed = self.refresh_managed(force);
        if user_changed || managed_changed {
            self.apply_policy();
            self.dirty = true;
        }
    }

    /// Returns `true` when the person's rules were replaced.
    fn refresh_user_rules(&mut self, force: bool) -> bool {
        let Some(path) = self.rules_path.clone() else {
            return false;
        };
        let stamp = fs::metadata(&path)
            .ok()
            .and_then(|m| Some((m.modified().ok()?, m.len())));
        if stamp == self.rules_stamp && !force {
            return false;
        }
        self.rules_stamp = stamp;
        let status = match fs::read_to_string(&path) {
            Ok(text) => match RuleSet::parse(&text) {
                Ok(rules) => {
                    let count = rules.rule_count();
                    self.user_rules = rules;
                    RulesStatus::Loaded { rules: count }
                }
                Err(error) => RulesStatus::Invalid(error.to_string()),
            },
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                self.user_rules = RuleSet::default();
                RulesStatus::Absent
            }
            Err(error) => {
                RulesStatus::Invalid(format!("cannot read the rule file: {error}."))
            }
        };
        self.rules_status = status;
        true
    }

    /// Returns `true` when the managed folder was read again.
    fn refresh_managed(&mut self, force: bool) -> bool {
        let Some(dir) = self.managed_dir.clone() else {
            return false;
        };
        let stamp = managed::stamp(&dir);
        if self.managed_stamp == Some(stamp) && !force {
            return false;
        }
        self.managed_stamp = Some(stamp);
        self.managed = managed::load(&dir);
        true
    }

    /// Put the policy in force: the person's rules, layered under the managed
    /// policy when one is verified, tightened when one cannot be trusted.
    fn apply_policy(&mut self) {
        let effective = match &self.managed {
            Managed::NotConfigured => self.user_rules.clone(),
            Managed::Enforced(enforced) => {
                RuleSet::layered(&enforced.rules, &self.user_rules, enforced.user_allow)
            }
            Managed::Untrusted(_) => self.user_rules.tightened(),
        };
        self.workspace.set_policy(effective);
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
                    plan: None,
                    echo: None,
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
    fn an_interrupted_turn_releases_the_hook_that_waits_for_its_card() {
        let mut f = fixture(None);
        let request = bash_request(EventKind::PermissionRequest, "make");
        f.spool.submit(&request).unwrap();
        f.host.pump();
        assert_eq!(f.host.workspace().pending().len(), 1);
        let mut interrupt = bash_request(EventKind::Interrupt, "");
        interrupt.event.tool = None;
        f.spool.submit(&interrupt).unwrap();
        assert!(f.host.pump());
        // The card is gone, the hook is told to stand down, and an answer typed
        // afterwards finds nothing to answer.
        assert!(f.host.workspace().pending().is_empty());
        assert_eq!(answer(&f.spool, &request), Outcome::Defer);
        assert!(f
            .host
            .command(BoardCommand::Approve(Some(1)))
            .unwrap()
            .contains("No approval"));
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

    const MANAGED_POLICY: &str = r#"
version = 1
[[rule]]
id = "no-deploy"
action = "deny"
tool = "Bash"
command = ["make deploy"]
reason = "Deploys go through CI."
"#;

    fn signer() -> ed25519_dalek::SigningKey {
        ed25519_dalek::SigningKey::from_bytes(&[11; 32])
    }

    /// A host with the person's rules allowing `make`, and a managed folder.
    fn managed_fixture(setup: impl FnOnce(&std::path::Path)) -> (Fixture, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let rules_path = dir.path().join("rules.toml");
        fs::write(
            &rules_path,
            "version = 1\n[[rule]]\naction = \"allow\"\ntool = \"Bash\"\ncommand = \"make\"\n",
        )
        .unwrap();
        let managed_dir = dir.path().join("managed");
        setup(&managed_dir);
        let spool = Spool::new(dir.path().join("spool"));
        let time = Rc::new(Cell::new(10_000));
        let clock = TestClock(time.clone());
        let workspace =
            Workspace::new(RuleSet::default(), MemoryAuditLog::default(), clock.clone());
        let host = Host::start_managed(
            spool.clone(),
            workspace,
            clock,
            42,
            Some(rules_path.clone()),
            Some(managed_dir.clone()),
        )
        .unwrap();
        (
            Fixture {
                _dir: dir,
                spool,
                host,
                time,
                rules: rules_path,
            },
            managed_dir,
        )
    }

    fn publish_managed(dir: &std::path::Path, policy: &str) {
        let key = signer();
        let manifest =
            crate::managed::sign(policy.as_bytes(), &key, crate::policy::UserAllow::Keep)
                .unwrap();
        crate::managed::publish(dir, policy.as_bytes(), &manifest).unwrap();
        fs::write(
            dir.join(crate::managed::TRUSTED_KEYS_FILE),
            format!(
                "version = 1\n{}",
                crate::managed::trusted_key_entry(&key.verifying_key(), "test")
            ),
        )
        .unwrap();
    }

    #[test]
    fn without_a_managed_folder_nothing_changes() {
        let (mut f, _) = managed_fixture(|_| {});
        assert!(matches!(f.host.managed(), Managed::NotConfigured));
        assert!(!f.host.render(100).contains("Managed policy"));
        let request = bash_request(EventKind::PermissionRequest, "make deploy");
        f.spool.submit(&request).unwrap();
        f.host.pump();
        assert_eq!(answer(&f.spool, &request), Outcome::Allow);
    }

    #[test]
    fn a_managed_denial_beats_the_persons_allow() {
        let (mut f, _) = managed_fixture(|dir| publish_managed(dir, MANAGED_POLICY));
        assert!(matches!(f.host.managed(), Managed::Enforced(_)));
        assert!(f.host.render(100).contains("Managed policy: 1 rules"));
        let denied = bash_request(EventKind::PermissionRequest, "make deploy");
        f.spool.submit(&denied).unwrap();
        let allowed = bash_request(EventKind::PermissionRequest, "make test");
        f.spool.submit(&allowed).unwrap();
        f.host.pump();
        match answer(&f.spool, &denied) {
            Outcome::Deny { reason } => assert_eq!(reason, "Deploys go through CI."),
            other => panic!("expected a denial, got {other:?}"),
        }
        assert_eq!(answer(&f.spool, &allowed), Outcome::Allow);
    }

    #[test]
    fn an_untrusted_managed_folder_makes_every_call_ask() {
        let (mut f, _) = managed_fixture(|dir| {
            publish_managed(dir, MANAGED_POLICY);
            fs::write(dir.join(crate::managed::POLICY_FILE), "version = 1\n").unwrap();
        });
        assert!(matches!(f.host.managed(), Managed::Untrusted(_)));
        let request = bash_request(EventKind::PermissionRequest, "make test");
        f.spool.submit(&request).unwrap();
        f.host.pump();
        // The person allowed `make`, but with an untrusted policy it asks.
        assert_eq!(f.host.workspace().pending().len(), 1);
        let screen = f.host.render(100);
        assert!(screen.contains("Managed policy: not trusted"));
        assert!(screen.contains("Every call asks"));
    }

    #[test]
    fn the_managed_folder_is_followed_while_the_board_runs() {
        let (mut f, dir) = managed_fixture(|_| {});
        assert!(matches!(f.host.managed(), Managed::NotConfigured));

        publish_managed(&dir, MANAGED_POLICY);
        f.time.set(13_000);
        f.host.pump();
        assert!(matches!(f.host.managed(), Managed::Enforced(_)));
        let request = bash_request(EventKind::PermissionRequest, "make deploy");
        f.spool.submit(&request).unwrap();
        f.host.pump();
        assert!(matches!(answer(&f.spool, &request), Outcome::Deny { .. }));

        // Someone edits the signed file: the policy no longer verifies.
        fs::write(
            dir.join(crate::managed::POLICY_FILE),
            "version = 1\ndefault = \"defer\"\n",
        )
        .unwrap();
        f.time.set(16_000);
        f.host.pump();
        assert!(matches!(f.host.managed(), Managed::Untrusted(_)));
        let after = bash_request(EventKind::PermissionRequest, "make test");
        f.spool.submit(&after).unwrap();
        f.host.pump();
        assert_eq!(f.host.workspace().pending().len(), 1);

        // Removing the folder's policy files returns to the persons rules.
        fs::remove_file(dir.join(crate::managed::POLICY_FILE)).unwrap();
        fs::remove_file(dir.join(crate::managed::MANIFEST_FILE)).unwrap();
        f.time.set(19_000);
        f.host.pump();
        assert!(matches!(f.host.managed(), Managed::NotConfigured));
    }

    #[test]
    fn a_bad_rule_edit_still_keeps_the_managed_layer() {
        let (mut f, _) = managed_fixture(|dir| publish_managed(dir, MANAGED_POLICY));
        fs::write(&f.rules, "version = 1\nnonsense = true").unwrap();
        f.time.set(20_000);
        f.host.pump();
        assert!(matches!(f.host.rules_status(), RulesStatus::Invalid(_)));
        let request = bash_request(EventKind::PermissionRequest, "make deploy");
        f.spool.submit(&request).unwrap();
        f.host.pump();
        assert!(matches!(answer(&f.spool, &request), Outcome::Deny { .. }));
    }

    #[test]
    fn a_plan_is_read_in_full_and_sent_back_with_a_note() {
        let mut f = fixture(None);
        let mut request = bash_request(EventKind::PermissionRequest, "unused");
        let plan = (1..=30).map(|n| format!("step {n}")).collect::<Vec<_>>();
        request.event.tool = Some(ToolCall {
            name: "ExitPlanMode".into(),
            command: None,
            paths: vec![],
            plan: Some(plan.join("\n")),
            echo: None,
        });
        f.spool.submit(&request).unwrap();
        assert!(f.host.pump());
        let board = f.host.render(80);
        assert!(board.contains("proposes a plan"), "{board}");
        assert!(board.contains("20 more line(s): v 1 shows all"), "{board}");
        assert!(!board.contains("step 30"), "{board}");

        assert!(!f.host.holds_still());
        assert_eq!(f.host.command(BoardCommand::View(None)), None);
        assert!(f.host.holds_still());
        assert!(f.host.render(80).contains("step 30"));
        assert_eq!(f.host.command(BoardCommand::View(None)), None);
        assert!(!f.host.render(80).contains("step 30"));

        f.host.command(BoardCommand::View(Some(1)));
        let said = f
            .host
            .command(BoardCommand::DenyWith(None, "smaller steps".into()));
        assert_eq!(said.as_deref(), Some("Denied #1."));
        assert!(!f.host.holds_still());
        assert_eq!(
            answer(&f.spool, &request),
            Outcome::Deny {
                reason: "Denied in Automexia: smaller steps".into()
            }
        );
        assert_eq!(
            f.host.command(BoardCommand::View(None)).as_deref(),
            Some("No card has a plan to show.")
        );
    }
}
