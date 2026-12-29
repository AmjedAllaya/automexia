//! Running a service's program: with a deadline, a limit on what is kept, and
//! nothing that could wait for a person.

use std::io::{self, Read, Write};
use std::process::{Command, ExitStatus};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crate::forge::Error;

/// How long a program may take to answer.
pub(crate) const DEADLINE: Duration = Duration::from_secs(30);
pub(crate) const MAX_ANSWER_BYTES: usize = 8 * 1024 * 1024;
pub(crate) const MAX_ERROR_BYTES: usize = 8 * 1024;

/// How a program ended and what it printed.
pub(crate) struct Ran {
    pub(crate) status: ExitStatus,
    /// One byte more than the limit when there was more.
    pub(crate) answer: Vec<u8>,
    pub(crate) errors: Vec<u8>,
}

/// Keep the first `limit` bytes of a pipe and drain the rest, so that the
/// program writing it never waits.
fn keep(pipe: Option<impl Read + Send + 'static>, limit: usize) -> JoinHandle<Vec<u8>> {
    thread::spawn(move || {
        let mut kept = Vec::new();
        if let Some(mut pipe) = pipe {
            let _ = (&mut pipe).take(limit as u64).read_to_end(&mut kept);
            let _ = io::copy(&mut pipe, &mut io::sink());
        }
        kept
    })
}

/// Run `command`, whose output is piped, ending it after `deadline`. `input`
/// is written to it when its input is piped too.
pub(crate) fn run(
    mut command: Command,
    input: Vec<u8>,
    limit: usize,
    deadline: Duration,
) -> Result<Ran, Error> {
    let mut child = command.spawn()?;
    if let Some(mut pipe) = child.stdin.take() {
        // Written apart, so that a program that never reads cannot stall the
        // deadline. A closed pipe is reported by how it exits.
        thread::spawn(move || {
            let _ = pipe.write_all(&input);
        });
    }
    let answer = keep(child.stdout.take(), limit + 1);
    let errors = keep(child.stderr.take(), MAX_ERROR_BYTES);
    let started = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if started.elapsed() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            // A program it started may hold the pipes open, so they are left.
            return Err(Error::TooSlow);
        }
        thread::sleep(Duration::from_millis(5));
    };
    Ok(Ran {
        status,
        answer: answer.join().unwrap_or_default(),
        errors: errors.join().unwrap_or_default(),
    })
}

/// The first line of what a failed program wrote that says anything.
pub(crate) fn first_line(errors: &[u8]) -> &[u8] {
    errors
        .split(|byte| *byte == b'\n')
        .find(|line| !line.iter().all(u8::is_ascii_whitespace))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use std::process::Stdio;

    use super::*;

    /// Run as the slow program of the deadline test.
    #[test]
    #[ignore = "a helper, not a check"]
    fn sleeps() {
        thread::sleep(Duration::from_secs(20));
    }

    #[test]
    fn a_program_that_does_not_answer_is_ended_and_an_answer_is_bounded() {
        let myself = std::env::current_exe().expect("the test program");
        let command = |arguments: &[&str]| {
            let mut command = Command::new(&myself);
            command
                .args(arguments)
                .stdout(Stdio::piped())
                .stderr(Stdio::piped());
            command
        };
        let slow = command(&["--ignored", "--exact", "run::tests::sleeps"]);
        let started = Instant::now();
        let ended = run(slow, Vec::new(), 1024, Duration::from_millis(300));
        assert!(matches!(ended, Err(Error::TooSlow)));
        assert!(started.elapsed() < Duration::from_secs(10));

        let listed = run(
            command(&["--list"]),
            Vec::new(),
            10,
            Duration::from_secs(20),
        )
        .expect("listed");
        assert_eq!(listed.answer.len(), 11);
    }
}
