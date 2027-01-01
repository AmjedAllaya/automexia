// Copyright (c) 2023-present, Raphael Amorim.
//
// This source code is licensed under the MIT license found in the
// LICENSE file in the root directory of this source tree.

use crate::context::activity::{ClosingScope, Work};
use crate::renderer::responsive::{elide_end, Viewport};
use crate::renderer::ui_theme::{color_u8, UiTheme};
use rio_backend::sugarloaf::text::DrawOpts;
use rio_backend::sugarloaf::Sugarloaf;
use std::borrow::Cow;

const ORDER: u8 = 20;

#[derive(Clone, Copy, Debug, PartialEq)]
struct Rect {
    x: f32,
    y: f32,
    width: f32,
    height: f32,
}

impl Rect {
    fn contains(self, x: f32, y: f32) -> bool {
        x >= self.x
            && x <= self.x + self.width
            && y >= self.y
            && y <= self.y + self.height
    }
}

#[derive(Clone, Copy, Debug)]
struct Layout {
    card: Rect,
    cancel: Rect,
    quit: Rect,
    compact: bool,
    tiny: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConfirmQuitAction {
    Cancel,
    Quit,
}

/// A question other than closing, shown on the same card. `Cancel` is its first
/// answer and `Quit` its second.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Question {
    /// Restore the previous workspace?
    Recovery,
    /// Check for updates automatically?
    Updates,
    /// Install the release that was found?
    Offer,
    /// Close something that is still running?
    Close,
    /// Open the bug form in the browser?
    Report,
}

#[derive(Default)]
pub struct ConfirmQuit {
    active: bool,
    hovered: Option<ConfirmQuitAction>,
    question: Option<Question>,
    loading: bool,
    choice: Option<bool>,
    /// Whether the second button of a question is selected.
    selected_second: bool,
    held: Option<rio_window::keyboard::Key>,
    notice: Option<(Cow<'static, str>, std::time::Instant)>,
    /// The release the offer names.
    offered: String,
    /// Everything a problem report would fill in.
    report: String,
    /// What a close would end, and the sentence that names it.
    closing: Option<(ClosingScope, String, &'static str)>,
}

impl ConfirmQuit {
    pub(crate) fn accessibility_surface(
        &self,
        dimensions: (f32, f32, f32),
    ) -> automexia_ui_model::accessibility::Surface {
        use accesskit::{Node, Role};
        use automexia_ui_model::accessibility::{physical_bounds, Surface};
        let viewport =
            accesskit::Rect::new(0.0, 0.0, dimensions.0 as f64, dimensions.1 as f64);
        let layout = Self::layout(dimensions);
        let rect = |r: Rect| {
            physical_bounds([r.x, r.y, r.width, r.height], dimensions.2, viewport)
        };
        let words = self.words();
        let mut surface = Surface::dialog(
            u64::MAX - 2,
            &words.accessible_title,
            rect(layout.card).unwrap_or(viewport),
        );
        let mut explanation = Node::new(Role::Label);
        explanation.set_label(self.accessibility_summary());
        surface.push(1, explanation, self.loading);
        for (id, label, bounds, focused) in [
            (
                2,
                words.first.accessible,
                layout.cancel,
                self.question.is_some() && !self.selected_second,
            ),
            (
                3,
                words.second.accessible,
                layout.quit,
                self.question.is_none() || self.selected_second,
            ),
        ] {
            let mut node = Node::new(Role::Button);
            node.set_label(label);
            if let Some(bounds) = rect(bounds) {
                node.set_bounds(bounds);
            }
            if self.loading {
                node.set_disabled();
            }
            surface.push(id, node, focused && !self.loading);
        }
        surface
    }

    pub(crate) fn accessibility_summary(&self) -> String {
        match self.question {
            Some(Question::Recovery) => format!("Restore previous session. {}. Tab chooses; Enter confirms; Escape starts clean.",
                if self.loading { "Loading recovery" } else if self.selected_second { "Restore selected" } else { "Start clean selected" }),
            Some(Question::Updates) => format!("Check for updates automatically? Automexia can ask GitHub once a day for a newer release. Nothing is installed without your click. {}. Tab chooses; Enter confirms; Escape does not check.",
                if self.selected_second { "Check daily selected" } else { "Do not check selected" }),
            Some(Question::Offer) => format!("Automexia {} is available. Update now? Open windows keep running until restarted. {}. Tab chooses; Enter confirms; Escape waits.",
                self.offered, if self.selected_second { "Update now selected" } else { "Later selected" }),
            Some(Question::Close) => {
                let words = self.words();
                format!("{} {} {} {}. Tab chooses; Enter confirms; Escape cancels.",
                    words.title, words.body[0], words.body[1],
                    if self.selected_second { "Close selected" } else { "Cancel selected" })
            }
            Some(Question::Report) => format!("Report a problem? Opens the bug form on GitHub in your browser, with only this filled in: {}. Automexia sends nothing; you choose whether to submit the form. {}. Tab chooses; Enter confirms; Escape cancels.",
                self.report, if self.selected_second { "Open form selected" } else { "Cancel selected" }),
            None => "Quit Automexia? This closes the terminal window. Escape cancels; Enter confirms.".into(),
        }
    }

    pub fn is_active(&self) -> bool {
        self.active
    }

    /// Show or dismiss the closing confirmation. It takes the place of a
    /// question about updates, about closing a tab or pane, or about
    /// reporting a problem.
    pub fn set_active(&mut self, active: bool) {
        if matches!(
            self.question,
            Some(
                Question::Updates | Question::Offer | Question::Close | Question::Report
            )
        ) {
            self.question = None;
            self.hovered = None;
        }
        self.active = active;
        if !active {
            self.hovered = None;
        }
    }

    pub(crate) fn show_recovery(&mut self, loading: bool) {
        self.ask(Question::Recovery, loading);
    }
    /// Ask once whether to check for updates, with checking selected.
    pub(crate) fn show_update_question(&mut self) {
        self.ask(Question::Updates, false);
    }
    /// Offer to install a release, with the harmless answer selected.
    pub(crate) fn show_update_offer(&mut self, version: String) {
        self.offered = version;
        // The card says more than a banner that led up to it.
        self.notice = None;
        self.ask(Question::Offer, false);
    }
    /// Ask before closing what still runs something, with keeping selected.
    /// `reopenable` says that the tab is kept running for Reopen Closed Tab.
    pub(crate) fn show_close_question(
        &mut self,
        scope: ClosingScope,
        work: &[Work],
        reopenable: bool,
    ) {
        let running = match work {
            [Work::Program(name)] => format!("{name} is still running."),
            [Work::RemoteSession] => "A remote session is still open.".to_owned(),
            [_] => "A command is still running.".to_owned(),
            many => format!("{} programs are still running.", many.len()),
        };
        let outcome = if reopenable {
            "You can reopen the tab for 5 minutes."
        } else if work.len() > 1 {
            "Closing ends them."
        } else {
            "Closing ends it."
        };
        self.closing = Some((scope, running, outcome));
        self.notice = None;
        self.ask(Question::Close, false);
    }
    /// Ask before opening the bug form, naming everything it is filled with.
    /// Opening is selected, because the person just asked to report.
    pub(crate) fn show_report_question(&mut self, details: String) {
        self.report = details;
        self.notice = None;
        self.ask(Question::Report, false);
    }
    /// What to open the bug form with, once the person has agreed to.
    pub(crate) fn take_report_agreement(&mut self) -> Option<String> {
        self.take_answer(Question::Report)?
            .then(|| std::mem::take(&mut self.report))
    }
    /// Whether to close, once that has been answered.
    pub(crate) fn take_close_answer(&mut self) -> Option<bool> {
        self.take_answer(Question::Close)
    }
    fn ask(&mut self, question: Question, loading: bool) {
        self.active = true;
        self.question = Some(question);
        self.loading = loading;
        self.choice = None;
        self.held = None;
        self.selected_second = matches!(question, Question::Updates | Question::Report);
        self.hovered = if loading {
            None
        } else if self.selected_second {
            Some(ConfirmQuitAction::Quit)
        } else {
            Some(ConfirmQuitAction::Cancel)
        };
    }
    pub(crate) fn is_recovery(&self) -> bool {
        self.active && self.question == Some(Question::Recovery)
    }
    /// Whether a question, rather than the closing confirmation, is shown.
    pub(crate) fn is_question(&self) -> bool {
        self.active && self.question.is_some()
    }
    /// Whether a request to quit already has its answer on screen. A question
    /// about updates, about a tab or about reporting a problem is not one: it
    /// gives way to the confirmation.
    pub(crate) fn is_confirming(&self) -> bool {
        self.active
            && !matches!(
                self.question,
                Some(
                    Question::Updates
                        | Question::Offer
                        | Question::Close
                        | Question::Report
                )
            )
    }
    #[cfg(feature = "native-gui-test-hooks")]
    pub(crate) fn recovery_ready(&self) -> bool {
        self.is_recovery() && !self.loading
    }
    /// Answer the question: `second` is the answer of the second button.
    pub(crate) fn choose(&mut self, second: bool) {
        if !self.is_question() || self.loading {
            return;
        }
        self.choice = Some(second);
        // Recovery stays up while it works; a question about updates is done.
        if self.question == Some(Question::Recovery) {
            self.loading = true;
        } else {
            self.active = false;
            self.hovered = None;
        }
    }
    pub(crate) fn take_recovery_choice(&mut self) -> Option<bool> {
        if self.question != Some(Question::Recovery) {
            return None;
        }
        self.choice.take()
    }
    /// Whether to check for updates, once the question has been answered.
    pub(crate) fn take_update_answer(&mut self) -> Option<bool> {
        self.take_answer(Question::Updates)
    }
    /// Whether to install the offered release, once that has been answered.
    pub(crate) fn take_offer_answer(&mut self) -> Option<bool> {
        self.take_answer(Question::Offer)
    }
    fn take_answer(&mut self, question: Question) -> Option<bool> {
        if self.question != Some(question) {
            return None;
        }
        let answer = self.choice.take();
        if answer.is_some() {
            self.question = None;
        }
        answer
    }
    pub(crate) fn finish_recovery(&mut self) {
        if self.question != Some(Question::Recovery) {
            return;
        }
        self.active = false;
        self.question = None;
        self.loading = false;
        self.choice = None;
        self.hovered = None;
    }
    pub(crate) fn notice(&mut self, text: impl Into<Cow<'static, str>>) {
        self.notice = Some((
            text.into(),
            std::time::Instant::now() + std::time::Duration::from_secs(15),
        ));
    }
    /// Take down a banner that something fuller now answers.
    pub(crate) fn clear_notice(&mut self) {
        self.notice = None;
    }
    pub(crate) fn has_notice(&self) -> bool {
        self.notice
            .as_ref()
            .is_some_and(|(_, until)| std::time::Instant::now() < *until)
    }
    /// Whether a question took this key, so that nothing else may.
    pub(crate) fn question_key(&mut self, event: &rio_window::event::KeyEvent) -> bool {
        self.question_key_event(&event.logical_key, event.state, event.repeat)
    }
    fn question_key_event(
        &mut self,
        key: &rio_window::keyboard::Key,
        state: rio_window::event::ElementState,
        repeat: bool,
    ) -> bool {
        use rio_window::{
            event::ElementState,
            keyboard::{Key, NamedKey},
        };
        if state == ElementState::Released && self.held.as_ref() == Some(key) {
            self.held = None;
            if self.is_question() && !self.loading {
                let (first, second) = match self.question {
                    Some(Question::Updates | Question::Close | Question::Report) => {
                        ("n", "y")
                    }
                    Some(Question::Offer) => ("l", "u"),
                    _ => ("s", "r"),
                };
                match key {
                    Key::Named(NamedKey::Escape) => self.choose(false),
                    Key::Named(NamedKey::Enter) => self.choose(self.selected_second),
                    Key::Character(c) if c.eq_ignore_ascii_case(second) => {
                        self.choose(true)
                    }
                    Key::Character(c) if c.eq_ignore_ascii_case(first) => {
                        self.choose(false)
                    }
                    _ => {}
                }
            }
            return true;
        }
        if !self.is_question() {
            return false;
        }
        if state == ElementState::Pressed && !repeat {
            match key {
                Key::Named(
                    NamedKey::Tab | NamedKey::ArrowLeft | NamedKey::ArrowRight,
                ) => {
                    self.selected_second = !self.selected_second;
                    self.hovered = Some(if self.selected_second {
                        ConfirmQuitAction::Quit
                    } else {
                        ConfirmQuitAction::Cancel
                    });
                }
                _ => self.held = Some(key.clone()),
            }
        }
        true
    }

    fn words(&self) -> Words {
        match self.question {
            None => Words {
                accessible_title: "Quit Automexia?".into(),
                title: "Close Automexia?".into(),
                body: [
                    "All sessions in this window will be closed.".into(),
                    "This action cannot be undone.".into(),
                ],
                first: Choice::new("Cancel", "Cancel", "N", "Esc / N"),
                second: Choice::new("Quit", "Close", "Y", "Y"),
            },
            Some(Question::Recovery) => Words {
                accessible_title: "Restore previous session".into(),
                title: if self.loading {
                    "Preparing workspace…".into()
                } else {
                    "Restore previous workspace?".into()
                },
                body: [
                    "Reopen your workspace and saved history.".into(),
                    "Commands and SSH connections will not resume.".into(),
                ],
                first: Choice::new("Start clean", "Start clean", "S", "Esc / S"),
                second: Choice::new("Restore", "Restore", "R", "R"),
            },
            Some(Question::Updates) => Words {
                accessible_title: "Check for updates automatically?".into(),
                title: "Check for updates automatically?".into(),
                body: [
                    "Automexia can ask GitHub once a day.".into(),
                    "Nothing is installed without your click.".into(),
                ],
                first: Choice::new("Do not check", "Don't check", "N", "Esc / N"),
                second: Choice::new("Check daily", "Check daily", "Y", "Y"),
            },
            Some(Question::Offer) => {
                let title = format!("Automexia {} is available", self.offered);
                Words {
                    accessible_title: title.clone().into(),
                    title: title.into(),
                    body: [
                        "Open windows keep running until restarted.".into(),
                        "The download is verified before installing.".into(),
                    ],
                    first: Choice::new("Later", "Later", "L", "Esc / L"),
                    second: Choice::new("Update now", "Update now", "U", "U"),
                }
            }
            Some(Question::Close) => {
                let (scope, running, outcome) = match &self.closing {
                    Some((scope, running, outcome)) => {
                        (*scope, running.clone(), *outcome)
                    }
                    None => (ClosingScope::Pane, String::new(), ""),
                };
                let title = match scope {
                    ClosingScope::Pane => "Close this pane?",
                    ClosingScope::LocalTab | ClosingScope::WindowTab => "Close this tab?",
                    ClosingScope::OtherTabs => "Close the other tabs?",
                };
                Words {
                    accessible_title: title.into(),
                    title: title.into(),
                    body: [running.into(), outcome.into()],
                    first: Choice::new("Cancel", "Cancel", "N", "Esc / N"),
                    second: Choice::new("Close", "Close", "Y", "Y"),
                }
            }
            Some(Question::Report) => Words {
                accessible_title: "Report a problem?".into(),
                title: "Report a problem?".into(),
                body: [
                    "Automexia sends nothing. You submit it on GitHub.".into(),
                    format!("Filled in: {}", self.report).into(),
                ],
                first: Choice::new("Cancel", "Cancel", "N", "Esc / N"),
                second: Choice::new("Open form", "Open form", "Y", "Y"),
            },
        }
    }

    fn layout(dimensions: (f32, f32, f32)) -> Layout {
        let viewport = Viewport::from_physical(dimensions.0, dimensions.1, dimensions.2);
        let win_w = viewport.width.max(1.0);
        let win_h = viewport.height.max(1.0);
        let margin = if win_w < 220.0 || win_h < 150.0 {
            6.0
        } else {
            18.0
        };
        let width = 432.0_f32.min((win_w - margin * 2.0).max(1.0));
        let height = 224.0_f32.min((win_h - margin * 2.0).max(1.0));
        let card = Rect {
            x: ((win_w - width) * 0.5).max(0.0),
            y: ((win_h - height) * 0.5).max(0.0),
            width,
            height,
        };
        let compact = width < 300.0 || height < 170.0;
        let tiny = width < 220.0 || height < 110.0;
        let inner = if tiny {
            6.0
        } else if compact {
            10.0
        } else {
            24.0
        };
        let gap = if tiny {
            4.0
        } else if compact {
            6.0
        } else {
            10.0
        };
        let button_height = (if tiny {
            28.0_f32
        } else if compact {
            32.0
        } else {
            38.0
        })
        .min((height - inner * 2.0).max(1.0));
        let button_width = ((width - inner * 2.0 - gap) * 0.5).max(1.0);
        let button_y = if tiny {
            card.y + ((height - button_height) * 0.5).max(0.0)
        } else {
            (card.y + height - inner - button_height).max(card.y)
        };
        let cancel = Rect {
            x: card.x + inner,
            y: button_y,
            width: button_width,
            height: button_height,
        };
        let quit = Rect {
            x: cancel.x + button_width + gap,
            ..cancel
        };
        Layout {
            card,
            cancel,
            quit,
            compact,
            tiny,
        }
    }

    pub fn hit_test(
        &self,
        mouse_x: f32,
        mouse_y: f32,
        dimensions: (f32, f32, f32),
    ) -> Option<ConfirmQuitAction> {
        if !self.active || self.loading {
            return None;
        }
        let layout = Self::layout(dimensions);
        if layout.cancel.contains(mouse_x, mouse_y) {
            Some(ConfirmQuitAction::Cancel)
        } else if layout.quit.contains(mouse_x, mouse_y) {
            Some(ConfirmQuitAction::Quit)
        } else {
            None
        }
    }

    pub fn hover(
        &mut self,
        mouse_x: f32,
        mouse_y: f32,
        dimensions: (f32, f32, f32),
    ) -> bool {
        let next = self.hit_test(mouse_x, mouse_y, dimensions);
        if next == self.hovered {
            false
        } else {
            self.hovered = next;
            true
        }
    }

    pub fn hovered_action(&self) -> Option<ConfirmQuitAction> {
        self.hovered
    }

    pub(crate) fn render(
        &self,
        sugarloaf: &mut Sugarloaf,
        dimensions: (f32, f32, f32),
        theme: &UiTheme,
    ) {
        if !self.active {
            if let Some((message, _)) = self
                .notice
                .as_ref()
                .filter(|(_, until)| std::time::Instant::now() < *until)
            {
                let viewport =
                    Viewport::from_physical(dimensions.0, dimensions.1, dimensions.2);
                let width = (viewport.width - 24.0).clamp(1.0, 720.0);
                rounded(
                    sugarloaf,
                    12.0,
                    (viewport.height - 62.0).max(0.0),
                    width,
                    32.0,
                    theme.surface,
                    8.0,
                );
                let options = DrawOpts {
                    font_size: 12.0,
                    color: color_u8(theme.text),
                    ..DrawOpts::default()
                };
                let message =
                    elide_end(sugarloaf, message, (width - 16.0).max(0.0), &options);
                sugarloaf.text_mut().draw(
                    20.0,
                    (viewport.height - 53.0).max(0.0),
                    &message,
                    &options,
                );
            }
            return;
        }
        let layout = Self::layout(dimensions);
        let card = layout.card;
        sugarloaf.replace_modal_layer();

        rounded(
            sugarloaf,
            card.x + 7.0,
            card.y + 9.0,
            card.width,
            card.height,
            theme.modal_shadow(),
            14.0,
        );
        rounded(
            sugarloaf,
            card.x,
            card.y,
            card.width,
            card.height,
            theme.outline,
            14.0,
        );
        rounded(
            sugarloaf,
            card.x + 1.0,
            card.y + 1.0,
            (card.width - 2.0).max(1.0),
            (card.height - 2.0).max(1.0),
            theme.background,
            13.0,
        );
        rounded(
            sugarloaf,
            card.x + 20.0,
            card.y + 17.0,
            36.0_f32.min((card.width - 40.0).max(1.0)),
            3.0,
            theme.accent,
            2.0,
        );

        let title = DrawOpts {
            font_size: if layout.compact { 15.0 } else { 18.0 },
            color: color_u8(theme.text),
            bold: true,
            ..DrawOpts::default()
        };
        let body = DrawOpts {
            font_size: 13.0,
            color: color_u8(theme.muted_text),
            ..DrawOpts::default()
        };
        let label = DrawOpts {
            font_size: if layout.compact { 12.0 } else { 13.0 },
            color: color_u8(theme.text),
            bold: true,
            ..DrawOpts::default()
        };
        let key = DrawOpts {
            font_size: 11.0,
            color: color_u8(theme.muted_text),
            bold: true,
            ..DrawOpts::default()
        };
        let text_x = card.x + if layout.compact { 12.0 } else { 24.0 };
        let title_y = card.y + if layout.compact { 17.0 } else { 31.0 };
        let words = self.words();
        if !layout.tiny {
            sugarloaf
                .text_mut()
                .draw(text_x, title_y, &words.title, &title);
        }
        if !layout.compact {
            let room = (card.x + card.width - 12.0 - text_x).max(0.0);
            for (line, down) in words.body.into_iter().zip([37.0, 62.0]) {
                // A wide fallback font must not draw past the card.
                let line = elide_end(sugarloaf, &line, room, &body);
                sugarloaf
                    .text_mut()
                    .draw(text_x, title_y + down, &line, &body);
            }
        }

        if self.loading {
            sugarloaf.end_modal_layer();
            return;
        }
        for (action, rect, choice, outline) in [
            (
                ConfirmQuitAction::Cancel,
                layout.cancel,
                words.first,
                theme.accent,
            ),
            (
                ConfirmQuitAction::Quit,
                layout.quit,
                words.second,
                // Only closing throws work away.
                if self
                    .question
                    .is_some_and(|question| question != Question::Close)
                {
                    theme.accent
                } else {
                    theme.danger
                },
            ),
        ] {
            button(
                sugarloaf,
                rect,
                if self.hovered == Some(action) {
                    theme.raised
                } else {
                    theme.surface
                },
                outline,
                if layout.tiny {
                    choice.short
                } else {
                    choice.label
                },
                if layout.tiny { "" } else { choice.keys },
                &label,
                &key,
            );
        }
        sugarloaf.end_modal_layer();
    }
}

/// What one button says, to a person and to assistive technology.
#[derive(Clone, Copy)]
struct Choice {
    accessible: &'static str,
    label: &'static str,
    short: &'static str,
    keys: &'static str,
}

impl Choice {
    fn new(
        accessible: &'static str,
        label: &'static str,
        short: &'static str,
        keys: &'static str,
    ) -> Self {
        Self {
            accessible,
            label,
            short,
            keys,
        }
    }
}

struct Words {
    accessible_title: Cow<'static, str>,
    title: Cow<'static, str>,
    body: [Cow<'static, str>; 2],
    first: Choice,
    second: Choice,
}

fn rounded(
    sugarloaf: &mut Sugarloaf,
    x: f32,
    y: f32,
    width: f32,
    height: f32,
    color: [f32; 4],
    radius: f32,
) {
    sugarloaf.rounded_rect(None, x, y, width, height, color, 0.1, radius, ORDER);
}

#[allow(clippy::too_many_arguments)]
fn button(
    sugarloaf: &mut Sugarloaf,
    rect: Rect,
    fill: [f32; 4],
    outline: [f32; 4],
    text: &str,
    key: &str,
    text_opts: &DrawOpts,
    key_opts: &DrawOpts,
) {
    rounded(
        sugarloaf,
        rect.x,
        rect.y,
        rect.width,
        rect.height,
        outline,
        8.0,
    );
    rounded(
        sugarloaf,
        rect.x + 1.0,
        rect.y + 1.0,
        (rect.width - 2.0).max(1.0),
        (rect.height - 2.0).max(1.0),
        fill,
        7.0,
    );
    let text_width = sugarloaf.text_mut().measure(text, text_opts);
    let key_width = sugarloaf.text_mut().measure(key, key_opts);
    let label_gap = if key.is_empty() { 0.0 } else { 9.0 };
    let x = rect.x + ((rect.width - text_width - key_width - label_gap) * 0.5).max(2.0);
    let y = rect.y + ((rect.height - text_opts.font_size) * 0.5).max(2.0) - 1.0;
    let drawn = sugarloaf.text_mut().draw(x, y, text, text_opts);
    if !key.is_empty() {
        sugarloaf
            .text_mut()
            .draw(x + drawn + label_gap, y + 1.0, key, key_opts);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rio_window::{
        event::ElementState,
        keyboard::{Key, NamedKey},
    };

    #[test]
    fn finishing_manual_recovery_does_not_dismiss_an_unrelated_quit_dialog() {
        let mut dialog = ConfirmQuit::default();
        dialog.set_active(true);
        dialog.finish_recovery();
        assert!(dialog.active);
        assert!(!dialog.is_recovery());
    }
    #[test]
    fn recovery_completion_restores_normal_quit_buttons() {
        let mut dialog = ConfirmQuit::default();
        dialog.show_recovery(false);
        dialog.choose(true);
        dialog.finish_recovery();
        dialog.set_active(true);
        let dimensions = (1280.0, 720.0, 1.0);
        let layout = ConfirmQuit::layout(dimensions);
        assert_eq!(
            dialog.hit_test(layout.quit.x + 1.0, layout.quit.y + 1.0, dimensions),
            Some(ConfirmQuitAction::Quit)
        );
        assert_eq!(dialog.take_recovery_choice(), None);
    }

    #[test]
    fn recovery_loading_keys_cannot_activate_a_later_choice() {
        let mut dialog = ConfirmQuit::default();
        dialog.show_recovery(true);
        let key = Key::Character("r".into());
        assert!(dialog.question_key_event(&key, ElementState::Pressed, false));
        dialog.show_recovery(false);
        assert!(dialog.question_key_event(&key, ElementState::Released, false));
        assert_eq!(dialog.take_recovery_choice(), None);
    }

    #[test]
    fn recovery_keyboard_defaults_to_clean_and_requires_deliberate_release() {
        let mut dialog = ConfirmQuit::default();
        dialog.show_recovery(false);
        let enter = Key::Named(NamedKey::Enter);
        dialog.question_key_event(&enter, ElementState::Pressed, true);
        dialog.question_key_event(&enter, ElementState::Released, false);
        assert_eq!(dialog.take_recovery_choice(), None);
        dialog.question_key_event(&enter, ElementState::Pressed, false);
        assert_eq!(dialog.take_recovery_choice(), None);
        dialog.question_key_event(&enter, ElementState::Released, false);
        assert_eq!(dialog.take_recovery_choice(), Some(false));
        dialog.show_recovery(false);
        dialog.question_key_event(
            &Key::Named(NamedKey::Tab),
            ElementState::Pressed,
            false,
        );
        dialog.question_key_event(&enter, ElementState::Pressed, false);
        dialog.question_key_event(&enter, ElementState::Released, false);
        assert_eq!(dialog.take_recovery_choice(), Some(true));
    }

    #[test]
    fn the_close_question_keeps_the_work_unless_it_is_told_to_close() {
        let work = [Work::Program("vim".to_owned())];
        for (keys, expected) in [
            (vec![Key::Named(NamedKey::Enter)], false),
            (vec![Key::Named(NamedKey::Escape)], false),
            (vec![Key::Character("n".into())], false),
            (vec![Key::Character("Y".into())], true),
            (
                vec![Key::Named(NamedKey::Tab), Key::Named(NamedKey::Enter)],
                true,
            ),
        ] {
            let mut dialog = ConfirmQuit::default();
            dialog.show_close_question(ClosingScope::Pane, &work, false);
            assert_eq!(dialog.hovered_action(), Some(ConfirmQuitAction::Cancel));
            for key in &keys {
                assert!(dialog.question_key_event(key, ElementState::Pressed, false));
                dialog.question_key_event(key, ElementState::Released, false);
            }
            assert_eq!(dialog.take_close_answer(), Some(expected), "{keys:?}");
            assert_eq!(dialog.take_close_answer(), None);
            assert!(!dialog.is_active());
        }
    }

    #[test]
    fn the_close_question_says_what_runs_and_gives_way_to_quitting() {
        let mut dialog = ConfirmQuit::default();
        for (scope, work, title, running, reopenable, outcome) in [
            (
                ClosingScope::Pane,
                vec![Work::Program("vim".to_owned())],
                "Close this pane?",
                "vim is still running.",
                false,
                "Closing ends it.",
            ),
            (
                ClosingScope::LocalTab,
                vec![Work::Command],
                "Close this tab?",
                "A command is still running.",
                false,
                "Closing ends it.",
            ),
            (
                ClosingScope::WindowTab,
                vec![Work::RemoteSession],
                "Close this tab?",
                "A remote session is still open.",
                true,
                "You can reopen the tab for 5 minutes.",
            ),
            (
                ClosingScope::OtherTabs,
                vec![Work::Command, Work::Program("top".to_owned())],
                "Close the other tabs?",
                "2 programs are still running.",
                false,
                "Closing ends them.",
            ),
        ] {
            dialog.show_close_question(scope, &work, reopenable);
            let summary = dialog.accessibility_summary();
            assert!(summary.starts_with(title), "{summary}");
            assert!(summary.contains(running), "{summary}");
            assert!(summary.contains(outcome), "{summary}");
            assert!(summary.contains("Cancel selected"), "{summary}");
        }
        // Quitting does not count the open question as already confirmed.
        assert!(dialog.is_question() && !dialog.is_confirming());
        dialog.set_active(true);
        assert!(dialog.is_confirming() && !dialog.is_question());
        assert_eq!(dialog.take_close_answer(), None);
    }

    #[test]
    fn the_update_question_starts_on_checking_and_takes_each_answer() {
        let press = |dialog: &mut ConfirmQuit, key: Key| {
            assert!(dialog.question_key_event(&key, ElementState::Pressed, false));
            dialog.question_key_event(&key, ElementState::Released, false);
        };
        for (keys, expected) in [
            (vec![Key::Named(NamedKey::Enter)], true),
            (vec![Key::Named(NamedKey::Escape)], false),
            (vec![Key::Character("y".into())], true),
            (vec![Key::Character("N".into())], false),
            (
                vec![Key::Named(NamedKey::Tab), Key::Named(NamedKey::Enter)],
                false,
            ),
        ] {
            let mut dialog = ConfirmQuit::default();
            dialog.show_update_question();
            assert_eq!(dialog.hovered_action(), Some(ConfirmQuitAction::Quit));
            assert_eq!(dialog.take_recovery_choice(), None);
            for key in &keys {
                assert!(dialog.question_key_event(key, ElementState::Pressed, false));
                dialog.question_key_event(key, ElementState::Released, false);
            }
            assert!(!dialog.is_active(), "{keys:?}");
            assert_eq!(dialog.take_update_answer(), Some(expected), "{keys:?}");
            assert_eq!(dialog.take_update_answer(), None);
        }
        // Once answered, keys are the terminal's again.
        let mut dialog = ConfirmQuit::default();
        dialog.show_update_question();
        press(&mut dialog, Key::Named(NamedKey::Enter));
        assert!(!dialog.question_key_event(
            &Key::Character("a".into()),
            ElementState::Pressed,
            false
        ));
    }

    #[test]
    fn a_problem_report_names_what_it_fills_in_and_opens_only_when_agreed() {
        let filled = "0.0.7-alpha, Linux (Wayland), x86_64";
        for (keys, agreed) in [
            (vec![Key::Named(NamedKey::Enter)], true),
            (vec![Key::Character("y".into())], true),
            (vec![Key::Named(NamedKey::Escape)], false),
            (vec![Key::Character("N".into())], false),
            (
                vec![Key::Named(NamedKey::Tab), Key::Named(NamedKey::Enter)],
                false,
            ),
        ] {
            let mut dialog = ConfirmQuit::default();
            dialog.show_report_question(filled.to_owned());
            assert_eq!(dialog.hovered_action(), Some(ConfirmQuitAction::Quit));
            let summary = dialog.accessibility_summary();
            assert!(summary.contains(filled), "{summary}");
            assert!(summary.contains("Automexia sends nothing"), "{summary}");
            assert_eq!(dialog.words().body[1], format!("Filled in: {filled}"));
            // Showing it agrees to nothing, and neither do other questions.
            assert_eq!(dialog.take_report_agreement(), None);
            assert_eq!(dialog.take_close_answer(), None);
            assert_eq!(dialog.take_offer_answer(), None);
            for key in &keys {
                assert!(dialog.question_key_event(key, ElementState::Pressed, false));
                dialog.question_key_event(key, ElementState::Released, false);
            }
            assert!(!dialog.is_active(), "{keys:?}");
            assert_eq!(
                dialog.take_report_agreement(),
                agreed.then(|| filled.to_owned()),
                "{keys:?}"
            );
            assert_eq!(dialog.take_report_agreement(), None);
        }
        // A request to quit takes its place and agrees to nothing.
        let mut dialog = ConfirmQuit::default();
        dialog.show_report_question(filled.to_owned());
        assert!(dialog.is_question() && !dialog.is_confirming());
        dialog.set_active(true);
        assert!(dialog.is_confirming() && !dialog.is_question());
        assert_eq!(dialog.take_report_agreement(), None);
    }

    #[test]
    fn an_offer_names_the_release_and_waits_unless_told_otherwise() {
        for (key, expected) in [
            (Key::Named(NamedKey::Enter), false),
            (Key::Named(NamedKey::Escape), false),
            (Key::Character("u".into()), true),
            (Key::Character("L".into()), false),
        ] {
            let mut dialog = ConfirmQuit::default();
            dialog.show_update_offer("0.0.7-alpha".to_owned());
            assert!(dialog.accessibility_summary().contains("0.0.7-alpha"));
            assert_eq!(dialog.hovered_action(), Some(ConfirmQuitAction::Cancel));
            assert!(!dialog.is_confirming());
            assert_eq!(dialog.take_update_answer(), None);
            assert!(dialog.question_key_event(&key, ElementState::Pressed, false));
            dialog.question_key_event(&key, ElementState::Released, false);
            assert!(!dialog.is_active(), "{key:?}");
            assert_eq!(dialog.take_offer_answer(), Some(expected), "{key:?}");
        }
    }

    #[test]
    fn closing_takes_the_place_of_the_update_question() {
        let mut dialog = ConfirmQuit::default();
        dialog.show_update_question();
        assert!(!dialog.is_confirming());
        dialog.set_active(true);
        assert!(dialog.is_active() && dialog.is_confirming());
        assert!(!dialog.is_question());
        dialog.choose(true);
        assert_eq!(dialog.take_update_answer(), None);
        // A key held while the question was up does not answer the closing one.
        assert!(!dialog.question_key_event(
            &Key::Named(NamedKey::Enter),
            ElementState::Pressed,
            false
        ));
    }

    #[test]
    fn layout_stays_inside_extreme_viewports() {
        for d in [
            (80.0, 60.0, 1.0),
            (320.0, 180.0, 1.0),
            (1920.0, 1080.0, 1.0),
            (7680.0, 4320.0, 2.0),
        ] {
            let viewport = Viewport::from_physical(d.0, d.1, d.2);
            let l = ConfirmQuit::layout(d);
            assert!(l.card.x >= 0.0 && l.card.y >= 0.0);
            assert!(l.card.x + l.card.width <= viewport.width + f32::EPSILON);
            assert!(l.card.y + l.card.height <= viewport.height + f32::EPSILON);
            assert!(l.cancel.x + l.cancel.width <= l.quit.x);
            assert!(l.quit.x + l.quit.width <= l.card.x + l.card.width);
            assert!(l.quit.y + l.quit.height <= l.card.y + l.card.height);
        }
    }

    #[test]
    fn every_fixed_body_line_fits_a_full_width_card() {
        // The room `render` gives a body line, in 13 px characters of a wide
        // fallback monospace font.
        let card = ConfirmQuit::layout((1280.0, 720.0, 1.0)).card;
        let widest = ((card.width - 36.0) / (13.0 * 0.65)) as usize;
        let mut dialogs: [ConfirmQuit; 5] = Default::default();
        let [_, recovery, updates, offer, close] = &mut dialogs;
        recovery.show_recovery(false);
        updates.show_update_question();
        offer.show_update_offer("0.0.7-alpha".to_owned());
        close.show_close_question(ClosingScope::WindowTab, &[Work::Command], true);
        for line in dialogs.iter().flat_map(|dialog| dialog.words().body) {
            assert!(line.chars().count() <= widest, "cut off: {line}");
        }
    }

    #[test]
    fn hit_test_requires_an_active_explicit_button() {
        let d = (1280.0, 720.0, 1.0);
        let mut dialog = ConfirmQuit::default();
        assert_eq!(dialog.hit_test(0.0, 0.0, d), None);
        dialog.set_active(true);
        let l = ConfirmQuit::layout(d);
        assert_eq!(
            dialog.hit_test(l.cancel.x + 1.0, l.cancel.y + 1.0, d),
            Some(ConfirmQuitAction::Cancel)
        );
        assert_eq!(
            dialog.hit_test(l.quit.x + 1.0, l.quit.y + 1.0, d),
            Some(ConfirmQuitAction::Quit)
        );
        assert_eq!(dialog.hit_test(l.card.x, l.card.y, d), None);
    }

    #[test]
    fn hover_tracks_buttons_and_clears_when_hidden() {
        let dimensions = (1_280.0, 720.0, 1.0);
        let mut dialog = ConfirmQuit::default();
        dialog.set_active(true);
        let layout = ConfirmQuit::layout(dimensions);
        assert!(dialog.hover(layout.cancel.x + 1.0, layout.cancel.y + 1.0, dimensions));
        assert_eq!(dialog.hovered_action(), Some(ConfirmQuitAction::Cancel));
        assert!(dialog.hover(layout.quit.x + 1.0, layout.quit.y + 1.0, dimensions));
        assert_eq!(dialog.hovered_action(), Some(ConfirmQuitAction::Quit));
        dialog.set_active(false);
        assert_eq!(dialog.hovered_action(), None);
    }

    #[test]
    fn modal_surfaces_remain_opaque_over_live_terminal() {
        for entry in crate::automexia::theme_gallery::builtins() {
            let theme = UiTheme::from_colors(&entry.theme.unwrap().colors);
            for surface in [theme.background, theme.surface, theme.raised] {
                assert_eq!(surface[3], 1.0);
                assert!(automexia_ui_model::contrast_ratio(theme.text, surface) >= 4.5);
            }
        }
    }
}
