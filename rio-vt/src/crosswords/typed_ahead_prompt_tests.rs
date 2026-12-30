//! Input typed before the line editor starts is echoed by the terminal driver
//! below the context rows, so the editor draws its prompt on a row that no
//! prompt mark has claimed. `OSC 133;B` still names that row as the input row.

use super::*;
use crate::crosswords::grid::row::{PromptInputShell, SemanticPrompt};
use crate::event::VoidListener;
use crate::performer::handler::Processor;

const IDENTITY: &[u8] = b"\x1b]1337;SetUserVar=automexia_shell=MQ==\x07\
\x1b]1337;SetUserVar=automexia_shell_name=enNo\x07";

/// The context rows a prompt hook prints before the line editor starts.
const CONTEXT: &[u8] =
    b"\x1b]133;A;aid=1\x07 \r\n\x1b]133;P;k=c;aid=1\x07/work\r\n\x1b]133;P;k=c;aid=1\x07";

/// The editor's own prompt, then the input it read back.
const EDITOR: &[u8] = b"\r\x1b[J> \x1b]133;B\x07\x1b[Kecho ok";

fn terminal() -> (Crosswords<VoidListener>, Processor) {
    let term = Crosswords::new(
        CrosswordsSize::new(40, 12),
        CursorShape::Block,
        VoidListener {},
        crate::event::WindowId::from(0),
        0,
        100,
    );
    (term, Processor::default())
}

fn input_rows(term: &Crosswords<VoidListener>) -> Vec<(i32, usize)> {
    (0..term.grid.screen_lines() as i32)
        .filter_map(|line| {
            let input = term.grid[Line(line)].semantic_input?;
            assert_eq!(input.shell, PromptInputShell::Posix);
            Some((line, input.column))
        })
        .collect()
}

#[test]
fn an_editor_prompt_below_echoed_input_is_the_input_row() {
    let (mut term, mut parser) = terminal();
    parser.advance(&mut term, IDENTITY);
    parser.advance(&mut term, CONTEXT);
    // Each typed line, with Enter, is echoed before the editor draws.
    parser.advance(&mut term, b"echo ok\r\necho again\r\n");
    parser.advance(&mut term, EDITOR);

    assert_eq!(input_rows(&term), [(4, 2)]);
    let row = &term.grid[Line(4)];
    assert_eq!(row.semantic_prompt, SemanticPrompt::PromptContinuation);
    assert_eq!(row.semantic_prompt_id, Some(1));
}

#[test]
fn a_prompt_without_echoed_input_keeps_its_input_row() {
    let (mut term, mut parser) = terminal();
    parser.advance(&mut term, IDENTITY);
    parser.advance(&mut term, CONTEXT);
    parser.advance(&mut term, EDITOR);

    assert_eq!(input_rows(&term), [(2, 2)]);
}

#[test]
fn a_mark_printed_by_a_command_claims_no_row() {
    let (mut term, mut parser) = terminal();
    parser.advance(&mut term, IDENTITY);
    parser.advance(&mut term, CONTEXT);
    parser.advance(&mut term, EDITOR);
    parser.advance(&mut term, b"\r\n\x1b]133;C\x07out\r\n> \x1b]133;B\x07text");

    assert_eq!(input_rows(&term), [(2, 2)]);
    assert_eq!(term.grid[Line(4)].semantic_prompt, SemanticPrompt::None);
}
