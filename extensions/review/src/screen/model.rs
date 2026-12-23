//! What the screen shows and what each key does. A service is changed only by
//! `Enter` on a decision of the screen that sends a review, and by `y` to a
//! question about merging or running checks again.

use std::collections::{BTreeMap, BTreeSet};

use automexia_git_screen::screen::keys::Key;
use automexia_git_screen::screen::model::TextArea;
use automexia_git_screen::text::printable;

use crate::deployments::Deployment;
use crate::fix::Change;
use crate::inbox::{Group, Inbox, Item};
use crate::issues::Issue;
use crate::merge::Method;
use crate::pull::PullRequest;
use crate::search::Hit;
use crate::submit::{Anchor, Decision, Draft, Review};
use crate::suggest::Suggestion;

use super::actions::{self, Confirm, Merging};
use super::content::{self, Under};
use super::deploys::Deploys;
use super::found::Beside;
use super::steps::Steps;
use super::trying::{Tried, Trying};
use super::work::Work;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Inbox,
    /// What a pull request is for and how it fares.
    Brief,
    /// Its changes, one file at a time.
    Reading,
    /// What is about to be sent, and the decision to send it with.
    Submit,
    Checks,
    /// Why one check failed.
    Log,
    /// Whether and how it can be merged.
    Merge,
    /// Its commits.
    Commits,
    /// What one of them changed.
    Commit,
    /// Running it to see that it works.
    Trial,
    /// The work assigned to you.
    Issues,
    /// One issue and what was written on it.
    Issue,
    /// Deployments that wait for your approval.
    Deployments,
    /// Something a search found beside pull requests.
    Found,
    Help,
}

/// What words being written are for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    Line(Anchor),
    Summary,
    Reply {
        thread: u64,
        to: String,
    },
    /// A decision to record about the pull request.
    Decision,
    /// The command that tries the change.
    Trial,
}

/// Words being written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Writing {
    pub target: Target,
    pub area: TextArea,
}

/// The longest search that can be typed.
const LONGEST_QUERY: usize = 256;

/// Something that has to be asked of a service, or leaving.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Effect {
    Quit,
    Reload,
    /// Search, or open the pull request the words name.
    Search {
        query: String,
    },
    Open {
        account: usize,
        repository: String,
        number: u64,
    },
    Browse {
        account: usize,
        repository: String,
        number: u64,
    },
    Send {
        account: usize,
        repository: String,
        number: u64,
        review: Review,
    },
    // These act on the pull request on screen.
    Gate,
    Merge {
        method: Method,
        delete_branch: bool,
    },
    MergeWhenReady {
        method: Method,
    },
    Log {
        job: u64,
        name: String,
    },
    Rerun {
        runs: Vec<u64>,
    },
    Reply {
        thread: u64,
        body: String,
    },
    Resolve {
        node: String,
        resolved: bool,
    },
    /// Commit a suggested change to the pull request's branch.
    Apply {
        path: String,
        change: Change,
    },
    /// Read the list of commits.
    Commits,
    /// Read what one commit changed.
    Commit {
        sha: String,
    },
    /// Commit the record of a decision to the pull request's branch.
    Record {
        written: String,
    },
    /// Copy the commit being read and run a command in the copy.
    Try {
        command: String,
    },
    StopTrial,
    /// Read the work assigned to you.
    Issues,
    ReadIssue {
        issue: Issue,
    },
    BrowseIssue {
        issue: Issue,
    },
    /// Find where a branch for one would start, to ask before making it.
    PrepareBranch {
        issue: Issue,
    },
    StartBranch {
        issue: Issue,
    },
    ReadHit {
        hit: Hit,
    },
    /// Read the deployments that wait for you.
    Deployments,
    Decide {
        deployment: Deployment,
        approve: bool,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Notice {
    Info(String),
    Error(String),
}

pub struct Model {
    pub inbox: Inbox,
    pub selected: usize,
    pub pull: Option<PullRequest>,
    /// The account the pull request was read with.
    pub account: usize,
    /// The search being typed.
    pub typing: Option<String>,
    /// What was searched for, while the results are listed.
    pub query: Option<String>,
    /// The inbox and the place in it, while results are listed over it.
    behind: Option<(Inbox, usize)>,
    /// Reviews written and not sent, by the pull request's reference.
    pub drafts: BTreeMap<String, Draft>,
    pub writing: Option<Writing>,
    /// Replies written and not sent, by the comment that started the
    /// conversation.
    pub replies: BTreeMap<u64, String>,
    /// Decisions written and not committed, by the pull request's reference.
    pub decisions: BTreeMap<String, String>,
    /// The commits of the pull request on screen.
    pub steps: Option<Steps>,
    /// The change being tried.
    pub trial: Option<Trying>,
    /// The work assigned to you.
    pub work: Work,
    /// The deployments that wait for you.
    pub deploys: Deploys,
    /// What a search found beside pull requests.
    pub beside: Beside,
    /// How trials ended, by the pull request's reference.
    pub tried: BTreeMap<String, Tried>,
    /// The command last run for each repository.
    pub trial_commands: BTreeMap<String, String>,
    /// There is a private folder to make copies in.
    pub can_try: bool,
    /// The cursor is on a conversation, so its keys are shown.
    pub on_thread: bool,
    /// That conversation suggests a change that can be applied.
    pub on_suggestion: bool,
    /// The cursor of the screen that sends a review: the decisions, then the
    /// comments.
    pub submit_row: usize,
    /// Where that screen goes back to.
    before_submit: Mode,
    /// Leaving was asked for once, with words not sent.
    leaving: bool,
    /// The width of the screen, set when it is drawn.
    pub columns: usize,
    /// The check under the cursor.
    pub check_row: usize,
    /// The check's name and its log.
    pub log: Option<(String, Vec<String>)>,
    /// The first line of it shown; `None` until it is drawn at the error.
    pub log_scroll: Option<usize>,
    pub merging: Option<Merging>,
    /// A change waiting for `y`.
    pub confirm: Option<Confirm>,
    pub mode: Mode,
    /// Where the list of keys goes back to.
    before_help: Mode,
    pub brief_scroll: usize,
    /// The file being read.
    pub file: usize,
    /// The line of it the cursor is on, and the first one shown.
    pub line: usize,
    pub scroll: usize,
    /// How many lines the file being read takes, set when it is drawn.
    pub lines: usize,
    /// Lines a page moves, set when the screen is drawn.
    pub page: usize,
    /// The files marked as viewed, with the change each had then, so that one
    /// that changes is no longer marked.
    viewed: BTreeMap<(String, String), Option<String>>,
    pub notice: Option<Notice>,
}

impl Default for Model {
    fn default() -> Self {
        Self {
            inbox: Inbox::default(),
            selected: 0,
            pull: None,
            account: 0,
            typing: None,
            query: None,
            behind: None,
            drafts: BTreeMap::new(),
            writing: None,
            replies: BTreeMap::new(),
            decisions: BTreeMap::new(),
            steps: None,
            trial: None,
            work: Work::default(),
            deploys: Deploys::default(),
            beside: Beside::default(),
            tried: BTreeMap::new(),
            trial_commands: BTreeMap::new(),
            can_try: false,
            on_thread: false,
            on_suggestion: false,
            submit_row: 0,
            before_submit: Mode::Brief,
            leaving: false,
            columns: 80,
            check_row: 0,
            log: None,
            log_scroll: None,
            merging: None,
            confirm: None,
            mode: Mode::Inbox,
            before_help: Mode::Inbox,
            brief_scroll: 0,
            file: 0,
            line: 0,
            scroll: 0,
            lines: 0,
            page: 10,
            viewed: BTreeMap::new(),
            notice: None,
        }
    }
}

impl Model {
    pub fn selected_item(&self) -> Option<&Item> {
        self.inbox.items.get(self.selected)
    }

    /// Put a new list in, keeping the cursor on the same pull request.
    pub fn show_inbox(&mut self, inbox: Inbox) {
        let kept = self.selected_item().map(Item::reference);
        let rows = inbox.items.len() + self.beside.hits.len();
        self.selected = kept
            .and_then(|kept| inbox.items.iter().position(|item| item.reference() == kept))
            .unwrap_or_else(|| self.selected.min(rows.saturating_sub(1)));
        self.inbox = inbox;
    }

    /// List what a search found, over the inbox.
    pub fn show_results(&mut self, query: &str, results: Inbox) {
        if self.behind.is_none() {
            self.behind = Some((std::mem::take(&mut self.inbox), self.selected));
        }
        if self.query.as_deref() != Some(query) {
            self.selected = 0;
        }
        self.query = Some(query.to_owned());
        self.show_inbox(results);
    }

    fn leave_results(&mut self) {
        self.beside.hits.clear();
        if let Some((inbox, selected)) = self.behind.take() {
            self.inbox = inbox;
            self.selected = selected;
        }
        self.query = None;
    }

    /// Show a pull request just read. Reading it again keeps the place.
    pub fn show_pull(&mut self, pull: PullRequest) {
        let again = self
            .pull
            .as_ref()
            .is_some_and(|old| old.reference() == pull.reference());
        // Opened from the list, it starts with what it is for. So does one
        // read again, whose commits may have changed.
        let stepping = matches!(self.mode, Mode::Commits | Mode::Commit);
        self.steps = None;
        if !again || stepping || self.mode == Mode::Inbox {
            self.mode = Mode::Brief;
        }
        if again {
            self.file = self.file.min(pull.files.len().saturating_sub(1));
        } else {
            self.brief_scroll = 0;
            self.file = 0;
            self.line = 0;
            self.scroll = 0;
        }
        // Lines move as commits arrive, and comments go with their lines.
        if let Some(draft) = self.drafts.get_mut(&pull.reference()) {
            content::follow(draft, &pull);
        }
        self.pull = Some(pull);
    }

    fn draft_key(&self) -> Option<String> {
        self.pull.as_ref().map(PullRequest::reference)
    }

    /// The review being written of the pull request on screen.
    pub fn draft(&self) -> Option<&Draft> {
        self.drafts.get(&self.draft_key()?)
    }

    /// The review being written of `pull`, which is drawn while it is out of
    /// the model.
    pub fn draft_of(&self, pull: &PullRequest) -> Option<&Draft> {
        self.drafts.get(&pull.reference())
    }

    /// Add comments drafted elsewhere to the review of the pull request on
    /// screen, and say how many were new. One on a line that already has a
    /// comment waits until that one is sent or deleted.
    pub fn offer(&mut self, drafted: &[Suggestion]) -> usize {
        let Some(pull) = &self.pull else {
            return 0;
        };
        let mut draft = self.drafts.remove(&pull.reference()).unwrap_or_default();
        let mut added = 0;
        for suggestion in drafted {
            let remark = suggestion.remark();
            if draft.remark_at(&remark.on).is_none() {
                draft.remarks.push(remark);
                added += 1;
            }
        }
        // It may have been drafted before the newest commit.
        content::follow(&mut draft, pull);
        if !draft.is_empty() {
            self.drafts.insert(pull.reference(), draft);
        }
        added
    }

    /// The drafted comments still in the review of `reference`.
    pub fn offered(&self, reference: &str) -> BTreeSet<u64> {
        self.drafts
            .get(reference)
            .map_or_else(BTreeSet::new, |draft| {
                draft
                    .remarks
                    .iter()
                    .filter_map(|remark| remark.from.as_ref().map(|origin| origin.id))
                    .collect()
            })
    }

    /// Change the draft of the pull request on screen.
    pub(super) fn edit_draft(&mut self, change: impl FnOnce(&mut Draft)) {
        let Some(key) = self.draft_key() else {
            return;
        };
        let draft = self.drafts.entry(key.clone()).or_default();
        change(draft);
        if draft.is_empty() {
            self.drafts.remove(&key);
        }
    }

    /// What the cursor is on in the change being read.
    fn under(&self) -> Under {
        let found = || {
            let pull = self.pull.as_ref()?;
            let file = pull.files.get(self.file)?;
            let (draft, replies) = (self.draft(), &self.replies);
            let columns = self.columns.saturating_sub(1);
            let lines = content::change(pull, file, draft, replies, columns);
            lines.into_iter().nth(self.line).map(|(_, under)| under)
        };
        found().unwrap_or(Under::Nothing)
    }

    fn comment(&mut self, on: Anchor) {
        let written = self
            .draft()
            .and_then(|draft| draft.remarks.get(draft.remark_at(&on)?))
            .map(|remark| remark.body.clone())
            .unwrap_or_default();
        self.writing = Some(Writing {
            target: Target::Line(on),
            area: TextArea::new(written),
        });
    }

    fn write_reply(&mut self, thread: u64) {
        let to = self
            .pull
            .as_ref()
            .and_then(|pull| {
                pull.line_comments
                    .iter()
                    .find(|comment| comment.id == thread)
            })
            .map(|comment| comment.author.clone())
            .unwrap_or_default();
        let written = self.replies.get(&thread).cloned().unwrap_or_default();
        self.writing = Some(Writing {
            target: Target::Reply { thread, to },
            area: TextArea::new(written),
        });
    }

    /// Ask for the `y` that resolves a conversation, or opens it again.
    fn ask_to_resolve(&mut self, started: u64) {
        let thread = self
            .pull
            .as_ref()
            .and_then(|pull| pull.threads.get(&started));
        let Some(thread) = thread else {
            let unknown = "GitHub did not say which conversations are resolved.";
            self.notice = Some(Notice::Info(unknown.to_owned()));
            return;
        };
        let question = if thread.resolved {
            "Open this conversation again? y / n"
        } else {
            "Resolve this conversation? y / n"
        };
        let effect = Effect::Resolve {
            node: thread.node.clone(),
            resolved: !thread.resolved,
        };
        self.confirm = Some(Confirm {
            question: question.to_owned(),
            effect,
        });
    }

    /// The keys of the change being read that act on what is under the
    /// cursor.
    fn act_on_line(&mut self, key: char) {
        match (key, self.under()) {
            ('c', Under::Line(on)) => self.comment(on),
            ('c', _) => {
                self.notice =
                    Some(Notice::Info("Move to a line of the change.".to_owned()));
            }
            ('r', Under::Thread(thread)) => self.write_reply(thread),
            ('v', Under::Thread(thread)) => self.ask_to_resolve(thread),
            ('a', Under::Thread(thread)) => self.ask_to_apply(thread),
            _ => {
                self.notice =
                    Some(Notice::Info("Move to a conversation first.".to_owned()));
            }
        }
    }

    fn write_summary(&mut self) {
        let written = self.draft().map(|draft| draft.summary.clone());
        self.writing = Some(Writing {
            target: Target::Summary,
            area: TextArea::new(written.unwrap_or_default()),
        });
    }

    /// Write down a decision, where one can be committed.
    fn write_decision(&mut self) {
        let Some(pull) = self.pull.as_ref() else {
            return;
        };
        if let Some(why) = actions::cannot_commit(pull) {
            self.notice = Some(Notice::Info(why.to_owned()));
            return;
        }
        let written = self.decisions.get(&pull.reference()).cloned();
        self.writing = Some(Writing {
            target: Target::Decision,
            area: TextArea::new(written.unwrap_or_default()),
        });
    }

    /// Keep a decision and ask whether to commit it now.
    fn keep_decision(&mut self, written: &str) {
        let Some(pull) = self.pull.as_ref() else {
            return;
        };
        let reference = pull.reference();
        if written.is_empty() {
            self.decisions.remove(&reference);
            return;
        }
        let branch = pull.home.as_ref().map(|home| home.branch.as_str());
        let branch = printable(branch.unwrap_or_default().as_bytes());
        self.decisions.insert(reference, written.to_owned());
        self.confirm = Some(Confirm {
            question: format!("Commit this decision to {branch}? y / n"),
            effect: Effect::Record {
                written: written.to_owned(),
            },
        });
    }

    /// Put away what was written. Nothing typed is thrown away: clearing the
    /// text is how a comment is taken back.
    fn writing_key(&mut self, key: &Key) {
        let Some(writing) = &mut self.writing else {
            return;
        };
        if writing.target == Target::Trial {
            self.command_key(key);
            return;
        }
        match key {
            Key::Escape | Key::ControlEnter | Key::Control('s' | 'c') => {}
            key => {
                writing.area.key(key);
                return;
            }
        }
        let Some(Writing { target, area }) = self.writing.take() else {
            return;
        };
        match target {
            Target::Line(on) => {
                self.edit_draft(|draft| draft.set_remark(on, &area.text));
            }
            Target::Summary => self.edit_draft(|draft| {
                area.text.trim().clone_into(&mut draft.summary);
            }),
            Target::Reply { thread, .. } => self.keep_reply(thread, area.text.trim()),
            Target::Decision => self.keep_decision(area.text.trim()),
            // Its own editor answers it.
            Target::Trial => {}
        }
    }

    /// Keep a reply and ask whether to send it now.
    fn keep_reply(&mut self, thread: u64, body: &str) {
        if body.is_empty() {
            self.replies.remove(&thread);
            return;
        }
        self.replies.insert(thread, body.to_owned());
        self.confirm = Some(Confirm {
            question: "Send this reply? y / n".to_owned(),
            effect: Effect::Reply {
                thread,
                body: body.to_owned(),
            },
        });
    }

    /// Leave, unless words would be lost and this is the first time asked.
    fn quit(&mut self, asked_before: bool) -> Option<Effect> {
        // A comment an app drafted and you did not touch is kept, not lost.
        let drafted: usize = self
            .drafts
            .values()
            .map(|draft| {
                let written = draft
                    .remarks
                    .iter()
                    .filter(|remark| remark.drafted_by().is_none());
                written.count() + usize::from(!draft.summary.is_empty())
            })
            .sum();
        let unsent = drafted + self.replies.len() + self.decisions.len();
        if unsent == 0 || asked_before {
            return Some(Effect::Quit);
        }
        self.leaving = true;
        self.notice = Some(Notice::Info(
            "Some of what you wrote is not sent. Press q again to leave without it."
                .to_owned(),
        ));
        None
    }

    fn open_submit(&mut self) {
        if self.pull.is_some() {
            self.before_submit = self.mode;
            self.mode = Mode::Submit;
            self.submit_row = 0;
        }
    }

    /// The review as it would be sent with `decision`, or why it cannot be.
    fn send(&mut self, decision: Decision) -> Option<Effect> {
        let pull = self.pull.as_ref()?;
        let draft = self.draft().cloned().unwrap_or_default();
        let missing = if decision.needs_summary() && draft.summary.is_empty() {
            Some("Write a summary first: press e.")
        } else if draft
            .remarks
            .iter()
            .any(|remark| !content::has_line(pull, &remark.on))
        {
            Some("A comment's line is gone. On it, Enter moves it to the summary.")
        } else {
            None
        };
        if let Some(missing) = missing {
            self.notice = Some(Notice::Error(missing.to_owned()));
            return None;
        }
        Some(Effect::Send {
            account: self.account,
            repository: pull.repository.clone(),
            number: pull.number,
            review: Review {
                commit: pull.commit.clone(),
                decision,
                draft,
            },
        })
    }

    /// Edit the comment at `at`. One whose line is gone joins the summary,
    /// where it can still be sent.
    fn edit_remark(&mut self, at: usize) {
        let Some(remark) = self.draft().and_then(|draft| draft.remarks.get(at)) else {
            return;
        };
        let on = remark.on.clone();
        let there = self
            .pull
            .as_ref()
            .is_some_and(|pull| content::has_line(pull, &on));
        if there {
            self.comment(on);
            return;
        }
        self.edit_draft(|draft| {
            let remark = draft.remarks.remove(at);
            if !draft.summary.is_empty() {
                draft.summary.push_str("\n\n");
            }
            let note = format!("On {}:\n{}", remark.on.path, remark.body);
            draft.summary.push_str(&note);
        });
        self.write_summary();
    }

    fn submit_key(&mut self, key: &Key) -> Option<Effect> {
        let decisions = Decision::ALL.len();
        let remarks = self.draft().map_or(0, |draft| draft.remarks.len());
        let last = decisions + remarks - 1;
        match key {
            Key::Char('j') | Key::Down => {
                self.submit_row = (self.submit_row + 1).min(last);
            }
            Key::Char('k') | Key::Up => {
                self.submit_row = self.submit_row.saturating_sub(1);
            }
            Key::Escape | Key::Left | Key::Char('h') => self.mode = self.before_submit,
            Key::Char('e') => self.write_summary(),
            Key::Char('t') => self.add_trial_to_summary(),
            Key::Char('x') if self.submit_row >= decisions => {
                let at = self.submit_row - decisions;
                self.edit_draft(|draft| {
                    if at < draft.remarks.len() {
                        draft.remarks.remove(at);
                    }
                });
                self.submit_row = self.submit_row.min(last.saturating_sub(1));
            }
            Key::Enter => match Decision::ALL.get(self.submit_row) {
                Some(decision) => return self.send(*decision),
                None => self.edit_remark(self.submit_row - decisions),
            },
            _ => {}
        }
        None
    }

    /// Take a review just sent off the queue and leave the pull request.
    pub fn sent(&mut self, reference: &str) {
        self.drafts.remove(reference);
        self.drop_items(|item| {
            item.group == Group::ReviewRequested && item.reference() == reference
        });
    }

    /// Take a merged pull request off the lists and leave it.
    pub fn merged(&mut self, reference: &str) {
        self.drafts.remove(reference);
        self.drop_items(|item| item.reference() == reference);
    }

    fn drop_items(&mut self, gone: impl Fn(&Item) -> bool) {
        self.inbox.items.retain(|item| !gone(item));
        if let Some((behind, _)) = &mut self.behind {
            behind.items.retain(|item| !gone(item));
        }
        self.selected = self.selected.min(self.inbox.items.len().saturating_sub(1));
        self.mode = Mode::Inbox;
    }

    /// The next pull request waiting for a review, with the cursor moved to it.
    pub fn next_review(&mut self) -> Option<(usize, String, u64)> {
        let at = self
            .inbox
            .items
            .iter()
            .position(|item| item.group == Group::ReviewRequested)?;
        self.selected = at;
        let item = self.inbox.items.get(at)?;
        Some((item.account, item.repository.clone(), item.number))
    }

    fn mark_of(&self, index: usize) -> Option<((String, String), Option<String>)> {
        let pull = self.pull.as_ref()?;
        let file = pull.files.get(index)?;
        let key = (pull.reference(), file.path.clone());
        Some((key, file.patch.clone()))
    }

    pub fn is_viewed(&self, index: usize) -> bool {
        self.mark_of(index)
            .is_some_and(|(key, patch)| self.viewed.get(&key) == Some(&patch))
    }

    fn files(&self) -> usize {
        self.pull.as_ref().map_or(0, |pull| pull.files.len())
    }

    fn read_file(&mut self, index: usize) {
        self.file = index;
        self.line = 0;
        self.scroll = 0;
        self.mode = Mode::Reading;
    }

    /// The next file not yet viewed, looking past the last one to the first.
    fn next_unviewed(&self, from: usize) -> Option<usize> {
        let files = self.files();
        (0..files)
            .map(|step| (from + step) % files.max(1))
            .find(|index| !self.is_viewed(*index))
    }

    fn open(&self) -> Option<Effect> {
        if let Some(hit) = self.selected_hit() {
            return Some(Effect::ReadHit { hit: hit.clone() });
        }
        let item = self.selected_item()?;
        Some(Effect::Open {
            account: item.account,
            repository: item.repository.clone(),
            number: item.number,
        })
    }

    /// The pull request on screen, or the one selected in the list.
    fn shown(&self) -> Option<(usize, String, u64)> {
        match (self.mode, &self.pull) {
            (mode, Some(pull)) if mode != Mode::Inbox => {
                Some((self.account, pull.repository.clone(), pull.number))
            }
            _ => self
                .selected_item()
                .map(|item| (item.account, item.repository.clone(), item.number)),
        }
    }

    /// The keys of the search line, where letters are only letters.
    fn typing_key(&mut self, key: &Key) -> Option<Effect> {
        let typed = self.typing.as_mut()?;
        let room = LONGEST_QUERY.saturating_sub(typed.chars().count());
        match key {
            Key::Char(character) if !character.is_control() && room > 0 => {
                typed.push(*character);
            }
            Key::Paste(text) => {
                let first = text.lines().next().unwrap_or_default();
                typed.extend(printable(first.as_bytes()).chars().take(room));
            }
            Key::Backspace => {
                typed.pop();
            }
            Key::Control('u') => typed.clear(),
            Key::Escape => self.typing = None,
            Key::Enter => {
                let query = typed.trim().to_owned();
                self.typing = None;
                return (!query.is_empty()).then_some(Effect::Search { query });
            }
            _ => {}
        }
        None
    }

    pub fn key(&mut self, key: &Key) -> Option<Effect> {
        if self.writing.is_some() {
            self.writing_key(key);
            return None;
        }
        if let Some(confirm) = self.confirm.take() {
            if *key == Key::Char('y') {
                self.notice = None;
                return Some(confirm.effect);
            }
            self.notice = Some(Notice::Info("Not done.".to_owned()));
            return None;
        }
        if self.mode == Mode::Help {
            if matches!(key, Key::Escape | Key::Enter | Key::Char('?' | 'q')) {
                self.mode = self.before_help;
            }
            return None;
        }
        self.notice = None;
        let asked_to_leave = std::mem::take(&mut self.leaving);
        if *key == Key::Control('c') {
            self.typing = None;
            return self.quit(asked_to_leave);
        }
        if self.typing.is_some() {
            return self.typing_key(key);
        }
        match key {
            Key::Char('q') => return self.quit(asked_to_leave),
            Key::Char('S') if matches!(self.mode, Mode::Brief | Mode::Reading) => {
                self.open_submit();
            }
            Key::Char('D') if matches!(self.mode, Mode::Brief | Mode::Reading) => {
                self.write_decision();
            }
            Key::Char('C') if self.mode == Mode::Brief => self.open_checks(),
            Key::Char('H') if self.mode == Mode::Brief => return Some(Effect::Commits),
            Key::Char('t') if self.mode == Mode::Brief => self.open_trial(),
            Key::Char('m') if self.mode == Mode::Brief => return self.ask_to_merge(),
            Key::Char('?') => {
                self.before_help = self.mode;
                self.mode = Mode::Help;
            }
            _ if matches!(self.mode, Mode::Issues | Mode::Issue) => {
                return self.work_key(key);
            }
            _ if self.mode == Mode::Deployments => return self.deploy_key(key),
            Key::Char('o') => {
                return self.shown().map(|(account, repository, number)| {
                    Effect::Browse {
                        account,
                        repository,
                        number,
                    }
                });
            }
            Key::Char('R') => {
                if self.mode == Mode::Merge {
                    return Some(Effect::Gate);
                }
                return Some(match (self.shown(), &self.query) {
                    (Some((account, repository, number)), _)
                        if self.mode != Mode::Inbox =>
                    {
                        Effect::Open {
                            account,
                            repository,
                            number,
                        }
                    }
                    (_, Some(query)) => Effect::Search {
                        query: query.clone(),
                    },
                    _ => Effect::Reload,
                });
            }
            _ => match self.mode {
                Mode::Inbox => return self.inbox_key(key),
                Mode::Brief => self.brief_key(key),
                Mode::Reading => self.reading_key(key),
                Mode::Submit => return self.submit_key(key),
                Mode::Checks => return self.checks_key(key),
                Mode::Log => self.log_key(key),
                Mode::Merge => self.merge_key(key),
                Mode::Commits => return self.commits_key(key),
                Mode::Commit => return self.commit_key(key),
                Mode::Trial => return self.trial_key(key),
                // They have their keys above.
                Mode::Issues | Mode::Issue | Mode::Deployments | Mode::Help => {}
                Mode::Found => self.found_key(key),
            },
        }
        None
    }

    fn inbox_key(&mut self, key: &Key) -> Option<Effect> {
        let last = self.last_row();
        match key {
            Key::Char('j') | Key::Down => self.selected = (self.selected + 1).min(last),
            Key::Char('k') | Key::Up => self.selected = self.selected.saturating_sub(1),
            Key::Char('g') | Key::Home => self.selected = 0,
            Key::Char('G') | Key::End => self.selected = last,
            Key::Enter | Key::Right | Key::Char('l') => return self.open(),
            Key::Char('/') => self.typing = Some(String::new()),
            Key::Char('i') => return Some(Effect::Issues),
            Key::Char('d') => return Some(Effect::Deployments),
            Key::Escape => self.leave_results(),
            _ => {}
        }
        None
    }

    fn brief_key(&mut self, key: &Key) {
        match key {
            Key::Char('j') | Key::Down => self.brief_scroll += 1,
            Key::Char('k') | Key::Up => {
                self.brief_scroll = self.brief_scroll.saturating_sub(1);
            }
            Key::PageDown | Key::Control('d') => self.brief_scroll += self.page,
            Key::PageUp | Key::Control('u') => {
                self.brief_scroll = self.brief_scroll.saturating_sub(self.page);
            }
            Key::Enter | Key::Right | Key::Char('l') => {
                if self.files() == 0 {
                    self.notice = Some(Notice::Info("No files changed.".to_owned()));
                } else {
                    self.read_file(self.next_unviewed(0).unwrap_or(0));
                }
            }
            Key::Escape | Key::Left | Key::Char('h') => self.mode = Mode::Inbox,
            _ => {}
        }
    }

    fn reading_key(&mut self, key: &Key) {
        let last = self.lines.saturating_sub(1);
        match key {
            Key::Char('j') | Key::Down => self.line = (self.line + 1).min(last),
            Key::Char('k') | Key::Up => self.line = self.line.saturating_sub(1),
            Key::Char('g') | Key::Home => self.line = 0,
            Key::Char('G') | Key::End => self.line = last,
            Key::PageDown | Key::Control('d') => {
                self.line = (self.line + self.page).min(last);
            }
            Key::PageUp | Key::Control('u') => {
                self.line = self.line.saturating_sub(self.page);
            }
            Key::Char(']') if self.file + 1 < self.files() => {
                self.read_file(self.file + 1);
            }
            Key::Char('[') if self.file > 0 => self.read_file(self.file - 1),
            Key::Char(' ') => self.view_file(),
            Key::Char(acting @ ('a' | 'c' | 'r' | 'v')) => self.act_on_line(*acting),
            Key::Escape | Key::Left | Key::Char('h') => self.mode = Mode::Brief,
            _ => {}
        }
    }

    /// Mark the file viewed, or unmark it, and go on to the next unread one.
    fn view_file(&mut self) {
        let Some((key, patch)) = self.mark_of(self.file) else {
            return;
        };
        if self.viewed.remove(&key).as_ref() == Some(&patch) {
            return;
        }
        self.viewed.insert(key, patch);
        match self.next_unviewed(self.file) {
            Some(next) => self.read_file(next),
            None => {
                self.mode = Mode::Brief;
                self.notice =
                    Some(Notice::Info("You have viewed every file.".to_owned()));
            }
        }
    }
}
