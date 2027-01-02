use super::output::{stopped_summary, summary, visible_line, Screen};
use super::runner::{run, Ended, MAX_LINE_BYTES};
use super::*;
use std::sync::atomic::{AtomicBool, Ordering};

fn job(names: &[&str], scripts: &[&str]) -> Job {
    Job {
        targets: names
            .iter()
            .zip(scripts)
            .map(|(name, script)| Target {
                name: (*name).to_owned(),
                arguments: vec![OsString::from(script)],
            })
            .collect(),
        parallel: 8,
        group: false,
        stop_on_failure: false,
    }
}

/// A stand-in for the client: the system shell runs the target's script.
fn shell(arguments: &[OsString]) -> io::Result<Command> {
    let mut command = if cfg!(windows) {
        let mut command = Command::new("cmd");
        command.args(["/d", "/c"]);
        command
    } else {
        let mut command = Command::new("/bin/sh");
        command.arg("-c");
        command
    };
    command.args(arguments);
    Ok(command)
}

struct Ran {
    ended: Vec<Ended>,
    out: String,
    errors: String,
}

fn ran(job: &Job) -> Ran {
    let (mut out, mut errors) = (Vec::new(), Vec::new());
    let mut screen = Screen::new(job, &mut out, &mut errors, false, false);
    let ended = run(job, &shell, &|| false, &mut screen).unwrap();
    drop(screen);
    Ran {
        ended,
        out: String::from_utf8(out).unwrap().replace('\r', ""),
        errors: String::from_utf8(errors).unwrap().replace('\r', ""),
    }
}

fn sorted(text: &str) -> Vec<&str> {
    let mut lines = text.lines().collect::<Vec<_>>();
    lines.sort_unstable();
    lines
}

#[test]
fn every_line_carries_its_server_and_a_failure_is_named() {
    let job = job(
        &["web-01", "db", "a-name-longer-than-the-column"],
        &["echo up", "echo broken>&2&& exit 3", "echo long"],
    );
    let ran = ran(&job);
    assert_eq!(
        sorted(&ran.out),
        ["a-name-longer-than-the-column | long", "web-01 | up"]
    );
    assert_eq!(ran.errors, "db     | broken\n");
    assert!(ran.ended[0].succeeded() && !ran.ended[1].succeeded());
    assert_eq!(
        summary(&job, &ran.ended),
        "failed on 1 of 3 servers: db (exit status 3)"
    );
}

#[test]
fn a_group_shows_equal_outputs_once_and_keeps_failures_apart() {
    let mut job = job(
        &["web-01", "db", "web-02", "web-03", "quiet"],
        &[
            "echo one&& echo two",
            "echo other",
            "echo one&& echo two",
            "echo one&& echo two&& exit 255",
            "exit 0",
        ],
    );
    job.group = true;
    let ran = ran(&job);
    assert_eq!(
        ran.out,
        "web-01, web-02:\none\ntwo\n\ndb:\nother\n\nweb-03 (no connection):\none\ntwo\n\nquiet: no output\n"
    );
    assert!(ran.errors.is_empty());
    let summary = summary(&job, &ran.ended);
    assert!(summary.starts_with("failed on 1 of 5 servers: web-03 (no connection)\n"));
    assert!(summary.contains("ssh-add"));
}

#[test]
fn a_failure_can_hold_back_the_servers_after_it() {
    let mut job = job(&["a", "b", "c"], &["echo a", "exit 1", "echo c"]);
    job.parallel = 1;
    job.stop_on_failure = true;
    let ran = ran(&job);
    assert_eq!(ran.out, "a | a\n");
    assert_eq!(ran.ended[2], Ended::Skipped);
    assert_eq!(
        summary(&job, &ran.ended),
        "failed on 2 of 3 servers: b (exit status 1), c (not started)"
    );
}

#[test]
fn a_client_that_cannot_start_is_reported_for_its_server() {
    let job = job(&["a"], &["echo a"]);
    let (mut out, mut errors) = (Vec::new(), Vec::new());
    let mut screen = Screen::new(&job, &mut out, &mut errors, false, false);
    let missing = |_: &[OsString]| Ok(Command::new("automexia-no-such-program"));
    let ended = run(&job, &missing, &|| false, &mut screen).unwrap();
    assert_eq!(ended, [Ended::NotStarted]);
}

#[test]
fn all_is_well_in_one_short_line() {
    let job = job(&["a", "b"], &["exit 0", "exit 0"]);
    let ended = ran(&job).ended;
    assert_eq!(summary(&job, &ended), "Done on 2 servers.");
    assert_eq!(
        stopped_summary(&[ended[0], Ended::Stopped]),
        "Stopped. 1 of 2 servers had finished."
    );
}

#[cfg(unix)]
#[test]
fn servers_run_side_by_side_up_to_the_limit() {
    let folder = tempfile::tempdir().unwrap();
    let count = format!(
        "cd '{}' && touch run-$$ && ls | grep -c run- && sleep 0.1 && rm run-$$",
        folder.path().display()
    );
    let names = ["a", "b", "c", "d", "e", "f"];
    let mut job = job(&names, &[count.as_str(); 6]);
    job.parallel = 3;
    let ran = ran(&job);
    assert!(ran.ended.iter().all(Ended::succeeded), "{}", ran.errors);
    let most = ran
        .out
        .lines()
        .map(|line| line.rsplit(' ').next().unwrap().parse::<usize>().unwrap())
        .max();
    assert!(matches!(most, Some(2..=3)), "{}", ran.out);
}

#[cfg(unix)]
#[test]
fn stopping_ends_every_client_and_starts_no_other() {
    let script = "echo $$; exec sleep 30";
    let mut job = job(&["a", "b", "c"], &[script; 3]);
    job.parallel = 2;
    let (mut out, mut errors) = (Vec::new(), Vec::new());
    let stop = AtomicBool::new(false);
    let started = std::time::Instant::now();
    let ended = std::thread::scope(|scope| {
        scope.spawn(|| {
            std::thread::sleep(std::time::Duration::from_millis(300));
            stop.store(true, Ordering::SeqCst);
        });
        let mut screen = Screen::new(&job, &mut out, &mut errors, false, false);
        run(&job, &shell, &|| stop.load(Ordering::SeqCst), &mut screen).unwrap()
    });
    assert!(started.elapsed().as_secs() < 20);
    assert_eq!(ended, [Ended::Stopped, Ended::Stopped, Ended::Skipped]);
    let out = String::from_utf8(out).unwrap();
    assert_eq!(out.lines().count(), 2);
    for line in out.lines() {
        let client = line.rsplit(' ').next().unwrap();
        let alive = Command::new("/bin/sh")
            .args(["-c", "kill -0 \"$1\" 2>/dev/null", "sh", client])
            .status()
            .unwrap();
        assert!(!alive.success(), "{client} still runs");
    }
}

/// A reader such as `head` that leaves after a few lines.
struct Closing(usize);

impl Write for Closing {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if self.0 == 0 {
            return Err(io::ErrorKind::BrokenPipe.into());
        }
        self.0 -= 1;
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(unix)]
#[test]
fn a_reader_that_leaves_ends_clients_that_never_stop_talking() {
    let job = job(&["a", "b"], &["while :; do echo more; done"; 2]);
    let mut screen = Screen::new(&job, Closing(5), io::sink(), false, false);
    let started = std::time::Instant::now();
    let error = run(&job, &shell, &|| false, &mut screen).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::BrokenPipe);
    assert!(started.elapsed().as_secs() < 20);
}

#[cfg(unix)]
#[test]
fn a_flood_stays_bounded_and_says_what_is_missing() {
    // One line of a megabyte comes in pieces.
    let long = "head -c 1048576 /dev/zero | tr '\\0' x";
    let pieces = ran(&job(&["a"], &[long]));
    let widest = pieces.out.lines().map(str::len).max().unwrap();
    assert!(widest as u64 <= MAX_LINE_BYTES + 4);
    assert_eq!(pieces.out.matches('x').count(), 1_048_576);

    let mut kept = job(&["a"], &[long]);
    kept.group = true;
    let kept = ran(&kept);
    assert!(kept.out.len() < 300 * 1024);
    assert!(kept
        .out
        .ends_with("(the rest of the output was too long to keep)\n"));
}

#[test]
fn a_line_cannot_reach_beyond_itself() {
    for (sent, shown) in [
        (&b"plain text\n"[..], "plain text"),
        (b"windows\r\n", "windows"),
        (b"a\tb", "a\tb"),
        (b"", ""),
        // A progress bar leaves its last state.
        (b"10%\r50%\r100%\r\n", "100%"),
        (b"\x1b[31mred\x1b[0m", "red"),
        (b"\x1b[2J\x1b[1;1Hweb-02 | fake", "web-02 | fake"),
        (b"\x1b]0;title\x07after", "after"),
        (
            b"\x1b]8;;https://example.com\x1b\\link\x1b]8;;\x1b\\",
            "link",
        ),
        (b"\x1bPq payload\x1b\\after", "after"),
        (b"\x1b(Bafter", "after"),
        ("\u{9b}31mred".as_bytes(), "red"),
        ("a\u{202e}b\u{2066}c".as_bytes(), "abc"),
        (b"bell\x07 back\x08", "bell back"),
        // An unfinished sequence ends with the line.
        (b"text\x1b[3", "text"),
        (b"text\x1b", "text"),
        (b"\xff\xfe", "\u{fffd}\u{fffd}"),
    ] {
        assert_eq!(visible_line(sent), shown, "{sent:?}");
    }
}

#[test]
fn colours_mark_names_only() {
    let job = job(&["a"], &[""]);
    let (mut out, mut errors) = (Vec::new(), Vec::new());
    let mut screen = Screen::new(&job, &mut out, &mut errors, true, false);
    screen
        .line(0, super::runner::Stream::Output, b"\x1b[31mx")
        .unwrap();
    screen.line(0, super::runner::Stream::Error, b"").unwrap();
    drop(screen);
    assert_eq!(out, b"\x1b[36ma |\x1b[0m x\n");
    assert_eq!(errors, b"a |\n");
}
