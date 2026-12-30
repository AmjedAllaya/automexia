//! The approvals waiting for the user.
//!
//! The queue is pure: callers pass the time in. It is bounded, so an agent that
//! floods requests cannot grow memory, and every entry leaves through exactly
//! one of four doors: approved, denied, timed out or cancelled.

use std::fmt;

use serde::Serialize;

use crate::agent::{AgentKind, PaneId};
use crate::policy::Risk;
use crate::protocol::RequestId;

/// Pending approvals the host will hold at once.
pub const MAX_PENDING: usize = 32;

/// Number shown to the user next to an approval, such as `#7`.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize)]
pub struct ApprovalId(pub u64);

impl fmt::Display for ApprovalId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "#{}", self.0)
    }
}

/// What the user needs to see to decide. Text is already redacted.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct ApprovalFields {
    pub request_id: RequestId,
    pub pane: PaneId,
    pub agent: AgentKind,
    pub tool: String,
    pub command: Option<String>,
    /// The whole command, redacted and bounded, for a person who reads it
    /// before they answer. Kept in memory only: the state file and the audit
    /// log keep the shorter `command`.
    #[serde(skip)]
    pub full_command: Option<String>,
    pub paths: Vec<String>,
    /// How many paths `paths` leaves out.
    #[serde(skip)]
    pub more_paths: usize,
    /// A proposed plan, for the person to read before answering.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan: Option<String>,
    pub cwd: Option<String>,
    pub risk: Risk,
    pub risk_reason: Option<String>,
    /// The `ask` rule that raised the card, if a rule did.
    pub rule: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct PendingApproval {
    pub id: ApprovalId,
    #[serde(flatten)]
    pub fields: ApprovalFields,
    pub created_ms: u64,
    pub deadline_ms: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UserDecision {
    Approve,
    Deny,
}

/// How an approval ended.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Resolution {
    Approved,
    Denied,
    TimedOut,
    /// The pane went away before the user answered.
    Cancelled,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Resolved {
    pub approval: PendingApproval,
    pub resolution: Resolution,
}

/// The queue holds [`MAX_PENDING`] approvals already.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct QueueFull;

#[derive(Debug)]
pub struct ApprovalQueue {
    next_id: u64,
    pending: Vec<PendingApproval>,
    capacity: usize,
}

impl Default for ApprovalQueue {
    fn default() -> Self {
        Self::with_capacity(MAX_PENDING)
    }
}

impl ApprovalQueue {
    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            next_id: 1,
            pending: Vec::new(),
            capacity,
        }
    }

    pub fn enqueue(
        &mut self,
        fields: ApprovalFields,
        now_ms: u64,
        timeout_ms: u64,
    ) -> Result<ApprovalId, QueueFull> {
        if self.pending.len() >= self.capacity {
            return Err(QueueFull);
        }
        let id = ApprovalId(self.next_id);
        self.next_id += 1;
        self.pending.push(PendingApproval {
            id,
            fields,
            created_ms: now_ms,
            deadline_ms: now_ms.saturating_add(timeout_ms),
        });
        Ok(id)
    }

    /// Pending approvals, riskiest first and oldest first within a level.
    pub fn ordered(&self) -> Vec<&PendingApproval> {
        let mut view: Vec<_> = self.pending.iter().collect();
        view.sort_by(|a, b| {
            b.fields
                .risk
                .cmp(&a.fields.risk)
                .then(a.created_ms.cmp(&b.created_ms))
                .then(a.id.cmp(&b.id))
        });
        view
    }

    pub fn get(&self, id: ApprovalId) -> Option<&PendingApproval> {
        self.pending.iter().find(|approval| approval.id == id)
    }

    pub fn len(&self) -> usize {
        self.pending.len()
    }

    pub fn is_empty(&self) -> bool {
        self.pending.is_empty()
    }

    pub fn count_for(&self, pane: &PaneId) -> usize {
        self.pending
            .iter()
            .filter(|a| &a.fields.pane == pane)
            .count()
    }

    /// The only approval left, so a bare "approve" is unambiguous.
    pub fn sole(&self) -> Option<ApprovalId> {
        match self.pending.as_slice() {
            [only] => Some(only.id),
            _ => None,
        }
    }

    pub fn resolve(
        &mut self,
        id: ApprovalId,
        decision: UserDecision,
    ) -> Option<Resolved> {
        let resolution = match decision {
            UserDecision::Approve => Resolution::Approved,
            UserDecision::Deny => Resolution::Denied,
        };
        self.take(|approval| approval.id == id, resolution).pop()
    }

    /// Remove every approval whose deadline has passed.
    pub fn expire(&mut self, now_ms: u64) -> Vec<Resolved> {
        self.take(
            |approval| approval.deadline_ms <= now_ms,
            Resolution::TimedOut,
        )
    }

    /// Remove every approval, for example when the host is stopping.
    pub fn cancel_all(&mut self) -> Vec<Resolved> {
        self.take(|_| true, Resolution::Cancelled)
    }

    /// Remove every approval of a pane that no longer exists.
    pub fn cancel_pane(&mut self, pane: &PaneId) -> Vec<Resolved> {
        self.take(
            |approval| &approval.fields.pane == pane,
            Resolution::Cancelled,
        )
    }

    fn take(
        &mut self,
        matches: impl Fn(&PendingApproval) -> bool,
        resolution: Resolution,
    ) -> Vec<Resolved> {
        let (taken, kept): (Vec<_>, Vec<_>) = std::mem::take(&mut self.pending)
            .into_iter()
            .partition(|a| matches(a));
        self.pending = kept;
        taken
            .into_iter()
            .map(|approval| Resolved {
                approval,
                resolution,
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fields(pane: &str, risk: Risk) -> ApprovalFields {
        ApprovalFields {
            request_id: RequestId::new("0".repeat(32)).unwrap(),
            pane: PaneId::new(pane).unwrap(),
            agent: AgentKind::Codex,
            tool: "Bash".into(),
            command: Some("ls".into()),
            full_command: None,
            more_paths: 0,
            paths: Vec::new(),
            plan: None,
            cwd: None,
            risk,
            risk_reason: None,
            rule: None,
        }
    }

    #[test]
    fn approvals_get_increasing_numbers_and_leave_once() {
        let mut queue = ApprovalQueue::default();
        let a = queue.enqueue(fields("p-1", Risk::Low), 0, 1000).unwrap();
        let b = queue.enqueue(fields("p-2", Risk::Low), 5, 1000).unwrap();
        assert_eq!((a, b), (ApprovalId(1), ApprovalId(2)));
        assert_eq!(queue.sole(), None);
        let done = queue.resolve(a, UserDecision::Approve).unwrap();
        assert_eq!(done.resolution, Resolution::Approved);
        assert!(queue.resolve(a, UserDecision::Deny).is_none());
        assert_eq!(queue.sole(), Some(b));
    }

    #[test]
    fn the_queue_is_bounded() {
        let mut queue = ApprovalQueue::with_capacity(2);
        queue.enqueue(fields("p-1", Risk::Low), 0, 10).unwrap();
        queue.enqueue(fields("p-1", Risk::Low), 0, 10).unwrap();
        assert_eq!(
            queue.enqueue(fields("p-1", Risk::Low), 0, 10),
            Err(QueueFull)
        );
        assert_eq!(queue.len(), 2);
    }

    #[test]
    fn risky_and_older_approvals_come_first() {
        let mut queue = ApprovalQueue::default();
        let low = queue.enqueue(fields("p-1", Risk::Low), 0, 100).unwrap();
        let high = queue.enqueue(fields("p-2", Risk::High), 10, 100).unwrap();
        let low_late = queue.enqueue(fields("p-3", Risk::Low), 20, 100).unwrap();
        let order: Vec<_> = queue.ordered().iter().map(|a| a.id).collect();
        assert_eq!(order, vec![high, low, low_late]);
    }

    #[test]
    fn expired_and_cancelled_approvals_are_returned_exactly_once() {
        let mut queue = ApprovalQueue::default();
        queue.enqueue(fields("p-1", Risk::Low), 0, 100).unwrap();
        queue.enqueue(fields("p-2", Risk::Low), 50, 100).unwrap();
        assert!(queue.expire(99).is_empty());
        let expired = queue.expire(100);
        assert_eq!(expired.len(), 1);
        assert_eq!(expired[0].resolution, Resolution::TimedOut);
        let cancelled = queue.cancel_pane(&PaneId::new("p-2").unwrap());
        assert_eq!(cancelled[0].resolution, Resolution::Cancelled);
        assert!(queue.is_empty());
        assert!(queue.expire(u64::MAX).is_empty());
    }

    #[test]
    fn deadlines_saturate_instead_of_overflowing() {
        let mut queue = ApprovalQueue::default();
        let id = queue
            .enqueue(fields("p-1", Risk::Low), u64::MAX - 1, 100)
            .unwrap();
        assert_eq!(queue.get(id).unwrap().deadline_ms, u64::MAX);
    }
}
