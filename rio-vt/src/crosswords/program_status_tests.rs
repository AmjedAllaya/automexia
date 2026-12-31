use super::super::*;
use crate::ansi::program_status::{BlockedKind, ProgramState};
use crate::performer::handler::Processor;
use std::cell::RefCell;
use std::rc::Rc;

const ROUTE: usize = 7;

#[derive(Clone, Default)]
struct Recorder {
    events: Rc<RefCell<Vec<RioEvent>>>,
}

impl EventListener for Recorder {
    fn send_event(&self, event: RioEvent, _id: WindowId) {
        self.events.borrow_mut().push(event);
    }
}

struct Terminal {
    term: Crosswords<Recorder>,
    parser: Processor,
    events: Recorder,
}

impl Terminal {
    fn new() -> Self {
        let events = Recorder::default();
        let term = Crosswords::new(
            CrosswordsSize::new(20, 8),
            CursorShape::Block,
            events.clone(),
            WindowId::from(0),
            ROUTE,
            16,
        );
        Self {
            term,
            parser: Processor::default(),
            events,
        }
    }

    fn feed(&mut self, bytes: &str) {
        self.parser.advance(&mut self.term, bytes.as_bytes());
    }

    /// The route of each status event since the last call.
    fn status_events(&self) -> Vec<usize> {
        self.events
            .events
            .borrow_mut()
            .drain(..)
            .filter_map(|event| match event {
                RioEvent::ProgramStatus(route) => Some(route),
                _ => None,
            })
            .collect()
    }

    fn replies(&self) -> Vec<String> {
        self.events
            .events
            .borrow()
            .iter()
            .filter_map(|event| match event {
                RioEvent::PtyWrite(ROUTE, text) => Some(text.clone()),
                _ => None,
            })
            .collect()
    }

    fn state(&self) -> Option<ProgramState> {
        self.term.program_status().map(|status| status.state)
    }
}

#[test]
fn the_support_query_is_answered_with_its_own_terminator() {
    for terminator in ["\x07", "\x1b\\"] {
        let mut terminal = Terminal::new();
        terminal.feed(&format!("\x1b]7501;?{terminator}"));
        assert_eq!(
            terminal.replies(),
            [format!(
                "\x1b]7501;?:states=idle,working,done,blocked,error:kinds=permission,question,auth{terminator}"
            )]
        );
        assert_eq!(terminal.state(), None);
    }
}

#[test]
fn reports_are_read_from_output_and_never_echoed() {
    let mut terminal = Terminal::new();
    // `msg` is `approve the edit`.
    terminal.feed(
        "\x1b]7501;state=blocked:kind=permission:app=agent:msg=YXBwcm92ZSB0aGUgZWRpdA==\x1b\\ok",
    );
    let status = terminal.term.program_status().unwrap();
    assert_eq!(status.state, ProgramState::Blocked);
    assert_eq!(status.kind, Some(BlockedKind::Permission));
    assert_eq!(status.app.as_deref(), Some("agent"));
    assert_eq!(status.message.as_deref(), Some("approve the edit"));
    assert!(terminal.replies().is_empty());
    assert_eq!(terminal.status_events(), [ROUTE]);
}

#[test]
fn one_event_waits_for_the_host_at_a_time() {
    let mut terminal = Terminal::new();
    for progress in 0..50 {
        terminal.feed(&format!("\x1b]7501;state=working:progress={progress}\x07"));
    }
    assert_eq!(terminal.status_events(), [ROUTE]);
    let taken = terminal.term.take_program_status().unwrap();
    assert_eq!(taken.progress, Some(49));

    // A repeat changes nothing; a change raises the next event.
    terminal.feed("\x1b]7501;state=working:progress=49\x07");
    assert!(terminal.status_events().is_empty());
    terminal.feed("\x1b]7501;state=done\x07");
    assert_eq!(terminal.status_events(), [ROUTE]);
}

#[test]
fn a_new_prompt_ends_the_program_but_keeps_its_result() {
    let mut terminal = Terminal::new();
    terminal.feed("\x1b]7501;state=working\x07");
    terminal.feed("\x1b]133;A\x07");
    assert_eq!(terminal.state(), None);

    terminal.feed("\x1b]7501;state=blocked\x07\x1b]7501;state=done:id=x\x07");
    terminal.feed("\x1b]133;A\x07");
    assert_eq!(terminal.state(), Some(ProgramState::Done));
}

#[test]
fn a_continuation_prompt_is_not_a_new_prompt() {
    let mut terminal = Terminal::new();
    terminal.feed("\x1b]7501;state=working\x07\x1b]133;P;k=c\x07");
    assert_eq!(terminal.state(), Some(ProgramState::Working));
}

#[test]
fn the_next_command_clears_only_what_the_user_saw() {
    let mut terminal = Terminal::new();
    terminal.feed("\x1b]7501;state=done\x07");
    terminal.feed("\x1b]133;A\x07$ \x1b]133;B\x07ls\r\n\x1b]133;C\x07");
    assert_eq!(terminal.state(), Some(ProgramState::Done));

    assert!(terminal.term.mark_program_status_seen());
    terminal.status_events();
    terminal.term.take_program_status();
    terminal.feed("\x1b]133;D;0\x07\x1b]133;A\x07$ \x1b]133;B\x07ls\r\n\x1b]133;C\x07");
    assert_eq!(terminal.state(), None);
    assert_eq!(terminal.status_events(), [ROUTE]);
}

#[test]
fn a_full_reset_forgets_and_a_soft_reset_or_screen_switch_does_not() {
    let mut terminal = Terminal::new();
    terminal.feed("\x1b]7501;state=working\x07");
    terminal.feed("\x1b[!p\x1b[?1049h\x1b[?1049l");
    assert_eq!(terminal.state(), Some(ProgramState::Working));
    terminal.term.take_program_status();
    terminal.status_events();
    terminal.feed("\x1bc");
    assert_eq!(terminal.state(), None);
    assert_eq!(terminal.status_events(), [ROUTE]);
}

#[test]
fn the_end_of_the_process_ends_its_report() {
    let mut terminal = Terminal::new();
    terminal.feed("\x1b]7501;state=working\x07");
    terminal.term.end_program_status();
    assert_eq!(terminal.state(), None);
}

// The other two events that can ask for the user.

#[test]
fn the_bell_says_which_pane_rang() {
    let mut terminal = Terminal::new();
    terminal.feed("\x07");
    let rang: Vec<usize> = terminal
        .events
        .events
        .borrow()
        .iter()
        .filter_map(|event| match event {
            RioEvent::Bell(route) => Some(*route),
            _ => None,
        })
        .collect();
    assert_eq!(rang, [ROUTE]);
}

#[test]
fn only_a_command_that_took_a_while_is_reported_as_finished() {
    let mut terminal = Terminal::new();
    let finished = |terminal: &Terminal| {
        terminal
            .events
            .events
            .borrow_mut()
            .drain(..)
            .filter_map(|event| match event {
                RioEvent::CommandFinished {
                    route_id,
                    elapsed_ms,
                    exit_code,
                } => Some((route_id, elapsed_ms, exit_code)),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let start = "\x1b]133;A;aid=1\x07$ \x1b]133;B\x07make\r\n\x1b]133;C\x07";
    terminal.feed(start);
    terminal.feed("\x1b]133;D;0\x07");
    assert!(
        finished(&terminal).is_empty(),
        "quick commands are not news"
    );

    terminal.feed(start);
    let began = std::time::Instant::now() - std::time::Duration::from_secs(42);
    terminal.term.semantic_command_started = Some((Some(1), began));
    terminal.feed("\x1b]133;D;2\x07");
    let events = finished(&terminal);
    let [(route, elapsed_ms, exit_code)] = events[..] else {
        panic!("one event, not {events:?}");
    };
    assert_eq!((route, exit_code), (ROUTE, Some(2)));
    assert!((42_000..60_000).contains(&elapsed_ms), "{elapsed_ms}");

    // A repeated end mark has no command to report.
    terminal.feed("\x1b]133;D;2\x07");
    assert!(finished(&terminal).is_empty());
}
