//! The host's use cases: handle an agent event, answer an approval, expire the
//! ones nobody answered.
//!
//! [`Workspace`] owns the rules, the per-pane state, the approval queue and the
//! audit sink. It reads time only through [`Clock`], so every path is testable
//! without sleeping, and it performs no I/O except through the audit sink.

use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::agent::{AgentKind, PaneId};
use crate::approval::{
    ApprovalFields, ApprovalId, ApprovalQueue, PendingApproval, Resolution, Resolved,
    UserDecision,
};
use crate::audit::{AuditEntry, AuditSink};
use crate::command;
use crate::event::{EventKind, HookEvent, Outcome, ToolClass};
use crate::policy::{self, Decision, RuleSet, TimeoutAction, Verdict};
use crate::protocol::{HookRequest, HookResponse, RequestId, PROTOCOL_VERSION};
use crate::registry::{AgentPane, AgentRegistry, Overlap};

/// Command text kept in the audit log and on the board, in bytes.
const MAX_RECORDED_COMMAND_BYTES: usize = 1024;
/// Command text a card in the window may show, in bytes.
const MAX_SHOWN_COMMAND_BYTES: usize = 16 * 1024;
const MAX_RECORDED_PATHS: usize = 8;
/// A pane that sends nothing for this long is assumed to be gone.
const PANE_SILENCE_TTL_MS: u64 = 6 * 60 * 60 * 1000;

/// Source of the current time, in milliseconds since the Unix epoch.
pub trait Clock {
    fn now_ms(&self) -> u64;
}

#[derive(Clone, Copy, Debug, Default)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now_ms(&self) -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |elapsed| {
                u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX)
            })
    }
}

/// What the host must do after an event.
#[derive(Debug, Eq, PartialEq)]
pub enum Handled {
    /// Send this answer to the hook process now.
    Reply(HookResponse),
    /// A card is waiting for the user; the answer comes later.
    Pending(ApprovalId),
    /// Nothing to send: the event only updated state.
    Silent,
}

/// What a viewer needs: published after every change.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StateSnapshot {
    pub v: u32,
    pub updated_ms: u64,
    pub panes: Vec<AgentPane>,
    pub pending: Vec<PendingSummary>,
    /// Files that more than one running agent has changed.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub overlaps: Vec<Overlap>,
    /// Audit records that could not be written since the host started.
    pub audit_errors: u64,
    pub last_audit_error: Option<String>,
}

/// An approval as a viewer sees it.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PendingSummary {
    pub id: u64,
    pub pane: PaneId,
    pub agent: AgentKind,
    pub tool: String,
    pub command: Option<String>,
    pub paths: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan: Option<String>,
    pub cwd: Option<String>,
    pub risk: policy::Risk,
    pub risk_reason: Option<String>,
    pub rule: Option<String>,
    pub created_ms: u64,
    pub deadline_ms: u64,
}

impl From<&PendingApproval> for PendingSummary {
    fn from(approval: &PendingApproval) -> Self {
        let fields = &approval.fields;
        Self {
            id: approval.id.0,
            pane: fields.pane.clone(),
            agent: fields.agent,
            tool: fields.tool.clone(),
            command: fields.command.clone(),
            paths: fields.paths.clone(),
            plan: fields.plan.clone(),
            cwd: fields.cwd.clone(),
            risk: fields.risk,
            risk_reason: fields.risk_reason.clone(),
            rule: fields.rule.clone(),
            created_ms: approval.created_ms,
            deadline_ms: approval.deadline_ms,
        }
    }
}

pub struct Workspace<A: AuditSink, C: Clock> {
    policy: RuleSet,
    registry: AgentRegistry,
    queue: ApprovalQueue,
    audit: A,
    clock: C,
    audit_errors: u64,
    last_audit_error: Option<String>,
    /// Answers owed to hook processes whose card went stale. They leave with
    /// the next [`Workspace::tick`], so [`Workspace::handle`] keeps a single
    /// reply. The queue's capacity bounds how many can wait here.
    outbox: Vec<HookResponse>,
}

impl<A: AuditSink, C: Clock> Workspace<A, C> {
    pub fn new(policy: RuleSet, audit: A, clock: C) -> Self {
        Self {
            policy,
            registry: AgentRegistry::default(),
            queue: ApprovalQueue::default(),
            audit,
            clock,
            audit_errors: 0,
            last_audit_error: None,
            outbox: Vec::new(),
        }
    }

    /// Replace the rules, for example after the rule file changed. Approvals
    /// already waiting keep the deadline they were given.
    pub fn set_policy(&mut self, policy: RuleSet) {
        self.policy = policy;
    }

    pub fn policy(&self) -> &RuleSet {
        &self.policy
    }

    pub fn pending(&self) -> Vec<&PendingApproval> {
        self.queue.ordered()
    }

    pub fn sole_pending(&self) -> Option<ApprovalId> {
        self.queue.sole()
    }

    pub fn panes(&self) -> Vec<AgentPane> {
        self.registry.snapshot()
    }

    pub fn audit_errors(&self) -> u64 {
        self.audit_errors
    }

    pub fn audit_sink(&self) -> &A {
        &self.audit
    }

    pub fn snapshot(&self) -> StateSnapshot {
        StateSnapshot {
            v: PROTOCOL_VERSION,
            updated_ms: self.clock.now_ms(),
            panes: self.registry.snapshot(),
            pending: self
                .queue
                .ordered()
                .into_iter()
                .map(PendingSummary::from)
                .collect(),
            overlaps: self.registry.overlaps(),
            audit_errors: self.audit_errors,
            last_audit_error: self.last_audit_error.clone(),
        }
    }

    pub fn handle(&mut self, request: HookRequest) -> Handled {
        let now = self.clock.now_ms();
        let HookRequest {
            id, pane, event, ..
        } = request;
        // An agent that ended its turn no longer waits for a card of that
        // turn, whether it finished, failed, was interrupted or went away. The
        // card is withdrawn first so the pane takes the state the event gives.
        if ends_turn(event.kind) {
            self.withdraw_stale(&pane);
        }
        // A full registry never blocks an answer; the pane simply is not listed.
        let _ = self.registry.observe(&pane, &event, now);
        match event.kind {
            EventKind::SessionStart => self.note("session.started", &pane, &event, None),
            EventKind::SessionEnd => self.note("session.ended", &pane, &event, None),
            EventKind::StopFailure => self.note("turn.failed", &pane, &event, None),
            EventKind::Interrupt => self.note("turn.interrupted", &pane, &event, None),
            EventKind::PreTool => return self.on_pre_tool(id, &pane, &event),
            EventKind::PermissionRequest => {
                return self.on_permission_request(id, &pane, event)
            }
            _ => {}
        }
        Handled::Silent
    }

    fn on_pre_tool(
        &mut self,
        id: RequestId,
        pane: &PaneId,
        event: &HookEvent,
    ) -> Handled {
        let Some(tool) = &event.tool else {
            return Handled::Reply(HookResponse::new(id, Outcome::Defer));
        };
        let verdict = self.policy.evaluate(tool);
        if verdict.decision == Decision::Deny {
            self.note(
                "tool.requested",
                pane,
                event,
                Some(("deny", source_of(&verdict))),
            );
            let reason = verdict
                .reason
                .unwrap_or_else(|| blocked_reason(verdict.rule.as_deref()));
            return Handled::Reply(HookResponse::new(id, Outcome::Deny { reason }));
        }
        if tool.class() == ToolClass::FileWrite {
            let cwd = event.cwd.as_deref();
            self.registry.writes(pane, cwd, &tool.paths);
        }
        self.note(
            "tool.requested",
            pane,
            event,
            Some(("pass", source_of(&verdict))),
        );
        Handled::Reply(HookResponse::new(id, Outcome::Defer))
    }

    fn on_permission_request(
        &mut self,
        id: RequestId,
        pane: &PaneId,
        event: HookEvent,
    ) -> Handled {
        let Some(tool) = event.tool.clone() else {
            return Handled::Reply(HookResponse::new(id, Outcome::Defer));
        };
        let mut verdict = self.policy.evaluate(&tool);
        // A rule may not approve what the person has to read first.
        if verdict.decision == Decision::Allow && tool.needs_person() {
            verdict.decision = Decision::Ask;
            verdict.rule = None;
        }
        let source = source_of(&verdict);
        let outcome = match verdict.decision {
            Decision::Allow => Outcome::Allow,
            Decision::Deny => Outcome::Deny {
                reason: verdict
                    .reason
                    .clone()
                    .unwrap_or_else(|| blocked_reason(verdict.rule.as_deref())),
            },
            Decision::Defer => Outcome::Defer,
            Decision::Ask => {
                let assessment = policy::assess(&tool);
                let command = tool.command.as_deref().map(recorded_command);
                let full_command =
                    full_command(tool.command.as_deref(), command.as_deref());
                let fields = ApprovalFields {
                    request_id: id.clone(),
                    pane: pane.clone(),
                    agent: event.agent,
                    tool: tool.name.clone(),
                    command,
                    full_command,
                    paths: tool
                        .paths
                        .iter()
                        .take(MAX_RECORDED_PATHS)
                        .cloned()
                        .collect(),
                    more_paths: tool.paths.len().saturating_sub(MAX_RECORDED_PATHS),
                    plan: tool.plan.as_deref().map(recorded_plan),
                    cwd: event.cwd.clone(),
                    risk: assessment.risk,
                    risk_reason: assessment.reason.map(str::to_owned),
                    rule: verdict.rule.clone(),
                };
                let now = self.clock.now_ms();
                let timeout_ms =
                    u64::try_from(self.policy.approval_timeout().as_millis())
                        .unwrap_or(u64::MAX);
                return match self.queue.enqueue(fields, now, timeout_ms) {
                    Ok(approval) => {
                        self.registry.approval_opened(pane, now);
                        self.note(
                            "approval.requested",
                            pane,
                            &event,
                            Some(("ask", source)),
                        );
                        Handled::Pending(approval)
                    }
                    Err(_) => {
                        self.note(
                            "approval.decided",
                            pane,
                            &event,
                            Some(("defer", "queue-full".to_owned())),
                        );
                        Handled::Reply(HookResponse::new(id, Outcome::Defer))
                    }
                };
            }
        };
        let label = match &outcome {
            Outcome::Allow => "allow",
            Outcome::Deny { .. } => "deny",
            Outcome::Defer => "defer",
        };
        self.note("approval.decided", pane, &event, Some((label, source)));
        Handled::Reply(HookResponse::new(id, outcome))
    }

    /// Record the user's answer to a card. Returns the answer for the agent, or
    /// `None` when the approval is gone (answered, expired or cancelled).
    pub fn resolve(
        &mut self,
        id: ApprovalId,
        decision: UserDecision,
    ) -> Option<HookResponse> {
        let resolved = self.queue.resolve(id, decision)?;
        Some(self.finish(resolved))
    }

    /// Deny a card and tell the agent why, so it can do better.
    pub fn deny_with_note(&mut self, id: ApprovalId, note: &str) -> Option<HookResponse> {
        let mut response = self.resolve(id, UserDecision::Deny)?;
        response.outcome = Outcome::Deny {
            reason: format!("Denied in Automexia: {note}"),
        };
        Some(response)
    }

    /// Answer what became stale and expire approvals past their deadline, and
    /// forget silent panes.
    pub fn tick(&mut self) -> Vec<HookResponse> {
        let now = self.clock.now_ms();
        self.registry.expire_silent(now, PANE_SILENCE_TTL_MS);
        let mut responses = std::mem::take(&mut self.outbox);
        let expired = self.queue.expire(now);
        responses.extend(expired.into_iter().map(|resolved| self.finish(resolved)));
        responses
    }

    /// Withdraw the cards of a pane whose agent moved on. Each hook process
    /// that still waits gets "no opinion", exactly as when the host stops.
    fn withdraw_stale(&mut self, pane: &PaneId) {
        for resolved in self.queue.cancel_pane(pane) {
            let response = self.finish(resolved);
            self.outbox.push(response);
        }
    }

    /// The pane's window went away: cancel its approvals and forget it.
    pub fn pane_closed(&mut self, pane: &PaneId) -> Vec<HookResponse> {
        let cancelled = self.queue.cancel_pane(pane);
        let responses = cancelled
            .into_iter()
            .map(|resolved| self.finish(resolved))
            .collect();
        self.registry.remove(pane);
        responses
    }

    /// The host is stopping: hand every waiting approval back to its agent.
    pub fn cancel_all(&mut self) -> Vec<HookResponse> {
        let cancelled = self.queue.cancel_all();
        cancelled
            .into_iter()
            .map(|resolved| self.finish(resolved))
            .collect()
    }

    fn finish(&mut self, resolved: Resolved) -> HookResponse {
        let Resolved {
            approval,
            resolution,
        } = resolved;
        let now = self.clock.now_ms();
        self.registry.approval_closed(&approval.fields.pane, now);
        let (outcome, label, source) = match resolution {
            Resolution::Approved => (Outcome::Allow, "allow", "user"),
            Resolution::Denied => (
                Outcome::Deny {
                    reason: "Denied in Automexia.".into(),
                },
                "deny",
                "user",
            ),
            Resolution::TimedOut => match self.policy.on_timeout() {
                TimeoutAction::Defer => (Outcome::Defer, "defer", "timeout"),
                TimeoutAction::Deny => (
                    Outcome::Deny {
                        reason: "Nobody answered in Automexia in time.".into(),
                    },
                    "deny",
                    "timeout",
                ),
            },
            Resolution::Cancelled => (Outcome::Defer, "defer", "cancelled"),
        };
        let fields = &approval.fields;
        self.record(AuditEntry {
            event: "approval.decided",
            pane: Some(fields.pane.to_string()),
            agent: fields.agent.id().to_owned(),
            session: None,
            tool: Some(fields.tool.clone()),
            command: fields.command.clone(),
            paths: fields.paths.clone(),
            decision: Some(label.to_owned()),
            source: Some(source.to_owned()),
        });
        HookResponse::new(fields.request_id.clone(), outcome)
    }

    fn note(
        &mut self,
        name: &'static str,
        pane: &PaneId,
        event: &HookEvent,
        decision: Option<(&str, String)>,
    ) {
        let tool = event.tool.as_ref();
        let (decision, source) =
            decision.map_or((None, None), |(d, s)| (Some(d.to_owned()), Some(s)));
        self.record(AuditEntry {
            event: name,
            pane: Some(pane.to_string()),
            agent: event.agent.id().to_owned(),
            session: event.session_id.clone(),
            tool: tool.map(|t| t.name.clone()),
            command: tool
                .and_then(|t| t.command.as_deref())
                .map(recorded_command),
            paths: tool
                .map(|t| t.paths.iter().take(MAX_RECORDED_PATHS).cloned().collect())
                .unwrap_or_default(),
            decision,
            source,
        });
    }

    fn record(&mut self, entry: AuditEntry) {
        let now = self.clock.now_ms();
        if let Err(error) = self.audit.append(entry, now) {
            self.audit_errors += 1;
            self.last_audit_error = Some(error.to_string());
        }
    }
}

/// Events that end the agent's turn or session, so nothing it asked before
/// them is still open.
fn ends_turn(kind: EventKind) -> bool {
    matches!(
        kind,
        EventKind::SessionStart
            | EventKind::Stop
            | EventKind::StopFailure
            | EventKind::Interrupt
            | EventKind::SessionEnd
    )
}

fn source_of(verdict: &Verdict) -> String {
    verdict
        .rule
        .as_ref()
        .map_or_else(|| "default".to_owned(), |rule| format!("rule:{rule}"))
}

fn blocked_reason(rule: Option<&str>) -> String {
    match rule {
        Some(rule) => format!("Blocked by Automexia rule {rule}."),
        None => "Blocked by Automexia.".to_owned(),
    }
}

/// A plan for its card, with secrets hidden and its layout kept.
fn recorded_plan(plan: &str) -> String {
    let lines: Vec<String> = plan
        .lines()
        .map(|line| {
            let indent = line.len() - line.trim_start().len();
            format!("{}{}", &line[..indent], command::redact_prose(line))
        })
        .collect();
    lines.join("\n")
}

/// Redacted and bounded command text for the board and the audit log.
fn recorded_command(command: &str) -> String {
    bounded_command(command::redact(command), MAX_RECORDED_COMMAND_BYTES)
}

/// The command as a card in the window shows it: redacted like the recorded
/// one, but long enough to be read before it is approved, and with its own line
/// breaks. `None` when the recorded text already reads the same, so that an
/// ordinary command is redacted only once.
fn full_command(command: Option<&str>, recorded: Option<&str>) -> Option<String> {
    let command = command?;
    let laid_out = command.starts_with(' ')
        || command.ends_with(' ')
        || command.contains("  ")
        || command.chars().any(|c| c != ' ' && c.is_whitespace());
    let cut = recorded.is_some_and(|recorded| recorded.ends_with('…'));
    (laid_out || cut).then(|| {
        bounded_command(
            command::redact_keeping_layout(command),
            MAX_SHOWN_COMMAND_BYTES,
        )
    })
}

fn bounded_command(mut text: String, limit: usize) -> String {
    if text.len() > limit {
        let mut end = limit;
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        text.truncate(end);
        text.push('…');
    }
    text
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;

    use super::*;
    use crate::audit::{AuditError, MemoryAuditLog};
    use crate::event::ToolCall;

    #[derive(Clone)]
    struct TestClock(Rc<Cell<u64>>);

    impl Clock for TestClock {
        fn now_ms(&self) -> u64 {
            self.0.get()
        }
    }

    const RULES: &str = r#"
version = 1
approval-timeout-secs = 10
[[rule]]
id = "git"
action = "allow"
tool = "Bash"
command = "git status"
[[rule]]
id = "no-sudo"
action = "deny"
tool = "Bash"
command = "sudo"
reason = "No sudo."
"#;

    fn setup(rules: &str) -> (Workspace<MemoryAuditLog, TestClock>, Rc<Cell<u64>>) {
        let time = Rc::new(Cell::new(1_000));
        let workspace = Workspace::new(
            RuleSet::parse(rules).unwrap(),
            MemoryAuditLog::default(),
            TestClock(time.clone()),
        );
        (workspace, time)
    }

    fn pane() -> PaneId {
        PaneId::new("inst-1").unwrap()
    }

    fn request(kind: EventKind, command: Option<&str>) -> HookRequest {
        HookRequest::new(
            pane(),
            HookEvent {
                agent: AgentKind::ClaudeCode,
                kind,
                session_id: Some("s1".into()),
                cwd: Some("/work".into()),
                tool: command.map(|c| ToolCall {
                    name: "Bash".into(),
                    command: Some(c.into()),
                    paths: vec![],
                    plan: None,
                    echo: None,
                }),
            },
        )
    }

    fn reply(handled: Handled) -> Outcome {
        match handled {
            Handled::Reply(response) => response.outcome,
            other => panic!("expected a reply, got {other:?}"),
        }
    }

    #[test]
    fn rules_answer_permission_requests_without_a_card() {
        let (mut ws, _) = setup(RULES);
        assert_eq!(
            reply(ws.handle(request(EventKind::PermissionRequest, Some("git status")))),
            Outcome::Allow
        );
        assert_eq!(
            reply(ws.handle(request(EventKind::PermissionRequest, Some("sudo ls")))),
            Outcome::Deny {
                reason: "No sudo.".into()
            }
        );
        assert!(ws.pending().is_empty());
        let sources: Vec<_> = ws
            .audit_sink()
            .records
            .iter()
            .map(|r| r.source.clone().unwrap())
            .collect();
        assert_eq!(sources, vec!["rule:git", "rule:no-sudo"]);
    }

    #[test]
    fn deny_rules_block_at_pre_tool_use_and_everything_else_passes() {
        let (mut ws, _) = setup(RULES);
        assert!(matches!(
            reply(ws.handle(request(EventKind::PreTool, Some("sudo rm x")))),
            Outcome::Deny { .. }
        ));
        assert_eq!(
            reply(ws.handle(request(EventKind::PreTool, Some("make")))),
            Outcome::Defer
        );
        assert_eq!(
            reply(ws.handle(request(EventKind::PreTool, Some("git status")))),
            Outcome::Defer
        );
        let decisions: Vec<_> = ws
            .audit_sink()
            .records
            .iter()
            .map(|r| r.decision.clone().unwrap())
            .collect();
        assert_eq!(decisions, vec!["deny", "pass", "pass"]);
    }

    #[test]
    fn unknown_requests_become_cards_that_the_user_answers() {
        let (mut ws, time) = setup(RULES);
        let handled =
            ws.handle(request(EventKind::PermissionRequest, Some("make deploy")));
        let Handled::Pending(id) = handled else {
            panic!("expected a card")
        };
        assert_eq!(ws.pending().len(), 1);
        assert_eq!(
            ws.panes()[0].state,
            crate::agent::AgentState::WaitingForUser
        );
        time.set(2_000);
        let answer = ws.resolve(id, UserDecision::Approve).unwrap();
        assert_eq!(answer.outcome, Outcome::Allow);
        assert!(ws.pending().is_empty());
        assert_eq!(ws.panes()[0].state, crate::agent::AgentState::Working);
        assert!(
            ws.resolve(id, UserDecision::Deny).is_none(),
            "an approval is answered once"
        );
        let events: Vec<_> = ws
            .audit_sink()
            .records
            .iter()
            .map(|r| {
                (
                    r.event.as_str(),
                    r.decision.clone().unwrap(),
                    r.source.clone().unwrap(),
                )
            })
            .collect();
        assert_eq!(
            events,
            vec![
                ("approval.requested", "ask".into(), "default".into()),
                ("approval.decided", "allow".into(), "user".into())
            ]
        );
    }

    #[test]
    fn denying_a_card_tells_the_agent() {
        let (mut ws, _) = setup(RULES);
        let Handled::Pending(id) =
            ws.handle(request(EventKind::PermissionRequest, Some("make")))
        else {
            panic!()
        };
        let answer = ws.resolve(id, UserDecision::Deny).unwrap();
        assert_eq!(
            answer.outcome,
            Outcome::Deny {
                reason: "Denied in Automexia.".into()
            }
        );
    }

    #[test]
    fn unanswered_cards_expire_by_policy() {
        let (mut ws, time) = setup(RULES);
        ws.handle(request(EventKind::PermissionRequest, Some("make")));
        time.set(1_000 + 9_999);
        assert!(ws.tick().is_empty());
        time.set(1_000 + 10_000);
        let answers = ws.tick();
        assert_eq!(answers.len(), 1);
        assert_eq!(answers[0].outcome, Outcome::Defer);
        let strict_rules = RULES.replace(
            "approval-timeout-secs = 10",
            "approval-timeout-secs = 10\non-timeout = \"deny\"",
        );
        let (mut strict, time) = setup(&strict_rules);
        strict.handle(request(EventKind::PermissionRequest, Some("make")));
        time.set(60_000);
        assert!(matches!(strict.tick()[0].outcome, Outcome::Deny { .. }));
        assert_eq!(
            strict
                .audit_sink()
                .records
                .last()
                .unwrap()
                .source
                .as_deref(),
            Some("timeout")
        );
    }

    #[test]
    fn closing_a_pane_cancels_its_cards() {
        let (mut ws, _) = setup(RULES);
        ws.handle(request(EventKind::PermissionRequest, Some("make")));
        let answers = ws.pane_closed(&pane());
        assert_eq!(answers.len(), 1);
        assert_eq!(answers[0].outcome, Outcome::Defer);
        assert!(ws.pending().is_empty() && ws.panes().is_empty());
        assert_eq!(
            ws.audit_sink().records.last().unwrap().source.as_deref(),
            Some("cancelled")
        );
    }

    #[test]
    fn a_flood_of_requests_cannot_grow_the_queue() {
        let (mut ws, _) = setup(RULES);
        let mut deferred = 0;
        for n in 0..(crate::approval::MAX_PENDING + 10) {
            match ws.handle(request(
                EventKind::PermissionRequest,
                Some(&format!("make {n}")),
            )) {
                Handled::Pending(_) => {}
                Handled::Reply(r) => {
                    assert_eq!(r.outcome, Outcome::Defer);
                    deferred += 1;
                }
                Handled::Silent => panic!(),
            }
        }
        assert_eq!(ws.pending().len(), crate::approval::MAX_PENDING);
        assert_eq!(deferred, 10);
        assert_eq!(
            ws.audit_sink().records.last().unwrap().source.as_deref(),
            Some("queue-full")
        );
    }

    #[test]
    fn secrets_never_reach_the_card_or_the_log() {
        let (mut ws, _) = setup(RULES);
        ws.handle(request(
            EventKind::PermissionRequest,
            Some("deploy --token hunter2 && curl https://u:pw@host/x"),
        ));
        let shown = ws.pending()[0].fields.command.clone().unwrap();
        assert!(
            !shown.contains("hunter2") && !shown.contains("pw@"),
            "{shown}"
        );
        for record in &ws.audit_sink().records {
            let line = serde_json::to_string(record).unwrap();
            assert!(
                !line.contains("hunter2") && !line.contains("u:pw"),
                "{line}"
            );
        }
    }

    #[test]
    fn lifecycle_events_update_state_and_are_logged_without_replies() {
        let (mut ws, _) = setup(RULES);
        assert_eq!(
            ws.handle(request(EventKind::SessionStart, None)),
            Handled::Silent
        );
        assert_eq!(ws.panes()[0].state, crate::agent::AgentState::Idle);
        assert_eq!(
            ws.handle(request(EventKind::UserPrompt, None)),
            Handled::Silent
        );
        assert_eq!(ws.panes()[0].state, crate::agent::AgentState::Working);
        ws.handle(request(EventKind::StopFailure, None));
        assert_eq!(ws.panes()[0].state, crate::agent::AgentState::Failed);
        ws.handle(request(EventKind::SessionEnd, None));
        let names: Vec<_> = ws
            .audit_sink()
            .records
            .iter()
            .map(|r| r.event.clone())
            .collect();
        assert_eq!(
            names,
            vec!["session.started", "turn.failed", "session.ended"]
        );
    }

    fn pending_card(ws: &mut Workspace<MemoryAuditLog, TestClock>) -> ApprovalId {
        match ws.handle(request(EventKind::PermissionRequest, Some("make"))) {
            Handled::Pending(id) => id,
            other => panic!("expected a card, got {other:?}"),
        }
    }

    #[test]
    fn ending_a_turn_withdraws_its_cards_and_frees_the_agent() {
        for kind in [
            EventKind::Interrupt,
            EventKind::Stop,
            EventKind::StopFailure,
            EventKind::SessionEnd,
            EventKind::SessionStart,
        ] {
            let (mut ws, _) = setup(RULES);
            let card = pending_card(&mut ws);
            assert_eq!(ws.pending().len(), 1);
            assert_eq!(ws.handle(request(kind, None)), Handled::Silent);
            assert!(ws.pending().is_empty(), "{kind:?} left a card behind");
            // The hook process that waits for that card is told to stand down.
            let responses = ws.tick();
            assert_eq!(responses.len(), 1, "{kind:?}");
            assert_eq!(responses[0].outcome, Outcome::Defer);
            assert!(ws.tick().is_empty());
            // A person who answers late finds nothing to answer.
            assert!(ws.resolve(card, UserDecision::Approve).is_none());
            assert!(
                ws.audit_sink()
                    .records
                    .iter()
                    .any(|r| r.event == "approval.decided"
                        && r.source.as_deref() == Some("cancelled")),
                "{kind:?} did not record the withdrawal"
            );
        }
    }

    #[test]
    fn an_interrupt_leaves_the_pane_idle_and_is_logged() {
        let (mut ws, _) = setup(RULES);
        ws.handle(request(EventKind::UserPrompt, None));
        let _ = pending_card(&mut ws);
        assert_eq!(
            ws.panes()[0].state,
            crate::agent::AgentState::WaitingForUser
        );
        ws.handle(request(EventKind::Interrupt, None));
        let panes = ws.panes();
        let pane = &panes[0];
        assert_eq!(pane.state, crate::agent::AgentState::Idle);
        assert_eq!(pane.pending_approvals, 0);
        assert!(ws
            .audit_sink()
            .records
            .iter()
            .any(|r| r.event == "turn.interrupted"));
    }

    #[test]
    fn other_panes_and_ordinary_events_keep_their_cards() {
        let (mut ws, _) = setup(RULES);
        let _ = pending_card(&mut ws);
        let other = HookRequest::new(
            PaneId::new("inst-2").unwrap(),
            HookEvent {
                agent: AgentKind::Codex,
                kind: EventKind::Interrupt,
                session_id: None,
                cwd: None,
                tool: None,
            },
        );
        ws.handle(other);
        for kind in [
            EventKind::UserPrompt,
            EventKind::PreTool,
            EventKind::PostTool,
        ] {
            ws.handle(request(kind, None));
        }
        assert_eq!(ws.pending().len(), 1);
        assert!(ws.tick().is_empty());
    }

    struct FailingSink;

    impl AuditSink for FailingSink {
        fn append(&mut self, _: AuditEntry, _: u64) -> Result<(), AuditError> {
            Err(AuditError::Locked)
        }
    }

    #[test]
    fn a_failing_audit_log_is_reported_but_never_changes_a_decision() {
        let mut ws =
            Workspace::new(RuleSet::parse(RULES).unwrap(), FailingSink, SystemClock);
        let outcome =
            reply(ws.handle(request(EventKind::PermissionRequest, Some("git status"))));
        assert_eq!(outcome, Outcome::Allow);
        assert_eq!(ws.audit_errors(), 1);
        assert!(ws.snapshot().last_audit_error.is_some());
    }

    #[test]
    fn the_snapshot_round_trips_as_json() {
        let (mut ws, _) = setup(RULES);
        ws.handle(request(EventKind::PermissionRequest, Some("make")));
        let snapshot = ws.snapshot();
        let json = serde_json::to_string(&snapshot).unwrap();
        assert_eq!(
            serde_json::from_str::<StateSnapshot>(&json).unwrap(),
            snapshot
        );
    }

    fn plan_request(plan: &str) -> HookRequest {
        let mut request = request(EventKind::PermissionRequest, Some("unused"));
        request.event.tool = Some(ToolCall {
            name: "ExitPlanMode".into(),
            command: None,
            paths: vec![],
            plan: Some(plan.into()),
            echo: None,
        });
        request
    }

    #[test]
    fn a_rule_that_allows_everything_still_shows_a_plan_to_the_person() {
        let (mut ws, _) =
            setup("version = 1\n[[rule]]\naction = \"allow\"\ntool = \"*\"\n");
        let plan = "1. Add it\n   - set API_TOKEN=abc123 first\n2. Keep basic auth";
        let Handled::Pending(id) = ws.handle(plan_request(plan)) else {
            panic!("a plan must become a card");
        };
        let card = PendingSummary::from(ws.pending()[0]);
        assert_eq!(card.rule, None);
        assert_eq!(card.risk, policy::Risk::Elevated);
        assert_eq!(
            card.plan.as_deref(),
            Some("1. Add it\n   - set API_TOKEN=[REDACTED] first\n2. Keep basic auth")
        );
        let answer = ws.deny_with_note(id, "add tests first").unwrap();
        assert_eq!(
            answer.outcome,
            Outcome::Deny {
                reason: "Denied in Automexia: add tests first".into()
            }
        );
        assert!(ws.deny_with_note(id, "again").is_none());
    }

    #[test]
    fn files_two_agents_set_out_to_write_reach_the_board() {
        let (mut ws, _) = setup(RULES);
        for (pane, tool) in [("inst-1", "Edit"), ("inst-2", "Write"), ("inst-3", "Read")]
        {
            let mut request = request(EventKind::PreTool, Some("unused"));
            request.pane = PaneId::new(pane).unwrap();
            request.event.tool = Some(ToolCall {
                name: tool.into(),
                command: None,
                paths: vec!["lib.rs".into()],
                plan: None,
                echo: None,
            });
            ws.handle(request);
        }
        let shared = ws.snapshot().overlaps;
        assert_eq!(shared.len(), 1);
        assert_eq!(shared[0].path, "/work/lib.rs");
        // Reading a file is not changing it.
        assert_eq!(shared[0].agents.len(), 2);
    }
}
