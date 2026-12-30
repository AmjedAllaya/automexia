//! Answering approvals from the Automexia window.
//!
//! While the workspace is on and `cards` is not turned off, the application
//! watches the spool with a [`DecisionSession`] from this module: the window
//! is the host, so a waiting approval appears inside it with Allow and Deny,
//! and nothing else has to run. Rules, timeouts and the audit log work exactly
//! as they do with `agent board`, which can still take over: a window hosts
//! only while no other host runs, and steps back when a board asks.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use automexia_extension_api::decision::{
    DecisionAnswer, DecisionCard, DecisionProvider, DecisionSession, MAX_DECISION_CARDS,
};

use super::{environment, Shared};
use crate::agent::PaneId;
use crate::approval::PendingApproval;
use crate::audit::{AuditError, AuditLimits, FileAuditLog};
use crate::board::BoardCommand;
use crate::cadence::{PumpCadence, IDLE_INTERVAL};
use crate::host::Host;
use crate::policy::{Risk, RuleSet};
use crate::service::{SystemClock, Workspace};
use crate::spool::{Spool, HOST_STALE_AFTER};

/// How often a session that does not host looks whether it now can.
const HOST_CHECK_EVERY: Duration = Duration::from_secs(2);
/// How long a window stays back after a board asked to host.
const STEPPED_BACK_FOR: Duration = Duration::from_secs(5);
/// The pause while hosting with nothing happening. Hook processes wait on
/// this loop, so it stays short; a longer one saves nothing that matters.
const WINDOW_IDLE: Duration = Duration::from_millis(100);
/// The pause while another process hosts.
const WAITING: Duration = Duration::from_millis(500);

/// Numbers each host this process starts, so an answer meant for one host is
/// never applied to the next, whose approval numbers start again.
static HOSTS: AtomicU64 = AtomicU64::new(1);

pub(super) struct Provider(pub(super) Arc<Shared>);

impl DecisionProvider for Provider {
    fn wanted(&self) -> bool {
        let settings = self.0.settings.get();
        settings.enabled && settings.cards
    }

    fn open(&self) -> Box<dyn DecisionSession> {
        let places = self
            .0
            .instance
            .get_or_init(|| environment::discover(&self.0.facts))
            .as_ref()
            .and_then(|instance| {
                let facts = &self.0.facts;
                Some(Places {
                    spool: PathBuf::from(instance.spool_dir()),
                    audit: facts.audit_path()?,
                    rules: facts.rules_path(),
                    managed: facts.default_managed_dir(),
                    instance: instance.name().to_owned(),
                })
            });
        Box::new(Session::new(places))
    }
}

/// The files a session works with.
#[derive(Clone, Debug)]
struct Places {
    spool: PathBuf,
    audit: PathBuf,
    rules: Option<PathBuf>,
    managed: Option<PathBuf>,
    /// Names this Automexia in pane identifiers.
    instance: String,
}

struct Running {
    host: Host<FileAuditLog, SystemClock>,
    number: u64,
}

struct Session {
    /// `None` when this machine has nowhere to keep the workspace's state.
    places: Option<Places>,
    running: Option<Running>,
    next_attempt: Instant,
    cadence: PumpCadence,
    /// The longest the application waits before the next poll.
    pause: Duration,
    /// The waiting approvals may have changed since they were last returned.
    stale: bool,
    published: Vec<DecisionCard>,
    reported: Option<String>,
}

impl Session {
    fn new(places: Option<Places>) -> Self {
        Self {
            places,
            running: None,
            next_attempt: Instant::now(),
            cadence: PumpCadence::default(),
            pause: WAITING,
            stale: false,
            published: Vec::new(),
            reported: None,
        }
    }

    /// Become the host, unless another one is running.
    fn try_host(&mut self) {
        let Some(places) = &self.places else {
            return;
        };
        let spool = Spool::new(&places.spool);
        if spool.host(HOST_STALE_AFTER).is_some() || spool.takeover_requested() {
            return;
        }
        let audit = match FileAuditLog::open(&places.audit, AuditLimits::default()) {
            Ok(log) => log,
            // Another Automexia or a board holds it and is about to announce
            // itself.
            Err(AuditError::Locked) => return,
            Err(error) => {
                let problem = format!(
                    "the audit log {} cannot be opened: {error}; approvals are not shown until it is fixed or moved aside",
                    places.audit.display()
                );
                self.report(problem);
                return;
            }
        };
        let workspace = Workspace::new(RuleSet::default(), audit, SystemClock);
        let pid = std::process::id();
        match Host::start_managed(
            spool.clone(),
            workspace,
            SystemClock,
            pid,
            places.rules.clone(),
            places.managed.clone(),
        ) {
            Ok(host) => {
                if let Err(error) = spool.mark_window_host(pid) {
                    self.report(format!(
                        "`agent board` cannot take over from this window: {error}"
                    ));
                }
                self.running = Some(Running {
                    host,
                    number: HOSTS.fetch_add(1, Ordering::Relaxed),
                });
                self.stale = true;
            }
            Err(error) => {
                self.report(format!("approvals cannot be shown in the window: {error}"))
            }
        }
    }

    /// Stop hosting and hand every waiting approval back to its agent.
    fn step_back(&mut self) {
        if let Some(mut running) = self.running.take() {
            running.host.shutdown();
            if let Some(places) = &self.places {
                Spool::new(&places.spool).clear_window_host();
            }
            self.stale = true;
        }
    }

    fn report(&mut self, problem: String) {
        if self.reported.as_deref() != Some(problem.as_str()) {
            tracing::warn!("{problem}");
            self.reported = Some(problem);
        }
    }

    fn cards(&self) -> Vec<DecisionCard> {
        let (Some(running), Some(places)) = (&self.running, &self.places) else {
            return Vec::new();
        };
        running
            .host
            .workspace()
            .pending()
            .into_iter()
            .take(MAX_DECISION_CARDS)
            .map(|approval| card(approval, &places.instance, running.number))
            .collect()
    }
}

impl DecisionSession for Session {
    fn poll(&mut self) -> Option<Vec<DecisionCard>> {
        let mut active = false;
        let takeover = self.running.is_some()
            && self
                .places
                .as_ref()
                .is_some_and(|places| Spool::new(&places.spool).takeover_requested());
        if takeover {
            self.step_back();
            self.next_attempt = Instant::now() + STEPPED_BACK_FOR;
        } else if let Some(running) = &mut self.running {
            if running.host.pump() {
                active = true;
                self.stale = true;
            }
        } else if Instant::now() >= self.next_attempt {
            self.next_attempt = Instant::now() + HOST_CHECK_EVERY;
            self.try_host();
            if let Some(running) = &mut self.running {
                running.host.pump();
            }
        }
        self.pause = if self.running.is_none() {
            WAITING
        } else {
            match self.cadence.next(active, Instant::now()) {
                IDLE_INTERVAL => WINDOW_IDLE,
                quick => quick,
            }
        };
        if !std::mem::take(&mut self.stale) {
            return None;
        }
        let cards = self.cards();
        if cards == self.published {
            return None;
        }
        self.published = cards.clone();
        Some(cards)
    }

    fn poll_after(&self) -> Duration {
        self.pause
    }

    fn answer(&mut self, id: u64, answer: DecisionAnswer) {
        let Some(running) = &mut self.running else {
            return;
        };
        let (number, approval) = (id >> 32, id & u64::from(u32::MAX));
        if number != running.number {
            return;
        }
        let command = match answer {
            DecisionAnswer::Allow => BoardCommand::Approve(Some(approval)),
            DecisionAnswer::Deny => BoardCommand::Deny(Some(approval)),
        };
        running.host.command(command);
        self.pause = self.cadence.next(true, Instant::now());
        self.stale = true;
    }

    fn close(&mut self) {
        self.step_back();
    }
}

/// What the person reads before answering `approval`.
fn card(approval: &PendingApproval, instance: &str, host: u64) -> DecisionCard {
    let fields = &approval.fields;
    let agent = fields.agent.display_name();
    let (title, body) = if let Some(plan) = &fields.plan {
        (
            format!("{agent} proposes a plan"),
            plan.trim_matches(['\n', '\r']).to_owned(),
        )
    } else if let Some(command) = fields.full_command.as_ref().or(fields.command.as_ref())
    {
        (format!("{agent} wants to run a command"), command.clone())
    } else {
        let mut body = fields.paths.join("\n");
        if fields.more_paths > 0 {
            body.push_str(&format!("\nand {} more", fields.more_paths));
        }
        let writes = matches!(
            fields.tool.as_str(),
            "Edit" | "Write" | "MultiEdit" | "NotebookEdit" | "apply_patch"
        );
        let title = if writes && fields.paths.len() + fields.more_paths > 1 {
            format!("{agent} wants to change files")
        } else if writes {
            format!("{agent} wants to change a file")
        } else {
            format!("{agent} wants to use {}", fields.tool)
        };
        (title, body)
    };
    let id = (host << 32) | (approval.id.0 & u64::from(u32::MAX));
    let mut card = DecisionCard::new(id, &title, &body);
    if fields.plan.is_none()
        && fields
            .full_command
            .as_deref()
            .is_some_and(|command| command.ends_with('…'))
    {
        card = card.with_cut_body();
    }
    if let Some(route) = route_of(&fields.pane, instance) {
        card = card.in_pane(route);
    }
    if let Some(cwd) = &fields.cwd {
        card = card.with_context(&format!("in {cwd}"));
    }
    if fields.plan.is_some() {
        card = card.with_warning("Allowing it starts the work in this plan.");
    } else if fields.risk == Risk::High {
        let reason = fields
            .risk_reason
            .as_deref()
            .unwrap_or("check it carefully");
        card = card.with_warning(&format!("High risk: {reason}."));
    }
    card
}

/// The pane's route when `pane` belongs to this Automexia.
fn route_of(pane: &PaneId, instance: &str) -> Option<usize> {
    if pane.instance() != instance {
        return None;
    }
    pane.as_str().split_once('-')?.1.parse().ok()
}

#[cfg(test)]
#[path = "cards_tests.rs"]
mod tests;
