use super::*;
use crate::ansi::CursorShape;
use crate::crosswords::CrosswordsSize;
use crate::event::VoidListener;
use std::sync::atomic::{AtomicUsize, Ordering};
use teletypewriter::{
    ChildEvent, EventedPty, ManagedPtyShutdown, ProcessReadWrite, WinsizeBuilder,
};

#[derive(Default)]
struct BoundaryReader {
    final_bytes: Option<Vec<u8>>,
    tail_chunks: VecDeque<Vec<u8>>,
    read_bytes: Option<Arc<AtomicUsize>>,
    cancel_after_read: Option<PtySender>,
    before_eof: Option<mpsc::SyncSender<()>>,
    eof: Option<io::Error>,
}

impl Read for BoundaryReader {
    fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
        if self.final_bytes.is_none() {
            self.final_bytes = self.tail_chunks.pop_front();
        }
        if let Some(bytes) = &mut self.final_bytes {
            let count = bytes.len().min(output.len());
            output[..count].copy_from_slice(&bytes[..count]);
            bytes.drain(..count);
            if bytes.is_empty() {
                self.final_bytes = None;
            }
            if let Some(total) = &self.read_bytes {
                total.fetch_add(count, Ordering::Relaxed);
            }
            if let Some(sender) = self.cancel_after_read.take() {
                sender.send(Msg::Shutdown).unwrap();
            }
            return Ok(count);
        }
        if let Some(before_eof) = self.before_eof.take() {
            before_eof.send(()).unwrap();
        }
        self.eof.take().map_or(Ok(0), Err)
    }
}

#[derive(Default)]
struct BoundaryPty {
    reader: BoundaryReader,
    output: Vec<u8>,
    writable_bytes: usize,
    sizes: Vec<(u16, u16)>,
    fail_resize: bool,
    shutdowns: usize,
    write_error: Option<ErrorKind>,
    write_attempts: Option<Arc<AtomicUsize>>,
    child_exit: Option<ChildEvent>,
    exit_on_write: Option<ChildEvent>,
    child_registration: Option<(corcovado::Registration, corcovado::SetReadiness)>,
    tokens: Option<[corcovado::Token; 3]>,
}

impl Write for BoundaryPty {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if let Some(exit) = self.exit_on_write.take() {
            self.child_exit = Some(exit);
        }
        if let Some(attempts) = &self.write_attempts {
            attempts.fetch_add(1, Ordering::Relaxed);
        }
        if let Some(kind) = self.write_error {
            return Err(kind.into());
        }
        if self.writable_bytes == 0 {
            return Err(ErrorKind::WouldBlock.into());
        }
        let count = bytes.len().min(self.writable_bytes);
        self.output.extend_from_slice(&bytes[..count]);
        self.writable_bytes -= count;
        Ok(count)
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl ProcessReadWrite for BoundaryPty {
    type Reader = BoundaryReader;
    type Writer = Self;
    fn reader(&mut self) -> &mut Self::Reader {
        &mut self.reader
    }
    fn writer(&mut self) -> &mut Self::Writer {
        self
    }
    fn read_token(&self) -> corcovado::Token {
        self.tokens.map_or(corcovado::Token(1), |tokens| tokens[0])
    }
    fn write_token(&self) -> corcovado::Token {
        self.tokens.map_or(corcovado::Token(2), |tokens| tokens[1])
    }
    fn set_winsize(&mut self, size: WinsizeBuilder) -> io::Result<()> {
        if std::mem::take(&mut self.fail_resize) {
            return Err(io::Error::other("injected resize rejection"));
        }
        self.sizes.push((size.cols, size.rows));
        Ok(())
    }
    fn register(
        &mut self,
        poll: &corcovado::Poll,
        tokens: &mut dyn Iterator<Item = corcovado::Token>,
        _: Ready,
        _: PollOpt,
    ) -> io::Result<()> {
        let assigned = [
            tokens.next().unwrap(),
            tokens.next().unwrap(),
            tokens.next().unwrap(),
        ];
        self.tokens = Some(assigned);
        if self.child_exit.is_some() {
            let (registration, readiness) = corcovado::Registration::new2();
            poll.register(
                &registration,
                assigned[2],
                Ready::readable(),
                PollOpt::level(),
            )?;
            readiness.set_readiness(Ready::readable())?;
            self.child_registration = Some((registration, readiness));
        }
        Ok(())
    }
    fn reregister(
        &mut self,
        _: &corcovado::Poll,
        _: Ready,
        _: PollOpt,
    ) -> io::Result<()> {
        Ok(())
    }
    fn deregister(&mut self, poll: &corcovado::Poll) -> io::Result<()> {
        if let Some((registration, _)) = &self.child_registration {
            poll.deregister(registration)?;
        }
        Ok(())
    }
}

impl EventedPty for BoundaryPty {
    fn child_event_token(&self) -> corcovado::Token {
        self.tokens.map_or(corcovado::Token(3), |tokens| tokens[2])
    }
    fn next_child_event(&mut self) -> Option<ChildEvent> {
        self.child_exit.take()
    }
    fn shutdown_owned_process_tree(&mut self) -> io::Result<ManagedPtyShutdown> {
        self.shutdowns += 1;
        Ok(ManagedPtyShutdown::Graceful)
    }
}

fn machine() -> Machine<BoundaryPty, VoidListener> {
    let terminal = Crosswords::new(
        CrosswordsSize::new(80, 24),
        CursorShape::Block,
        VoidListener {},
        WindowId::from(0),
        0,
        100,
    );
    Machine::new(
        Arc::new(FairMutex::new(terminal)),
        BoundaryPty::default(),
        VoidListener {},
        WindowId::from(0),
        0,
    )
    .unwrap()
}

#[cfg(windows)]
#[derive(Clone)]
struct WslHintEvents(Arc<AtomicUsize>);

#[cfg(windows)]
impl EventListener for WslHintEvents {
    fn send_event(&self, event: RioEvent, _: WindowId) {
        if matches!(event, RioEvent::WslSetupHint { .. }) {
            self.0.fetch_add(1, Ordering::Relaxed);
        }
    }
}

#[cfg(windows)]
#[test]
fn wsl_setup_hint_uses_ordered_host_enter_and_delivers_original_bytes() {
    for (draft, host_enter, hints) in [
        (b"wsl".as_slice(), true, 1),
        (b"wsl --list", true, 0),
        (b"wsl", false, 0),
    ] {
        let seen = Arc::new(AtomicUsize::new(0));
        let listener = WslHintEvents(seen.clone());
        let mut terminal = Crosswords::new(
            CrosswordsSize::new(80, 24),
            CursorShape::Block,
            listener.clone(),
            WindowId::from(0),
            0,
            100,
        );
        for (key, value) in [
            ("automexia_shell", "1"),
            ("automexia_shell_name", "PowerShell"),
            ("automexia_prompt_active", "1"),
        ] {
            terminal.user_vars.insert(key.into(), value.into());
        }
        handler::Processor::default()
            .advance(&mut terminal, b"\x1b]133;A;aid=1\x07> \x1b]133;B\x07");
        let pty = BoundaryPty {
            writable_bytes: 128,
            ..BoundaryPty::default()
        };
        let mut machine = Machine::new(
            Arc::new(FairMutex::new(terminal)),
            pty,
            listener,
            WindowId::from(0),
            0,
        )
        .unwrap();
        let input = machine.channel();
        input.send(Msg::Input(Cow::Borrowed(draft))).unwrap();
        let enter = Cow::Borrowed(b"\x1b[13;28;13;1;0;1_".as_slice());
        input
            .send(if host_enter {
                Msg::HostEnter(enter.clone())
            } else {
                Msg::Input(enter.clone())
            })
            .unwrap();
        input.send(Msg::Input(Cow::Borrowed(b"after"))).unwrap();
        let mut state = State::default();
        assert!(machine.drain_recv_channel(&mut state));
        machine.pty_write(&mut state).unwrap();
        assert_eq!(machine.pty.output, draft);
        assert_eq!(seen.load(Ordering::Relaxed), 0);

        machine.pty.reader.final_bytes = Some(draft.to_vec());
        machine.pty_read(&mut state, &mut [0; 128], true).unwrap();
        assert!(machine.drain_recv_channel(&mut state));
        machine.pty_write(&mut state).unwrap();
        let expected = [draft, enter.as_ref()].concat();
        assert_eq!(machine.pty.output, expected);
        assert_eq!(seen.load(Ordering::Relaxed), hints);

        assert!(machine.drain_recv_channel(&mut state));
        machine.pty_write(&mut state).unwrap();
        assert_eq!(machine.pty.output, [expected.as_slice(), b"after"].concat());
        assert_eq!(seen.load(Ordering::Relaxed), hints);
    }
}

#[cfg(windows)]
#[test]
fn wsl_setup_hint_waits_for_power_shell_acceptance_when_echo_is_delayed() {
    let marked_start = b"\x1b]133;C;amx-wsl=1\x07".as_slice();
    for (host_enter, command_start, hints) in [
        (true, marked_start, 1),
        (false, marked_start, 0),
        (true, b"\x1b]133;C\x07", 0),
        (true, b"\x1b]133;C;amx-wsl=1;extra\x07", 0),
    ] {
        let seen = Arc::new(AtomicUsize::new(0));
        let listener = WslHintEvents(seen.clone());
        let mut terminal = Crosswords::new(
            CrosswordsSize::new(80, 24),
            CursorShape::Block,
            listener.clone(),
            WindowId::from(0),
            0,
            100,
        );
        for (key, value) in [
            ("automexia_shell", "1"),
            ("automexia_shell_name", "PowerShell"),
            ("automexia_prompt_active", "1"),
        ] {
            terminal.user_vars.insert(key.into(), value.into());
        }
        handler::Processor::default().advance(
            &mut terminal,
            b"\x1b]133;A;aid=1\x07> \x1b]133;B;amx-wsl=1\x07",
        );
        let pty = BoundaryPty {
            writable_bytes: 128,
            ..BoundaryPty::default()
        };
        let mut machine = Machine::new(
            Arc::new(FairMutex::new(terminal)),
            pty,
            listener,
            WindowId::from(0),
            0,
        )
        .unwrap();
        let input = machine.channel();
        let draft = b"wsl".as_slice();
        let enter = b"\x1b[13;28;13;1;0;1_".as_slice();
        let key_up = b"\x1b[13;28;13;0;0;1_".as_slice();
        input.send(Msg::Input(Cow::Borrowed(draft))).unwrap();
        input
            .send(if host_enter {
                Msg::HostEnter(Cow::Borrowed(enter))
            } else {
                Msg::Input(Cow::Borrowed(enter))
            })
            .unwrap();
        input.send(Msg::Input(Cow::Borrowed(key_up))).unwrap();
        let mut state = State::default();
        for _ in 0..3 {
            assert!(machine.drain_recv_channel(&mut state));
            machine.pty_write(&mut state).unwrap();
        }
        assert_eq!(machine.pty.output, [draft, enter, key_up].concat());
        assert_eq!(seen.load(Ordering::Relaxed), 0);

        // Model the shell's output after accepting Enter, including a late
        // partial echo and the transition out of prompt ownership before C.
        machine.pty.reader.final_bytes = Some(
            [
                b"w\x1b]1337;SetUserVar=automexia_prompt_active=MA==\x07",
                command_start,
            ]
            .concat(),
        );
        machine.pty_read(&mut state, &mut [0; 128], true).unwrap();
        assert_eq!(seen.load(Ordering::Relaxed), hints);
        machine.pty.reader.final_bytes = Some(marked_start.to_vec());
        machine.pty_read(&mut state, &mut [0; 128], true).unwrap();
        assert_eq!(seen.load(Ordering::Relaxed), hints);
    }
}

#[test]
fn cmd_word_delete_drains_output_revalidates_and_is_a_queue_barrier() {
    for changed in [false, true] {
        let mut machine = machine();
        {
            let mut terminal = machine.terminal.lock();
            for (key, value) in [
                ("automexia_shell", "1"),
                ("automexia_shell_name", "CMD"),
                ("automexia_prompt_active", "1"),
            ] {
                terminal.user_vars.insert(key.into(), value.into());
            }
            handler::Processor::default().advance(
                &mut *terminal,
                b"\x1b[?9001h\x1b]133;A;aid=1\x07> \x1b]133;B\x07alpha beta\r\x1b[2C",
            );
        }
        let receipt = machine.terminal.lock().cmd_word_delete_receipt().unwrap();
        if changed {
            machine.pty.reader.final_bytes = Some(b"\x1b]133;C\x07output".to_vec());
        }
        machine.pty.writable_bytes = 256;
        machine.channel().send(Msg::CmdWordDelete(receipt)).unwrap();
        machine
            .channel()
            .send(Msg::Input(Cow::Borrowed(b"after")))
            .unwrap();
        let mut state = State::default();
        assert!(machine.drain_recv_channel(&mut state));
        assert!(state.pending_word_delete.is_some());
        assert!(machine.drain_recv_channel(&mut state));
        assert!(
            state.write_list.is_empty(),
            "following input cannot overtake edit"
        );
        machine
            .resolve_pending_word_delete(&mut state, &mut [0; 128])
            .unwrap();
        machine.pty_write(&mut state).unwrap();
        assert_eq!(
            machine.pty.output,
            if changed {
                b"".as_slice()
            } else {
                b"\x1b[46;83;0;1;256;5_\x1b[46;83;0;0;256;1_".as_slice()
            }
        );
        assert!(machine.drain_recv_channel(&mut state));
        machine.pty_write(&mut state).unwrap();
        assert!(machine.pty.output.ends_with(b"after"));
    }
}

#[test]
fn quick_action_workflow_submission_is_atomic_and_revalidated_after_output_drain() {
    for changed in [false, true] {
        let mut machine = machine();
        crate::performer::handler::Processor::default().advance(
            &mut *machine.terminal.lock(),
            b"\x1b]133;A;aid=1\x07> \x1b]133;B\x07\x1b[?2004h",
        );
        let receipt = machine.terminal.lock().workflow_prompt().unwrap();
        if changed {
            machine.pty.reader.final_bytes =
                Some(b"\x1b]133;C\x07untrusted output".to_vec());
        }
        machine.pty.writable_bytes = 128;
        machine
            .channel()
            .send(Msg::Paste(
                PasteRequest::reviewed_workflow_command("echo ready", receipt).unwrap(),
            ))
            .unwrap();
        let mut state = State::default();
        assert!(machine.drain_recv_channel(&mut state));
        machine
            .resolve_pending_paste(&mut state, &mut [0; 128])
            .unwrap();
        machine.pty_write(&mut state).unwrap();
        assert_eq!(
            machine.pty.output,
            if changed {
                b"".as_slice()
            } else {
                b"\x1b[200~echo ready\x1b[201~\r".as_slice()
            }
        );
    }
}

#[test]
fn quick_action_workflow_requests_reject_multiline_escape_and_ordinary_paste_never_submits(
) {
    let receipt = crate::crosswords::command_actions::WorkflowPrompt {
        generation: 1,
        scope: 0,
        input_revision: 0,
        prompt: 1,
    };
    for text in [
        "",
        "echo a\necho b",
        "echo \u{1b}[201~",
        "echo \u{202e}hidden",
    ] {
        assert!(PasteRequest::reviewed_workflow_command(text, receipt).is_none());
    }
    assert_eq!(
        encode_paste(
            PasteRequest::new("echo ready", true).unwrap(),
            Mode::BRACKETED_PASTE
        )
        .as_ref(),
        b"\x1b[200~echo ready\x1b[201~"
    );
}

#[test]
fn queued_fragmented_bracketed_mode_is_applied_before_paste_encoding() {
    for (fragments, expected) in [
        (
            vec![b"\x1b[?20".to_vec(), b"04h".to_vec()],
            b"\x1b[200~a\r\nb\x1b[201~".as_slice(),
        ),
        (
            vec![b"\x1b[?2004h\x1b[?20".to_vec(), b"04l".to_vec()],
            b"a\rb".as_slice(),
        ),
    ] {
        let mut machine = machine();
        machine.pty.reader.tail_chunks = fragments.into();
        machine.pty.writable_bytes = 128;
        let sender = machine.channel();
        sender
            .send(Msg::Paste(PasteRequest::new("a\r\nb", true).unwrap()))
            .unwrap();
        let mut state = State::default();
        assert!(machine.drain_recv_channel(&mut state));
        assert!(state.pending_paste.is_some());
        machine
            .resolve_pending_paste(&mut state, &mut [0; 64])
            .unwrap();
        machine.pty_write(&mut state).unwrap();
        assert_eq!(machine.pty.output, expected);
        assert!(state.pending_paste.is_none());
    }
}

#[cfg(windows)]
#[test]
fn quick_action_windows_commands_use_key_records_and_only_run_adds_enter() {
    let text = "echo 日本語 🦀";
    let inserted = encode_paste(
        PasteRequest::reviewed_action_insert(text).unwrap(),
        Mode::WIN32_INPUT,
    );
    let expected = crate::event::win32_text_input(text);
    assert_eq!(inserted.as_ref(), expected);
    assert!(!inserted.windows(6).any(|w| w == b"[13;28"));
    let receipt = crate::crosswords::command_actions::WorkflowPrompt {
        generation: 1,
        scope: 0,
        input_revision: 0,
        prompt: 1,
    };
    let submitted = encode_paste(
        PasteRequest::reviewed_workflow_command(text, receipt).unwrap(),
        Mode::WIN32_INPUT,
    );
    let mut expected_run = expected;
    expected_run.extend_from_slice(b"\x1b[13;28;13;1;0;1_\x1b[13;28;0;0;0;1_");
    assert_eq!(submitted.as_ref(), expected_run);
    assert_eq!(
        encode_paste(PasteRequest::new(text, true).unwrap(), Mode::WIN32_INPUT).as_ref(),
        text.as_bytes(),
        "ordinary paste encoding stays unchanged"
    );
    assert!(PasteRequest::reviewed_action_insert("echo a\necho b").is_none());
}

#[test]
fn queued_mode_after_full_read_budget_is_seen_before_paste() {
    let mut machine = machine();
    machine.pty.reader.final_bytes = Some(vec![b'\r'; MAX_LOCKED_READ]);
    machine.pty.reader.tail_chunks = VecDeque::from([b"\x1b[?2004h".to_vec()]);
    machine.pty.writable_bytes = 64;
    let sender = machine.channel();
    sender
        .send(Msg::Paste(PasteRequest::new("x", true).unwrap()))
        .unwrap();
    let mut state = State::default();
    assert!(machine.drain_recv_channel(&mut state));
    machine
        .resolve_pending_paste(&mut state, &mut [0; 1024])
        .unwrap();
    assert!(
        state.pending_paste.is_some(),
        "full read budget defers paste"
    );
    assert!(!state.needs_write());
    machine
        .resolve_pending_paste(&mut state, &mut [0; 1024])
        .unwrap();
    machine.pty_write(&mut state).unwrap();
    assert_eq!(machine.pty.output, b"\x1b[200~x\x1b[201~");
}

#[test]
fn continuous_output_has_bounded_paste_drain_and_does_not_starve_input() {
    let mut machine = machine();
    let read_bytes = Arc::new(AtomicUsize::new(0));
    machine.pty.reader.final_bytes = Some(vec![
        b'\r';
        MAX_LOCKED_READ
            * usize::from(MAX_PASTE_DRAIN_ROUNDS)
            + 1
    ]);
    machine.pty.reader.read_bytes = Some(read_bytes.clone());
    machine.pty.writable_bytes = 64;
    let sender = machine.channel();
    sender
        .send(Msg::Paste(PasteRequest::new("x", true).unwrap()))
        .unwrap();
    let mut state = State::default();
    assert!(machine.drain_recv_channel(&mut state));
    for _ in 0..MAX_PASTE_DRAIN_ROUNDS - 1 {
        machine
            .resolve_pending_paste(&mut state, &mut [0; 1024])
            .unwrap();
        assert!(state.pending_paste.is_some());
    }
    machine
        .resolve_pending_paste(&mut state, &mut [0; 1024])
        .unwrap();
    assert!(state.pending_paste.is_none());
    assert_eq!(
        read_bytes.load(Ordering::Relaxed),
        MAX_LOCKED_READ * usize::from(MAX_PASTE_DRAIN_ROUNDS)
    );
    machine.pty_write(&mut state).unwrap();
    assert_eq!(machine.pty.output, b"x");
}

#[test]
fn paste_is_one_ordered_write_between_keyboard_messages() {
    let mut machine = machine();
    machine.pty.reader.tail_chunks = VecDeque::from([b"\x1b[?2004h".to_vec()]);
    machine.pty.writable_bytes = 128;
    let sender = machine.channel();
    sender.send(Msg::Input(Cow::Borrowed(b"before"))).unwrap();
    sender
        .send(Msg::Paste(PasteRequest::new("a\nb", true).unwrap()))
        .unwrap();
    sender.send(Msg::Input(Cow::Borrowed(b"after"))).unwrap();
    let mut state = State::default();
    assert!(machine.drain_recv_channel(&mut state));
    machine.pty_write(&mut state).unwrap();
    assert_eq!(machine.pty.output, b"before");
    assert!(machine.drain_recv_channel(&mut state));
    machine
        .resolve_pending_paste(&mut state, &mut [0; 64])
        .unwrap();
    machine.pty_write(&mut state).unwrap();
    assert_eq!(machine.pty.output, b"before\x1b[200~a\nb\x1b[201~");
    assert!(machine.drain_recv_channel(&mut state));
    machine.pty_write(&mut state).unwrap();
    assert_eq!(machine.pty.output, b"before\x1b[200~a\nb\x1b[201~after");
}

#[test]
fn a_terminal_reply_is_written_in_order_without_counting_as_input() {
    let mut machine = machine();
    machine.pty.writable_bytes = 128;
    let sender = machine.channel();
    let revision = machine.terminal.lock().workflow_input_revision();
    sender
        .send(Msg::Reply(Cow::Borrowed(b"\x1b[1;1R")))
        .unwrap();
    sender.send(Msg::Input(Cow::Borrowed(b"typed"))).unwrap();
    let mut state = State::default();

    assert!(machine.drain_recv_channel(&mut state));
    machine.pty_write(&mut state).unwrap();
    assert_eq!(machine.pty.output, b"\x1b[1;1R");
    assert_eq!(machine.terminal.lock().workflow_input_revision(), revision);

    assert!(machine.drain_recv_channel(&mut state));
    machine.pty_write(&mut state).unwrap();
    assert_eq!(machine.pty.output, b"\x1b[1;1Rtyped");
    assert_ne!(machine.terminal.lock().workflow_input_revision(), revision);
}

#[test]
fn paste_encoder_preserves_current_newline_and_control_contract() {
    let text = "界e\u{301}\r\nb\n\x1b[201~\x03";
    let raw = encode_paste(
        PasteRequest::new(text, false).unwrap(),
        Mode::BRACKETED_PASTE,
    );
    assert_eq!(raw.as_ref(), text.as_bytes());
    let bracketed = encode_paste(
        PasteRequest::new(text, true).unwrap(),
        Mode::BRACKETED_PASTE,
    );
    assert_eq!(
        bracketed.as_ref(),
        "\x1b[200~界e\u{301}\r\nb\n[201~\x1b[201~".as_bytes()
    );
    let unbracketed = encode_paste(PasteRequest::new(text, true).unwrap(), Mode::empty());
    assert_eq!(
        unbracketed.as_ref(),
        "界e\u{301}\rb\r\x1b[201~\x03".as_bytes()
    );
}

#[test]
fn clipboard_paste_normalizes_line_endings_and_removes_terminal_controls() {
    let input = "\x04echo 界\r\n\r\n\tprintf '🦀'\rnext\x03\x1b\x08\x7f\u{009b}\n";
    for (mode, expected) in [
        (
            b"\x1b[?2004h".as_slice(),
            "\x1b[200~echo 界\n\n\tprintf '🦀'\nnext\n\x1b[201~",
        ),
        (b"\x1b[?2004l", "echo 界\r\r\tprintf '🦀'\rnext\r"),
    ] {
        let mut machine = machine();
        machine.pty.reader.tail_chunks = VecDeque::from([mode.to_vec()]);
        machine.pty.writable_bytes = 128;
        machine
            .channel()
            .send(Msg::Paste(
                PasteRequest::from_clipboard(input.into()).unwrap(),
            ))
            .unwrap();
        let mut state = State::default();
        assert!(machine.drain_recv_channel(&mut state));
        machine
            .resolve_pending_paste(&mut state, &mut [0; 64])
            .unwrap();
        machine.pty_write(&mut state).unwrap();
        assert_eq!(machine.pty.output, expected.as_bytes());
    }
}

#[test]
fn clipboard_paste_review_rejects_a_changed_shell_or_input_mode_in_the_same_pty() {
    for (pending_output, accepted) in [
        (b"ordinary output".as_slice(), true),
        (
            b"\x1b]1337;SetUserVar=automexia_shell_name=cG93ZXJzaGVsbA==\x07",
            false,
        ),
        (b"\x1b[?2004l", false),
    ] {
        let mut machine = machine();
        let mut state = State::default();
        state.parser.advance(
            &mut *machine.terminal.lock(),
            b"\x1b[?2004h\x1b]1337;SetUserVar=automexia_shell_name=YmFzaA==\x07",
        );
        let mut paste =
            PasteRequest::from_clipboard("echo one\necho two".into()).unwrap();
        paste.guard_clipboard_review(machine.terminal.lock().paste_destination());
        machine.pty.reader.tail_chunks = VecDeque::from([pending_output.to_vec()]);
        machine.pty.writable_bytes = 128;
        machine.channel().send(Msg::Paste(paste)).unwrap();
        assert!(machine.drain_recv_channel(&mut state));
        machine
            .resolve_pending_paste(&mut state, &mut [0; 128])
            .unwrap();
        machine.pty_write(&mut state).unwrap();
        let expected = if accepted {
            b"\x1b[200~echo one\necho two\x1b[201~".as_slice()
        } else {
            b""
        };
        assert_eq!(machine.pty.output, expected);
    }
}

#[derive(Clone, Copy)]
enum ExitScenario {
    BeforePoll,
    DuringWrite,
    Absent,
    HostShutdown,
}

fn assert_exit_io_ordering(scenario: ExitScenario, read_error: Option<ErrorKind>) {
    #[derive(Clone)]
    struct ExitEvents(mpsc::SyncSender<(&'static str, Option<i32>)>);
    impl EventListener for ExitEvents {
        fn send_event(&self, event: RioEvent, _: WindowId) {
            let publication = match event {
                RioEvent::ChildExited(_, status) => ("exit", status),
                RioEvent::CloseTerminal(_) => ("close", None),
                RioEvent::Render => ("render", None),
                _ => return,
            };
            self.0.try_send(publication).expect("bounded publication");
        }
    }
    let exited = matches!(
        scenario,
        ExitScenario::BeforePoll | ExitScenario::DuringWrite
    );
    let (tx, rx) = mpsc::sync_channel(4);
    let events = ExitEvents(tx);
    let terminal = Arc::new(FairMutex::new(Crosswords::new(
        CrosswordsSize::new(80, 24),
        CursorShape::Block,
        events.clone(),
        WindowId::from(0),
        0,
        100,
    )));
    let writes = Arc::new(AtomicUsize::new(0));
    let pty = BoundaryPty {
        child_exit: matches!(
            scenario,
            ExitScenario::BeforePoll | ExitScenario::HostShutdown
        )
        .then_some(ChildEvent::Exited(Some(17))),
        exit_on_write: matches!(scenario, ExitScenario::DuringWrite)
            .then_some(ChildEvent::Exited(Some(17))),
        reader: BoundaryReader {
            final_bytes: Some(b"FINAL".to_vec()),
            eof: read_error.map(Into::into),
            ..Default::default()
        },
        write_error: Some(ErrorKind::BrokenPipe),
        write_attempts: Some(writes.clone()),
        ..Default::default()
    };
    let machine =
        Machine::new(terminal.clone(), pty, events, WindowId::from(0), 0).unwrap();
    let sender = machine.channel();
    // Both readiness sources exist before the real worker's first poll. The
    // independent status must win over an input/error path, on every schedule.
    sender
        .send(Msg::Input(Cow::Borrowed(b"ending-input")))
        .unwrap();
    if matches!(scenario, ExitScenario::HostShutdown) {
        sender.send(Msg::Shutdown).unwrap();
    }
    let mut worker = machine.spawn();
    let completed = worker.join_timeout(std::time::Duration::from_secs(5));
    if !completed {
        let _ = sender.send(Msg::Shutdown);
        assert!(
            worker.join_timeout(std::time::Duration::from_secs(5)),
            "fixture cleanup"
        );
    }
    assert!(completed, "worker completion is bounded");
    let publications: Vec<_> = rx.try_iter().collect();
    let expected = if exited {
        vec![("exit", Some(17)), ("close", None), ("render", None)]
    } else {
        vec![]
    };
    assert_eq!(
        publications, expected,
        "exactly one exit precedes close and render"
    );
    if exited {
        assert_eq!(
            writes.load(Ordering::Relaxed),
            usize::from(matches!(scenario, ExitScenario::DuringWrite)),
            "never write after observing the confirmed exit"
        );
        let terminal = terminal.lock();
        let text: String = terminal.grid[crate::crosswords::pos::Line(0)]
            .inner
            .iter()
            .take(5)
            .map(|cell| cell.c())
            .collect();
        assert_eq!(text, "FINAL", "drain final bytes before publishing exit");
    }
}

#[test]
fn confirmed_child_exit_precedes_queued_input_failure() {
    assert_exit_io_ordering(ExitScenario::BeforePoll, None);
}

#[test]
fn confirmed_child_exit_survives_final_read_failure() {
    assert_exit_io_ordering(ExitScenario::BeforePoll, Some(ErrorKind::PermissionDenied));
}

#[test]
fn transport_failure_never_invents_a_confirmed_child_exit() {
    assert_exit_io_ordering(ExitScenario::Absent, None);
}

#[test]
fn child_exit_arriving_during_failed_write_is_published_once() {
    assert_exit_io_ordering(ExitScenario::DuringWrite, None);
}

#[test]
fn explicit_host_shutdown_precedes_child_exit_and_queued_input() {
    assert_exit_io_ordering(ExitScenario::HostShutdown, None);
}

#[test]
fn confirmed_child_exit_retains_tail_after_full_read_batch() {
    let mut machine = machine();
    let terminal = machine.terminal.clone();
    machine.pty.child_exit = Some(ChildEvent::Exited(Some(0)));
    machine.pty.reader = BoundaryReader {
        // CR bytes exercise the parser without evicting the literal tail from
        // scrollback. The transport fragments it at the normal read-batch limit.
        final_bytes: Some(vec![b'\r'; MAX_LOCKED_READ]),
        tail_chunks: VecDeque::from([b"TAIL".to_vec()]),
        ..Default::default()
    };
    let mut worker = machine.spawn();
    assert!(worker.join_timeout(std::time::Duration::from_secs(5)));
    let terminal = terminal.lock();
    let text: String = terminal.grid[crate::crosswords::pos::Line(0)]
        .inner
        .iter()
        .take(4)
        .map(|cell| cell.c())
        .collect();
    assert_eq!(
        text, "TAIL",
        "confirmed exit must retain the next available batch"
    );
}

#[test]
fn confirmed_child_exit_shows_output_held_by_an_unfinished_synchronized_update() {
    let mut machine = machine();
    let terminal = machine.terminal.clone();
    machine.pty.child_exit = Some(ChildEvent::Exited(Some(0)));
    machine.pty.reader = BoundaryReader {
        final_bytes: Some(b"\x1b[?2026h".to_vec()),
        tail_chunks: VecDeque::from([b"TAIL".to_vec()]),
        ..Default::default()
    };
    let mut worker = machine.spawn();
    assert!(worker.join_timeout(std::time::Duration::from_secs(5)));
    let terminal = terminal.lock();
    let text: String = terminal.grid[crate::crosswords::pos::Line(0)]
        .inner
        .iter()
        .take(4)
        .map(|cell| cell.c())
        .collect();
    assert_eq!(
        text, "TAIL",
        "a program that exits mid-update keeps its output"
    );
}

#[test]
fn final_drain_has_exact_byte_ceiling_and_cancellation_boundary() {
    // Literal boundary values are independent of the production constant.
    for total in [
        0, 1, 65_534, 65_535, 65_536, 4_194_303, 4_194_304, 4_194_305,
    ] {
        let mut machine = machine();
        let consumed = Arc::new(AtomicUsize::new(0));
        machine.pty.child_exit = Some(ChildEvent::Exited(Some(0)));
        machine.pty.reader.final_bytes = Some(vec![b'\r'; total]);
        machine.pty.reader.read_bytes = Some(consumed.clone());
        let mut worker = machine.spawn();
        assert!(worker.join_timeout(std::time::Duration::from_secs(5)));
        assert_eq!(consumed.load(Ordering::Relaxed), total.min(4_194_304));
    }
    let mut machine = machine();
    let consumed = Arc::new(AtomicUsize::new(0));
    machine.pty.child_exit = Some(ChildEvent::Exited(Some(0)));
    machine.pty.reader.final_bytes = Some(vec![b'\r'; 65_535]);
    machine.pty.reader.tail_chunks = VecDeque::from([b"NOT-READ".to_vec()]);
    machine.pty.reader.read_bytes = Some(consumed.clone());
    machine.pty.reader.cancel_after_read = Some(machine.channel());
    let mut worker = machine.spawn();
    assert!(worker.join_timeout(std::time::Duration::from_secs(5)));
    assert_eq!(consumed.load(Ordering::Relaxed), 65_535);
}

#[test]
fn final_output_survives_eof_while_resize_owns_the_terminal_lock() {
    let mut endings = vec![None, Some(ErrorKind::WouldBlock.into())];
    if cfg!(windows) {
        endings.push(Some(ErrorKind::BrokenPipe.into()));
    }
    #[cfg(target_os = "linux")]
    endings.push(Some(io::Error::from_raw_os_error(libc::EIO)));
    for eof in endings {
        let label = format!("{eof:?}");
        let mut machine = machine();
        let terminal = machine.terminal.clone();
        let (before_eof, eof_reached) = mpsc::sync_channel(0);
        machine.pty.reader = BoundaryReader {
            final_bytes: Some(b"FINAL-OUTPUT".to_vec()),
            before_eof: Some(before_eof),
            eof,
            tail_chunks: VecDeque::new(),
            read_bytes: None,
            cancel_after_read: None,
        };
        // Hold the same core lock as a resize or frame extraction. The reader
        // must reach EOF with bytes pending, not parse before contention exists.
        let resize_lock = terminal.lock();
        let worker = std::thread::spawn(move || {
            machine.pty_read(&mut State::default(), &mut [0; 128], true)
        });
        eof_reached
            .recv_timeout(std::time::Duration::from_secs(5))
            .unwrap();
        drop(resize_lock);
        worker
            .join()
            .unwrap()
            .expect("EOF after final bytes is not an I/O failure");
        let terminal = terminal.lock();
        let text: String = terminal.grid[crate::crosswords::pos::Line(0)]
            .inner
            .iter()
            .take(12)
            .map(|cell| cell.c())
            .collect();
        assert_eq!(text, "FINAL-OUTPUT", "pending bytes survive {label}");
    }
}

#[test]
fn unrelated_reader_failure_is_not_hidden_as_eof() {
    let mut machine = machine();
    machine.pty.reader.eof = Some(ErrorKind::PermissionDenied.into());
    let error = machine
        .pty_read(&mut State::default(), &mut [0; 128], true)
        .expect_err("non-EOF failures remain observable");
    assert_eq!(error.kind(), ErrorKind::PermissionDenied);
}

#[test]
fn failed_duplicate_and_pixel_only_resizes_do_not_start_an_input_deadline() {
    let mut machine = machine();
    let sender = machine.channel();
    let mut state = State::default();
    machine.pty.fail_resize = true;
    sender.send(Msg::Resize(size(40, 12))).unwrap();
    assert!(machine.drain_recv_channel(&mut state));
    assert!(state.resize_input_not_before.is_none());
    assert_eq!(machine.terminal.lock().screen_lines(), 24);
    assert!(machine.last_window_size.is_none());
    sender.send(Msg::Resize(size(40, 12))).unwrap();
    let before = Instant::now();
    assert!(machine.drain_recv_channel(&mut state));
    assert_eq!(
        machine.terminal.lock().screen_lines(),
        if cfg!(windows) { 12 } else { 24 },
        "only managed ConPTY delegates grid commits to this worker"
    );
    #[cfg(unix)]
    {
        // Unix geometry belongs to the application resize path, not the PTY
        // acknowledgment. Assert both owners rather than hiding Unix coverage.
        let mut terminal = machine.terminal.lock();
        terminal.resize(CrosswordsSize::new(40, 12));
        assert_eq!(terminal.screen_lines(), 12);
    }
    let deadline = state.resize_input_not_before;
    if cfg!(windows) {
        assert!(deadline.unwrap() >= before + std::time::Duration::from_millis(50));
        assert!(
            deadline.unwrap() <= Instant::now() + std::time::Duration::from_millis(50)
        );
    } else {
        assert!(deadline.is_none(), "Unix input has no compatibility delay");
    }
    for next in [
        size(40, 12),
        WindowSize {
            width: 321,
            ..size(40, 12)
        },
    ] {
        sender.send(Msg::Resize(next)).unwrap();
        assert!(machine.drain_recv_channel(&mut state));
        assert_eq!(state.resize_input_not_before, deadline);
    }
    assert_eq!(
        machine.pty.sizes,
        [(40, 12), (40, 12)],
        "duplicate omitted, pixel-only update delivered"
    );
}

#[test]
fn empty_input_does_not_hold_a_following_resize_behind_a_zero_byte_write() {
    let mut machine = machine();
    let sender = machine.channel();
    let mut state = State::default();
    sender.send(Msg::Input(Cow::Borrowed(b""))).unwrap();
    sender.send(Msg::Resize(size(40, 12))).unwrap();
    assert!(machine.drain_recv_channel(&mut state));
    assert!(!state.needs_write());
    assert!(machine.drain_recv_channel(&mut state));
    assert_eq!(machine.pty.sizes, [(40, 12)]);
    assert!(machine.pty.output.is_empty());
}

#[test]
fn partial_writes_finish_before_resize_but_shutdown_bypasses_blocked_input() {
    let mut machine = machine();
    let sender = machine.channel();
    let mut state = State::default();
    sender.send(Msg::Input(Cow::Borrowed(b"abcd"))).unwrap();
    sender.send(Msg::Resize(size(40, 12))).unwrap();
    assert!(machine.drain_recv_channel(&mut state));
    machine.pty.writable_bytes = 2;
    machine.pty_write(&mut state).unwrap();
    assert_eq!(machine.pty.output, b"ab");
    assert!(machine.drain_recv_channel(&mut state));
    assert!(
        machine.pty.sizes.is_empty(),
        "resize cannot overtake the partial write"
    );
    machine.pty.writable_bytes = 2;
    machine.pty_write(&mut state).unwrap();
    assert_eq!(machine.pty.output, b"abcd");
    assert!(machine.drain_recv_channel(&mut state));
    assert_eq!(machine.pty.sizes, [(40, 12)]);
    sender.send(Msg::Input(Cow::Borrowed(b"blocked"))).unwrap();
    sender.send(Msg::Resize(size(80, 24))).unwrap();
    sender.send(Msg::Input(Cow::Borrowed(b"later"))).unwrap();
    assert!(machine.drain_recv_channel(&mut state));
    // Neither the compatibility deadline nor an unwritable native pipe may
    // strand a close request behind queued resize and input messages.
    sender.clone().send(Msg::Shutdown).unwrap();
    assert!(!machine.drain_recv_channel(&mut state));
    assert_eq!(machine.pty.shutdowns, 1);
    assert_eq!(machine.pty.sizes, [(40, 12)]);
    assert_eq!(machine.pty.output, b"abcd");
}

#[test]
fn native_abandoned_image_upload_expires_without_further_output() {
    abandoned_image_upload_expires(b"\x1b_Ga=t,m=1,i=11;AAAA\x1b\\");
}

#[test]
fn native_synchronized_image_upload_expires_without_further_output() {
    abandoned_image_upload_expires(b"\x1b[?2026h\x1b_Ga=t,m=1,i=11;AAAA\x1b\\");
}

fn abandoned_image_upload_expires(output: &[u8]) {
    let mut machine = machine();
    if let Some(rest) = output.strip_prefix(b"\x1b[?2026h") {
        machine.pty.reader.final_bytes = Some(b"\x1b[?2026h".to_vec());
        machine.pty.reader.tail_chunks.push_back(rest.to_vec());
    } else {
        machine.pty.reader.final_bytes = Some(output.to_vec());
    }
    machine.pty.writable_bytes = 128;
    let terminal = machine.terminal.clone();
    let sender = machine.channel();
    // A normal paste drains available PTY output before writing, then the
    // recording PTY has no readiness events. Only the worker's expiry timer
    // can release the retained upload; no test-driven parser call does so.
    sender
        .send(Msg::Paste(PasteRequest::new("x", true).unwrap()))
        .unwrap();
    let mut worker = machine.spawn();
    let admitted_by = std::time::Instant::now() + std::time::Duration::from_secs(3);
    let mut admitted = false;
    while std::time::Instant::now() < admitted_by {
        admitted = terminal
            .lock()
            .graphics
            .kitty_chunking_state
            .pending_deadline()
            .is_some();
        if admitted {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let expires_by = std::time::Instant::now() + std::time::Duration::from_secs(12);
    let mut retired = false;
    while admitted && std::time::Instant::now() < expires_by {
        retired = terminal
            .lock()
            .graphics
            .kitty_chunking_state
            .pending_deadline()
            .is_none();
        if retired {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
    let worker_still_active =
        matches!(worker.completion.try_recv(), Err(mpsc::TryRecvError::Empty));
    sender.send(Msg::Shutdown).unwrap();
    assert!(
        worker.join_timeout(std::time::Duration::from_secs(3)),
        "owned worker cleanup"
    );
    assert!(worker_still_active, "expiry must not stop the PTY worker");
    assert!(admitted, "fixture reached the production upload path");
    assert!(
        retired,
        "idle worker must release abandoned upload without new input"
    );
}
