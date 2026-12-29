//! The agent running in each pane and what it is doing.

use std::collections::{BTreeMap, VecDeque};

use serde::{Deserialize, Serialize};

use crate::agent::{AgentKind, AgentState, PaneId};
use crate::event::{EventKind, HookEvent};
use crate::policy::normalize_path;

/// Panes tracked at once.
pub const MAX_PANES: usize = 256;
/// Files remembered for each pane, the latest ones.
const MAX_CHANGED: usize = 128;
/// Shared files reported at once.
const MAX_OVERLAPS: usize = 32;

/// One pane that hosts an agent.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AgentPane {
    pub pane: PaneId,
    pub agent: AgentKind,
    pub state: AgentState,
    pub session_id: Option<String>,
    pub cwd: Option<String>,
    /// Name of the last tool, never its arguments.
    pub last_tool: Option<String>,
    pub pending_approvals: u32,
    pub updated_ms: u64,
}

/// One of the agents that changed a shared file.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sharer {
    pub pane: PaneId,
    pub agent: AgentKind,
}

/// A file that more than one running agent has changed.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Overlap {
    pub path: String,
    pub agents: Vec<Sharer>,
}

/// No room for another pane and none can be dropped.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RegistryFull;

/// The state an event leads to.
pub fn next_state(
    current: AgentState,
    kind: EventKind,
    pending_approvals: u32,
) -> AgentState {
    let waiting = pending_approvals > 0;
    match kind {
        EventKind::SessionStart => AgentState::Idle,
        EventKind::UserPrompt => AgentState::Working,
        EventKind::PreTool | EventKind::PostTool | EventKind::ToolFailed => {
            if waiting {
                AgentState::WaitingForUser
            } else {
                AgentState::Working
            }
        }
        EventKind::PermissionRequest | EventKind::NeedsInput => {
            AgentState::WaitingForUser
        }
        EventKind::Stop | EventKind::SessionEnd => AgentState::Finished,
        EventKind::StopFailure => AgentState::Failed,
        // The turn is over and the agent waits for the next prompt.
        EventKind::Interrupt => AgentState::Idle,
        EventKind::Other => current,
    }
}

#[derive(Debug, Default)]
pub struct AgentRegistry {
    panes: BTreeMap<PaneId, AgentPane>,
    /// The files each pane's session has set out to write.
    changed: BTreeMap<PaneId, VecDeque<String>>,
}

impl AgentRegistry {
    pub fn len(&self) -> usize {
        self.panes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.panes.is_empty()
    }

    pub fn get(&self, pane: &PaneId) -> Option<&AgentPane> {
        self.panes.get(pane)
    }

    /// Apply an event from `pane`, creating the record on first sight.
    pub fn observe(
        &mut self,
        pane: &PaneId,
        event: &HookEvent,
        now_ms: u64,
    ) -> Result<(), RegistryFull> {
        // A new or ended session starts from nothing.
        if matches!(event.kind, EventKind::SessionStart | EventKind::SessionEnd) {
            self.changed.remove(pane);
        }
        let record = self.record(pane, event.agent, now_ms)?;
        record.state = next_state(record.state, event.kind, record.pending_approvals);
        record.updated_ms = now_ms;
        if event.session_id.is_some() {
            record.session_id.clone_from(&event.session_id);
        }
        if event.cwd.is_some() {
            record.cwd.clone_from(&event.cwd);
        }
        if let Some(tool) = &event.tool {
            record.last_tool = Some(tool.name.clone());
        }
        Ok(())
    }

    /// Note that a process that looks like `agent` runs in `pane`, before any
    /// event has arrived. An existing record is left alone.
    pub fn note_detected(
        &mut self,
        pane: &PaneId,
        agent: AgentKind,
        now_ms: u64,
    ) -> Result<(), RegistryFull> {
        self.record(pane, agent, now_ms).map(|_| ())
    }

    pub fn approval_opened(&mut self, pane: &PaneId, now_ms: u64) {
        if let Some(record) = self.panes.get_mut(pane) {
            record.pending_approvals = record.pending_approvals.saturating_add(1);
            record.state = AgentState::WaitingForUser;
            record.updated_ms = now_ms;
        }
    }

    pub fn approval_closed(&mut self, pane: &PaneId, now_ms: u64) {
        if let Some(record) = self.panes.get_mut(pane) {
            record.pending_approvals = record.pending_approvals.saturating_sub(1);
            if record.pending_approvals == 0 && record.state == AgentState::WaitingForUser
            {
                record.state = AgentState::Working;
            }
            record.updated_ms = now_ms;
        }
    }

    pub fn remove(&mut self, pane: &PaneId) -> bool {
        self.changed.remove(pane);
        self.panes.remove(pane).is_some()
    }

    /// Note that the agent in `pane` sets out to write `paths`, relative to
    /// `cwd` unless they are absolute.
    pub fn writes(&mut self, pane: &PaneId, cwd: Option<&str>, paths: &[String]) {
        if !self.panes.contains_key(pane) {
            return;
        }
        let kept = self.changed.entry(pane.clone()).or_default();
        for path in paths {
            let Some(path) = absolute(cwd, path) else {
                continue;
            };
            kept.retain(|known| *known != path);
            if kept.len() >= MAX_CHANGED {
                kept.pop_front();
            }
            kept.push_back(path);
        }
    }

    /// Files that more than one pane's agent has written, by path.
    pub fn overlaps(&self) -> Vec<Overlap> {
        let mut by_path: BTreeMap<&str, Vec<Sharer>> = BTreeMap::new();
        for (pane, paths) in &self.changed {
            let Some(record) = self.panes.get(pane) else {
                continue;
            };
            for path in paths {
                by_path.entry(path).or_default().push(Sharer {
                    pane: pane.clone(),
                    agent: record.agent,
                });
            }
        }
        by_path
            .into_iter()
            .filter(|(_, agents)| agents.len() > 1)
            .take(MAX_OVERLAPS)
            .map(|(path, agents)| Overlap {
                path: path.to_owned(),
                agents,
            })
            .collect()
    }

    /// Forget panes that have been silent for `ttl_ms`; their window is gone.
    pub fn expire_silent(&mut self, now_ms: u64, ttl_ms: u64) -> usize {
        let before = self.panes.len();
        self.panes.retain(|_, record| {
            record.pending_approvals > 0
                || now_ms.saturating_sub(record.updated_ms) < ttl_ms
        });
        self.changed.retain(|pane, _| self.panes.contains_key(pane));
        before - self.panes.len()
    }

    /// Records for display: those that need the user first, then the newest.
    pub fn snapshot(&self) -> Vec<AgentPane> {
        let mut panes: Vec<_> = self.panes.values().cloned().collect();
        panes.sort_by(|a, b| {
            b.state
                .needs_attention()
                .cmp(&a.state.needs_attention())
                .then(b.updated_ms.cmp(&a.updated_ms))
                .then(a.pane.cmp(&b.pane))
        });
        panes
    }

    fn record(
        &mut self,
        pane: &PaneId,
        agent: AgentKind,
        now_ms: u64,
    ) -> Result<&mut AgentPane, RegistryFull> {
        let replace = self
            .panes
            .get(pane)
            .is_some_and(|existing| existing.agent != agent);
        if replace {
            self.remove(pane);
        }
        if !self.panes.contains_key(pane) {
            if self.panes.len() >= MAX_PANES {
                self.evict_one()?;
            }
            self.panes.insert(
                pane.clone(),
                AgentPane {
                    pane: pane.clone(),
                    agent,
                    state: AgentState::Unknown,
                    session_id: None,
                    cwd: None,
                    last_tool: None,
                    pending_approvals: 0,
                    updated_ms: now_ms,
                },
            );
        }
        self.panes.get_mut(pane).ok_or(RegistryFull)
    }

    /// Drop the quietest pane that is not working or waiting.
    fn evict_one(&mut self) -> Result<(), RegistryFull> {
        let victim = self
            .panes
            .values()
            .filter(|p| {
                matches!(
                    p.state,
                    AgentState::Unknown
                        | AgentState::Idle
                        | AgentState::Finished
                        | AgentState::Failed
                )
            })
            .filter(|p| p.pending_approvals == 0)
            .min_by_key(|p| p.updated_ms)
            .map(|p| p.pane.clone());
        victim
            .map(|pane| self.remove(&pane))
            .map(|_| ())
            .ok_or(RegistryFull)
    }
}

/// `path` as one spelling from the root, or `None` when its folder is unknown.
fn absolute(cwd: Option<&str>, path: &str) -> Option<String> {
    let rooted = path.starts_with(['/', '\\']) || path.get(1..2) == Some(":");
    let joined = if rooted {
        path.to_owned()
    } else {
        format!("{}/{path}", cwd?)
    };
    Some(normalize_path(&joined))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event::ToolCall;

    fn pane(id: &str) -> PaneId {
        PaneId::new(id).unwrap()
    }

    fn event(agent: AgentKind, kind: EventKind) -> HookEvent {
        HookEvent {
            agent,
            kind,
            session_id: Some("s".into()),
            cwd: Some("/w".into()),
            tool: None,
        }
    }

    #[test]
    fn a_turn_moves_through_the_states() {
        let mut registry = AgentRegistry::default();
        let p = pane("a-1");
        let steps = [
            (EventKind::SessionStart, AgentState::Idle),
            (EventKind::UserPrompt, AgentState::Working),
            (EventKind::PreTool, AgentState::Working),
            (EventKind::NeedsInput, AgentState::WaitingForUser),
            (EventKind::PostTool, AgentState::Working),
            (EventKind::Stop, AgentState::Finished),
            (EventKind::UserPrompt, AgentState::Working),
            (EventKind::StopFailure, AgentState::Failed),
            (EventKind::Other, AgentState::Failed),
            (EventKind::UserPrompt, AgentState::Working),
            (EventKind::Interrupt, AgentState::Idle),
        ];
        for (kind, expected) in steps {
            registry
                .observe(&p, &event(AgentKind::ClaudeCode, kind), 1)
                .unwrap();
            assert_eq!(registry.get(&p).unwrap().state, expected, "after {kind:?}");
        }
    }

    #[test]
    fn open_approvals_keep_the_pane_waiting() {
        let mut registry = AgentRegistry::default();
        let p = pane("a-1");
        registry
            .observe(
                &p,
                &event(AgentKind::Codex, EventKind::PermissionRequest),
                1,
            )
            .unwrap();
        registry.approval_opened(&p, 1);
        registry
            .observe(&p, &event(AgentKind::Codex, EventKind::PreTool), 2)
            .unwrap();
        assert_eq!(registry.get(&p).unwrap().state, AgentState::WaitingForUser);
        registry.approval_closed(&p, 3);
        assert_eq!(registry.get(&p).unwrap().state, AgentState::Working);
        registry.approval_closed(&p, 4);
        assert_eq!(registry.get(&p).unwrap().pending_approvals, 0);
    }

    #[test]
    fn detection_without_events_reports_no_status() {
        let mut registry = AgentRegistry::default();
        let p = pane("a-1");
        registry.note_detected(&p, AgentKind::Codex, 5).unwrap();
        assert_eq!(registry.get(&p).unwrap().state, AgentState::Unknown);
        registry
            .observe(&p, &event(AgentKind::Codex, EventKind::UserPrompt), 6)
            .unwrap();
        registry.note_detected(&p, AgentKind::Codex, 7).unwrap();
        assert_eq!(registry.get(&p).unwrap().state, AgentState::Working);
    }

    #[test]
    fn a_different_agent_in_the_same_pane_starts_a_fresh_record() {
        let mut registry = AgentRegistry::default();
        let p = pane("a-1");
        registry
            .observe(&p, &event(AgentKind::ClaudeCode, EventKind::UserPrompt), 1)
            .unwrap();
        registry
            .observe(&p, &event(AgentKind::Codex, EventKind::SessionStart), 2)
            .unwrap();
        let record = registry.get(&p).unwrap();
        assert_eq!(
            (record.agent, record.state),
            (AgentKind::Codex, AgentState::Idle)
        );
    }

    #[test]
    fn only_tool_names_are_kept() {
        let mut registry = AgentRegistry::default();
        let p = pane("a-1");
        let mut e = event(AgentKind::Codex, EventKind::PreTool);
        e.tool = Some(ToolCall {
            name: "Bash".into(),
            command: Some("secret".into()),
            paths: vec![],
            plan: None,
            echo: None,
        });
        registry.observe(&p, &e, 1).unwrap();
        assert_eq!(registry.get(&p).unwrap().last_tool.as_deref(), Some("Bash"));
        assert!(!format!("{:?}", registry.get(&p).unwrap()).contains("secret"));
    }

    #[test]
    fn the_registry_is_bounded_and_evicts_only_quiet_panes() {
        let mut registry = AgentRegistry::default();
        for n in 0..MAX_PANES {
            let id = pane(&format!("a-{n}"));
            registry
                .observe(
                    &id,
                    &event(AgentKind::Codex, EventKind::UserPrompt),
                    n as u64,
                )
                .unwrap();
        }
        // Everyone is working, so there is no room.
        assert_eq!(
            registry.observe(
                &pane("b-1"),
                &event(AgentKind::Codex, EventKind::Stop),
                999
            ),
            Err(RegistryFull)
        );
        registry
            .observe(
                &pane("a-3"),
                &event(AgentKind::Codex, EventKind::Stop),
                1000,
            )
            .unwrap();
        registry
            .observe(
                &pane("b-1"),
                &event(AgentKind::Codex, EventKind::Stop),
                1001,
            )
            .unwrap();
        assert_eq!(registry.len(), MAX_PANES);
        assert!(registry.get(&pane("a-3")).is_none());
        assert!(registry.get(&pane("b-1")).is_some());
    }

    #[test]
    fn silent_panes_expire_but_not_while_waiting_for_the_user() {
        let mut registry = AgentRegistry::default();
        registry
            .observe(&pane("a-1"), &event(AgentKind::Codex, EventKind::Stop), 0)
            .unwrap();
        registry
            .observe(
                &pane("a-2"),
                &event(AgentKind::Codex, EventKind::PermissionRequest),
                0,
            )
            .unwrap();
        registry.approval_opened(&pane("a-2"), 0);
        assert_eq!(registry.expire_silent(1000, 500), 1);
        assert!(registry.get(&pane("a-2")).is_some());
    }

    #[test]
    fn the_snapshot_lists_panes_that_need_the_user_first() {
        let mut registry = AgentRegistry::default();
        registry
            .observe(
                &pane("a-1"),
                &event(AgentKind::Codex, EventKind::UserPrompt),
                30,
            )
            .unwrap();
        registry
            .observe(
                &pane("a-2"),
                &event(AgentKind::Codex, EventKind::StopFailure),
                10,
            )
            .unwrap();
        registry
            .observe(&pane("a-3"), &event(AgentKind::Codex, EventKind::Stop), 20)
            .unwrap();
        let order: Vec<_> = registry
            .snapshot()
            .into_iter()
            .map(|p| p.pane.to_string())
            .collect();
        assert_eq!(order, vec!["a-2", "a-1", "a-3"]);
    }

    #[test]
    fn a_file_two_sessions_change_is_reported_until_one_ends() {
        let mut registry = AgentRegistry::default();
        let (a, b) = (pane("a-1"), pane("a-2"));
        for (id, agent) in [(&a, AgentKind::ClaudeCode), (&b, AgentKind::Codex)] {
            registry
                .observe(id, &event(agent, EventKind::UserPrompt), 1)
                .unwrap();
        }
        registry.writes(&a, Some("/w"), &["src/app.rs".into(), "/w/own.rs".into()]);
        registry.writes(&b, Some("/w/src"), &["./app.rs".into()]);
        registry.writes(&b, None, &["unknown.rs".into()]);
        assert_eq!(
            registry.overlaps(),
            [Overlap {
                path: "/w/src/app.rs".into(),
                agents: vec![
                    Sharer {
                        pane: a.clone(),
                        agent: AgentKind::ClaudeCode,
                    },
                    Sharer {
                        pane: b.clone(),
                        agent: AgentKind::Codex,
                    },
                ],
            }]
        );
        // A new session in the pane has changed nothing yet.
        registry
            .observe(&b, &event(AgentKind::Codex, EventKind::SessionStart), 2)
            .unwrap();
        assert!(registry.overlaps().is_empty());
        registry.writes(&b, Some("/w"), &["src/app.rs".into()]);
        assert_eq!(registry.overlaps().len(), 1);
        registry.remove(&a);
        assert!(registry.overlaps().is_empty());
    }

    #[test]
    fn only_the_latest_files_of_a_session_are_remembered() {
        let mut registry = AgentRegistry::default();
        let (a, b) = (pane("a-1"), pane("a-2"));
        for id in [&a, &b] {
            registry
                .observe(id, &event(AgentKind::Codex, EventKind::UserPrompt), 1)
                .unwrap();
        }
        let many: Vec<String> = (0..MAX_CHANGED + 1).map(|n| format!("f{n}")).collect();
        registry.writes(&a, Some("/w"), &many);
        registry.writes(&b, Some("/w"), &["f0".into(), "f1".into()]);
        let shared: Vec<_> = registry.overlaps().into_iter().map(|o| o.path).collect();
        assert_eq!(shared, ["/w/f1"]);
    }
}
