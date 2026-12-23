//! When to look for a newer release without being asked, and what to say about
//! it ([ADR 0114](../../../../docs/adr/0114-in-app-updates.md)).
//!
//! The terminal's scheduler ticks and a worker thread calls [`check_if_due`].
//! It decides whether a check is due, runs the helper, and remembers the answer
//! in the private update folder, so that a restart neither asks again nor
//! repeats a notice. Nothing is downloaded or installed unless the person
//! chooses to, which is [`install`].

use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use automexia_update::notes::parse_kept;
use automexia_update::protocol::CheckResult;
use automexia_update::{ReleaseNotes, Version};
use automexia_update_helper::{machine_policy, Installation};
use rio_backend::config::Config;
use serde::{Deserialize, Serialize};

use super::preferences::UserPreferences;
use super::private_fs;
use super::update_check::{self, Answer, Way, HELPER, RELEASES_PAGE};
use super::update_install;
use super::update_staging::{self, ThisCopy};
use super::whats_new::{self, NoteLine};

/// How often the terminal asks whether anything is due. Most ticks do nothing.
pub const TICK: Duration = Duration::from_secs(60);
/// The first check waits at least this long after the start, and up to
/// `FIRST_SPREAD` longer, so that it never competes with opening a window.
const FIRST_WAIT: Duration = Duration::from_secs(60);
const FIRST_SPREAD: Duration = Duration::from_secs(4 * 60);

const STATE_FILE: &str = "last-check.json";
const MAX_STATE_BYTES: usize = 1024;
const SCHEMA: u32 = 1;
const HOUR: u64 = 60 * 60;
const DAY: u64 = 24 * HOUR;

/// Automatic checks stay behind the preview switch, like installing, until the
/// whole update path has passed on every platform.
pub fn switched_on() -> bool {
    machine_policy().check && update_install::switched_on()
}

/// Whether the person has said whether to check, in their configuration file or
/// in Settings. Until they have, they are asked once.
pub fn choice_made(configured: &Config, preferences: &UserPreferences) -> bool {
    configured
        .setting_sources
        .configured("updates.check-automatically")
        || preferences.general.check_updates.is_some()
}

/// How long after the start the first check may run. It differs from start to
/// start, so that many machines do not ask at the same moment.
pub fn first_wait() -> Duration {
    // Randomly keyed for each process, which is all the spread this needs.
    let random = RandomState::new().build_hasher().finish();
    FIRST_WAIT + Duration::from_secs(random % FIRST_SPREAD.as_secs())
}

/// What to tell the person, once, about a newer release.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notice {
    pub title: String,
    pub body: String,
}

/// Check for a newer release if one is due. This reads and writes a file and
/// waits for the helper, so it belongs on a worker thread, as do [`offer`],
/// [`postpone`] and [`install`].
pub fn check_if_due(cancelled: impl Fn() -> bool) -> Option<Notice> {
    let copy = ThisCopy::current();
    let folder = copy.staging_folder().ok()?;
    let helper = helper()?;
    let found = due_check(&folder, env!("CARGO_PKG_VERSION"), now()?, || {
        let answer = update_check::ask(&helper, update_check::DEADLINE, &cancelled);
        (!cancelled()).then_some(answer)
    })?;
    Some(notice(found, way(&copy)))
}

/// The release to offer to install: one the last check found, that this copy
/// can install, and that the person has not just put off.
pub fn offer() -> Option<String> {
    let copy = ThisCopy::current();
    if way(&copy) != Way::Install {
        return None;
    }
    let folder = copy.staging_folder().ok()?;
    let found = state(&folder).offer(env!("CARGO_PKG_VERSION"), now()?)?;
    Some(found.to_string())
}

/// Do not offer the release again for a day.
pub fn postpone() {
    let (Ok(folder), Some(now)) = (ThisCopy::current().staging_folder(), now()) else {
        return;
    };
    record_outcome(&folder, false, now);
}

/// What a check that the person asked for came to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Looked {
    /// A release that this copy can install.
    Offer(String),
    /// This copy is up to date, and it kept what changed to get here.
    UpToDate(Vec<NoteLine>),
    /// Anything else, as `amx update check` says it.
    Said(String),
}

/// What changed to get to this version, once: empty when an update brought
/// nothing the person has not already seen.
pub fn unseen_notes() -> Vec<NoteLine> {
    let Some((folder, running)) = this_run() else {
        return Vec::new();
    };
    let seen = state(&folder)
        .notes_shown
        .and_then(|seen| Version::parse(&seen).ok());
    whats_new::lines(&whats_new::crossed(kept_notes(), running, seen))
}

/// The person has been shown what changed up to this version.
pub fn notes_seen() {
    let Some((folder, running)) = this_run() else {
        return;
    };
    let mut state = state(&folder);
    state.notes_shown = Some(running.to_string());
    // Losing this only means they are shown once more.
    let _ = write(&folder, &folder.join(STATE_FILE), &state);
}

fn this_run() -> Option<(PathBuf, Version)> {
    let folder = ThisCopy::current().staging_folder().ok()?;
    let running = Version::parse(env!("CARGO_PKG_VERSION")).ok()?;
    Some((folder, running))
}

/// Notes that cannot be read are no notes.
fn kept_notes() -> Vec<ReleaseNotes> {
    ThisCopy::current()
        .kept_notes()
        .ok()
        .flatten()
        .and_then(|bytes| parse_kept(&bytes).ok())
        .unwrap_or_default()
}

/// Check now, whether or not a check is due. A release that was put off is
/// offered again, because the person asked.
pub fn check_now(cancelled: impl Fn() -> bool) -> Looked {
    let copy = ThisCopy::current();
    let running = env!("CARGO_PKG_VERSION");
    let answer = match helper() {
        Some(helper) => update_check::ask(&helper, update_check::DEADLINE, cancelled),
        None => Answer::Missing,
    };
    if let (Ok(folder), Some(now)) = (copy.staging_folder(), now()) {
        let mut state = state(&folder);
        state.record(&answer, running, now);
        state.remind_after = 0;
        // Losing this only means the next automatic check comes sooner.
        let _ = write(&folder, &folder.join(STATE_FILE), &state);
    }
    let found = looked(&answer, running, way(&copy));
    match (&answer, Version::parse(running)) {
        (Answer::Report(report), Ok(version))
            if report.installed == running && report.result == CheckResult::Current =>
        {
            up_to_date(found, version, kept_notes())
        }
        _ => found,
    }
}

/// Puts what changed under the answer that nothing is newer.
fn up_to_date(said: Looked, running: Version, kept: Vec<ReleaseNotes>) -> Looked {
    let notes = whats_new::lines(&whats_new::crossed(kept, running, None));
    if notes.is_empty() {
        return said;
    }
    let mut lines = vec![NoteLine::heading(format!(
        "Automexia {running} is up to date"
    ))];
    lines.extend(notes);
    Looked::UpToDate(lines)
}

fn looked(answer: &Answer, running: &str, way: Way) -> Looked {
    if let Answer::Report(report) = answer {
        if let CheckResult::Available { version, .. } = &report.result {
            if way == Way::Install && report.installed == running {
                if let Ok(version) = Version::parse(version) {
                    return Looked::Offer(version.to_string());
                }
            }
        }
    }
    let mut said = Vec::new();
    // The install is offered on a card, never as a command to type.
    let way = match way {
        Way::Install => Way::Download,
        other => other,
    };
    let _ = update_check::report(answer, running, way, &mut said);
    let said = String::from_utf8_lossy(&said);
    Looked::Said(said.split_whitespace().collect::<Vec<_>>().join(" "))
}

/// What came of installing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Installed {
    pub succeeded: bool,
    /// What happened and what to do next, as the command says it.
    pub message: String,
}

/// Download, verify and install the newest release, as `amx update install`
/// does. This can take minutes.
pub fn install() -> Installed {
    let mut said = Vec::new();
    let code = helper().and_then(|helper| {
        let running = env!("CARGO_PKG_VERSION");
        update_install::install(&helper, running, true, false, &mut said).ok()
    });
    let succeeded = code == Some(0);
    if let (Ok(folder), Some(now)) = (ThisCopy::current().staging_folder(), now()) {
        record_outcome(&folder, succeeded, now);
    }
    let message = String::from_utf8_lossy(&said).trim_end().to_owned();
    Installed { succeeded, message }
}

/// After an install nothing is left to offer. Anything else waits a day.
fn record_outcome(folder: &Path, installed: bool, now: u64) {
    let mut state = state(folder);
    if installed {
        state.available = None;
    } else {
        state.remind_after = now.saturating_add(DAY);
    }
    // Losing this only means the offer is made again sooner.
    let _ = write(folder, &folder.join(STATE_FILE), &state);
}

fn helper() -> Option<PathBuf> {
    Some(
        update_staging::running_program()
            .ok()?
            .with_file_name(HELPER),
    )
}

fn now() -> Option<u64> {
    Some(SystemTime::now().duration_since(UNIX_EPOCH).ok()?.as_secs())
}

fn state(folder: &Path) -> State {
    let path = folder.join(STATE_FILE);
    let bytes = private_fs::read_bounded_regular(&path, MAX_STATE_BYTES)
        .ok()
        .flatten();
    State::read(bytes.as_deref())
}

/// Installing from inside is switched on wherever this module runs.
fn way(copy: &ThisCopy) -> Way {
    update_check::way(copy, machine_policy(), true)
}

fn notice(version: Version, way: Way) -> Notice {
    Notice {
        title: format!("Automexia {version} is available"),
        body: match way {
            Way::Install => {
                "Automexia offers to install it when you next start it. Or run: \
                 amx update install"
                    .to_owned()
            }
            Way::Download => format!("Download it from {RELEASES_PAGE}"),
            Way::Administrator => {
                "Your administrator manages updates on this machine.".to_owned()
            }
        },
    }
}

/// What is remembered between checks.
#[derive(Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct State {
    schema: u32,
    /// Seconds since 1970.
    next_check: u64,
    /// Checks in a row that could not answer.
    failures: u32,
    /// The release the person was last told about.
    announced: Option<String>,
    /// The newest release known to be newer than this copy.
    #[serde(default)]
    available: Option<String>,
    /// Seconds since 1970 before which it is not offered.
    #[serde(default)]
    remind_after: u64,
    /// The version up to which the person was shown what changed.
    #[serde(default)]
    notes_shown: Option<String>,
}

impl State {
    /// A file that cannot be read says nothing, so it cannot stop checking.
    fn read(bytes: Option<&[u8]>) -> Self {
        bytes
            .and_then(|bytes| serde_json::from_slice::<Self>(bytes).ok())
            .filter(|state| state.schema == SCHEMA)
            .unwrap_or_else(|| Self {
                schema: SCHEMA,
                ..Self::default()
            })
    }

    /// Due when its time has come. A time far beyond any wait that is written
    /// here means the clock was moved back, so it is due too.
    fn due(&self, now: u64) -> bool {
        now >= self.next_check || self.next_check - now > DAY
    }

    /// Record what the helper said, and return a release to announce.
    fn record(&mut self, answer: &Answer, running: &str, now: u64) -> Option<Version> {
        let result = match answer {
            Answer::Report(report) if report.installed == running => &report.result,
            _ => return self.failed(None, now),
        };
        match result {
            CheckResult::Current => {
                self.answered(now);
                self.available = None;
                None
            }
            CheckResult::Available { version, .. } => {
                let Ok(version) = Version::parse(version) else {
                    return self.failed(None, now);
                };
                self.answered(now);
                let name = version.to_string();
                self.available = Some(name.clone());
                if self.announced.as_ref() == Some(&name) {
                    return None;
                }
                self.announced = Some(name);
                Some(version)
            }
            CheckResult::Failed {
                retry_after_seconds,
                ..
            } => self.failed(*retry_after_seconds, now),
        }
    }

    /// The release to offer. A wait longer than any written here means the
    /// clock was moved back.
    fn offer(&self, running: &str, now: u64) -> Option<Version> {
        if now < self.remind_after && self.remind_after - now <= DAY {
            return None;
        }
        let available = Version::parse(self.available.as_deref()?).ok()?;
        let running = Version::parse(running).ok()?;
        (available > running).then_some(available)
    }

    fn answered(&mut self, now: u64) {
        self.failures = 0;
        self.next_check = now.saturating_add(DAY);
    }

    /// Wait an hour, then twice as long each time, up to a day, and never less
    /// than GitHub asked for.
    fn failed(&mut self, asked: Option<u64>, now: u64) -> Option<Version> {
        self.failures = self.failures.saturating_add(1);
        let backoff = (HOUR << (self.failures - 1).min(5)).min(DAY);
        let wait = backoff.max(asked.unwrap_or(0).min(DAY));
        self.next_check = now.saturating_add(wait);
        None
    }
}

/// `ask` returns `None` when the terminal is closing, so nothing is recorded.
fn due_check(
    folder: &Path,
    running: &str,
    now: u64,
    ask: impl FnOnce() -> Option<Answer>,
) -> Option<Version> {
    let path = folder.join(STATE_FILE);
    let mut state = state(folder);
    if !state.due(now) {
        return None;
    }
    // Take this turn before asking, so that another Automexia started now, or
    // one that is closed while it waits, does not ask again at once. Without
    // the record every tick would ask, so then nothing is asked at all.
    state.next_check = now.saturating_add(HOUR);
    write(folder, &path, &state)?;
    let answer = ask()?;
    let found = state.record(&answer, running, now);
    write(folder, &path, &state)?;
    found
}

fn write(folder: &Path, path: &Path, state: &State) -> Option<()> {
    let bytes = serde_json::to_vec(state).ok()?;
    private_fs::atomic_write_private(folder, path, &bytes, MAX_STATE_BYTES, ".check-")
        .ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use automexia_update::protocol::{CheckReport, Failure};

    const RUNNING: &str = "0.0.6-alpha";
    const START: u64 = 1_800_000_000;

    fn answered(result: CheckResult) -> Answer {
        Answer::Report(CheckReport::new(Version::parse(RUNNING).unwrap(), result))
    }

    fn newer(version: &str) -> Answer {
        answered(CheckResult::Available {
            version: version.to_owned(),
            source_commit: "0123456789abcdef0123456789abcdef01234567".to_owned(),
        })
    }

    fn failed(retry_after_seconds: Option<u64>) -> Answer {
        answered(CheckResult::Failed {
            failure: Failure::Unreachable,
            retry_after_seconds,
        })
    }

    fn folder() -> tempfile::TempDir {
        let root = tempfile::tempdir().unwrap();
        private_fs::ensure_private_child_directory(&root.path().join("updates")).unwrap();
        root
    }

    /// One tick. `None` means the helper was not run.
    fn tick(
        root: &tempfile::TempDir,
        now: u64,
        answer: Answer,
    ) -> (bool, Option<String>) {
        let mut asked = false;
        let found = due_check(&root.path().join("updates"), RUNNING, now, || {
            asked = true;
            Some(answer)
        });
        (asked, found.map(|version| version.to_string()))
    }

    #[test]
    fn a_check_runs_once_a_day_and_a_release_is_announced_once() {
        let root = folder();
        let found = Some("0.0.7-alpha".to_owned());
        assert_eq!(tick(&root, START, newer("0.0.7-alpha")), (true, found));
        for later in [1, HOUR, DAY - 1] {
            let (asked, _) = tick(&root, START + later, newer("0.0.8-alpha"));
            assert!(!asked, "{later}");
        }
        assert_eq!(tick(&root, START + DAY, newer("0.0.7-alpha")), (true, None));
        assert_eq!(
            tick(&root, START + 2 * DAY, newer("0.0.8-alpha")),
            (true, Some("0.0.8-alpha".to_owned()))
        );
        assert_eq!(
            tick(&root, START + 3 * DAY, answered(CheckResult::Current)),
            (true, None)
        );
    }

    #[test]
    fn failures_wait_longer_each_time_up_to_a_day() {
        let mut state = State::read(None);
        let waits: Vec<u64> = (0..7)
            .map(|_| {
                state.record(&failed(None), RUNNING, START);
                (state.next_check - START) / HOUR
            })
            .collect();
        assert_eq!(waits, [1, 2, 4, 8, 16, 24, 24]);
        state.record(&answered(CheckResult::Current), RUNNING, START);
        assert_eq!((state.failures, state.next_check), (0, START + DAY));
        // A wait that GitHub asked for is kept, but never beyond a day.
        state.record(&failed(Some(3 * HOUR)), RUNNING, START);
        assert_eq!(state.next_check, START + 3 * HOUR);
        state.record(&failed(Some(u64::MAX)), RUNNING, START);
        assert_eq!(state.next_check, START + DAY);
    }

    #[test]
    fn answers_that_cannot_be_used_count_as_failures() {
        let other = Answer::Report(CheckReport::new(
            Version::parse("0.0.5-alpha").unwrap(),
            CheckResult::Current,
        ));
        for answer in [other, Answer::Missing, Answer::None, newer("not-a-version")] {
            let mut state = State::read(None);
            assert_eq!(state.record(&answer, RUNNING, START), None);
            assert_eq!(state.failures, 1, "{answer:?}");
            assert_eq!(state.announced, None);
        }
    }

    #[test]
    fn a_damaged_future_or_far_off_record_does_not_stop_checking() {
        for damaged in [
            &b"not json"[..],
            br#"{"schema":2,"next_check":99999999999,"failures":0,"announced":null}"#,
            br#"{"schema":1,"next_check":99999999999,"failures":0,"announced":null,"x":1}"#,
        ] {
            let state = State::read(Some(damaged));
            assert!(state.due(START), "{}", String::from_utf8_lossy(damaged));
        }
        // The clock was moved back.
        let root = folder();
        tick(&root, START + 100 * DAY, answered(CheckResult::Current));
        let (asked, _) = tick(&root, START, answered(CheckResult::Current));
        assert!(asked);
    }

    #[test]
    fn a_turn_is_taken_before_asking_and_nothing_is_recorded_on_closing() {
        let root = folder();
        let updates = root.path().join("updates");
        let found = due_check(&updates, RUNNING, START, || None);
        assert_eq!(found, None);
        let (asked, _) = tick(&root, START + HOUR - 1, newer("0.0.7-alpha"));
        assert!(!asked, "the turn was taken");
        let found = Some("0.0.7-alpha".to_owned());
        assert_eq!(
            tick(&root, START + HOUR, newer("0.0.7-alpha")),
            (true, found)
        );
    }

    #[test]
    fn nothing_is_asked_when_the_record_cannot_be_written() {
        let root = tempfile::tempdir().unwrap();
        let absent = root.path().join("absent");
        let found = due_check(&absent, RUNNING, START, || panic!("asked"));
        assert_eq!(found, None);
    }

    #[test]
    fn a_found_release_is_offered_until_it_is_put_off_or_installed() {
        let root = folder();
        let updates = root.path().join("updates");
        let offered = |now| {
            state(&updates)
                .offer(RUNNING, now)
                .map(|version| version.to_string())
        };
        let newer_name = Some("0.0.7-alpha".to_owned());
        assert_eq!(offered(START), None);
        tick(&root, START, newer("0.0.7-alpha"));
        assert_eq!(offered(START), newer_name);
        // The same release is offered again after a day, not before.
        record_outcome(&updates, false, START);
        assert_eq!(offered(START + DAY - 1), None);
        assert_eq!(offered(START + DAY), newer_name);
        // A clock moved back does not hide it for good.
        record_outcome(&updates, false, START + 100 * DAY);
        assert_eq!(offered(START), newer_name);
        record_outcome(&updates, true, START);
        assert_eq!(offered(START + 2 * DAY), None);
    }

    #[test]
    fn nothing_older_or_unreadable_is_offered() {
        for available in ["0.0.5-alpha", RUNNING, "not-a-version"] {
            let state = State {
                available: Some(available.to_owned()),
                ..State::read(None)
            };
            assert_eq!(state.offer(RUNNING, START), None, "{available}");
        }
        let root = folder();
        tick(&root, START, newer("0.0.7-alpha"));
        tick(&root, START + DAY, answered(CheckResult::Current));
        let updates = root.path().join("updates");
        assert_eq!(state(&updates).offer(RUNNING, START + 3 * DAY), None);
    }

    #[test]
    fn the_notice_says_how_to_get_the_release() {
        let version = Version::parse("0.0.7-alpha").unwrap();
        let said = notice(version, Way::Install);
        assert_eq!(said.title, "Automexia 0.0.7-alpha is available");
        assert!(said.body.contains("amx update install"), "{}", said.body);
        let said = notice(version, Way::Download);
        assert!(said.body.contains(RELEASES_PAGE), "{}", said.body);
        let said = notice(version, Way::Administrator);
        assert!(said.body.contains("administrator"), "{}", said.body);
    }

    #[test]
    fn a_choice_from_the_file_or_from_settings_is_not_asked_again() {
        let none = UserPreferences::default();
        let silent = Config::default();
        assert!(!choice_made(&silent, &none));
        for line in ["check-automatically = true", "check-automatically = false"] {
            let chosen = Config::parse(&format!("[updates]\n{line}")).unwrap();
            assert!(choice_made(&chosen, &none), "{line}");
        }
        for choice in [true, false] {
            let mut preferences = UserPreferences::default();
            preferences.general.check_updates = Some(choice);
            assert!(choice_made(&silent, &preferences));
        }
    }

    #[test]
    fn a_check_asked_for_offers_or_says_what_it_found() {
        let found = newer("0.0.7-alpha");
        assert_eq!(
            looked(&found, RUNNING, Way::Install),
            Looked::Offer("0.0.7-alpha".to_owned())
        );
        for (answer, way, expected) in [
            (found.clone(), Way::Download, "releases/tag/v0.0.7-alpha"),
            (found, Way::Administrator, "Your administrator manages"),
            (
                answered(CheckResult::Current),
                Way::Install,
                "is up to date",
            ),
            (failed(None), Way::Install, "Could not check for updates"),
            (
                Answer::Missing,
                Way::Install,
                "does not include the update helper",
            ),
        ] {
            let Looked::Said(said) = looked(&answer, RUNNING, way) else {
                panic!("{answer:?} offered");
            };
            assert!(said.contains(expected), "{said}");
            assert!(!said.contains('\n'), "{said}");
        }
    }

    #[test]
    fn what_changed_is_shown_under_the_answer_that_nothing_is_newer() {
        let said = Looked::Said("Automexia is up to date.".to_owned());
        let running = Version::parse(RUNNING).unwrap();
        assert_eq!(up_to_date(said.clone(), running, Vec::new()), said);
        let kept = parse_kept(
            br#"{"schema":1,"releases":[{"version":"0.0.6-alpha","security":false,
                "summary":"Quicker.","changes":[]}]}"#,
        )
        .unwrap();
        let Looked::UpToDate(lines) = up_to_date(said, running, kept) else {
            panic!("the kept notes were dropped");
        };
        let lines: Vec<&str> = lines.iter().map(|line| line.text.as_str()).collect();
        assert_eq!(
            lines,
            [
                "Automexia 0.0.6-alpha is up to date",
                "Automexia 0.0.6-alpha",
                "Quicker.",
            ]
        );
    }

    #[test]
    fn the_first_check_waits_and_is_spread_out() {
        for _ in 0..100 {
            let wait = first_wait();
            assert!((FIRST_WAIT..FIRST_WAIT + FIRST_SPREAD).contains(&wait));
        }
    }
}
