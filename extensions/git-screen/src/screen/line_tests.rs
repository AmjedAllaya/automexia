//! Single lines staged, unstaged and discarded in real repositories.

use std::fs;

use super::journey_tests::{said, Repo};
use super::keys::Key;
use super::model::{Focus, Mode, Section, Severity};
use super::Session;
use crate::diff;
use crate::patch::{Op, Patch};
use crate::pick::{self, Chosen, Way};
use crate::status::RepoPath;

/// Read the diff and put the cursor on the line that says `text`.
fn cursor_on(repo: &mut Repo, session: &mut Session<'_>, text: &str) {
    if session.model.focus == Focus::List {
        repo.press(session, &[Key::Enter]);
    }
    repo.press(session, &[Key::Char('g')]);
    for _ in 0..session.model.diff.lines.len() {
        let line = session.model.diff.lines.get(session.model.line);
        if line.is_some_and(|line| line.text == text) {
            return;
        }
        repo.press(session, &[Key::Down]);
    }
    panic!("{text:?} is not in {:?}", session.model.diff);
}

fn numbered(changes: &[(usize, &str)]) -> String {
    (1..=20)
        .map(|number| {
            let line = changes
                .iter()
                .find(|(at, _)| *at == number)
                .map_or_else(|| format!("l{number}"), |(_, text)| (*text).to_owned());
            format!("{line}\n")
        })
        .collect()
}

/// A committed file of twenty lines, then changed at the top and the bottom.
fn two_changes() -> Repo {
    let repo = Repo::with_remote();
    repo.write("a.txt", &numbered(&[]));
    repo.git(&["commit", "--quiet", "-am", "Twenty"]);
    repo.write("a.txt", &numbered(&[(2, "two"), (18, "eighteen")]));
    repo
}

fn indexed(repo: &Repo, name: &str) -> String {
    let mut text = repo.git(&["show", &format!(":{name}")]);
    text.push('\n');
    text
}

#[test]
fn marked_lines_are_staged_unstaged_and_the_step_is_undone() {
    let mut repo = two_changes();
    let mut session = repo.open();
    cursor_on(&mut repo, &mut session, "-l2");
    repo.press(
        &mut session,
        &[Key::Char('v'), Key::Char('j'), Key::Char(' ')],
    );
    assert_eq!(said(&session).1, "Staged 2 lines of a.txt.");
    assert_eq!(indexed(&repo, "a.txt"), numbered(&[(2, "two")]));
    assert_eq!(session.model.focus, Focus::Diff, "there is more to read");
    assert_eq!(session.model.anchor, None);

    repo.press(&mut session, &[Key::Escape]);
    repo.select(&mut session, Section::Staged, "a.txt");
    cursor_on(&mut repo, &mut session, "+two");
    repo.press(&mut session, &[Key::Char(' ')]);
    assert_eq!(said(&session).1, "Unstaged 1 line of a.txt.");
    let without = numbered(&[]).replace("l2\n", "");
    assert_eq!(indexed(&repo, "a.txt"), without);

    repo.undo(&mut session);
    assert_eq!(indexed(&repo, "a.txt"), numbered(&[(2, "two")]));
    assert_eq!(
        repo.read("a.txt"),
        numbered(&[(2, "two"), (18, "eighteen")])
    );
}

#[test]
fn a_block_is_discarded_after_a_yes_and_comes_back() {
    let mut repo = two_changes();
    let mut session = repo.open();
    cursor_on(&mut repo, &mut session, "+eighteen");
    repo.press(&mut session, &[Key::Char('a'), Key::Char('d')]);
    assert!(
        matches!(&session.model.mode, Mode::Confirm { question, .. }
            if question == "Discard 2 lines of a.txt?"),
        "{:?}",
        session.model.mode
    );
    repo.press(&mut session, &[Key::Char('y')]);
    assert_eq!(repo.read("a.txt"), numbered(&[(2, "two")]));
    assert_eq!(indexed(&repo, "a.txt"), numbered(&[]));
    repo.undo(&mut session);
    assert_eq!(
        repo.read("a.txt"),
        numbered(&[(2, "two"), (18, "eighteen")])
    );
}

#[test]
fn a_file_that_changed_since_it_was_shown_is_left_alone() {
    let mut repo = two_changes();
    let mut session = repo.open();
    cursor_on(&mut repo, &mut session, "+two");
    repo.write("a.txt", &numbered(&[(2, "2"), (18, "eighteen")]));
    repo.press(&mut session, &[Key::Char(' ')]);
    assert_eq!(said(&session).0, Severity::Error);
    assert!(
        said(&session).1.contains("changed since"),
        "{:?}",
        said(&session)
    );
    assert_eq!(indexed(&repo, "a.txt"), numbered(&[]));
}

#[test]
fn the_last_lines_taken_return_to_the_list() {
    let mut repo = two_changes();
    repo.write("b.txt", "other\n");
    let mut session = repo.open();
    repo.select(&mut session, Section::Changes, "a.txt");
    repo.press(&mut session, &[Key::Enter, Key::Char('g'), Key::Char('v')]);
    repo.press(&mut session, &[Key::Char('G'), Key::Char(' ')]);
    assert_eq!(session.model.focus, Focus::List);
    assert_eq!(repo.git(&["diff", "--cached", "--name-only"]), "a.txt");
}

#[test]
fn windows_line_endings_stay_as_they_were() {
    let mut repo = Repo::with_remote();
    repo.git(&["config", "core.autocrlf", "true"]);
    repo.write("a.txt", "one\r\ntwo\r\nthree\r\n");
    let mut session = repo.open();
    repo.select(&mut session, Section::Changes, "a.txt");
    cursor_on(&mut repo, &mut session, "+two");
    repo.press(&mut session, &[Key::Char(' ')]);
    assert_eq!(said(&session).0, Severity::Info, "{:?}", said(&session));
    assert_eq!(repo.git(&["show", ":a.txt"]), "one\ntwo");
    repo.press(&mut session, &[Key::Escape]);
    repo.write("a.txt", "one\r\ntwo\r\nthree\r\nfour\r\n");
    repo.press(&mut session, &[Key::Char('R')]);
    repo.select(&mut session, Section::Changes, "a.txt");
    cursor_on(&mut repo, &mut session, "+four");
    repo.press(&mut session, &[Key::Char('d'), Key::Char('y')]);
    assert_eq!(repo.read("a.txt"), "one\r\ntwo\r\nthree\r\n");

    repo.press(&mut session, &[Key::Escape]);
    repo.write("new.txt", "first\r\nsecond\r\n");
    repo.press(&mut session, &[Key::Char('R')]);
    repo.select(&mut session, Section::Changes, "new.txt");
    cursor_on(&mut repo, &mut session, "+second");
    repo.press(&mut session, &[Key::Char(' ')]);
    assert_eq!(repo.git(&["show", ":new.txt"]), "second");
}

#[test]
fn part_of_a_new_file_is_staged_unstaged_and_discarded() {
    let mut repo = Repo::with_remote();
    let name = "new file é.txt";
    repo.write(name, "alpha\nbeta\ngamma");
    let mut session = repo.open();
    repo.select(&mut session, Section::Changes, name);
    cursor_on(&mut repo, &mut session, "+beta");
    repo.press(&mut session, &[Key::Char(' ')]);
    assert_eq!(said(&session).0, Severity::Info, "{:?}", said(&session));
    assert_eq!(repo.git(&["show", &format!(":{name}")]), "beta");
    repo.undo(&mut session);
    assert_eq!(repo.git(&["diff", "--cached", "--name-only"]), "");

    repo.press(&mut session, &[Key::Escape, Key::Char('a')]);
    repo.select(&mut session, Section::Staged, name);
    cursor_on(&mut repo, &mut session, "+alpha");
    repo.press(&mut session, &[Key::Char(' ')]);
    assert_eq!(repo.git(&["show", &format!(":{name}")]), "beta\ngamma");
    assert_eq!(repo.read(name), "alpha\nbeta\ngamma");

    repo.press(&mut session, &[Key::Escape]);
    repo.git(&["rm", "--cached", "--quiet", "--force", name]);
    repo.press(&mut session, &[Key::Char('R')]);
    repo.select(&mut session, Section::Changes, name);
    cursor_on(&mut repo, &mut session, "+beta");
    repo.press(&mut session, &[Key::Char('d'), Key::Char('y')]);
    assert_eq!(repo.read(name), "alpha\ngamma");
    repo.undo(&mut session);
    assert_eq!(repo.read(name), "alpha\nbeta\ngamma");
}

#[test]
fn part_of_a_deletion_is_staged_or_brought_back() {
    let mut repo = Repo::with_remote();
    repo.write("gone.txt", "keep\ndrop\n");
    repo.git(&["add", "gone.txt"]);
    repo.git(&["commit", "--quiet", "-m", "Gone"]);
    fs::remove_file(repo.work().join("gone.txt")).expect("removed");
    let mut session = repo.open();
    cursor_on(&mut repo, &mut session, "-drop");
    repo.press(&mut session, &[Key::Char(' ')]);
    assert_eq!(repo.git(&["show", ":gone.txt"]), "keep");
    assert!(!repo.work().join("gone.txt").exists());

    repo.undo(&mut session);
    cursor_on(&mut repo, &mut session, "-keep");
    repo.press(&mut session, &[Key::Char('d'), Key::Char('y')]);
    assert_eq!(repo.read("gone.txt"), "keep\n");
    repo.undo(&mut session);
    assert!(!repo.work().join("gone.txt").exists());
}

#[test]
fn what_has_no_lines_to_pick_says_so() {
    let mut repo = Repo::with_remote();
    fs::write(repo.work().join("data.bin"), [0, 1, 2]).expect("a file");
    let mut session = repo.open();
    repo.press(&mut session, &[Key::Enter, Key::Char(' ')]);
    assert!(
        said(&session).1.contains("No lines to pick"),
        "{:?}",
        said(&session)
    );
    assert_eq!(repo.git(&["diff", "--cached", "--name-only"]), "");
}

#[test]
fn part_of_a_renamed_file_is_not_unstaged() {
    let mut repo = two_changes();
    repo.git(&["checkout", "--quiet", "a.txt"]);
    repo.git(&["mv", "a.txt", "b.txt"]);
    repo.write("b.txt", &numbered(&[(2, "two")]));
    repo.git(&["add", "b.txt"]);
    let mut session = repo.open();
    cursor_on(&mut repo, &mut session, "+two");
    repo.press(&mut session, &[Key::Char(' ')]);
    assert!(
        said(&session).1.contains("whole file"),
        "{:?}",
        said(&session)
    );
    assert_eq!(indexed(&repo, "b.txt"), numbered(&[(2, "two")]));
}

/// A small fixed sequence of numbers, so a failure can be run again.
struct Numbers(u64);

impl Numbers {
    fn below(&mut self, limit: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        usize::try_from(self.0 >> 33).unwrap_or(0) % limit
    }

    fn file(&mut self) -> String {
        let lines = self.below(14);
        let mut text: Vec<String> = (0..lines)
            .map(|_| ["a", "b", "c", "", "d d"][self.below(5)].to_owned())
            .collect();
        if self.below(2) == 0 {
            text.push(String::new());
        }
        text.join("\n")
    }

    fn some_of(&mut self, patch: &Patch) -> Chosen {
        let mut chosen = Chosen::new();
        for (number, hunk) in patch.hunks.iter().enumerate() {
            for (index, line) in hunk.lines.iter().enumerate() {
                if line.op != Op::Context && self.below(2) == 0 {
                    chosen.insert((number, index));
                }
            }
        }
        chosen
    }
}

/// What the file should hold after taking `chosen` of `patch`, worked out line
/// by line without building a patch. `from` is the side that is changed: the
/// old one when staging, the new one when unstaging or discarding.
fn expected(from: &[u8], patch: &Patch, chosen: &Chosen, reverse: bool) -> Vec<u8> {
    let source: Vec<(Vec<u8>, bool)> = from
        .split_inclusive(|byte| *byte == b'\n')
        .map(|line| match line.strip_suffix(b"\n") {
            Some(text) => (text.to_vec(), true),
            None => (line.to_vec(), false),
        })
        .collect();
    let mut result: Vec<(Vec<u8>, bool)> = Vec::new();
    let mut used = 0;
    for (number, hunk) in patch.hunks.iter().enumerate() {
        let start = if reverse {
            hunk.new_start
        } else {
            hunk.old_start
        };
        result.extend_from_slice(&source[used..start - 1]);
        used = start - 1;
        for (index, line) in hunk.lines.iter().enumerate() {
            let picked = chosen.contains(&(number, index));
            let keep = match line.op {
                Op::Context => true,
                Op::Remove => picked == reverse,
                Op::Add => picked != reverse,
            };
            if keep {
                result.push((line.text.clone(), line.newline));
            }
            let consumed = if reverse { Op::Remove } else { Op::Add };
            used += usize::from(line.op != consumed);
        }
    }
    result.extend_from_slice(&source[used..]);
    let last = result.len().saturating_sub(1);
    let mut bytes = Vec::new();
    for (index, (text, newline)) in result.into_iter().enumerate() {
        bytes.extend(text);
        if newline || index != last {
            bytes.push(b'\n');
        }
    }
    bytes
}

fn blob(session: &Session<'_>) -> Vec<u8> {
    session
        .git
        .read(["cat-file", "blob", ":f"], 1 << 20)
        .expect("in the index")
        .stdout
}

#[test]
fn any_choice_of_lines_gives_exactly_those_lines() {
    let repo = Repo::with_remote();
    let mut numbers = Numbers(7);
    let mut taken = [0; 3];
    for case in 0..24 {
        let (old, new) = (numbers.file(), numbers.file());
        repo.write("f", &old);
        repo.git(&["add", "f"]);
        repo.git(&["commit", "--quiet", "--allow-empty", "-m", "Old"]);
        repo.write("f", &new);
        let mut session = repo.open();
        for (round, way) in [Way::Stage, Way::Unstage, Way::Discard]
            .into_iter()
            .enumerate()
        {
            session.refresh();
            let wanted = if way == Way::Unstage {
                Section::Staged
            } else {
                Section::Changes
            };
            let Some(entry) = session
                .model
                .rows
                .iter()
                .filter(|row| row.section == wanted)
                .map(|row| session.model.status.entries[row.entry].clone())
                .find(|entry| entry.path == RepoPath::new("f"))
            else {
                continue;
            };
            let shown = diff::read(&session.git, &entry, way == Way::Unstage)
                .expect("a diff")
                .patch
                .expect("lines");
            let chosen = numbers.some_of(&shown);
            if chosen.is_empty() {
                continue;
            }
            let worktree = fs::read(repo.work().join("f")).expect("a file");
            let index = blob(&session);
            let from = match way {
                Way::Stage => &index,
                Way::Unstage => &index,
                Way::Discard => &worktree,
            };
            let want = expected(from, &shown, &chosen, way != Way::Stage);
            pick::apply(
                &session.git,
                &mut session.journal,
                &entry,
                &shown,
                &chosen,
                way,
            )
            .unwrap_or_else(|error| {
                panic!("case {case} {way:?} {old:?} -> {new:?} {chosen:?}: {error}")
            });
            let got = if way == Way::Discard {
                fs::read(repo.work().join("f")).expect("a file")
            } else {
                blob(&session)
            };
            assert_eq!(
                String::from_utf8_lossy(&got),
                String::from_utf8_lossy(&want),
                "case {case} {way:?} {old:?} -> {new:?} {chosen:?}"
            );
            taken[round] += 1;
        }
        repo.git(&["reset", "--quiet", "--hard"]);
    }
    assert!(taken.iter().all(|count| *count > 6), "{taken:?}");
}
