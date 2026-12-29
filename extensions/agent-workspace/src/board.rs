//! The board: agent panes and approval cards as plain text.
//!
//! Everything a card shows came from an agent, so it is untrusted: it is
//! stripped of control characters and direction overrides before it reaches a
//! terminal, which would otherwise obey an escape sequence hidden in a command.

use crate::agent::AgentState;
use crate::event::PLAN_TOOL;
use crate::policy::Risk;
use crate::registry::Overlap;
use crate::service::{PendingSummary, StateSnapshot};
use crate::MAX_PLAN_BYTES;

/// Lines of a plan shown on its card; `v` shows the rest.
const PLAN_LINES: usize = 10;
/// Longest note sent back with a denial, in characters.
const MAX_NOTE_CHARS: usize = 400;
/// Shared files named on the board.
const SHOWN_OVERLAPS: usize = 5;

/// What the user typed at the board.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum BoardCommand {
    Approve(Option<u64>),
    Deny(Option<u64>),
    /// Deny and tell the agent why.
    DenyWith(Option<u64>, String),
    /// Show a card's whole plan, or go back.
    View(Option<u64>),
    Quit,
    Help,
    Refresh,
    Unknown(String),
}

/// Read one line of input. A bare `a` or `d` answers the only open card, and
/// words after `d` are sent to the agent as the reason.
pub fn parse_command(line: &str) -> BoardCommand {
    let line = line.trim();
    if line.is_empty() {
        return BoardCommand::Refresh;
    }
    let (verb, rest) = split_word(line);
    let (first, after) = split_word(rest);
    let number = first.trim_start_matches('#').parse::<u64>().ok();
    let (target, words) = match number {
        Some(number) => (Some(number), after),
        None => (None, rest),
    };
    let alone = words.is_empty();
    match verb.to_lowercase().as_str() {
        "a" | "y" | "yes" | "approve" | "allow" if alone => BoardCommand::Approve(target),
        "d" | "n" | "no" | "deny" if alone => BoardCommand::Deny(target),
        "d" | "n" | "no" | "deny" => {
            BoardCommand::DenyWith(target, sanitize(words, MAX_NOTE_CHARS))
        }
        "v" | "view" if alone => BoardCommand::View(target),
        "q" | "quit" | "exit" if rest.is_empty() => BoardCommand::Quit,
        "?" | "h" | "help" if rest.is_empty() => BoardCommand::Help,
        _ => BoardCommand::Unknown(sanitize(line, 40)),
    }
}

/// The first word and what follows it.
fn split_word(text: &str) -> (&str, &str) {
    let (word, rest) = text.split_once(char::is_whitespace).unwrap_or((text, ""));
    (word, rest.trim_start())
}

/// Make agent-supplied text safe to print and at most `max` characters long.
pub fn sanitize(text: &str, max: usize) -> String {
    let mut out = String::new();
    let mut count = 0;
    for c in text.chars() {
        let mapped = match c {
            '\n' | '\r' | '\t' => ' ',
            // Hidden and reordering characters are dropped; other controls show.
            c if c.is_control() => '·',
            c if automexia_text::is_forbidden_in_shown_text(c) => continue,
            c => c,
        };
        if count == max {
            out.push('…');
            return out;
        }
        out.push(mapped);
        count += 1;
    }
    out
}

pub fn format_age(ms: u64) -> String {
    let seconds = ms / 1000;
    match seconds {
        0..=59 => format!("{seconds}s"),
        60..=3599 => format!("{}m", seconds / 60),
        _ => format!("{}h", seconds / 3600),
    }
}

/// One-line reminder shown under the board.
pub const HELP: &str =
    "a [n] approve · d [n] [why] deny · v [n] plan · enter refresh · ? help · q quit";

/// Longer explanation, shown when the user types `?`.
pub const HELP_LONG: &str = "Type a to approve or d to deny the card that is waiting. When several wait, add the number: a 7. Words after d are sent to the agent as the reason: d 7 add tests first. v shows a whole plan and v goes back. Press enter to refresh, q to quit. Unanswered cards expire on their own and the agent then asks in its own prompt.";

/// Draw the whole board for a terminal `width` columns wide.
pub fn render(snapshot: &StateSnapshot, now_ms: u64, width: usize) -> String {
    let width = width.clamp(40, 200);
    let waiting = snapshot
        .panes
        .iter()
        .filter(|p| p.state == AgentState::WaitingForUser)
        .count();
    let mut out = String::new();
    out.push_str(&format!(
        "Automexia agents · {} {} · {} waiting for you\n",
        snapshot.panes.len(),
        if snapshot.panes.len() == 1 {
            "pane"
        } else {
            "panes"
        },
        waiting
    ));
    out.push_str(&"─".repeat(width.min(72)));
    out.push('\n');
    if snapshot.panes.is_empty() {
        out.push_str("No agent has reported yet. Start Claude Code or Codex in an Automexia pane\nafter running `automexia agent setup`.\n");
    }
    for pane in &snapshot.panes {
        let marker = if pane.state.needs_attention() {
            '!'
        } else {
            ' '
        };
        let directory = pane
            .cwd
            .as_deref()
            .map(|d| sanitize(d, width.saturating_sub(48).max(10)))
            .unwrap_or_default();
        out.push_str(&format!(
            "{marker} {:<16} {:<13} {:<14} {:>4} ago  {directory}\n",
            pane.state.label(),
            pane.agent.display_name(),
            sanitize(pane.pane.as_str(), 14),
            format_age(now_ms.saturating_sub(pane.updated_ms)),
        ));
    }
    out.push_str(&overlap_warning(&snapshot.overlaps, width));
    out.push('\n');
    if snapshot.pending.is_empty() {
        out.push_str("No approvals waiting.\n");
    } else {
        out.push_str("Approvals waiting\n");
        for approval in &snapshot.pending {
            out.push_str(&render_card(approval, now_ms, width));
        }
    }
    if snapshot.audit_errors > 0 {
        out.push_str(&format!(
            "\nWarning: {} audit {} could not be written{}\n",
            snapshot.audit_errors,
            if snapshot.audit_errors == 1 {
                "record"
            } else {
                "records"
            },
            snapshot
                .last_audit_error
                .as_deref()
                .map(|e| format!(" ({})", sanitize(e, 80)))
                .unwrap_or_default()
        ));
    }
    out.push('\n');
    out.push_str(HELP);
    out.push('\n');
    out
}

/// The files two or more agents have changed, with what to do about it.
fn overlap_warning(overlaps: &[Overlap], width: usize) -> String {
    if overlaps.is_empty() {
        return String::new();
    }
    let mut out = "\n! More than one agent is changing the same file:\n".to_owned();
    for overlap in overlaps.iter().take(SHOWN_OVERLAPS) {
        let agents: Vec<String> = overlap
            .agents
            .iter()
            .map(|sharer| {
                format!(
                    "{} {}",
                    sharer.agent.display_name(),
                    sanitize(sharer.pane.as_str(), 14)
                )
            })
            .collect();
        out.push_str(&format!(
            "    {}\n      {}\n",
            sanitize_end(&overlap.path, width.saturating_sub(6)),
            agents.join(", ")
        ));
    }
    let more = overlaps.len().saturating_sub(SHOWN_OVERLAPS);
    if more > 0 {
        out.push_str(&format!("    and {more} more\n"));
    }
    out.push_str(
        "  Give each task its own folder with `automexia agent worktree add`.\n",
    );
    out
}

/// Like [`sanitize`], keeping the end, where a path's file name is.
fn sanitize_end(text: &str, max: usize) -> String {
    let whole = sanitize(text, usize::MAX);
    let length = whole.chars().count();
    if length <= max {
        return whole;
    }
    let kept: String = whole.chars().skip(length + 1 - max.max(1)).collect();
    format!("…{kept}")
}

/// What a card asks for, in words.
fn asked(tool: &str) -> String {
    if tool == PLAN_TOOL {
        "proposes a plan".to_owned()
    } else {
        sanitize(tool, 24)
    }
}

/// The plan's text without the empty lines around it.
fn plan_lines(approval: &PendingSummary) -> Vec<&str> {
    let plan = approval.plan.as_deref().unwrap_or_default();
    plan.trim_matches(['\n', '\r']).lines().collect()
}

fn plan_preview(approval: &PendingSummary, width: usize) -> String {
    let lines = plan_lines(approval);
    if lines.is_empty() {
        return "      The plan was not sent. Read it in the agent's pane.\n".to_owned();
    }
    let mut out: String = lines
        .iter()
        .take(PLAN_LINES)
        .map(|line| format!("      │ {}\n", sanitize(line, width)))
        .collect();
    let more = lines.len().saturating_sub(PLAN_LINES);
    if more > 0 {
        out.push_str(&format!(
            "      │ … {more} more line(s): v {} shows all\n",
            approval.id
        ));
    }
    out
}

/// A card's whole plan, wrapped to the board's width.
pub fn render_plan(approval: &PendingSummary, now_ms: u64, width: usize) -> String {
    let width = width.clamp(40, 200);
    let rule = "─".repeat(width.min(72));
    let mut out = format!(
        "Plan from {} · pane {} · #{}  (answers in {})\n{rule}\n",
        approval.agent.display_name(),
        sanitize(approval.pane.as_str(), 14),
        approval.id,
        format_age(approval.deadline_ms.saturating_sub(now_ms)),
    );
    for line in plan_lines(approval) {
        for piece in wrapped(&sanitize(line, MAX_PLAN_BYTES), width - 1) {
            out.push_str(&piece);
            out.push('\n');
        }
    }
    let id = approval.id;
    out.push_str(&format!(
        "{rule}\nv back · a {id} approve · d {id} [why] send it back\n"
    ));
    out
}

/// `line` in pieces of at most `columns` characters, cut at spaces when it can.
fn wrapped(line: &str, columns: usize) -> Vec<String> {
    let mut pieces = Vec::new();
    let mut rest = line;
    while let Some((end, _)) = rest.char_indices().nth(columns) {
        let cut = match rest[..end].rfind(' ') {
            Some(space) if space > 0 && !rest[end..].starts_with(' ') => space,
            _ => end,
        };
        pieces.push(rest[..cut].to_owned());
        rest = rest[cut..].strip_prefix(' ').unwrap_or(&rest[cut..]);
    }
    pieces.push(rest.to_owned());
    pieces
}

fn render_card(approval: &PendingSummary, now_ms: u64, width: usize) -> String {
    let body_width = width.saturating_sub(9).max(20);
    let remaining = approval.deadline_ms.saturating_sub(now_ms);
    let risk = match approval.risk {
        Risk::High => "HIGH RISK",
        Risk::Elevated => "elevated risk",
        Risk::Low => "low risk",
    };
    let mut card = format!(
        "\n  #{}  {}  ·  {} · pane {} · {}  (answers in {})\n",
        approval.id,
        risk,
        approval.agent.display_name(),
        sanitize(approval.pane.as_str(), 14),
        asked(&approval.tool),
        format_age(remaining),
    );
    if approval.tool == PLAN_TOOL {
        card.push_str(&plan_preview(approval, body_width));
    }
    if let Some(command) = &approval.command {
        card.push_str(&format!("      $ {}\n", sanitize(command, body_width)));
    }
    for path in approval.paths.iter().take(3) {
        card.push_str(&format!("      file {}\n", sanitize(path, body_width)));
    }
    if let Some(cwd) = &approval.cwd {
        card.push_str(&format!("      in {}\n", sanitize(cwd, body_width)));
    }
    if let Some(reason) = &approval.risk_reason {
        card.push_str(&format!("      why: {}\n", sanitize(reason, body_width)));
    }
    if let Some(rule) = &approval.rule {
        card.push_str(&format!("      rule: {}\n", sanitize(rule, 64)));
    }
    card
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::{AgentKind, PaneId};
    use crate::registry::AgentPane;

    fn pane(id: &str, state: AgentState) -> AgentPane {
        AgentPane {
            pane: PaneId::new(id).unwrap(),
            agent: AgentKind::ClaudeCode,
            state,
            session_id: None,
            cwd: Some("/home/me/project".into()),
            last_tool: None,
            pending_approvals: 0,
            updated_ms: 1_000,
        }
    }

    fn card(command: &str) -> PendingSummary {
        PendingSummary {
            id: 7,
            pane: PaneId::new("inst-3").unwrap(),
            agent: AgentKind::ClaudeCode,
            tool: "Bash".into(),
            command: Some(command.into()),
            paths: vec![],
            plan: None,
            cwd: Some("/work".into()),
            risk: Risk::High,
            risk_reason: Some("deletes recursively and without asking".into()),
            rule: None,
            created_ms: 0,
            deadline_ms: 90_000,
        }
    }

    fn snapshot() -> StateSnapshot {
        StateSnapshot {
            v: 1,
            updated_ms: 0,
            panes: vec![
                pane("inst-3", AgentState::WaitingForUser),
                pane("inst-1", AgentState::Working),
            ],
            pending: vec![card("rm -rf ./build")],
            overlaps: Vec::new(),
            audit_errors: 0,
            last_audit_error: None,
        }
    }

    #[test]
    fn the_board_shows_panes_states_and_cards() {
        let text = render(&snapshot(), 31_000, 100);
        assert!(text.contains("2 panes · 1 waiting for you"));
        assert!(text.contains("! waiting for you"));
        assert!(text.contains("working"));
        assert!(text.contains("#7  HIGH RISK"));
        assert!(text.contains("$ rm -rf ./build"));
        assert!(text.contains("why: deletes recursively"));
        assert!(text.contains("answers in 59s"));
        assert!(text.contains(HELP));
    }

    #[test]
    fn an_empty_board_explains_how_to_start() {
        let empty = StateSnapshot {
            panes: vec![],
            pending: vec![],
            ..snapshot()
        };
        let text = render(&empty, 0, 80);
        assert!(
            text.contains("No agent has reported yet")
                && text.contains("No approvals waiting")
        );
    }

    #[test]
    fn audit_problems_are_visible() {
        let mut state = snapshot();
        state.audit_errors = 2;
        state.last_audit_error = Some("disk full".into());
        assert!(render(&state, 0, 80)
            .contains("2 audit records could not be written (disk full)"));
    }

    #[test]
    fn hostile_text_cannot_drive_the_terminal() {
        let hostile = "echo hi\u{1b}[2J\u{1b}]0;pwned\u{7}\u{202e}drowssap\nsecond line";
        let mut state = snapshot();
        state.pending = vec![card(hostile)];
        let text = render(&state, 0, 100);
        assert!(
            !text.contains('\u{1b}')
                && !text.contains('\u{7}')
                && !text.contains('\u{202e}'),
            "{text:?}"
        );
        assert!(text.contains("echo hi·[2J·]0;pwned·drowssap second line"));
    }

    #[test]
    fn long_text_is_cut_to_the_width() {
        let long = "x".repeat(500);
        let text = render(
            &StateSnapshot {
                pending: vec![card(&long)],
                ..snapshot()
            },
            0,
            60,
        );
        let command_line = text
            .lines()
            .find(|line| line.trim_start().starts_with("$ "))
            .unwrap();
        assert!(command_line.chars().count() <= 60, "{command_line}");
        assert!(command_line.ends_with('…'));
        assert!(
            text.lines().all(|line| line.chars().count() <= 80),
            "{text}"
        );
    }

    #[test]
    fn input_is_parsed_forgivingly() {
        use BoardCommand::*;
        assert_eq!(parse_command(""), Refresh);
        assert_eq!(parse_command("  A "), Approve(None));
        assert_eq!(parse_command("approve #7"), Approve(Some(7)));
        assert_eq!(parse_command("d 12"), Deny(Some(12)));
        assert_eq!(parse_command("no"), Deny(None));
        assert_eq!(parse_command("Q"), Quit);
        assert_eq!(parse_command("?"), Help);
        assert!(matches!(parse_command("approve everything"), Unknown(_)));
        assert!(matches!(parse_command("a 1 2"), Unknown(_)));
        assert!(matches!(parse_command("q 3"), Unknown(_)));
        let Unknown(echo) = parse_command("\u{1b}[31mred") else {
            panic!()
        };
        assert!(!echo.contains('\u{1b}'));
    }

    #[test]
    fn ages_are_short() {
        assert_eq!(format_age(5_000), "5s");
        assert_eq!(format_age(125_000), "2m");
        assert_eq!(format_age(7_300_000), "2h");
    }

    #[test]
    fn words_after_a_denial_are_the_reason() {
        use BoardCommand::*;
        assert_eq!(
            parse_command("d Use the Existing Helper"),
            DenyWith(None, "Use the Existing Helper".into())
        );
        assert_eq!(
            parse_command("deny #3 add tests"),
            DenyWith(Some(3), "add tests".into())
        );
        assert_eq!(parse_command("v"), View(None));
        assert_eq!(parse_command("view 4"), View(Some(4)));
        assert!(matches!(parse_command("v all"), Unknown(_)));
        let DenyWith(_, note) = parse_command("d \u{1b}]0;x\u{7}") else {
            panic!()
        };
        assert!(!note.contains('\u{1b}'));
    }

    #[test]
    fn a_whole_plan_is_wrapped_and_cannot_control_the_terminal() {
        let mut card = card("unused");
        card.tool = "ExitPlanMode".into();
        card.command = None;
        card.plan = Some(format!("\n\u{1b}[2J{}\nlast", "word ".repeat(40)));
        let text = render_plan(&card, 0, 40);
        assert!(!text.contains('\u{1b}'), "{text}");
        assert!(
            text.lines().all(|line| line.chars().count() <= 72),
            "{text}"
        );
        assert!(text.contains("\nlast\n"), "{text}");
        assert_eq!(wrapped("aaaa bbbb cccc", 9), ["aaaa bbbb", "cccc"]);
        assert_eq!(wrapped("abcdefgh", 3), ["abc", "def", "gh"]);
        card.plan = None;
        assert!(plan_preview(&card, 40).contains("not sent"));
    }

    #[test]
    fn a_shared_file_is_named_with_who_shares_it() {
        let mut state = snapshot();
        let sharer = |id: &str, agent| crate::registry::Sharer {
            pane: PaneId::new(id).unwrap(),
            agent,
        };
        state.overlaps = (0..7)
            .map(|n| Overlap {
                path: format!("/home/me/{}/src/file{n}\u{1b}.rs", "deep".repeat(30)),
                agents: vec![
                    sharer("inst-1", AgentKind::ClaudeCode),
                    sharer("inst-3", AgentKind::Codex),
                ],
            })
            .collect();
        let text = render(&state, 2_000, 60);
        assert!(text.contains("More than one agent"), "{text}");
        assert!(text.contains("file0·.rs"), "{text}");
        assert!(text.contains("Claude Code inst-1, Codex inst-3"), "{text}");
        assert!(text.contains("and 2 more"), "{text}");
        assert!(!text.contains('\u{1b}'));
    }
}
