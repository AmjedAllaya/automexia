//! Runs the clients of one job and gives their output to a single writer.
use super::{output::Screen, Job};
use std::{
    ffi::OsString,
    io::{self, BufRead, BufReader, Read, Write},
    process::{Child, Command, ExitStatus, Stdio},
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc::{sync_channel, Receiver, RecvTimeoutError, SyncSender, TryRecvError},
        Mutex, MutexGuard, PoisonError,
    },
    thread,
    time::Duration,
};

/// A longer line is written in pieces, so a server cannot fill memory with one.
pub(super) const MAX_LINE_BYTES: u64 = 16 * 1024;
/// Lines waiting to be written. A server that talks faster waits for the screen.
const QUEUED_LINES: usize = 256;
const CANCEL_INTERVAL: Duration = Duration::from_millis(50);
const EXIT_INTERVAL: Duration = Duration::from_millis(5);

/// How one server's command ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Ended {
    Status(ExitStatus),
    /// The `ssh` client itself did not start.
    NotStarted,
    /// The run was stopped before this server's turn.
    Skipped,
    /// The run was stopped while the command was running.
    Stopped,
}

impl Ended {
    pub(super) fn succeeded(&self) -> bool {
        matches!(self, Self::Status(status) if status.success())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Stream {
    Output,
    Error,
}

enum Event {
    Line {
        server: usize,
        stream: Stream,
        bytes: Vec<u8>,
    },
    Ended {
        server: usize,
        ended: Ended,
    },
}

/// Starts one client from its arguments.
pub(super) type Start<'a> = dyn Fn(&[OsString]) -> io::Result<Command> + Sync + 'a;

/// Whether the person stopped the run.
pub(super) type Cancelled<'a> = dyn Fn() -> bool + Sync + 'a;

struct Shared<'a> {
    job: &'a Job,
    start: &'a Start<'a>,
    cancelled: &'a Cancelled<'a>,
    next: AtomicUsize,
    /// No further server is started.
    closed: AtomicBool,
    /// Running clients are ended as well.
    halted: AtomicBool,
    /// The clients that run now. Each slot belongs to one server.
    clients: Vec<Mutex<Option<Child>>>,
}

impl Shared<'_> {
    fn client(&self, server: usize) -> MutexGuard<'_, Option<Child>> {
        self.clients[server]
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// A client is only started with its slot locked and while this is unset, so
    /// none can be missed here.
    fn halt(&self) {
        self.closed.store(true, Ordering::SeqCst);
        self.halted.store(true, Ordering::SeqCst);
        for server in 0..self.clients.len() {
            if let Some(client) = self.client(server).as_mut() {
                let _ = client.kill();
            }
        }
    }
}

/// Run the job. Returns how each server ended, in the job's order. A screen that
/// cannot be written to ends the run, and every client is gone on return.
pub(super) fn run<O: Write, E: Write>(
    job: &Job,
    start: &Start<'_>,
    cancelled: &Cancelled<'_>,
    screen: &mut Screen<'_, O, E>,
) -> io::Result<Vec<Ended>> {
    let shared = Shared {
        job,
        start,
        cancelled,
        next: AtomicUsize::new(0),
        closed: AtomicBool::new(false),
        halted: AtomicBool::new(false),
        clients: job.targets.iter().map(|_| Mutex::new(None)).collect(),
    };
    let mut ended = vec![Ended::Skipped; job.targets.len()];
    let result = thread::scope(|scope| {
        let (sender, receiver) = sync_channel(QUEUED_LINES);
        for _ in 0..job.parallel.clamp(1, job.targets.len().max(1)) {
            let (shared, sender) = (&shared, sender.clone());
            scope.spawn(move || work(shared, &sender));
        }
        drop(sender);
        // Dropping the receiver on return lets a client that waits for room
        // finish, also after an error.
        write_events(&shared, receiver, screen, &mut ended)
    });
    result?;
    screen.finish(&ended)?;
    Ok(ended)
}

fn write_events<O: Write, E: Write>(
    shared: &Shared<'_>,
    receiver: Receiver<Event>,
    screen: &mut Screen<'_, O, E>,
    ended: &mut [Ended],
) -> io::Result<()> {
    let mut halted = false;
    loop {
        if !halted && (shared.cancelled)() {
            shared.halt();
            halted = true;
        }
        let event = match receiver.try_recv() {
            Ok(event) => event,
            Err(TryRecvError::Disconnected) => return Ok(()),
            Err(TryRecvError::Empty) => {
                if let Err(error) = screen.flush() {
                    shared.halt();
                    return Err(error);
                }
                match receiver.recv_timeout(CANCEL_INTERVAL) {
                    Ok(event) => event,
                    Err(RecvTimeoutError::Timeout) => continue,
                    Err(RecvTimeoutError::Disconnected) => return Ok(()),
                }
            }
        };
        match event {
            Event::Line {
                server,
                stream,
                bytes,
            } => {
                if let Err(error) = screen.line(server, stream, &bytes) {
                    shared.halt();
                    return Err(error);
                }
            }
            Event::Ended { server, ended: how } => {
                ended[server] = how;
                if shared.job.stop_on_failure && !how.succeeded() {
                    shared.closed.store(true, Ordering::SeqCst);
                }
            }
        }
    }
}

fn work(shared: &Shared<'_>, sender: &SyncSender<Event>) {
    loop {
        let server = shared.next.fetch_add(1, Ordering::SeqCst);
        if server >= shared.job.targets.len()
            || shared.closed.load(Ordering::SeqCst)
            // A key that stops the run reaches the clients first.
            || (shared.cancelled)()
        {
            return;
        }
        let ended = run_one(shared, server, sender);
        if shared.job.stop_on_failure && !ended.succeeded() {
            // Before the next turn is taken, not when the writer gets to it.
            shared.closed.store(true, Ordering::SeqCst);
        }
        if sender.send(Event::Ended { server, ended }).is_err() {
            return;
        }
    }
}

fn run_one(shared: &Shared<'_>, server: usize, sender: &SyncSender<Event>) -> Ended {
    let (output, errors) = {
        let mut slot = shared.client(server);
        if shared.halted.load(Ordering::SeqCst) {
            return Ended::Skipped;
        }
        let started = (shared.start)(&shared.job.targets[server].arguments).and_then(
            |mut command| {
                command
                    .stdin(Stdio::null())
                    .stdout(Stdio::piped())
                    .stderr(Stdio::piped())
                    .spawn()
            },
        );
        let Ok(mut client) = started else {
            return Ended::NotStarted;
        };
        let streams = (client.stdout.take(), client.stderr.take());
        *slot = Some(client);
        streams
    };
    thread::scope(|scope| {
        if let Some(errors) = errors {
            scope.spawn(move || forward(errors, server, Stream::Error, sender));
        }
        if let Some(output) = output {
            forward(output, server, Stream::Output, sender);
        }
    });
    // The output has ended, so the client is ending too. The lock is let go
    // between looks, so a stop can still reach it.
    loop {
        let mut slot = shared.client(server);
        let Some(client) = slot.as_mut() else {
            return Ended::Stopped;
        };
        match client.try_wait() {
            Ok(Some(status)) => {
                *slot = None;
                let stopped = shared.halted.load(Ordering::SeqCst) && !status.success();
                return if stopped {
                    Ended::Stopped
                } else {
                    Ended::Status(status)
                };
            }
            Ok(None) => {}
            Err(_) => {
                let _ = client.kill();
                *slot = None;
                return Ended::NotStarted;
            }
        }
        drop(slot);
        thread::sleep(EXIT_INTERVAL);
    }
}

/// Send a stream on line by line until it ends or nobody writes any more.
fn forward(source: impl Read, server: usize, stream: Stream, sender: &SyncSender<Event>) {
    let mut reader = BufReader::new(source);
    loop {
        let mut bytes = Vec::new();
        match (&mut reader)
            .take(MAX_LINE_BYTES)
            .read_until(b'\n', &mut bytes)
        {
            Ok(0) | Err(_) => return,
            Ok(_) => {}
        }
        let line = Event::Line {
            server,
            stream,
            bytes,
        };
        if sender.send(line).is_err() {
            return;
        }
    }
}
