//! Opening a pull request: the form, its keys and the steps behind it.

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::actions::{self, Failure};
use crate::propose::{self, Found, Proposal, Request};
use crate::screen::keys::Key;
use crate::screen::model::{Effect, Mode, Model, TextArea};
use crate::screen::view::{line, text_box, Line, Style, TITLE_GUIDE};
use crate::screen::Session;
use crate::text::{printable, width};

/// Largest kept form that is read back.
const MAX_KEPT_BYTES: u64 = 256 * 1024;

/// The form for a pull request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Compose {
    pub proposal: Proposal,
    /// The title on the first line, the description below.
    pub text: TextArea,
    pub reviewers: TextArea,
    pub draft: bool,
    /// The keys go to the reviewers, not to the text.
    pub naming: bool,
}

/// A form left with esc, kept for the next time.
#[derive(Default, Deserialize, Serialize)]
pub(super) struct Kept {
    branch: String,
    text: String,
    reviewers: String,
    draft: bool,
}

impl Compose {
    fn new(proposal: Proposal, kept: Option<Kept>) -> Self {
        let kept = kept.unwrap_or_default();
        let text = if kept.text.is_empty() {
            proposal.text.clone()
        } else {
            kept.text
        };
        let mut text = TextArea::new(text);
        // Start at the end of the title, which is what most often changes.
        text.cursor = text.text.find('\n').unwrap_or(text.text.len());
        Self {
            proposal,
            text,
            reviewers: TextArea::new(kept.reviewers),
            draft: kept.draft,
            naming: false,
        }
    }

    /// What to ask for, or `None` without a title.
    fn request(&self) -> Option<Request> {
        let text = self.text.text.as_str();
        let (title, body) = text.split_once('\n').unwrap_or((text, ""));
        let title = title.trim();
        let reviewers = self
            .reviewers
            .text
            .split([',', ' ', '\n'])
            .map(|name| name.trim_start_matches('@'))
            .filter(|name| !name.is_empty())
            .map(str::to_owned)
            .collect();
        (!title.is_empty()).then(|| Request {
            base: self.proposal.base.clone(),
            title: title.to_owned(),
            body: body.trim().to_owned(),
            draft: self.draft,
            reviewers,
        })
    }
}

impl Model {
    /// The keys while a pull request is written.
    pub(super) fn compose_key(&mut self, key: Key) -> Option<Effect> {
        let Mode::Propose(compose) = &mut self.mode else {
            return None;
        };
        match key {
            Key::Escape | Key::Control('c') => {
                let kept = compose.clone();
                self.mode = Mode::Browse;
                return Some(Effect::KeepProposal(kept));
            }
            Key::Control('s') | Key::ControlEnter => match compose.request() {
                Some(request) => return Some(Effect::Propose(Box::new(request))),
                None => self.say("Write a title on the first line."),
            },
            Key::Control('d') => compose.draft = !compose.draft,
            Key::Tab | Key::BackTab => compose.naming = !compose.naming,
            Key::Enter if compose.naming => compose.naming = false,
            other => {
                if compose.naming {
                    compose.reviewers.key(&other);
                } else {
                    compose.text.key(&other);
                }
                self.notice = None;
            }
        }
        None
    }
}

/// The form, and where its cursor is.
pub(super) fn view(
    compose: &Compose,
    columns: usize,
    rows: usize,
) -> (Vec<Line>, (usize, usize)) {
    let proposal = &compose.proposal;
    let mut heading = format!(
        "Open a pull request: {} into {}",
        printable(proposal.branch.as_bytes()),
        printable(proposal.base.as_bytes())
    );
    if let Some(commits) = proposal.commits {
        heading.push_str(&format!("  ({commits} commit(s))"));
    }
    let label = "Reviewers: ";
    let names = compose.reviewers.text.replace('\n', " ");
    let reviewers = if names.is_empty() && !compose.naming {
        format!("{label}none (tab to add names)")
    } else {
        format!("{label}{names}")
    };
    let draft = if compose.draft { "yes" } else { "no" };
    let naming = if compose.naming {
        Style::Selected
    } else {
        Style::Plain
    };
    let mut lines = vec![
        line(Style::Title, heading),
        line(Style::Plain, format!("Draft: {draft}")),
        line(naming, reviewers),
        line(Style::Dim, ""),
    ];
    let top = lines.len();
    let height = rows.saturating_sub(top + 2).max(1);
    let (column, row) = text_box(&compose.text, columns, height, &mut lines);
    let title = compose.text.text.lines().next().unwrap_or_default();
    let length = title.chars().count();
    let counter = if length > TITLE_GUIDE {
        Style::Warning
    } else {
        Style::Dim
    };
    lines.push(line(Style::Dim, ""));
    lines.push(line(counter, format!("title {length}/{TITLE_GUIDE}")));
    let cursor = if compose.naming {
        let typed: String = compose
            .reviewers
            .text
            .get(..compose.reviewers.cursor)
            .unwrap_or_default()
            .replace('\n', " ");
        ((width(label) + width(&typed)).min(columns), 2)
    } else {
        (column, top + row)
    };
    (lines, cursor)
}

impl Session<'_> {
    pub(super) fn act_on_pull_request(
        &mut self,
        effect: Effect,
    ) -> Result<Option<String>, Failure> {
        match effect {
            Effect::BeginPropose => self.begin_propose().map(|()| None),
            Effect::Propose(request) => {
                let url = propose::create(&self.git, self.hub()?, &request)?;
                self.model.mode = Mode::Browse;
                self.forget_proposal()?;
                Ok(Some(format!("Opened {url}  Press o to see it.")))
            }
            Effect::KeepProposal(compose) => {
                self.keep_proposal(&compose)?;
                Ok(Some("Kept. Press o to continue it.".to_owned()))
            }
            Effect::ViewPull => {
                propose::browse(&self.git, self.hub()?)?;
                Ok(Some("Opened in your browser.".to_owned()))
            }
            _ => Ok(None),
        }
    }

    fn hub(&self) -> Result<&Path, Failure> {
        self.hub.as_deref().ok_or_else(|| {
            Failure(
                "Pull requests need the GitHub CLI: install gh, then gh auth login."
                    .to_owned(),
            )
        })
    }

    fn begin_propose(&mut self) -> Result<(), Failure> {
        self.model.notice = None;
        match propose::prepare(&self.git, self.hub()?)? {
            Found::Open { number, url } => self.model.ask(
                format!("Open pull request #{number} in your browser?"),
                vec!["This branch already has it:".to_owned(), url],
                Effect::ViewPull,
            ),
            Found::New(proposal) => {
                let kept = self.kept_proposal(&proposal.branch);
                self.model.mode = Mode::Propose(Box::new(Compose::new(proposal, kept)));
            }
        }
        Ok(())
    }

    fn proposal_file(&self) -> PathBuf {
        actions::private_folder(&self.git).join("pull-request-draft")
    }

    fn kept_proposal(&self, branch: &str) -> Option<Kept> {
        let file = self.proposal_file();
        if file.metadata().ok()?.len() > MAX_KEPT_BYTES {
            return None;
        }
        let kept: Kept = serde_json::from_slice(&fs::read(file).ok()?).ok()?;
        (kept.branch == branch).then_some(kept)
    }

    fn keep_proposal(&self, compose: &Compose) -> Result<(), Failure> {
        let kept = Kept {
            branch: compose.proposal.branch.clone(),
            text: compose.text.text.clone(),
            reviewers: compose.reviewers.text.clone(),
            draft: compose.draft,
        };
        let written = serde_json::to_vec(&kept)
            .map_err(|_| Failure("The text could not be kept.".to_owned()))?;
        fs::create_dir_all(actions::private_folder(&self.git))?;
        fs::write(self.proposal_file(), written)?;
        Ok(())
    }

    fn forget_proposal(&self) -> Result<(), Failure> {
        let file = self.proposal_file();
        if file.exists() {
            fs::remove_file(file)?;
        }
        Ok(())
    }
}
