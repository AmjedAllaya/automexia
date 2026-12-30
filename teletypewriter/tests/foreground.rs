//! The close warning asks a real terminal what holds it.
#![cfg(unix)]

use std::io::{Read, Write};
use std::thread;
use std::time::{Duration, Instant};

use teletypewriter::{foreground, Foreground, ProcessReadWrite, Pty};

fn spawn(program: &str, args: &[&str]) -> Pty {
    teletypewriter::create_pty_with_spawn(
        Some(program),
        args.iter().map(|&arg| arg.to_owned()).collect(),
        &None,
        None,
        80,
        24,
        0,
        0,
    )
    .expect("Unix PTY child should start")
}

/// Wait for the answer while draining the terminal, so the shell never blocks
/// on a full output buffer.
fn wait_for(pty: &mut Pty, wanted: &Foreground) -> Foreground {
    let deadline = Instant::now() + Duration::from_secs(20);
    let mut output = [0; 4096];
    loop {
        let _ = pty.reader().read(&mut output);
        let found = foreground(*pty.child.id, *pty.child.pid as u32);
        if &found == wanted || Instant::now() >= deadline {
            return found;
        }
        thread::sleep(Duration::from_millis(20));
    }
}

fn end(pty: Pty) {
    teletypewriter::kill_pid(*pty.child.pid);
}

#[test]
fn an_interactive_shell_is_busy_only_while_a_job_holds_the_terminal() {
    let mut pty = spawn("/bin/sh", &["-i"]);
    assert_eq!(wait_for(&mut pty, &Foreground::Shell), Foreground::Shell);

    pty.writer().write_all(b"sleep 30\n").unwrap();
    let sleeping = Foreground::Program("sleep".to_owned());
    assert_eq!(wait_for(&mut pty, &sleeping), sleeping);

    // Interrupt the job; the shell takes the terminal back.
    pty.writer().write_all(b"\x03").unwrap();
    assert_eq!(wait_for(&mut pty, &Foreground::Shell), Foreground::Shell);
    end(pty);
}

#[test]
fn a_program_started_without_a_shell_is_the_work() {
    let mut pty = spawn("/bin/sleep", &["30"]);
    let sleeping = Foreground::Program("sleep".to_owned());
    assert_eq!(wait_for(&mut pty, &sleeping), sleeping);
    end(pty);
}
