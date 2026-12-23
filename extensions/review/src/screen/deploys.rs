//! The deployments that wait for you, and approving or rejecting one.

use automexia_git_screen::screen::keys::Key;
use automexia_git_screen::screen::view::{line, Line, Style};
use automexia_git_screen::text::{fit, width};

use crate::deployments::{Deployment, Waiting};

use super::actions::Confirm;
use super::content::wrap;
use super::model::{Effect, Mode, Model};
use super::view::age;

#[derive(Debug, Default)]
pub struct Deploys {
    pub waiting: Waiting,
    pub selected: usize,
}

impl Model {
    pub fn show_deployments(&mut self, waiting: Waiting) {
        let last = waiting.deployments.len().saturating_sub(1);
        self.deploys.selected = self.deploys.selected.min(last);
        self.deploys.waiting = waiting;
        self.mode = Mode::Deployments;
    }

    /// Ask for the `y` that approves or rejects the one under the cursor.
    fn ask_to_decide(&mut self, approve: bool) {
        let waiting = &self.deploys.waiting.deployments;
        let Some(deployment) = waiting.get(self.deploys.selected) else {
            return;
        };
        let verb = if approve { "Approve" } else { "Reject" };
        let question =
            |name: &str| format!("{verb} {name} in {}? y / n", deployment.repository);
        // The name is shortened before the question is cut off.
        let room = self.columns.saturating_sub(width(&question("")));
        self.confirm = Some(Confirm {
            question: question(&fit(&deployment.name(), room.max(8))),
            effect: Effect::Decide {
                deployment: deployment.clone(),
                approve,
            },
        });
    }

    pub(super) fn deploy_key(&mut self, key: &Key) -> Option<Effect> {
        let deploys = &mut self.deploys;
        let last = deploys.waiting.deployments.len().saturating_sub(1);
        match key {
            Key::Char('j') | Key::Down => {
                deploys.selected = (deploys.selected + 1).min(last);
            }
            Key::Char('k') | Key::Up => {
                deploys.selected = deploys.selected.saturating_sub(1);
            }
            Key::Char('g') | Key::Home => deploys.selected = 0,
            Key::Char('G') | Key::End => deploys.selected = last,
            Key::Char('a') => self.ask_to_decide(true),
            Key::Char('x') => self.ask_to_decide(false),
            Key::Char('R') => return Some(Effect::Deployments),
            Key::Escape | Key::Left | Key::Char('h') => self.mode = Mode::Inbox,
            _ => {}
        }
        None
    }
}

/// Where one is and since when, under what it would deploy.
fn about(deployment: &Deployment, now: u64) -> String {
    let mut about = deployment.repository.clone();
    let age = age(now, deployment.since);
    let parts = [&deployment.from, &deployment.by, &age, &deployment.label];
    for part in parts.into_iter().filter(|part| !part.is_empty()) {
        about.push_str(" · ");
        about.push_str(part);
    }
    about
}

/// Two lines for each, scrolled so the selected one shows.
pub fn list(deploys: &Deploys, columns: usize, rows: usize, now: u64) -> Vec<Line> {
    let waiting = &deploys.waiting;
    let mut lines: Vec<Line> = waiting
        .problems
        .iter()
        .map(|problem| line(Style::Error, problem.clone()))
        .collect();
    let mut chosen = 0;
    let room = columns.saturating_sub(2);
    for (at, deployment) in waiting.deployments.iter().enumerate() {
        let selected = at == deploys.selected;
        let (pointer, style) = if selected {
            ("▸ ", Style::Selected)
        } else {
            ("  ", Style::Plain)
        };
        let name = fit(&deployment.name(), room);
        let gap = " ".repeat(room.saturating_sub(width(&name)));
        lines.push(line(style, format!("{pointer}{name}{gap}")));
        let about = fit(&about(deployment, now), room);
        lines.push(line(Style::Dim, format!("  {about}")));
        if selected {
            chosen = lines.len();
        }
    }
    if waiting.deployments.is_empty() {
        lines.push(line(Style::Plain, "No deployment waits for your approval."));
    }
    // Which were looked at, because no service lists them all.
    let looked = match waiting.looked {
        0 => "No repository to look at. Open Reviews inside a clone.".to_owned(),
        1 => "Looked at 1 repository or project.".to_owned(),
        many => format!(
            "Looked at {many} repositories: this folder's and those in your list."
        ),
    };
    lines.push(Line::new());
    let looked = wrap(&looked, columns);
    lines.extend(looked.into_iter().map(|one| line(Style::Dim, one)));
    let skip = chosen.saturating_sub(rows);
    lines.into_iter().skip(skip).collect()
}
