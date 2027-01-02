//! Servers marked in the SSH picker, to open side by side.
use super::*;
use automexia_ui_model::connection_hub::AccessibilityNode;

/// The most servers opened at once. Each gets a shell and a pane of its own, so
/// this bounds both, and a window holds no more that can still be read.
pub const MAX_SIDE_BY_SIDE: usize = 12;

/// A marked server with its command, prepared by the same checks as a review.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MarkedServer {
    pub name: String,
    pub command: String,
    pub production: bool,
}

/// The marked connections by id, in the order they were marked. They stay while
/// the search changes, so servers of several searches can be opened together.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Marks {
    pub ids: Vec<String>,
    /// How many of them are marked as production.
    pub production: usize,
}

impl Marks {
    pub fn count(&self) -> usize {
        self.ids.len()
    }

    pub fn has(&self, id: &str) -> bool {
        self.ids.iter().any(|marked| marked == id)
    }

    fn remove(&mut self, id: &str) {
        self.ids.retain(|marked| marked != id);
    }

    /// Add what is not marked yet, or nothing when that is more than fits.
    fn add(&mut self, ids: Vec<String>) -> bool {
        let new: Vec<_> = ids.into_iter().filter(|id| !self.has(id)).collect();
        if self.ids.len() + new.len() > MAX_SIDE_BY_SIDE {
            return false;
        }
        self.ids.extend(new);
        true
    }
}

impl ConnectionHubController {
    pub fn marks(&self) -> &Marks {
        &self.marks
    }

    /// Whether servers can be marked here: the picker's list is showing.
    pub fn can_mark(&self) -> bool {
        self.is_ssh_picker() && self.row_actions_available()
    }

    /// Whether Enter opens the marked servers: the picker shows its list, which
    /// may be empty for the text typed since.
    pub fn can_open_marked(&self) -> bool {
        self.marks.count() > 0
            && self.active
            && self.is_ssh_picker()
            && self.catalog_controls_visible()
            && !self.scan_notes_open
    }

    /// Mark the highlighted server, or take its mark away, and highlight the
    /// one after or before it.
    pub fn mark_and_move(&mut self, step: HubKey) {
        self.toggle_mark_at(self.interaction.selected_index);
        let said = self.direct_openssh_diagnostic;
        let _ = self.handle_key(step, Box::new(|| {}));
        self.direct_openssh_diagnostic = said;
    }

    /// Mark the server of a row, or take its mark away.
    pub fn toggle_mark_at(&mut self, row: usize) {
        if !self.can_mark() {
            return;
        }
        self.direct_openssh_diagnostic = match self.entry_at(row) {
            Some(entry) => {
                let id = entry.summary.id.clone();
                if self.marks.has(&id) {
                    self.marks.remove(&id);
                    None
                } else {
                    (!self.marks.add(vec![id])).then_some("connection-marks-full")
                }
            }
            None => Some("connection-mark-unsaved"),
        };
        self.count_marked_production();
    }

    /// Mark every server of the list, or unmark them when all of them are.
    pub fn toggle_listed_marks(&mut self) {
        if !self.can_mark() {
            return;
        }
        let listed = (0..self.projected_summaries.len())
            .filter_map(|row| self.entry_at(row))
            .map(|entry| entry.summary.id.clone())
            // One more than fits is enough to know that it does not.
            .take(MAX_SIDE_BY_SIDE + 1)
            .collect::<Vec<_>>();
        self.direct_openssh_diagnostic = if listed.is_empty() {
            Some("connection-mark-unsaved")
        } else if listed.iter().all(|id| self.marks.has(id)) {
            for id in &listed {
                self.marks.remove(id);
            }
            None
        } else {
            (!self.marks.add(listed)).then_some("connection-marks-full")
        };
        self.count_marked_production();
    }

    /// Take every mark away. Returns whether there was one.
    pub fn clear_marks(&mut self) -> bool {
        std::mem::take(&mut self.marks).count() > 0
    }

    /// The marked servers with their commands. One that cannot be prepared, or
    /// that is gone since, stops all of them and says so.
    pub fn marked_servers(&mut self) -> Option<Vec<MarkedServer>> {
        let servers = self
            .marks
            .ids
            .iter()
            .map(|id| {
                let summary = &self.catalog_entry(id)?.summary;
                let prepared = self.runtime.prepare_direct_openssh(id).ok()?;
                Some(MarkedServer {
                    name: summary.display_name.clone(),
                    command: prepared.user_owned_command(),
                    production: summary.is_production(),
                })
            })
            .collect::<Option<Vec<_>>>();
        if servers.is_none() {
            self.direct_openssh_diagnostic = Some("connection-marks-unprepared");
        }
        servers
    }

    /// Remember the use of every marked server, so those in use come first.
    pub fn record_marked_use(&self, now_ms: u64, wake: impl Fn() -> CompletionWake) {
        for entry in self
            .marks
            .ids
            .iter()
            .filter_map(|id| self.catalog_entry(id))
        {
            self.runtime.record_use(entry, now_ms, wake());
        }
    }

    /// Say why the marked servers were not opened.
    pub fn report_marks(&mut self, diagnostic: &'static str) {
        self.direct_openssh_diagnostic = Some(diagnostic);
    }

    /// Forget the marks of connections that are gone.
    pub(super) fn keep_known_marks(&mut self) {
        if self.marks.count() == 0 {
            return;
        }
        let mut marks = std::mem::take(&mut self.marks);
        marks.ids.retain(|id| self.catalog_entry(id).is_some());
        self.marks = marks;
        self.count_marked_production();
    }

    pub(super) fn describe_marks(&self, tree: &mut [AccessibilityNode]) {
        if self.marks.count() == 0 {
            return;
        }
        for node in tree {
            let marked = node
                .id
                .strip_prefix("connection-row-")
                .is_some_and(|id| self.marks.has(id));
            if marked {
                node.name = format!("{}, marked", node.name);
            }
        }
    }

    fn catalog_entry(&self, id: &str) -> Option<&ConnectionCatalogEntry> {
        self.runtime_snapshot
            .catalog
            .iter()
            .find(|entry| entry.summary.id == id)
    }

    fn count_marked_production(&mut self) {
        self.marks.production = self
            .marks
            .ids
            .iter()
            .filter_map(|id| self.catalog_entry(id))
            .filter(|entry| entry.summary.is_production())
            .count();
    }
}
