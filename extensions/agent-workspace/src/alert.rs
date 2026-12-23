//! Telling the person that an approval waits, even when the board is not the
//! pane in front.
//!
//! The board is a terminal program, so it uses what a terminal already offers
//! and Automexia already understands: a window title with the number of cards
//! that wait, a bell, and a desktop notification request (OSC 777). Automexia
//! shows a requested notification only while its window is in the background
//! and limits how many it raises (ADR 0111), so the board adds no policy of its
//! own beyond saying each card once. A person who does not want the sounds or
//! notifications turns them off there, or passes `--no-alerts` to the board.
//!
//! An agent names its own tool, so the text is hostile input. A notification
//! may appear on a locked screen, so it carries only the agent's display name
//! and a bounded, sanitized tool name, never a command, a path or a directory.

use std::collections::BTreeSet;

use crate::agent::AgentKind;
use crate::board::sanitize;
use crate::event::PLAN_TOOL;

/// The title the board shows while nothing waits.
const TITLE: &str = "Automexia agents";
/// Longest tool name shown in a notification.
const MAX_TOOL_CHARS: usize = 32;
const BELL: u8 = 0x07;

/// One card that waits for the person.
#[derive(Clone, Copy, Debug)]
pub struct Waiting<'a> {
    pub id: u64,
    pub agent: AgentKind,
    pub tool: &'a str,
}

/// Remembers what the person has already been told.
#[derive(Debug)]
pub struct Alerter {
    enabled: bool,
    /// The cards that waited at the last update, so each is announced once.
    known: BTreeSet<u64>,
    /// The number of waiting cards the title shows.
    titled: usize,
}

impl Alerter {
    pub fn new(enabled: bool) -> Self {
        Self {
            enabled,
            known: BTreeSet::new(),
            titled: 0,
        }
    }

    /// The bytes to write to the terminal now, or none when nothing changed.
    ///
    /// `waiting` is every card that waits at this moment. Cards the person
    /// answered, or that expired, drop out of the memory here, which keeps it as
    /// small as the approval queue.
    pub fn update(&mut self, waiting: &[Waiting<'_>]) -> Vec<u8> {
        if !self.enabled {
            return Vec::new();
        }
        let fresh: Vec<&Waiting<'_>> = waiting
            .iter()
            .filter(|card| !self.known.contains(&card.id))
            .collect();
        self.known = waiting.iter().map(|card| card.id).collect();
        let mut out = Vec::new();
        if self.titled != waiting.len() {
            out.extend(title_sequence(waiting.len()));
            self.titled = waiting.len();
        }
        if !fresh.is_empty() {
            out.extend(notification_sequence(&fresh, waiting.len()));
            out.push(BELL);
        }
        out
    }
}

fn title_sequence(waiting: usize) -> Vec<u8> {
    let text = if waiting == 0 {
        TITLE.to_owned()
    } else {
        format!("● {waiting} waiting · {TITLE}")
    };
    format!("\x1b]2;{text}\x07").into_bytes()
}

/// `OSC 777 ; notify ; title ; body`. The body is built from fixed words, the
/// agent's display name and a cleaned tool name, so it cannot end the sequence
/// or add parameters.
fn notification_sequence(fresh: &[&Waiting<'_>], waiting: usize) -> Vec<u8> {
    let body = match fresh {
        [only] if only.tool == PLAN_TOOL => {
            format!("{} proposes a plan", only.agent.display_name())
        }
        [only] => format!(
            "{} asks to run {}",
            only.agent.display_name(),
            plain(only.tool)
        ),
        _ => format!("{waiting} approvals are waiting for you"),
    };
    format!("\x1b]777;notify;{TITLE};{body}\x07").into_bytes()
}

/// Text that is safe inside an OSC parameter: no control characters, no
/// separators, bounded.
fn plain(text: &str) -> String {
    sanitize(text, MAX_TOOL_CHARS).replace(';', ",")
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn card(id: u64, tool: &str) -> Waiting<'_> {
        Waiting {
            id,
            agent: AgentKind::ClaudeCode,
            tool,
        }
    }

    fn text(bytes: &[u8]) -> String {
        String::from_utf8(bytes.to_vec()).unwrap()
    }

    #[test]
    fn a_new_card_sets_the_title_notifies_and_rings_once() {
        let mut alerter = Alerter::new(true);
        let out = text(&alerter.update(&[card(7, "Bash")]));
        assert_eq!(
            out,
            "\x1b]2;● 1 waiting · Automexia agents\x07\
             \x1b]777;notify;Automexia agents;Claude Code asks to run Bash\x07\x07"
        );
        // Nothing new, so nothing more is said.
        assert!(alerter.update(&[card(7, "Bash")]).is_empty());
    }

    #[test]
    fn several_new_cards_are_announced_together() {
        let mut alerter = Alerter::new(true);
        alerter.update(&[card(1, "Bash")]);
        let out =
            text(&alerter.update(&[card(1, "Bash"), card(2, "Write"), card(3, "Edit")]));
        assert!(out.contains("● 3 waiting"), "{out:?}");
        assert!(out.contains("3 approvals are waiting for you"), "{out:?}");
        assert!(!out.contains("Write") && !out.contains("Edit"));
    }

    #[test]
    fn answering_updates_the_title_without_a_new_notification() {
        let mut alerter = Alerter::new(true);
        alerter.update(&[card(1, "Bash"), card(2, "Bash")]);
        let out = text(&alerter.update(&[card(2, "Bash")]));
        assert_eq!(out, "\x1b]2;● 1 waiting · Automexia agents\x07");
        let out = text(&alerter.update(&[]));
        assert_eq!(out, "\x1b]2;Automexia agents\x07");
        // A board that never had a card never touches the title.
        assert!(Alerter::new(true).update(&[]).is_empty());
    }

    #[test]
    fn a_card_that_returns_after_being_answered_is_announced_again() {
        let mut alerter = Alerter::new(true);
        alerter.update(&[card(1, "Bash")]);
        alerter.update(&[]);
        assert!(text(&alerter.update(&[card(2, "Bash")])).contains("asks to run"));
    }

    #[test]
    fn a_disabled_alerter_stays_silent() {
        let mut alerter = Alerter::new(false);
        assert!(alerter.update(&[card(1, "Bash")]).is_empty());
        assert!(alerter.update(&[]).is_empty());
    }

    #[test]
    fn the_codex_name_is_used_for_codex_cards() {
        let mut alerter = Alerter::new(true);
        let out = text(&alerter.update(&[Waiting {
            id: 1,
            agent: AgentKind::Codex,
            tool: "apply_patch",
        }]));
        assert!(out.contains("Codex asks to run apply_patch"), "{out:?}");
    }

    #[test]
    fn a_hostile_tool_name_cannot_break_out_of_its_sequence() {
        let mut alerter = Alerter::new(true);
        let hostile = "Bash\x1b]52;c;ZXZpbA==\x07;\u{9c}\u{202e}\r\n";
        let out = alerter.update(&[card(1, hostile)]);
        let framing: Vec<_> = out.iter().filter(|b| **b == 0x1b).collect();
        // Exactly the two sequences Automexia wrote, each ended by one bell,
        // then the standalone bell.
        assert_eq!(framing.len(), 2, "{:?}", text(&out));
        assert_eq!(out.iter().filter(|b| **b == BELL).count(), 3);
        let out = text(&out);
        assert!(!out.contains('\u{9c}') && !out.contains('\u{202e}'));
        assert!(!out.contains('\r') && !out.contains('\n'));
        // `777;notify;title;body` has three separators and the title one.
        assert_eq!(out.matches(';').count(), 4, "{out:?}");
    }

    #[test]
    fn long_tool_names_are_cut() {
        let mut alerter = Alerter::new(true);
        let long = "x".repeat(500);
        let out = text(&alerter.update(&[card(1, &long)]));
        assert!(out.len() < 200, "{}", out.len());
        assert!(out.contains('…'));
    }

    proptest! {
        #[test]
        fn any_tool_name_keeps_the_framing_intact(tool in "\\PC{0,80}|[\\x00-\\x1f;]{0,20}") {
            let mut alerter = Alerter::new(true);
            let out = alerter.update(&[card(1, &tool)]);
            prop_assert_eq!(out.iter().filter(|b| **b == 0x1b).count(), 2);
            prop_assert_eq!(out.iter().filter(|b| **b == BELL).count(), 3);
            let out = String::from_utf8(out).unwrap();
            prop_assert_eq!(out.matches(';').count(), 4);
            // Bound outside the macro: a brace in the text would be read as a
            // format placeholder.
            let breaks_out = out.contains(['\r', '\n', '\u{9c}', '\u{9b}']);
            prop_assert!(!breaks_out);
        }
    }

    #[test]
    fn a_plan_is_announced_in_words() {
        let mut alerter = Alerter::new(true);
        let out = text(&alerter.update(&[card(7, "ExitPlanMode")]));
        assert!(out.contains("Claude Code proposes a plan"), "{out:?}");
    }
}
