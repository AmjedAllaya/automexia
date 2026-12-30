//! Questions an extension asks the person, drawn as a card at the top right of
//! the window with Allow and Deny.
//!
//! The card is not a dialog: the terminal keeps the keyboard until the person
//! presses the approvals shortcut. An answer takes a deliberate act, so a card
//! that has only just appeared ignores clicks, a button answers on release,
//! and the keyboard starts on **Later**.

use std::time::{Duration, Instant};

use automexia_extension_api::decision::{DecisionAnswer, DecisionCard};
use rio_backend::sugarloaf::{text::DrawOpts, Sugarloaf};
use rio_window::keyboard::PhysicalKey;
use smallvec::SmallVec;
use unicode_width_ui::UnicodeWidthChar;

use super::responsive::{elide_end, Viewport};
use super::ui_theme::{
    color_u8, UiTheme, BODY_FONT_SIZE, CAPTION_FONT_SIZE, CONTROL_RADIUS,
    LABEL_FONT_SIZE, POPOVER_RADIUS, POPOVER_SHADOW_ALPHA,
};

/// How long a new card ignores clicks and Enter, so that one already on its way
/// cannot answer it.
pub(crate) const ARMING: Duration = Duration::from_millis(600);
/// Above the terminal and its pane marks, below every dialog.
const ORDER: u8 = 16;
const MARGIN: f32 = 12.0;
const PADDING: f32 = 14.0;
const WIDTH: f32 = 480.0;
const LINE: f32 = 18.0;
const MAX_LINES: usize = 8;
const BUTTON: f32 = 28.0;

/// A question waiting in this window, and which provider asked it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct WaitingCard {
    pub provider: usize,
    pub card: DecisionCard,
}

impl WaitingCard {
    fn key(&self) -> Key {
        (self.provider, self.card.id())
    }
}

/// Provider and card number.
type Key = (usize, u64);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Choice {
    /// Set the cards aside without answering.
    Later,
    /// Go to the pane that asks.
    ShowPane,
    Deny,
    Allow,
    /// Bring set-aside cards back.
    Reopen,
}

impl Choice {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Later => "Later",
            Self::ShowPane => "Show pane",
            Self::Deny => "Deny",
            Self::Allow => "Allow",
            Self::Reopen => "Review",
        }
    }

    fn accessibility_id(self) -> u64 {
        match self {
            Self::Later => 2,
            Self::ShowPane => 3,
            Self::Deny => 4,
            Self::Allow => 5,
            Self::Reopen => 6,
        }
    }
}

/// What the window must do after the person chose.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Chosen {
    Nothing,
    Redraw,
    Answer {
        provider: usize,
        card: u64,
        answer: DecisionAnswer,
    },
    ShowPane(usize),
}

#[derive(Default)]
pub(crate) struct DecisionCards {
    waiting: Vec<WaitingCard>,
    set_aside: Vec<Key>,
    /// Answered here but not yet gone from what the provider reports.
    answered: Vec<Key>,
    /// The card on screen and when it got there.
    shown: Option<(Key, Instant)>,
    focus: Option<Choice>,
    pub(crate) hovered: Option<Choice>,
    /// A button held down, and the card it belongs to.
    pressed: Option<(Option<Key>, Choice)>,
    held_enter: Option<(PhysicalKey, Option<Key>, Choice)>,
    /// The finger that went down on the card.
    pub(crate) touch: Option<u64>,
    scroll: usize,
}

impl DecisionCards {
    /// Replace the waiting cards. Returns whether anything changed.
    pub(crate) fn set_waiting(
        &mut self,
        mut waiting: Vec<WaitingCard>,
        now: Instant,
    ) -> bool {
        let reported: Vec<Key> = waiting.iter().map(WaitingCard::key).collect();
        self.answered.retain(|key| reported.contains(key));
        waiting.retain(|card| !self.answered.contains(&card.key()));
        if waiting == self.waiting {
            return false;
        }
        self.waiting = waiting;
        let keys: Vec<Key> = self.waiting.iter().map(WaitingCard::key).collect();
        self.set_aside.retain(|key| keys.contains(key));
        self.follow_current(now);
        true
    }

    /// Start the current card afresh when it is not the one on screen: nothing
    /// held or chosen on the earlier card may answer it.
    fn follow_current(&mut self, now: Instant) {
        let current = self.current().map(WaitingCard::key);
        if current == self.shown.map(|(key, _)| key) {
            return;
        }
        self.shown = current.map(|key| (key, now));
        self.scroll = 0;
        self.pressed = None;
        self.held_enter = None;
        self.focus = self.focus.and(current.map(|_| Choice::Later));
    }

    pub(crate) fn current(&self) -> Option<&WaitingCard> {
        self.waiting
            .iter()
            .find(|waiting| !self.set_aside.contains(&waiting.key()))
    }

    /// Which cards wait, by provider and number.
    pub(crate) fn keys(&self) -> Vec<(usize, u64)> {
        self.waiting.iter().map(WaitingCard::key).collect()
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.waiting.is_empty()
    }

    pub(crate) fn len(&self) -> usize {
        self.waiting.len()
    }

    pub(crate) fn focused(&self) -> Option<Choice> {
        self.focus
    }

    /// Show the cards again and give the card the keyboard, starting on Later.
    pub(crate) fn take_focus(&mut self, now: Instant) -> bool {
        self.set_aside.clear();
        self.follow_current(now);
        self.focus = self.current().map(|_| Choice::Later);
        self.focus.is_some()
    }

    pub(crate) fn blur(&mut self) -> bool {
        self.held_enter = None;
        self.pressed = None;
        self.focus.take().is_some()
    }

    /// Ignore clicks for a moment again, as when the window comes forward.
    pub(crate) fn rearm(&mut self, now: Instant) {
        if let Some((_, since)) = &mut self.shown {
            *since = now;
        }
        self.pressed = None;
    }

    fn armed(&self, now: Instant) -> bool {
        self.shown
            .is_some_and(|(_, since)| now.duration_since(since) >= ARMING)
    }

    fn choices(&self) -> SmallVec<[Choice; 4]> {
        let mut choices = SmallVec::new();
        if let Some(waiting) = self.current() {
            choices.push(Choice::Later);
            if waiting.card.route_id().is_some() {
                choices.push(Choice::ShowPane);
            }
            choices.push(Choice::Deny);
            choices.push(Choice::Allow);
        }
        choices
    }

    pub(crate) fn move_focus(&mut self, backwards: bool) {
        let choices = self.choices();
        let Some(focus) = self.focus else {
            return;
        };
        let position = choices.iter().position(|choice| *choice == focus);
        let count = choices.len();
        if count == 0 {
            return;
        }
        let step = if backwards { count - 1 } else { 1 };
        self.focus = Some(choices[(position.unwrap_or(0) + step) % count]);
        self.held_enter = None;
    }

    pub(crate) fn scroll(&mut self, lines: isize, page: usize, total: usize) {
        self.scroll = self
            .scroll
            .saturating_add_signed(lines)
            .min(total.saturating_sub(page));
    }

    pub(crate) fn press(&mut self, choice: Option<Choice>) {
        self.pressed =
            choice.map(|choice| (self.current().map(WaitingCard::key), choice));
    }

    /// The left button came up over `choice`.
    pub(crate) fn release(&mut self, choice: Option<Choice>, now: Instant) -> Chosen {
        let Some((card, pressed)) = self.pressed.take() else {
            return Chosen::Nothing;
        };
        if Some(pressed) != choice || card != self.current().map(WaitingCard::key) {
            return Chosen::Nothing;
        }
        self.choose(pressed, now)
    }

    pub(crate) fn hold_enter(&mut self, key: PhysicalKey) {
        if let Some(focus) = self.focus {
            self.held_enter = Some((key, self.current().map(WaitingCard::key), focus));
        }
    }

    /// `key` came up. Enter chooses only on the release of the press that began
    /// on the same card.
    pub(crate) fn release_key(&mut self, key: PhysicalKey, now: Instant) -> Chosen {
        match self.held_enter {
            Some((held, card, choice)) if held == key => {
                self.held_enter = None;
                if card == self.current().map(WaitingCard::key) {
                    self.choose(choice, now)
                } else {
                    Chosen::Nothing
                }
            }
            _ => Chosen::Nothing,
        }
    }

    fn choose(&mut self, choice: Choice, now: Instant) -> Chosen {
        match choice {
            Choice::Reopen => {
                self.set_aside.clear();
                self.follow_current(now);
                Chosen::Redraw
            }
            Choice::Later => {
                self.set_aside = self.waiting.iter().map(WaitingCard::key).collect();
                self.focus = None;
                self.follow_current(now);
                Chosen::Redraw
            }
            Choice::ShowPane => match self.current().and_then(|c| c.card.route_id()) {
                Some(route) => {
                    self.focus = None;
                    Chosen::ShowPane(route)
                }
                None => Chosen::Nothing,
            },
            Choice::Deny | Choice::Allow => {
                if !self.armed(now) {
                    return Chosen::Nothing;
                }
                let Some((provider, card)) = self.current().map(WaitingCard::key) else {
                    return Chosen::Nothing;
                };
                // Gone at once, so it cannot be answered twice.
                self.answered.push((provider, card));
                self.waiting
                    .retain(|waiting| waiting.key() != (provider, card));
                self.follow_current(now);
                Chosen::Answer {
                    provider,
                    card,
                    answer: if choice == Choice::Allow {
                        DecisionAnswer::Allow
                    } else {
                        DecisionAnswer::Deny
                    },
                }
            }
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Rect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl Rect {
    fn contains(self, x: f32, y: f32) -> bool {
        x >= self.x && x < self.x + self.width && y >= self.y && y < self.y + self.height
    }

    fn paint(self, sugarloaf: &mut Sugarloaf, color: [f32; 4], radius: f32) {
        sugarloaf.rounded_rect(
            None,
            self.x,
            self.y,
            self.width,
            self.height,
            color,
            0.0,
            radius,
            ORDER,
        );
    }

    fn grown(self, by: f32) -> Self {
        Self {
            x: self.x - by,
            y: self.y - by,
            width: self.width + by * 2.0,
            height: self.height + by * 2.0,
        }
    }
}

/// Allow and Deny at the right edge of a card, Later and Show pane at the left.
fn button_row(
    choices: &[Choice],
    x: f32,
    width: f32,
    y: f32,
) -> SmallVec<[(Choice, Rect); 4]> {
    let gap = 8.0;
    let button_width = ((width - PADDING * 2.0 - gap * 3.0) / 4.0).min(96.0);
    let button = |left: f32| Rect {
        x: left,
        y,
        width: button_width,
        height: BUTTON,
    };
    let answers = |choice: &Choice| matches!(choice, Choice::Allow | Choice::Deny);
    let mut buttons = SmallVec::new();
    let mut right = x + width - PADDING;
    for choice in choices.iter().rev().filter(|choice| answers(choice)) {
        right -= button_width;
        buttons.push((*choice, button(right)));
        right -= gap;
    }
    let mut left = x + PADDING;
    for choice in choices.iter().filter(|choice| !answers(choice)) {
        buttons.push((*choice, button(left)));
        left += button_width + gap;
    }
    buttons
}

/// The window the card is drawn in: size in physical pixels, its scale, the
/// logical height of the chrome above the terminal and the advance of one
/// character of the code font.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Frame {
    pub width: f32,
    pub height: f32,
    pub scale: f32,
    pub top: f32,
    pub advance: f32,
}

/// Where each part of the card goes.
pub(crate) struct Layout {
    card: Rect,
    body: Option<Rect>,
    buttons: SmallVec<[(Choice, Rect); 4]>,
    /// The shown lines of the body and the number of lines in all.
    pub(crate) lines: Vec<String>,
    pub(crate) first: usize,
    pub(crate) total: usize,
    title_y: f32,
    context_y: Option<f32>,
    warning_y: Option<f32>,
    notice_y: Option<f32>,
    hint_y: Option<f32>,
    scale: f32,
}

impl Layout {
    /// `None` when there is nothing to show.
    pub(crate) fn new(cards: &DecisionCards, frame: Frame) -> Option<Self> {
        if cards.is_empty() {
            return None;
        }
        let viewport = Viewport::from_physical(frame.width, frame.height, frame.scale);
        let width = WIDTH.min(viewport.width - MARGIN * 2.0);
        let x = viewport.width - width - MARGIN;
        let y = frame.top.max(0.0) + MARGIN;
        let available = viewport.height - y - MARGIN;
        if width < 160.0 || available < BUTTON + PADDING {
            return None;
        }
        let Some(waiting) = cards.current() else {
            return Some(Self::chip(x, y, width, viewport.scale));
        };
        let card = &waiting.card;
        let columns =
            (((width - PADDING * 2.0 - 16.0) / frame.advance.max(1.0)) as usize).max(8);
        let all = wrap(card.body(), columns);
        let has_context = card.context().is_some();
        let has_warning = card.warning().is_some();
        let fixed = PADDING * 2.0
            + LINE
            + if has_context { LINE } else { 0.0 }
            + if has_warning { LINE } else { 0.0 }
            + 8.0
            + BUTTON
            + LINE;
        // Room for the body, one notice line about what is not shown included.
        let room = ((available - fixed - 12.0 - LINE) / LINE).floor();
        if room < 2.0 {
            // Too small to read what would be allowed: offer no answer here.
            return Some(Self::chip(x, y, width, viewport.scale));
        }
        let page = (room as usize).min(MAX_LINES).min(all.len().max(1));
        let total = all.len();
        let first = cards.scroll.min(total.saturating_sub(page));
        let lines: Vec<String> = all.into_iter().skip(first).take(page).collect();
        let notice = total > page || card.body_is_cut();

        let mut line_y = y + PADDING;
        let title_y = line_y;
        line_y += LINE;
        let context_y = has_context.then(|| {
            let at = line_y;
            line_y += LINE;
            at
        });
        let warning_y = has_warning.then(|| {
            let at = line_y;
            line_y += LINE;
            at
        });
        let body = Rect {
            x: x + PADDING,
            y: line_y + 4.0,
            width: width - PADDING * 2.0,
            height: page as f32 * LINE + 8.0,
        };
        line_y = body.y + body.height + 4.0;
        let notice_y = notice.then(|| {
            let at = line_y;
            line_y += LINE;
            at
        });
        let buttons_y = line_y + 4.0;
        let hint_y = buttons_y + BUTTON + 6.0;
        let height = hint_y + LINE - y + PADDING / 2.0;

        let buttons = button_row(&cards.choices(), x, width, buttons_y);
        Some(Self {
            card: Rect {
                x,
                y,
                width,
                height,
            },
            body: Some(body),
            buttons,
            lines,
            first,
            total,
            title_y,
            context_y,
            warning_y,
            notice_y,
            hint_y: Some(hint_y),
            scale: viewport.scale,
        })
    }

    /// The small form: how many wait, and a button to read them.
    fn chip(x: f32, y: f32, width: f32, scale: f32) -> Self {
        let width_of_chip = width.min(280.0);
        let card = Rect {
            x: x + width - width_of_chip,
            y,
            width: width_of_chip,
            height: BUTTON + PADDING,
        };
        let mut buttons = SmallVec::new();
        buttons.push((
            Choice::Reopen,
            Rect {
                x: card.x + card.width - 84.0 - PADDING / 2.0,
                y: card.y + PADDING / 2.0,
                width: 84.0,
                height: BUTTON,
            },
        ));
        Self {
            card,
            body: None,
            buttons,
            lines: Vec::new(),
            first: 0,
            total: 0,
            title_y: card.y + (card.height - BODY_FONT_SIZE) / 2.0 - 1.0,
            context_y: None,
            warning_y: None,
            notice_y: None,
            hint_y: None,
            scale,
        }
    }

    pub(crate) fn page(&self) -> usize {
        self.lines.len()
    }

    /// `None` off the card, `Some(None)` on it but off its buttons. The point
    /// is in physical pixels.
    pub(crate) fn hit(&self, (x, y): (f32, f32)) -> Option<Option<Choice>> {
        let (x, y) = (x / self.scale, y / self.scale);
        self.card.contains(x, y).then(|| {
            self.buttons
                .iter()
                .find(|(_, rect)| rect.contains(x, y))
                .map(|(choice, _)| *choice)
        })
    }

    pub(crate) fn render(
        &self,
        sugarloaf: &mut Sugarloaf,
        theme: UiTheme,
        cards: &DecisionCards,
        shortcut: Option<&str>,
    ) {
        sugarloaf.begin_modal_layer();
        let width = self.card.width - PADDING * 2.0;
        let x = self.card.x + PADDING;
        // An anchored popover, like the tab menu: it floats without taking over.
        Rect {
            y: self.card.y + 4.0,
            ..self.card
        }
        .paint(
            sugarloaf,
            theme.shadow(POPOVER_SHADOW_ALPHA),
            POPOVER_RADIUS,
        );
        self.card.paint(sugarloaf, theme.border, POPOVER_RADIUS);
        self.card
            .grown(-1.0)
            .paint(sugarloaf, theme.surface, POPOVER_RADIUS - 1.0);
        match cards.current().filter(|_| self.body.is_some()) {
            Some(waiting) => {
                self.render_question(sugarloaf, theme, &waiting.card, cards.len());
            }
            None => self.render_count(sugarloaf, theme, cards.len()),
        }
        self.render_buttons(sugarloaf, theme, cards);
        if let Some(at) = self.hint_y {
            let hint = match (cards.focused(), shortcut) {
                (Some(_), _) => {
                    "Tab to choose · Enter to confirm · Esc to leave".to_owned()
                }
                (None, Some(shortcut)) => format!("{shortcut} to answer by keyboard"),
                (None, None) => "Answer with the mouse or the command palette".to_owned(),
            };
            let caption = DrawOpts {
                font_size: CAPTION_FONT_SIZE,
                ..muted_text(theme)
            };
            draw(sugarloaf, x, at, &hint, width, &caption);
        }
        sugarloaf.end_modal_layer();
    }

    /// Everything about one question but its buttons.
    fn render_question(
        &self,
        sugarloaf: &mut Sugarloaf,
        theme: UiTheme,
        card: &DecisionCard,
        waiting: usize,
    ) {
        let width = self.card.width - PADDING * 2.0;
        let x = self.card.x + PADDING;
        let muted = muted_text(theme);
        let counter = (waiting > 1).then(|| format!("{waiting} waiting"));
        let caption = DrawOpts {
            font_size: CAPTION_FONT_SIZE,
            ..muted
        };
        let counter_width = counter
            .as_deref()
            .map_or(0.0, |text| sugarloaf.text_mut().measure(text, &caption));
        draw(
            sugarloaf,
            x,
            self.title_y,
            card.title(),
            width - counter_width - 8.0,
            &title_text(theme),
        );
        if let Some(counter) = counter {
            sugarloaf.text_mut().draw(
                x + width - counter_width,
                self.title_y,
                &counter,
                &caption,
            );
        }
        if let (Some(at), Some(context)) = (self.context_y, card.context()) {
            draw(sugarloaf, x, at, context, width, &muted);
        }
        if let (Some(at), Some(warning)) = (self.warning_y, card.warning()) {
            let warn = DrawOpts {
                color: color_u8(theme.warning),
                bold: true,
                ..muted
            };
            draw(sugarloaf, x, at, warning, width, &warn);
        }
        if let Some(body) = self.body {
            body.paint(sugarloaf, theme.background, CONTROL_RADIUS);
            let code = code_options(theme);
            for (row, line) in self.lines.iter().enumerate() {
                sugarloaf.text_mut().draw(
                    body.x + 8.0,
                    body.y + 6.0 + row as f32 * LINE,
                    line,
                    &code,
                );
            }
        }
        if let Some(at) = self.notice_y {
            let color = if card.body_is_cut() {
                theme.warning
            } else {
                theme.muted_text
            };
            let options = DrawOpts {
                color: color_u8(color),
                ..muted
            };
            let notice = self.notice(card.body_is_cut());
            draw(sugarloaf, x, at, &notice, width, &options);
        }
    }

    /// The small form's text.
    fn render_count(&self, sugarloaf: &mut Sugarloaf, theme: UiTheme, waiting: usize) {
        let text = if waiting == 1 {
            "1 approval waiting".to_owned()
        } else {
            format!("{waiting} approvals waiting")
        };
        draw(
            sugarloaf,
            self.card.x + PADDING,
            self.title_y,
            &text,
            self.card.width - PADDING * 2.0 - 92.0,
            &title_text(theme),
        );
    }

    fn render_buttons(
        &self,
        sugarloaf: &mut Sugarloaf,
        theme: UiTheme,
        cards: &DecisionCards,
    ) {
        for (choice, rect) in &self.buttons {
            let focused = cards.focused() == Some(*choice);
            if focused {
                rect.grown(2.0)
                    .paint(sugarloaf, theme.accent, CONTROL_RADIUS + 2.0);
            }
            let hovered = cards.hovered == Some(*choice);
            rect.paint(
                sugarloaf,
                if focused || hovered {
                    theme.raised
                } else {
                    theme.background
                },
                CONTROL_RADIUS,
            );
            let options = DrawOpts {
                font_size: LABEL_FONT_SIZE,
                color: color_u8(match choice {
                    Choice::Allow => theme.success,
                    Choice::Deny => theme.danger,
                    _ => theme.text,
                }),
                bold: true,
                ..DrawOpts::default()
            };
            let label = elide_end(sugarloaf, choice.label(), rect.width - 4.0, &options);
            let measured = sugarloaf.text_mut().measure(&label, &options);
            sugarloaf.text_mut().draw(
                rect.x + (rect.width - measured) / 2.0,
                rect.y + (rect.height - LABEL_FONT_SIZE) / 2.0 - 1.0,
                &label,
                &options,
            );
        }
    }

    fn notice(&self, cut: bool) -> String {
        let below = self.total.saturating_sub(self.first + self.lines.len());
        let mut notice = if self.total > self.lines.len() {
            format!(
                "Lines {}–{} of {} · scroll to read{}",
                self.first + 1,
                self.first + self.lines.len(),
                self.total,
                if below > 0 { " the rest" } else { "" }
            )
        } else {
            String::new()
        };
        if cut {
            if !notice.is_empty() {
                notice.push_str(" · ");
            }
            notice.push_str("Only the start is shown; check the agent's pane");
        }
        notice
    }

    /// The card for assistive technology. It is not modal: the terminal stays
    /// usable, and the keyboard reaches it through the approvals shortcut.
    pub(crate) fn accessibility(
        &self,
        cards: &DecisionCards,
        viewport: accesskit::Rect,
    ) -> automexia_ui_model::accessibility::Surface {
        use accesskit::{Live, Node, Role};
        use automexia_ui_model::accessibility::{
            physical_bounds, sanitize_accessible_text, Surface,
        };
        let bounds = |rect: Rect| {
            physical_bounds(
                [rect.x, rect.y, rect.width, rect.height],
                self.scale,
                viewport,
            )
        };
        let title = match cards.current() {
            Some(waiting) if self.body.is_some() => waiting.card.title().to_owned(),
            _ => format!("{} approvals waiting", cards.len()),
        };
        let mut surface =
            Surface::dialog(u64::MAX - 11, &title, bounds(self.card).unwrap_or(viewport));
        if let Some(root) = surface.elements.first_mut() {
            root.node.clear_modal();
            root.node.set_live(Live::Polite);
        }
        if let Some(waiting) = cards.current().filter(|_| self.body.is_some()) {
            let card = &waiting.card;
            let mut explanation = Node::new(Role::Label);
            let mut text = String::new();
            for part in [card.warning(), card.context()].into_iter().flatten() {
                text.push_str(part);
                text.push_str(". ");
            }
            text.push_str(card.body());
            explanation.set_label(sanitize_accessible_text(&text));
            surface.push(1, explanation, false);
        }
        for (choice, rect) in &self.buttons {
            let mut button = Node::new(Role::Button);
            button.set_label(choice.label());
            if let Some(bounds) = bounds(*rect) {
                button.set_bounds(bounds);
            }
            surface.push(
                choice.accessibility_id(),
                button,
                cards.focused() == Some(*choice),
            );
        }
        surface
    }
}

fn title_text(theme: UiTheme) -> DrawOpts {
    DrawOpts {
        font_size: BODY_FONT_SIZE,
        color: color_u8(theme.text),
        bold: true,
        ..DrawOpts::default()
    }
}

fn muted_text(theme: UiTheme) -> DrawOpts {
    DrawOpts {
        font_size: LABEL_FONT_SIZE,
        color: color_u8(theme.muted_text),
        ..DrawOpts::default()
    }
}

pub(crate) fn code_options(theme: UiTheme) -> DrawOpts {
    DrawOpts {
        font_size: BODY_FONT_SIZE,
        color: color_u8(theme.text),
        ..DrawOpts::default()
    }
}

fn draw(
    sugarloaf: &mut Sugarloaf,
    x: f32,
    y: f32,
    text: &str,
    width: f32,
    options: &DrawOpts,
) {
    let fitted = elide_end(sugarloaf, text, width.max(0.0), options);
    sugarloaf.text_mut().draw(x, y, &fitted, options);
}

/// The body broken into lines of at most `columns` cells, so that no part of
/// what would be allowed is left off the screen.
pub(crate) fn wrap(body: &str, columns: usize) -> Vec<String> {
    let mut lines = Vec::new();
    for source in body.split('\n') {
        let mut line = String::new();
        let mut used = 0;
        for character in source.chars() {
            let width = character.width().unwrap_or(0);
            if used + width > columns && !line.is_empty() {
                lines.push(std::mem::take(&mut line));
                used = 0;
            }
            line.push(character);
            used += width;
        }
        lines.push(line);
    }
    lines
}

#[cfg(test)]
#[path = "decision_card_tests.rs"]
mod tests;
